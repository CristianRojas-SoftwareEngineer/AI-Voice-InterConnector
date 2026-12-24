// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `df` — Limpiador de ruido por tramas con DPDFNet a 48 kHz.
//!
//! Es el único camino de limpieza: un archivo y el micrófono se limpian igual.
//! El modelo ya deja sin energía lo que hay bajo 70 Hz y las pausas entre −57 y
//! −75 dB, así que no lleva filtros propios antes ni después.

pub mod net;
pub mod stft;

use crate::df::net::DpdfNet;
use crate::df::stft::StreamingStft;
use crate::errors::E;
use crate::models::ModelPaths;
use avi_core::{CleanAudio, DenoiseModel, NoiseCleaner};

/// Parte del original que lleva la señal para reconocer y clonar. Con ruidos
/// reales, la limpia pura sube las palabras erróneas 2,1 puntos (16 personas) y
/// esta mezcla las baja 3,6 (28 personas).
const ORIGINAL_SHARE: f32 = 0.3;

/// Limpiador de una secuencia de audio mono a 48 kHz, con su propia sesión del
/// modelo.
pub struct DpdfCleaner {
    stft: StreamingStft,
    net: DpdfNet,
    /// Muestras recibidas cuya versión limpia aún no ha salido.
    original: Vec<f32>,
}

impl DpdfCleaner {
    pub fn load(model: &ModelPaths) -> Result<Self, E> {
        Ok(Self {
            stft: StreamingStft::default(),
            net: DpdfNet::load(model)?,
            original: Vec::new(),
        })
    }

    /// Recibe el bloque siguiente y devuelve lo que ya está limpio.
    pub fn push(&mut self, block: &[f32]) -> Result<CleanAudio, E> {
        self.original.extend_from_slice(block);
        let voice = self
            .stft
            .push(block, &mut |spectrum| self.net.process(spectrum))?;
        Ok(with_original(voice, &mut self.original))
    }

    /// Cierra la secuencia y devuelve el audio que quedaba retenido.
    pub fn finish(mut self) -> Result<CleanAudio, E> {
        let voice = self
            .stft
            .finish(&mut |spectrum| self.net.process(spectrum))?;
        Ok(with_original(voice, &mut self.original))
    }
}

/// Mezcla `voice` con las muestras de `original` que le corresponden, que son
/// las primeras, y las retira.
fn with_original(voice: Vec<f32>, original: &mut Vec<f32>) -> CleanAudio {
    let for_models = voice
        .iter()
        .zip(original.drain(..voice.len()))
        .map(|(clean, original)| clean * (1.0 - ORIGINAL_SHARE) + original * ORIGINAL_SHARE)
        .collect();
    CleanAudio { voice, for_models }
}

impl NoiseCleaner for DpdfCleaner {
    fn push(&mut self, block: &[f32]) -> anyhow::Result<CleanAudio> {
        Ok(DpdfCleaner::push(self, block)?)
    }

    fn finish(self: Box<Self>) -> anyhow::Result<CleanAudio> {
        Ok(DpdfCleaner::finish(*self)?)
    }
}

impl DenoiseModel for ModelPaths {
    fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>> {
        Ok(Box::new(DpdfCleaner::load(self)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_get_the_voice_with_a_share_of_the_aligned_original() {
        let mut original = vec![1.0, 0.0, 0.5];
        let audio = with_original(vec![0.0, 1.0], &mut original);
        assert_eq!(audio.voice, [0.0, 1.0]);
        assert_eq!(audio.for_models, [0.3, 0.7]);
        assert_eq!(original, [0.5]);
    }
}
