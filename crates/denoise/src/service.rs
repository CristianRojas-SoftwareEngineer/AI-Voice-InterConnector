// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Limpieza para la transcripción, el doblaje y la clonación de voz.
//!
//! No descarga el modelo: `ServiceModels::resolve` exige que `setup` lo haya
//! provisionado y comprueba su integridad antes de tocar el audio. La conversión
//! a y desde 48 kHz, la frecuencia del modelo, usa el remuestreador antialias de
//! `avi-audio`.

use crate::df::DpdfCleaner;
use crate::errors::E;
use crate::models::{resolve_model, ModelPaths};
use avi_core::CLEANER_SAMPLE_RATE;
use std::path::Path;

/// Modelo ya resuelto y verificado. Mantenerlo evita repetir el hash del
/// artefacto entre la resolución y la inferencia del mismo trabajo.
#[derive(Clone, Debug)]
pub struct ServiceModels {
    model: ModelPaths,
}

impl ServiceModels {
    /// Resuelve el modelo provisionado y comprueba su huella. Una ausencia o una
    /// corrupción se devuelven como `EModelMissing`.
    pub fn resolve() -> Result<Self, E> {
        Ok(Self {
            model: resolve_model()?,
        })
    }

    /// Limpia un audio de referencia en cualquier formato admitido (WAV, FLAC,
    /// MP3, Ogg Vorbis o M4A) y lo escribe como WAV PCM16 mono a `output_rate`.
    pub fn denoise_reference_file(
        &self,
        input: &Path,
        output: &Path,
        output_rate: u32,
        _work_dir: &Path,
    ) -> Result<(), E> {
        let decoded = avi_audio::reference::decode_reference_file(input).map_err(|e| match e {
            avi_audio::reference::ReferenceError::Invalid(detail) => E::EInvalidInput(detail),
            avi_audio::reference::ReferenceError::Io(e) => E::EIo(e),
        })?;
        let clean = self.clean(&decoded.mono, decoded.sample_rate, output_rate)?;
        let wav = avi_audio::encode_pcm_mono_wav(&avi_audio::f32_to_i16(&clean), output_rate)
            .map_err(|e| E::EIo(std::io::Error::other(e)))?;
        std::fs::write(output, wav).map_err(E::EIo)
    }

    /// Limpia PCM16 mono a `sample_rate` y lo devuelve en la misma frecuencia.
    pub fn denoise_pcm16_mono(
        &self,
        pcm: &[i16],
        sample_rate: u32,
        _work_dir: &Path,
    ) -> Result<Vec<i16>, E> {
        let samples: Vec<f32> = pcm.iter().map(|s| f32::from(*s) / 32768.0).collect();
        let clean = self.clean(&samples, sample_rate, sample_rate)?;
        Ok(avi_audio::f32_to_i16(&clean))
    }

    fn clean(&self, samples: &[f32], from_rate: u32, to_rate: u32) -> Result<Vec<f32>, E> {
        if samples.is_empty() {
            return Err(E::EInvalidInput(
                "El audio de entrada está vacío".to_string(),
            ));
        }
        let mut cleaner = DpdfCleaner::load(&self.model)?;
        let mut audio = cleaner.push(&resample(samples, from_rate, CLEANER_SAMPLE_RATE)?)?;
        audio.append(cleaner.finish()?);
        resample(&audio.for_models, CLEANER_SAMPLE_RATE, to_rate)
    }
}

fn resample(samples: &[f32], from_rate: u32, to_rate: u32) -> Result<Vec<f32>, E> {
    avi_audio::resample_antialias(samples, from_rate, to_rate).map_err(|e| match e {
        avi_audio::WavLoadError::Io(e) => E::EIo(e),
        e => E::EInvalidInput(e.to_string()),
    })
}
