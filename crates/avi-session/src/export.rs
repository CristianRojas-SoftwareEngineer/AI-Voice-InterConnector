// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Exportación de versiones desde el material persistido de una sesión.
//!
//! Todo plan produce una pista mono a 48 kHz con duración invariante para su
//! selección final. La calibración compara el audio original guardado con la
//! pista del vídeo y el grafo de FFmpeg recorta en el tiempo propio del
//! vídeo, prolongando fotogramas en los extremos cuando hace falta. Al cerrar la
//! sesión, esa misma calibración coloca la voz limpia en el vídeo en lugar del
//! sonido del micrófono.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use avi_audio::AntialiasStreamResampler;
use avi_core::engine::{
    TranscriptWithWords, VoiceActivityDetector, WordTimestamp, SPEECH_THRESHOLD,
};
use avi_core::{VoiceSelection, ENGINE_SAMPLE_RATE};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::events::{InputLanguage, OutputMode, OutputStatus};
use crate::pipeline::{
    PipelineConfig, PipelineEvent, PipelineSink, SegmentInput, SegmentJob, SegmentPipeline,
    SessionEngines, TranslationMode,
};
use crate::timeline;

pub const TRACK_RATE: u32 = 48_000;
const CALIBRATION_RATE: u32 = 16_000;

/// Fallo de exportación con el motivo cerrado que consume la cola.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFailure(pub String);

impl ExportFailure {
    pub fn reason(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ExportFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExportFailure {}

fn failure(reason: &str) -> ExportFailure {
    ExportFailure(reason.to_string())
}

/// Segmento cerrado tal como quedó en el registro de la sesión.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentInfo {
    pub segment_id: u32,
    pub start_sample: u64,
    pub end_sample: u64,
    pub mode: OutputMode,
}

impl SegmentInfo {
    /// El segmento cabe entero entre `start` y `end`.
    pub fn is_within(&self, start: u64, end: u64) -> bool {
        self.start_sample >= start && self.end_sample <= end
    }

    /// Duración en muestras de entrada.
    pub fn length(&self) -> u64 {
        self.end_sample.saturating_sub(self.start_sample)
    }
}

/// Límite de una selección al que se refiere un cruce o un aviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectionBoundary {
    Start,
    End,
}

impl SelectionBoundary {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::End => "end",
        }
    }
}

/// Segmento que cruza un límite, con la propuesta de borde para ese límite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionCrossing {
    pub segment_id: u32,
    pub boundary: SelectionBoundary,
    pub edge_sample: u64,
}

/// Resultado de comprobar una selección contra los segmentos cerrados.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionCheck {
    pub included: Vec<u32>,
    pub excluded: Vec<u32>,
    pub crossing: Vec<SelectionCrossing>,
}

/// Aviso de posible frase cortada en un límite, con su propuesta de silencio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhraseWarning {
    pub boundary: SelectionBoundary,
    pub proposal_sample: u64,
}

/// Comprueba una selección `[start, end)` contra los segmentos cerrados.
pub fn check_selection(segments: &[SegmentInfo], start: u64, end: u64) -> SelectionCheck {
    let mut check = SelectionCheck {
        included: Vec::new(),
        excluded: Vec::new(),
        crossing: Vec::new(),
    };
    for segment in segments {
        let inside = segment.start_sample >= start && segment.end_sample <= end;
        let outside = segment.end_sample <= start || segment.start_sample >= end;
        if inside {
            check.included.push(segment.segment_id);
        } else if outside {
            check.excluded.push(segment.segment_id);
        } else {
            if segment.start_sample < start && start < segment.end_sample {
                check.crossing.push(SelectionCrossing {
                    segment_id: segment.segment_id,
                    boundary: SelectionBoundary::Start,
                    edge_sample: segment.end_sample,
                });
            }
            if segment.start_sample < end && end < segment.end_sample {
                check.crossing.push(SelectionCrossing {
                    segment_id: segment.segment_id,
                    boundary: SelectionBoundary::End,
                    edge_sample: segment.start_sample,
                });
            }
        }
    }
    check
}

fn boundary_of(index: usize, boundaries: &[u64]) -> SelectionBoundary {
    let _ = boundaries;
    if index == 0 {
        SelectionBoundary::Start
    } else {
        SelectionBoundary::End
    }
}

/// Avisos de frase cortada para los límites indicados.
///
/// El límite se convierte a 16 kHz; si cae en habla se propone el punto
/// medio del silencio de al menos 400 ms más cercano (el anterior en caso
/// de empate) y la propuesta vuelve a muestras nativas. Si el detector
/// falla, solo se avisa de límites anteriores al punto del fallo.
pub fn phrase_cut_warnings(
    original_16k: &[i16],
    native_rate: u32,
    boundaries: &[u64],
    detector: &mut dyn VoiceActivityDetector,
) -> Vec<PhraseWarning> {
    if native_rate == 0 || boundaries.is_empty() {
        return Vec::new();
    }
    detector.reset();
    let window_len = detector.window_len();
    if window_len == 0 {
        return Vec::new();
    }
    #[derive(Clone, Copy)]
    struct Window {
        start: usize,
        end: usize,
        speech: bool,
    }
    let mut windows = Vec::new();
    let mut failed_at: Option<usize> = None;
    let mut start = 0usize;
    while start < original_16k.len() {
        let real = (original_16k.len() - start).min(window_len);
        let mut window = vec![0.0f32; window_len];
        for (slot, sample) in window.iter_mut().zip(&original_16k[start..start + real]) {
            *slot = f32::from(*sample) / 32768.0;
        }
        match detector.speech_probability(&window) {
            Ok(probability) => {
                windows.push(Window {
                    start,
                    end: start + real,
                    speech: probability >= SPEECH_THRESHOLD,
                });
                start += real;
                if real < window_len {
                    break;
                }
            }
            Err(_) => {
                failed_at = Some(start);
                break;
            }
        }
    }
    let scanned_end = failed_at.unwrap_or(original_16k.len());
    // Silencios completos de al menos 400 ms dentro de lo escaneado.
    let mut silences: Vec<(usize, usize)> = Vec::new();
    let mut run: Option<(usize, usize)> = None;
    for window in &windows {
        if window.speech {
            if let Some((run_start, run_end)) = run.take() {
                if run_end - run_start >= 6400 && (failed_at.is_none() || run_end < scanned_end) {
                    silences.push((run_start, run_end));
                }
            }
        } else {
            match &mut run {
                Some((_, end)) => *end = window.end,
                None => run = Some((window.start, window.end)),
            }
        }
    }
    if let Some((run_start, run_end)) = run {
        if run_end - run_start >= 6400 && failed_at.is_none() {
            silences.push((run_start, run_end));
        }
    }

    let to_16k = |native: u64| -> usize {
        ((native as u128 * 16_000 + u128::from(native_rate) / 2) / u128::from(native_rate)) as usize
    };
    let from_16k = |pos16: usize| -> u64 {
        (((pos16 as u128) * u128::from(native_rate) + 8_000) / 16_000) as u64
    };

    let mut warnings = Vec::new();
    for (index, boundary) in boundaries.iter().enumerate() {
        let pos16 = to_16k(*boundary);
        if failed_at.is_some_and(|failed| pos16 >= failed) {
            continue;
        }
        let Some(window) = windows
            .iter()
            .find(|window| window.start <= pos16 && pos16 < window.end)
        else {
            continue;
        };
        if !window.speech {
            continue;
        }
        let mut best: Option<(usize, usize, usize)> = None;
        for &(run_start, run_end) in &silences {
            let distance = if pos16 < run_start {
                run_start - pos16
            } else if pos16 >= run_end {
                pos16 - run_end
            } else {
                continue;
            };
            if best.is_none_or(|(best_distance, _, _)| distance < best_distance) {
                best = Some((distance, run_start, run_end));
            }
        }
        if let Some((_, run_start, run_end)) = best {
            warnings.push(PhraseWarning {
                boundary: boundary_of(index, boundaries),
                proposal_sample: from_16k((run_start + run_end) / 2),
            });
        }
    }
    warnings
}

/// Remuestrea PCM mono a 16 kHz con el remuestreador antialias de la sesión.
pub fn resample_to_16k(pcm: &[i16], native_rate: u32) -> Result<Vec<i16>, ExportFailure> {
    resample(pcm, native_rate, 16_000)
}

fn resample(pcm: &[i16], from_rate: u32, to_rate: u32) -> Result<Vec<i16>, ExportFailure> {
    if from_rate == 0 || to_rate == 0 {
        return Err(failure("io_error"));
    }
    if from_rate == to_rate {
        return Ok(pcm.to_vec());
    }
    let mut resampler =
        AntialiasStreamResampler::new(from_rate, to_rate).map_err(|_| failure("io_error"))?;
    let mut output = Vec::new();
    let mut keep = |samples: Vec<f32>| {
        output.extend(
            samples
                .iter()
                .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16),
        );
    };
    // Por bloques de un segundo: una sesión larga no cabe holgada en memoria en
    // coma flotante.
    for block in pcm.chunks(from_rate as usize) {
        let input: Vec<f32> = block.iter().map(|s| f32::from(*s) / 32768.0).collect();
        keep(resampler.push(&input).map_err(|_| failure("io_error"))?);
    }
    keep(resampler.finish().map_err(|_| failure("io_error"))?);
    Ok(output)
}

fn round_samples(secs: f64) -> usize {
    (secs * f64::from(TRACK_RATE)).round().max(0.0) as usize
}

/// Pista de una versión: muestras mono a 48 kHz y su duración en segundos.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackPlan {
    pub samples: Vec<i16>,
    pub duration_secs: f64,
}

struct Placement {
    start_secs: f64,
    samples: Vec<i16>,
    /// El inicio es el que informó el navegador al sonar. Si no lo es, el tramo
    /// espera a que termine el anterior en vez de cortarlo.
    heard_start: bool,
}

fn build_track(selection_secs: f64, placements: Vec<Placement>) -> TrackPlan {
    let last_end = placements
        .iter()
        .map(|p| p.start_secs + p.samples.len() as f64 / f64::from(TRACK_RATE))
        .fold(0.0f64, f64::max);
    let duration_secs = selection_secs.max(last_end);
    let length = round_samples(duration_secs);
    let mut samples = vec![0i16; length];
    for placement in &placements {
        let offset = round_samples(placement.start_secs);
        if offset >= length {
            continue;
        }
        let count = placement.samples.len().min(length - offset);
        samples[offset..offset + count].copy_from_slice(&placement.samples[..count]);
    }
    TrackPlan {
        samples,
        duration_secs,
    }
}

fn slice_samples(samples: &[i16], start: u64, end: u64) -> &[i16] {
    let start = (start as usize).min(samples.len());
    let end = (end as usize).min(samples.len()).max(start);
    &samples[start..end]
}

/// Plan de la versión original: el PCM nativo recortado, a 48 kHz.
pub fn plan_original(
    original_native: &[i16],
    native_rate: u32,
    start: u64,
    end: u64,
) -> Result<TrackPlan, ExportFailure> {
    if native_rate == 0 {
        return Err(failure("io_error"));
    }
    let slice = slice_samples(original_native, start, end);
    let converted = resample(slice, native_rate, TRACK_RATE)?;
    let duration_secs = (end.saturating_sub(start)) as f64 / f64::from(native_rate);
    Ok(build_track(
        duration_secs,
        vec![Placement {
            start_secs: 0.0,
            samples: converted,
            heard_start: false,
        }],
    ))
}

#[derive(Debug, Clone, Default)]
struct Mark {
    session_ms: u64,
    live_output_bytes: u64,
}

#[derive(Debug, Clone, Default)]
struct PlayedMark {
    session_ms: u64,
    reported: Option<u64>,
}

#[derive(Debug, Clone)]
struct SegmentRecord {
    info: SegmentInfo,
    transcript: Option<String>,
    started: Option<Mark>,
    ended: Option<Mark>,
    status: Option<OutputStatus>,
    played: Option<PlayedMark>,
}

fn value_u64(event: &Value, key: &str) -> Option<u64> {
    event.get(key).and_then(Value::as_u64)
}

fn collect_records(events: &[Value]) -> Vec<SegmentRecord> {
    let mut by_id: BTreeMap<u32, SegmentRecord> = BTreeMap::new();
    let mut closed: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
    for event in events {
        let Some(segment_id) = value_u64(event, "segment_id").and_then(|id| u32::try_from(id).ok())
        else {
            continue;
        };
        let record = by_id.entry(segment_id).or_insert_with(|| SegmentRecord {
            info: SegmentInfo {
                segment_id,
                start_sample: 0,
                end_sample: 0,
                mode: OutputMode::Original,
            },
            transcript: None,
            started: None,
            ended: None,
            status: None,
            played: None,
        });
        match event.get("type").and_then(Value::as_str) {
            Some("segment.closed") => {
                record.info.start_sample = value_u64(event, "start_sample").unwrap_or(0);
                record.info.end_sample = value_u64(event, "end_sample").unwrap_or(0);
                if let Some(mode) = event.get("mode").and_then(Value::as_str) {
                    record.info.mode = parse_mode(mode);
                }
                closed.insert(segment_id);
            }
            Some("segment.transcribed") => {
                record.transcript = event
                    .get("text")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            Some("output.started") => {
                record.started = Some(Mark {
                    session_ms: value_u64(event, "session_ms").unwrap_or(0),
                    live_output_bytes: value_u64(event, "live_output_bytes").unwrap_or(0),
                });
            }
            Some("output.ended") => {
                record.ended = Some(Mark {
                    session_ms: value_u64(event, "session_ms").unwrap_or(0),
                    live_output_bytes: value_u64(event, "live_output_bytes").unwrap_or(0),
                });
                record.status = event
                    .get("status")
                    .and_then(Value::as_str)
                    .and_then(parse_status);
            }
            Some("output.played") => {
                record.played = Some(PlayedMark {
                    session_ms: value_u64(event, "session_ms").unwrap_or(0),
                    reported: value_u64(event, "reported_input_sample"),
                });
            }
            _ => {}
        }
    }
    let mut records: Vec<SegmentRecord> = by_id
        .into_values()
        .filter(|record| closed.contains(&record.info.segment_id))
        .collect();
    records.sort_by(|a, b| {
        a.info
            .start_sample
            .cmp(&b.info.start_sample)
            .then(a.info.segment_id.cmp(&b.info.segment_id))
    });
    records
}

fn parse_mode(text: &str) -> OutputMode {
    match text {
        "es" => OutputMode::Es,
        "en" => OutputMode::En,
        _ => OutputMode::Original,
    }
}

fn parse_status(text: &str) -> Option<OutputStatus> {
    match text {
        "complete" => Some(OutputStatus::Complete),
        "partial" => Some(OutputStatus::Partial),
        "omitted" => Some(OutputStatus::Omitted),
        _ => None,
    }
}

/// Segmentos cerrados del registro, en el orden en que se cerraron.
pub fn segments_from_events(events: &[Value]) -> Vec<SegmentInfo> {
    collect_records(events)
        .into_iter()
        .map(|record| record.info)
        .collect()
}

fn output_cuts(records: &[SegmentRecord], live_len: usize) -> HashMap<u32, (usize, usize)> {
    let mut cuts = HashMap::new();
    let mut last_end = 0usize;
    // El orden de emisión es el de identificador: el recorrido entrega en
    // serie y los fragmentos de `live-output.pcm` siguen ese orden.
    let mut ordered: Vec<&SegmentRecord> = records.iter().collect();
    ordered.sort_by_key(|record| record.info.segment_id);
    for (index, record) in ordered.iter().enumerate() {
        let range = match (&record.started, &record.ended) {
            (Some(started), Some(ended)) => Some((
                bytes_to_samples(started.live_output_bytes),
                bytes_to_samples(ended.live_output_bytes),
            )),
            (Some(started), None) => {
                let start = bytes_to_samples(started.live_output_bytes);
                let end = ordered[index + 1..]
                    .iter()
                    .find_map(|next| {
                        next.started
                            .as_ref()
                            .map(|mark| bytes_to_samples(mark.live_output_bytes))
                    })
                    .unwrap_or(live_len);
                Some((start, end))
            }
            (None, Some(ended)) => Some((last_end, bytes_to_samples(ended.live_output_bytes))),
            (None, None) => None,
        };
        if let Some((start, end)) = range {
            let start = start.min(live_len);
            let end = end.min(live_len).max(start);
            cuts.insert(record.info.segment_id, (start, end));
            last_end = end;
        }
    }
    cuts
}

fn bytes_to_samples(bytes: u64) -> usize {
    (bytes / 2) as usize
}

/// Plan de la versión en vivo: la salida lógica reconstruida.
pub fn plan_live_track(
    original_native: &[i16],
    live_output: &[i16],
    native_rate: u32,
    segments: &[SegmentInfo],
    events: &[Value],
    start: u64,
    end: u64,
) -> Result<TrackPlan, ExportFailure> {
    if native_rate == 0 {
        return Err(failure("io_error"));
    }
    let records = collect_records(events);
    let cuts = output_cuts(&records, live_output.len());
    let by_id: HashMap<u32, &SegmentRecord> =
        records.iter().map(|r| (r.info.segment_id, r)).collect();
    let selection_secs = (end.saturating_sub(start)) as f64 / f64::from(native_rate);
    let selection_start_secs = start as f64 / f64::from(native_rate);

    let mut attributed: Vec<&SegmentInfo> = segments
        .iter()
        .filter(|segment| segment.is_within(start, end))
        .collect();
    attributed.sort_by(|a, b| {
        a.start_sample
            .cmp(&b.start_sample)
            .then(a.segment_id.cmp(&b.segment_id))
    });

    let mut placed: Vec<Placement> = Vec::new();
    for segment in attributed {
        let Some(mut candidate) = live_candidate(
            segment,
            by_id.get(&segment.segment_id),
            cuts.get(&segment.segment_id).copied(),
            original_native,
            live_output,
            native_rate,
            selection_start_secs,
        )?
        else {
            continue;
        };
        if let Some(previous) = placed.last_mut() {
            let previous_end =
                previous.start_secs + previous.samples.len() as f64 / f64::from(TRACK_RATE);
            if candidate.heard_start {
                if previous_end > candidate.start_secs {
                    let keep = round_samples((candidate.start_secs - previous.start_secs).max(0.0));
                    previous.samples.truncate(keep);
                }
            } else if candidate.start_secs < previous_end {
                candidate.start_secs = previous_end;
            }
        }
        placed.push(candidate);
    }
    Ok(build_track(selection_secs, placed))
}

fn live_candidate(
    segment: &SegmentInfo,
    record: Option<&&SegmentRecord>,
    cut: Option<(usize, usize)>,
    original_native: &[i16],
    live_output: &[i16],
    native_rate: u32,
    selection_start_secs: f64,
) -> Result<Option<Placement>, ExportFailure> {
    if segment.mode == OutputMode::Original {
        let source = slice_samples(original_native, segment.start_sample, segment.end_sample);
        let samples = resample(source, native_rate, TRACK_RATE)?;
        return Ok(Some(Placement {
            start_secs: segment.start_sample as f64 / f64::from(native_rate) - selection_start_secs,
            samples,
            heard_start: false,
        }));
    }
    let record = record.copied();
    if record.is_some_and(|r| r.status == Some(OutputStatus::Omitted)) {
        return Ok(None);
    }
    let Some((cut_start, cut_end)) = cut else {
        return Ok(None);
    };
    let source = &live_output[cut_start..cut_end];
    if source.is_empty() {
        return Ok(None);
    }
    let played = record.and_then(|r| r.played.as_ref());
    let start_secs = match played {
        Some(played) => {
            let arrival = played.session_ms as f64 / 1000.0;
            match played.reported {
                Some(reported) => timeline::converted_start(reported, native_rate, arrival),
                None => arrival,
            }
        }
        // Una frase que se cierra al detener suena con la sesión ya cerrada y
        // no llega a avisar: solo consta cuándo empezó a enviarse.
        None => match record.and_then(|r| r.started.as_ref()) {
            Some(started) => started.session_ms as f64 / 1000.0,
            None => return Ok(None),
        },
    };
    let mut samples = resample(source, ENGINE_SAMPLE_RATE, TRACK_RATE)?;
    let mut dest = start_secs - selection_start_secs;
    if dest < 0.0 {
        let drop = round_samples(-dest);
        if drop >= samples.len() {
            return Ok(None);
        }
        samples.drain(..drop);
        dest = 0.0;
    }
    Ok(Some(Placement {
        start_secs: dest,
        samples,
        heard_start: played.is_some(),
    }))
}

#[derive(Default)]
struct CollectorInner {
    audio: BTreeMap<u32, Vec<i16>>,
    incidents: BTreeMap<u32, String>,
    completed: BTreeMap<u32, OutputStatus>,
}

#[derive(Clone, Default)]
struct Collector {
    inner: Arc<(Mutex<CollectorInner>, Condvar)>,
}

fn finish_best_effort(pipeline: &mut SegmentPipeline) {
    if let Err(error) = pipeline.finish() {
        eprintln!("No se pudo cerrar el recorrido de exportación: {error}");
    }
}

impl Collector {
    fn wait_completed(&self, segment_id: u32, cancel: &AtomicBool) -> Result<(), ExportFailure> {
        let (lock, changed) = &*self.inner;
        let mut inner = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if inner.completed.contains_key(&segment_id) {
                return Ok(());
            }
            if cancel.load(Ordering::SeqCst) {
                return Err(failure("interrupted"));
            }
            let (guard, _) = changed
                .wait_timeout(inner, Duration::from_millis(10))
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            inner = guard;
        }
    }
}

impl PipelineSink for Collector {
    fn emit(&self, event: PipelineEvent) {
        let (lock, changed) = &*self.inner;
        let mut inner = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match event {
            PipelineEvent::AudioChunk {
                segment_id, pcm, ..
            } => inner
                .audio
                .entry(segment_id)
                .or_default()
                .extend_from_slice(&pcm),
            PipelineEvent::Incident {
                segment_id, reason, ..
            } => {
                inner.incidents.entry(segment_id).or_insert(reason);
            }
            PipelineEvent::Completed { segment_id, status } => {
                inner.completed.insert(segment_id, status);
            }
            _ => {}
        }
        changed.notify_all();
    }
}

/// Plan de una versión artificial a ritmo natural.
///
/// Sintetiza solo los segmentos de la selección. Si hay que traducir, los
/// anteriores pasan también por el recorrido, sin síntesis, porque cada
/// traducción continúa las precedentes; los posteriores no influyen. Coloca
/// solo los atribuidos, en serie desde el inicio de cada segmento.
// Firma ancha deliberada: cada argumento es un dato distinto del plan.
#[allow(clippy::too_many_arguments)]
pub fn plan_artificial_track(
    segments: &[SegmentInfo],
    events: &[Value],
    original_native: &[i16],
    native_rate: u32,
    start: u64,
    end: u64,
    target: OutputMode,
    engines: SessionEngines,
    voice: VoiceSelection,
    input_language: InputLanguage,
    cancel: &AtomicBool,
    report: &dyn Fn(f64),
) -> Result<TrackPlan, ExportFailure> {
    if native_rate == 0 || !matches!(target, OutputMode::Es | OutputMode::En) {
        return Err(failure("io_error"));
    }
    let transcripts: HashMap<u32, String> = collect_records(events)
        .into_iter()
        .filter_map(|record| record.transcript.map(|text| (record.info.segment_id, text)))
        .collect();
    let collector = Collector::default();
    let mut pipeline = SegmentPipeline::start(
        PipelineConfig {
            input_language,
            voice,
            translation_mode: TranslationMode::WithContext,
            natural_rate: true,
        },
        engines,
        Arc::new(timeline::NoQueue),
        Arc::new(collector.clone()),
    )
    .map_err(|_| failure("io_error"))?;

    let mut attributed: Vec<&SegmentInfo> = segments
        .iter()
        .filter(|segment| segment.is_within(start, end))
        .collect();
    let translates = match input_language {
        InputLanguage::Es => target == OutputMode::En,
        InputLanguage::En => target == OutputMode::Es,
    };
    let last_needed = segments
        .iter()
        .rposition(|segment| segment.is_within(start, end))
        .map_or(0, |index| index + 1);
    let total: u64 = attributed.iter().map(|segment| segment.length()).sum();
    let mut dubbed = 0;
    for segment in &segments[..last_needed] {
        let context_only = !segment.is_within(start, end);
        if context_only && !translates {
            continue;
        }
        if cancel.load(Ordering::SeqCst) {
            pipeline.cancel();
            finish_best_effort(&mut pipeline);
            return Err(failure("interrupted"));
        }
        let own_secs = segment.length() as f64 / f64::from(native_rate);
        let input = match transcripts.get(&segment.segment_id) {
            Some(text) => SegmentInput::Transcribed(TranscriptWithWords {
                text: text.clone(),
                words: text
                    .split_whitespace()
                    .enumerate()
                    .map(|(index, word)| WordTimestamp {
                        word: word.to_string(),
                        start_sec: index as f64 * 0.01,
                        end_sec: index as f64 * 0.01 + 0.005,
                    })
                    .collect(),
            }),
            None => {
                let slice =
                    slice_samples(original_native, segment.start_sample, segment.end_sample);
                SegmentInput::Audio(resample(slice, native_rate, 16_000)?)
            }
        };
        let job = SegmentJob {
            segment_id: segment.segment_id,
            mode: target,
            input,
            own_secs,
            own_end_secs: segment.end_sample as f64 / f64::from(native_rate),
            context_only,
        };
        if pipeline.submit(job).is_err() {
            pipeline.cancel();
            finish_best_effort(&mut pipeline);
            return Err(failure("io_error"));
        }
        if let Err(error) = collector.wait_completed(segment.segment_id, cancel) {
            pipeline.cancel();
            finish_best_effort(&mut pipeline);
            return Err(error);
        }
        if context_only {
            continue;
        }
        dubbed += segment.length();
        report(dubbed as f64 / total.max(1) as f64);
    }
    if cancel.load(Ordering::SeqCst) {
        pipeline.cancel();
        finish_best_effort(&mut pipeline);
        return Err(failure("interrupted"));
    }
    pipeline.finish().map_err(|_| failure("io_error"))?;
    if cancel.load(Ordering::SeqCst) {
        return Err(failure("interrupted"));
    }

    let inner = collector
        .inner
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let selection_secs = (end.saturating_sub(start)) as f64 / f64::from(native_rate);
    let selection_start_secs = start as f64 / f64::from(native_rate);
    let mut placements = Vec::new();
    let mut last_end_abs = selection_start_secs;
    attributed.sort_by(|a, b| {
        a.start_sample
            .cmp(&b.start_sample)
            .then(a.segment_id.cmp(&b.segment_id))
    });
    for segment in attributed {
        if let Some(reason) = inner.incidents.get(&segment.segment_id) {
            return Err(ExportFailure(reason.clone()));
        }
        if inner.completed.get(&segment.segment_id) != Some(&OutputStatus::Complete) {
            return Err(failure("synthesis_failed"));
        }
        let Some(audio) = inner.audio.get(&segment.segment_id) else {
            return Err(failure("synthesis_failed"));
        };
        let samples = resample(audio, ENGINE_SAMPLE_RATE, TRACK_RATE)?;
        let segment_start = segment.start_sample as f64 / f64::from(native_rate);
        let place_abs = segment_start.max(last_end_abs);
        last_end_abs = place_abs + samples.len() as f64 / f64::from(TRACK_RATE);
        placements.push(Placement {
            start_secs: place_abs - selection_start_secs,
            samples,
            heard_start: false,
        });
    }
    Ok(build_track(selection_secs, placements))
}

const CALIBRATION_RATE_F: f64 = 16_000.0;
const ANCHOR_WINDOW: usize = 160_000;
const SEARCH_SAMPLES: i32 = 16_000;
/// Reducción de la búsqueda gruesa: a 2 kHz el paso es de 0,5 ms. La voz deja
/// de parecerse a sí misma en pocos milisegundos, así que un paso mayor puede
/// saltarse el desfase correcto.
const COARSE_FACTOR: usize = 8;

/// Nivel mínimo, en RMS, de una ventana que sirve de ancla: por debajo solo hay
/// el residuo de una pausa ya limpia.
const ANCHOR_MIN_RMS: f64 = 0.001;
/// Correlación a partir de la cual las dos señales son el mismo sonido.
const ANCHOR_MIN_CORRELATION: f64 = 0.30;

/// Correlación entre `x` y el tramo de `video` que empieza en `video_start`; lo
/// que queda fuera de `video` cuenta como silencio.
fn pearson_at(x: &[f64], video: &[f64], video_start: i32, mean_x: f64, var_x: f64) -> f64 {
    if var_x <= 0.0 {
        return f64::NEG_INFINITY;
    }
    let window_len = x.len();
    let mut sum_y = 0.0;
    let mut sum_yy = 0.0;
    let mut sum_xy = 0.0;
    if video_start >= 0 && (video_start as usize) + window_len <= video.len() {
        let y = &video[video_start as usize..video_start as usize + window_len];
        for (xv, yv) in x.iter().zip(y) {
            sum_y += yv;
            sum_yy += yv * yv;
            sum_xy += xv * yv;
        }
    } else {
        for (index, xv) in x.iter().enumerate() {
            let video_index = video_start + index as i32;
            let yv = if video_index >= 0 && (video_index as usize) < video.len() {
                video[video_index as usize]
            } else {
                0.0
            };
            sum_y += yv;
            sum_yy += yv * yv;
            sum_xy += xv * yv;
        }
    }
    let width = window_len as f64;
    let mean_y = sum_y / width;
    let var_y = sum_yy - width * mean_y * mean_y;
    if var_y <= 0.0 {
        return f64::NEG_INFINITY;
    }
    (sum_xy - width * mean_x * mean_y) / (var_x.sqrt() * var_y.sqrt())
}

/// Media de cada grupo de [`COARSE_FACTOR`] muestras.
fn coarse(samples: &[f64]) -> Vec<f64> {
    samples
        .chunks_exact(COARSE_FACTOR)
        .map(|group| group.iter().sum::<f64>() / COARSE_FACTOR as f64)
        .collect()
}

/// Desfase con mayor correlación entre los indicados, contados desde `origin`, y
/// su coeficiente.
fn best_delay(
    x: &[f64],
    video: &[f64],
    origin: i32,
    delays: std::ops::RangeInclusive<i32>,
) -> (i32, f64) {
    let mean_x = x.iter().sum::<f64>() / x.len() as f64;
    let var_x = x.iter().map(|v| (v - mean_x) * (v - mean_x)).sum::<f64>();
    let mut best = (0, f64::NEG_INFINITY);
    for delay in delays {
        let coefficient = pearson_at(x, video, origin + delay, mean_x, var_x);
        if coefficient > best.1 {
            best = (delay, coefficient);
        }
    }
    best
}

/// Posición del original y del vídeo en que suena lo mismo, en el centro de la
/// ventana que empieza en `start`, si tiene señal y se reconoce en el vídeo. Solo
/// convierte la parte del vídeo que la búsqueda puede alcanzar.
fn search_anchor(
    original: &[i16],
    video: &[i16],
    start: usize,
    window_len: usize,
) -> Option<(f64, f64)> {
    let scaled =
        |samples: &[i16]| -> Vec<f64> { samples.iter().map(|s| f64::from(*s) / 32768.0).collect() };
    let x = scaled(&original[start..start + window_len]);
    let power: f64 = x.iter().map(|v| v * v).sum();
    if (power / window_len as f64).sqrt() < ANCHOR_MIN_RMS {
        return None;
    }
    let reach = SEARCH_SAMPLES as usize + 2 * COARSE_FACTOR;
    // Un múltiplo de la reducción, para que los dos lados se reduzcan alineados.
    let origin = start.min(reach) / COARSE_FACTOR * COARSE_FACTOR;
    let first = start - origin;
    let last = (start + window_len + reach).min(video.len());
    let y = scaled(video.get(first..last)?);
    let factor = COARSE_FACTOR as i32;
    let limit = SEARCH_SAMPLES / factor;
    let (coarse_delay, _) = best_delay(
        &coarse(&x),
        &coarse(&y),
        origin as i32 / factor,
        -limit..=limit,
    );
    // Dos pasos gruesos a cada lado cubren el redondeo de la reducción.
    let from = (coarse_delay * factor - 2 * factor).max(-SEARCH_SAMPLES);
    let to = (coarse_delay * factor + 2 * factor).min(SEARCH_SAMPLES);
    let (delay, correlation) = best_delay(&x, &y, origin as i32, from..=to);
    // Con deriva el desfase cambia dentro de la ventana: el medido es el medio,
    // que corresponde a su centro.
    let middle = start as f64 + window_len as f64 / 2.0;
    (correlation >= ANCHOR_MIN_CORRELATION).then(|| (middle, middle + f64::from(delay)))
}

/// Calibración `(a_segundos, deriva_ppm)` entre el original y el vídeo, o `None`
/// si no comparten señal suficiente para medirla. Compara la primera y la última
/// ventana con voz, para que los silencios de los extremos no impidan medir.
pub fn calibrate(original_16k: &[i16], video_audio_16k: &[i16]) -> Option<(f64, f64)> {
    let total = original_16k.len();
    if total == 0 {
        return None;
    }
    if total < 2 * ANCHOR_WINDOW {
        let (o, v) = search_anchor(original_16k, video_audio_16k, 0, total)?;
        return Some(((o - v) / CALIBRATION_RATE_F, 0.0));
    }
    let latest = total - ANCHOR_WINDOW;
    let anchor = |start| search_anchor(original_16k, video_audio_16k, start, ANCHOR_WINDOW);
    let (o1, v1) = (0..=latest).step_by(ANCHOR_WINDOW).find_map(anchor)?;
    let (o2, v2) = (0..=latest)
        .step_by(ANCHOR_WINDOW)
        .find_map(|back| anchor(latest - back))
        .unwrap_or((o1, v1));
    if (v2 - v1).abs() <= CALIBRATION_RATE_F {
        return Some(((o1 - v1) / CALIBRATION_RATE_F, 0.0));
    }
    let slope = (o2 - o1) / (v2 - v1);
    let a = (o1 - slope * v1) / CALIBRATION_RATE_F;
    Some((a, (slope - 1.0) * 1_000_000.0))
}

/// Evento de `events.jsonl` con la calibración medida al cerrar la sesión.
pub const ALIGNMENT_EVENT: &str = "video.aligned";

/// Calibración que se anotó al cerrar la sesión, si consta.
pub fn recorded_calibration(events: &[Value]) -> Option<(f64, f64)> {
    let event = events
        .iter()
        .rev()
        .find(|event| event["type"] == ALIGNMENT_EVENT)?;
    Some((event["offset_secs"].as_f64()?, event["drift_ppm"].as_f64()?))
}

/// Lee un PCM mono de 16 bits.
pub fn read_pcm(path: &Path) -> Result<Vec<i16>, ExportFailure> {
    let bytes = std::fs::read(path).map_err(|_| failure("io_error"))?;
    Ok(pcm_from_bytes(&bytes))
}

fn pcm_from_bytes(bytes: &[u8]) -> Vec<i16> {
    bytes
        .chunks_exact(2)
        .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
        .collect()
}

/// Ejecuta FFmpeg y devuelve lo que escribe en su salida estándar. Llama a
/// `advanced` con cada lectura, para que quien espera sepa que avanza, y detiene
/// el proceso si se activa `cancel`.
fn ffmpeg_output(
    ffmpeg: &Path,
    args: &[String],
    cancel: &AtomicBool,
    advanced: &dyn Fn(),
) -> Result<Vec<u8>, ExportFailure> {
    use std::io::Read as _;
    let mut child = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failure("ffmpeg_failed"))?;
    let mut stdout = child.stdout.take().expect("la salida está redirigida");
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    let interrupted = loop {
        if cancel.load(Ordering::SeqCst) {
            break Some("interrupted");
        }
        match stdout.read(&mut buffer) {
            Ok(0) => break None,
            Ok(count) => {
                bytes.extend_from_slice(&buffer[..count]);
                advanced();
            }
            Err(_) => break Some("ffmpeg_failed"),
        }
    };
    if interrupted.is_some() {
        if let Err(error) = child.kill() {
            eprintln!("No se pudo detener FFmpeg: {error}");
        }
    }
    let status = child.wait().map_err(|_| failure("ffmpeg_failed"))?;
    match interrupted {
        Some(reason) => Err(failure(reason)),
        None if status.success() => Ok(bytes),
        None => Err(failure("ffmpeg_failed")),
    }
}

/// Sonido de un vídeo en PCM mono a 16 kHz, contado desde el inicio del vídeo: si
/// el sonido empieza más tarde que la imagen, ese hueco es silencio.
pub fn decode_video_audio(
    ffmpeg: &Path,
    video: &Path,
    cancel: &AtomicBool,
    advanced: &dyn Fn(),
) -> Result<Vec<i16>, ExportFailure> {
    let args = [
        "-v",
        "error",
        "-i",
        &video.to_string_lossy(),
        "-af",
        "aresample=async=1:first_pts=0",
        "-f",
        "s16le",
        "-ac",
        "1",
        "-ar",
        "16000",
        "-",
    ]
    .map(str::to_string);
    ffmpeg_output(ffmpeg, &args, cancel, advanced).map(|bytes| pcm_from_bytes(&bytes))
}

/// Huella de los fotogramas comprimidos de un vídeo, sin decodificarlos.
fn picture_hash(ffmpeg: &Path, video: &Path, advanced: &dyn Fn()) -> Result<String, ExportFailure> {
    let args = [
        "-v",
        "error",
        "-progress",
        "pipe:1",
        "-i",
        &video.to_string_lossy(),
        "-map",
        "0:v",
        "-c",
        "copy",
        "-f",
        "streamhash",
        "-",
    ]
    .map(str::to_string);
    let output = ffmpeg_output(ffmpeg, &args, &AtomicBool::new(false), advanced)?;
    String::from_utf8_lossy(&output)
        .lines()
        .find(|line| line.starts_with("0,v,"))
        .map(str::to_string)
        .ok_or_else(|| failure("ffmpeg_failed"))
}

/// Frecuencia a la que se corrige la deriva: diez veces la de salida, para que el
/// redondeo a un número entero de hercios no pase de una parte por millón.
const DRIFT_RATE: u32 = 10 * TRACK_RATE;

/// Argumentos de FFmpeg que unen a la imagen de `capture`, sin recodificarla, la
/// voz limpia colocada en el tiempo del vídeo.
fn clean_sound_args(
    capture: &Path,
    original: &Path,
    native_rate: u32,
    calibration: (f64, f64),
    sound_secs: f64,
    output: &Path,
) -> Vec<String> {
    let (a, drift_ppm) = calibration;
    // `original = vídeo × (1 + deriva) + desfase`: primero se quita o se añade el
    // desfase en el tiempo del original y después se corrige la velocidad.
    let shift = (a.abs() * f64::from(native_rate)).round() as u64;
    let place = if a >= 0.0 {
        format!("atrim=start_sample={shift},asetpts=PTS-STARTPTS")
    } else {
        format!("adelay=delays={shift}S")
    };
    let played_rate = f64::from(DRIFT_RATE) / f64::from(TRACK_RATE)
        * f64::from(native_rate)
        * (1.0 + drift_ppm / 1_000_000.0);
    let secs = fmt_secs(sound_secs);
    let graph = format!(
        "[1:a]{place},asetrate={},aresample={DRIFT_RATE},asetrate={TRACK_RATE},apad=whole_dur={secs},atrim=end={secs},asetpts=N/SR/TB[a]",
        played_rate.round() as u64
    );
    [
        "-y",
        "-v",
        "error",
        "-progress",
        "pipe:1",
        "-i",
        &capture.to_string_lossy(),
        "-f",
        "s16le",
        "-ar",
        &native_rate.to_string(),
        "-ac",
        "1",
        "-i",
        &original.to_string_lossy(),
        "-filter_complex",
        &graph,
        "-map",
        "0:v",
        "-map",
        "[a]",
        "-c:v",
        "copy",
        "-c:a",
        "libopus",
        "-b:a",
        "128k",
        &output.to_string_lossy(),
    ]
    .map(str::to_string)
    .to_vec()
}

/// Prepara en `output` el vídeo de una sesión con la imagen de `capture` y la voz
/// limpia de `original` en lugar del sonido del micrófono, que solo se usa para
/// sincronizar. Devuelve la calibración medida, o `None` si no había señal
/// suficiente y las dos grabaciones se han unido desde su inicio. El resultado
/// se da por bueno si conserva la imagen intacta y todo el sonido.
pub fn replace_sound(
    ffmpeg: &Path,
    capture: &Path,
    original: &Path,
    native_rate: u32,
    output: &Path,
    advanced: &dyn Fn(),
) -> Result<Option<(f64, f64)>, ExportFailure> {
    let cancel = AtomicBool::new(false);
    let captured = decode_video_audio(ffmpeg, capture, &cancel, advanced)?;
    let calibration = calibrate(
        &resample_to_16k(&read_pcm(original)?, native_rate)?,
        &captured,
    );
    let args = clean_sound_args(
        capture,
        original,
        native_rate,
        calibration.unwrap_or_default(),
        captured.len() as f64 / CALIBRATION_RATE_F,
        output,
    );
    ffmpeg_output(ffmpeg, &args, &cancel, advanced)?;
    let written = decode_video_audio(ffmpeg, output, &cancel, advanced)?;
    let complete = written.len().abs_diff(captured.len()) <= CALIBRATION_RATE as usize / 10
        && picture_hash(ffmpeg, output, advanced)? == picture_hash(ffmpeg, capture, advanced)?;
    if !complete {
        return Err(failure("ffmpeg_failed"));
    }
    Ok(calibration)
}

fn fmt_secs(value: f64) -> String {
    format!("{value:.6}")
}

/// Argumentos completos de FFmpeg para renderizar una versión.
pub fn ffmpeg_args(
    video: &Path,
    wav: &Path,
    output: &Path,
    calibration: (f64, f64),
    start_secs: f64,
    duration_secs: f64,
) -> Vec<String> {
    let (a, drift_ppm) = calibration;
    let factor = 1.0 + drift_ppm / 1_000_000.0;
    let v0 = (start_secs - a) / factor;
    let video_duration = duration_secs / factor;
    let graph = if v0 >= 0.0 {
        format!(
            "[0:v]trim=start={}:end={},setpts='(PTS-{}/TB)*{}',tpad=stop_mode=clone:stop_duration={},trim=end={},setpts=PTS-STARTPTS,format=yuv420p[v];[1:a]atrim=end={},asetpts=PTS-STARTPTS,aresample=48000[a]",
            fmt_secs(v0),
            fmt_secs(v0 + video_duration),
            fmt_secs(v0),
            fmt_secs(factor),
            fmt_secs(duration_secs),
            fmt_secs(duration_secs),
            fmt_secs(duration_secs)
        )
    } else {
        let trim_end = (v0 + video_duration).max(1.0 / 30.0);
        format!(
            "[0:v]trim=start=0:end={},setpts='PTS*{}',tpad=start_mode=clone:start_duration={},tpad=stop_mode=clone:stop_duration={},trim=end={},setpts=PTS-STARTPTS,format=yuv420p[v];[1:a]atrim=end={},asetpts=PTS-STARTPTS,aresample=48000[a]",
            fmt_secs(trim_end),
            fmt_secs(factor),
            fmt_secs(a - start_secs),
            fmt_secs(duration_secs),
            fmt_secs(duration_secs),
            fmt_secs(duration_secs)
        )
    };
    vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-i".into(),
        video.to_string_lossy().into_owned(),
        "-i".into(),
        wav.to_string_lossy().into_owned(),
        "-filter_complex".into(),
        graph,
        "-map".into(),
        "[v]".into(),
        "-map".into(),
        "[a]".into(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        "medium".into(),
        "-crf".into(),
        "18".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-movflags".into(),
        "+faststart".into(),
        output.to_string_lossy().into_owned(),
    ]
}

fn write_wav(path: &Path, samples: &[i16]) -> std::io::Result<()> {
    use std::io::Write;
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&TRACK_RATE.to_le_bytes());
    bytes.extend_from_slice(&(TRACK_RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    let mut file = std::fs::File::create(path)?;
    file.write_all(&bytes)?;
    file.sync_all()
}

/// Microsegundos ya codificados que declara una línea de `-progress`.
fn encoded_micros(line: &str) -> Option<u64> {
    line.strip_prefix("out_time_us=")?.trim().parse().ok()
}

/// Renderiza el MP4 de una versión en `dest_dir` e informa con `report` la
/// parte ya codificada, de 0 a 1.
// Firma ancha deliberada: cada argumento mapea 1:1 a un dato del render.
#[allow(clippy::too_many_arguments)]
pub fn render_mp4(
    ffmpeg: &Path,
    video: &Path,
    track: &TrackPlan,
    dest_dir: &Path,
    selection: &str,
    variant: &str,
    gid: &str,
    calibration: (f64, f64),
    start_secs: f64,
    cancel: &AtomicBool,
    report: &dyn Fn(f64),
) -> Result<PathBuf, ExportFailure> {
    std::fs::create_dir_all(dest_dir).map_err(|_| failure("io_error"))?;
    let work = dest_dir.join(format!(".avi-tmp-{gid}"));
    if let Err(error) = std::fs::remove_dir_all(&work) {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!(
                "No se pudo borrar el temporal previo {}: {error}",
                work.display()
            );
        }
    }
    std::fs::create_dir_all(&work).map_err(|_| failure("io_error"))?;
    let outcome = render_in_work(
        ffmpeg,
        video,
        track,
        &work,
        gid,
        calibration,
        start_secs,
        cancel,
        report,
    );
    let result = match outcome {
        Ok(()) => {
            let temp = work.join("output.mp4");
            let destination = dest_dir.join(format!("{selection}-{variant}.mp4"));
            std::fs::rename(&temp, &destination).map_err(|_| failure("io_error"))?;
            Ok(destination)
        }
        Err(error) => Err(error),
    };
    if let Err(error) = std::fs::remove_dir_all(&work) {
        eprintln!("No se pudo borrar el temporal {}: {error}", work.display());
    }
    result
}

// Firma ancha deliberada: cada argumento mapea 1:1 a un dato del render.
#[allow(clippy::too_many_arguments)]
fn render_in_work(
    ffmpeg: &Path,
    video: &Path,
    track: &TrackPlan,
    work: &Path,
    _gid: &str,
    calibration: (f64, f64),
    start_secs: f64,
    cancel: &AtomicBool,
    report: &dyn Fn(f64),
) -> Result<(), ExportFailure> {
    let wav = work.join("track.wav");
    write_wav(&wav, &track.samples).map_err(|_| failure("io_error"))?;
    let temp = work.join("output.mp4");
    let args = ffmpeg_args(
        video,
        &wav,
        &temp,
        calibration,
        start_secs,
        track.duration_secs,
    );
    let mut child = Command::new(ffmpeg)
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failure("ffmpeg_failed"))?;
    // Un hilo vacía la salida de avance: el proceso se bloquearía si nadie la
    // lee. Termina solo cuando el proceso la cierra.
    let encoded = Arc::new(AtomicU64::new(0));
    if let Some(stdout) = child.stdout.take() {
        let encoded = encoded.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(micros) = encoded_micros(&line) {
                    encoded.store(micros, Ordering::Relaxed);
                }
            }
        });
    }
    let total_micros = (track.duration_secs * 1_000_000.0).max(1.0);
    let status = loop {
        report(encoded.load(Ordering::Relaxed) as f64 / total_micros);
        if cancel.load(Ordering::SeqCst) {
            if let Err(error) = child.kill() {
                eprintln!("No se pudo detener FFmpeg: {error}");
            }
            if let Err(error) = child.wait() {
                eprintln!("No se pudo esperar a FFmpeg: {error}");
            }
            return Err(failure("interrupted"));
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => {
                if let Err(error) = child.kill() {
                    eprintln!("No se pudo detener FFmpeg: {error}");
                }
                if let Err(error) = child.wait() {
                    eprintln!("No se pudo esperar a FFmpeg: {error}");
                }
                return Err(failure("ffmpeg_failed"));
            }
        }
    };
    if !status.success() {
        return Err(failure("ffmpeg_failed"));
    }
    let valid = std::fs::metadata(&temp).is_ok_and(|meta| meta.is_file() && meta.len() > 0);
    if !valid {
        return Err(failure("ffmpeg_failed"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::test_doubles::*;
    use avi_core::{SpeechSynthesizer, SynthesisRequest, SynthesisStep};
    use serde_json::json;
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicBool;

    fn segment(id: u32, start: u64, end: u64, mode: OutputMode) -> SegmentInfo {
        SegmentInfo {
            segment_id: id,
            start_sample: start,
            end_sample: end,
            mode,
        }
    }

    #[test]
    fn check_selection_classifies_inside_outside_and_crossing() {
        let segments = vec![
            segment(0, 0, 100, OutputMode::Original),
            segment(1, 100, 200, OutputMode::Es),
            segment(2, 200, 300, OutputMode::En),
            segment(3, 300, 400, OutputMode::Original),
        ];
        let check = check_selection(&segments, 150, 350);
        assert_eq!(check.included, vec![2]);
        assert_eq!(check.excluded, vec![0]);
        assert_eq!(
            check.crossing,
            vec![
                SelectionCrossing {
                    segment_id: 1,
                    boundary: SelectionBoundary::Start,
                    edge_sample: 200,
                },
                SelectionCrossing {
                    segment_id: 3,
                    boundary: SelectionBoundary::End,
                    edge_sample: 300,
                },
            ]
        );
    }

    struct ScriptedDetector {
        window_len: usize,
        script: VecDeque<Result<f32, String>>,
    }

    impl VoiceActivityDetector for ScriptedDetector {
        fn window_len(&self) -> usize {
            self.window_len
        }
        fn speech_probability(&mut self, _window: &[f32]) -> anyhow::Result<f32> {
            self.script
                .pop_front()
                .transpose()
                .map_err(anyhow::Error::msg)?
                .ok_or_else(|| anyhow::anyhow!("sin probabilidad guionada"))
        }
        fn reset(&mut self) {}
    }

    #[test]
    fn phrase_warning_proposes_silence_midpoint_and_skips_silence() {
        // Ventanas de 100 ms: habla, habla, 8 de silencio (800 ms), habla.
        let mut script = vec![Ok(0.9), Ok(0.8)];
        script.extend(vec![Ok(0.1); 8]);
        script.push(Ok(0.9));
        let mut detector = ScriptedDetector {
            window_len: 1600,
            script: script.into(),
        };
        let audio = vec![1000i16; 16000];
        let warnings = phrase_cut_warnings(&audio, 16_000, &[100, 5000], &mut detector);
        assert_eq!(
            warnings,
            vec![PhraseWarning {
                boundary: SelectionBoundary::Start,
                proposal_sample: 9600,
            }]
        );
    }

    fn closed_event(id: u32, start: u64, end: u64, mode: &str) -> Value {
        serde_json::json!({
            "type": "segment.closed", "segment_id": id,
            "start_sample": start, "end_sample": end, "mode": mode,
            "session_ms": 0, "live_output_bytes": 0,
        })
    }

    #[test]
    fn live_track_places_original_artificial_and_omitted() {
        let segments = vec![
            segment(0, 0, 48_000, OutputMode::Original),
            segment(1, 48_000, 96_000, OutputMode::Es),
            segment(2, 96_000, 144_000, OutputMode::En),
        ];
        let events = vec![
            closed_event(0, 0, 48_000, "original"),
            closed_event(1, 48_000, 96_000, "es"),
            closed_event(2, 96_000, 144_000, "en"),
            serde_json::json!({"type":"output.started","segment_id":1,"mode":"es","session_ms":1010,"live_output_bytes":0}),
            serde_json::json!({"type":"output.played","segment_id":1,"input_sample":48480,"reported_input_sample":48000,"session_ms":1010,"live_output_bytes":48000}),
            serde_json::json!({"type":"output.ended","segment_id":1,"status":"complete","session_ms":2010,"live_output_bytes":48000}),
            serde_json::json!({"type":"output.ended","segment_id":2,"status":"omitted","session_ms":3010,"live_output_bytes":48000}),
        ];
        let original = vec![1000i16; 144_000];
        let live = vec![2000i16; 24_000];
        let plan =
            plan_live_track(&original, &live, 48_000, &segments, &events, 0, 144_000).unwrap();
        assert_eq!(plan.samples.len(), 144_000);
        assert!((plan.duration_secs - 3.0).abs() < 1e-9);
        assert!(plan.samples[..48_000].iter().all(|s| *s == 1000));
        assert!(plan.samples[49_000..95_000]
            .iter()
            .all(|s| (*s - 2000).abs() <= 2));
        assert!(plan.samples[96_000..].iter().all(|s| *s == 0));
    }

    #[test]
    fn live_track_shifts_original_after_overlapping_dub() {
        let segments = vec![
            segment(0, 0, 48_000, OutputMode::Es),
            segment(1, 48_000, 96_000, OutputMode::Original),
        ];
        let events = vec![
            closed_event(0, 0, 48_000, "es"),
            closed_event(1, 48_000, 96_000, "original"),
            serde_json::json!({"type":"output.started","segment_id":0,"mode":"es","session_ms":10,"live_output_bytes":0}),
            serde_json::json!({"type":"output.played","segment_id":0,"input_sample":0,"reported_input_sample":0,"session_ms":10,"live_output_bytes":9600}),
            serde_json::json!({"type":"output.ended","segment_id":0,"status":"complete","session_ms":2010,"live_output_bytes":96000}),
        ];
        let original = vec![3000i16; 96_000];
        let live = vec![2000i16; 48_000];
        let plan =
            plan_live_track(&original, &live, 48_000, &segments, &events, 0, 96_000).unwrap();
        assert_eq!(plan.samples.len(), 144_000);
        assert!(plan.samples[1000..95_000].iter().all(|s| *s == 2000));
        assert!(plan.samples[96_000..].iter().all(|s| *s == 3000));
    }

    /// Dos frases cerradas al detener: la segunda empieza a enviarse mientras la
    /// primera aún suena y ninguna avisa. La segunda espera y la primera se
    /// conserva entera.
    #[test]
    fn live_track_keeps_a_phrase_whole_when_the_next_has_no_playback_notice() {
        let segments = vec![
            segment(0, 0, 48_000, OutputMode::Es),
            segment(1, 48_000, 96_000, OutputMode::Es),
        ];
        let events = vec![
            closed_event(0, 0, 48_000, "es"),
            closed_event(1, 48_000, 96_000, "es"),
            serde_json::json!({"type":"output.started","segment_id":0,"mode":"es","session_ms":0,"live_output_bytes":0}),
            serde_json::json!({"type":"output.ended","segment_id":0,"status":"complete","session_ms":900,"live_output_bytes":96000}),
            serde_json::json!({"type":"output.started","segment_id":1,"mode":"es","session_ms":1000,"live_output_bytes":96000}),
            serde_json::json!({"type":"output.ended","segment_id":1,"status":"complete","session_ms":1500,"live_output_bytes":144000}),
        ];
        let original = vec![0i16; 96_000];
        let mut live = vec![2000i16; 48_000];
        live.extend(vec![3000i16; 24_000]);
        let plan =
            plan_live_track(&original, &live, 48_000, &segments, &events, 0, 96_000).unwrap();
        assert_eq!(plan.samples.len(), 144_000);
        assert!(plan.samples[1000..95_000]
            .iter()
            .all(|s| (*s - 2000).abs() <= 2));
        assert!(plan.samples[97_000..143_000]
            .iter()
            .all(|s| (*s - 3000).abs() <= 2));
    }

    struct DistinctSynth;

    impl SpeechSynthesizer for DistinctSynth {
        fn synthesize_streaming(
            &self,
            request: &SynthesisRequest,
            _cancel: &AtomicBool,
            sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
            _on_step: &mut dyn FnMut(SynthesisStep),
        ) -> anyhow::Result<()> {
            if request.text.contains("uno") {
                sink(&vec![1000i16; 4800])
            } else {
                sink(&vec![2000i16; 4800])
            }
        }
        fn sample_rate(&self) -> u32 {
            ENGINE_SAMPLE_RATE
        }
    }

    #[test]
    fn artificial_track_places_phrases_without_overlap() {
        let segments = vec![
            segment(0, 0, 1600, OutputMode::Original),
            segment(1, 1600, 3200, OutputMode::Original),
        ];
        let original = vec![500i16; 3200];
        let stt = ScriptedStt::new(&[Ok("uno"), Ok("dos")]);
        let engines = SessionEngines {
            stt,
            vad: None,
            es_to_en: Arc::new(PrefixTranslator::new("EN:")),
            en_to_es: Arc::new(PrefixTranslator::new("ES:")),
            synthesizer: Arc::new(DistinctSynth),
        };
        let cancel = AtomicBool::new(false);
        let parts = std::cell::RefCell::new(Vec::new());
        let plan = plan_artificial_track(
            &segments,
            &[],
            &original,
            16_000,
            0,
            3200,
            OutputMode::Es,
            engines,
            voice(),
            InputLanguage::Es,
            &cancel,
            &|part| parts.borrow_mut().push(part),
        )
        .unwrap();
        assert_eq!(parts.into_inner().last(), Some(&1.0));
        assert_eq!(plan.samples.len(), 19_200);
        assert!(plan.samples[100..9500]
            .iter()
            .all(|s| (*s - 1000).abs() <= 2));
        assert!(plan.samples[10_000..18_000]
            .iter()
            .all(|s| (*s - 2000).abs() <= 2));
    }

    /// Una selección recibe el mismo contexto de traducción que la sesión
    /// entera, sintetiza solo sus frases y no toca las posteriores.
    #[test]
    fn a_selection_keeps_the_context_and_dubs_only_its_phrases() {
        let segments: Vec<SegmentInfo> = (0..4)
            .map(|id| {
                let start = u64::from(id) * 1_600;
                segment(id, start, start + 1_600, OutputMode::Original)
            })
            .collect();
        let run = |start: u64, end: u64, target: OutputMode| {
            let stt = ScriptedStt::new(&[Ok("uno"), Ok("dos"), Ok("tres"), Ok("cuatro")]);
            let (translator, received) = PrefixTranslator::recording("EN:");
            let parts = std::cell::RefCell::new(Vec::new());
            let engines = SessionEngines {
                stt: stt.clone(),
                vad: None,
                es_to_en: Arc::new(translator),
                en_to_es: Arc::new(PrefixTranslator::new("ES:")),
                synthesizer: Arc::new(DistinctSynth),
            };
            plan_artificial_track(
                &segments,
                &[],
                &[500; 6_400],
                16_000,
                start,
                end,
                target,
                engines,
                voice(),
                InputLanguage::Es,
                &AtomicBool::new(false),
                &|part| parts.borrow_mut().push(part),
            )
            .unwrap();
            let contexts = received.lock().unwrap().clone();
            (contexts, parts.into_inner(), stt.calls_left())
        };
        let (whole, dubbed, _) = run(0, 6_400, OutputMode::En);
        assert_eq!(dubbed.len(), 4);
        let (contexts, dubbed, untouched) = run(3_200, 4_800, OutputMode::En);
        assert_eq!(contexts, whole[..3]);
        assert_eq!(dubbed, [1.0]);
        assert_eq!(untouched, 1, "la frase posterior no se procesa");
        // Sin traducción no hace falta contexto.
        let (_, dubbed, untouched) = run(3_200, 4_800, OutputMode::Es);
        assert_eq!(dubbed, [1.0]);
        assert_eq!(untouched, 3);
    }

    /// Señal que deja de parecerse a sí misma a 2 ms, como la voz: una
    /// búsqueda con pasos más anchos no encuentra el desfase.
    #[test]
    fn calibration_finds_offsets_between_coarse_steps() {
        let mut state = 0x1234_5678u32;
        let original: Vec<i16> = (0..CALIBRATION_RATE as usize * 15 / 32)
            .flat_map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                [((state >> 16) as i16).clamp(-9000, 9000); 32]
            })
            .collect();
        for a in [0.2828, -0.3135, 0.0053] {
            let video = warped_video(&original, a, 0.0);
            let (found, _) = calibrate(&original, &video).unwrap();
            assert!((found - a).abs() <= 0.0002, "{a} -> {found}");
        }
    }

    fn calibration_signal(seconds: usize) -> Vec<i16> {
        let mut state = 0x1234_5678u32;
        let mut values = Vec::with_capacity(CALIBRATION_RATE as usize * seconds);
        let mut current = 0i16;
        for index in 0..CALIBRATION_RATE as usize * seconds {
            if index % 240 == 0 {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                current = ((state >> 16) as i16).clamp(-9000, 9000);
            }
            values.push(current);
        }
        values
    }

    fn warped_video(original: &[i16], a: f64, drift_ppm: f64) -> Vec<i16> {
        let slope = 1.0 + drift_ppm / 1_000_000.0;
        original
            .iter()
            .enumerate()
            .map(|(index, _)| {
                let video_secs = index as f64 / CALIBRATION_RATE_F;
                let original_pos = (video_secs * slope + a) * CALIBRATION_RATE_F;
                if original_pos < 0.0 || original_pos + 1.0 >= original.len() as f64 {
                    0
                } else {
                    let low = original_pos.floor() as usize;
                    let fraction = original_pos - low as f64;
                    let left = f64::from(original[low]);
                    let right = f64::from(original[low + 1]);
                    (left + (right - left) * fraction).round() as i16
                }
            })
            .collect()
    }

    #[test]
    fn calibration_recovers_offset_and_drift_in_both_signs() {
        let original = calibration_signal(60);
        for (a, drift) in [(0.437, -1200.0), (-0.812, 1167.0)] {
            let video = warped_video(&original, a, drift);
            let (found_a, found_drift) = calibrate(&original, &video).unwrap();
            assert!((found_a - a).abs() <= 0.002, "{a} -> {found_a}");
            assert!(
                (found_drift - drift).abs() <= 30.0,
                "{drift} -> {found_drift}"
            );
        }
    }

    /// El silencio de los extremos no impide medir: se buscan ventanas con voz a
    /// lo largo de toda la grabación. Sin voz no hay medida.
    #[test]
    fn calibration_looks_for_voice_along_the_recording() {
        let mut original = calibration_signal(90);
        let second = CALIBRATION_RATE as usize;
        original[..32 * second].fill(0);
        original[60 * second..].fill(0);
        let video = warped_video(&original, 0.250, 0.0);
        let (offset, drift) = calibrate(&original, &video).unwrap();
        assert!((offset - 0.250).abs() <= 0.002, "{offset}");
        assert!(drift.abs() <= 100.0, "{drift}");

        assert_eq!(calibrate(&vec![0; 90 * second], &video), None);
        assert_eq!(calibrate(&vec![0; 3 * second], &video), None);
        assert_eq!(calibrate(&[], &video), None);
        assert_eq!(calibrate(&original, &[]), None);
    }

    #[test]
    fn recorded_calibration_takes_the_last_one() {
        let aligned =
            |offset: f64| json!({"type": ALIGNMENT_EVENT, "offset_secs": offset, "drift_ppm": 2.0});
        assert_eq!(
            recorded_calibration(&[json!({"type": "session.ended"})]),
            None
        );
        assert_eq!(
            recorded_calibration(&[aligned(0.1), aligned(0.2), json!({"type": "x"})]),
            Some((0.2, 2.0))
        );
    }

    fn packaged_ffmpeg() -> PathBuf {
        let name = if cfg!(windows) {
            "ffmpeg.exe"
        } else {
            "ffmpeg"
        };
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../ffmpeg-bundle")
            .join(name)
    }

    /// Escribe PCM mono de 16 bits.
    fn write_pcm(path: &Path, samples: &[i16]) {
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        std::fs::write(path, bytes).unwrap();
    }

    /// Graba como el navegador: imagen VP8 y el sonido indicado, a 16 kHz, que
    /// empieza `audio_start` segundos después que la imagen.
    fn record_capture(path: &Path, sound: &[i16], audio_start: f64) {
        let (pcm, joined) = (path.with_extension("s16"), path.with_extension("mkv"));
        write_pcm(&pcm, sound);
        let secs = sound.len() / CALIBRATION_RATE as usize;
        let encoded = Command::new(packaged_ffmpeg())
            .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("testsrc=size=64x64:rate=10:duration={secs}"))
            .args(["-f", "s16le", "-ar", "16000", "-ac", "1", "-i"])
            .arg(&pcm)
            .args(["-c:v", "libvpx", "-c:a", "libopus", "-b:a", "128k"])
            .arg(&joined)
            .status()
            .unwrap();
        // El retraso se aplica al copiar: al codificar se perdería.
        let shifted = Command::new(packaged_ffmpeg())
            .args(["-y", "-v", "error", "-i"])
            .arg(&joined)
            .args(["-itsoffset", &audio_start.to_string(), "-i"])
            .arg(&joined)
            .args(["-map", "0:v", "-map", "1:a", "-c", "copy"])
            .arg(path)
            .status()
            .unwrap();
        assert!(encoded.success() && shifted.success());
    }

    /// El vídeo preparado lleva la voz del original, en su sitio y con la deriva
    /// corregida, y conserva la imagen intacta.
    fn assert_sound_is_replaced_in_place(a: f64, drift: f64, audio_start: f64, rate: u32) {
        let ffmpeg = packaged_ffmpeg();
        let dir = tempfile::tempdir().unwrap();
        let (capture, original, output) = (
            dir.path().join("capture.webm"),
            dir.path().join("original.pcm"),
            dir.path().join("video.webm"),
        );
        let voice = calibration_signal(30);
        write_pcm(
            &original,
            &resample(&voice, CALIBRATION_RATE, rate).unwrap(),
        );
        record_capture(&capture, &warped_video(&voice, a, drift), audio_start);
        let advanced = AtomicU64::new(0);
        let measured = replace_sound(&ffmpeg, &capture, &original, rate, &output, &|| {
            advanced.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap()
        .expect("hay señal");
        // Un sonido que empieza más tarde que la imagen adelanta el original.
        let expected = a - audio_start;
        assert!((measured.0 - expected).abs() <= 0.002, "{measured:?}");
        assert!((measured.1 - drift).abs() <= 30.0, "{measured:?}");
        assert!(advanced.load(Ordering::Relaxed) > 0);

        let sound = decode_video_audio(&ffmpeg, &output, &AtomicBool::new(false), &|| ()).unwrap();
        let (offset, found_drift) = calibrate(&voice, &sound).expect("lleva la voz");
        assert!(
            (offset - measured.0).abs() <= 0.002,
            "{offset} {measured:?}"
        );
        assert!((found_drift - measured.1).abs() <= 30.0, "{found_drift}");
    }

    #[test]
    #[ignore = "requiere el ffmpeg empaquetado"]
    fn sound_is_replaced_when_the_video_starts_later() {
        assert_sound_is_replaced_in_place(0.437, -1200.0, 0.0, 48_000);
    }

    #[test]
    #[ignore = "requiere el ffmpeg empaquetado"]
    fn sound_is_replaced_when_the_video_starts_first() {
        assert_sound_is_replaced_in_place(-0.312, 1167.0, 0.0, 48_000);
    }

    #[test]
    #[ignore = "requiere el ffmpeg empaquetado"]
    fn sound_is_replaced_when_it_starts_after_the_picture() {
        assert_sound_is_replaced_in_place(0.2, 0.0, 0.03, 44_100);
    }

    /// Sin voz no hay calibración y las dos grabaciones se unen desde su inicio;
    /// el sonido del micrófono desaparece igual. Una captura ilegible es un fallo.
    #[test]
    #[ignore = "requiere el ffmpeg empaquetado"]
    fn silent_sessions_lose_the_microphone_sound_too() {
        let ffmpeg = packaged_ffmpeg();
        let dir = tempfile::tempdir().unwrap();
        let (capture, original, output) = (
            dir.path().join("capture.webm"),
            dir.path().join("original.pcm"),
            dir.path().join("video.webm"),
        );
        record_capture(&capture, &calibration_signal(3), 0.0);
        for samples in [vec![0; 144_000], Vec::new()] {
            write_pcm(&original, &samples);
            let measured =
                replace_sound(&ffmpeg, &capture, &original, 48_000, &output, &|| ()).unwrap();
            assert_eq!(measured, None);
            let sound =
                decode_video_audio(&ffmpeg, &output, &AtomicBool::new(false), &|| ()).unwrap();
            assert!(sound.len().abs_diff(3 * 16_000) <= 1_600, "{}", sound.len());
            assert!(sound.iter().all(|s| s.abs() <= 2));
        }

        std::fs::write(&capture, b"esto no es un video").unwrap();
        let broken = replace_sound(&ffmpeg, &capture, &original, 48_000, &output, &|| ());
        assert_eq!(broken.unwrap_err().reason(), "ffmpeg_failed");
    }

    #[test]
    fn encoded_micros_reads_only_the_progress_time() {
        assert_eq!(encoded_micros("out_time_us=1500000"), Some(1_500_000));
        assert_eq!(encoded_micros("out_time_us=N/A"), None);
        assert_eq!(encoded_micros("frame=30"), None);
    }

    #[test]
    fn ffmpeg_args_fix_trim_and_extension_branches() {
        let args = ffmpeg_args(
            Path::new("video.webm"),
            Path::new("track.wav"),
            Path::new("out.mp4"),
            (-0.5, 1000.0),
            2.0,
            10.0,
        );
        let graph = args[args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .unwrap()
            + 1]
        .clone();
        assert!(
            graph.starts_with(
                "[0:v]trim=start=2.497502:end=12.487512,setpts='(PTS-2.497502/TB)*1.001000'"
            ),
            "{graph}"
        );
        assert!(
            graph.contains("tpad=stop_mode=clone:stop_duration=10.000000,trim=end=10.000000"),
            "{graph}"
        );
        assert!(!args.iter().any(|arg| arg == "-shortest"));

        let args = ffmpeg_args(
            Path::new("video.webm"),
            Path::new("track.wav"),
            Path::new("out.mp4"),
            (0.3, 0.0),
            0.0,
            10.0,
        );
        let graph = args[args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .unwrap()
            + 1]
        .clone();
        assert!(graph.contains("trim=start=0:end=9.700000"), "{graph}");
        assert!(
            graph.contains("tpad=start_mode=clone:start_duration=0.300000"),
            "{graph}"
        );
    }
}
