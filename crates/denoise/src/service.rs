// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Limpieza en memoria para la transcripción, el doblaje y la clonación de voz.
//!
//! No descarga el modelo: exige que `setup` lo haya provisionado y comprueba su
//! integridad antes de tocar el audio. Si falta, la operación falla; nunca
//! continúa con el audio sin limpiar.

use crate::clarity;
use crate::df::DpdfCleaner;
use crate::errors::E;
use crate::models::resolve_model;
use avi_core::engine::ENGINE_SAMPLE_RATE;
use avi_core::{CleanAudio, CLEANER_SAMPLE_RATE};
use std::path::Path;

/// Limpia PCM16 mono a 48 kHz y lo devuelve a 16 kHz, listo para reconocer.
pub fn clean_for_recognition(pcm48: &[i16]) -> Result<Vec<i16>, E> {
    let samples: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    let clean = clean(&samples)?;
    resample(&clean.for_recognizer, CLEANER_SAMPLE_RATE, 16_000)
        .map(|samples| avi_audio::f32_to_i16(&samples))
}

/// Limpia una muestra de voz en cualquier formato admitido (WAV, FLAC, MP3, Ogg
/// Vorbis o M4A) y escribe en `output` el WAV PCM16 mono a la frecuencia del
/// motor de voz con el que se crea la voz. Va la voz limpia, sin nada del
/// original, porque el motor toma el ruido de la muestra por parte del timbre y lo
/// repite en cada frase; y si la grabación suena apagada, con su claridad
/// recuperada, porque también copia eso.
pub fn clean_voice_sample(input: &Path, output: &Path) -> Result<(), E> {
    let sample = avi_audio::reference::decode_reference_file(input).map_err(|e| match e {
        avi_audio::reference::ReferenceError::Invalid(detail) => E::EInvalidInput(detail),
        avi_audio::reference::ReferenceError::Io(e) => E::EIo(e),
    })?;
    let samples = resample(&sample.mono, sample.sample_rate, CLEANER_SAMPLE_RATE)?;
    let clean = clean(&samples)?;
    let voice = clarity::restore(resample(
        &clean.voice,
        CLEANER_SAMPLE_RATE,
        ENGINE_SAMPLE_RATE,
    )?);
    let wav = avi_audio::encode_pcm_mono_wav(&avi_audio::f32_to_i16(&voice), ENGINE_SAMPLE_RATE)
        .map_err(|e| E::EIo(std::io::Error::other(e)))?;
    std::fs::write(output, wav).map_err(E::EIo)
}

fn clean(samples48: &[f32]) -> Result<CleanAudio, E> {
    if samples48.is_empty() {
        return Err(E::EInvalidInput(
            "El audio de entrada está vacío.".to_string(),
        ));
    }
    let mut cleaner = DpdfCleaner::new(&resolve_model()?);
    let mut audio = cleaner.push(samples48);
    audio.append(cleaner.finish());
    Ok(audio)
}

fn resample(samples: &[f32], from_rate: u32, to_rate: u32) -> Result<Vec<f32>, E> {
    avi_audio::resample_antialias(samples, from_rate, to_rate).map_err(|e| match e {
        avi_audio::WavLoadError::Io(e) => E::EIo(e),
        e => E::EInvalidInput(e.to_string()),
    })
}
