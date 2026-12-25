// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Sesión en vivo, independiente del transporte.
//!
//! [`LiveSession`] recibe el audio capturado a la frecuencia nativa del
//! dispositivo y lo limpia de ruido antes de usarlo: guarda la voz limpia a esa
//! misma frecuencia en `original.pcm`, y a 16 kHz puntúa con el detector de
//! actividad vocal la señal para reconocer. El audio sin limpiar no se escribe
//! nunca. Un hilo propio segmenta ese audio
//! transcribiendo cada pieza una sola vez y entrega el texto ya conservado
//! de cada unidad al recorrido de [`crate::pipeline`]; así el hilo que
//! recibe el audio nunca espera al
//! reconocedor. Todo lo que ocurre en la sesión sale por un [`SessionSink`]
//! como mensajes del catálogo v1 y bloques `audio.out`, y se registra en
//! `events.jsonl`, incluido el motivo de cada corte (`segment.cut`).
//!
//! El reloj de sesión cuenta las muestras nativas recibidas, desde 0. El
//! limpiador y los remuestreadores descartan su retardo propio al inicio, de modo
//! que la muestra `j` de 16 kHz corresponde exactamente al instante de la muestra
//! nativa `j * frecuencia_nativa / 16000`. Las posiciones de los segmentos se
//! convierten con esa razón. Si un bloque declara una posición posterior a lo
//! recibido, porque la captura se detuvo o el transporte perdió audio, el hueco
//! se rellena con silencio también en `original.pcm`, de modo que el reloj siga
//! al tiempo real. Toda discontinuidad queda registrada.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{bail, ensure, Context};
use avi_audio::AntialiasStreamResampler;
use avi_core::engine::{
    ensure_trailing_silence, leading_voice_offset, transcribe_speech, SttEngine,
    TranscriptWithWords, WordTimestamp,
};
use avi_core::{
    DenoiseModel, NoiseCleaner, VadModel, VoiceActivityDetector, VoiceSelection,
    CLEANER_SAMPLE_RATE, ENGINE_SAMPLE_RATE,
};
use avi_store::{SessionStatus, SessionWriter};
use serde_json::{json, Value};

use crate::events::{
    AudioOut, ClientMessage, IncidentStage, InputLanguage, OutputMode, OutputStatus, ServerMessage,
    TakeAction,
};
pub use crate::pipeline::SessionEngines;
use crate::pipeline::{
    PipelineConfig, PipelineEvent, PipelineSink, SegmentInput, SegmentJob, SegmentPipeline,
    TranslationMode,
};
use crate::segmenter::{AudioSegmenter, ClosedSegment, Step, SAMPLE_RATE};
use crate::silence::shorten_silences;

/// Hueco máximo de la captura que se rellena con silencio, en segundos. Uno
/// mayor no es un corte de audio, sino una suspensión del equipo o un mensaje
/// mal formado, y rellenarlo escribiría audio sin límite.
const MAX_FILLED_GAP_SECS: u64 = 60;

/// Parámetros de una sesión.
#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Idioma que se habla en la entrada.
    pub input_language: InputLanguage,
    /// Voz con la que se sintetiza.
    pub voice: VoiceSelection,
    /// Frecuencia nativa, en Hz, del audio que se recibe.
    pub native_sample_rate: u32,
    /// Modo de salida con el que empieza la sesión.
    pub initial_mode: OutputMode,
}

/// Destino de lo que produce la sesión. Se invoca con el estado de la sesión
/// tomado, un mensaje tras otro en el orden en que se registran: no debe
/// bloquear ni volver a llamar a la sesión.
pub trait SessionSink: Send + Sync {
    /// Mensaje JSON del catálogo, hacia el navegador.
    fn message(&self, message: ServerMessage);
    /// Bloque de audio sintetizado, hacia el navegador.
    fn audio(&self, block: AudioOut);
}

/// Resultado de una sesión terminada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionEnd {
    /// Muestras nativas recibidas en total.
    pub final_input_sample: u64,
    /// Segmentos completos o parciales.
    pub emitted: u32,
    /// Segmentos omitidos.
    pub omitted: u32,
}

/// Segmento cerrado que aún no termina su recorrido.
struct Pending {
    segment_id: u32,
    mode: OutputMode,
    enqueued: Instant,
    /// Muestras de salida entregadas hasta ahora: al completar el segmento
    /// es su duración entregada para la línea de tiempo.
    delivered_samples: usize,
}

/// Estado compartido entre el hilo que recibe el audio y los del recorrido.
struct Shared {
    /// Línea de tiempo de la reproducción: su atraso proyectado alimenta el
    /// lazo de tempo. El orden de locks es `Shared` primero y esta línea
    /// después; nunca al revés, y nunca se retiene durante la síntesis.
    timeline: Arc<crate::timeline::OutputTimeline>,
    writer: SessionWriter,
    sink: Arc<dyn SessionSink>,
    pending: VecDeque<Pending>,
    /// Segmento cuya salida ya anunció `output.started`.
    started: Option<u32>,
    emitted: u32,
    omitted: u32,
    /// Muestras nativas recibidas hasta ahora.
    input_sample: u64,
    /// Bytes acumulados de `live-output.pcm`.
    live_output_bytes: u64,
    /// Primer fallo de escritura del almacén, que se devuelve al llamador.
    failure: Option<anyhow::Error>,
}

impl Shared {
    /// Anota un evento en `events.jsonl` con el instante de sesión, la
    /// posición de entrada y el tamaño de la salida en vivo en ese instante.
    fn log(&mut self, mut event: Value) {
        if let Value::Object(fields) = &mut event {
            fields.insert(
                "session_ms".into(),
                json!((self.timeline.now_secs() * 1_000.0) as u64),
            );
            fields.insert("input_sample".into(), json!(self.input_sample));
            fields.insert("live_output_bytes".into(), json!(self.live_output_bytes));
        }
        if let Err(e) = self.writer.log(&event) {
            self.failure.get_or_insert(e);
        }
    }

    /// Registra un mensaje del catálogo y lo entrega al destino.
    fn send(&mut self, message: ServerMessage) {
        let value = serde_json::to_value(&message).expect("un mensaje del protocolo se serializa");
        self.log(value);
        self.sink.message(message);
    }

    /// Informa de la cola tras un cambio.
    fn publish_backlog(&mut self) {
        let oldest_wait_ms = self
            .pending
            .front()
            .map_or(0, |p| p.enqueued.elapsed().as_millis() as u64);
        let pending_segments = self.pending.len() as u32;
        self.send(ServerMessage::Backlog {
            pending_segments,
            oldest_wait_ms,
        });
    }

    fn mode_of(&self, segment_id: u32) -> Option<OutputMode> {
        self.pending
            .iter()
            .find(|p| p.segment_id == segment_id)
            .map(|p| p.mode)
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Traduce los eventos del recorrido a mensajes del catálogo y a la salida en
/// vivo.
struct LiveSink {
    shared: Arc<Mutex<Shared>>,
}

impl PipelineSink for LiveSink {
    fn emit(&self, event: PipelineEvent) {
        let mut shared = lock(&self.shared);
        match event {
            PipelineEvent::Transcribed { segment_id, text } => {
                // El texto confirmado solo queda en el registro de la sesión.
                shared.log(json!({
                    "type": "segment.transcribed",
                    "segment_id": segment_id,
                    "text": text,
                }));
            }
            PipelineEvent::Translated { segment_id, text } => {
                // La traducción solo queda en el registro de la sesión.
                shared.log(json!({
                    "type": "segment.translated",
                    "segment_id": segment_id,
                    "text": text,
                }));
            }
            PipelineEvent::Planned {
                segment_id,
                rate,
                original_secs,
                projected_lag_secs,
            } => {
                // La velocidad elegida solo queda en el registro de la sesión.
                shared.log(json!({
                    "type": "segment.tempo",
                    "segment_id": segment_id,
                    "rate": rate,
                    "original_secs": original_secs,
                    "projected_lag_secs": projected_lag_secs,
                }));
            }
            PipelineEvent::AudioChunk {
                segment_id,
                seq,
                pcm,
            } => {
                if shared.started != Some(segment_id) {
                    shared.started = Some(segment_id);
                    if let Some(mode) = shared.mode_of(segment_id) {
                        shared.send(ServerMessage::OutputStarted { segment_id, mode });
                    }
                    // Solo el doblaje ocupa la línea de reproducción; el modo
                    // original suena al margen de ella.
                    if shared.mode_of(segment_id) != Some(OutputMode::Original) {
                        shared.timeline.note_first_audio(segment_id);
                    }
                }
                if let Some(pending) = shared
                    .pending
                    .iter_mut()
                    .find(|p| p.segment_id == segment_id)
                {
                    pending.delivered_samples += pcm.len();
                }
                match shared.writer.append_live_output(&pcm) {
                    Ok(bytes) => shared.live_output_bytes = bytes,
                    Err(e) => {
                        shared.failure.get_or_insert(e);
                    }
                }
                shared.sink.audio(AudioOut {
                    segment_id,
                    seq,
                    pcm,
                });
            }
            PipelineEvent::Incident {
                segment_id,
                stage,
                reason,
                message,
            } => {
                // El mensaje completo queda en el registro; el mensaje al
                // cliente no lleva texto y se entrega sin volver a registrar.
                shared.log(json!({
                    "type": "incident",
                    "segment_id": segment_id,
                    "stage": stage,
                    "reason": reason,
                    "message": message,
                }));
                shared.sink.message(ServerMessage::Incident {
                    segment_id,
                    stage,
                    reason,
                });
            }
            PipelineEvent::Completed { segment_id, status } => {
                // El modo original no sintetiza: suena en cuanto su turno llega.
                if shared.started != Some(segment_id)
                    && shared.mode_of(segment_id) == Some(OutputMode::Original)
                {
                    shared.started = Some(segment_id);
                    shared.send(ServerMessage::OutputStarted {
                        segment_id,
                        mode: OutputMode::Original,
                    });
                }
                match status {
                    OutputStatus::Omitted => shared.omitted += 1,
                    OutputStatus::Complete | OutputStatus::Partial => shared.emitted += 1,
                }
                // La duración realmente entregada entra en la línea de
                // reproducción al completar el segmento; un segmento que
                // falló sin audio no registra ninguna y el siguiente se
                // proyecta desde su propia emisión. El modo original nunca
                // se registró y tampoco aporta duración.
                let delivered_samples = shared
                    .pending
                    .iter()
                    .find(|p| p.segment_id == segment_id)
                    .map_or(0, |p| p.delivered_samples);
                if delivered_samples > 0
                    && matches!(status, OutputStatus::Complete | OutputStatus::Partial)
                {
                    shared.timeline.note_delivered(
                        segment_id,
                        delivered_samples as f64 / ENGINE_SAMPLE_RATE as f64,
                    );
                }
                shared.send(ServerMessage::OutputEnded { segment_id, status });
                shared.pending.retain(|p| p.segment_id != segment_id);
                shared.publish_backlog();
            }
        }
    }
}

/// Audio de la entrada ya limpio, alineado muestra a muestra con lo recibido.
struct CleanInput {
    /// La voz limpia, a la frecuencia nativa: la que se guarda y se oye.
    voice: Vec<i16>,
    /// La señal para reconocer, a 16 kHz.
    for_recognition: Vec<f32>,
}

/// Limpieza de la entrada: lleva el audio nativo a la frecuencia del limpiador y
/// reparte lo que sale. Entre todas sus salidas suma exactamente las muestras
/// recibidas, también con micrófonos que no trabajan a esa frecuencia.
struct InputCleaner {
    cleaner: Box<dyn NoiseCleaner>,
    to_cleaner: AntialiasStreamResampler,
    to_native: AntialiasStreamResampler,
    to_recognition: AntialiasStreamResampler,
}

impl InputCleaner {
    fn new(model: &dyn DenoiseModel, native_rate: u32) -> anyhow::Result<Self> {
        let resampler = |from, to| {
            AntialiasStreamResampler::new(from, to)
                .context("no se pudo crear el remuestreador de entrada")
        };
        Ok(Self {
            cleaner: model
                .cleaner()
                .context("no se pudo cargar el modelo de limpieza de ruido")?,
            to_cleaner: resampler(native_rate, CLEANER_SAMPLE_RATE)?,
            to_native: resampler(CLEANER_SAMPLE_RATE, native_rate)?,
            to_recognition: resampler(CLEANER_SAMPLE_RATE, SAMPLE_RATE as u32)?,
        })
    }

    fn push(&mut self, pcm_native: &[i16]) -> anyhow::Result<CleanInput> {
        let native: Vec<f32> = pcm_native.iter().map(|s| f32::from(*s) / 32768.0).collect();
        let clean = self.cleaner.push(&self.to_cleaner.push(&native)?)?;
        Ok(CleanInput {
            voice: to_pcm16(&self.to_native.push(&clean.voice)?),
            for_recognition: self.to_recognition.push(&clean.for_recognizer)?,
        })
    }

    /// Cierra la entrada y devuelve el audio que seguía retenido.
    fn finish(self) -> anyhow::Result<CleanInput> {
        let Self {
            mut cleaner,
            mut to_cleaner,
            mut to_native,
            mut to_recognition,
        } = self;
        let mut clean = cleaner.push(&to_cleaner.finish()?)?;
        clean.append(cleaner.finish()?);
        let mut voice = to_native.push(&clean.voice)?;
        voice.extend(to_native.finish()?);
        let mut for_recognition = to_recognition.push(&clean.for_recognizer)?;
        for_recognition.extend(to_recognition.finish()?);
        Ok(CleanInput {
            voice: to_pcm16(&voice),
            for_recognition,
        })
    }
}

fn to_pcm16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

/// Sesión en vivo. Sus métodos los invoca un solo hilo a la vez, el que atiende
/// el canal de audio y control.
pub struct LiveSession {
    shared: Arc<Mutex<Shared>>,
    /// Frecuencia nativa de la entrada, para convertir `output.played` y el
    /// fin propio de cada segmento al reloj de sesión.
    native_rate: u32,
    progress: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    /// Limpieza de la entrada; se retira al detener la sesión.
    input: Option<InputCleaner>,
    detector: Box<dyn VoiceActivityDetector>,
    /// Canal hacia el hilo de segmentación; se cierra al detener la sesión.
    windows: Option<Sender<WorkerInput>>,
    /// Hilo de segmentación, que al terminar devuelve el recorrido.
    worker: Option<JoinHandle<SegmentPipeline>>,
    /// Muestras a 16 kHz que aún no completan una ventana.
    window_buf: Vec<f32>,
    window_len: usize,
    next_window_start: u64,
    expected_seq: Option<u32>,
    /// Muestras nativas recibidas.
    received: u64,
    take_open: bool,
    stopped: bool,
}

impl LiveSession {
    /// Arranca la sesión: crea el limpiador, el detector y el recorrido de
    /// segmentos. Falla si el modelo de limpieza no carga o si el sintetizador no
    /// entrega audio a 24 kHz.
    pub fn start(
        config: SessionConfig,
        engines: SessionEngines,
        denoise_model: Arc<dyn DenoiseModel>,
        vad_model: Arc<dyn VadModel>,
        writer: SessionWriter,
        sink: Arc<dyn SessionSink>,
    ) -> anyhow::Result<Self> {
        ensure!(
            engines.synthesizer.sample_rate() == ENGINE_SAMPLE_RATE,
            "el sintetizador entrega audio a {} Hz y la sesión espera {} Hz",
            engines.synthesizer.sample_rate(),
            ENGINE_SAMPLE_RATE
        );
        let detector = vad_model
            .detector()
            .context("no se pudo crear el detector de actividad vocal")?;
        let window_len = detector.window_len();
        let input = InputCleaner::new(denoise_model.as_ref(), config.native_sample_rate)?;
        // Un único origen para `session_ms` y para la línea de tiempo.
        let timeline = Arc::new(crate::timeline::OutputTimeline::new(Instant::now()));
        let shared = Arc::new(Mutex::new(Shared {
            timeline: timeline.clone(),
            writer,
            sink,
            pending: VecDeque::new(),
            started: None,
            emitted: 0,
            omitted: 0,
            input_sample: 0,
            live_output_bytes: 0,
            failure: None,
        }));
        let stt = engines.stt.clone();
        let pipeline = SegmentPipeline::start(
            PipelineConfig {
                input_language: config.input_language,
                voice: config.voice,
                translation_mode: TranslationMode::WithContext,
                natural_rate: false,
            },
            engines,
            timeline,
            Arc::new(LiveSink {
                shared: shared.clone(),
            }),
        )?;
        let progress = pipeline.progress_counter();
        let cancel = pipeline.cancel_flag();
        let segmenter = AudioSegmenter::new(window_len, config.initial_mode, config.input_language);
        // El historial ha de cubrir la transcripción más larga posible; si no,
        // la extracción del audio se sale de él.
        let history_keep = segmenter.max_span_samples() as usize;
        let worker = SegmentationWorker {
            segmenter,
            detector: vad_model
                .detector()
                .context("no se pudo crear el detector del hilo de segmentación")?,
            stt,
            language: config.input_language,
            pipeline,
            shared: shared.clone(),
            native_rate: config.native_sample_rate,
            history: Vec::new(),
            history_base: 0,
            history_keep,
        };
        let (windows, inputs) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("avi-session-segmentation".to_string())
            .spawn(move || worker.run(inputs))
            .context("no se pudo arrancar el hilo de segmentación")?;
        Ok(Self {
            shared,
            native_rate: config.native_sample_rate,
            progress,
            cancel,
            input: Some(input),
            detector,
            windows: Some(windows),
            worker: Some(worker),
            window_buf: Vec::new(),
            window_len,
            next_window_start: 0,
            expected_seq: None,
            received: 0,
            take_open: false,
            stopped: false,
        })
    }

    /// Recibe un bloque de audio nativo: registra las discontinuidades de
    /// secuencia o de posición, lo limpia, guarda la voz limpia en `original.pcm`
    /// y alimenta al segmentador. Si la posición del bloque se adelanta a lo
    /// recibido, la captura perdió audio: el hueco se rellena con silencio para
    /// que la cuenta de muestras siga al reloj real. Devuelve el primer fallo de
    /// escritura del almacén o del detector.
    pub fn push_audio(
        &mut self,
        seq: u32,
        first_sample: u64,
        pcm_native: &[i16],
    ) -> anyhow::Result<()> {
        ensure!(!self.stopped, "la sesión ya no acepta audio");
        {
            let mut shared = lock(&self.shared);
            if let Some(failure) = shared.failure.take() {
                return Err(failure);
            }
            if let Some(expected) = self.expected_seq.filter(|expected| *expected != seq) {
                shared.log(json!({
                    "type": "discontinuity",
                    "kind": "seq",
                    "expected": expected,
                    "got": seq,
                }));
            }
            if first_sample != self.received {
                shared.log(json!({
                    "type": "discontinuity",
                    "kind": "position",
                    "expected": self.received,
                    "got": first_sample,
                }));
            }
        }
        self.expected_seq = Some(seq.wrapping_add(1));
        let rate = u64::from(self.native_rate);
        let mut missing = first_sample.saturating_sub(self.received);
        if missing <= MAX_FILLED_GAP_SECS * rate {
            while missing > 0 {
                let count = missing.min(rate);
                self.ingest(&vec![0; count as usize])?;
                missing -= count;
            }
        }
        self.ingest(pcm_native)
    }

    /// Limpia audio nativo consecutivo. La cuenta de muestras avanza con lo
    /// recibido, aunque el limpiador entregue su parte algo después.
    fn ingest(&mut self, pcm_native: &[i16]) -> anyhow::Result<()> {
        lock(&self.shared).input_sample += pcm_native.len() as u64;
        self.received += pcm_native.len() as u64;
        let clean = self
            .input
            .as_mut()
            .context("la sesión ya no acepta audio")?
            .push(pcm_native)?;
        self.accept(clean)
    }

    /// Guarda la voz limpia y entrega al detector la señal para reconocer.
    fn accept(&mut self, clean: CleanInput) -> anyhow::Result<()> {
        lock(&self.shared).writer.append_original(&clean.voice)?;
        self.feed_16k(&clean.for_recognition)
    }

    /// Solicita un modo de salida. Rige desde el siguiente segmento que se abra
    /// tras el audio ya recibido, y lo informa `mode.applied` en cuanto el hilo
    /// de segmentación llega a ese punto.
    pub fn request_mode(&mut self, mode: OutputMode) -> anyhow::Result<()> {
        ensure!(!self.stopped, "la sesión ya no acepta solicitudes");
        self.send(WorkerInput::Mode(mode))
    }

    /// Registra el inicio o el fin de una toma. Abrir una toma abierta o cerrar
    /// una que no lo está es un error.
    pub fn mark_take(&mut self, action: TakeAction) -> anyhow::Result<()> {
        ensure!(!self.stopped, "la sesión ya no acepta marcas de toma");
        match (action, self.take_open) {
            (TakeAction::Start, false) => self.take_open = true,
            (TakeAction::End, true) => self.take_open = false,
            (TakeAction::Start, true) => bail!("ya hay una toma abierta"),
            (TakeAction::End, false) => bail!("no hay una toma abierta"),
        }
        self.log_client(&ClientMessage::TakeMark { action });
        Ok(())
    }

    /// Registra la muestra de entrada en que empezó a sonar una salida y
    /// alimenta la línea de tiempo de reproducción con ella, convertida al
    /// reloj de sesión: si la cuenta por muestra difiere de la llegada en
    /// más de 0,5 s (entrada terminada, aviso tardío o desfase de orígenes),
    /// manda la llegada; en cualquier otro caso manda la cuenta.
    pub fn output_played(&mut self, segment_id: u32, input_sample: u64) {
        // Se anota la muestra tal como la informó el navegador en
        // `reported_input_sample` antes de que el registro sobrescriba el
        // campo común `input_sample` con el contador de recepción: la
        // reconstrucción de la tarea 4 y la medición con hardware real de
        // la tarea 3 leen la declarada, no la de llegada.
        let mut value = serde_json::to_value(&ClientMessage::OutputPlayed {
            segment_id,
            input_sample,
        })
        .expect("un mensaje del protocolo se serializa");
        if let Value::Object(fields) = &mut value {
            fields.insert("reported_input_sample".into(), json!(input_sample));
        }
        lock(&self.shared).log(value);
        let shared = lock(&self.shared);
        let arrival_secs = shared.timeline.now_secs();
        let start_secs =
            crate::timeline::converted_start(input_sample, self.native_rate, arrival_secs);
        shared.timeline.note_played(segment_id, start_secs);
    }

    /// Contador de progreso del recorrido: avanza con cada segmento completado
    /// y con cada bloque de audio emitido.
    pub fn progress(&self) -> u64 {
        self.progress.load(Ordering::SeqCst)
    }

    /// Mismo contador que [`LiveSession::progress`], para consultarlo desde otro
    /// hilo, por ejemplo durante una parada ordenada.
    pub fn progress_counter(&self) -> Arc<AtomicU64> {
        self.progress.clone()
    }

    /// Indicador que aborta el recorrido: se corta la síntesis en curso y se
    /// descartan los segmentos pendientes.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    /// Termina el audio de la sesión: vacía el limpiador, cierra la toma abierta
    /// y el segmento abierto, vacía la cola y emite `session.draining` y
    /// `session.ended`. La ficha queda en vaciado desde el principio, a la espera
    /// de que se prepare el video definitivo; si algo falla queda como
    /// recuperable.
    pub fn stop(mut self) -> anyhow::Result<SessionEnd> {
        self.stopped = true;
        let shared = self.shared.clone();
        let draining = lock(&shared).writer.set_status(SessionStatus::Draining);
        let end = draining.and_then(|()| self.drain());
        if end.is_err() {
            if let Err(e) = lock(&shared).writer.set_status(SessionStatus::Recoverable) {
                eprintln!("No se pudo marcar la sesión como recuperable: {e:#}");
            }
        }
        end
    }

    fn drain(mut self) -> anyhow::Result<SessionEnd> {
        // El audio que el limpiador retiene es el final de la última frase: sale
        // antes de cerrarla.
        if let Some(input) = self.input.take() {
            let rest = input.finish()?;
            self.accept(rest)?;
        }
        if self.take_open {
            self.take_open = false;
            self.log_client(&ClientMessage::TakeMark {
                action: TakeAction::End,
            });
        }
        // Al cerrarse el canal, el hilo de segmentación cierra el segmento
        // abierto, emite `session.draining` y devuelve el recorrido.
        self.windows = None;
        let mut pipeline = self
            .worker
            .take()
            .expect("la sesión sigue abierta")
            .join()
            .map_err(|_| anyhow::anyhow!("el hilo de segmentación terminó con un pánico"))?;
        pipeline.finish()?;

        let mut shared = lock(&self.shared);
        let end = SessionEnd {
            final_input_sample: self.received,
            emitted: shared.emitted,
            omitted: shared.omitted,
        };
        shared.send(ServerMessage::SessionEnded {
            final_input_sample: end.final_input_sample,
            emitted: end.emitted,
            omitted: end.omitted,
        });
        match shared.failure.take() {
            Some(failure) => Err(failure),
            None => Ok(end),
        }
    }

    /// Registra un mensaje del navegador tal como llegó.
    fn log_client(&self, message: &ClientMessage) {
        let value = serde_json::to_value(message).expect("un mensaje del protocolo se serializa");
        lock(&self.shared).log(value);
    }

    /// Entrega una ventana o una solicitud al hilo de segmentación.
    fn send(&self, input: WorkerInput) -> anyhow::Result<()> {
        self.windows
            .as_ref()
            .context("la sesión ya no acepta audio")?
            .send(input)
            .map_err(|_| anyhow::anyhow!("el hilo de segmentación terminó antes de tiempo"))
    }

    /// Puntúa las ventanas completas de audio a 16 kHz y las entrega, con su
    /// audio, al hilo de segmentación.
    fn feed_16k(&mut self, samples: &[f32]) -> anyhow::Result<()> {
        self.window_buf.extend_from_slice(samples);
        while self.window_buf.len() >= self.window_len {
            let window: Vec<f32> = self.window_buf.drain(..self.window_len).collect();
            let probability = self.detector.speech_probability(&window)?;
            let start = self.next_window_start;
            self.next_window_start += self.window_len as u64;
            self.send(WorkerInput::Window {
                probability,
                start,
                samples: to_pcm16(&window),
            })?;
        }
        Ok(())
    }
}

/// Lo que recibe el hilo de segmentación, en el orden en que ocurrió.
enum WorkerInput {
    /// Ventana puntuada por el detector, con su audio a 16 kHz.
    Window {
        probability: f32,
        start: u64,
        samples: Vec<i16>,
    },
    Mode(OutputMode),
}

/// Hilo que segmenta y transcribe. Segmentar requiere al reconocedor, y el
/// reconocedor es uno solo: por eso este hilo hace tanto las transcripciones
/// que deciden un corte como las de los segmentos, en el orden del audio, y
/// el hilo que recibe el audio nunca espera al reconocedor.
struct SegmentationWorker {
    segmenter: AudioSegmenter,
    /// Detector propio para recortar el silencio inicial de cada fragmento
    /// antes de transcribirlo: se crea una vez al arrancar y la función de
    /// recorte lo resetea por fragmento.
    detector: Box<dyn VoiceActivityDetector>,
    stt: Arc<dyn SttEngine>,
    /// Idioma que se habla en la sesión.
    language: InputLanguage,
    pipeline: SegmentPipeline,
    shared: Arc<Mutex<Shared>>,
    native_rate: u32,
    /// Últimos segundos de audio a 16 kHz y la posición de su primera muestra.
    history: Vec<i16>,
    history_base: u64,
    history_keep: usize,
}

impl SegmentationWorker {
    fn run(mut self, inputs: Receiver<WorkerInput>) -> SegmentPipeline {
        for input in inputs {
            match input {
                WorkerInput::Mode(mode) => {
                    self.segmenter.request_mode(mode);
                    let from_segment_id = self.segmenter.next_segment_id();
                    lock(&self.shared).send(ServerMessage::ModeApplied {
                        mode,
                        from_segment_id,
                    });
                }
                WorkerInput::Window {
                    probability,
                    start,
                    samples,
                } => {
                    self.history.extend_from_slice(&samples);
                    let mut step = self.segmenter.push_window(probability, start);
                    loop {
                        match step {
                            Step::Decide { from, to } => {
                                step = self.resolve_decision(from, to);
                            }
                            Step::Closed(units) => {
                                for unit in &units {
                                    self.announce(unit);
                                }
                                for unit in units {
                                    self.submit(unit);
                                }
                                break;
                            }
                            Step::Continue => break,
                        }
                    }
                    if self.history.len() > self.history_keep {
                        let excess = self.history.len() - self.history_keep;
                        self.history.drain(..excess);
                        self.history_base += excess as u64;
                    }
                }
            }
        }
        // Fin de la entrada: se atienden los pasos de cierre hasta que no
        // quede ninguno. Cada unidad cerrada se anuncia al salir; el aviso
        // de vaciado va tras anunciar la última y antes de entregarlas.
        let mut last_units: Vec<ClosedSegment> = Vec::new();
        let mut step = self.segmenter.finish();
        loop {
            match step {
                Step::Decide { from, to } => {
                    step = self.resolve_decision(from, to);
                }
                Step::Closed(units) => {
                    for unit in &units {
                        self.announce(unit);
                    }
                    last_units.extend(units);
                    step = self.segmenter.finish();
                }
                Step::Continue => break,
            }
        }
        lock(&self.shared).send(ServerMessage::SessionDraining {});
        for unit in last_units {
            self.submit(unit);
        }
        self.pipeline
    }

    /// Transcribe el tramo que pide el segmentador y le entrega el resultado.
    /// Un audio sin palabras se entrega como lista vacía; cualquier otro
    /// fallo es una incidencia visible de segmentación y se resuelve sin
    /// palabras. Registra la decisión con su desenlace: `cut` solo si esa
    /// transcripción cerró al menos una unidad.
    fn resolve_decision(&mut self, from: u64, to: u64) -> Step {
        let segment_id = self
            .segmenter
            .current_segment_id()
            .expect("una decisión pendiente tiene su segmento abierto");
        let started = Instant::now();
        let outcome = self.decision_words(from, to);
        let elapsed_ms = started.elapsed().as_millis() as u64;
        let (words, result, effective_from) = match &outcome {
            Ok((words, effective_from)) => (words.clone(), "ok", *effective_from),
            Err(e) if e.reason == "empty_transcript" => (Vec::new(), "empty", from),
            Err(_) => (Vec::new(), "failed", from),
        };
        let step = match outcome {
            Ok((words, _)) => self.segmenter.decide(words),
            Err(e) if e.reason == "empty_transcript" => self.segmenter.decide(Vec::new()),
            Err(e) => {
                // La incidencia completa (mensaje y detalle) queda en el
                // registro; al cliente solo llega el motivo, como siempre.
                {
                    let mut shared = lock(&self.shared);
                    shared.log(json!({
                        "type": "incident",
                        "segment_id": segment_id,
                        "stage": IncidentStage::Segmentation,
                        "reason": e.reason,
                        "message": e.message,
                        "detail": e.detail,
                    }));
                    shared.sink.message(ServerMessage::Incident {
                        segment_id,
                        stage: IncidentStage::Segmentation,
                        reason: e.reason,
                    });
                }
                self.segmenter.decide_failed()
            }
        };
        let decision_outcome = match (result, &step) {
            ("failed", _) => "failed",
            (_, Step::Closed(units)) if !units.is_empty() => "cut",
            _ => "no_cut",
        };
        lock(&self.shared).log(json!({
            "type": "segment.decision",
            "segment_id": segment_id,
            "from_sample": to_native(self.native_rate, effective_from),
            "to_sample": to_native(self.native_rate, to),
            "words": words.iter().map(|w| w.to_json()).collect::<Vec<_>>(),
            "outcome": decision_outcome,
            "elapsed_ms": elapsed_ms,
        }));
        step
    }

    /// Palabras del tramo que pide el segmentador, con tiempos en segundos
    /// desde el inicio de la sesión, y el inicio efectivo transcrito tras
    /// recortar el silencio inicial del fragmento. Los silencios largos
    /// entre intervenciones se acortan antes de transcribir y los tiempos se
    /// devuelven en la posición del audio completo. El error conserva todo
    /// el `CliError`: `empty_transcript` significa «sin palabras» y
    /// cualquier otro es un fallo visible que el bucle resuelve sin
    /// palabras para esa pieza, registrando mensaje y detalle.
    fn decision_words(
        &mut self,
        from: u64,
        to: u64,
    ) -> Result<(Vec<WordTimestamp>, u64), avi_core::exit_codes::CliError> {
        let from = from.max(self.history_base);
        let begin = (from - self.history_base) as usize;
        let end = (to - self.history_base) as usize;
        let trim = leading_voice_offset(&self.history[begin..end], &mut *self.detector);
        if trim >= end - begin {
            return Err(avi_core::exit_codes::CliError::new(
                avi_core::exit_codes::ExitCode::InvalidInput,
                "empty_transcript",
                "No se reconoció voz en el audio.",
            ));
        }
        let effective_from = from + trim as u64;
        let offset = effective_from as f64 / SAMPLE_RATE as f64;
        let mut shortened = shorten_silences(&self.history[begin + trim..end], &mut *self.detector)
            .map_err(|e| avi_core::exit_codes::CliError {
                code: avi_core::exit_codes::ExitCode::TranscriptionFailed,
                reason: "transcription_failed".into(),
                message: "No se pudo detectar la voz del audio.".into(),
                detail: Some(format!("{e:#}")),
            })?;
        // Silencio garantizado tras la última voz del fragmento: sin él, un
        // fragmento que termina en el onset de la palabra siguiente puede
        // vaciar la decodificación entera aunque empiece bien.
        ensure_trailing_silence(&mut shortened.pcm);
        transcribe_speech(self.stt.as_ref(), &shortened.pcm, self.language).map(|t| {
            (
                t.words
                    .into_iter()
                    .map(|w| WordTimestamp {
                        word: w.word,
                        start_sec: shortened.source_secs(w.start_sec) + offset,
                        end_sec: shortened.source_secs(w.end_sec) + offset,
                    })
                    .collect(),
                effective_from,
            )
        })
    }

    /// Anuncia un segmento cerrado y lo suma a la cola.
    fn announce(&self, segment: &ClosedSegment) {
        let mut shared = lock(&self.shared);
        shared.send(ServerMessage::SegmentClosed {
            segment_id: segment.id,
            start_sample: to_native(self.native_rate, segment.own_start),
            end_sample: to_native(self.native_rate, segment.own_end),
            mode: segment.mode,
        });
        // El motivo del corte solo queda en el registro de la sesión.
        shared.log(json!({
            "type": "segment.cut",
            "segment_id": segment.id,
            "cut": segment.cut.as_str(),
        }));
        shared.pending.push_back(Pending {
            segment_id: segment.id,
            mode: segment.mode,
            enqueued: Instant::now(),
            delivered_samples: 0,
        });
        shared.publish_backlog();
    }

    /// Entrega el segmento al recorrido con el texto que el segmentador
    /// conservó de sus piezas: ya viene reconocido y este hilo nunca llama
    /// al reconocedor para obtenerlo. En modo original el audio va vacío,
    /// porque el recorrido conserva el intervalo sin transcribir; su texto se
    /// registra aquí, para que las versiones posteriores no lo reconozcan otra
    /// vez.
    fn submit(&self, segment: ClosedSegment) {
        let input = if segment.mode == OutputMode::Original {
            if !segment.text.trim().is_empty() {
                lock(&self.shared).log(json!({
                    "type": "segment.transcribed",
                    "segment_id": segment.id,
                    "text": segment.text,
                }));
            }
            SegmentInput::Audio(Vec::new())
        } else {
            SegmentInput::Transcribed(TranscriptWithWords {
                text: segment.text.clone(),
                words: segment.words.clone(),
            })
        };
        let submitted = self.pipeline.submit(SegmentJob {
            segment_id: segment.id,
            mode: segment.mode,
            input,
            own_secs: (segment.own_end - segment.own_start) as f64 / SAMPLE_RATE as f64,
            own_end_secs: to_native(self.native_rate, segment.own_end) as f64
                / self.native_rate as f64,
            context_only: false,
        });
        if let Err(e) = submitted {
            lock(&self.shared).failure.get_or_insert(e);
        }
    }
}

/// Convierte una posición de 16 kHz en muestras nativas, redondeando.
fn to_native(native_rate: u32, position_16k: u64) -> u64 {
    let rate = u128::from(native_rate);
    let rounded =
        (u128::from(position_16k) * rate + u128::from(SAMPLE_RATE) / 2) / u128::from(SAMPLE_RATE);
    rounded as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::IncidentStage;
    use crate::pipeline::test_doubles::{engines, voice, ScriptedStt};
    use avi_core::engine::PassthroughDenoise;
    use avi_core::CleanAudio;
    use avi_store::{SessionId, SessionMeta, SessionStore};

    const WINDOW: usize = 512;

    /// Detector doble: la probabilidad de cada ventana sale de un guion y, pasado
    /// el guion, es silencio.
    struct ScriptedVad(Vec<f32>);

    struct ScriptedDetector {
        script: Vec<f32>,
        next: usize,
    }

    impl VadModel for ScriptedVad {
        fn detector(&self) -> anyhow::Result<Box<dyn VoiceActivityDetector>> {
            Ok(Box::new(ScriptedDetector {
                script: self.0.clone(),
                next: 0,
            }))
        }
    }

    impl VoiceActivityDetector for ScriptedDetector {
        fn window_len(&self) -> usize {
            WINDOW
        }

        fn speech_probability(&mut self, _window: &[f32]) -> anyhow::Result<f32> {
            let p = self.script.get(self.next).copied().unwrap_or(0.0);
            self.next += 1;
            Ok(p)
        }

        fn reset(&mut self) {
            self.next = 0;
        }
    }

    /// Guion con habla en las ventanas `[from, to)` y silencio en el resto.
    fn script(len: usize, speech: &[(usize, usize)]) -> Vec<f32> {
        (0..len)
            .map(|i| {
                if speech.iter().any(|(from, to)| (*from..*to).contains(&i)) {
                    0.9
                } else {
                    0.1
                }
            })
            .collect()
    }

    #[derive(Default)]
    struct Recorder {
        messages: Mutex<Vec<ServerMessage>>,
        blocks: Mutex<Vec<AudioOut>>,
    }

    impl SessionSink for Recorder {
        fn message(&self, message: ServerMessage) {
            self.messages.lock().unwrap().push(message);
        }

        fn audio(&self, block: AudioOut) {
            self.blocks.lock().unwrap().push(block);
        }
    }

    impl Recorder {
        fn messages(&self) -> Vec<ServerMessage> {
            self.messages.lock().unwrap().clone()
        }

        fn blocks(&self) -> Vec<AudioOut> {
            self.blocks.lock().unwrap().clone()
        }
    }

    struct Fixture {
        dir: tempfile::TempDir,
        id: SessionId,
        recorder: Arc<Recorder>,
        session: Option<LiveSession>,
    }

    /// Limpiador doble que retiene [`HELD`] muestras, como el real, y marca lo
    /// que limpia: la voz sale a la mitad de amplitud.
    struct HalvingDenoise(Vec<f32>);

    /// Muestras que retiene [`HalvingDenoise`]: 100 ms, el máximo del real.
    const HELD: usize = 4_800;

    impl DenoiseModel for HalvingDenoise {
        fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>> {
            Ok(Box::new(HalvingDenoise(Vec::new())))
        }
    }

    impl HalvingDenoise {
        fn release(&mut self, count: usize) -> CleanAudio {
            let ready: Vec<f32> = self.0.drain(..count).collect();
            CleanAudio {
                voice: ready.iter().map(|s| s / 2.0).collect(),
                for_recognizer: ready,
            }
        }
    }

    impl NoiseCleaner for HalvingDenoise {
        fn push(&mut self, block: &[f32]) -> anyhow::Result<CleanAudio> {
            self.0.extend_from_slice(block);
            Ok(self.release(self.0.len().saturating_sub(HELD)))
        }

        fn finish(mut self: Box<Self>) -> anyhow::Result<CleanAudio> {
            Ok(self.release(self.0.len()))
        }
    }

    fn fixture(rate: u32, mode: OutputMode, vad: Vec<f32>, stt: Arc<ScriptedStt>) -> Fixture {
        fixture_with(rate, mode, vad, stt, Arc::new(PassthroughDenoise))
    }

    fn fixture_with(
        rate: u32,
        mode: OutputMode,
        vad: Vec<f32>,
        stt: Arc<ScriptedStt>,
        denoise: Arc<dyn DenoiseModel>,
    ) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::at(dir.path().to_path_buf());
        let id = SessionId::parse("sesion-de-prueba").unwrap();
        let writer = store
            .create(SessionMeta {
                id: id.clone(),
                input_language: "es".into(),
                voice: "default".into(),
                voice_sha256: String::new(),
                status: SessionStatus::Recording,
                sample_rate: rate,
                video_mime: "video/webm".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                keep: false,
                versions: Vec::new(),
            })
            .unwrap();
        let recorder = Arc::new(Recorder::default());
        let session = LiveSession::start(
            SessionConfig {
                input_language: InputLanguage::Es,
                voice: voice(),
                native_sample_rate: rate,
                initial_mode: mode,
            },
            engines(stt),
            denoise,
            Arc::new(ScriptedVad(vad)),
            writer,
            recorder.clone(),
        )
        .unwrap();
        Fixture {
            dir,
            id,
            recorder,
            session: Some(session),
        }
    }

    impl Fixture {
        fn session(&mut self) -> &mut LiveSession {
            self.session.as_mut().expect("la sesión sigue abierta")
        }

        /// Detiene la sesión; deja disponibles el almacén y el registro.
        fn stop(&mut self) -> anyhow::Result<SessionEnd> {
            self.session.take().expect("la sesión sigue abierta").stop()
        }

        /// Entrega `windows` ventanas de audio nativo en bloques de una ventana.
        fn push_windows(&mut self, first_window: usize, windows: usize, rate: u32) {
            // Frontera nativa de cada ventana: con 44,1 kHz no es un entero por
            // ventana, así que se reparte por posición acumulada.
            let boundary = |window: usize| (window * WINDOW * rate as usize / 16_000) as u64;
            for i in first_window..first_window + windows {
                let first = boundary(i);
                let len = (boundary(i + 1) - first) as usize;
                self.session()
                    .push_audio(i as u32, first, &vec![100i16; len])
                    .unwrap();
            }
        }

        fn events_log(&self) -> Vec<Value> {
            let path = SessionStore::at(self.dir.path().to_path_buf())
                .session_dir(&self.id)
                .join("events.jsonl");
            std::fs::read_to_string(path)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }

        /// Estado publicado en la ficha.
        fn status(&self) -> SessionStatus {
            SessionStore::at(self.dir.path().to_path_buf())
                .load(&self.id)
                .unwrap()
                .status
        }

        /// Muestras guardadas en `original.pcm`.
        fn original(&self) -> Vec<i16> {
            let path = SessionStore::at(self.dir.path().to_path_buf()).original_path(&self.id);
            std::fs::read(path)
                .unwrap()
                .chunks_exact(2)
                .map(|b| i16::from_le_bytes([b[0], b[1]]))
                .collect()
        }

        fn file_len(&self, name: &str) -> u64 {
            let path = SessionStore::at(self.dir.path().to_path_buf())
                .session_dir(&self.id)
                .join(name);
            std::fs::metadata(path).unwrap().len()
        }
    }

    fn types(messages: &[ServerMessage]) -> Vec<String> {
        messages
            .iter()
            .map(|m| {
                serde_json::to_value(m).unwrap()["type"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn dubs_two_segments_in_order_and_records_everything() {
        let vad = script(130, &[(10, 30), (70, 90)]);
        // El segundo tramo empieza en el corte de la pausa tras la primera
        // ráfaga: el reconocedor solo devuelve su propio texto.
        let stt = ScriptedStt::new(&[Ok("hola uno"), Ok("hola dos")]);
        let mut fx = fixture(16_000, OutputMode::En, vad, stt);
        fx.push_windows(0, 130, 16_000);
        let end = fx.stop().unwrap();
        assert_eq!(
            end,
            SessionEnd {
                final_input_sample: 130 * 512,
                emitted: 2,
                omitted: 0
            }
        );

        let messages = fx.recorder.messages();
        let kinds = types(&messages);
        // Los segmentos suenan en orden, uno tras otro, y el cierre de la
        // sesión va al final.
        let flow: Vec<&str> = kinds
            .iter()
            .map(String::as_str)
            .filter(|k| matches!(*k, "output.started" | "output.ended"))
            .collect();
        assert_eq!(
            flow,
            vec![
                "output.started",
                "output.ended",
                "output.started",
                "output.ended"
            ]
        );
        // Entre el vaciado y el fin pueden llegar los mensajes de una frase que
        // seguía pendiente.
        let closing: Vec<&str> = kinds
            .iter()
            .map(String::as_str)
            .filter(|k| matches!(*k, "session.draining" | "session.ended"))
            .collect();
        assert_eq!(closing, ["session.draining", "session.ended"]);
        let last = kinds.iter().rfind(|k| *k != "backlog");
        assert_eq!(last.map(String::as_str), Some("session.ended"));
        let blocks = fx.recorder.blocks();
        let order: Vec<(u32, u32)> = blocks.iter().map(|b| (b.segment_id, b.seq)).collect();
        assert_eq!(order, vec![(0, 0), (0, 1), (1, 0), (1, 1)]);
        // 4 bloques de 240 muestras de 16 bits en la salida en vivo.
        assert_eq!(fx.file_len("live-output.pcm"), 1920);
        assert_eq!(fx.file_len("original.pcm"), 130 * 512 * 2);

        let log = fx.events_log();
        let logged: Vec<&str> = log.iter().map(|e| e["type"].as_str().unwrap()).collect();
        assert!(logged.contains(&"segment.closed"));
        assert_eq!(logged.last(), Some(&"session.ended"));
        assert!(log.iter().all(|e| e.get("input_sample").is_some()));
        assert!(log.iter().all(|e| e.get("session_ms").is_some()));
        let session_ms: Vec<u64> = log
            .iter()
            .map(|e| e["session_ms"].as_u64().unwrap())
            .collect();
        assert!(
            session_ms.windows(2).all(|w| w[0] <= w[1]),
            "session_ms es monotónico: {session_ms:?}"
        );
        assert!(log
            .iter()
            .any(|e| e["type"] == "output.ended" && e["live_output_bytes"] == 960));
        // La traducción, la velocidad elegida y las decisiones solo quedan
        // en el registro, con sus campos de línea de tiempo por etapa.
        let translated: Vec<&Value> = log
            .iter()
            .filter(|e| e["type"] == "segment.translated")
            .collect();
        assert_eq!(translated.len(), 2);
        assert_eq!(translated[0]["text"], "EN:hola uno");
        assert_eq!(translated[1]["text"], "EN:hola dos");
        let tempo: Vec<&Value> = log
            .iter()
            .filter(|e| e["type"] == "segment.tempo")
            .collect();
        assert_eq!(tempo.len(), 2);
        for event in &tempo {
            assert!(event["rate"].as_f64().is_some());
            assert!(event["original_secs"].as_f64().is_some());
            // El atraso proyectado es el real de la línea de tiempo: en esta
            // sesión sin reproducción en curso es la latencia del primer
            // audio menos el fin propio, un valor pequeño y no un cero fijo.
            assert!(event["projected_lag_secs"].as_f64().is_some());
        }
        // Cada fin de turno transcribe su pieza una sola vez: hay dos
        // decisiones y ambas cierran su unidad.
        let decisions: Vec<&Value> = log
            .iter()
            .filter(|e| e["type"] == "segment.decision")
            .collect();
        assert_eq!(decisions.len(), 2);
        assert!(decisions.iter().all(|e| e["outcome"] == "cut"));
        for event in log.iter().filter(|e| e["type"] == "segment.decision") {
            assert!(event["segment_id"].as_u64().is_some());
            assert!(event["from_sample"].as_u64().is_some());
            assert!(event["to_sample"].as_u64().is_some());
            assert!(event["words"].is_array());
            assert!(matches!(
                event["outcome"].as_str(),
                Some("cut" | "no_cut" | "failed")
            ));
            assert!(event["elapsed_ms"].as_u64().is_some());
        }
    }

    #[test]
    fn mode_applies_to_the_next_segment_only() {
        let vad = script(130, &[(10, 30), (70, 90)]);
        // El segmentador transcribe las piezas también en modo original
        // (sus cortes dependen de la puntuación); el recorrido no dobla la
        // primera unidad y solo sintetiza la segunda.
        let stt = ScriptedStt::new(&[Ok("primero"), Ok("segundo")]);
        let mut fx = fixture(48_000, OutputMode::Original, vad, stt.clone());
        fx.push_windows(0, 15, 48_000);
        fx.session().request_mode(OutputMode::En).unwrap();
        fx.push_windows(15, 115, 48_000);
        fx.stop().unwrap();

        let messages = fx.recorder.messages();
        assert!(messages.contains(&ServerMessage::ModeApplied {
            mode: OutputMode::En,
            from_segment_id: 1
        }));
        let closed: Vec<(u32, OutputMode)> = messages
            .iter()
            .filter_map(|m| match m {
                ServerMessage::SegmentClosed {
                    segment_id, mode, ..
                } => Some((*segment_id, *mode)),
                _ => None,
            })
            .collect();
        assert_eq!(closed, vec![(0, OutputMode::Original), (1, OutputMode::En)]);
        assert!(messages.contains(&ServerMessage::OutputEnded {
            segment_id: 0,
            status: OutputStatus::Complete
        }));
        assert!(messages.contains(&ServerMessage::OutputStarted {
            segment_id: 0,
            mode: OutputMode::Original
        }));
        assert_eq!(stt.calls_left(), 0);
        assert!(fx.recorder.blocks().iter().all(|b| b.segment_id == 1));
    }

    #[test]
    fn failures_do_not_block_following_segments() {
        let vad = script(200, &[(10, 30), (70, 90), (130, 150)]);
        let stt = ScriptedStt::new(&[Err("motor caído"), Ok("falla-despues"), Ok("sigue bien")]);
        let mut fx = fixture(16_000, OutputMode::Es, vad, stt);
        fx.push_windows(0, 200, 16_000);
        let end = fx.stop().unwrap();
        // La primera unidad queda sin palabras y no se emite; las dos
        // siguientes suenan pese al fallo.
        assert_eq!(end.emitted, 2);
        assert_eq!(end.omitted, 0);

        let messages = fx.recorder.messages();
        let closed_ids: Vec<u32> = messages
            .iter()
            .filter_map(|m| match m {
                ServerMessage::SegmentClosed { segment_id, .. } => Some(*segment_id),
                _ => None,
            })
            .collect();
        assert_eq!(closed_ids, vec![1, 2]);
        let ended: Vec<(u32, OutputStatus)> = messages
            .iter()
            .filter_map(|m| match m {
                ServerMessage::OutputEnded { segment_id, status } => Some((*segment_id, *status)),
                _ => None,
            })
            .collect();
        assert_eq!(
            ended,
            vec![(1, OutputStatus::Partial), (2, OutputStatus::Complete)]
        );
        let incidents: Vec<(u32, IncidentStage, String)> = messages
            .iter()
            .filter_map(|m| match m {
                ServerMessage::Incident {
                    segment_id,
                    stage,
                    reason,
                } => Some((*segment_id, *stage, reason.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            incidents,
            vec![
                (
                    0,
                    IncidentStage::Segmentation,
                    "transcription_failed".into()
                ),
                (1, IncidentStage::Synthesis, "synthesis_failed".into()),
            ]
        );
    }

    /// Un fallo del reconocedor en la transcripción que decide un corte es
    /// una incidencia `segmentation` visible; la sesión sigue sin cortar ese
    /// segmento y lo procesa al cerrarse por su pausa natural.
    #[test]
    fn failed_decision_is_a_visible_segmentation_incident_and_session_continues() {
        // Habla con una pausa breve (ventanas 70-75) que pide una decisión:
        // la primera llamada transcribe la decisión y falla; la segunda
        // transcribe el segmento al cerrarse.
        let vad = script(220, &[(10, 70), (75, 140)]);
        let stt = ScriptedStt::new(&[Err("motor caído"), Ok("hola mundo")]);
        let mut fx = fixture(16_000, OutputMode::Es, vad, stt.clone());
        fx.push_windows(0, 220, 16_000);
        let end = fx.stop().unwrap();
        assert_eq!(end.emitted, 1);
        assert_eq!(end.omitted, 0);
        assert_eq!(stt.calls_left(), 0);

        let messages = fx.recorder.messages();
        let incidents: Vec<(u32, IncidentStage, String)> = messages
            .iter()
            .filter_map(|m| match m {
                ServerMessage::Incident {
                    segment_id,
                    stage,
                    reason,
                } => Some((*segment_id, *stage, reason.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            incidents,
            vec![(
                0,
                IncidentStage::Segmentation,
                "transcription_failed".into()
            )]
        );
        assert!(messages.contains(&ServerMessage::OutputEnded {
            segment_id: 0,
            status: OutputStatus::Complete
        }));
        // La decisión fallida queda en el registro con resultado `failed`.
        let log = fx.events_log();
        assert!(log.iter().any(|e| e["type"] == "segment.decision"
            && e["segment_id"] == 0
            && e["outcome"] == "failed"));
    }

    #[test]
    fn stop_closes_open_segment_and_take_and_drains() {
        // El habla no termina antes de detener.
        let vad = script(60, &[(10, 60)]);
        let stt = ScriptedStt::new(&[Ok("frase sin terminar")]);
        let mut fx = fixture(16_000, OutputMode::Es, vad, stt);
        fx.session().mark_take(TakeAction::Start).unwrap();
        fx.push_windows(0, 60, 16_000);
        assert!(fx.session().mark_take(TakeAction::Start).is_err());
        let end = fx.stop().unwrap();
        assert_eq!(end.emitted, 1);

        let messages = fx.recorder.messages();
        let kinds = types(&messages);
        let draining = kinds.iter().position(|k| k == "session.draining").unwrap();
        let ended_output = kinds.iter().position(|k| k == "output.ended").unwrap();
        let ended = kinds.iter().position(|k| k == "session.ended").unwrap();
        assert!(draining < ended_output && ended_output < ended);
        assert!(messages.contains(&ServerMessage::SegmentClosed {
            segment_id: 0,
            start_sample: 10 * 512 - 3200,
            end_sample: 60 * 512,
            mode: OutputMode::Es
        }));

        let log = fx.events_log();
        let takes: Vec<&str> = log
            .iter()
            .filter(|e| e["type"] == "take.mark")
            .map(|e| e["action"].as_str().unwrap())
            .collect();
        assert_eq!(takes, vec!["start", "end"]);
        // Falta preparar el video: la sesión no se da por terminada.
        assert_eq!(fx.status(), SessionStatus::Draining);
    }

    /// Si el cierre del audio falla, la sesión queda recuperable.
    #[test]
    fn a_failed_stop_leaves_the_session_recoverable() {
        struct FailingEnd;
        impl DenoiseModel for FailingEnd {
            fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>> {
                Ok(Box::new(FailingEnd))
            }
        }
        impl NoiseCleaner for FailingEnd {
            fn push(&mut self, _block: &[f32]) -> anyhow::Result<CleanAudio> {
                Ok(CleanAudio {
                    voice: Vec::new(),
                    for_recognizer: Vec::new(),
                })
            }

            fn finish(self: Box<Self>) -> anyhow::Result<CleanAudio> {
                anyhow::bail!("el limpiador falló al terminar")
            }
        }
        let mut fx = fixture_with(
            48_000,
            OutputMode::Original,
            Vec::new(),
            ScriptedStt::new(&[]),
            Arc::new(FailingEnd),
        );
        fx.push_windows(0, 4, 48_000);
        assert_eq!(fx.status(), SessionStatus::Recording);
        assert!(fx.stop().is_err());
        assert_eq!(fx.status(), SessionStatus::Recoverable);
    }

    #[test]
    fn position_gaps_are_logged_and_filled_with_silence() {
        let stt = ScriptedStt::new(&[]);
        let mut fx = fixture(48_000, OutputMode::Original, Vec::new(), stt);
        let block = vec![7i16; 512];
        fx.session().push_audio(0, 0, &block).unwrap();
        // Falta el bloque 1: salta la secuencia y también la posición.
        fx.session().push_audio(2, 1_024, &block).unwrap();
        // La secuencia es la esperada, pero la posición no.
        fx.session().push_audio(3, 9_999, &block).unwrap();
        // Un bloque atrasado y un salto mayor que el tope solo se registran.
        fx.session().push_audio(4, 0, &block).unwrap();
        fx.session().push_audio(5, 48_000 * 100, &block).unwrap();
        fx.session().output_played(0, 4_000);
        fx.stop().unwrap();

        let log = fx.events_log();
        let gaps: Vec<(String, u64, u64)> = log
            .iter()
            .filter(|e| e["type"] == "discontinuity")
            .map(|e| {
                (
                    e["kind"].as_str().unwrap().to_string(),
                    e["expected"].as_u64().unwrap(),
                    e["got"].as_u64().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            gaps,
            vec![
                ("seq".to_string(), 1, 2),
                ("position".to_string(), 512, 1_024),
                ("position".to_string(), 1_536, 9_999),
                ("position".to_string(), 10_511, 0),
                ("position".to_string(), 11_023, 4_800_000),
            ]
        );
        assert!(log
            .iter()
            .any(|e| e["type"] == "output.played" && e["input_sample"] == 11_535));
        // Cada bloque queda en la posición que declaró, con silencio antes.
        let samples = fx.original();
        assert_eq!(samples.len(), 11_535);
        for (position, sample) in samples.iter().enumerate() {
            let received =
                position < 512 || (1_024..1_536).contains(&position) || position >= 9_999;
            assert_eq!(*sample, if received { 7 } else { 0 }, "muestra {position}");
        }
    }

    /// Los intervalos de los segmentos se expresan en muestras nativas: la razón
    /// con 16 kHz es exacta y el retardo del filtro no desplaza el reloj.
    fn assert_clock_mapping(rate: u32) {
        let vad = script(80, &[(10, 30)]);
        let stt = ScriptedStt::new(&[Ok("mapa del reloj")]);
        let mut fx = fixture(rate, OutputMode::Es, vad, stt);
        fx.push_windows(0, 80, rate);
        fx.stop().unwrap();

        // Habla de 10 a 30 ventanas, 200 ms de margen previo y fin de turno
        // al segundo de silencio: el corte cae 2 ventanas del inicio de la
        // racha.
        let own_start_16k = 10 * 512 - 3_200;
        let own_end_16k = 30 * 512 + 2 * 512;
        let expected = |p: u64| (p * u64::from(rate) + 8_000) / 16_000;
        let closed = fx
            .recorder
            .messages()
            .into_iter()
            .find_map(|m| match m {
                ServerMessage::SegmentClosed {
                    start_sample,
                    end_sample,
                    ..
                } => Some((start_sample, end_sample)),
                _ => None,
            })
            .expect("hay un segmento cerrado");
        assert_eq!(closed, (expected(own_start_16k), expected(own_end_16k)));
        // El último bloque nativo recibido es el contador final de la sesión.
        assert_eq!(
            fx.events_log().last().unwrap()["final_input_sample"],
            80 * 512 * u64::from(rate) / 16_000
        );
    }

    #[test]
    fn clock_maps_native_samples_at_48_khz() {
        assert_clock_mapping(48_000);
    }

    #[test]
    fn clock_maps_native_samples_at_44_1_khz() {
        assert_clock_mapping(44_100);
    }

    /// `original.pcm` guarda solo la voz limpia, con las mismas muestras que se
    /// recibieron y cada una en su posición: también las que el limpiador retenía
    /// al detener la sesión y con micrófonos que no trabajan a 48 kHz.
    fn assert_only_clean_voice_is_kept(rate: u32) {
        let mut fx = fixture_with(
            rate,
            OutputMode::Original,
            Vec::new(),
            ScriptedStt::new(&[]),
            Arc::new(HalvingDenoise(Vec::new())),
        );
        // Tono de 300 Hz que termina de golpe, sin silencio al final.
        let input: Vec<i16> = (0..rate as usize + 1_234)
            .map(|i| {
                let t = i as f32 / rate as f32;
                ((2.0 * std::f32::consts::PI * 300.0 * t).sin() * 12_000.0) as i16
            })
            .collect();
        for (seq, block) in input.chunks(960).enumerate() {
            fx.session()
                .push_audio(seq as u32, (seq * 960) as u64, block)
                .unwrap();
        }
        let end = fx.stop().unwrap();
        assert_eq!(end.final_input_sample, input.len() as u64);
        let kept = fx.original();
        assert_eq!(kept.len(), input.len());
        // Los filtros del remuestreo solo alteran los bordes del tono.
        for position in 200..input.len() - 200 {
            let (got, want) = (i32::from(kept[position]), i32::from(input[position]) / 2);
            assert!(
                (got - want).abs() <= 60,
                "muestra {position}: {got} en vez de {want}"
            );
        }
        let tail: i32 = kept[input.len() - 200..]
            .iter()
            .map(|s| i32::from(*s).abs())
            .sum();
        assert!(tail / 200 > 1_000, "el final se conserva");
    }

    #[test]
    fn only_clean_voice_is_kept_at_48_khz() {
        assert_only_clean_voice_is_kept(48_000);
    }

    #[test]
    fn only_clean_voice_is_kept_at_44_1_khz() {
        assert_only_clean_voice_is_kept(44_100);
    }

    /// El texto de lo hablado en modo original queda en el registro, para que
    /// una versión posterior no lo reconozca de nuevo.
    #[test]
    fn original_mode_records_the_recognized_text() {
        let vad = script(80, &[(10, 30)]);
        let stt = ScriptedStt::new(&[Ok("texto en original")]);
        let mut fx = fixture(48_000, OutputMode::Original, vad, stt);
        fx.push_windows(0, 80, 48_000);
        fx.stop().unwrap();
        let texts: Vec<(u64, String)> = fx
            .events_log()
            .iter()
            .filter(|e| e["type"] == "segment.transcribed")
            .map(|e| {
                (
                    e["segment_id"].as_u64().unwrap(),
                    e["text"].as_str().unwrap().to_string(),
                )
            })
            .collect();
        assert_eq!(texts, [(0, "texto en original".to_string())]);
        assert!(fx.recorder.blocks().is_empty(), "no se dobla nada");
    }

    /// Sin el modelo de limpieza la sesión no empieza.
    #[test]
    fn session_does_not_start_without_the_cleaning_model() {
        struct MissingModel;
        impl DenoiseModel for MissingModel {
            fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>> {
                anyhow::bail!("falta el modelo")
            }
        }
        let Err(error) = InputCleaner::new(&MissingModel, 48_000) else {
            panic!("el limpiador no debe crearse");
        };
        assert!(format!("{error:#}").contains("falta el modelo"));
    }
}
