// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Detección de actividad de voz con Silero VAD v6.3 vía `ort`/ONNX Runtime.
//!
//! El modelo procesa ventanas de 512 muestras a 16 kHz y es recurrente: arrastra
//! un estado `[2, 1, 128]` y las últimas 64 muestras de la ventana anterior como
//! contexto. Ese estado vive en cada detector, de modo que varias secuencias de
//! audio independientes comparten los pesos del modelo sin mezclar su estado.

use std::path::Path;

use anyhow::Context;
use ort::inputs;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::Tensor;

use avi_core::engine::{VadModel, VoiceActivityDetector};

/// Muestras de audio por ventana que consume el modelo a 16 kHz.
const WINDOW_LEN: usize = 512;
/// Muestras finales de la ventana anterior que se anteponen a la siguiente.
const CONTEXT_LEN: usize = 64;
/// Elementos del estado recurrente `[2, 1, 128]`.
const STATE_LEN: usize = 2 * 128;
/// Tasa de muestreo que se declara al modelo.
const SAMPLE_RATE: i64 = 16_000;

/// Modelo Silero VAD cargado desde un archivo ONNX.
///
/// Guarda la ruta del modelo: cada detector construye su propia sesión, así que
/// los detectores no comparten estado ni se bloquean entre sí.
pub struct SileroVadModel {
    model_path: std::path::PathBuf,
}

impl SileroVadModel {
    /// Inicializa ONNX Runtime y comprueba que el modelo en `model_path` carga.
    pub fn new(model_path: impl AsRef<Path>) -> anyhow::Result<Self> {
        avi_shared::onnx_runtime::ensure_onnx_runtime()?;
        let model_path = model_path.as_ref().to_path_buf();
        session(&model_path).context("fallo al cargar el modelo Silero VAD")?;
        Ok(Self { model_path })
    }
}

impl VadModel for SileroVadModel {
    fn detector(&self) -> anyhow::Result<Box<dyn VoiceActivityDetector>> {
        let session = session(&self.model_path).context("fallo al crear la sesión Silero VAD")?;
        Ok(Box::new(SileroDetector {
            session,
            state: vec![0f32; STATE_LEN],
            context: vec![0f32; CONTEXT_LEN],
        }))
    }
}

/// Detector con sesión y estado recurrente propios.
struct SileroDetector {
    session: Session,
    state: Vec<f32>,
    context: Vec<f32>,
}

impl VoiceActivityDetector for SileroDetector {
    fn window_len(&self) -> usize {
        WINDOW_LEN
    }

    fn speech_probability(&mut self, window: &[f32]) -> anyhow::Result<f32> {
        anyhow::ensure!(
            window.len() == WINDOW_LEN,
            "la ventana debe tener {WINDOW_LEN} muestras, recibió {}",
            window.len()
        );
        let mut input = Vec::with_capacity(CONTEXT_LEN + WINDOW_LEN);
        input.extend_from_slice(&self.context);
        input.extend_from_slice(window);

        let t_input = Tensor::from_array(([1i64, (CONTEXT_LEN + WINDOW_LEN) as i64], input))?;
        let t_state = Tensor::from_array(([2i64, 1, 128], self.state.clone()))?;
        // `sr` es un escalar i64 (tensor de rango 0).
        let t_sr = Tensor::from_array(([0i64; 0], vec![SAMPLE_RATE]))?;

        let outputs = self.session.run(inputs![
            "input" => t_input,
            "state" => t_state,
            "sr" => t_sr,
        ])?;
        let (_, probability) = outputs["output"].try_extract_tensor::<f32>()?;
        let probability = *probability
            .first()
            .context("la salida `output` de Silero VAD está vacía")?;
        let (_, next_state) = outputs["stateN"].try_extract_tensor::<f32>()?;
        anyhow::ensure!(
            next_state.len() == STATE_LEN,
            "el estado `stateN` tiene {} elementos, se esperaban {STATE_LEN}",
            next_state.len()
        );
        self.state.copy_from_slice(next_state);
        self.context
            .copy_from_slice(&window[WINDOW_LEN - CONTEXT_LEN..]);
        Ok(probability)
    }

    fn reset(&mut self) {
        self.state.fill(0.0);
        self.context.fill(0.0);
    }
}

/// Sesión ONNX de un detector: un solo hilo intraoperación, porque el modelo es
/// diminuto y el paralelismo costaría más de lo que aporta.
fn session(path: &Path) -> anyhow::Result<Session> {
    let b =
        Session::builder().map_err(|e| anyhow::anyhow!("construcción de la sesión ONNX: {e}"))?;
    let b = b
        .with_optimization_level(GraphOptimizationLevel::Level1)
        .map_err(|e| anyhow::anyhow!("nivel de optimización: {e}"))?;
    let mut b = b
        .with_intra_threads(1)
        .map_err(|e| anyhow::anyhow!("hilos intra-op: {e}"))?;
    b.commit_from_file(path)
        .map_err(|e| anyhow::anyhow!("carga del modelo: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Carga el modelo desde la raíz de modelos que provisiona `setup`.
    fn load_model() -> SileroVadModel {
        let dir = avi_store::ModelStore::new()
            .expect("la raíz de modelos debe resolverse")
            .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
            .expect("Silero VAD debe tener un pin");
        SileroVadModel::new(dir.join(avi_shared::paths::SILERO_VAD_MODEL_FILE))
            .expect("el modelo Silero VAD debe cargar")
    }

    /// Probabilidades por ventana de 512 muestras de toda la señal.
    fn probabilities(detector: &mut dyn VoiceActivityDetector, pcm: &[f32]) -> Vec<f32> {
        pcm.chunks_exact(detector.window_len())
            .map(|w| {
                detector
                    .speech_probability(w)
                    .expect("la inferencia debe completarse")
            })
            .collect()
    }

    fn mean(values: &[f32]) -> f32 {
        values.iter().sum::<f32>() / values.len() as f32
    }

    #[test]
    fn new_with_nonexistent_path_returns_err() {
        assert!(SileroVadModel::new("path/that/does/not/exist/silero.onnx").is_err());
    }

    /// El silencio inicial puntúa por debajo de 0,5, el habla por encima, y dos
    /// pasadas separadas por `reset` dan resultados idénticos.
    #[test]
    #[ignore = "requiere el modelo Silero VAD (setup)"]
    fn silero_separates_silence_from_speech_and_reset_is_deterministic() {
        let wav = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../denoise/tests/data/voz_clean.wav");
        let pcm: Vec<f32> = avi_audio::load_wav_16k_mono_pcm(&wav)
            .expect("el WAV debe cargarse")
            .iter()
            .map(|&s| f32::from(s) / 32768.0)
            .collect();

        let model = load_model();
        let mut detector = model.detector().expect("el detector debe crearse");
        assert_eq!(detector.window_len(), 512);
        assert!(detector.speech_probability(&[0.0; 100]).is_err());

        let first = probabilities(detector.as_mut(), &pcm);
        detector.reset();
        let second = probabilities(detector.as_mut(), &pcm);
        assert_eq!(first, second, "tras `reset` el resultado debe ser idéntico");

        // El fixture empieza con unas 9 ventanas (~0,29 s) de silencio y el
        // habla arranca a partir de la ventana 10, ya sostenida hasta el final.
        let silence_mean = mean(&first[..9]);
        let speech_mean = mean(&first[10..]);
        eprintln!("media silencio {silence_mean:.4}, media habla {speech_mean:.4}");
        assert!(silence_mean < 0.5, "silencio: {silence_mean}");
        assert!(speech_mean > 0.5, "habla: {speech_mean}");
    }
}
