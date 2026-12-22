// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

use axum::{
    body::Body,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio::sync::Mutex;

mod app;
#[cfg(feature = "app")]
mod assets;
#[cfg(feature = "native-denoise")]
mod denoise_adapter;
#[cfg(feature = "native-stt")]
mod engines;
pub mod registry;
pub mod reservation;
pub mod spawn;
#[cfg(feature = "native-denoise")]
use denoise_adapter::{DenoiseGate, GateBegin, DENOISE_QUEUE_TIMEOUT};
/// Familia de los logs por arranque del daemon (`daemon_<pid>_<ms>.log`).
pub const DAEMON_LOG_FAMILY: &str = "daemon";
use avi_core::json_emitter;
use avi_store::{ModelStore, SessionStore, SpeechStore, VoiceName, VoiceStore};
#[cfg(feature = "native-stt")]
use avi_stt::ParakeetEngine;
#[cfg(feature = "native-translation")]
use avi_translation::Ct2TranslationEngine;
use avi_tts::{GenerationOptions, Qwen3TtsEngine, VoiceProfile};
pub use spawn::{kill_tree_by_pid, pid_alive, spawn_background, wait_for_pid_death};
// `Engine` trait requerido por el API no-deprecation de base64 0.22
// (el motor interno del daemon usa el alfabeto STANDARD, idéntico al `encode`/`decode`
// libres, por compatibilidad con el cliente raíz del CLI).
use base64::Engine;

/// Estado de pre-calentamiento (warmup) del motor TTS. Desacoplado del readiness:
/// el daemon sirve en cuanto enlaza; `warm` refleja el warmup en curso o el
/// resultado de la última síntesis completada (testigo o petición). Transiciones:
/// un warmup pasa a `Warming` y termina en `Warm` (éxito) o `Failed(causa)` (fallo,
/// que degrada pero no derriba el daemon: la primera petición paga cold-start);
/// cualquier síntesis correcta posterior devuelve el estado a `Warm`.
pub enum WarmState {
    Warming,
    Warm,
    Failed(String),
}

impl WarmState {
    /// Etiqueta pública para el campo `warm` de `/health`.
    fn label(&self) -> &'static str {
        match self {
            WarmState::Warming => "warming",
            WarmState::Warm => "warm",
            WarmState::Failed(_) => "warm_failed",
        }
    }

    /// Causa del fallo de warmup, si aplica (mapea al campo `warm_error`).
    fn error(&self) -> Option<String> {
        match self {
            WarmState::Failed(e) => Some(e.clone()),
            _ => None,
        }
    }
}

/// Estado compartido del daemon. El servidor solo lo construye mediante el
/// constructor que comprueba modelos y carga motores; el harness de contrato
/// puede ensamblarlo sin inferencia para comprobar respuestas previas a ella.
pub struct DaemonState {
    /// Lock de serialización de síntesis (una a la vez)
    pub synthesis_lock: Mutex<()>,
    pub voice_store: VoiceStore,
    pub speech_store: SpeechStore,
    /// Almacén de modelos, anclado una sola vez al arrancar: los handlers lo
    /// consultan sin volver a resolver la raíz de modelos.
    pub model_store: ModelStore,
    /// Motor TTS nativo (Qwen3-TTS), con ciclo de vida persistente entre peticiones.
    pub tts_engine: Qwen3TtsEngine,
    /// Motor STT nativo (Parakeet TDT v3 int8 vía ort). Parakeet no necesita
    /// chunking VAD: su RTF (~0.11 en audio largo) es lineal y no degrada con
    /// la duración, por lo que `transcribe_handler` transcribe de una sola vez.
    /// Los motores de inferencia están presentes juntos en producción y ausentes
    /// juntos en los estados usados para probar validaciones sin inferencia.
    #[cfg(any(feature = "native-stt", feature = "native-translation"))]
    inference_engines: Option<InferenceEngines>,
    /// Estado de warmup del motor TTS, con interior mutability seguro entre hilos:
    /// el warmup corre en un `spawn_blocking` de segundo plano y actualiza este
    /// campo; `/health` lo lee. Inicializa en `Warming`.
    pub warm: std::sync::RwLock<WarmState>,
    /// Señal de cierre compartida: `shutdown_handler` notifica y `run_daemon_server`
    /// la observa para el graceful shutdown. Evita `process::exit` dentro del
    /// runtime tokio de `axum::serve`, que no termina fiablemente el proceso en
    /// Windows. Al cerrar de forma natural se
    /// ejecutan los `Drop` (matando al `Qwen3TtsResident` y `qwen_tts.exe`).
    pub shutdown_notify: Arc<tokio::sync::Notify>,
    /// Registro en disco del daemon y de su residente: el daemon es el único
    /// escritor de `daemon.pid`. Se ancla en la raíz de datos vigente.
    pub registry: Arc<registry::DaemonRegistry>,
    /// Quién tiene reservados los motores: operaciones de la CLI, una sesión en
    /// vivo o una generación de videos. Se toma mediante las guardas de
    /// `reservation`.
    engine_reservation: std::sync::Mutex<reservation::EngineReservation>,
    /// Token impredecible de este proceso que exigen las rutas gráficas.
    graphic_token: app::GraphicToken,
    /// Puerto en el que escucha el servicio, que fija el `Host` y el `Origin`
    /// exactos de la interfaz gráfica. Vale 0 hasta que el servidor lo publica;
    /// mientras tanto las rutas gráficas rechazan toda petición.
    graphic_port: std::sync::atomic::AtomicU16,
    /// Almacén de las sesiones en vivo.
    session_store: SessionStore,
    /// Sesión en vivo activa, si la hay.
    active_session: std::sync::Mutex<Option<app::ActiveSession>>,
    /// Plazo del primer mensaje del canal de audio y control.
    session_handshake_timeout: std::time::Duration,
    /// Tiempo máximo sin progreso que la parada ordenada espera a que la sesión
    /// en vivo se vacíe antes de apagar el daemon.
    session_drain_stall_cap: std::time::Duration,
    /// Motores y detector inyectados por las pruebas de contrato; en
    /// producción es `None` y la sesión usa los motores residentes.
    session_doubles: Option<SessionDoubles>,
    /// Motores, detector y ruta de FFmpeg de la exportación, solo en pruebas.
    generation_doubles: Option<GenerationDoubles>,
    /// Servicio de generación: posee la cola y la reserva de sus trabajos.
    pub generation: Arc<app::review::GenerationService>,
    /// Admisión del preprocesamiento DPDFNet: una inferencia activa y a lo
    /// sumo una solicitud esperando 30 s. Solo existe con `native-denoise`.
    #[cfg(feature = "native-denoise")]
    denoise_gate: Arc<DenoiseGate>,
}

/// Motores y detector de actividad vocal que sustituyen a los residentes en una
/// sesión en vivo. Solo los inyectan las pruebas de contrato.
struct SessionDoubles {
    engines: avi_session::pipeline::SessionEngines,
    vad: Arc<dyn avi_core::VadModel>,
}

/// Motores, detector y `ffmpeg` que sustituyen a los nativos solo en las
/// pruebas de generación.
pub(crate) struct GenerationDoubles {
    engines: avi_session::pipeline::SessionEngines,
    vad: Arc<dyn avi_core::VadModel>,
    ffmpeg: PathBuf,
}

#[derive(Debug)]
struct MissingModel(&'static str);

impl std::fmt::Display for MissingModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Se nombra el modelo por su función, sin el identificador interno.
        let name = self.0;
        let pair = if name.ends_with("-es-en") {
            Some("es → en")
        } else if name.ends_with("-en-es") {
            Some("en → es")
        } else {
            None
        };
        if let Some(pair) = pair {
            write!(f, "Falta el modelo de traducción {pair}.")
        } else if name.starts_with("parakeet") {
            write!(f, "Falta el modelo de transcripción.")
        } else if name.starts_with("qwen3-tts") {
            write!(f, "Falta el modelo de síntesis.")
        } else {
            write!(f, "Falta el modelo {name}.")
        }
    }
}

impl std::error::Error for MissingModel {}

/// Primer modelo fijado y no provisionado que el arranque exige. Los pines
/// `startup_optional` no cuentan: sus operaciones fallan si faltan y el resto
/// del servicio sigue disponible.
fn first_missing_required_model(model_store: &ModelStore) -> Option<&'static str> {
    avi_shared::paths::MODEL_REVISIONS
        .iter()
        .filter(|pin| !pin.startup_optional)
        .find(|pin| !model_store.is_provisioned(pin.name))
        .map(|pin| pin.name)
}

#[cfg(any(feature = "native-stt", feature = "native-translation"))]
struct InferenceEngines {
    #[cfg(feature = "native-stt")]
    stt_engine: ParakeetEngine,
    /// Modelo de detección de voz para recortar el silencio inicial, si el
    /// modelo está provisionado; sin él los caminos de archivo completo
    /// conservan el audio tal cual.
    #[cfg(feature = "native-stt")]
    vad_model: Option<Arc<dyn avi_core::VadModel>>,
    #[cfg(feature = "native-translation")]
    ct2_engines: [Ct2TranslationEngine; 2],
}

struct DaemonEngines {
    tts_engine: Qwen3TtsEngine,
    registry: Arc<registry::DaemonRegistry>,
    #[cfg(any(feature = "native-stt", feature = "native-translation"))]
    inference_engines: Option<InferenceEngines>,
}

impl DaemonState {
    /// Constructor de producción: exige los modelos antes de publicar el daemon.
    pub fn new() -> anyhow::Result<Self> {
        Self::with_stores(VoiceStore::new()?, SpeechStore::new()?)
    }

    /// Constructor de producción con almacenes anclados: carga todos los motores
    /// antes de crear un estado que pueda llegar al servidor.
    pub fn with_stores(voice_store: VoiceStore, speech_store: SpeechStore) -> anyhow::Result<Self> {
        let model_store = ModelStore::new()?;
        let engines = Self::load_engines(&model_store)?;
        Self::assemble(
            voice_store,
            speech_store,
            SessionStore::new()?,
            model_store,
            engines,
        )
    }

    /// Carga los motores de producción. Toda ausencia de un modelo fijado exige
    /// ejecutar `setup`, salvo los pines `startup_optional`: sus operaciones
    /// fallan si faltan y el resto del servicio sigue disponible.
    fn load_engines(model_store: &ModelStore) -> anyhow::Result<DaemonEngines> {
        if let Some(name) = first_missing_required_model(model_store) {
            return Err(MissingModel(name).into());
        }
        #[cfg(feature = "native-stt")]
        let vad_model = model_store
            .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
            .and_then(|dir| {
                avi_stt::SileroVadModel::new(dir.join(avi_shared::paths::SILERO_VAD_MODEL_FILE))
                    .ok()
            })
            .map(|model| Arc::new(model) as Arc<dyn avi_core::VadModel>);
        #[cfg(feature = "native-stt")]
        let stt_engine = {
            let stt_dir = model_store.model_dir("parakeet-tdt-v3");
            // El daemon vive hasta cerrar el servidor; carga Parakeet directamente.
            ParakeetEngine::new(&stt_dir).map_err(|e| {
                anyhow::anyhow!("fallo al cargar el modelo STT {}: {e}", stt_dir.display())
            })?
        };
        #[cfg(feature = "native-translation")]
        let load_ct2 = |pair| {
            let dir = model_store.model_dir(&avi_shared::paths::translation_model_name(pair));
            Ct2TranslationEngine::new(&dir).map_err(|e| {
                anyhow::anyhow!(
                    "fallo al cargar el modelo de traducción {}: {e}",
                    dir.display()
                )
            })
        };
        #[cfg(feature = "native-translation")]
        let ct2_engines = [load_ct2("es-en")?, load_ct2("en-es")?];
        let registry = Arc::new(registry::DaemonRegistry::new(avi_shared::paths::data_dir()?));
        let tts_engine = Qwen3TtsEngine::new(Some(registry.clone()))?;
        Ok(DaemonEngines {
            tts_engine,
            registry,
            #[cfg(any(feature = "native-stt", feature = "native-translation"))]
            inference_engines: Some(InferenceEngines {
                #[cfg(feature = "native-stt")]
                stt_engine,
                #[cfg(feature = "native-stt")]
                vad_model,
                #[cfg(feature = "native-translation")]
                ct2_engines,
            }),
        })
    }

    /// Estado de contrato sin motores de inferencia: solo se usa para ejercitar
    /// validaciones, respuestas y eventos emitidos antes de la inferencia.
    /// No se debe pasar a `run_daemon_server`: ese camino construye su propio
    /// estado y exige todos los modelos antes de publicar el servicio.
    #[doc(hidden)]
    pub fn for_contract_tests(
        voice_store: VoiceStore,
        speech_store: SpeechStore,
    ) -> anyhow::Result<Self> {
        let model_store = ModelStore::new()?;
        // El registro de proceso y el almacén de sesiones de contrato son
        // hermanos del directorio de voces, no voces: el directorio de voces
        // solo contiene voces y la purga de incompatibles no debe tocarlos.
        let contract_root = voice_store
            .root()
            .parent()
            .expect("el almacén de voces tiene un directorio padre")
            .to_path_buf();
        let engines = DaemonEngines {
            tts_engine: Qwen3TtsEngine::new(None)?,
            registry: Arc::new(registry::DaemonRegistry::new(
                contract_root.join("contract-daemon"),
            )),
            #[cfg(any(feature = "native-stt", feature = "native-translation"))]
            inference_engines: None,
        };
        let session_store = SessionStore::at(contract_root.join("contract-sessions"));
        Self::assemble(
            voice_store,
            speech_store,
            session_store,
            model_store,
            engines,
        )
    }

    /// Sustituye los motores y el detector de actividad vocal de las sesiones en
    /// vivo por dobles deterministas. Solo para pruebas de contrato.
    #[doc(hidden)]
    pub fn with_session_doubles(
        mut self,
        engines: avi_session::pipeline::SessionEngines,
        vad: Arc<dyn avi_core::VadModel>,
    ) -> Self {
        self.session_doubles = Some(SessionDoubles { engines, vad });
        self
    }

    /// Sustituye los motores, el detector y la ruta de `ffmpeg` de la
    /// exportación por dobles deterministas. Solo para pruebas de contrato.
    #[doc(hidden)]
    pub fn with_generation_doubles(
        mut self,
        engines: avi_session::pipeline::SessionEngines,
        vad: Arc<dyn avi_core::VadModel>,
        ffmpeg: PathBuf,
    ) -> Self {
        self.generation_doubles = Some(GenerationDoubles {
            engines,
            vad,
            ffmpeg,
        });
        self
    }

    /// Cambia el plazo del primer mensaje del canal de audio y control. Solo
    /// para pruebas de contrato.
    #[doc(hidden)]
    pub fn with_session_handshake_timeout(mut self, timeout: std::time::Duration) -> Self {
        self.session_handshake_timeout = timeout;
        self
    }

    /// Cambia el tiempo máximo sin progreso de la parada ordenada. Solo para
    /// pruebas de contrato.
    #[doc(hidden)]
    pub fn with_session_drain_stall_cap(mut self, cap: std::time::Duration) -> Self {
        self.session_drain_stall_cap = cap;
        self
    }

    /// Almacén de las sesiones en vivo. Solo para pruebas de contrato.
    #[doc(hidden)]
    pub fn session_store(&self) -> &SessionStore {
        &self.session_store
    }

    fn assemble(
        voice_store: VoiceStore,
        speech_store: SpeechStore,
        session_store: SessionStore,
        model_store: ModelStore,
        engines: DaemonEngines,
    ) -> anyhow::Result<Self> {
        let generation = Arc::new(
            app::review::GenerationService::new(session_store.clone())
                .map_err(anyhow::Error::msg)?,
        );
        Ok(Self {
            synthesis_lock: Mutex::new(()),
            voice_store,
            speech_store,
            model_store,
            tts_engine: engines.tts_engine,
            #[cfg(any(feature = "native-stt", feature = "native-translation"))]
            inference_engines: engines.inference_engines,
            warm: std::sync::RwLock::new(WarmState::Warming),
            shutdown_notify: Arc::new(tokio::sync::Notify::new()),
            registry: engines.registry,
            engine_reservation: std::sync::Mutex::new(reservation::EngineReservation::Idle),
            graphic_token: app::GraphicToken::generate()?,
            graphic_port: std::sync::atomic::AtomicU16::new(0),
            session_store,
            active_session: std::sync::Mutex::new(None),
            session_handshake_timeout: app::SESSION_HANDSHAKE_TIMEOUT,
            session_drain_stall_cap: app::SESSION_DRAIN_STALL_CAP,
            session_doubles: None,
            generation_doubles: None,
            generation,
            #[cfg(feature = "native-denoise")]
            denoise_gate: DenoiseGate::new(),
        })
    }

    /// Marca el motor como en calentamiento (`Warm`/`Failed` → `Warming`) cuando un
    /// warmup empieza a sintetizar su testigo.
    pub fn set_warming(&self) {
        *self.warm.write().unwrap() = WarmState::Warming;
    }

    /// Marca el motor como caliente tras un warmup o una síntesis correctos.
    pub fn set_warm(&self) {
        *self.warm.write().unwrap() = WarmState::Warm;
    }

    /// Marca el warmup como fallido conservando la causa (`Warming` → `Failed`).
    pub fn set_warm_failed(&self, cause: String) {
        *self.warm.write().unwrap() = WarmState::Failed(cause);
    }

    /// Instantánea del estado de warmup: `(etiqueta, causa-de-fallo opcional)`.
    pub fn warm_snapshot(&self) -> (&'static str, Option<String>) {
        let guard = self.warm.read().unwrap();
        (guard.label(), guard.error())
    }
}

type SharedState = Arc<DaemonState>;

// ─── Helpers internos ───────────────────────────────────────────────────

/// Inserta `schema_version` en un envelope objeto, reutilizado por handlers que
/// devuelven JSON directamente.
///
/// **El protocolo del daemon tiene su propia versión**, `DAEMON_SCHEMA_VERSION`: el
/// emisor compartido de `avi-core` lo comparte con el envelope `--json` de la CLI,
/// pero los dos son contratos independientes y sus versiones se gobiernan por
/// separado. Por eso la versión se pasa explícitamente en vez de leerse de una
/// constante única: subir la de la CLI no puede arrastrar a esta. Un valor que no
/// es objeto JSON es un error de programación y aborta.
fn with_sv(val: Value) -> Value {
    json_emitter::with_schema_version(
        json_emitter::envelope_object(val),
        json_emitter::DAEMON_SCHEMA_VERSION,
    )
}

/// Serializa un evento NDJSON con envelope de schema_version al canal de salida.
/// Best-effort con traza: si el receptor ya no existe, el evento se pierde sin
/// que nada lo delate, así que el motivo del descarte queda escrito. El
/// `SendError` devuelve la línea, así que el evento perdido se imprime entero
/// sin copiarlo antes.
async fn emit_ndjson(tx: &tokio::sync::mpsc::Sender<String>, event: Value) {
    let line = serde_json::to_string(&with_sv(event))
        .expect("un `Value` siempre se serializa: sus claves son cadenas");
    if let Err(e) = tx.send(line).await {
        eprintln!(
            "aviso: evento NDJSON perdido, el canal está cerrado: {}",
            e.0
        );
    }
}

/// Línea NDJSON de un evento `audio`: un fragmento de PCM de 16 bits
/// (little-endian, 24 kHz, mono) en base64.
fn audio_event_line(pcm: &[i16]) -> String {
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let event = json!({
        "event": "audio",
        "pcm_b64": base64::engine::general_purpose::STANDARD.encode(bytes),
    });
    serde_json::to_string(&with_sv(event))
        .expect("un `Value` siempre se serializa: sus claves son cadenas")
}

/// Trabajo bloqueante de síntesis de `/synthesize` y `/dub`: sintetiza en streaming
/// y envía cada fragmento al cliente como un evento `audio`. Devuelve los ms de
/// trabajo puro, tomados dentro del trabajo (ya con el lock), que excluyen la
/// espera en cola. Si el cliente se fue, el envío falla y con él la entrega, lo que
/// cierra la conexión con el motor y cancela la generación. Cuando el motor
/// avisa que arranca o termina de arrancar un residente, solo lo anota en
/// `signal` y despierta a la fase de síntesis, que es quien escribe los
/// eventos: este hilo nunca emite `progress` ni latidos.
fn synthesize_to_events(
    state: &DaemonState,
    tx: &tokio::sync::mpsc::Sender<String>,
    text: &str,
    profile: &VoiceProfile,
    options: &GenerationOptions,
    cancel: &std::sync::atomic::AtomicBool,
    signal: &StepSignal,
) -> anyhow::Result<std::time::Duration> {
    let work_t0 = std::time::Instant::now();
    state.tts_engine.synthesize_streaming(
        text,
        profile,
        options,
        cancel,
        &mut |pcm| {
            tx.blocking_send(audio_event_line(pcm))
                .map_err(|_| anyhow::anyhow!("El cliente se desconectó; se cancela la síntesis."))
        },
        &mut |step| {
            signal.loading_voice.store(
                step == avi_core::engine::SynthesisStep::LoadingVoice,
                std::sync::atomic::Ordering::SeqCst,
            );
            signal.changed.notify_one();
        },
    )?;
    Ok(work_t0.elapsed())
}

/// Intervalo de latido de los streams NDJSON con trabajo pesado: entre
/// eventos de inferencia el servidor emite `heartbeat` para que el timeout de
/// inactividad del cliente (1500 ms) solo dispare si el bucle está atascado,
/// nunca por inferencia sana.
const STREAM_HEARTBEAT: std::time::Duration = std::time::Duration::from_millis(500);

/// Espera un trabajo pesado bloqueante emitiendo latidos NDJSON.
/// La etapa se anuncia con un `progress` al empezar, de modo que el cliente
/// muestra su fase aunque el trabajo termine antes del primer latido; después
/// sigue un latido por intervalo mientras el trabajo corre.
/// Retorna `Some(res)` al completar, o `None` si el cliente se desconectó: en
/// ese caso el trabajo se aborta (`AbortHandle`) y el llamante debe retornar
/// sin entregar ni persistir resultado (sin trabajo huérfano ni fuga de estado).
/// Límite conocido: el aborto no puede preemptar código síncrono en curso (la
/// inferencia nativa corre hasta su punto de retorno); lo que sí garantiza es
/// que su resultado no se usa: ni eventos, ni persistencia, ni warmup derivado.
async fn with_heartbeats<T>(
    tx: &tokio::sync::mpsc::Sender<String>,
    stage: &str,
    handle: tokio::task::JoinHandle<T>,
) -> Option<Result<T, tokio::task::JoinError>> {
    let mut handle = handle;
    emit_ndjson(tx, json!({ "event": "progress", "stage": stage })).await;
    loop {
        tokio::select! {
            _ = tokio::time::sleep(STREAM_HEARTBEAT) => {
                emit_ndjson(tx, json!({ "event": "heartbeat", "stage": stage })).await;
            }
            _ = tx.closed() => {
                handle.abort();
                return None;
            }
            res = &mut handle => {
                return Some(res);
            }
        }
    }
}

/// Margen que el deadline de la fase de síntesis añade al presupuesto del
/// texto: el timeout tipado del residente (igual al presupuesto) llega primero
/// y este deadline solo respalda un residente que no responde ni expira.
const SYNTHESIS_DEADLINE_MARGIN: std::time::Duration = std::time::Duration::from_secs(2);

/// Activa la bandera de cancelación de un trabajo de síntesis al soltarse.
/// Cubre cualquier salida de la fase (plazo vencido, cliente desconectado o
/// future descartado), así que ningún camino deja al motor generando para
/// nadie: la bandera cierra la conexión y el motor aborta.
struct CancelOnDrop(Arc<std::sync::atomic::AtomicBool>);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Aviso del hilo del trabajo a la fase de síntesis sobre el paso del motor.
/// `loading_voice` es verdadero mientras el motor arranca un residente y
/// `changed` despierta a la fase cuando cambia. Solo la fase escribe los
/// `progress` y los latidos, así que ningún latido viejo llega tras un cambio.
struct StepSignal {
    loading_voice: std::sync::atomic::AtomicBool,
    changed: tokio::sync::Notify,
}

impl StepSignal {
    fn new() -> Self {
        Self {
            loading_voice: std::sync::atomic::AtomicBool::new(false),
            changed: tokio::sync::Notify::new(),
        }
    }

    /// Etapa vigente del trabajo: `loading_voice` o `synthesis`.
    fn stage(&self) -> &'static str {
        if self.loading_voice.load(std::sync::atomic::Ordering::SeqCst) {
            "loading_voice"
        } else {
            "synthesis"
        }
    }
}

/// Fase de síntesis compartida por `/synthesize` y `/dub`.
///
/// 1. Al entrar emite de inmediato un `progress` con la etapa real:
///    `synthesis` si consigue `synthesis_lock` al instante; si no, `warming`
///    (el daemon está calentando el motor) o `queued` (otra síntesis retiene el
///    lock), espera el lock con latidos de esa etapa y emite
///    `progress{synthesis}` al obtenerlo.
/// 2. Ejecuta `job` en `spawn_blocking` con latidos de la etapa vigente,
///    acotado a `budget` más `SYNTHESIS_DEADLINE_MARGIN`. Si el motor arranca un
///    residente, emite `progress{loading_voice}` y los latidos pasan a esa
///    etapa; al estar sano, `progress{synthesis}`. `job` recibe una bandera de
///    cancelación que se activa al vencer ese deadline, al desconectarse el
///    cliente o al descartarse la fase, y el `StepSignal` con el que avisa el
///    paso del motor; el motor aborta entonces la generación y queda caliente
///    para la siguiente petición.
/// 3. Si vence el deadline o `job` devuelve un error que envuelve
///    `SynthesisTimeout`, emite `{event:"error", reason:"synthesis_timeout"}`.
///    Una síntesis correcta marca el motor como `warm`.
///
/// Devuelve `Some(resultado)` cuando el trabajo terminó (éxito o fallo propio,
/// incluido el fallo del hilo), y `None` cuando la fase ya no tiene nada que
/// entregar: el cliente se desconectó (el trabajo se cancela) o venció el
/// presupuesto (el evento de error ya se emitió). El llamante solo retorna.
///
/// Abandonar la fase no detiene el hilo del trabajo: la bandera de cancelación
/// se activa al salir (`CancelOnDrop`), la conexión con el motor se cierra y el
/// hilo termina por su cuenta.
async fn run_synthesis_phase<T>(
    tx: &tokio::sync::mpsc::Sender<String>,
    state: &DaemonState,
    budget: std::time::Duration,
    job: impl FnOnce(Arc<std::sync::atomic::AtomicBool>, Arc<StepSignal>) -> anyhow::Result<T>
        + Send
        + 'static,
) -> Option<anyhow::Result<T>>
where
    T: Send + 'static,
{
    run_synthesis_phase_with(
        tx,
        state,
        budget,
        STREAM_HEARTBEAT,
        SYNTHESIS_DEADLINE_MARGIN,
        job,
    )
    .await
}

/// Variante interna de `run_synthesis_phase` con intervalo de latido y margen
/// del deadline explícitos, para probar la fase con tiempos de milisegundos.
async fn run_synthesis_phase_with<T>(
    tx: &tokio::sync::mpsc::Sender<String>,
    state: &DaemonState,
    budget: std::time::Duration,
    heartbeat: std::time::Duration,
    margin: std::time::Duration,
    job: impl FnOnce(Arc<std::sync::atomic::AtomicBool>, Arc<StepSignal>) -> anyhow::Result<T>
        + Send
        + 'static,
) -> Option<anyhow::Result<T>>
where
    T: Send + 'static,
{
    // Etapa de la espera del lock: el estado de warmup decide cuál es.
    let waiting_stage = || {
        if state.warm_snapshot().0 == "warming" {
            "warming"
        } else {
            "queued"
        }
    };
    // Con el lock libre la fase empieza ya; si no, anuncia la espera real y
    // la acompaña con latidos hasta obtenerlo.
    let _lock = match state.synthesis_lock.try_lock() {
        Ok(guard) => {
            emit_ndjson(tx, json!({ "event": "progress", "stage": "synthesis" })).await;
            guard
        }
        Err(_) => {
            emit_ndjson(tx, json!({ "event": "progress", "stage": waiting_stage() })).await;
            let guard = {
                let lock = state.synthesis_lock.lock();
                tokio::pin!(lock);
                loop {
                    tokio::select! {
                        guard = &mut lock => break guard,
                        _ = tokio::time::sleep(heartbeat) => {
                            emit_ndjson(
                                tx,
                                json!({ "event": "heartbeat", "stage": waiting_stage() }),
                            )
                            .await;
                        }
                        _ = tx.closed() => return None,
                    }
                }
            };
            emit_ndjson(tx, json!({ "event": "progress", "stage": "synthesis" })).await;
            guard
        }
    };

    // Un cliente que ya se fue mientras esperaba no justifica arrancar trabajo.
    if tx.is_closed() {
        return None;
    }

    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let _cancel_on_drop = CancelOnDrop(cancel.clone());
    let job_cancel = cancel.clone();
    let signal = Arc::new(StepSignal::new());
    let job_signal = signal.clone();
    let mut handle = tokio::task::spawn_blocking(move || job(job_cancel, job_signal));
    let deadline = tokio::time::sleep(budget + margin);
    tokio::pin!(deadline);
    let outcome = loop {
        tokio::select! {
            _ = tokio::time::sleep(heartbeat) => {
                emit_ndjson(tx, json!({ "event": "heartbeat", "stage": signal.stage() })).await;
            }
            _ = signal.changed.notified() => {
                emit_ndjson(tx, json!({ "event": "progress", "stage": signal.stage() })).await;
            }
            _ = tx.closed() => return None,
            res = &mut handle => break Some(res),
            _ = &mut deadline => {
                cancel.store(true, std::sync::atomic::Ordering::SeqCst);
                break None;
            }
        }
    };

    let result = match outcome {
        Some(Ok(res)) => res,
        Some(Err(join_err)) => Err(anyhow::anyhow!("El hilo de síntesis falló: {}", join_err)),
        None => Err(anyhow::Error::new(avi_tts::SynthesisTimeout { budget })),
    };
    match &result {
        Ok(_) => state.set_warm(),
        // Solo ocurre cuando la fase ya se abandonó: no hay nada que entregar.
        Err(e) if e.downcast_ref::<avi_tts::SynthesisCancelled>().is_some() => return None,
        Err(e) if e.downcast_ref::<avi_tts::SynthesisTimeout>().is_some() => {
            emit_ndjson(
                tx,
                json!({
                    "event": "error",
                    "reason": "synthesis_timeout",
                    "message": format!(
                        "La síntesis superó su presupuesto de {} s y se canceló; el motor queda disponible para la siguiente petición.",
                        budget.as_secs()
                    ),
                }),
            )
            .await;
            return None;
        }
        Err(_) => {}
    }
    Some(result)
}

/// Convierte los fallos tipados de la síntesis en un `CliError` con su motivo:
/// la falta del modelo Base es `model_missing`, igual que cuando el motor no
/// está provisionado, y una voz sin `reference.qvoice` es `voice_not_found`.
/// Cualquier otro error se devuelve sin cambios. El mensaje se conserva.
fn typed_synthesis_error(e: anyhow::Error) -> anyhow::Error {
    let reason = if e.downcast_ref::<avi_tts::ModelMissing>().is_some() {
        "model_missing"
    } else if e.downcast_ref::<avi_tts::VoiceNotFound>().is_some() {
        "voice_not_found"
    } else {
        return e;
    };
    avi_core::exit_codes::CliError::new(
        avi_core::exit_codes::ExitCode::from_reason(reason),
        reason,
        e.to_string(),
    )
    .into()
}

/// Idioma de entrada que corresponde a un token ya validado (`es` o `en`).
#[cfg(any(feature = "native-stt", feature = "native-translation"))]
fn input_language(token: &str) -> avi_session::events::InputLanguage {
    if token == "es" {
        avi_session::events::InputLanguage::Es
    } else {
        avi_session::events::InputLanguage::En
    }
}

// ─── Handlers ────────────────────────────────────────────────────────────

/// Construye el cuerpo de `/health` a partir del estado de warmup (el warmup en
/// curso o el resultado de la última síntesis completada). Función pura
/// (testeable sin daemon): emite `{status:"ready", warm, engine}` y añade
/// `warm_error` solo cuando el último warmup falló. Notas aditivas `ct2`/`stt`
/// (`warm/warming/warm_failed`) se insertan en `health_handler` cuando residentes.
fn health_body(warm_label: &str, warm_error: Option<String>) -> Value {
    let mut body = json!({
        "status": "ready",
        "warm": warm_label,
        "engine": "rust_native",
    });
    if let Some(err) = warm_error {
        body["warm_error"] = Value::String(err);
    }
    body
}

/// Enriquecimiento determinista de `health_body` con las claves aditivas
/// `session` (`idle`, `active` o `draining`) y `drain_progress` (progreso de la
/// sesión en vivo, 0 sin sesión), y con `stt`/`ct2` según los features.
///
/// `drain_progress` es lo que la parada ordenada del CLI observa para decidir si
/// sigue esperando el vaciado de la sesión.
fn enrich_health_body(mut body: Value, state: &DaemonState) -> Value {
    body["session"] = Value::String(state.session_phase().label().into());
    body["drain_progress"] = json!(state.session_progress().unwrap_or(0));
    #[cfg(feature = "native-stt")]
    {
        body["stt"] = Value::String("warm".into());
    }
    #[cfg(feature = "native-translation")]
    {
        if state.inference_engines.is_some() {
            body["ct2"] = Value::String("warm".into());
        }
    }
    body
}

/// GET /health — readiness (enlazado + motor construido) con estado de warmup.
/// Reporta `{status:"ready", warm, engine}` leyendo el estado compartido; readiness
/// es inmediato, `warm` refleja el pre-calentamiento en curso o su resultado.
/// Claves aditivas `stt`/`ct2` (`warm/warming/warm_failed`) se emiten solo cuando residentes.
async fn health_handler(State(state): State<SharedState>) -> Json<Value> {
    let (label, error) = state.warm_snapshot();
    let body = enrich_health_body(health_body(label, error), &state);
    Json(with_sv(body))
}

/// POST /synthesize — síntesis con streaming NDJSON de progreso
///
/// Contrato NDJSON vigente, sin texto humano en los eventos de avance:
/// `started` (con `voice` y `text_length`) → `heartbeat`{`stage`: `translate`}
/// durante la traducción (solo si hay par distinto) → `progress`{`stage`}
/// inmediato al entrar en la fase de síntesis (`synthesis` con el lock libre;
/// `queued` o `warming` si hay que esperarlo, con latidos de esa etapa y un
/// `progress`{`synthesis`} al obtenerlo) → `progress`{`loading_voice`} si el
/// motor arranca un residente, y `progress`{`synthesis`} cuando está sano →
/// `audio`{`pcm_b64`}… (un evento por fragmento, intercalados con `heartbeat`
/// de la etapa vigente) → `result`{`translated`,`work_ms`} OR
/// `error`{`reason`,`message`}. El audio es PCM de 16 bits, little-endian,
/// 24 kHz, mono, en base64, y se concatena en orden; el `result` ya no lo lleva.
/// Un fallo a mitad de entrega emite `error` tras los eventos `audio` ya
/// enviados.
async fn synthesize_handler(
    State(state): State<SharedState>,
    Json(payload): Json<Value>,
) -> Response {
    let Ok(lease) = state.cli_lease() else {
        return engines_reserved_response();
    };
    let text = payload
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    // Validación de texto (vacío o demasiado largo): se evalúa antes del motor y
    // devuelve un 400 con cuerpo JSON plano (no stream).
    if let Err(e) = avi_core::validate_synthesis_text(&text) {
        return (
            StatusCode::BAD_REQUEST,
            Json(with_sv(json!({
                "error": e.reason,
                "reason": e.reason,
                "message": e.message,
            }))),
        )
            .into_response();
    }

    // Voz e idiomas son obligatorios (la traducción ocurre solo si difieren) y
    // la temperatura, si viene, debe ser numérica: el incumplimiento es un
    // error de uso con 400 plano, antes de abrir el stream.
    let fields = (|| {
        Ok::<_, InputError>((
            required_voice(&payload)?,
            required_language(&payload, "source_language")?.to_string(),
            required_language(&payload, "target_language")?.to_string(),
            optional_temperature(&payload)?,
            optional_seed(&payload)?,
        ))
    })();
    let (voice, source_raw, target_raw, temperature, seed) = match fields {
        Ok(fields) => fields,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "error": e.reason,
                    "reason": e.reason,
                    "message": e.message,
                }))),
            )
                .into_response();
        }
    };

    let (tx, rx) = tokio::sync::mpsc::channel::<String>(32);
    let state = state.clone();
    let text_owned = text.clone();
    let voice_owned = voice.clone();
    let source_owned = source_raw.clone();
    let target_owned = target_raw.clone();

    tokio::spawn(async move {
        // La reserva vive hasta que termina el trabajo del stream.
        let _lease = lease;
        // `started` sale antes de esperar `synthesis_lock`: la espera en cola la
        // cubre `run_synthesis_phase` con latidos, así que el cliente nunca queda
        // en silencio mientras otra síntesis o el warmup retienen el lock.
        emit_ndjson(
            &tx,
            json!({
                "event": "started",
                "voice": voice_owned,
                "text_length": text_owned.chars().count(),
            }),
        )
        .await;

        // Temperatura opcional del CLI (ya validada allí); aquí se defiende el
        // rango para payloads directos al HTTP. Va antes de la comprobación del
        // modelo: una invocación mal formada es un error de uso aunque el motor
        // no esté provisionado.
        if let Some(t) = temperature {
            if !(t > 0.0 && t <= 2.0) {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": "usage_error",
                        "message": "--temperature debe ser mayor que 0 y como máximo 2.0.",
                    }),
                )
                .await;
                return;
            }
        }

        // Provisionamiento del motor: si binario/modelo no se resolvieron, la rama
        // `model_missing` es el contrato aceptado en entornos sin motor
        // (en el daemon real corre desde la raíz del repo, donde sí resuelve).
        if state.tts_engine.binary_path.is_none() || state.tts_engine.base_model_dir.is_none() {
            emit_ndjson(
                &tx,
                json!({
                    "event": "error",
                    "reason": "model_missing",
                    "message": "El modelo de síntesis TTS no está provisionado.",
                }),
            )
            .await;
            return;
        }

        // Traducción opt-in con el motor residente: passthrough si coinciden.
        let source_iso = source_owned.clone();
        let target_iso = target_owned.clone();
        let text_final = if source_iso == target_iso {
            text_owned.clone()
        } else {
            #[cfg(not(feature = "native-translation"))]
            {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": "translation_unsupported",
                        "message": "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
                    }),
                )
                .await;
                return;
            }
            #[cfg(feature = "native-translation")]
            {
                // Ambos idiomas son `es` o `en` y distintos: el par queda determinado.
                let pair = avi_session::pipeline::translation_pair_for(input_language(&source_iso));
                let worker_state = state.clone();
                let worker_text = text_owned.clone();
                let handle = tokio::task::spawn_blocking(move || {
                    translate_resident(&worker_state, pair, &worker_text)
                });
                let Some(joined) = with_heartbeats(&tx, "translate", handle).await else {
                    return;
                };
                match joined {
                    Ok(Ok(t)) => t,
                    Ok(Err(e)) => {
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": e.reason,
                                "message": e.message,
                            }),
                        )
                        .await;
                        return;
                    }
                    Err(join_err) => {
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": "translation_failed",
                                "message": format!("El hilo de traducción falló: {}", join_err),
                            }),
                        )
                        .await;
                        return;
                    }
                }
            }
        };

        // Solo si los idiomas difieren hay una traducción que mostrar: el evento
        // sale en cuanto traduce y antes de empezar a sintetizar.
        if source_iso != target_iso {
            emit_ndjson(
                &tx,
                json!({"event": "translation", "text": text_final.as_str()}),
            )
            .await;
        }

        // Perfil de voz: referencia con su identidad si la voz la tiene; sin ella,
        // el motor falla como `voice_not_found`.
        let reference = match state.voice_store.resolve(&voice_owned) {
            Ok(reference) => reference,
            Err(e) => {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": "io_error",
                        "message": format!("Error resolviendo la voz '{}': {}", voice_owned, e),
                    }),
                )
                .await;
                return;
            }
        };
        let profile = VoiceProfile {
            name: voice_owned.to_string(),
            reference,
        };
        // Sin campos se usa la config de producción (la temperatura por defecto
        // del motor y el seed de producción); con ellos se sobrescriben la
        // temperatura y el seed ya validados.
        let options = GenerationOptions::with_temperature(temperature, &target_owned)
            .with_seed_override(seed);
        // Texto realmente sintetizado, que el resultado devuelve al cliente.
        let translated_text = text_final.clone();
        // La síntesis sobre el residente es síncrona y puede colgarse; la fase
        // espera el lock con latidos y acota el trabajo al presupuesto del texto
        // que realmente se sintetiza (ya traducido). Al vencer o irse el
        // cliente, la fase cancela el trabajo: el motor aborta y queda caliente
        // para la siguiente petición.
        let budget = avi_core::synthesis_budget(text_final.chars().count());
        let state_synth = state.clone();
        let tx_synth = tx.clone();
        let job = move |cancel: Arc<std::sync::atomic::AtomicBool>, signal: Arc<StepSignal>| {
            synthesize_to_events(
                &state_synth,
                &tx_synth,
                &text_final,
                &profile,
                &options,
                &cancel,
                &signal,
            )
        };
        let Some(synth_res) = run_synthesis_phase(&tx, &state, budget, job).await else {
            return;
        };
        match synth_res {
            Ok(work_elapsed) => {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "result",
                        // Texto sintetizado (ya traducido si los idiomas
                        // difieren; idéntico al de la petición si no).
                        "translated": translated_text,
                        // Ms de trabajo puro tras el lock (excluye la espera en
                        // cola), como señal de rendimiento separada de la de
                        // corrección.
                        "work_ms": work_elapsed.as_millis() as u64,
                    }),
                )
                .await;
            }
            Err(e) => {
                let e = typed_synthesis_error(e);
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": avi_session::pipeline::synthesis_failure_reason(&e),
                        "message": e.to_string(),
                    }),
                )
                .await;
            }
        }
    });

    // Convertir el receptor en un stream NDJSON.
    let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    let body = Body::from_stream(tokio_stream::StreamExt::map(stream, |line| {
        Ok::<_, std::convert::Infallible>(format!("{}\n", line))
    }));

    Response::builder()
        .header("content-type", "application/x-ndjson")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// POST /transcribe — transcripción de audio (PCM int16 base64)
///
/// El campo es `audio_b64`; el audio es PCM i16 little-endian 16 kHz mono. Las
/// validaciones baratas responden en JSON plano; el resto es un stream NDJSON
/// (`started`, `progress`/`heartbeat` y un `result` con `text` y
/// `source_language`, o un `error`).
#[cfg(feature = "native-stt")]
async fn transcribe_handler(
    State(state): State<SharedState>,
    Json(payload): Json<Value>,
) -> Response {
    let Ok(lease) = state.cli_lease() else {
        return engines_reserved_response();
    };
    let pcm = match validate_transcribe_input(&payload) {
        Ok(pcm) => pcm,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "status": "error",
                    "reason": e.reason,
                    "message": e.message,
                }))),
            )
                .into_response();
        }
    };

    // El idioma de origen es obligatorio y válido aunque el motor no lo use:
    // Parakeet autodetecta el idioma del audio.
    let source_language = match required_language(&payload, "source_language") {
        Ok(language) => language.to_string(),
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "status": "error",
                    "reason": e.reason,
                    "message": e.message,
                }))),
            )
                .into_response();
        }
    };

    let denoise = match optional_denoise(&payload) {
        Ok(denoise) => denoise,
        Err(e) => return input_error_response(e.reason, e.message),
    };
    let word_timestamps = match optional_bool_field(&payload, "word_timestamps") {
        Ok(enabled) => enabled,
        Err(e) => return input_error_response(e.reason, e.message),
    };
    #[cfg(not(feature = "native-denoise"))]
    if denoise {
        return denoise_unsupported_response();
    }

    // Parakeet no necesita chunking VAD (no degrada con la duración de audio);
    // se transcribe de una sola pasada.
    if state.inference_engines.is_none() {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(with_sv(json!({
            "status": "error", "reason": "daemon_error", "message": "El estado de contrato no puede transcribir."
        })))).into_response();
    }

    // Admisión de la limpieza antes de convertir a 48 kHz o reservar buffers
    // grandes: un turno libre pasa directo, el único esperador espera como
    // máximo `DENOISE_QUEUE_TIMEOUT` y el resto recibe 503 sin iniciar DSP.
    #[cfg(feature = "native-denoise")]
    let denoise_admission = if denoise {
        match state.denoise_gate.begin() {
            GateBegin::Busy => return denoise_busy_response(),
            other => Some(other),
        }
    } else {
        None
    };

    // Stream NDJSON: las validaciones baratas ya pasaron en JSON plano;
    // `started` inmediato, latidos durante la limpieza y la inferencia, y un
    // evento final `result` o `error`.
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(32);
    tokio::spawn(async move {
        // La reserva vive hasta que termina el trabajo del stream.
        let _lease = lease;
        emit_ndjson(&tx, json!({ "event": "started" })).await;
        #[cfg(feature = "native-denoise")]
        let pcm = match denoise_admission {
            None => pcm,
            Some(admission) => {
                let permit = match admission {
                    GateBegin::Acquired(permit) => permit,
                    GateBegin::Waiting(waiter) => {
                        let wait = tokio::spawn(async move {
                            waiter.wait_timeout(DENOISE_QUEUE_TIMEOUT).await
                        });
                        match with_heartbeats(&tx, "denoise_queue", wait).await {
                            None => return,
                            Some(Ok(Ok(permit))) => permit,
                            Some(Ok(Err(_))) | Some(Err(_)) => {
                                emit_ndjson(
                                    &tx,
                                    json!({
                                        "event": "error",
                                        "reason": "denoise_busy",
                                        "message": "La limpieza de ruido está ocupada; reintenta cuando termine la solicitud en curso.",
                                    }),
                                )
                                .await;
                                return;
                            }
                        }
                    }
                    GateBegin::Busy => {
                        unreachable!("la saturación se respondió antes del stream")
                    }
                };
                let work = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<i16>> {
                    let dir = avi_process::scratch::tempdir("avi_daemon_stt_denoise_")?;
                    let models =
                        denoise::service::ServiceModels::resolve().map_err(anyhow::Error::from)?;
                    let cleaned = models
                        .denoise_pcm16_mono(&pcm, 16_000, dir.path())
                        .map_err(anyhow::Error::from)?;
                    drop(permit);
                    Ok(cleaned)
                });
                match with_heartbeats(&tx, "denoise", work).await {
                    None => return,
                    Some(Ok(Ok(cleaned))) => cleaned,
                    Some(Ok(Err(e))) => {
                        let reason = e
                            .downcast_ref::<denoise::errors::E>()
                            .map_or("io_error", |e| denoise_failure(e).0);
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": reason,
                                "message": e.to_string(),
                            }),
                        )
                        .await;
                        return;
                    }
                    Some(Err(join_err)) => {
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": "denoise_failed",
                                "message": format!("El hilo de limpieza falló: {}", join_err),
                            }),
                        )
                        .await;
                        return;
                    }
                }
            }
        };

        let stt_state = state.clone();
        let stt_work = tokio::task::spawn_blocking(move || {
            let mut pcm = pcm;
            let engines = stt_state.inference_engines.as_ref()?;
            #[cfg(feature = "native-stt")]
            let trim = match &engines.vad_model {
                Some(vad) => match vad.detector() {
                    Ok(mut detector) => {
                        avi_core::engine::leading_voice_offset(&pcm, &mut *detector)
                    }
                    Err(_) => 0,
                },
                None => 0,
            };
            #[cfg(not(feature = "native-stt"))]
            let trim = 0usize;
            if trim >= pcm.len() {
                return Some(Err(avi_core::exit_codes::CliError::new(
                    avi_core::exit_codes::ExitCode::InvalidInput,
                    "empty_transcript",
                    "No se reconoció voz en el audio.",
                )));
            }
            pcm.drain(..trim);
            avi_core::engine::ensure_trailing_silence(&mut pcm);
            let mut outcome = avi_core::engine::transcribe_speech(&engines.stt_engine, &pcm);
            if let Ok(outcome) = &mut outcome {
                let trim_secs = trim as f64 / 16_000.0;
                for word in &mut outcome.words {
                    word.start_sec += trim_secs;
                    word.end_sec += trim_secs;
                }
            }
            Some(outcome)
        });
        match with_heartbeats(&tx, "transcribe", stt_work).await {
            None => {}
            Some(Ok(Some(Ok(outcome)))) => {
                let mut event = json!({
                    "event": "result",
                    "text": outcome.text,
                    "source_language": source_language,
                });
                if word_timestamps {
                    event["words"] = serde_json::Value::Array(
                        outcome
                            .words
                            .iter()
                            .map(avi_core::engine::WordTimestamp::to_json)
                            .collect(),
                    );
                }
                emit_ndjson(&tx, event).await;
            }
            Some(Ok(None)) => {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": "daemon_error",
                        "message": "El estado de contrato no puede transcribir.",
                    }),
                )
                .await;
            }
            Some(Ok(Some(Err(err)))) => {
                // El detalle es texto de biblioteca: va al registro del daemon
                // y nunca al evento.
                if let Some(detail) = &err.detail {
                    eprintln!("[daemon] {}: {}", err.reason, detail);
                }
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": err.reason,
                        "message": err.message,
                    }),
                )
                .await;
            }
            Some(Err(join_err)) => {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": "transcription_failed",
                        "message": format!("El hilo de transcripción falló: {}", join_err),
                    }),
                )
                .await;
            }
        }
    });

    let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    let body = Body::from_stream(tokio_stream::StreamExt::map(stream, |line| {
        Ok::<_, std::convert::Infallible>(format!("{}\n", line))
    }));

    Response::builder()
        .header("content-type", "application/x-ndjson")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Error de validación de una petición: `reason` es el código del contrato y
/// `message` el texto para el usuario.
#[derive(Debug, PartialEq)]
pub struct InputError {
    pub reason: &'static str,
    pub message: String,
}

impl InputError {
    /// Error de uso: campo ausente, de tipo inválido o con valor fuera de rango.
    fn usage(message: String) -> Self {
        Self {
            reason: "usage_error",
            message,
        }
    }
}

/// Campo opcional booleano: ausente equivale a `false`; cualquier valor que no
/// sea booleano es error de entrada, nunca una conversión implícita.
fn optional_bool_field(body: &Value, field: &str) -> Result<bool, InputError> {
    match body.get(field) {
        None => Ok(false),
        Some(v) => v
            .as_bool()
            .ok_or_else(|| InputError::usage(format!("El campo '{}' debe ser booleano.", field))),
    }
}

fn optional_denoise(body: &Value) -> Result<bool, InputError> {
    optional_bool_field(body, "denoise")
}

/// Respuesta de un build sin `native-denoise` ante `denoise: true`: no se omite
/// la limpieza en silencio. Con la feature activa no hay ruta que la use.
#[cfg(not(feature = "native-denoise"))]
fn denoise_unsupported_response() -> Response {
    (
        StatusCode::NOT_IMPLEMENTED,
        Json(with_sv(json!({
            "status": "error",
            "reason": "denoise_unsupported",
            "message": "Este binario se compiló sin soporte de limpieza de ruido (feature 'native-denoise').",
        }))),
    )
        .into_response()
}

/// Rechazo inmediato de una petición que usa los motores mientras una sesión en
/// vivo o una generación de videos los tiene reservados.
fn engines_reserved_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(with_sv(json!({
            "status": "error",
            "reason": "engines_reserved",
            "message": "Los motores están reservados por una sesión en vivo o una generación de videos; reintenta cuando termine.",
        }))),
    )
        .into_response()
}

/// Respuesta de saturación de la admisión DPDFNet, sin iniciar DSP ni publicar
/// resultado. Solo tiene ruta con la feature activa.
#[cfg(feature = "native-denoise")]
fn denoise_busy_response() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(with_sv(json!({
            "status": "error",
            "reason": "denoise_busy",
            "message": "La limpieza de ruido está ocupada; reintenta cuando termine la solicitud en curso.",
        }))),
    )
        .into_response()
}

/// Traduce un error del motor DSP a `reason` y estado HTTP del contrato.
#[cfg(feature = "native-denoise")]
fn denoise_failure(e: &denoise::errors::E) -> (&'static str, StatusCode) {
    let reason = e.reason();
    let status = match reason {
        "model_missing" => StatusCode::NOT_FOUND,
        "invalid_audio" | "output_exists" => StatusCode::BAD_REQUEST,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    (reason, status)
}

/// Clasifica errores tipados de Denoise y de la referencia; los demás fallos
/// usan el contrato genérico. La referencia llega validada por decodificación
/// antes del clonado, así que un `ReferenceError` aquí solo puede venir de la
/// etapa de limpieza.
fn classify_denoise_or_reference_error(e: &anyhow::Error) -> &'static str {
    #[cfg(feature = "native-denoise")]
    if let Some(denoise_error) = e.downcast_ref::<denoise::errors::E>() {
        return denoise_failure(denoise_error).0;
    }

    match e.downcast_ref::<avi_audio::reference::ReferenceError>() {
        Some(avi_audio::reference::ReferenceError::Invalid(_)) => "invalid_audio",
        Some(avi_audio::reference::ReferenceError::Io(_)) => "io_error",
        _ => "voice_clone_failed",
    }
}

/// Campo de texto obligatorio de la petición; ausente o de otro tipo es error de uso.
fn required_str<'a>(body: &'a Value, key: &str) -> Result<&'a str, InputError> {
    body.get(key).and_then(|v| v.as_str()).ok_or_else(|| {
        InputError::usage(format!("La petición requiere el campo de texto '{key}'."))
    })
}

/// Campo `voice` obligatorio como nombre de voz validado: un nombre ilegal es
/// `invalid_voice_name` y se rechaza antes de tocar ningún almacén.
fn required_voice(body: &Value) -> Result<VoiceName, InputError> {
    VoiceName::parse(required_str(body, "voice")?).map_err(|e| InputError {
        reason: "invalid_voice_name",
        message: e.to_string(),
    })
}

/// Campo de idioma obligatorio: solo `es` o `en`.
fn required_language<'a>(body: &'a Value, key: &str) -> Result<&'a str, InputError> {
    let value = required_str(body, key)?;
    if matches!(value, "es" | "en") {
        Ok(value)
    } else {
        Err(InputError::usage(format!(
            "El campo '{key}' debe ser 'es' o 'en' (recibido '{value}')."
        )))
    }
}

/// Temperatura opcional: si está presente debe ser numérica.
fn optional_temperature(body: &Value) -> Result<Option<f32>, InputError> {
    match body.get("temperature") {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|t| Some(t as f32))
            .ok_or_else(|| InputError::usage("El campo 'temperature' debe ser numérico.".into())),
    }
}

/// Seed opcional: si está presente debe ser un entero no negativo que el motor
/// pueda leer (`0..=MAX_ENGINE_SEED`).
fn optional_seed(body: &Value) -> Result<Option<u64>, InputError> {
    match body.get("seed") {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .filter(|s| *s <= avi_tts::MAX_ENGINE_SEED)
            .map(Some)
            .ok_or_else(|| {
                InputError::usage(format!(
                    "El campo 'seed' debe ser un entero entre 0 y {}.",
                    avi_tts::MAX_ENGINE_SEED
                ))
            }),
    }
}

/// Resultado de validar una petición de traducción.
#[derive(Debug, PartialEq)]
pub enum TranslateInput {
    /// Idioma de origen y destino coinciden: se devuelve el texto sin traducir.
    Same,
    /// Par distinto y soportado (`es`→`en` o `en`→`es`).
    Pair { source: String, target: String },
}

/// Valida el cuerpo de `/transcribe` y devuelve el PCM i16 decodificado.
pub fn validate_transcribe_input(body: &Value) -> Result<Vec<i16>, InputError> {
    let audio_b64 = body
        .get("audio_b64")
        .and_then(|v| v.as_str())
        .ok_or_else(|| InputError {
            reason: "usage_error",
            message:
                "La petición no incluye el campo 'audio_b64' (PCM int16 little-endian 16 kHz mono)."
                    .to_string(),
        })?;

    let audio_bytes = base64::engine::general_purpose::STANDARD
        .decode(audio_b64)
        .map_err(|e| InputError {
            reason: "invalid_audio",
            message: format!("audio_b64 no decodificable como base64: {}", e),
        })?;

    if audio_bytes.len() % 2 != 0 {
        return Err(InputError {
            reason: "invalid_audio",
            message: "El audio PCM16 debe tener longitud par (bytes impares no válidos)"
                .to_string(),
        });
    }

    if audio_bytes.len() / 2 > avi_core::MAX_TRANSCRIBE_AUDIO_SECS as usize * 16_000 {
        return Err(InputError {
            reason: "audio_too_long",
            message: format!(
                "El audio de la transcripción dura {} s y el máximo es {} s.",
                (audio_bytes.len() / 2).div_ceil(16_000),
                avi_core::MAX_TRANSCRIBE_AUDIO_SECS
            ),
        });
    }

    // PCM i16 little-endian → Vec<i16> mono 16 kHz (el motor normaliza a i16::MAX).
    let pcm = audio_bytes
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect::<Vec<i16>>();
    if pcm.is_empty() {
        return Err(InputError {
            reason: "empty_audio",
            message: "El audio de la transcripción no contiene muestras PCM.".to_string(),
        });
    }
    Ok(pcm)
}

/// Traduce `text` con el motor CT2 residente del par `pair` (`es-en` o
/// `en-es`). Es bloqueante: los handlers la ejecutan en `spawn_blocking`.
/// Clasifica los fallos en `model_missing` (el snapshot se borró tras el
/// arranque), `daemon_error` (estado sin motores) y `translation_failed`.
#[cfg(feature = "native-translation")]
fn translate_resident(state: &DaemonState, pair: &str, text: &str) -> Result<String, InputError> {
    let model_name = avi_shared::paths::translation_model_name(pair);
    // El snapshot puede borrarse tras cargar el residente; se informa la
    // pérdida del recurso sin reconstruir el motor bajo demanda.
    if !state.model_store.is_provisioned(&model_name) {
        return Err(InputError {
            reason: "model_missing",
            message: format!(
                "Falta el modelo de traducción {}.",
                pair.replace('-', " → ")
            ),
        });
    }
    let Some(engines) = state.inference_engines.as_ref() else {
        return Err(InputError {
            reason: "daemon_error",
            message: "El estado de contrato no puede traducir.".to_string(),
        });
    };
    use avi_core::engine::TranslationEngine;
    engines.ct2_engines[usize::from(pair == "en-es")]
        .translate(text)
        .map_err(|e| InputError {
            reason: "translation_failed",
            message: e.to_string(),
        })
}

/// Continúa la traducción de `current` con el motor CT2 residente del par
/// `pair`, con los pares anteriores ya emitidos como contexto. Clasifica
/// los fallos igual que `translate_resident`.
#[cfg(feature = "native-translation")]
fn translate_resident_continuation(
    state: &DaemonState,
    pair: &str,
    previous: &[(String, String)],
    current: &str,
) -> Result<String, InputError> {
    let model_name = avi_shared::paths::translation_model_name(pair);
    // El snapshot puede borrarse tras cargar el residente; se informa la
    // pérdida del recurso sin reconstruir el motor bajo demanda.
    if !state.model_store.is_provisioned(&model_name) {
        return Err(InputError {
            reason: "model_missing",
            message: format!(
                "Falta el modelo de traducción {}.",
                pair.replace('-', " → ")
            ),
        });
    }
    let Some(engines) = state.inference_engines.as_ref() else {
        return Err(InputError {
            reason: "daemon_error",
            message: "El estado de contrato no puede traducir.".to_string(),
        });
    };
    use avi_core::engine::TranslationEngine;
    engines.ct2_engines[usize::from(pair == "en-es")]
        .translate_continuation(previous, current)
        .map_err(|e| InputError {
            reason: "translation_failed",
            message: e.to_string(),
        })
}

/// Valida el cuerpo de `/translate`: texto no vacío e idiomas de origen y
/// destino (`source_language`/`target_language`, obligatorios, `es` o `en`).
pub fn validate_translate_input(body: &Value) -> Result<TranslateInput, InputError> {
    let text = body.get("text").and_then(|v| v.as_str()).unwrap_or("");
    if text.trim().is_empty() {
        return Err(InputError {
            reason: "empty_text",
            message: "El texto a traducir está vacío.".to_string(),
        });
    }
    let source = required_language(body, "source_language")?;
    let target = required_language(body, "target_language")?;
    if source == target {
        Ok(TranslateInput::Same)
    } else {
        Ok(TranslateInput::Pair {
            source: source.to_string(),
            target: target.to_string(),
        })
    }
}

/// POST /translate — traducción texto→texto con CT2 residente
#[cfg(feature = "native-translation")]
async fn translate_handler(
    State(state): State<SharedState>,
    Json(payload): Json<Value>,
) -> Response {
    let Ok(lease) = state.cli_lease() else {
        return engines_reserved_response();
    };
    let (source, target) = match validate_translate_input(&payload) {
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "error": e.reason,
                    "reason": e.reason,
                    "message": e.message,
                }))),
            )
                .into_response();
        }
        Ok(TranslateInput::Same) => {
            return Json(with_sv(json!({
                "translated": payload["text"],
                "source_language": payload["source_language"],
                "target_language": payload["target_language"],
            })))
            .into_response();
        }
        Ok(TranslateInput::Pair { source, target }) => (source, target),
    };
    let text = payload["text"].as_str().unwrap_or_default().to_string();
    let pair = avi_session::pipeline::translation_pair_for(input_language(&source));
    // La inferencia es bloqueante: corre fuera del runtime async para no
    // detener a los demás handlers mientras traduce.
    let worker_state = state.clone();
    // La reserva viaja con el trabajo bloqueante: se libera cuando este termina,
    // aunque el cliente se desconecte antes.
    let joined = tokio::task::spawn_blocking(move || {
        let _lease = lease;
        translate_resident(&worker_state, pair, &text)
    })
    .await;
    let outcome = match joined {
        Ok(outcome) => outcome,
        Err(join_err) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(with_sv(json!({
                    "error": "translation_failed",
                    "reason": "translation_failed",
                    "message": format!("El hilo de traducción falló: {}", join_err),
                }))),
            )
                .into_response();
        }
    };
    match outcome {
        Ok(translated) => Json(with_sv(json!({
            "translated": translated,
            "source_language": source,
            "target_language": target,
        })))
        .into_response(),
        Err(e) => {
            let status = if e.reason == "model_missing" {
                StatusCode::NOT_FOUND
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            };
            (
                status,
                Json(with_sv(json!({
                    "error": e.reason,
                    "reason": e.reason,
                    "message": e.message,
                }))),
            )
                .into_response()
        }
    }
}

/// POST /voices/clone — clonado de voz con audio base64, servido como stream
/// NDJSON con latidos: `started` tras las validaciones baratas (nombre,
/// force/colisión, audio, modelo base, en JSON plano con los códigos de siempre),
/// latidos `heartbeat` durante el clonado, y evento final `result` con la forma
/// contractual actual (`precomputed: true` = precarga en caliente iniciada).
async fn voices_clone_handler(
    State(state): State<SharedState>,
    Json(payload): Json<Value>,
) -> Response {
    let Ok(lease) = state.cli_lease() else {
        return engines_reserved_response();
    };
    clone_voice_response(state, lease, &payload, || {
        let audio_b64 = payload
            .get("audio_b64")
            .and_then(|v| v.as_str())
            .ok_or_else(|| {
                Box::new(
                    (
                        StatusCode::BAD_REQUEST,
                        Json(with_sv(json!({
                            "error": "usage_error",
                            "reason": "usage_error",
                            "message": "La petición no incluye el campo 'audio_b64'.",
                        }))),
                    )
                        .into_response(),
                )
            })?;
        base64::engine::general_purpose::STANDARD
            .decode(audio_b64)
            .map_err(|e| {
                Box::new(
                    (
                        StatusCode::BAD_REQUEST,
                        Json(with_sv(json!({
                            "error": "invalid_audio",
                            "reason": "invalid_audio",
                            "message": format!("audio_b64 no decodificable como base64: {}", e),
                        }))),
                    )
                        .into_response(),
                )
            })
    })
}

/// Clonado de voz común a la ruta de la CLI y a la gráfica. `payload` aporta
/// `name`, `force` y `denoise`; `audio` entrega los bytes del WAV de referencia
/// y se invoca tras las validaciones de nombre, `force` y colisión, de modo que
/// el orden de los rechazos no depende de dónde venga el audio. La reserva de
/// motores `lease` vive hasta que termina el trabajo del stream.
fn clone_voice_response(
    state: SharedState,
    lease: reservation::CliLease,
    payload: &Value,
    audio: impl FnOnce() -> Result<Vec<u8>, Box<Response>>,
) -> Response {
    let name = match VoiceName::parse(payload.get("name").and_then(|v| v.as_str()).unwrap_or("")) {
        Ok(name) => name,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "error": "invalid_voice_name",
                    "reason": "invalid_voice_name",
                    "message": e.to_string(),
                }))),
            )
                .into_response();
        }
    };
    // Una voz de fábrica es el asset embebido: no se clona encima.
    if avi_store::is_factory_name(name.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(with_sv(json!({
                "error": "cannot_clone_default",
                "reason": "cannot_clone_default",
                "message": format!("La voz {name} es de fábrica y no se puede clonar."),
            }))),
        )
            .into_response();
    }
    // `force` es opcional (ausente = no sobrescribir); si viene, debe ser booleano.
    let force = match payload.get("force") {
        None => false,
        Some(v) => match v.as_bool() {
            Some(force) => force,
            None => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(with_sv(json!({
                        "error": "usage_error",
                        "reason": "usage_error",
                        "message": "El campo 'force' debe ser booleano.",
                    }))),
                )
                    .into_response();
            }
        },
    };
    // `denoise` es opcional (ausente = sin limpiar); si viene, debe ser booleano.
    let denoise = match optional_denoise(payload) {
        Ok(denoise) => denoise,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "error": "usage_error",
                    "reason": e.reason,
                    "message": e.message,
                }))),
            )
                .into_response();
        }
    };
    #[cfg(not(feature = "native-denoise"))]
    if denoise {
        return denoise_unsupported_response();
    }
    let voice_exists = match state.voice_store.exists(&name) {
        Ok(found) => found,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(with_sv(json!({
                    "error": "io_error",
                    "reason": "io_error",
                    "message": format!("Error resolviendo la voz '{}': {}", name, e),
                }))),
            )
                .into_response();
        }
    };
    if !force && voice_exists {
        return (
            StatusCode::CONFLICT,
            Json(with_sv(json!({
                "error": "voice_exists",
                "reason": "voice_exists",
                "message": format!("La voz '{}' ya existe.", name),
            }))),
        )
            .into_response();
    }
    let audio_bytes = match audio() {
        Ok(bytes) => bytes,
        Err(response) => return *response,
    };
    // Validar la referencia decodificándola, igual que el motor la aceptaría,
    // y que su duración no supera el tope, ANTES de crear el directorio
    // temporal ni tocar el modelo. Lo que el motor rechazaría se rechaza aquí
    // con `invalid_audio` en lugar de fallar tarde en el clonado.
    let reference_secs = match avi_audio::reference::decode_reference(&audio_bytes) {
        Ok(decoded) => decoded.duration_secs(),
        Err(e @ avi_audio::reference::ReferenceError::Invalid(_)) => {
            return input_error_response("invalid_audio", e.to_string());
        }
        Err(e @ avi_audio::reference::ReferenceError::Io(_)) => {
            return input_error_response("io_error", e.to_string());
        }
    };
    if reference_secs > avi_core::MAX_CLONE_REFERENCE_SECS as f64 {
        return input_error_response(
            "audio_too_long",
            format!(
                "La referencia de clonado dura {} s y el máximo es {} s.",
                reference_secs.ceil() as u64,
                avi_core::MAX_CLONE_REFERENCE_SECS
            ),
        );
    }
    let base_model_dir = match state.tts_engine.base_model_dir.as_ref() {
        Some(d) => d.clone(),
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(with_sv(json!({
                    "name": name,
                    "reason": "model_missing",
                    "message": "El modelo base TTS no está provisionado.",
                }))),
            )
                .into_response();
        }
    };
    // Admisión DPDFNet antes de crear la referencia o cualquier buffer
    // grande. Un turno libre pasa directo; el único esperador espera como
    // máximo 30 s; el resto recibe 503 sin iniciar DSP.
    #[cfg(feature = "native-denoise")]
    let denoise_admission = if denoise {
        match state.denoise_gate.begin() {
            GateBegin::Busy => return denoise_busy_response(),
            other => Some(other),
        }
    } else {
        None
    };
    // Directorio de trabajo con dueño: contiene la referencia de audio y el
    // `.qvoice` parcial, y se borra al soltarse por cualquier camino de salida.
    // Cuelga del scratch del daemon, cuyo barrido recoge el residuo si el proceso muere.
    let work_dir = match avi_process::scratch::tempdir("avi_daemon_clone_") {
        Ok(dir) => dir,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(with_sv(json!({
                    "error": "io_error",
                    "reason": "io_error",
                    "message": "No se pudo crear el directorio temporal.",
                }))),
            )
                .into_response();
        }
    };
    // Nombre neutro: el motor reconoce el formato por el contenido, así que
    // la referencia viaja con sus bytes tal cual llegaron.
    let tmp_wav = work_dir.path().join("reference");
    let tmp_qvoice = work_dir.path().join("voice.qvoice");
    // Stream NDJSON: las validaciones baratas ya pasaron en JSON plano;
    // `started` inmediato antes del trabajo pesado, latidos cada ~500 ms y
    // evento final con la forma contractual actual (`precomputed: true` =
    // «precarga en caliente iniciada»). Sin almacén de trabajos ni expiración.
    let (tx, rx) = tokio::sync::mpsc::channel::<String>(32);
    tokio::spawn(async move {
        // La reserva vive hasta que termina el trabajo del stream.
        let _lease = lease;
        emit_ndjson(&tx, json!({ "event": "started", "name": name })).await;
        #[cfg(feature = "native-denoise")]
        let mut permit = match denoise_admission {
            None => None,
            Some(GateBegin::Acquired(permit)) => Some(permit),
            Some(GateBegin::Waiting(waiter)) => {
                let wait =
                    tokio::spawn(async move { waiter.wait_timeout(DENOISE_QUEUE_TIMEOUT).await });
                match with_heartbeats(&tx, "denoise_queue", wait).await {
                    None => return,
                    Some(Ok(Ok(permit))) => Some(permit),
                    Some(Ok(Err(_))) | Some(Err(_)) => {
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "name": name,
                                "reason": "denoise_busy",
                                "message": "La limpieza de ruido está ocupada; reintenta cuando termine la solicitud en curso.",
                            }),
                        )
                        .await;
                        return;
                    }
                }
            }
            Some(GateBegin::Busy) => unreachable!("la saturación se respondió antes del stream"),
        };
        // El WAV de referencia se escribe solo con el turno tomado: la espera
        // en cola no reserva audio ni temporales de 48 kHz.
        if let Err(e) = std::fs::write(&tmp_wav, &audio_bytes) {
            emit_ndjson(
                &tx,
                json!({
                    "event": "error",
                    "name": name,
                    "reason": "io_error",
                    "message": format!("No se pudo escribir el audio temporal: {}", e),
                }),
            )
            .await;
            return;
        }
        let event_name = name.clone();
        let clone_qvoice = tmp_qvoice.clone();
        // Etapa `denoise`: la limpieza corre aparte del clonado para que el
        // cliente vea cada etapa. Devuelve el directorio de trabajo (que debe
        // seguir vivo) y la ruta de la referencia limpia.
        #[cfg(feature = "native-denoise")]
        let (work_dir, source) = if let Some(permit) = permit.take() {
            let denoise_input = tmp_wav.clone();
            let denoise_work = tokio::task::spawn_blocking(move || {
                // Modelo resuelto y verificado antes de convertir: un fallo de
                // modelo no deja audio sin limpiar ni lanza el clonado.
                let clean = work_dir.path().join("reference_clean.wav");
                let models = denoise::service::ServiceModels::resolve()?;
                models
                    .denoise_reference_file(&denoise_input, &clean, 24_000, work_dir.path())
                    .map_err(anyhow::Error::from)?;
                // El turno cubre solo la inferencia DSP; el clonado TTS puede
                // durar minutos y no debe bloquear la limpieza de otras rutas.
                drop(permit);
                anyhow::Ok((work_dir, clean))
            });
            match with_heartbeats(&tx, "denoise", denoise_work).await {
                // Cliente desconectado: el hilo bloqueante conserva el
                // directorio de trabajo y lo borra al retornar.
                None => return,
                Some(Ok(Ok(v))) => v,
                Some(Ok(Err(e))) => {
                    // Un fallo de DPDFNet (modelo ausente, audio inválido, E/S)
                    // se clasifica con su propio reason; una referencia
                    // ilegible se clasifica igual que en transcripción.
                    emit_ndjson(
                        &tx,
                        json!({
                            "event": "error",
                            "name": event_name,
                            "reason": classify_denoise_or_reference_error(&e),
                            "message": e.to_string(),
                        }),
                    )
                    .await;
                    return;
                }
                Some(Err(join_err)) => {
                    emit_ndjson(
                        &tx,
                        json!({
                            "event": "error",
                            "name": event_name,
                            "reason": "denoise_failed",
                            "message": format!("El hilo de limpieza falló: {}", join_err),
                        }),
                    )
                    .await;
                    return;
                }
            }
        } else {
            (work_dir, tmp_wav.clone())
        };
        #[cfg(not(feature = "native-denoise"))]
        let source = tmp_wav.clone();
        let clone_work = tokio::task::spawn_blocking(move || {
            avi_tts::clone_voice(&base_model_dir, &source, &clone_qvoice).map(|()| (work_dir, name))
        });
        // `_work_dir` mantiene vivo el directorio hasta el final de la tarea.
        let (_work_dir, name) = match with_heartbeats(&tx, "clone", clone_work).await {
            None => {
                // Cliente desconectado: el hilo bloqueante conserva el directorio
                // de trabajo y lo borra al retornar.
                return;
            }
            Some(Ok(Ok(v))) => v,
            Some(Ok(Err(e))) => {
                // Un fallo del clonado o de una referencia ilegible se clasifica
                // igual que en transcripción.
                let reason = classify_denoise_or_reference_error(&e);
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "name": event_name,
                        "reason": reason,
                        "message": e.to_string(),
                    }),
                )
                .await;
                return;
            }
            Some(Err(join_err)) => {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "name": event_name,
                        "reason": "voice_clone_failed",
                        "message": format!("El hilo de clonado falló: {}", join_err),
                    }),
                )
                .await;
                return;
            }
        };
        // Sin entrega a cliente caído: no persistir (sin fuga de estado).
        if tx.is_closed() {
            return;
        }
        emit_ndjson(&tx, json!({ "event": "progress", "stage": "save" })).await;
        // Reemplaza la voz y sus locuciones: las del contenido anterior se
        // borran antes de publicar el nuevo, de modo que ninguna locución queda
        // grabada con un timbre que la voz ya no tiene.
        let replaced = match avi_store::replace_voice(
            &state.voice_store,
            &state.speech_store,
            &name,
            &tmp_qvoice,
        ) {
            Ok(replaced) => replaced,
            Err(e) => {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "name": name,
                        "reason": "voice_clone_failed",
                        "message": e.to_string(),
                    }),
                )
                .await;
                return;
            }
        };
        // Warm-on-clone (A): precalienta la voz recién clonada en segundo plano
        // para eliminar el cold-start del residente en la primera síntesis del
        // flujo clonar→sintetizar. Se conserva en `spawn_blocking`;
        // `precomputed: true` significa «precarga iniciada». No se anuncia como
        // etapa porque sigue en marcha cuando se emite el `result`.
        let warm_state = state.clone();
        let warm_name = name.clone();
        tokio::task::spawn_blocking(move || {
            #[expect(
                clippy::let_underscore_must_use,
                reason = "la precarga registra su fallo en el estado de calentamiento del daemon"
            )]
            let _ = warm_voice_engine(&warm_state, &warm_name);
        });
        emit_ndjson(
            &tx,
            json!({
                "event": "result",
                "name": name,
                "speech": replaced.reference.to_string_lossy().to_string(),
                "precomputed": true,
                "removed_speech": replaced.removed_speech,
            }),
        )
        .await;
    });

    // Convertir el receptor en un stream NDJSON (mismo patrón que `synthesize_handler`).
    let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
    let body = Body::from_stream(tokio_stream::StreamExt::map(stream, |line| {
        Ok::<_, std::convert::Infallible>(format!("{}\n", line))
    }));

    Response::builder()
        .header("content-type", "application/x-ndjson")
        .body(body)
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Respuesta JSON plana de error de entrada con su `reason`.
fn input_error_response(reason: &str, message: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(with_sv(json!({
            "status": "error",
            "reason": reason,
            "message": message,
        }))),
    )
        .into_response()
}

/// Audio de `/dub` decodificado a PCM de 16 kHz mono 16 bits.
fn dub_pcm(payload: &Value) -> Result<Vec<i16>, InputError> {
    let audio_b64 = payload
        .get("audio_b64")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            InputError::usage("La petición no incluye el campo 'audio_b64'.".to_string())
        })?;
    let audio_bytes = base64::engine::general_purpose::STANDARD
        .decode(audio_b64)
        .map_err(|e| InputError {
            reason: "invalid_audio",
            message: format!("audio_b64 no decodificable: {}", e),
        })?;
    if audio_bytes.len() % 2 != 0 {
        return Err(InputError {
            reason: "invalid_audio",
            message: "El audio PCM16 debe tener longitud par (bytes impares no válidos)"
                .to_string(),
        });
    }
    let pcm = audio_bytes
        .chunks_exact(2)
        .map(|c| i16::from_le_bytes([c[0], c[1]]))
        .collect::<Vec<i16>>();
    if pcm.is_empty() {
        return Err(InputError {
            reason: "empty_audio",
            message: "El audio del doblaje no contiene muestras PCM.".to_string(),
        });
    }
    Ok(pcm)
}

/// Voz, idiomas de origen y destino y temperatura opcional de `/dub`.
fn dub_fields(payload: &Value) -> Result<(VoiceName, String, String, Option<f32>), InputError> {
    Ok((
        required_voice(payload)?,
        required_language(payload, "source_language")?.to_string(),
        required_language(payload, "target_language")?.to_string(),
        optional_temperature(payload)?,
    ))
}

/// POST /dub — pipeline voz→voz (transcribe→translate→synthesize), servido
/// como stream NDJSON con latidos: `started` tras las validaciones
/// baratas (audio, par/CT2, modelo, voz y rama sin `native-stt`, en JSON plano
/// con los códigos de siempre), latidos `heartbeat` durante cada fase pesada y
/// evento final `result` con la forma contractual actual (`status: "dubbed"`).
/// La fase de síntesis la gobierna `run_synthesis_phase`: un `progress`
/// inmediato con la etapa real (`synthesis`, `queued` o `warming`),
/// `progress{loading_voice}` si arranca un residente, latidos con la etapa
/// vigente, presupuesto proporcional al texto y cancelación del trabajo en el
/// motor al vencer o al desconectarse el cliente.
async fn dub_handler(State(state): State<SharedState>, Json(payload): Json<Value>) -> Response {
    // Sin `native-stt` la reserva solo se comprueba: no hay trabajo que la retenga.
    #[cfg_attr(not(feature = "native-stt"), allow(unused_variables))]
    let Ok(lease) = state.cli_lease() else {
        return engines_reserved_response();
    };
    // Transcripción — requiere `native-stt`; sin el feature el pipeline no puede arrancar.
    #[cfg(not(feature = "native-stt"))]
    {
        if let Err(e) = dub_pcm(&payload).and_then(|_| dub_fields(&payload)) {
            return input_error_response(e.reason, e.message);
        }
        (
            StatusCode::NOT_IMPLEMENTED,
            Json(with_sv(json!({
                "status": "error",
                "reason": "stt_unsupported",
                "message": "Este binario se compiló sin soporte de transcripción (feature 'native-stt').",
            }))),
        )
            .into_response()
    }
    #[cfg(feature = "native-stt")]
    let pcm = match dub_pcm(&payload) {
        Ok(pcm) => pcm,
        Err(e) => return input_error_response(e.reason, e.message),
    };
    #[cfg(feature = "native-stt")]
    let (voice, source_iso, target_iso, temperature) = match dub_fields(&payload) {
        Ok(fields) => fields,
        Err(e) => return input_error_response(e.reason, e.message),
    };
    // `denoise` es opcional (ausente = sin limpiar); si viene, debe ser booleano.
    #[cfg(feature = "native-stt")]
    let denoise = match optional_denoise(&payload) {
        Ok(denoise) => denoise,
        Err(e) => return input_error_response(e.reason, e.message),
    };
    #[cfg(all(feature = "native-stt", not(feature = "native-denoise")))]
    if denoise {
        return denoise_unsupported_response();
    }
    // Validaciones baratas ANTES del stream (JSON plano con los códigos de
    // siempre; `started` solo se emite cuando el trabajo pesado va a arrancar).
    // Los chequeos por parámetros (par, CT2, feature, modelo, voz) corren antes
    // de transcribir: con varios fallos a la vez gana el más barato de detectar,
    // y cada fallo conserva su código.
    // Duración máxima del audio (PCM 16 kHz mono): se rechaza antes de arrancar
    // cualquier trabajo pesado.
    #[cfg(feature = "native-stt")]
    if pcm.len() as u64 > avi_core::MAX_DUB_AUDIO_SECS * 16_000 {
        return (
            StatusCode::BAD_REQUEST,
            Json(with_sv(json!({
                "status": "error",
                "reason": "audio_too_long",
                "message": format!(
                    "El audio del doblaje dura {} s y el máximo es {} s.",
                    (pcm.len() as u64).div_ceil(16_000),
                    avi_core::MAX_DUB_AUDIO_SECS
                ),
            }))),
        )
            .into_response();
    }
    // Ambos idiomas son `es` o `en`: si difieren, el par de traducción queda
    // determinado por el origen.
    #[cfg(feature = "native-stt")]
    let needs_translation = source_iso != target_iso;
    #[cfg(feature = "native-stt")]
    let translation_pair: Option<&'static str> = needs_translation
        .then(|| avi_session::pipeline::translation_pair_for(input_language(&source_iso)));
    #[cfg(feature = "native-stt")]
    if let Some(pair) = translation_pair {
        let model_name = avi_shared::paths::translation_model_name(pair);
        // El snapshot puede borrarse después del arranque; la comprobación
        // informa `model_missing` sin intentar cargar motores bajo demanda.
        if !state.model_store.is_provisioned(&model_name) {
            return (
                StatusCode::NOT_FOUND,
                Json(with_sv(json!({
                    "status": "error",
                    "reason": "model_missing",
                    "message": format!("Falta el modelo de traducción {}.", pair.replace('-', " → ")),
                }))),
            )
                .into_response();
        }
    }
    #[cfg(all(feature = "native-stt", not(feature = "native-translation")))]
    if needs_translation {
        return (
            StatusCode::NOT_IMPLEMENTED,
            Json(with_sv(json!({
                "status": "error",
                "reason": "translation_unsupported",
                "message": "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
            }))),
        )
            .into_response();
    }
    #[cfg(feature = "native-stt")]
    if state.tts_engine.binary_path.is_none() || state.tts_engine.base_model_dir.is_none() {
        return (
            StatusCode::NOT_FOUND,
            Json(with_sv(json!({
                "status": "error",
                "reason": "model_missing",
                "message": "El modelo de síntesis TTS no está provisionado.",
            }))),
        )
            .into_response();
    }
    #[cfg(feature = "native-stt")]
    let voice_found = match state.voice_store.exists(&voice) {
        Ok(found) => found,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(with_sv(json!({
                    "status": "error",
                    "reason": "io_error",
                    "message": format!("Error resolviendo la voz '{}': {}", voice, e),
                }))),
            )
                .into_response();
        }
    };
    #[cfg(feature = "native-stt")]
    if !voice_found {
        return (
            StatusCode::NOT_FOUND,
            Json(with_sv(json!({
                "status": "error",
                "reason": "voice_not_found",
                "message": format!("La voz '{}' no existe.", voice),
            }))),
        )
            .into_response();
    }
    #[cfg(feature = "native-stt")]
    {
        // Stream NDJSON: `started` inmediato tras las validaciones
        // baratas, latidos durante la inferencia, evento final con la forma
        // contractual actual (`status: "dubbed"`). Sin almacén de trabajos.
        let (tx, rx) = tokio::sync::mpsc::channel::<String>(32);
        tokio::spawn(async move {
            // La reserva vive hasta que termina el trabajo del stream.
            let _lease = lease;
            emit_ndjson(&tx, json!({ "event": "started", "voice": voice })).await;
            // Limpieza de ruido DPDFNet (opt-in) antes de STT: toma de turno,
            // conversión a 48 kHz, inferencia y vuelta a 16 kHz. El turno cubre
            // solo la inferencia DSP; se suelta antes de transcribir. Esta fase
            // emite heartbeats para que el cliente no la confunda con un atasco.
            #[cfg(feature = "native-denoise")]
            let pcm = if denoise {
                let permit = match state.denoise_gate.begin() {
                    GateBegin::Acquired(permit) => permit,
                    GateBegin::Waiting(waiter) => {
                        // La espera del turno emite latidos para que el cliente
                        // no la confunda con un atasco.
                        let wait = tokio::spawn(async move {
                            waiter.wait_timeout(DENOISE_QUEUE_TIMEOUT).await
                        });
                        match with_heartbeats(&tx, "denoise_queue", wait).await {
                            None => return,
                            Some(Ok(Ok(permit))) => permit,
                            Some(Ok(Err(_))) | Some(Err(_)) => {
                                emit_ndjson(
                                &tx,
                                json!({
                                    "event": "error",
                                    "reason": "denoise_busy",
                                    "message": "La limpieza de ruido está ocupada; reintenta cuando termine la solicitud en curso.",
                                }),
                            )
                            .await;
                                return;
                            }
                        }
                    }
                    GateBegin::Busy => {
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": "denoise_busy",
                                "message": "La limpieza de ruido está ocupada; reintenta cuando termine la solicitud en curso.",
                            }),
                        )
                        .await;
                        return;
                    }
                };
                let work = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<i16>> {
                    let dir = avi_process::scratch::tempdir("avi_daemon_dub_denoise_")?;
                    let models =
                        denoise::service::ServiceModels::resolve().map_err(anyhow::Error::from)?;
                    let cleaned = models
                        .denoise_pcm16_mono(&pcm, 16_000, dir.path())
                        .map_err(anyhow::Error::from)?;
                    drop(permit);
                    Ok(cleaned)
                });
                match with_heartbeats(&tx, "denoise", work).await {
                    None => return,
                    Some(Ok(Ok(cleaned))) => cleaned,
                    Some(Ok(Err(e))) => {
                        if let Some(e) = e.downcast_ref::<denoise::errors::E>() {
                            emit_ndjson(
                                &tx,
                                json!({
                                    "event": "error",
                                    "reason": denoise_failure(e).0,
                                    "message": e.to_string(),
                                }),
                            )
                            .await;
                            return;
                        }
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": "io_error",
                                "message": e.to_string(),
                            }),
                        )
                        .await;
                        return;
                    }
                    Some(Err(join_err)) => {
                        emit_ndjson(
                            &tx,
                            json!({
                                "event": "error",
                                "reason": "denoise_failed",
                                "message": format!("El hilo de limpieza falló: {}", join_err),
                            }),
                        )
                        .await;
                        return;
                    }
                }
            } else {
                pcm
            };
            // Sin motores de inferencia (estado de contrato) no hay con qué
            // transcribir.
            if state.inference_engines.is_none() {
                emit_ndjson(&tx, json!({ "event": "progress", "stage": "transcribe" })).await;
                emit_ndjson(&tx, json!({"event": "error", "reason": "daemon_error", "message": "El estado de contrato no puede transcribir."})).await;
                return;
            }
            // El audio completo es un único segmento del recorrido voz a voz
            // (transcribir, traducir, sintetizar). Cada fase se anuncia con
            // latidos desde los motores con fases, y la salida llega al cliente
            // por el receptor de eventos.
            let work_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
            let session_engines = engines::dub_engines(
                state.session_engines(),
                engines::DubPhases {
                    state: state.clone(),
                    tx: tx.clone(),
                    runtime: tokio::runtime::Handle::current(),
                    voice: voice.clone(),
                    temperature,
                    work_ms: work_ms.clone(),
                },
            );
            let sink = Arc::new(engines::DubSink::new(
                tx.clone(),
                voice.to_string(),
                work_ms,
            ));
            // La referencia de la voz se resuelve al sintetizar, con la
            // temperatura de la petición: aquí solo viaja el nombre.
            let config = avi_session::pipeline::PipelineConfig {
                input_language: input_language(&source_iso),
                voice: avi_core::VoiceSelection {
                    name: voice.to_string(),
                    reference: None,
                },
                translation_mode: avi_session::pipeline::TranslationMode::BySentences,
                natural_rate: false,
            };
            let mode = if target_iso == "es" {
                avi_session::events::OutputMode::Es
            } else {
                avi_session::events::OutputMode::En
            };
            // El original del control de tempo es el audio de entrada
            // completo, PCM mono a 16 kHz, igual que en la vía local.
            let own_secs = pcm.len() as f64 / 16_000.0;
            let pipeline = avi_session::pipeline::SegmentPipeline::start(
                config,
                session_engines,
                std::sync::Arc::new(avi_session::timeline::NoQueue),
                sink,
            )
            .and_then(|pipeline| {
                pipeline.submit(avi_session::pipeline::SegmentJob {
                    segment_id: 0,
                    mode,
                    input: avi_session::pipeline::SegmentInput::Audio(pcm),
                    own_secs,
                    own_end_secs: own_secs,
                    context_only: false,
                })?;
                Ok(pipeline)
            });
            let mut pipeline = match pipeline {
                Ok(pipeline) => pipeline,
                Err(e) => {
                    emit_ndjson(
                        &tx,
                        json!({
                            "event": "error",
                            "reason": "daemon_error",
                            "message": e.to_string(),
                        }),
                    )
                    .await;
                    return;
                }
            };
            // Esperar al recorrido bloquea: corre fuera del runtime async.
            let finished = tokio::task::spawn_blocking(move || pipeline.finish()).await;
            if let Err(e) = finished.map_err(anyhow::Error::from).and_then(|r| r) {
                emit_ndjson(
                    &tx,
                    json!({
                        "event": "error",
                        "reason": "daemon_error",
                        "message": e.to_string(),
                    }),
                )
                .await;
            }
        });

        // Convertir el receptor en un stream NDJSON (mismo patrón que `synthesize_handler`).
        let stream = tokio_stream::wrappers::ReceiverStream::new(rx);
        let body = Body::from_stream(tokio_stream::StreamExt::map(stream, |line| {
            Ok::<_, std::convert::Infallible>(format!("{}\n", line))
        }));

        Response::builder()
            .header("content-type", "application/x-ndjson")
            .body(body)
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
    }
}

/// Intervalo con el que la parada ordenada consulta el progreso de la sesión.
const DRAIN_POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// Parada ordenada de la sesión en vivo: le pide detenerse, vaciar la salida
/// pendiente y finalizar, y espera mientras su contador de progreso avance.
/// Vuelve al terminar la sesión o cuando pasan `stall_cap` sin progreso; en ese
/// caso la sesión queda sin finalizar y el siguiente arranque la recupera con
/// `recover_unfinished`, que además repara sus archivos. Sin sesión activa
/// vuelve de inmediato.
async fn drain_active_session(state: &DaemonState, stall_cap: std::time::Duration) {
    if !state.request_session_stop() {
        return;
    }
    let mut last_progress = state.session_progress();
    let mut last_change = std::time::Instant::now();
    loop {
        tokio::time::sleep(DRAIN_POLL).await;
        let Some(progress) = state.session_progress() else {
            return;
        };
        if Some(progress) != last_progress {
            last_progress = Some(progress);
            last_change = std::time::Instant::now();
        } else if last_change.elapsed() >= stall_cap {
            return;
        }
    }
}

/// POST /shutdown — apagar el daemon gracefully.
///
/// Notifica `state.shutdown_notify` en vez de llamar a `process::exit`: `exit`
/// dentro del runtime tokio de `axum::serve` no termina fiablemente el proceso
/// en Windows (la task async donde se dispara puede no completarse), y dejaría
/// vivos al daemon y, con él, al `Qwen3TtsResident` y su hijo `qwen_tts.exe`.
/// Al notificar, `with_graceful_shutdown` cierra el runtime de forma natural y
/// corre los `Drop` del `Arc<DaemonState>` compartido (que matan al residente)
/// antes del exit.
///
/// Con una sesión en vivo activa responde `draining` de inmediato y deja que una
/// tarea la detenga, vacíe y finalice antes de apagar: así la petición no queda
/// bloqueada durante el vaciado y quien la envió lo sigue por `/health`.
async fn shutdown_handler(State(state): State<SharedState>) -> impl IntoResponse {
    if state.session_phase() != app::SessionPhase::Idle {
        let draining = state.clone();
        tokio::spawn(async move {
            drain_active_session(&draining, draining.session_drain_stall_cap).await;
            draining.tts_engine.shutdown();
            draining.shutdown_notify.notify_one();
        });
        return Json(with_sv(json!({ "status": "draining" })));
    }
    // 1) Detener el residente qwen_tts. `Qwen3TtsEngine::shutdown` es NO BLOQUEANTE:
    //    mata el árbol del residente solo por su PID registrado con identidad (daemon
    //    y CLI comparten ejecutable, por lo que nunca se mata por nombre de imagen)
    //    y sin tomar el `Mutex<resident>` que el hilo `spawn_blocking(warmup)` retiene
    //    durante el spawn + healthcheck + síntesis, lo que bloquearía el apagado;
    //    libera el residente con `try_lock`.
    //    Se mantiene sincrónico y breve para que las conexiones HTTP keep-alive del
    //    residente se liberen antes de notificar el cierre del servidor.
    state.tts_engine.shutdown();
    // 2) Señalar el graceful shutdown del `serve` de `run_daemon_server`. Al
    //    terminar el residente (paso 1), `serve().await` retorna y el runtime
    //    cierra naturalmente, ejecutando los `Drop` del `Arc<DaemonState>` (que
    //    hacen `kill+wait` sobre el `child` ya terminado) y dejando sin padre a
    //    `qwen_tts` si quedaba vivo.
    state.shutdown_notify.notify_one();
    Json(with_sv(json!({ "status": "shutting_down" })))
}

// ─── Servidor ────────────────────────────────────────────────────────────

/// Peor caso de la referencia de clonado: el tope de cuerpo se dimensiona por
/// el peor caso sin comprimir de un formato admitido (WAV de 96 kHz, 2
/// canales, 32 bits); un cuerpo más pesado se rechaza con 413 aunque esté
/// dentro del tope de duración.
const CLONE_REFERENCE_BYTES_PER_SEC: u64 = 96_000 * 2 * 4;

/// Construye el `Router` de Axum a partir de un `Arc<DaemonState>` ya construido
/// externamente. Lo comparten el arranque (`prepare_server`, con el estado de
/// producción) y las pruebas de integración, que inyectan un estado con rutas de
/// modelo apuntando a `CARGO_MANIFEST_DIR`.
pub fn build_router_with_state(state: Arc<DaemonState>) -> Router {
    let router = Router::new()
        .route("/health", get(health_handler))
        .route(
            "/voices/clone",
            post(voices_clone_handler).layer(DefaultBodyLimit::max(avi_core::body_limit_for(
                avi_core::MAX_CLONE_REFERENCE_SECS,
                CLONE_REFERENCE_BYTES_PER_SEC,
            ))),
        )
        .route(
            "/dub",
            post(dub_handler).layer(DefaultBodyLimit::max(avi_core::body_limit_for(
                avi_core::MAX_DUB_AUDIO_SECS,
                32_000,
            ))),
        )
        .route("/synthesize", post(synthesize_handler))
        .route("/shutdown", post(shutdown_handler));
    // `/transcribe` solo existe con el motor STT compilado (`native-stt`); sin el
    // feature el daemon expone el resto de rutas sin ONNX Runtime. El `#[cfg]` se
    // aplica a un método builder distinto (no como argumento anidado, que el macro
    // de axum 0.7 no parsea en Rust 2021/Windows → error E0061).
    #[cfg(feature = "native-stt")]
    let router = router.route(
        "/transcribe",
        // PCM de 16 kHz, mono, 16 bits: 32000 bytes por segundo.
        post(transcribe_handler).layer(DefaultBodyLimit::max(avi_core::body_limit_for(
            avi_core::MAX_TRANSCRIBE_AUDIO_SECS,
            32_000,
        ))),
    );
    #[cfg(feature = "native-translation")]
    let router = router.route("/translate", post(translate_handler));
    // Toda respuesta, en stream o en JSON plano, incluidos los rechazos del
    // propio framework (413 por cuerpo, 404, 405), lleva la versión del protocolo
    // para que la CLI detecte un daemon de otra versión.
    // El filtro de origen va dentro del sello: sus rechazos también llevan la
    // cabecera. Las rutas gráficas `/app` llevan su propia autorización y no
    // pasan por el filtro de origen; el resto de rutas, y los caminos sin ruta,
    // lo conservan: al fusionar dos routers con la respuesta por defecto
    // prevalece la del segundo, por eso el router de la CLI va el último.
    let cli_router = router
        .with_state(state.clone())
        .layer(axum::middleware::from_fn(reject_foreign_origin));
    app::graphic_router(state)
        .merge(cli_router)
        .layer(axum::middleware::map_response(stamp_schema_version))
}

/// ¿`host` es un nombre de loopback —`127.0.0.1`, `localhost` o `[::1]`— con o sin
/// puerto? El router no conoce el puerto en el que escucha, así que solo valida el
/// nombre: lo que cierra el DNS rebinding es que el nombre de un sitio ajeno no
/// pase, no el número.
fn is_loopback_host(host: &str) -> bool {
    let (name, port) = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((inner, tail)) => (
                format!("[{inner}]"),
                if tail.is_empty() {
                    None
                } else {
                    match tail.strip_prefix(':') {
                        Some(port) => Some(port),
                        None => return false,
                    }
                },
            ),
            None => return false,
        },
        None => match host.split_once(':') {
            Some((name, port)) => (name.to_string(), Some(port)),
            None => (host.to_string(), None),
        },
    };
    if let Some(port) = port {
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]"
    )
}

/// Rechaza con 403 las peticiones que no vienen de un proceso local: sin `Host`,
/// con un `Host` que no es de loopback (DNS rebinding) o con cabecera `Origin`
/// (una página web; los clientes propios nunca la envían). Sin este filtro, una
/// página podría apagar el daemon con un `POST /shutdown`, que no lleva cuerpo.
async fn reject_foreign_origin(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let headers = request.headers();
    let rejection = if headers.contains_key(axum::http::header::ORIGIN) {
        Some("La petición lleva cabecera Origin: el daemon solo atiende a procesos locales.")
    } else {
        match headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok())
        {
            None => Some("La petición no trae una cabecera Host válida."),
            Some(host) if !is_loopback_host(host) => {
                Some("El Host de la petición no es 127.0.0.1, localhost ni [::1].")
            }
            Some(_) => None,
        }
    };
    match rejection {
        None => next.run(request).await,
        Some(message) => (
            StatusCode::FORBIDDEN,
            Json(with_sv(json!({
                "status": "error",
                "reason": "request_origin_rejected",
                "message": message,
            }))),
        )
            .into_response(),
    }
}

/// Añade a la respuesta la cabecera `x-schema-version` con la versión del protocolo.
async fn stamp_schema_version(mut response: Response) -> Response {
    response.headers_mut().insert(
        avi_shared::paths::DAEMON_SCHEMA_HEADER,
        axum::http::HeaderValue::from_static(json_emitter::DAEMON_SCHEMA_VERSION),
    );
    response
}

/// Pre-calentamiento (warmup) del motor TTS parametrizado por voz.
///
/// Precarga la voz `voice` en el motor residente sintetizando un testigo
/// desechable para que el modelo ya esté caliente. Lo usan tanto el arranque
/// (voz configurable vía `--warm-voice`, por defecto `default`) como el
/// warm-on-clone (voz recién clonada). Corre en segundo plano: es una
/// optimización, no un requisito de correctitud, y un fallo no aborta el
/// arranque ni el clonado —la primera petición paga el cold-start.
///
/// Adquiere `synthesis_lock` durante la síntesis-testigo (`blocking_lock`, pues
/// corre en `spawn_blocking`); en warm-on-clone el lock puede estar disputado
/// por tráfico vivo. Con el lock tomado marca `Warming` y al terminar deja
/// `Warm` o `Failed` con la causa. Su plazo es el arranque del residente más el
/// presupuesto del testigo: al vencer, el motor cancela el testigo y queda
/// caliente para la siguiente petición.
///
/// Limitación estructural (inherente al residente, no a `default`): el residente
/// TTS es de una sola voz, así que solo la última voz calentada queda precargada;
/// calentar otra evicciona la previa y el resto paga el cold-start de reemplazo
/// de residente en su primera síntesis.
///
/// CT2: evaluado no duplicar `warm_voice_engine` para traducción — el motor CT2 INT8
/// (`ct2rs::Translator`) carga `model.bin` en `DaemonState::new` y no requiere
/// warmup sintético; los dos pares se cargan antes de servir peticiones y
/// `warm` (`Warming`→`Warm`) solo refleja TTS.
pub fn warm_voice_engine(state: &DaemonState, voice: &VoiceName) -> anyhow::Result<()> {
    let reference = match state.voice_store.resolve(voice) {
        Ok(reference) => reference,
        Err(e) => {
            state.set_warm_failed(e.to_string());
            return Err(e);
        }
    };
    let profile = VoiceProfile {
        name: voice.to_string(),
        reference,
    };
    let _lock = state.synthesis_lock.blocking_lock();
    state.set_warming();
    // Reloj de trabajo tomado tras el lock: mide warmup puro y excluye la espera
    // en cola contra tráfico vivo.
    let work_t0 = std::time::Instant::now();
    // El audio de calentamiento se descarta: solo importa dejar el residente
    // cargado. El texto es fijo y en español: el idioma es siempre `es`.
    let result = state
        .tts_engine
        .synthesize_streaming(
            "Calentamiento del daemon.",
            &profile,
            &GenerationOptions::production("es"),
            &std::sync::atomic::AtomicBool::new(false),
            &mut |_| Ok(()),
            &mut |_| {},
        )
        .map_err(|e| anyhow::anyhow!("Warmup TTS falló: {}", e));
    eprintln!(
        "[daemon] warm_voice_engine '{}': {:.1} s tras locks (éxito={}).",
        voice,
        work_t0.elapsed().as_secs_f64(),
        result.is_ok()
    );
    match &result {
        Ok(_) => state.set_warm(),
        Err(e) => state.set_warm_failed(e.to_string()),
    }
    result.map(|_| ())
}

/// Nombre de la env interna que transporta la ruta del fichero ready dentro
/// del proceso `serve`: el flag `--ready-file` la fija el manejador del binario y
/// `run_daemon_server` la consume. No es contrato público:
/// el padre solo conoce el flag y el fichero resultante.
pub const READY_FILE_ENV: &str = "AVI_READY_FILE";

/// Fallo del arranque ocurrido antes de que el daemon esté listo (antes de
/// publicar el registro de éxito). Clasifica la causa para que el llamante la
/// traduzca a un código de salida propio, y la supervisión lo trata como
/// terminal: es un fallo de configuración o de recursos que un reintento no
/// arregla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupError {
    /// El puerto pedido está en uso o reservado por otro proceso.
    PortInUse { port: u16 },
    /// La voz de `--warm-voice` no existe en el almacén de voces.
    WarmVoiceMissing { voice: String },
    /// Falta un modelo exigido antes de servir.
    ModelMissing { message: String },
    /// Cualquier otro fallo previo a estar listo, con su causa legible.
    Failed { message: String },
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartupError::PortInUse { port } => write!(
                f,
                "El puerto {} está en uso o reservado por otro proceso: libéralo o arranca el daemon en otro puerto con AVI_DAEMON_PORT=<puerto> (0 = efímero).",
                port
            ),
            StartupError::WarmVoiceMissing { voice } => write!(
                f,
                "La voz de warmup '{}' no existe: clónala o elige otra con --warm-voice.",
                voice
            ),
            StartupError::ModelMissing { message } | StartupError::Failed { message } => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for StartupError {}

/// Señal leída del fichero ready: el daemon está listo en `addr` (con el PID
/// que publicó, si es legible) o falló antes de estarlo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadySignal {
    Ready {
        addr: String,
        pid: Option<u32>,
        /// Identidad del proceso del daemon publicada en el fichero, si la trae.
        identity: Option<avi_process::ProcessIdentity>,
    },
    Failed(StartupError),
}

// El fichero ready admite dos registros, ambos `clave=valor` por línea:
// - éxito: `addr=<dirección real>`, `warm=<estado>` y `pid=<pid del daemon>`;
// - fallo: `error=port_in_use` + `port=`, `error=warm_voice_missing` + `voice=`,
//   `error=model_missing` + `message=` o `error=startup_failed` + `message=`.
// El registro de fallo nunca lleva `addr=`: los lectores toman `addr=` como
// señal de listo, y uno que no conozca `error=` debe seguir viendo aún-no-listo.

/// Publica `content` en el fichero ready con escritura atómica (temporal
/// hermano + rename), de modo que un lector nunca ve un registro a medias.
/// Un fallo de escritura o de rename se devuelve con la ruta: sin fichero ready
/// el padre no puede saber que el daemon está listo.
fn publish_ready_record(path: &std::path::Path, content: &str) -> anyhow::Result<()> {
    let owner = avi_process::current_owner_token()?;
    let tmp = avi_shared::staging_names::temp_file::sibling(path, &owner)
        .ok_or_else(|| anyhow::anyhow!("{} no tiene un nombre de fichero UTF-8", path.display()))?;
    std::fs::write(&tmp, content).map_err(|e| {
        anyhow::anyhow!(
            "no se pudo escribir el fichero ready {}: {e}",
            tmp.display()
        )
    })?;
    std::fs::rename(&tmp, path).map_err(|e| {
        anyhow::anyhow!(
            "no se pudo publicar el fichero ready {}: {e}",
            path.display()
        )
    })
}

/// Contenido del registro de éxito: `addr` + `warm` + el PID propio + la
/// identidad del proceso (`start` e `image`).
///
/// El PID propio permite reclamar el árbol si el padre cae sin escribir o sin
/// limpiar el pidfile: con puertos efímeros el ready es entonces la única pista
/// de qué proceso matar. La identidad distingue, tras un apagado abrupto, a este
/// proceso de otro programa al que el sistema reasigne el PID, por lo que su
/// ausencia es un error y no se publica un registro sin ella.
fn ready_success_content(
    addr: &SocketAddr,
    warm: &str,
    identity: Option<avi_process::ProcessIdentity>,
) -> anyhow::Result<String> {
    let identity = identity.ok_or_else(|| {
        anyhow::anyhow!(
            "no se pudo observar la identidad del proceso del daemon (pid {}): sin ella el fichero ready no identifica a este proceso",
            std::process::id()
        )
    })?;
    Ok(format!(
        "addr={}\nwarm={}\npid={}\nstart={}\nimage={}\n",
        addr,
        warm,
        std::process::id(),
        identity.start,
        identity.image
    ))
}

/// Publica el registro de éxito de este proceso.
fn write_ready_file(path: &std::path::Path, addr: &SocketAddr, warm: &str) -> anyhow::Result<()> {
    let identity = avi_process::process_identity(std::process::id());
    publish_ready_record(path, &ready_success_content(addr, warm, identity)?)
}

/// Publica el registro de fallo de un arranque que no llegó a estar listo.
fn write_ready_failure(path: &std::path::Path, err: &StartupError) -> anyhow::Result<()> {
    let content = match err {
        StartupError::PortInUse { port } => format!("error=port_in_use\nport={}\n", port),
        StartupError::WarmVoiceMissing { voice } => {
            format!("error=warm_voice_missing\nvoice={}\n", voice)
        }
        StartupError::ModelMissing { message } => format!(
            "error=model_missing\nmessage={}\n",
            message.replace(['\r', '\n'], " ")
        ),
        // El formato es de una línea por clave: los saltos del mensaje se
        // aplanan para que no corten el registro.
        StartupError::Failed { message } => format!(
            "error=startup_failed\nmessage={}\n",
            message.replace(['\r', '\n'], " ")
        ),
    };
    publish_ready_record(path, &content)
}

/// Lee el fichero ready. Devuelve `None` si no existe o aún no contiene un
/// registro de éxito completo (el llamante sigue esperando). `error=` tiene
/// prioridad sobre `addr=`: una clase de error desconocida, o una conocida con
/// su campo ausente o malformado, se entrega como `Failed` con la causa en el
/// mensaje. Un `pid=` ausente, ilegible o `0` da `pid: None`.
pub fn read_ready_signal(path: &std::path::Path) -> Option<ReadySignal> {
    let content = std::fs::read_to_string(path).ok()?;
    let field = |key: &str| avi_process::registry::ready_field(&content, key);
    if let Some(class) = field("error") {
        let malformed = |what: &str| StartupError::Failed {
            message: format!("el registro de fallo del daemon es inválido: error={class} {what}"),
        };
        let err = match class.as_str() {
            "port_in_use" => match field("port").and_then(|p| p.parse().ok()) {
                Some(port) => StartupError::PortInUse { port },
                None => malformed("sin un 'port=' numérico"),
            },
            "warm_voice_missing" => match field("voice") {
                Some(voice) => StartupError::WarmVoiceMissing { voice },
                None => malformed("sin 'voice='"),
            },
            "model_missing" => match field("message") {
                Some(message) => StartupError::ModelMissing { message },
                None => malformed("sin 'message='"),
            },
            "startup_failed" => match field("message") {
                Some(message) => StartupError::Failed { message },
                None => malformed("sin 'message='"),
            },
            other => StartupError::Failed {
                message: format!(
                    "el daemon publicó un fallo de arranque desconocido: {}",
                    other
                ),
            },
        };
        return Some(ReadySignal::Failed(err));
    }
    let record = avi_process::registry::parse_ready_record(&content)?;
    Some(ReadySignal::Ready {
        addr: record.addr,
        pid: record.pid,
        identity: record.identity,
    })
}

/// Fase previa a servir, ordenada de lo barato a lo caro para fallar antes de
/// pagar la carga de modelos: valida la voz de warmup, enlaza el puerto y solo
/// entonces construye el estado. Todo fallo sale clasificado como
/// `StartupError`.
async fn prepare_server(
    addr: SocketAddr,
    warm_voice: &VoiceName,
    voices: VoiceStore,
    speech: SpeechStore,
) -> Result<(TcpListener, SocketAddr, Arc<DaemonState>), StartupError> {
    // Habilitador: materializar las voces de fábrica en la instancia
    // (idempotente, desde el asset embebido). Sin esto, un `data_dir` virgen
    // (sandbox de estado por instancia vía `AVI_DATA_DIR`) rechazaría
    // `--warm-voice default` porque `default` aún no existe en disco. Tras
    // esto, una voz inexistente se rechaza igual (no es de fábrica).
    avi_shared::diag_trace::mark("child.prepare_server.enter");
    voices
        .ensure_initialized()
        .map_err(|e| StartupError::Failed {
            message: format!("No se pudo inicializar el almacén de voces: {}", e),
        })?;
    avi_shared::diag_trace::mark("child.voices_initialized");

    // Guarda de arranque: una `--warm-voice` inexistente aborta el arranque antes de
    // enlazar y de cargar modelos, sin degradar en silencio ni caer a `default`.
    // La voz existe si su directorio está en el registro de voces.
    let warm_exists = voices
        .exists(warm_voice)
        .map_err(|e| StartupError::Failed {
            message: format!("No se pudo inicializar el almacén de voces: {}", e),
        })?;
    if !warm_exists {
        avi_shared::diag_trace::mark("child.warm_voice_missing");
        return Err(StartupError::WarmVoiceMissing {
            voice: warm_voice.to_string(),
        });
    }
    avi_shared::diag_trace::mark("child.warm_voice_validated");

    // El puerto se enlaza antes de cargar los modelos: un puerto ocupado falla
    // sin iniciar la carga y el puerto queda reservado durante ella. Mientras
    // tanto no se sirve: una conexión espera en el backlog hasta `axum::serve`
    // y el registro de éxito solo se publica tras cargar el estado. En Windows,
    // WSAEACCES (10013) es el bind contra un puerto retenido en uso exclusivo o
    // en un rango reservado: el remedio es el mismo que el de un puerto en uso.
    // Sin reclamo aquí; el reclamo del árbol propio previo entre reintentos
    // vive solo en `run_supervised`.
    avi_shared::diag_trace::mark("child.bind_enter");
    let listener = TcpListener::bind(addr).await.map_err(|e| {
        let reserved = cfg!(windows) && e.raw_os_error() == Some(10013);
        if e.kind() == std::io::ErrorKind::AddrInUse || reserved {
            avi_shared::diag_trace::mark("child.bind_failed_port_in_use");
            StartupError::PortInUse { port: addr.port() }
        } else {
            avi_shared::diag_trace::mark("child.bind_failed_other");
            StartupError::Failed {
                message: format!("No se pudo enlazar {}: {}", addr, e),
            }
        }
    })?;
    avi_shared::diag_trace::mark("child.port_bound");
    // Puerto efímero por instancia: publicar la dirección REALMENTE enlazada
    // (con `:0` el SO asigna, nunca el literal pedido).
    let bound = listener.local_addr().map_err(|e| StartupError::Failed {
        message: format!("No se pudo leer la dirección enlazada: {}", e),
    })?;

    avi_shared::diag_trace::mark("child.state_enter");
    let state = DaemonState::with_stores(voices, speech).map_err(|e| {
        if e.downcast_ref::<MissingModel>().is_some() {
            avi_shared::diag_trace::mark("child.state_model_missing");
            StartupError::ModelMissing {
                message: e.to_string(),
            }
        } else {
            avi_shared::diag_trace::mark("child.state_failed");
            StartupError::Failed {
                message: format!("No se pudo inicializar el estado del daemon: {}", e),
            }
        }
    })?;
    avi_shared::diag_trace::mark("child.state_built");
    // Las sesiones que quedaron sin finalizar tras un cierre inesperado pasan a
    // recuperables. Un fallo de E/S no impide servir: queda en el log.
    if let Err(e) = state.session_store.recover_unfinished() {
        eprintln!("aviso: no se pudieron recuperar las sesiones sin finalizar: {e}");
    }
    Ok((listener, bound, Arc::new(state)))
}

/// Inicia el daemon nativo escuchando en `addr`. Valida la voz de warmup,
/// enlaza el listener y construye el estado (en ese orden); todo fallo de esa
/// fase se devuelve como `StartupError` sin escribir el fichero ready (lo
/// publica `run_supervised`, que decide si es terminal). Después anuncia la
/// dirección, publica el registro de éxito y comienza a servir; el warmup TTS
/// corre en segundo plano (`spawn_blocking`), acotado por el arranque del
/// residente más el presupuesto del testigo. Readiness (enlazado + motor
/// construido) queda así desacoplado del pre-calentamiento: un warmup fallido
/// o vencido degrada —pero no derriba— el daemon.
///
/// `guard` es la guardia opaca del bloqueo de ciclo de vida que el lanzador
/// tomó para este proceso: se suelta justo después de registrar el daemon,
/// porque desde ese momento lo alcanza la parada de las operaciones. Si el
/// arranque falla antes, se suelta al devolver el error.
pub async fn run_daemon_server(
    addr: SocketAddr,
    warm_voice: VoiceName,
    voices: VoiceStore,
    speech: SpeechStore,
    guard: Option<Box<dyn Send>>,
) -> anyhow::Result<()> {
    let (listener, bound, state) = prepare_server(addr, &warm_voice, voices, speech)
        .await
        .map_err(anyhow::Error::new)?;
    avi_shared::diag_trace::mark("child.prepare_server.done");
    #[cfg(unix)]
    let (mut sigterm, mut sighup, mut sigint) = {
        use tokio::signal::unix::{signal, SignalKind};
        let subscribe = |kind| {
            signal(kind).map_err(|e| StartupError::Failed {
                message: format!("No se pudo suscribir una señal del sistema: {e}"),
            })
        };
        (
            subscribe(SignalKind::terminate())?,
            subscribe(SignalKind::hangup())?,
            subscribe(SignalKind::interrupt())?,
        )
    };
    // El daemon se registra a sí mismo con la dirección real, antes de publicar
    // `daemon.ready` y de cualquier warmup: desde que alguien puede verlo listo,
    // `daemon.pid` ya lo nombra. Sin identidad observable o con otro daemon vivo
    // registrado el arranque falla y no sirve.
    state
        .registry
        .register_daemon(&bound)
        .map_err(|e| StartupError::Failed {
            message: e.to_string(),
        })
        .map_err(anyhow::Error::new)?;
    drop(guard);
    state.set_graphic_port(bound.port());
    let app = build_router_with_state(state.clone());
    avi_term::line::write_out_line(&format!("Daemon nativo escuchando en http://{bound}"));

    // Transporte flag+fichero: si el padre designó fichero ready
    // (`--ready-file`), publicar la `addr` real tras enlazar y cargar el
    // estado, y el estado warm tras el warmup. Escritura atómica; el evento en
    // stderr se conserva como diagnóstico redundante. Sin flag no se escribe
    // nada.
    let ready_file: Option<std::path::PathBuf> =
        std::env::var_os(READY_FILE_ENV).map(std::path::PathBuf::from);
    if let Some(ref path) = ready_file {
        write_ready_file(path, &bound, "warming")
            .map_err(|e| StartupError::Failed {
                message: e.to_string(),
            })
            .map_err(anyhow::Error::new)?;
    }

    // Warmup en segundo plano: `synthesize` es síncrono, por lo que corre en
    // `spawn_blocking` para no bloquear el runtime async del servidor.
    // `warm_voice_engine` gestiona el estado `warm` y queda acotado por el
    // arranque del residente más el presupuesto del testigo; un fallo o
    // vencimiento deja `warm_failed` con la causa y no aborta el arranque.
    // Readiness por señal: el arranque emite el evento "ligado + warm"
    // (puerto real + estado) tras bind y warmup. El fichero ready (arriba) es
    // el transporte que consumen los llamantes con espera acotada; la línea
    // `avi-daemon-ready warm=<estado> addr=<real>` en stderr es diagnóstico
    // redundante (stdout queda reservado al anuncio de ligado).
    let warm_state = state.clone();
    let ready_ok = ready_file.clone();
    tokio::task::spawn_blocking(move || {
        let warm = match warm_voice_engine(&warm_state, &warm_voice) {
            Ok(()) => "warm",
            Err(_) => "warm_failed",
        };
        eprintln!("avi-daemon-ready warm={} addr={}", warm, bound);
        if let Some(path) = ready_ok.as_ref() {
            // El daemon ya está listo y sirviendo: un fallo al actualizar el
            // estado `warm` no tumba el arranque, pero queda escrito.
            if let Err(e) = write_ready_file(path, &bound, warm) {
                eprintln!("aviso: {e}");
            }
        }
    });

    // El shutdown se dispara por la misma ruta desde POST `/shutdown` y desde
    // señales del sistema (Ctrl+C / SIGTERM / SIGHUP): `tts_engine.shutdown()` mata el
    // árbol preciso del residente (liberando sus conexiones HTTP keep-alive) y
    // luego `notify_one()` despierta esta future (o la señal completa el
    // select directamente tras el mismo `shutdown()`). Al no quedar conexiones
    // vivas del residente, `axum::serve` retorna de forma natural y el runtime
    // termina cerrando los `Drop` del `Arc<DaemonState>` compartido → cierre
    // limpio sin `process::exit` (que no termina fiablemente el proceso en
    // Windows cuando el runtime está dentro de `axum::serve`).
    // `serve` cierra por esta ruta, y solo por ella: el handler de terminación del
    // CLI cede mientras se sirve, porque `tokio` encadena el handler previo de cada
    // señal y, si interviniera, saldría con `terminate(130)` sin ejecutar ningún
    // `Drop` y podría adelantarse al cierre del motor residente. Por eso `serve`
    // atiende por sí mismo las tres señales de terminación de Unix, SIGHUP incluida.
    let closing_state = state.clone();
    let shutdown = async move {
        // El `select!` resuelve al primer evento de cierre y no reintenta: la
        // espera es de un solo disparo, sin bucle.
        #[cfg(unix)]
        {
            tokio::select! {
                _ = state.shutdown_notify.notified() => {}
                _ = sigint.recv() => {
                    drain_active_session(&state, state.session_drain_stall_cap).await;
                    state.tts_engine.shutdown();
                }
                _ = sigterm.recv() => {
                    drain_active_session(&state, state.session_drain_stall_cap).await;
                    state.tts_engine.shutdown();
                }
                _ = sighup.recv() => {
                    drain_active_session(&state, state.session_drain_stall_cap).await;
                    state.tts_engine.shutdown();
                }
            }
        }
        #[cfg(not(unix))]
        {
            tokio::select! {
                _ = state.shutdown_notify.notified() => {}
                _ = tokio::signal::ctrl_c() => {
                    drain_active_session(&state, state.session_drain_stall_cap).await;
                    state.tts_engine.shutdown();
                }
            }
        }
    };
    let served = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    // Cierre ordenado del motor en toda salida de `serve`, también ante un
    // error: mata al residente y espera su muerte antes de terminar y antes de
    // cualquier reinicio en proceso de `run_supervised`, que reescribe el
    // registro sin residente. El warmup en segundo plano puede conservar el
    // estado compartido, así que el cierre no depende de soltarlo.
    closing_state.tts_engine.close();
    // Con el motor muerto nadie usa ya el scratch: se libera aquí y no al
    // terminar el proceso, porque el supervisor puede reiniciar `serve` en proceso.
    avi_process::scratch::release();
    served?;
    Ok(())
}

/// Umbral de tiempo mínimo de ejecución antes de considerar que una iteración
/// del daemon realizó progreso, para el watchdog del bucle de supervisión.
const SUPERVISION_PROGRESS_MIN: std::time::Duration = std::time::Duration::from_secs(10);

/// Número máximo de caídas rápidas consecutivas (sin progreso) antes de abortar
/// el bucle de supervisión con fallo explícito.
const SUPERVISION_STREAK_MAX: u32 = 3;

/// Si `err` es un fallo previo a estar listo y el padre designó fichero ready,
/// publica en él el registro de fallo para que el padre salga con su causa.
fn publish_startup_failure(err: &anyhow::Error) {
    if let (Some(startup), Some(path)) = (
        err.downcast_ref::<StartupError>(),
        std::env::var_os(READY_FILE_ENV),
    ) {
        // El error original es el que se devuelve; si el registro de fallo no
        // se puede publicar, el motivo queda escrito junto a él.
        if let Err(e) = write_ready_failure(std::path::Path::new(&path), startup) {
            eprintln!("aviso: {e}");
        }
    }
    avi_shared::diag_trace::mark("child.failure_handled");
}

/// Ejecuta el daemon con supervisión configurable de reinicios.
///
/// Un fallo previo a estar listo (`StartupError`: puerto ocupado, voz de
/// warmup inexistente, fallo al cargar el estado) antes de que el daemon haya
/// servido alguna vez es de configuración: se publica en el fichero ready y se
/// devuelve sin reintentar, en ambos modos. La supervisión solo recupera
/// caídas de un daemon que llegó a servir.
///
/// Si `auto_restart` es `false`, ejecuta `run_daemon_server` una sola vez.
/// Si es `true`, reintenta hasta `max_retries` veces tras un fallo no graceful
/// (crash) con backoff exponencial `500ms * 2^(retries-1)` capado a 4s, precedido de
/// reclamo activo del árbol propio previo con deadline y verificación: antes de
/// reintentar se espera (hasta 5 s, sondeo 200 ms) a que el puerto quede libre
/// (el `Drop` de la iteración previa ya mató el árbol preciso del residente;
/// sin kill global por imagen ni otra instancia) y se registra muerte + puerto
/// libre o sigue-ocupado; el siguiente `bind` lo confirma.
/// Un apagado graceful vía `shutdown_notify` (`daemon stop`) no reintenta y retorna `Ok`.
/// El reclamo activo matar-y-rearrancar ante otra instancia vive en el CLI
/// (`daemon start`): `serve` nunca mata a otra instancia sana.
///
/// `guard` solo acompaña a la primera iteración, que la suelta al registrarse:
/// en los reinicios en proceso el daemon ya está registrado y no queda guardia.
pub async fn run_supervised(
    addr: SocketAddr,
    auto_restart: bool,
    max_retries: u32,
    warm_voice: VoiceName,
    voices: VoiceStore,
    speech: SpeechStore,
    guard: Option<Box<dyn Send>>,
) -> anyhow::Result<()> {
    let mut guard = guard;
    if !auto_restart {
        let result = run_daemon_server(addr, warm_voice, voices, speech, guard).await;
        if let Err(ref e) = result {
            publish_startup_failure(e);
        }
        return result;
    }
    // Watchdog del bucle de supervisión (acotado a este bucle, primitivas
    // portables `Instant`): una vida del daemon menor a `SUPERVISION_PROGRESS_MIN`
    // cuenta como caída rápida (sin progreso); `SUPERVISION_STREAK_MAX` caídas
    // rápidas seguidas abortan con fallo ruidoso en vez de quemar `max_retries`
    // en un crash-loop silencioso. Sin falsos positivos en el camino feliz: el
    // apagado graceful retorna `Ok` antes de contar, y una vida larga resetea
    // la racha (la patología de cola de los tests la corrige el reloj tras
    // locks del harness, no este watchdog). Los fallos previos a estar listo
    // no llegan a este conteo: se devuelven antes (ver abajo).
    let mut fast_streak: u32 = 0;
    let mut retries: u32 = 0;
    // Verdadero en cuanto una iteración llegó a estar lista: un error que no
    // es `StartupError` solo puede salir de un servidor que ya servía.
    let mut ready_once = false;
    loop {
        let iteration_start = std::time::Instant::now();
        match run_daemon_server(
            addr,
            warm_voice.clone(),
            voices.clone(),
            speech.clone(),
            guard.take(),
        )
        .await
        {
            Ok(()) => {
                // Apagado graceful (stop) — no reintentar
                return Ok(());
            }
            Err(e) => {
                if e.downcast_ref::<StartupError>().is_none() {
                    ready_once = true;
                } else if !ready_once {
                    // Fallo de configuración antes de servir nunca: terminal.
                    // Si ya sirvió, se reintenta como una caída y no se
                    // publica nada: el registro de éxito conserva el `pid=` de
                    // este proceso, todavía vivo, y el reclamo de huérfanos
                    // lo necesita.
                    publish_startup_failure(&e);
                    return Err(e);
                }
                if retries >= max_retries {
                    return Err(e);
                }
                if iteration_start.elapsed() < SUPERVISION_PROGRESS_MIN {
                    fast_streak += 1;
                } else {
                    fast_streak = 0;
                }
                if fast_streak >= SUPERVISION_STREAK_MAX {
                    return Err(anyhow::anyhow!(
                        "Bucle de supervisión sin progreso: {} caídas con vida <{} s (último: {}). Revisa la causa raíz en vez de reintentar.",
                        fast_streak,
                        SUPERVISION_PROGRESS_MIN.as_secs(),
                        e
                    ));
                }
                retries += 1;
                // Backoff 500ms * 2^(retries-1) capado a 4000ms
                let backoff_ms = 500u64.saturating_mul(1u64 << retries.min(5).saturating_sub(1));
                let backoff_ms = backoff_ms.min(4000);
                eprintln!(
                    "Daemon falló (intento {}/{}): {} — reintentando en {}ms",
                    retries, max_retries, e, backoff_ms
                );
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
                // Reclamo activo previo al reintento: esperar con deadline
                // a que el árbol propio previo esté muerto y el puerto libre
                // antes del siguiente `bind`. Solo árbol propio previo (vía
                // `Drop` preciso, sin imagen global ni otra instancia sana).
                {
                    let start = std::time::Instant::now();
                    let limit = std::time::Duration::from_secs(5);
                    loop {
                        if std::net::TcpListener::bind(addr).is_ok() {
                            // Puerto libre: el test-listener se cierra al dropearse.
                            eprintln!(
                                "Daemon: árbol previo muerto y puerto {} libre antes del reintento ({}/{})",
                                addr, retries, max_retries
                            );
                            break;
                        }
                        if start.elapsed() >= limit {
                            eprintln!(
                                "Daemon: el puerto {} sigue ocupado tras la caída (deadline 5 s); se reintenta igualmente ({}/{})",
                                addr, retries, max_retries
                            );
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    }
                }
            }
        }
    }
}

/// Pruebas unitarias del daemon.
///
/// Las pruebas de contrato usan un estado sin motores y validan entradas antes
/// de inferencia; las pruebas de recursos usan un constructor que comprueba
/// Parakeet antes de cargar el estado de producción, que exige los modelos obligatorios.
/// Las pruebas con recursos externos declaran `#[ignore = "requiere …"]`.
/// Activar un feature no convierte una prueba de contrato en prueba de recursos.
#[cfg(test)]
mod tests {
    use super::*;

    /// Con todos los modelos obligatorios provisionados y Silero VAD, opcional al
    /// arrancar, ausente, el arranque no echa nada en falta; si falta uno
    /// obligatorio, lo nombra.
    #[test]
    fn startup_does_not_require_the_optional_silero_model() {
        let dir = tempfile::tempdir().unwrap();
        let store = ModelStore::at(dir.path().to_path_buf());
        for pin in avi_shared::paths::MODEL_REVISIONS
            .iter()
            .filter(|pin| !pin.startup_optional)
        {
            for file in pin.files {
                avi_store::test_support::seed_model_file(dir.path(), pin.name, file, b"pesos");
            }
        }
        assert!(!store.is_provisioned(avi_shared::paths::SILERO_VAD_MODEL));
        assert_eq!(first_missing_required_model(&store), None);

        let empty = tempfile::tempdir().unwrap();
        let empty_store = ModelStore::at(empty.path().to_path_buf());
        assert_eq!(
            first_missing_required_model(&empty_store),
            Some(avi_shared::paths::MODEL_REVISIONS[0].name)
        );
    }

    /// `Warming` → `Warm`: la etiqueta cambia y no hay causa de error.
    #[test]
    fn warm_state_transitions_to_warm() {
        let warm = std::sync::RwLock::new(WarmState::Warming);
        assert_eq!(warm.read().unwrap().label(), "warming");
        *warm.write().unwrap() = WarmState::Warm;
        assert_eq!(warm.read().unwrap().label(), "warm");
        assert!(warm.read().unwrap().error().is_none());
    }

    /// `Warming` → `Failed(causa)`: la etiqueta es `warm_failed` y conserva la causa.
    #[test]
    fn warm_state_transitions_to_failed_with_cause() {
        let warm = std::sync::RwLock::new(WarmState::Warming);
        *warm.write().unwrap() = WarmState::Failed("motor caído".to_string());
        let guard = warm.read().unwrap();
        assert_eq!(guard.label(), "warm_failed");
        assert_eq!(guard.error().as_deref(), Some("motor caído"));
    }

    /// `health_body` en warming: `status:ready`, `warm:warming`, sin `warm_error`
    /// ni claves `ct2`/`stt` (las añade `enrich_health_body` cuando hay motores
    /// residentes).
    #[test]
    fn health_body_warming_without_warm_error() {
        let body = health_body("warming", None);
        assert_eq!(body["status"], "ready");
        assert_eq!(body["warm"], "warming");
        assert_eq!(body["engine"], "rust_native");
        assert!(body.get("warm_error").is_none());
        assert!(body.get("ct2").is_none());
        assert!(body.get("stt").is_none());
    }

    /// `health_body` en fallo: incluye `warm_error` con la causa y ninguna
    /// clave `ct2`/`stt`.
    #[test]
    fn health_body_failed_includes_warm_error() {
        let body = health_body("warm_failed", Some("boom".to_string()));
        assert_eq!(body["warm"], "warm_failed");
        assert_eq!(body["warm_error"], "boom");
        assert!(body.get("ct2").is_none());
        assert!(body.get("stt").is_none());
    }

    fn bound_addr() -> SocketAddr {
        "127.0.0.1:7001".parse().unwrap()
    }

    /// El registro de éxito lleva dirección, estado, PID e identidad completa, y
    /// `read_ready_signal` lo devuelve tal cual.
    #[test]
    fn ready_success_content_round_trips_identity() {
        let identity = avi_process::ProcessIdentity {
            start: "123".to_string(),
            image: "ai-voice-interconnector.exe".to_string(),
        };
        let content =
            ready_success_content(&bound_addr(), "warming", Some(identity.clone())).unwrap();
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("daemon.ready");
        publish_ready_record(&path, &content).unwrap();

        assert_eq!(
            read_ready_signal(&path),
            Some(ReadySignal::Ready {
                addr: "127.0.0.1:7001".to_string(),
                pid: Some(std::process::id()),
                identity: Some(identity),
            })
        );
    }

    /// Sin identidad observable no se publica un registro de éxito.
    #[test]
    fn ready_success_content_requires_identity() {
        let err = ready_success_content(&bound_addr(), "warming", None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("identidad"), "{err}");
    }

    /// Un fallo de escritura del fichero ready se devuelve con la ruta y no deja
    /// registro.
    #[test]
    fn publish_ready_record_propagates_write_failure() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("sin-directorio").join("daemon.ready");
        let err = publish_ready_record(&path, "addr=127.0.0.1:1\n")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("no se pudo escribir el fichero ready"),
            "{err}"
        );
        assert!(!path.exists());
    }

    /// Un fallo del rename final se devuelve con la ruta de destino.
    #[test]
    fn publish_ready_record_propagates_rename_failure() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("daemon.ready");
        // Un directorio en el destino impide el rename del temporal sobre él.
        std::fs::create_dir(&path).unwrap();
        let err = publish_ready_record(&path, "addr=127.0.0.1:1\n")
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("no se pudo publicar el fichero ready"),
            "{err}"
        );
    }

    /// Un registro de fallo conocido con su campo ausente o malformado se lee
    /// como `Failed` con mensaje explícito, no como espera.
    #[test]
    fn read_ready_signal_reports_malformed_failure_records() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("daemon.ready");
        let cases = [
            (
                "error=port_in_use\nport=abc\n",
                "port_in_use sin un 'port=' numérico",
            ),
            ("error=port_in_use\n", "port_in_use sin un 'port=' numérico"),
            (
                "error=warm_voice_missing\n",
                "warm_voice_missing sin 'voice='",
            ),
            ("error=model_missing\n", "model_missing sin 'message='"),
            ("error=startup_failed\n", "startup_failed sin 'message='"),
        ];
        for (content, expected) in cases {
            std::fs::write(&path, content).unwrap();
            let Some(ReadySignal::Failed(StartupError::Failed { message })) =
                read_ready_signal(&path)
            else {
                panic!("{content:?} debe leerse como fallo de arranque");
            };
            assert!(message.contains(expected), "{content:?}: {message}");
        }
    }

    /// Estado del daemon con los almacenes anclados en un directorio temporal
    /// único por llamada, sin tocar el directorio de datos real. Devuelve también
    /// el directorio con dueño: el llamante lo retiene mientras use el estado y
    /// se borra al soltarse.
    fn test_state() -> (DaemonState, tempfile::TempDir) {
        let tmp = tempfile::Builder::new()
            .prefix("avi_daemon_test_state_")
            .tempdir()
            .expect("directorio temporal del estado");
        let state = DaemonState::for_contract_tests(
            VoiceStore::at(tmp.path().join("voices")),
            SpeechStore::at(tmp.path().join("speech")),
        )
        .expect("daemon state");
        (state, tmp)
    }

    /// `translate_resident` clasifica los fallos sin motores: con el modelo ausente
    /// del almacén informa `model_missing`; con el modelo provisionado pero un
    /// estado sin motores residentes informa `daemon_error`. El almacén de
    /// modelos es un directorio temporal propio, no la caché del usuario.
    #[cfg(feature = "native-translation")]
    #[test]
    fn translate_resident_classifies_missing_model_and_missing_engines() {
        let tmp = tempfile::tempdir().expect("directorio temporal");
        let models = tmp.path().join("models");
        let state_with = |store: ModelStore| {
            DaemonState::assemble(
                VoiceStore::at(tmp.path().join("voices")),
                SpeechStore::at(tmp.path().join("speech")),
                SessionStore::at(tmp.path().join("sessions")),
                store,
                DaemonEngines {
                    tts_engine: Qwen3TtsEngine::new(None).expect("motor TTS sin binario"),
                    registry: Arc::new(registry::DaemonRegistry::new(tmp.path().join("daemon"))),
                    inference_engines: None,
                },
            )
            .expect("estado de prueba")
        };

        let missing =
            translate_resident(&state_with(ModelStore::at(models.clone())), "es-en", "hola")
                .expect_err("sin snapshot no se puede traducir");
        assert_eq!(missing.reason, "model_missing");

        let store = ModelStore::at(models);
        let snapshot = store
            .model_snapshot_path(&avi_shared::paths::translation_model_name("es-en"))
            .expect("el modelo tiene pin");
        std::fs::create_dir_all(&snapshot).expect("snapshot de prueba");
        for file in [
            "config.json",
            "model.bin",
            "shared_vocabulary.json",
            "source.spm",
            "target.spm",
        ] {
            std::fs::write(snapshot.join(file), b"x").expect("fichero del snapshot");
        }
        let no_engines = translate_resident(&state_with(store), "es-en", "hola")
            .expect_err("sin motores residentes no se puede traducir");
        assert_eq!(no_engines.reason, "daemon_error");
    }

    /// Router expone `/health` y endpoints `/translate`, `/voices/clone`, `/dub` (7 rutas públicas)
    #[test]
    fn build_router_exposes_new_endpoints() {
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        // El router debe construirse sin panic con el estado del daemon; la
        // existencia de cada ruta se ejercita en los tests de handlers (p. ej.
        // `dub_handler_audio_missing`), no vía el `Debug` del `Router` — axum no
        // expone ahí los paths registrados.
        let _router = build_router_with_state(state);
    }

    /// `with_heartbeats` entrega el resultado del trabajo inmediato (sin
    /// exigir latidos cuando el trabajo es más rápido que el intervalo).
    #[tokio::test]
    async fn with_heartbeats_delivers_immediate_result() {
        let (tx, _rx) = tokio::sync::mpsc::channel::<String>(32);
        let work = tokio::task::spawn_blocking(|| 42u32);
        let res = with_heartbeats(&tx, "test", work)
            .await
            .expect("sin desconexión hay resultado");
        assert_eq!(res.expect("join ok"), 42);
    }

    /// Ante desconexión del cliente (`rx` dropeado) el trabajo se aborta
    /// y se retorna `None` sin esperar su completitud (sin reloj ajustado: el
    /// trabajo dormiría 30 s y el retorno debe llegar muy antes).
    #[tokio::test]
    async fn with_heartbeats_aborts_on_disconnect() {
        let (tx, rx) = tokio::sync::mpsc::channel::<String>(32);
        drop(rx);
        let work = tokio::task::spawn_blocking(|| {
            std::thread::sleep(std::time::Duration::from_secs(2));
            1u32
        });
        let start = std::time::Instant::now();
        let res = with_heartbeats(&tx, "test", work).await;
        assert!(res.is_none(), "desconectado debe abortar con None");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "el aborto no espera al trabajo: {:?}",
            start.elapsed()
        );
    }

    /// Durante un trabajo con duración suficiente se emite al menos un latido `heartbeat`
    /// con la etapa (cota holgada: intervalo 500 ms; el margen absorbe
    /// planificación lenta sin falsos positivos).
    #[tokio::test]
    async fn with_heartbeats_emits_heartbeat_during_long_work() {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(32);
        let work = tokio::task::spawn_blocking(|| {
            std::thread::sleep(std::time::Duration::from_millis(800));
            "hecho"
        });
        let res = with_heartbeats(&tx, "test_stage", work)
            .await
            .expect("sin desconexión hay resultado");
        assert_eq!(res.expect("join ok"), "hecho");
        drop(tx);
        let mut heartbeats = 0;
        while let Some(line) = rx.recv().await {
            let ev: Value = serde_json::from_str(&line).expect("cada evento es JSON");
            if ev["event"] == "heartbeat" {
                assert_eq!(ev["stage"], "test_stage");
                heartbeats += 1;
            }
        }
        assert!(
            heartbeats >= 1,
            "trabajo de 2 s debe latir al menos una vez"
        );
    }

    /// Un trabajo que termina antes del primer latido anuncia igualmente su
    /// etapa con un `progress`, para que el cliente muestre la fase.
    #[tokio::test]
    async fn with_heartbeats_announces_the_stage_of_a_fast_work() {
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(32);
        let work = tokio::task::spawn_blocking(|| "hecho");
        let res = with_heartbeats(&tx, "translate", work)
            .await
            .expect("sin desconexión hay resultado");
        assert_eq!(res.expect("join ok"), "hecho");
        drop(tx);
        let first: Value =
            serde_json::from_str(&rx.recv().await.expect("un evento")).expect("evento JSON");
        assert_eq!(first["event"], "progress");
        assert_eq!(first["stage"], "translate");
    }

    /// Latido corto y márgenes de milisegundos para probar la fase de síntesis.
    const TEST_HEARTBEAT: std::time::Duration = std::time::Duration::from_millis(20);

    /// Vacía los eventos ya emitidos y los devuelve parseados.
    fn drain_events(rx: &mut tokio::sync::mpsc::Receiver<String>) -> Vec<Value> {
        let mut events = Vec::new();
        while let Ok(line) = rx.try_recv() {
            events.push(serde_json::from_str(&line).expect("cada evento es JSON"));
        }
        events
    }

    /// Espera a que el canal entregue al menos `target` latidos de la etapa
    /// `stage`, con `deadline` como límite duro, y devuelve todos los eventos
    /// leídos hasta ese momento (los que sobren, para las aserciones
    /// posteriores).
    ///
    /// El hecho que espera es «llegaron N latidos de esta etapa», no «ha pasado
    /// un tiempo»: por eso sondea el canal en vez de dormir, y por eso al
    /// agotarse el plazo falla diciendo cuántos llegaron y en cuánto.
    async fn wait_for_heartbeats(
        rx: &mut tokio::sync::mpsc::Receiver<String>,
        stage: &str,
        target: usize,
        deadline: std::time::Duration,
    ) -> Vec<Value> {
        let limit = std::time::Instant::now() + deadline;
        let mut events = Vec::new();
        let mut seen = 0usize;
        while seen < target {
            let remaining = limit.saturating_duration_since(std::time::Instant::now());
            let line = tokio::time::timeout(remaining, rx.recv())
                .await
                .unwrap_or_else(|_| {
                    panic!(
                        "no llegaron {target} latidos de la etapa `{stage}` en {deadline:?} \
                         (llegaron {seen})"
                    )
                })
                .expect("la fase sigue viva: su emisor no debe cerrarse antes de los latidos");
            let event: Value = serde_json::from_str(&line).expect("cada evento es JSON");
            if event["event"] == "heartbeat" && event["stage"] == stage {
                seen += 1;
            }
            events.push(event);
        }
        events
    }

    fn heartbeats_with_stage(events: &[Value], stage: &str) -> usize {
        events
            .iter()
            .filter(|e| e["event"] == "heartbeat" && e["stage"] == stage)
            .count()
    }

    /// Mientras otra síntesis retiene el lock, la fase emite latidos `queued` y,
    /// al soltarse, ejecuta el trabajo y entrega su resultado.
    #[tokio::test]
    async fn synthesis_phase_emits_queued_heartbeats_while_lock_held() {
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        state.set_warm();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let guard = state.synthesis_lock.lock().await;
        let phase_state = state.clone();
        let phase = tokio::spawn(async move {
            run_synthesis_phase_with(
                &tx,
                &phase_state,
                std::time::Duration::from_secs(5),
                TEST_HEARTBEAT,
                std::time::Duration::from_secs(1),
                |_cancel, _signal| Ok(7u32),
            )
            .await
        });
        // No se duerme a ciegas: se espera a que la fase haya emitido los dos
        // latidos `queued` que este test afirma, y solo entonces se suelta el
        // lock. Un plazo fijo dependería de que la máquina llegue a esos 150 ms.
        let mut events =
            wait_for_heartbeats(&mut rx, "queued", 2, std::time::Duration::from_secs(5)).await;
        drop(guard);
        let res = phase.await.expect("join").expect("hay resultado");
        assert_eq!(res.expect("el trabajo termina bien"), 7);
        events.extend(drain_events(&mut rx));
        assert!(heartbeats_with_stage(&events, "queued") >= 2);
        assert_eq!(heartbeats_with_stage(&events, "warming"), 0);
    }

    /// Si el daemon está calentando, la espera del lock late con `warming`.
    #[tokio::test]
    async fn synthesis_phase_emits_warming_stage_during_warmup() {
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        state.set_warming();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let guard = state.synthesis_lock.lock().await;
        let phase_state = state.clone();
        let phase = tokio::spawn(async move {
            run_synthesis_phase_with(
                &tx,
                &phase_state,
                std::time::Duration::from_secs(5),
                TEST_HEARTBEAT,
                std::time::Duration::from_secs(1),
                |_cancel, _signal| Ok(1u32),
            )
            .await
        });
        // Igual que arriba: se espera el hecho (los latidos `warming`), no un
        // tiempo, antes de soltar el lock.
        let mut events =
            wait_for_heartbeats(&mut rx, "warming", 2, std::time::Duration::from_secs(5)).await;
        drop(guard);
        assert!(phase.await.expect("join").is_some());
        events.extend(drain_events(&mut rx));
        assert!(heartbeats_with_stage(&events, "warming") >= 2);
        assert_eq!(heartbeats_with_stage(&events, "queued"), 0);
    }

    /// Un trabajo más largo que varios latidos, pero dentro del presupuesto,
    /// mantiene los latidos `synthesis` y termina con `Ok`.
    ///
    /// El trabajo no «dura» 150 ms: espera a que la prueba lo suelte, y la
    /// prueba lo suelta cuando ha visto tres latidos. Así los tres latidos son
    /// un hecho observado y no una consecuencia de acertar con una duración.
    #[tokio::test]
    async fn synthesis_phase_slow_job_keeps_heartbeats_and_succeeds() {
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let (release, hold) = std::sync::mpsc::channel::<()>();
        let phase_state = state.clone();
        let phase = tokio::spawn(async move {
            run_synthesis_phase_with(
                &tx,
                &phase_state,
                std::time::Duration::from_secs(5),
                TEST_HEARTBEAT,
                std::time::Duration::from_secs(1),
                move |_cancel, _signal| {
                    // Bloquea el hilo del trabajo hasta que la prueba lo libera.
                    hold.recv().map_err(|_| {
                        anyhow::anyhow!("la prueba soltó el trabajo antes de tiempo")
                    })?;
                    Ok("listo")
                },
            )
            .await
        });
        let mut events =
            wait_for_heartbeats(&mut rx, "synthesis", 3, std::time::Duration::from_secs(5)).await;
        release
            .send(())
            .expect("el trabajo sigue esperando a que lo liberen");
        let res = phase.await.expect("join").expect("hay resultado");
        assert_eq!(res.expect("el trabajo termina bien"), "listo");
        events.extend(drain_events(&mut rx));
        assert!(heartbeats_with_stage(&events, "synthesis") >= 3);
    }

    /// Espera a que el canal entregue un `progress` de la etapa `stage`, con
    /// `deadline` como límite duro, y devuelve todos los eventos leídos hasta
    /// él, incluido ese.
    async fn wait_for_progress(
        rx: &mut tokio::sync::mpsc::Receiver<String>,
        stage: &str,
        deadline: std::time::Duration,
    ) -> Vec<Value> {
        let limit = std::time::Instant::now() + deadline;
        let mut events = Vec::new();
        loop {
            let remaining = limit.saturating_duration_since(std::time::Instant::now());
            let line = tokio::time::timeout(remaining, rx.recv())
                .await
                .unwrap_or_else(|_| panic!("no llegó `progress` de la etapa `{stage}`"))
                .expect("la fase sigue viva: su emisor no debe cerrarse antes");
            let event: Value = serde_json::from_str(&line).expect("cada evento es JSON");
            let found = event["event"] == "progress" && event["stage"] == stage;
            events.push(event);
            if found {
                return events;
            }
        }
    }

    /// Etapas de los eventos `progress`, en orden.
    fn progress_stages(events: &[Value]) -> Vec<String> {
        events
            .iter()
            .filter(|e| e["event"] == "progress")
            .map(|e| e["stage"].as_str().expect("stage es texto").to_string())
            .collect()
    }

    /// Con el lock libre, el primer evento de la fase es `progress{synthesis}`.
    #[tokio::test]
    async fn synthesis_phase_announces_synthesis_immediately_when_lock_is_free() {
        let (state, _dir) = test_state();
        state.set_warm();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let res = run_synthesis_phase_with(
            &tx,
            &state,
            std::time::Duration::from_secs(5),
            TEST_HEARTBEAT,
            std::time::Duration::from_secs(1),
            |_cancel, _signal| Ok(()),
        )
        .await;
        assert!(res.expect("hay resultado").is_ok());
        let events = drain_events(&mut rx);
        assert_eq!(events[0]["event"], "progress");
        assert_eq!(events[0]["stage"], "synthesis");
        assert_eq!(progress_stages(&events), ["synthesis"]);
    }

    /// Con el lock tomado, el primer evento llega antes de cualquier latido y es
    /// `progress{queued}`; al soltarlo llega `progress{synthesis}`. Sin
    /// `set_warm()`, el primer evento es `progress{warming}`.
    #[tokio::test]
    async fn synthesis_phase_announces_the_wait_before_any_heartbeat() {
        for (warm, expected_wait) in [(true, "queued"), (false, "warming")] {
            let (state, _dir) = test_state();
            let state = Arc::new(state);
            if warm {
                state.set_warm();
            }
            let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
            let guard = state.synthesis_lock.lock().await;
            let phase_state = state.clone();
            let phase = tokio::spawn(async move {
                run_synthesis_phase_with(
                    &tx,
                    &phase_state,
                    std::time::Duration::from_secs(5),
                    TEST_HEARTBEAT,
                    std::time::Duration::from_secs(1),
                    |_cancel, _signal| Ok(()),
                )
                .await
            });
            let first: Value = serde_json::from_str(
                &tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
                    .await
                    .expect("llega un primer evento")
                    .expect("la fase sigue viva"),
            )
            .expect("evento JSON");
            assert_eq!(first["event"], "progress", "{first}");
            assert_eq!(first["stage"], expected_wait, "{first}");
            let mut events = vec![first];
            events.extend(
                wait_for_heartbeats(&mut rx, expected_wait, 1, std::time::Duration::from_secs(5))
                    .await,
            );
            drop(guard);
            assert!(phase.await.expect("join").is_some());
            events.extend(drain_events(&mut rx));
            assert_eq!(progress_stages(&events), [expected_wait, "synthesis"]);
        }
    }

    /// Si el trabajo avisa que carga la voz, la fase emite
    /// `progress{loading_voice}`, los latidos siguientes son `loading_voice`
    /// hasta que el trabajo avisa el fin, y entonces llega `progress{synthesis}`.
    #[tokio::test]
    async fn synthesis_phase_reports_loading_voice_and_returns_to_synthesis() {
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        state.set_warm();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let (release_load, hold_load) = std::sync::mpsc::channel::<()>();
        let (release_end, hold_end) = std::sync::mpsc::channel::<()>();
        let phase_state = state.clone();
        let phase = tokio::spawn(async move {
            run_synthesis_phase_with(
                &tx,
                &phase_state,
                std::time::Duration::from_secs(5),
                TEST_HEARTBEAT,
                std::time::Duration::from_secs(1),
                move |_cancel, signal| {
                    signal
                        .loading_voice
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                    signal.changed.notify_one();
                    hold_load.recv().map_err(|_| {
                        anyhow::anyhow!("la prueba soltó el trabajo antes de tiempo")
                    })?;
                    signal
                        .loading_voice
                        .store(false, std::sync::atomic::Ordering::SeqCst);
                    signal.changed.notify_one();
                    hold_end.recv().map_err(|_| {
                        anyhow::anyhow!("la prueba soltó el trabajo antes de tiempo")
                    })?;
                    Ok(())
                },
            )
            .await
        });
        let mut events = wait_for_heartbeats(
            &mut rx,
            "loading_voice",
            2,
            std::time::Duration::from_secs(5),
        )
        .await;
        release_load.send(()).expect("el trabajo sigue esperando");
        events.extend(
            wait_for_progress(&mut rx, "synthesis", std::time::Duration::from_secs(5)).await,
        );
        release_end.send(()).expect("el trabajo sigue esperando");
        assert!(phase.await.expect("join").is_some());
        events.extend(drain_events(&mut rx));
        assert_eq!(
            progress_stages(&events),
            ["synthesis", "loading_voice", "synthesis"]
        );
        // Entre `progress{loading_voice}` y el `progress{synthesis}` final solo
        // hay latidos `loading_voice`; ninguno `synthesis` llega tarde.
        let loading = events
            .iter()
            .position(|e| e["event"] == "progress" && e["stage"] == "loading_voice")
            .expect("hay progress loading_voice");
        let back = events
            .iter()
            .rposition(|e| e["event"] == "progress" && e["stage"] == "synthesis")
            .expect("hay progress synthesis final");
        assert!(loading < back);
        assert!(events[loading + 1..back]
            .iter()
            .all(|e| e["event"] == "heartbeat" && e["stage"] == "loading_voice"));
    }

    /// Espera en el hilo del trabajo hasta ver la bandera de cancelación (con un
    /// tope de 2 s) y deja constancia en `seen` de si la vio.
    fn wait_for_cancel(
        cancel: &std::sync::atomic::AtomicBool,
        seen: &std::sync::atomic::AtomicBool,
    ) {
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(2) {
            if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Espera (con tope) a que el trabajo registre que vio la cancelación.
    async fn assert_job_saw_cancel(seen: &std::sync::atomic::AtomicBool) {
        let start = std::time::Instant::now();
        while !seen.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(1),
                "el trabajo debe ver la cancelación"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// Al vencer el presupuesto la fase emite `synthesis_timeout` y activa la
    /// cancelación del trabajo, tanto por el deadline como por el timeout
    /// tipado que devuelve el propio trabajo.
    #[tokio::test]
    async fn synthesis_phase_timeout_cancels_job_and_emits_reason() {
        let (state, _dir) = test_state();

        // Deadline de la fase: el trabajo tarda más que presupuesto + margen.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let seen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let job_seen = seen.clone();
        let res = run_synthesis_phase_with(
            &tx,
            &state,
            std::time::Duration::from_millis(50),
            TEST_HEARTBEAT,
            std::time::Duration::from_millis(50),
            move |cancel, _signal| {
                wait_for_cancel(&cancel, &job_seen);
                Ok(())
            },
        )
        .await;
        assert!(res.is_none());
        assert_job_saw_cancel(&seen).await;
        let events = drain_events(&mut rx);
        let error = events
            .iter()
            .find(|e| e["event"] == "error")
            .expect("hay evento de error");
        assert_eq!(error["reason"], "synthesis_timeout");
        assert!(error["message"].as_str().unwrap().contains("presupuesto"));

        // Timeout tipado del residente: llega antes que el deadline de la fase.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<String>(64);
        let cancel_seen = Arc::new(std::sync::Mutex::new(None));
        let job_cancel_seen = cancel_seen.clone();
        let res = run_synthesis_phase_with(
            &tx,
            &state,
            std::time::Duration::from_secs(5),
            TEST_HEARTBEAT,
            std::time::Duration::from_secs(1),
            move |cancel, _signal| {
                *job_cancel_seen.lock().unwrap() = Some(cancel);
                Err::<(), _>(anyhow::Error::new(avi_tts::SynthesisTimeout {
                    budget: std::time::Duration::from_secs(5),
                }))
            },
        )
        .await;
        assert!(res.is_none());
        let flag = cancel_seen
            .lock()
            .unwrap()
            .take()
            .expect("el trabajo corrió");
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
        let events = drain_events(&mut rx);
        assert!(events
            .iter()
            .any(|e| e["event"] == "error" && e["reason"] == "synthesis_timeout"));
    }

    /// Una síntesis correcta devuelve el estado a `warm` aunque el último warmup
    /// hubiera fallado.
    #[tokio::test]
    async fn synthesis_phase_success_marks_warm() {
        let (state, _dir) = test_state();
        state.set_warm_failed("fallo previo".to_string());
        let (tx, _rx) = tokio::sync::mpsc::channel::<String>(64);
        let res = run_synthesis_phase_with(
            &tx,
            &state,
            std::time::Duration::from_secs(5),
            TEST_HEARTBEAT,
            std::time::Duration::from_secs(1),
            |_cancel, _signal| Ok(()),
        )
        .await;
        assert!(res.expect("hay resultado").is_ok());
        let (label, error) = state.warm_snapshot();
        assert_eq!(label, "warm");
        assert!(error.is_none());
    }

    /// Si el cliente se desconecta, la fase retorna `None` sin esperar al
    /// trabajo, tanto en la cola como durante la síntesis, y en este último
    /// caso activa la cancelación del trabajo.
    #[tokio::test]
    async fn synthesis_phase_disconnect_cancels_job() {
        let (state, _dir) = test_state();
        let state = Arc::new(state);

        // Desconexión durante la espera del lock.
        let (tx, rx) = tokio::sync::mpsc::channel::<String>(64);
        let guard = state.synthesis_lock.lock().await;
        drop(rx);
        let res = run_synthesis_phase_with(
            &tx,
            &state,
            std::time::Duration::from_secs(5),
            TEST_HEARTBEAT,
            std::time::Duration::from_secs(1),
            |_cancel, _signal| -> anyhow::Result<()> { panic!("no debe arrancar el trabajo") },
        )
        .await;
        assert!(res.is_none());
        drop(guard);

        // Desconexión durante la síntesis: no espera al trabajo y lo cancela.
        let (tx, rx) = tokio::sync::mpsc::channel::<String>(64);
        let dropper = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            drop(rx);
        });
        let seen = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let job_seen = seen.clone();
        let start = std::time::Instant::now();
        let res = run_synthesis_phase_with(
            &tx,
            &state,
            std::time::Duration::from_secs(30),
            TEST_HEARTBEAT,
            std::time::Duration::from_secs(1),
            move |cancel, _signal| {
                wait_for_cancel(&cancel, &job_seen);
                Ok(())
            },
        )
        .await;
        dropper.await.expect("join");
        assert!(res.is_none());
        assert!(start.elapsed() < std::time::Duration::from_secs(1));
        assert_job_saw_cancel(&seen).await;
    }

    /// Dub sin `audio_b64` responde 400 con el `reason` de contrato `usage_error`
    #[tokio::test]
    async fn dub_handler_audio_missing() {
        let (status, body) = post_json("/dub", json!({"voice": "default"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["reason"], "usage_error");
    }

    /// Dub handler rechaza con 400 `audio_too_long` un audio que supera el tope.
    /// Es contrato, pero el `cfg` no es de clase: la validación vive en el bloque
    /// `#[cfg(feature = "native-stt")]` de `dub_handler` (sin el feature la ruta
    /// responde `stt_unsupported`), así que la aserción solo existe con el feature.
    #[cfg(feature = "native-stt")]
    #[tokio::test]
    async fn dub_handler_audio_too_long() {
        use axum::body::Body;
        use base64::Engine;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        let app = build_router_with_state(state);
        // 41 s de silencio PCM 16 kHz mono (i16 little-endian).
        let silence = vec![0u8; 41 * 16_000 * 2];
        let body = json!({
            "audio_b64": base64::engine::general_purpose::STANDARD.encode(silence),
            "voice": "default",
            "source_language": "es",
            "target_language": "es",
        });
        let req = axum::http::Request::builder()
            .uri("/dub")
            .method(axum::http::Method::POST)
            .header("host", "127.0.0.1:8765")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["reason"], "audio_too_long");
    }

    /// Una petición de transcripción sin `audio_b64` es un error de invocación.
    #[test]
    fn validate_transcribe_missing_audio_is_usage_error() {
        let result = validate_transcribe_input(&json!({ "source_language": "es" }));
        assert_eq!(result.err().map(|e| e.reason), Some("usage_error"));
    }

    /// Un `audio_b64` que no es base64 válido es audio ilegible.
    #[test]
    fn validate_transcribe_bad_base64_is_invalid_audio() {
        let result = validate_transcribe_input(&json!({ "audio_b64": "%%% no es base64 %%%" }));
        assert_eq!(result.err().map(|e| e.reason), Some("invalid_audio"));
    }

    /// Codifica `samples` muestras de silencio PCM i16 como el `audio_b64` de `/transcribe`.
    fn silence_transcribe_body(samples: usize) -> Value {
        use base64::Engine;
        json!({ "audio_b64": base64::engine::general_purpose::STANDARD.encode(vec![0u8; samples * 2]) })
    }

    /// Un audio de exactamente 300 s (el tope de transcripción) se acepta.
    #[test]
    fn validate_transcribe_accepts_audio_at_limit() {
        let body = silence_transcribe_body(300 * 16_000);
        let result = validate_transcribe_input(&body);
        assert_eq!(result.map(|pcm| pcm.len()).ok(), Some(300 * 16_000));
    }

    /// Una sola muestra por encima de los 300 s se rechaza como `audio_too_long`.
    #[test]
    fn validate_transcribe_rejects_audio_over_limit() {
        let body = silence_transcribe_body(300 * 16_000 + 1);
        let result = validate_transcribe_input(&body);
        assert_eq!(result.err().map(|e| e.reason), Some("audio_too_long"));
    }

    /// Un `audio_b64` que decodifica a 0 muestras PCM se rechaza como `empty_audio`.
    #[test]
    fn validate_transcribe_empty_pcm_is_empty_audio() {
        let body = json!({ "audio_b64": "" });
        let result = validate_transcribe_input(&body);
        assert_eq!(result.err().map(|e| e.reason), Some("empty_audio"));
    }

    /// Un texto vacío o solo de espacios no se traduce.
    #[test]
    fn validate_translate_empty_text_is_empty_text() {
        let result = validate_translate_input(
            &json!({ "text": "   ", "source_language": "es", "target_language": "en" }),
        );
        assert_eq!(result.err().map(|e| e.reason), Some("empty_text"));
    }

    /// Con el mismo idioma de origen y destino no hay nada que traducir.
    #[test]
    fn validate_translate_same_language_is_same() {
        let result = validate_translate_input(
            &json!({ "text": "hola", "source_language": "es", "target_language": "es" }),
        );
        assert!(
            matches!(result, Ok(TranslateInput::Same)),
            "resultado: {result:?}"
        );
    }

    /// Idiomas distintos (`es`→`en` o `en`→`es`) se devuelven como par.
    #[test]
    fn validate_translate_distinct_languages_is_pair() {
        let result = validate_translate_input(
            &json!({ "text": "hola", "source_language": "es", "target_language": "en" }),
        );
        assert_eq!(
            result,
            Ok(TranslateInput::Pair {
                source: "es".to_string(),
                target: "en".to_string()
            })
        );
    }

    /// Un idioma fuera de `es`/`en` (incluido `es-latam`) es error de uso.
    #[test]
    fn validate_translate_unknown_language_is_usage_error() {
        for bad in ["fr", "es-latam"] {
            let result = validate_translate_input(
                &json!({ "text": "hola", "source_language": "es", "target_language": bad }),
            );
            assert_eq!(result.err().map(|e| e.reason), Some("usage_error"), "{bad}");
        }
    }

    /// Un idioma ausente, o enviado con una clave alias, es error de uso.
    #[test]
    fn validate_translate_missing_or_aliased_language_is_usage_error() {
        let bodies = [
            json!({ "text": "hola", "target_language": "en" }),
            json!({ "text": "hola", "source_language": "es" }),
            json!({ "text": "hola", "from": "es", "to": "en" }),
            json!({ "text": "hola", "source": "es", "target": "en" }),
        ];
        for body in bodies {
            let result = validate_translate_input(&body);
            assert_eq!(
                result.err().map(|e| e.reason),
                Some("usage_error"),
                "{body}"
            );
        }
    }

    /// `temperature` presente pero no numérica es error de uso; ausente es `None`.
    #[test]
    fn optional_temperature_rejects_non_numeric() {
        assert_eq!(optional_temperature(&json!({})), Ok(None));
        assert_eq!(
            optional_temperature(&json!({ "temperature": 0.5 })),
            Ok(Some(0.5))
        );
        let bad = optional_temperature(&json!({ "temperature": "alta" }));
        assert_eq!(bad.err().map(|e| e.reason), Some("usage_error"));
    }

    /// `seed` ausente es `None`; presente debe ser entero en `0..=i32::MAX`.
    #[test]
    fn optional_seed_validates_range_and_type() {
        assert_eq!(optional_seed(&json!({})), Ok(None));
        assert_eq!(optional_seed(&json!({ "seed": 7 })), Ok(Some(7)));
        assert_eq!(optional_seed(&json!({ "seed": 0 })), Ok(Some(0)));
        assert_eq!(
            optional_seed(&json!({ "seed": i32::MAX })),
            Ok(Some(i32::MAX as u64))
        );
        for bad in [
            json!(i64::from(i32::MAX) + 1),
            json!(-1),
            json!(1.5),
            json!("x"),
        ] {
            let r = optional_seed(&json!({ "seed": bad }));
            assert_eq!(r.err().map(|e| e.reason), Some("usage_error"), "{bad}");
        }
    }

    /// El motor y el estado comparten el registro: anotar un residente no borra
    /// la identidad ni la dirección del daemon del pidfile.
    #[test]
    fn engine_and_state_share_daemon_registry() {
        use avi_process::registry::{observe_pid_file, PidFileObservation};
        use avi_tts::ResidentRegistry;

        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(registry::DaemonRegistry::new(dir.path().to_path_buf()));
        let engines = DaemonEngines {
            tts_engine: Qwen3TtsEngine::new(Some(registry.clone())).unwrap(),
            registry: registry.clone(),
            #[cfg(any(feature = "native-stt", feature = "native-translation"))]
            inference_engines: None,
        };
        let state = DaemonState::assemble(
            VoiceStore::at(dir.path().join("voices")),
            SpeechStore::at(dir.path().join("speech")),
            SessionStore::at(dir.path().join("sessions")),
            ModelStore::new().unwrap(),
            engines,
        )
        .unwrap();
        assert!(Arc::ptr_eq(&registry, &state.registry));
        state
            .registry
            .register_daemon(&"127.0.0.1:7001".parse().unwrap())
            .unwrap();
        let resident = avi_process::ProcessIdentity {
            start: "1".to_string(),
            image: "qwen_tts.exe".to_string(),
        };
        registry.register(4321, &resident, 40_000).unwrap();
        let PidFileObservation::Present(file) = observe_pid_file(dir.path()) else {
            panic!("el pidfile debe existir y ser legible");
        };
        assert_eq!(file.addr.as_deref(), Some("127.0.0.1:7001"));
        assert!(file.identity.is_some());
        assert!(file.started_at.is_some());
        assert_eq!(file.resident_identity, Some(resident));
    }

    /// El estado de contrato ancla los almacenes bajo el directorio recibido:
    /// la raíz se afirma antes de inicializar para no escribir en la instalación real.
    #[test]
    fn contract_state_anchors_stores_under_given_dir() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let tmp = dir.path().to_path_buf();
        let state = DaemonState::for_contract_tests(
            VoiceStore::at(tmp.join("voices")),
            SpeechStore::at(tmp.join("speech")),
        )
        .expect("estado del daemon");
        assert!(
            state.voice_store.root().starts_with(&tmp),
            "raíz de voces fuera del temporal: {}",
            state.voice_store.root().display()
        );
        assert!(
            state.speech_store.root().starts_with(&tmp),
            "raíz de habla fuera del temporal: {}",
            state.speech_store.root().display()
        );
        state
            .voice_store
            .ensure_initialized()
            .expect("inicializar voces");
        assert!(tmp.join("voices").join("default").is_dir());
        state
            .registry
            .register_daemon(&"127.0.0.1:7001".parse().unwrap())
            .unwrap();
        assert!(tmp.join("contract-daemon/daemon.pid").exists());
        assert!(!tmp.join("daemon.pid").exists());
    }

    /// Envía un POST JSON al router y devuelve el estado y el cuerpo completo.
    async fn post_json(uri: &str, body: Value) -> (StatusCode, Vec<u8>) {
        use axum::body::Body;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        let app = build_router_with_state(state);
        let req = axum::http::Request::builder()
            .uri(uri)
            .method(axum::http::Method::POST)
            .header("host", "127.0.0.1:8765")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        let status = resp.status();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, bytes.to_vec())
    }

    /// Envía una petición con las cabeceras indicadas y devuelve el estado, la
    /// cabecera de versión, el cuerpo y el estado del daemon que la atendió.
    async fn send_with_headers(
        method: axum::http::Method,
        uri: &str,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Option<String>, Value, Arc<DaemonState>) {
        use axum::body::Body;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let (state, _dir) = test_state();
        let state = Arc::new(state);
        let mut builder = axum::http::Request::builder().uri(uri).method(method);
        for (name, value) in headers {
            builder = builder.header(*name, *value);
        }
        let resp = build_router_with_state(state.clone())
            .oneshot(builder.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        let version = resp
            .headers()
            .get(avi_shared::paths::DAEMON_SCHEMA_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, version, body, state)
    }

    /// Solo los nombres de loopback pasan, con cualquier puerto numérico o sin él.
    #[test]
    fn loopback_hosts_are_recognised() {
        for host in [
            "127.0.0.1",
            "127.0.0.1:8765",
            "localhost",
            "LOCALHOST:1",
            "[::1]",
            "[::1]:8765",
        ] {
            assert!(is_loopback_host(host), "{host}");
        }
        for host in [
            "",
            "evil.example",
            "evil.example:8765",
            "127.0.0.1.evil.example",
            "127.0.0.1:",
            "127.0.0.1:abc",
            "localhost:80:80",
            "[::1",
            "[::1]x",
            "[::2]:8765",
            "0.0.0.0:8765",
        ] {
            assert!(!is_loopback_host(host), "{host}");
        }
    }

    /// Un `Host` ajeno (DNS rebinding) se rechaza con 403, el reason propio y la
    /// cabecera de versión, y no llega a ningún handler.
    #[tokio::test]
    async fn foreign_host_is_rejected_with_403() {
        let (status, version, body, _) = send_with_headers(
            axum::http::Method::GET,
            "/health",
            &[("host", "evil.example:8765")],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(
            version.as_deref(),
            Some(json_emitter::DAEMON_SCHEMA_VERSION)
        );
        assert_eq!(body["reason"], "request_origin_rejected");
        assert_eq!(body["status"], "error");
    }

    /// Una página web envía `Origin`, aunque el `Host` sea el del daemon.
    #[tokio::test]
    async fn request_with_origin_is_rejected() {
        let (status, _, body, _) = send_with_headers(
            axum::http::Method::GET,
            "/health",
            &[
                ("host", "127.0.0.1:8765"),
                ("origin", "https://evil.example"),
            ],
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["reason"], "request_origin_rejected");
    }

    /// Sin `Host` no hay nombre que validar: se rechaza.
    #[tokio::test]
    async fn request_without_host_is_rejected() {
        let (status, _, body, _) = send_with_headers(axum::http::Method::GET, "/health", &[]).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["reason"], "request_origin_rejected");
    }

    /// Los nombres de loopback pasan el filtro, en sus tres formas.
    #[tokio::test]
    async fn loopback_hosts_reach_the_handlers() {
        for host in ["127.0.0.1:8765", "localhost:8765", "[::1]:8765"] {
            let (status, _, body, _) =
                send_with_headers(axum::http::Method::GET, "/health", &[("host", host)]).await;
            assert_eq!(status, StatusCode::OK, "{host}: {body}");
        }
    }

    /// `POST /shutdown` no lleva cuerpo, así que una página web podría enviarlo
    /// como petición simple: con un `Host` o un `Origin` ajenos no apaga el daemon.
    #[tokio::test]
    async fn shutdown_from_a_foreign_origin_does_not_stop_the_daemon() {
        for headers in [
            vec![("host", "evil.example")],
            vec![
                ("host", "127.0.0.1:8765"),
                ("origin", "https://evil.example"),
            ],
        ] {
            let (status, _, _, state) =
                send_with_headers(axum::http::Method::POST, "/shutdown", &headers).await;
            assert_eq!(status, StatusCode::FORBIDDEN);
            let stopped = tokio::time::timeout(
                std::time::Duration::from_millis(100),
                state.shutdown_notify.notified(),
            )
            .await;
            assert!(stopped.is_err(), "el rechazo no debe señalar el apagado");
        }
    }

    /// El evento `started` de `/synthesize` mide `text_length` en caracteres: «canción»
    /// tiene 7 caracteres y 8 bytes. La temperatura fuera de rango cierra el stream
    /// sin llegar al motor. El evento no lleva texto humano: solo `event` y los
    /// datos de la petición.
    #[tokio::test]
    async fn synthesize_start_event_counts_chars() {
        let (_, bytes) = post_json(
            "/synthesize",
            json!({
                "text": "canción", "voice": "default", "temperature": 5.0,
                "source_language": "es", "target_language": "es"
            }),
        )
        .await;
        let body = String::from_utf8_lossy(&bytes);
        let start: Value = body
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|ev| ev["event"] == "started")
            .expect("el stream emite el evento started");
        assert_eq!(start["text_length"], 7);
        assert!(start.get("operation").is_none());
        assert!(start.get("message").is_none());
    }

    /// Ningún mensaje del daemon lleva el prefijo que el cliente ya añade al
    /// imprimirlo: se revisa cada literal `"message"` del código fuente del daemon
    /// y del crate de sesión.
    #[test]
    fn no_message_literal_starts_with_error_prefix() {
        let prefix = format!("{}:", "Error");
        for source in [
            include_str!("lib.rs"),
            include_str!("app/mod.rs"),
            include_str!("app/api.rs"),
            include_str!("app/session_channel.rs"),
            include_str!("app/video_channel.rs"),
            include_str!("../../avi-session/src/lib.rs"),
            include_str!("../../avi-session/src/segmenter.rs"),
            include_str!("../../avi-session/src/events.rs"),
            include_str!("../../avi-session/src/pipeline.rs"),
            include_str!("../../avi-session/src/live.rs"),
        ] {
            for line in source.lines() {
                let Some((_, rest)) = line.split_once("\"message\":") else {
                    continue;
                };
                let rest = rest.trim_start();
                let rest = rest.strip_prefix("format!(").unwrap_or(rest);
                assert!(
                    !rest.starts_with(&format!("\"{prefix}")),
                    "mensaje con prefijo duplicado: {line}"
                );
            }
        }
    }

    /// Cada `reason` literal que emite el código de producción del daemon está
    /// declarado en la tabla única de códigos de salida. Se leen cuatro formas: la
    /// clave `"reason"` y su espejo `"error"` de los envelopes, el campo `reason:` de
    /// los errores tipados y la línea `error=<reason>` del fichero ready. Un `reason`
    /// con código 1 también debe estar declarado: la tabla no se infiere por defecto.
    /// También se escanea el código de producción del crate de sesión.
    #[test]
    fn every_daemon_reason_is_in_exit_code_table() {
        let mut found = 0;
        for source in [
            include_str!("lib.rs"),
            include_str!("app/mod.rs"),
            include_str!("app/api.rs"),
            include_str!("app/session_channel.rs"),
            include_str!("app/video_channel.rs"),
            include_str!("../../avi-session/src/lib.rs"),
            include_str!("../../avi-session/src/segmenter.rs"),
            include_str!("../../avi-session/src/events.rs"),
            include_str!("../../avi-session/src/pipeline.rs"),
            include_str!("../../avi-session/src/live.rs"),
        ] {
            let production = source
                .split("#[cfg(test)]")
                .next()
                .expect("el código de producción precede al módulo de pruebas");
            for key in ["\"reason\": \"", "\"error\": \"", "reason: \"", "error="] {
                for (i, _) in production.match_indices(key) {
                    let rest = &production[i + key.len()..];
                    let reason: String = rest
                        .chars()
                        .take_while(|c| c.is_ascii_lowercase() || *c == '_')
                        .collect();
                    if reason.is_empty() {
                        continue;
                    }
                    // Los literales entre comillas deben cerrar justo tras el nombre; en
                    // `error=` el nombre lo cierra cualquier carácter que no sea del reason.
                    if key.ends_with('"') && !rest[reason.len()..].starts_with('"') {
                        continue;
                    }
                    found += 1;
                    assert!(
                        avi_core::exit_codes::ExitCode::is_declared_reason(&reason),
                        "el reason {reason} que emite el daemon no está en la tabla"
                    );
                }
            }
        }
        assert!(
            found > 0,
            "la búsqueda de literales no encontró ningún reason"
        );
    }

    /// Cada clase de fallo sobrevive la ida y vuelta por el fichero ready.
    #[test]
    fn ready_failure_round_trips_each_class() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let path = dir.path().join("daemon.ready");
        for err in [
            StartupError::PortInUse { port: 8765 },
            StartupError::WarmVoiceMissing {
                voice: "nadie".to_string(),
            },
            StartupError::ModelMissing {
                message: "falta Parakeet: ejecuta setup".to_string(),
            },
            StartupError::Failed {
                message: "motor caído".to_string(),
            },
        ] {
            write_ready_failure(&path, &err).unwrap();
            assert_eq!(read_ready_signal(&path), Some(ReadySignal::Failed(err)));
        }
    }

    /// El registro de éxito se lee como `Ready` con el PID propio y sin `error`.
    #[test]
    fn ready_success_reads_addr_and_pid() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let path = dir.path().join("daemon.ready");
        let addr: SocketAddr = "127.0.0.1:8765".parse().unwrap();
        write_ready_file(&path, &addr, "warming").unwrap();
        let Some(ReadySignal::Ready { addr, pid, .. }) = read_ready_signal(&path) else {
            panic!("el registro de éxito se lee como Ready");
        };
        assert_eq!(addr, "127.0.0.1:8765");
        assert_eq!(pid, Some(std::process::id()));
    }

    /// El ready publica la identidad propia del daemon y el lector la devuelve.
    #[test]
    fn ready_file_publishes_own_identity() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let path = dir.path().join("daemon.ready");
        let addr: SocketAddr = "127.0.0.1:8765".parse().unwrap();
        write_ready_file(&path, &addr, "ok").unwrap();
        let own = avi_process::process_identity(std::process::id()).expect("identidad propia");
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(
            content.contains(&format!("start={}", own.start)),
            "{content}"
        );
        assert!(
            content.contains(&format!("image={}", own.image)),
            "{content}"
        );
        let Some(ReadySignal::Ready { identity, .. }) = read_ready_signal(&path) else {
            panic!("el registro de éxito se lee como Ready");
        };
        assert_eq!(identity, Some(own));
    }

    /// Fichero ausente o vacío: aún no hay señal.
    #[test]
    fn ready_missing_or_empty_is_none() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let path = dir.path().join("daemon.ready");
        assert_eq!(read_ready_signal(&path), None);
        std::fs::write(&path, "").unwrap();
        assert_eq!(read_ready_signal(&path), None);
    }

    /// Una clase desconocida se entrega como `Failed` con la clase en el mensaje.
    #[test]
    fn ready_unknown_failure_class_is_failed() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let path = dir.path().join("daemon.ready");
        std::fs::write(&path, "error=cosa_nueva\n").unwrap();
        match read_ready_signal(&path) {
            Some(ReadySignal::Failed(StartupError::Failed { message })) => {
                assert!(message.contains("cosa_nueva"), "{}", message)
            }
            other => panic!("se esperaba Failed, llegó {:?}", other),
        }
    }

    /// Un mensaje multilínea queda en una sola línea del registro.
    #[test]
    fn ready_failure_message_is_flattened() {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let path = dir.path().join("daemon.ready");
        let err = StartupError::Failed {
            message: "línea uno\r\nlínea dos\nlínea tres".to_string(),
        };
        write_ready_failure(&path, &err).unwrap();
        assert_eq!(
            read_ready_signal(&path),
            Some(ReadySignal::Failed(StartupError::Failed {
                message: "línea uno  línea dos línea tres".to_string(),
            }))
        );
    }

    /// transcribe rechaza PCM16 de longitud impar antes de chunks_exact(2).
    #[test]
    fn validate_transcribe_rejects_odd_pcm() {
        for b64 in ["AQ==", "AQID"] {
            let payload = json!({ "audio_b64": b64 });
            let result = validate_transcribe_input(&payload);
            assert!(
                matches!(result, Err(InputError { reason, .. }) if reason == "invalid_audio"),
                "audio impar {b64:?} debe rechazarse con invalid_audio"
            );
        }
    }

    /// transcribe acepta PCM16 de longitud par y preserva el orden de las muestras.
    #[test]
    fn validate_transcribe_accepts_even_pcm_preserves_order() {
        let pcm = validate_transcribe_input(&json!({ "audio_b64": "AQA=" })).unwrap();
        assert_eq!(pcm, vec![1i16]);

        let pcm = validate_transcribe_input(&json!({ "audio_b64": "AQACAA==" })).unwrap();
        assert_eq!(pcm, vec![1i16, 2i16]);
    }

    /// dub rechaza PCM16 de longitud impar.
    #[tokio::test]
    async fn dub_rejects_odd_pcm() {
        let (status, _) = post_json(
            "/dub",
            json!({ "audio_b64": "AQ==", "voice": "v", "source_language": "es", "target_language": "en" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    /// dub rechaza un cuerpo que supera el límite derivado de su duración
    /// máxima (DefaultBodyLimit del router).
    #[tokio::test]
    async fn dub_rejects_body_over_limit() {
        use base64::Engine;
        let pcm = vec![0u8; 100 * 32_000]; // 100 s supera el tope de duración con holgura
        let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&pcm);
        let (status, _) = post_json(
            "/dub",
            json!({ "audio_b64": audio_b64, "voice": "v", "source_language": "es", "target_language": "en" }),
        )
        .await;
        assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// dub acepta un audio de la duración máxima sin que el body limit lo
    /// rechace.
    #[tokio::test]
    async fn dub_accepts_audio_at_the_duration_limit() {
        use base64::Engine;
        let pcm = vec![0u8; avi_core::MAX_DUB_AUDIO_SECS as usize * 32_000];
        let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&pcm);
        let (status, _) = post_json(
            "/dub",
            json!({ "audio_b64": audio_b64, "voice": "v", "source_language": "es", "target_language": "en" }),
        )
        .await;
        // Sin `native-stt` el handler llega a `not_implemented` tras pasar las
        // validaciones de entrada; lo importante es que el body limit no lo rechace.
        assert_ne!(status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    /// Helper: construye un WAV PCM 16-bit mono de silencio a 16 kHz.
    fn wav_bytes_silence_16k(duration_secs: u64) -> Vec<u8> {
        let sample_rate: u32 = 16_000;
        let block_align: u16 = 2;
        let data_len = (duration_secs as u32) * sample_rate * block_align as u32;
        let chunk_size = 36 + data_len;
        let mut wav = Vec::with_capacity(4 + 4 + 4 + 8 + 16 + 8 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&chunk_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // audio_format PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // channels mono
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * block_align as u32).to_le_bytes()); // byte_rate
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits_per_sample
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(wav.len() + data_len as usize, 0);
        wav
    }

    /// Rutas relativas de todo lo que hay bajo `root`, ordenadas.
    fn tree_of(root: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                out.push(path.strip_prefix(root).unwrap().to_path_buf());
                if path.is_dir() {
                    pending.push(path);
                }
            }
        }
        out.sort();
        out
    }

    /// `/synthesize`, `/dub` y `/voices/clone` rechazan `.`, `..` y `../x` como
    /// nombre de voz con 400 `invalid_voice_name`, sin tocar ningún almacén.
    #[tokio::test]
    async fn illegal_voice_names_are_rejected_on_every_route() {
        use axum::body::Body;
        use base64::Engine;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let (state, dir) = test_state();
        let app = build_router_with_state(Arc::new(state));
        let before = tree_of(dir.path());
        let pcm = base64::engine::general_purpose::STANDARD.encode([0u8; 4]);
        for voice in [".", "..", "../x"] {
            for (uri, body) in [
                (
                    "/synthesize",
                    json!({ "text": "hola", "voice": voice, "source_language": "es", "target_language": "es" }),
                ),
                (
                    "/dub",
                    json!({ "audio_b64": pcm, "voice": voice, "source_language": "es", "target_language": "es" }),
                ),
                ("/voices/clone", json!({ "audio_b64": pcm, "name": voice })),
            ] {
                let req = axum::http::Request::builder()
                    .uri(uri)
                    .method(axum::http::Method::POST)
                    .header("host", "127.0.0.1:8765")
                    .header("content-type", "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap();
                let resp = app.clone().oneshot(req).await.unwrap();
                assert_eq!(resp.status(), StatusCode::BAD_REQUEST, "{uri} {voice}");
                let bytes = resp.into_body().collect().await.unwrap().to_bytes();
                let body: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(body["reason"], "invalid_voice_name", "{uri} {voice}");
            }
        }
        assert_eq!(tree_of(dir.path()), before, "ningún almacén cambió");
    }

    /// clone rechaza una referencia inválida antes de crear el directorio temporal.
    #[tokio::test]
    async fn clone_rejects_invalid_reference_before_temp() {
        use base64::Engine;
        let (status, body) = post_json(
            "/voices/clone",
            json!({ "audio_b64": base64::engine::general_purpose::STANDARD.encode(b"esto no es un wav"), "name": "test" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["reason"], "invalid_audio");
    }

    /// clone rechaza una referencia que supera 30 s.
    #[tokio::test]
    async fn clone_rejects_reference_over_30s() {
        use base64::Engine;
        let wav = wav_bytes_silence_16k(31);
        let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&wav);
        let (status, body) = post_json(
            "/voices/clone",
            json!({ "audio_b64": audio_b64, "name": "test" }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["reason"], "audio_too_long");
    }

    /// clone acepta una referencia válida por debajo del límite (no es 400).
    #[tokio::test]
    async fn clone_accepts_valid_reference_under_limit() {
        use base64::Engine;
        let wav = wav_bytes_silence_16k(10);
        let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&wav);
        let (status, _) = post_json(
            "/voices/clone",
            json!({ "audio_b64": audio_b64, "name": "test_voice" }),
        )
        .await;
        assert_ne!(status, StatusCode::BAD_REQUEST);
    }

    /// Cada formato aceptado de `tests/assets/reference-formats/` pasa la
    /// validación del daemon (no es 400 `invalid_audio`); cada rechazado sí.
    #[tokio::test]
    async fn clone_reference_formats_match_engine_rules() {
        use base64::Engine;
        let dir = std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/assets/reference-formats/"
        ));
        for (sample, accepted) in [
            ("sample.flac", true),
            ("sample.mp3", true),
            ("sample.ogg", true),
            ("sample-aac.m4a", true),
            ("sample-alac.m4a", true),
            ("sample-stereo-48k.wav", true),
            ("sample.opus", false),
            ("sample-video.mp4", false),
        ] {
            let bytes =
                std::fs::read(dir.join(sample)).unwrap_or_else(|e| panic!("leer {sample}: {e}"));
            let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
            let (status, body) = post_json(
                "/voices/clone",
                json!({ "audio_b64": audio_b64, "name": "formato" }),
            )
            .await;
            if accepted {
                assert_ne!(
                    status,
                    StatusCode::BAD_REQUEST,
                    "{sample} debe pasar la validación"
                );
            } else {
                assert_eq!(status, StatusCode::BAD_REQUEST, "{sample} debe rechazarse");
                let body: Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["reason"], "invalid_audio", "{sample}: {body}");
            }
        }
    }

    /// La validación por decodificación de una referencia WAV estéreo de 30 s
    /// a 48 kHz cabe en el plazo de cabeceras de `clone_via_daemon` de la CLI
    /// (1500 ms).
    #[test]
    fn clone_reference_validation_within_header_deadline() {
        let wav = wav_bytes_silence_stereo_48k(30);
        let started = std::time::Instant::now();
        let decoded = avi_audio::reference::decode_reference(&wav)
            .expect("la referencia de 30 s debe decodificarse");
        let elapsed = started.elapsed();
        assert!(
            (decoded.duration_secs() - 30.0).abs() < 0.05,
            "debe durar 30 s: {}",
            decoded.duration_secs()
        );
        assert!(
            elapsed < std::time::Duration::from_millis(1500),
            "la validación tardó {elapsed:?}; el plazo de cabeceras es 1500 ms"
        );
    }

    /// WAV PCM16 estéreo a 48 kHz de silencio con la duración indicada.
    fn wav_bytes_silence_stereo_48k(duration_secs: u64) -> Vec<u8> {
        let sample_rate: u32 = 48_000;
        let channels: u16 = 2;
        let block_align: u16 = channels * 2;
        let data_len = (duration_secs as u32) * sample_rate * block_align as u32;
        let chunk_size = 36 + data_len;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&chunk_size.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // audio_format PCM
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * block_align as u32).to_le_bytes()); // byte_rate
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes()); // bits_per_sample
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.resize(wav.len() + data_len as usize, 0);
        wav
    }
}
