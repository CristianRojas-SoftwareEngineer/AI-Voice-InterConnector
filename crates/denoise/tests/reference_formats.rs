// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! La limpieza de una muestra de voz acepta todos los formatos que admite el
//! motor, no solo WAV: decodifica con el decodificador común y remuestrea a
//! 48 kHz antes de limpiar.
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
