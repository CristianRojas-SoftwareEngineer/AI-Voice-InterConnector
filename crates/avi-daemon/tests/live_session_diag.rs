// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Diagnóstico de la estructura de silencios del corpus de la sesión en vivo.
//!
//! Dos pruebas ignoradas que miden, sobre el mismo audio que usa la puerta,
//! cuánta pausa natural contiene el corpus y cómo la juzga el segmentador:
//!
//! - `diag_silence_structure`: sintetiza el corpus español con la voz `default`
//!   y la semilla fija, lo remuestrea a 16 kHz, lo puntúa con Silero y describe
//!   los tramos de no habla por umbral.
//! - `diag_segmenter_variants`: alimenta ese mismo tren de probabilidades a
//!   `AudioSegmenter` con varias combinaciones de cierre y máximo, y cuenta
//!   cuántos cortes forzados caen en no habla y cuántos en mitad de una palabra.
//!
//! El PCM de 48 kHz se cachea en `target/diag/corpus_<idioma>_<clave>_48k.pcm`
//! (i16 crudo little-endian) para no repetir cinco minutos de síntesis en cada
//! intento: el audio es la voz clonada del mantenedor y no se versiona. La
//! clave combina la versión fijada del motor de voz, la huella de la
//! referencia de la voz `default` y un hash del texto del corpus, así que un
//! cambio en cualquiera de ellos obliga a sintetizar de nuevo en lugar de
//! medir con audio de otra versión.

#![cfg(all(feature = "native-stt", feature = "native-translation"))]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avi_core::engine::{SttEngine, TranslationEngine, VadModel, WordTimestamp};
use avi_core::{
    normalize_text, SpeechSynthesizer, SynthesisRequest, SynthesisStep, VoiceSelection,
};
use avi_daemon::DaemonState;
use avi_session::events::{AudioOut, InputLanguage, OutputMode, ServerMessage};
use avi_session::live::{LiveSession, SessionConfig, SessionSink};
use avi_session::merge::{merge_window_text, Word};
use avi_session::pipeline::SessionEngines;
use avi_session::segmenter::{AudioSegmenter, ClosedSegment, SegmenterParams, SAMPLE_RATE};
use avi_store::{
    ModelStore, SessionId, SessionMeta, SessionStatus, SessionStore, SpeechStore, VoiceName,
    VoiceStore,
};
use avi_tts::Qwen3TtsEngine;
use serde_json::Value;

/// Frecuencia con que sintetiza el motor de voz.
const TTS_RATE: u32 = 24_000;
/// Frecuencia con que se guarda el PCM en caché.
const CACHE_RATE: u32 = 48_000;
/// Muestras por ventana que consume Silero y, por tanto, el segmentador.
const VAD_WINDOW: usize = 512;
/// Semilla fija con la que se sintetiza el corpus, la misma que la puerta.
const CORPUS_SEED: u64 = 4;
/// Umbral con que una ventana se clasifica como habla.
const THRESHOLD: f32 = 0.5;

// ─── Corpus y síntesis ──────────────────────────────────────────────

/// Corpus de la puerta, por idioma.
fn corpus() -> BTreeMap<String, Vec<String>> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/assets/live_session_corpus.json"),
    )
    .expect("corpus de la puerta");
    serde_json::from_str(&text).expect("corpus JSON")
}

/// Ruta del PCM cacheado en la raíz `target` del proyecto para un idioma y
/// una clave de caché.
fn cache_path(language: &str, key: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(format!("target/diag/corpus_{language}_{key}_48k.pcm"))
}

/// Clave de la caché: la versión fijada del motor de voz (`qwen_tts_engine` en
/// `packaging/pins.json`), los primeros 16 caracteres del sha256 de la
/// referencia de la voz `default` y un hash del texto del corpus. Si cambia
/// cualquiera de los tres, el audio sintetizado puede cambiar y la clave deja
/// de coincidir con la del PCM guardado, que entonces se sintetiza de nuevo.
fn cache_key(real_voices: &std::path::Path) -> String {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let pins: Value = serde_json::from_str(
        &std::fs::read_to_string(manifest.join("../../packaging/pins.json"))
            .expect("pins del proyecto"),
    )
    .expect("pins JSON");
    let engine = pins["qwen_tts_engine"]
        .as_str()
        .expect("versión fijada del motor de voz")
        .to_string();
    let fingerprint = VoiceStore::at(real_voices.to_path_buf())
        .resolve(&VoiceName::parse("default").expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia")
        .fingerprint;
    let corpus_text =
        std::fs::read_to_string(manifest.join("tests/assets/live_session_corpus.json"))
            .expect("corpus de la puerta");
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&corpus_text, &mut hasher);
    format!(
        "{engine}_{}_{:016x}",
        &fingerprint[..16],
        std::hash::Hasher::finish(&hasher)
    )
}

/// Sintetiza los párrafos con la voz `default` y la semilla fija, los concatena
/// sin silencio añadido y los lleva a 48 kHz.
fn synthesize_corpus(engines: &DaemonState, paragraphs: &[String], language: &str) -> Vec<i16> {
    let name = VoiceName::parse("default").expect("nombre de voz");
    let reference = engines
        .voice_store
        .resolve(&name)
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia");
    let voice = VoiceSelection {
        name: "default".to_string(),
        reference: Some((reference.path, reference.fingerprint)),
    };
    let mut pcm = Vec::new();
    for paragraph in paragraphs {
        let request = SynthesisRequest {
            text: paragraph.clone(),
            voice: voice.clone(),
            language: language.to_string(),
            temperature: None,
            seed: Some(CORPUS_SEED),
            rate: None,
        };
        SpeechSynthesizer::synthesize_streaming(
            &engines.tts_engine,
            &request,
            &AtomicBool::new(false),
            &mut |chunk| {
                pcm.extend_from_slice(chunk);
                Ok(())
            },
            &mut |_| {},
        )
        .expect("síntesis del corpus");
    }
    let samples: Vec<f32> = pcm.iter().map(|s| f32::from(*s) / 32768.0).collect();
    avi_audio::resample_antialias(&samples, TTS_RATE, CACHE_RATE)
        .expect("remuestreo a 48 kHz")
        .iter()
        .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

/// PCM de 48 kHz del corpus de un idioma: lo carga de la caché si existe uno
/// con la clave vigente y, si no, lo sintetiza con los motores reales y lo
/// guarda con esa clave.
fn cached_corpus_48k(language: &str) -> Vec<i16> {
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let path = cache_path(language, &cache_key(&real_voices));
    if let Ok(bytes) = std::fs::read(&path) {
        println!(
            "PCM en caché: {} ({} muestras a 48 kHz)",
            path.display(),
            bytes.len() / 2
        );
        return bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
    }

    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = DaemonState::with_stores(
        VoiceStore::at(real_voices),
        SpeechStore::at(scratch.path().join("engine-speech")),
    )
    .expect("motores de producción: ejecuta setup");

    let paragraphs = corpus()[language].clone();
    let started = Instant::now();
    let pcm = synthesize_corpus(&engines, &paragraphs, language);
    println!(
        "Corpus {language} sintetizado: {:.1} s de audio en {:.0} s",
        pcm.len() as f64 / f64::from(CACHE_RATE),
        started.elapsed().as_secs_f64()
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).expect("directorio de caché");
    }
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    std::fs::write(&path, bytes).expect("guardado del PCM");
    pcm
}

/// PCM de 48 kHz del corpus español.
fn corpus_es_48k() -> Vec<i16> {
    cached_corpus_48k("es")
}

// ─── Silero ─────────────────────────────────────────────────────────

/// Probabilidad de voz de cada ventana de 512 muestras a 16 kHz.
fn silero_probabilities(pcm16k: &[f32]) -> Vec<f32> {
    let model_path = ModelStore::new()
        .expect("raíz de modelos")
        .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
        .expect("falta el modelo de Silero: ejecuta setup")
        .join(avi_shared::paths::SILERO_VAD_MODEL_FILE);
    let model = avi_stt::SileroVadModel::new(model_path).expect("modelo de Silero");
    let mut detector = model.detector().expect("detector de Silero");
    assert_eq!(detector.window_len(), VAD_WINDOW);
    pcm16k
        .chunks_exact(VAD_WINDOW)
        .map(|window| {
            detector
                .speech_probability(window)
                .expect("inferencia de Silero")
        })
        .collect()
}

/// Carga o sintetiza el corpus, lo baja a 16 kHz y devuelve las probabilidades
/// por ventana.
fn probabilities_16k() -> Vec<f32> {
    let pcm48 = corpus_es_48k();
    let samples: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    let pcm16: Vec<f32> = avi_audio::resample_antialias(&samples, CACHE_RATE, SAMPLE_RATE as u32)
        .expect("remuestreo a 16 kHz");
    println!(
        "Audio a 16 kHz: {:.1} s",
        pcm16.len() as f64 / SAMPLE_RATE as f64
    );
    silero_probabilities(&pcm16)
}

// ─── Tramos de habla y no habla ─────────────────────────────────────

/// Tramo homogéneo, en muestras a 16 kHz.
#[derive(Debug, Clone, Copy)]
struct Run {
    speech: bool,
    start_sample: u64,
    end_sample: u64,
}

impl Run {
    fn duration_ms(self) -> f64 {
        (self.end_sample - self.start_sample) as f64 * 1000.0 / SAMPLE_RATE as f64
    }
}

/// Tramos de habla y no habla consecutivos según el umbral.
fn runs(probabilities: &[f32]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for (index, probability) in probabilities.iter().enumerate() {
        let speech = *probability >= THRESHOLD;
        let start = (index * VAD_WINDOW) as u64;
        let end = start + VAD_WINDOW as u64;
        match runs.last_mut() {
            Some(last) if last.speech == speech => last.end_sample = end,
            _ => runs.push(Run {
                speech,
                start_sample: start,
                end_sample: end,
            }),
        }
    }
    runs
}

/// Clase de la ventana que contiene la muestra `sample`.
fn is_speech_at(probabilities: &[f32], sample: u64) -> bool {
    let index = (sample / VAD_WINDOW as u64) as usize;
    let index = index.min(probabilities.len().saturating_sub(1));
    probabilities[index] >= THRESHOLD
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    }
}

// ─── Prueba A ───────────────────────────────────────────────────────

/// Estructura de silencios del corpus español: cuánta pausa natural contiene y
/// de qué duración.
#[test]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
fn diag_silence_structure() {
    let probabilities = probabilities_16k();
    let runs = runs(&probabilities);
    let analyzed_samples = (probabilities.len() * VAD_WINDOW) as f64;
    let total_s = analyzed_samples / SAMPLE_RATE as f64;
    let speech_s: f64 = runs
        .iter()
        .filter(|run| run.speech)
        .map(|run| (run.end_sample - run.start_sample) as f64)
        .sum::<f64>()
        / SAMPLE_RATE as f64;
    let silence_s = total_s - speech_s;
    println!("\n=== Estructura de silencios del corpus es ===");
    println!("Duración analizada: {total_s:.2} s");
    println!(
        "Habla: {speech_s:.2} s ({:.1} %)",
        100.0 * speech_s / total_s
    );
    println!(
        "No habla: {silence_s:.2} s ({:.1} %)",
        100.0 * silence_s / total_s
    );

    let silences: Vec<f64> = runs
        .iter()
        .filter(|run| !run.speech)
        .map(|run| run.duration_ms())
        .collect();
    println!("\n| Umbral (ms) | Tramos ≥ umbral | Mediana (ms) | Máxima (ms) |");
    println!("|---:|---:|---:|---:|");
    for threshold in [100, 150, 200, 250, 300, 350, 400, 500, 600, 800] {
        let over: Vec<f64> = silences
            .iter()
            .copied()
            .filter(|duration| *duration >= threshold as f64)
            .collect();
        let max = over.iter().copied().fold(f64::NAN, f64::max);
        println!(
            "| {threshold} | {} | {:.0} | {:.0} |",
            over.len(),
            median(&over),
            max
        );
    }

    let mut longest: Vec<(f64, f64)> = runs
        .iter()
        .filter(|run| !run.speech)
        .map(|run| {
            (
                run.duration_ms(),
                run.start_sample as f64 / SAMPLE_RATE as f64,
            )
        })
        .collect();
    longest.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("\n20 pausas más largas:");
    println!("| # | Duración (ms) | Inicio (s) |");
    println!("|---:|---:|---:|");
    for (index, (duration, start)) in longest.iter().take(20).enumerate() {
        println!("| {} | {duration:.0} | {start:.2} |", index + 1);
    }
    println!();
}

// ─── Prueba B ───────────────────────────────────────────────────────

/// Resultado de una variante del segmentador.
struct VariantResult {
    segments: usize,
    by_silence: usize,
    forced: usize,
    forced_in_silence: usize,
    forced_in_speech: usize,
}

fn run_variant(probabilities: &[f32], close_ms: u64, max_ms: u64) -> VariantResult {
    let params = SegmenterParams {
        close_silence_samples: close_ms * SAMPLE_RATE / 1_000,
        max_segment_samples: max_ms * SAMPLE_RATE / 1_000,
        ..SegmenterParams::default()
    };
    let mut segmenter = AudioSegmenter::new(params, VAD_WINDOW, OutputMode::Original);
    let mut closed: Vec<ClosedSegment> = Vec::new();
    for (index, probability) in probabilities.iter().enumerate() {
        let start = (index * VAD_WINDOW) as u64;
        if let Some(segment) = segmenter.push_window(*probability, start) {
            closed.push(segment);
        }
    }
    if let Some(segment) = segmenter.finish() {
        closed.push(segment);
    }

    let forced: Vec<&ClosedSegment> = closed.iter().filter(|s| s.forced_cut).collect();
    let forced_in_silence = forced
        .iter()
        .filter(|s| !is_speech_at(probabilities, s.own_end))
        .count();
    VariantResult {
        segments: closed.len(),
        by_silence: closed.len() - forced.len(),
        forced: forced.len(),
        forced_in_silence,
        forced_in_speech: forced.len() - forced_in_silence,
    }
}

/// Variantes del segmentador sobre el mismo tren de probabilidades.
#[test]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
fn diag_segmenter_variants() {
    let probabilities = probabilities_16k();
    let variants: [(&str, u64, u64); 9] = [
        ("(a) por defecto", 400, 5_000),
        ("(b) cierre 300", 300, 5_000),
        ("(c) cierre 250", 250, 5_000),
        ("(d) cierre 200", 200, 5_000),
        ("(e) máximo 8000", 400, 8_000),
        ("(f) máximo 12000", 400, 12_000),
        ("(g) cierre 300, máximo 12000", 300, 12_000),
        ("(h) cierre 500, máximo 12000", 500, 12_000),
        ("(i) cierre 700, máximo 12000", 700, 12_000),
    ];
    println!("\n=== Variantes del segmentador ===");
    println!(
        "| Variante | Cierre (ms) | Máx (ms) | Segmentos | Cierre por silencio | Corte forzado | Forzados en no habla | Forzados en habla |"
    );
    println!("|---|---:|---:|---:|---:|---:|---:|---:|");
    for (label, close_ms, max_ms) in variants {
        let result = run_variant(&probabilities, close_ms, max_ms);
        println!(
            "| {label} | {close_ms} | {max_ms} | {} | {} | {} | {} | {} |",
            result.segments,
            result.by_silence,
            result.forced,
            result.forced_in_silence,
            result.forced_in_speech,
        );
    }
    println!();
}

// ─── Prueba C: dónde se pierde el texto ─────────────────────────────

/// Frecuencia nativa del audio que recibe la sesión, la del corpus cacheado.
const NATIVE_RATE_U32: u32 = 48_000;
/// Muestras de un bloque de 20 ms a 48 kHz.
const NATIVE_BLOCK: usize = 960;

/// Una llamada al reconocedor: muestras de audio recibidas y texto devuelto.
struct SttCall {
    samples: usize,
    text: String,
}

/// Lo que capturan los dobles durante la sesión.
#[derive(Default)]
struct LossRecorder {
    stt_calls: Mutex<Vec<SttCall>>,
    confirmed: Mutex<Vec<String>>,
}

impl LossRecorder {
    fn take(&self) -> (Vec<SttCall>, Vec<String>) {
        (
            std::mem::take(&mut *self.stt_calls.lock().unwrap()),
            std::mem::take(&mut *self.confirmed.lock().unwrap()),
        )
    }
}

struct RecordingStt {
    inner: Arc<dyn SttEngine>,
    recorder: Arc<LossRecorder>,
}

impl SttEngine for RecordingStt {
    fn transcribe(&self, audio_pcm: &[i16]) -> anyhow::Result<String> {
        let result = self.inner.transcribe(audio_pcm);
        let text = result.as_ref().map(Clone::clone).unwrap_or_default();
        self.recorder.stt_calls.lock().unwrap().push(SttCall {
            samples: audio_pcm.len(),
            text,
        });
        result
    }
}

struct RecordingTranslator {
    inner: Arc<dyn TranslationEngine>,
    recorder: Arc<LossRecorder>,
}

impl TranslationEngine for RecordingTranslator {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        self.recorder
            .confirmed
            .lock()
            .unwrap()
            .push(text.to_string());
        self.inner.translate(text)
    }
}

/// Destino de la sesión que no conserva nada: solo interesa lo que capturan los
/// dobles de los motores.
struct NullSink;

impl SessionSink for NullSink {
    fn message(&self, _message: ServerMessage) {}
    fn audio(&self, _block: AudioOut) {}
}

/// Palabras normalizadas de un texto.
fn words_of(text: &str) -> Vec<String> {
    normalize_text(text)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// Paso de la alineación por distancia de edición a nivel de palabra. `gap` es
/// la posición en la hipótesis donde cae un paso sin palabra propia.
#[derive(Clone, Copy)]
struct Op {
    reference: Option<usize>,
    hypothesis: Option<usize>,
    gap: usize,
}

fn match_op(source: &[String], target: &[String], op: &Op) -> bool {
    match (op.reference, op.hypothesis) {
        (Some(i), Some(j)) => source[i] == target[j],
        _ => false,
    }
}

/// Alineación por distancia de edición a nivel de palabra, con costo 1 para
/// sustitución, omisión e inserción.
fn align_ops(reference: &[String], hypothesis: &[String]) -> Vec<Op> {
    let (n, m) = (reference.len(), hypothesis.len());
    let mut cost = vec![vec![0u32; m + 1]; n + 1];
    for (i, row) in cost.iter_mut().enumerate() {
        row[0] = i as u32;
    }
    cost[0] = (0..=m).map(|j| j as u32).collect();
    for i in 1..=n {
        for j in 1..=m {
            let diagonal = cost[i - 1][j - 1] + u32::from(reference[i - 1] != hypothesis[j - 1]);
            cost[i][j] = diagonal.min(cost[i - 1][j] + 1).min(cost[i][j - 1] + 1);
        }
    }
    let mut ops: Vec<Op> = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0
            && j > 0
            && cost[i][j] == cost[i - 1][j - 1] + u32::from(reference[i - 1] != hypothesis[j - 1])
        {
            ops.push(Op {
                reference: Some(i - 1),
                hypothesis: Some(j - 1),
                gap: j - 1,
            });
            i -= 1;
            j -= 1;
        } else if i > 0 && cost[i][j] == cost[i - 1][j] + 1 {
            ops.push(Op {
                reference: Some(i - 1),
                hypothesis: None,
                gap: j,
            });
            i -= 1;
        } else {
            ops.push(Op {
                reference: None,
                hypothesis: Some(j - 1),
                gap: j - 1,
            });
            j -= 1;
        }
    }
    ops.reverse();
    ops
}

/// Distancia, en palabras de la hipótesis, de un paso a un borde.
fn distance_to_boundary(op: &Op, boundary: usize) -> usize {
    match op.hypothesis {
        Some(p) if p < boundary => boundary - p,
        Some(p) => p - boundary + 1,
        None => op.gap.abs_diff(boundary),
    }
}

/// Asigna a cada palabra del origen el intervalo de su palabra transcrita
/// correspondiente; una omitida hereda el fin de la anterior.
fn assign_timestamps(reference: &[String], spoken: &[WordTimestamp]) -> Vec<(f64, f64)> {
    let hypothesis: Vec<String> = spoken.iter().map(|w| normalize_text(&w.word)).collect();
    let ops = align_ops(reference, &hypothesis);
    let mut times = vec![(0.0f64, 0.0f64); reference.len()];
    let mut cursor = 0.0f64;
    for op in ops {
        let Some(i) = op.reference else { continue };
        match op.hypothesis {
            Some(j) => {
                times[i] = (spoken[j].start_sec, spoken[j].end_sec);
                cursor = spoken[j].end_sec;
            }
            None => times[i] = (cursor, cursor),
        }
    }
    times
}

/// Zona de un error dentro del segmento: 0 cabeza, 1 medio, 2 cola. Las tres
/// primeras palabras son cabeza y las tres últimas, cola; con menos de siete
/// palabras, cabeza y cola pueden solaparse y la cabeza tiene prioridad.
fn zone_of(index: usize, len: usize) -> usize {
    if index < 3 {
        0
    } else if index + 3 >= len {
        2
    } else {
        1
    }
}

/// Segmento reconstruido para el diagnóstico.
struct DiagSegment {
    id: u32,
    start_s: f64,
    end_s: f64,
    forced_cut: bool,
    cut_in_speech: bool,
    confirmed: Option<String>,
    ref_words: Vec<String>,
    missing: Vec<String>,
    head_errors: usize,
    tail_errors: usize,
    middle_errors: usize,
}

/// Dónde se pierde el texto que la puerta atribuye a los bordes de segmento.
#[test]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
fn diag_word_loss_sites() {
    // ── Audio a 16 kHz y clasificación de habla/no habla ──
    let pcm48 = corpus_es_48k();
    let samples48: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    let pcm16: Vec<f32> =
        avi_audio::resample_antialias(&samples48, NATIVE_RATE_U32, SAMPLE_RATE as u32)
            .expect("remuestreo a 16 kHz");
    let pcm16_i16: Vec<i16> = pcm16
        .iter()
        .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect();
    let probabilities = silero_probabilities(&pcm16);

    // ── Motores reales ──
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );
    let plain = engines.session_engines();

    // ── Texto origen y transcripción de una pieza con marcas por palabra ──
    // El reconocedor del daemon (`DaemonStt`) solo expone `transcribe` y pierde
    // las marcas temporales, así que se carga Parakeet aparte para esta pasada.
    let source = corpus()["es"].join(" ");
    let source_words = words_of(&source);
    let full = {
        let stt_words = avi_stt::ParakeetEngine::new(
            ModelStore::new()
                .expect("raíz de modelos")
                .model_dir("parakeet-tdt-v3"),
        )
        .expect("motor Parakeet: ejecuta setup");
        stt_words
            .transcribe_with_words(&pcm16_i16)
            .expect("transcripción completa")
    };
    let full_words = words_of(&full.text);
    let full_ops = align_ops(&source_words, &full_words);
    let piece_errors = full_ops
        .iter()
        .filter(|op| !match_op(&source_words, &full_words, op))
        .count();
    let piece_wer = piece_errors as f64 / source_words.len() as f64;
    println!("\n=== Control del motor de oído ===");
    println!(
        "WER de una pieza completa: {:.2} % ({} errores sobre {} palabras del origen, {} palabras transcritas, {} con marca temporal)",
        piece_wer * 100.0,
        piece_errors,
        source_words.len(),
        full_words.len(),
        full.words.len()
    );
    let ref_times = assign_timestamps(&source_words, &full.words);

    // ── Sesión en vivo, sin ritmo de tiempo real ──
    let recorder = Arc::new(LossRecorder::default());
    let reference = engines
        .voice_store
        .resolve(&VoiceName::parse("default").expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia");
    let session_engines = SessionEngines {
        stt: Arc::new(RecordingStt {
            inner: plain.stt,
            recorder: recorder.clone(),
        }),
        es_to_en: Arc::new(RecordingTranslator {
            inner: plain.es_to_en,
            recorder: recorder.clone(),
        }),
        en_to_es: plain.en_to_es,
        synthesizer: plain.synthesizer,
    };
    let dir = tempfile::tempdir().expect("directorio de sesión");
    let store = SessionStore::at(dir.path().to_path_buf());
    let id = SessionId::parse("sesion-diag").expect("identificador");
    let writer = store
        .create(SessionMeta {
            id: id.clone(),
            input_language: "es".into(),
            voice: "default".into(),
            status: SessionStatus::Recording,
            sample_rate: NATIVE_RATE_U32,
            video_mime: "video/webm".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            versions: Vec::new(),
        })
        .expect("sesión en el almacén");
    let vad_path = ModelStore::new()
        .expect("raíz de modelos")
        .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
        .expect("falta el modelo de Silero: ejecuta setup")
        .join(avi_shared::paths::SILERO_VAD_MODEL_FILE);
    let vad = Arc::new(avi_stt::SileroVadModel::new(vad_path).expect("modelo de Silero"));
    let mut live = LiveSession::start(
        SessionConfig {
            input_language: InputLanguage::Es,
            voice: VoiceSelection {
                name: "default".to_string(),
                reference: Some((reference.path, reference.fingerprint)),
            },
            native_sample_rate: NATIVE_RATE_U32,
            initial_mode: OutputMode::En,
        },
        session_engines,
        vad,
        writer,
        Arc::new(NullSink),
    )
    .expect("la sesión arranca");

    let started = Instant::now();
    for (index, block) in pcm48.chunks(NATIVE_BLOCK).enumerate() {
        live.push_audio(index as u32, (index * NATIVE_BLOCK) as u64, block)
            .expect("entrada de audio");
    }
    let end = live.stop().expect("fin de la sesión");
    println!(
        "Sesión: {} segmentos emitidos, {} omitidos, {:.0} s de proceso (sin ritmo de tiempo real)",
        end.emitted,
        end.omitted,
        started.elapsed().as_secs_f64()
    );

    // ── Registro de la sesión ──
    let log = std::fs::read_to_string(store.session_dir(&id).join("events.jsonl"))
        .expect("registro de la sesión");
    let events: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).expect("línea JSON"))
        .collect();
    let closed: Vec<(u32, u64, u64)> = events
        .iter()
        .filter(|e| e["type"] == "segment.closed")
        .map(|e| {
            (
                e["segment_id"].as_u64().unwrap() as u32,
                e["start_sample"].as_u64().unwrap(),
                e["end_sample"].as_u64().unwrap(),
            )
        })
        .collect();
    let failed: std::collections::BTreeSet<u32> = events
        .iter()
        .filter(|e| e["type"] == "incident" && e["stage"] == "transcription")
        .map(|e| e["segment_id"].as_u64().unwrap() as u32)
        .collect();
    let (stt_calls, confirmed) = recorder.take();
    assert_eq!(
        stt_calls.len(),
        closed.len(),
        "el reconocedor debe recibir un segmento por cada segment.closed"
    );
    let ok_slots: Vec<usize> = (0..closed.len())
        .filter(|k| !failed.contains(&closed[*k].0))
        .collect();
    assert_eq!(
        ok_slots.len(),
        confirmed.len(),
        "cada segmento sin incidencia de transcripción confirma un texto"
    );
    let mut confirmed_for: Vec<Option<String>> = vec![None; closed.len()];
    for (slot, text) in ok_slots.iter().zip(&confirmed) {
        confirmed_for[*slot] = Some(text.clone());
    }

    // Corte forzado del segmento k: su sucesor recibió audio de contexto de más.
    let mut forced = vec![false; closed.len()];
    for k in 0..closed.len().saturating_sub(1) {
        let own_samples = (closed[k + 1].2 - closed[k + 1].1) / 3;
        forced[k] = stt_calls[k + 1].samples as u64 > own_samples;
    }

    // ── Por segmento: palabras del origen en su rango, alineación y errores ──
    let mut segments: Vec<DiagSegment> = Vec::new();
    for k in 0..closed.len() {
        let (seg_id, start_sample, end_sample) = closed[k];
        let start_s = start_sample as f64 / f64::from(NATIVE_RATE_U32);
        let end_s = end_sample as f64 / f64::from(NATIVE_RATE_U32);
        let ref_words: Vec<String> = (0..source_words.len())
            .filter(|i| {
                let mid = (ref_times[*i].0 + ref_times[*i].1) / 2.0;
                mid >= start_s && mid < end_s
            })
            .map(|i| source_words[i].clone())
            .collect();
        let confirmed_text = confirmed_for[k].clone();
        let (head_errors, tail_errors, middle_errors, missing) = match &confirmed_text {
            Some(text) => {
                let conf_words = words_of(text);
                let ops = align_ops(&ref_words, &conf_words);
                let mut head = 0;
                let mut tail = 0;
                let mut middle = 0;
                let mut missing = Vec::new();
                let mut ref_seen = 0usize;
                for op in &ops {
                    let position = op.reference.unwrap_or(ref_seen);
                    if op.reference.is_some() {
                        ref_seen += 1;
                    }
                    if match_op(&ref_words, &conf_words, op) {
                        continue;
                    }
                    match zone_of(position, ref_words.len()) {
                        0 => head += 1,
                        1 => middle += 1,
                        _ => tail += 1,
                    }
                    if let (Some(i), None) = (op.reference, op.hypothesis) {
                        missing.push(ref_words[i].clone());
                    }
                }
                (head, tail, middle, missing)
            }
            None => (0, 0, 0, Vec::new()),
        };
        segments.push(DiagSegment {
            id: seg_id,
            start_s,
            end_s,
            forced_cut: forced[k],
            cut_in_speech: is_speech_at(&probabilities, end_sample / 3),
            confirmed: confirmed_text,
            ref_words,
            missing,
            head_errors,
            tail_errors,
            middle_errors,
        });
    }

    // ── Tabla agregada por zona ──
    let mut zone_words = [0usize; 3];
    let mut zone_errors = [0usize; 3];
    for segment in &segments {
        let len = segment.ref_words.len();
        let head = len.min(3);
        let tail = if len > 6 {
            3
        } else {
            len.saturating_sub(3).min(len)
        };
        zone_words[0] += head;
        zone_words[2] += tail;
        zone_words[1] += len.saturating_sub(head + tail);
        zone_errors[0] += segment.head_errors;
        zone_errors[1] += segment.middle_errors;
        zone_errors[2] += segment.tail_errors;
    }
    let placed: usize = zone_words.iter().sum();
    println!("\n=== Errores por zona del segmento ===");
    println!(
        "Palabras del origen: {} en total, {placed} asignadas a algún segmento",
        source_words.len()
    );
    // El reconocedor se llama una vez por segmento, con audio solapado tras un
    // corte forzado: la suma de sus palabras es mayor que el texto confirmado,
    // que ya viene unido y sin la repetición del solape.
    let stt_words: usize = stt_calls
        .iter()
        .map(|call| words_of(&call.text).len())
        .sum();
    let confirmed_words: usize = confirmed.iter().map(|text| words_of(text).len()).sum();
    println!(
        "Palabras transcritas por segmento (suma con solape): {stt_words}; confirmadas tras el empalme: {confirmed_words}"
    );
    println!("| Zona | Palabras | % del colocado | Errores | Tasa de error |");
    println!("|---|---:|---:|---:|---:|");
    for (index, name) in ["Cabeza (3 primeras)", "Medio", "Cola (3 últimas)"]
        .iter()
        .enumerate()
    {
        println!(
            "| {name} | {} | {:.1} % | {} | {:.1} % |",
            zone_words[index],
            100.0 * zone_words[index] as f64 / placed as f64,
            zone_errors[index],
            100.0 * zone_errors[index] as f64 / zone_words[index] as f64,
        );
    }

    // ── Tabla por segmento ──
    println!("\n=== Detalle por segmento ===");
    println!(
        "| Id | Rango (s) | Corte | Origen | Confirmadas | Err. cab. | Err. cola | Err. medio | Perdidas |"
    );
    println!("|---:|---|---:|---:|---:|---:|---:|---:|---|");
    for segment in &segments {
        let confirmed_count = segment.confirmed.as_ref().map_or(0, |t| words_of(t).len());
        println!(
            "| {} | {:.2}–{:.2} | {} | {} | {} | {} | {} | {} | {} |",
            segment.id,
            segment.start_s,
            segment.end_s,
            if segment.forced_cut {
                if segment.cut_in_speech {
                    "forzado/habla"
                } else {
                    "forzado/silencio"
                }
            } else {
                "silencio"
            },
            segment.ref_words.len(),
            confirmed_count,
            segment.head_errors,
            segment.tail_errors,
            segment.middle_errors,
            segment.missing.join(" "),
        );
    }

    // ── 20 ejemplos de borde con pérdida ──
    println!("\n=== 20 bordes con pérdida ===");
    let mut shown = 0;
    for k in 0..segments.len().saturating_sub(1) {
        if shown >= 20 || !forced[k] {
            continue;
        }
        let prev = &segments[k];
        let next = &segments[k + 1];
        let loss = prev.tail_errors + next.head_errors;
        if loss == 0 {
            continue;
        }
        shown += 1;
        let prev_conf: Vec<String> = prev.confirmed.as_deref().map(words_of).unwrap_or_default();
        let next_conf: Vec<String> = next.confirmed.as_deref().map(words_of).unwrap_or_default();
        let tail10: Vec<&str> = prev_conf
            .iter()
            .rev()
            .take(10)
            .rev()
            .map(String::as_str)
            .collect();
        let head12: Vec<&str> = next_conf.iter().take(12).map(String::as_str).collect();
        let frontier_src = |segment: &DiagSegment, take_tail: bool| -> Vec<String> {
            let words = &segment.ref_words;
            let slice: &[String] = if take_tail {
                &words[words.len().saturating_sub(4)..]
            } else {
                &words[..words.len().min(4)]
            };
            slice
                .iter()
                .map(|w| {
                    if segment.missing.iter().any(|m| m == w) {
                        format!("«{w}*FALTA*»")
                    } else {
                        w.clone()
                    }
                })
                .collect()
        };
        println!(
            "\n--- Borde S{} (fin {:.2} s, {}) → S{} (inicio {:.2} s) ---",
            prev.id,
            prev.end_s,
            if prev.cut_in_speech {
                "habla"
            } else {
                "silencio"
            },
            next.id,
            next.start_s
        );
        println!("  anterior, últimas 10: {}", tail10.join(" "));
        println!("  siguiente, primeras 12: {}", head12.join(" "));
        println!(
            "  origen en la frontera: {} | {}",
            frontier_src(prev, true).join(" "),
            frontier_src(next, false).join(" ")
        );
    }
    println!("\nBordes con pérdida mostrados: {shown}");

    // ── Verificación cruzada: palabras afectadas junto a un borde forzado ──
    let mut hypothesis: Vec<String> = Vec::new();
    let mut boundaries: Vec<usize> = Vec::new();
    let mut previous: Option<usize> = None;
    for k in 0..segments.len() {
        let Some(text) = &confirmed_for[k] else {
            continue;
        };
        if let Some(prev) = previous {
            if forced[prev..k].iter().any(|f| *f) {
                boundaries.push(hypothesis.len());
            }
        }
        hypothesis.extend(words_of(text));
        previous = Some(k);
    }
    let ops = align_ops(&source_words, &hypothesis);
    let affected = ops
        .iter()
        .filter(|op| {
            !match_op(&source_words, &hypothesis, op)
                && boundaries.iter().any(|b| distance_to_boundary(op, *b) <= 3)
        })
        .count();
    println!("\n=== Verificación cruzada ===");
    println!(
        "Palabras afectadas junto a un borde de corte forzado (≤3 palabras): {affected} sobre {} del origen ({:.2} %)",
        source_words.len(),
        100.0 * affected as f64 / source_words.len() as f64
    );
    println!();
}

// ─── Prueba D: contabilidad de la costura ───────────────────────────

/// Segmento cerrado en el registro: id y posiciones nativas de inicio y fin.
type ClosedRecord = (u32, u64, u64);

/// Registro de una unión (empalme) del pipeline entre un segmento con corte
/// forzado y el que lo continúa.
struct SeamRecord {
    prev_id: u32,
    prev_words: usize,
    new_words: usize,
    matched: usize,
    kept: usize,
    discarded: Vec<String>,
}

/// Texto confirmado de unas palabras, o `None` si queda vacío (la incidencia
/// `empty_transcript` que el pipeline omite).
fn confirm_text(words: &[Word]) -> Option<String> {
    let text = words
        .iter()
        .map(|w| w.text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    (!text.trim().is_empty()).then_some(text)
}

/// Réplica fuera de línea del empalme del pipeline: retiene el segmento con
/// corte forzado y lo une cuando llega el siguiente; `flush` al final. Devuelve
/// el texto confirmado de cada segmento y el registro de cada unión.
fn replay_merge(
    entries: &[(u32, String)],
    forced: &[bool],
) -> (Vec<Option<String>>, Vec<SeamRecord>) {
    let mut held: Option<(u32, usize, Vec<Word>)> = None;
    let mut confirmed: Vec<Option<String>> = vec![None; entries.len()];
    let mut seams: Vec<SeamRecord> = Vec::new();
    for (index, (id, text)) in entries.iter().enumerate() {
        let mut words: Vec<Word> = text.split_whitespace().map(Word::plain).collect();
        if let Some((held_id, held_index, held_words)) = held.take() {
            let merged = merge_window_text(&held_words, &words);
            let mut joined = merged.words;
            let rest = joined.split_off(merged.kept_accumulated);
            seams.push(SeamRecord {
                prev_id: held_id,
                prev_words: held_words.len(),
                new_words: words.len(),
                matched: merged.matched_words,
                kept: merged.kept_accumulated,
                discarded: held_words[merged.kept_accumulated..]
                    .iter()
                    .map(|w| w.text.clone())
                    .collect(),
            });
            confirmed[held_index] = confirm_text(&joined);
            words = rest;
        }
        if forced[index] {
            held = Some((*id, index, words));
        } else {
            confirmed[index] = confirm_text(&words);
        }
    }
    if let Some((_, index, words)) = held.take() {
        confirmed[index] = confirm_text(&words);
    }
    (confirmed, seams)
}

/// Palabras del origen afectadas junto a un borde de corte forzado (≤3
/// palabras), igual que la puerta.
fn boundary_affected(source: &[String], confirmed: &[Option<String>], forced: &[bool]) -> usize {
    let mut hypothesis: Vec<String> = Vec::new();
    let mut boundaries: Vec<usize> = Vec::new();
    let mut previous: Option<usize> = None;
    for (k, text) in confirmed.iter().enumerate() {
        let Some(text) = text else { continue };
        if let Some(prev) = previous {
            if forced[prev..k].iter().any(|f| *f) {
                boundaries.push(hypothesis.len());
            }
        }
        hypothesis.extend(words_of(text));
        previous = Some(k);
    }
    let ops = align_ops(source, &hypothesis);
    ops.iter()
        .filter(|op| {
            !match_op(source, &hypothesis, op)
                && boundaries.iter().any(|b| distance_to_boundary(op, *b) <= 3)
        })
        .count()
}

/// Resultado de una corrida fuera de línea del segmentador y del empalme.
struct RunStats {
    segments: usize,
    forced: usize,
    confirmed_words: usize,
    wer: f64,
    boundary_losses: usize,
}

/// Corre segmentador + reconocedor + empalme fuera de línea, sin sintetizar.
fn off_line_run(
    stt: &dyn SttEngine,
    pcm16: &[i16],
    probabilities: &[f32],
    params: SegmenterParams,
    source: &[String],
) -> RunStats {
    let mut segmenter = AudioSegmenter::new(params, VAD_WINDOW, OutputMode::En);
    let mut closed: Vec<ClosedSegment> = Vec::new();
    for (index, probability) in probabilities.iter().enumerate() {
        if let Some(segment) = segmenter.push_window(*probability, (index * VAD_WINDOW) as u64) {
            closed.push(segment);
        }
    }
    if let Some(segment) = segmenter.finish() {
        closed.push(segment);
    }
    let entries: Vec<(u32, String)> = closed
        .iter()
        .map(|segment| {
            let audio = &pcm16[segment.context_start as usize..segment.own_end as usize];
            (segment.id, stt.transcribe(audio).unwrap_or_default())
        })
        .collect();
    let forced: Vec<bool> = closed.iter().map(|s| s.forced_cut).collect();
    let (confirmed, _) = replay_merge(&entries, &forced);
    let confirmed_words: usize = confirmed
        .iter()
        .flatten()
        .map(|text| words_of(text).len())
        .sum();
    let hypothesis: Vec<String> = confirmed
        .iter()
        .flatten()
        .flat_map(|text| words_of(text))
        .collect();
    let ops = align_ops(source, &hypothesis);
    let errors = ops
        .iter()
        .filter(|op| !match_op(source, &hypothesis, op))
        .count();
    RunStats {
        segments: closed.len(),
        forced: forced.iter().filter(|f| **f).count(),
        confirmed_words,
        wer: errors as f64 / source.len() as f64,
        boundary_losses: boundary_affected(source, &confirmed, &forced),
    }
}

/// Corre una sesión en vivo sobre `pcm48` sin ritmo real y devuelve los
/// segmentos cerrados, las llamadas al reconocedor y los textos confirmados.
fn live_session_capture(
    engines: &Arc<DaemonState>,
    pcm48: &[i16],
) -> (Vec<ClosedRecord>, Vec<SttCall>, Vec<String>) {
    let recorder = Arc::new(LossRecorder::default());
    let reference = engines
        .voice_store
        .resolve(&VoiceName::parse("default").expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia");
    let plain = engines.session_engines();
    let session_engines = SessionEngines {
        stt: Arc::new(RecordingStt {
            inner: plain.stt,
            recorder: recorder.clone(),
        }),
        es_to_en: Arc::new(RecordingTranslator {
            inner: plain.es_to_en,
            recorder: recorder.clone(),
        }),
        en_to_es: plain.en_to_es,
        synthesizer: plain.synthesizer,
    };
    let dir = tempfile::tempdir().expect("directorio de sesión");
    let store = SessionStore::at(dir.path().to_path_buf());
    let id = SessionId::parse("sesion-seam").expect("identificador");
    let writer = store
        .create(SessionMeta {
            id: id.clone(),
            input_language: "es".into(),
            voice: "default".into(),
            status: SessionStatus::Recording,
            sample_rate: NATIVE_RATE_U32,
            video_mime: "video/webm".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            versions: Vec::new(),
        })
        .expect("sesión en el almacén");
    let vad = Arc::new(
        avi_stt::SileroVadModel::new(
            ModelStore::new()
                .expect("raíz de modelos")
                .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
                .expect("falta el modelo de Silero: ejecuta setup")
                .join(avi_shared::paths::SILERO_VAD_MODEL_FILE),
        )
        .expect("modelo de Silero"),
    );
    let mut live = LiveSession::start(
        SessionConfig {
            input_language: InputLanguage::Es,
            voice: VoiceSelection {
                name: "default".to_string(),
                reference: Some((reference.path, reference.fingerprint)),
            },
            native_sample_rate: NATIVE_RATE_U32,
            initial_mode: OutputMode::En,
        },
        session_engines,
        vad,
        writer,
        Arc::new(NullSink),
    )
    .expect("la sesión arranca");
    for (index, block) in pcm48.chunks(NATIVE_BLOCK).enumerate() {
        live.push_audio(index as u32, (index * NATIVE_BLOCK) as u64, block)
            .expect("entrada de audio");
    }
    let end = live.stop().expect("fin de la sesión");
    let log = std::fs::read_to_string(store.session_dir(&id).join("events.jsonl"))
        .expect("registro de la sesión");
    let closed: Vec<(u32, u64, u64)> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("línea JSON"))
        .filter(|e| e["type"] == "segment.closed")
        .map(|e| {
            (
                e["segment_id"].as_u64().unwrap() as u32,
                e["start_sample"].as_u64().unwrap(),
                e["end_sample"].as_u64().unwrap(),
            )
        })
        .collect();
    let (stt_calls, confirmed) = recorder.take();
    println!(
        "Sesión por defecto: {} emitidos, {} omitidos, {} segmentos cerrados",
        end.emitted,
        end.omitted,
        closed.len()
    );
    (closed, stt_calls, confirmed)
}

/// Palabras del origen cuyo punto medio cae dentro de un rango en segundos.
fn words_in_range(
    source_words: &[String],
    ref_times: &[(f64, f64)],
    start_s: f64,
    end_s: f64,
) -> Vec<String> {
    (0..source_words.len())
        .filter(|i| {
            let mid = (ref_times[*i].0 + ref_times[*i].1) / 2.0;
            mid >= start_s && mid < end_s
        })
        .map(|i| source_words[i].clone())
        .collect()
}

/// Palabra insertada (repetida) y su posición 1-based en el texto confirmado.
fn duplication_point(ref_words: &[String], conf_words: &[String]) -> Option<(String, usize)> {
    let ops = align_ops(ref_words, conf_words);
    for op in &ops {
        if let (None, Some(j)) = (op.reference, op.hypothesis) {
            return Some((conf_words[j].clone(), j + 1));
        }
    }
    for (j, word) in conf_words.iter().enumerate() {
        if conf_words[..j].contains(word) {
            return Some((word.clone(), j + 1));
        }
    }
    None
}

/// Contabilidad de la costura: cobertura del audio, empalme, duplicaciones y
/// reproceso con otro ajuste del segmentador.
#[test]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
fn diag_seam_accounting() {
    // ── Audio, probabilidades y motores ──
    let pcm48 = corpus_es_48k();
    let samples48: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    let pcm16: Vec<f32> =
        avi_audio::resample_antialias(&samples48, NATIVE_RATE_U32, SAMPLE_RATE as u32)
            .expect("remuestreo a 16 kHz");
    let pcm16_i16: Vec<i16> = pcm16
        .iter()
        .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect();
    let probabilities = silero_probabilities(&pcm16);

    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );

    // ── Origen y marcas temporales por palabra ──
    let source = corpus()["es"].join(" ");
    let source_words = words_of(&source);
    let source_set: BTreeSet<String> = source_words.iter().cloned().collect();
    let full = {
        let stt_words = avi_stt::ParakeetEngine::new(
            ModelStore::new()
                .expect("raíz de modelos")
                .model_dir("parakeet-tdt-v3"),
        )
        .expect("motor Parakeet: ejecuta setup");
        stt_words
            .transcribe_with_words(&pcm16_i16)
            .expect("transcripción completa")
    };
    let ref_times = assign_timestamps(&source_words, &full.words);

    // ── Sesión por defecto ──
    let (closed, stt_calls, confirmed_captured) = live_session_capture(&engines, &pcm48);
    assert_eq!(
        stt_calls.len(),
        closed.len(),
        "el reconocedor debe recibir un segmento por cada segment.closed"
    );
    let mut forced = vec![false; closed.len()];
    for k in 0..closed.len().saturating_sub(1) {
        let own_samples = (closed[k + 1].2 - closed[k + 1].1) / 3;
        forced[k] = stt_calls[k + 1].samples as u64 > own_samples;
    }

    // ── 1. Cobertura del audio ──
    // Los intervalos propios salen de `segment.closed` (posiciones nativas
    // exactas): el audio que recibe el reconocedor incluye el solape de 1 s tras
    // un corte forzado, así que los acumulados de muestras no dan por sí solos
    // los límites propios. Se imprimen ambos para evidenciar el solape.
    let own: Vec<(u64, u64)> = closed.iter().map(|(_, s, e)| (s / 3, e / 3)).collect();
    let total_samples = pcm16_i16.len() as u64;
    let own_samples: u64 = own.iter().map(|(s, e)| e - s).sum();
    let stt_samples: u64 = stt_calls.iter().map(|c| c.samples as u64).sum();
    println!("\n=== 1. Cobertura del audio ===");
    println!(
        "Duración total: {:.2} s; suma de intervalos propios: {:.2} s ({:.2} %); \
         suma de muestras enviadas al reconocedor: {:.2} s (exceso por solape: {:.2} s)",
        total_samples as f64 / SAMPLE_RATE as f64,
        own_samples as f64 / SAMPLE_RATE as f64,
        100.0 * own_samples as f64 / total_samples as f64,
        stt_samples as f64 / SAMPLE_RATE as f64,
        (stt_samples - own_samples) as f64 / SAMPLE_RATE as f64,
    );

    let mut gaps: Vec<(u64, u64)> = Vec::new();
    let mut overlaps: Vec<(u64, u64)> = Vec::new();
    let mut cursor = 0u64;
    for (start, end) in &own {
        if *start > cursor {
            gaps.push((cursor, *start));
        } else if *start < cursor {
            overlaps.push((*start, cursor));
        }
        cursor = cursor.max(*end);
    }
    if cursor < total_samples {
        gaps.push((cursor, total_samples));
    }
    let uncovered: u64 = gaps.iter().map(|(s, e)| e - s).sum();
    println!(
        "Huecos: {}; solapes entre intervalos propios: {}; audio no cubierto: {:.2} s",
        gaps.len(),
        overlaps.len(),
        uncovered as f64 / SAMPLE_RATE as f64
    );
    println!("| Hueco | Inicio (s) | Fin (s) | Tamaño (ms) | Palabras del origen dentro |");
    println!("|---:|---:|---:|---:|---|");
    for (index, (start, end)) in gaps.iter().enumerate() {
        let start_s = *start as f64 / SAMPLE_RATE as f64;
        let end_s = *end as f64 / SAMPLE_RATE as f64;
        let in_gap = words_in_range(&source_words, &ref_times, start_s, end_s);
        println!(
            "| {} | {start_s:.2} | {end_s:.2} | {} | {} |",
            index + 1,
            (end - start) * 1000 / SAMPLE_RATE,
            in_gap.join(" "),
        );
    }
    if !overlaps.is_empty() {
        println!("\nSolapes entre intervalos propios:");
        for (start, end) in &overlaps {
            println!(
                "  {:.2}–{:.2} s ({} ms)",
                *start as f64 / SAMPLE_RATE as f64,
                *end as f64 / SAMPLE_RATE as f64,
                (end - start) * 1000 / SAMPLE_RATE
            );
        }
    }
    let gap_words: usize = gaps
        .iter()
        .map(|(s, e)| {
            words_in_range(
                &source_words,
                &ref_times,
                *s as f64 / SAMPLE_RATE as f64,
                *e as f64 / SAMPLE_RATE as f64,
            )
            .len()
        })
        .sum();
    println!("Palabras del origen dentro de algún hueco: {gap_words}");

    // ── 2. Contabilidad del empalme ──
    let entries: Vec<(u32, String)> = closed
        .iter()
        .zip(&stt_calls)
        .map(|((id, _, _), call)| (*id, call.text.clone()))
        .collect();
    let (confirmed, seams) = replay_merge(&entries, &forced);
    let captured_words: usize = confirmed_captured
        .iter()
        .map(|text| words_of(text).len())
        .sum();
    let replica_words: usize = confirmed
        .iter()
        .flatten()
        .map(|text| words_of(text).len())
        .sum();
    println!("\n=== 2. Contabilidad del empalme ===");
    println!(
        "Palabras confirmadas capturadas: {captured_words}; réplica fuera de línea: {replica_words}"
    );
    println!(
        "| Anterior | Palabras ant. | Palabras nuevas | Bloque coincidente | kept_accumulated | Descartadas | Palabras descartadas |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---|");
    for seam in &seams {
        println!(
            "| S{} | {} | {} | {} | {} | {} | {} |",
            seam.prev_id,
            seam.prev_words,
            seam.new_words,
            seam.matched,
            seam.kept,
            seam.discarded.len(),
            seam.discarded.join(" "),
        );
    }
    let discarded_total: usize = seams.iter().map(|s| s.discarded.len()).sum();
    let discarded_real: usize = seams
        .iter()
        .flat_map(|s| &s.discarded)
        .filter(|word| source_set.contains(&normalize_text(word)))
        .count();
    println!(
        "Uniones: {}; palabras descartadas por el empalme: {discarded_total}; de ellas reales del origen: {discarded_real}",
        seams.len()
    );

    // ── 3. Duplicaciones ──
    let mut duplications: Vec<(u32, String, usize, usize, usize)> = Vec::new();
    for (index, (id, start_sample, end_sample)) in closed.iter().enumerate() {
        let Some(text) = &confirmed[index] else {
            continue;
        };
        let conf_words = words_of(text);
        let ref_words = words_in_range(
            &source_words,
            &ref_times,
            *start_sample as f64 / f64::from(NATIVE_RATE_U32),
            *end_sample as f64 / f64::from(NATIVE_RATE_U32),
        );
        if conf_words.len() > ref_words.len() {
            let point =
                duplication_point(&ref_words, &conf_words).unwrap_or_else(|| ("?".to_string(), 0));
            duplications.push((*id, point.0, point.1, ref_words.len(), conf_words.len()));
        }
    }
    println!("\n=== 3. Duplicaciones ===");
    println!(
        "Segmentos con más palabras confirmadas que del origen: {} (de {} segmentos)",
        duplications.len(),
        closed.len()
    );
    println!("| Id | Palabra repetida | Posición | Origen | Confirmadas |");
    println!("|---:|---|---:|---:|---:|");
    for (id, word, position, ref_len, conf_len) in duplications.iter().take(10) {
        println!("| S{id} | {word} | {position} | {ref_len} | {conf_len} |");
    }

    // ── 4. Reproceso fuera de línea con otro ajuste ──
    let stt_offline = engines.session_engines().stt;
    let default_params = SegmenterParams::default();
    let variant_params = SegmenterParams {
        close_silence_samples: 300 * SAMPLE_RATE / 1_000,
        max_segment_samples: 12_000 * SAMPLE_RATE / 1_000,
        ..SegmenterParams::default()
    };
    let default_run = off_line_run(
        stt_offline.as_ref(),
        &pcm16_i16,
        &probabilities,
        default_params,
        &source_words,
    );
    let variant_run = off_line_run(
        stt_offline.as_ref(),
        &pcm16_i16,
        &probabilities,
        variant_params,
        &source_words,
    );
    println!("\n=== 4. Reproceso con otro ajuste ===");
    println!(
        "| Ajuste | Cierre / máx (ms) | Segmentos | Cortes forzados | Palabras confirmadas | WER global | Pérdidas junto a un borde |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|");
    for (label, close, max, run) in [
        ("por defecto", 400, 5_000, &default_run),
        ("cierre 300, máx 12000", 300, 12_000, &variant_run),
    ] {
        println!(
            "| {label} | {close} / {max} | {} | {} | {} | {:.2} % | {} |",
            run.segments,
            run.forced,
            run.confirmed_words,
            run.wer * 100.0,
            run.boundary_losses,
        );
    }
    println!();
}

// ─── Prueba E: voz real ─────────────────────────────────────────────

/// Fila de la tabla de pausas: umbral ms, tramos ≥ umbral, mediana y máxima ms.
type PauseRow = (u64, usize, f64, f64);
/// Ejemplo de borde con pérdida: posición en la hipótesis, palabras ausentes y
/// contexto de la referencia.
type LossExample = (usize, Vec<String>, String);

/// Estructura de pausas de una señal, para comparar sintético y real.
struct PauseStructure {
    total_s: f64,
    speech_pct: f64,
    silence_s: f64,
    rows: Vec<PauseRow>,
    /// (duración ms, inicio s) de las pausas, de mayor a menor.
    longest: Vec<(f64, f64)>,
}

/// Clasifica el audio en tramos de habla y no habla y resume sus pausas.
fn pause_structure(probabilities: &[f32]) -> PauseStructure {
    let runs = runs(probabilities);
    let total = (probabilities.len() * VAD_WINDOW) as f64;
    let speech: f64 = runs
        .iter()
        .filter(|run| run.speech)
        .map(|run| (run.end_sample - run.start_sample) as f64)
        .sum();
    let silences: Vec<f64> = runs
        .iter()
        .filter(|run| !run.speech)
        .map(|run| run.duration_ms())
        .collect();
    let mut longest: Vec<(f64, f64)> = runs
        .iter()
        .filter(|run| !run.speech)
        .map(|run| {
            (
                run.duration_ms(),
                run.start_sample as f64 / SAMPLE_RATE as f64,
            )
        })
        .collect();
    longest.sort_by(|a, b| b.0.total_cmp(&a.0));
    let rows = [100u64, 150, 200, 250, 300, 350, 400, 500, 600, 800]
        .iter()
        .map(|threshold| {
            let over: Vec<f64> = silences
                .iter()
                .copied()
                .filter(|duration| *duration >= *threshold as f64)
                .collect();
            let median = if over.is_empty() {
                f64::NAN
            } else {
                median(&over)
            };
            (
                *threshold,
                over.len(),
                median,
                over.iter().copied().fold(f64::NAN, f64::max),
            )
        })
        .collect();
    PauseStructure {
        total_s: total / SAMPLE_RATE as f64,
        speech_pct: 100.0 * speech / total,
        silence_s: (total - speech) / SAMPLE_RATE as f64,
        rows,
        longest,
    }
}

/// Probabilidades por ventana de un PCM a 48 kHz mono.
fn probabilities_for(pcm48: &[i16]) -> Vec<f32> {
    let samples: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    let pcm16: Vec<f32> =
        avi_audio::resample_antialias(&samples, NATIVE_RATE_U32, SAMPLE_RATE as u32)
            .expect("remuestreo a 16 kHz");
    silero_probabilities(&pcm16)
}

/// PCM `i16` a 16 kHz de un PCM a 48 kHz mono.
fn to_16k_i16(pcm48: &[i16]) -> Vec<i16> {
    let samples: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    avi_audio::resample_antialias(&samples, NATIVE_RATE_U32, SAMPLE_RATE as u32)
        .expect("remuestreo a 16 kHz")
        .iter()
        .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

/// Pérdida de una corrida frente a la referencia de una pieza.
struct LossReport {
    wer: f64,
    /// Palabras de la referencia que faltan en la reconstrucción.
    missing: usize,
    /// De las anteriores, las que caen a ≤3 palabras de un borde de corte forzado.
    missing_near: usize,
    /// Un ejemplo por borde con pérdida.
    examples: Vec<LossExample>,
}

/// Alinea la referencia (texto de una pieza) contra el texto reconstruido por
/// segmentos y mide las palabras ausentes, sobre todo junto a un borde forzado.
fn reference_losses(
    reference: &[String],
    confirmed: &[Option<String>],
    forced: &[bool],
) -> LossReport {
    let mut hypothesis: Vec<String> = Vec::new();
    let mut boundaries: Vec<usize> = Vec::new();
    let mut previous: Option<usize> = None;
    for (k, text) in confirmed.iter().enumerate() {
        let Some(text) = text else { continue };
        if let Some(prev) = previous {
            if forced[prev..k].iter().any(|f| *f) {
                boundaries.push(hypothesis.len());
            }
        }
        hypothesis.extend(words_of(text));
        previous = Some(k);
    }
    let ops = align_ops(reference, &hypothesis);
    let errors = ops
        .iter()
        .filter(|op| !match_op(reference, &hypothesis, op))
        .count();
    let mut missing = 0;
    let mut missing_near = 0;
    let mut grouped: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for op in &ops {
        if let (Some(i), None) = (op.reference, op.hypothesis) {
            missing += 1;
            if let Some(boundary) = boundaries
                .iter()
                .min_by_key(|b| distance_to_boundary(op, **b))
            {
                if distance_to_boundary(op, *boundary) <= 3 {
                    missing_near += 1;
                    grouped.entry(*boundary).or_default().push(i);
                }
            }
        }
    }
    let examples = grouped
        .iter()
        .take(15)
        .map(|(boundary, indices)| {
            let first = indices.iter().min().copied().unwrap_or(0);
            let last = indices.iter().max().copied().unwrap_or(0);
            let context =
                reference[first.saturating_sub(4)..(last + 4).min(reference.len())].join(" ");
            (
                *boundary,
                indices.iter().map(|i| reference[*i].clone()).collect(),
                context,
            )
        })
        .collect();
    LossReport {
        wer: errors as f64 / reference.len() as f64,
        missing,
        missing_near,
        examples,
    }
}

/// Segmentador + reconocedor + empalme fuera de línea, devolviendo los
/// segmentos cerrados y el texto confirmado de cada uno.
fn off_line_segments(
    stt: &dyn SttEngine,
    pcm16: &[i16],
    probabilities: &[f32],
    params: SegmenterParams,
) -> (Vec<ClosedSegment>, Vec<Option<String>>) {
    let mut segmenter = AudioSegmenter::new(params, VAD_WINDOW, OutputMode::En);
    let mut closed: Vec<ClosedSegment> = Vec::new();
    for (index, probability) in probabilities.iter().enumerate() {
        if let Some(segment) = segmenter.push_window(*probability, (index * VAD_WINDOW) as u64) {
            closed.push(segment);
        }
    }
    if let Some(segment) = segmenter.finish() {
        closed.push(segment);
    }
    let entries: Vec<(u32, String)> = closed
        .iter()
        .map(|segment| {
            let audio = &pcm16[segment.context_start as usize..segment.own_end as usize];
            (segment.id, stt.transcribe(audio).unwrap_or_default())
        })
        .collect();
    let forced: Vec<bool> = closed.iter().map(|s| s.forced_cut).collect();
    let (confirmed, _) = replay_merge(&entries, &forced);
    (closed, confirmed)
}

/// Confirmación con voz real: estructura de pausas y pérdida de costura contra
/// la transcripción de una pieza.
#[test]
#[ignore = "requiere AVI_GATE_REAL_AUDIO, los modelos de setup (Silero incluido) y el equipo limpio"]
fn diag_real_voice() {
    let path = std::env::var_os("AVI_GATE_REAL_AUDIO")
        .expect("AVI_GATE_REAL_AUDIO debe apuntar al WAV de la lectura");
    let pcm48 = avi_audio::load_wav_48k_mono_pcm(&path).expect("WAV de la lectura");
    let pcm16_i16 = to_16k_i16(&pcm48);
    let real_probs = probabilities_for(&pcm48);
    let synthetic_probs = probabilities_for(&corpus_es_48k());

    // ── 1. Estructura de pausas: sintético frente a real ──
    let synth = pause_structure(&synthetic_probs);
    let real = pause_structure(&real_probs);
    println!("\n=== 1. Estructura de pausas (sintético vs real) ===");
    println!(
        "Sintético: {:.2} s, habla {:.1} %, no habla {:.2} s",
        synth.total_s, synth.speech_pct, synth.silence_s
    );
    println!(
        "Real: {:.2} s, habla {:.1} %, no habla {:.2} s",
        real.total_s, real.speech_pct, real.silence_s
    );
    println!(
        "| Umbral (ms) | Sintético: tramos ≥ | Real: tramos ≥ | Sintético: mediana (ms) | Real: mediana (ms) | Sintético: máx (ms) | Real: máx (ms) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|");
    for (row, real_row) in synth.rows.iter().zip(&real.rows) {
        println!(
            "| {} | {} | {} | {:.0} | {:.0} | {:.0} | {:.0} |",
            row.0, row.1, real_row.1, row.2, real_row.2, row.3, real_row.3,
        );
    }
    println!("\n20 pausas más largas:");
    println!("| # | Sintético (ms / inicio s) | Real (ms / inicio s) |");
    println!("|---:|---|---|");
    for index in 0..20 {
        let format = |pause: Option<&(f64, f64)>| {
            pause.map_or("-".to_string(), |(d, s)| format!("{d:.0} / {s:.2}"))
        };
        println!(
            "| {} | {} | {} |",
            index + 1,
            format(synth.longest.get(index)),
            format(real.longest.get(index))
        );
    }

    // ── Motores y referencia de una pieza ──
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );
    let stt = engines.session_engines().stt;
    let reference_text = stt
        .transcribe(&pcm16_i16)
        .expect("transcripción de una pieza");
    let reference = words_of(&reference_text);
    println!(
        "\nReferencia de una pieza: {} palabras ({:.2} s de audio)",
        reference.len(),
        pcm16_i16.len() as f64 / SAMPLE_RATE as f64
    );

    // ── 2. Sesión por defecto contra la referencia ──
    let (closed_live, stt_calls, _) = live_session_capture(&engines, &pcm48);
    assert_eq!(stt_calls.len(), closed_live.len());
    let mut forced_live = vec![false; closed_live.len()];
    for k in 0..closed_live.len().saturating_sub(1) {
        let own_samples = (closed_live[k + 1].2 - closed_live[k + 1].1) / 3;
        forced_live[k] = stt_calls[k + 1].samples as u64 > own_samples;
    }
    let entries: Vec<(u32, String)> = closed_live
        .iter()
        .zip(&stt_calls)
        .map(|((id, _, _), call)| (*id, call.text.clone()))
        .collect();
    let (confirmed_live, _) = replay_merge(&entries, &forced_live);
    let live_report = reference_losses(&reference, &confirmed_live, &forced_live);
    println!("\n=== 2. Sesión por defecto contra la referencia ===");
    println!(
        "WER global: {:.2} %; palabras de la referencia ausentes: {}; de ellas junto a un borde: {}",
        live_report.wer * 100.0,
        live_report.missing,
        live_report.missing_near
    );
    println!("\n15 bordes con palabras ausentes:");
    for (position, words, context) in &live_report.examples {
        println!("--- Borde (posición {position} de la hipótesis) ---");
        println!("  referencia alrededor: {context}");
        println!("  faltan: {}", words.join(" "));
    }

    // ── 3-4. Calibración propuesta: cierre 300, máximo 12000 ──
    let variant_params = SegmenterParams {
        close_silence_samples: 300 * SAMPLE_RATE / 1_000,
        max_segment_samples: 12_000 * SAMPLE_RATE / 1_000,
        ..SegmenterParams::default()
    };
    let (closed_variant, confirmed_variant) =
        off_line_segments(stt.as_ref(), &pcm16_i16, &real_probs, variant_params);
    let forced_variant: Vec<bool> = closed_variant.iter().map(|s| s.forced_cut).collect();
    let variant_report = reference_losses(&reference, &confirmed_variant, &forced_variant);

    let mid_word_live = (0..closed_live.len())
        .filter(|k| forced_live[*k] && is_speech_at(&real_probs, closed_live[*k].2 / 3))
        .count();
    let forced_live_total = forced_live.iter().filter(|f| **f).count();
    let mid_word_variant = closed_variant
        .iter()
        .filter(|s| s.forced_cut && is_speech_at(&real_probs, s.own_end))
        .count();
    let forced_variant_total = forced_variant.iter().filter(|f| **f).count();

    println!("\n=== 3-4. Comparación de calibraciones ===");
    println!(
        "| Ajuste | Cierre / máx (ms) | Segmentos | Cortes forzados | Forzados en mitad de palabra | WER vs referencia | Ausentes | Ausentes junto a un borde |"
    );
    println!("|---|---|---:|---:|---:|---:|---:|---:|");
    println!(
        "| por defecto | 400 / 5000 | {} | {forced_live_total} | {mid_word_live} | {:.2} % | {} | {} |",
        closed_live.len(),
        live_report.wer * 100.0,
        live_report.missing,
        live_report.missing_near,
    );
    println!(
        "| cierre 300, máx 12000 | 300 / 12000 | {} | {forced_variant_total} | {mid_word_variant} | {:.2} % | {} | {} |",
        closed_variant.len(),
        variant_report.wer * 100.0,
        variant_report.missing,
        variant_report.missing_near,
    );
    println!("\n15 bordes con palabras ausentes (calibración propuesta):");
    for (position, words, context) in &variant_report.examples {
        println!("--- Borde (posición {position} de la hipótesis) ---");
        println!("  referencia alrededor: {context}");
        println!("  faltan: {}", words.join(" "));
    }
    println!();
}

// ─── Prueba F: presupuesto de tiempo por etapa ──────────────────────

/// Frecuencia del audio que entrega el sintetizador.
const SYNTH_RATE: f64 = 24_000.0;

/// Tiempos medidos por motor, en segundos, en el orden de las llamadas.
#[derive(Default)]
struct StageTimes {
    stt: Mutex<Vec<f64>>,
    translate: Mutex<Vec<f64>>,
    synth: Mutex<Vec<f64>>,
    /// Muestras sintetizadas por llamada (a 24 kHz).
    synth_samples: Mutex<Vec<usize>>,
    /// `rate` y texto de cada llamada de síntesis, en el orden del recorrido:
    /// es lo que el control de tempo pidió para cada segmento.
    synth_requests: Mutex<Vec<(Option<f32>, String)>>,
}

struct TimedStt {
    inner: Arc<dyn SttEngine>,
    times: Arc<StageTimes>,
}

impl SttEngine for TimedStt {
    fn transcribe(&self, audio_pcm: &[i16]) -> anyhow::Result<String> {
        let started = Instant::now();
        let result = self.inner.transcribe(audio_pcm);
        self.times
            .stt
            .lock()
            .unwrap()
            .push(started.elapsed().as_secs_f64());
        result
    }
}

struct TimedTranslator {
    inner: Arc<dyn TranslationEngine>,
    times: Arc<StageTimes>,
}

impl TranslationEngine for TimedTranslator {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        let started = Instant::now();
        let result = self.inner.translate(text);
        self.times
            .translate
            .lock()
            .unwrap()
            .push(started.elapsed().as_secs_f64());
        result
    }
}

struct TimedSynth {
    inner: Arc<dyn SpeechSynthesizer>,
    times: Arc<StageTimes>,
}

impl SpeechSynthesizer for TimedSynth {
    fn synthesize_streaming(
        &self,
        request: &SynthesisRequest,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()> {
        let started = Instant::now();
        let samples = std::cell::Cell::new(0usize);
        let result = {
            let mut wrapped = |chunk: &[i16]| -> anyhow::Result<()> {
                samples.set(samples.get() + chunk.len());
                sink(chunk)
            };
            self.inner
                .synthesize_streaming(request, cancel, &mut wrapped, on_step)
        };
        self.times
            .synth
            .lock()
            .unwrap()
            .push(started.elapsed().as_secs_f64());
        self.times.synth_samples.lock().unwrap().push(samples.get());
        self.times
            .synth_requests
            .lock()
            .unwrap()
            .push((request.rate, request.text.clone()));
        result
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
}

/// Resultado de una corrida instrumentada.
struct StageRun {
    closed: Vec<ClosedRecord>,
    times: Arc<StageTimes>,
    wall_secs: f64,
}

/// Corre la sesión fuera de línea (sin ritmo real) con los motores envueltos
/// para medir el tiempo de cada etapa.
fn stage_run(
    engines: &Arc<DaemonState>,
    pcm48: &[i16],
    input_language: InputLanguage,
    mode: OutputMode,
    voice_name: &str,
) -> StageRun {
    let times = Arc::new(StageTimes::default());
    let reference = engines
        .voice_store
        .resolve(&VoiceName::parse(voice_name).expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz no tiene referencia");
    let plain = engines.session_engines();
    let session_engines = SessionEngines {
        stt: Arc::new(TimedStt {
            inner: plain.stt,
            times: times.clone(),
        }),
        es_to_en: Arc::new(TimedTranslator {
            inner: plain.es_to_en,
            times: times.clone(),
        }),
        en_to_es: Arc::new(TimedTranslator {
            inner: plain.en_to_es,
            times: times.clone(),
        }),
        synthesizer: Arc::new(TimedSynth {
            inner: plain.synthesizer,
            times: times.clone(),
        }),
    };
    let dir = tempfile::tempdir().expect("directorio de sesión");
    let store = SessionStore::at(dir.path().to_path_buf());
    let id = SessionId::parse("sesion-stage").expect("identificador");
    let language = match input_language {
        InputLanguage::Es => "es",
        InputLanguage::En => "en",
    };
    let writer = store
        .create(SessionMeta {
            id: id.clone(),
            input_language: language.into(),
            voice: voice_name.into(),
            status: SessionStatus::Recording,
            sample_rate: NATIVE_RATE_U32,
            video_mime: "video/webm".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            versions: Vec::new(),
        })
        .expect("sesión en el almacén");
    let vad = Arc::new(
        avi_stt::SileroVadModel::new(
            ModelStore::new()
                .expect("raíz de modelos")
                .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
                .expect("falta el modelo de Silero: ejecuta setup")
                .join(avi_shared::paths::SILERO_VAD_MODEL_FILE),
        )
        .expect("modelo de Silero"),
    );
    let mut live = LiveSession::start(
        SessionConfig {
            input_language,
            voice: VoiceSelection {
                name: voice_name.to_string(),
                reference: Some((reference.path, reference.fingerprint)),
            },
            native_sample_rate: NATIVE_RATE_U32,
            initial_mode: mode,
        },
        session_engines,
        vad,
        writer,
        Arc::new(NullSink),
    )
    .expect("la sesión arranca");
    let started = Instant::now();
    for (index, block) in pcm48.chunks(NATIVE_BLOCK).enumerate() {
        live.push_audio(index as u32, (index * NATIVE_BLOCK) as u64, block)
            .expect("entrada de audio");
    }
    live.stop().expect("fin de la sesión");
    let wall_secs = started.elapsed().as_secs_f64();
    let log = std::fs::read_to_string(store.session_dir(&id).join("events.jsonl"))
        .expect("registro de la sesión");
    let closed: Vec<ClosedRecord> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("línea JSON"))
        .filter(|e| e["type"] == "segment.closed")
        .map(|e| {
            (
                e["segment_id"].as_u64().unwrap() as u32,
                e["start_sample"].as_u64().unwrap(),
                e["end_sample"].as_u64().unwrap(),
            )
        })
        .collect();
    StageRun {
        closed,
        times,
        wall_secs,
    }
}

/// Calienta el sintetizador residente para que el coste fijo medido no incluya
/// la carga inicial del motor.
fn warm_synthesis(engines: &Arc<DaemonState>, language: &str, voice_name: &str) {
    let reference = engines
        .voice_store
        .resolve(&VoiceName::parse(voice_name).expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz no tiene referencia");
    let request = SynthesisRequest {
        text: "hola".to_string(),
        voice: VoiceSelection {
            name: voice_name.to_string(),
            reference: Some((reference.path, reference.fingerprint)),
        },
        language: language.to_string(),
        temperature: None,
        seed: Some(CORPUS_SEED),
        rate: None,
    };
    SpeechSynthesizer::synthesize_streaming(
        &engines.tts_engine,
        &request,
        &AtomicBool::new(false),
        &mut |_| Ok(()),
        &mut |_| {},
    )
    .expect("calentamiento de la síntesis");
}

/// Una fila del presupuesto por segmento, en segundos.
struct StageRow {
    id: u32,
    own_s: f64,
    stt_s: f64,
    translate_s: f64,
    synth_s: f64,
    synth_audio_s: f64,
    /// `rate` que el control de tempo pidió para este segmento y su texto
    /// traducido, si la llamada llegó a este envoltorio.
    rate: Option<f32>,
    text: String,
}

fn stage_rows(run: &StageRun) -> Vec<StageRow> {
    let stt = run.times.stt.lock().unwrap().clone();
    let translate = run.times.translate.lock().unwrap().clone();
    let synth = run.times.synth.lock().unwrap().clone();
    let samples = run.times.synth_samples.lock().unwrap().clone();
    let requests = run.times.synth_requests.lock().unwrap().clone();
    let count = run.closed.len().min(stt.len());
    (0..count)
        .map(|k| {
            let (rate, text) = requests.get(k).cloned().unwrap_or((None, String::new()));
            StageRow {
                id: run.closed[k].0,
                own_s: (run.closed[k].2 - run.closed[k].1) as f64 / f64::from(NATIVE_RATE_U32),
                stt_s: stt[k],
                translate_s: translate.get(k).copied().unwrap_or(f64::NAN),
                synth_s: synth.get(k).copied().unwrap_or(f64::NAN),
                synth_audio_s: samples.get(k).map_or(f64::NAN, |s| *s as f64 / SYNTH_RATE),
                rate,
                text,
            }
        })
        .collect()
}

fn percentile(values: &[f64], fraction: f64) -> f64 {
    if values.is_empty() {
        return f64::NAN;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = ((fraction * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

/// (mediana, p95, máximo).
fn stat(values: &[f64]) -> (f64, f64, f64) {
    if values.is_empty() {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    (
        median(values),
        percentile(values, 0.95),
        values.iter().copied().fold(f64::NAN, f64::max),
    )
}

/// Ajuste lineal por mínimos cuadrados: `y = a + b·x`.
fn linear_fit(x: &[f64], y: &[f64]) -> (f64, f64) {
    let n = x.len() as f64;
    if n < 2.0 {
        return (f64::NAN, f64::NAN);
    }
    let sx: f64 = x.iter().sum();
    let sy: f64 = y.iter().sum();
    let sxx: f64 = x.iter().map(|v| v * v).sum();
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| a * b).sum();
    let denom = n * sxx - sx * sx;
    let b = if denom.abs() < f64::EPSILON {
        0.0
    } else {
        (n * sxy - sx * sy) / denom
    };
    let a = (sy - b * sx) / n;
    (a, b)
}

fn print_stage_summary(rows: &[StageRow]) {
    println!("| Columna | Mediana (s) | p95 (s) | Máx (s) |");
    println!("|---|---:|---:|---:|");
    let columns: [(&str, Vec<f64>); 5] = [
        ("Audio propio", rows.iter().map(|r| r.own_s).collect()),
        ("Transcripción", rows.iter().map(|r| r.stt_s).collect()),
        ("Traducción", rows.iter().map(|r| r.translate_s).collect()),
        ("Síntesis", rows.iter().map(|r| r.synth_s).collect()),
        (
            "Audio sintetizado",
            rows.iter().map(|r| r.synth_audio_s).collect(),
        ),
    ];
    for (name, values) in &columns {
        let (median, p95, max) = stat(values);
        println!("| {name} | {median:.2} | {p95:.2} | {max:.2} |");
    }
}

fn print_stage_factors(rows: &[StageRow]) {
    println!("| Etapa | Factor mediano (t / audio propio) | Factor p95 |");
    println!("|---|---:|---:|");
    let factors = |f: fn(&StageRow) -> f64| -> Vec<f64> {
        rows.iter()
            .filter(|r| r.own_s > 0.05)
            .map(|r| f(r) / r.own_s)
            .collect()
    };
    let columns: [(&str, Vec<f64>); 3] = [
        ("Transcripción", factors(|r| r.stt_s)),
        ("Traducción", factors(|r| r.translate_s)),
        ("Síntesis", factors(|r| r.synth_s)),
    ];
    for (name, values) in &columns {
        let (median, p95, _) = stat(values);
        println!("| {name} | {median:.2} | {p95:.2} |");
    }
}

fn print_drift(rows: &[StageRow]) {
    let own: f64 = rows.iter().map(|r| r.own_s).sum();
    let process: f64 = rows
        .iter()
        .map(|r| r.stt_s + r.translate_s + r.synth_s)
        .sum();
    let drift = process - own;
    let own_values: Vec<f64> = rows.iter().map(|r| r.own_s).collect();
    let median_own = if own_values.is_empty() {
        f64::NAN
    } else {
        median(&own_values)
    };
    println!(
        "Deriva acumulada (proceso − audio propio): {drift:.1} s sobre {own:.1} s de audio propio; equivale a {:.1} segmentos (mediana {median_own:.2} s)",
        drift / median_own
    );
}

/// Ruta crítica por segmento (traducción + síntesis) y la ocupación resultante
/// frente al intervalo entre segmentos (la duración de su audio propio).
fn print_critical_path(rows: &[StageRow]) {
    let critical: Vec<f64> = rows.iter().map(|r| r.translate_s + r.synth_s).collect();
    let occupancy: Vec<f64> = rows
        .iter()
        .filter(|r| r.own_s > 0.05)
        .map(|r| (r.translate_s + r.synth_s) / r.own_s)
        .collect();
    let (median, p95, max) = stat(&critical);
    println!(
        "Ruta crítica por segmento (traducción + síntesis): mediana {median:.2} s, p95 {p95:.2} s, máximo {max:.2} s"
    );
    let (occupancy_median, occupancy_p95, _) = stat(&occupancy);
    println!(
        "Ocupación por segmento (ruta crítica / audio propio): mediana {occupancy_median:.2}, p95 {occupancy_p95:.2}"
    );
}

/// Deriva de la ruta crítica: Σ(ruta crítica − audio propio). Es la cifra que
/// gobierna la cola, no la que suma también la transcripción.
fn print_critical_drift(rows: &[StageRow]) {
    let own: f64 = rows.iter().map(|r| r.own_s).sum();
    let critical: f64 = rows.iter().map(|r| r.translate_s + r.synth_s).sum();
    let drift = critical - own;
    let own_values: Vec<f64> = rows.iter().map(|r| r.own_s).collect();
    let median_own = if own_values.is_empty() {
        f64::NAN
    } else {
        median(&own_values)
    };
    println!(
        "Deriva de la ruta crítica (traducción + síntesis − audio propio): {drift:.1} s sobre {own:.1} s; equivale a {:.1} segmentos",
        drift / median_own
    );
}

/// Compara el presupuesto de tiempo por etapa entre las dos direcciones.
#[test]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
fn diag_stage_budget() {
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    // El corpus se carga antes de desviar `AVI_DATA_DIR`: su clave de caché
    // lee la voz `default` del almacén real.
    let pcm_en = cached_corpus_48k("en");
    let pcm_es = cached_corpus_48k("es");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );

    // ── en→es (dirección que falla la cola) ──
    warm_synthesis(&engines, "es", "default");
    let en_to_es = stage_run(
        &engines,
        &pcm_en,
        InputLanguage::En,
        OutputMode::Es,
        "default",
    );
    let rows = stage_rows(&en_to_es);
    println!(
        "\n=== en→es: {} segmentos, pared {:.1} s ===",
        rows.len(),
        en_to_es.wall_secs
    );
    println!("\n1. Presupuesto por segmento");
    println!(
        "| Id | Audio propio (s) | Transcripción (s) | Traducción (s) | Síntesis (s) | Audio sintetizado (s) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|");
    for row in &rows {
        println!(
            "| S{} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} |",
            row.id, row.own_s, row.stt_s, row.translate_s, row.synth_s, row.synth_audio_s,
        );
    }
    println!("\nResumen en→es:");
    print_stage_summary(&rows);

    println!("\n2. Factor de tiempo real por etapa (en→es):");
    print_stage_factors(&rows);

    println!("\n3. Deriva acumulada (en→es):");
    print_drift(&rows);
    print_critical_path(&rows);
    print_critical_drift(&rows);

    println!("\n4. Coste fijo por llamada (en→es), ajuste tiempo = a + b·duración:");
    let finite = |pairs: Vec<(f64, f64)>| -> (Vec<f64>, Vec<f64>) {
        pairs
            .into_iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .unzip()
    };
    let (sx, sy) = finite(rows.iter().map(|r| (r.synth_audio_s, r.synth_s)).collect());
    let (a, b) = linear_fit(&sx, &sy);
    println!("| Etapa | a (s fijos por llamada) | b (s por segundo de audio) |");
    println!("|---|---:|---:|");
    println!("| Síntesis | {a:.3} | {b:.3} |");
    let (tx, ty) = finite(rows.iter().map(|r| (r.own_s, r.stt_s)).collect());
    let (a2, b2) = linear_fit(&tx, &ty);
    println!("| Transcripción | {a2:.3} | {b2:.3} |");

    println!("\n5. Ocupación de las etapas (en→es):");
    let stt_busy: f64 = en_to_es.times.stt.lock().unwrap().iter().sum();
    let translate_busy: f64 = en_to_es.times.translate.lock().unwrap().iter().sum();
    let synth_busy: f64 = en_to_es.times.synth.lock().unwrap().iter().sum();
    let confirm_busy = translate_busy + synth_busy;
    let wall = en_to_es.wall_secs;
    println!("| Hilo | Ocupado (s) | % de la pared |");
    println!("|---|---:|---:|");
    println!(
        "| Transcripción | {stt_busy:.1} | {:.0} % |",
        100.0 * stt_busy / wall
    );
    println!(
        "| Confirmación (traducción + síntesis) | {confirm_busy:.1} | {:.0} % |",
        100.0 * confirm_busy / wall
    );
    println!(
        "  desglose de confirmación: traducción {translate_busy:.1} s, síntesis {synth_busy:.1} s"
    );

    // ── es→en (dirección que pasa) ──
    warm_synthesis(&engines, "en", "default");
    let es_to_en = stage_run(
        &engines,
        &pcm_es,
        InputLanguage::Es,
        OutputMode::En,
        "default",
    );
    let rows2 = stage_rows(&es_to_en);
    println!(
        "\n=== 6. es→en: {} segmentos, pared {:.1} s ===",
        rows2.len(),
        es_to_en.wall_secs
    );
    println!("\nResumen es→en:");
    print_stage_summary(&rows2);
    println!("\nFactor de tiempo real por etapa (es→en):");
    print_stage_factors(&rows2);
    println!("\nDeriva acumulada (es→en):");
    print_drift(&rows2);
    print_critical_path(&rows2);
    print_critical_drift(&rows2);
    let stt2: f64 = es_to_en.times.stt.lock().unwrap().iter().sum();
    let trans2: f64 = es_to_en.times.translate.lock().unwrap().iter().sum();
    let synth2: f64 = es_to_en.times.synth.lock().unwrap().iter().sum();
    println!(
        "Ocupación (es→en): transcripción {stt2:.1} s ({:.0} %), confirmación {:.1} s ({:.0} %)",
        stt2 / es_to_en.wall_secs * 100.0,
        trans2 + synth2,
        (trans2 + synth2) / es_to_en.wall_secs * 100.0
    );
    println!();
}

// ─── Prueba G: coste de la síntesis fuera de la sesión ──────────────

/// Repeticiones por longitud de texto.
const SW_REPEATS: usize = 5;
/// Longitudes de texto medidas, en frases.
const SW_SENTENCES: [usize; 5] = [1, 2, 4, 8, 16];

/// Fases cronometradas de una llamada a la síntesis, todo en segundos desde el
/// inicio de la llamada.
struct CallTiming {
    loading: Option<f64>,
    synthesizing: Option<f64>,
    first: f64,
    last: f64,
    total: f64,
    samples: usize,
}

/// Sintetiza `request` cronometrando el arranque del residente (si ocurre), el
/// primer fragmento, el último y el total.
fn time_synthesis(engines: &DaemonState, request: &SynthesisRequest) -> CallTiming {
    let start = Instant::now();
    let mut loading = None;
    let mut synthesizing = None;
    let mut first: Option<f64> = None;
    let mut last = f64::NAN;
    let mut samples = 0usize;
    {
        let mut sink = |chunk: &[i16]| -> anyhow::Result<()> {
            if !chunk.is_empty() {
                let now = start.elapsed().as_secs_f64();
                if first.is_none() {
                    first = Some(now);
                }
                last = now;
                samples += chunk.len();
            }
            Ok(())
        };
        let mut on_step = |step: SynthesisStep| {
            let now = start.elapsed().as_secs_f64();
            match step {
                SynthesisStep::LoadingVoice => loading = Some(now),
                SynthesisStep::Synthesizing => synthesizing = Some(now),
            }
        };
        SpeechSynthesizer::synthesize_streaming(
            &engines.tts_engine,
            request,
            &AtomicBool::new(false),
            &mut sink,
            &mut on_step,
        )
        .expect("síntesis");
    }
    CallTiming {
        loading,
        synthesizing,
        first: first.unwrap_or(f64::NAN),
        last,
        total: start.elapsed().as_secs_f64(),
        samples,
    }
}

/// Ajuste lineal por mínimos cuadrados con coeficiente de determinación.
fn linear_fit_r2(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    let n = x.len() as f64;
    if n < 2.0 {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    let sx: f64 = x.iter().sum();
    let sy: f64 = y.iter().sum();
    let sxx: f64 = x.iter().map(|v| v * v).sum();
    let sxy: f64 = x.iter().zip(y).map(|(a, b)| a * b).sum();
    let denom = n * sxx - sx * sx;
    let b = if denom.abs() < f64::EPSILON {
        0.0
    } else {
        (n * sxy - sx * sy) / denom
    };
    let a = (sy - b * sx) / n;
    let mean_y = sy / n;
    let ss_tot: f64 = y.iter().map(|v| (v - mean_y).powi(2)).sum();
    let ss_res: f64 = x
        .iter()
        .zip(y)
        .map(|(xv, yv)| (yv - (a + b * xv)).powi(2))
        .sum();
    let r2 = if ss_tot.abs() < f64::EPSILON {
        f64::NAN
    } else {
        1.0 - ss_res / ss_tot
    };
    (a, b, r2)
}

/// Una llamada medida: longitud en frases/caracteres y sus fases.
struct SwRow {
    sentences: usize,
    chars: usize,
    timing: CallTiming,
}

/// Coste de la síntesis fuera de la sesión, por fases y por longitud de texto.
#[test]
#[ignore = "requiere los modelos de setup, incluido el residente de síntesis, y el equipo limpio"]
fn diag_synthesis_cost() {
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );

    // Textos de longitud creciente: el corpus inglés traducido al español y
    // dividido en frases.
    let translator = engines.session_engines().en_to_es;
    let english = corpus()["en"].clone();
    let spanish = english
        .iter()
        .map(|paragraph| {
            translator
                .translate(paragraph)
                .expect("traducción de referencia")
        })
        .collect::<Vec<_>>()
        .join(" ");
    let sentences: Vec<String> = spanish
        .split('.')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let texts: Vec<(usize, String)> = SW_SENTENCES
        .iter()
        .map(|n| {
            let take = (*n).min(sentences.len());
            (*n, sentences[..take].join(". "))
        })
        .collect();
    println!("\nFrases disponibles: {}", sentences.len());
    for (n, text) in &texts {
        println!("  {n} frases: {} caracteres", text.chars().count());
    }

    let reference = engines
        .voice_store
        .resolve(&VoiceName::parse("default").expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia");
    let voice = VoiceSelection {
        name: "default".to_string(),
        reference: Some((reference.path, reference.fingerprint)),
    };
    let request = |text: &str| SynthesisRequest {
        text: text.to_string(),
        voice: voice.clone(),
        language: "es".to_string(),
        temperature: None,
        seed: None,
        rate: None,
    };

    // 5. Primera llamada tras el arranque del residente (fría).
    let cold = time_synthesis(&engines, &request(&texts[0].1));

    // 1-4. Rejilla caliente.
    let mut rows: Vec<SwRow> = Vec::new();
    for (n, text) in &texts {
        for _ in 0..SW_REPEATS {
            let timing = time_synthesis(&engines, &request(text));
            rows.push(SwRow {
                sentences: *n,
                chars: text.chars().count(),
                timing,
            });
        }
    }

    // 1. Ajuste total frente a duración del audio.
    let (audio, total): (Vec<f64>, Vec<f64>) = rows
        .iter()
        .map(|r| (r.timing.samples as f64 / SYNTH_RATE, r.timing.total))
        .unzip();
    let (a, b, r2) = linear_fit_r2(&audio, &total);
    println!(
        "\n1. Ajuste total = a + b·duración del audio (caliente, {} llamadas):",
        rows.len()
    );
    println!("   a = {a:.3} s (fijo por llamada); b = {b:.3} s por segundo de audio; R² = {r2:.3}");

    // 2. Fases por llamada.
    println!("\n2. Fases por longitud (caliente):");
    println!(
        "| Frases | Llamadas | Total mediana (s) | Hasta 1er frag. mediana (s) | 1er→último frag. mediana (s) | Audio mediana (s) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|");
    for n in SW_SENTENCES {
        let group: Vec<&SwRow> = rows.iter().filter(|r| r.sentences == n).collect();
        let totals: Vec<f64> = group.iter().map(|r| r.timing.total).collect();
        let firsts: Vec<f64> = group.iter().map(|r| r.timing.first).collect();
        let streaming: Vec<f64> = group
            .iter()
            .map(|r| r.timing.last - r.timing.first)
            .collect();
        let audio_s: Vec<f64> = group
            .iter()
            .map(|r| r.timing.samples as f64 / SYNTH_RATE)
            .collect();
        println!(
            "| {n} | {} | {:.2} | {:.2} | {:.2} | {:.2} |",
            group.len(),
            stat(&totals).0,
            stat(&firsts).0,
            stat(&streaming).0,
            stat(&audio_s).0,
        );
    }
    println!(
        "  Nota: el lado previo a la petición HTTP (construcción del cuerpo, presupuesto, candado) y la "
    );
    println!(
        "  comprobación de salud del residente no emiten marca alguna, así que no se pueden cronometrar por "
    );
    println!("  separado desde fuera sin tocar producto; van incluidos en «hasta 1er frag.».");

    // 3. El cuerpo de la petición.
    println!("\n3. Cuerpo de la petición (`build_tts_body`, crates/avi-tts/src/lib.rs):");
    println!(
        "   el JSON solo lleva text, language, temperature, top_k, top_p, rep_penalty, seed y chunk_frames."
    );
    println!(
        "   NO lleva la referencia de la voz (ni ruta ni bytes): la voz se elige por el residente arrancado. "
    );
    println!(
        "   La referencia solo se usa al arrancar el residente, no en cada llamada. Tamaño del cuerpo ≈ "
    );
    println!("   caracteres del texto + ~150 B de opciones fijas.");

    // 4. Primer fragmento frente a longitud del texto.
    println!("\n4. Tiempo hasta el primer fragmento frente a longitud del texto (caliente):");
    println!("| Frases | Caracteres | Hasta 1er frag. mediana (s) |");
    println!("|---:|---:|---:|");
    for n in SW_SENTENCES {
        let group: Vec<&SwRow> = rows.iter().filter(|r| r.sentences == n).collect();
        let firsts: Vec<f64> = group.iter().map(|r| r.timing.first).collect();
        println!(
            "| {n} | {} | {:.2} |",
            group.first().map_or(0, |r| r.chars),
            stat(&firsts).0,
        );
    }

    // 5. Primera llamada (fría) frente a las siguientes (calientes).
    let warm_first = rows
        .iter()
        .filter(|r| r.sentences == texts[0].0)
        .map(|r| r.timing.first)
        .collect::<Vec<_>>();
    let warm_total = rows
        .iter()
        .filter(|r| r.sentences == texts[0].0)
        .map(|r| r.timing.total)
        .collect::<Vec<_>>();
    println!(
        "\n5. Primera llamada tras el arranque del residente frente a las siguientes (1 frase):"
    );
    println!("| Llamada | Total (s) | Hasta 1er frag. (s) | Arranque del residente (s) |");
    println!("|---|---:|---:|---:|");
    let cold_start = match (cold.loading, cold.synthesizing) {
        (Some(loading), Some(synth)) => format!("{:.2}", synth - loading),
        _ => "-".to_string(),
    };
    println!(
        "| fría | {:.2} | {:.2} | {cold_start} |",
        cold.total, cold.first
    );
    println!(
        "| calientes (mediana) | {:.2} | {:.2} | - |",
        stat(&warm_total).0,
        stat(&warm_first).0,
    );
    println!();
}

// ─── Prueba H: concurrencia de la síntesis ──────────────────────────

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        f64::NAN
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// Muestreo de la CPU total con `typeperf`, una muestra por segundo.
struct CpuWatch {
    child: std::process::Child,
    reader: std::thread::JoinHandle<Vec<f64>>,
}

impl CpuWatch {
    fn start() -> Self {
        let mut child = std::process::Command::new("typeperf")
            .args([r"\238(_Total)\6", "-si", "1"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("muestreo de CPU");
        let stdout = child.stdout.take().expect("salida del muestreo");
        let reader = std::thread::spawn(move || {
            use std::io::BufRead;
            std::io::BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
                .filter_map(|line| {
                    let value = line.split(',').nth(1)?;
                    value.trim().trim_matches('"').parse::<f64>().ok()
                })
                .collect()
        });
        Self { child, reader }
    }

    fn stop(mut self) -> Vec<f64> {
        self.child.kill().ok();
        self.child.wait().ok();
        self.reader.join().expect("lector del muestreo")
    }
}

/// Conjunto de trabajo, en bytes, de cada proceso `qwen_tts.exe`.
fn resident_working_sets() -> Vec<u64> {
    let output = std::process::Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq qwen_tts.exe", "/FO", "CSV", "/NH"])
        .output()
        .expect("tasklist");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            // Formato CSV: "qwen_tts.exe","PID","Console","1","1,234,567 K".
            let field = line.split(',').nth(4)?;
            let digits: String = field.chars().filter(char::is_ascii_digit).collect();
            digits.parse::<u64>().ok().map(|kb| kb * 1024)
        })
        .collect()
}

/// Audio y fases de una llamada a la síntesis.
struct SynthOut {
    pcm: Vec<i16>,
    timing: CallTiming,
}

/// Sintetiza `request` recogiendo el PCM y cronometrando las fases.
fn synth_collect(engine: &Qwen3TtsEngine, request: &SynthesisRequest) -> SynthOut {
    let start = Instant::now();
    let mut pcm: Vec<i16> = Vec::new();
    let mut loading = None;
    let mut synthesizing = None;
    let mut first: Option<f64> = None;
    let mut last = f64::NAN;
    {
        let mut sink = |chunk: &[i16]| -> anyhow::Result<()> {
            if !chunk.is_empty() {
                let now = start.elapsed().as_secs_f64();
                if first.is_none() {
                    first = Some(now);
                }
                last = now;
                pcm.extend_from_slice(chunk);
            }
            Ok(())
        };
        let mut on_step = |step: SynthesisStep| {
            let now = start.elapsed().as_secs_f64();
            match step {
                SynthesisStep::LoadingVoice => loading = Some(now),
                SynthesisStep::Synthesizing => synthesizing = Some(now),
            }
        };
        SpeechSynthesizer::synthesize_streaming(
            engine,
            request,
            &AtomicBool::new(false),
            &mut sink,
            &mut on_step,
        )
        .expect("síntesis");
    }
    SynthOut {
        timing: CallTiming {
            loading,
            synthesizing,
            first: first.unwrap_or(f64::NAN),
            last,
            total: start.elapsed().as_secs_f64(),
            samples: pcm.len(),
        },
        pcm,
    }
}

/// Lanza la síntesis en `engines` a la vez y devuelve la pared y un resultado
/// por instancia, en el orden de `engines`.
fn run_parallel(
    engines: &[Arc<Qwen3TtsEngine>],
    request: &SynthesisRequest,
) -> (f64, Vec<SynthOut>) {
    let started = Instant::now();
    let handles: Vec<std::thread::JoinHandle<SynthOut>> = engines
        .iter()
        .map(|engine| {
            let engine = engine.clone();
            let request = request.clone();
            std::thread::spawn(move || synth_collect(&engine, &request))
        })
        .collect();
    let results: Vec<SynthOut> = handles
        .into_iter()
        .map(|handle| handle.join().expect("hilo de síntesis"))
        .collect();
    (started.elapsed().as_secs_f64(), results)
}

/// Compara dos PCM: si son idénticos, la diferencia de longitud y la desviación
/// media y máxima absoluta (en cuentas i16).
fn compare_audio(a: &[i16], b: &[i16]) -> (bool, usize, f64, i32) {
    let count = a.len().min(b.len());
    let mut sum = 0i64;
    let mut max = 0i32;
    for k in 0..count {
        let diff = (i32::from(a[k]) - i32::from(b[k])).abs();
        sum += i64::from(diff);
        max = max.max(diff);
    }
    let mean = if count == 0 {
        f64::NAN
    } else {
        sum as f64 / count as f64
    };
    (a == b, a.len().abs_diff(b.len()), mean, max)
}

/// Concurrencia de la síntesis: dos y tres residentes a la vez.
#[test]
#[ignore = "requiere el modelo de síntesis y el equipo sin otra carga"]
fn diag_synthesis_concurrency() {
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let store = VoiceStore::at(real_voices);
    let reference = store
        .resolve(&VoiceName::parse("default").expect("nombre de voz"))
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia");
    let voice = VoiceSelection {
        name: "default".to_string(),
        reference: Some((reference.path, reference.fingerprint)),
    };
    let source = corpus()["es"].join(" ");
    let sentences: Vec<String> = source
        .split('.')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let take = 4.min(sentences.len());
    let text = sentences[..take].join(". ");
    println!(
        "\nTexto: {take} frases, {} caracteres",
        text.chars().count()
    );
    let make_request = || SynthesisRequest {
        text: text.clone(),
        voice: voice.clone(),
        language: "es".to_string(),
        temperature: None,
        seed: Some(CORPUS_SEED),
        rate: None,
    };

    // Carga de fondo del equipo.
    let baseline = {
        let watch = CpuWatch::start();
        std::thread::sleep(Duration::from_secs(11));
        watch.stop()
    };
    println!(
        "CPU de fondo ({} muestras): media {:.1} %, máxima {:.1} %",
        baseline.len(),
        mean(&baseline),
        baseline.iter().copied().fold(f64::NAN, f64::max)
    );

    // Tres instancias independientes, cada una con su propio residente.
    let engines: Vec<Arc<Qwen3TtsEngine>> = (0..3)
        .map(|_| Arc::new(Qwen3TtsEngine::new(None).expect("motor de voz")))
        .collect();

    // 3. Arranque en frío de cada residente (primera llamada).
    println!("\n3. Arranque en frío por instancia:");
    println!("| Instancia | Hasta 1er frag. (s) | Arranque del residente (s) | Total (s) |");
    println!("|---:|---:|---:|---:|");
    for (index, engine) in engines.iter().enumerate() {
        let out = synth_collect(engine, &make_request());
        let start_cost = match (out.timing.loading, out.timing.synthesizing) {
            (Some(loading), Some(synth)) => format!("{:.2}", synth - loading),
            _ => "-".to_string(),
        };
        println!(
            "| {index} | {:.2} | {start_cost} | {:.2} |",
            out.timing.first, out.timing.total
        );
    }
    let memory = resident_working_sets();
    println!(
        "Residentes qwen_tts vivos: {}; memoria por proceso (MB): {:?}; total {:.0} MB",
        memory.len(),
        memory
            .iter()
            .map(|bytes| bytes / 1_000_000)
            .collect::<Vec<_>>(),
        memory.iter().sum::<u64>() as f64 / 1_000_000.0,
    );

    // 1. Serie por instancia (referencia individual).
    let mut serial: Vec<SynthOut> = Vec::new();
    for (index, engine) in engines.iter().enumerate() {
        let out = synth_collect(engine, &make_request());
        println!(
            "  serie instancia {index}: {:.2} s de pared, {:.2} s de audio",
            out.timing.total,
            out.pcm.len() as f64 / SYNTH_RATE
        );
        serial.push(out);
    }

    // 2. Escalado: 1, 2 y 3 instancias a la vez, con CPU.
    println!("\n2. Escalado:");
    println!(
        "| Instancias | Audio total (s) | Pared (s) | Factor agregado (pared/audio) | Audio por segundo de pared | CPU media (%) | CPU máx (%) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|");
    let mut runs: Vec<(usize, f64, Vec<SynthOut>)> = Vec::new();
    for n in 1..=3 {
        let subset: Vec<Arc<Qwen3TtsEngine>> = engines[..n].to_vec();
        let watch = CpuWatch::start();
        let (wall, results) = run_parallel(&subset, &make_request());
        let cpu = watch.stop();
        let audio_total: f64 = results
            .iter()
            .map(|out| out.pcm.len() as f64 / SYNTH_RATE)
            .sum();
        println!(
            "| {n} | {audio_total:.2} | {wall:.2} | {:.3} | {:.3} | {:.1} | {:.1} |",
            wall / audio_total,
            audio_total / wall,
            mean(&cpu),
            cpu.iter().copied().fold(f64::NAN, f64::max),
        );
        runs.push((n, wall, results));
    }

    // 1. Ralentización por petición y rendimiento agregado (serie vs paralelo).
    let two = runs.iter().find(|(n, _, _)| *n == 2).expect("corrida de 2");
    let serial_audio: f64 = serial[..2]
        .iter()
        .map(|out| out.pcm.len() as f64 / SYNTH_RATE)
        .sum();
    let serial_time: f64 = serial[..2].iter().map(|out| out.timing.total).sum();
    let parallel_audio: f64 = two
        .2
        .iter()
        .map(|out| out.pcm.len() as f64 / SYNTH_RATE)
        .sum();
    println!("\n1. Serie frente a paralelo (2 instancias):");
    println!("| Instancia | Serie (s) | Paralelo (s) | Ralentización |");
    println!("|---:|---:|---:|---:|");
    for (index, entry) in serial.iter().enumerate().take(2) {
        println!(
            "| {index} | {:.2} | {:.2} | {:.2}× |",
            entry.timing.total,
            two.2[index].timing.total,
            two.2[index].timing.total / entry.timing.total,
        );
    }
    println!(
        "Rendimiento agregado: serie {:.3} s de audio/s de pared ({} s de audio en {:.2} s); paralelo {:.3} s de audio/s de pared ({} s de audio en {:.2} s de pared)",
        serial_audio / serial_time,
        serial_audio as u32,
        serial_time,
        parallel_audio / two.1,
        parallel_audio as u32,
        two.1,
    );

    // 4. Calidad: misma semilla, serie frente a paralelo.
    println!("\n4. Calidad (misma semilla, instancia 0):");
    println!("| Comparación | Idéntico | Δ longitud (muestras) | Δ media | Δ máxima |");
    println!("|---|---:|---:|---:|---:|");
    let serial0 = &serial[0].pcm;
    for (label, other) in [
        ("serie vs 1 instancia", runs[0].2[0].pcm.as_slice()),
        ("serie vs 2 en paralelo", two.2[0].pcm.as_slice()),
        ("serie vs 3 en paralelo", runs[2].2[0].pcm.as_slice()),
    ] {
        let (same, length, mean_diff, max_diff) = compare_audio(serial0, other);
        println!(
            "| {label} | {} | {length} | {mean_diff:.2} | {max_diff} |",
            if same { "sí" } else { "no" }
        );
    }
    println!();
}

/// Clasifica la cola de sincronía de una corrida instrumentada: por cada
/// segmento con audio imprime su cociente, el `rate` que pidió el control de
/// tempo, la duración natural estimada con el coeficiente inicial, el retraso
/// que el controlador llevaba antes de este segmento (reconstruido con las
/// mismas fórmulas del producto) y si terminó en corte forzado según la
/// entrada que recibió el reconocedor. Sirve para decidir por qué los
/// segmentos de la cola salen largos: tope de velocidad, estimador o corte.
fn print_sync_tail(rows: &[StageRow], language: &str, coefficient: f64) {
    // Reconstrucción del retraso acumulado del controlador: mismas fórmulas
    // que `TempoController::observe`, con los datos observados por segmento.
    let mut lag = 0.0f64;
    let mut entries: Vec<(usize, u32, f64, f64, f64, f64, f32, usize, f64)> = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if row.own_s <= 0.0 || row.synth_audio_s <= 0.0 {
            continue;
        }
        let chars = row.text.trim().chars().count();
        let rate = row.rate.unwrap_or(1.0);
        let ratio = row.synth_audio_s / row.own_s;
        entries.push((
            index,
            row.id,
            row.own_s,
            row.synth_audio_s,
            ratio,
            lag,
            rate,
            chars,
            coefficient * chars as f64,
        ));
        lag = (lag + row.synth_audio_s - row.own_s).max(0.0);
    }
    println!(
        "\nCola de sincronía ({language}): {} segmentos con audio, retraso final reconstruido {:.2} s",
        entries.len(),
        lag
    );
    println!(
        "| Idx | Id | Propia (s) | Entregada (s) | Cociente | Estimada inicial (s) | Rate | Caracteres | Lag previo (s) |"
    );
    println!("|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
    for (index, id, own, delivered, ratio, lag_before, rate, chars, estimated) in &entries {
        println!(
            "| {} | {} | {:.2} | {:.2} | {:.3} | {:.2} | {:.2} | {} | {:.2} |",
            index, id, own, delivered, ratio, estimated, rate, chars, lag_before
        );
    }
    let saturated = entries.iter().filter(|e| e.6 >= 1.399).count();
    let tail: Vec<_> = entries.iter().filter(|e| e.4 > 1.10).collect();
    let tail_saturated = tail.iter().filter(|e| e.6 >= 1.399).count();
    println!(
        "Resumen de cola ({language}): {} segmentos sobre 1,10 ({} de ellos con rate=1,40); {} segmentos en total con rate=1,40",
        tail.len(),
        tail_saturated,
        saturated
    );
}

/// Diagnóstico de la cola de sincronía en las dos direcciones, una corrida
/// instrumentada por dirección. No juzga: clasifica.
#[test]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
fn diag_sync_tail() {
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    // El corpus se carga antes de desviar `AVI_DATA_DIR`: su clave de caché
    // lee la voz `default` del almacén real.
    let pcm_es = cached_corpus_48k("es");
    let pcm_en = cached_corpus_48k("en");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);
    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );

    warm_synthesis(&engines, "en", "default");
    let es_to_en = stage_run(
        &engines,
        &pcm_es,
        InputLanguage::Es,
        OutputMode::En,
        "default",
    );
    print_sync_tail(
        &stage_rows(&es_to_en),
        "es→en (destino en)",
        avi_session::tempo::SECONDS_PER_CHAR_EN,
    );

    warm_synthesis(&engines, "es", "default");
    let en_to_es = stage_run(
        &engines,
        &pcm_en,
        InputLanguage::En,
        OutputMode::Es,
        "default",
    );
    print_sync_tail(
        &stage_rows(&en_to_es),
        "en→es (destino es)",
        avi_session::tempo::SECONDS_PER_CHAR_ES,
    );
}
