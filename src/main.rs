// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

use avi_audio as audio;
use avi_core::exit_codes::{CliError, ExitCode};
use avi_core::json_emitter::emit_raw_json;
use avi_daemon as daemon;
use avi_lifecycle as lifecycle;
use avi_shared::paths::APP_NAME;
use avi_store as store;
use avi_store::{Label, ModelStore, SpeechStore, VoiceName, VoiceStore};
#[cfg(feature = "native-stt")]
use avi_stt::EngineHolder;
use avi_term::progress::PhaseProgress;
use avi_term::report::{ContextValue, PhaseSpec, Pipeline};
use avi_term::stage::{self, Stage};
use avi_tts::Qwen3TtsEngine;
// El motor de traducción real solo entra en scope con `native-translation`.
#[cfg(feature = "native-translation")]
use avi_translation as translation;
use base64::Engine;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use serde_json::{json, Value};
use std::io::IsTerminal;
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

const VERSION: &str = "0.52.0";

/// Resuelve la dirección de escucha del daemon. Delega en la fuente única del
/// protocolo —`AVI_DAEMON_PORT` con reserva en `DEFAULT_ADDR`—, y solo convierte
/// el resultado a `SocketAddr`, que es lo que necesita el servidor: el lanzador no
/// vuelve a derivar el puerto por su cuenta.
/// Sin fichero de configuración a propósito: el arranque no debe acoplarse
/// al data_dir compartido (colisionaría entre instancias).
fn resolve_daemon_addr() -> SocketAddr {
    lifecycle::daemon_stop::default_addr()
        .parse()
        .expect("la dirección del daemon debe parsear")
}

// Plazos del **lanzador**, no del protocolo: los del arranque —espera del ready,
// cadencia de sondeo y recolector del hijo— y los de la limpieza acotada ante
// Ctrl+C. Los plazos del protocolo de parada, incluido el reclamo de `start`, no
// viven aquí: los declara `avi-lifecycle` y se toman de allí
// (`lifecycle::daemon_stop::STOP_DEADLINE_GLOBAL`), igual que la dirección del
// daemon (`lifecycle::daemon_stop::default_addr`).
/// Techo de la espera de la publicación del resultado de arranque en
/// `daemon start/restart`: el registro de éxito, el de fallo o la muerte del
/// hijo. Cubre spawn + validación + bind + carga del estado (~1-2 s sanos); el
/// margen cubre máquinas lentas o saturadas, donde la publicación puede pasar
/// de 10 s sin que exista un fallo. La confirmación por `/health` posterior tiene su propio presupuesto
/// (`DAEMON_HEALTH_DEADLINE`) y la espera a que el motor termine de calentar
/// dispone de otro plazo de la misma duración que este.
/// Vencer la publicación con el hijo vivo es un diagnóstico
/// (`daemon_unreachable`), no un flake a reintentar; vencer la espera del
/// calentamiento no es un error, porque el daemon ya sirve: el cierre del
/// comando dice que el motor sigue calentándose.
const DAEMON_READY_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);
/// Presupuesto de la confirmación por `/health` una vez publicada la dirección,
/// independiente de lo que la publicación haya consumido de
/// `DAEMON_READY_DEADLINE`. El daemon ya está enlazado y sirviendo, así que
/// `/health` responde en milisegundos; el margen cubre una máquina saturada.
const DAEMON_HEALTH_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);
/// Cadencia de lectura del fichero ready, de vigilancia del hijo y del sondeo
/// de `/health`.
const DAEMON_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
/// Deadline para recolectar al hijo tras matar su árbol ante un arranque
/// fallido.
const DAEMON_LAUNCH_CLEANUP_DEADLINE: std::time::Duration = std::time::Duration::from_secs(2);
/// Deadline breve para la limpieza acotada ante Ctrl+C: mata el árbol
/// preciso con verificación; vencido, sale igualmente con 130 sin colgarse.
const CTRL_C_CLEANUP_DEADLINE: std::time::Duration = std::time::Duration::from_secs(2);

/// PID hijo en memoria desde el `spawn`: estrecha la ventana
/// spawn→write del pidfile. El handler Ctrl+C lo reclama cuando aún no hay
/// pidfile; lo fija `launch_daemon` (en `start` y `restart`) justo tras
/// `spawn_background` y lo pone a 0 al abortar un arranque fallido.
static IN_MEMORY_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// `true` mientras el proceso es `daemon serve`. El servidor atiende por su cuenta
/// las señales de terminación (Ctrl+C en todos los sistemas; SIGTERM y SIGHUP en
/// Unix) y las convierte en un apagado ordenado que cierra al motor residente. El
/// handler del CLI cede en ese caso: `tokio` encadena el handler previo de la
/// señal, así que, si no cediera, saldría con `terminate(130)` en carrera con ese
/// cierre y podría adelantarse a él sin ejecutar ningún `Drop`.
static SERVING_DAEMON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Flag de cancelación del lote `denoise` en curso, para que el handler global
/// de Ctrl+C lo active en vez de terminar de inmediato y dejar temporales.
#[cfg(feature = "native-denoise")]
static DENOISE_CANCEL: std::sync::OnceLock<std::sync::Arc<std::sync::atomic::AtomicBool>> =
    std::sync::OnceLock::new();

/// Titular del motor de transcripción para la vida del proceso: lo crea una
/// sola vez y lo conserva sin destruirlo hasta la salida, de modo que ningún
/// destructor de ONNX Runtime corre durante la salida. El sistema operativo
/// reclama la memoria al terminar el proceso.
#[cfg(feature = "native-stt")]
static STT_HOLDER: EngineHolder = EngineHolder::new();

/// Traduce un fallo de la síntesis directa al contrato: la falta del modelo Base
/// sale como `model_missing` (exit 4), el vencimiento del presupuesto como
/// `synthesis_timeout`, una voz sin `reference.qvoice` como `voice_not_found`
/// (exit 3) y cualquier otro, incluida una entrega cortada a mitad
/// (`SynthesisTruncated`), como `synthesis_failed`. Es otro contrato (la síntesis
/// directa), no la clasificación de descargas de `avi-store`.
fn synthesis_cli_error(e: anyhow::Error) -> CliError {
    if e.downcast_ref::<avi_tts::ModelMissing>().is_some() {
        return CliError::new(ExitCode::ModelMissing, "model_missing", e.to_string());
    }
    if e.downcast_ref::<avi_tts::VoiceNotFound>().is_some() {
        return CliError::new(ExitCode::NotFound, "voice_not_found", e.to_string());
    }
    let reason = if e.downcast_ref::<avi_tts::SynthesisTimeout>().is_some() {
        "synthesis_timeout"
    } else {
        "synthesis_failed"
    };
    CliError::new(ExitCode::Error, reason, e.to_string())
}

/// Motor TTS de la vía directa. Una variable de entorno del motor
/// (`QWEN3_TTS_BIN` o `QWEN3_TTS_BASE_MODEL_DIR`) que no apunta a una ruta
/// existente, o un modelo ilegible, es `model_missing`.
fn direct_tts_engine() -> Result<Qwen3TtsEngine, CliError> {
    Qwen3TtsEngine::new(None)
        .map_err(|e| CliError::new(ExitCode::ModelMissing, "model_missing", e.to_string()))
}

/// Almacén de voces del usuario. Una raíz de datos que no se puede resolver
/// (sin directorio de usuario ni `LOCALAPPDATA`) es `io_error`.
fn open_voice_store() -> Result<VoiceStore, CliError> {
    VoiceStore::new().map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Almacén de habla del usuario; misma regla que [`open_voice_store`].
fn open_speech_store() -> Result<SpeechStore, CliError> {
    SpeechStore::new().map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Almacén de modelos; una raíz de modelos que no se puede resolver es `io_error`.
fn open_model_store() -> Result<ModelStore, CliError> {
    ModelStore::new().map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Referencia de una voz del almacén con la identidad de su contenido (`None`
/// si la voz no tiene `reference.qvoice`); un fallo de E/S es `io_error`.
fn resolve_voice_reference(
    voice_store: &VoiceStore,
    voice: &VoiceName,
) -> Result<Option<avi_store::VoiceReference>, CliError> {
    voice_store
        .resolve(voice)
        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Perfil de voz y opciones de generación de una síntesis directa: el idioma de
/// destino (token del producto), la temperatura opcional ya validada y el seed
/// opcional (`None` usa el de producción). El `rate` pedido, si lo hay, viaja
/// tal cual a las opciones del motor.
fn tts_request(
    reference: Option<&avi_store::VoiceReference>,
    voice: &VoiceName,
    temperature: Option<f32>,
    seed: Option<u64>,
    language: &str,
    rate: Option<f32>,
) -> (avi_tts::VoiceProfile, avi_tts::GenerationOptions) {
    let profile = avi_tts::VoiceProfile {
        name: voice.to_string(),
        reference: reference.cloned(),
    };
    let mut options = avi_tts::GenerationOptions::with_temperature(temperature, language)
        .with_seed_override(seed);
    options.rate = rate;
    (profile, options)
}

/// Síntesis directa sin reproducción: acumula la entrega del motor y escribe el
/// WAV en `output_path`, con la voz y su referencia ya resueltas.
///
/// El texto activo de la etapa `SYNTHESIZING` ya abierta pasa a «Cargando la
/// voz…» mientras el motor arranca su residente, y vuelve a «Sintetizando…».
// Firma ancha deliberada: cada argumento mapea 1:1 a un dato de la síntesis.
#[allow(clippy::too_many_arguments)]
fn synthesize_wav_directly(
    progress: &PhaseProgress,
    engine: &Qwen3TtsEngine,
    reference: Option<&avi_store::VoiceReference>,
    text: &str,
    voice: &VoiceName,
    temperature: Option<f32>,
    seed: Option<u64>,
    language: &str,
    output_path: &std::path::Path,
) -> Result<(), CliError> {
    let (profile, options) = tts_request(reference, voice, temperature, seed, language, None);
    engine
        .synthesize_to_wav(
            text,
            &profile,
            &options,
            output_path,
            &std::sync::atomic::AtomicBool::new(false),
            &mut |step| show_synthesis_step(progress, step),
        )
        .map_err(synthesis_cli_error)
}

/// Refleja en el detalle de la fila `synthesizing` el paso que avisa el motor
/// local: cargar la voz (con detalle) o sintetizar (sin detalle). Es la misma
/// etapa y el mismo reloj.
fn show_synthesis_step(progress: &PhaseProgress, step: avi_core::engine::SynthesisStep) {
    match step {
        avi_core::engine::SynthesisStep::LoadingVoice => {
            progress.phase_detail(&stage::SYNTHESIZING, stage::SYNTHESIS_LOADING_VOICE_DETAIL);
        }
        avi_core::engine::SynthesisStep::Synthesizing => progress.phase(&stage::SYNTHESIZING),
    }
}

/// Datos de una síntesis directa en streaming: el motor local, la voz con su
/// referencia ya resuelta (`None` si no tiene `reference.qvoice`), el texto y el
/// idioma de destino. El `rate` solo lo pide el doblaje local (control de
/// tempo); el resto sintetiza al ritmo natural.
struct DirectSynthesis<'a> {
    engine: &'a Qwen3TtsEngine,
    reference: Option<&'a avi_store::VoiceReference>,
    text: &'a str,
    voice: &'a VoiceName,
    temperature: Option<f32>,
    seed: Option<u64>,
    language: &'a str,
    rate: Option<f32>,
}

/// Lo que queda de una entrega en streaming ya terminada.
struct DeliveryStats {
    /// Milisegundos desde que se abre la etapa de síntesis (la del registro de
    /// ejecución), incluidas la espera de turno, el calentamiento del motor y la
    /// carga de la voz, hasta que la primera muestra llegó al dispositivo; `None`
    /// si no hubo reproducción o no llegó audio. Es la misma medida que lleva la
    /// fila de `synthesizing`.
    first_audio_ms: Option<u64>,
    /// Milisegundos desde que el comando tiene toda su entrada hasta que la
    /// primera muestra llegó al dispositivo (ver `latency_offset`); `None` en
    /// los mismos casos que `first_audio_ms`.
    latency_ms: Option<u64>,
    /// Veces que la cola de reproducción se vació con la entrega en curso.
    stalls: u32,
    /// Audio acumulado (PCM de 16 bits, 24 kHz, mono); vacío si no se acumuló.
    pcm: Vec<i16>,
}

/// Dato de la fila de `playing` mientras la síntesis sigue en marcha.
const PLAYING_IN_PARALLEL_NOTE: &str = "en paralelo con la síntesis";
/// Detalle de la fila viva mientras suena el audio y el motor sigue sintetizando.
const SYNTHESIZING_AND_PLAYING_DETAIL: &str = "reproduciendo";
/// Detalle de la fila viva cuando la síntesis ya terminó y queda audio por sonar.
const PLAYING_REST_DETAIL: &str = "reproduciendo el resto";

/// Duración desde la apertura de la última etapa de síntesis del registro hasta
/// `first_audio_at`, truncada a milisegundos. Es la única medida del primer
/// audio: la fila de `synthesizing`, el cierre y el JSON salen de ella. `None` si
/// el registro no tiene etapa de síntesis.
fn first_audio_offset(
    snapshot: &avi_term::report::Snapshot,
    first_audio_at: std::time::Instant,
) -> Option<std::time::Duration> {
    let began = snapshot
        .stages
        .iter()
        .rev()
        .find(|record| record.label == stage::SYNTHESIZING.label)?
        .start;
    let elapsed = first_audio_at.saturating_duration_since(began);
    Some(std::time::Duration::from_millis(elapsed.as_millis() as u64))
}

/// Duración desde que el comando tiene toda su entrada hasta `first_audio_at`,
/// truncada a milisegundos: lo que espera quien usa el comando antes de oír
/// algo. Es la única medida de la latencia: el cierre y el JSON de `say` y
/// `dub` salen de ella. La entrada está completa cuando termina la fase
/// `input` (la grabación o la lectura del audio); si el comando no tiene esa
/// fase, su entrada son los argumentos y cuenta desde que abre su primera etapa
/// visible. `None` si el registro no tiene punto de partida.
fn latency_offset(
    snapshot: &avi_term::report::Snapshot,
    first_audio_at: std::time::Instant,
) -> Option<std::time::Duration> {
    let began = snapshot
        .stages
        .iter()
        .rev()
        .filter(|record| record.phase == Some("input"))
        .find_map(|record| record.end)
        .or_else(|| {
            snapshot
                .stages
                .iter()
                .find(|record| record.outcome != avi_term::report::StageOutcome::Transient)
                .map(|record| record.start)
        })?;
    let elapsed = first_audio_at.saturating_duration_since(began);
    Some(std::time::Duration::from_millis(elapsed.as_millis() as u64))
}

/// Presentación de las dos etapas solapadas: `synthesizing` y `playing`. La
/// reproducción se abre con la primera muestra que llegó al dispositivo (el
/// instante exacto, no el de la CLI al enterarse) y la síntesis se cierra
/// cuando termina de verdad, aunque siga sonando audio.
#[derive(Default)]
struct SynthesisStages {
    /// `playing` ya está abierta en el registro.
    playing_opened: bool,
    /// `synthesizing` ya se cerró.
    synthesis_ended: bool,
    /// `playing` se abrió con la síntesis todavía viva.
    in_parallel: bool,
    /// Cortes ya reflejados en pantalla.
    stalls: u32,
}

impl SynthesisStages {
    /// Refleja las estadísticas de reproducción: abre `playing` en cuanto hay
    /// primera muestra y actualiza el dato y el detalle vivo si cambian los
    /// cortes.
    fn observe(&mut self, progress: &PhaseProgress, stats: audio::PlaybackStats) {
        if !self.playing_opened {
            let Some(first_audio_at) = stats.first_audio_at else {
                return;
            };
            self.playing_opened = true;
            self.in_parallel = !self.synthesis_ended;
            progress.overlap(&stage::PLAYING, first_audio_at);
            self.refresh(progress, stats.stalls);
        } else if stats.stalls != self.stalls {
            self.refresh(progress, stats.stalls);
        }
    }

    /// Escribe el dato de `playing` y el detalle vivo de la etapa que se ve.
    fn refresh(&mut self, progress: &PhaseProgress, stalls: u32) {
        self.stalls = stalls;
        let cuts = (stalls > 0).then(|| avi_term::fmt::count(u64::from(stalls), "corte", "cortes"));
        let note: Vec<&str> = self
            .in_parallel
            .then_some(PLAYING_IN_PARALLEL_NOTE)
            .into_iter()
            .chain(cuts.as_deref())
            .collect();
        if !note.is_empty() {
            progress.note_stage(&stage::PLAYING, &note.join(" · "));
        }
        let (target, detail) = if self.synthesis_ended {
            (&stage::PLAYING, PLAYING_REST_DETAIL)
        } else {
            (&stage::SYNTHESIZING, SYNTHESIZING_AND_PLAYING_DETAIL)
        };
        let detail = match &cuts {
            Some(cuts) => format!("{detail} · {cuts}"),
            None => detail.to_string(),
        };
        progress.live_detail(target, &detail);
    }

    /// Cierra `synthesizing` en `at`, el instante en que terminó de verdad, con
    /// el dato `primer audio X` si la primera muestra ya sonó. Si `playing`
    /// está abierta pasa a ser la etapa visible.
    fn synthesis_finished(
        &mut self,
        progress: &PhaseProgress,
        stats: audio::PlaybackStats,
        at: std::time::Instant,
    ) {
        self.observe(progress, stats);
        if self.synthesis_ended {
            return;
        }
        self.synthesis_ended = true;
        if let Some(first_audio) = stats
            .first_audio_at
            .and_then(|first| first_audio_offset(&avi_term::report::snapshot(), first))
        {
            progress.note_stage(
                &stage::SYNTHESIZING,
                &format!("primer audio {}", avi_term::fmt::duration(first_audio)),
            );
        }
        progress.end_stage_at(&stage::SYNTHESIZING, at);
        if self.playing_opened {
            self.refresh(progress, stats.stalls);
        }
    }

    /// Cierra `playing` en `at`, cuando `finish` devuelve, con los cortes
    /// finales.
    fn playback_finished(
        &mut self,
        progress: &PhaseProgress,
        stats: audio::PlaybackStats,
        at: std::time::Instant,
    ) {
        self.observe(progress, stats);
        if self.playing_opened {
            progress.end_stage_at(&stage::PLAYING, at);
        }
    }
}

/// Receptor de los fragmentos de audio de una síntesis en streaming. Lo usan igual
/// la ruta directa, que recibe los fragmentos del motor, y la del daemon, que los
/// recibe en eventos `audio`.
trait AudioReceiver {
    /// Entrega un fragmento. Un fallo del dispositivo es `playback_failed`.
    fn push(&mut self, pcm: &[i16]) -> Result<(), CliError>;
    /// Si ya se entregó alguna muestra al dispositivo.
    fn started(&self) -> bool;
    /// Refleja en el indicador el estado de la reproducción: abre `playing`
    /// en la primera muestra y muestra los cortes. Sin reproductor no hace nada.
    fn observe(&mut self, progress: &PhaseProgress);
    /// Avisa de que la síntesis terminó de verdad: cierra `synthesizing` en este
    /// instante, aunque el audio siga sonando.
    fn synthesis_finished(&mut self, progress: &PhaseProgress);
}

/// Reparte los fragmentos de una síntesis entre un reproductor opcional y un
/// acumulador opcional. Al terminar devuelve `first_audio_ms`, `latency_ms` y
/// `stalls`.
struct StreamDelivery {
    player: Option<audio::StreamPlayer>,
    accumulated: Option<Vec<i16>>,
    /// Presentación de las etapas solapadas de síntesis y reproducción.
    stages: SynthesisStages,
    /// Principio del mensaje de `playback_failed`, antes de la causa.
    playback_failure: String,
}

impl StreamDelivery {
    /// Estadísticas de reproducción en vivo; `None` sin reproductor.
    fn live_stats(&self) -> Option<audio::PlaybackStats> {
        self.player.as_ref().map(audio::StreamPlayer::live_stats)
    }
}

impl AudioReceiver for StreamDelivery {
    fn push(&mut self, pcm: &[i16]) -> Result<(), CliError> {
        if let Some(player) = &self.player {
            player
                .push(pcm)
                .map_err(|e| playback_error(e, &self.playback_failure))?;
        }
        if let Some(accumulated) = &mut self.accumulated {
            accumulated.extend_from_slice(pcm);
        }
        Ok(())
    }

    fn started(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.started())
    }

    fn observe(&mut self, progress: &PhaseProgress) {
        if let Some(stats) = self.live_stats() {
            self.stages.observe(progress, stats);
        }
    }

    fn synthesis_finished(&mut self, progress: &PhaseProgress) {
        let stats = self.live_stats().unwrap_or(audio::PlaybackStats {
            first_audio_at: None,
            stalls: 0,
        });
        self.stages
            .synthesis_finished(progress, stats, std::time::Instant::now());
    }
}

impl StreamDelivery {
    /// Termina la entrega: espera a que suene lo que queda en cola, repintando
    /// el indicador y reflejando la reproducción mientras suena, cierra
    /// `playing` cuando termina y devuelve los datos de la reproducción y
    /// el audio acumulado. `first_audio_ms` sale del registro: es la medida de
    /// la fila de `synthesizing`.
    fn finish(mut self, progress: &PhaseProgress) -> Result<DeliveryStats, CliError> {
        let (first_audio_ms, latency_ms, stalls) = match self.player {
            Some(player) => {
                let stages = &mut self.stages;
                let playback = player
                    .finish(&mut |live| {
                        progress.tick();
                        stages.observe(progress, live);
                    })
                    .map_err(|e| playback_error(e, &self.playback_failure))?;
                stages.playback_finished(progress, playback, std::time::Instant::now());
                let snapshot = avi_term::report::snapshot();
                let millis = |offset: std::time::Duration| offset.as_millis() as u64;
                (
                    playback
                        .first_audio_at
                        .and_then(|at| first_audio_offset(&snapshot, at))
                        .map(millis),
                    playback
                        .first_audio_at
                        .and_then(|at| latency_offset(&snapshot, at))
                        .map(millis),
                    playback.stalls,
                )
            }
            None => (None, None, 0),
        };
        Ok(DeliveryStats {
            first_audio_ms,
            latency_ms,
            stalls,
            pcm: self.accumulated.unwrap_or_default(),
        })
    }

    /// Corta la reproducción de inmediato y descarta lo pendiente: la síntesis
    /// falló a mitad.
    fn abort(self) {
        if let Some(player) = self.player {
            player.abort();
        }
    }
}

/// Receptor para los streams que no deben traer audio (`voice clone`): un evento
/// `audio` es un protocolo inválido.
struct RejectAudio;

impl AudioReceiver for RejectAudio {
    fn push(&mut self, _pcm: &[i16]) -> Result<(), CliError> {
        Err(CliError::new(
            ExitCode::Error,
            "daemon_error",
            "El daemon envió audio en un stream que no lo admite.",
        ))
    }

    fn started(&self) -> bool {
        false
    }

    fn observe(&mut self, _progress: &PhaseProgress) {}

    fn synthesis_finished(&mut self, _progress: &PhaseProgress) {}
}

/// Error de reproducción: sin backend, sin salida o fallo del flujo de audio.
/// `failure` es el principio del mensaje del fallo genérico.
fn playback_error(e: anyhow::Error, failure: &str) -> CliError {
    audio_error(e, ExitCode::Error, "playback_failed", |e| {
        format!("{failure}: {e}")
    })
}

/// Prepara la entrega de una síntesis en streaming. Con `play` abre el
/// dispositivo de salida —antes de pedir la síntesis, de modo que sin salida de
/// audio el comando termina sin sintetizar—; con `accumulate` guarda el audio.
/// `playback_failure` encabeza el mensaje de `playback_failed`.
fn open_delivery(
    play: bool,
    accumulate: bool,
    playback_failure: impl Into<String>,
) -> Result<StreamDelivery, CliError> {
    let playback_failure = playback_failure.into();
    let player = if play {
        Some(
            audio::AudioService::new()
                .stream_player(avi_core::ENGINE_SAMPLE_RATE)
                .map_err(|e| playback_error(e, &playback_failure))?,
        )
    } else {
        None
    };
    Ok(StreamDelivery {
        player,
        accumulated: accumulate.then(Vec::new),
        stages: SynthesisStages::default(),
        playback_failure,
    })
}

/// Traductor local del doblaje: si el binario se compiló sin soporte de
/// traducción, el par distinto de identidad sale `translation_unsupported`;
/// si el modelo del par no está aprovisionado, el fallo es el
/// `model_missing` tipado de la CLI, nunca una degradación a
/// `translation_failed`. Ambas comprobaciones se fijan al construirlo.
struct LocalDubTranslator {
    source: String,
    // Solo lo lee `translate` compilado con soporte de traducción; sin la
    // feature el aviso de campo muerto es el esperado y se silencia aquí.
    #[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
    model_dir: std::path::PathBuf,
    model_missing: bool,
    supported: bool,
}

impl LocalDubTranslator {
    fn new(source: &str) -> Result<Self, CliError> {
        let model_name = avi_shared::paths::translation_model_name(translation_pair(source));
        let model_store = open_model_store()?;
        let model_dir = model_store.model_dir(&model_name);
        Ok(Self {
            source: source.to_string(),
            model_missing: !model_store.is_provisioned(&model_name),
            model_dir,
            supported: cfg!(feature = "native-translation"),
        })
    }
}

impl avi_core::engine::TranslationEngine for LocalDubTranslator {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        if !self.supported {
            return Err(CliError::new(
                ExitCode::Error,
                "translation_unsupported",
                "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
            )
            .into());
        }
        if self.model_missing {
            return Err(translation_model_missing(&self.source).into());
        }
        #[cfg(feature = "native-translation")]
        {
            translation::translate(text, &self.model_dir).map_err(|e| {
                CliError::new(
                    ExitCode::TranslationFailed,
                    "translation_failed",
                    e.to_string(),
                )
                .into()
            })
        }
        #[cfg(not(feature = "native-translation"))]
        {
            let _ = text;
            Err(CliError::new(
                ExitCode::Error,
                "translation_unsupported",
                "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
            )
            .into())
        }
    }

    fn translate_continuation(
        &self,
        previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String> {
        if !self.supported {
            return Err(CliError::new(
                ExitCode::Error,
                "translation_unsupported",
                "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
            )
            .into());
        }
        if self.model_missing {
            return Err(translation_model_missing(&self.source).into());
        }
        #[cfg(feature = "native-translation")]
        {
            let engine = translation::Ct2TranslationEngine::new(&self.model_dir).map_err(
                |e| -> anyhow::Error {
                    CliError::new(
                        ExitCode::TranslationFailed,
                        "translation_failed",
                        e.to_string(),
                    )
                    .into()
                },
            )?;
            engine
                .translate_continuation(previous, current)
                .map_err(|e| -> anyhow::Error {
                    CliError::new(
                        ExitCode::TranslationFailed,
                        "translation_failed",
                        e.to_string(),
                    )
                    .into()
                })
        }
        #[cfg(not(feature = "native-translation"))]
        {
            let _ = previous;
            let _ = current;
            Err(CliError::new(
                ExitCode::Error,
                "translation_unsupported",
                "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
            )
            .into())
        }
    }
}

/// Sintetizador local del doblaje: inyecta la temperatura pedida y la
/// referencia ya resuelta, que el recorrido no conoce, y traduce los fallos
/// con el mismo mapeo de la síntesis directa (`synthesis_cli_error`):
/// modelo ausente a `model_missing`, voz sin referencia a `voice_not_found`,
/// vencimiento a `synthesis_timeout` y resto a `synthesis_failed`. La
/// traducción se hace aguas abajo del error tipado, como en `/dub`.
struct LocalDubSynthesizer {
    engine: Arc<dyn avi_core::SpeechSynthesizer>,
    reference: Option<(std::path::PathBuf, String)>,
    temperature: Option<f32>,
}

impl avi_core::SpeechSynthesizer for LocalDubSynthesizer {
    fn synthesize_streaming(
        &self,
        request: &avi_core::SynthesisRequest,
        cancel: &std::sync::atomic::AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        on_step: &mut dyn FnMut(avi_core::engine::SynthesisStep),
    ) -> anyhow::Result<()> {
        let mut request = request.clone();
        request.temperature = self.temperature;
        if let Some(reference) = &self.reference {
            request.voice.reference = Some(reference.clone());
        }
        self.engine
            .synthesize_streaming(&request, cancel, sink, on_step)
            .map_err(|e| synthesis_cli_error(e).into())
    }

    fn sample_rate(&self) -> u32 {
        self.engine.sample_rate()
    }
}

/// Tabla evento→`CliError` del doblaje local: una incidencia del recorrido
/// conserva el `reason` y el código de salida de su etapa. Cuando la
/// incidencia no trae `reason`, manda el genérico de su etapa, nunca uno
/// inventado por la vía inferior.
fn dub_incident_error(
    stage: avi_session::events::IncidentStage,
    reason: &str,
    message: &str,
) -> CliError {
    use avi_session::events::IncidentStage;
    let reason = if reason.is_empty() {
        match stage {
            IncidentStage::Segmentation | IncidentStage::Transcription => "transcription_failed",
            IncidentStage::Translation => "translation_failed",
            IncidentStage::Synthesis => "synthesis_failed",
        }
    } else {
        reason
    };
    CliError::new(
        ExitCode::from_reason(reason),
        reason.to_string(),
        message.to_string(),
    )
}

/// Destino del recorrido en la vía local de `speech dub`: muestra la
/// transcripción y la traducción en cuanto llegan, lleva el audio al
/// dispositivo y acumula las métricas de `DubOutcome`. Un fallo de
/// reproducción activa la cancelación del recorrido y prevalece sobre
/// cualquier otro error del segmento al cerrar.
struct DubLocalSink {
    progress: Arc<PhaseProgress>,
    delivery: std::sync::Mutex<Option<StreamDelivery>>,
    cancel_cell: Arc<std::sync::Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>>,
    state: std::sync::Mutex<DubLocalState>,
    /// Idiomas distintos: tras la transcripción corresponde la etapa de
    /// traducción; con idiomas iguales se salta a la síntesis.
    translates: bool,
}

#[derive(Default)]
struct DubLocalState {
    transcript: String,
    translated: Option<String>,
    incident: Option<CliError>,
    playback_error: Option<CliError>,
    completed: bool,
    /// Audio acumulado por la entrega, para observar en las pruebas lo que
    /// el recorrido realmente emitió al destino.
    delivered_pcm: Vec<i16>,
}

impl DubLocalSink {
    fn new(progress: Arc<PhaseProgress>, delivery: StreamDelivery, translates: bool) -> Self {
        Self {
            progress,
            delivery: std::sync::Mutex::new(Some(delivery)),
            cancel_cell: Arc::new(std::sync::Mutex::new(None)),
            state: std::sync::Mutex::new(DubLocalState::default()),
            translates,
        }
    }

    /// Cierra el destino: espera a que suene lo que queda en cola y devuelve
    /// el resultado. Un fallo de reproducción prevalece sobre cualquier otro
    /// error del segmento; lo demás sale por su incidencia.
    fn finish(self: Arc<Self>, progress: &PhaseProgress) -> Result<DubOutcome, CliError> {
        let delivery = self
            .delivery
            .lock()
            .unwrap()
            .take()
            .expect("la entrega se cierra una sola vez");
        let stats = delivery.finish(progress);
        let mut state = self.state.lock().unwrap();
        if let Err(ref e) = stats {
            if state.playback_error.is_none() {
                state.playback_error = Some(
                    CliError::new(e.code, e.reason.clone(), e.message.clone())
                        .with_detail(e.detail.clone().unwrap_or_default()),
                );
            }
        }
        if let Some(error) = state.playback_error.take() {
            return Err(error);
        }
        if let Some(error) = state.incident.take() {
            return Err(error);
        }
        if !state.completed {
            return Err(CliError::new(
                ExitCode::Error,
                "synthesis_failed",
                "El doblaje no completó su segmento.",
            ));
        }
        let stats = stats.expect("sin error de reproducción hay estadísticas");
        state.delivered_pcm = stats.pcm.clone();
        Ok(DubOutcome {
            transcript: state.transcript.clone(),
            translated: state
                .translated
                .clone()
                .unwrap_or_else(|| state.transcript.clone()),
            first_audio_ms: stats.first_audio_ms,
            latency_ms: stats.latency_ms,
            stalls: stats.stalls,
        })
    }
}

impl avi_session::pipeline::PipelineSink for DubLocalSink {
    fn emit(&self, event: avi_session::pipeline::PipelineEvent) {
        use avi_session::pipeline::PipelineEvent;
        match event {
            PipelineEvent::Transcribed { text, .. } => {
                self.progress.phase(&stage::TRANSCRIBING);
                self.progress.result(Some("Transcripción"), &text);
                if self.translates {
                    self.progress.phase(&stage::TRANSLATING);
                } else {
                    self.progress.phase(&stage::SYNTHESIZING);
                }
                self.state.lock().unwrap().transcript = text;
            }
            PipelineEvent::Translated { text, .. } => {
                self.progress.result(Some("Traducción"), &text);
                self.progress.phase(&stage::SYNTHESIZING);
                self.state.lock().unwrap().translated = Some(text);
            }
            PipelineEvent::Planned { .. } => {
                self.progress.phase(&stage::SYNTHESIZING);
            }
            PipelineEvent::AudioChunk { pcm, .. } => {
                let mut guard = self.delivery.lock().unwrap();
                let Some(delivery) = guard.as_mut() else {
                    return;
                };
                if let Err(e) = delivery.push(&pcm) {
                    self.state.lock().unwrap().playback_error = Some(e);
                    drop(guard);
                    if let Some(flag) = self.cancel_cell.lock().unwrap().as_ref() {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    return;
                }
                delivery.observe(&self.progress);
            }
            PipelineEvent::Incident {
                stage,
                reason,
                message,
                ..
            } => {
                self.state.lock().unwrap().incident =
                    Some(dub_incident_error(stage, &reason, &message));
            }
            PipelineEvent::Completed { .. } => {
                self.state.lock().unwrap().completed = true;
            }
        }
    }
}

/// Ejecuta el doblaje local de un segmento con el recorrido único voz→voz.
///
/// Recibe los motores ya construidos (`SessionEngines`) y el audio completo,
/// de modo que una prueba pueda inyectar dobles. El dispositivo se abre
/// antes de construir el recorrido; la celda de cancelación se rellena con
/// el indicador del recorrido justo después de arrancarlo, para que un fallo
/// de reproducción aborte la síntesis en curso.
fn run_local_dub(
    engines: avi_session::pipeline::SessionEngines,
    input_language: avi_session::events::InputLanguage,
    target_language: &str,
    voice_name: &str,
    pcm: Vec<i16>,
    progress: Arc<PhaseProgress>,
) -> Result<DubOutcome, CliError> {
    // El dispositivo se abre antes de construir el recorrido: sin salida de
    // audio el comando termina sin sintetizar.
    let delivery = open_delivery(true, false, "Fallo al reproducir el doblaje")?;
    run_local_dub_with_delivery(
        engines,
        input_language,
        target_language,
        voice_name,
        pcm,
        progress,
        delivery,
    )
}

/// Como [`run_local_dub`], con la entrega ya abierta: las pruebas inyectan
/// una entrega sin reproductor para no depender del dispositivo.
fn run_local_dub_with_delivery(
    engines: avi_session::pipeline::SessionEngines,
    input_language: avi_session::events::InputLanguage,
    target_language: &str,
    voice_name: &str,
    pcm: Vec<i16>,
    progress: Arc<PhaseProgress>,
    delivery: StreamDelivery,
) -> Result<DubOutcome, CliError> {
    let translates = !matches!(
        (input_language, target_language),
        (avi_session::events::InputLanguage::Es, "es")
            | (avi_session::events::InputLanguage::En, "en")
    );
    let sink = Arc::new(DubLocalSink::new(progress.clone(), delivery, translates));
    run_local_dub_with_sink(
        engines,
        input_language,
        target_language,
        voice_name,
        pcm,
        progress,
        sink,
    )
}

/// Como [`run_local_dub_with_delivery`], con el destino ya construido: las
/// pruebas observan el audio acumulado en su estado.
fn run_local_dub_with_sink(
    engines: avi_session::pipeline::SessionEngines,
    input_language: avi_session::events::InputLanguage,
    target_language: &str,
    voice_name: &str,
    pcm: Vec<i16>,
    progress: Arc<PhaseProgress>,
    sink: Arc<DubLocalSink>,
) -> Result<DubOutcome, CliError> {
    let mode = if target_language == "es" {
        avi_session::events::OutputMode::Es
    } else {
        avi_session::events::OutputMode::En
    };
    let own_secs = pcm.len() as f64 / 16_000.0;
    let mut pipeline = avi_session::pipeline::SegmentPipeline::start(
        avi_session::pipeline::PipelineConfig {
            input_language,
            voice: avi_core::VoiceSelection {
                name: voice_name.to_string(),
                reference: None,
            },
            translation_mode: avi_session::pipeline::TranslationMode::BySentences,
            natural_rate: false,
        },
        engines,
        Arc::new(avi_session::timeline::NoQueue),
        sink.clone(),
    )
    .map_err(|e| CliError::new(ExitCode::Error, "daemon_error", e.to_string()))?;
    *sink.cancel_cell.lock().unwrap() = Some(pipeline.cancel_flag());
    pipeline
        .submit(avi_session::pipeline::SegmentJob {
            segment_id: 0,
            mode,
            input: avi_session::pipeline::SegmentInput::Audio(pcm),
            own_secs,
            own_end_secs: own_secs,
            context_only: false,
        })
        .map_err(|e| CliError::new(ExitCode::Error, "daemon_error", e.to_string()))?;
    pipeline
        .finish()
        .map_err(|e| CliError::new(ExitCode::Error, "daemon_error", e.to_string()))?;
    sink.finish(&progress)
}

/// Reconocedor sin soporte compilado: su fallo es el `CliError` tipado
/// `stt_unsupported`, que `transcribe_speech` conserva tal cual. Así la vía
/// de doblaje no necesita una rama por feature.
#[cfg(not(feature = "native-stt"))]
struct UnsupportedDubStt;

#[cfg(not(feature = "native-stt"))]
impl avi_core::engine::SttEngine for UnsupportedDubStt {
    fn transcribe(
        &self,
        _audio_pcm: &[i16],
    ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
        Err(CliError::new(
            ExitCode::Error,
            "stt_unsupported",
            "Este binario se compiló sin soporte de transcripción (feature 'native-stt').",
        )
        .into())
    }
}

/// Construye los motores locales del doblaje con los envoltorios tipados:
/// el reconocedor del titular compartido, el traductor que exige el modelo
/// aprovisionado y el sintetizador que inyecta temperatura y referencia.
fn local_dub_engines(
    source: &str,
    voice: &VoiceName,
    temperature: Option<f32>,
    stt_dir: std::path::PathBuf,
) -> Result<avi_session::pipeline::SessionEngines, CliError> {
    #[cfg(feature = "native-stt")]
    let stt: Arc<dyn avi_core::engine::SttEngine> =
        STT_HOLDER.get_or_try_init(stt_dir).map_err(|e| {
            CliError::new(
                ExitCode::TranscriptionFailed,
                "transcription_failed",
                "No se pudo cargar el modelo de transcripción.",
            )
            .with_detail(format!("{e:#}"))
        })?;
    #[cfg(not(feature = "native-stt"))]
    let stt: Arc<dyn avi_core::engine::SttEngine> = {
        let _ = stt_dir;
        Arc::new(UnsupportedDubStt)
    };
    let translator = Arc::new(LocalDubTranslator::new(source)?);
    let reference = resolve_voice_reference(&open_voice_store()?, voice)?;
    let synthesizer = Arc::new(LocalDubSynthesizer {
        engine: Arc::new(direct_tts_engine()?),
        reference: reference.map(|r| (r.path, r.fingerprint)),
        temperature,
    });
    #[cfg(feature = "native-stt")]
    let vad = avi_store::ModelStore::new()
        .ok()
        .and_then(|store| store.model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL))
        .and_then(|dir| {
            avi_stt::SileroVadModel::new(dir.join(avi_shared::paths::SILERO_VAD_MODEL_FILE)).ok()
        })
        .map(|model| Arc::new(model) as Arc<dyn avi_core::VadModel>);
    #[cfg(not(feature = "native-stt"))]
    let vad = None;
    Ok(avi_session::pipeline::SessionEngines {
        stt,
        vad,
        es_to_en: translator.clone(),
        en_to_es: translator,
        synthesizer,
    })
}

/// Escribe en `path` el audio acumulado de una entrega como WAV de 24 kHz, mono y
/// 16 bits.
fn write_take_wav(path: &std::path::Path, pcm: &[i16]) -> Result<(), CliError> {
    let wav = audio::encode_pcm_mono_wav(pcm, avi_core::ENGINE_SAMPLE_RATE)
        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?;
    std::fs::write(path, wav).map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Síntesis directa en streaming: el motor local entrega el audio fragmento a
/// fragmento a `delivery`, que lo reproduce, lo acumula o ambas cosas. La etapa
/// `playing` se abre con la primera muestra, en paralelo con `synthesizing`, y
/// `synthesizing` se cierra cuando vuelve la síntesis, antes de esperar a que
/// termine de sonar. Si la síntesis falla a mitad, se corta la reproducción y el
/// error es el de la síntesis; un fallo del dispositivo cancela la síntesis y es
/// `playback_failed`.
///
/// La etapa `SYNTHESIZING` ya está abierta: mientras el motor arranca su
/// residente su detalle es «cargando la voz». El primer audio se mide
/// desde la apertura de esa etapa en el registro.
fn synthesize_streaming_directly(
    request: &DirectSynthesis<'_>,
    progress: &PhaseProgress,
    mut delivery: StreamDelivery,
) -> Result<DeliveryStats, CliError> {
    let (profile, options) = tts_request(
        request.reference,
        request.voice,
        request.temperature,
        request.seed,
        request.language,
        request.rate,
    );
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut playback_failure: Option<CliError> = None;
    let result = progress.while_running(|| {
        request.engine.synthesize_streaming(
            request.text,
            &profile,
            &options,
            &cancel,
            &mut |pcm| {
                if let Err(e) = delivery.push(pcm) {
                    playback_failure = Some(e);
                    return Err(anyhow::anyhow!("falló la reproducción del audio"));
                }
                // La reproducción se abre con la primera muestra, sin cerrar la
                // síntesis, que sigue hasta que vuelve el motor.
                delivery.observe(progress);
                Ok(())
            },
            &mut |step| show_synthesis_step(progress, step),
        )
    });
    match result {
        Ok(()) => {
            // La síntesis terminó de verdad: se cierra ahora, antes de esperar
            // a que suene lo que queda en cola.
            delivery.synthesis_finished(progress);
            delivery.finish(progress)
        }
        Err(e) => {
            delivery.abort();
            Err(playback_failure.unwrap_or_else(|| synthesis_cli_error(e)))
        }
    }
}

/// Valida el override de temperatura (`0 < t <= 2.0`); exit 2 si no calza.
fn validate_temperature(temperature: Option<f32>) -> Result<(), CliError> {
    if let Some(t) = temperature {
        if !(t > 0.0 && t <= 2.0) {
            return Err(CliError::new(
                ExitCode::InvalidInput,
                "usage_error",
                "--temperature debe ser mayor que 0 y como máximo 2.0.",
            ));
        }
    }
    Ok(())
}

/// Parser de `--duration`: segundos enteros mayores que cero. Rechaza el 0 en
/// el parser, antes de abrir el micrófono, igual en todos los comandos.
fn positive_secs(value: &str) -> Result<u64, String> {
    match value.parse::<u64>() {
        Ok(0) => Err("debe ser mayor que cero".to_string()),
        Ok(secs) => Ok(secs),
        Err(_) => Err("debe ser un número entero de segundos".to_string()),
    }
}

#[derive(Parser)]
#[command(name = APP_NAME, version = VERSION, about)]
struct Cli {
    /// Emitir la salida como JSON
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Commands>,
}

/// Localiza el árbol de comandos de clap al español: plantilla con `Uso:`,
/// encabezados `Opciones`/`Argumentos`/`Comandos`, flags propios `-h/--help`
/// y `-V/--version` en español, subcomando `help` deshabilitado y
/// anotaciones `[por defecto: …]`/`[valores posibles: …]` derivadas de los
/// valores reales. Se aplica recursivamente a cada subcomando.
fn localize_command(cmd: clap::Command) -> clap::Command {
    localize_command_node(cmd, true)
}

/// Nodo de `localize_command`: `is_root` solo agrega el flag propio de versión.
fn localize_command_node(cmd: clap::Command, is_root: bool) -> clap::Command {
    let mut cmd = cmd
        .help_template("{before-help}{about-with-newline}\nUso: {usage}\n\n{all-args}{after-help}")
        .subcommand_help_heading("Comandos")
        .subcommand_value_name("COMANDO")
        .disable_help_subcommand(true)
        .disable_help_flag(true)
        .arg(
            clap::Arg::new("help")
                .short('h')
                .long("help")
                .action(clap::ArgAction::Help)
                .help("Muestra la ayuda"),
        );
    if is_root {
        cmd = cmd.disable_version_flag(true).arg(
            clap::Arg::new("version")
                .short('V')
                .long("version")
                .action(clap::ArgAction::Version)
                .help("Muestra la versión"),
        );
    }
    cmd.mut_args(localize_arg)
        .mut_subcommands(|sub| localize_command_node(sub, false))
}

/// Localiza un argumento de clap: encabezado `Argumentos`/`Opciones` salvo
/// encabezado propio, y anotaciones en español derivadas de los valores
/// reales (solo si recibe valor y no las ocultaba ya).
fn localize_arg(arg: clap::Arg) -> clap::Arg {
    let mut arg = arg;
    if arg.get_help_heading().is_none() {
        if arg.is_positional() {
            arg = arg.help_heading("Argumentos");
        } else {
            arg = arg.help_heading("Opciones");
        }
    }
    if arg.get_action().takes_values()
        && !arg.is_hide_default_value_set()
        && !arg.is_hide_possible_values_set()
    {
        let defaults: Vec<String> = arg
            .get_default_values()
            .iter()
            .map(|v| v.to_string_lossy().into_owned())
            .collect();
        let possible: Vec<String> = arg
            .get_possible_values()
            .iter()
            .filter(|pv| !pv.is_hide_set())
            .map(|pv| pv.get_name().to_string())
            .collect();
        if !defaults.is_empty() || !possible.is_empty() {
            let mut help = arg.get_help().map(|h| h.to_string()).unwrap_or_default();
            if !defaults.is_empty() {
                if !help.is_empty() {
                    help.push(' ');
                }
                help.push_str(&format!("[por defecto: {}]", defaults.join(", ")));
            }
            if !possible.is_empty() {
                if !help.is_empty() {
                    help.push(' ');
                }
                help.push_str(&format!("[valores posibles: {}]", possible.join(", ")));
            }
            arg = arg
                .hide_default_value(true)
                .hide_possible_values(true)
                .help(help);
        }
    }
    arg
}

/// Desenlace de contrato de un rechazo de clap: el `reason` con el que sale y el
/// texto en español que lo describe.
struct ClapRejection {
    reason: &'static str,
    message: String,
}

/// Decide el `reason` y el texto en español de un rechazo de clap. Es una
/// función pura sobre el error: no imprime ni termina el proceso. `Io` es
/// `io_error`; el resto, incluidos los tipos que añada clap, `usage_error`.
fn clap_rejection(err: &clap::Error) -> ClapRejection {
    use clap::error::{ContextKind, ErrorKind};
    let param = |k: ContextKind| err.get(k).map(|v| v.to_string()).unwrap_or_default();
    let kind = err.kind();
    let reason = match kind {
        ErrorKind::Io => "io_error",
        _ => "usage_error",
    };
    let message = match kind {
        ErrorKind::UnknownArgument => {
            format!("argumento inesperado '{}'", param(ContextKind::InvalidArg))
        }
        ErrorKind::InvalidValue => {
            let base = format!(
                "valor inválido '{}' para '{}'",
                param(ContextKind::InvalidValue),
                param(ContextKind::InvalidArg)
            );
            let valid = param(ContextKind::ValidValue);
            if valid.is_empty() {
                base
            } else {
                format!("{base}, valores posibles: {valid}")
            }
        }
        ErrorKind::ValueValidation => {
            let cause = std::error::Error::source(err)
                .map(|s| s.to_string())
                .unwrap_or_default();
            if cause.is_empty() {
                format!(
                    "valor inválido '{}' para '{}'",
                    param(ContextKind::InvalidValue),
                    param(ContextKind::InvalidArg)
                )
            } else {
                format!(
                    "valor inválido '{}' para '{}': {cause}",
                    param(ContextKind::InvalidValue),
                    param(ContextKind::InvalidArg)
                )
            }
        }
        ErrorKind::MissingRequiredArgument => {
            format!(
                "faltan argumentos obligatorios: {}",
                param(ContextKind::InvalidArg)
            )
        }
        ErrorKind::InvalidSubcommand => {
            format!(
                "subcomando no reconocido '{}'",
                param(ContextKind::InvalidSubcommand)
            )
        }
        ErrorKind::MissingSubcommand => "falta un subcomando".to_string(),
        ErrorKind::ArgumentConflict => {
            format!(
                "el argumento '{}' no se puede usar junto con '{}'",
                param(ContextKind::InvalidArg),
                param(ContextKind::PriorArg)
            )
        }
        ErrorKind::TooManyValues | ErrorKind::TooFewValues | ErrorKind::WrongNumberOfValues => {
            format!(
                "cantidad de valores incorrecta para '{}'",
                param(ContextKind::InvalidArg)
            )
        }
        ErrorKind::NoEquals => {
            format!(
                "'{}' requiere '=' para asignar su valor",
                param(ContextKind::InvalidArg)
            )
        }
        ErrorKind::InvalidUtf8 => "los argumentos no son UTF-8 válido".to_string(),
        ErrorKind::Io => "no se pudo escribir la salida de la CLI".to_string(),
        ErrorKind::Format => "los argumentos no tienen un formato válido".to_string(),
        // Rama obligada por `#[non_exhaustive]`: un tipo nuevo conserva el
        // contrato de error de uso.
        _ => "no se pudieron interpretar los argumentos".to_string(),
    };
    ClapRejection { reason, message }
}

/// Traduce los rechazos de clap al español conservando el contrato de salida.
/// Con `json_mode` el rechazo sale como envelope con su `reason` por stdout (vía
/// el emisor existente, que aporta `schema_version`); sin él se conserva el
/// texto español por stderr. La ayuda y la versión no son rechazos: con
/// `json_mode` la ayuda sale como payload `{"help"}`, la versión como el payload
/// de `version` y un grupo sin subcomando como `usage_error` con la ayuda del
/// grupo; sin él, los tres conservan el render de clap.
fn render_clap_error(err: clap::Error, json_mode: bool) -> ! {
    use clap::error::ErrorKind;
    let kind = err.kind();
    if json_mode {
        match kind {
            ErrorKind::DisplayHelp => {
                emit_help(true, err.to_string().trim_end());
                terminate_after_response(0)
            }
            ErrorKind::DisplayVersion => {
                // `handle_version` no falla; el código de salida refleja su resultado.
                terminate_after_response(if handle_version(true).is_ok() { 0 } else { 1 })
            }
            ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand => {
                emit_raw_json(json!({
                    "error": format!("Error: falta un subcomando\n\n{}", err.to_string().trim_end()),
                    "reason": "usage_error",
                }));
                terminate_after_response(err.exit_code())
            }
            _ => {}
        }
    }
    // La ayuda y la versión no son rechazos: conservan el render de clap, por el
    // canal que clap eligió y con su código de salida.
    if matches!(
        kind,
        ErrorKind::DisplayHelp
            | ErrorKind::DisplayVersion
            | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    ) {
        let rendered = err.render().to_string();
        let rendered = rendered.trim_end();
        if err.use_stderr() {
            eprintln!("{rendered}");
        } else {
            avi_term::line::write_out_line(rendered);
        }
        terminate_after_response(err.exit_code());
    }
    let rejection = clap_rejection(&err);
    let message = rejection.message;
    let mut lines = vec![format!("Error: {message}")];
    for k in [
        clap::error::ContextKind::SuggestedArg,
        clap::error::ContextKind::SuggestedSubcommand,
        clap::error::ContextKind::SuggestedValue,
    ] {
        if let Some(s) = err.get(k) {
            lines.push(format!("sugerencia: {s}"));
        }
    }
    if let Some(usage) = err.get(clap::error::ContextKind::Usage) {
        let text = usage.to_string();
        let text = text.strip_prefix("Usage: ").unwrap_or(&text);
        lines.push(format!("Uso: {text}"));
    } else {
        // `InvalidValue` y `ValueValidation` no traen uso del subcomando que
        // falló: se muestra el uso de la raíz como orientación mínima, para
        // que todo error en español incluya su línea `Uso:`.
        let mut root = localize_command(Cli::command());
        let text = root.render_usage().to_string();
        let text = text.strip_prefix("Usage: ").unwrap_or(&text);
        lines.push(format!("Uso: {text}"));
    }
    lines.push("Para más información, ejecuta '--help'.".to_string());
    // Con `--json` el mismo texto entra al envelope por stdout y stderr queda en
    // silencio; sin él, el texto va por stderr.
    if json_mode {
        emit_raw_json(json!({
            "error": lines.join("\n"),
            "reason": rejection.reason,
        }));
        terminate_after_response(ExitCode::from_reason(rejection.reason).code())
    }
    // Solo en la salida de texto el prefijo `Error:` lleva color: el sobre JSON
    // no puede contener secuencias ANSI.
    lines[0] = format!(
        "{} {message}",
        avi_term::style::paint(
            avi_term::style::Stream::Stderr,
            avi_term::style::Tone::Error,
            "Error:"
        )
    );
    let fitted: Vec<String> = lines
        .iter()
        .map(|line| avi_term::line::fit_line(line))
        .collect();
    eprintln!("{}", fitted.join("\n"));
    terminate_after_response(ExitCode::from_reason(rejection.reason).code())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonMode {
    /// Autodetección: intenta daemon, cae a directo
    Auto,
    /// Fuerza daemon exclusivo
    ForceDaemon,
    /// Fuerza ejecutor directo sin daemon
    ForceDirect,
}

/// Flags de enrutado, presentes solo en los subcomandos que tienen dos vías
/// (daemon o proceso local): `translate`, `speech synthesize|say|transcribe|dub`
/// y `voice clone`. Los demás comandos no los declaran y los rechazan como
/// argumento desconocido.
#[derive(clap::Args)]
struct Routing {
    /// Fuerza el uso exclusivo del daemon IPC (exit 5 si no responde)
    #[arg(long, conflicts_with = "no_daemon")]
    daemon: bool,

    /// Fuerza la ejecución en proceso local directo (sin daemon)
    #[arg(long, conflicts_with = "daemon")]
    no_daemon: bool,
}

impl Routing {
    fn mode(&self) -> DaemonMode {
        if self.daemon {
            DaemonMode::ForceDaemon
        } else if self.no_daemon {
            DaemonMode::ForceDirect
        } else {
            DaemonMode::Auto
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Abre la interfaz gráfica en el navegador, arrancando el daemon si hace falta
    App,
    /// Muestra la versión del programa
    Version,
    /// Enumera dispositivos de salida de audio y muestra la entrada y la salida predeterminadas
    Devices,
    /// Traducción de texto es<->en
    Translate {
        #[arg(short, long)]
        text: String,
        /// Idioma del texto de entrada
        #[arg(long, default_value = "es", value_parser = ["es", "en"])]
        source_language: String,
        /// Idioma de destino de la traducción
        #[arg(long, default_value = "en", value_parser = ["es", "en"])]
        target_language: String,
        #[command(flatten)]
        routing: Routing,
    },
    /// Gestión de voces clonadas
    Voice {
        #[command(subcommand)]
        action: VoiceCommands,
    },
    /// Síntesis y audios sintetizados
    Speech {
        #[command(subcommand)]
        action: SpeechCommands,
    },
    /// Control del daemon
    Daemon {
        #[command(subcommand)]
        action: DaemonCommands,
    },
    /// Provisiona el runtime: chequeos + descarga de modelos
    Setup {
        /// Vuelve a descargar todos los modelos sobre la copia existente; detiene el daemon si está en marcha
        #[arg(long)]
        force_update: bool,
        /// No pedir la confirmación destructiva de --force-update
        #[arg(long, short)]
        yes: bool,
    },
    /// Limpia datos provisionados de forma granular; --all = unión de --voices/--sessions/--synthetic-speech/--model, sin binario ni PATH
    Cleanup {
        #[arg(long)]
        voices: bool,
        #[arg(long)]
        sessions: bool,
        #[arg(long)]
        synthetic_speech: bool,
        #[arg(long)]
        model: bool,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long, short)]
        yes: bool,
    },
    /// Operaciones sobre la instalación del usuario
    #[command(name = "self")]
    SelfCmd {
        #[command(subcommand)]
        action: SelfSub,
    },
    /// Diagnóstico de entorno
    Doctor {
        /// Recoge los restos pendientes (aparcados, stagings y temporales)
        /// con el barrido existente y vuelve a evaluar el informe
        #[arg(long)]
        repair: bool,
    },
}

/// Subcomandos de self. Se llama SelfSub y no SelfComandos por dos razones:
/// Self es palabra reservada de Rust, y el nombre no debe colisionar por subcadena
/// con el enum de comandos de nivel superior. Lo que el usuario ve en --help es self,
/// que es lo único que la tabla de la CLI declara.
#[derive(Subcommand)]
enum SelfSub {
    /// Instala el bundle del que forma parte este ejecutable, o repara la instalación
    Install {
        /// No provisionar modelos
        #[arg(long)]
        no_setup: bool,
        /// No tocar perfiles ni registro
        #[arg(long)]
        no_modify_path: bool,
        /// Resolver un conflicto en la ruta del enlace sin preguntar
        #[arg(long, short)]
        force: bool,
        /// No pedir confirmación
        #[arg(long)]
        yes: bool,
    },
    /// Elimina el programa, la integración de PATH y (por defecto) el estado
    Uninstall {
        /// Conservar modelos, voces, sesiones y audios sintetizados
        #[arg(long)]
        keep_data: bool,
        /// Mostrar el plan sin modificar el disco
        #[arg(long)]
        dry_run: bool,
        /// No pedir confirmación
        #[arg(long)]
        yes: bool,
    },
    /// Actualiza la instalación a la última estable (o a `--version`), con
    /// verificación de integridad y traspaso al binario nuevo
    Update {
        /// Solo informa de la versión disponible, sin modificar nada
        #[arg(long)]
        check: bool,
        /// Versión objetivo X.Y.Z (por defecto, la última estable)
        #[arg(long)]
        version: Option<String>,
        /// Reinstala la misma versión o degrada a una anterior
        #[arg(long, short)]
        force: bool,
        /// No provisionar modelos tras el reemplazo
        #[arg(long)]
        no_setup: bool,
        /// No pedir confirmación
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum VoiceCommands {
    /// Listar voces registradas
    List,
    /// Clonar una voz desde audio de referencia o micrófono
    #[command(
        after_help = "Uso responsable: clona solo voces con permiso de su titular. Consulta \
                      https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector#uso-ético-y-responsable",
        group(
            clap::ArgGroup::new("clone_input")
                .required(true)
                .multiple(false)
                .args(["speech_reference", "mic"])
        )
    )]
    Clone {
        #[arg(short, long)]
        name: String,
        /// Audio de referencia de habla (WAV, FLAC, MP3, Ogg Vorbis o M4A; mutuamente excluyente con --mic)
        #[arg(short = 's', long, group = "clone_input")]
        speech_reference: Option<String>,
        /// Capturar audio de referencia desde el micrófono
        #[arg(long, group = "clone_input")]
        mic: bool,
        /// Duración fija en segundos (1–30); solo con --mic
        #[arg(long, conflicts_with = "speech_reference", value_parser = positive_secs)]
        duration: Option<u64>,
        /// Sobrescribir una voz existente con el mismo nombre (borra también sus audios sintetizados)
        #[arg(short, long)]
        force: bool,
        /// No pedir confirmación al borrar los audios sintetizados de la voz sobrescrita
        #[arg(long, short)]
        yes: bool,
        /// Limpiar ruido de fondo en la referencia antes de clonar (solo con `native-denoise`).
        #[cfg(feature = "native-denoise")]
        #[arg(long)]
        denoise: bool,
        #[command(flatten)]
        routing: Routing,
    },
    /// Borrar una voz clonada y sus audios sintetizados guardados
    Remove {
        #[arg(short, long)]
        name: String,
        /// No pedir confirmación
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum SpeechCommands {
    /// Limpia el ruido de la pista de voz en archivos de audio y vídeo (DPDFNet + FFmpeg)
    #[cfg(feature = "native-denoise")]
    Denoise {
        #[command(flatten)]
        args: denoise::cli::Cli,
    },
    /// Listar los audios sintetizados guardados
    List {
        /// Filtrar por voz (ausente = todas las voces)
        #[arg(short, long)]
        voice: Option<String>,
    },
    /// Transcribir audio
    #[command(group(
        clap::ArgGroup::new("input").required(true).multiple(false).args(["audio", "mic"])
    ))]
    Transcribe {
        /// Ruta del archivo WAV a transcribir (mutuamente excluyente con --mic)
        #[arg(long)]
        audio: Option<String>,
        /// Transcribir desde el micrófono (mutuamente excluyente con --audio)
        #[arg(long)]
        mic: bool,
        /// Duración fija de grabación en segundos (mayor que cero); solo válido con --mic
        #[arg(long, conflicts_with = "audio", value_parser = positive_secs)]
        duration: Option<u64>,
        /// Idioma hablado en el audio
        #[arg(long, value_parser = ["es", "en"])]
        source_language: String,
        /// Limpiar ruido de fondo antes de transcribir (solo con `native-denoise`).
        #[cfg(feature = "native-denoise")]
        #[arg(long)]
        denoise: bool,
        /// Incluir marcas de tiempo por palabra (`word`, `start_sec`, `end_sec`) en la salida JSON.
        #[arg(long)]
        word_timestamps: bool,
        #[command(flatten)]
        routing: Routing,
    },
    /// Sintetizar un texto y guardar el audio sintetizado
    Synthesize {
        #[arg(short, long)]
        text: String,
        #[arg(short, long, default_value = "default")]
        voice: String,
        /// Etiqueta del audio sintetizado guardado (obligatorio)
        #[arg(short, long)]
        label: String,
        /// Sobrescribir un audio sintetizado existente con la misma etiqueta
        #[arg(short, long)]
        force: bool,
        /// Conservar el audio sintetizado existente con la misma etiqueta sin sintetizar (sale con 0 y `skipped`)
        #[arg(long, conflicts_with_all = ["force", "play"])]
        skip_existing: bool,
        #[arg(long)]
        play: bool,
        /// Idioma del texto de entrada (por defecto igual a --target-language, sin traducir)
        #[arg(long, value_parser = ["es", "en"])]
        source_language: Option<String>,
        /// Idioma/modelo de síntesis (si difiere del origen, el texto se traduce antes de sintetizar)
        #[arg(long, default_value = "es", value_parser = ["es", "en"])]
        target_language: String,
        /// Override del muestreo (por defecto la temperatura de producción; 0 < t <= 2.0)
        #[arg(long)]
        temperature: Option<f32>,
        #[command(flatten)]
        routing: Routing,
    },
    /// Sintetizar y reproducir
    Say {
        #[arg(short, long)]
        text: String,
        #[arg(short, long, default_value = "default")]
        voice: String,
        /// Idioma del texto de entrada (por defecto igual a --target-language, sin traducir)
        #[arg(long, value_parser = ["es", "en"])]
        source_language: Option<String>,
        /// Idioma/modelo de síntesis (si difiere del origen, el texto se traduce antes de sintetizar)
        #[arg(long, default_value = "es", value_parser = ["es", "en"])]
        target_language: String,
        /// Override del muestreo (por defecto la temperatura de producción; 0 < t <= 2.0)
        #[arg(long)]
        temperature: Option<f32>,
        #[command(flatten)]
        routing: Routing,
    },
    /// Doblaje voz→voz: transcribe, traduce, sintetiza y reproduce
    #[command(group(
        clap::ArgGroup::new("input").required(true).multiple(false).args(["audio", "mic"])
    ))]
    Dub {
        /// Archivo de audio a doblar
        #[arg(short = 'a', long)]
        audio: Option<String>,
        #[arg(short, long, default_value = "default")]
        voice: String,
        /// Idioma hablado en el audio de entrada
        #[arg(long, value_parser = ["es", "en"])]
        source_language: String,
        /// Idioma/modelo de síntesis (si difiere del origen, el texto transcrito se traduce antes de sintetizar)
        #[arg(long, default_value = "es", value_parser = ["es", "en"])]
        target_language: String,
        /// Override del muestreo (por defecto la temperatura de producción; 0 < t <= 2.0)
        #[arg(long)]
        temperature: Option<f32>,
        /// Limpiar ruido de fondo antes de doblar (solo con `native-denoise`).
        #[cfg(feature = "native-denoise")]
        #[arg(long)]
        denoise: bool,
        /// Capturar desde el micrófono (mutuamente excluyente con --audio)
        #[arg(long)]
        mic: bool,
        /// Duración fija de grabación en segundos (mayor que cero); solo válido con --mic
        #[arg(long, conflicts_with = "audio", value_parser = positive_secs)]
        duration: Option<u64>,
        #[command(flatten)]
        routing: Routing,
    },
    /// Reproducir un audio sintetizado guardado
    Play {
        #[arg(short, long)]
        label: String,
        #[arg(short, long, default_value = "default")]
        voice: String,
    },
    /// Borrar un audio sintetizado guardado
    Remove {
        #[arg(short, long)]
        label: String,
        #[arg(short, long, default_value = "default")]
        voice: String,
        /// No pedir confirmación
        #[arg(long, short)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum DaemonCommands {
    /// Iniciar el daemon en segundo plano
    Start {
        /// Reiniciar automáticamente el daemon si falla
        #[arg(long)]
        auto_restart: bool,
        /// Número máximo de reintentos con reinicio automático (default 3)
        #[arg(long, default_value_t = 3)]
        max_retries: u32,
        /// Voz a precalentar al arranque (falla de inmediato si no existe)
        #[arg(long, default_value = "default")]
        warm_voice: String,
    },
    /// Detener el daemon
    Stop,
    /// Reiniciar el daemon
    Restart,
    /// Estado del daemon
    Status,
    /// Ejecutar el servidor HTTP del daemon en primer plano
    Serve {
        /// Reiniciar automáticamente el daemon si falla
        #[arg(long)]
        auto_restart: bool,
        /// Número máximo de reintentos con reinicio automático (default 3)
        #[arg(long, default_value_t = 3)]
        max_retries: u32,
        /// Voz a precalentar al arranque (falla de inmediato si no existe)
        #[arg(long, default_value = "default")]
        warm_voice: String,
        /// Fichero donde el hijo publica el resultado de su arranque: su `addr`
        /// real y su estado warm cuando está listo, o la causa tipada si falla
        /// antes (el padre lo consume con espera acotada).
        #[arg(long)]
        ready_file: Option<PathBuf>,
    },
}

// ─── Bootstrap ───────────────────────────────────────────────────────

/// PID del daemon que el manejador de Ctrl+C debe matar: solo el que lanzó
/// este mismo proceso (`daemon start` y `daemon restart` lo dejan en
/// `IN_MEMORY_PID`), nunca el que otro proceso registró en el pidfile. Si el
/// PID es el del propio proceso (`daemon serve` en primer plano), no se mata:
/// el cierre lo hace la escucha de señales del servidor.
fn daemon_to_kill_on_interrupt() -> Option<u32> {
    let pid = IN_MEMORY_PID.load(std::sync::atomic::Ordering::Relaxed);
    (pid != 0 && pid != std::process::id()).then_some(pid)
}

/// Pinta la interrupción desde el registro y, con `--json`, emite el envelope
/// de error `interrupted`. Quien llama tiene tomada la guarda del registro y no
/// la suelta hasta terminar el proceso, así que aquí no se toma de nuevo.
///
/// - Con una pregunta en curso o sin ninguna etapa no transitoria: deja
///   `Interrumpido; no se ha modificado nada.` y, con contexto, `stages: []`.
/// - Con etapas: marca como interrumpidas las que siguen abiertas, pinta su
///   `✗ <Nombre> <duración> · interrumpido`, el separador e `Interrumpido en <t>`.
fn report_interruption(report: &mut avi_term::report::ReportGuard) {
    use avi_term::line::SpecialClosing;

    avi_term::line::take_surface(report);
    let before = report.snapshot();
    let untouched = before.question_active || !before.has_permanent_stage();
    let closing = if untouched {
        SpecialClosing::NothingModified
    } else {
        SpecialClosing::Interrupted
    };
    avi_term::line::special_closing_with(report, closing);
    if avi_term::line::machine_mode() {
        let err = CliError::new(
            ExitCode::Interrupted,
            "interrupted",
            "Interrumpido por el usuario.",
        );
        let mut envelope = json!({
            "error": error_envelope_text(&err),
            "reason": err.reason,
        });
        let snapshot = report.snapshot();
        if untouched && snapshot.context.is_some() {
            envelope["stages"] = json!([]);
        }
        avi_core::json_emitter::emit_raw_json_with(envelope, &snapshot);
    }
}

/// Instalar el handler de señales de terminación → pinta la interrupción + exit 130.
///
/// Con la feature `termination`, `ctrlc::set_handler` atiende Ctrl+C y, en Unix,
/// SIGTERM y SIGHUP: un orquestador que cancele el proceso obtiene el mismo
/// contrato de salida que quien pulsa Ctrl+C. La normalización es deliberada:
/// 143 (SIGTERM) y 129 (SIGHUP) se convierten en 130, el código que el contrato
/// documenta. En Windows la feature solo añade los eventos de cierre de consola.
///
/// Preserva el código 130 en todos los modos. Pinta la interrupción desde el
/// registro de ejecución y, con `--json`, emite su envelope de error antes de
/// cualquier espera. Después mata, si lo hay, solo el árbol del daemon que
/// lanzó este proceso (`taskkill /F /T /PID` en Windows, `kill -9` al grupo en
/// Unix) con deadline breve: un comando cliente nunca mata el daemon ajeno.
/// Vencido el deadline sale igualmente con 130 sin colgarse.
///
/// Un lote `denoise` en curso cancela de forma cooperativa: la primera señal
/// activa su flag y deja que limpie temporales; la segunda termina el proceso
/// por el camino general.
///
/// Instalado en `main` antes del despacho: cubre todos los modos salvo
/// `daemon serve` (`SERVING_DAEMON`), que atiende estas señales por su cuenta en
/// `run_daemon_server` y se apaga de forma ordenada: aquí el handler cede.
fn install_termination_handler() -> Result<(), ctrlc::Error> {
    ctrlc::set_handler(move || {
        // `daemon serve` se apaga por su propia ruta; intervenir aquí lo dejaría en
        // carrera con el cierre del motor residente.
        if SERVING_DAEMON.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        // Un lote `denoise` en curso cancela de forma cooperativa: la primera
        // señal activa su flag y deja que limpie temporales; la segunda
        // termina el proceso por el camino general.
        #[cfg(feature = "native-denoise")]
        if let Some(flag) = DENOISE_CANCEL.get() {
            if !flag.swap(true, std::sync::atomic::Ordering::SeqCst) {
                // `warn` cede antes la línea de fase abierta, para no pegar el
                // aviso al indicador.
                avi_term::line::warn("Cancelación pedida; borrando los temporales…");
                return;
            }
        }
        // La guarda se conserva hasta terminar el proceso: el hilo principal no
        // puede escribir en stderr mientras se pinta la interrupción.
        let mut report = avi_term::report::lock();
        report_interruption(&mut report);
        if let Some(pid) = daemon_to_kill_on_interrupt() {
            daemon::kill_tree_by_pid(pid);
            daemon::wait_for_pid_death(pid, CTRL_C_CLEANUP_DEADLINE);
        }
        // Exit code 130 = interrumpido por el usuario o por una señal de
        // terminación externa (SIGTERM, SIGHUP).
        avi_process::scratch::terminate(ExitCode::Interrupted.code());
    })
}

// ─── Punto de entrada ────────────────────────────────────────────────

/// Filtro de los logs, construido en un único punto.
///
/// Con `RUST_LOG` definida manda la variable, interpretada de forma tolerante
/// (las directivas inválidas se ignoran, como en la convención de `tracing`).
/// Sin ella, la CLI solo muestra `warn` y superiores: stderr queda para los
/// mensajes del producto. El daemon (`daemon serve`) registra además el `info`
/// de los crates propios, que se enumeran porque las directivas filtran por
/// prefijo de módulo y no admiten comodines, y deja las dependencias en `warn`
/// (su `info`, p. ej. `xet_*` durante las descargas, solo es ruido).
fn log_filter(rust_log: Option<&str>, daemon_serve: bool) -> tracing_subscriber::EnvFilter {
    const OWN_CRATES: [&str; 11] = [
        "avi_core",
        "avi_audio",
        "avi_tts",
        "avi_store",
        "avi_daemon",
        "avi_process",
        "avi_stt",
        "avi_translation",
        "avi_lifecycle",
        "avi_shared",
        "ai_voice_interconnector",
    ];
    if let Some(value) = rust_log {
        return tracing_subscriber::EnvFilter::builder().parse_lossy(value);
    }
    let directives = if daemon_serve {
        OWN_CRATES.iter().fold(String::from("warn"), |acc, name| {
            format!("{acc},{name}=info")
        })
    } else {
        String::from("warn")
    };
    tracing_subscriber::EnvFilter::new(directives)
}

fn main() {
    avi_shared::diag_trace::init_origin();
    run_main();
}

#[tokio::main]
async fn run_main() {
    // Libera el scratch del proceso en la vuelta normal y en el pánico; las
    // salidas explícitas pasan por `terminate`, que no ejecuta `Drop`.
    let _scratch_guard = avi_process::scratch::ReleaseGuard;
    // Bootstrap: consola, señales de terminación, parseo de la CLI y tracing
    avi_term::line::init_console();
    // Pre-análisis de los args crudos antes de instalar los handlers: al fallar
    // el parseo no existe `Cli`, así que solo decide si el rechazo se emite como
    // JSON, no qué. Se comparan bytes: un argumento no UTF-8 también cuenta.
    let json_hint = std::env::args_os().skip(1).any(|arg| {
        let bytes = arg.as_encoded_bytes();
        bytes == b"--json".as_slice() || bytes.starts_with(b"--json=")
    });
    // El sumidero de stdout no puede terminar el proceso: el binario instala su
    // política antes de la primera escritura, que incluye la ayuda y los errores
    // de parseo.
    avi_term::line::set_stdout_failure_handler(stdout_write_failed);
    // Una variable de ruta, dirección o URL con bytes no UTF-8 se rechaza aquí,
    // antes de que ninguna lectura la confunda con una variable ausente.
    if let Err(e) = avi_shared::paths::ensure_unicode_environment() {
        exit_with_error(
            json_hint,
            CliError::new(ExitCode::InvalidInput, "usage_error", e.to_string()),
        );
    }
    if let Err(e) = install_termination_handler() {
        exit_with_error(
            json_hint,
            CliError::new(
                ExitCode::Error,
                "startup_failed",
                format!("no se pudo instalar el handler de terminación: {e}"),
            ),
        );
    }

    let cmd = localize_command(Cli::command());
    let matches = cmd
        .try_get_matches()
        .unwrap_or_else(|e| render_clap_error(e, json_hint));
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| render_clap_error(e, json_hint));
    let json_mode = cli.json;
    avi_term::line::set_machine_mode(json_mode);
    let daemon_serve = matches!(
        cli.command,
        Some(Commands::Daemon {
            action: DaemonCommands::Serve { .. }
        })
    );
    SERVING_DAEMON.store(daemon_serve, std::sync::atomic::Ordering::SeqCst);

    // Los logs van a stderr: stdout queda reservado al contrato JSON. Sin color
    // cuando stderr no es una terminal (p. ej. el log del daemon), para que el
    // fichero no lleve códigos ANSI. El parseo de la CLI no usa `tracing`, así que
    // inicializarlo después es seguro.
    {
        use std::io::IsTerminal;
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::util::SubscriberInitExt;
        use tracing_subscriber::Layer;
        tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_ansi(std::io::stderr().is_terminal())
                    .with_filter(log_filter(
                        std::env::var("RUST_LOG")
                            .ok()
                            .filter(|v| !v.is_empty())
                            .as_deref(),
                        daemon_serve,
                    )),
            )
            .init();
    }

    // Los comandos de uso toman el bloqueo de ciclo de vida compartido antes de
    // tocar datos o modelos y lo retienen toda su vida. Si hay una operación de
    // ciclo de vida en curso, terminan aquí con `lifecycle_locked` sin lanzar nada.
    let mut usage_lock = if takes_usage_lock(&cli.command) {
        let program_dir = match lifecycle::channel::registered_program_dir() {
            Ok(dir) => dir,
            Err(e) => exit_with_error(json_mode, lifecycle_error_to_cli(e)),
        };
        match lifecycle::lock::acquire_shared(&program_dir) {
            Ok(lock) => Some(lock),
            Err(e) => exit_with_error(json_mode, lifecycle_error_to_cli(e.into())),
        }
    } else {
        None
    };

    let result = match cli.command {
        Some(Commands::App) => handle_app(json_mode, usage_lock.take()).await,
        Some(Commands::Version) => ok(handle_version(json_mode)),
        Some(Commands::Devices) => ok(handle_devices(json_mode)),
        Some(Commands::Translate {
            text,
            source_language,
            target_language,
            routing,
        }) => ok(handle_translate(
            json_mode,
            routing.mode(),
            &text,
            &source_language,
            &target_language,
        )
        .await),
        Some(Commands::Voice { action }) => ok(handle_voice(json_mode, action).await),
        #[cfg(feature = "native-denoise")]
        Some(Commands::Speech {
            action: SpeechCommands::Denoise { args },
        }) => handle_denoise(json_mode, args),
        Some(Commands::Speech { action }) => ok(handle_speech(json_mode, action).await),
        Some(Commands::Daemon { action }) => {
            handle_daemon(json_mode, action, usage_lock.take()).await
        }
        Some(Commands::Setup { force_update, yes }) => {
            ok(handle_setup(json_mode, force_update, yes).await)
        }
        Some(Commands::Cleanup {
            voices,
            sessions,
            synthetic_speech,
            model,
            all,
            dry_run,
            yes,
        }) => {
            let options = lifecycle::cleanup::Options {
                model,
                voices,
                sessions,
                synthetic_speech,
                all,
                dry_run,
                assume_yes: yes,
                without_installation: false,
            };
            handle_cleanup(json_mode, options).await
        }
        Some(Commands::SelfCmd { action }) => handle_self(json_mode, action).await,
        Some(Commands::Doctor { repair }) => handle_doctor(json_mode, repair),
        None => {
            // Mismo nombre de binario que deriva clap de `argv[0]`, para que el
            // texto coincida byte a byte con el de `--help`.
            let bin_name = std::env::args_os()
                .next()
                .and_then(|a| {
                    std::path::Path::new(&a)
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                })
                .unwrap_or_else(|| APP_NAME.to_string());
            let help = localize_command(Cli::command())
                .bin_name(bin_name)
                .render_help()
                .to_string();
            emit_help(json_mode, help.trim_end());
            Ok(Outcome::Done)
        }
    };

    match result {
        Ok(Outcome::Done) => avi_shared::diag_trace::mark("cli.response_emitted"),
        // Salida por veredicto, que es lo que permite el contrato: el comando ya emitió
        // su payload
        // propio y solo queda fijar el código. Es lo que hace que `doctor --json`
        // emita **un solo objeto** también cuando falla: si esto fuera un `CliError`,
        // `main` adjuntaría detrás el objeto `error` y el envelope sería ilegible.
        Ok(Outcome::Verdict(code)) => terminate_after_response(code),
        Err(err) => exit_with_error(json_mode, err),
    }
}

/// Invocación real del usuario: el nombre del programa seguido de los
/// argumentos recibidos. Los que llevan espacios van entre comillas dobles.
fn invocation_line() -> String {
    std::iter::once(APP_NAME.to_string())
        .chain(std::env::args_os().skip(1).map(|arg| {
            let arg = arg.to_string_lossy();
            if arg.contains(char::is_whitespace) {
                format!("\"{arg}\"")
            } else {
                arg.into_owned()
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Escribe un error en texto por stderr: `Error:` y, si el `reason` tiene
/// solución en la tabla, `Solución:` con `{cmd}` sustituido por la invocación
/// real. El detalle técnico, si lo hay, va al registro de trazas.
fn print_error_text(err: &CliError) {
    let solution = avi_core::exit_codes::solution_for(&err.reason)
        .map(|solution| solution.replace("{cmd}", &invocation_line()));
    print_error_text_with(err, solution.as_deref());
}

/// Escribe un error en texto por stderr con la solución dada. Es el único
/// camino de escritura de `Error:` de los comandos; la solución explícita
/// prevalece sobre la de la tabla de `reason`.
fn print_error_text_with(err: &CliError, solution: Option<&str>) {
    // Tras una etapa no transitoria, el texto de error va detrás del separador.
    if avi_term::report::snapshot().has_permanent_stage() {
        avi_term::line::separator();
    }
    avi_term::line::error(&err.message, solution);
    if let Some(detail) = &err.detail {
        tracing::debug!(reason = %err.reason, detail = %detail, "detalle técnico del error");
    }
}

/// Texto del campo `error` del envelope: el mensaje con su punto final y, si lo
/// hay, el detalle técnico.
fn error_envelope_text(err: &CliError) -> String {
    let message = avi_term::fmt::sentence(&err.message);
    match &err.detail {
        Some(detail) => format!("{message} Detalle: {detail}"),
        None => message,
    }
}

fn terminate_after_response(code: i32) -> ! {
    avi_shared::diag_trace::mark("cli.response_emitted");
    avi_process::scratch::terminate(code)
}

/// Escribe el error por stderr (igual con y sin `--json`: el modo máquina solo
/// cambia stdout) y, con `--json`, emite además su envelope con el `reason`.
/// Sale con el código del error.
fn exit_with_error(json_mode: bool, err: CliError) -> ! {
    print_error_text(&err);
    if json_mode {
        emit_raw_json(json!({
            "error": error_envelope_text(&err),
            "reason": err.reason,
        }));
    }
    terminate_after_response(err.code.code());
}

/// Política de fallo de la escritura a stdout: avisa por stderr (ignorando su
/// propio fallo, porque no hay un tercer canal) y sale con `io_error` (1). Se
/// registra en `main` antes de la primera escritura.
fn stdout_write_failed(err: &std::io::Error) -> ! {
    drop(writeln!(
        std::io::stderr(),
        "Aviso: no se pudo escribir en stdout ({err}); se termina con error de E/S."
    ));
    avi_process::scratch::terminate(ExitCode::from_reason("io_error").code());
}

/// Indica si el comando es de uso: lee o escribe datos o modelos, o lanza el
/// daemon que los usa, y por eso toma el bloqueo de ciclo de vida compartido.
/// No lo toman los de solo diagnóstico (`daemon status`, `daemon stop`,
/// `doctor` sin `--repair`), las simulaciones ni las operaciones de ciclo de
/// vida, que toman el exclusivo por su cuenta. `setup --force-update` es una de
/// ellas: reescribe la caché que leen el daemon y los comandos de uso.
fn takes_usage_lock(command: &Option<Commands>) -> bool {
    match command {
        Some(Commands::App) => true,
        Some(Commands::Translate { .. } | Commands::Voice { .. } | Commands::Speech { .. }) => true,
        Some(Commands::Setup { force_update, .. }) => !force_update,
        Some(Commands::Daemon { action }) => matches!(
            action,
            DaemonCommands::Start { .. } | DaemonCommands::Restart | DaemonCommands::Serve { .. }
        ),
        _ => false,
    }
}

/// Desenlace de un handler ante `main`: éxito, o salida por veredicto, que es lo
/// que permite el contrato.
///
/// Existe como tipo y no como `Result<(), CliError>` porque el veredicto **no es un
/// error**: es un comando que corrió bien y cuyo resultado es negativo. Los casos
/// son `doctor`, cuyo reporte —con `checks` y `failed`— ya está en `stdout`
/// cuando llega aquí, y `daemon stop` cuando la parada no concluye, cuyo
/// envelope con `still_running` ya está en `stdout`.
enum Outcome {
    Done,
    Verdict(i32),
}

/// Cierra el indicador de un comando de voz según el resultado del trabajo: con
/// éxito escribe la línea de cierre `✓ <acción> en <total>` seguida de los
/// extras que calcula `extras` a partir del valor; con error borra la línea
/// activa sin escribir nada.
fn finish_progress<T, E>(
    progress: PhaseProgress,
    result: &Result<T, E>,
    action: &str,
    extras: impl FnOnce(&T) -> Vec<String>,
) {
    match result {
        Ok(value) => {
            progress.finish(action, &extras(value));
        }
        Err(_) => progress.fail(),
    }
}

/// Extras del cierre de un comando con síntesis en streaming: `latencia X`, si
/// hubo reproducción, y los cortes, solo si hubo alguno. La latencia es el mismo
/// valor que lleva el JSON (`latency_ms`); el primer audio, que se mide desde
/// la síntesis, queda en la fila de `synthesizing`.
fn streaming_closing_extras(latency_ms: Option<u64>, stalls: u32) -> Vec<String> {
    let latency = latency_ms.map(|ms| {
        format!(
            "latencia {}",
            avi_term::fmt::duration(std::time::Duration::from_millis(ms))
        )
    });
    let cuts = (stalls > 0).then(|| avi_term::fmt::count(u64::from(stalls), "corte", "cortes"));
    latency.into_iter().chain(cuts).collect()
}

/// Ruta efectiva de un comando para su línea de contexto.
fn route_label(use_daemon: bool) -> &'static str {
    if use_daemon {
        "daemon"
    } else {
        "local"
    }
}

/// Idiomas de un comando para su línea de contexto: `es` sin traducción y
/// `es → en` con ella.
fn languages_label(source: &str, target: &str) -> String {
    if source == target {
        source.to_string()
    } else {
        format!("{source} → {target}")
    }
}

/// Tope, en segundos, de una grabación con micrófono: `--duration` o, sin ella,
/// el menor entre el techo de push-to-talk y el límite `cap` del comando.
fn mic_max_secs(duration: Option<u64>, cap: u64) -> Result<u64, CliError> {
    match duration {
        Some(secs) => Ok(secs),
        None => Ok(push_to_talk_max_secs()?.min(cap)),
    }
}

/// Fuente de audio de un comando para su línea de contexto: `archivo <nombre
/// sin carpeta>` o `micrófono (máximo m:ss)`.
fn audio_source_label(audio: Option<&str>, mic_max: Option<u64>) -> String {
    match (audio, mic_max) {
        (_, Some(max)) => format!(
            "micrófono (máximo {})",
            avi_term::fmt::clock(std::time::Duration::from_secs(max))
        ),
        (Some(path), None) => {
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string());
            format!("archivo {name}")
        }
        (None, None) => "archivo".to_string(),
    }
}

/// Valor de texto de un par del `context` del JSON.
fn text_value(value: impl Into<String>) -> ContextValue {
    ContextValue::Text(value.into())
}

/// Fase del recorrido declarado de un comando.
fn phase_spec(id: &'static str, title: &'static str, stages: Vec<&'static Stage>) -> PhaseSpec {
    PhaseSpec { id, title, stages }
}

/// Fase `Entrada` de los comandos que parten de un audio: grabación con
/// micrófono o lectura de un archivo y, con `denoise`, la limpieza de ruido.
fn input_phase(mic: bool, denoise: bool) -> PhaseSpec {
    let mut stages = vec![if mic {
        &stage::CAPTURING
    } else {
        &stage::READING
    }];
    if denoise {
        stages.push(&stage::DENOISING);
    }
    phase_spec("input", "Entrada", stages)
}

/// Fase `Texto` con la traducción, solo si el idioma de origen difiere del de
/// destino; sin traducción el recorrido no la cuenta.
fn translation_phase(source: &str, target: &str) -> Option<PhaseSpec> {
    (source != target).then(|| phase_spec("text", "Texto", vec![&stage::TRANSLATING]))
}

/// Pares del `context` que describen la fuente de audio: `input` (`mic` o
/// `file`) y, según el caso, `max_secs` (solo micrófono) o `file` (nombre sin
/// carpeta, solo archivo).
fn audio_source_context(
    audio: Option<&str>,
    mic_max: Option<u64>,
) -> Vec<(&'static str, ContextValue)> {
    match (audio, mic_max) {
        (_, Some(max)) => vec![
            ("input", text_value("mic")),
            ("max_secs", ContextValue::Int(max)),
        ],
        (Some(path), None) => {
            let name = std::path::Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string());
            vec![("input", text_value("file")), ("file", text_value(name))]
        }
        (None, None) => vec![("input", text_value("file"))],
    }
}

/// Envuelve un handler que devuelve `Result<(), CliError>` en el tipo de `main`.
fn ok(result: Result<(), CliError>) -> Result<Outcome, CliError> {
    result.map(|()| Outcome::Done)
}

// ─── Handlers ────────────────────────────────────────────────────────

fn handle_version(json_mode: bool) -> Result<(), CliError> {
    if json_mode {
        emit_raw_json(json!({ "name": APP_NAME, "version": VERSION }));
    } else {
        avi_term::line::write_out_line(&format!("{} {}", APP_NAME, VERSION));
    }
    Ok(())
}

/// Emite la ayuda: con `json_mode` como payload `{"help"}`, sin él como texto.
fn emit_help(json_mode: bool, text: &str) {
    if json_mode {
        emit_raw_json(json!({ "help": text }));
    } else {
        avi_term::line::write_out_line(text);
    }
}

/// Subcomando `speech denoise`: la CLI de archivos comparte parser, pipeline y
/// reporting con la biblioteca migrada. El FFmpeg se resuelve solo desde el
/// paquete instalado y la receta por defecto es `studio`.
#[cfg(feature = "native-denoise")]
fn handle_denoise(json_mode: bool, args: denoise::cli::Cli) -> Result<Outcome, CliError> {
    use denoise::cli::BatchOutcome;
    let cancel_flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    drop(DENOISE_CANCEL.set(cancel_flag.clone()));
    // Un error de validación previo al lote sale por `exit_with_error`.
    let outcome = denoise::cli::execute(
        args,
        json_mode,
        true,
        denoise::ffmpeg_io::find_bundled_ffmpeg,
        Some(cancel_flag.clone()),
    )?;
    match outcome {
        BatchOutcome::Done => Ok(Outcome::Done),
        // El lote ya dejó la etapa en curso como interrumpida y borró sus
        // temporales: aquí se pinta la interrupción y se emite su envelope.
        // La cancelación solo nace de la bandera de Ctrl+C y sale con 130.
        BatchOutcome::Cancelled => {
            let untouched = !avi_term::report::snapshot().has_permanent_stage();
            avi_term::line::special_closing(if untouched {
                avi_term::line::SpecialClosing::NothingModified
            } else {
                avi_term::line::SpecialClosing::Interrupted
            });
            if json_mode {
                let err = CliError::new(
                    ExitCode::Interrupted,
                    "interrupted",
                    "Interrumpido por el usuario.",
                );
                let mut envelope = json!({
                    "error": error_envelope_text(&err),
                    "reason": err.reason,
                });
                if untouched && avi_term::report::snapshot().context.is_some() {
                    envelope["stages"] = json!([]);
                }
                emit_raw_json(envelope);
            }
            Ok(Outcome::Verdict(ExitCode::Interrupted.code()))
        }
        // El lote ya escribió su estructura por stderr: aquí va el error en
        // texto y, con `--json`, su envelope con el resultado por archivo.
        BatchOutcome::Failed {
            error,
            files,
            summary,
        } => {
            print_error_text(&error);
            if json_mode {
                emit_raw_json(json!({
                    "error": error_envelope_text(&error),
                    "reason": error.reason,
                    "files": files,
                    "summary": summary,
                }));
            }
            Ok(Outcome::Verdict(error.code.code()))
        }
    }
}

fn handle_devices(json_mode: bool) -> Result<(), CliError> {
    let report = audio::get_devices_json().map_err(|e| {
        audio_error(e, ExitCode::Error, "audio_enumeration_failed", |e| {
            e.to_string()
        })
    })?;
    if json_mode {
        emit_raw_json(report);
    } else {
        avi_term::line::write_out_line("Salidas de audio:");
        let default_output = report["default_output"]["name"].as_str();
        for dev in report["devices"].as_array().into_iter().flatten() {
            avi_term::line::write_out_line(&device_line(dev, default_output));
        }
        avi_term::line::write_out_line(&default_device_line(
            "Entrada predeterminada",
            &report["default_input"],
        ));
    }
    Ok(())
}

/// Línea de texto de un dispositivo predeterminado del JSON de
/// `avi_audio::get_devices_json`: `null` es «ninguna» (el sistema no tiene) y
/// un nombre `null` es «desconocido», como en `device_line`.
fn default_device_line(label: &str, device: &Value) -> String {
    let name = if device.is_null() {
        "ninguna"
    } else {
        device["name"].as_str().unwrap_or("desconocido")
    };
    format!("{label}: {name}")
}

/// Línea de texto de una salida del JSON de `avi_audio::get_devices_json`:
/// `  [<id>] <nombre> · latencia <x,y> ms`, con ` · predeterminada` si su nombre
/// es el de la salida predeterminada. El nombre `null` se muestra como
/// «desconocido» y la latencia `null` como «latencia desconocida».
fn device_line(dev: &Value, default_output: Option<&str>) -> String {
    let name = dev["name"].as_str().unwrap_or("desconocido");
    let latency = match dev["latency"].as_f64() {
        Some(secs) => format!(
            "latencia {} ms",
            format!("{:.1}", secs * 1000.0).replace('.', ",")
        ),
        None => "latencia desconocida".to_string(),
    };
    let default = if default_output.is_some_and(|d| dev["name"].as_str() == Some(d)) {
        " · predeterminada"
    } else {
        ""
    };
    format!("  [{}] {} · {}{}", dev["id"], name, latency, default)
}

/// Techo de la grabación push-to-talk (`AVI_PUSH_TO_TALK_MAX_SECS`): una
/// variable definida pero inválida es un error de uso.
fn push_to_talk_max_secs() -> Result<u64, CliError> {
    avi_audio::push_to_talk_max_secs()
        .map_err(|e| CliError::new(ExitCode::InvalidInput, "usage_error", e.to_string()))
}

/// Par de modelos de traducción para dos idiomas distintos del alfabeto `es|en`
/// que `clap` ya validó: el origen determina el par.
fn translation_pair(source: &str) -> &'static str {
    if source == "es" {
        "es-en"
    } else {
        "en-es"
    }
}

/// Error `daemon_unreachable` por un fallo de conexión: el mensaje está en
/// español y el texto de la biblioteca HTTP (en inglés) va al detalle.
fn daemon_connect_error(addr: &str, cause: &dyn std::fmt::Display) -> CliError {
    CliError::new(
        ExitCode::DaemonUnreachable,
        "daemon_unreachable",
        format!("No se pudo conectar con el daemon en {addr}."),
    )
    .with_detail(cause.to_string())
}

/// Error `model_missing` del modelo de traducción del par de `source`: nombra el
/// modelo sin rutas de la caché; la orden para descargarlo es la solución.
fn translation_model_missing(source: &str) -> CliError {
    CliError::new(
        ExitCode::ModelMissing,
        "model_missing",
        format!(
            "Falta el modelo de traducción {}.",
            translation_pair(source).replace('-', " → ")
        ),
    )
}

async fn handle_translate(
    json_mode: bool,
    daemon_mode: DaemonMode,
    text: &str,
    source: &str,
    target: &str,
) -> Result<(), CliError> {
    if text.trim().is_empty() {
        return Err(CliError::new(
            ExitCode::InvalidInput,
            "empty_text",
            "El texto a traducir está vacío.",
        ));
    }
    // Passthrough: origen == destino → texto intacto, sin motor, sin cabecera
    // ni etapas: solo el resultado etiquetado.
    if source == target {
        let progress = PhaseProgress::new();
        progress.result(Some("Traducción"), text);
        progress.close();
        if json_mode {
            emit_raw_json(translation_envelope(text, source, target));
        }
        return Ok(());
    }
    // Despacho 3 modos vía daemon_client + route_to_daemon
    let client = daemon_client()?;
    let use_daemon = route_to_daemon(daemon_mode).await?;
    // La cabecera va tras validar la invocación y antes del primer acceso a
    // recursos (modelo, daemon): un error de recurso sale con ella.
    avi_term::line::context_with(
        &format!(
            "Traducción {} · {}",
            languages_label(source, target),
            route_label(use_daemon)
        ),
        &[
            ("source_language", text_value(source)),
            ("target_language", text_value(target)),
            ("route", text_value(route_label(use_daemon))),
        ],
    );
    if use_daemon {
        // Única etapa del comando: no deja su línea y queda solo el cierre.
        let progress = PhaseProgress::new().single_stage();
        progress.phase(&stage::TRANSLATING);
        let result = translate_via_daemon(&client, text, source, target, &progress).await;
        if let Ok((translated, _, _)) = &result {
            progress.result(Some("Traducción"), translated);
        }
        finish_progress(progress, &result, "Traducción completada", |_| Vec::new());
        let (translated, source, target) = result?;
        if json_mode {
            emit_raw_json(translation_envelope(&translated, &source, &target));
        }
        return Ok(());
    }
    // Rama local: verifica modelo y traduce
    let model_name = avi_shared::paths::translation_model_name(translation_pair(source));
    let model_store = open_model_store()?;
    #[cfg(feature = "native-translation")]
    let ct2_dir = model_store.model_dir(&model_name);
    if !model_store.is_provisioned(&model_name) {
        return Err(translation_model_missing(source));
    }
    #[cfg(not(feature = "native-translation"))]
    {
        Err(CliError::new(
            ExitCode::Error,
            "translation_unsupported",
            "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
        ))
    }
    #[cfg(feature = "native-translation")]
    {
        // Única etapa del comando: no deja su línea y queda solo el cierre.
        let progress = PhaseProgress::new().single_stage();
        progress.phase(&stage::TRANSLATING);
        progress.tick();
        // Patrón de bloque externo: el trabajo que puede fallar vive en un
        // bloque, y el cierre del indicador —que consume el indicador— se hace
        // fuera, sobre el resultado ya obtenido.
        let result = progress
            .while_running(|| translation::translate(text, &ct2_dir))
            .map_err(|e| {
                CliError::new(
                    ExitCode::TranslationFailed,
                    "translation_failed",
                    e.to_string(),
                )
            });
        if let Ok(translated) = &result {
            progress.result(Some("Traducción"), translated);
        }
        finish_progress(progress, &result, "Traducción completada", |_| Vec::new());
        let translated = match result {
            Ok(translated) => translated,
            Err(e) => return Err(e),
        };
        if json_mode {
            emit_raw_json(translation_envelope(&translated, source, target));
        }
        Ok(())
    }
}

/// Desenlace común de una cancelación tras una pregunta: sin cuerpo, el
/// separador y `Cancelado; no se ha borrado nada.` por stderr en los dos modos
/// y, con `--json`, el envelope `body` con `stages: []`.
fn finish_cancelled(json_mode: bool, mut body: Value) {
    avi_term::line::special_closing(avi_term::line::SpecialClosing::Cancelled);
    if json_mode {
        body["stages"] = json!([]);
        emit_raw_json(body);
    }
}

/// Envelope `--json` de `translate`.
fn translation_envelope(translated: &str, source: &str, target: &str) -> Value {
    json!({
        "status": "translated",
        "translated": translated,
        "source_language": source,
        "target_language": target,
    })
}

/// Traducción opt-in previa a la síntesis: passthrough si origen y destino
/// coinciden; exit 4 si falta el modelo, exit 9 si falla la traducción. La fase
/// ya la abrió quien llama; aquí solo se repinta mientras dura la traducción.
fn translate_if_different(
    text: &str,
    source: &str,
    target: &str,
    progress: &PhaseProgress,
) -> Result<String, CliError> {
    if source == target {
        return Ok(text.to_string());
    }
    let model_name = avi_shared::paths::translation_model_name(translation_pair(source));
    let model_store = open_model_store()?;
    #[cfg(feature = "native-translation")]
    let ct2_dir = model_store.model_dir(&model_name);
    if !model_store.is_provisioned(&model_name) {
        return Err(translation_model_missing(source));
    }
    #[cfg(not(feature = "native-translation"))]
    {
        let _ = progress;
        Err(CliError::new(
            ExitCode::Error,
            "translation_unsupported",
            "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
        ))
    }
    #[cfg(feature = "native-translation")]
    {
        progress
            .while_running(|| translation::translate(text, &ct2_dir))
            .map_err(|e| {
                CliError::new(
                    ExitCode::TranslationFailed,
                    "translation_failed",
                    e.to_string(),
                )
            })
    }
}

// ─── Voice ───────────────────────────────────────────────────────────

async fn handle_voice(json_mode: bool, action: VoiceCommands) -> Result<(), CliError> {
    let voice_store = open_voice_store()?;

    match action {
        VoiceCommands::List => {
            let voices = voice_store
                .list()
                .map_err(|e| CliError::new(ExitCode::Error, "voice_list_failed", e.to_string()))?;
            if json_mode {
                let names: Vec<&str> = voices.iter().map(|v| v.name.as_str()).collect();
                emit_raw_json(json!({ "voices": names }));
            } else {
                avi_term::line::write_out_line("Voces:");
                for v in &voices {
                    let tag = if v.is_factory { " (de fábrica)" } else { "" };
                    avi_term::line::write_out_line(&format!("  {}{}", v.name, tag));
                }
            }
            Ok(())
        }
        VoiceCommands::Clone {
            name,
            speech_reference,
            mic,
            duration,
            force,
            yes,
            #[cfg(feature = "native-denoise")]
            denoise,
            routing,
        } => {
            let denoise = {
                #[cfg(feature = "native-denoise")]
                {
                    denoise
                }
                #[cfg(not(feature = "native-denoise"))]
                {
                    false
                }
            };
            // El indicador nace antes de las validaciones, y el patrón de
            // bloque externo garantiza que se cierra en cualquier camino de
            // salida: éxito, error o cancelación.
            let progress = PhaseProgress::new();
            // Patrón de bloque externo: el trabajo que puede fallar vive en un
            // bloque async y el cierre del indicador —que consume el indicador—
            // se hace fuera, sobre el resultado ya obtenido. Así ningún `?`
            // puede dejar la fase abierta.
            let result = async {
                progress.phase(&stage::VALIDATING);
                // Orden de validaciones del contrato: el nombre se valida antes que el modelo.
                let name = VoiceName::parse(&name).map_err(invalid_name_cli_error)?;
                // Una voz de fábrica es el asset embebido, que la inicialización del
                // almacén restituye: no se clona encima.
                if avi_store::is_factory_name(name.as_str()) {
                    return Err(CliError::new(
                        ExitCode::InvalidInput,
                        "cannot_clone_default",
                        format!("La voz {name} es de fábrica y no se puede clonar."),
                    ));
                }
                // El archivo conserva el orden de validación vigente; el PCM de micrófono
                // se limita tras la captura antes de codificarlo. La duración de
                // la referencia validada alimenta el aviso de referencia corta.
                let mut file_reference_secs: Option<f64> = None;
                if !mic {
                    if let Some(reference) = speech_reference.as_deref() {
                        let reference = std::path::Path::new(reference);
                        file_reference_secs = ensure_clone_reference_within_limit(reference)?;
                        // La existencia del archivo es parte de la invocación,
                        // en las dos rutas: se comprueba antes que el almacén.
                        if !reference.is_file() {
                            return Err(CliError::new(
                                ExitCode::NotFound,
                                "audio_not_found",
                                format!(
                                    "El audio de referencia '{}' no existe.",
                                    reference.display()
                                ),
                            ));
                        }
                    }
                }
                if mic {
                    if duration.is_some_and(|secs| secs > avi_core::MAX_CLONE_REFERENCE_SECS) {
                        return Err(CliError::new(
                            ExitCode::InvalidInput,
                            "audio_too_long",
                            "La duración de grabación supera el límite máximo de clonado (30 s).",
                        ));
                    }
                    if duration.is_none() {
                        if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                            return Err(CliError::new(
                                ExitCode::InvalidInput,
                                "usage_error",
                                "--mic necesita --duration cuando no hay una terminal.",
                            ));
                        }
                        match std::env::var("AVI_PUSH_TO_TALK_MAX_SECS") {
                            Ok(value) => {
                                clone_push_to_talk_limit(Some(&value))?;
                            }
                            Err(std::env::VarError::NotPresent) => {
                                clone_push_to_talk_limit(None)?;
                            }
                            Err(std::env::VarError::NotUnicode(_)) => {
                                push_to_talk_max_secs()?;
                            }
                        }
                    }
                }
                let client = daemon_client()?;
                let use_daemon = route_to_daemon(routing.mode()).await?;
                let mic_max = if mic {
                    Some(mic_max_secs(duration, avi_core::MAX_CLONE_REFERENCE_SECS)?)
                } else {
                    None
                };
                // El cliente y el daemon comparten el directorio de datos, así
                // que una voz existente se rechaza antes de abrir el micrófono
                // o leer la referencia, en las dos rutas; el daemon conserva su
                // propia comprobación como defensa.
                if !force
                    && voice_store
                        .exists(&name)
                        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?
                {
                    return Err(CliError::new(
                        ExitCode::StateConflict,
                        "voice_exists",
                        format!("La voz '{}' ya existe.", name),
                    ));
                }
                // La etapa transitoria de validación no pertenece al recorrido:
                // se descarta antes de declararlo, para que una cancelación
                // posterior no arrastre etapas.
                progress.discard_stage();
                avi_term::report::declare(Pipeline::new(vec![
                    input_phase(mic, denoise),
                    phase_spec("voice", "Voz", vec![&stage::CLONING, &stage::SAVING_VOICE]),
                ]));
                // La cabecera va tras validar la invocación y el almacén, y
                // antes de la confirmación y de cualquier recurso.
                let mut pairs = vec![("voice", text_value(name.as_str()))];
                pairs.extend(audio_source_context(speech_reference.as_deref(), mic_max));
                pairs.push(("route", text_value(route_label(use_daemon))));
                avi_term::line::context_with(
                    &format!(
                        "Clonación de la voz {} · {} · {}",
                        name,
                        audio_source_label(speech_reference.as_deref(), mic_max),
                        route_label(use_daemon)
                    ),
                    &pairs,
                );
                // Sobrescribir la voz se lleva también sus locuciones, grabadas
                // con el contenido anterior: si las hay, se pide la confirmación
                // destructiva antes de capturar o clonar, en las dos rutas.
                let speech_store = open_speech_store()?;
                if force {
                    let labels = speech_store
                        .labels_of(&name)
                        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?;
                    if !labels.is_empty() {
                        progress.yield_line();
                        let decision = confirm_voice_replacement(
                            &voice_store,
                            &speech_store,
                            &name,
                            &labels,
                            yes,
                        );
                        progress.reclaim();
                        if decision? == lifecycle::confirm::Decision::Cancelled {
                            return Ok(None);
                        }
                    }
                }
                let (speech_path, daemon_audio, mic_scratch) = if mic {
                    let capture_rate: u32 = if denoise { 48_000 } else { 24_000 };
                    let mut pcm = capture_mic_with_progress(
                        &progress,
                        capture_rate,
                        duration,
                        avi_core::MAX_CLONE_REFERENCE_SECS,
                    )
                    .await?;
                    truncate_clone_pcm(&mut pcm, capture_rate);
                    if let Some(warning) =
                        short_reference_warning(pcm.len() as f64 / f64::from(capture_rate))
                    {
                        avi_term::line::warn(warning);
                    }
                    let wav = avi_audio::encode_pcm_mono_wav(&pcm, capture_rate)
                        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?;
                    if use_daemon {
                        (None, Some(wav), None)
                    } else {
                        let guard =
                            avi_process::scratch::temp_wav("avi_clone_mic_").map_err(|e| {
                                CliError::new(ExitCode::Error, "io_error", e.to_string())
                            })?;
                        std::fs::write(guard.path(), wav).map_err(|e| {
                            CliError::new(
                                ExitCode::Error,
                                "io_error",
                                format!("{}: {e}", guard.path().display()),
                            )
                        })?;
                        (Some(guard.path().clone()), None, Some(guard))
                    }
                } else {
                    let reference = speech_reference.as_deref().expect("clap exige una fuente");
                    // `reading` usa la duración ya medida al validar la
                    // referencia y, por daemon, lee también sus bytes. La
                    // etapa se cierra antes del aviso para que su línea salga
                    // primero.
                    progress.phase(&stage::READING);
                    let secs = file_reference_secs;
                    let bytes = if use_daemon {
                        Some(std::fs::read(reference).map_err(|e| {
                            CliError::new(
                                ExitCode::NotFound,
                                "audio_not_found",
                                format!("El audio de referencia '{}' no existe: {}", reference, e),
                            )
                        })?)
                    } else {
                        None
                    };
                    progress.end_stage();
                    if let Some(warning) = secs.and_then(short_reference_warning) {
                        avi_term::line::warn(warning);
                    }
                    (Some(PathBuf::from(reference)), bytes, None)
                };
                if use_daemon {
                    let audio_bytes =
                        daemon_audio.expect("la ruta daemon siempre tiene la referencia");
                    let (cloned_name, cloned_speech, precomputed, removed_speech) =
                        clone_via_daemon(
                            &client,
                            name.as_str(),
                            &audio_bytes,
                            force,
                            denoise,
                            &progress,
                        )
                        .await?;
                    return Ok(Some((
                        cloned_name,
                        PathBuf::from(cloned_speech),
                        precomputed,
                        removed_speech,
                    )));
                }
                let _mic_scratch = mic_scratch;
                let speech_path = speech_path.expect("ruta local");
                // Limpieza de ruido de referencia (opt-in) antes del clonado
                // directo. Resuelve el modelo y verifica integridad antes de
                // convertir a 48 kHz; un modelo ausente falla con `model_missing`.
                let speech_path = speech_path.to_path_buf();
                // El WAV limpio vive en este directorio temporal, así que debe
                // sobrevivir hasta que termine el clonado: si se suelta al salir
                // del bloque, la ruta queda apuntando a un archivo borrado.
                #[cfg(feature = "native-denoise")]
                let (_denoise_scratch, speech_path) = if denoise {
                    // La limpieza es trabajo de varios segundos: tiene su etapa
                    // visible, que cierra la etapa siguiente.
                    progress.phase(&stage::DENOISING);
                    let work_dir =
                        avi_process::scratch::tempdir("avi_clone_denoise_").map_err(|e| {
                            CliError::new(ExitCode::Error, "io_error", format!("{e:#}"))
                        })?;
                    let cleaned_path = work_dir.path().join("reference_clean.wav");
                    let models =
                        denoise::service::ServiceModels::resolve().map_err(|e| e.to_cli_error())?;
                    progress
                        .while_running(|| {
                            models.denoise_reference_file(
                                speech_path.as_path(),
                                &cleaned_path,
                                24_000,
                                work_dir.path(),
                            )
                        })
                        .map_err(|e| e.to_cli_error())?;
                    (Some(work_dir), cleaned_path)
                } else {
                    (None, speech_path)
                };

                progress.yield_line();
                let engine_result = direct_tts_engine();
                progress.reclaim();
                let engine = engine_result?;
                let model_dir = engine.base_model_dir.as_ref().ok_or_else(|| {
                    CliError::new(
                        ExitCode::ModelMissing,
                        "model_missing",
                        "Falta el modelo de clonación de voz.",
                    )
                })?;
                // Temporal con dueño: se borra al soltarse por cualquier camino y,
                // si el proceso muere antes, el barrido del scratch lo recoge.
                let tmp_qvoice = avi_process::scratch::tempfile("avi_clone_", ".qvoice")
                    .map_err(|e| CliError::new(ExitCode::Error, "io_error", format!("{e:#}")))?
                    .into_temp_path();
                progress.phase_detail(&stage::CLONING, stage::CLONING_DETAIL);
                progress.tick();
                let cloned = progress
                    .while_running(|| {
                        avi_tts::clone_voice(model_dir, speech_path.as_path(), &tmp_qvoice)
                    })
                    .and_then(|()| {
                        progress.phase(&stage::SAVING_VOICE);
                        avi_store::replace_voice(&voice_store, &speech_store, &name, &tmp_qvoice)
                    });
                let replaced = cloned.map_err(|e| {
                    // La referencia ya se validó decodificándola antes de
                    // clonar: todo fallo que llega aquí es del motor o de la
                    // publicación de la voz, no de la referencia.
                    CliError::new(
                        ExitCode::Error,
                        "voice_clone_failed",
                        "No se pudo clonar la voz.",
                    )
                    .with_detail(e.to_string())
                })?;
                Ok(Some((
                    name.to_string(),
                    replaced.reference,
                    false,
                    replaced.removed_speech,
                )))
            }
            .await;
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(e) => {
                    progress.fail();
                    return Err(e);
                }
            };
            let Some((cloned_name, saved_qvoice, precomputed, removed_speech)) = outcome else {
                // La pregunta va antes de abrir ninguna etapa: no hay nada que
                // registrar como fallido y la cancelación sale sin cuerpo.
                progress.close();
                finish_cancelled(
                    json_mode,
                    json!({
                        "status": "cancelled",
                        "name": name.to_lowercase(),
                        "removed_speech": Vec::<String>::new(),
                    }),
                );
                return Ok(());
            };
            let mut extras = Vec::new();
            if !removed_speech.is_empty() {
                extras.push(format!(
                    "se borraron {}",
                    avi_term::fmt::count(
                        removed_speech.len() as u64,
                        "audio sintetizado anterior",
                        "audios sintetizados anteriores"
                    )
                ));
            }
            progress.finish(&format!("Voz {cloned_name} clonada"), &extras);
            // La única referencia de habla produce `reference.qvoice`; el audio
            // de entrada no se persiste. La ruta local no tiene residente TTS
            // persistente, así que `precomputed` es `false` en esa vía.
            if json_mode {
                emit_raw_json(json!({
                    "status": "cloned",
                    "name": cloned_name,
                    "speech": saved_qvoice.to_string_lossy().to_string(),
                    "precomputed": precomputed,
                    "removed_speech": removed_speech,
                }));
            }
            Ok(())
        }
        VoiceCommands::Remove { name, yes } => {
            let name = VoiceName::parse(&name).map_err(invalid_name_cli_error)?;
            // Validación estructural: fábrica protegida se rechaza antes de tocar el store,
            // sin depender del mensaje de error (evita string matching frágil).
            if avi_store::is_factory_name(name.as_str()) {
                return Err(CliError::new(
                    ExitCode::InvalidInput,
                    "cannot_remove_default",
                    format!("La voz {name} es de fábrica y no se puede borrar."),
                ));
            }
            if !voice_store
                .exists(&name)
                .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?
            {
                return Err(CliError::new(
                    ExitCode::NotFound,
                    "voice_not_found",
                    format!("La voz '{}' no existe.", name),
                ));
            }
            // La cabecera va tras validar nombre, fábrica y existencia, y antes
            // del plan de borrado y de la pregunta.
            avi_term::line::context_with(
                &format!("Borrado de la voz {name}"),
                &[("voice", text_value(name.as_str()))],
            );
            // Los audios sintetizados se van con su voz. Siempre se muestra el
            // plan y se pide la confirmación destructiva antes de borrar nada,
            // también cuando la voz no tiene ninguno.
            let speech_store = open_speech_store()?;
            let labels = speech_store
                .labels_of(&name)
                .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?;
            let voice_dir = voice_store.voice_dir(&name);
            let speech_dir = speech_store.voice_dir(&name);
            let (summary, question, entries) = if labels.is_empty() {
                (
                    vec![format!("Se borrará la voz {name}:")],
                    format!("¿Borrar la voz {name}?"),
                    vec![lifecycle::confirm::PlanEntry {
                        size: Some(lifecycle::cleanup::path_size(&voice_dir)),
                        path: voice_dir,
                    }],
                )
            } else {
                let speech_count = avi_term::fmt::count(
                    labels.len() as u64,
                    "audio sintetizado",
                    "audios sintetizados",
                );
                (
                    vec![format!("Se borrará la voz {name} y sus {speech_count}:")],
                    format!("¿Borrar la voz {name} y sus {speech_count}?"),
                    vec![
                        lifecycle::confirm::PlanEntry {
                            size: Some(lifecycle::cleanup::path_size(&voice_dir)),
                            path: voice_dir,
                        },
                        lifecycle::confirm::PlanEntry {
                            size: Some(lifecycle::cleanup::path_size(&speech_dir)),
                            path: speech_dir,
                        },
                    ],
                )
            };
            let decision = {
                let stdin = std::io::stdin();
                let mut input = stdin.lock();
                // La espera de la respuesta no cuenta como trabajo del comando.
                avi_term::report::begin_question();
                // La cancelación la pinta el cierre especial detrás del
                // separador, no el texto de `confirm`.
                let decision = lifecycle::confirm::confirm_without_cancel_notice(
                    &lifecycle::confirm::Confirmation {
                        kind: lifecycle::confirm::Kind::Destructive,
                        question: &question,
                        summary: &summary,
                        entries: &entries,
                        assume_yes: yes,
                        stdin_is_terminal: std::io::IsTerminal::is_terminal(&stdin),
                    },
                    &mut input,
                    &mut std::io::stderr(),
                );
                avi_term::report::end_question(matches!(
                    decision,
                    Ok(lifecycle::confirm::Decision::Proceed)
                ));
                decision.map_err(lifecycle_error_to_cli)?
            };
            if decision == lifecycle::confirm::Decision::Cancelled {
                finish_cancelled(
                    json_mode,
                    json!({
                        "status": "cancelled",
                        "voice": name,
                        "removed_speech": Vec::<String>::new(),
                    }),
                );
                return Ok(());
            }
            // Única etapa del comando: no deja su línea y queda solo el cierre.
            let progress = PhaseProgress::new().single_stage();
            let result = 'work: {
                progress.phase(&stage::REMOVING);
                break 'work avi_store::remove_voice(&voice_store, &speech_store, &name)
                    .map_err(|e| CliError::new(ExitCode::Error, "io_error", e));
            };
            finish_progress(
                progress,
                &result,
                &format!("Voz {name} borrada"),
                |removed_speech| {
                    if removed_speech.is_empty() {
                        Vec::new()
                    } else {
                        vec![format!(
                            "y {}",
                            avi_term::fmt::count(
                                removed_speech.len() as u64,
                                "audio sintetizado",
                                "audios sintetizados"
                            )
                        )]
                    }
                },
            );
            let removed_speech = result?;
            if json_mode {
                emit_raw_json(json!({
                    "status": "removed",
                    "voice": name,
                    "removed_speech": removed_speech,
                }));
            }
            Ok(())
        }
    }
}

// ─── Speech ──────────────────────────────────────────────────────────

/// Captura PCM del micrófono en `spawn_blocking`: `duration` fija la
/// Captura PCM del micrófono a `target_rate` Hz (16, 24 o 48 kHz) en modo
/// duración fija o push-to-talk: `Some(secs)` captura por N segundos; `None`
/// (solo alcanzable en TTY, ver guardas de `--duration`) dispara push-to-talk
/// hasta Enter (`capture_mono_pcm_until_enter`). `max_secs` es el techo de
/// duración del push-to-talk (se combina con el techo de entorno).
async fn capture_mic_pcm(
    target_rate: u32,
    duration: Option<u64>,
    max_secs: u64,
    observer: Arc<MicObserver>,
) -> Result<Vec<i16>, CliError> {
    if duration.is_none() {
        // Valida la variable antes de abrir el micrófono, para que una variable
        // inválida salga como `usage_error` y no como fallo de captura.
        push_to_talk_max_secs()?;
    }
    tokio::task::spawn_blocking(move || {
        let svc = audio::AudioService::new();
        match duration {
            Some(secs) => svc.capture_mono_pcm(target_rate, secs, observer),
            None => svc.capture_mono_pcm_until_enter(target_rate, max_secs, observer),
        }
    })
    .await
    .map_err(|e| {
        CliError::new(
            ExitCode::TranscriptionFailed,
            "transcription_failed",
            e.to_string(),
        )
    })?
    .map_err(|e| {
        audio_error(
            e,
            ExitCode::TranscriptionFailed,
            "transcription_failed",
            |e| e.to_string(),
        )
    })
}

/// Clasificador único de los errores de las operaciones de audio (captura,
/// reproducción y enumeración). El entorno se clasifica por tipo: sin backend
/// de audio, sin entrada o sin salida predeterminada es un recurso ausente
/// (exit 3) y una captura sin muestras es entrada inválida (exit 2), sea cual
/// sea la operación. Lo demás conserva el `code`, el `reason` y el mensaje
/// propios de la operación.
fn audio_error(
    e: anyhow::Error,
    code: ExitCode,
    reason: &str,
    message: impl FnOnce(&anyhow::Error) -> String,
) -> CliError {
    if e.downcast_ref::<avi_audio::AudioBackendUnavailable>()
        .is_some()
    {
        CliError::new(
            ExitCode::NotFound,
            "audio_backend_unavailable",
            e.to_string(),
        )
    } else if e.downcast_ref::<avi_audio::NoInputDevice>().is_some() {
        CliError::new(ExitCode::NotFound, "no_input_device", e.to_string())
    } else if e.downcast_ref::<avi_audio::NoOutputDevice>().is_some() {
        CliError::new(ExitCode::NotFound, "no_output_device", e.to_string())
    } else if e.downcast_ref::<avi_audio::EmptyAudio>().is_some() {
        CliError::new(ExitCode::InvalidInput, "empty_audio", e.to_string())
    } else {
        CliError::new(code, reason, message(&e))
    }
}

/// Rechaza con exit 3 (`audio_not_found`) un `--audio` que no es un archivo
/// existente. Se llama antes de despachar al daemon o a la vía local para que
/// ambas devuelvan el mismo código.
fn validate_audio_arg(audio: &std::path::Path) -> Result<(), CliError> {
    if audio.is_file() {
        Ok(())
    } else {
        Err(CliError::new(
            ExitCode::NotFound,
            "audio_not_found",
            format!("El archivo de audio '{}' no existe.", audio.display()),
        ))
    }
}

/// Error de uso (exit 2, `audio_too_long`) cuando el audio de `operation`
/// supera `max_secs` segundos; `operation` es el sujeto de la frase.
fn audio_too_long(operation: &str, actual_secs: f64, max_secs: u64) -> CliError {
    CliError::new(
        ExitCode::InvalidInput,
        "audio_too_long",
        format!(
            "{operation} dura {} s y el máximo es {max_secs} s.",
            actual_secs.ceil() as u64
        ),
    )
}

/// Rechaza el WAV de `path` cuya cabecera declara más de `max_secs` segundos.
/// Un archivo ausente o que no es WAV no se mide: lo informa la lectura posterior.
fn ensure_wav_within_limit(
    path: &std::path::Path,
    operation: &str,
    max_secs: u64,
) -> Result<(), CliError> {
    match avi_audio::wav_duration_secs(path) {
        Some(secs) if secs > max_secs as f64 => Err(audio_too_long(operation, secs, max_secs)),
        _ => Ok(()),
    }
}

/// Rechaza el PCM mono a `sample_rate` Hz que supera `max_secs` segundos.
fn ensure_pcm_within_limit(
    pcm: &[i16],
    sample_rate: u32,
    operation: &str,
    max_secs: u64,
) -> Result<(), CliError> {
    if pcm.len() as u64 > max_secs * u64::from(sample_rate) {
        return Err(audio_too_long(
            operation,
            pcm.len() as f64 / f64::from(sample_rate),
            max_secs,
        ));
    }
    Ok(())
}

/// Limita el PCM del micrófono a 30 segundos a `sample_rate` Hz sin rellenar las capturas cortas.
/// Aviso de referencia de clonado más corta que el mínimo recomendado, o `None`
/// si alcanza el mínimo. La duración se trunca a una décima, con coma decimal,
/// para no redondear hacia arriba una referencia que no llega al mínimo.
fn short_reference_warning(secs: f64) -> Option<String> {
    if secs >= avi_core::RECOMMENDED_CLONE_REFERENCE_SECS as f64 {
        return None;
    }
    let shown = format!("{:.1}", (secs * 10.0).floor() / 10.0).replace('.', ",");
    Some(format!(
        "La referencia dura {shown} s; se recomienda al menos {} s de habla continua para una huella de voz fiable",
        avi_core::RECOMMENDED_CLONE_REFERENCE_SECS
    ))
}

fn truncate_clone_pcm(pcm: &mut Vec<i16>, sample_rate: u32) {
    pcm.truncate((avi_core::MAX_CLONE_REFERENCE_SECS * u64::from(sample_rate)) as usize);
}

fn validate_clone_push_to_talk_limit(limit: u64) -> Result<(), CliError> {
    if limit > avi_core::MAX_CLONE_REFERENCE_SECS {
        return Err(CliError::new(
            ExitCode::InvalidInput,
            "audio_too_long",
            format!(
                "AVI_PUSH_TO_TALK_MAX_SECS ({limit}) supera el límite máximo de clonado ({} s).",
                avi_core::MAX_CLONE_REFERENCE_SECS
            ),
        ));
    }
    Ok(())
}

fn clone_push_to_talk_limit(value: Option<&str>) -> Result<u64, CliError> {
    let limit = match value {
        None => avi_core::MAX_CLONE_REFERENCE_SECS,
        Some(value) => value.trim().parse::<u64>().map_err(|_| {
            CliError::new(ExitCode::InvalidInput, "usage_error", format!("AVI_PUSH_TO_TALK_MAX_SECS='{value}' no es válida; debe ser un entero de segundos sin signo"))
        })?,
    };
    validate_clone_push_to_talk_limit(limit)?;
    Ok(limit)
}

#[cfg(test)]
mod clone_push_to_talk_tests {
    #[test]
    fn absent_ptt_limit_uses_clone_maximum() {
        assert_eq!(
            super::clone_push_to_talk_limit(None).expect("techo predeterminado"),
            30
        );
    }

    #[test]
    fn explicit_ptt_limit_is_validated() {
        for value in ["1", "30"] {
            assert_eq!(
                super::clone_push_to_talk_limit(Some(value)).expect("techo válido"),
                value.parse::<u64>().unwrap()
            );
        }
        assert_eq!(
            super::clone_push_to_talk_limit(Some("31"))
                .unwrap_err()
                .reason,
            "audio_too_long"
        );
        assert_eq!(
            super::clone_push_to_talk_limit(Some("inválido"))
                .unwrap_err()
                .reason,
            "usage_error"
        );
    }

    #[test]
    fn ptt_limit_above_clone_max_is_audio_too_long() {
        let error = super::validate_clone_push_to_talk_limit(31)
            .expect_err("debe rechazar un techo superior al máximo de clonación");
        assert_eq!(error.reason, "audio_too_long");
    }

    #[test]
    fn ptt_limit_at_or_below_clone_max_is_accepted() {
        for limit in [1, 30] {
            super::validate_clone_push_to_talk_limit(limit).expect("techo válido");
        }
    }
}

/// Valida la referencia de clonado decodificándola, igual que el motor la
/// aceptaría: aplica el tope de duración a cualquier formato y rechaza lo
/// que el motor rechazaría. Devuelve su duración si es válida. Un fallo de
/// lectura devuelve `Ok(None)` para que la comprobación de existencia que
/// sigue produzca `audio_not_found`.
fn ensure_clone_reference_within_limit(path: &std::path::Path) -> Result<Option<f64>, CliError> {
    const OPERATION: &str = "La referencia de clonado";
    match avi_audio::reference::decode_reference_file(path) {
        Ok(decoded) => {
            let secs = decoded.duration_secs();
            if secs > avi_core::MAX_CLONE_REFERENCE_SECS as f64 {
                return Err(audio_too_long(
                    OPERATION,
                    secs,
                    avi_core::MAX_CLONE_REFERENCE_SECS,
                ));
            }
            Ok(Some(secs))
        }
        Err(avi_audio::reference::ReferenceError::Invalid(detail)) => Err(CliError::new(
            ExitCode::InvalidInput,
            "invalid_audio",
            avi_audio::reference::ReferenceError::Invalid(detail.clone()).to_string(),
        )
        .with_detail(detail)),
        Err(avi_audio::reference::ReferenceError::Io(_)) => Ok(None),
    }
}

/// Cuántos niveles recientes dibuja el medidor de la línea de grabación.
const METER_LEVELS: usize = 5;

/// Estado de una grabación con micrófono, que el hilo de captura actualiza y el
/// lado asíncrono lee para pintar la línea viva.
#[derive(Default)]
struct MicCaptureState {
    /// Tiempo grabado.
    elapsed: std::time::Duration,
    /// Tope de la grabación; cero mientras no ha empezado.
    max: std::time::Duration,
    /// Últimos niveles, en dBFS, del más antiguo al más reciente.
    levels: std::collections::VecDeque<f32>,
    /// La grabación la detiene el usuario con Enter.
    until_enter: bool,
    /// La grabación terminó porque venció su tope.
    limit_reached: bool,
}

/// Observador de la captura del micrófono: solo guarda el estado. No toca el
/// indicador, porque la biblioteca de audio lo llama desde su hilo bloqueante.
#[derive(Default)]
struct MicObserver {
    state: std::sync::Mutex<MicCaptureState>,
}

impl MicObserver {
    fn lock(&self) -> std::sync::MutexGuard<'_, MicCaptureState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Detalle de la fila de `capturing`, o `None` mientras no ha empezado:
    /// `máximo m:ss · <medidor>` y, si la detiene Enter, ` · Enter para
    /// detener`. El tiempo grabado lo da la columna de tiempo de la fila.
    fn live_detail(&self) -> Option<String> {
        let state = self.lock();
        if state.max.is_zero() {
            return None;
        }
        let levels: Vec<f32> = state.levels.iter().copied().collect();
        let mut detail = format!(
            "máximo {} · {}",
            avi_term::fmt::clock(state.max),
            avi_term::fmt::level_meter(&levels)
        );
        if state.until_enter {
            detail.push_str(" · Enter para detener");
        }
        Some(detail)
    }

    fn limit_reached(&self) -> bool {
        self.lock().limit_reached
    }
}

impl audio::CaptureObserver for MicObserver {
    fn started(&self, max: std::time::Duration, until_enter: bool) {
        let mut state = self.lock();
        state.max = max;
        state.until_enter = until_enter;
    }

    fn progress(&self, elapsed: std::time::Duration, level_dbfs: f32) {
        let mut state = self.lock();
        state.elapsed = elapsed;
        if state.levels.len() == METER_LEVELS {
            state.levels.pop_front();
        }
        state.levels.push_back(level_dbfs);
    }

    fn limit_reached(&self) {
        self.lock().limit_reached = true;
    }
}

/// Cadencia con la que la fila de grabación se actualiza.
const CAPTURE_REPAINT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(100);

/// Valida el PCM adquirido: un PCM vacío se rechaza con exit 2
/// (`empty_audio`) y uno que supera `max_secs` segundos con exit 2
/// (`audio_too_long`); `subject` es el sujeto de la frase del límite.
fn validate_acquired_pcm(
    pcm: &[i16],
    sample_rate: u32,
    max_secs: u64,
    subject: &str,
) -> Result<(), CliError> {
    if pcm.is_empty() {
        return Err(CliError::new(
            ExitCode::InvalidInput,
            "empty_audio",
            "No se capturó audio; pulsa Enter después de hablar o verifica el micrófono.",
        ));
    }
    ensure_pcm_within_limit(pcm, sample_rate, subject, max_secs)
}

/// Captura PCM del micrófono abriendo la etapa `CAPTURING`. Con terminal, el
/// detalle de la fila muestra el tope, el nivel y, si la detiene Enter, la
/// indicación de Enter, y la columna de tiempo el tiempo grabado; sin terminal,
/// el detalle de apertura dice el tope una sola vez. Al terminar la captura
/// cierra la etapa y avisa si se alcanzó el límite de grabación o si no se
/// detectó voz. Los fallos son los de [`capture_mic_pcm`].
async fn capture_mic_with_progress(
    progress: &PhaseProgress,
    target_rate: u32,
    duration: Option<u64>,
    max_secs: u64,
) -> Result<Vec<i16>, CliError> {
    let shown_max = mic_max_secs(duration, max_secs)?;
    progress.phase_detail(
        &stage::CAPTURING,
        &format!(
            "máximo {}",
            avi_term::fmt::clock(std::time::Duration::from_secs(shown_max))
        ),
    );
    let observer = Arc::new(MicObserver::default());
    let mut capture = Box::pin(capture_mic_pcm(
        target_rate,
        duration,
        max_secs,
        observer.clone(),
    ));
    let captured = loop {
        match tokio::time::timeout(CAPTURE_REPAINT_INTERVAL, &mut capture).await {
            Ok(result) => break result,
            Err(_elapsed) => {
                if let Some(detail) = observer.live_detail() {
                    progress.live_detail(&stage::CAPTURING, &detail);
                }
                progress.tick();
            }
        }
    };
    let pcm = captured?;
    // Una grabación detenida con Enter desde una terminal deja el eco del
    // Enter bajo la línea viva: se sube antes de que el indicador la limpie.
    if duration.is_none() && !observer.limit_reached() && std::io::stdin().is_terminal() {
        progress.climb_echoed_enter();
    }
    // Cierra la etapa de grabación antes de los avisos, para que su línea
    // terminada salga primero.
    progress.phase(&stage::VALIDATING);
    if observer.limit_reached() {
        avi_term::line::warn(format!(
            "Se alcanzó el límite de grabación ({}); se detiene",
            avi_term::fmt::clock(std::time::Duration::from_secs(shown_max))
        ));
    }
    let level = audio::loudest_window_dbfs(&pcm, target_rate);
    if level < audio::SILENCE_THRESHOLD_DBFS {
        avi_term::line::warn(format!(
            "No se detectó voz en la grabación (nivel máximo {level:.0} dBFS); comprueba que el micrófono no esté silenciado"
        ));
    }
    Ok(pcm)
}

/// Obtiene el PCM 16 kHz mono desde el micrófono o desde un WAV pintando la
/// etapa `CAPTURING` o `READING`, y lo valida con
/// [`validate_acquired_pcm`] (vacío y límite de `max_secs` con el sujeto
/// `subject`). Con `mic == false`, `audio` debe ser `Some`. Traduce los fallos
/// al contrato: archivo ausente exit 3, WAV inválido exit 2, error de E/S
/// exit 1; en la captura, sin entrada predeterminada o sin backend de audio
/// exit 3, audio vacío exit 2 y el resto exit 10 (`transcription_failed`).
/// `max_secs` es también el techo de la captura push-to-talk.
async fn acquire_pcm_with_progress(
    progress: &PhaseProgress,
    audio: Option<&str>,
    mic: bool,
    duration: Option<u64>,
    max_secs: u64,
    subject: &str,
) -> Result<Vec<i16>, CliError> {
    let pcm = if mic {
        capture_mic_with_progress(progress, 16_000, duration, max_secs).await?
    } else {
        progress.phase(&stage::READING);
        read_wav_pcm(audio.expect("validado arriba"))?
    };
    validate_acquired_pcm(&pcm, 16_000, max_secs, subject)?;
    Ok(pcm)
}

/// Lee un WAV como PCM 16 kHz mono y traduce los fallos al contrato.
fn read_wav_pcm(path: &str) -> Result<Vec<i16>, CliError> {
    avi_audio::load_wav_16k_mono_pcm(std::path::Path::new(path)).map_err(|e| {
        let error = match e {
            avi_audio::WavLoadError::NotFound => CliError::new(
                ExitCode::NotFound,
                "audio_not_found",
                format!("El archivo de audio '{path}' no existe."),
            ),
            avi_audio::WavLoadError::Invalid(_) => {
                CliError::new(ExitCode::InvalidInput, "invalid_audio", e.to_string())
            }
            avi_audio::WavLoadError::Io(_) => {
                CliError::new(ExitCode::Error, "io_error", e.to_string())
            }
        };
        match e.detail() {
            Some(detail) => error.with_detail(detail),
            None => error,
        }
    })
}

/// Decisión que toma el menú interactivo `--play` y que resuelve su llamador.
///
/// El menú no conoce el motor de síntesis: la opción 3 (repetir con una
/// síntesis nueva) se devuelve como `Resynthesize` y es el llamador quien
/// re-sintetiza y vuelve a entrar al menú.
#[derive(Debug, PartialEq)]
enum PlayDecision {
    /// El usuario eligió guardar (opción 2): este es el desenlace del guardado.
    Saved(avi_store::Persisted),
    /// El usuario descartó (opción 4) o se agotó la entrada estándar.
    Discarded,
    /// El usuario pidió una síntesis nueva (opción 3): el llamador re-sintetiza
    /// y reentra al menú.
    Resynthesize,
}

/// Desenlace de `speech synthesize`, con un `status` registrado por variante.
#[derive(Debug, PartialEq)]
enum SynthesizeOutcome {
    /// La locución se guardó en esta ruta (`success`).
    Saved(PathBuf),
    /// Ya existía en esta ruta y `--skip-existing` pidió conservarla (`skipped`).
    Skipped(PathBuf),
    /// El usuario la descartó en el menú `--play` (`discarded`).
    Discarded,
}

impl From<avi_store::Persisted> for SynthesizeOutcome {
    fn from(persisted: avi_store::Persisted) -> Self {
        match persisted {
            avi_store::Persisted::Saved(path) => Self::Saved(path),
            avi_store::Persisted::Skipped(path) => Self::Skipped(path),
        }
    }
}

/// Política de colisión de `speech synthesize` a partir de sus flags, que clap
/// hace mutuamente excluyentes. Es el único punto de conversión.
fn collision_policy(force: bool, skip_existing: bool) -> avi_store::CollisionPolicy {
    match (force, skip_existing) {
        (true, _) => avi_store::CollisionPolicy::Overwrite,
        (false, true) => avi_store::CollisionPolicy::Skip,
        (false, false) => avi_store::CollisionPolicy::Fail,
    }
}

/// Motivo con el que `--skip-existing` omite las etapas de una etiqueta ocupada.
const SKIPPED_EXISTING_REASON: &str = "ya existía";

/// Desenlace de `speech synthesize` y texto traducido, si los idiomas difieren.
struct Synthesized {
    outcome: SynthesizeOutcome,
    translated: Option<String>,
}

/// Recorrido declarado de `speech synthesize`: la traducción, si los idiomas
/// difieren; la síntesis (con la reproducción si hay `--play`), en la fase
/// `Voz`; y el guardado.
fn synthesize_pipeline(source: &str, target: &str, play: bool) -> Pipeline {
    let stages = if play {
        vec![&stage::SYNTHESIZING, &stage::PLAYING]
    } else {
        vec![&stage::SYNTHESIZING]
    };
    Pipeline::new(
        translation_phase(source, target)
            .into_iter()
            .chain([
                phase_spec("voice", "Voz", stages),
                phase_spec("save", "Guardado", vec![&stage::SAVING_AUDIO]),
            ])
            .collect(),
    )
}

/// Registra el guardado de un `--play` cuando el menú termina: el guardado
/// ocurre dentro del menú (opción 2), así que se anota al volver, sin duración
/// propia; un descarte lo deja omitido.
fn record_menu_saving(progress: &PhaseProgress, outcome: &SynthesizeOutcome) {
    match outcome {
        SynthesizeOutcome::Discarded => progress.skip(&stage::SAVING_AUDIO, "descartado"),
        SynthesizeOutcome::Saved(_) | SynthesizeOutcome::Skipped(_) => {
            progress.phase(&stage::SAVING_AUDIO);
            progress.end_stage();
        }
    }
}

/// Único punto de emisión de `speech synthesize`: escribe `Audio: <ruta>` bajo
/// el guardado, cierra el indicador y, con `--json`, emite el envelope cuando
/// ya no queda ninguna etapa ni línea viva abiertas.
fn emit_synthesize(
    json_mode: bool,
    voice: &str,
    synthesized: &Synthesized,
    progress: PhaseProgress,
) {
    let mut envelope = match &synthesized.outcome {
        SynthesizeOutcome::Saved(path) => {
            progress.result(Some("Audio"), &path.display().to_string());
            // La duración del audio sale de las muestras del WAV guardado.
            let extras: Vec<String> = audio::wav_duration_secs(path)
                .map(|secs| {
                    format!(
                        "{} de audio",
                        avi_term::fmt::duration(std::time::Duration::from_secs_f64(secs))
                    )
                })
                .into_iter()
                .collect();
            progress.finish("Síntesis completada", &extras);
            json!({
                "status": "synthesized",
                "audio_path": path.to_string_lossy(),
                "voice": voice,
            })
        }
        SynthesizeOutcome::Skipped(path) => {
            progress.result(Some("Audio"), &path.display().to_string());
            progress.close();
            avi_term::line::separator();
            avi_term::line::ok("Ya existía; se conserva sin sintetizar de nuevo.");
            json!({
                "status": "skipped",
                "audio_path": path.to_string_lossy(),
                "voice": voice,
            })
        }
        SynthesizeOutcome::Discarded => {
            progress.close();
            avi_term::line::separator();
            avi_term::line::ok("Audio descartado; no se ha guardado.");
            play_discarded_envelope(voice)
        }
    };
    if json_mode {
        if let Some(translated) = &synthesized.translated {
            envelope["translated"] = json!(translated);
        }
        emit_raw_json(envelope);
    }
}

/// Envelope JSON de la locución descartada en el menú `--play`.
fn play_discarded_envelope(voice: &str) -> Value {
    json!({ "status": "discarded", "voice": voice })
}

/// Fuente de las opciones del menú `--play`: lee una línea de la entrada
/// estándar. Es inyectable para poder ejercitar el menú sin TTY. La espera de
/// la respuesta es una pregunta: su duración no cuenta como trabajo del comando.
fn menu_stdin() -> impl FnMut(&mut String) -> std::io::Result<usize> {
    |line: &mut String| {
        avi_term::report::begin_question();
        let read = std::io::stdin().read_line(line);
        avi_term::report::end_question(true);
        read
    }
}

/// Seeds de las regeneraciones del menú `--play`: cada toma nueva usa un seed
/// que no se ha usado antes en este menú, y nunca el de producción, que es el
/// de la primera toma. El azar sale de la biblioteca estándar (`RandomState`
/// se inicializa con claves aleatorias del sistema por instancia).
struct RetakeSeeds {
    used: Vec<u64>,
}

impl RetakeSeeds {
    fn new() -> Self {
        Self {
            used: vec![avi_tts::PRODUCTION_SEED],
        }
    }

    /// Sortea un seed en `0..=MAX_ENGINE_SEED` ausente de la lista de usados, lo
    /// registra y lo devuelve.
    fn next(&mut self) -> u64 {
        use std::hash::{BuildHasher, Hasher};
        loop {
            let hasher = std::collections::hash_map::RandomState::new().build_hasher();
            let seed = hasher.finish() % (avi_tts::MAX_ENGINE_SEED + 1);
            if !self.used.contains(&seed) {
                self.used.push(seed);
                return seed;
            }
        }
    }
}

/// Re-síntesis del menú `--play`: la ejecuta el llamador, nunca el menú. Cada
/// implementación vuelve a sintetizar la locución sobre el mismo temporal.
///
/// El menú devuelve `PlayDecision::Resynthesize` y el llamador la resuelve con
/// esta pieza; así el menú no conoce ni el motor local ni el daemon. El
/// llamador del menú entrega el seed de cada regeneración.
trait PlayResynthesizer {
    /// Vuelve a sintetizar la locución sobre el temporal del menú con el seed
    /// indicado.
    fn resynthesize(
        &mut self,
        seed: u64,
    ) -> impl std::future::Future<Output = Result<(), CliError>>;
}

/// Re-síntesis directa: vuelve a sintetizar con el motor local, reproduciendo la
/// toma nueva mientras se sintetiza, y la deja en el mismo temporal. Se encarga
/// de su propio progreso.
struct LocalResynthesizer<'a> {
    engine: &'a Qwen3TtsEngine,
    reference: Option<&'a avi_store::VoiceReference>,
    final_text: &'a str,
    voice: &'a VoiceName,
    label: &'a Label,
    temperature: Option<f32>,
    target_language: &'a str,
    tmp_wav: &'a PathBuf,
    progress: &'a PhaseProgress,
}

impl PlayResynthesizer for LocalResynthesizer<'_> {
    async fn resynthesize(&mut self, seed: u64) -> Result<(), CliError> {
        self.progress.phase(&stage::SYNTHESIZING);
        self.progress.tick();
        let result = open_delivery(
            true,
            true,
            format!(
                "No se pudo reproducir el audio sintetizado '{}'",
                self.label
            ),
        )
        .and_then(|delivery| {
            synthesize_streaming_directly(
                &DirectSynthesis {
                    engine: self.engine,
                    reference: self.reference,
                    text: self.final_text,
                    voice: self.voice,
                    temperature: self.temperature,
                    seed: Some(seed),
                    language: self.target_language,
                    rate: None,
                },
                self.progress,
                delivery,
            )
        });
        // La etapa se cierra antes de que escriba el menú, también si la
        // síntesis falla: así su duración no incluye lo que tarde el usuario.
        self.progress.end_stage();
        write_take_wav(self.tmp_wav, &result?.pcm)
    }
}

/// Re-síntesis por daemon: vuelve a despachar la síntesis por la misma vía,
/// reproduce la toma nueva mientras llega y la deja en el mismo temporal.
struct DaemonResynthesizer<'a> {
    client: &'a reqwest::Client,
    text: &'a str,
    voice: &'a str,
    label: &'a Label,
    source_language: &'a str,
    target_language: &'a str,
    temperature: Option<f32>,
    tmp_wav: &'a PathBuf,
    progress: &'a PhaseProgress,
}

impl PlayResynthesizer for DaemonResynthesizer<'_> {
    async fn resynthesize(&mut self, seed: u64) -> Result<(), CliError> {
        // La fase «Sintetizando…» la pinta el consumo del stream del daemon.
        let result = match open_delivery(
            true,
            true,
            format!(
                "No se pudo reproducir el audio sintetizado '{}'",
                self.label
            ),
        ) {
            Ok(delivery) => {
                daemon_synthesize_streaming(
                    self.progress,
                    self.client,
                    self.text,
                    self.voice,
                    self.source_language,
                    self.target_language,
                    self.temperature,
                    Some(seed),
                    delivery,
                )
                .await
            }
            Err(e) => Err(e),
        };
        // La etapa se cierra antes de que escriba el menú, también si la
        // síntesis falla: así su duración no incluye lo que tarde el usuario.
        self.progress.end_stage();
        write_take_wav(self.tmp_wav, &result?.stats.pcm)
    }
}

/// Bucle del llamador del menú `--play`: ofrece el menú y, ante
/// `Resynthesize`, ejecuta la re-síntesis y reentra al menú con el mismo
/// temporal. Termina con el desenlace del guardado o con `Discarded` si el
/// usuario descartó. El bucle vive en el llamador porque el menú no conoce el
/// motor de síntesis.
// Firma ancha deliberada: cada argumento mapea 1:1 a un dato del menú.
#[allow(clippy::too_many_arguments)]
async fn play_menu_loop<R: PlayResynthesizer>(
    voice: &VoiceName,
    label: &Label,
    policy: avi_store::CollisionPolicy,
    voice_store: &VoiceStore,
    speech_store: &SpeechStore,
    reference: Option<&avi_store::VoiceReference>,
    final_text: &str,
    wav: &std::path::Path,
    reader: &mut dyn FnMut(&mut String) -> std::io::Result<usize>,
    playback: &mut dyn FnMut(&std::path::Path) -> Result<(), CliError>,
    resynthesizer: &mut R,
) -> Result<SynthesizeOutcome, CliError> {
    let mut seeds = RetakeSeeds::new();
    loop {
        match synthesize_play_loop(
            voice,
            label,
            policy,
            voice_store,
            speech_store,
            reference,
            final_text,
            wav,
            reader,
            playback,
        )? {
            PlayDecision::Saved(persisted) => return Ok(persisted.into()),
            PlayDecision::Discarded => return Ok(SynthesizeOutcome::Discarded),
            PlayDecision::Resynthesize => resynthesizer.resynthesize(seeds.next()).await?,
        }
    }
}

/// Reproducción del WAV en el menú `--play`, con el servicio de audio real. Es
/// inyectable para que las pruebas no dependan de la placa de sonido.
fn menu_playback<'a>(
    label: &Label,
    progress: &'a PhaseProgress,
) -> impl FnMut(&std::path::Path) -> Result<(), CliError> + 'a {
    let label = label.to_string();
    move |wav: &std::path::Path| {
        // La opción ya se leyó con su salto de línea, así que la etapa se pinta
        // en una línea libre; al terminar se cierra para que la pregunta del
        // menú no quede pegada a ella.
        progress.phase(&stage::PLAYING);
        let played = audio::AudioService::new()
            .play_wav(wav, &mut || progress.tick())
            .map_err(|e| {
                audio_error(e, ExitCode::Error, "playback_failed", |e| {
                    format!(
                        "No se pudo reproducir el audio sintetizado '{}': {}",
                        label, e
                    )
                })
            });
        progress.end_stage();
        played
    }
}

/// Menú interactivo `--play`: sobre la toma que ya sonó mientras se sintetizaba,
/// ofrece 4 opciones a stderr —
/// 1) reproducir otra vez (sin re-síntesis), 2) aceptar y guardar con
///    `persist_locution`, que recomprueba la identidad de la voz y la colisión
///    de label al guardar, 3) rechazar y regenerar
///    (una síntesis nueva), 4) rechazar y descartar. EOF o error de lectura de
///    stdin también descartan; una opción inválida avisa y repite el menú.
///
/// La opción 1 reproduce la toma completa ya guardada y se resuelve dentro del
/// menú porque no necesita volver a sintetizar; la 3 se devuelve al llamador como `Resynthesize`, que re-sintetiza
/// y reentra al menú. El menú y los prompts van a stderr, nunca a stdout. No
/// introduce exit codes nuevos.
// Firma ancha deliberada: cada argumento mapea 1:1 a un dato del menú.
#[allow(clippy::too_many_arguments)]
fn synthesize_play_loop(
    voice: &VoiceName,
    label: &Label,
    policy: avi_store::CollisionPolicy,
    voice_store: &VoiceStore,
    speech_store: &SpeechStore,
    reference: Option<&avi_store::VoiceReference>,
    final_text: &str,
    wav: &std::path::Path,
    reader: &mut dyn FnMut(&mut String) -> std::io::Result<usize>,
    playback: &mut dyn FnMut(&std::path::Path) -> Result<(), CliError>,
) -> Result<PlayDecision, CliError> {
    loop {
        eprintln!("¿Qué quieres hacer con esta toma?");
        eprintln!("  1) Reproducir otra vez");
        eprintln!("  2) Aceptar y guardar");
        eprintln!("  3) Rechazar y regenerar");
        eprintln!("  4) Rechazar y descartar");
        eprint!("Opción [1-4]: ");
        #[expect(
            clippy::let_underscore_must_use,
            reason = "si stderr no admite el vaciado, la lectura de la opción sigue igual"
        )]
        let _ = std::io::stderr().flush();

        let mut line = String::new();
        let choice = match reader(&mut line) {
            Ok(0) | Err(_) => return Ok(PlayDecision::Discarded), // EOF o error de lectura → descartar
            Ok(_) => line.trim().to_string(),
        };

        match choice.as_str() {
            "1" => {
                playback(wav)?;
            }
            "2" => {
                // La identidad de la voz y la colisión se recomprueban en el
                // instante de guardar, no solo en el fast-fail previo a sintetizar.
                let saved = avi_store::persist_locution(
                    voice_store,
                    speech_store,
                    reference,
                    voice,
                    label,
                    final_text,
                    wav,
                    policy,
                )
                .map_err(persist_cli_error)?;
                return Ok(PlayDecision::Saved(saved));
            }
            "3" => return Ok(PlayDecision::Resynthesize),
            "4" => return Ok(PlayDecision::Discarded),
            _ => eprintln!("Opción inválida."),
        }
    }
}

/// Conflicto de una locución como error de la CLI: un cambio de la voz durante la
/// síntesis es `voice_changed` y una etiqueta ocupada es `label_exists`, los dos
/// exit 6.
fn conflict_cli_error(conflict: &avi_store::LocutionConflict) -> CliError {
    let reason = match conflict {
        avi_store::LocutionConflict::VoiceChanged { .. } => "voice_changed",
        avi_store::LocutionConflict::LabelExists { .. } => "label_exists",
    };
    CliError::new(ExitCode::StateConflict, reason, conflict.to_string())
}

/// Error de `persist_locution` como error de la CLI: sus conflictos se traducen
/// con [`conflict_cli_error`] y cualquier otro fallo al guardar es
/// `synthesis_failed`.
fn persist_cli_error(e: anyhow::Error) -> CliError {
    match e.downcast_ref::<avi_store::LocutionConflict>() {
        Some(conflict) => conflict_cli_error(conflict),
        None => CliError::new(ExitCode::Error, "synthesis_failed", e.to_string()),
    }
}

/// Error de metadatos dañados de un audio sintetizado guardado, como
/// `speech_metadata_corrupt`: nombra la etiqueta y la voz; la solución de la
/// tabla remite a `speech remove`, que borra el audio sin leer los metadatos.
/// El texto de la causa y el fichero van al detalle.
fn sidecar_cli_error(e: &anyhow::Error) -> Option<CliError> {
    e.downcast_ref::<store::SidecarError>().map(|s| {
        CliError::new(
            ExitCode::Error,
            "speech_metadata_corrupt",
            format!(
                "Los metadatos del audio sintetizado {} de la voz {} están dañados.",
                s.label, s.voice
            ),
        )
        .with_detail(format!("{}: {}", s.path.display(), s.reason))
    })
}

/// Traduce un nombre ilegal al contrato con exit 2 y un `reason` por tipo:
/// `invalid_voice_name` para una voz e `invalid_identifier` para una etiqueta.
fn invalid_name_cli_error(e: avi_store::InvalidName) -> CliError {
    let reason = match e.kind {
        avi_store::NameKind::Voice => "invalid_voice_name",
        avi_store::NameKind::Label => "invalid_identifier",
    };
    CliError::new(ExitCode::InvalidInput, reason, e.to_string())
}

/// Exige que la voz exista en el registro: `voice_not_found` (exit 3) si no. Lo
/// comparten `speech list`, `play` y `remove`, de modo que una voz mal escrita
/// nunca se disfrace de «sin resultados» o de etiqueta inexistente.
fn ensure_voice_exists(voice: &VoiceName) -> Result<(), CliError> {
    avi_shared::diag_trace::mark("cli.voice_lookup");
    if open_voice_store()?
        .exists(voice)
        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?
    {
        return Ok(());
    }
    Err(CliError::new(
        ExitCode::NotFound,
        "voice_not_found",
        format!("La voz '{}' no existe.", voice),
    ))
}

/// Preparación común de `speech synthesize`, `say` y `dub`, por las dos rutas.
///
/// El orden es contrato y va de lo barato y local a lo costoso:
///
/// 1. **Invocación** (exit 2): las comprobaciones propias del comando, que recibe
///    `invocation`, y el nombre de la voz.
/// 2. **Almacén**: que la voz exista (exit 3) y, en `synthesize`, la colisión de
///    la etiqueta, que decide `collision` y que puede terminar la orden sin
///    sintetizar (`--skip-existing`).
/// 3. **Recursos**, después de la preparación y ya decidida la ruta: el modelo
///    (exit 4) o el daemon (exit 5).
///
/// Con dos fallos a la vez gana el del paso anterior, en los tres comandos y en
/// las dos rutas: el cliente y el daemon comparten el directorio de datos, así
/// que el almacén se consulta aquí aunque la síntesis la haga el daemon.
fn prepare_synthesis<T, C>(
    invocation: impl FnOnce() -> Result<T, CliError>,
    voice: &str,
    collision: impl FnOnce(&VoiceName, &T) -> Result<C, CliError>,
) -> Result<(VoiceName, T, C), CliError> {
    let checked = invocation()?;
    let voice = VoiceName::parse(voice).map_err(invalid_name_cli_error)?;
    ensure_voice_exists(&voice)?;
    let collided = collision(&voice, &checked)?;
    Ok((voice, checked, collided))
}

/// Error del almacén de locuciones al buscar una etiqueta.
fn speech_find_error(e: anyhow::Error) -> CliError {
    sidecar_cli_error(&e)
        .unwrap_or_else(|| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Error del almacén de locuciones al listar.
fn speech_list_error(e: anyhow::Error) -> CliError {
    sidecar_cli_error(&e)
        .unwrap_or_else(|| CliError::new(ExitCode::Error, "speech_list_failed", e.to_string()))
}

async fn handle_speech(json_mode: bool, action: SpeechCommands) -> Result<(), CliError> {
    match action {
        SpeechCommands::List { voice } => {
            // Listado de locuciones: local-only; el daemon no expone GET /speech.
            let speech_store = open_speech_store()?;
            // Con --voice se valida el identificador (exit 2) y la existencia
            // de la voz (exit 3) antes de acotar la lectura al almacén.
            let items = match &voice {
                Some(v) => {
                    let v = VoiceName::parse(v).map_err(invalid_name_cli_error)?;
                    ensure_voice_exists(&v)?;
                    speech_store.list_by_voice(&v).map_err(speech_list_error)?
                }
                None => speech_store.list().map_err(speech_list_error)?,
            };
            if json_mode {
                // Sin sidecar, los campos que solo él aporta salen `null`.
                let entries: Vec<serde_json::Value> = items
                    .iter()
                    .map(|e| {
                        json!({
                            "label": e.label,
                            "voice": e.voice,
                            "text": e.metadata.as_ref().map(|m| &m.text),
                            "created_at": e.metadata.as_ref().map(|m| &m.created_at),
                            "duration_secs": e.metadata.as_ref().map(|m| m.duration_secs),
                        })
                    })
                    .collect();
                emit_raw_json(json!({ "speech": entries }));
            } else {
                if items.is_empty() {
                    avi_term::line::write_out_line("No hay audios sintetizados guardados.");
                } else {
                    avi_term::line::write_out_line("Audios sintetizados guardados:");
                    for e in &items {
                        match &e.metadata {
                            Some(m) => avi_term::line::write_out_line(&format!(
                                "  {}  {}  {}  «{}»",
                                e.voice,
                                e.label,
                                avi_term::fmt::duration(
                                    std::time::Duration::try_from_secs_f64(m.duration_secs)
                                        .unwrap_or_default()
                                ),
                                m.text
                            )),
                            None => avi_term::line::write_out_line(&format!(
                                "  {}  {}  (sin metadatos)",
                                e.voice, e.label
                            )),
                        }
                    }
                }
            }
            Ok(())
        }
        SpeechCommands::Transcribe {
            audio,
            mic,
            duration,
            source_language,
            #[cfg(feature = "native-denoise")]
            denoise,
            word_timestamps,
            routing,
        } => {
            let denoise = {
                #[cfg(feature = "native-denoise")]
                {
                    denoise
                }
                #[cfg(not(feature = "native-denoise"))]
                {
                    false
                }
            };
            // Tope de duración antes de grabar: la captura pedida es `--duration` o,
            // sin ella, el techo de push-to-talk.
            if mic {
                let requested = match duration {
                    Some(secs) => secs,
                    None => push_to_talk_max_secs()?,
                };
                if requested > avi_core::MAX_TRANSCRIBE_AUDIO_SECS {
                    return Err(audio_too_long(
                        "El audio de la transcripción",
                        requested as f64,
                        avi_core::MAX_TRANSCRIBE_AUDIO_SECS,
                    ));
                }
            }
            // push-to-talk sin --duration se permite en TTY; sin TTY se exige --duration
            if mic && duration.is_none() && !std::io::stdin().is_terminal() {
                return Err(CliError::new(
                    ExitCode::InvalidInput,
                    "usage_error",
                    "--mic necesita --duration cuando no hay una terminal.",
                ));
            }
            if let Some(a) = &audio {
                validate_audio_arg(std::path::Path::new(a))?;
                ensure_wav_within_limit(
                    std::path::Path::new(a),
                    "El audio de la transcripción",
                    avi_core::MAX_TRANSCRIBE_AUDIO_SECS,
                )?;
            }

            // Dispatch 3 modos (Transcribe es delegable al daemon):
            // ForceDaemon → daemon (error si no responde); Auto → daemon si
            // responde, si no cae a directo; ForceDirect → local. El probe de
            // vida es la sonda del daemon (`daemon_stop::probe`): sin daemon, el
            // rechazo es inmediato en todas las plataformas y el fallback
            // Auto→directo no espera.
            let client = daemon_client()?;
            let use_daemon = route_to_daemon(routing.mode()).await?;
            let mic_max = if mic {
                Some(mic_max_secs(duration, avi_core::MAX_TRANSCRIBE_AUDIO_SECS)?)
            } else {
                None
            };
            let context = format!(
                "Transcripción {} · {} · {}",
                source_language,
                audio_source_label(audio.as_deref(), mic_max),
                route_label(use_daemon)
            );
            // El recorrido se declara antes de abrir ninguna etapa y es el mismo
            // en las dos vías: el daemon emite eventos de limpieza y de
            // transcripción.
            avi_term::report::declare(Pipeline::new(vec![
                input_phase(mic, denoise),
                phase_spec("text", "Texto", vec![&stage::TRANSCRIBING]),
            ]));
            // La cabecera va tras validar la invocación y antes del primer
            // acceso a recursos (modelo, micrófono, daemon): un error de
            // recurso sale con ella y uno de invocación, sin ella.
            let mut pairs = vec![("source_language", text_value(source_language.as_str()))];
            pairs.extend(audio_source_context(audio.as_deref(), mic_max));
            pairs.push(("route", text_value(route_label(use_daemon))));
            avi_term::line::context_with(&context, &pairs);
            if use_daemon {
                let progress = PhaseProgress::new();
                let result = transcribe_via_daemon(
                    &client,
                    audio.as_deref(),
                    mic,
                    duration,
                    &source_language,
                    denoise,
                    word_timestamps,
                    &progress,
                )
                .await;
                return finish_transcription(
                    json_mode,
                    progress,
                    result,
                    &source_language,
                    word_timestamps,
                );
            }

            // Modelo ausente -> exit 4, previo a construir el motor.
            let stt_dir = open_model_store()?.model_dir("parakeet-tdt-v3");
            if !stt_dir.join("nemo128.onnx").exists() {
                return Err(CliError::new(
                    ExitCode::ModelMissing,
                    "model_missing",
                    "Falta el modelo de transcripción.",
                ));
            }

            // Compilado sin soporte STT (feature off): rama de error explícita.
            // La validación de argumentos y la ausencia de modelo (exit 4) ya se
            // comprobaron arriba; aquí solo se corta la ejecución del motor.
            #[cfg(not(feature = "native-stt"))]
            {
                Err(CliError::new(
                    ExitCode::Error,
                    "stt_unsupported",
                    "Este binario se compiló sin soporte de transcripción (feature 'native-stt').",
                ))
            }
            #[cfg(feature = "native-stt")]
            {
                let progress = PhaseProgress::new();
                // Patrón de bloque externo: el trabajo que puede fallar vive en
                // un bloque y el cierre del indicador —que consume el indicador—
                // se hace fuera, sobre el resultado ya obtenido.
                let result = async {
                    let pcm = acquire_pcm_with_progress(
                        &progress,
                        audio.as_deref(),
                        mic,
                        duration,
                        avi_core::MAX_TRANSCRIBE_AUDIO_SECS,
                        "El audio de la transcripción",
                    )
                    .await?;

                    // Limpieza de ruido (opt-in) antes de STT: toma de turno,
                    // 48 kHz, inferencia y vuelta a 16 kHz. El modelo se resuelve
                    // y verifica antes del trabajo pesado; fallo de modelo es
                    // `model_missing`, fallo de audio es `invalid_audio`.
                    let mut pcm_for_stt = {
                        #[cfg(feature = "native-denoise")]
                        let denoised = if denoise {
                            let work_dir = avi_process::scratch::tempdir("avi_transcribe_denoise_")
                                .map_err(|e| {
                                    CliError::new(ExitCode::Error, "io_error", format!("{e:#}"))
                                })?;
                            let models = denoise::service::ServiceModels::resolve()
                                .map_err(|e| e.to_cli_error())?;
                            progress.phase(&stage::DENOISING);
                            progress
                                .while_running(|| {
                                    models.denoise_pcm16_mono(&pcm, 16_000, work_dir.path())
                                })
                                .map_err(|e| e.to_cli_error())?
                        } else {
                            pcm.clone()
                        };
                        #[cfg(not(feature = "native-denoise"))]
                        let denoised = pcm;
                        denoised
                    };
                    progress.phase(&stage::TRANSCRIBING);
                    // La carga del modelo también cuenta en la etapa y deja
                    // avanzar su contador.
                    let engine = progress
                        .while_running(|| STT_HOLDER.get_or_try_init(stt_dir))
                        .map_err(|e| {
                            CliError::new(
                                ExitCode::TranscriptionFailed,
                                "transcription_failed",
                                "No se pudo cargar el modelo de transcripción.",
                            )
                            .with_detail(format!("{e:#}"))
                        })?;
                    // Recorte del silencio inicial con Silero, una sola vez
                    // por invocación; sin el modelo provisionado se
                    // transcribe el audio tal cual.
                    let mut detector = avi_store::ModelStore::new()
                        .ok()
                        .and_then(|store| {
                            store.model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
                        })
                        .and_then(|dir| {
                            avi_stt::SileroVadModel::new(
                                dir.join(avi_shared::paths::SILERO_VAD_MODEL_FILE),
                            )
                            .ok()
                        })
                        .and_then(|model| avi_core::VadModel::detector(&model).ok());
                    let trim = match detector.as_mut() {
                        Some(detector) => {
                            avi_core::engine::leading_voice_offset(&pcm_for_stt, &mut **detector)
                        }
                        None => 0,
                    };
                    let outcome = if trim >= pcm_for_stt.len() {
                        Err(CliError::new(
                            ExitCode::InvalidInput,
                            "empty_transcript",
                            "No se reconoció voz en el audio.",
                        ))
                    } else {
                        pcm_for_stt.drain(..trim);
                        avi_core::engine::ensure_trailing_silence(&mut pcm_for_stt);
                        match progress.while_running(|| {
                            avi_core::engine::transcribe_speech(&*engine, &pcm_for_stt)
                        }) {
                            Ok(mut outcome) => {
                                let trim_secs = trim as f64 / 16_000.0;
                                for word in &mut outcome.words {
                                    word.start_sec += trim_secs;
                                    word.end_sec += trim_secs;
                                }
                                Ok(outcome)
                            }
                            Err(e) => Err(e),
                        }
                    };
                    outcome
                }
                .await;
                finish_transcription(
                    json_mode,
                    progress,
                    result,
                    &source_language,
                    word_timestamps,
                )
            }
        }
        SpeechCommands::Synthesize {
            text,
            voice,
            label,
            force,
            skip_existing,
            play,
            source_language,
            target_language,
            temperature,
            routing,
        } => {
            let policy = collision_policy(force, skip_existing);
            // Precondiciones puras de --play, antes de cualquier síntesis.
            // No introducen exit codes nuevos.
            //
            // El indicador nace antes de las validaciones, y el patrón de
            // bloque externo garantiza que se cierra en cualquier camino: los
            // `?` de las validaciones no pueden dejar la fase abierta.
            let progress = PhaseProgress::new();
            let result: Result<Synthesized, CliError> = async {
                progress.phase(&stage::VALIDATING);
                let (voice, label, existing) = prepare_synthesis(
                    || {
                        if play && json_mode {
                            return Err(CliError::new(
                                ExitCode::InvalidInput,
                                "usage_error",
                                "--play es incompatible con --json.",
                            ));
                        }
                        if play && !std::io::stdin().is_terminal() {
                            return Err(CliError::new(
                                ExitCode::InvalidInput,
                                "usage_error",
                                "--play requiere una terminal interactiva (TTY).",
                            ));
                        }
                        validate_temperature(temperature)?;
                        // La temperatura se comprueba antes que el texto.
                        avi_core::validate_synthesis_text(&text)?;
                        Label::parse(&label).map_err(invalid_name_cli_error)
                    },
                    &voice,
                    |voice, label| {
                        avi_store::check_locution(&open_speech_store()?, voice, label, policy)
                            .map_err(|conflict| conflict_cli_error(&conflict))
                    },
                )?;
                // Origen por defecto = destino (sin traducir).
                let source_eff = source_language.as_deref().unwrap_or(&target_language);

                // Dispatch 3 modos (Synthesize es delegable al daemon).
                avi_shared::diag_trace::mark("cli.synthesis_route");
                let client = daemon_client()?;
                let use_daemon = route_to_daemon(routing.mode()).await?;
                avi_term::report::declare(synthesize_pipeline(source_eff, &target_language, play));
                avi_term::line::context_with(
                    &format!(
                        "Síntesis {} · voz {} · etiqueta {} · {}",
                        languages_label(source_eff, &target_language),
                        voice,
                        label,
                        route_label(use_daemon)
                    ),
                    &[
                        ("source_language", text_value(source_eff)),
                        ("target_language", text_value(target_language.as_str())),
                        ("voice", text_value(voice.as_str())),
                        ("label", text_value(label.as_str())),
                        ("route", text_value(route_label(use_daemon))),
                    ],
                );
                // `--skip-existing` sobre una etiqueta ocupada termina aquí, antes
                // de comprobar el modelo o de pedir nada al daemon: no hace falta
                // sintetizar. Las etapas pendientes quedan omitidas, no ausentes.
                if let Some(existing) = existing {
                    if source_eff != target_language {
                        progress.skip(&stage::TRANSLATING, SKIPPED_EXISTING_REASON);
                    }
                    progress.skip(&stage::SYNTHESIZING, SKIPPED_EXISTING_REASON);
                    if play {
                        progress.skip(&stage::PLAYING, SKIPPED_EXISTING_REASON);
                    }
                    progress.skip(&stage::SAVING_AUDIO, SKIPPED_EXISTING_REASON);
                    return Ok(Synthesized {
                        outcome: SynthesizeOutcome::Skipped(existing),
                        translated: None,
                    });
                }
                if use_daemon {
                    return synthesize_via_daemon(
                        &progress,
                        &client,
                        &text,
                        &voice,
                        &label,
                        policy,
                        play,
                        source_eff,
                        &target_language,
                        temperature,
                    )
                    .await;
                }

                require_model_provisioned()?;
                let voice_store = open_voice_store()?;
                let speech_store = open_speech_store()?;

                // Guardián del temporal: lo borra al salir de ámbito por cualquier camino.
                let tmp_guard = avi_process::scratch::temp_wav("avi_tts_")
                    .map_err(|e| CliError::new(ExitCode::Error, "io_error", format!("{e:#}")))?;
                let tmp_wav = tmp_guard.path().clone();
                progress.yield_line();
                let engine_result = direct_tts_engine();
                progress.reclaim();
                let engine = engine_result?;
                // Traducción opt-in antes de sintetizar (passthrough si coinciden).
                let translated = source_eff != target_language;
                let final_text = if translated {
                    progress.phase(&stage::TRANSLATING);
                    let final_text =
                        translate_if_different(&text, source_eff, &target_language, &progress)?;
                    progress.result(Some("Traducción"), &final_text);
                    final_text
                } else {
                    text.clone()
                };
                progress.phase(&stage::SYNTHESIZING);
                progress.tick();
                // La identidad de la voz se resuelve antes de sintetizar: la
                // locución solo se guarda si la voz la conserva al guardarla.
                let reference = resolve_voice_reference(&voice_store, &voice)?;
                if play {
                    // La toma suena mientras se sintetiza y se acumula en el
                    // temporal para el menú y el guardado.
                    let delivery = open_delivery(
                        true,
                        true,
                        format!("No se pudo reproducir el audio sintetizado '{}'", label),
                    )?;
                    let take = synthesize_streaming_directly(
                        &DirectSynthesis {
                            engine: &engine,
                            reference: reference.as_ref(),
                            text: &final_text,
                            voice: &voice,
                            temperature,
                            seed: None,
                            language: &target_language,
                            rate: None,
                        },
                        &progress,
                        delivery,
                    )?;
                    write_take_wav(&tmp_wav, &take.pcm)?;
                } else {
                    progress.while_running(|| {
                        synthesize_wav_directly(
                            &progress,
                            &engine,
                            reference.as_ref(),
                            &final_text,
                            &voice,
                            temperature,
                            None,
                            &target_language,
                            &tmp_wav,
                        )
                    })?;
                }

                let saved = if play {
                    // Bucle interactivo, reemplaza la reproducción y el guardado
                    // incondicionales. Solo alcanzable en TTY. El bucle vive aquí:
                    // el menú solo devuelve la decisión y la re-síntesis la ejecuta
                    // esta rama, sobre el mismo temporal.
                    let mut reader = menu_stdin();
                    let mut playback = menu_playback(&label, &progress);
                    // La etapa de reproducción termina antes del menú: su
                    // duración no incluye lo que tarde el usuario en elegir.
                    progress.end_stage();
                    let mut resynthesizer = LocalResynthesizer {
                        engine: &engine,
                        reference: reference.as_ref(),
                        final_text: &final_text,
                        voice: &voice,
                        label: &label,
                        temperature,
                        target_language: &target_language,
                        tmp_wav: &tmp_wav,
                        progress: &progress,
                    };
                    // El menú devuelve el desenlace: guardado o descartado (opción 4 o
                    // EOF), que sale con 0.
                    let outcome = play_menu_loop(
                        &voice,
                        &label,
                        policy,
                        &voice_store,
                        &speech_store,
                        reference.as_ref(),
                        &final_text,
                        &tmp_wav,
                        &mut reader,
                        &mut playback,
                        &mut resynthesizer,
                    )
                    .await;
                    let outcome = outcome?;
                    record_menu_saving(&progress, &outcome);
                    outcome
                } else {
                    progress.phase(&stage::SAVING_AUDIO);
                    avi_store::persist_locution(
                        &voice_store,
                        &speech_store,
                        reference.as_ref(),
                        &voice,
                        &label,
                        &final_text,
                        &tmp_wav,
                        policy,
                    )
                    .map_err(persist_cli_error)?
                    .into()
                };
                Ok(Synthesized {
                    outcome: saved,
                    translated: translated.then_some(final_text),
                })
            }
            .await;
            let synthesized = match result {
                Ok(synthesized) => synthesized,
                Err(e) => {
                    progress.fail();
                    return Err(e);
                }
            };
            emit_synthesize(json_mode, &voice, &synthesized, progress);
            Ok(())
        }
        SpeechCommands::Say {
            text,
            voice,
            source_language,
            target_language,
            temperature,
            routing,
        } => {
            let progress = PhaseProgress::new();
            // Patrón de bloque externo: el trabajo que puede fallar vive en un
            // bloque y el cierre del indicador —que consume el indicador— se
            // hace fuera, sobre el resultado ya obtenido.
            let result: Result<SayOutcome, CliError> = async {
                progress.phase(&stage::VALIDATING);
                let (voice, (), ()) = prepare_synthesis(
                    || {
                        validate_temperature(temperature)?;
                        avi_core::validate_synthesis_text(&text)
                    },
                    &voice,
                    |_, _| Ok(()),
                )?;
                // Origen por defecto = destino (sin traducir).
                let source_eff = source_language.as_deref().unwrap_or(&target_language);

                // Dispatch 3 modos (Say es delegable al daemon).
                avi_shared::diag_trace::mark("cli.synthesis_route");
                let client = daemon_client()?;
                let use_daemon = route_to_daemon(routing.mode()).await?;
                avi_term::report::declare(Pipeline::new(
                    translation_phase(source_eff, &target_language)
                        .into_iter()
                        .chain([phase_spec(
                            "voice",
                            "Voz",
                            vec![&stage::SYNTHESIZING, &stage::PLAYING],
                        )])
                        .collect(),
                ));
                avi_term::line::context_with(
                    &format!(
                        "Lectura en voz alta {} · voz {} · {}",
                        languages_label(source_eff, &target_language),
                        voice,
                        route_label(use_daemon)
                    ),
                    &[
                        ("source_language", text_value(source_eff)),
                        ("target_language", text_value(target_language.as_str())),
                        ("voice", text_value(voice.as_str())),
                        ("route", text_value(route_label(use_daemon))),
                    ],
                );
                if use_daemon {
                    return say_via_daemon(
                        &progress,
                        &client,
                        &text,
                        voice.as_str(),
                        source_eff,
                        &target_language,
                        temperature,
                    )
                    .await;
                }

                require_model_provisioned()?;
                let voice_store = open_voice_store()?;
                progress.yield_line();
                let engine_result = direct_tts_engine();
                progress.reclaim();
                let engine = engine_result?;
                // Traducción opt-in antes de sintetizar (passthrough si coinciden).
                let translated = source_eff != target_language;
                let final_text = if translated {
                    progress.phase(&stage::TRANSLATING);
                    let final_text =
                        translate_if_different(&text, source_eff, &target_language, &progress)?;
                    progress.result(Some("Traducción"), &final_text);
                    final_text
                } else {
                    text.clone()
                };
                progress.phase(&stage::SYNTHESIZING);
                progress.tick();
                let reference = resolve_voice_reference(&voice_store, &voice)?;
                // El dispositivo se abre antes de pedir la síntesis: sin salida de
                // audio el comando termina sin sintetizar.
                let delivery =
                    open_delivery(true, false, "No se pudo reproducir el audio sintetizado")?;
                let stats = synthesize_streaming_directly(
                    &DirectSynthesis {
                        engine: &engine,
                        reference: reference.as_ref(),
                        text: &final_text,
                        voice: &voice,
                        temperature,
                        seed: None,
                        language: &target_language,
                        rate: None,
                    },
                    &progress,
                    delivery,
                )?;
                Ok(SayOutcome {
                    stats,
                    translated: translated.then_some(final_text),
                })
            }
            .await;
            finish_progress(progress, &result, "Reproducción completada", |outcome| {
                streaming_closing_extras(outcome.stats.latency_ms, outcome.stats.stalls)
            });
            let outcome = result?;
            if json_mode {
                emit_raw_json(say_envelope(&voice, &outcome));
            }
            Ok(())
        }
        SpeechCommands::Dub {
            audio,
            mic,
            duration,
            voice,
            source_language,
            target_language,
            temperature,
            #[cfg(feature = "native-denoise")]
            denoise,
            routing,
        } => {
            let denoise = {
                #[cfg(feature = "native-denoise")]
                {
                    denoise
                }
                #[cfg(not(feature = "native-denoise"))]
                {
                    false
                }
            };
            // El cliente y el daemon comparten el directorio de datos, así que
            // una voz inexistente se rechaza antes de abrir el micrófono o leer
            // el audio, en las dos rutas; el daemon conserva su propia
            // comprobación como defensa.
            let (voice, (), ()) = prepare_synthesis(
                || {
                    validate_temperature(temperature)?;
                    if mic && duration.is_none() && !std::io::stdin().is_terminal() {
                        return Err(CliError::new(
                            ExitCode::InvalidInput,
                            "usage_error",
                            "--mic necesita --duration cuando no hay una terminal.",
                        ));
                    }
                    if let Some(d) = duration.filter(|d| *d > avi_core::MAX_DUB_AUDIO_SECS) {
                        return Err(audio_too_long(
                            "El audio del doblaje",
                            d as f64,
                            avi_core::MAX_DUB_AUDIO_SECS,
                        ));
                    }
                    if let Some(a) = &audio {
                        validate_audio_arg(std::path::Path::new(a))?;
                        // El tope se mide por la cabecera antes de contactar con el
                        // daemon o de comprobar modelos, igual que en transcribe y clone.
                        ensure_wav_within_limit(
                            std::path::Path::new(a),
                            "El audio del doblaje",
                            avi_core::MAX_DUB_AUDIO_SECS,
                        )?;
                    }
                    Ok(())
                },
                &voice,
                |_, _| Ok(()),
            )?;
            // Despacho 3 modos: delega a POST /dub si daemon activo
            let mic_max = if mic {
                Some(mic_max_secs(duration, avi_core::MAX_DUB_AUDIO_SECS)?)
            } else {
                None
            };
            let context = |use_daemon: bool| {
                format!(
                    "Doblaje {} · voz {} · {} · {}",
                    languages_label(&source_language, &target_language),
                    voice,
                    audio_source_label(audio.as_deref(), mic_max),
                    route_label(use_daemon)
                )
            };
            {
                let client = daemon_client()?;
                let use_daemon = route_to_daemon(routing.mode()).await?;
                let mut text_stages = vec![&stage::TRANSCRIBING];
                if source_language != target_language {
                    text_stages.push(&stage::TRANSLATING);
                }
                avi_term::report::declare(Pipeline::new(vec![
                    input_phase(mic, denoise),
                    phase_spec("text", "Texto", text_stages),
                    phase_spec("voice", "Voz", vec![&stage::SYNTHESIZING, &stage::PLAYING]),
                ]));
                // La cabecera va tras validar la invocación y antes del primer
                // acceso a recursos (modelos, micrófono, daemon).
                let mut pairs = vec![
                    ("source_language", text_value(source_language.as_str())),
                    ("target_language", text_value(target_language.as_str())),
                    ("voice", text_value(voice.as_str())),
                ];
                pairs.extend(audio_source_context(audio.as_deref(), mic_max));
                pairs.push(("route", text_value(route_label(use_daemon))));
                avi_term::line::context_with(&context(use_daemon), &pairs);
                if use_daemon {
                    let progress = Arc::new(PhaseProgress::new());
                    let result = dub_via_daemon(
                        &progress,
                        &client,
                        audio.as_deref(),
                        mic,
                        duration,
                        &source_language,
                        &target_language,
                        temperature,
                        denoise,
                        voice.as_str(),
                    )
                    .await;
                    return finish_dub(json_mode, progress, result);
                }
            }
            // Rama local: modelos ausentes → exit 4
            let stt_dir = open_model_store()?.model_dir("parakeet-tdt-v3");
            if !stt_dir.join("nemo128.onnx").exists() {
                return Err(CliError::new(
                    ExitCode::ModelMissing,
                    "model_missing",
                    "Falta el modelo de transcripción.",
                ));
            }
            require_model_provisioned()?;

            // Doblaje = transcribe→traduce→sintetiza por el recorrido único:
            // sin soporte STT compilado, el reconocedor inyectado devuelve el
            // `stt_unsupported` tipado y el recorrido lo materializa como la
            // incidencia de su etapa, sin rama en esta vía.
            {
                // Un solo indicador compartido: la vía local y el destino del
                // recorrido escriben en las mismas etapas.
                let progress = Arc::new(PhaseProgress::new());
                // Patrón de bloque externo: el trabajo que puede fallar vive en
                // un bloque y el cierre del indicador —que consume el indicador—
                // se hace fuera, sobre el resultado ya obtenido. Así ninguno de
                // los `?` del pipeline deja la fase abierta.
                let result = async {
                    let pcm = acquire_pcm_with_progress(
                        &progress,
                        audio.as_deref(),
                        mic,
                        duration,
                        avi_core::MAX_DUB_AUDIO_SECS,
                        "El audio del doblaje",
                    )
                    .await?;
                    let pcm_for_stt = {
                        #[cfg(feature = "native-denoise")]
                        let denoised = if denoise {
                            let work_dir = avi_process::scratch::tempdir("avi_dub_denoise_")
                                .map_err(|e| {
                                    CliError::new(ExitCode::Error, "io_error", format!("{e:#}"))
                                })?;
                            let models = denoise::service::ServiceModels::resolve()
                                .map_err(|e| e.to_cli_error())?;
                            progress.phase(&stage::DENOISING);
                            progress
                                .while_running(|| {
                                    models.denoise_pcm16_mono(&pcm, 16_000, work_dir.path())
                                })
                                .map_err(|e| e.to_cli_error())?
                        } else {
                            pcm.clone()
                        };
                        #[cfg(feature = "native-denoise")]
                        {
                            denoised
                        }
                        #[cfg(not(feature = "native-denoise"))]
                        {
                            pcm
                        }
                    };
                    progress.phase(&stage::TRANSCRIBING);
                    progress.tick();
                    // La carga del modelo también cuenta en la etapa y deja
                    // avanzar su contador. Los motores entran inyectados al
                    // recorrido único, igual que en `/dub`: con idiomas
                    // iguales el recorrido no consulta el traductor.
                    let engines = progress.while_running(|| {
                        local_dub_engines(&source_language, &voice, temperature, stt_dir.clone())
                    })?;
                    let input_language = if source_language == "es" {
                        avi_session::events::InputLanguage::Es
                    } else {
                        avi_session::events::InputLanguage::En
                    };
                    run_local_dub(
                        engines,
                        input_language,
                        &target_language,
                        voice.as_str(),
                        pcm_for_stt,
                        progress.clone(),
                    )
                }
                .await;
                finish_dub(json_mode, progress, result)
            }
        }
        SpeechCommands::Play { label, voice } => {
            // Reproducción de locución persistida: local-only.
            let voice = VoiceName::parse(&voice).map_err(invalid_name_cli_error)?;
            let label = Label::parse(&label).map_err(invalid_name_cli_error)?;
            ensure_voice_exists(&voice)?;
            let speech_store = open_speech_store()?;
            match speech_store
                .find(&voice, &label)
                .map_err(speech_find_error)?
            {
                Some(entry) => {
                    avi_term::line::context_with(
                        &format!("Reproducción del audio sintetizado {label} · voz {voice}"),
                        &[
                            ("label", text_value(label.as_str())),
                            ("voice", text_value(voice.as_str())),
                        ],
                    );
                    // Única etapa del comando: no deja su línea y queda solo el cierre.
                    let progress = PhaseProgress::new().single_stage();
                    // Patrón de bloque externo: el cierre del indicador se hace
                    // fuera del trabajo que puede fallar.
                    let result = 'work: {
                        progress.phase(&stage::PLAYING);
                        break 'work audio::AudioService::new()
                            .play_wav(&entry.audio_path, &mut || progress.tick())
                            .map_err(|e| {
                                audio_error(e, ExitCode::Error, "playback_failed", |e| {
                                    format!(
                                        "No se pudo reproducir el audio sintetizado '{}' de la voz '{}': {}",
                                        label, voice, e
                                    )
                                })
                            });
                    };
                    finish_progress(progress, &result, "Reproducción completada", |()| {
                        Vec::new()
                    });
                    result?;
                    if json_mode {
                        emit_raw_json(
                            json!({ "status": "played", "label": label, "voice": voice }),
                        );
                    }
                    Ok(())
                }
                None => Err(CliError::new(
                    ExitCode::NotFound,
                    "speech_not_found",
                    format!(
                        "El audio sintetizado '{}' de la voz '{}' no existe.",
                        label, voice
                    ),
                )),
            }
        }
        SpeechCommands::Remove { label, voice, yes } => {
            // Borrado de audio sintetizado: local-only.
            let voice = VoiceName::parse(&voice).map_err(invalid_name_cli_error)?;
            let label = Label::parse(&label).map_err(invalid_name_cli_error)?;
            ensure_voice_exists(&voice)?;
            let speech_store = open_speech_store()?;
            avi_term::line::context_with(
                &format!("Borrado del audio sintetizado {label} · voz {voice}"),
                &[
                    ("label", text_value(label.as_str())),
                    ("voice", text_value(voice.as_str())),
                ],
            );
            // Se pregunta antes de borrar. El plan nombra el WAV sin leer los
            // metadatos, de modo que un audio con metadatos dañados también se
            // puede borrar. Si el WAV no existe, `remove` informa del fallo.
            let wav = speech_store.audio_path(&voice, &label);
            if wav.is_file() {
                let summary = vec![format!(
                    "Se borrará el audio sintetizado {label} de la voz {voice}:"
                )];
                let entries = [lifecycle::confirm::PlanEntry::of(&wav)];
                let decision = {
                    let stdin = std::io::stdin();
                    let mut input = stdin.lock();
                    // La espera de la respuesta no cuenta como trabajo del comando.
                    avi_term::report::begin_question();
                    // La cancelación la pinta el cierre especial detrás del
                    // separador, no el texto de `confirm`.
                    let decision = lifecycle::confirm::confirm_without_cancel_notice(
                        &lifecycle::confirm::Confirmation {
                            kind: lifecycle::confirm::Kind::Destructive,
                            question: "¿Borrar este audio sintetizado?",
                            summary: &summary,
                            entries: &entries,
                            assume_yes: yes,
                            stdin_is_terminal: std::io::IsTerminal::is_terminal(&stdin),
                        },
                        &mut input,
                        &mut std::io::stderr(),
                    );
                    avi_term::report::end_question(matches!(
                        decision,
                        Ok(lifecycle::confirm::Decision::Proceed)
                    ));
                    decision.map_err(lifecycle_error_to_cli)?
                };
                if decision == lifecycle::confirm::Decision::Cancelled {
                    finish_cancelled(
                        json_mode,
                        json!({ "status": "cancelled", "label": label, "voice": voice }),
                    );
                    return Ok(());
                }
            }
            // Única etapa del comando: no deja su línea y queda solo el cierre.
            let progress = PhaseProgress::new().single_stage();
            progress.phase(&stage::REMOVING);
            let result = speech_store
                .remove(&voice, &label)
                .map_err(|e| CliError::new(ExitCode::NotFound, "speech_not_found", e));
            finish_progress(
                progress,
                &result,
                &format!("Audio sintetizado {label} de la voz {voice} borrado"),
                |()| Vec::new(),
            );
            result?;
            if json_mode {
                emit_raw_json(json!({ "status": "removed", "label": label, "voice": voice }));
            }
            Ok(())
        }
        #[cfg(feature = "native-denoise")]
        SpeechCommands::Denoise { .. } => unreachable!("speech denoise se despacha en main"),
    }
}

// ─── Daemon ──────────────────────────────────────────────────────────

/// `usage_lock` es el bloqueo compartido que `main` tomó para los subcomandos de
/// uso. `serve` lo entrega al servidor, que lo suelta al quedar registrado; `start`
/// y `restart` lo retienen hasta volver, también mientras esperan el `daemon.ready`
/// del hijo, que toma su propio compartido y coexiste con este.
async fn handle_daemon(
    json_mode: bool,
    action: DaemonCommands,
    usage_lock: Option<lifecycle::lock::LifecycleLock>,
) -> Result<Outcome, CliError> {
    match action {
        DaemonCommands::Serve {
            auto_restart,
            max_retries,
            warm_voice,
            ready_file,
        } => {
            avi_shared::diag_trace::mark("child.serve_enter");
            let warm_voice = VoiceName::parse(&warm_voice).map_err(invalid_name_cli_error)?;
            // La dirección la resuelve el protocolo (`AVI_DAEMON_PORT` con
            // reserva en la dirección por defecto); aquí solo se pasa al servidor.
            let addr: SocketAddr = resolve_daemon_addr();
            // Transporte flag+fichero: el flag designa el fichero de
            // señalización y viaja intra-proceso por env hasta
            // `run_supervised`/`run_daemon_server`, de modo que la firma del
            // servidor no depende del transporte de señalización. Ruta
            // absoluta: las relativas dependen de la unidad
            // del proceso en Windows y los limpiadores de `%TEMP%` pueden
            // barrer ficheros fuera del sandbox.
            if let Some(path) = ready_file.as_ref() {
                let absolute_path = if path.is_absolute() {
                    path.clone()
                } else {
                    std::env::current_dir().map(|c| c.join(path)).map_err(|e| {
                        CliError::new(
                            ExitCode::Error,
                            "daemon_error",
                            format!(
                                "No se pudo resolver la ruta absoluta del fichero ready '{}': {}",
                                path.display(),
                                e
                            ),
                        )
                    })?
                };
                std::env::set_var(daemon::READY_FILE_ENV, &absolute_path);
            }
            // El handler SIGINT ya quedó instalado en `main` para todos los modos;
            // la escucha de señales del servidor cierra por la misma ruta que
            // POST `/shutdown`. En Unix `serve` cierra por esa misma ruta
            // sin auto-muerte del CLI (la guarda `pid != own_pid` protege
            // al `serve` en foreground).
            // Un fallo previo a estar listo sale con el código de su causa; el
            // de un servidor que ya servía sale con exit 1 `daemon_error`, como
            // cualquier otro `daemon_error`.
            // La raíz de datos que no se puede resolver impide arrancar el daemon:
            // `startup_failed`, no `io_error` de la CLI.
            let startup_stores =
                |e: anyhow::Error| CliError::new(ExitCode::Error, "startup_failed", e.to_string());
            let voices = VoiceStore::new().map_err(startup_stores)?;
            let speech = SpeechStore::new().map_err(startup_stores)?;
            daemon::run_supervised(
                addr,
                auto_restart,
                max_retries,
                warm_voice,
                voices,
                speech,
                usage_lock.map(|lock| Box::new(lock) as Box<dyn Send>),
            )
            .await
            .map_err(|e| match e.downcast_ref::<daemon::StartupError>() {
                Some(startup) => startup_error_to_cli(startup),
                None => CliError::new(ExitCode::Error, "daemon_error", e.to_string()),
            })?;
            Ok(Outcome::Done)
        }
        DaemonCommands::Start {
            auto_restart,
            max_retries,
            warm_voice,
        } => {
            let launch = start_or_reuse_daemon(auto_restart, max_retries, &warm_voice).await?;
            if json_mode {
                emit_raw_json(json!({
                    "status": launch.status,
                    "daemon": "running",
                    "pid": launch.pid,
                }));
            }
            Ok(Outcome::Done)
        }
        DaemonCommands::Stop => {
            // Parada unificada con deadline global: el veredicto lo da el motor
            // (`StopOutcome`), sin re-sondeos fuera de él. El pidfile ya lo borró
            // el motor tras muerte verificada; la CLI solo informa. La reserva sin
            // pidfile es la dirección derivada de `AVI_DAEMON_PORT`, la misma en la
            // que escucha el daemon.
            // La dirección se descubre antes de la parada, porque el pidfile
            // efímero desaparece al detener el daemon; los mensajes diagnostican
            // esa dirección (sin pidfile es la de por defecto).
            let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
            avi_term::report::declare(Pipeline::new(vec![phase_spec(
                "stop",
                "Parada",
                vec![&stage::STOPPING],
            )]));
            avi_term::line::context_with(
                &format!("Daemon · {client_addr}"),
                &[("addr", text_value(client_addr.as_str()))],
            );
            let progress = PhaseProgress::new().single_stage();
            progress.phase(&stage::STOPPING);
            let outcome = lifecycle::daemon_stop::stop_announcing(
                &effective_data_dir()?,
                &lifecycle::daemon_stop::default_addr(),
                &ProductProcesses,
                &|| progress.phase(&stage::DRAINING),
            )
            .await;
            if outcome.stopped {
                let status = stop_status(outcome.was_running);
                if outcome.was_running {
                    progress.finish("Daemon detenido", &[]);
                } else {
                    // El mensaje depende de `was_running`: sin daemon en marcha
                    // la operación no «detuvo» nada, y decirlo sería mentir. Sin
                    // nada que detener tampoco hay etapa que contar.
                    progress.discard_stage();
                    progress.close();
                    avi_term::line::ok("No había ningún daemon en marcha.");
                }
                if json_mode {
                    emit_raw_json(json!({
                        "status": status,
                        "daemon": "stopped",
                        "was_running": outcome.was_running,
                        "daemon_fully_stopped": outcome.daemon_fully_stopped
                    }));
                }
                Ok(Outcome::Done)
            } else {
                progress.fail();
                // El matiz del residente lo dice el predicado del motor
                // (`StopOutcome::resident_alive`), no el texto de `remaining`: atarlo
                // al vocabulario de la frase degradaba el error en silencio ante
                // cualquier reescritura de ese mensaje.
                // Sin pidfile no hay PID que mostrar: se nombra solo la dirección.
                let pid = outcome
                    .pid
                    .map(|pid| format!("pid {pid} "))
                    .unwrap_or_default();
                let message = if outcome.resident_alive {
                    format!(
                        "El daemon no se apagó tras el deadline ({pid}en {client_addr}); el residente sigue vivo"
                    )
                } else {
                    format!(
                        "El daemon no se apagó tras el deadline ({pid}sigue vivo en {client_addr})"
                    )
                };
                // El fallo no tiene `reason` propio y ninguna solución de la
                // tabla encaja: el error sale sin `Solución:`, en los dos modos.
                avi_term::line::separator();
                avi_term::line::error(&message, None);
                if json_mode {
                    emit_raw_json(json!({
                        "status": stop_failed_status(),
                        "daemon": "running",
                        "was_running": outcome.was_running,
                        "daemon_fully_stopped": outcome.daemon_fully_stopped,
                        "resident_alive": outcome.resident_alive,
                        "pid": outcome.pid,
                        "remaining": outcome.remaining,
                    }));
                }
                Ok(Outcome::Verdict(ExitCode::DaemonUnreachable.code()))
            }
        }
        DaemonCommands::Restart => {
            // Restart determinista sobre la parada unificada, la misma de
            // start/stop/cleanup/uninstall: un único deadline global y un único
            // reclamo por PID.
            let t_total = std::time::Instant::now();
            let budget = std::time::Duration::from_secs(12);
            // El modelo se comprueba antes de parar nada: si falta, el daemon
            // que estaba en marcha no se toca.
            require_model_provisioned()?;
            let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
            avi_term::report::declare(Pipeline::new(vec![
                phase_spec("stop", "Parada", vec![&stage::STOPPING]),
                phase_spec("start", "Arranque", vec![&stage::STARTING, &stage::WARMING]),
            ]));
            avi_term::line::context_with(
                &format!("Daemon · {client_addr}"),
                &[("addr", text_value(client_addr.as_str()))],
            );
            // El indicador nace **antes** de la parada: así no hay segundos de
            // silencio antes de la primera fase.
            let progress = PhaseProgress::new();
            progress.phase(&stage::STOPPING);
            let outcome = lifecycle::daemon_stop::stop_announcing(
                &effective_data_dir()?,
                &lifecycle::daemon_stop::default_addr(),
                &ProductProcesses,
                &|| progress.phase(&stage::DRAINING),
            )
            .await;
            // Si la parada no concluye queda un daemon vivo: no se arranca otro.
            if let Err(failure) = lifecycle::daemon_stop::require_stopped(&outcome) {
                progress.fail();
                return Err(lifecycle_error_to_cli(failure.into()));
            }
            // Con un daemon que detener la etapa queda hecha; sin él, omitida.
            if outcome.was_running {
                progress.end_stage();
            } else {
                progress.discard_stage();
                progress.skip(&stage::STOPPING, "no había ningún daemon en marcha");
            }
            let elapsed = t_total.elapsed();
            let remaining = budget
                .checked_sub(elapsed)
                .unwrap_or(std::time::Duration::from_millis(800));
            // Espera de la publicación del arranque acotada al restante del
            // presupuesto global, nunca por encima de `DAEMON_READY_DEADLINE`; la
            // confirmación por `/health` tiene su propio presupuesto.
            let ready_deadline = std::cmp::min(remaining, DAEMON_READY_DEADLINE);
            // Mismo lanzamiento que `Start`, con sus mismos resultados y
            // códigos de fallo.
            let launched =
                launch_daemon(false, 3, "default", ready_deadline, Some(&progress)).await;
            match launched {
                Ok((pid, warm)) => {
                    let (action, extras) =
                        daemon_launch_closing("Daemon reiniciado", "Daemon reiniciado", pid, &warm);
                    progress.finish(&action, &extras);
                    if json_mode {
                        emit_raw_json(
                            json!({ "status": "restarted", "daemon": "running", "pid": pid }),
                        );
                    }
                    Ok(Outcome::Done)
                }
                Err(e) => {
                    progress.fail();
                    Err(e)
                }
            }
        }
        DaemonCommands::Status => {
            // Primero la sonda única del daemon contra la dirección descubierta
            // (la misma de `start`), cuyo rechazo es inmediato sin daemon; solo
            // si responde se pide el cuerpo de GET /health, que aporta motor y
            // warmup. El éxito de ese GET es el sondeo con el que `observe`
            // clasifica: un daemon que muere entre la sonda y el GET, o cuyo
            // cuerpo no llega a tiempo o no es JSON, cuenta como «no responde».
            // Sale con 0 salvo por un error de entorno previo a la consulta: no
            // poder resolver el directorio de datos o construir el cliente HTTP.
            let data_dir = effective_data_dir()?;
            let client = daemon_client()?;
            let client_addr = lifecycle::daemon_stop::resolve_client_addr(&data_dir);
            let health = if !lifecycle::daemon_stop::probe(&client_addr).await {
                None
            } else {
                match tokio::time::timeout(
                    std::time::Duration::from_millis(500),
                    client.get(format!("http://{}/health", client_addr)).send(),
                )
                .await
                {
                    Ok(Ok(resp)) if resp.status().is_success() => tokio::time::timeout(
                        std::time::Duration::from_millis(800),
                        resp.json::<Value>(),
                    )
                    .await
                    .ok()
                    .and_then(Result::ok),
                    _ => None,
                }
            };
            let state =
                lifecycle::daemon_stop::observe(&data_dir, &ProductProcesses, health.is_some());
            if json_mode {
                emit_raw_json(status_body(state, health.as_ref()));
            } else {
                avi_term::line::write_out_line(&status_line(state, health.as_ref(), &client_addr));
            }
            Ok(Outcome::Done)
        }
    }
}

/// Desenlace de arrancar o reutilizar el daemon. Es lo que `daemon start`
/// necesita para su envelope y lo que `app` necesita además para componer la
/// dirección de la interfaz.
struct DaemonLaunch {
    /// Estado del arranque, con los valores que declara `daemon start`.
    status: &'static str,
    pid: u32,
    /// Dirección en la que el daemon ya responde (`127.0.0.1:<puerto>`). Solo la
    /// lee `app`, que compone con ella la URL de la interfaz; sin esa feature
    /// ningún comando la necesita.
    #[cfg_attr(not(feature = "app"), allow(dead_code))]
    addr: String,
}

/// Arranca o reutiliza el daemon con la secuencia de `daemon start`: cabecera,
/// fases y cierre por stderr, y la revalidación con reclamo matar-y-rearrancar.
/// No emite envelope: cada comando emite el suyo a partir del desenlace, de modo
/// que `daemon start` y `app` comparten el arranque sin compartir payload.
async fn start_or_reuse_daemon(
    auto_restart: bool,
    max_retries: u32,
    warm_voice: &str,
) -> Result<DaemonLaunch, CliError> {
    avi_shared::diag_trace::mark("start.enter");
    VoiceName::parse(warm_voice).map_err(invalid_name_cli_error)?;
    require_model_provisioned()?;
    avi_shared::diag_trace::mark("start.model_provisioned");
    // Revalidación con reclamo matar-y-rearrancar: la vida del
    // residual se comprueba por PID vivo más probe, no por probe solo ni
    // pidfile solo. En servicio → `already_running`; degradado → la parada
    // unificada lo reclama y se rearranca con salida 0.
    let data_dir = effective_data_dir()?;
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&data_dir);
    let responds = lifecycle::daemon_stop::probe(&client_addr).await;
    avi_shared::diag_trace::mark("start.health_probe_done");
    avi_shared::diag_trace::mark("start.observe_begin");
    // El estado se observa antes de declarar el recorrido: la parada solo
    // cuenta en la numeración si el daemon estaba degradado.
    let state = lifecycle::daemon_stop::observe(&data_dir, &ProductProcesses, responds);
    let header = format!("Daemon · {client_addr}");
    let header_pairs = [
        ("addr", text_value(client_addr.as_str())),
        ("warm_voice", text_value(warm_voice)),
        ("auto_restart", ContextValue::Bool(auto_restart)),
    ];
    if let lifecycle::daemon_stop::DaemonState::Running { pid } = state {
        // Un daemon ya en marcha no tiene recorrido: cabecera y cierre.
        avi_term::line::context_with(&header, &header_pairs);
        avi_term::line::ok(&format!("El daemon ya estaba en marcha · pid {pid}"));
        return Ok(DaemonLaunch {
            status: "already_running",
            pid,
            addr: client_addr,
        });
    }
    let degradation = match state {
        lifecycle::daemon_stop::DaemonState::Degraded(degradation) => Some(degradation),
        _ => None,
    };
    let start_phase = phase_spec("start", "Arranque", vec![&stage::STARTING, &stage::WARMING]);
    avi_term::report::declare(Pipeline::new(if degradation.is_some() {
        vec![
            phase_spec("stop", "Parada", vec![&stage::STOPPING]),
            start_phase,
        ]
    } else {
        vec![start_phase]
    }));
    avi_term::line::context_with(&header, &header_pairs);
    let progress = PhaseProgress::new();
    if let Some(degradation) = degradation {
        progress.phase(&stage::STOPPING);
        let outcome = lifecycle::daemon_stop::stop_announcing(
            &data_dir,
            &lifecycle::daemon_stop::default_addr(),
            &ProductProcesses,
            &|| progress.phase(&stage::DRAINING),
        )
        .await;
        if let Err(failure) = lifecycle::daemon_stop::require_stopped(&outcome) {
            progress.fail();
            return Err(lifecycle_error_to_cli(failure.into()));
        }
        // La etapa se cierra antes del aviso para que este salga debajo
        // de su línea `✓` y no encima.
        progress.end_stage();
        avi_term::line::warn(format!(
            "Quedaban restos del daemon ({}); se retiran y se arranca de nuevo.",
            degradation.describe()
        ));
    }
    avi_shared::diag_trace::mark("start.observe_done");
    let launched = launch_daemon(
        auto_restart,
        max_retries,
        warm_voice,
        DAEMON_READY_DEADLINE,
        Some(&progress),
    )
    .await;
    match launched {
        Ok((pid, warm)) => {
            let (action, extras) =
                daemon_launch_closing("Daemon listo", "Daemon en marcha", pid, &warm);
            progress.finish(&action, &extras);
            // La dirección se vuelve a resolver: el daemon recién lanzado escribió
            // su pidfile con el puerto real que enlazó, que con `AVI_DAEMON_PORT=0`
            // no es el de la sonda previa.
            Ok(DaemonLaunch {
                status: "started",
                pid,
                addr: lifecycle::daemon_stop::resolve_client_addr(&data_dir),
            })
        }
        Err(e) => {
            progress.fail();
            Err(e)
        }
    }
}

/// Abre la interfaz gráfica en el navegador predeterminado: arranca el daemon o
/// reutiliza el que ya responde y muestra la pantalla que este sirve. El candado
/// de ciclo de vida se conserva durante toda la invocación, porque el daemon es
/// la parte de la interfaz que vive fuera del proceso.
#[cfg(feature = "app")]
async fn handle_app(
    json_mode: bool,
    usage_lock: Option<lifecycle::lock::LifecycleLock>,
) -> Result<Outcome, CliError> {
    let _usage_lock = usage_lock;
    let launch = start_or_reuse_daemon(false, 3, "default").await?;
    let url = format!("http://{}/app/", launch.addr);
    avi_process::open_url::open_url(&url).map_err(|e| {
        CliError::new(
            ExitCode::Error,
            "browser_unavailable",
            format!("No se pudo abrir el navegador en {url}"),
        )
        .with_detail(e.to_string())
    })?;
    if json_mode {
        emit_raw_json(json!({
            "status": "opened",
            "url": url,
            "daemon": launch.status,
            "pid": launch.pid,
        }));
    }
    Ok(Outcome::Done)
}

/// `app` en una compilación sin la feature homónima: el comando sigue en el
/// vocabulario, pero el binario no lleva la interfaz incrustada, así que falla
/// indicando que hace falta una compilación que la incluya.
#[cfg(not(feature = "app"))]
async fn handle_app(
    _json_mode: bool,
    _usage_lock: Option<lifecycle::lock::LifecycleLock>,
) -> Result<Outcome, CliError> {
    Err(CliError::new(
        ExitCode::Error,
        "app_unsupported",
        "Esta compilación no incluye la interfaz gráfica.",
    ))
}

// ─── Setup / Cleanup / Doctor ────────────────────────────────────────
/// Cabecera de `setup`: nombra la operación y deja el número de modelos para la
/// confirmación. `Setup` a secas cuando no falta ningún modelo.
fn setup_header(force_update: bool, nothing_pending: bool) -> &'static str {
    if force_update {
        "Setup · descarga forzada"
    } else if nothing_pending {
        "Setup"
    } else {
        "Setup · descarga de modelos"
    }
}

/// `setup`: delega en el motor y compone el envelope `--json`.
///
/// Todo el cuerpo —la idempotencia por presencia del snapshot y, con
/// `--force-update`, el bloqueo exclusivo, la parada del daemon y la re-descarga—
/// vive en `lifecycle::setup`. Aquí solo queda la prosa y el envelope, porque el
/// parseo de la CLI y el emisor no están en ese crate.
///
/// Si el usuario rechaza la confirmación, el motor no toca el disco: en modo
/// texto no se imprime nada más (el motor ya pintó el «Cancelado.» tras el
/// separador) y en `--json` el envelope lleva `status:"cancelled"` sin modelos y
/// con `stages: []`. En ambos casos sale con 0.
async fn handle_setup(json_mode: bool, force_update: bool, yes: bool) -> Result<(), CliError> {
    let model_store = open_model_store()?;
    let voice_store = open_voice_store()?;

    // 1. Inicializar VoiceStore y directorio por defecto
    voice_store
        .ensure_initialized()
        .map_err(|e| CliError::new(ExitCode::Error, "voice_store_init_failed", e.to_string()))?;

    // La cabecera va antes del plan y de cualquier pregunta, y dice qué operación
    // es sin repetir el número de modelos, que abre la confirmación.
    let models = lifecycle::setup::selection().len();
    let nothing_pending = lifecycle::setup::pending(&model_store).is_empty();
    avi_term::line::context_with(
        setup_header(force_update, nothing_pending),
        &[
            ("models", ContextValue::Int(models as u64)),
            ("force_update", ContextValue::Bool(force_update)),
        ],
    );
    // La línea en blanco que separa el título de la explicación la escribe la
    // propia cabecera.

    let options = lifecycle::setup::Options {
        force_update,
        assume_yes: yes,
    };
    let outcome = lifecycle::setup::run(
        &model_store,
        &options,
        &lifecycle::setup::HubProvisioner,
        &ProductProcesses,
    )
    .await
    .map_err(lifecycle_error_to_cli)?;

    // En texto no queda nada por escribir: la librería, dueña del indicador,
    // pinta el cierre (o la cancelación) por stderr.
    if json_mode {
        let mut body = json!({
            "status": outcome.status,
            "models_provisioned": outcome.provisioned
        });
        if outcome.status == "cancelled" {
            body["stages"] = json!([]);
        }
        emit_raw_json(body);
    }
    Ok(())
}

/// `cleanup`: delega íntegro en el motor y compone el envelope `--json`.
///
/// Lo que hay aquí es la conversión de tipos y la prosa; **la lista de destinos, el
/// gate de categoría, la confirmación, la parada del daemon y el barrido** son los del
/// motor. La lista que el envelope publica es la misma que el plan calculó, porque las dos
/// salen de `lifecycle::cleanup::plan`.
async fn handle_cleanup(
    json_mode: bool,
    mut options: lifecycle::cleanup::Options,
) -> Result<Outcome, CliError> {
    let roots = lifecycle::cleanup::Roots::resolve().map_err(lifecycle_error_to_cli)?;
    // Sin recibo (descarga manual, binario de desarrollo o Cask de Homebrew) `--all` deja el
    // estado en cero, porque ningún `self uninstall` lo retirará.
    let registered_program_dir =
        lifecycle::channel::registered_program_dir().map_err(lifecycle_error_to_cli)?;
    let receipt =
        lifecycle::receipt::read_from(&registered_program_dir).map_err(lifecycle_error_to_cli)?;
    options.without_installation = receipt.is_none();
    // El indicador **no** lo crea la CLI: la confirmación ocurre dentro de
    // `cleanup::run`, y un indicador abierto antes de ella dejaría el prompt
    // pegado a la fase. La librería lo abre tras la confirmación —la frontera— y
    // lo cierra al terminar el barrido. La simulación no abre ninguna etapa.
    //
    // La cabecera va antes de cualquier plan o pregunta. Sin categoría no hay
    // cabecera: el `usage_error` lo devuelve la librería.
    if options.any_category() {
        let (label, categories) = cleanup_header_parts(&options);
        avi_term::line::context_with(
            &format!(
                "Limpieza · {label}{}",
                if options.dry_run {
                    " · simulación"
                } else {
                    ""
                }
            ),
            &[
                ("categories", text_value(categories)),
                ("dry_run", ContextValue::Bool(options.dry_run)),
            ],
        );
    }
    let outcome = lifecycle::cleanup::run_with_progress(&roots, &options, &ProductProcesses, true)
        .await
        .map_err(lifecycle_error_to_cli)?;

    // La simulación escribe su plan por stdout (en `--json` lo lleva el envelope)
    // y cierra con el mismo texto en los dos modos, también sin nada que borrar.
    if options.dry_run {
        if !json_mode {
            for line in &outcome.plan_lines {
                avi_term::line::write_out_line(line);
            }
        }
        avi_term::line::ok("Simulación completada · no se ha borrado nada");
    }
    let partial = outcome.lifecycle_error();
    if json_mode {
        let mut body = json!({
            "status": outcome.status,
            "reason": match &partial {
                Some(failure) => Value::String(failure.reason.to_string()),
                None => Value::Null,
            },
            "removed": outcome.removed,
            "planned": outcome.planned,
            "preserved": outcome.preserved.iter().map(|entry| json!({
                "path": entry.path.display().to_string(),
                "reason": entry.reason,
            })).collect::<Vec<_>>(),
            "unreadable": outcome.unreadable,
            "failed": outcome.failed,
            "kept": outcome.kept
        });
        if outcome.status == "cancelled" {
            body["stages"] = json!([]);
        }
        emit_raw_json(body);
    }
    // Éxito parcial: el envelope ya salió por stdout y el texto del error va por
    // stderr en los dos modos; solo queda fijar el código de salida.
    match partial {
        Some(failure) => {
            print_error_text(&CliError::new(
                ExitCode::from_reason(failure.reason),
                failure.reason,
                failure.message,
            ));
            Ok(Outcome::Verdict(
                ExitCode::from_reason(failure.reason).code(),
            ))
        }
        None => Ok(Outcome::Done),
    }
}

/// Categorías de `cleanup` para la cabecera (`voces, sesiones, audios sintetizados,
/// modelos`, o `todo` con `--all`) y para el `context`
/// (`voices,sessions,synthetic-speech,model` o `all`).
fn cleanup_header_parts(options: &lifecycle::cleanup::Options) -> (String, String) {
    if options.all {
        return ("todo".to_string(), "all".to_string());
    }
    let mut labels = Vec::new();
    let mut ids = Vec::new();
    for (selected, label, id) in [
        (options.voices, "voces", "voices"),
        (options.sessions, "sesiones", "sessions"),
        (
            options.synthetic_speech,
            "audios sintetizados",
            "synthetic-speech",
        ),
        (options.model, "modelos", "model"),
    ] {
        if selected {
            labels.push(label);
            ids.push(id);
        }
    }
    (labels.join(", "), ids.join(","))
}

/// Estado JSON de la parada a partir del veredicto del motor: sin ejecución
/// previa es `not_running`, con ella `shutdown_sent`. Función pura para poder
/// probarla sin daemon.
fn stop_status(was_running: bool) -> &'static str {
    if was_running {
        "shutdown_sent"
    } else {
        "not_running"
    }
}

/// Estado JSON del fallo de la parada: no concluyó y el daemon sigue vivo.
/// Función pura para probarla sin daemon.
fn stop_failed_status() -> &'static str {
    "still_running"
}

/// Resumen previo de `self update`: qué versión se instala sobre cuál,
/// dónde, por qué canal y de dónde se descarga. Es lo que se muestra **antes**
/// de confirmar, en paralelo al resumen previo de `self install`.
fn compose_update_summary(
    receipt: &lifecycle::receipt::InstallReceipt,
    program_dir: &std::path::Path,
    target: &str,
    resolution: &lifecycle::update_resolve::Resolution,
    channel: lifecycle::channel::Channel,
) -> Vec<String> {
    let mut out = vec![format!(
        "Se actualizará {} ({}): {} → {}",
        lifecycle::APP_NAME,
        target,
        receipt.version,
        resolution.target,
    )];
    out.push(format!(
        "  Programa:  {}   (reemplaza {})",
        program_dir.display(),
        receipt.version
    ));
    out.push(format!("  Canal:     {}", channel.as_str()));
    if let Ok(url) = lifecycle::update_fetch::asset_url(&resolution.target, target) {
        out.push(format!("  Descarga:  {url}"));
    }
    if resolution.destructive {
        out.push("  Aviso: degradación de versión (operación destructiva).".to_string());
    }
    out
}

/// Envelope de `self update` para los desenlaces que no instalan nada y no
/// tienen más datos que las versiones y el canal (`already_up_to_date` y
/// `cancelled`): ambos comparten forma y se emiten por esta única vía.
fn compose_update_status_envelope(
    status: &str,
    current: &str,
    latest: &str,
    channel: lifecycle::channel::Channel,
) -> Value {
    json!({
        "status": status,
        "reason": Value::Null,
        "current": current,
        "latest": latest,
        "channel": channel.as_str(),
    })
}

/// Identidad del proceso que retiene el aparcado del reemplazo, por cuyo término
/// espera su retirada. Lo fija `self update` al lanzar el traspaso (variable con
/// su PID, cuyo inicio se observa aquí); sin traspaso (variable ausente) es el
/// propio proceso, que termina enseguida. Una variable presente con un valor que no es
/// un PID, o cuyo proceso ya no se puede observar, es un error: no se sustituye
/// por el proceso propio.
fn handover_wait_token() -> Result<avi_process::OwnerToken, CliError> {
    let name = lifecycle::update::HANDOVER_PARENT_PID_ENV;
    let fail = |message: String| CliError::new(ExitCode::Error, "self_install_failed", message);
    match std::env::var(name) {
        Ok(value) => {
            let pid = value.trim().parse::<u32>().map_err(|e| {
                fail(format!(
                    "La variable {name} debe contener un PID numérico (valor '{value}'): {e}"
                ))
            })?;
            let identity = avi_process::process_identity(pid).ok_or_else(|| {
                fail(format!(
                    "No se pudo observar el proceso {pid} de la variable {name}"
                ))
            })?;
            avi_process::OwnerToken::new(pid, identity.start).ok_or_else(|| {
                fail(format!(
                    "El inicio observado del proceso {pid} no es un token válido"
                ))
            })
        }
        Err(std::env::VarError::NotPresent) => avi_process::current_owner_token()
            .map_err(|e| fail(format!("No se pudo observar el propio proceso: {e}"))),
        Err(std::env::VarError::NotUnicode(_)) => Err(CliError::new(
            ExitCode::Error,
            "self_install_failed",
            format!("La variable {name} no contiene texto válido."),
        )),
    }
}

/// `self install` y `self uninstall`: el grupo de la CLI, delegando en el motor.
///
/// El binario aporta lo que el motor no puede tener: el **control de procesos** —que
/// vive en `avi-daemon` y `avi-tts`— y el **borrado diferido** de Windows, que necesita
/// `avi_process::schedule_removal`. El motor decide; el binario ejecuta las dos
/// primitivas de plataforma.
async fn handle_self(json_mode: bool, action: SelfSub) -> Result<Outcome, CliError> {
    match action {
        SelfSub::Install {
            no_setup,
            no_modify_path,
            force,
            yes,
        } => {
            // Se valida antes de instalar nada: un valor inválido no deja una
            // instalación a medias.
            let parked_holder = handover_wait_token()?;
            let exe = std::env::current_exe().map_err(|e| {
                CliError::new(ExitCode::Error, "self_install_failed", e.to_string())
            })?;
            let env = lifecycle::install::Env::from_current_exe(exe, VERSION, parked_holder)
                .map_err(lifecycle_error_to_cli)?;
            // El hijo del traspaso de `self update` no escribe cabecera: sus etapas
            // salen anidadas dentro de la etapa del padre, que ya la escribió.
            let handover = std::env::var_os(lifecycle::update::HANDOVER_PARENT_PID_ENV).is_some();
            let options = lifecycle::install::Options {
                assume_yes: yes,
                no_setup,
                no_modify_path,
                force,
                handover,
            };
            if !handover {
                // La cabecera va antes del plan y de cualquier pregunta.
                let (verb, mode_id) =
                    match lifecycle::install::detect_mode(&env.exe, &env.program_dir) {
                        lifecycle::install::Mode::Install => ("Instalación", "install"),
                        lifecycle::install::Mode::Repair => ("Reparación", "repair"),
                    };
                avi_term::line::context_with(
                    &format!(
                        "{verb} de ai-voice-interconnector {VERSION}{}",
                        if no_modify_path {
                            " · sin modificar el PATH"
                        } else {
                            ""
                        }
                    ),
                    &[
                        ("version", text_value(VERSION)),
                        ("mode", text_value(mode_id)),
                        ("modify_path", ContextValue::Bool(!no_modify_path)),
                    ],
                );
            }
            let outcome =
                lifecycle::install::install(&env, &options, &ProductProcesses, &PlatformRemoval)
                    .await
                    .map_err(lifecycle_error_to_cli)?;
            // `setup_failed` es un **éxito parcial** —el programa está instalado y
            // lo único que falta es la provisión—, con código propio. No es un `CliError`:
            // el resumen final y el envelope se emiten igual, y lo único que cambia es
            // el `reason` y el código de salida. `Outcome::Verdict` es el mecanismo que ya
            // existe para eso —el comando emitió su payload y solo queda fijar el código—,
            // y es el mismo que usa `doctor` para su envelope único.
            let partial = outcome.lifecycle_error();
            if json_mode {
                let mut on = json!({
                    "status": outcome.status,
                    "reason": match &partial {
                        Some(failure) => Value::String(failure.reason.to_string()),
                        None => Value::Null,
                    },
                    "install_dir": outcome.receipt.install_dir,
                    "version": outcome.receipt.version,
                    "channel": outcome.receipt.channel.as_str(),
                    "path_integrated": outcome.path_integrated(),
                    "models": outcome.models.as_str()
                });
                // El `reason` de la operación es `setup_failed`; el del fallo de provisión
                // viaja anidado en `models_cause`, que es donde un consumidor encuentra
                // el `reason` real de la causa (`model_unavailable`, `checksum_mismatch`,
                // `io_error`, `network_error` o `download_failed`) sin perderlo. Solo existe si
                // hubo fallo: un envelope estable es más fácil de leer que uno con nulos.
                if let lifecycle::install::ModelsState::Failed { cause } = &outcome.models {
                    on["models_cause"] = json!({
                        "reason": cause.reason,
                        "message": cause.message
                    });
                }
                if outcome.status == "cancelled" {
                    on["stages"] = json!([]);
                }
                emit_raw_json(on);
            }
            // En texto no queda nada por escribir: la librería, dueña del indicador,
            // pinta etapas, avisos y cierre.
            match partial {
                Some(failure) => {
                    // Con el traspaso, el padre lee `models_cause` del envelope y escribe
                    // él el error: el hijo solo emite el envelope y sale por veredicto.
                    if !handover {
                        print_error_text(&CliError::new(
                            ExitCode::from_reason(failure.reason),
                            failure.reason,
                            failure.message.clone(),
                        ));
                    }
                    Ok(Outcome::Verdict(
                        ExitCode::from_reason(failure.reason).code(),
                    ))
                }
                None => Ok(Outcome::Done),
            }
        }
        SelfSub::Uninstall {
            keep_data,
            dry_run,
            yes,
        } => {
            let exe = std::env::current_exe().map_err(|e| {
                CliError::new(ExitCode::Error, "self_uninstall_failed", e.to_string())
            })?;
            let registered_program_dir =
                lifecycle::channel::registered_program_dir().map_err(|e| {
                    CliError::new(ExitCode::Error, "self_uninstall_failed", e.to_string())
                })?;
            let receipt = lifecycle::receipt::read_from(&registered_program_dir).map_err(|e| {
                CliError::new(ExitCode::Error, "self_uninstall_failed", e.to_string())
            })?;
            let roots = lifecycle::cleanup::Roots::from_receipt(receipt.as_ref()).map_err(|e| {
                CliError::new(ExitCode::Error, "self_uninstall_failed", e.to_string())
            })?;
            let env = lifecycle::uninstall::Env {
                roots,
                receipt: receipt.as_ref(),
                channel: lifecycle::channel::detect(&exe, receipt.as_ref()),
                program_dir: registered_program_dir,
                daemon_addr: lifecycle::daemon_stop::default_addr(),
                home: avi_shared::paths::home_dir().map_err(|e| {
                    CliError::new(ExitCode::Error, "self_uninstall_failed", e.to_string())
                })?,
            };
            // La cabecera va antes del plan y de cualquier pregunta.
            avi_term::line::context_with(
                &format!(
                    "Desinstalación de ai-voice-interconnector{}{}",
                    if keep_data {
                        " · conservando los datos"
                    } else {
                        ""
                    },
                    if dry_run { " · simulación" } else { "" }
                ),
                &[
                    ("keep_data", ContextValue::Bool(keep_data)),
                    ("dry_run", ContextValue::Bool(dry_run)),
                ],
            );
            let outcome = lifecycle::uninstall::run(
                &env,
                &lifecycle::uninstall::Options {
                    keep_data,
                    dry_run,
                    assume_yes: yes,
                },
                &PlatformRemoval,
                &ProductProcesses,
            )
            .await
            .map_err(lifecycle_error_to_cli)?;
            // La simulación escribe su plan por stdout (en `--json` lo lleva el
            // envelope) y cierra con el mismo texto en los dos modos.
            if outcome.status == "planned" {
                if !json_mode {
                    for line in &outcome.plan_lines {
                        avi_term::line::write_out_line(line);
                    }
                }
                avi_term::line::ok("Simulación completada · no se ha borrado nada");
            } else if outcome.status == "not_installed" {
                // El literal de `status` es del contrato `--json` y no sale en el
                // texto; el cierre es el mismo en los dos modos.
                avi_term::line::ok("No había nada que desinstalar.");
            }
            // `program_dir_kept` y `uninstall_incomplete` son éxitos parciales con código
            // propio: el resto se completó y quedaron rutas en disco. Se emite el envelope
            // igual y solo cambian el `reason` y el código de salida, como en `self install`.
            let kept = outcome.lifecycle_error();
            if json_mode {
                // Sin `dry_run`: con `status: "planned"` el simulacro ya se lee como
                // un plan y la clave sería redundante.
                let mut body = json!({
                    "status": outcome.status,
                    "reason": match &kept {
                        Some(failure) => Value::String(failure.reason.to_string()),
                        None => Value::Null,
                    },
                    "removed": outcome.removed,
                    "planned": outcome.planned,
                    "preserved": outcome.preserved.iter().map(|entry| json!({
                        "path": entry.path.display().to_string(),
                        "reason": entry.reason,
                    })).collect::<Vec<_>>(),
                    "path_reverted": outcome.path_reverted,
                    "failed": outcome.failed
                });
                if outcome.status == "cancelled" {
                    body["stages"] = json!([]);
                }
                emit_raw_json(body);
            }
            match kept {
                Some(failure) => {
                    // El envelope ya salió por stdout; el texto del error con su
                    // solución va por stderr en los dos modos.
                    print_error_text(&CliError::new(
                        ExitCode::from_reason(failure.reason),
                        failure.reason,
                        failure.message.clone(),
                    ));
                    Ok(Outcome::Verdict(
                        ExitCode::from_reason(failure.reason).code(),
                    ))
                }
                None => Ok(Outcome::Done),
            }
        }
        SelfSub::Update {
            check,
            version,
            force,
            no_setup,
            yes,
        } => {
            let exe = std::env::current_exe()
                .map_err(|e| CliError::new(ExitCode::Error, "self_update_failed", e.to_string()))?;
            // Instalación registrada y canal: sea cual sea la copia que
            // ejecuta el comando, se opera sobre la registrada. Va antes del
            // bloqueo porque el directorio de programa registrado es lo que
            // dice dónde se toma.
            let program_dir = lifecycle::channel::registered_program_dir()
                .map_err(|e| CliError::new(ExitCode::Error, "self_update_failed", e.to_string()))?;
            let receipt = lifecycle::receipt::read_from(&program_dir)
                .map_err(|e| CliError::new(ExitCode::Error, "self_update_failed", e.to_string()))?;
            let channel = lifecycle::channel::detect(&exe, receipt.as_ref());
            if channel == lifecycle::channel::Channel::Homebrew {
                return Err(CliError::new(
                    ExitCode::ExternallyManaged,
                    "externally_managed",
                    "esta copia la gestiona Homebrew: actualiza con `brew upgrade --cask \
                     ai-voice-interconnector`, y `cleanup --all` para el estado de usuario",
                ));
            }
            let Some(receipt) = receipt else {
                return Err(CliError::new(
                    ExitCode::NotFound,
                    "not_installed",
                    "no hay instalación registrada: instala con el one-liner de tu sistema \
                     operativo (docs/DISTRIBUTION.md)",
                ));
            };
            // Falla rápido en plataforma no soportada, antes de tocar la red.
            let target = lifecycle::target::host_triple();
            lifecycle::target::ensure_supported(target)
                .map_err(|e| lifecycle_error_to_cli(e.into()))?;

            // La consulta (`--check`) no lleva cabecera; el resto de casos la
            // escriben antes de tomar el bloqueo.
            if !check {
                avi_term::line::context_with(
                    &format!("Actualización desde la versión {}", receipt.version),
                    &[
                        ("current", text_value(receipt.version.as_str())),
                        ("channel", text_value(channel.as_str())),
                    ],
                );
            }

            // ── Paso 1. Recuperación y bloqueo ────────────────────────────────
            // El staging que cree la descarga aún no existe; y cuando exista llevará el
            // token de este proceso, vivo, así que el barrido nunca lo toca.
            let roots = lifecycle::cleanup::Roots::from_receipt(Some(&receipt))
                .map_err(|e| CliError::new(ExitCode::Error, "self_update_failed", e.to_string()))?;
            let mut lock = lifecycle::lock::acquire_exclusive(&roots.program_dir)
                .map_err(|e| lifecycle_error_to_cli(e.into()))?;
            let recovery = lifecycle::recovery::recover(roots.recovery_roots())
                .map_err(lifecycle_error_to_cli)?;
            if !check && !recovery.kept.is_empty() {
                avi_term::line::warn(format!(
                    "No se pudo limpiar {} de una operación anterior; \
                     `ai-voice-interconnector doctor` informa de ello",
                    avi_term::fmt::count(recovery.kept.len() as u64, "recurso", "recursos")
                ));
            }

            // ── Paso 3. Resolución de la versión objetivo ────────────────────
            // Con `--version` explícito no se toca la red: la resolución lo usa
            // como objetivo sin pedir la última estable.
            //
            // El indicador nace antes de la resolución y es el único de todo el
            // comando: un solo reloj hasta el cierre. El patrón de bloque
            // externo garantiza que se cierra en cualquier camino: los `?` de
            // la resolución no pueden dejar la fase `checking` abierta.
            let progress = PhaseProgress::new();
            let result = async {
                progress.phase(&stage::CHECKING);
                let client = lifecycle::update_fetch::http_client()
                    .map_err(|e| lifecycle_error_to_cli(e.into()))?;
                let request = lifecycle::update_resolve::ResolveRequest {
                    installed: receipt.version.clone(),
                    explicit: version.clone(),
                    force,
                };
                let latest = match &request.explicit {
                    Some(explicit) => explicit.clone(),
                    None => lifecycle::update_resolve::latest_stable(&client)
                        .await
                        .map_err(|e| lifecycle_error_to_cli(e.into()))?,
                };
                let resolution = lifecycle::update_resolve::resolve(&request, &latest)
                    .map_err(|e| lifecycle_error_to_cli(e.into()))?;
                Ok(resolution)
            }
            .await;
            let resolution = match result {
                Ok(resolved) => resolved,
                Err(e) => {
                    progress.fail();
                    return Err(e);
                }
            };

            // La comprobación terminó: su etapa es transitoria y no deja línea.
            progress.discard_stage();

            // ── `--check`: consulta, sin cambios de actualización ────────────
            // La recuperación del paso 1 ya pudo barrer huérfanos pendientes;
            // "sin cambios" no incluye ese barrido. Es una consulta: sin
            // cabecera, sin cierre y sin `status`.
            if check {
                let available = resolution.verdict != lifecycle::update_resolve::Verdict::UpToDate;
                drop(lock);
                progress.close();
                if json_mode {
                    emit_raw_json(json!({
                        "reason": Value::Null,
                        "current": receipt.version,
                        "latest": resolution.target,
                        "update_available": available,
                        "channel": channel.as_str(),
                    }));
                } else {
                    avi_term::line::write_out_line(&format!(
                        "Versión instalada: {}",
                        receipt.version
                    ));
                    avi_term::line::write_out_line(&format!(
                        "Versión disponible: {}",
                        resolution.target
                    ));
                }
                return Ok(Outcome::Done);
            }

            // Iguales sin `--force`: `already_up_to_date`, éxito con 0.
            if resolution.verdict == lifecycle::update_resolve::Verdict::UpToDate {
                drop(lock);
                progress.close();
                avi_term::line::ok(&format!(
                    "Ya tienes la última versión ({})",
                    receipt.version
                ));
                if json_mode {
                    emit_raw_json(compose_update_status_envelope(
                        "already_up_to_date",
                        &receipt.version,
                        &resolution.target,
                        channel,
                    ));
                }
                return Ok(Outcome::Done);
            }

            // ── Resumen previo y confirmación ────────────────────────────────
            // Normal `[S/n]`; degradación `[s/N]` con `confirmation_required`
            // sin terminal (`confirm.rs` sin cambios).
            //
            // La confirmación vive en el handler, así que la cesión de línea es
            // del handler: la línea se cede antes del prompt y se repinta al
            // retomar, para que el prompt no quede pegado a la fase.
            let summary =
                compose_update_summary(&receipt, &program_dir, target, &resolution, channel);
            let kind = if resolution.destructive {
                lifecycle::confirm::Kind::Destructive
            } else {
                lifecycle::confirm::Kind::NonDestructive
            };
            let entries: Vec<lifecycle::confirm::PlanEntry> = if resolution.destructive {
                vec![lifecycle::confirm::PlanEntry::of(&program_dir)]
            } else {
                Vec::new()
            };
            let question = if resolution.destructive {
                format!(
                    "¿Instalar la versión {}, anterior a la instalada?",
                    resolution.target
                )
            } else {
                format!("¿Actualizar a la versión {}?", resolution.target)
            };
            // Recorrido de una fase con N fijo: se mira el daemon antes de
            // declarar, y la etapa de parada solo existe si hay uno activo.
            let daemon_active = lifecycle::daemon_stop::is_active(
                &roots.data_dir,
                &lifecycle::daemon_stop::default_addr(),
                &ProductProcesses,
            )
            .await;
            let mut stages = vec![&stage::DOWNLOADING, &stage::VERIFYING];
            if daemon_active {
                stages.push(&stage::STOPPING);
            }
            stages.push(&stage::REPLACING);
            avi_term::report::declare(Pipeline::new(vec![phase_spec(
                "update",
                "Actualización",
                stages,
            )]));
            // La pregunta queda fuera del reloj del comando y la cancelación la
            // pinta el cierre especial detrás del separador.
            let decision = {
                let stdin = std::io::stdin();
                let mut entry = stdin.lock();
                lifecycle::confirm::ask(
                    &lifecycle::confirm::Confirmation {
                        kind,
                        question: &question,
                        summary: &summary,
                        entries: &entries,
                        assume_yes: yes,
                        stdin_is_terminal: std::io::IsTerminal::is_terminal(&stdin),
                    },
                    &mut entry,
                    &mut std::io::stderr(),
                )
                .map_err(lifecycle_error_to_cli)?
            };
            if decision == lifecycle::confirm::Decision::Cancelled {
                progress.close();
                drop(lock);
                avi_term::line::special_closing(kind.cancelled_closing());
                if json_mode {
                    let mut body = compose_update_status_envelope(
                        "cancelled",
                        &receipt.version,
                        &resolution.target,
                        channel,
                    );
                    body["stages"] = json!([]);
                    emit_raw_json(body);
                }
                return Ok(Outcome::Done);
            }

            // ── Paso 7. Descarga, verificación y extracción ──────────────────
            // Ante cualquier fallo el staging se borra y la instalación queda
            // intacta.
            //
            // Una fase por paso: `downloading` rotula solo la descarga.
            let result = async {
                progress.phase_detail(
                    &stage::DOWNLOADING,
                    &format!("versión {}", resolution.target),
                );
                progress.tick();
                // La descarga y la verificación son esperas reales: el repintado
                // mantiene viva la fase mientras el trabajo ocurre.
                let staged = await_with_progress(
                    &progress,
                    lifecycle::update_fetch::fetch(&lifecycle::update_fetch::FetchRequest {
                        program_dir: program_dir.clone(),
                        target: target.to_string(),
                        version: resolution.target.clone(),
                    }),
                )
                .await
                .map_err(|e| lifecycle_error_to_cli(e.into()))?;
                progress.note(&format!("versión {}", resolution.target));
                progress.end_stage();

                progress.phase(&stage::VERIFYING);
                await_with_progress(
                    &progress,
                    lifecycle::update_fetch::verify_boot(
                        &staged.staging,
                        target,
                        &resolution.target,
                    ),
                )
                .await
                .map_err(|e| lifecycle_error_to_cli(e.into()))?;
                progress.end_stage();
                Ok(staged)
            }
            .await;
            let staged = match result {
                Ok(staged) => staged,
                Err(e) => {
                    progress.fail();
                    return Err(e);
                }
            };

            // ── Paso 8. Parar el daemon con el binario actual ────────────────
            // Si no se detiene, `daemon_stop_failed` sin tocar nada: la
            // instalación sigue intacta y el staging se retira.
            // La etapa solo existe si había un daemon activo; la parada se hace igual.
            if daemon_active {
                progress.phase(&stage::STOPPING);
            }
            let daemon = lifecycle::daemon_stop::stop_announcing(
                &roots.data_dir,
                &lifecycle::daemon_stop::default_addr(),
                &ProductProcesses,
                &|| progress.phase(&stage::DRAINING),
            )
            .await;
            if let Err(failure) = lifecycle::daemon_stop::require_stopped(&daemon) {
                progress.fail();
                avi_shared::best_effort(
                    std::fs::remove_dir_all(&staged.staging),
                    format_args!("no se pudo borrar el staging {}", staged.staging.display()),
                );
                return Err(lifecycle_error_to_cli(failure.into()));
            }
            if daemon_active {
                progress.end_stage();
            }
            if daemon.was_running {
                avi_term::line::warn(
                    "El daemon estaba en marcha y se detuvo; vuelve a iniciarlo con \
                     `ai-voice-interconnector daemon start`",
                );
            }

            // ── Paso 9. Traspaso al binario nuevo ────────────────────────────
            // Se suelta solo el bloqueo principal antes de lanzar: el `self install`
            // interno lo toma, y con él tomado el hijo vería `lifecycle_locked`. La
            // compuerta se retiene hasta que vuelve el traspaso, de modo que ningún
            // comando de uso se cuela entre la parada del daemon y el reemplazo; el
            // hijo, reconocido por `AVI_HANDOVER_PARENT_PID`, no la toma.
            lock.release_main();
            progress.phase(&stage::REPLACING);
            let section = lifecycle::manifest::target_section(target)
                .map_err(|e| lifecycle_error_to_cli(e.into()))?;
            // El hijo pinta sus etapas en vivo sobre la misma consola: la línea
            // viva del padre se cede y no se repinta mientras el hijo escribe.
            progress.yield_line();
            let handover = lifecycle::update::handover(&lifecycle::update::HandoverRequest {
                staging_exe: staged.staging.join(section.executable_path()),
                no_setup,
                no_modify_path: !receipt.path_integration.modify_path,
                force,
            })
            .await
            .map_err(lifecycle_error_to_cli)?;
            lifecycle::update::cleanup_staging(&staged.staging, &PlatformRemoval, &progress);
            // Sin reinicio automático del daemon: el resultado indica cómo
            // relanzarlo. `setup_failed` es éxito parcial con el mecanismo de
            // veredicto del brazo `Install`: `replacing` queda `✗` y el error
            // sale tras el cierre.
            let partial = matches!(
                &handover,
                lifecycle::update::HandoverOutcome::PartialSetupFailed { .. }
            );
            if partial {
                progress.fail_current();
                progress.close();
            } else {
                progress.finish(
                    &format!("Actualizado de {} a {}", receipt.version, resolution.target),
                    &[],
                );
            }

            // ── Resultado `anterior → nueva` ─────────────────────────────────
            if json_mode {
                let mut on = json!({
                    "status": "updated",
                    "reason": if partial { Value::String("setup_failed".to_string()) } else { Value::Null },
                    "previous_version": receipt.version,
                    "version": resolution.target,
                    "channel": channel.as_str(),
                });
                if let lifecycle::update::HandoverOutcome::PartialSetupFailed { cause } = &handover
                {
                    on["models_cause"] = json!({
                        "reason": cause.reason,
                        "message": cause.message,
                    });
                }
                emit_raw_json(on);
            }
            // El error de `setup_failed` lo escribe solo el padre, en los dos modos.
            if let lifecycle::update::HandoverOutcome::PartialSetupFailed { cause } = &handover {
                print_error_text(&CliError::new(
                    ExitCode::from_reason("setup_failed"),
                    "setup_failed",
                    lifecycle::update::partial_setup_message(cause),
                ));
            }
            if partial {
                Ok(Outcome::Verdict(
                    ExitCode::from_reason("setup_failed").code(),
                ))
            } else {
                Ok(Outcome::Done)
            }
        }
    }
}

/// `doctor`: compone el envelope a partir de la sección de ciclo de vida del motor y
/// devuelve el **veredicto** como código de salida, que es lo que permite el
/// contrato.
///
/// Un solo objeto en `stdout` **también cuando falla**: el veredicto va dentro, en
/// `checks` y `failed`, y la salida es 1. Devolver `Err` aquí haría que `main` adjuntara
/// detrás el objeto `error` y el envelope sería ilegible, que es el defecto que el
/// contrato prohíbe con «cada invocación emite exactamente un objeto JSON».
fn handle_doctor(json_mode: bool, repair: bool) -> Result<Outcome, CliError> {
    let exe = std::env::current_exe()
        .map_err(|e| CliError::new(ExitCode::Error, "doctor_failed", e.to_string()))?;
    let env = lifecycle::doctor::Env::resolve()
        .map_err(|e| CliError::new(ExitCode::Error, "doctor_failed", e.to_string()))?;
    // `--repair`: toma el bloqueo, ejecuta el barrido
    // existente —solo lo que el barrido recoge— y reevalúa el informe sobre
    // lo que quedó. Sin el flag, `doctor` solo informa.
    if repair {
        // La cabecera va antes de tomar el bloqueo.
        avi_term::line::context_with("Reparación de los restos pendientes", &[]);
        let lock = lifecycle::lock::acquire_exclusive(&env.roots.program_dir)
            .map_err(|e| lifecycle_error_to_cli(e.into()))?;
        // Única etapa del comando: no deja su línea y queda solo el cierre.
        let progress = PhaseProgress::new().single_stage();
        // Patrón de bloque externo: el cierre del indicador —que consume el
        // indicador— se hace fuera del trabajo que puede fallar.
        let repair_result = 'work: {
            progress.phase(&stage::REPAIRING);
            progress.tick();
            break 'work lifecycle::recovery::recover(env.roots.recovery_roots())
                .map_err(lifecycle_error_to_cli);
        };
        match repair_result {
            Ok(_) => {
                // El cierre va por stderr; las comprobaciones, por stdout.
                progress.finish("Reparación completada", &[]);
            }
            Err(e) => {
                progress.fail();
                drop(lock);
                return Err(e);
            }
        }
        drop(lock);
    }
    let report = lifecycle::doctor::report(&env, &exe, VERSION);
    #[cfg(feature = "native-stt")]
    let report = with_onnx_runtime_check(report);
    #[cfg(feature = "native-denoise")]
    let report = with_ffmpeg_check(report);
    let failed = report.is_failure();

    if json_mode {
        // El motor devuelve el reporte ya serializable y con las nueve claves del
        // contrato
        // más las del contrato: aquí solo se estampa la versión del envelope.
        let mut value = serde_json::to_value(&report)
            .map_err(|e| CliError::new(ExitCode::Error, "doctor_failed", e.to_string()))?;
        // Solo `--repair` lleva status: `doctor` a secas es una consulta.
        if repair {
            value["status"] = json!("repaired");
        }
        emit_raw_json(value);
    } else {
        // Todas las comprobaciones salen por stdout.
        avi_term::line::write_out_line(&doctor_checks_text(&report));
    }
    // El veredicto sale por stderr en los dos modos. El reporte ya está en
    // stdout: el error se escribe sin segundo documento, lleva la solución de
    // las comprobaciones fallidas y se sale por veredicto. Con `--repair` el
    // cierre de la reparación ya salió, así que un diagnóstico sin problemas no
    // escribe nada más.
    if failed {
        let error = CliError::new(
            ExitCode::Error,
            "doctor_failed",
            format!(
                "{}.",
                avi_term::fmt::count(
                    report.failed.len() as u64,
                    "comprobación falla",
                    "comprobaciones fallan"
                )
            ),
        );
        print_error_text_with(&error, Some(&doctor_solution(&report)));
    } else if !repair {
        avi_term::line::ok("Diagnóstico sin problemas.");
    }

    if failed {
        Ok(Outcome::Verdict(ExitCode::Error.code()))
    } else {
        Ok(Outcome::Done)
    }
}

/// Etiqueta en español de una comprobación de `doctor`. El identificador
/// interno solo sale en `--json`.
fn doctor_check_label(name: &str) -> &str {
    match name {
        "install_receipt" => "Recibo de instalación",
        "path_resolves" => "Comando en el PATH",
        "path_duplicates" => "PATH sin duplicados",
        "pending_artifacts" => "Restos pendientes",
        "models_provisioned" => "Modelos",
        "models_intact" => "Modelos íntegros",
        "onnx_runtime" => "ONNX Runtime",
        "ffmpeg" => "FFmpeg",
        other => other,
    }
}

/// Indicación de una comprobación fallida, con la orden concreta que la
/// resuelve, si la hay.
fn doctor_check_hint(name: &str) -> Option<&'static str> {
    match name {
        "models_provisioned" => Some("ejecuta `ai-voice-interconnector setup`"),
        "models_intact" => Some("ejecuta `ai-voice-interconnector setup --force-update`"),
        "pending_artifacts" => Some("ejecuta `ai-voice-interconnector doctor --repair`"),
        "ffmpeg" => Some("reinstala el paquete con el instalador de una línea"),
        _ => None,
    }
}

/// Solución del veredicto de `doctor`: las órdenes distintas de las
/// comprobaciones fallidas que tienen indicación, en el orden del informe y
/// unidas por «; », o la indicación genérica si ninguna la tiene.
fn doctor_solution(report: &lifecycle::doctor::Report) -> String {
    let mut hints: Vec<&str> = Vec::new();
    for check in report.checks.iter().filter(|check| !check.ok) {
        if let Some(hint) = doctor_check_hint(&check.name) {
            if !hints.contains(&hint) {
                hints.push(hint);
            }
        }
    }
    if hints.is_empty() {
        return "Revisa las comprobaciones marcadas con ✗ en el diagnóstico".to_string();
    }
    let joined = hints.join("; ");
    let mut chars = joined.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => joined,
    }
}

/// Texto de las comprobaciones de `doctor`: la cabecera y una línea por
/// comprobación, con la indicación al final de las que fallan.
fn doctor_checks_text(report: &lifecycle::doctor::Report) -> String {
    let mut lines = vec!["Diagnóstico:".to_string()];
    for check in &report.checks {
        let label = doctor_check_label(&check.name);
        if check.ok {
            lines.push(format!("  ✓ {label}: {}", check.detail));
        } else {
            let hint = doctor_check_hint(&check.name)
                .map(|hint| format!(" → {hint}"))
                .unwrap_or_default();
            lines.push(format!("  ✗ {label}: {}{hint}", check.detail));
        }
    }
    for path in &report.pending.unreadable {
        lines.push(format!("  No se puede listar {path}"));
    }
    lines.join("\n")
}

/// Añade al reporte de `doctor` la comprobación `onnx_runtime`: carga la
/// librería de ONNX Runtime que trae el bundle (o la de `ORT_DYLIB_PATH`) y
/// falla con la ruta buscada si no carga.
#[cfg(feature = "native-stt")]
fn with_onnx_runtime_check(mut report: lifecycle::doctor::Report) -> lifecycle::doctor::Report {
    match avi_shared::onnx_runtime::ensure_onnx_runtime() {
        Ok(path) => report.push_check(
            "onnx_runtime",
            true,
            format!("ONNX Runtime cargada desde {}", path.display()),
        ),
        Err(e) => report.push_check("onnx_runtime", false, e.to_string()),
    }
    report
}

/// Añade al reporte de `doctor` la comprobación `ffmpeg`: localiza el FFmpeg
/// que trae el paquete junto al ejecutable y exige la versión mínima. Si pasa,
/// informa la línea de versión y la ruta; si falla, el motivo.
#[cfg(feature = "native-denoise")]
fn with_ffmpeg_check(mut report: lifecycle::doctor::Report) -> lifecycle::doctor::Report {
    let checked = denoise::ffmpeg_io::find_bundled_ffmpeg()
        .and_then(|path| denoise::ffmpeg_io::verify_ffmpeg(&path).map(|version| (version, path)));
    match checked {
        Ok((version, path)) => {
            report.push_check("ffmpeg", true, format!("{version} en {}", path.display()))
        }
        Err(e) => report.push_check("ffmpeg", false, e.to_string()),
    }
    report
}

/// Traduce un `reason` del motor a la variante de `ExitCode` que le corresponde.
///
/// El motor solo transporta el `reason`; el código sale de la tabla única
/// `ExitCode::from_reason`, y un `reason` sin variante propia cae en `ExitCode::Error`.
fn lifecycle_error_to_cli(err: anyhow::Error) -> CliError {
    match err.downcast_ref::<lifecycle::LifecycleError>() {
        Some(failure) => CliError::new(
            ExitCode::from_reason(failure.reason),
            failure.reason,
            failure.message.clone(),
        ),
        None => CliError::new(ExitCode::Error, "lifecycle_failed", err.to_string()),
    }
}

/// Control de procesos del producto, conectado al protocolo de parada del motor.
///
/// El motor trae el **protocolo** —`daemon.pid`, `POST /shutdown`, el árbol por PID, el
/// plazo global de 8 s— y entra por un rasgo el **control de procesos**, que vive aquí
/// porque arrastraría el árbol de `avi-daemon` y `avi-tts` al crate del motor. Es la
/// misma división que el motor documenta, y la guarda `pid != process::id()` que impide
/// que la parada mate al propio proceso está en ambos lados.
struct ProductProcesses;

impl lifecycle::daemon_stop::ProcessControl for ProductProcesses {
    fn pid_alive(&self, pid: u32) -> bool {
        daemon::pid_alive(pid)
    }

    fn kill_tree_by_pid(&self, pid: u32) -> bool {
        daemon::kill_tree_by_pid(pid)
    }

    fn resident_pid_alive(&self, pid: u32) -> bool {
        avi_tts::resident::resident_pid_alive(pid)
    }

    fn kill_tree_resident_by_pid(&self, pid: u32) -> bool {
        avi_tts::resident::kill_tree_resident_by_pid(pid)
    }

    fn identity(&self, pid: u32) -> Option<avi_process::ProcessIdentity> {
        avi_process::process_identity(pid)
    }

    fn observe_identity(&self, pid: u32) -> avi_process::IdentityObservation {
        avi_process::observe_identity(pid)
    }
}

/// Mecanismo de borrado de plataforma del ciclo de vida, el único que hay.
///
/// En Unix es `remove_dir_all`. En Windows, si el ejecutable en uso retiene la ruta,
/// el borrado directo es imposible y se programa con el limpiador propio
/// (desacoplado si el anfitrión lo permite). El motor decide cuándo se borra ya y
/// cuándo se programa, tanto para la basura del ciclo (staging y aparcado) como para
/// el directorio de programa en uso, que cambia el desenlace a `removal_scheduled`.
struct PlatformRemoval;

impl lifecycle::removal::PathRemover for PlatformRemoval {
    fn remove_now(&self, path: &std::path::Path) -> anyhow::Result<()> {
        if !path.exists() {
            return Ok(());
        }
        std::fs::remove_dir_all(path)?;
        Ok(())
    }

    fn schedule(
        &self,
        path: &std::path::Path,
        wait: &avi_process::OwnerToken,
    ) -> anyhow::Result<avi_process::Scheduling> {
        // El borrado diferido es un mecanismo **de Windows**: allí el ejecutable en uso
        // impide el borrado directo. En Unix no hay tal impedimento y el motor ya habría
        // llamado a `remove_now`; llegar aquí sería un error del motor, no un caso que
        // tenga una implementación silenciosa.
        #[cfg(windows)]
        {
            avi_process::schedule_removal(path, wait)
        }
        #[cfg(not(windows))]
        {
            let _ = (path, wait);
            anyhow::bail!("el borrado diferido de rutas del ciclo es de Windows")
        }
    }
}

impl lifecycle::uninstall::ProgramDirRemover for PlatformRemoval {
    fn exe_lives_inside(&self, program_dir: &std::path::Path) -> anyhow::Result<bool> {
        // La impedancia que justifica el borrado diferido es **de Windows**: allí el
        // ejecutable en uso impide borrar su directorio. En Unix no la hay —el proceso
        // sigue vivo desde el inodo desenlazado—, así que responder `true` llevaría al
        // motor a `schedule`, que en Unix no tiene implementación, y `self uninstall`
        // invocado desde la propia instalación nunca borraría el directorio de
        // programa.
        #[cfg(not(windows))]
        {
            let _ = program_dir;
            Ok(false)
        }
        #[cfg(windows)]
        {
            let exe = std::env::current_exe()
                .and_then(|exe| exe.canonicalize())
                .map_err(|e| {
                    anyhow::anyhow!("no se pudo resolver la ruta del ejecutable en uso: {e}")
                })?;
            let dir = program_dir.canonicalize().map_err(|e| {
                anyhow::anyhow!(
                    "no se pudo resolver la ruta del directorio de programa '{}': {e}",
                    program_dir.display()
                )
            })?;
            Ok(exe.starts_with(dir))
        }
    }
}
// ─── Helpers ─────────────────────────────────────────────────────────

fn require_model_provisioned() -> Result<(), CliError> {
    let model_store = open_model_store()?;
    if !model_store.is_provisioned(avi_shared::paths::CLONING_MODEL) {
        return Err(CliError::new(
            ExitCode::ModelMissing,
            "model_missing",
            "Falta el modelo de síntesis.",
        ));
    }
    Ok(())
}

/// Traduce un fallo de arranque del daemon a código de salida y `reason`. Es el
/// único punto de traducción, compartido por `start`, `restart` y `serve`, para
/// que la misma causa dé el mismo código en los tres: conflicto de puerto (6),
/// recurso inexistente (3), modelo ausente (4) o fallo de arranque no clasificado
/// (1, `startup_failed`, cuya pista lleva a `doctor`: es lo que produce, por
/// ejemplo, un modelo corrupto que no carga).
fn startup_error_to_cli(err: &daemon::StartupError) -> CliError {
    let reason = match err {
        daemon::StartupError::PortInUse { .. } => "port_in_use",
        daemon::StartupError::WarmVoiceMissing { .. } => "voice_not_found",
        daemon::StartupError::ModelMissing { .. } => "model_missing",
        daemon::StartupError::Failed { .. } => "startup_failed",
    };
    CliError::new(ExitCode::from_reason(reason), reason, err.to_string())
}

/// Raíz de datos vigente, donde vive el pidfile del daemon.
///
/// Va por el motor porque el pidfile es **su** esquema: `daemon_stop` lo escribe, lo
/// lee y lo borra, y las lecturas tolerantes que este binario usaba eran una segunda
/// implementación del mismo formato.
fn effective_data_dir() -> Result<PathBuf, CliError> {
    lifecycle::data_dir().map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))
}

/// Ruta del fichero ready de esta instancia: absoluta bajo el
/// `data_dir` vigente, de modo que cada sandbox (`AVI_DATA_DIR`) posee el
/// suyo sin depender de la unidad del proceso ni de `%TEMP%`.
fn ready_file_path() -> Result<PathBuf, CliError> {
    Ok(effective_data_dir()?.join(avi_process::registry::READY_FILE))
}

/// Lanza el daemon en segundo plano y espera el resultado de su arranque. Es la
/// única secuencia de lanzamiento, compartida por `start` y `restart`, y
/// termina siempre en uno de tres resultados:
/// - listo: el hijo publicó su dirección real y `/health` responde → su PID y el
///   estado del motor (`EngineWarm`);
/// - fallo tipado: el hijo publicó un registro de fallo → el código de su causa
///   (`startup_error_to_cli`);
/// - muerte: el hijo terminó sin registro → exit 1 `daemon_error` con su estado
///   de salida.
///
/// Un hijo vivo que no publica antes de `deadline`, o que publica y no responde
/// a `/health` dentro de `DAEMON_HEALTH_DEADLINE` (con al menos una sonda,
/// aunque la publicación haya agotado `deadline`), sale con exit 5
/// `daemon_unreachable`. Cada arranque crea un log
/// `daemon_<pid>_<ms>.log` con stdout y stderr del hijo, renombrado acto seguido
/// con el PID del hijo (el del lanzador solo sirve para crearlo), de modo que el
/// nombre identifica al proceso que escribe y la poda puede conservarlo mientras
/// siga vivo. Todo error posterior
/// al lanzamiento cita su ruta sin cambiar `reason` ni el código. Ante cualquier fallo no
/// deja nada vivo: mata el árbol del hijo si sigue vivo, lo recolecta y borra
/// `daemon.ready`. No escribe el pidfile: lo escribe el propio daemon antes de
/// publicar `daemon.ready`.
///
/// Abre la etapa de inicio al entrar y la de calentamiento tras el `/health`
/// correcto, de modo que cada una dura lo que dura su trabajo. Si la espera del
/// calentamiento vence o falla, la marca como omitida, lo avisa con `⚠` y
/// devuelve el estado.
async fn launch_daemon(
    auto_restart: bool,
    max_retries: u32,
    warm_voice: &str,
    deadline: std::time::Duration,
    progress: Option<&PhaseProgress>,
) -> Result<(u32, EngineWarm), CliError> {
    let start = std::time::Instant::now();
    if let Some(progress) = progress {
        progress.phase(&stage::STARTING);
    }
    avi_shared::diag_trace::mark("launch_daemon.enter");
    // El hijo publica su registro en el fichero ready de la instancia (ruta
    // absoluta bajo el `data_dir` vigente).
    let ready_path = ready_file_path()?;
    if let Some(parent) = ready_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            CliError::new(
                ExitCode::Error,
                "daemon_error",
                format!("No se pudo crear el dir del fichero ready: {}", e),
            )
        })?;
    }
    // Invalidar la señal previa: el fichero es determinista por instancia y
    // un contenido obsoleto se leería como resultado de este arranque.
    match std::fs::remove_file(&ready_path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(CliError::new(
                ExitCode::Error,
                "daemon_error",
                format!(
                    "No se pudo retirar el fichero ready previo '{}': {}",
                    ready_path.display(),
                    e
                ),
            ))
        }
    }
    avi_shared::diag_trace::mark("launch_daemon.ready_path_prepared");
    let logs_dir = avi_shared::paths::logs_dir()
        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?;
    let launcher_token = avi_process::current_owner_token()
        .map_err(|e| CliError::new(ExitCode::Error, "io_error", e.to_string()))?;
    let (log_path, log_file) = avi_shared::logs::create_log(
        &logs_dir,
        daemon::DAEMON_LOG_FAMILY,
        &launcher_token,
        &avi_process::classify_owner,
    )
    .map_err(|e| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            format!("No se pudo crear el log del daemon: {}", e),
        )
    })?;
    avi_shared::diag_trace::mark("launch_daemon.log_created");
    let mut child = match daemon::spawn_background(
        auto_restart,
        max_retries,
        warm_voice,
        Some(&ready_path),
        log_file,
    ) {
        Ok(child) => child,
        Err(e) => {
            return Err(CliError::new(
                ExitCode::Error,
                "daemon_error",
                format!(
                    "No se pudo lanzar el daemon: {}\nLog del daemon: {}",
                    e,
                    log_path.display()
                ),
            ))
        }
    };
    let pid = child.id();
    avi_shared::diag_trace::mark("launch_daemon.child_spawned");
    // El log nació con el token del lanzador porque su handle se entrega al
    // spawn; ya conocido el hijo, el nombre pasa a identificar al proceso que
    // escribe, y la poda puede reconocer por su token el log de un daemon vivo.
    let renamed = match avi_process::owner_token_of(pid) {
        Ok(child_token) => avi_shared::logs::rename_log_to_owner(
            &log_path,
            daemon::DAEMON_LOG_FAMILY,
            &child_token,
        )
        .map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let log_path = match renamed {
        Ok(renamed) => renamed,
        Err(e) => {
            let err = CliError::new(
                ExitCode::Error,
                "io_error",
                format!(
                    "No se pudo renombrar el log del daemon '{}' con la identidad del proceso {}: {}",
                    log_path.display(),
                    pid,
                    e
                ),
            );
            abort_launch(&mut child, &ready_path).await;
            return Err(err);
        }
    };
    avi_shared::diag_trace::mark("launch_daemon.log_renamed");
    let with_log = |mut e: CliError| {
        e.message = format!("{}\nLog del daemon: {}", e.message, log_path.display());
        e
    };
    // PID hijo en memoria desde el spawn para que el handler Ctrl+C lo
    // reclame aunque aún no haya pidfile (ventana spawn → espera → write).
    IN_MEMORY_PID.store(pid, std::sync::atomic::Ordering::Relaxed);

    let addr = loop {
        match daemon::read_ready_signal(&ready_path) {
            Some(daemon::ReadySignal::Ready { addr, .. }) => {
                avi_shared::diag_trace::mark("launch_daemon.ready_signal_read");
                break addr;
            }
            Some(daemon::ReadySignal::Failed(e)) => {
                avi_shared::diag_trace::mark("launch_daemon.failed_signal_read");
                abort_launch(&mut child, &ready_path).await;
                return Err(with_log(startup_error_to_cli(&e)));
            }
            None => {}
        }
        if let Ok(Some(status)) = child.try_wait() {
            // El hijo pudo publicar su fallo justo antes de morir.
            if let Some(daemon::ReadySignal::Failed(e)) = daemon::read_ready_signal(&ready_path) {
                avi_shared::diag_trace::mark("launch_daemon.failed_signal_read_after_child_exit");
                abort_launch(&mut child, &ready_path).await;
                return Err(with_log(startup_error_to_cli(&e)));
            }
            avi_shared::diag_trace::mark("launch_daemon.child_exited_without_signal");
            abort_launch(&mut child, &ready_path).await;
            return Err(with_log(CliError::new(
                ExitCode::Error,
                "daemon_error",
                format!("el daemon terminó durante el arranque ({}).", status),
            )));
        }
        if start.elapsed() >= deadline {
            avi_shared::diag_trace::mark("launch_daemon.ready_deadline_expired");
            abort_launch(&mut child, &ready_path).await;
            return Err(with_log(CliError::new(
                ExitCode::DaemonUnreachable,
                "daemon_unreachable",
                format!(
                    "el daemon (pid {}) no publicó su dirección tras {:?}.",
                    pid, deadline
                ),
            )));
        }
        tokio::time::sleep(DAEMON_POLL_INTERVAL).await;
        if let Some(progress) = progress {
            progress.tick();
        }
    };

    avi_shared::diag_trace::mark("launch_daemon.health_probe_begin");
    if let Err(e) = await_daemon_ready(
        &addr,
        DAEMON_HEALTH_DEADLINE,
        DAEMON_POLL_INTERVAL,
        progress,
    )
    .await
    {
        avi_shared::diag_trace::mark("launch_daemon.health_probe_failed");
        abort_launch(&mut child, &ready_path).await;
        return Err(with_log(CliError::new(
            ExitCode::DaemonUnreachable,
            "daemon_unreachable",
            format!("el daemon publicó {} pero {}.", addr, e),
        )));
    }
    avi_shared::diag_trace::mark("launch_daemon.health_probe_ok");
    // Recién ahora empieza el calentamiento: el proceso ya publicó y responde.
    if let Some(progress) = progress {
        progress.phase(&stage::WARMING);
    }
    // El arranque no termina hasta que `/health` informa el motor como
    // `warm`, la misma condición con la que `daemon status` dice «motor
    // listo»: que el daemon responda solo significa que sirve.
    let client = daemon_client()?;
    let warm = match await_engine_warm(
        &client,
        &addr,
        DAEMON_READY_DEADLINE,
        DAEMON_POLL_INTERVAL,
        progress,
    )
    .await
    {
        Ok(true) => EngineWarm::Ready,
        // El calentamiento fallido no derriba el daemon (la primera petición
        // paga el arranque en frío), pero la etapa no puede decir «Motor
        // calentado».
        Ok(false) => EngineWarm::Failed,
        Err(_) => {
            // El daemon ya sirve y acota su propio calentamiento, que acaba en
            // `warm` o `warm_failed`; en un equipo lento puede pasar del plazo
            // de esta espera. No se derriba un daemon sano por eso.
            avi_shared::diag_trace::mark("launch_daemon.warm_deadline_expired");
            EngineWarm::StillWarming
        }
    };
    record_warmup_outcome(progress, &warm);
    Ok((pid, warm))
}

/// Anota el desenlace del calentamiento. Con el motor listo no hay nada que
/// anotar: la etapa se cierra sola. Si falló o venció la espera, la etapa
/// `warming` queda omitida con su motivo y el aviso sale como `⚠` debajo
/// de ella, igual con y sin `--json`.
fn record_warmup_outcome(progress: Option<&PhaseProgress>, warm: &EngineWarm) {
    let (reason, warning) = match warm {
        EngineWarm::Ready => return,
        EngineWarm::StillWarming => (
            "sigue calentándose",
            "El daemon está en marcha, pero el motor sigue calentándose; `ai-voice-interconnector daemon status` dirá cuándo está listo.",
        ),
        EngineWarm::Failed => (
            "falló el calentamiento",
            "El daemon está en marcha, pero falló el calentamiento del motor; consulta `ai-voice-interconnector daemon status`.",
        ),
    };
    if let Some(progress) = progress {
        progress.discard_stage();
        progress.skip(&stage::WARMING, reason);
    }
    avi_term::line::warn(warning);
}

/// Estado del motor cuando el daemon ya sirve.
enum EngineWarm {
    /// `/health` informó el motor como `warm`.
    Ready,
    /// La espera del calentamiento venció con el motor aún calentándose.
    StillWarming,
    /// El calentamiento terminó en `warm_failed`.
    Failed,
}

/// Línea de cierre de `daemon start` y `daemon restart`: la acción y los extras
/// según el estado del motor. Con el motor listo la acción es `action_ready`;
/// si la espera venció o el calentamiento falló, `action_running`. El aviso del
/// motor no se repite aquí: ya salió como `⚠` bajo `warming`.
fn daemon_launch_closing(
    action_ready: &str,
    action_running: &str,
    pid: u32,
    warm: &EngineWarm,
) -> (String, Vec<String>) {
    let action = match warm {
        EngineWarm::Ready => action_ready,
        EngineWarm::StillWarming | EngineWarm::Failed => action_running,
    };
    (action.to_string(), vec![format!("pid {pid}")])
}

/// Limpieza de un arranque fallido: si el hijo sigue vivo, mata su árbol y lo
/// recolecta (hasta `DAEMON_LAUNCH_CLEANUP_DEADLINE`); después borra el fichero
/// ready y olvida el PID en memoria. Mientras el hijo no se recolecta su PID no
/// puede reutilizarse, así que el kill por PID no alcanza a un proceso ajeno;
/// si ya había terminado no se mata nada (en el arranque aún no existe el
/// residente TTS, que solo lanza el warmup posterior a estar listo).
async fn abort_launch(child: &mut avi_process::RestrictedChild, ready_path: &std::path::Path) {
    avi_shared::diag_trace::mark("abort_launch.enter");
    if let Ok(None) = child.try_wait() {
        avi_shared::diag_trace::mark("abort_launch.killing_child_tree");
        daemon::kill_tree_by_pid(child.id());
        let start = std::time::Instant::now();
        while start.elapsed() < DAEMON_LAUNCH_CLEANUP_DEADLINE {
            if !matches!(child.try_wait(), Ok(None)) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    }
    if let Err(e) = std::fs::remove_file(ready_path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            avi_term::line::warn(format!(
                "No se pudo retirar el fichero ready '{}': {}",
                ready_path.display(),
                e
            ));
        }
    }
    IN_MEMORY_PID.store(0, std::sync::atomic::Ordering::Relaxed);
    avi_shared::diag_trace::mark("abort_launch.done");
}

/// Sondeo acotado de `/health` tras la publicación de la dirección: con el
/// warmup en segundo plano, «alcanzable = listo». Hace siempre al menos una
/// sonda, aunque `deadline` sea 0, y después agota `deadline` por reloj de
/// pared con cadencia `interval`.
async fn await_daemon_ready(
    addr: &str,
    deadline: std::time::Duration,
    interval: std::time::Duration,
    progress: Option<&PhaseProgress>,
) -> anyhow::Result<()> {
    let start = std::time::Instant::now();
    loop {
        if lifecycle::daemon_stop::probe(addr).await {
            return Ok(());
        }
        if start.elapsed() >= deadline {
            break;
        }
        tokio::time::sleep(interval).await;
        if let Some(progress) = progress {
            progress.tick();
        }
    }
    anyhow::bail!(
        "El daemon no respondió a /health tras {:?}",
        start.elapsed()
    )
}

/// Etiqueta `warm` que informa `GET /health`, o `None` si el daemon no
/// responde o no la trae. Es la misma que `daemon status` traduce a «motor
/// listo» o «motor calentándose».
async fn fetch_warm_label(client: &reqwest::Client, addr: &str) -> Option<String> {
    let resp = tokio::time::timeout(
        std::time::Duration::from_millis(500),
        client.get(format!("http://{}/health", addr)).send(),
    )
    .await
    .ok()?
    .ok()?;
    let body: Value =
        tokio::time::timeout(std::time::Duration::from_millis(800), resp.json::<Value>())
            .await
            .ok()?
            .ok()?;
    body.get("warm")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

/// Espera, repintando la etapa, a que `/health` informe el motor como `warm`
/// (el «motor listo» de `daemon status`). Devuelve `true` con `warm` y `false`
/// con `warm_failed`, que ya no cambiará; agotar `deadline` por reloj de pared
/// es un error. Hace siempre al menos una consulta.
async fn await_engine_warm(
    client: &reqwest::Client,
    addr: &str,
    deadline: std::time::Duration,
    interval: std::time::Duration,
    progress: Option<&PhaseProgress>,
) -> anyhow::Result<bool> {
    let start = std::time::Instant::now();
    loop {
        match fetch_warm_label(client, addr).await.as_deref() {
            Some("warm") => return Ok(true),
            Some("warm_failed") => return Ok(false),
            _ => {}
        }
        if start.elapsed() >= deadline {
            break;
        }
        tokio::time::sleep(interval).await;
        if let Some(progress) = progress {
            progress.tick();
        }
    }
    anyhow::bail!("El motor no terminó de calentar tras {:?}", start.elapsed())
}

/// Construye el cuerpo JSON de `daemon status`. Función pura (testeable sin daemon):
/// `running` solo con un daemon propio en servicio, con su `pid` y con `engine`,
/// `warm` y `warm_error` copiados de `/health`; en otro caso `stopped`, con
/// `degraded` cuando quedan restos que `daemon start` reclamará. Vía libre es
/// solo `stopped`, como la fixture. El `schema_version` lo añade `emit_raw_json`.
fn status_body(state: lifecycle::daemon_stop::DaemonState, health: Option<&Value>) -> Value {
    use lifecycle::daemon_stop::DaemonState;
    match state {
        DaemonState::Running { pid } => {
            let mut body = json!({ "daemon": "running", "pid": pid });
            for key in ["engine", "warm", "warm_error"] {
                if let Some(value) = health.and_then(|h| h.get(key)).filter(|v| v.is_string()) {
                    body[key] = value.clone();
                }
            }
            body
        }
        DaemonState::Degraded(degradation) => {
            json!({ "daemon": "stopped", "degraded": degradation.code() })
        }
        DaemonState::Stopped => json!({ "daemon": "stopped" }),
    }
}

/// Descripción en español del estado del motor que informa `/health`; un valor
/// que no es de contrato se muestra como desconocido. El identificador del
/// motor solo sale en `--json`.
fn warm_description(label: &str) -> &'static str {
    match label {
        "warming" => "motor calentándose",
        "warm" => "motor listo",
        "warm_failed" => "falló el calentamiento del motor",
        _ => "estado del motor desconocido",
    }
}

/// Línea de texto de `daemon status`, con los mismos casos que [`status_body`].
/// `addr` es la dirección `host:puerto` del daemon, de la que sale el puerto.
fn status_line(
    state: lifecycle::daemon_stop::DaemonState,
    health: Option<&Value>,
    addr: &str,
) -> String {
    use lifecycle::daemon_stop::DaemonState;
    let port = addr.rsplit(':').next().unwrap_or(addr);
    let warm = health
        .and_then(|h| h.get("warm"))
        .and_then(Value::as_str)
        .unwrap_or("");
    match state {
        DaemonState::Running { pid } => format!(
            "Daemon: en marcha (pid {pid}, puerto {port}, {}).",
            warm_description(warm)
        ),
        DaemonState::Degraded(degradation) => {
            format!(
                "Daemon: detenido, con restos que retirará `daemon start`: {}.",
                degradation.describe()
            )
        }
        DaemonState::Stopped => "Daemon: detenido.".to_string(),
    }
}

// ─── Cliente HTTP async del daemon ────────────────────────────────────────

/// Cliente `reqwest` hacia el daemon (HTTP, sin TLS: basta para
/// localhost). La dirección destino la resuelve cada llamada el protocolo
/// (`daemon_stop::resolve_client_addr`). Solo sirve a las peticiones de trabajo
/// y al cuerpo de `daemon status`; la sonda de vida es `daemon_stop::probe`. El
/// timeout de conexión breve acota el `daemon_unreachable` de una petición
/// forzada al daemon (`--daemon`) cuando no está en ejecución.
fn daemon_client() -> Result<reqwest::Client, CliError> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_millis(500))
        .timeout(avi_core::REQUEST_FAILSAFE)
        .build()
        .map_err(|e| {
            CliError::new(
                ExitCode::Error,
                "startup_failed",
                format!("no se pudo construir el cliente HTTP del daemon: {e}"),
            )
        })
}

/// Intervalo con el que el indicador se repinta durante una espera.
///
/// Es la cadencia con la que la fase actualizada llega a verse en la terminal:
/// un intervalo largo haría que el tiempo parezca congelado entre repintados
/// si no hay hilo de repintado, y uno corto gastaría la CPU en pintar sin que
/// nadie lo note. Durante el trabajo bloqueante un hilo auxiliar repinta con
/// la misma cadencia mediante `PhaseProgress::while_running`.
const PROGRESS_REPAINT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// Algo que puede repintar la fase mientras se espera.
///
/// El indicador de progreso es la implementación real; la prueba usa un doble
/// que cuenta los repintados. El rasgo va aparte para que la prueba pueda
/// observar **cuántas veces** se repintó, que es lo que hace el indicador.
trait ProgressTicker {
    /// Repinta la fase actual con el tiempo transcurrido actualizado.
    fn repaint(&self);
}

impl ProgressTicker for PhaseProgress {
    fn repaint(&self) {
        self.tick();
    }
}

/// Espera a un futuro reponiendo el indicador mientras no termina.
///
/// Es la forma de que una fase parezca viva durante un trabajo que no emite
/// nada: el indicador se repinta con su propio reloj, de modo que el tiempo
/// que muestra avanza de verdad.
///
/// El futuro se evalúa primero y el repintado se hace **entre** intentos, no
/// durante: así el indicador no hace falta tenerlo prestado de forma mutable
/// a través del `await`, y el repintado usa `tick`, que solo consulta el
/// estado.
///
/// En modo no-TTY el repintado no abre línea nueva: el racionado del
/// indicador lo impide, de modo que la actividad repetida dentro de la misma
/// fase no inunda el log.
///
/// El resultado del futuro se devuelve tal cual, con su error.
async fn await_with_progress<P, F, T>(progress: &P, future: F) -> T
where
    P: ProgressTicker + ?Sized,
    F: std::future::Future<Output = T>,
{
    await_with_progress_every(progress, PROGRESS_REPAINT_INTERVAL, future).await
}

/// Igual que [`await_with_progress`], pero con el intervalo del repintado
/// elegido por quien llama.
///
/// Existe para que una prueba pueda usar un intervalo corto y determinista
/// sin cambiar el del producto.
async fn await_with_progress_every<P, F, T>(
    progress: &P,
    interval: std::time::Duration,
    future: F,
) -> T
where
    P: ProgressTicker + ?Sized,
    F: std::future::Future<Output = T>,
{
    let mut future = Box::pin(future);
    loop {
        match tokio::time::timeout(interval, &mut future).await {
            Ok(value) => return value,
            Err(_elapsed) => progress.repaint(),
        }
    }
}

/// Probe de vida sobre la dirección descubierta (pidfile o, sin él, la dirección
/// por defecto del protocolo); `false` habilita el fallback Auto→local.
async fn daemon_active() -> Result<bool, CliError> {
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    Ok(lifecycle::daemon_stop::probe(&client_addr).await)
}

/// Decide si una acción delegable se despacha al daemon:
/// ForceDaemon → siempre (el POST fallará con DaemonUnreachable si no corre);
/// Auto → solo si el daemon responde; ForceDirect → nunca.
async fn route_to_daemon(mode: DaemonMode) -> Result<bool, CliError> {
    match mode {
        DaemonMode::ForceDaemon => Ok(true),
        DaemonMode::ForceDirect => Ok(false),
        DaemonMode::Auto => daemon_active().await,
    }
}

/// Error de un `result` cuyas marcas por palabra incumplen el contrato del daemon.
fn words_protocol_error(message: &str) -> CliError {
    CliError::new(ExitCode::Error, "daemon_error", message)
}

/// POST /transcribe al daemon: codifica PCM i16 LE 16 kHz mono a base64, consume
/// el stream NDJSON (`started` → limpieza opcional → `transcribe` → `result`) y
/// devuelve el texto transcrito y, con `word_timestamps`, las marcas por palabra;
/// el handler emite el envelope local.
#[allow(clippy::too_many_arguments)]
async fn transcribe_via_daemon(
    client: &reqwest::Client,
    audio: Option<&str>,
    mic: bool,
    duration: Option<u64>,
    source_language: &str,
    denoise: bool,
    word_timestamps: bool,
    progress: &PhaseProgress,
) -> Result<avi_core::engine::TranscriptWithWords, CliError> {
    // El POST apunta a la dirección descubierta (fallback idéntico sin
    // pidfile).
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    let pcm = acquire_pcm_with_progress(
        progress,
        audio,
        mic,
        duration,
        avi_core::MAX_TRANSCRIBE_AUDIO_SECS,
        "El audio de la transcripción",
    )
    .await?;
    // Las etapas `denoising` y `transcribing` las abre el stream con sus
    // eventos; hasta el primero solo corre la etapa transitoria de arranque.
    progress.phase(&stage::STARTED);
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let mut payload =
        serde_json::json!({ "audio_b64": audio_b64, "source_language": source_language });
    if denoise {
        payload["denoise"] = serde_json::json!(true);
    }
    if word_timestamps {
        payload["word_timestamps"] = serde_json::json!(true);
    }
    // El envío espera solo las cabeceras (la respuesta 200 sale tras validar
    // barato); el trabajo se consume como stream con inactividad de 1500 ms y
    // el failsafe total hasta el evento final.
    let fut = client
        .post(format!("http://{}/transcribe", client_addr))
        .json(&payload)
        .send();
    let resp = tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        await_with_progress(progress, fut),
    )
    .await
    .map_err(|_| {
        CliError::new(
            ExitCode::DaemonUnreachable,
            "daemon_unreachable",
            format!("El daemon en {} no respondió a tiempo.", client_addr),
        )
    })?
    .map_err(|e| daemon_connect_error(&client_addr, &e))?;
    check_daemon_version(&resp)?;
    if !resp.status().is_success() {
        return Err(daemon_error_from_response(resp).await);
    }
    let val =
        consume_ndjson_stream(resp, StreamResult::Transcribe, progress, &mut RejectAudio).await?;
    let text = val["text"].as_str().ok_or_else(|| {
        CliError::new(
            ExitCode::TranscriptionFailed,
            "transcription_failed",
            "El daemon no devolvió 'text'.",
        )
    })?;
    let words = if word_timestamps {
        let items = val
            .get("words")
            .and_then(|value| value.as_array())
            .ok_or_else(|| {
                words_protocol_error("El daemon no devolvió marcas temporales por palabra.")
            })?;
        items
            .iter()
            .map(|item| {
                let word = item
                    .get("word")
                    .and_then(|value| value.as_str())
                    .ok_or_else(|| {
                        words_protocol_error("El daemon devolvió una palabra sin texto válido.")
                    })?;
                let start_sec = item
                    .get("start_sec")
                    .and_then(|value| value.as_f64())
                    .ok_or_else(|| {
                        words_protocol_error("El daemon devolvió una marca sin 'start_sec' válido.")
                    })?;
                let end_sec = item
                    .get("end_sec")
                    .and_then(|value| value.as_f64())
                    .ok_or_else(|| {
                        words_protocol_error("El daemon devolvió una marca sin 'end_sec' válido.")
                    })?;
                if !start_sec.is_finite()
                    || !end_sec.is_finite()
                    || start_sec < 0.0
                    || end_sec < start_sec
                {
                    return Err(words_protocol_error(
                        "El daemon devolvió una marca temporal inválida.",
                    ));
                }
                Ok(avi_core::engine::WordTimestamp {
                    word: word.to_string(),
                    start_sec,
                    end_sec,
                })
            })
            .collect::<Result<Vec<_>, CliError>>()?
    } else {
        Vec::new()
    };
    if word_timestamps && !text.trim().is_empty() && words.is_empty() {
        return Err(words_protocol_error(
            "El daemon devolvió texto sin marcas temporales por palabra.",
        ));
    }
    Ok(avi_core::engine::TranscriptWithWords {
        text: text.to_string(),
        words,
    })
}

async fn translate_via_daemon(
    client: &reqwest::Client,
    text: &str,
    source_language: &str,
    target_language: &str,
    progress: &PhaseProgress,
) -> Result<(String, String, String), CliError> {
    let payload = serde_json::json!({
        "text": text,
        "source_language": source_language,
        "target_language": target_language,
    });
    // El POST apunta a la dirección descubierta.
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    let fut = client
        .post(format!("http://{}/translate", client_addr))
        .json(&payload)
        .send();
    // La espera se repinta con el indicador: `/translate` devuelve JSON plano
    // y no emite eventos, así que sin el repintado la fase se quedaría
    // con el mismo tiempo. `await_with_progress` repinta cada
    // `PROGRESS_REPAINT_INTERVAL` mientras la petición está pendiente. No hay
    // un tope total propio: la petición incluye la inferencia, cuya duración
    // crece con el texto, así que sigue el mismo criterio que `/transcribe`
    // (el timeout de conexión y el failsafe global del cliente del daemon).
    let resp = await_with_progress(progress, fut)
        .await
        .map_err(|e| daemon_connect_error(&client_addr, &e))?;
    check_daemon_version(&resp)?;
    if !resp.status().is_success() {
        return Err(daemon_error_from_response(resp).await);
    }
    let val: Value = resp.json().await.map_err(|e| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            format!("Respuesta del daemon no es JSON: {}", e),
        )
    })?;
    if let Some(err) = val.get("error").and_then(|v| v.as_str()) {
        let reason = val.get("reason").and_then(|v| v.as_str()).unwrap_or(err);
        let msg = val.get("message").and_then(|v| v.as_str()).unwrap_or(err);
        return Err(CliError::new(
            ExitCode::from_reason(reason),
            reason,
            msg.to_string(),
        ));
    }
    let translated = val["translated"].as_str().ok_or_else(|| {
        CliError::new(
            ExitCode::TranslationFailed,
            "translation_failed",
            "El daemon no devolvió 'translated'.",
        )
    })?;
    let source = val["source_language"].as_str().ok_or_else(|| {
        CliError::new(
            ExitCode::TranslationFailed,
            "translation_failed",
            "El daemon no devolvió 'source_language'.",
        )
    })?;
    let target = val["target_language"].as_str().ok_or_else(|| {
        CliError::new(
            ExitCode::TranslationFailed,
            "translation_failed",
            "El daemon no devolvió 'target_language'.",
        )
    })?;
    Ok((
        translated.to_string(),
        source.to_string(),
        target.to_string(),
    ))
}

/// Resultado de una síntesis por daemon: el texto realmente sintetizado (ya
/// traducido si los idiomas difieren) y los datos de la entrega del audio.
struct DaemonSynthesis {
    translated: String,
    stats: DeliveryStats,
}

/// POST /synthesize al daemon y consumo de su stream NDJSON: cada evento `audio`
/// va a `delivery` según llega, y el evento `result` aporta `translated`. El seed
/// opcional fija la toma; sin él el daemon usa el de producción. Si el stream falla
/// después de empezar a sonar, se corta la reproducción y se propaga el error.
// Cada argumento mapea 1:1 a un campo de la petición y el indicador es del llamador.
#[allow(clippy::too_many_arguments)]
async fn daemon_synthesize_streaming(
    progress: &PhaseProgress,
    client: &reqwest::Client,
    text: &str,
    voice: &str,
    source_language: &str,
    target_language: &str,
    temperature: Option<f32>,
    seed: Option<u64>,
    mut delivery: StreamDelivery,
) -> Result<DaemonSynthesis, CliError> {
    let mut payload = serde_json::json!({ "text": text, "voice": voice, "source_language": source_language, "target_language": target_language });
    if let Some(t) = temperature {
        payload["temperature"] = serde_json::json!(t);
    }
    if let Some(s) = seed {
        payload["seed"] = serde_json::json!(s);
    }
    // El POST apunta a la dirección descubierta.
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    progress.phase(&stage::STARTED);
    let streamed = async {
        let resp = await_with_progress(
            progress,
            client
                .post(format!("http://{}/synthesize", client_addr))
                .json(&payload)
                .send(),
        )
        .await
        .map_err(|e| daemon_connect_error(&client_addr, &e))?;
        check_daemon_version(&resp)?;
        if !resp.status().is_success() {
            return Err(daemon_error_from_response(resp).await);
        }
        consume_ndjson_stream(resp, StreamResult::Synthesize, progress, &mut delivery).await
    }
    .await;
    let val = match streamed {
        Ok(val) => val,
        Err(e) => {
            delivery.abort();
            return Err(e);
        }
    };
    let Some(translated) = val["translated"].as_str().map(str::to_string) else {
        delivery.abort();
        return Err(CliError::new(
            ExitCode::Error,
            "synthesis_failed",
            "El daemon devolvió result sin translated.",
        ));
    };
    Ok(DaemonSynthesis {
        translated,
        stats: delivery.finish(progress)?,
    })
}

/// Timeout de inactividad entre eventos de un stream NDJSON: 1500 ms.
/// No acota la inferencia total: solo dispara si el daemon deja de emitir
/// (bucle atascado), nunca por inferencia sana (el servidor emite latidos cada
/// ~500 ms).
const STREAM_INACTIVITY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(1500);
/// Deadline total failsafe del consumo de un stream (paridad con `daemon_client`):
/// red de seguridad documentada, no presupuesto.
const STREAM_TOTAL_DEADLINE: std::time::Duration = avi_core::REQUEST_FAILSAFE;

/// Ruta esperada por el consumidor NDJSON; cada llamador extrae su dato del
/// evento final sin alterar la forma contractual de las otras rutas.
#[derive(Clone, Copy)]
enum StreamResult {
    Synthesize,
    Clone,
    Dub,
    Transcribe,
}

impl StreamResult {
    fn stage(self) -> &'static str {
        match self {
            Self::Synthesize => "synthesize",
            Self::Clone => "clone",
            Self::Dub => "dub",
            Self::Transcribe => "transcribe",
        }
    }
}

/// Espera el siguiente fragmento del stream hasta `wait` como máximo,
/// repintando el indicador cada `PROGRESS_REPAINT_INTERVAL` mientras no llega.
/// Devuelve `None` si agotó `wait` sin fragmento; el plazo total es el mismo
/// que con una sola espera. En cada repintado llama también a `on_repaint`, para
/// que quien consume refleje la reproducción sin esperar al siguiente evento.
async fn next_chunk_repainting<P: ProgressTicker + ?Sized>(
    resp: &mut reqwest::Response,
    wait: std::time::Duration,
    progress: &P,
    on_repaint: &mut dyn FnMut(),
) -> Option<Result<Option<String>, reqwest::Error>> {
    let end = tokio::time::Instant::now() + wait;
    loop {
        let left = end.checked_duration_since(tokio::time::Instant::now())?;
        let slice = std::cmp::min(PROGRESS_REPAINT_INTERVAL, left);
        if let Ok(result) = tokio::time::timeout(slice, resp.chunk()).await {
            return Some(
                result.map(|chunk| chunk.map(|bytes| String::from_utf8_lossy(&bytes).into_owned())),
            );
        }
        progress.repaint();
        on_repaint();
    }
}

/// Consume un stream NDJSON del daemon (`started` → latidos → eventos `audio` →
/// `result`/`error`) con timeout de inactividad + failsafe total. Cada evento
/// `audio` (PCM de 16 bits, 24 kHz, mono, en base64) va a `audio` según llega, y la
/// etapa visible pasa a la de reproducción en cuanto suena la primera muestra.
/// Retorna el evento final `result`; el evento `error` se mapea a `CliError` con la
/// tabla única.
/// Sin `result` (stream truncado, NDJSON inválido, inactividad o failsafe) el
/// fallo es ruidoso: nunca se reemite un éxito parcial.
async fn consume_ndjson_stream(
    mut resp: reqwest::Response,
    expected: StreamResult,
    progress: &PhaseProgress,
    audio: &mut dyn AudioReceiver,
) -> Result<Value, CliError> {
    let deadline = tokio::time::Instant::now() + STREAM_TOTAL_DEADLINE;
    let command_stage = expected.stage();
    let mut rest = String::new();
    // Los diagnósticos nombran la dirección descubierta.
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    loop {
        let Some(remaining) = deadline.checked_duration_since(tokio::time::Instant::now()) else {
            return Err(CliError::new(
                ExitCode::DaemonUnreachable,
                "daemon_unreachable",
                format!(
                    "El daemon en {} no terminó la operación {} en el límite total de {} s.",
                    client_addr,
                    command_stage,
                    STREAM_TOTAL_DEADLINE.as_secs()
                ),
            ));
        };
        let wait = std::cmp::min(STREAM_INACTIVITY_TIMEOUT, remaining);
        let chunk =
            next_chunk_repainting(&mut resp, wait, progress, &mut || audio.observe(progress))
                .await
                .ok_or_else(|| {
                    CliError::new(
                        ExitCode::DaemonUnreachable,
                        "daemon_unreachable",
                        format!(
                            "El daemon en {} dejó de enviar eventos durante la operación {}.",
                            client_addr, command_stage
                        ),
                    )
                })?
                .map_err(|e| daemon_connect_error(&client_addr, &e))?;
        // Un fragmento recién llegado (latido o evento) también repinta: el
        // contador no debe esperar al siguiente fragmento para avanzar.
        progress.tick();
        let bytes = match chunk {
            Some(b) => b,
            None => {
                // Fin de stream: procesar el resto acumulado (línea sin `\n`
                // final) y exigir el evento final.
                let line = std::mem::take(&mut rest);
                if !line.trim().is_empty() {
                    if let Some(v) = process_stream_line(&line)? {
                        audio.synthesis_finished(progress);
                        return Ok(v);
                    }
                }
                return Err(CliError::new(
                    ExitCode::Error,
                    "daemon_error",
                    format!(
                        "El stream del daemon terminó sin evento final en {}.",
                        command_stage
                    ),
                ));
            }
        };
        rest.push_str(&bytes);
        while let Some(pos) = rest.find('\n') {
            let line: String = rest.drain(..=pos).collect();
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            // Se analiza una sola vez: emite progreso intermedio y clasifica
            // result/error con la misma lógica de process_stream_line,
            // que permanece pura y conserva su prueba.
            let ev: Value = serde_json::from_str(trimmed).map_err(|e| {
                CliError::new(
                    ExitCode::Error,
                    "daemon_error",
                    format!("NDJSON inválido del daemon: {}", e),
                )
            })?;
            // Presentación: el primer evento de la síntesis, sea espera o
            // trabajo, abre la etapa `synthesizing`, cuyo reloj es el del primer
            // audio: la espera cuenta. Una vez que suena, los latidos de la
            // síntesis no cambian la etapa visible: la reproducción corre en
            // paralelo.
            if let Some((event_stage, detail)) = stream_event_phase(&ev) {
                if !(audio.started() && event_stage.label == stage::SYNTHESIZING.label) {
                    match detail {
                        Some(detail) => progress.phase_detail(event_stage, detail),
                        None => progress.phase(event_stage),
                    }
                }
            }
            // Protocolo: cada evento por su tipo.
            match ev.get("event").and_then(|v| v.as_str()) {
                Some("audio") => {
                    audio.push(&decode_audio_event(&ev)?)?;
                    audio.observe(progress);
                }
                // Los textos del doblaje salen por stdout en cuanto llegan, antes
                // de que suene el audio. Cada uno cierra la etapa que lo produjo.
                // La síntesis solo anuncia la traducción.
                Some(kind @ ("transcript" | "translation"))
                    if matches!(expected, StreamResult::Dub)
                        || (kind == "translation"
                            && matches!(expected, StreamResult::Synthesize)) =>
                {
                    let text = ev["text"].as_str().ok_or_else(|| {
                        CliError::new(
                            ExitCode::Error,
                            "daemon_error",
                            format!("Evento {kind} inválido del daemon: falta text"),
                        )
                    })?;
                    let label = if kind == "transcript" {
                        "Transcripción"
                    } else {
                        "Traducción"
                    };
                    progress.result(Some(label), text);
                }
                // La síntesis terminó de verdad: `synthesizing` se cierra aquí, aunque
                // quede audio por sonar.
                Some("result") => {
                    audio.synthesis_finished(progress);
                    return Ok(ev);
                }
                Some("error") => return Err(stream_error_event(&ev)),
                _ => {}
            }
        }
    }
}

/// Decodifica el PCM de un evento `audio` del daemon. Un evento sin `pcm_b64`, con
/// base64 inválido o con un número impar de bytes es un protocolo inválido.
fn decode_audio_event(ev: &Value) -> Result<Vec<i16>, CliError> {
    let invalid = |detail: String| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            format!("Evento audio inválido del daemon: {detail}"),
        )
    };
    let b64 = ev["pcm_b64"]
        .as_str()
        .ok_or_else(|| invalid("falta pcm_b64".to_string()))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .map_err(|e| invalid(format!("pcm_b64 no decodable: {e}")))?;
    if bytes.len() % 2 != 0 {
        return Err(invalid(format!(
            "pcm_b64 con {} bytes, no es PCM de 16 bits",
            bytes.len()
        )));
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

/// Comprueba que la respuesta del daemon declare la versión del protocolo que
/// habla esta CLI. Un daemon anterior al binario sigue en marcha tras una
/// actualización y respondería con formas que la CLI ya no entiende; la cabecera
/// ausente o distinta se rechaza con un error que nombra la causa y la solución.
fn check_daemon_version(resp: &reqwest::Response) -> Result<(), CliError> {
    let expected = avi_core::json_emitter::DAEMON_SCHEMA_VERSION;
    let received = resp
        .headers()
        .get(avi_shared::paths::DAEMON_SCHEMA_HEADER)
        .and_then(|value| value.to_str().ok());
    if received == Some(expected) {
        return Ok(());
    }
    Err(CliError::new(
        ExitCode::DaemonUnreachable,
        "daemon_version_mismatch",
        format!(
            "El daemon en marcha usa otra versión del protocolo ({}; se esperaba {expected}).",
            received.unwrap_or("desconocida")
        ),
    ))
}

/// Traduce una respuesta no 2xx del daemon a `CliError`: el `reason` sale del cuerpo
/// (o de su espejo `error`, o `daemon_error` si falta) y el código, de la tabla única.
/// Un 404 sin `reason` ni `error` indica una ruta ausente: o el daemon en marcha es
/// anterior al binario, o el build no incluye la función; el mensaje nombra ambas causas.
async fn daemon_error_from_response(resp: reqwest::Response) -> CliError {
    let status = resp.status();
    let raw = match resp.text().await {
        Ok(text) => text,
        Err(e) => {
            return CliError::new(
                ExitCode::Error,
                "daemon_error",
                format!("No se pudo leer la respuesta del daemon (HTTP {status}): {e}"),
            )
        }
    };
    let parsed = serde_json::from_str::<Value>(&raw);
    let body = parsed.as_ref().cloned().unwrap_or(Value::Null);
    let reason = body
        .get("reason")
        .and_then(|v| v.as_str())
        .or_else(|| body.get("error").and_then(|v| v.as_str()));
    let Some(reason) = reason else {
        let msg = if status == reqwest::StatusCode::NOT_FOUND {
            "El daemon no expone esta ruta (HTTP 404): es anterior a este programa o no incluye la función."
                .to_string()
        } else if parsed.is_err() {
            // Cuerpo que no es JSON: se muestra su inicio para diagnosticarlo.
            let start: String = raw.trim().chars().take(200).collect();
            let start = if start.is_empty() {
                "cuerpo vacío".to_string()
            } else {
                start
            };
            format!("Respuesta del daemon que no es JSON (HTTP {status}): {start}")
        } else {
            let msg = body
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("error del daemon");
            format!("{} (HTTP {})", msg, status)
        };
        return CliError::new(ExitCode::Error, "daemon_error", msg);
    };
    let msg = body
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("error del daemon");
    CliError::new(
        ExitCode::from_reason(reason),
        reason,
        format!("{} (HTTP {})", msg, status),
    )
}

/// Traduce un evento `error` de un stream NDJSON del daemon a `CliError`, con el
/// código de la tabla única.
fn stream_error_event(ev: &Value) -> CliError {
    let reason = ev
        .get("reason")
        .and_then(|v| v.as_str())
        .unwrap_or("daemon_error");
    let msg = ev
        .get("message")
        .and_then(|v| v.as_str())
        .unwrap_or("error del daemon");
    CliError::new(ExitCode::from_reason(reason), reason, msg.to_string())
}

/// Procesa una línea del stream: `result` → `Some(evento)`, `error` → `Err`
/// mapeado, resto (`started`/latidos/desconocidos) → `Some` nada (`Ok(None)`).
fn process_stream_line(line: &str) -> Result<Option<Value>, CliError> {
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    let ev: Value = serde_json::from_str(line).map_err(|e| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            format!("NDJSON inválido del daemon: {}", e),
        )
    })?;
    match ev.get("event").and_then(|v| v.as_str()) {
        Some("result") => Ok(Some(ev)),
        Some("error") => Err(stream_error_event(&ev)),
        _ => Ok(None),
    }
}

/// Traduce un evento intermedio del stream a su etapa del catálogo, sin escribir
/// ni consultar el reloj. La etiqueta de la etapa es la clave de racionado:
/// `progress` y `heartbeat` de una misma etapa comparten etiqueta. Solo se leen
/// `event` y `stage`; los eventos y las etapas desconocidos no anuncian fase.
///
/// Devuelve la etapa del catálogo y su detalle, si lo tiene. Etapa del daemon →
/// etapa: `queued`, `warming`, `loading_voice` y `synthesis` son la misma etapa
/// `SYNTHESIZING` con distinto detalle (esperando turno, calentando el motor,
/// cargando la voz o ninguno al sintetizar), de modo que la espera comparte el
/// reloj de la síntesis; `denoise_queue` se conserva; `denoise` → `DENOISING`,
/// `clone` → `CLONING` (con su aviso de duración como detalle), `save` →
/// `SAVING_VOICE` (solo lo emite `/voices/clone`), `transcribe` →
/// `TRANSCRIBING`, `translate` → `TRANSLATING`; el evento `started` → `STARTED`.
fn stream_event_phase(ev: &Value) -> Option<(&'static Stage, Option<&'static str>)> {
    match ev.get("event").and_then(Value::as_str) {
        Some("started") => Some((&stage::STARTED, None)),
        Some("progress" | "heartbeat") => match ev.get("stage").and_then(Value::as_str) {
            Some("queued") => Some((&stage::SYNTHESIZING, Some(stage::SYNTHESIS_QUEUED_DETAIL))),
            Some("warming") => Some((&stage::SYNTHESIZING, Some(stage::SYNTHESIS_WARMING_DETAIL))),
            Some("loading_voice") => Some((
                &stage::SYNTHESIZING,
                Some(stage::SYNTHESIS_LOADING_VOICE_DETAIL),
            )),
            Some("synthesis") => Some((&stage::SYNTHESIZING, None)),
            Some("denoise_queue") => Some((&stage::DENOISE_QUEUE, None)),
            Some("denoise") => Some((&stage::DENOISING, None)),
            Some("clone") => Some((&stage::CLONING, Some(stage::CLONING_DETAIL))),
            Some("save") => Some((&stage::SAVING_VOICE, None)),
            Some("transcribe") => Some((&stage::TRANSCRIBING, None)),
            Some("translate") => Some((&stage::TRANSLATING, None)),
            _ => None,
        },
        _ => None,
    }
}

/// `synthesize` vía daemon: persiste el WAV con `persist_locution` y respeta
/// --label/--play, devolviendo la ruta del WAV persistido (paralelo al
/// handler local para que el envelope JSON de salida coincida). La identidad
/// de la voz se resuelve en el almacén compartido antes de pedir la síntesis,
/// así que una voz que cambia mientras el daemon sintetiza no se guarda.
// Firma ancha deliberada: cada argumento mapea 1:1 a un flag de `speech synthesize`.
#[allow(clippy::too_many_arguments)]
async fn synthesize_via_daemon(
    progress: &PhaseProgress,
    client: &reqwest::Client,
    text: &str,
    voice: &VoiceName,
    label: &Label,
    policy: avi_store::CollisionPolicy,
    play: bool,
    source_language: &str,
    target_language: &str,
    temperature: Option<f32>,
) -> Result<Synthesized, CliError> {
    let speech_store = open_speech_store()?;
    let voice_store = open_voice_store()?;
    let reference = resolve_voice_reference(&voice_store, voice)?;
    // La toma suena mientras llega solo con --play; siempre se acumula para guardarla.
    let delivery = open_delivery(
        play,
        true,
        format!("No se pudo reproducir el audio sintetizado '{}'", label),
    )?;
    let first_take = daemon_synthesize_streaming(
        progress,
        client,
        text,
        voice.as_str(),
        source_language,
        target_language,
        temperature,
        None,
        delivery,
    )
    .await?;
    // Texto realmente sintetizado: el que ven el menú y el sidecar (paridad
    // con la ruta directa, que guarda el traducido).
    let final_text = first_take.translated.as_str();
    // El resultado `Traducción:` ya salió bajo su etapa al llegar el evento
    // `translation`.
    let translated = (source_language != target_language).then(|| final_text.to_string());
    // Guardián del temporal: lo borra al salir de ámbito por cualquier camino.
    let tmp_guard = avi_process::scratch::temp_wav("avi_tts_")
        .map_err(|e| CliError::new(ExitCode::Error, "io_error", format!("{e:#}")))?;
    let tmp = tmp_guard.path().clone();
    write_take_wav(&tmp, &first_take.stats.pcm)?;

    let saved = if play {
        // Bucle interactivo en el cliente; el bucle vive en el llamador y la
        // opción 3 re-despacha la síntesis por la misma vía daemon.
        let mut reader = menu_stdin();
        let mut playback = menu_playback(label, progress);
        // La etapa de reproducción termina antes del menú: su duración no
        // incluye lo que tarde el usuario en elegir.
        progress.end_stage();
        let mut resynthesizer = DaemonResynthesizer {
            client,
            text,
            voice: voice.as_str(),
            label,
            source_language,
            target_language,
            temperature,
            tmp_wav: &tmp,
            progress,
        };
        let outcome = play_menu_loop(
            voice,
            label,
            policy,
            &voice_store,
            &speech_store,
            reference.as_ref(),
            final_text,
            &tmp,
            &mut reader,
            &mut playback,
            &mut resynthesizer,
        )
        .await;
        let outcome = outcome?;
        record_menu_saving(progress, &outcome);
        outcome
    } else {
        progress.phase(&stage::SAVING_AUDIO);
        avi_store::persist_locution(
            &voice_store,
            &speech_store,
            reference.as_ref(),
            voice,
            label,
            final_text,
            &tmp,
            policy,
        )
        .map_err(persist_cli_error)?
        .into()
    };
    Ok(Synthesized {
        outcome: saved,
        translated,
    })
}

/// Desenlace de `speech say`: los datos de la entrega y el texto traducido, si
/// los idiomas difieren.
struct SayOutcome {
    stats: DeliveryStats,
    translated: Option<String>,
}

/// Envelope `--json` de `speech say`: `translated` solo si hubo traducción.
fn say_envelope(voice: &str, outcome: &SayOutcome) -> Value {
    let mut envelope = json!({
        "status": "reproduced",
        "voice": voice,
        "first_audio_ms": outcome.stats.first_audio_ms,
        "latency_ms": outcome.stats.latency_ms,
        "stalls": outcome.stats.stalls,
    });
    if let Some(translated) = &outcome.translated {
        envelope["translated"] = json!(translated);
    }
    envelope
}

/// `say` vía daemon: reproduce el audio según llega en los eventos `audio` y
/// devuelve los datos de la entrega. El daemon solo entrega el texto traducido
/// en el evento final, así que la traducción se muestra al terminar el stream.
// Cada argumento representa un dato de la orden y el indicador pertenece al llamador.
#[allow(clippy::too_many_arguments)]
async fn say_via_daemon(
    progress: &PhaseProgress,
    client: &reqwest::Client,
    text: &str,
    voice: &str,
    source_language: &str,
    target_language: &str,
    temperature: Option<f32>,
) -> Result<SayOutcome, CliError> {
    // El dispositivo se abre antes de pedir la síntesis.
    let delivery = open_delivery(true, false, "No se pudo reproducir el audio sintetizado")?;
    let synthesis = daemon_synthesize_streaming(
        progress,
        client,
        text,
        voice,
        source_language,
        target_language,
        temperature,
        None,
        delivery,
    )
    .await?;
    // El resultado `Traducción:` ya salió bajo su etapa al llegar el evento
    // `translation`.
    let translated = (source_language != target_language).then_some(synthesis.translated);
    Ok(SayOutcome {
        stats: synthesis.stats,
        translated,
    })
}

/// Confirmación destructiva de sobrescribir la voz `name`, que tiene las
/// locuciones `labels`: se borrarán con su contenido anterior. Sin terminal y sin
/// `--yes` falla con `confirmation_required`; una cancelación no cambia nada.
fn confirm_voice_replacement(
    voice_store: &VoiceStore,
    speech_store: &SpeechStore,
    name: &VoiceName,
    labels: &[String],
    yes: bool,
) -> Result<lifecycle::confirm::Decision, CliError> {
    let voice_dir = voice_store.voice_dir(name);
    let speech_dir = speech_store.voice_dir(name);
    let summary = vec![format!(
        "Se sobrescribirá la voz '{}' y se borrarán sus {}, grabados con su contenido anterior: {} (~{}).",
        name,
        avi_term::fmt::count(
            labels.len() as u64,
            "audio sintetizado",
            "audios sintetizados"
        ),
        labels.join(", "),
        avi_term::fmt::bytes(lifecycle::cleanup::path_size(&speech_dir)),
    )];
    let entries = [
        lifecycle::confirm::PlanEntry {
            size: Some(lifecycle::cleanup::path_size(&voice_dir)),
            path: voice_dir,
        },
        lifecycle::confirm::PlanEntry {
            size: Some(lifecycle::cleanup::path_size(&speech_dir)),
            path: speech_dir,
        },
    ];
    let question = format!(
        "¿Sobrescribir la voz {} y borrar sus {}?",
        name,
        avi_term::fmt::count(
            labels.len() as u64,
            "audio sintetizado",
            "audios sintetizados"
        )
    );
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    // La espera de la respuesta no cuenta como trabajo del comando.
    avi_term::report::begin_question();
    // La cancelación la pinta el cierre especial del llamador, detrás del
    // separador, no el texto de `confirm`.
    let decision = lifecycle::confirm::confirm_without_cancel_notice(
        &lifecycle::confirm::Confirmation {
            kind: lifecycle::confirm::Kind::Destructive,
            question: &question,
            summary: &summary,
            entries: &entries,
            assume_yes: yes,
            stdin_is_terminal: std::io::IsTerminal::is_terminal(&stdin),
        },
        &mut input,
        &mut std::io::stderr(),
    );
    avi_term::report::end_question(matches!(
        decision,
        Ok(lifecycle::confirm::Decision::Proceed)
    ));
    decision.map_err(lifecycle_error_to_cli)
}

async fn clone_via_daemon(
    client: &reqwest::Client,
    name: &str,
    audio_bytes: &[u8],
    force: bool,
    denoise: bool,
    progress: &PhaseProgress,
) -> Result<(String, String, bool, Vec<String>), CliError> {
    // La etapa de clonación la abre el stream del daemon.
    progress.phase(&stage::STARTED);
    let audio_b64 = base64::engine::general_purpose::STANDARD.encode(audio_bytes);
    let mut payload = serde_json::json!({
        "name": name,
        "audio_b64": audio_b64,
        "force": force,
    });
    if denoise {
        payload["denoise"] = serde_json::json!(true);
    }
    // El envío solo espera las cabeceras (el daemon valida barato y
    // responde 200 de inmediato); el trabajo pesado se consume como stream con
    // inactividad 1500 ms + failsafe `REQUEST_FAILSAFE` hasta el evento final.
    // El POST apunta a la dirección descubierta.
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    let fut = client
        .post(format!("http://{}/voices/clone", client_addr))
        .json(&payload)
        .send();
    let resp = tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        await_with_progress(progress, fut),
    )
    .await
    .map_err(|_| {
        CliError::new(
            ExitCode::DaemonUnreachable,
            "daemon_unreachable",
            format!("El daemon en {} no respondió a tiempo.", client_addr),
        )
    })?
    .map_err(|e| daemon_connect_error(&client_addr, &e))?;
    check_daemon_version(&resp)?;
    if !resp.status().is_success() {
        return Err(daemon_error_from_response(resp).await);
    }
    let val: Value =
        consume_ndjson_stream(resp, StreamResult::Clone, progress, &mut RejectAudio).await?;
    let cloned_name = val["name"].as_str().ok_or_else(|| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            "El daemon no devolvió 'name' en la clonación.",
        )
    })?;
    let cloned_speech = val["speech"].as_str().ok_or_else(|| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            "El daemon no devolvió 'speech' en la clonación.",
        )
    })?;
    let precomputed = val["precomputed"].as_bool().ok_or_else(|| {
        CliError::new(
            ExitCode::Error,
            "daemon_error",
            "El daemon no devolvió 'precomputed' en la clonación.",
        )
    })?;
    let removed_speech = val["removed_speech"]
        .as_array()
        .and_then(|labels| {
            labels
                .iter()
                .map(|label| label.as_str().map(str::to_string))
                .collect::<Option<Vec<String>>>()
        })
        .ok_or_else(|| {
            CliError::new(
                ExitCode::Error,
                "daemon_error",
                "El daemon no devolvió 'removed_speech' en la clonación.",
            )
        })?;
    Ok((
        cloned_name.to_string(),
        cloned_speech.to_string(),
        precomputed,
        removed_speech,
    ))
}

/// Resultado de un doblaje, igual en la ruta local y en la del daemon.
#[derive(Debug)]
struct DubOutcome {
    /// Texto reconocido en el audio de entrada (el STT).
    transcript: String,
    /// Texto que se sintetiza: la traducción, o la propia transcripción cuando
    /// el idioma de origen y el de destino coinciden.
    translated: String,
    /// Milisegundos desde que se abre la síntesis hasta la primera muestra
    /// entregada al dispositivo.
    first_audio_ms: Option<u64>,
    /// Milisegundos desde que el doblaje tiene toda su entrada hasta esa misma
    /// muestra.
    latency_ms: Option<u64>,
    /// Veces que la cola de reproducción se vació con la entrega en curso.
    stalls: u32,
}

/// Envelope `--json` de `speech dub`: `text` es la transcripción y `translated`
/// el texto sintetizado.
fn dub_envelope(outcome: &DubOutcome) -> Value {
    json!({
        "status": "dubbed",
        "text": outcome.transcript,
        "translated": outcome.translated,
        "first_audio_ms": outcome.first_audio_ms,
        "latency_ms": outcome.latency_ms,
        "stalls": outcome.stalls,
    })
}

/// Cierra `speech dub` en las dos rutas, que son su único punto de salida. Los
/// textos de la transcripción y la traducción ya salieron por stdout en cuanto
/// existieron; aquí se escribe la línea de cierre por stderr o, en JSON, el
/// envelope. Un fallo borra la línea activa sin cierre.
fn finish_dub(
    json_mode: bool,
    progress: Arc<PhaseProgress>,
    result: Result<DubOutcome, CliError>,
) -> Result<(), CliError> {
    // Al cerrar, el destino ya soltó su referencia al indicador: queda el
    // único dueño y se extrae para cerrarlo con la misma semántica de
    // siempre.
    let progress = Arc::try_unwrap(progress)
        .unwrap_or_else(|_| panic!("el indicador del doblaje sigue compartido al cerrar"));
    finish_progress(progress, &result, "Doblaje completado", |outcome| {
        streaming_closing_extras(outcome.latency_ms, outcome.stalls)
    });
    let outcome = result?;
    if json_mode {
        emit_raw_json(dub_envelope(&outcome));
    }
    Ok(())
}

/// Lee `text` y `translated` del evento `result` del daemon y les añade los datos de
/// la entrega. Un campo ausente o que no es texto es un error del daemon: no hay
/// valor por defecto.
fn dub_outcome_from_result(val: &Value, stats: &DeliveryStats) -> Result<DubOutcome, CliError> {
    let field = |name: &str| {
        val[name].as_str().map(str::to_string).ok_or_else(|| {
            CliError::new(
                ExitCode::Error,
                "daemon_error",
                format!("El daemon no devolvió '{name}' en el doblaje."),
            )
        })
    };
    Ok(DubOutcome {
        transcript: field("text")?,
        translated: field("translated")?,
        first_audio_ms: stats.first_audio_ms,
        latency_ms: stats.latency_ms,
        stalls: stats.stalls,
    })
}

/// Envelope `--json` de `speech transcribe`.
fn transcription_envelope(text: &str, source_language: &str) -> Value {
    json!({
        "status": "transcribed",
        "text": text,
        "source_language": source_language,
    })
}

/// Cierra `speech transcribe` en las dos rutas, que son su único punto de
/// salida: con éxito, el texto etiquetado `Transcripción` bajo su etapa y la
/// línea de cierre por stderr, y después el envelope en JSON; con fallo, deja
/// `✗` en la etapa que falló.
fn finish_transcription(
    json_mode: bool,
    progress: PhaseProgress,
    result: Result<avi_core::engine::TranscriptWithWords, CliError>,
    source_language: &str,
    word_timestamps: bool,
) -> Result<(), CliError> {
    if let Ok(outcome) = &result {
        progress.result(Some("Transcripción"), &outcome.text);
    }
    let mapped = result.as_ref().map(|o| o.text.clone());
    finish_progress(progress, &mapped, "Transcripción completada", |_| {
        Vec::new()
    });
    let outcome = result?;
    if json_mode {
        let mut envelope = transcription_envelope(&outcome.text, source_language);
        if word_timestamps {
            envelope["words"] = serde_json::Value::Array(
                outcome
                    .words
                    .iter()
                    .map(avi_core::engine::WordTimestamp::to_json)
                    .collect(),
            );
        }
        emit_raw_json(envelope);
    }
    Ok(())
}

// Firma ancha deliberada: cada argumento mapea 1:1 a un flag de `speech dub`.
#[allow(clippy::too_many_arguments)]
async fn dub_via_daemon(
    progress: &PhaseProgress,
    client: &reqwest::Client,
    audio: Option<&str>,
    mic: bool,
    duration: Option<u64>,
    source_language: &str,
    target_language: &str,
    temperature: Option<f32>,
    denoise: bool,
    voice: &str,
) -> Result<DubOutcome, CliError> {
    // Captura/lectura PCM y encode a base64 para POST /dub
    let pcm = acquire_pcm_with_progress(
        progress,
        audio,
        mic,
        duration,
        avi_core::MAX_DUB_AUDIO_SECS,
        "El audio del doblaje",
    )
    .await?;
    // El dispositivo se abre antes de pedir la síntesis.
    let mut delivery = open_delivery(true, false, "Fallo al reproducir el doblaje")?;
    progress.phase(&stage::STARTED);
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let audio_b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let mut payload = serde_json::json!({
        "audio_b64": audio_b64,
        "source_language": source_language,
        "target_language": target_language,
        "voice": voice,
    });
    if let Some(t) = temperature {
        payload["temperature"] = serde_json::json!(t);
    }
    if denoise {
        payload["denoise"] = serde_json::json!(true);
    }
    // El envío espera las cabeceras (respuesta 200 inmediata tras
    // validar barato); el pipeline se consume como stream con inactividad
    // 1500 ms + failsafe `REQUEST_FAILSAFE` hasta el evento final.
    // El POST apunta a la dirección descubierta.
    let client_addr = lifecycle::daemon_stop::resolve_client_addr(&effective_data_dir()?);
    let fut = client
        .post(format!("http://{}/dub", client_addr))
        .json(&payload)
        .send();
    let resp = tokio::time::timeout(
        std::time::Duration::from_millis(1500),
        await_with_progress(progress, fut),
    )
    .await
    .map_err(|_| {
        CliError::new(
            ExitCode::DaemonUnreachable,
            "daemon_unreachable",
            format!("El daemon en {} no respondió a tiempo.", client_addr),
        )
    })?
    .map_err(|e| daemon_connect_error(&client_addr, &e))?;
    check_daemon_version(&resp)?;
    if !resp.status().is_success() {
        return Err(daemon_error_from_response(resp).await);
    }
    // Los eventos `audio` llevan el audio doblado; el evento final trae la forma
    // contractual {status:"dubbed", text, translated, voice}, donde `text` es la
    // transcripción y `translated` el texto que se sintetiza. Los eventos `error`
    // del stream se traducen con la misma tabla única; si llegan con la voz ya
    // sonando, se corta la reproducción.
    let val: Value =
        match consume_ndjson_stream(resp, StreamResult::Dub, progress, &mut delivery).await {
            Ok(val) => val,
            Err(e) => {
                delivery.abort();
                return Err(e);
            }
        };
    dub_outcome_from_result(&val, &delivery.finish(progress)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La cabecera de `setup` distingue sus tres formas; `--force-update` manda
    /// sobre lo pendiente.
    #[test]
    fn setup_header_names_the_operation() {
        assert_eq!(setup_header(false, true), "Setup");
        assert_eq!(setup_header(false, false), "Setup · descarga de modelos");
        assert_eq!(setup_header(true, true), "Setup · descarga forzada");
        assert_eq!(setup_header(true, false), "Setup · descarga forzada");
    }

    /// `setup` es un comando de uso, que coexiste con el daemon; con
    /// `--force-update` es una operación de ciclo de vida y no toma el bloqueo
    /// compartido, porque tomará el exclusivo.
    #[test]
    fn setup_force_update_is_not_a_usage_command() {
        let setup = |force_update| {
            Some(Commands::Setup {
                force_update,
                yes: true,
            })
        };
        assert!(takes_usage_lock(&setup(false)));
        assert!(!takes_usage_lock(&setup(true)));
    }

    /// Ctrl+C solo mata el daemon que lanzó este proceso: sin PID en memoria,
    /// o con el propio, no mata nada.
    #[test]
    fn daemon_to_kill_on_interrupt_only_returns_the_spawned_pid() {
        use std::sync::atomic::Ordering;

        IN_MEMORY_PID.store(0, Ordering::Relaxed);
        assert_eq!(daemon_to_kill_on_interrupt(), None);
        IN_MEMORY_PID.store(std::process::id(), Ordering::Relaxed);
        assert_eq!(daemon_to_kill_on_interrupt(), None);
        let foreign = std::process::id().wrapping_add(1);
        IN_MEMORY_PID.store(foreign, Ordering::Relaxed);
        assert_eq!(daemon_to_kill_on_interrupt(), Some(foreign));
        IN_MEMORY_PID.store(0, Ordering::Relaxed);
    }

    // Las pruebas de integración de `transcribe` y `dub` exigen modelos y un
    // dispositivo de audio; estas pruebas puras son la fuente determinista del
    // contrato de salida de ambos comandos, igual en la ruta local y en la del daemon.

    #[test]
    fn dub_envelope_carries_transcript_as_text_and_translation() {
        let outcome = DubOutcome {
            transcript: "hola mundo".to_string(),
            translated: "hello world".to_string(),
            first_audio_ms: Some(1234),
            latency_ms: Some(2345),
            stalls: 0,
        };
        assert_eq!(
            dub_envelope(&outcome),
            json!({
                "status": "dubbed",
                "text": "hola mundo",
                "translated": "hello world",
                "first_audio_ms": 1234,
                "latency_ms": 2345,
                "stalls": 0,
            })
        );
    }

    /// Los textos del doblaje salen por stdout con su etiqueta cuando no hay
    /// terminal, y el cierre no los repite.
    #[test]
    fn dub_texts_are_labelled_results_on_stdout() {
        assert_eq!(
            avi_term::progress::result_lines(
                false,
                false,
                2,
                Some("Transcripción"),
                "hola mundo",
                80
            ),
            ["Transcripción: hola mundo"]
        );
        assert_eq!(
            avi_term::progress::result_lines(
                false,
                false,
                2,
                Some("Traducción"),
                "hello world",
                80
            ),
            ["Traducción: hello world"]
        );
    }

    #[test]
    fn dub_outcome_from_result_reads_text_and_translated() {
        let event =
            json!({ "event": "result", "status": "dubbed", "text": "hola", "translated": "hello" });
        let stats = DeliveryStats {
            first_audio_ms: Some(950),
            latency_ms: Some(1500),
            stalls: 2,
            pcm: Vec::new(),
        };
        let outcome = dub_outcome_from_result(&event, &stats).expect("evento completo");
        assert_eq!(outcome.transcript, "hola");
        assert_eq!(outcome.translated, "hello");
        assert_eq!(outcome.first_audio_ms, Some(950));
        assert_eq!(outcome.latency_ms, Some(1500));
        assert_eq!(outcome.stalls, 2);
    }

    #[test]
    fn dub_outcome_from_result_rejects_missing_fields_without_fallback() {
        for event in [
            json!({ "status": "dubbed", "text": "hola" }),
            json!({ "status": "dubbed", "translated": "hello" }),
            json!({ "status": "dubbed", "text": 1, "translated": "hello" }),
        ] {
            let stats = DeliveryStats {
                first_audio_ms: None,
                latency_ms: None,
                stalls: 0,
                pcm: Vec::new(),
            };
            let err =
                dub_outcome_from_result(&event, &stats).expect_err("campo ausente o inválido");
            assert_eq!(err.reason, "daemon_error", "{event}");
        }
    }

    #[test]
    fn transcription_envelope_has_status_text_and_source_language() {
        assert_eq!(
            transcription_envelope("hola", "es"),
            json!({ "status": "transcribed", "text": "hola", "source_language": "es" })
        );
    }

    /// `translated` solo viaja en el envelope de `say` si hubo traducción.
    #[test]
    fn say_envelope_carries_translated_only_when_translating() {
        let stats = || DeliveryStats {
            first_audio_ms: Some(600),
            latency_ms: Some(900),
            stalls: 1,
            pcm: Vec::new(),
        };
        let plain = say_envelope(
            "default",
            &SayOutcome {
                stats: stats(),
                translated: None,
            },
        );
        assert_eq!(
            plain,
            json!({
                "status": "reproduced",
                "voice": "default",
                "first_audio_ms": 600,
                "latency_ms": 900,
                "stalls": 1
            })
        );
        let translated = say_envelope(
            "default",
            &SayOutcome {
                stats: stats(),
                translated: Some("Hello".to_string()),
            },
        );
        assert_eq!(translated["translated"], "Hello");
    }

    /// N cuenta solo las etapas que aplican: la traducción, si los idiomas
    /// difieren, y la reproducción, con `--play`.
    #[test]
    fn synthesize_pipeline_counts_only_the_applicable_stages() {
        assert_eq!(synthesize_pipeline("es", "es", false).total(), 2);
        assert_eq!(synthesize_pipeline("es", "en", false).total(), 3);
        assert_eq!(synthesize_pipeline("es", "es", true).total(), 3);
        assert_eq!(synthesize_pipeline("es", "en", true).total(), 4);
        let play = synthesize_pipeline("es", "es", true);
        assert_eq!(play.phases[0].title, "Voz");
        assert_eq!(play.phases[1].id, "save");
        assert_eq!(
            synthesize_pipeline("es", "es", false).phases[0].title,
            "Voz"
        );
    }

    /// El guardado de un `--play` se anota al volver del menú: hecho si se
    /// guardó y omitido si se descartó.
    #[test]
    fn menu_saving_is_recorded_after_the_menu() {
        use avi_term::report::StageOutcome;

        let _g = avi_term::report::test_guard();
        avi_term::report::declare(synthesize_pipeline("es", "es", true));
        let progress = PhaseProgress::new();
        record_menu_saving(&progress, &SynthesizeOutcome::Saved(PathBuf::from("a.wav")));
        record_menu_saving(&progress, &SynthesizeOutcome::Discarded);
        let stages = avi_term::report::snapshot().stages;
        assert_eq!(stages[0].label, stage::SAVING_AUDIO.label);
        assert_eq!(stages[0].outcome, StageOutcome::Ok);
        assert_eq!(
            stages[1].outcome,
            StageOutcome::Skipped("descartado".to_string())
        );
        progress.close();
    }

    /// La cancelación de una pregunta no deja etapas en el registro: la pregunta
    /// se abre y se cierra sin confirmar, y el desenlace común no abre ninguna.
    #[test]
    fn cancellation_after_a_question_leaves_no_stages() {
        let _g = avi_term::report::test_guard();
        avi_term::report::begin_question();
        avi_term::report::end_question(false);
        finish_cancelled(false, json!({ "status": "cancelled" }));
        assert!(avi_term::report::snapshot().stages.is_empty());
    }

    /// El aviso de referencia corta trunca a una décima con coma decimal y no
    /// aparece desde el mínimo recomendado; la medida del micrófono es
    /// muestras entre tasa de captura.
    #[test]
    fn short_reference_warning_truncates_and_respects_the_minimum() {
        let text = |shown: &str| {
            format!("La referencia dura {shown} s; se recomienda al menos 5 s de habla continua para una huella de voz fiable")
        };
        assert_eq!(short_reference_warning(2.96), Some(text("2,9")));
        assert_eq!(short_reference_warning(4.96), Some(text("4,9")));
        assert_eq!(short_reference_warning(5.0), None);
        assert_eq!(short_reference_warning(6.0), None);
        // Micrófono: 3 s a 48 kHz y 5 s a 24 kHz.
        assert_eq!(
            short_reference_warning(144_000_f64 / f64::from(48_000u32)),
            Some(text("3,0"))
        );
        assert_eq!(
            short_reference_warning(120_000_f64 / f64::from(24_000u32)),
            None
        );
    }

    #[test]
    fn clone_pcm_truncates_at_thirty_seconds_without_padding() {
        for sample_rate in [24_000u32, 48_000] {
            let limit = (avi_core::MAX_CLONE_REFERENCE_SECS * u64::from(sample_rate)) as usize;
            let mut over = vec![7; limit + 1];
            super::truncate_clone_pcm(&mut over, sample_rate);
            assert_eq!(over.len(), limit, "tasa {sample_rate}");

            let mut exact = vec![7; limit];
            super::truncate_clone_pcm(&mut exact, sample_rate);
            assert_eq!(exact.len(), limit, "tasa {sample_rate}");

            let mut short = vec![7; limit - 1];
            super::truncate_clone_pcm(&mut short, sample_rate);
            assert_eq!(short.len(), limit - 1, "tasa {sample_rate}");
        }
    }

    #[test]
    fn clone_pcm_wav_base64_round_trip_preserves_known_samples() {
        let samples = [0, 1_234, -2_345, i16::MAX, i16::MIN];
        let wav = avi_audio::encode_pcm_mono_wav(&samples, 24_000).expect("codificar WAV");
        let encoded = base64::engine::general_purpose::STANDARD.encode(&wav);
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .expect("decodificar base64");
        let mut reader = hound::WavReader::new(std::io::Cursor::new(decoded)).expect("leer WAV");
        assert_eq!(reader.spec().sample_rate, 24_000);
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().bits_per_sample, 16);
        assert_eq!(
            reader
                .samples::<i16>()
                .map(Result::unwrap)
                .collect::<Vec<_>>(),
            samples
        );
    }

    #[test]
    #[ignore = "requiere ejecución explícita: benchmark informativo que mide este host"]
    fn benchmark_clone_mic_wav_base64() {
        let samples = vec![123; 48_000 * 30];
        let started = std::time::Instant::now();
        let wav = avi_audio::encode_pcm_mono_wav(&samples, 48_000).expect("codificar WAV");
        let encoded = base64::engine::general_purpose::STANDARD.encode(&wav);
        eprintln!(
            "PCM→WAV→base64 (30 s): {:?}; {} bytes",
            started.elapsed(),
            encoded.len()
        );
    }

    /// El envelope de `self update` cancelado lleva `status: "cancelled"`,
    /// `reason` nulo y las mismas claves que `already_up_to_date`, sin claves de más.
    #[test]
    fn update_cancelled_envelope_has_fixed_shape() {
        let envelope = compose_update_status_envelope(
            "cancelled",
            "1.0.0",
            "1.1.0",
            lifecycle::channel::Channel::Script,
        );
        assert_eq!(
            envelope,
            json!({
                "status": "cancelled",
                "reason": null,
                "current": "1.0.0",
                "latest": "1.1.0",
                "channel": "script",
            })
        );
    }

    /// Escritor en memoria para capturar lo que emite el `fmt` con un filtro dado.
    #[derive(Clone, Default)]
    struct MemWriter(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for MemWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Emite un `INFO` y un `WARN` por target (uno propio y una dependencia) bajo
    /// el filtro dado y devuelve lo que llegó al escritor.
    fn captured_output(filter: tracing_subscriber::EnvFilter) -> String {
        use tracing_subscriber::layer::SubscriberExt;
        use tracing_subscriber::Layer;
        let writer = MemWriter::default();
        let sink = writer.clone();
        let subscriber = tracing_subscriber::registry().with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(move || sink.clone())
                .with_filter(filter),
        );
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(target: "avi_store", "info propio");
            tracing::warn!(target: "avi_store", "warn propio");
            tracing::info!(target: "xet_client", "info dependencia");
            tracing::warn!(target: "xet_client", "warn dependencia");
        });
        let bytes = writer.0.lock().unwrap().clone();
        String::from_utf8(bytes).unwrap()
    }

    /// Un nombre o una latencia `null` se muestran como «desconocido»; los
    /// conocidos, tal cual.
    #[test]
    fn device_line_shows_unknown_for_null_fields() {
        assert_eq!(
            device_line(&json!({ "id": 1, "name": null, "latency": null }), None),
            "  [1] desconocido · latencia desconocida"
        );
        assert_eq!(
            device_line(
                &json!({ "id": 0, "name": "Altavoces", "latency": 0.0105 }),
                None
            ),
            "  [0] Altavoces · latencia 10,5 ms"
        );
    }

    /// La salida predeterminada se marca en la lista por su nombre; un nombre
    /// `null` nunca coincide.
    #[test]
    fn device_line_marks_the_default_output() {
        let dev = json!({ "id": 0, "name": "Altavoces", "latency": 0.0105 });
        assert_eq!(
            device_line(&dev, Some("Altavoces")),
            "  [0] Altavoces · latencia 10,5 ms · predeterminada"
        );
        assert_eq!(
            device_line(&dev, Some("Auriculares")),
            "  [0] Altavoces · latencia 10,5 ms"
        );
        assert_eq!(
            device_line(&json!({ "id": 1, "name": null, "latency": null }), None),
            "  [1] desconocido · latencia desconocida"
        );
    }

    /// Un predeterminado ausente se muestra como «ninguna», uno sin nombre como
    /// «desconocido» y uno con nombre, tal cual.
    #[test]
    fn default_device_line_shows_none_unknown_and_name() {
        assert_eq!(
            default_device_line("Entrada predeterminada", &Value::Null),
            "Entrada predeterminada: ninguna"
        );
        assert_eq!(
            default_device_line("Salida predeterminada", &json!({ "name": null })),
            "Salida predeterminada: desconocido"
        );
        assert_eq!(
            default_device_line("Salida predeterminada", &json!({ "name": "Altavoces" })),
            "Salida predeterminada: Altavoces"
        );
    }

    /// Los fallos de entorno se clasifican por tipo en cualquier operación; el
    /// resto conserva el código, el `reason` y el mensaje de la operación.
    #[test]
    fn audio_error_classifies_environment_by_type() {
        let backend = avi_audio::AudioBackendUnavailable {
            library: "libasound.so.2",
            missing: None,
        };
        let cases: [(anyhow::Error, i32, &str); 4] = [
            (backend.into(), 3, "audio_backend_unavailable"),
            (avi_audio::NoInputDevice.into(), 3, "no_input_device"),
            (avi_audio::NoOutputDevice.into(), 3, "no_output_device"),
            (avi_audio::EmptyAudio.into(), 2, "empty_audio"),
        ];
        for (error, code, reason) in cases {
            let cli = audio_error(error, ExitCode::Error, "playback_failed", |_| {
                unreachable!("el entorno no usa el mensaje de la operación")
            });
            assert_eq!((cli.code.code(), cli.reason.as_str()), (code, reason));
        }

        let other = audio_error(
            anyhow::anyhow!("stream roto"),
            ExitCode::Error,
            "playback_failed",
            |e| format!("Fallo al reproducir: {e}"),
        );
        assert_eq!(
            (
                other.code.code(),
                other.reason.as_str(),
                other.message.as_str()
            ),
            (1, "playback_failed", "Fallo al reproducir: stream roto")
        );
    }

    /// Sin `RUST_LOG`, la CLI solo muestra `warn` y superiores, también
    /// de los crates propios.
    #[test]
    fn cli_default_filter_shows_only_warnings() {
        let out = captured_output(log_filter(None, false));
        assert!(out.contains("warn propio"), "{out}");
        assert!(out.contains("warn dependencia"), "{out}");
        assert!(!out.contains("info propio"), "{out}");
        assert!(!out.contains("info dependencia"), "{out}");
    }

    /// Sin `RUST_LOG`, el daemon registra `info` de los crates propios y solo
    /// `warn` de las dependencias.
    #[test]
    fn daemon_default_filter_keeps_own_info_and_silences_dependencies() {
        let out = captured_output(log_filter(None, true));
        assert!(out.contains("info propio"), "{out}");
        assert!(out.contains("warn propio"), "{out}");
        assert!(out.contains("warn dependencia"), "{out}");
        assert!(!out.contains("info dependencia"), "{out}");
    }

    /// Con `RUST_LOG` definida, la variable manda sobre el filtro por defecto.
    #[test]
    fn rust_log_overrides_the_default_filter() {
        let out = captured_output(log_filter(Some("info"), false));
        assert!(out.contains("info propio"), "{out}");
    }

    /// `await_daemon_ready` debe agotar el deadline por reloj de pared (no un
    /// recuento fijo de iteraciones) contra un puerto sin oyente: retorna `Err` y
    /// el tiempo transcurrido queda acotado por el deadline. Hermético: no arranca
    /// daemon ni paga warmup, y usa un puerto efímero reservado (no el 8765
    /// compartido).
    #[tokio::test]
    async fn await_daemon_ready_respects_deadline() {
        // Puerto efímero enlazado sin `listen`: mientras viva el socket nadie
        // más puede enlazarlo y toda conexión se rechaza.
        let reserved = tokio::net::TcpSocket::new_v4().expect("socket efímero");
        reserved
            .bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("bind efímero");
        let addr = reserved.local_addr().expect("local_addr").to_string();

        let deadline = std::time::Duration::from_millis(800);
        let interval = std::time::Duration::from_millis(100);
        let start = std::time::Instant::now();
        let res = await_daemon_ready(&addr, deadline, interval, None).await;
        let elapsed = start.elapsed();

        assert!(res.is_err(), "esperado Err contra puerto cerrado");
        assert!(
            elapsed >= deadline,
            "debe respetar el deadline: elapsed={:?} < deadline={:?}",
            elapsed,
            deadline
        );
        assert!(
            elapsed < std::time::Duration::from_millis(1500),
            "no debe exceder holgadamente el deadline: elapsed={:?}",
            elapsed
        );
    }

    /// Con presupuesto 0, `await_daemon_ready` sigue haciendo una sonda: un
    /// daemon que publica su dirección al final del plazo de arranque y ya
    /// responde a `/health` se confirma como listo.
    #[tokio::test]
    async fn await_daemon_ready_probes_at_least_once_with_zero_budget() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind efímero");
        let addr = listener.local_addr().expect("local_addr").to_string();
        let server = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (mut sock, _) = listener.accept().await.expect("aceptar la sonda");
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = sock.read(&mut buf).await.expect("leer la sonda");
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
            }
            sock.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\n{}: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    avi_shared::paths::DAEMON_SCHEMA_HEADER,
                    avi_core::json_emitter::DAEMON_SCHEMA_VERSION
                )
                .as_bytes(),
            )
            .await
            .expect("responder a la sonda");
        });

        let res = await_daemon_ready(
            &addr,
            std::time::Duration::ZERO,
            std::time::Duration::from_millis(100),
            None,
        )
        .await;

        assert!(
            res.is_ok(),
            "con presupuesto 0 debe sondear una vez y confirmar: {res:?}"
        );
        server.await.expect("el servidor de la sonda termina");
    }

    /// Sirve en loopback respuestas de `/health` con las etiquetas `warm` dadas,
    /// una por conexión; la última se repite.
    async fn serve_health_sequence(labels: Vec<&'static str>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind efímero");
        let addr = listener.local_addr().expect("local_addr").to_string();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut served = 0usize;
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let label = labels[served.min(labels.len() - 1)];
                served += 1;
                let body = format!(r#"{{"status":"ready","warm":"{label}"}}"#);
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n{}: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    avi_shared::paths::DAEMON_SCHEMA_HEADER,
                    avi_core::json_emitter::DAEMON_SCHEMA_VERSION,
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
            }
        });
        addr
    }

    /// El arranque espera a que `/health` pase de `warming` a `warm`, la misma
    /// condición con la que `daemon status` dice «motor listo».
    #[tokio::test]
    async fn await_engine_warm_waits_until_health_reports_warm() {
        let addr = serve_health_sequence(vec!["warming", "warming", "warm"]).await;
        let client = reqwest::Client::new();
        let started = std::time::Instant::now();
        let res = await_engine_warm(
            &client,
            &addr,
            std::time::Duration::from_secs(5),
            std::time::Duration::from_millis(50),
            None,
        )
        .await;
        assert!(matches!(res, Ok(true)), "{res:?}");
        assert!(started.elapsed() >= std::time::Duration::from_millis(100));
    }

    /// El cierre del arranque dice en una sola línea cómo quedó el motor: listo,
    /// aún calentándose o con el calentamiento fallido.
    #[test]
    fn daemon_launch_closing_reports_the_engine_state() {
        let (action, extras) =
            daemon_launch_closing("Daemon listo", "Daemon en marcha", 42, &EngineWarm::Ready);
        assert_eq!(action, "Daemon listo");
        assert_eq!(extras, vec!["pid 42".to_string()]);

        let (action, extras) = daemon_launch_closing(
            "Daemon listo",
            "Daemon en marcha",
            42,
            &EngineWarm::StillWarming,
        );
        assert_eq!(action, "Daemon en marcha");
        assert_eq!(extras, vec!["pid 42".to_string()]);

        let (action, extras) = daemon_launch_closing(
            "Daemon reiniciado",
            "Daemon reiniciado",
            7,
            &EngineWarm::Failed,
        );
        assert_eq!(action, "Daemon reiniciado");
        assert_eq!(extras, vec!["pid 7".to_string()]);
    }

    /// Un calentamiento fallido o vencido deja la etapa `warming` omitida
    /// con su motivo y registra el aviso; con el motor listo no anota nada.
    #[test]
    fn warmup_outcome_is_recorded_as_a_skipped_stage_and_a_warning() {
        use avi_term::report::StageOutcome;

        let _g = avi_term::report::test_guard();
        avi_term::report::declare(Pipeline::new(vec![phase_spec(
            "start",
            "Arranque",
            vec![&stage::STARTING, &stage::WARMING],
        )]));
        let progress = PhaseProgress::new();
        progress.phase(&stage::STARTING);
        progress.phase(&stage::WARMING);
        record_warmup_outcome(Some(&progress), &EngineWarm::Ready);
        assert!(avi_term::report::snapshot().warnings.is_empty());
        record_warmup_outcome(Some(&progress), &EngineWarm::Failed);
        let snapshot = avi_term::report::snapshot();
        let warming = snapshot
            .stages
            .iter()
            .find(|s| s.label == stage::WARMING.label)
            .expect("la etapa de calentamiento consta en el registro");
        assert_eq!(
            warming.outcome,
            StageOutcome::Skipped("falló el calentamiento".to_string())
        );
        assert_eq!(snapshot.warnings.len(), 1);
        progress.close();
    }

    /// Un calentamiento fallido deja de esperar sin darlo por logrado, y uno
    /// que no termina agota el plazo con error.
    #[tokio::test]
    async fn await_engine_warm_reports_failure_and_deadline() {
        let client = reqwest::Client::new();
        let failed = serve_health_sequence(vec!["warming", "warm_failed"]).await;
        let res = await_engine_warm(
            &client,
            &failed,
            std::time::Duration::from_secs(5),
            std::time::Duration::from_millis(50),
            None,
        )
        .await;
        assert!(matches!(res, Ok(false)), "{res:?}");

        let stuck = serve_health_sequence(vec!["warming"]).await;
        let res = await_engine_warm(
            &client,
            &stuck,
            std::time::Duration::from_millis(300),
            std::time::Duration::from_millis(50),
            None,
        )
        .await;
        assert!(res.is_err(), "{res:?}");
    }

    /// La falta del modelo Base sale como `model_missing` (exit 4), igual que un
    /// motor sin provisionar, y no como `synthesis_failed`.
    #[test]
    fn synthesis_cli_error_maps_missing_model_to_model_missing() {
        let any: anyhow::Error = avi_tts::ModelMissing {
            message: "falta el modelo",
        }
        .into();
        let err = synthesis_cli_error(any);
        assert_eq!(err.code, ExitCode::ModelMissing);
        assert_eq!(err.reason, "model_missing");
        let other = synthesis_cli_error(anyhow::anyhow!("otro fallo"));
        assert_eq!(other.reason, "synthesis_failed");
    }

    /// Una voz sin `reference.qvoice` sale como `voice_not_found` (exit 3), sin
    /// necesitar el motor real.
    #[test]
    fn synthesis_cli_error_maps_voice_not_found() {
        let any: anyhow::Error = avi_tts::VoiceNotFound {
            voice: "nadie".to_string(),
        }
        .into();
        let err = synthesis_cli_error(any);
        assert_eq!(err.code, ExitCode::NotFound);
        assert_eq!(err.reason, "voice_not_found");
        assert!(err.message.contains("nadie"), "{}", err.message);
    }

    /// El vencimiento del presupuesto sale como `synthesis_timeout`, igual que
    /// en la síntesis directa.
    #[test]
    fn synthesis_cli_error_maps_timeout() {
        let any: anyhow::Error = avi_tts::SynthesisTimeout {
            budget: std::time::Duration::from_secs(3),
        }
        .into();
        let err = synthesis_cli_error(any);
        assert_eq!(err.reason, "synthesis_timeout");
        assert_eq!(err.code, ExitCode::Error);
    }

    /// La tabla evento→`CliError` conserva el `reason` y el código de salida
    /// de cada etapa; sin `reason`, manda el genérico de la etapa.
    #[test]
    fn dub_incident_error_preserves_reason_and_code() {
        use avi_session::events::IncidentStage;
        let cases = [
            (IncidentStage::Segmentation, "transcription_failed", 10),
            (IncidentStage::Transcription, "empty_transcript", 2),
            (IncidentStage::Translation, "model_missing", 4),
            (IncidentStage::Translation, "translation_unsupported", 1),
            (IncidentStage::Synthesis, "synthesis_timeout", 1),
            (IncidentStage::Synthesis, "voice_not_found", 3),
        ];
        for (stage, reason, code) in cases {
            let err = dub_incident_error(stage, reason, "mensaje de prueba");
            assert_eq!(err.reason, reason, "{stage:?}");
            assert_eq!(err.code.code(), code, "{stage:?}/{reason}");
            assert_eq!(err.message, "mensaje de prueba");
        }
        for (stage, generic) in [
            (IncidentStage::Segmentation, "transcription_failed"),
            (IncidentStage::Transcription, "transcription_failed"),
            (IncidentStage::Translation, "translation_failed"),
            (IncidentStage::Synthesis, "synthesis_failed"),
        ] {
            let err = dub_incident_error(stage, "", "sin motivo");
            assert_eq!(err.reason, generic, "{stage:?}");
        }
    }

    /// Reconocedor doble de las pruebas del doblaje local: devuelve siempre el
    /// mismo texto con una marca por palabra.
    struct FixedDubStt(&'static str);

    impl avi_core::engine::SttEngine for FixedDubStt {
        fn transcribe(
            &self,
            _audio_pcm: &[i16],
        ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
            Ok(avi_core::engine::TranscriptWithWords {
                text: self.0.to_string(),
                words: self
                    .0
                    .split_whitespace()
                    .enumerate()
                    .map(|(k, word)| avi_core::engine::WordTimestamp {
                        word: word.to_string(),
                        start_sec: k as f64 * 0.5,
                        end_sec: k as f64 * 0.5 + 0.4,
                    })
                    .collect(),
            })
        }
    }

    /// Traductor doble que antepone un prefijo, para observar el texto que el
    /// recorrido pasa a la síntesis.
    struct PrefixDubTranslator(&'static str);

    impl avi_core::engine::TranslationEngine for PrefixDubTranslator {
        fn translate(&self, text: &str) -> anyhow::Result<String> {
            Ok(format!("{}{text}", self.0))
        }

        fn translate_continuation(
            &self,
            _previous: &[(String, String)],
            current: &str,
        ) -> anyhow::Result<String> {
            Ok(format!("{}{current}", self.0))
        }
    }

    /// Sintetizador doble que anota lo que recibe y entrega un bloque de voz:
    /// el recorte de bordes del recorrido conserva solo el tramo con voz.
    #[derive(Default)]
    struct RecordingDubSynth {
        requests: std::sync::Mutex<Vec<avi_core::SynthesisRequest>>,
    }

    impl avi_core::SpeechSynthesizer for RecordingDubSynth {
        fn synthesize_streaming(
            &self,
            request: &avi_core::SynthesisRequest,
            _cancel: &std::sync::atomic::AtomicBool,
            sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
            _on_step: &mut dyn FnMut(avi_core::engine::SynthesisStep),
        ) -> anyhow::Result<()> {
            self.requests.lock().unwrap().push(request.clone());
            // 0,5 s de silencio, 10 ms de voz y 0,5 s de silencio a 24 kHz:
            // sin recorte de bordes llegarían 24 240 muestras.
            sink(&vec![0; 12_000])?;
            sink(&vec![1_000; 240])?;
            sink(&vec![0; 12_000])
        }

        fn sample_rate(&self) -> u32 {
            avi_core::ENGINE_SAMPLE_RATE
        }
    }

    /// El doblaje local con dobles pide la velocidad sobre el texto ya
    /// verbalizado, inyecta temperatura y referencia, y recorta los bordes:
    /// es el recorrido de la sesión, no una cadena propia.
    #[test]
    fn local_dub_uses_pipeline_verbalized_rate_and_trims_edges() {
        let _g = avi_term::report::test_guard();
        let synth = Arc::new(RecordingDubSynth::default());
        let engines = avi_session::pipeline::SessionEngines {
            stt: Arc::new(FixedDubStt("son las 7:15")),
            vad: None,
            es_to_en: Arc::new(PrefixDubTranslator("EN:")),
            en_to_es: Arc::new(PrefixDubTranslator("ES:")),
            synthesizer: synth.clone(),
        };
        let wrapped = LocalDubSynthesizer {
            engine: synth.clone(),
            reference: Some((PathBuf::from("/tmp/ref.qvoice"), "huella".to_string())),
            temperature: Some(1.25),
        };
        let engines = avi_session::pipeline::SessionEngines {
            synthesizer: Arc::new(wrapped),
            ..engines
        };
        let pcm = vec![0i16; 32_000];
        let sink = Arc::new(DubLocalSink::new(
            Arc::new(PhaseProgress::new()),
            open_delivery(false, true, "Fallo al reproducir el doblaje").expect("entrega"),
            true,
        ));
        let outcome = run_local_dub_with_sink(
            engines,
            avi_session::events::InputLanguage::Es,
            "en",
            "default",
            pcm,
            Arc::new(PhaseProgress::new()),
            sink.clone(),
        )
        .expect("el doblaje local con dobles debe completar");
        assert_eq!(outcome.transcript, "son las 7:15");
        let requests = synth.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        // La temperatura y la referencia inyectadas llegan al motor.
        assert_eq!(request.temperature, Some(1.25));
        assert_eq!(
            request.voice.reference,
            Some((PathBuf::from("/tmp/ref.qvoice"), "huella".to_string()))
        );
        // El texto sintetizado va verbalizado y con el prefijo del traductor.
        let expected_text = avi_core::spoken::spoken_text("EN:son las 7:15", "en");
        assert_eq!(request.text, expected_text);
        assert!(!request.text.contains("7:15"), "{}", request.text);
        // Y la velocidad es la que calcula un controlador nuevo sobre ese
        // mismo texto verbalizado, con el audio completo como original.
        let expected_rate = avi_session::tempo::TempoController::new().plan(
            &expected_text,
            "en",
            32_000.0 / 16_000.0,
            0.0,
        );
        assert_eq!(request.rate, Some(expected_rate));
        // Y el audio que llegó al destino ya viene recortado por el recorrido:
        // el doble entregó 0,5 s de silencio, 10 ms de voz y 0,5 s de
        // silencio; quedan 0,10 s por borde y el tramo de voz intacto.
        let delivered = sink.state.lock().unwrap().delivered_pcm.clone();
        assert_eq!(
            delivered.len(),
            2_400 + 240 + 2_400,
            "el recorte conserva 0,10 s por borde"
        );
        assert!(
            delivered[..2_400].iter().all(|&s| s == 0),
            "borde inicial recortado"
        );
        assert!(
            delivered[2_400..2_640].iter().all(|&s| s == 1_000),
            "el tramo de voz llega intacto"
        );
        assert!(
            delivered[2_640..].iter().all(|&s| s == 0),
            "borde final recortado"
        );
    }

    /// Un fallo de reproducción materializa `playback_failed` y prevalece
    /// sobre cualquier incidencia del segmento: el destino registra el error,
    /// activa la cancelación por la celda y, al cerrar, lo devuelve primero.
    #[test]
    fn playback_failure_prevails_over_segment_incidents() {
        use avi_session::events::IncidentStage;
        use avi_session::pipeline::{PipelineEvent, PipelineSink};
        let _g = avi_term::report::test_guard();
        let progress = Arc::new(PhaseProgress::new());
        let sink = Arc::new(DubLocalSink::new(
            progress.clone(),
            open_delivery(false, true, "Fallo al reproducir el doblaje").expect("entrega"),
            true,
        ));
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        *sink.cancel_cell.lock().unwrap() = Some(cancel.clone());
        // Primero una incidencia de síntesis y luego el fallo de reproducción
        // ya registrado, como lo haría el `emit` ante un `push` fallido.
        sink.emit(PipelineEvent::Incident {
            segment_id: 0,
            stage: IncidentStage::Synthesis,
            reason: "synthesis_failed".to_string(),
            message: "la síntesis falló".to_string(),
        });
        {
            let mut state = sink.state.lock().unwrap();
            state.playback_error = Some(CliError::new(
                ExitCode::Error,
                "playback_failed",
                "Fallo al reproducir el doblaje: sin dispositivo",
            ));
        }
        cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        let err = sink
            .finish(&progress)
            .expect_err("debe fallar por reproducción");
        assert_eq!(err.reason, "playback_failed");
        assert!(
            cancel.load(std::sync::atomic::Ordering::SeqCst),
            "el fallo de reproducción activa la cancelación del recorrido"
        );
    }

    /// `--json` es global: el parser real, ya construido, lo propaga a cada
    /// subcomando hoja, `daemon serve` incluido. La prueba recorre el árbol
    /// entero y nombra la ruta de la hoja que no lo exponga.
    #[test]
    fn every_leaf_subcommand_accepts_json() {
        fn leaves_without_json(cmd: &clap::Command, path: &str, missing: &mut Vec<String>) {
            let mut subcommands = cmd.get_subcommands().peekable();
            if subcommands.peek().is_none() {
                if !cmd.get_arguments().any(|arg| arg.get_id() == "json") {
                    missing.push(path.to_string());
                }
                return;
            }
            for sub in subcommands {
                leaves_without_json(sub, &format!("{path} {}", sub.get_name()), missing);
            }
        }

        let mut cmd = localize_command(Cli::command());
        cmd.build();
        let mut missing = Vec::new();
        leaves_without_json(&cmd, cmd.get_name(), &mut missing);
        assert!(missing.is_empty(), "subcomandos sin --json: {missing:?}");
    }

    /// Cada tipo de rechazo de clap decide su `reason` y un mensaje en español;
    /// `Io` sale como `io_error` y el resto como `usage_error`, también los
    /// tipos que clap añada en el futuro.
    #[test]
    fn clap_rejection_maps_each_kind_to_spanish_text() {
        use clap::error::ErrorKind;
        let usage_kinds = [
            ErrorKind::UnknownArgument,
            ErrorKind::InvalidValue,
            ErrorKind::ValueValidation,
            ErrorKind::MissingRequiredArgument,
            ErrorKind::InvalidSubcommand,
            ErrorKind::MissingSubcommand,
            ErrorKind::ArgumentConflict,
            ErrorKind::TooManyValues,
            ErrorKind::TooFewValues,
            ErrorKind::WrongNumberOfValues,
            ErrorKind::NoEquals,
            ErrorKind::InvalidUtf8,
            ErrorKind::Format,
        ];
        for kind in usage_kinds {
            let mut cmd = Cli::command();
            let err = cmd.error(kind, "mensaje de clap");
            let rejection = clap_rejection(&err);
            assert_eq!(rejection.reason, "usage_error", "{kind:?}");
            assert!(!rejection.message.is_empty(), "{kind:?}");
        }
        let mut cmd = Cli::command();
        let err = cmd.error(ErrorKind::Io, "fallo de escritura");
        let rejection = clap_rejection(&err);
        assert_eq!(rejection.reason, "io_error");
        assert!(!rejection.message.is_empty());
    }

    /// Cada clase de fallo de arranque sale con su código y `reason`, y el
    /// mensaje de puerto ocupado nombra el puerto y `AVI_DAEMON_PORT`.
    #[test]
    fn startup_error_to_cli_maps_each_class() {
        let port = startup_error_to_cli(&daemon::StartupError::PortInUse { port: 8765 });
        assert_eq!(port.code, ExitCode::StateConflict);
        assert_eq!(port.reason, "port_in_use");
        assert!(port.message.contains("8765"), "{}", port.message);
        assert!(port.message.contains("AVI_DAEMON_PORT"), "{}", port.message);

        let voice = startup_error_to_cli(&daemon::StartupError::WarmVoiceMissing {
            voice: "nadie".to_string(),
        });
        assert_eq!(voice.code, ExitCode::NotFound);
        assert_eq!(voice.reason, "voice_not_found");
        assert!(voice.message.contains("nadie"), "{}", voice.message);

        let model = startup_error_to_cli(&daemon::StartupError::ModelMissing {
            message: "falta opus-mt-tc-big-es-en: ejecuta setup".to_string(),
        });
        assert_eq!(model.code, ExitCode::ModelMissing);
        assert_eq!(model.reason, "model_missing");
        assert!(model.message.contains("setup"));

        let failed = startup_error_to_cli(&daemon::StartupError::Failed {
            message: "motor caído".to_string(),
        });
        assert_eq!(failed.code, ExitCode::Error);
        assert_eq!(failed.reason, "startup_failed");
        assert_eq!(failed.message, "motor caído");
    }

    /// `status_body` mapea los estados de `daemon status`: vía libre es solo
    /// `stopped` (fixture intacta), en servicio lleva `pid` y lo de `/health`, y
    /// los restos salen `stopped` con `degraded`.
    #[test]
    fn status_body_maps_daemon_states() {
        use lifecycle::daemon_stop::{DaemonState, Degradation};
        // stopped: solo `daemon` (schema_version lo añade emit_raw_json).
        let stopped = status_body(DaemonState::Stopped, None);
        assert_eq!(stopped, json!({ "daemon": "stopped" }));

        // running con PID y warm, sin warm_error.
        let health = json!({ "status": "ready", "engine": "rust_native", "warm": "warm" });
        let running = status_body(DaemonState::Running { pid: 42 }, Some(&health));
        assert_eq!(
            running,
            json!({ "daemon": "running", "pid": 42, "engine": "rust_native", "warm": "warm" })
        );

        // running + warm_failed con causa.
        let failed_health =
            json!({ "engine": "rust_native", "warm": "warm_failed", "warm_error": "boom" });
        let failed = status_body(DaemonState::Running { pid: 42 }, Some(&failed_health));
        assert_eq!(failed["warm"], "warm_failed");
        assert_eq!(failed["warm_error"], "boom");

        // restos: `stopped` con el código del resto.
        let degraded = status_body(DaemonState::Degraded(Degradation::Unresponsive), None);
        assert_eq!(
            degraded,
            json!({ "daemon": "stopped", "degraded": "unresponsive" })
        );
        let invalid = status_body(DaemonState::Degraded(Degradation::InvalidPidfile), None);
        assert_eq!(
            invalid,
            json!({ "daemon": "stopped", "degraded": "invalid_pidfile" })
        );
    }

    /// El texto de `daemon status` describe el calentamiento en español y no imprime
    /// ningún valor del contrato `--json`.
    #[test]
    fn status_line_describes_warmup_in_spanish() {
        use lifecycle::daemon_stop::{DaemonState, Degradation};
        let line = |warm: Option<&str>| {
            let health = warm.map(|w| json!({ "engine": "rust_native", "warm": w }));
            status_line(
                DaemonState::Running { pid: 1234 },
                health.as_ref(),
                "127.0.0.1:8765",
            )
        };
        let cases = [
            (Some("warming"), "motor calentándose"),
            (Some("warm"), "motor listo"),
            (Some("warm_failed"), "falló el calentamiento del motor"),
            (Some("otro"), "estado del motor desconocido"),
        ];
        for (warm, text) in cases {
            let expected = format!("Daemon: en marcha (pid 1234, puerto 8765, {text}).");
            assert_eq!(line(warm), expected);
            assert!(!line(warm).contains("rust_native"));
            assert!(!line(warm).contains("warm_"));
        }
        let absent = status_line(DaemonState::Running { pid: 1234 }, None, "127.0.0.1:8765");
        assert_eq!(
            absent,
            "Daemon: en marcha (pid 1234, puerto 8765, estado del motor desconocido)."
        );
        assert_eq!(
            status_line(DaemonState::Stopped, None, "127.0.0.1:8765"),
            "Daemon: detenido."
        );
        let degraded = status_line(
            DaemonState::Degraded(Degradation::Unresponsive),
            None,
            "127.0.0.1:8765",
        );
        assert!(degraded.starts_with("Daemon: detenido, con restos que retirará `daemon start`: "));
        assert!(degraded.ends_with('.'));
        assert_eq!(
            status_line(
                DaemonState::Degraded(Degradation::InvalidPidfile),
                None,
                "127.0.0.1:8765"
            ),
            "Daemon: detenido, con restos que retirará `daemon start`: daemon.pid no es válido y no hay un daemon que lo respalde."
        );
    }

    /// El estado de la parada sale del `was_running` del motor: sin ejecución
    /// previa es `not_running`, con ella `shutdown_sent`. La parada completa
    /// (`daemon_fully_stopped`) la verifica el motor en `StopOutcome`.
    #[test]
    fn stop_status_follows_was_running_from_engine() {
        assert_eq!(stop_status(false), "not_running");
        assert_eq!(stop_status(true), "shutdown_sent");
    }

    /// El fallo de la parada tiene `status` propio, distinto de los de éxito:
    /// `still_running` dice que no concluyó, sin afirmar un apagado que no ocurrió.
    #[test]
    fn stop_failure_status_is_still_running() {
        assert_eq!(stop_failed_status(), "still_running");
    }

    /// `process_stream_line` clasifica cada línea NDJSON sin reloj
    /// (determinista): `result` se entrega, `error` se mapea por reason con la
    /// tabla única, `started`/latidos se ignoran y el NDJSON inválido falla ruidoso.
    #[test]
    fn process_stream_line_classifies_events() {
        let r = process_stream_line(r#"{"event":"result","name":"v","precomputed":true}"#)
            .expect("result no falla");
        assert_eq!(r.expect("result se entrega")["name"], "v");
        for line in [
            r#"{"event":"started","name":"v"}"#,
            r#"{"event":"heartbeat","stage":"clone"}"#,
            r#"{"event":"progress","stage":"loading_voice"}"#,
            "",
            "   ",
        ] {
            assert!(
                process_stream_line(line)
                    .expect("no-final no falla")
                    .is_none(),
                "línea no-final se ignora: {:?}",
                line
            );
        }
        let e =
            process_stream_line(r#"{"event":"error","reason":"voice_exists","message":"existe"}"#)
                .expect_err("error debe fallar");
        assert_eq!(e.code, ExitCode::StateConflict);
        assert_eq!(e.reason, "voice_exists");
        assert!(
            process_stream_line("{no json").is_err(),
            "NDJSON inválido falla ruidoso"
        );
    }

    /// Sirve una secuencia NDJSON programada sobre HTTP plano en loopback para
    /// ejercitar `consume_ndjson_stream` sin daemon (doble determinista).
    /// `hold_secs`: si es `Some`, tras escribir `lines` la conexión se
    /// retiene abierta ese tiempo (caso de atasco); si es `None`, se cierra
    /// (éxito, fallo o truncado según `lines`). Emite cada línea por separado
    /// para permitir comprobar la lectura incremental. Sin `content-length`:
    /// cuerpo hasta cierre de conexión.
    async fn serve_programmed_sequence(lines: Vec<String>, hold_secs: Option<u64>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind efímero");
        let addr = listener.local_addr().expect("addr").to_string();
        tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut buf = vec![0u8; 8192];
            let mut read = 0;
            loop {
                let n = sock.read(&mut buf[read..]).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                read += n;
                if buf[..read].windows(4).any(|w| w == b"\r\n\r\n") || read >= buf.len() {
                    break;
                }
            }
            let header = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\n{}: {}\r\nconnection: close\r\n\r\n",
                avi_shared::paths::DAEMON_SCHEMA_HEADER,
                avi_core::json_emitter::DAEMON_SCHEMA_VERSION
            );
            if sock.write_all(header.as_bytes()).await.is_err() {
                return;
            }
            for line in lines {
                if sock
                    .write_all(format!("{line}\n").as_bytes())
                    .await
                    .is_err()
                {
                    return;
                }
                if sock.flush().await.is_err() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(75)).await;
            }
            if let Some(s) = hold_secs {
                tokio::time::sleep(std::time::Duration::from_secs(s)).await;
            }
        });
        addr
    }

    /// Sirve una única respuesta HTTP con el estado y el cuerpo JSON elegidos, para
    /// obtener un `reqwest::Response` de error sin daemon (doble determinista).
    async fn serve_status_json(status: u16, body: Value) -> reqwest::Response {
        serve_status_raw(status, body.to_string()).await
    }

    /// Igual que `serve_status_json` pero con el cuerpo textual indicado, que
    /// puede no ser JSON.
    async fn serve_status_raw(status: u16, body: String) -> reqwest::Response {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind efímero");
        let addr = listener.local_addr().expect("addr").to_string();
        tokio::spawn(async move {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let mut buf = vec![0u8; 8192];
            let mut read = 0;
            loop {
                let n = sock.read(&mut buf[read..]).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                read += n;
                if buf[..read].windows(4).any(|w| w == b"\r\n\r\n") || read >= buf.len() {
                    break;
                }
            }
            let response = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(response.as_bytes()).await;
        });
        reqwest::Client::new()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .expect("respuesta del doble")
    }

    /// Un 500 de `/transcribe` con `transcription_failed` sale con 10 y conserva el
    /// `reason` del cuerpo.
    #[tokio::test]
    async fn daemon_error_from_response_maps_transcription_failed() {
        let resp = serve_status_json(
            500,
            json!({ "status": "error", "reason": "transcription_failed", "message": "fallo" }),
        )
        .await;
        let err = daemon_error_from_response(resp).await;
        assert_eq!(err.code.code(), 10);
        assert_eq!(err.reason, "transcription_failed");
    }

    /// Un 404 con `model_missing` sale con 4, sin importar el estado HTTP.
    #[tokio::test]
    async fn daemon_error_from_response_maps_model_missing() {
        let resp = serve_status_json(
            404,
            json!({ "error": "model_missing", "reason": "model_missing", "message": "falta" }),
        )
        .await;
        let err = daemon_error_from_response(resp).await;
        assert_eq!(err.code.code(), 4);
        assert_eq!(err.reason, "model_missing");
    }

    /// Un 503 con `engines_reserved` sale con 6 y conserva el `reason`: la CLI no
    /// reintenta la operación en el proceso local.
    #[tokio::test]
    async fn daemon_error_from_response_maps_engines_reserved() {
        let resp = serve_status_json(
            503,
            json!({ "status": "error", "reason": "engines_reserved", "message": "reservados" }),
        )
        .await;
        let err = daemon_error_from_response(resp).await;
        assert_eq!(err.code.code(), 6);
        assert_eq!(err.reason, "engines_reserved");
    }

    /// Un 404 sin `reason` ni `error` es una ruta ausente (el daemon en marcha es de
    /// otro binario, o su build no incluye la función de la ruta): falla de forma
    /// explícita como `daemon_error` (exit 1) con un mensaje que nombra ambas causas.
    #[tokio::test]
    async fn daemon_error_from_response_maps_bare_404_to_restart_hint() {
        let resp = serve_status_json(404, json!({})).await;
        let err = daemon_error_from_response(resp).await;
        assert_eq!(err.code.code(), 1);
        assert_eq!(err.reason, "daemon_error");
        // La orden de reinicio no va en el mensaje: es la solución de `daemon_error`.
        assert_eq!(
            err.message,
            "El daemon no expone esta ruta (HTTP 404): es anterior a este programa o no incluye la función."
        );
        assert!(avi_core::exit_codes::solution_for(&err.reason)
            .is_some_and(|s| s.contains("ai-voice-interconnector daemon restart")));
    }

    /// Un cuerpo de error que no es JSON se reporta con su inicio en el mensaje.
    #[tokio::test]
    async fn daemon_error_from_response_includes_start_of_non_json_body() {
        let resp = serve_status_raw(502, "<html>bad gateway</html>".to_string()).await;
        let err = daemon_error_from_response(resp).await;
        assert_eq!(err.code.code(), 1);
        assert_eq!(err.reason, "daemon_error");
        assert!(
            err.message.contains("<html>bad gateway</html>") && err.message.contains("502"),
            "mensaje sin el inicio del cuerpo: {}",
            err.message
        );
    }

    /// Un evento `error` del stream de síntesis con `model_missing` sale con 4.
    #[test]
    fn stream_error_event_maps_model_missing() {
        let err = stream_error_event(
            &json!({ "event": "error", "reason": "model_missing", "message": "falta" }),
        );
        assert_eq!(err.code.code(), 4);
        assert_eq!(err.reason, "model_missing");
    }

    /// Un evento `error` del stream con `engines_reserved` sale con 6.
    #[test]
    fn stream_error_event_maps_engines_reserved() {
        let err = stream_error_event(
            &json!({ "event": "error", "reason": "engines_reserved", "message": "reservados" }),
        );
        assert_eq!(err.code.code(), 6);
        assert_eq!(err.reason, "engines_reserved");
    }

    /// El consumo entrega el evento final tras la secuencia
    /// `started` → latidos → `result` (doble con secuencia de éxito).
    #[tokio::test]
    async fn consume_ndjson_stream_returns_final_event() {
        let addr = serve_programmed_sequence(
            vec![
                r#"{"event":"started","name":"v"}"#.to_string(),
                r#"{"event":"heartbeat","stage":"clone"}"#.to_string(),
                r#"{"event":"result","name":"v","speech":"s","precomputed":true}"#.to_string(),
            ],
            None,
        )
        .await;
        let client = daemon_client().expect("cliente HTTP del daemon");
        let resp = client
            .post(format!("http://{}/voices/clone", addr))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let val = consume_ndjson_stream(resp, StreamResult::Clone, &progress, &mut RejectAudio)
            .await
            .expect("la secuencia de éxito entrega el final");
        assert_eq!(val["event"], "result");
        assert_eq!(val["name"], "v");
        assert_eq!(val["precomputed"], true);
    }

    /// El doblaje recibe `transcript` y `translation` entre los eventos de
    /// progreso y los consume sin error, y el final sigue siendo el `result`.
    #[tokio::test]
    async fn consume_ndjson_stream_dub_accepts_transcript_and_translation() {
        let addr = serve_programmed_sequence(
            vec![
                r#"{"event":"started"}"#.to_string(),
                r#"{"event":"progress","stage":"transcribe"}"#.to_string(),
                r#"{"event":"transcript","text":"hola mundo"}"#.to_string(),
                r#"{"event":"progress","stage":"translate"}"#.to_string(),
                r#"{"event":"translation","text":"hello world"}"#.to_string(),
                r#"{"event":"result","status":"dubbed","text":"hola mundo","translated":"hello world"}"#
                    .to_string(),
            ],
            None,
        )
        .await;
        let client = daemon_client().expect("cliente HTTP del daemon");
        let resp = client
            .post(format!("http://{}/dub", addr))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let val = consume_ndjson_stream(
            resp,
            StreamResult::Dub,
            &progress,
            &mut CollectingAudio::default(),
        )
        .await
        .expect("la secuencia del doblaje entrega el final");
        assert_eq!(val["event"], "result");
        assert_eq!(val["translated"], "hello world");
        let _elapsed = progress.close();
    }

    /// Un `transcript` sin `text` es un protocolo inválido del daemon.
    #[tokio::test]
    async fn consume_ndjson_stream_dub_rejects_transcript_without_text() {
        let addr = serve_programmed_sequence(
            vec![
                r#"{"event":"started"}"#.to_string(),
                r#"{"event":"transcript"}"#.to_string(),
            ],
            None,
        )
        .await;
        let client = daemon_client().expect("cliente HTTP del daemon");
        let resp = client
            .post(format!("http://{}/dub", addr))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let err = consume_ndjson_stream(
            resp,
            StreamResult::Dub,
            &progress,
            &mut CollectingAudio::default(),
        )
        .await
        .expect_err("falta el texto");
        assert_eq!(err.reason, "daemon_error");
        let _elapsed = progress.close();
    }

    /// Receptor de pruebas: guarda los fragmentos y dice que ya suena tras el primero.
    #[derive(Default)]
    struct CollectingAudio {
        chunks: Vec<Vec<i16>>,
        /// Orden de las llamadas al receptor: `push` y `finished` (fin de la
        /// síntesis).
        calls: Vec<&'static str>,
    }

    impl AudioReceiver for CollectingAudio {
        fn push(&mut self, pcm: &[i16]) -> Result<(), CliError> {
            self.calls.push("push");
            self.chunks.push(pcm.to_vec());
            Ok(())
        }

        fn started(&self) -> bool {
            !self.chunks.is_empty()
        }

        fn observe(&mut self, _progress: &PhaseProgress) {}

        fn synthesis_finished(&mut self, _progress: &PhaseProgress) {
            self.calls.push("finished");
        }
    }

    /// Línea NDJSON de un evento `audio` con estas muestras.
    fn audio_event(samples: &[i16]) -> String {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        json!({
            "event": "audio",
            "pcm_b64": base64::engine::general_purpose::STANDARD.encode(bytes),
        })
        .to_string()
    }

    /// Consume la secuencia programada de `/synthesize` con un receptor dado.
    async fn consume_synthesis(
        lines: Vec<String>,
        audio: &mut dyn AudioReceiver,
    ) -> Result<Value, CliError> {
        let addr = serve_programmed_sequence(lines, None).await;
        let resp = daemon_client()
            .expect("cliente HTTP del daemon")
            .post(format!("http://{addr}/synthesize"))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let result = consume_ndjson_stream(resp, StreamResult::Synthesize, &progress, audio).await;
        let _elapsed = progress.close();
        result
    }

    /// Los eventos `audio` llegan al receptor en orden mientras la respuesta sigue
    /// abierta, y el resultado final no lleva el audio.
    #[tokio::test]
    async fn consume_ndjson_stream_synthesis_delivers_audio_events_in_order() {
        let mut audio = CollectingAudio::default();
        let val = consume_synthesis(
            vec![
                r#"{"event":"started","voice":"v"}"#.to_string(),
                r#"{"event":"heartbeat","stage":"warming"}"#.to_string(),
                r#"{"event":"progress","stage":"synthesis"}"#.to_string(),
                audio_event(&[1, 2, 3]),
                r#"{"event":"heartbeat","stage":"synthesis"}"#.to_string(),
                audio_event(&[-4, 5]),
                r#"{"event":"result","translated":"hola","work_ms":10}"#.to_string(),
            ],
            &mut audio,
        )
        .await
        .expect("la secuencia termina con result");
        assert_eq!(val["translated"], "hola");
        assert!(val.get("audio_b64").is_none());
        assert_eq!(audio.chunks, vec![vec![1, 2, 3], vec![-4, 5]]);
        assert_eq!(
            audio.calls.last(),
            Some(&"finished"),
            "el evento result cierra la síntesis para el receptor"
        );
    }

    /// Una espera de turno es texto vivo de la etapa de síntesis: no la cierra
    /// como hecha, y la síntesis solo se da por terminada al llegar `result`,
    /// después de todos los fragmentos.
    #[tokio::test]
    async fn consume_ndjson_stream_queued_wait_does_not_finish_synthesis() {
        let addr = serve_programmed_sequence(
            vec![
                r#"{"event":"started","voice":"v"}"#.to_string(),
                r#"{"event":"progress","stage":"queued"}"#.to_string(),
                r#"{"event":"heartbeat","stage":"queued"}"#.to_string(),
                r#"{"event":"progress","stage":"synthesis"}"#.to_string(),
                audio_event(&[1, 2, 3]),
                audio_event(&[4]),
                r#"{"event":"result","translated":"hola","work_ms":10}"#.to_string(),
            ],
            None,
        )
        .await;
        let resp = daemon_client()
            .expect("cliente HTTP del daemon")
            .post(format!("http://{addr}/synthesize"))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let mut audio = CollectingAudio::default();
        consume_ndjson_stream(resp, StreamResult::Synthesize, &progress, &mut audio)
            .await
            .expect("la secuencia termina con result");
        assert_eq!(audio.calls, vec!["push", "push", "finished"]);
        let _elapsed = progress.close();
    }

    /// Un `error` tras eventos `audio` ya entregados es un error ruidoso con su
    /// `reason`: nunca se da por buena una entrega parcial.
    #[tokio::test]
    async fn consume_ndjson_stream_error_after_audio_events_is_reported() {
        let mut audio = CollectingAudio::default();
        let err = consume_synthesis(
            vec![
                r#"{"event":"started","voice":"v"}"#.to_string(),
                audio_event(&[1, 2]),
                r#"{"event":"error","reason":"synthesis_failed","message":"se cortó"}"#.to_string(),
            ],
            &mut audio,
        )
        .await
        .expect_err("el error del stream se propaga");
        assert_eq!(err.reason, "synthesis_failed");
        assert_eq!(
            audio.chunks,
            vec![vec![1, 2]],
            "lo recibido antes ya se entregó"
        );
    }

    /// Un `pcm_b64` que no es base64, un evento sin `pcm_b64` o un PCM de longitud
    /// impar son un protocolo inválido del daemon.
    #[tokio::test]
    async fn consume_ndjson_stream_rejects_invalid_audio_events() {
        for event in [
            r#"{"event":"audio","pcm_b64":"%%%no-base64%%%"}"#,
            r#"{"event":"audio"}"#,
            r#"{"event":"audio","pcm_b64":"AAAA"}"#,
        ] {
            let mut audio = CollectingAudio::default();
            let err = consume_synthesis(
                vec![
                    r#"{"event":"started","voice":"v"}"#.to_string(),
                    event.to_string(),
                    r#"{"event":"result","translated":"hola"}"#.to_string(),
                ],
                &mut audio,
            )
            .await
            .expect_err("el evento audio inválido es un error");
            assert_eq!(err.reason, "daemon_error", "{event}");
            assert!(audio.chunks.is_empty(), "{event}");
        }
    }

    /// Un stream que no debe traer audio (clonado) rechaza el evento `audio`.
    #[tokio::test]
    async fn consume_ndjson_stream_without_audio_receiver_rejects_audio_events() {
        let addr = serve_programmed_sequence(
            vec![
                r#"{"event":"started","name":"v"}"#.to_string(),
                audio_event(&[1, 2]),
                r#"{"event":"result","name":"v"}"#.to_string(),
            ],
            None,
        )
        .await;
        let resp = daemon_client()
            .expect("cliente HTTP del daemon")
            .post(format!("http://{addr}/voices/clone"))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let err = consume_ndjson_stream(resp, StreamResult::Clone, &progress, &mut RejectAudio)
            .await
            .expect_err("el clonado no admite audio");
        assert_eq!(err.reason, "daemon_error");
        let _elapsed = progress.close();
    }

    /// Sin reproductor, la entrega acumula los fragmentos y no informa de
    /// reproducción: ni primer sonido ni cortes.
    #[test]
    fn stream_delivery_without_player_accumulates_the_audio() {
        let _g = avi_term::report::test_guard();
        let mut delivery =
            open_delivery(false, true, "Fallo al reproducir").expect("sin reproductor");
        assert!(!delivery.started());
        delivery.push(&[1, 2]).expect("acumular");
        delivery.push(&[3]).expect("acumular");
        let stats = delivery.finish(&PhaseProgress::new()).expect("terminar");
        assert_eq!(stats.pcm, vec![1, 2, 3]);
        assert_eq!(stats.first_audio_ms, None);
        assert_eq!(stats.latency_ms, None);
        assert_eq!(stats.stalls, 0);
    }

    /// Registro de la última etapa abierta con la etiqueta de `stage`.
    fn record_of(
        snapshot: &avi_term::report::Snapshot,
        stage: &stage::Stage,
    ) -> avi_term::report::StageRecord {
        snapshot
            .stages
            .iter()
            .rev()
            .find(|record| record.label == stage.label)
            .cloned()
            .expect("la etapa está en el registro")
    }

    /// El primer audio es una sola medida, `first_audio_at − inicio de synthesizing`:
    /// `playing` empieza en la primera muestra, `synthesizing` se cierra al
    /// terminar la síntesis y el dato de la fila, el extra del cierre y el
    /// valor del JSON son el mismo número.
    #[test]
    fn overlapped_stages_share_a_single_first_audio_measure() {
        use std::time::Duration;
        let _g = avi_term::report::test_guard();
        let progress = PhaseProgress::new();
        progress.phase(&stage::SYNTHESIZING);
        let began = record_of(&avi_term::report::snapshot(), &stage::SYNTHESIZING).start;
        let first_audio_at = began + Duration::from_millis(600);
        let synthesis_end = began + Duration::from_millis(1400);
        let playback_end = began + Duration::from_millis(3500);
        let sounding = |stalls| audio::PlaybackStats {
            first_audio_at: Some(first_audio_at),
            stalls,
        };

        let mut stages = SynthesisStages::default();
        stages.observe(&progress, sounding(0));
        stages.synthesis_finished(&progress, sounding(0), synthesis_end);
        stages.playback_finished(&progress, sounding(1), playback_end);

        let snapshot = avi_term::report::snapshot();
        let synthesis = record_of(&snapshot, &stage::SYNTHESIZING);
        let playing = record_of(&snapshot, &stage::PLAYING);
        assert_eq!(synthesis.end, Some(synthesis_end));
        assert_eq!(synthesis.note.as_deref(), Some("primer audio 0,6 s"));
        assert_eq!(playing.start, first_audio_at);
        assert_eq!(playing.end, Some(playback_end));
        assert_eq!(
            playing.note.as_deref(),
            Some("en paralelo con la síntesis · 1 corte")
        );
        let first_audio = first_audio_offset(&snapshot, first_audio_at);
        assert_eq!(first_audio, Some(Duration::from_millis(600)));
        let latency = latency_offset(&snapshot, first_audio_at);
        assert_eq!(
            latency, first_audio,
            "sin fase de entrada la latencia cuenta desde la primera etapa visible, la síntesis"
        );
        assert_eq!(
            streaming_closing_extras(latency.map(|d| d.as_millis() as u64), 1),
            vec!["latencia 0,6 s".to_string(), "1 corte".to_string()],
        );
        let _elapsed = progress.close();
    }

    /// La latencia cuenta desde que termina la fase de entrada, no desde que
    /// abre la síntesis: lo que dura la grabación no es espera.
    #[test]
    fn latency_counts_from_the_end_of_the_input_phase() {
        use std::time::Duration;
        let _g = avi_term::report::test_guard();
        avi_term::report::declare(Pipeline::new(vec![
            phase_spec("input", "Entrada", vec![&stage::CAPTURING]),
            phase_spec("voice", "Voz", vec![&stage::SYNTHESIZING]),
        ]));
        let progress = PhaseProgress::new();
        progress.phase(&stage::CAPTURING);
        progress.phase(&stage::SYNTHESIZING);
        let snapshot = avi_term::report::snapshot();
        let capture_end = record_of(&snapshot, &stage::CAPTURING)
            .end
            .expect("la grabación se cerró al abrir la síntesis");
        let synthesis_start = record_of(&snapshot, &stage::SYNTHESIZING).start;
        let first_audio_at = synthesis_start + Duration::from_millis(600);
        let expected = first_audio_at.saturating_duration_since(capture_end);
        assert_eq!(
            latency_offset(&snapshot, first_audio_at),
            Some(Duration::from_millis(expected.as_millis() as u64))
        );
        assert_eq!(
            first_audio_offset(&snapshot, first_audio_at),
            Some(Duration::from_millis(600))
        );
        let _elapsed = progress.close();
    }

    /// Si la síntesis termina antes de que suene la primera muestra,
    /// `playing` se abre después de cerrarla y no lleva el dato «en
    /// paralelo con la síntesis».
    #[test]
    fn playback_opened_after_the_synthesis_has_no_parallel_note() {
        use std::time::Duration;
        let _g = avi_term::report::test_guard();
        let progress = PhaseProgress::new();
        progress.phase(&stage::SYNTHESIZING);
        let began = record_of(&avi_term::report::snapshot(), &stage::SYNTHESIZING).start;
        let first_audio_at = began + Duration::from_millis(900);
        let synthesis_end = began + Duration::from_millis(500);
        let silent = audio::PlaybackStats {
            first_audio_at: None,
            stalls: 0,
        };

        let mut stages = SynthesisStages::default();
        stages.synthesis_finished(&progress, silent, synthesis_end);
        let sounding = audio::PlaybackStats {
            first_audio_at: Some(first_audio_at),
            stalls: 0,
        };
        stages.playback_finished(&progress, sounding, began + Duration::from_millis(2000));

        let snapshot = avi_term::report::snapshot();
        let synthesis = record_of(&snapshot, &stage::SYNTHESIZING);
        let playing = record_of(&snapshot, &stage::PLAYING);
        assert_eq!(synthesis.end, Some(synthesis_end));
        assert_eq!(
            synthesis.note, None,
            "aún no había primer audio al cerrarla"
        );
        assert_eq!(playing.start, first_audio_at);
        assert_eq!(playing.note, None);
        let _elapsed = progress.close();
    }

    /// La traducción pura fija la etapa del catálogo y el detalle de cada etapa
    /// del daemon; `progress` y `heartbeat` de una misma etapa comparten
    /// etiqueta (clave de racionado) y detalle. Las esperas de la síntesis son
    /// la misma etapa `SYNTHESIZING` con otro detalle.
    #[test]
    fn stream_event_phase_maps_stages_and_rate_limits_by_stage() {
        let cases = [
            (
                "warming",
                &stage::SYNTHESIZING,
                Some(stage::SYNTHESIS_WARMING_DETAIL),
            ),
            (
                "queued",
                &stage::SYNTHESIZING,
                Some(stage::SYNTHESIS_QUEUED_DETAIL),
            ),
            (
                "loading_voice",
                &stage::SYNTHESIZING,
                Some(stage::SYNTHESIS_LOADING_VOICE_DETAIL),
            ),
            ("synthesis", &stage::SYNTHESIZING, None),
            ("denoise_queue", &stage::DENOISE_QUEUE, None),
            ("denoise", &stage::DENOISING, None),
            ("clone", &stage::CLONING, Some(stage::CLONING_DETAIL)),
            ("save", &stage::SAVING_VOICE, None),
            ("transcribe", &stage::TRANSCRIBING, None),
            ("translate", &stage::TRANSLATING, None),
        ];
        for (daemon_stage, expected_stage, expected_detail) in cases {
            let expected = Some((expected_stage, expected_detail));
            let heartbeat = json!({ "event": "heartbeat", "stage": daemon_stage });
            let progress_event = json!({ "event": "progress", "stage": daemon_stage });
            assert_eq!(
                stream_event_phase(&heartbeat),
                expected,
                "latido de {daemon_stage}"
            );
            assert_eq!(
                stream_event_phase(&progress_event),
                stream_event_phase(&heartbeat),
                "ambos eventos racionan por etapa"
            );
        }
        assert!(stream_event_phase(&json!({ "event": "heartbeat", "stage": "unknown" })).is_none());
        assert!(stream_event_phase(&json!({ "event": "progress", "stage": "unknown" })).is_none());
        assert!(stream_event_phase(&json!({ "event": "result" })).is_none());
    }

    /// El evento `started` anuncia la etapa de inicio, sin leer ninguna clave de
    /// la operación: la línea de contexto ya dice qué comando corre.
    #[test]
    fn started_maps_to_the_started_stage_for_every_command() {
        let event = json!({ "event": "started", "operation": "otra cosa" });
        assert_eq!(stream_event_phase(&event), Some((&stage::STARTED, None)));
    }

    /// El daemon es un detalle de ruta: ningún texto del catálogo lleva un
    /// sufijo de ruta y todos los gerundios terminan en «…».
    #[test]
    fn no_phase_text_mentions_the_route() {
        let all = [
            &stage::VALIDATING,
            &stage::STARTED,
            &stage::DENOISE_QUEUE,
            &stage::SAVING_AUDIO,
            &stage::SAVING_VOICE,
            &stage::CHECKING,
            &stage::READING,
            &stage::CAPTURING,
            &stage::DENOISING,
            &stage::TRANSCRIBING,
            &stage::TRANSLATING,
            &stage::SYNTHESIZING,
            &stage::PLAYING,
            &stage::CLONING,
            &stage::WARMING,
            &stage::REMOVING,
            &stage::STOPPING,
            &stage::STARTING,
            &stage::DOWNLOADING,
            &stage::VERIFYING,
            &stage::REPLACING,
            &stage::COPYING,
            &stage::PATH_ADD,
            &stage::PATH_REVERT,
            &stage::RECEIPT,
            &stage::STATE,
            &stage::PROGRAM,
            &stage::LOCKS,
            &stage::CLEANING,
            &stage::REPAIRING,
        ];
        for stage in all {
            assert!(
                !stage.active.contains("(daemon)"),
                "texto con sufijo de ruta: {}",
                stage.active
            );
            assert!(
                stage.active.ends_with('…'),
                "texto sin cierre «…»: {}",
                stage.active
            );
        }
        for detail in [
            stage::SYNTHESIS_QUEUED_DETAIL,
            stage::SYNTHESIS_WARMING_DETAIL,
            stage::SYNTHESIS_LOADING_VOICE_DETAIL,
            stage::CLONING_DETAIL,
        ] {
            assert!(
                !detail.contains("(daemon)"),
                "detalle con sufijo de ruta: {detail}"
            );
        }
    }

    /// El evento de fallo del stream se mapea por reason (doble con
    /// secuencia de fallo), sin esperar al failsafe total.
    #[tokio::test]
    async fn consume_ndjson_stream_maps_failure_event() {
        let addr = serve_programmed_sequence(
            vec![
                r#"{"event":"started","name":"v"}"#.to_string(),
                r#"{"event":"error","reason":"voice_exists","message":"existe"}"#.to_string(),
            ],
            None,
        )
        .await;
        let client = daemon_client().expect("cliente HTTP del daemon");
        let resp = client
            .post(format!("http://{}/voices/clone", addr))
            .send()
            .await
            .expect("el doble debe responder");
        let start = std::time::Instant::now();
        let progress = PhaseProgress::new();
        let e = consume_ndjson_stream(resp, StreamResult::Clone, &progress, &mut RejectAudio)
            .await
            .expect_err("el evento de fallo debe fallar");
        assert_eq!(e.code, ExitCode::StateConflict);
        assert_eq!(e.reason, "voice_exists");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "el fallo explícito no espera techos: {:?}",
            start.elapsed()
        );
    }

    /// El stream atascado (cabeceras sin eventos) dispara el timeout de
    /// inactividad de 1500 ms (doble con secuencia de atasco), no el failsafe.
    #[tokio::test]
    async fn consume_ndjson_stream_detects_stall_by_inactivity() {
        let addr = serve_programmed_sequence(vec![], Some(3)).await;
        let client = daemon_client().expect("cliente HTTP del daemon");
        let resp = client
            .post(format!("http://{}/voices/clone", addr))
            .send()
            .await
            .expect("el doble debe responder cabeceras");
        let start = std::time::Instant::now();
        let progress = PhaseProgress::new();
        let e = consume_ndjson_stream(resp, StreamResult::Clone, &progress, &mut RejectAudio)
            .await
            .expect_err("el atasco debe fallar");
        assert_eq!(e.code, ExitCode::DaemonUnreachable);
        assert_eq!(e.reason, "daemon_unreachable");
        let elapsed = start.elapsed();
        assert!(
            elapsed >= std::time::Duration::from_millis(1500),
            "debe agotar la inactividad: {:?}",
            elapsed
        );
        assert!(
            elapsed < std::time::Duration::from_secs(30),
            "no debe llegar al failsafe ni al retén: {:?}",
            elapsed
        );
    }

    /// El stream truncado tras `started` (cierre sin evento final) falla
    /// ruidoso como `daemon_error`, nunca como éxito parcial.
    #[tokio::test]
    async fn consume_ndjson_stream_fails_if_truncated_without_final() {
        let addr =
            serve_programmed_sequence(vec![r#"{"event":"started","name":"v"}"#.to_string()], None)
                .await;
        let client = daemon_client().expect("cliente HTTP del daemon");
        let resp = client
            .post(format!("http://{}/voices/clone", addr))
            .send()
            .await
            .expect("el doble debe responder");
        let progress = PhaseProgress::new();
        let e = consume_ndjson_stream(resp, StreamResult::Clone, &progress, &mut RejectAudio)
            .await
            .expect_err("el truncado debe fallar");
        assert_eq!(e.code, ExitCode::Error);
        assert_eq!(e.reason, "daemon_error");
    }

    /// Escribe un WAV válido (mono 16 kHz) en `path`, para que el almacén de
    /// locuciones pueda leer su duración al guardar.
    fn write_test_wav(path: &std::path::Path) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).expect("crear el WAV de prueba");
        for sample in 0i16..64 {
            writer
                .write_sample(sample)
                .expect("escribir la muestra del WAV de prueba");
        }
        writer.finalize().expect("cerrar el WAV de prueba");
    }

    /// Lector de opciones del menú `--play` con las respuestas programadas: cada
    /// respuesta se consume una vez; al agotarse, la lectura devuelve EOF.
    fn scripted_reader(
        responses: Vec<&'static str>,
    ) -> impl FnMut(&mut String) -> std::io::Result<usize> {
        let mut responses = responses.into_iter();
        move |line: &mut String| {
            match responses.next() {
                Some(response) => {
                    line.push_str(response);
                    line.push('\n');
                    Ok(response.len() + 1)
                }
                // Sin más respuestas: EOF.
                None => Ok(0),
            }
        }
    }

    /// Reproducción de mentira del menú `--play`: cuenta las reproducciones y
    /// no toca la placa de sonido.
    fn fake_playback(
        counter: &std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) -> impl FnMut(&std::path::Path) -> Result<(), CliError> {
        let counter = counter.clone();
        move |_wav: &std::path::Path| {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    /// Prepara almacenes de voces y de locuciones aislados y un WAV temporal
    /// válido, y los devuelve con el directorio temporal que los respalda.
    fn menu_fixture() -> (tempfile::TempDir, VoiceStore, SpeechStore, PathBuf) {
        let dir = tempfile::Builder::new()
            .prefix(avi_shared::paths::MENU_SANDBOX_PREFIX)
            .tempdir()
            .expect("directorio temporal de prueba");
        let voices = VoiceStore::at(dir.path().join("voices"));
        let store = SpeechStore::at(dir.path().join("speech"));
        let wav = dir.path().join("toma.wav");
        write_test_wav(&wav);
        (dir, voices, store, wav)
    }

    /// La opción 1 reproduce de nuevo el WAV y vuelve a ofrecer el menú; la 2
    /// guarda la locución y devuelve la ruta persistida.
    #[test]
    fn play_menu_option_one_replays_and_option_two_saves() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["1", "2"]);
        let mut playback = fake_playback(&plays);

        let decision = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect("el menú no debe fallar");

        // Solo la de la opción 1: la toma inicial ya sonó mientras se sintetizaba.
        assert_eq!(plays.load(std::sync::atomic::Ordering::SeqCst), 1);
        match decision {
            PlayDecision::Saved(avi_store::Persisted::Saved(saved)) => {
                // La ruta guardada es la del almacén, no la del temporal.
                assert_eq!(
                    saved,
                    store.audio_path(
                        &VoiceName::parse("voz").unwrap(),
                        &Label::parse("etiqueta").unwrap()
                    )
                );
                assert!(
                    saved.is_file(),
                    "el audio sintetizado guardado debe existir"
                );
            }
            other => panic!("se esperaba guardar, no: {other:?}"),
        }
        // El texto de la locución guardada es el texto final, no el de la WAV.
        let entry = store
            .find(
                &VoiceName::parse("voz").unwrap(),
                &Label::parse("etiqueta").unwrap(),
            )
            .expect("buscar el audio sintetizado guardado")
            .expect("el audio sintetizado debe existir");
        assert_eq!(entry.metadata.expect("sidecar").text, "texto final");
    }

    /// La opción 4 descarta: no persiste nada y devuelve `Discarded`.
    #[test]
    fn play_menu_option_four_discards_without_saving() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["4"]);
        let mut playback = fake_playback(&plays);

        let decision = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect("el menú no debe fallar");

        assert_eq!(decision, PlayDecision::Discarded);
        // El menú no reproduce al entrar: la toma ya sonó mientras se sintetizaba.
        assert_eq!(plays.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(
            store
                .find(
                    &VoiceName::parse("voz").unwrap(),
                    &Label::parse("etiqueta").unwrap()
                )
                .expect("buscar el audio sintetizado")
                .is_none(),
            "descartar no debe guardar el audio sintetizado"
        );
    }

    /// La opción 3 no se resuelve en el menú: se devuelve `Resynthesize` para
    /// que la ejecute el llamador.
    #[test]
    fn play_menu_option_three_returns_resynthesize_to_caller() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["3"]);
        let mut playback = fake_playback(&plays);

        let decision = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect("el menú no debe fallar");

        assert_eq!(decision, PlayDecision::Resynthesize);
        // El menú no reproduce nada al entrar: la re-síntesis, con su propia
        // reproducción en streaming, es del llamador.
        assert_eq!(plays.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(
            store
                .find(
                    &VoiceName::parse("voz").unwrap(),
                    &Label::parse("etiqueta").unwrap()
                )
                .expect("buscar el audio sintetizado")
                .is_none(),
            "re-sintetizar no debe persistir nada"
        );
    }

    /// El fin de la entrada estándar descarta: el menú se ofrece, la lectura
    /// devuelve EOF y la locución no se persiste.
    #[test]
    fn play_menu_end_of_input_discards() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec![]);
        let mut playback = fake_playback(&plays);

        let decision = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect("el menú no debe fallar");

        assert_eq!(decision, PlayDecision::Discarded);
        assert!(
            store
                .find(
                    &VoiceName::parse("voz").unwrap(),
                    &Label::parse("etiqueta").unwrap()
                )
                .expect("buscar el audio sintetizado")
                .is_none(),
            "el fin de la entrada no debe guardar el audio sintetizado"
        );
    }

    /// Una opción inválida avisa y repite el menú; la siguiente opción válida
    /// se atiende con normalidad.
    #[test]
    fn play_menu_invalid_option_repeats_menu() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["9", "2"]);
        let mut playback = fake_playback(&plays);

        let decision = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect("el menú no debe fallar");

        assert!(matches!(decision, PlayDecision::Saved(_)));
        // Ninguna reproducción: la opción inválida no reproduce.
        assert_eq!(plays.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// La colisión de etiqueta se recomprueba al guardar (opción 2) y falla con
    /// `label_exists` (exit 6) si la locución ya existe y no hay `--force`.
    #[test]
    fn play_menu_option_two_detects_label_collision() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut playback = fake_playback(&plays);
        // La locución ya existe en el almacén cuando se ofrece el menú.
        avi_store::persist_locution(
            &voices,
            &store,
            None,
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            "texto previo",
            &wav,
            avi_store::CollisionPolicy::Fail,
        )
        .expect("guardar el audio sintetizado previo");

        let mut reader = scripted_reader(vec!["2"]);
        let e = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect_err("la colisión debe fallar");
        assert_eq!(e.code, ExitCode::StateConflict);
        assert_eq!(e.reason, "label_exists");
    }

    /// Si la voz ya no tiene la identidad con la que se sintetizó la toma, la
    /// opción 2 falla con `voice_changed` (exit 6) y no guarda nada.
    #[test]
    fn play_menu_option_two_rejects_changed_voice() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut playback = fake_playback(&plays);
        let stale = avi_store::VoiceReference {
            path: voices
                .voice_dir(&VoiceName::parse("voz").unwrap())
                .join("reference.qvoice"),
            fingerprint: "contenido-anterior".to_string(),
        };

        let mut reader = scripted_reader(vec!["2"]);
        let e = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Overwrite,
            &voices,
            &store,
            Some(&stale),
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect_err("una voz cambiada no debe guardarse");
        assert_eq!(e.code, ExitCode::StateConflict);
        assert_eq!(e.reason, "voice_changed");
        assert!(store
            .find(
                &VoiceName::parse("voz").unwrap(),
                &Label::parse("etiqueta").unwrap()
            )
            .unwrap()
            .is_none());
    }

    /// Con `--force` la colisión no impide guardar: la locución previa se
    /// sustituye por la nueva.
    #[test]
    fn play_menu_option_two_saves_over_existing_label_with_force() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut playback = fake_playback(&plays);
        avi_store::persist_locution(
            &voices,
            &store,
            None,
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            "texto previo",
            &wav,
            avi_store::CollisionPolicy::Fail,
        )
        .expect("guardar el audio sintetizado previo");

        let mut reader = scripted_reader(vec!["2"]);
        let decision = synthesize_play_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Overwrite,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
        )
        .expect("con --force no debe fallar");

        assert!(matches!(decision, PlayDecision::Saved(_)));
        let entry = store
            .find(
                &VoiceName::parse("voz").unwrap(),
                &Label::parse("etiqueta").unwrap(),
            )
            .expect("buscar el audio sintetizado guardado")
            .expect("el audio sintetizado debe existir");
        assert_eq!(entry.metadata.expect("sidecar").text, "texto final");
    }

    /// Re-síntesis de mentira: cuenta las re-síntesis, registra los seeds
    /// recibidos y no toca el motor.
    struct CountingResynthesizer {
        counter: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        seeds: Vec<u64>,
    }

    impl CountingResynthesizer {
        fn new(counter: std::sync::Arc<std::sync::atomic::AtomicUsize>) -> Self {
            Self {
                counter,
                seeds: Vec::new(),
            }
        }
    }

    impl PlayResynthesizer for CountingResynthesizer {
        async fn resynthesize(&mut self, seed: u64) -> Result<(), CliError> {
            self.counter
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.seeds.push(seed);
            Ok(())
        }
    }

    /// Varias regeneraciones consecutivas del bucle entregan seeds en rango,
    /// distintos entre sí y distintos del seed de producción.
    #[tokio::test]
    async fn play_menu_loop_hands_distinct_seeds_to_each_retake() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["3", "3", "3", "3", "4"]);
        let mut playback = fake_playback(&plays);
        let mut resynthesizer =
            CountingResynthesizer::new(std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));

        play_menu_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
            &mut resynthesizer,
        )
        .await
        .expect("el bucle no debe fallar");

        let seeds = &resynthesizer.seeds;
        assert_eq!(seeds.len(), 4);
        for (i, seed) in seeds.iter().enumerate() {
            assert!(*seed <= avi_tts::MAX_ENGINE_SEED);
            assert_ne!(*seed, avi_tts::PRODUCTION_SEED);
            assert!(!seeds[..i].contains(seed), "seed repetido: {seed}");
        }
    }

    /// `RetakeSeeds::next` no repite ni devuelve el seed de producción en muchas
    /// iteraciones y se mantiene dentro del rango del motor.
    #[test]
    fn retake_seeds_never_repeat_nor_use_production_seed() {
        let mut seeds = RetakeSeeds::new();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..2000 {
            let seed = seeds.next();
            assert!(seed <= avi_tts::MAX_ENGINE_SEED);
            assert_ne!(seed, avi_tts::PRODUCTION_SEED);
            assert!(seen.insert(seed), "seed repetido: {seed}");
        }
    }

    /// El bucle del llamador: ante `Resynthesize` re-sintetiza y vuelve a
    /// ofrecer el menú; la locución final se persiste con la etiqueta correcta.
    #[tokio::test]
    async fn play_menu_loop_resynthesizes_and_offers_menu_again() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let resyntheses = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["3", "2"]);
        let mut playback = fake_playback(&plays);
        let mut resynthesizer = CountingResynthesizer::new(resyntheses.clone());

        let outcome = play_menu_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
            &mut resynthesizer,
        )
        .await
        .expect("el bucle no debe fallar");

        assert_eq!(resyntheses.load(std::sync::atomic::Ordering::SeqCst), 1);
        // El menú no reproduce nada: cada toma ya sonó mientras se sintetizaba.
        assert_eq!(plays.load(std::sync::atomic::Ordering::SeqCst), 0);
        let SynthesizeOutcome::Saved(saved) = outcome else {
            panic!("el audio sintetizado debe quedar guardado: {outcome:?}");
        };
        assert_eq!(
            saved,
            store.audio_path(
                &VoiceName::parse("voz").unwrap(),
                &Label::parse("etiqueta").unwrap()
            )
        );
        let entry = store
            .find(
                &VoiceName::parse("voz").unwrap(),
                &Label::parse("etiqueta").unwrap(),
            )
            .expect("buscar el audio sintetizado guardado")
            .expect("el audio sintetizado debe existir");
        assert_eq!(entry.metadata.expect("sidecar").text, "texto final");
    }

    /// El bucle del llamador termina en descarte cuando el usuario elige la 4
    /// tras re-sintetizar.
    #[tokio::test]
    async fn play_menu_loop_ends_on_discard_after_resynthesis() {
        let (_dir, voices, store, wav) = menu_fixture();
        let plays = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut reader = scripted_reader(vec!["3", "4"]);
        let mut playback = fake_playback(&plays);
        let mut resynthesizer =
            CountingResynthesizer::new(std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0)));

        let outcome = play_menu_loop(
            &VoiceName::parse("voz").unwrap(),
            &Label::parse("etiqueta").unwrap(),
            avi_store::CollisionPolicy::Fail,
            &voices,
            &store,
            None,
            "texto final",
            &wav,
            &mut reader,
            &mut playback,
            &mut resynthesizer,
        )
        .await
        .expect("el bucle no debe fallar");

        assert_eq!(
            outcome,
            SynthesizeOutcome::Discarded,
            "descartar no debe guardar nada"
        );
        assert!(
            store
                .find(
                    &VoiceName::parse("voz").unwrap(),
                    &Label::parse("etiqueta").unwrap()
                )
                .expect("buscar el audio sintetizado")
                .is_none(),
            "descartar no debe guardar el audio sintetizado"
        );
    }

    /// El envelope de descarte del menú `--play` no cambia: mismo `status` y
    /// misma clave `voice`, y el estampado de `schema_version` de la CLI.
    #[test]
    fn play_discarded_envelope_keeps_its_shape() {
        assert_eq!(
            play_discarded_envelope("voz"),
            json!({ "status": "discarded", "voice": "voz" })
        );
        let stamped = avi_core::json_emitter::with_schema_version(
            match play_discarded_envelope("voz") {
                Value::Object(map) => map,
                other => panic!("el envelope debe ser un objeto, no: {other}"),
            },
            avi_core::json_emitter::CLI_SCHEMA_VERSION,
        );
        assert_eq!(
            stamped,
            json!({
                "status": "discarded",
                "voice": "voz",
                "schema_version": avi_core::json_emitter::CLI_SCHEMA_VERSION,
            })
        );
    }

    /// El indicador con el que se mide el repintado: cuenta las veces que
    /// `tick` se llamó, sin depender de capturar stderr.
    ///
    /// Es un doble del indicador, no el indicador: el de producción no expone
    /// su contador, y aquí lo que importa es **cuántas veces se intentó
    /// repintar**, no lo que se pintó.
    #[derive(Default)]
    struct CountingProgress {
        repaints: std::sync::atomic::AtomicUsize,
    }

    impl CountingProgress {
        fn repaints(&self) -> usize {
            self.repaints.load(std::sync::atomic::Ordering::Relaxed)
        }
    }

    impl ProgressTicker for CountingProgress {
        fn repaint(&self) {
            self.repaints
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    /// Mientras el daemon no envía nada, la espera del siguiente fragmento
    /// repinta el indicador al menos cada 250 ms y se rinde al agotar el plazo.
    #[tokio::test]
    async fn next_chunk_repainting_repaints_while_stream_is_silent() {
        let addr = serve_programmed_sequence(vec![], Some(3)).await;
        let mut resp = daemon_client()
            .expect("cliente HTTP del daemon")
            .post(format!("http://{}/synthesize", addr))
            .send()
            .await
            .expect("el doble debe responder cabeceras");
        let progress = CountingProgress::default();
        let mut observed = 0usize;
        let chunk = next_chunk_repainting(
            &mut resp,
            std::time::Duration::from_millis(1100),
            &progress,
            &mut || observed += 1,
        )
        .await;
        assert!(chunk.is_none(), "sin fragmentos debe agotar el plazo");
        assert!(
            progress.repaints() >= 3,
            "debe repintar cada 250 ms: {}",
            progress.repaints()
        );
        assert_eq!(
            observed,
            progress.repaints(),
            "cada repintado también refleja la reproducción"
        );
    }

    /// Un futuro que tarda un rato en terminar.
    ///
    /// Duerme un tiempo concreto, así que sigue pendiente durante ese tiempo
    /// y el ayudante agota su espera para repintar. Las pruebas que lo usan
    /// corren con el reloj de tokio detenido (`start_paused`): el tiempo
    /// avanza solo cuando el ejecutor queda ocioso, así que ni la carga de la
    /// máquina ni una pausa del hilo alteran el orden de los plazos.
    async fn slow_future(millis: u64) -> u32 {
        tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
        0
    }

    /// El intervalo con el que el indicador se repinta durante una espera.
    const TEST_REPAINT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(5);

    /// Espera a un futuro reponiendo el indicador mientras no termina: el
    /// futuro inmediato no llega a consumirse, así que no hay repintado.
    #[tokio::test(start_paused = true)]
    async fn await_with_progress_returns_immediately_without_repainting() {
        let progress = CountingProgress::default();
        let value =
            await_with_progress_every(&progress, TEST_REPAINT_INTERVAL, async { 7u32 }).await;
        assert_eq!(value, 7);
        assert_eq!(progress.repaints(), 0, "un futuro inmediato no repinta");
    }

    /// Con un futuro lento, el indicador se repinta hasta que el trabajo
    /// termina: la fase no se queda congelada mientras espera.
    ///
    /// Con el reloj detenido el recuento es exacto: el futuro dura 50 ms y el
    /// intervalo es de 5 ms, así que el repintado ocurre a los 5, 10, …, 45
    /// ms (nueve veces). A los 50 ms vencen a la vez el futuro y el plazo del
    /// intervalo, y gana el futuro porque `timeout` lo evalúa primero.
    #[tokio::test(start_paused = true)]
    async fn await_with_progress_repaints_while_the_future_is_pending() {
        let progress = CountingProgress::default();
        let value =
            await_with_progress_every(&progress, TEST_REPAINT_INTERVAL, slow_future(50)).await;
        assert_eq!(value, 0);
        assert_eq!(
            progress.repaints(),
            9,
            "un futuro lento se repinta cada intervalo mientras espera"
        );
    }

    /// Sin terminal y sin `--yes`, la confirmación de `self update` sale como
    /// `confirmation_required` con código 2, no como `lifecycle_failed`/1.
    #[test]
    fn update_confirmation_without_terminal_is_confirmation_required() {
        let error: anyhow::Error =
            lifecycle::LifecycleError::confirmation_required("falta confirmación").into();
        let cli = lifecycle_error_to_cli(error);
        assert_eq!(cli.reason, "confirmation_required");
        assert_eq!(cli.code.code(), 2);
    }

    /// El indicador real no repinta si no hay etapa abierta: `tick` solo
    /// consulta el estado, y sin etapa no hay línea que repintar.
    ///
    /// Es la regla que hace que el repintado no invente actividad: la etapa
    /// tiene que existir para que el tiempo visible avance. El indicador de
    /// producción no expone su salida al binario, así que aquí solo se fija
    /// que acepta la llamada sin etapa y no escribe nada.
    #[test]
    fn tick_without_a_phase_does_not_repaint() {
        let progress = PhaseProgress::new();
        // Sin fase, el indicador no tiene línea que devolver: `tick` es un
        // no-op y el tiempo visible no avanza por su cuenta.
        progress.tick();
    }

    /// La espera asíncrona sí pide el repintado: es el mecanismo que hace que
    /// el tiempo visible avance mientras un futuro sigue pendiente.
    #[tokio::test(start_paused = true)]
    async fn asynchronous_work_asks_for_the_repaint() {
        let progress = CountingProgress::default();
        await_with_progress_every(&progress, TEST_REPAINT_INTERVAL, slow_future(50)).await;
        assert!(
            progress.repaints() >= 1,
            "la espera asíncrona sí pide repintar: {}",
            progress.repaints()
        );
    }

    /// El detalle de la fila de grabación no existe hasta que empieza, y después
    /// muestra el tope, el medidor y, solo con Enter, la indicación.
    #[test]
    fn mic_observer_live_detail_follows_the_capture_state() {
        use avi_audio::CaptureObserver;
        let observer = MicObserver::default();
        assert_eq!(observer.live_detail(), None, "sin empezar no hay detalle");
        observer.started(std::time::Duration::from_secs(40), true);
        for level in [-90.0, -50.0, -20.0] {
            observer.progress(std::time::Duration::from_secs(5), level);
        }
        assert_eq!(
            observer.live_detail().as_deref(),
            Some("máximo 0:40 · ▁▃█ · Enter para detener")
        );
        assert!(!observer.limit_reached());
        CaptureObserver::limit_reached(&observer);
        assert!(observer.limit_reached());
        let timed = MicObserver::default();
        timed.started(std::time::Duration::from_secs(10), false);
        timed.progress(std::time::Duration::from_secs(1), -90.0);
        assert_eq!(timed.live_detail().as_deref(), Some("máximo 0:10 · ▁"));
    }

    /// El medidor conserva solo los últimos niveles.
    #[test]
    fn mic_observer_keeps_only_the_last_levels() {
        use avi_audio::CaptureObserver;
        let observer = MicObserver::default();
        observer.started(std::time::Duration::from_secs(10), false);
        for level in [-90.0, -90.0, -90.0, -90.0, -90.0, -20.0] {
            observer.progress(std::time::Duration::ZERO, level);
        }
        let detail = observer.live_detail().expect("la grabación empezó");
        assert!(detail.ends_with("▁▁▁▁█"), "{detail}");
    }

    /// El tope mostrado es `--duration` o el menor entre el techo de entorno
    /// y el límite del comando.
    #[test]
    fn mic_max_secs_prefers_the_duration() {
        assert_eq!(mic_max_secs(Some(7), 40).unwrap(), 7);
    }

    /// Las fuentes de audio de la línea de contexto.
    #[test]
    fn audio_source_label_names_the_file_or_the_microphone() {
        // La ruta se construye con el separador del sistema: una ruta con
        // barras invertidas solo se descompone en Windows.
        let path = std::path::Path::new("datos").join("voz.wav");
        assert_eq!(audio_source_label(path.to_str(), None), "archivo voz.wav");
        assert_eq!(
            audio_source_label(None, Some(40)),
            "micrófono (máximo 0:40)"
        );
    }

    /// Un PCM vacío se rechaza como `empty_audio`.
    #[test]
    fn empty_pcm_is_rejected_as_empty_audio() {
        let error = validate_acquired_pcm(&[], 16_000, 10, "El audio")
            .expect_err("un PCM vacío debe rechazarse");
        assert_eq!(error.reason, "empty_audio");
    }

    /// Un PCM que supera el límite falla con la razón de límite existente.
    #[test]
    fn pcm_over_the_limit_is_rejected_as_audio_too_long() {
        let pcm = vec![1i16; 2 * 16_000 + 1];
        let error = validate_acquired_pcm(&pcm, 16_000, 2, "El audio")
            .expect_err("un PCM demasiado largo debe rechazarse");
        assert_eq!(error.reason, "audio_too_long");
        validate_acquired_pcm(&pcm[..2 * 16_000], 16_000, 2, "El audio")
            .expect("el límite exacto es válido");
    }

    /// Escribe `pcm` en un WAV temporal y devuelve su guarda.
    fn temp_wav_with(pcm: &[i16]) -> avi_shared::temp_wav::TempWav {
        let guard = avi_process::scratch::temp_wav("avi_acquire_test_").expect("WAV temporal");
        let wav = avi_audio::encode_pcm_mono_wav(pcm, 16_000).expect("codificar WAV");
        std::fs::write(guard.path(), wav).expect("escribir WAV");
        guard
    }

    /// El ayudante completo lee un WAV, pinta la fase de lectura y devuelve
    /// el PCM sin necesidad de micrófono.
    #[tokio::test]
    async fn acquire_reads_a_wav_without_a_microphone() {
        let pcm: Vec<i16> = (0..1_600).map(|i| (i % 100) as i16 + 1).collect();
        let guard = temp_wav_with(&pcm);
        let path = guard.path().to_string_lossy().into_owned();
        let progress = PhaseProgress::new();
        let acquired =
            acquire_pcm_with_progress(&progress, Some(&path), false, None, 10, "El audio")
                .await
                .expect("lectura válida");
        assert_eq!(acquired.len(), pcm.len());
    }

    /// El ayudante completo rechaza un WAV vacío y uno que supera el límite.
    #[tokio::test]
    async fn acquire_rejects_empty_and_too_long_wavs() {
        let progress = PhaseProgress::new();
        let empty = temp_wav_with(&[]);
        let empty_path = empty.path().to_string_lossy().into_owned();
        let error =
            acquire_pcm_with_progress(&progress, Some(&empty_path), false, None, 10, "El audio")
                .await
                .expect_err("un WAV vacío debe rechazarse");
        assert_eq!(error.reason, "empty_audio");

        let long = temp_wav_with(&vec![1i16; 2 * 16_000 + 1]);
        let long_path = long.path().to_string_lossy().into_owned();
        let error =
            acquire_pcm_with_progress(&progress, Some(&long_path), false, None, 2, "El audio")
                .await
                .expect_err("un WAV demasiado largo debe rechazarse");
        assert_eq!(error.reason, "audio_too_long");
    }
}
