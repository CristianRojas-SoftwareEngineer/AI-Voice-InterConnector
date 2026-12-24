// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Canal de audio y control de la sesión en vivo: `GET /app/ws/session`.
//!
//! Es un WebSocket sin el middleware de token de `/app/api`, porque el
//! navegador no puede poner cabeceras propias en un WebSocket. El saludo valida
//! el `Host` y el `Origin` exactos y el primer mensaje, `session.start`, lleva
//! el token. Hasta que ese mensaje llega, cualquier otro se rechaza con
//! `unauthorized`, y si no llega a tiempo se cierra la conexión.
//!
//! La sesión (`LiveSession`) bloquea, así que vive en un hilo dedicado que recibe
//! órdenes por un canal acotado: el hilo de red nunca la invoca. Lo que la
//! sesión produce sale por un canal sin límite hacia la tarea que escribe en el
//! socket, de modo que el hilo de la sesión nunca espera al navegador. Si el
//! socket se corta sin `session.stop`, se detiene igual: se vacía la salida
//! pendiente, se libera la reserva de los motores y la sesión pasa a cierre, que
//! prepara su video definitivo y la finaliza.

use std::sync::Arc;

use avi_core::{DenoiseModel, VadModel, VoiceSelection};
use avi_session::events::{
    check_version, AudioIn, AudioOut, ClientMessage, InputLanguage, JsonMessage, OutputMode,
    ServerMessage, TakeAction, PROTOCOL_VERSION,
};
use avi_session::live::{LiveSession, SessionConfig, SessionEnd, SessionSink};
use avi_session::pipeline::SessionEngines;
use avi_store::{SessionId, SessionMeta, SessionStatus, VoiceName};
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, Notify};

use crate::reservation::SessionLease;
use crate::DaemonState;

use super::ActiveSessionGuard;

/// Órdenes pendientes que admite el hilo de la sesión antes de frenar la
/// lectura del socket.
const COMMAND_QUEUE: usize = 256;

/// Tipo de video con el que se crea la sesión mientras el canal de video no
/// informa el definitivo.
const DEFAULT_VIDEO_MIME: &str = "video/webm";

pub(super) fn router() -> Router<Arc<DaemonState>> {
    Router::new().route("/app/ws/session", get(upgrade))
}

/// Saludo: valida `Host` y `Origin` antes de aceptar el WebSocket. El `Origin`
/// es obligatorio porque todo navegador lo envía.
async fn upgrade(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    super::validated_upgrade(state, &headers, ws, serve)
}

/// Mensaje de error del catálogo con su motivo.
pub(super) struct Failure {
    pub(super) reason: &'static str,
    pub(super) message: String,
}

impl Failure {
    pub(super) fn into_message(self) -> ServerMessage {
        ServerMessage::Error {
            reason: self.reason.to_string(),
            message: self.message,
        }
    }
}

/// Parámetros de `session.start`.
struct StartParams {
    input_language: InputLanguage,
    voice: String,
    mode: OutputMode,
    sample_rate: u32,
}

/// Cómo termina el saludo sin sesión.
enum HandshakeEnd {
    /// El cliente cerró, el plazo venció o el socket falló: se cierra sin más.
    Closed,
    /// El primer mensaje no es válido: se informa y se cierra.
    Rejected(Failure),
}

/// Espera el primer mensaje y lo valida: debe ser `session.start` con el token
/// de este proceso y la versión 1.
async fn handshake(
    state: &DaemonState,
    socket: &mut WebSocket,
) -> Result<StartParams, HandshakeEnd> {
    let deadline = tokio::time::Instant::now() + state.session_handshake_timeout;
    let text = loop {
        match tokio::time::timeout_at(deadline, socket.recv()).await {
            Err(_) | Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => {
                return Err(HandshakeEnd::Closed)
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            Ok(Some(Ok(Message::Binary(_)))) => {
                return Err(HandshakeEnd::Rejected(unauthorized()));
            }
            Ok(Some(Ok(Message::Text(text)))) => break text,
        }
    };
    // Sin token válido no se revela nada más: ni la versión ni los campos.
    let value: Value =
        serde_json::from_str(&text).map_err(|_| HandshakeEnd::Rejected(unauthorized()))?;
    let token_valid = value.get("type").and_then(Value::as_str) == Some("session.start")
        && value
            .get("token")
            .and_then(Value::as_str)
            .is_some_and(|token| super::token_valid(state, token));
    if !token_valid {
        return Err(HandshakeEnd::Rejected(unauthorized()));
    }
    let Some(version) = value.get("v").and_then(Value::as_u64) else {
        return Err(HandshakeEnd::Rejected(Failure {
            reason: "invalid_frame",
            message: "El mensaje session.start no declara la versión del protocolo.".into(),
        }));
    };
    if let Err(e) = check_version(u32::try_from(version).unwrap_or(u32::MAX)) {
        return Err(HandshakeEnd::Rejected(Failure {
            reason: "unsupported_version",
            message: e.to_string(),
        }));
    }
    match ClientMessage::decode(&text) {
        Ok(ClientMessage::SessionStart {
            input_language,
            voice,
            mode,
            sample_rate,
            ..
        }) => Ok(StartParams {
            input_language,
            voice,
            mode,
            sample_rate,
        }),
        Ok(_) => unreachable!("el tipo ya se comprobó como session.start"),
        Err(e) => Err(HandshakeEnd::Rejected(Failure {
            reason: "invalid_frame",
            message: e.to_string(),
        })),
    }
}

fn unauthorized() -> Failure {
    Failure {
        reason: "unauthorized",
        message: "El primer mensaje debe ser session.start con un token válido.".into(),
    }
}

/// Lo que se escribe en el socket, en orden.
enum Outgoing {
    Text(String),
    Binary(Vec<u8>),
    /// Último elemento: se envía el cierre y termina la escritura.
    Close,
}

/// Destino de la sesión: serializa a una cola sin límite que vacía la tarea de
/// escritura, así que nunca bloquea al hilo de la sesión.
struct ChannelSink(mpsc::UnboundedSender<Outgoing>);

impl SessionSink for ChannelSink {
    fn message(&self, message: ServerMessage) {
        self.0.send(Outgoing::Text(message.encode())).ok();
    }

    fn audio(&self, block: AudioOut) {
        self.0.send(Outgoing::Binary(block.encode())).ok();
    }
}

/// Escribe en el socket lo que llega a la cola. Si el socket falla sigue
/// vaciando la cola para que la sesión pueda terminar.
async fn write_loop(
    mut socket: SplitSink<WebSocket, Message>,
    mut queue: mpsc::UnboundedReceiver<Outgoing>,
) {
    let mut open = true;
    while let Some(outgoing) = queue.recv().await {
        let (message, last) = match outgoing {
            Outgoing::Text(text) => (Message::Text(text), false),
            Outgoing::Binary(bytes) => (Message::Binary(bytes), false),
            Outgoing::Close => (Message::Close(None), true),
        };
        if open && socket.send(message).await.is_err() {
            open = false;
        }
        if last {
            break;
        }
    }
}

/// Orden para el hilo de la sesión.
enum Command {
    Audio {
        seq: u32,
        first_sample: u64,
        pcm: Vec<i16>,
    },
    Mode(OutputMode),
    Take(TakeAction),
    Played {
        segment_id: u32,
        input_sample: u64,
    },
    /// Detiene la sesión y responde con su resultado.
    Stop(oneshot::Sender<anyhow::Result<SessionEnd>>),
}

/// Sesión arrancada: cómo hablarle y cómo pedirle que pare desde el daemon.
struct Running {
    commands: mpsc::Sender<Command>,
    stop_requested: Arc<Notify>,
}

/// Registro de la sesión y reserva de los motores, que terminan con su audio: la
/// sesión pasa a cierre y los motores quedan libres.
struct Registration {
    active: ActiveSessionGuard,
    lease: SessionLease,
}

async fn serve(state: Arc<DaemonState>, mut socket: WebSocket) {
    let params = match handshake(&state, &mut socket).await {
        Ok(params) => params,
        Err(end) => {
            if let HandshakeEnd::Rejected(failure) = end {
                socket
                    .send(Message::Text(failure.into_message().encode()))
                    .await
                    .ok();
            }
            socket.send(Message::Close(None)).await.ok();
            return;
        }
    };
    let (socket_sink, mut incoming) = socket.split();
    let (out_tx, out_rx) = mpsc::unbounded_channel();
    let writer = tokio::spawn(write_loop(socket_sink, out_rx));
    let sink: Arc<dyn SessionSink> = Arc::new(ChannelSink(out_tx.clone()));

    let started = {
        let state = state.clone();
        let sink = sink.clone();
        tokio::task::spawn_blocking(move || start_session(&state, params, sink)).await
    };
    let running = match started {
        Ok(Ok(running)) => running,
        Ok(Err(failure)) => {
            sink.message(failure.into_message());
            finish(out_tx, writer).await;
            return;
        }
        Err(e) => {
            sink.message(
                Failure {
                    reason: "daemon_error",
                    message: format!("El arranque de la sesión falló: {e}"),
                }
                .into_message(),
            );
            finish(out_tx, writer).await;
            return;
        }
    };

    loop {
        tokio::select! {
            message = incoming.next() => match message {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Binary(bytes))) => match AudioIn::decode(&bytes) {
                    Ok(frame) => {
                        let command = Command::Audio {
                            seq: frame.seq,
                            first_sample: frame.first_sample,
                            pcm: frame.pcm,
                        };
                        if running.commands.send(command).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        sink.message(invalid_frame(e.to_string()).into_message());
                        break;
                    }
                },
                Some(Ok(Message::Text(text))) => match ClientMessage::decode(&text) {
                    Ok(ClientMessage::SessionStart { .. }) => {
                        sink.message(
                            invalid_frame("La sesión ya está iniciada.".into()).into_message(),
                        );
                        break;
                    }
                    Ok(ClientMessage::SessionStop {}) => break,
                    Ok(message) => {
                        let command = match message {
                            ClientMessage::ModeRequest { mode } => Command::Mode(mode),
                            ClientMessage::TakeMark { action } => Command::Take(action),
                            ClientMessage::OutputPlayed { segment_id, input_sample } => {
                                Command::Played { segment_id, input_sample }
                            }
                            ClientMessage::SessionStart { .. } | ClientMessage::SessionStop {} => {
                                unreachable!("ya se atendieron arriba")
                            }
                        };
                        if running.commands.send(command).await.is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        sink.message(invalid_frame(e.to_string()).into_message());
                        break;
                    }
                },
            },
            // Parada ordenada pedida por el daemon.
            () = running.stop_requested.notified() => break,
            // El hilo de la sesión terminó por su cuenta (fallo del almacén).
            () = running.commands.closed() => break,
        }
    }

    // Cualquier salida del bucle detiene la sesión: vacía, libera y cierra.
    state.mark_session_draining();
    let (reply_tx, reply_rx) = oneshot::channel();
    if running.commands.send(Command::Stop(reply_tx)).await.is_ok() {
        if let Ok(Err(e)) = reply_rx.await {
            sink.message(
                Failure {
                    reason: "daemon_error",
                    message: format!("No se pudo finalizar la sesión: {e}"),
                }
                .into_message(),
            );
        }
    }
    finish(out_tx, writer).await;
}

pub(super) fn invalid_frame(message: String) -> Failure {
    Failure {
        reason: "invalid_frame",
        message,
    }
}

/// Cierra el socket tras lo ya encolado y espera a que se escriba.
async fn finish(out_tx: mpsc::UnboundedSender<Outgoing>, writer: tokio::task::JoinHandle<()>) {
    out_tx.send(Outgoing::Close).ok();
    writer.await.ok();
}

/// Comprueba lo que la sesión necesita, toma la reserva de los motores, crea la
/// sesión en el almacén y arranca el hilo que la atiende. Corre en un hilo de
/// bloqueo: carga el detector y crea archivos.
fn start_session(
    state: &Arc<DaemonState>,
    params: StartParams,
    sink: Arc<dyn SessionSink>,
) -> Result<Running, Failure> {
    if state.session_doubles.is_none() {
        if let Some(failure) = native_unsupported() {
            return Err(failure);
        }
        if !state
            .model_store
            .is_provisioned(avi_shared::paths::SILERO_VAD_MODEL)
        {
            return Err(Failure {
                reason: "model_missing",
                message: "Falta el modelo de detección de voz; ejecuta setup.".into(),
            });
        }
    }
    let voice = VoiceName::parse(&params.voice).map_err(|e| Failure {
        reason: "invalid_voice_name",
        message: e.to_string(),
    })?;
    match state.voice_store.exists(&voice) {
        Ok(true) => {}
        Ok(false) => {
            return Err(Failure {
                reason: "voice_not_found",
                message: format!("La voz '{voice}' no existe."),
            })
        }
        Err(e) => {
            return Err(Failure {
                reason: "daemon_error",
                message: format!("No se pudo consultar el almacén de voces: {e}"),
            })
        }
    }
    // La huella identifica la voz de esta sesión para las versiones
    // posteriores; un error de lectura impide crear la carpeta.
    let voice_sha256 = state
        .voice_store
        .voice_fingerprint(voice.as_str())
        .map_err(|e| Failure {
            reason: "daemon_error",
            message: format!("No se pudo leer la referencia de la voz: {e}"),
        })?;
    let id = SessionId::generate().map_err(|e| Failure {
        reason: "daemon_error",
        message: e.to_string(),
    })?;
    let lease = state.session_lease(id.to_string()).map_err(|_| Failure {
        reason: "engines_reserved",
        message: "Los motores están reservados por otra operación; reintenta cuando termine."
            .into(),
    })?;
    let SessionModels {
        engines,
        denoise,
        vad,
    } = session_models(state)?;

    let writer = state
        .session_store
        .create(SessionMeta {
            id: id.clone(),
            input_language: params.input_language.code().to_string(),
            voice: voice.to_string(),
            voice_sha256,
            status: SessionStatus::Recording,
            sample_rate: params.sample_rate,
            video_mime: DEFAULT_VIDEO_MIME.to_string(),
            created_at: chrono::Utc::now().to_rfc3339(),
            keep: false,
            versions: Vec::new(),
        })
        .map_err(|e| Failure {
            reason: "daemon_error",
            message: format!("No se pudo crear la sesión: {e}"),
        })?;
    let live = LiveSession::start(
        SessionConfig {
            input_language: params.input_language,
            voice: VoiceSelection {
                name: voice.to_string(),
                reference: None,
            },
            native_sample_rate: params.sample_rate,
            initial_mode: params.mode,
        },
        engines,
        denoise,
        vad,
        writer,
        sink.clone(),
    )
    .map_err(|e| {
        // La sesión no llegó a grabar nada: no deja carpeta a medias.
        if let Err(remove) = state.session_store.remove(&id) {
            eprintln!("aviso: no se pudo descartar la sesión {id} que no arrancó: {remove}");
        }
        Failure {
            reason: "daemon_error",
            message: format!("No se pudo arrancar la sesión: {e}"),
        }
    })?;

    let stop_requested = Arc::new(Notify::new());
    let registration = Registration {
        active: state.register_session(id.clone(), live.progress_counter(), stop_requested.clone()),
        lease,
    };
    let (commands, receiver) = mpsc::channel(COMMAND_QUEUE);
    sink.message(ServerMessage::SessionReady {
        session_id: id.to_string(),
        v: PROTOCOL_VERSION,
    });
    let worker_sink = sink;
    std::thread::Builder::new()
        .name("avi-live-session".into())
        .spawn(move || run_worker(live, registration, receiver, worker_sink))
        .map_err(|e| Failure {
            reason: "daemon_error",
            message: format!("No se pudo crear el hilo de la sesión: {e}"),
        })?;
    Ok(Running {
        commands,
        stop_requested,
    })
}

/// Hilo de la sesión: aplica las órdenes en el orden en que llegan. Al recibir
/// `Stop`, o si el canal se cierra o la sesión falla, la detiene, la pasa a cierre
/// y suelta la reserva antes de responder.
fn run_worker(
    mut live: LiveSession,
    registration: Registration,
    mut commands: mpsc::Receiver<Command>,
    sink: Arc<dyn SessionSink>,
) {
    let mut reply = None;
    while let Some(command) = commands.blocking_recv() {
        let result = match command {
            Command::Audio {
                seq,
                first_sample,
                pcm,
            } => live.push_audio(seq, first_sample, &pcm),
            Command::Mode(mode) => live.request_mode(mode),
            Command::Take(action) => {
                // Una marca incoherente se rechaza sin tumbar la sesión.
                if let Err(e) = live.mark_take(action) {
                    sink.message(ServerMessage::Error {
                        reason: "usage_error".into(),
                        message: e.to_string(),
                    });
                }
                Ok(())
            }
            Command::Played {
                segment_id,
                input_sample,
            } => {
                live.output_played(segment_id, input_sample);
                Ok(())
            }
            Command::Stop(sender) => {
                reply = Some(sender);
                break;
            }
        };
        if let Err(e) = result {
            sink.message(ServerMessage::Error {
                reason: "daemon_error".into(),
                message: e.to_string(),
            });
            break;
        }
    }
    let end = live.stop();
    // La sesión deja de ser la activa antes de liberar los motores, para que otra
    // pueda ocupar su lugar. Si el audio no terminó bien quedó recuperable, y su
    // cierre se hace al recuperarla.
    let Registration { active, lease } = registration;
    if end.is_ok() {
        active.begin_closing();
    } else {
        drop(active);
    }
    drop(lease);
    match reply {
        Some(sender) => {
            sender.send(end).ok();
        }
        None => {
            if let Err(e) = end {
                eprintln!("aviso: no se pudo finalizar la sesión en vivo: {e}");
            }
        }
    }
}

/// Motivo por el que este binario no puede alojar sesiones: sin limpieza, sin
/// transcripción o sin traducción nativas no hay con qué procesar el audio.
#[cfg(not(feature = "native-denoise"))]
fn native_unsupported() -> Option<Failure> {
    Some(Failure {
        reason: "denoise_unsupported",
        message:
            "Este binario se compiló sin soporte de limpieza de ruido (feature 'native-denoise')."
                .into(),
    })
}

#[cfg(all(feature = "native-denoise", not(feature = "native-stt")))]
fn native_unsupported() -> Option<Failure> {
    Some(Failure {
        reason: "stt_unsupported",
        message: "Este binario se compiló sin soporte de transcripción (feature 'native-stt')."
            .into(),
    })
}

#[cfg(all(feature = "native-stt", not(feature = "native-translation")))]
fn native_unsupported() -> Option<Failure> {
    Some(Failure {
        reason: "translation_unsupported",
        message:
            "Este binario se compiló sin soporte de traducción (feature 'native-translation')."
                .into(),
    })
}

#[cfg(all(feature = "native-stt", feature = "native-translation"))]
fn native_unsupported() -> Option<Failure> {
    None
}

/// Motores, limpiador y detector de una sesión en vivo.
#[derive(Clone)]
pub(crate) struct SessionModels {
    pub(crate) engines: SessionEngines,
    pub(crate) denoise: Arc<dyn DenoiseModel>,
    pub(crate) vad: Arc<dyn VadModel>,
}

/// Modelos de la sesión: los inyectados por las pruebas o los residentes del
/// daemon con DPDFNet y Silero.
fn session_models(state: &Arc<DaemonState>) -> Result<SessionModels, Failure> {
    match &state.session_doubles {
        Some(doubles) => Ok(doubles.clone()),
        None => native_models(state),
    }
}

#[cfg(all(feature = "native-stt", feature = "native-translation"))]
fn native_models(state: &Arc<DaemonState>) -> Result<SessionModels, Failure> {
    // Comprueba también que el modelo de limpieza está íntegro: sin él la sesión
    // no empieza.
    let denoise = denoise::models::resolve_model().map_err(|e| Failure {
        reason: e.reason(),
        message: format!("{e} Repite la descarga con setup."),
    })?;
    let dir = state
        .model_store
        .model_dir(avi_shared::paths::SILERO_VAD_MODEL);
    let vad = avi_stt::SileroVadModel::new(dir.join(avi_shared::paths::SILERO_VAD_MODEL_FILE))
        .map_err(|e| Failure {
            reason: "daemon_error",
            message: format!("No se pudo cargar el modelo de detección de voz: {e}"),
        })?;
    Ok(SessionModels {
        engines: state.session_engines(),
        denoise: Arc::new(denoise),
        vad: Arc::new(vad),
    })
}

/// Sin las dos features nativas `start_session` ya devolvió el motivo de
/// soporte antes de llegar aquí.
#[cfg(not(all(feature = "native-stt", feature = "native-translation")))]
fn native_models(_state: &Arc<DaemonState>) -> Result<SessionModels, Failure> {
    Err(Failure {
        reason: "daemon_error",
        message: "Este binario no incluye los motores nativos de la sesión.".into(),
    })
}
