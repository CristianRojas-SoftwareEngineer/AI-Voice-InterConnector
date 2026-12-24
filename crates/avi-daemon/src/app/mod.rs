// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Rutas gráficas del daemon, montadas bajo `/app`.
//!
//! El navegador envía `Origin` en todas sus peticiones, así que estas rutas no
//! pasan por el rechazo de cualquier `Origin` de las rutas de la CLI. En su
//! lugar, las de `/app/api` exigen tres comprobaciones exactas: el `Host`, el
//! `Origin` (obligatorio en las peticiones que cambian estado) y un token
//! impredecible generado por proceso. No se abre CORS: ninguna respuesta lleva
//! cabeceras `Access-Control-*`.

mod api;
mod closing;
pub mod review;
mod session_channel;
mod video_channel;

pub(crate) use session_channel::SessionModels;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard, PoisonError};

use avi_store::SessionId;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::{header, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde_json::json;
use tokio::sync::Notify;

use crate::{with_sv, DaemonState};

/// Cabecera que lleva el token de la interfaz gráfica.
pub const TOKEN_HEADER: &str = "x-avi-token";

/// Plazo para que llegue el primer mensaje, con el token, del canal de audio y
/// control.
pub(crate) const SESSION_HANDSHAKE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Tiempo máximo sin progreso que la parada ordenada espera a que la sesión en
/// vivo vacíe su salida pendiente y se finalice. Superado el tope, el daemon se
/// apaga con la sesión sin finalizar y el siguiente arranque la recupera.
pub(crate) const SESSION_DRAIN_STALL_CAP: std::time::Duration = std::time::Duration::from_secs(30);

/// Token aleatorio de 32 bytes, en hexadecimal, que vive lo que el proceso.
pub struct GraphicToken(String);

impl GraphicToken {
    /// Genera un token nuevo con el generador aleatorio del sistema operativo.
    pub fn generate() -> anyhow::Result<Self> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|e| {
            anyhow::anyhow!("No se pudo generar el token de la interfaz gráfica: {e}")
        })?;
        Ok(Self(bytes.iter().map(|b| format!("{b:02x}")).collect()))
    }

    /// Valor hexadecimal del token.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl DaemonState {
    /// Token vigente de la interfaz gráfica de este proceso.
    pub fn graphic_token(&self) -> &GraphicToken {
        &self.graphic_token
    }

    /// Publica el puerto en el que escucha el servicio; desde entonces las
    /// rutas gráficas aceptan el `Host` y el `Origin` de ese puerto.
    pub fn set_graphic_port(&self, port: u16) {
        self.graphic_port.store(port, Ordering::Relaxed);
    }
}

/// Router de las rutas gráficas. Solo `/app/api` exige la autorización; los
/// recursos estáticos y los WebSocket que se montan bajo `/app` la resuelven
/// por su cuenta.
pub fn graphic_router(state: Arc<DaemonState>) -> Router {
    state.generation.link_state(&state);
    let api = api::router()
        .merge(review::router())
        .fallback(api_not_found)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            require_graphic_auth,
        ));
    let router = Router::new()
        .nest("/app/api", api)
        .merge(session_channel::router())
        .merge(video_channel::router());
    // Los recursos incrustados solo existen cuando el feature `app` compila la
    // interfaz; sin él, `/app/` no se monta y el resto de la superficie gráfica
    // sigue disponible para los WebSocket y la API.
    #[cfg(feature = "app")]
    let router = router.merge(crate::assets::router());
    router.with_state(state)
}

/// Camino sin ruta bajo `/app/api`: existe para que la autorización también lo
/// cubra, de modo que un anónimo no distinga rutas existentes de inexistentes.
async fn api_not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

/// Comparación en tiempo constante para los bytes del token: no se corta en la
/// primera diferencia.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Exige `Host`, `Origin` y token exactos. Cualquier fallo responde 403 con el
/// mismo cuerpo, sin indicar cuál comprobación falló.
async fn require_graphic_auth(
    State(state): State<Arc<DaemonState>>,
    request: Request,
    next: Next,
) -> Response {
    if is_authorized(&state, &request) {
        next.run(request).await
    } else {
        unauthorized_response()
    }
}

/// Respuesta 403 común a toda petición gráfica no autorizada.
fn unauthorized_response() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(with_sv(json!({
            "status": "error",
            "reason": "unauthorized",
            "message": "La petición no está autorizada para las rutas de la interfaz gráfica.",
        }))),
    )
        .into_response()
}

fn is_authorized(state: &DaemonState, request: &Request) -> bool {
    let headers = request.headers();
    let changes_state = matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::DELETE | Method::PATCH
    );
    host_and_origin_valid(state, headers, changes_state)
        && match headers.get(TOKEN_HEADER).and_then(|v| v.to_str().ok()) {
            Some(token) => token_valid(state, token),
            None => false,
        }
}

/// Saludo WebSocket común a los dos canales: sin `Host` y `Origin` exactos
/// (el `Origin` es obligatorio porque todo navegador lo envía) responde 403;
/// con ellos acepta la mejora y la entrega a `serve`, el servicio del canal.
fn validated_upgrade<F, Fut>(
    state: Arc<DaemonState>,
    headers: &axum::http::HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
    serve: F,
) -> Response
where
    F: FnOnce(Arc<DaemonState>, WebSocket) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    if !host_and_origin_valid(&state, headers, true) {
        return unauthorized_response();
    }
    match ws {
        Ok(ws) => ws.on_upgrade(move |socket| serve(state, socket)),
        Err(rejection) => rejection.into_response(),
    }
}

/// Puerto publicado que las pruebas gráficas de contrato suponen.
#[cfg(test)]
pub(crate) const TEST_PORT: u16 = 8765;

/// Estado de contrato para las pruebas gráficas: almacenes en un temporal y
/// puerto publicado en `TEST_PORT`. Es la única definición; lo comparten las
/// pruebas de este módulo y las de los recursos incrustados.
#[cfg(test)]
pub(crate) fn contract_state() -> (tempfile::TempDir, Arc<DaemonState>) {
    use avi_store::{SpeechStore, VoiceStore};

    let dir = tempfile::tempdir().expect("directorio temporal");
    let state = DaemonState::for_contract_tests(
        VoiceStore::at(dir.path().join("voices")),
        SpeechStore::at(dir.path().join("speech")),
    )
    .expect("estado de contrato");
    state.set_graphic_port(TEST_PORT);
    (dir, Arc::new(state))
}

/// Compara un token recibido con el de este proceso.
fn token_valid(state: &DaemonState, token: &str) -> bool {
    constant_time_eq(token.as_bytes(), state.graphic_token.as_str().as_bytes())
}

/// Comprueba el `Host` y el `Origin` exactos del puerto publicado. Con
/// `origin_required`, un `Origin` ausente se rechaza; uno presente se compara
/// siempre. Mientras el puerto no está publicado todo se rechaza.
fn host_and_origin_valid(
    state: &DaemonState,
    headers: &axum::http::HeaderMap,
    origin_required: bool,
) -> bool {
    let port = state.graphic_port.load(Ordering::Relaxed);
    if port == 0 {
        return false;
    }
    let header_str = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if header_str("host") != Some(format!("127.0.0.1:{port}").as_str()) {
        return false;
    }
    match header_str("origin") {
        Some(origin) => origin == format!("http://127.0.0.1:{port}"),
        // Una cabecera presente pero no textual no es el origen esperado.
        None if headers.contains_key(header::ORIGIN) => false,
        None => !origin_required,
    }
}

/// Fase de la sesión en vivo del daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPhase {
    /// No hay sesión en vivo.
    Idle,
    /// La sesión captura y procesa audio.
    Active,
    /// La sesión se detiene: vacía la salida pendiente, prepara su video y se
    /// finaliza.
    Draining,
}

impl SessionPhase {
    /// Etiqueta pública de la fase.
    pub fn label(self) -> &'static str {
        match self {
            SessionPhase::Idle => "idle",
            SessionPhase::Active => "active",
            SessionPhase::Draining => "draining",
        }
    }
}

/// Sesiones que el daemon tiene entre manos, que consultan la parada ordenada y
/// el estado del daemon. Una sesión activa pasa a cierre cuando termina su audio;
/// desde entonces puede empezar otra.
#[derive(Default)]
pub(crate) struct LiveSessions {
    /// La que captura o vacía su audio, si la hay.
    active: Option<ActiveSession>,
    /// Las que preparan su video definitivo o esperan a que termine de llegar.
    closing: Vec<ClosingSession>,
}

/// Sesión que captura o vacía su audio.
struct ActiveSession {
    /// Identificador de la sesión, el que el canal de video debe citar.
    id: SessionId,
    /// Hay un canal de video abierto para esta sesión.
    video_open: bool,
    /// Contador de progreso del recorrido de la sesión.
    progress: Arc<AtomicU64>,
    /// Ordena a la sesión detenerse como si el navegador lo pidiera.
    stop: Arc<Notify>,
    phase: SessionPhase,
}

/// Sesión cuyo audio ya terminó y que aún no está finalizada.
struct ClosingSession {
    id: SessionId,
    /// Contador de progreso del cierre.
    progress: Arc<AtomicU64>,
    /// El canal de video sigue abierto: el cierre empieza cuando termine.
    awaiting_video: bool,
}

/// Mantiene registrada la sesión activa mientras viva; al soltarse la retira.
pub(crate) struct ActiveSessionGuard {
    state: Arc<DaemonState>,
    id: SessionId,
}

impl ActiveSessionGuard {
    /// El audio terminó bien: la sesión pasa a cierre, que empieza ya si no queda
    /// un canal de video abierto y, si queda, cuando se cierre.
    fn begin_closing(self) {
        let mut sessions = self.state.live_sessions();
        let Some(active) = sessions.active.take() else {
            return;
        };
        let session = ClosingSession {
            id: active.id,
            progress: Arc::default(),
            awaiting_video: active.video_open,
        };
        let ready = (!session.awaiting_video).then(|| ClosingGuard::of(&self.state, &session));
        sessions.closing.push(session);
        drop(sessions);
        if let Some(guard) = ready {
            closing::spawn(guard);
        }
    }
}

/// Mantiene registrado un cierre en marcha; al soltarse lo retira.
pub(crate) struct ClosingGuard {
    state: Arc<DaemonState>,
    id: SessionId,
    progress: Arc<AtomicU64>,
}

impl ClosingGuard {
    fn of(state: &Arc<DaemonState>, session: &ClosingSession) -> Self {
        Self {
            state: Arc::clone(state),
            id: session.id.clone(),
            progress: session.progress.clone(),
        }
    }
}

impl Drop for ClosingGuard {
    fn drop(&mut self) {
        self.state
            .live_sessions()
            .closing
            .retain(|session| session.id != self.id);
    }
}

impl Drop for ActiveSessionGuard {
    fn drop(&mut self) {
        let mut sessions = self.state.live_sessions();
        if sessions.active.as_ref().is_some_and(|s| s.id == self.id) {
            sessions.active = None;
        }
    }
}

/// Por qué no se puede reservar el canal de video.
pub(crate) enum VideoClaimError {
    /// No hay una sesión activa o en vaciado con ese identificador.
    NotFound,
    /// La sesión ya tiene un canal de video abierto.
    Busy,
}

/// Reserva del canal de video de una sesión. Al soltarse lo deja libre si la
/// sesión sigue capturando o vaciando su audio; si solo esperaba al video, empieza
/// su cierre.
pub(crate) struct VideoChannelClaim {
    state: Arc<DaemonState>,
    id: SessionId,
}

impl Drop for VideoChannelClaim {
    fn drop(&mut self) {
        let mut sessions = self.state.live_sessions();
        if let Some(active) = sessions.active.as_mut().filter(|s| s.id == self.id) {
            active.video_open = false;
            return;
        }
        let ready = sessions
            .closing
            .iter_mut()
            .find(|session| session.id == self.id && session.awaiting_video)
            .map(|session| {
                session.awaiting_video = false;
                ClosingGuard::of(&self.state, session)
            });
        drop(sessions);
        if let Some(guard) = ready {
            closing::spawn(guard);
        }
    }
}

impl DaemonState {
    fn live_sessions(&self) -> MutexGuard<'_, LiveSessions> {
        // Cada cambio del registro es una sola asignación que nunca queda a
        // medias: un hilo caído no lo invalida.
        self.live_sessions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Registra la sesión en vivo que acaba de arrancar.
    pub(crate) fn register_session(
        self: &Arc<Self>,
        id: SessionId,
        progress: Arc<AtomicU64>,
        stop: Arc<Notify>,
    ) -> ActiveSessionGuard {
        self.live_sessions().active = Some(ActiveSession {
            id: id.clone(),
            video_open: false,
            progress,
            stop,
            phase: SessionPhase::Active,
        });
        ActiveSessionGuard {
            state: Arc::clone(self),
            id,
        }
    }

    /// Reserva el único canal de video de la sesión `id`, que puede estar activa o
    /// en vaciado, pero no en cierre. La reserva se libera al soltar el resultado.
    pub(crate) fn claim_video_channel(
        self: &Arc<Self>,
        id: &SessionId,
    ) -> Result<VideoChannelClaim, VideoClaimError> {
        let mut sessions = self.live_sessions();
        match sessions.active.as_mut() {
            Some(session) if session.id == *id => {
                if session.video_open {
                    return Err(VideoClaimError::Busy);
                }
                session.video_open = true;
                Ok(VideoChannelClaim {
                    state: Arc::clone(self),
                    id: id.clone(),
                })
            }
            _ => Err(VideoClaimError::NotFound),
        }
    }

    /// Registra el cierre de una sesión interrumpida que se recupera. `None` si
    /// hay otra sesión activa o si esta ya se está cerrando.
    pub(crate) fn begin_recovery(self: &Arc<Self>, id: &SessionId) -> Option<ClosingGuard> {
        let mut sessions = self.live_sessions();
        if sessions.active.is_some() || sessions.closing.iter().any(|s| s.id == *id) {
            return None;
        }
        let session = ClosingSession {
            id: id.clone(),
            progress: Arc::default(),
            awaiting_video: false,
        };
        let guard = ClosingGuard::of(self, &session);
        sessions.closing.push(session);
        Some(guard)
    }

    /// Marca la sesión activa como en vaciado.
    pub(crate) fn mark_session_draining(&self) {
        if let Some(session) = self.live_sessions().active.as_mut() {
            session.phase = SessionPhase::Draining;
        }
    }

    /// Fase de la sesión en vivo. Sin sesión activa sigue en vaciado mientras
    /// quede algún cierre.
    pub fn session_phase(&self) -> SessionPhase {
        let sessions = self.live_sessions();
        match &sessions.active {
            Some(session) => session.phase,
            None if sessions.closing.is_empty() => SessionPhase::Idle,
            None => SessionPhase::Draining,
        }
    }

    /// Progreso de la sesión activa y de los cierres: cambia con cada segmento
    /// completado, con cada bloque de audio emitido y con el avance de cada video
    /// que se prepara. `None` si no hay ninguno.
    pub fn session_progress(&self) -> Option<u64> {
        let sessions = self.live_sessions();
        let active = sessions.active.iter().map(|session| &session.progress);
        let closing = sessions.closing.iter().map(|session| &session.progress);
        active
            .chain(closing)
            .map(|progress| progress.load(Ordering::Relaxed))
            .reduce(|total, progress| total + progress)
    }

    /// Pide a la sesión activa, si la hay, que se detenga y vacíe.
    pub fn request_session_stop(&self) {
        if let Some(session) = &self.live_sessions().active {
            session.stop.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_router_with_state;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use super::{contract_state as state, TEST_PORT as PORT};

    /// Envía una petición al router completo y devuelve estado, cabeceras y cuerpo JSON.
    async fn send(
        state: &Arc<DaemonState>,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, axum::http::HeaderMap, serde_json::Value) {
        let mut builder = axum::http::Request::builder().uri(uri).method(method);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let response = build_router_with_state(state.clone())
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let response_headers = response.headers().clone();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, response_headers, body)
    }

    fn valid_headers(state: &DaemonState) -> Vec<(String, String)> {
        vec![
            ("host".into(), format!("127.0.0.1:{PORT}")),
            ("origin".into(), format!("http://127.0.0.1:{PORT}")),
            (TOKEN_HEADER.into(), state.graphic_token().as_str().into()),
        ]
    }

    async fn send_with(
        state: &Arc<DaemonState>,
        method: Method,
        headers: Vec<(String, String)>,
    ) -> (StatusCode, axum::http::HeaderMap, serde_json::Value) {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        send(state, method, "/app/api/voices", &pairs).await
    }

    fn assert_unauthorized(result: &(StatusCode, axum::http::HeaderMap, serde_json::Value)) {
        assert_eq!(result.0, StatusCode::FORBIDDEN, "{}", result.2);
        assert_eq!(result.2["reason"], "unauthorized");
    }

    fn assert_no_cors(headers: &axum::http::HeaderMap) {
        assert!(
            headers
                .keys()
                .all(|name| !name.as_str().starts_with("access-control-")),
            "la respuesta no debe llevar cabeceras CORS: {headers:?}"
        );
    }

    #[test]
    fn token_is_64_hex_chars_and_differs_per_generation() {
        let first = GraphicToken::generate().unwrap();
        let second = GraphicToken::generate().unwrap();
        assert_eq!(first.as_str().len(), 64);
        assert!(first.as_str().bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(first.as_str(), second.as_str());
    }

    #[test]
    fn constant_time_eq_matches_only_equal_slices() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }

    /// CA-20: origen exacto y token válidos pasan, en lectura y en escritura.
    #[tokio::test]
    async fn exact_origin_and_token_are_accepted() {
        let (_dir, state) = state();
        let get = send_with(&state, Method::GET, valid_headers(&state)).await;
        assert_eq!(get.0, StatusCode::OK, "{}", get.2);
        assert!(get.2["voices"].is_array());
        assert_no_cors(&get.1);
        // Sin cuerpo ni nombre la petición llega al handler y este la rechaza
        // por su nombre de voz, no por autorización.
        let post = send_with(&state, Method::POST, valid_headers(&state)).await;
        assert_eq!(post.0, StatusCode::BAD_REQUEST, "{}", post.2);
        assert_eq!(post.2["reason"], "invalid_voice_name");
        assert_no_cors(&post.1);
    }

    #[tokio::test]
    async fn foreign_origin_is_rejected() {
        let (_dir, state) = state();
        let mut headers = valid_headers(&state);
        headers[1].1 = "https://evil.example".into();
        let result = send_with(&state, Method::GET, headers).await;
        assert_unauthorized(&result);
        assert_no_cors(&result.1);
    }

    #[tokio::test]
    async fn origin_with_another_port_is_rejected() {
        let (_dir, state) = state();
        let mut headers = valid_headers(&state);
        headers[1].1 = format!("http://127.0.0.1:{}", PORT + 1);
        assert_unauthorized(&send_with(&state, Method::GET, headers).await);
    }

    #[tokio::test]
    async fn missing_token_is_rejected() {
        let (_dir, state) = state();
        let mut headers = valid_headers(&state);
        headers.pop();
        let result = send_with(&state, Method::GET, headers).await;
        assert_unauthorized(&result);
        assert_no_cors(&result.1);
    }

    #[tokio::test]
    async fn wrong_token_is_rejected() {
        let (_dir, state) = state();
        let mut headers = valid_headers(&state);
        headers[2].1 = "0".repeat(64);
        assert_unauthorized(&send_with(&state, Method::GET, headers).await);
    }

    #[tokio::test]
    async fn foreign_host_is_rejected() {
        let (_dir, state) = state();
        for host in ["evil.example:8765", "localhost:8765", "127.0.0.1:9999"] {
            let mut headers = valid_headers(&state);
            headers[0].1 = host.into();
            assert_unauthorized(&send_with(&state, Method::GET, headers).await);
        }
    }

    #[tokio::test]
    async fn state_changing_request_without_origin_is_rejected() {
        let (_dir, state) = state();
        let mut headers = valid_headers(&state);
        headers.remove(1);
        assert_unauthorized(&send_with(&state, Method::POST, headers.clone()).await);
        // La lectura sin Origin sí se admite: la navegación del mismo origen
        // no siempre lo envía.
        let get = send_with(&state, Method::GET, headers).await;
        assert_eq!(get.0, StatusCode::OK, "{}", get.2);
    }

    #[tokio::test]
    async fn unknown_api_path_requires_authorization() {
        let (_dir, state) = state();
        let anonymous = send(&state, Method::GET, "/app/api/nope", &[]).await;
        assert_unauthorized(&anonymous);
        let pairs = valid_headers(&state);
        let pairs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let known = send(&state, Method::GET, "/app/api/nope", &pairs).await;
        assert_eq!(known.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn port_not_published_rejects_everything() {
        let (_dir, state) = state();
        state.set_graphic_port(0);
        let headers = vec![
            ("host".to_string(), "127.0.0.1:0".to_string()),
            ("origin".to_string(), "http://127.0.0.1:0".to_string()),
            (
                TOKEN_HEADER.to_string(),
                state.graphic_token().as_str().into(),
            ),
        ];
        assert_unauthorized(&send_with(&state, Method::GET, headers).await);
    }

    /// Las rutas de la CLI siguen rechazando cualquier `Origin`, también con
    /// credenciales gráficas válidas.
    #[tokio::test]
    async fn cli_routes_keep_rejecting_origin() {
        let (_dir, state) = state();
        let headers = valid_headers(&state);
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let (status, _, body) = send(&state, Method::GET, "/health", &pairs).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["reason"], "request_origin_rejected");
    }
}
