// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Recorrido voz a voz de un segmento: transcripción, traducción y síntesis.
//!
//! El recorrido se implementa una sola vez y sirve tanto a la sesión en vivo,
//! que entrega un segmento tras otro, como a un solo segmento con el audio
//! completo. Corre en dos hilos dedicados:
//!
//! 1. La transcripción de cada segmento en cuanto llega, salvo que llegue ya
//!    transcrito por quien lo segmentó.
//! 2. La traducción y la síntesis, en el orden de los segmentos.
//!
//! Cada fallo se convierte en una incidencia del segmento afectado y no
//! bloquea a los siguientes. Un segmento en modo original no usa ningún motor.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::Context;
use avi_core::engine::{transcribe_speech, SttEngine, TranscriptWithWords, TranslationEngine};
use avi_core::exit_codes::CliError;
use avi_core::{validate_synthesis_text, SpeechSynthesizer, SynthesisRequest, VoiceSelection};

use crate::events::{IncidentStage, InputLanguage, OutputMode, OutputStatus};
use crate::tempo::TempoController;
use crate::timeline::LagSource;
use avi_core::spoken::spoken_text;

/// Motores que usa una sesión: un traductor por par de idiomas, que se elige
/// según el idioma de entrada.
#[derive(Clone)]
pub struct SessionEngines {
    pub stt: Arc<dyn SttEngine>,
    pub es_to_en: Arc<dyn TranslationEngine>,
    pub en_to_es: Arc<dyn TranslationEngine>,
    pub synthesizer: Arc<dyn SpeechSynthesizer>,
}

impl SessionEngines {
    /// Traductor del par `es-en` o `en-es`.
    fn translator(&self, pair: &str) -> &dyn TranslationEngine {
        if pair == "es-en" {
            self.es_to_en.as_ref()
        } else {
            self.en_to_es.as_ref()
        }
    }
}

/// Par de traducción (`es-en` o `en-es`) que corresponde a un idioma de origen
/// cuando origen y destino difieren.
pub fn translation_pair_for(source: InputLanguage) -> &'static str {
    match source {
        InputLanguage::Es => "es-en",
        InputLanguage::En => "en-es",
    }
}

/// Motivo de un fallo de la fase de síntesis. Un sintetizador que distingue
/// causas, como la falta del modelo o de la voz, devuelve un `CliError` con su
/// motivo; cualquier otro fallo es `synthesis_failed`.
pub fn synthesis_failure_reason(e: &anyhow::Error) -> String {
    match e.downcast_ref::<CliError>() {
        Some(cli) => cli.reason.clone(),
        None => "synthesis_failed".to_string(),
    }
}

/// Parámetros del recorrido.
#[derive(Debug, Clone)]
pub struct PipelineConfig {
    /// Idioma que se habla en la entrada.
    pub input_language: InputLanguage,
    /// Voz con la que se sintetiza.
    pub voice: VoiceSelection,
}

/// Segmento que entra al recorrido.
#[derive(Debug)]
pub struct SegmentJob {
    pub segment_id: u32,
    /// Modo vigente del segmento. En modo original no se usa ningún motor.
    pub mode: OutputMode,
    pub input: SegmentInput,
    /// Duración propia del segmento en segundos: es el original contra el que
    /// el control de tempo elige el ritmo de la síntesis.
    pub own_secs: f64,
    /// Instante en que terminó el audio original del segmento, en segundos
    /// del reloj de sesión: contra él se mide el atraso proyectado.
    pub own_end_secs: f64,
}

/// Lo que se entrega de un segmento.
#[derive(Debug)]
pub enum SegmentInput {
    /// Audio PCM mono a 16 kHz que transcribe el recorrido. Puede ir vacío en
    /// modo original.
    Audio(Vec<i16>),
    /// Resultado que ya reconoció quien segmentó, o el fallo de ese
    /// reconocimiento.
    Transcribed(Result<TranscriptWithWords, CliError>),
}

/// Evento del recorrido de un segmento.
#[derive(Debug, Clone, PartialEq)]
pub enum PipelineEvent {
    /// Texto confirmado del segmento, ya unido con el de su vecino.
    Transcribed { segment_id: u32, text: String },
    /// Texto traducido; solo si el idioma de salida difiere del de entrada.
    Translated { segment_id: u32, text: String },
    /// Velocidad elegida para el segmento, con la duración propia y el
    /// atraso proyectado que la motivó. Solo lo registra la sesión.
    Planned {
        segment_id: u32,
        rate: f32,
        original_secs: f64,
        projected_lag_secs: f64,
    },
    /// Bloque de audio sintetizado (PCM mono a 24 kHz), numerado desde 0 en
    /// cada segmento.
    AudioChunk {
        segment_id: u32,
        seq: u32,
        pcm: Vec<i16>,
    },
    /// El segmento terminó; es el último evento de ese segmento.
    Completed {
        segment_id: u32,
        status: OutputStatus,
    },
    /// Un paso del segmento falló. `message` es el texto en español de la causa,
    /// para los consumidores que lo entregan tal cual.
    Incident {
        segment_id: u32,
        stage: IncidentStage,
        reason: String,
        message: String,
    },
}

/// Receptor de los eventos. Se invoca desde el hilo de confirmación, un evento
/// tras otro y en el orden de los segmentos; no debe bloquear.
pub trait PipelineSink: Send + Sync {
    fn emit(&self, event: PipelineEvent);
}

/// Segmento ya identificado, sin su audio.
#[derive(Clone, Copy)]
struct SegmentMeta {
    segment_id: u32,
    mode: OutputMode,
    own_secs: f64,
    own_end_secs: f64,
}

enum Transcription {
    /// Segmento en modo original: no se transcribe.
    Skipped,
    Text(String),
    /// Fallo de la transcripción, con su motivo y su mensaje.
    Failed(CliError),
}

struct Transcribed {
    meta: SegmentMeta,
    outcome: Transcription,
}

/// Recorrido de segmentos en dos hilos. Los segmentos se entregan con
/// [`SegmentPipeline::submit`] y se termina con [`SegmentPipeline::finish`].
pub struct SegmentPipeline {
    jobs: Option<Sender<SegmentJob>>,
    threads: Vec<JoinHandle<()>>,
    progress: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

impl SegmentPipeline {
    /// Arranca los dos hilos del recorrido. `lag_source` provee el atraso
    /// proyectado de la reproducción que el control de tempo usa al
    /// planificar cada segmento.
    pub fn start(
        config: PipelineConfig,
        engines: SessionEngines,
        lag_source: Arc<dyn LagSource>,
        sink: Arc<dyn PipelineSink>,
    ) -> anyhow::Result<Self> {
        let progress = Arc::new(AtomicU64::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let (job_tx, job_rx) = mpsc::channel::<SegmentJob>();
        let (text_tx, text_rx) = mpsc::channel::<Transcribed>();

        let stt = engines.stt.clone();
        let stage_cancel = cancel.clone();
        let transcription = std::thread::Builder::new()
            .name("avi-session-transcription".to_string())
            .spawn(move || transcription_stage(job_rx, text_tx, stt.as_ref(), &stage_cancel))
            .context("no se pudo arrancar el hilo de transcripción")?;

        let mut confirmer = Confirmer {
            config,
            engines,
            lag_source,
            sink,
            progress: progress.clone(),
            cancel: cancel.clone(),
            tempo: TempoController::new(),
        };
        let confirmation = std::thread::Builder::new()
            .name("avi-session-confirmation".to_string())
            .spawn(move || confirmer.run(text_rx))
            .context("no se pudo arrancar el hilo de confirmación")?;

        Ok(Self {
            jobs: Some(job_tx),
            threads: vec![transcription, confirmation],
            progress,
            cancel,
        })
    }

    /// Entrega un segmento. Los segmentos se procesan en el orden de entrega.
    pub fn submit(&self, job: SegmentJob) -> anyhow::Result<()> {
        let jobs = self
            .jobs
            .as_ref()
            .context("el recorrido ya no acepta segmentos")?;
        jobs.send(job)
            .map_err(|_| anyhow::anyhow!("el hilo de transcripción terminó antes de tiempo"))
    }

    /// Termina la entrada y espera a que se procesen todos los segmentos
    /// entregados. Con la cancelación activa, descarta los pendientes.
    pub fn finish(&mut self) -> anyhow::Result<()> {
        self.jobs = None;
        for thread in self.threads.drain(..) {
            thread
                .join()
                .map_err(|_| anyhow::anyhow!("un hilo del recorrido terminó con un pánico"))?;
        }
        Ok(())
    }

    /// Contador de progreso: avanza con cada segmento completado y con cada
    /// bloque de audio emitido.
    pub fn progress(&self) -> u64 {
        self.progress.load(Ordering::SeqCst)
    }

    /// Mismo contador que [`SegmentPipeline::progress`], para consultarlo desde
    /// otro hilo.
    pub fn progress_counter(&self) -> Arc<AtomicU64> {
        self.progress.clone()
    }

    /// Indicador de cancelación. Al activarlo se aborta la síntesis en curso y
    /// se descartan los segmentos pendientes sin más eventos.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    /// Activa la cancelación.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// Primera etapa: transcribe cada segmento al llegar y lo pasa a la segunda.
fn transcription_stage(
    jobs: Receiver<SegmentJob>,
    texts: Sender<Transcribed>,
    stt: &dyn SttEngine,
    cancel: &AtomicBool,
) {
    for job in jobs {
        if cancel.load(Ordering::SeqCst) {
            return;
        }
        let meta = SegmentMeta {
            segment_id: job.segment_id,
            mode: job.mode,
            own_secs: job.own_secs,
            own_end_secs: job.own_end_secs,
        };
        let outcome = if job.mode == OutputMode::Original {
            Transcription::Skipped
        } else {
            let result = match job.input {
                SegmentInput::Audio(audio) => transcribe_speech(stt, &audio),
                SegmentInput::Transcribed(result) => result,
            };
            match result {
                // Palabras separadas por un único espacio.
                Ok(outcome) => Transcription::Text(
                    outcome
                        .text
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
                Err(e) => Transcription::Failed(e),
            }
        };
        if texts.send(Transcribed { meta, outcome }).is_err() {
            return;
        }
    }
}

/// Duración de cada tramo con el que se clasifica el audio como voz o
/// silencio, en segundos.
const TRIM_FRAME_SECS: f64 = 0.010;

/// Silencio máximo que se conserva en cada borde del audio de una síntesis, en
/// segundos.
const MAX_EDGE_SILENCE_SECS: f64 = 0.10;

/// Nivel RMS, en dB respecto de la escala completa, por debajo del cual un
/// tramo es silencio.
const SILENCE_THRESHOLD_DB: f64 = -40.0;

/// Recorta el silencio que el motor añade en los bordes del audio de una
/// síntesis. Procesa el PCM en tramos de 10 ms: antes de la primera voz
/// conserva solo los últimos 0,10 s de silencio; tras ella, el silencio
/// interior se conserva entero y el final se limita a 0,10 s. El audio con voz
/// se entrega de inmediato; solo se retiene el resto parcial de menos de un
/// tramo.
struct EdgeSilenceTrimmer {
    frame_len: usize,
    max_edge: usize,
    threshold: f64,
    /// Muestras que no completan un tramo.
    remainder: Vec<i16>,
    /// Ya se oyó voz.
    started: bool,
    /// Silencio acumulado, a la espera de voz que lo justifique.
    pending: Vec<i16>,
}

impl EdgeSilenceTrimmer {
    fn new() -> Self {
        let rate = f64::from(avi_core::ENGINE_SAMPLE_RATE);
        Self {
            frame_len: (rate * TRIM_FRAME_SECS).round() as usize,
            max_edge: (rate * MAX_EDGE_SILENCE_SECS).round() as usize,
            threshold: 32768.0 * 10f64.powf(SILENCE_THRESHOLD_DB / 20.0),
            remainder: Vec::new(),
            started: false,
            pending: Vec::new(),
        }
    }

    /// Procesa un bloque del motor y devuelve las muestras que ya se pueden
    /// emitir.
    fn push(&mut self, pcm: &[i16]) -> Vec<i16> {
        self.remainder.extend_from_slice(pcm);
        let whole = self.remainder.len() / self.frame_len * self.frame_len;
        let frames: Vec<i16> = self.remainder.drain(..whole).collect();
        let mut out = Vec::new();
        for frame in frames.chunks(self.frame_len) {
            self.process(frame, &mut out);
        }
        out
    }

    /// Cierra la síntesis: clasifica el resto parcial y devuelve las muestras
    /// que faltan por emitir, con a lo sumo 0,10 s de silencio final.
    fn finish(&mut self) -> Vec<i16> {
        let rest = std::mem::take(&mut self.remainder);
        let mut out = Vec::new();
        if !rest.is_empty() {
            self.process(&rest, &mut out);
        }
        if self.started {
            let keep = self.pending.len().min(self.max_edge);
            out.extend_from_slice(&self.pending[..keep]);
        }
        self.pending.clear();
        out
    }

    fn process(&mut self, frame: &[i16], out: &mut Vec<i16>) {
        let energy: f64 = frame.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        let rms = (energy / frame.len() as f64).sqrt();
        if rms < self.threshold {
            self.pending.extend_from_slice(frame);
            if !self.started && self.pending.len() > self.max_edge {
                let excess = self.pending.len() - self.max_edge;
                self.pending.drain(..excess);
            }
        } else {
            self.started = true;
            out.append(&mut self.pending);
            out.extend_from_slice(frame);
        }
    }
}

/// Segunda etapa: traduce y sintetiza.
struct Confirmer {
    config: PipelineConfig,
    engines: SessionEngines,
    /// Atraso proyectado de la reproducción, consultado al planificar cada
    /// segmento. Nunca se retiene durante la síntesis.
    lag_source: Arc<dyn LagSource>,
    sink: Arc<dyn PipelineSink>,
    progress: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    /// Control de tempo del recorrido: vive en este hilo y procesa los
    /// segmentos en orden, así su coeficiente ajustado sigue el orden de
    /// entrega.
    tempo: TempoController,
}

impl Confirmer {
    fn run(&mut self, texts: Receiver<Transcribed>) {
        for item in texts {
            if self.cancelled() {
                return;
            }
            let meta = item.meta;
            match item.outcome {
                Transcription::Skipped => {
                    self.complete(meta.segment_id, OutputStatus::Complete);
                }
                Transcription::Failed(error) => {
                    self.fail(
                        meta.segment_id,
                        IncidentStage::Transcription,
                        error.reason,
                        error.message,
                    );
                }
                Transcription::Text(text) => self.confirm(meta, text),
            }
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn emit(&self, event: PipelineEvent) {
        self.sink.emit(event);
    }

    fn complete(&self, segment_id: u32, status: OutputStatus) {
        self.progress.fetch_add(1, Ordering::SeqCst);
        self.emit(PipelineEvent::Completed { segment_id, status });
    }

    /// Registra una incidencia y omite el segmento.
    fn fail(&self, segment_id: u32, stage: IncidentStage, reason: String, message: String) {
        self.emit(PipelineEvent::Incident {
            segment_id,
            stage,
            reason,
            message,
        });
        self.complete(segment_id, OutputStatus::Omitted);
    }

    /// Traduce y sintetiza el texto de un segmento.
    fn confirm(&mut self, meta: SegmentMeta, text: String) {
        let id = meta.segment_id;
        if text.is_empty() {
            self.fail(
                id,
                IncidentStage::Transcription,
                "empty_transcript".into(),
                "No se reconoció voz en el audio.".into(),
            );
            return;
        }
        self.emit(PipelineEvent::Transcribed {
            segment_id: id,
            text: text.clone(),
        });

        let (target, token) = match meta.mode {
            OutputMode::Es => (InputLanguage::Es, "es"),
            OutputMode::En => (InputLanguage::En, "en"),
            OutputMode::Original => {
                unreachable!("un segmento en modo original no se transcribe")
            }
        };
        let final_text = if target == self.config.input_language {
            text
        } else {
            let pair = translation_pair_for(self.config.input_language);
            match self.engines.translator(pair).translate(&text) {
                Ok(translated) => {
                    self.emit(PipelineEvent::Translated {
                        segment_id: id,
                        text: translated.clone(),
                    });
                    translated
                }
                Err(e) => {
                    // Un traductor que distingue causas, como la falta del
                    // modelo, devuelve un `CliError` con su motivo.
                    let (reason, message) = match e.downcast_ref::<CliError>() {
                        Some(cli) => (cli.reason.clone(), cli.message.clone()),
                        None => ("translation_failed".to_string(), e.to_string()),
                    };
                    self.fail(id, IncidentStage::Translation, reason, message);
                    return;
                }
            }
        };
        // El motor pronuncia mal las cifras: el texto que se sintetiza, y que
        // cuenta el control de tempo, va con ellas en palabras.
        let final_text = spoken_text(&final_text, token);
        if let Err(e) = validate_synthesis_text(&final_text) {
            self.fail(id, IncidentStage::Synthesis, e.reason, e.message);
            return;
        }
        self.synthesize(id, final_text, token, meta.own_secs, meta.own_end_secs);
    }

    /// Emite un bloque de audio ya recortado y avanza la numeración.
    fn emit_audio(&self, id: u32, seq: &mut u32, delivered: &mut usize, pcm: Vec<i16>) {
        if pcm.is_empty() {
            return;
        }
        *delivered += pcm.len();
        self.emit(PipelineEvent::AudioChunk {
            segment_id: id,
            seq: *seq,
            pcm,
        });
        *seq += 1;
        self.progress.fetch_add(1, Ordering::SeqCst);
    }

    fn synthesize(
        &mut self,
        id: u32,
        text: String,
        language: &str,
        own_secs: f64,
        own_end_secs: f64,
    ) {
        // El control de tempo elige el ritmo según la duración propia del
        // segmento y el atraso proyectado de la reproducción; solo este
        // recorrido lo pide. La consulta no retiene ningún bloqueo durante
        // la síntesis: la fuente responde y suelta al instante.
        let projected_lag_secs = self.lag_source.projected_lag_secs(own_end_secs);
        let rate = self
            .tempo
            .plan(&text, language, own_secs, projected_lag_secs);
        self.emit(PipelineEvent::Planned {
            segment_id: id,
            rate,
            original_secs: own_secs,
            projected_lag_secs,
        });
        let request = SynthesisRequest {
            text: text.clone(),
            voice: self.config.voice.clone(),
            language: language.to_string(),
            temperature: None,
            seed: None,
            rate: Some(rate),
        };
        let mut seq = 0;
        let mut delivered_samples = 0usize;
        let mut trimmer = EdgeSilenceTrimmer::new();
        let result = self.engines.synthesizer.synthesize_streaming(
            &request,
            &self.cancel,
            &mut |pcm| {
                let trimmed = trimmer.push(pcm);
                self.emit_audio(id, &mut seq, &mut delivered_samples, trimmed);
                Ok(())
            },
            &mut |_| {},
        );
        if result.is_ok() {
            let tail = trimmer.finish();
            self.emit_audio(id, &mut seq, &mut delivered_samples, tail);
        }
        if self.cancelled() {
            return;
        }
        let (reason, message) = match result {
            Ok(()) if seq > 0 => {
                // Solo una síntesis con éxito y con audio actualiza el
                // control: las fallidas, canceladas u omitidas no cuentan.
                self.tempo.observe(
                    &text,
                    language,
                    own_secs,
                    delivered_samples as f64 / avi_core::ENGINE_SAMPLE_RATE as f64,
                    rate,
                );
                self.complete(id, OutputStatus::Complete);
                return;
            }
            Ok(()) => (
                "synthesis_failed".to_string(),
                "La síntesis no entregó audio.".to_string(),
            ),
            Err(e) => (synthesis_failure_reason(&e), e.to_string()),
        };
        self.emit(PipelineEvent::Incident {
            segment_id: id,
            stage: IncidentStage::Synthesis,
            reason,
            message,
        });
        let status = if seq > 0 {
            OutputStatus::Partial
        } else {
            OutputStatus::Omitted
        };
        self.complete(id, status);
    }
}

/// Dobles deterministas de los motores, compartidos por las pruebas del crate.
#[cfg(test)]
pub(crate) mod test_doubles {
    use super::*;
    use avi_core::SynthesisStep;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// Transcribe devolviendo, en el orden de las llamadas, los resultados del
    /// guion; `Err` simula un fallo del motor.
    pub struct ScriptedStt(pub Mutex<VecDeque<Result<String, String>>>);

    impl ScriptedStt {
        pub fn new(script: &[Result<&str, &str>]) -> Arc<Self> {
            Arc::new(Self(Mutex::new(
                script
                    .iter()
                    .map(|r| r.map(str::to_string).map_err(str::to_string))
                    .collect(),
            )))
        }

        pub fn calls_left(&self) -> usize {
            self.0.lock().unwrap().len()
        }
    }

    impl SttEngine for ScriptedStt {
        /// Las palabras ocupan el último milisegundo de audio por palabra: así
        /// caen dentro del segmento y no en el contexto previo que lo acompaña.
        fn transcribe(
            &self,
            audio_pcm: &[i16],
        ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
            let text = match self.0.lock().unwrap().pop_front() {
                Some(Ok(text)) => text,
                Some(Err(e)) => return Err(anyhow::anyhow!(e)),
                None => return Err(anyhow::anyhow!("sin más resultados en el guion")),
            };
            let length = audio_pcm.len() as f64 / 16_000.0;
            let tokens: Vec<&str> = text.split_whitespace().collect();
            let words = tokens
                .iter()
                .enumerate()
                .map(|(k, word)| {
                    let start_sec = length - 0.001 * (tokens.len() - k) as f64;
                    avi_core::engine::WordTimestamp {
                        word: word.to_string(),
                        start_sec,
                        end_sec: start_sec + 0.0005,
                    }
                })
                .collect();
            Ok(avi_core::engine::TranscriptWithWords { text, words })
        }
    }

    /// Llamadas de continuación recibidas por [`PrefixTranslator`]: por
    /// cada llamada, los pares de contexto que recibió.
    pub type ContinuationCalls = Arc<Mutex<Vec<Vec<(String, String)>>>>;

    /// Traduce anteponiendo un prefijo; falla si el texto contiene
    /// `falla-traduccion`. En la continuación anota los pares recibidos en
    /// `received` para que las pruebas verifiquen el contexto que pasó el
    /// recorrido; si el texto actual contiene `|punto`, quita el marcador y
    /// termina la salida en «.» para ejercitar las reglas de signo.
    pub struct PrefixTranslator {
        pub prefix: &'static str,
        pub received: ContinuationCalls,
    }

    impl PrefixTranslator {
        pub fn new(prefix: &'static str) -> Self {
            Self {
                prefix,
                received: Arc::new(Mutex::new(Vec::new())),
            }
        }

        /// Doble con el registro compartido: las pruebas conservan el
        /// `Arc` devuelto y leen los contextos recibidos al terminar.
        pub fn recording(prefix: &'static str) -> (Self, ContinuationCalls) {
            let received = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    prefix,
                    received: received.clone(),
                },
                received,
            )
        }
    }

    impl TranslationEngine for PrefixTranslator {
        fn translate(&self, text: &str) -> anyhow::Result<String> {
            if text.contains("falla-traduccion") {
                anyhow::bail!("fallo de traducción simulado");
            }
            Ok(format!("{}{text}", self.prefix))
        }

        fn translate_continuation(
            &self,
            previous: &[(String, String)],
            current: &str,
        ) -> anyhow::Result<String> {
            self.received
                .lock()
                .expect("el registro del doble no debe envenenarse")
                .push(previous.to_vec());
            if current.contains("falla-traduccion") {
                anyhow::bail!("fallo de traducción simulado");
            }
            if current.contains("|punto") {
                let text = current.replace("|punto", "");
                return Ok(format!("{}{text}.", self.prefix));
            }
            Ok(format!("{}{current}", self.prefix))
        }
    }

    /// Ritmos recibidos por el doble [`ChunkSynth`], para afirmar el control
    /// de tempo de las pruebas del recorrido.
    pub type ReceivedRates = Arc<Mutex<Vec<Option<f32>>>>;

    /// Bloque de 10 ms con voz (nivel constante por encima del umbral de
    /// silencio), que el recorte de bordes entrega entero.
    pub fn loud(value: i16) -> Vec<i16> {
        vec![value; 240]
    }

    /// Sintetiza dos bloques de 10 ms con voz. Con `falla-antes` falla sin
    /// emitir audio; con `falla-despues` falla tras el primer bloque. Anota
    /// el `rate` de cada petición en `rates` si se le dio uno.
    pub struct ChunkSynth {
        pub rates: Option<ReceivedRates>,
    }

    impl ChunkSynth {
        /// Doble sin registro de ritmos, como el de las pruebas previas.
        pub fn plain() -> Self {
            Self { rates: None }
        }

        /// Doble que anota el `rate` recibido de cada síntesis.
        pub fn recording(rates: ReceivedRates) -> Self {
            Self { rates: Some(rates) }
        }
    }

    impl SpeechSynthesizer for ChunkSynth {
        fn synthesize_streaming(
            &self,
            request: &SynthesisRequest,
            _cancel: &AtomicBool,
            sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
            _on_step: &mut dyn FnMut(SynthesisStep),
        ) -> anyhow::Result<()> {
            if let Some(rates) = &self.rates {
                rates.lock().unwrap().push(request.rate);
            }
            if request.text.contains("falla-antes") {
                anyhow::bail!("fallo de síntesis simulado");
            }
            sink(&loud(1000))?;
            if request.text.contains("falla-despues") {
                anyhow::bail!("fallo de síntesis simulado tras emitir audio");
            }
            sink(&loud(2000))
        }

        fn sample_rate(&self) -> u32 {
            avi_core::ENGINE_SAMPLE_RATE
        }
    }

    pub fn engines(stt: Arc<ScriptedStt>) -> SessionEngines {
        SessionEngines {
            stt,
            es_to_en: Arc::new(PrefixTranslator::new("EN:")),
            en_to_es: Arc::new(PrefixTranslator::new("ES:")),
            synthesizer: Arc::new(ChunkSynth::plain()),
        }
    }

    /// Motores con un doble de síntesis que anota el `rate` recibido.
    pub fn engines_recording_rates(stt: Arc<ScriptedStt>, rates: ReceivedRates) -> SessionEngines {
        SessionEngines {
            synthesizer: Arc::new(ChunkSynth::recording(rates)),
            ..engines(stt)
        }
    }

    pub fn voice() -> VoiceSelection {
        VoiceSelection {
            name: "default".to_string(),
            reference: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_doubles::*;
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Collector(Mutex<Vec<PipelineEvent>>);

    impl PipelineSink for Collector {
        fn emit(&self, event: PipelineEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    impl Collector {
        fn events(&self) -> Vec<PipelineEvent> {
            self.0.lock().unwrap().clone()
        }
    }

    fn job(segment_id: u32, mode: OutputMode) -> SegmentJob {
        job_with_own_secs(segment_id, mode, 0.01)
    }

    /// Trabajo con la duración propia indicada, para las pruebas del control
    /// de tempo: el texto guionado y `own_secs` fijan el `rate` esperado. El
    /// fin propio es la misma duración (la sesión de las pruebas empieza en
    /// cero), sin atraso por delante.
    fn job_with_own_secs(segment_id: u32, mode: OutputMode, own_secs: f64) -> SegmentJob {
        SegmentJob {
            segment_id,
            mode,
            input: SegmentInput::Audio(vec![0; 160]),
            own_secs,
            own_end_secs: own_secs,
        }
    }

    /// Procesa un solo segmento `es`→`en` con el doble que anota ritmos y
    /// devuelve los `rate` recibidos, en orden.
    fn run_recording_rate(text: &str, own_secs: f64) -> Vec<Option<f32>> {
        let rates: ReceivedRates = Arc::new(Mutex::new(Vec::new()));
        let collector = Arc::new(Collector::default());
        let stt = ScriptedStt::new(&[Ok(text)]);
        let mut pipeline = SegmentPipeline::start(
            PipelineConfig {
                input_language: InputLanguage::Es,
                voice: voice(),
            },
            engines_recording_rates(stt, rates.clone()),
            Arc::new(crate::timeline::NoQueue),
            collector,
        )
        .unwrap();
        pipeline
            .submit(job_with_own_secs(1, OutputMode::En, own_secs))
            .unwrap();
        pipeline.finish().unwrap();
        let received = rates.lock().unwrap().clone();
        received
    }

    /// Fuente de atraso constante para las pruebas del lazo de tempo.
    struct FixedLag(f64);

    impl crate::timeline::LagSource for FixedLag {
        fn projected_lag_secs(&self, _own_end_secs: f64) -> f64 {
            self.0
        }
    }

    /// Como [`run_recording_rate`], pero con una fuente de atraso alto: el
    /// recorrido debe pedir una velocidad mayor que sin atraso.
    fn run_recording_rate_with_lag(text: &str, own_secs: f64, lag_secs: f64) -> Vec<Option<f32>> {
        let rates: ReceivedRates = Arc::new(Mutex::new(Vec::new()));
        let collector = Arc::new(Collector::default());
        let stt = ScriptedStt::new(&[Ok(text)]);
        let mut pipeline = SegmentPipeline::start(
            PipelineConfig {
                input_language: InputLanguage::Es,
                voice: voice(),
            },
            engines_recording_rates(stt, rates.clone()),
            Arc::new(FixedLag(lag_secs)),
            collector,
        )
        .unwrap();
        pipeline
            .submit(job_with_own_secs(1, OutputMode::En, own_secs))
            .unwrap();
        pipeline.finish().unwrap();
        let received = rates.lock().unwrap().clone();
        received
    }

    /// Procesa los segmentos con la entrada indicada y devuelve los eventos.
    fn run(
        input: InputLanguage,
        stt: Arc<ScriptedStt>,
        jobs: Vec<SegmentJob>,
    ) -> (Vec<PipelineEvent>, u64) {
        let collector = Arc::new(Collector::default());
        let mut pipeline = SegmentPipeline::start(
            PipelineConfig {
                input_language: input,
                voice: voice(),
            },
            engines(stt),
            Arc::new(crate::timeline::NoQueue),
            collector.clone(),
        )
        .unwrap();
        for job in jobs {
            pipeline.submit(job).unwrap();
        }
        pipeline.finish().unwrap();
        (collector.events(), pipeline.progress())
    }

    fn completed(events: &[PipelineEvent]) -> Vec<(u32, OutputStatus)> {
        events
            .iter()
            .filter_map(|e| match e {
                PipelineEvent::Completed { segment_id, status } => Some((*segment_id, *status)),
                _ => None,
            })
            .collect()
    }

    fn incidents(events: &[PipelineEvent]) -> Vec<(u32, IncidentStage, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                PipelineEvent::Incident {
                    segment_id,
                    stage,
                    reason,
                    ..
                } => Some((*segment_id, *stage, reason.clone())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn dubs_segments_in_order_with_translation() {
        let stt = ScriptedStt::new(&[Ok("hola uno"), Ok("hola dos")]);
        let (events, progress) = run(
            InputLanguage::Es,
            stt,
            vec![job(0, OutputMode::En), job(1, OutputMode::En)],
        );
        assert_eq!(
            events,
            vec![
                PipelineEvent::Transcribed {
                    segment_id: 0,
                    text: "hola uno".into()
                },
                PipelineEvent::Translated {
                    segment_id: 0,
                    text: "EN:hola uno".into()
                },
                PipelineEvent::Planned {
                    segment_id: 0,
                    rate: crate::tempo::MAX_RATE,
                    original_secs: 0.01,
                    projected_lag_secs: 0.0,
                },
                PipelineEvent::AudioChunk {
                    segment_id: 0,
                    seq: 0,
                    pcm: loud(1000)
                },
                PipelineEvent::AudioChunk {
                    segment_id: 0,
                    seq: 1,
                    pcm: loud(2000)
                },
                PipelineEvent::Completed {
                    segment_id: 0,
                    status: OutputStatus::Complete
                },
                PipelineEvent::Transcribed {
                    segment_id: 1,
                    text: "hola dos".into()
                },
                PipelineEvent::Translated {
                    segment_id: 1,
                    text: "EN:hola dos".into()
                },
                PipelineEvent::Planned {
                    segment_id: 1,
                    rate: crate::tempo::MAX_RATE,
                    original_secs: 0.01,
                    projected_lag_secs: 0.0,
                },
                PipelineEvent::AudioChunk {
                    segment_id: 1,
                    seq: 0,
                    pcm: loud(1000)
                },
                PipelineEvent::AudioChunk {
                    segment_id: 1,
                    seq: 1,
                    pcm: loud(2000)
                },
                PipelineEvent::Completed {
                    segment_id: 1,
                    status: OutputStatus::Complete
                },
            ]
        );
        // Dos segmentos completados y cuatro bloques de audio.
        assert_eq!(progress, 6);
    }

    #[test]
    fn same_language_skips_translation() {
        let stt = ScriptedStt::new(&[Ok("buenas tardes")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es)]);
        assert!(!events
            .iter()
            .any(|e| matches!(e, PipelineEvent::Translated { .. })));
        assert_eq!(completed(&events), vec![(0, OutputStatus::Complete)]);
    }

    #[test]
    fn original_segment_completes_without_using_engines() {
        let stt = ScriptedStt::new(&[Ok("solo el segundo")]);
        let (events, _) = run(
            InputLanguage::Es,
            stt.clone(),
            vec![job(0, OutputMode::Original), job(1, OutputMode::En)],
        );
        assert_eq!(
            events[0],
            PipelineEvent::Completed {
                segment_id: 0,
                status: OutputStatus::Complete
            }
        );
        assert_eq!(stt.calls_left(), 0);
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Complete), (1, OutputStatus::Complete)]
        );
    }

    #[test]
    fn transcription_failure_omits_only_that_segment() {
        let stt = ScriptedStt::new(&[Err("motor caído"), Ok("sigue")]);
        let (events, _) = run(
            InputLanguage::Es,
            stt,
            vec![job(0, OutputMode::En), job(1, OutputMode::En)],
        );
        assert_eq!(
            incidents(&events),
            vec![(
                0,
                IncidentStage::Transcription,
                "transcription_failed".into()
            )]
        );
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Omitted), (1, OutputStatus::Complete)]
        );
    }

    #[test]
    fn empty_transcript_is_an_incident() {
        let stt = ScriptedStt::new(&[Ok("   ")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::En)]);
        assert_eq!(
            incidents(&events),
            vec![(0, IncidentStage::Transcription, "empty_transcript".into())]
        );
        assert_eq!(completed(&events), vec![(0, OutputStatus::Omitted)]);
    }

    #[test]
    fn translation_failure_omits_and_continues() {
        let stt = ScriptedStt::new(&[Ok("falla-traduccion"), Ok("bien")]);
        let (events, _) = run(
            InputLanguage::Es,
            stt,
            vec![job(0, OutputMode::En), job(1, OutputMode::En)],
        );
        assert_eq!(
            incidents(&events),
            vec![(0, IncidentStage::Translation, "translation_failed".into())]
        );
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Omitted), (1, OutputStatus::Complete)]
        );
    }

    #[test]
    fn synthesis_failure_before_audio_is_omitted() {
        let stt = ScriptedStt::new(&[Ok("falla-antes")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es)]);
        assert_eq!(
            incidents(&events),
            vec![(0, IncidentStage::Synthesis, "synthesis_failed".into())]
        );
        assert_eq!(completed(&events), vec![(0, OutputStatus::Omitted)]);
    }

    #[test]
    fn synthesis_failure_after_audio_is_partial_and_next_segment_continues() {
        let stt = ScriptedStt::new(&[Ok("falla-despues"), Ok("sigue bien")]);
        let (events, _) = run(
            InputLanguage::Es,
            stt,
            vec![job(0, OutputMode::Es), job(1, OutputMode::Es)],
        );
        assert_eq!(
            incidents(&events),
            vec![(0, IncidentStage::Synthesis, "synthesis_failed".into())]
        );
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Partial), (1, OutputStatus::Complete)]
        );
        let first_chunks = events
            .iter()
            .filter(|e| matches!(e, PipelineEvent::AudioChunk { segment_id: 0, .. }))
            .count();
        assert_eq!(first_chunks, 1);
    }

    /// Un segmento que llega transcrito no vuelve a pasar por el reconocedor, y
    /// el fallo de ese reconocimiento es una incidencia del segmento.
    #[test]
    fn transcribed_input_skips_the_recognizer() {
        let stt = ScriptedStt::new(&[]);
        let transcribed = |segment_id, result| SegmentJob {
            segment_id,
            mode: OutputMode::Es,
            input: SegmentInput::Transcribed(result),
            own_secs: 0.01,
            own_end_secs: 0.01,
        };
        let empty = CliError::new(
            avi_core::exit_codes::ExitCode::InvalidInput,
            "empty_transcript",
            "No se reconoció voz en el audio.",
        );
        let (events, _) = run(
            InputLanguage::Es,
            stt,
            vec![
                transcribed(
                    0,
                    Ok(avi_core::engine::TranscriptWithWords {
                        text: "hola mundo".to_string(),
                        words: vec![
                            avi_core::engine::WordTimestamp {
                                word: "hola".to_string(),
                                start_sec: 0.0,
                                end_sec: 0.0005,
                            },
                            avi_core::engine::WordTimestamp {
                                word: "mundo".to_string(),
                                start_sec: 0.001,
                                end_sec: 0.0015,
                            },
                        ],
                    }),
                ),
                transcribed(1, Err(empty)),
            ],
        );
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Complete), (1, OutputStatus::Omitted)]
        );
        assert_eq!(
            incidents(&events),
            vec![(1, IncidentStage::Transcription, "empty_transcript".into())]
        );
    }

    /// El control de tempo pide un `rate` mayor que el natural cuando la
    /// duración estimada del texto traducido excede la propia del segmento.
    #[test]
    fn pipeline_requests_rate_above_natural_when_text_overruns_segment() {
        // «EN:» + 100 caracteres sin límites de frase estiman ~5,7 s en
        // inglés contra un original de 1 s: el cociente topa en el máximo.
        let rates = run_recording_rate(&"a".repeat(100), 1.0);
        assert_eq!(rates.len(), 1, "una sola síntesis: {rates:?}");
        let rate = rates[0].expect("el recorrido siempre pide ritmo");
        assert!(rate > 1.0, "rate {rate} debe superar el natural");
        assert_eq!(rate, crate::tempo::MAX_RATE);
    }

    /// En un recorrido de un solo segmento, el `rate` recibido es exactamente
    /// el que calcula un controlador nuevo con el mismo texto, idioma y
    /// duración propia: es la equivalencia con la vía local de `speech dub`.
    #[test]
    fn single_segment_pipeline_rate_matches_fresh_controller() {
        let text = "hola mundo esto es una frase de prueba";
        let own_secs = 2.0;
        let rates = run_recording_rate(text, own_secs);
        assert_eq!(rates.len(), 1, "una sola síntesis: {rates:?}");
        // La traducción del doble antepone «EN:» al texto transcrito.
        let translated = format!("EN:{text}");
        let expected = crate::tempo::TempoController::new().plan(&translated, "en", own_secs, 0.0);
        assert_eq!(rates[0], Some(expected));
    }

    /// Un bloque de 10 ms de silencio.
    fn quiet() -> Vec<i16> {
        vec![0; 240]
    }

    #[test]
    fn trimmer_cuts_long_edge_silence() {
        let mut trimmer = EdgeSilenceTrimmer::new();
        // 0,5 s de silencio, una voz de 10 ms y 0,5 s de silencio.
        let mut out = Vec::new();
        for _ in 0..50 {
            out.extend(trimmer.push(&quiet()));
        }
        out.extend(trimmer.push(&loud(1000)));
        for _ in 0..50 {
            out.extend(trimmer.push(&quiet()));
        }
        out.extend(trimmer.finish());
        // 0,10 s + 10 ms + 0,10 s a 24 kHz.
        assert_eq!(out.len(), 2400 + 240 + 2400);
        assert!(out[..2400].iter().all(|&s| s == 0));
        assert_eq!(&out[2400..2640], loud(1000).as_slice());
    }

    #[test]
    fn trimmer_keeps_interior_silence() {
        let mut trimmer = EdgeSilenceTrimmer::new();
        let mut out = Vec::new();
        out.extend(trimmer.push(&loud(1000)));
        for _ in 0..50 {
            out.extend(trimmer.push(&quiet()));
        }
        out.extend(trimmer.push(&loud(1000)));
        out.extend(trimmer.finish());
        assert_eq!(out.len(), 240 + 50 * 240 + 240);
    }

    #[test]
    fn trimmer_passes_voice_unchanged_even_in_odd_blocks() {
        let mut trimmer = EdgeSilenceTrimmer::new();
        let voice_pcm = vec![1000i16; 1000];
        let mut out = Vec::new();
        for block in voice_pcm.chunks(7) {
            out.extend(trimmer.push(block));
        }
        out.extend(trimmer.finish());
        assert_eq!(out, voice_pcm);
    }

    #[test]
    fn trimmer_emits_nothing_for_pure_silence() {
        let mut trimmer = EdgeSilenceTrimmer::new();
        let mut out = Vec::new();
        for _ in 0..30 {
            out.extend(trimmer.push(&quiet()));
        }
        out.extend(trimmer.push(&[0; 100]));
        out.extend(trimmer.finish());
        assert!(out.is_empty());
    }

    /// Con un atraso proyectado alto el recorrido pide una velocidad mayor
    /// que sin atraso, y el evento `Planned` publica el atraso usado.
    #[test]
    fn high_projected_lag_requests_a_higher_rate() {
        let text = "hola mundo esto es una frase de prueba";
        let own_secs = 2.0;
        let without = run_recording_rate(text, own_secs);
        let with_lag = run_recording_rate_with_lag(text, own_secs, 8.0);
        assert_eq!(without.len(), 1);
        assert_eq!(with_lag.len(), 1);
        let without = without[0].expect("el recorrido siempre pide ritmo");
        let with_lag = with_lag[0].expect("el recorrido siempre pide ritmo");
        assert!(
            with_lag > without,
            "con atraso {with_lag} debe superar a sin atraso {without}"
        );
        // Y coincide con lo que calcula un controlador nuevo con ese atraso.
        let expected = crate::tempo::TempoController::new().plan(
            &spoken_text(&format!("EN:{text}"), "en"),
            "en",
            own_secs,
            8.0,
        );
        assert_eq!(with_lag, expected);
    }

    /// El control de tempo cuenta el texto ya verbalizado que va al motor.
    #[test]
    fn tempo_counts_the_verbalized_text() {
        let text = "nos vemos a las 7:15 con 45% de lluvia";
        let own_secs = 2.0;
        let rates = run_recording_rate(text, own_secs);
        let spoken = spoken_text(&format!("EN:{text}"), "en");
        assert!(!spoken.contains("7:15"), "{spoken}");
        let expected = crate::tempo::TempoController::new().plan(&spoken, "en", own_secs, 0.0);
        assert_eq!(rates, vec![Some(expected)]);
    }

    #[test]
    fn cancelled_pipeline_discards_pending_segments() {
        let stt = ScriptedStt::new(&[Ok("no se procesa")]);
        let collector = Arc::new(Collector::default());
        let mut pipeline = SegmentPipeline::start(
            PipelineConfig {
                input_language: InputLanguage::Es,
                voice: voice(),
            },
            engines(stt.clone()),
            Arc::new(crate::timeline::NoQueue),
            collector.clone(),
        )
        .unwrap();
        pipeline.cancel();
        pipeline.submit(job(0, OutputMode::En)).unwrap();
        pipeline.finish().unwrap();
        assert!(collector.events().is_empty());
        assert_eq!(stt.calls_left(), 1);
    }
}
