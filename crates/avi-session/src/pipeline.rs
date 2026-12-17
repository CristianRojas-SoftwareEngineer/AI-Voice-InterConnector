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
//! 1. La transcripción de cada segmento en cuanto llega.
//! 2. La confirmación del texto, la traducción y la síntesis, en el orden de los
//!    segmentos. De un segmento cerrado por corte forzado se confirma enseguida
//!    todo salvo las últimas palabras, que esperan a que se transcriba el
//!    siguiente, para unir los textos y confirmar la cola, o al fin de la
//!    entrada. Cada síntesis lleva las cifras en palabras y sale con el
//!    silencio de sus bordes recortado.
//!
//! Cada fallo se convierte en una incidencia del segmento afectado y no
//! bloquea a los siguientes. Un segmento en modo original no usa ningún motor.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;

use anyhow::Context;
use avi_core::engine::{transcribe_speech, SttEngine, TranslationEngine};
use avi_core::exit_codes::CliError;
use avi_core::{validate_synthesis_text, SpeechSynthesizer, SynthesisRequest, VoiceSelection};

use crate::events::{IncidentStage, InputLanguage, OutputMode, OutputStatus};
use crate::merge::{merge_window_text, Word, ACCUMULATED_TAIL_WORDS};
use crate::tempo::TempoController;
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
#[derive(Debug, Clone, PartialEq)]
pub struct SegmentJob {
    pub segment_id: u32,
    /// Modo vigente del segmento. En modo original no se usa ningún motor.
    pub mode: OutputMode,
    /// El segmento terminó por un corte forzado: su texto se confirma al
    /// transcribir el siguiente.
    pub forced_cut: bool,
    /// Audio PCM mono a 16 kHz que se transcribe. Puede ir vacío en modo
    /// original.
    pub audio: Vec<i16>,
    /// Duración propia del segmento en segundos (sin el contexto previo de
    /// un corte forzado): es el original contra el que el control de tempo
    /// elige el ritmo de la síntesis.
    pub own_secs: f64,
}

/// Evento del recorrido de un segmento.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineEvent {
    /// Texto confirmado del segmento, ya unido con el de su vecino.
    Transcribed { segment_id: u32, text: String },
    /// Texto traducido; solo si el idioma de salida difiere del de entrada.
    Translated { segment_id: u32, text: String },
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
    forced_cut: bool,
    own_secs: f64,
}

enum Transcription {
    /// Segmento en modo original: no se transcribe.
    Skipped,
    Text(Vec<Word>),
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
    /// Arranca los dos hilos del recorrido.
    pub fn start(
        config: PipelineConfig,
        engines: SessionEngines,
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
            sink,
            progress: progress.clone(),
            cancel: cancel.clone(),
            held: None,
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
            forced_cut: job.forced_cut,
            own_secs: job.own_secs,
        };
        let outcome = if job.mode == OutputMode::Original {
            Transcription::Skipped
        } else {
            match transcribe_speech(stt, &job.audio) {
                Ok(text) => Transcription::Text(text.split_whitespace().map(Word::plain).collect()),
                Err(e) => Transcription::Failed(e),
            }
        };
        if texts.send(Transcribed { meta, outcome }).is_err() {
            return;
        }
    }
}

/// Cola de un segmento cortado a la fuerza, a la espera del siguiente. Si el
/// segmento era largo, su prefijo ya se confirmó como primera parte y aquí
/// queda solo la cola, con la duración propia que le corresponde.
struct Held {
    meta: SegmentMeta,
    words: Vec<Word>,
    /// Número de secuencia del siguiente bloque de audio del segmento.
    next_seq: u32,
    /// La primera parte falló y el segmento ya se completó: la cola solo
    /// sirve para la unión con el siguiente texto y no se sintetiza.
    finished: bool,
}

/// Resultado de confirmar una parte de un segmento.
struct PartOutcome {
    /// Número de secuencia del siguiente bloque de audio del segmento.
    next_seq: u32,
    /// La parte falló o se canceló: el segmento ya no admite más partes.
    failed: bool,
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

/// Indica si la palabra termina en un signo de puntuación que cierra un tramo
/// del discurso.
fn ends_with_break(word: &str) -> bool {
    word.ends_with(['.', ',', ';', ':', '!', '?'])
}

/// Segunda etapa: une los textos, traduce y sintetiza.
struct Confirmer {
    config: PipelineConfig,
    engines: SessionEngines,
    sink: Arc<dyn PipelineSink>,
    progress: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    held: Option<Held>,
    /// Control de tempo del recorrido: vive en este hilo y procesa los
    /// segmentos en orden, así su retraso acumulado sigue el orden de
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
                    self.flush_held();
                    self.complete(meta.segment_id, OutputStatus::Complete);
                }
                Transcription::Failed(error) => {
                    self.flush_held();
                    self.fail(
                        meta.segment_id,
                        IncidentStage::Transcription,
                        error.reason,
                        error.message,
                    );
                }
                Transcription::Text(words) => {
                    let words = match self.held.take() {
                        Some(held) => {
                            let merged = merge_window_text(&held.words, &words);
                            let mut joined = merged.words;
                            let rest = joined.split_off(merged.kept_accumulated);
                            self.finish_held(held, joined);
                            rest
                        }
                        None => words,
                    };
                    if meta.forced_cut {
                        self.hold(meta, words);
                    } else {
                        self.confirm(meta, words);
                    }
                }
            }
        }
        if !self.cancelled() {
            self.flush_held();
        }
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Confirma la cola pendiente sin el texto de un vecino.
    fn flush_held(&mut self) {
        if let Some(mut held) = self.held.take() {
            let words = std::mem::take(&mut held.words);
            self.finish_held(held, words);
        }
    }

    /// Confirma como última parte del segmento retenido el texto indicado. Si
    /// la primera parte falló, el segmento ya está completado y no se hace
    /// nada.
    fn finish_held(&mut self, held: Held, words: Vec<Word>) {
        if held.finished {
            return;
        }
        self.confirm_part(held.meta, words, held.meta.own_secs, held.next_seq, true);
    }

    /// Retiene la cola de un segmento cortado a la fuerza. La unión con el
    /// texto siguiente solo compara y cambia las últimas palabras del
    /// segmento: si el texto supera ese tramo, el prefijo se confirma ya como
    /// primera parte y solo se retiene la cola. Retener el segmento entero
    /// hacía llegar dos segmentos a la vez al único hilo de síntesis y creaba
    /// la cola.
    fn hold(&mut self, meta: SegmentMeta, mut words: Vec<Word>) {
        if words.len() <= ACCUMULATED_TAIL_WORDS {
            self.held = Some(Held {
                meta,
                words,
                next_seq: 0,
                finished: false,
            });
            return;
        }
        // El corte cae tras la última palabra con puntuación que deje al menos
        // las palabras que la unión puede cambiar; sin puntuación, justo ahí.
        let max_cut = words.len() - ACCUMULATED_TAIL_WORDS;
        let cut = (1..=max_cut)
            .rev()
            .find(|&s| ends_with_break(&words[s - 1].text))
            .unwrap_or(max_cut);
        let tail = words.split_off(cut);
        let prefix_chars = joined_text(&words).chars().count();
        let total_chars = prefix_chars + 1 + joined_text(&tail).chars().count();
        let share = prefix_chars as f64 / total_chars as f64;
        let outcome = self.confirm_part(meta, words, meta.own_secs * share, 0, false);
        self.held = Some(Held {
            meta: SegmentMeta {
                own_secs: meta.own_secs * (1.0 - share),
                ..meta
            },
            words: tail,
            next_seq: outcome.next_seq,
            finished: outcome.failed,
        });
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
        self.fail_part(segment_id, stage, reason, message, 0);
    }

    /// Registra una incidencia y completa el segmento: parcial si ya se
    /// entregó audio (`next_seq > 0`) y omitido si no.
    fn fail_part(
        &self,
        segment_id: u32,
        stage: IncidentStage,
        reason: String,
        message: String,
        next_seq: u32,
    ) {
        self.emit(PipelineEvent::Incident {
            segment_id,
            stage,
            reason,
            message,
        });
        let status = if next_seq > 0 {
            OutputStatus::Partial
        } else {
            OutputStatus::Omitted
        };
        self.complete(segment_id, status);
    }

    /// Traduce y sintetiza el texto confirmado de un segmento entero.
    fn confirm(&mut self, meta: SegmentMeta, words: Vec<Word>) {
        self.confirm_part(meta, words, meta.own_secs, 0, true);
    }

    /// Traduce y sintetiza una parte del segmento, con la duración propia
    /// indicada y numerando los bloques de audio desde `seq_start`. Con
    /// `finish` emite `Completed` al terminar con éxito; un fallo siempre
    /// completa el segmento.
    fn confirm_part(
        &mut self,
        meta: SegmentMeta,
        words: Vec<Word>,
        own_secs: f64,
        seq_start: u32,
        finish: bool,
    ) -> PartOutcome {
        let id = meta.segment_id;
        let text = joined_text(&words);
        if text.trim().is_empty() {
            if seq_start > 0 {
                // Una segunda parte vacía no resta lo ya entregado.
                if finish {
                    self.complete(id, OutputStatus::Complete);
                }
                return PartOutcome {
                    next_seq: seq_start,
                    failed: false,
                };
            }
            self.fail(
                id,
                IncidentStage::Transcription,
                "empty_transcript".into(),
                "No se reconoció voz en el audio.".into(),
            );
            return PartOutcome {
                next_seq: seq_start,
                failed: true,
            };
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
                    self.fail_part(id, IncidentStage::Translation, reason, message, seq_start);
                    return PartOutcome {
                        next_seq: seq_start,
                        failed: true,
                    };
                }
            }
        };
        // El motor pronuncia mal las cifras: el texto que se sintetiza, y que
        // cuenta el control de tempo, va con ellas en palabras.
        let final_text = spoken_text(&final_text, token);
        if let Err(e) = validate_synthesis_text(&final_text) {
            self.fail_part(id, IncidentStage::Synthesis, e.reason, e.message, seq_start);
            return PartOutcome {
                next_seq: seq_start,
                failed: true,
            };
        }
        self.synthesize(id, final_text, token, own_secs, seq_start, finish)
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
        seq_start: u32,
        finish: bool,
    ) -> PartOutcome {
        // El control de tempo elige el ritmo según la duración propia del
        // segmento y el retraso acumulado; solo este recorrido lo pide.
        let rate = self.tempo.plan(&text, language, own_secs);
        let request = SynthesisRequest {
            text: text.clone(),
            voice: self.config.voice.clone(),
            language: language.to_string(),
            temperature: None,
            seed: None,
            rate: Some(rate),
        };
        let mut seq = seq_start;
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
            return PartOutcome {
                next_seq: seq,
                failed: true,
            };
        }
        let (reason, message) = match result {
            Ok(()) if seq > seq_start => {
                // Solo una síntesis con éxito y con audio actualiza el
                // control: las fallidas, canceladas u omitidas no cuentan.
                self.tempo.observe(
                    &text,
                    language,
                    own_secs,
                    delivered_samples as f64 / avi_core::ENGINE_SAMPLE_RATE as f64,
                    rate,
                );
                if finish {
                    self.complete(id, OutputStatus::Complete);
                }
                return PartOutcome {
                    next_seq: seq,
                    failed: false,
                };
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
        PartOutcome {
            next_seq: seq,
            failed: true,
        }
    }
}

/// Palabras unidas por espacios.
fn joined_text(words: &[Word]) -> String {
    words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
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
        fn transcribe(&self, _audio_pcm: &[i16]) -> anyhow::Result<String> {
            match self.0.lock().unwrap().pop_front() {
                Some(Ok(text)) => Ok(text),
                Some(Err(e)) => Err(anyhow::anyhow!(e)),
                None => Err(anyhow::anyhow!("sin más resultados en el guion")),
            }
        }
    }

    /// Traduce anteponiendo un prefijo; falla si el texto contiene
    /// `falla-traduccion`.
    pub struct PrefixTranslator(pub &'static str);

    impl TranslationEngine for PrefixTranslator {
        fn translate(&self, text: &str) -> anyhow::Result<String> {
            if text.contains("falla-traduccion") {
                anyhow::bail!("fallo de traducción simulado");
            }
            Ok(format!("{}{text}", self.0))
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
            es_to_en: Arc::new(PrefixTranslator("EN:")),
            en_to_es: Arc::new(PrefixTranslator("ES:")),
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

    fn job(segment_id: u32, mode: OutputMode, forced_cut: bool) -> SegmentJob {
        job_with_own_secs(segment_id, mode, forced_cut, 0.01)
    }

    /// Trabajo con la duración propia indicada, para las pruebas del control
    /// de tempo: el texto guionado y `own_secs` fijan el `rate` esperado.
    fn job_with_own_secs(
        segment_id: u32,
        mode: OutputMode,
        forced_cut: bool,
        own_secs: f64,
    ) -> SegmentJob {
        SegmentJob {
            segment_id,
            mode,
            forced_cut,
            audio: vec![0; 160],
            own_secs,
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
            collector,
        )
        .unwrap();
        pipeline
            .submit(job_with_own_secs(1, OutputMode::En, false, own_secs))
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
            vec![job(0, OutputMode::En, false), job(1, OutputMode::En, false)],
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
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es, false)]);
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
            vec![
                job(0, OutputMode::Original, false),
                job(1, OutputMode::En, false),
            ],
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
            vec![job(0, OutputMode::En, false), job(1, OutputMode::En, false)],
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
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::En, false)]);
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
            vec![job(0, OutputMode::En, false), job(1, OutputMode::En, false)],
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
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es, false)]);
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
            vec![job(0, OutputMode::Es, false), job(1, OutputMode::Es, false)],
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

    #[test]
    fn forced_cut_waits_for_next_segment_and_merges_overlap() {
        let stt = ScriptedStt::new(&[
            Ok("uno dos tres cuatro cinco"),
            Ok("cuatro cinco seis siete"),
        ]);
        let (events, _) = run(
            InputLanguage::Es,
            stt,
            vec![job(0, OutputMode::Es, true), job(1, OutputMode::Es, false)],
        );
        let texts: Vec<(u32, String)> = events
            .iter()
            .filter_map(|e| match e {
                PipelineEvent::Transcribed { segment_id, text } => {
                    Some((*segment_id, text.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            vec![
                (0, "uno dos tres cuatro cinco".to_string()),
                (1, "seis siete".to_string())
            ]
        );
    }

    #[test]
    fn forced_cut_at_end_of_input_is_confirmed_alone() {
        let stt = ScriptedStt::new(&[Ok("palabras sueltas")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es, true)]);
        assert_eq!(completed(&events), vec![(0, OutputStatus::Complete)]);
    }

    #[test]
    fn forced_cut_followed_by_failure_confirms_the_tail_first() {
        let stt = ScriptedStt::new(&[Ok("una frase larga"), Err("fallo")]);
        let (events, _) = run(
            InputLanguage::Es,
            stt,
            vec![job(0, OutputMode::Es, true), job(1, OutputMode::Es, false)],
        );
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Complete), (1, OutputStatus::Omitted)]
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
        let expected = crate::tempo::TempoController::new().plan(&translated, "en", own_secs);
        assert_eq!(rates[0], Some(expected));
    }

    fn audio_seqs(events: &[PipelineEvent], segment: u32) -> Vec<u32> {
        events
            .iter()
            .filter_map(|e| match e {
                PipelineEvent::AudioChunk {
                    segment_id, seq, ..
                } if *segment_id == segment => Some(*seq),
                _ => None,
            })
            .collect()
    }

    fn transcribed_texts(events: &[PipelineEvent], segment: u32) -> Vec<String> {
        events
            .iter()
            .filter_map(|e| match e {
                PipelineEvent::Transcribed { segment_id, text } if *segment_id == segment => {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    }

    /// Un segmento forzado de más de 10 palabras emite el audio de su prefijo
    /// antes de que llegue el texto siguiente, y al llegar este completa con la
    /// cola unida y la numeración continua.
    #[test]
    fn long_forced_cut_confirms_prefix_before_next_text() {
        let stt = ScriptedStt::new(&[
            Ok("a1 a2 a3 a4. a5 a6 a7 a8 a9 a10 a11 a12 a13 a14"),
            Ok("b1 b2"),
        ]);
        let collector = Arc::new(Collector::default());
        let mut pipeline = SegmentPipeline::start(
            PipelineConfig {
                input_language: InputLanguage::Es,
                voice: voice(),
            },
            engines(stt),
            collector.clone(),
        )
        .unwrap();
        pipeline.submit(job(0, OutputMode::Es, true)).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while audio_seqs(&collector.events(), 0).len() < 2 {
            assert!(
                std::time::Instant::now() < deadline,
                "sin audio del prefijo"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // El prefijo ya sonó y el segmento sigue abierto.
        assert!(completed(&collector.events()).is_empty());

        pipeline.submit(job(1, OutputMode::Es, false)).unwrap();
        pipeline.finish().unwrap();
        let events = collector.events();
        assert_eq!(audio_seqs(&events, 0), vec![0, 1, 2, 3]);
        assert_eq!(
            transcribed_texts(&events, 0),
            vec![
                "a1 a2 a3 a4.".to_string(),
                "a5 a6 a7 a8 a9 a10 a11 a12 a13 a14".to_string()
            ]
        );
        assert_eq!(
            completed(&events),
            vec![(0, OutputStatus::Complete), (1, OutputStatus::Complete)]
        );
    }

    /// Sin puntuación el corte deja justo las últimas 10 palabras en la cola.
    #[test]
    fn long_forced_cut_without_punctuation_keeps_ten_word_tail() {
        let stt = ScriptedStt::new(&[Ok("a1 a2 a3 a4 a5 a6 a7 a8 a9 a10 a11 a12 a13")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es, true)]);
        assert_eq!(
            transcribed_texts(&events, 0),
            vec![
                "a1 a2 a3".to_string(),
                "a4 a5 a6 a7 a8 a9 a10 a11 a12 a13".to_string()
            ]
        );
        assert_eq!(audio_seqs(&events, 0), vec![0, 1, 2, 3]);
        assert_eq!(completed(&events), vec![(0, OutputStatus::Complete)]);
    }

    /// Con 10 palabras o menos el segmento se retiene entero.
    #[test]
    fn short_forced_cut_is_held_whole() {
        let stt = ScriptedStt::new(&[Ok("a1 a2 a3 a4 a5 a6 a7 a8 a9 a10")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es, true)]);
        assert_eq!(transcribed_texts(&events, 0).len(), 1);
        assert_eq!(audio_seqs(&events, 0), vec![0, 1]);
    }

    /// Si la primera parte falla, el segmento se completa y la cola no se
    /// sintetiza.
    #[test]
    fn failed_first_part_completes_and_drops_the_tail() {
        let stt = ScriptedStt::new(&[Ok("falla-antes a2 a3 a4 a5 a6 a7 a8 a9 a10 a11 a12 a13")]);
        let (events, _) = run(InputLanguage::Es, stt, vec![job(0, OutputMode::Es, true)]);
        assert_eq!(
            incidents(&events),
            vec![(0, IncidentStage::Synthesis, "synthesis_failed".into())]
        );
        assert_eq!(completed(&events), vec![(0, OutputStatus::Omitted)]);
        assert_eq!(transcribed_texts(&events, 0).len(), 1);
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

    /// El control de tempo cuenta el texto ya verbalizado que va al motor.
    #[test]
    fn tempo_counts_the_verbalized_text() {
        let text = "nos vemos a las 7:15 con 45% de lluvia";
        let own_secs = 2.0;
        let rates = run_recording_rate(text, own_secs);
        let spoken = spoken_text(&format!("EN:{text}"), "en");
        assert!(!spoken.contains("7:15"), "{spoken}");
        let expected = crate::tempo::TempoController::new().plan(&spoken, "en", own_secs);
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
            collector.clone(),
        )
        .unwrap();
        pipeline.cancel();
        pipeline.submit(job(0, OutputMode::En, false)).unwrap();
        pipeline.finish().unwrap();
        assert!(collector.events().is_empty());
        assert_eq!(stt.calls_left(), 1);
    }
}
