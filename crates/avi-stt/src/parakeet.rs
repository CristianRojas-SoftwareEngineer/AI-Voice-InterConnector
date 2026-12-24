// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Motor STT real sobre Parakeet TDT 0.6B v3 int8 vía `ort`/ONNX Runtime.
//!
//! Pipeline: `nemo128.onnx` (extracción de features) → `encoder-model.int8.onnx`
//! → `decoder_joint-model.int8.onnx` + decodificador **TDT greedy**.
//!
//! El motor implementa `avi_core::engine::SttEngine` y transcribe PCM `i16`
//! mono a 16 kHz. Solo transcribe, nunca traduce (la traducción vía
//! Marian/ct2rs vive en `avi-translation`, aislada).
//!
//! ## Peculiaridades del modelo int8 (derivado de la exportación de `istupakov`)
//!
//! - `nemo128.onnx` entrega las features ya recortadas a su longitud útil, así
//!   que esa longitud es también la dimensión temporal del tensor.
//! - `encoder_outputs` se consume con layout `[B, DIM=1024, T']` **sin
//!   transponer** (el export fp32 de onnx-asr sí usa transpuesto + rank-4).
//! - `targets`/`target_length` se pasan como **int32**, NO como i64.
//! - Los estados recurrentes del predictor LSTM se extraen por nombre
//!   `output_states_1` / `output_states_2` (hay un `prednet_lengths` intermedio
//!   que se ignora).
//! - El codificador recibe el idioma hablado en `language` (0 español, 1
//!   inglés). El modelo original no lo admite y elige el idioma en sus últimas
//!   capas: con ruido de sala o audios largos escribía español en inglés.

use std::path::Path;

use anyhow::Context;
use ort::inputs;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;

use avi_core::engine::{InputLanguage, SttEngine, TranscriptWithWords, WordTimestamp};

/// Hilos intra-op de cada sesión ONNX del reconocedor.
const STT_THREADS: usize = 4;

/// Dimensiones de la red de predicción del FastConformer-TDT 0.6B (capas LSTM × oculto).
const PRED_LAYERS: i64 = 2;
const PRED_HIDDEN: i64 = 640;
/// Tope de tokens emitidos por frame antes de avanzar (max_tokens_per_step de NeMo).
const MAX_TOKENS_PER_STEP: usize = 10;
/// Cuadros de 80 ms sin texto tras los que el decodificador empieza de nuevo:
/// 2 s, más que las pausas dentro de una frase.
const RESET_AFTER_FRAMES: usize = 25;

/// Fila del idioma en la entrada `language` del codificador.
fn language_index(language: InputLanguage) -> i64 {
    match language {
        InputLanguage::Es => 0,
        InputLanguage::En => 1,
    }
}

/// Motor STT real sobre el export ONNX int8 de Parakeet TDT 0.6B v3.
///
/// Carga los 4 archivos canónicos del modelo (`encoder-model.int8.onnx`,
/// `decoder_joint-model.int8.onnx`, `nemo128.onnx`, `vocab.txt`) desde un
/// directorio, y expone `transcribe` siguiendo el trait `SttEngine`.
pub struct ParakeetEngine {
    // `ort::Session::run` requiere `&mut self` (rc.13). Como el trait
    // `SttEngine::transcribe(&self)` es inmutable, los 3 `Session` se envuelven
    // en `Mutex` (interior mutability). La síntesis es por-request, por lo que
    // no hay paralelismo real dentro de un motor — el lock es efectivamente
    // instantáneo en el uso del daemon.
    pre: std::sync::Mutex<Session>,
    enc: std::sync::Mutex<Session>,
    dj: std::sync::Mutex<Session>,
    pre_in: Vec<String>,
    enc_in: Vec<String>,
    dj_in: Vec<String>,
    vocab_size: usize,
    blank: usize,
    tokens: Vec<String>,
}

impl ParakeetEngine {
    /// Carga los 4 artefactos del modelo Parakeet desde `model_dir`.
    pub fn new(model_dir: impl AsRef<Path>) -> anyhow::Result<Self> {
        let base = model_dir.as_ref();
        // La carga única de ONNX Runtime vive en el módulo compartido: hay
        // que inicializarla antes de crear la primera sesión, o `ort` buscaría
        // la librería por su cuenta y abortaría el proceso.
        avi_shared::onnx_runtime::ensure_onnx_runtime()?;

        let pre = session(base.join("nemo128.onnx"))
            .context("fallo al cargar sesión de features nemo128")?;
        let enc = session(base.join("encoder-model.int8.onnx"))
            .context("fallo al cargar sesión del encoder int8")?;
        let dj = session(base.join("decoder_joint-model.int8.onnx"))
            .context("fallo al cargar sesión del decoder_joint int8")?;

        let pre_in = names(pre.inputs());
        let enc_in = names(enc.inputs());
        let dj_in = names(dj.inputs());

        let vocab =
            std::fs::read_to_string(base.join("vocab.txt")).context("fallo al leer vocab.txt")?;
        let (tokens, blank) = parse_vocab(&vocab)?;

        Ok(Self {
            pre: std::sync::Mutex::new(pre),
            enc: std::sync::Mutex::new(enc),
            dj: std::sync::Mutex::new(dj),
            pre_in,
            enc_in,
            dj_in,
            vocab_size: tokens.len(),
            blank,
            tokens,
        })
    }
}

/// Titular del motor para procesos de vida corta: lo crea una sola vez y lo
/// conserva hasta la salida del proceso sin destruirlo nunca (los estáticos
/// no tienen destructor), de modo que ningún destructor de ONNX Runtime corre
/// durante la salida. El sistema operativo reclama la memoria al terminar el
/// proceso. Pensado para vivir en un estático de cada binario, nunca como
/// global oculto de la librería.
pub struct EngineHolder {
    engine: std::sync::OnceLock<anyhow::Result<std::sync::Arc<ParakeetEngine>>>,
}

impl EngineHolder {
    /// Titular vacío, listo para declararse como estático del binario.
    pub const fn new() -> Self {
        Self {
            engine: std::sync::OnceLock::new(),
        }
    }
    /// Devuelve el motor compartido, creándolo en el primer uso. Las llamadas
    /// concurrentes se serializan y reciben la misma instancia. Si la primera
    /// carga falla, el fallo queda retenido y las siguientes resoluciones lo
    /// repiten sin reintentar (los procesos que lo usan son de vida corta y
    /// salen con error). El motor viaja en un `Arc` porque el recorrido lo
    /// recibe como `Arc<dyn SttEngine>`; el estático nunca se suelta, así que
    /// ningún destructor de ONNX Runtime corre al salir.
    pub fn get_or_try_init(
        &self,
        model_dir: impl AsRef<Path>,
    ) -> anyhow::Result<std::sync::Arc<ParakeetEngine>> {
        match self
            .engine
            .get_or_init(|| ParakeetEngine::new(model_dir).map(std::sync::Arc::new))
            .as_ref()
        {
            Ok(engine) => Ok(engine.clone()),
            Err(failure) => Err(anyhow::anyhow!("{failure}")),
        }
    }
}

impl Default for EngineHolder {
    /// Equivale a un titular vacío.
    fn default() -> Self {
        Self::new()
    }
}

impl SttEngine for ParakeetEngine {
    fn transcribe(
        &self,
        audio_pcm: &[i16],
        language: InputLanguage,
    ) -> anyhow::Result<TranscriptWithWords> {
        self.decode_tdt(audio_pcm, language)
    }
}

/// Token emitido por el decodificador con su primer cuadro y su fin.
#[derive(Debug, PartialEq)]
struct EmittedToken {
    id: usize,
    start: usize,
    end: usize,
}

/// Logits y los dos estados recurrentes que devuelve el decodificador.
type DecoderStep = (Vec<f32>, Vec<f32>, Vec<f32>);

/// Decodificación TDT voraz de `enc_len` cuadros.
///
/// `run` ejecuta el decodificador sobre un cuadro: recibe el cuadro, el último
/// token y los dos estados recurrentes. Los logits traen primero los
/// `vocab_size` tokens y después las duraciones.
///
/// Tras [`RESET_AFTER_FRAMES`] cuadros sin texto se empieza de nuevo, como al
/// principio de un audio. Si arrastra el estado de antes de una pausa, el
/// decodificador puede callar durante frases enteras que el codificador sí
/// entendió.
fn greedy_tdt(
    enc_len: usize,
    vocab_size: usize,
    blank: usize,
    mut run: impl FnMut(usize, usize, &[f32], &[f32]) -> anyhow::Result<DecoderStep>,
) -> anyhow::Result<Vec<EmittedToken>> {
    let fresh = || vec![0f32; (PRED_LAYERS * PRED_HIDDEN) as usize];
    let (mut s1, mut s2) = (fresh(), fresh());
    let mut last = blank;
    let mut tokens: Vec<EmittedToken> = Vec::new();
    let mut text_end = 0usize;
    let mut t = 0usize;
    let mut emitted = 0usize;
    while t < enc_len {
        let (logits, state1, state2) = run(t, last, &s1, &s2)?;
        let (token_logits, duration_logits) = logits.split_at(vocab_size);
        let token = argmax(token_logits).context("logits de token vacíos")?;
        let step = argmax(duration_logits).context("logits de duración vacíos")?;
        if token != blank {
            // Fin del token en cuadros: `t + step`, con `step = 0` para un
            // token que comparte cuadro con el siguiente (su fin coincide
            // con su inicio; la agrupación extiende el fin de la palabra
            // con el máximo de sus piezas). Forzar `max(step, 1)` daría a
            // cada token con duración cero un cuadro entero de más.
            tokens.push(EmittedToken {
                id: token,
                start: t,
                end: (t + step).min(enc_len),
            });
            text_end = t + step.max(1);
            last = token;
            s1 = state1;
            s2 = state2;
            emitted += 1;
        }
        if step > 0 {
            t += step;
            emitted = 0;
        } else if token == blank || emitted >= MAX_TOKENS_PER_STEP {
            t += 1;
            emitted = 0;
        }
        if last != blank && t >= text_end + RESET_AFTER_FRAMES {
            last = blank;
            s1 = fresh();
            s2 = fresh();
        }
    }
    Ok(tokens)
}

/// Redondea segundos a milisegundos para que las marcas temporales sean estables.
fn round_ms(secs: f64) -> f64 {
    (secs * 1000.0).round() / 1000.0
}

/// Reconstruye palabras con marcas temporales a partir de los tokens emitidos
/// por el decodificador TDT. SentencePiece marca el inicio de palabra con
/// `▁`, a veces como token suelto; los fragmentos que no siguen a un marcador
/// se concatenan a la palabra anterior.
/// Los frames del encoder se convierten a segundos con la duración real del
/// audio, de modo que las marcas sirven para alinear texto y audio en
/// subtítulos, resaltados, búsqueda o análisis.
fn group_word_timestamps(
    emitted_tokens: &[(String, usize, usize)],
    enc_len: usize,
    audio_duration_secs: f64,
) -> Vec<WordTimestamp> {
    if emitted_tokens.is_empty() || enc_len == 0 || audio_duration_secs <= 0.0 {
        return Vec::new();
    }
    // El periodo de un frame del encoder es fijo —hop de 160 muestras ×
    // submuestreo de 8 a 16 kHz = 80 ms—, no la duración del audio repartida
    // entre los frames: repartirla desplazaría el sesgo de marcas de forma
    // proporcional a la posición dentro del bloque. Los frames no cubren
    // necesariamente todo el audio (el último puede terminar antes o
    // después), y el recorte al final de abajo conserva el contrato
    // `start < end ≤ duración` sin desplazar los inicios.
    let frame_sec = 0.08;
    let mut words: Vec<(String, usize, usize)> = Vec::new();
    // Hubo un marcador de palabra desde la última pieza con texto.
    let mut marker = false;

    for (raw_tok, start_frame, end_frame) in emitted_tokens {
        let normalized = raw_tok.replace('\u{2581}', " ");
        marker |= normalized.starts_with(' ');
        let piece = normalized.trim_start();
        if piece.is_empty() {
            continue;
        }
        let starts_new_word = marker || words.is_empty();
        marker = false;
        if starts_new_word {
            words.push((piece.to_string(), *start_frame, *end_frame));
        } else if let Some(last) = words.last_mut() {
            last.0.push_str(piece);
            last.2 = last.2.max(*end_frame);
        }
    }

    words
        .into_iter()
        .filter_map(|(text, start_frame, end_frame)| {
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                return None;
            }
            let start_sec = round_ms((start_frame as f64 * frame_sec).min(audio_duration_secs));
            let raw_end = (end_frame as f64 * frame_sec).min(audio_duration_secs);
            let end_sec = round_ms(raw_end.max(start_sec + 0.001).min(audio_duration_secs));
            Some(WordTimestamp {
                word: trimmed,
                start_sec,
                end_sec,
            })
        })
        .collect()
}

impl ParakeetEngine {
    /// Decodifica el audio con el cabezal TDT. Conserva los tokens emitidos y
    /// sus frames para reconstruir las marcas por palabra.
    fn decode_tdt(
        &self,
        audio_pcm: &[i16],
        language: InputLanguage,
    ) -> anyhow::Result<TranscriptWithWords> {
        // i16 mono 16 kHz → f32 normalizado a [-1, 1] (el preprocesador NeMo
        // espera float con amplitud normalizada a i16::MAX).
        let samples: Vec<f32> = audio_pcm
            .iter()
            .map(|s| *s as f32 / i16::MAX as f32)
            .collect();
        let audio_duration_secs = samples.len() as f64 / 16_000.0;

        // 1) Features: waveform [1,S] + lens [1] -> features [1,128,T], lens [1].
        // El preexport expone los outputs en orden: [0]=features [1,128,T],
        // [1]=lengths; se asume por contrato del modelo.
        let (t_frames, feats, feat_len) = {
            let t_wave =
                ort::value::Tensor::from_array(([1i64, samples.len() as i64], samples.clone()))?;
            let t_lens = ort::value::Tensor::from_array(([1i64], vec![samples.len() as i64]))?;
            let mut pre = lock_session(&self.pre);
            let pre_out = pre.run(inputs![
                self.pre_in[0].as_str() => t_wave,
                self.pre_in[1].as_str() => t_lens,
            ])?;
            let (_, feats_data) = flat_f32(&pre_out[0]);
            let lens_feat = flat_i64(&pre_out[1]);
            // `feat_len` (3º elemento) es `i64` por contrato de `flat_i64` y se
            // usa directamente en `Tensor::from_array([1i64], ...)` sin cast.
            (lens_feat[0] as usize, feats_data, lens_feat[0])
        };

        // 2) Encoder: audio_signal [1,128,T] + length -> outputs [1,DIM,T'],
        //    encoded_lengths. El export int8 consume [B, DIM, T'] SIN
        //    transponer (a diferencia del fp32 de onnx-asr). Outputs en orden:
        //    [0]=encoder_outputs, [1]=encoded_lengths.
        let (enc_len, dim_enc, total_steps, enc_flat) = {
            let t_feat = ort::value::Tensor::from_array(([1i64, 128, t_frames as i64], feats))?;
            let t_flens = ort::value::Tensor::from_array(([1i64], vec![feat_len]))?;
            let t_language =
                ort::value::Tensor::from_array(([1i64], vec![language_index(language)]))?;
            let mut enc = lock_session(&self.enc);
            let enc_out = enc.run(inputs![
                self.enc_in[0].as_str() => t_feat,
                self.enc_in[1].as_str() => t_flens,
                "language" => t_language,
            ])?;
            let (enc_shape, enc_data) = flat_f32(&enc_out[0]);
            let enc_len_val = flat_i64(&enc_out[1])[0].min(enc_shape[2]) as usize;
            (
                enc_len_val,
                enc_shape[1] as usize,
                enc_shape[2] as usize,
                enc_data,
            )
        };

        // 3) TDT greedy sobre decoder_joint.
        //    Las entradas del decoder_joint se pasan por posición (`dj_in`).
        let states_shape = vec![PRED_LAYERS, 1, PRED_HIDDEN];
        let emitted_tokens: Vec<(String, usize, usize)> =
            greedy_tdt(enc_len, self.vocab_size, self.blank, |t, last, s1, s2| {
                // Columna t del buffer plano [DIM, T'] (layout [B, DIM, T']).
                let frame: Vec<f32> = (0..dim_enc)
                    .map(|d| enc_flat[d * total_steps + t])
                    .collect();
                self.run_dj(&frame, dim_enc, last, s1, s2, &states_shape)
            })?
            .into_iter()
            .map(|token| (self.tokens[token.id].clone(), token.start, token.end))
            .collect();

        let text = emitted_tokens
            .iter()
            .map(|(piece, _, _)| piece.as_str())
            .collect::<String>()
            .trim()
            .to_string();
        let words = group_word_timestamps(&emitted_tokens, enc_len, audio_duration_secs);
        Ok(TranscriptWithWords { text, words })
    }
}

impl ParakeetEngine {
    fn run_dj(
        &self,
        frame: &[f32],
        dim: usize,
        tok_in: usize,
        s1: &[f32],
        s2: &[f32],
        states_shape: &[i64],
    ) -> anyhow::Result<(Vec<f32>, Vec<f32>, Vec<f32>)> {
        let t_e = ort::value::Tensor::from_array(([1i64, dim as i64, 1], frame.to_vec()))?;
        // targets/target_length son int32 en este export (NO i64).
        let t_tok = ort::value::Tensor::from_array(([1i64, 1], vec![tok_in as i32]))?;
        let t_tlen = ort::value::Tensor::from_array(([1i64], vec![1i32]))?;
        let t_s1 = ort::value::Tensor::from_array((states_shape.to_vec(), s1.to_vec()))?;
        let t_s2 = ort::value::Tensor::from_array((states_shape.to_vec(), s2.to_vec()))?;

        let (logits_out, state1, state2) = {
            let mut dj = lock_session(&self.dj);
            let outs = dj.run(inputs![
                self.dj_in[0].as_str() => t_e,
                self.dj_in[1].as_str() => t_tok,
                self.dj_in[2].as_str() => t_tlen,
                self.dj_in[3].as_str() => t_s1,
                self.dj_in[4].as_str() => t_s2,
            ])?;
            // El decoder_joint expone "outputs" (logits), "output_states_1"/
            // "output_states_2" (prednet LSTM). Se resuelven por nombre (robusto
            // al orden devuelto por `outputs()`). El guard del `dj` mantiene el
            // lifetime de `outs` vigente dentro de este bloque.
            let logits_out = flat_f32(&outs["outputs"]).1;
            let state1 = flat_f32(&outs["output_states_1"]).1;
            (logits_out, state1, flat_f32(&outs["output_states_2"]).1)
        };
        Ok((logits_out, state1, state2))
    }
}

pub(crate) fn names(outputs: &[ort::value::Outlet]) -> Vec<String> {
    outputs.iter().map(|o| o.name().to_string()).collect()
}

fn flat_f32(v: &ort::value::DynValue) -> (Vec<i64>, Vec<f32>) {
    let (shape, data) = v.try_extract_tensor::<f32>().expect("tensor f32");
    (shape.to_vec(), data.to_vec())
}

fn flat_i64(v: &ort::value::DynValue) -> Vec<i64> {
    let (_, data) = v.try_extract_tensor::<i64>().expect("tensor i64");
    data.to_vec()
}

/// Vocabulario: líneas "token índice". Los tokens usan el marcador de
/// sub-palabra `▁` (espacio) de SentencePiece; se pliega a espacio. Todos los
/// índices de 0 a N-1 deben estar definidos: un hueco sería un token inventado
/// en la transcripción. Devuelve los tokens y el índice del blank `<blk>`.
fn parse_vocab(vocab: &str) -> anyhow::Result<(Vec<String>, usize)> {
    let mut slots: Vec<Option<String>> = Vec::new();
    for line in vocab.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let (tok, idx) = line
            .rsplit_once(' ')
            .with_context(|| format!("vocab.txt mal formado (sin espacio separador): {line}"))?;
        let idx: usize = idx.parse().context("índice de vocabulario no numérico")?;
        if idx >= slots.len() {
            slots.resize(idx + 1, None);
        }
        slots[idx] = Some(tok.replace('▁', " "));
    }
    let tokens: Vec<String> = slots
        .into_iter()
        .enumerate()
        .map(|(idx, tok)| tok.with_context(|| format!("vocab.txt no define el índice {idx}")))
        .collect::<anyhow::Result<_>>()?;
    let blank = tokens
        .iter()
        .position(|t| t == "<blk>")
        .context("vocab.txt no contiene el token <blk> (blank)")?;
    Ok((tokens, blank))
}

/// Índice del máximo; `None` si el vector está vacío.
fn argmax(v: &[f32]) -> Option<usize> {
    v.iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
}

/// Toma el lock de una sesión recuperando el guard si un pánico anterior lo
/// envenenó. Es válido porque la sesión no guarda estado mutable entre
/// ejecuciones de `run`: cada transcripción construye sus propios tensores, de
/// modo que un pánico a mitad de una no deja nada a medias para la siguiente.
/// Sin la recuperación, en el daemon (vida larga) un solo pánico haría fallar
/// todas las transcripciones posteriores.
pub(crate) fn lock_session<T>(lock: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn session(path: impl AsRef<Path>) -> anyhow::Result<Session> {
    // rc.13: `Session::builder()` y cada `.with_*` devuelven `Result<SessionBuilder>`.
    let b =
        Session::builder().map_err(|e| anyhow::anyhow!("construcción de la sesión ONNX: {e}"))?;
    let b = b
        .with_optimization_level(GraphOptimizationLevel::Level1)
        .map_err(|e| anyhow::anyhow!("nivel de optimización: {e}"))?;
    // En una sesión en vivo el reconocedor corre a la vez que la síntesis, que
    // usa 4 hilos. Con todos los núcleos y espera activa, sus hilos ocupaban la
    // CPU aun sin trabajo y encarecían la síntesis un 13–24 %; con 4 hilos y
    // sin espera activa, un 5–9 %, y el reconocedor no se hizo más lento en los
    // segmentos de la sesión.
    let b = b
        .with_intra_threads(STT_THREADS)
        .map_err(|e| anyhow::anyhow!("hilos intra-op: {e}"))?;
    let mut b = b
        .with_intra_op_spinning(false)
        .map_err(|e| anyhow::anyhow!("espera activa intra-op: {e}"))?;
    let s = b
        .commit_from_file(path.as_ref())
        .map_err(|e| anyhow::anyhow!("carga del modelo: {e}"))?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_vocab_folds_subword_marker_and_finds_blank() {
        let (tokens, blank) = parse_vocab("<unk> 0\n▁hola 1\n<blk> 2\n").unwrap();
        assert_eq!(tokens, vec!["<unk>", " hola", "<blk>"]);
        assert_eq!(blank, 2);
    }

    #[test]
    fn parse_vocab_fails_on_missing_index() {
        let err = parse_vocab("<unk> 0\n<blk> 2\n").unwrap_err();
        assert!(err.to_string().contains("índice 1"), "{err}");
    }

    #[test]
    fn parse_vocab_fails_without_blank() {
        let err = parse_vocab("<unk> 0\nhola 1\n").unwrap_err();
        assert!(err.to_string().contains("<blk>"), "{err}");
    }

    #[test]
    fn argmax_returns_index_of_max_and_none_when_empty() {
        assert_eq!(argmax(&[0.1, 0.9, 0.3]), Some(1));
        assert_eq!(argmax(&[]), None);
    }

    /// Decodificador simulado con dos tokens (0 y 1) y el blanco (2): escribe el
    /// 0 en el cuadro 0 y después calla mientras arrastre ese estado. Con el
    /// estado nuevo escribe el 1 en el primer cuadro desde `second`.
    fn silent_after_text(
        second: usize,
        starts: &mut Vec<usize>,
    ) -> impl FnMut(usize, usize, &[f32], &[f32]) -> anyhow::Result<DecoderStep> + '_ {
        move |t, last, s1, s2| {
            let fresh = last == 2 && s1.iter().chain(s2).all(|s| *s == 0.0);
            if fresh {
                starts.push(t);
            }
            let token = match (fresh, t) {
                (true, 0) => 0,
                (true, t) if t >= second => 1,
                _ => 2,
            };
            let mut logits = vec![0.0; 3 + 5];
            logits[token] = 1.0;
            // Duración de un cuadro.
            logits[3 + 1] = 1.0;
            Ok((logits, vec![1.0; s1.len()], vec![1.0; s2.len()]))
        }
    }

    #[test]
    fn decoder_starts_over_after_a_pause_and_writes_the_next_sentence() {
        let mut starts = Vec::new();
        let tokens = greedy_tdt(60, 3, 2, silent_after_text(40, &mut starts)).unwrap();
        let written: Vec<_> = tokens.iter().map(|t| (t.id, t.start, t.end)).collect();
        assert_eq!(written, [(0, 0, 1), (1, 40, 41)]);
        // El texto termina en el cuadro 1: el estado nuevo llega 25 después.
        assert_eq!(starts[..2], [0, 1 + RESET_AFTER_FRAMES]);
    }

    #[test]
    fn decoder_keeps_its_state_in_a_short_pause() {
        let mut starts = Vec::new();
        let frames = 1 + RESET_AFTER_FRAMES;
        let tokens = greedy_tdt(frames, 3, 2, silent_after_text(0, &mut starts)).unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(starts, [0]);
    }

    #[test]
    fn group_word_timestamps_merges_subwords_and_uses_frame_period() {
        // El periodo de frame es fijo (80 ms): la escala no depende de la
        // duración del audio ni del número de frames del bloque.
        let emitted = vec![
            (" ho".to_string(), 0, 2),
            ("la".to_string(), 2, 4),
            (" mun".to_string(), 5, 7),
            ("do".to_string(), 7, 10),
        ];
        let words = group_word_timestamps(&emitted, 10, 2.0);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].word, "hola");
        assert_eq!(words[0].start_sec, 0.0);
        assert_eq!(words[0].end_sec, 0.32);
        assert_eq!(words[1].word, "mundo");
        assert_eq!(words[1].start_sec, 0.4);
        assert_eq!(words[1].end_sec, 0.8);
    }

    /// El marcador de palabra puede llegar como token suelto, antes de una
    /// cifra o de una vocal acentuada: la pieza siguiente empieza otra palabra.
    #[test]
    fn group_word_timestamps_keeps_a_standalone_word_marker() {
        let emitted = vec![
            (" tiene".to_string(), 0, 2),
            (" ".to_string(), 3, 3),
            ("12".to_string(), 3, 5),
            (" buen".to_string(), 6, 7),
            (" ".to_string(), 8, 8),
            ("á".to_string(), 8, 9),
            ("nimo".to_string(), 9, 10),
        ];
        let words: Vec<String> = group_word_timestamps(&emitted, 10, 1.0)
            .into_iter()
            .map(|w| w.word)
            .collect();
        assert_eq!(words, vec!["tiene", "12", "buen", "ánimo"]);
    }
}
