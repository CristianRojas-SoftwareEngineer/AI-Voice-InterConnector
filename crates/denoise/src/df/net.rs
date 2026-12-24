// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `df::net` — Sesión de ONNX Runtime e inferencia por tramas de DPDFNet.
//!
//! Interfaz del modelo, un solo grafo con estado:
//! - entrada `spec`: f32 [1, 1, 481, 2], el espectro de una trama (real, imaginaria);
//! - entrada `state_in`: f32 [`state_size`], el estado que dejó la trama anterior;
//! - salidas: el espectro limpio y el estado siguiente, con las mismas formas.
//!
//! El estado inicial sale de los metadatos `erb_norm_init` y `spec_norm_init` del
//! propio archivo, así que no hay constantes numéricas aquí.

use crate::df::stft::{FFT_SIZE, HOP_SIZE, NB_BINS, SR};
use crate::errors::E;
use crate::models::ModelPaths;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::TensorRef;
use rustfft::num_complex::Complex32;

/// Modelo cargado y su estado, para una sola secuencia de audio.
pub struct DpdfNet {
    session: Session,
    state: Vec<f32>,
}

impl DpdfNet {
    /// Carga el modelo en un hilo: con más no va más rápido y quita núcleos al
    /// reconocedor y a la síntesis durante la sesión en vivo.
    pub fn load(model: &ModelPaths) -> Result<Self, E> {
        // ONNX Runtime se carga una sola vez por proceso y de forma explícita: si
        // `ort` la buscara por su cuenta no encontraría la librería del paquete y
        // terminaría el proceso sin devolver error.
        avi_shared::onnx_runtime::ensure_onnx_runtime()
            .map_err(|e| E::EOnnxRuntimeUnavailable(e.to_string()))?;
        let failed = |e: String| {
            E::EModelMissing(format!("No se pudo cargar {}: {e}", model.onnx.display()))
        };
        let session = Session::builder()
            .map_err(|e| failed(e.to_string()))?
            .with_optimization_level(GraphOptimizationLevel::Level3)
            .map_err(|e| failed(e.to_string()))?
            .with_intra_threads(1)
            .map_err(|e| failed(e.to_string()))?
            .commit_from_file(&model.onnx)
            .map_err(|e| failed(e.to_string()))?;
        let state = initial_state(&session).map_err(failed)?;
        Ok(Self { session, state })
    }

    /// Limpia el espectro de la trama siguiente, en el sitio.
    pub fn process(&mut self, spectrum: &mut [Complex32]) -> Result<(), E> {
        let failed =
            |e: ort::Error| E::EInferenceFailed(format!("Falló la limpieza de ruido: {e}"));
        let mut spec = [0.0_f32; NB_BINS * 2];
        for (pair, bin) in spec.chunks_exact_mut(2).zip(spectrum.iter()) {
            pair.copy_from_slice(&[bin.re, bin.im]);
        }
        let spec_in = TensorRef::from_array_view(([1usize, 1, NB_BINS, 2], spec.as_slice()))
            .map_err(failed)?;
        let state_in = TensorRef::from_array_view(([self.state.len()], self.state.as_slice()))
            .map_err(failed)?;
        let outputs = self
            .session
            .run(ort::inputs!["spec" => spec_in, "state_in" => state_in])
            .map_err(failed)?;
        let (_, clean) = outputs[0].try_extract_tensor::<f32>().map_err(failed)?;
        let (_, state) = outputs[1].try_extract_tensor::<f32>().map_err(failed)?;
        if clean.len() != spec.len() || state.len() != self.state.len() {
            return Err(E::EInferenceFailed(format!(
                "El modelo de limpieza devolvió {} y {} valores en vez de {} y {}.",
                clean.len(),
                state.len(),
                spec.len(),
                self.state.len()
            )));
        }
        for (bin, pair) in spectrum.iter_mut().zip(clean.chunks_exact(2)) {
            *bin = Complex32::new(pair[0], pair[1]);
        }
        self.state.copy_from_slice(state);
        Ok(())
    }
}

/// Comprueba que el modelo es el que espera la STFT y construye su estado
/// inicial.
fn initial_state(session: &Session) -> Result<Vec<f32>, String> {
    let metadata = session.metadata().map_err(|e| e.to_string())?;
    let text = |key: &str| {
        metadata
            .custom(key)
            .ok_or_else(|| format!("falta el metadato '{key}'"))
    };
    let number = |key: &str| -> Result<usize, String> {
        text(key)?
            .trim()
            .parse()
            .map_err(|_| format!("el metadato '{key}' no es un número"))
    };
    let vector = |key: &str| -> Result<Vec<f32>, String> {
        text(key)?
            .split(',')
            .map(|value| value.trim().parse())
            .collect::<Result<_, _>>()
            .map_err(|_| format!("el metadato '{key}' no es una lista de números"))
    };
    for (key, expected) in [
        ("sample_rate", SR),
        ("n_fft", FFT_SIZE),
        ("hop_length", HOP_SIZE),
        ("freq_bins", NB_BINS),
    ] {
        let found = number(key)?;
        if found != expected {
            return Err(format!("'{key}' vale {found} y se esperaba {expected}"));
        }
    }
    let bands = vector("erb_norm_init")?;
    let spectrum = vector("spec_norm_init")?;
    if bands.len() != number("erb_norm_state_size")?
        || spectrum.len() != number("spec_norm_state_size")?
    {
        return Err("el estado inicial no tiene el tamaño declarado".to_string());
    }
    let mut state = [bands, spectrum].concat();
    let size = number("state_size")?;
    if state.len() > size {
        return Err("el estado inicial no cabe en el estado declarado".to_string());
    }
    state.resize(size, 0.0);
    Ok(state)
}
