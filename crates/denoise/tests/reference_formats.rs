// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! La limpieza de una muestra de voz acepta todos los formatos que admite el
//! motor, no solo WAV: decodifica con el decodificador común y remuestrea a
//! 48 kHz antes de limpiar. Lo que sale no conserva el ruido, porque el motor de
//! voz lo tomaría por parte del timbre y lo repetiría en cada frase.
//!
//! Usa el modelo DPDFNet real, así que corre en la puerta de recursos.

use denoise::service::clean_voice_sample;
use std::path::Path;

/// La limpieza de la muestra FLAC versionada produce un WAV de 24 kHz, mono y
/// 16 bits, con la duración del segundo original.
#[test]
#[ignore = "requiere el modelo DPDFNet provisionado por setup"]
fn voice_sample_accepts_flac() {
    let sample = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/assets/reference-formats/sample.flac"
    ));
    let output = std::env::temp_dir().join(format!("avi-clean-flac-{}.wav", std::process::id()));
    clean_voice_sample(sample, &output).expect("limpiar la muestra FLAC");

    let reader = hound::WavReader::open(&output).expect("abrir el WAV limpio");
    let spec = reader.spec();
    assert_eq!(spec.sample_rate, 24_000, "el WAV limpio va a 24 kHz");
    assert_eq!(spec.channels, 1, "el WAV limpio es mono");
    assert_eq!(spec.bits_per_sample, 16, "el WAV limpio es PCM16");
    let frames = reader.duration();
    assert!(
        (21_600..=26_400).contains(&frames),
        "el WAV limpio debe durar ~1 s a 24 kHz; tiene {frames} tramas"
    );
    let _ = std::fs::remove_file(&output);
}

/// Un segundo de ruido solo, seguido de la voz con ese mismo ruido: en la muestra
/// limpia, de ese primer segundo queda menos de una milésima de la energía.
#[test]
#[ignore = "requiere el modelo DPDFNet provisionado por setup"]
fn voice_sample_keeps_no_background_noise() {
    let read = |name: &str| -> Vec<f32> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name);
        let mut reader = hound::WavReader::open(path).expect("audio de prueba");
        let samples = reader.samples::<i16>();
        samples.map(|s| f32::from(s.unwrap()) / 32768.0).collect()
    };
    let (voice, noisy) = (read("voz_clean.wav"), read("voz_noisy.wav"));
    let noise: Vec<f32> = noisy.iter().zip(&voice).map(|(n, v)| n - v).collect();
    let sample = [&noise[..48_000], &noisy].concat();

    let dir = std::env::temp_dir();
    let input = dir.join(format!("avi-noisy-sample-{}.wav", std::process::id()));
    let output = dir.join(format!("avi-noisy-clean-{}.wav", std::process::id()));
    let wav = avi_audio::encode_pcm_mono_wav(&avi_audio::f32_to_i16(&sample), 48_000);
    std::fs::write(&input, wav.expect("codificar la muestra")).expect("escribir la muestra");
    clean_voice_sample(&input, &output).expect("limpiar la muestra ruidosa");
    let mut reader = hound::WavReader::open(&output).expect("abrir el WAV limpio");
    let clean: Vec<f32> = reader
        .samples::<i16>()
        .map(|s| f32::from(s.unwrap()) / 32768.0)
        .collect();
    let _ = std::fs::remove_file(&input);
    let _ = std::fs::remove_file(&output);

    let power = |x: &[f32]| x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32;
    // El modelo tarda unas décimas en reconocer el ruido.
    let left = power(&clean[12_000..23_000]) / power(&noise[24_000..46_000]);
    assert!(left < 0.001, "queda un {:.2} % del ruido", left * 100.0);
}
