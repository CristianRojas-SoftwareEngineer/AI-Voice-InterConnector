// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! El denoise de una referencia de clonado acepta todos los formatos que
//! admite el motor, no solo WAV: decodifica con el decodificador común y
//! remuestrea a 48 kHz antes de limpiar.
//!
//! Usa el modelo DPDFNet real, así que corre en la puerta de recursos.

use denoise::service::ServiceModels;
use std::path::PathBuf;

/// La limpieza de la muestra FLAC versionada produce un WAV de 24 kHz, mono y
/// 16 bits, con una duración próxima al segundo original.
#[test]
#[ignore = "requiere el modelo DPDFNet provisionado por setup"]
fn denoise_reference_accepts_flac() {
    let sample = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/assets/reference-formats/sample.flac"
    ));
    assert!(sample.is_file(), "falta la muestra {sample:?}");

    let work_dir =
        std::env::temp_dir().join(format!("avi-denoise-flac-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work_dir);
    std::fs::create_dir_all(&work_dir).expect("crear el directorio de trabajo");
    let output = work_dir.join("clean.wav");

    let models = ServiceModels::resolve().expect("resolver el modelo de limpieza");
    models
        .denoise_reference_file(&sample, &output, 24_000, &work_dir)
        .expect("limpiar la referencia FLAC");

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

    let _ = std::fs::remove_dir_all(&work_dir);
}
