// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! Limpiador con el modelo real: coincide con las referencias congeladas, no
//! depende del tamaño de los bloques y conserva el final del audio.

#[path = "common/si_sdr.rs"]
mod si_sdr;

use avi_core::CleanAudio;
use denoise::df::DpdfCleaner;
use denoise::models::resolve_model;
use hound::WavReader;
use si_sdr::si_sdr;
use std::path::Path;

fn cleaner() -> DpdfCleaner {
    let model = resolve_model().expect("el modelo DPDFNet está provisionado");
    DpdfCleaner::load(&model).expect("el modelo DPDFNet carga")
}

fn clean(samples: &[f32], block: usize) -> CleanAudio {
    let mut cleaner = cleaner();
    let mut audio = CleanAudio::default();
    for block in samples.chunks(block) {
        audio.append(cleaner.push(block).expect("limpieza de un bloque"));
    }
    audio.append(cleaner.finish().expect("cierre de la limpieza"));
    audio
}

fn read(name: &str) -> Vec<f32> {
    let path = Path::new("tests/data").join(name);
    WavReader::open(&path)
        .unwrap_or_else(|e| panic!("falta {}: {e}", path.display()))
        .samples::<i16>()
        .map(|s| f32::from(s.expect("muestra legible")) / 32768.0)
        .collect()
}

/// La salida coincide con la referencia congelada. La tolerancia cubre el
/// redondeo entre versiones de ONNX Runtime y procesadores, no otro audio.
#[test]
#[ignore = "requiere modelo DPDFNet aprovisionado"]
fn output_matches_the_frozen_references() {
    for (noisy, reference) in [
        ("voz_noisy.wav", "referencia_dpdfnet.wav"),
        ("voz65s_noisy.wav", "referencia65s_dpdfnet.wav"),
    ] {
        let parity = si_sdr(&read(reference), &clean(&read(noisy), 48_000).voice);
        assert!(parity >= 60.0, "{noisy}: paridad de {parity:.2} dB");
    }
}

#[test]
#[ignore = "requiere modelo DPDFNet aprovisionado"]
fn cleaning_brings_the_voice_closer_to_the_clean_one() {
    let (voice, noisy) = (read("voz_clean.wav"), read("voz_noisy.wav"));
    let gain = si_sdr(&voice, &clean(&noisy, 48_000).voice) - si_sdr(&voice, &noisy);
    assert!(gain >= 5.0, "mejora de {gain:.2} dB");
}

#[test]
#[ignore = "requiere modelo DPDFNet aprovisionado"]
fn block_size_does_not_change_the_output() {
    let noisy = read("voz_noisy.wav");
    let whole = clean(&noisy, noisy.len());
    assert_eq!(whole.voice.len(), noisy.len());
    assert_eq!(whole.for_models.len(), noisy.len());
    for block in [480, 1_234] {
        assert!(clean(&noisy, block) == whole, "bloques de {block}");
    }
}

/// La voz que llega hasta la última muestra se conserva entera: los últimos
/// 40 ms no se pierden aunque el modelo los retenga hasta el cierre.
#[test]
#[ignore = "requiere modelo DPDFNet aprovisionado"]
fn the_end_of_the_audio_is_kept() {
    let voice = read("voz_clean.wav");
    // El corte cae en plena voz: la ventana de 40 ms con más energía.
    let energy = |end: usize| voice[end - 1_920..end].iter().map(|s| s * s).sum::<f32>();
    let end = (48_000..=voice.len())
        .step_by(480)
        .max_by(|a, b| energy(*a).total_cmp(&energy(*b)))
        .unwrap();
    let cleaned = clean(&voice[..end], 4_800).voice;
    assert_eq!(cleaned.len(), end);
    let kept = cleaned[end - 1_920..].iter().map(|s| s * s).sum::<f32>() / energy(end);
    assert!(
        kept > 0.25,
        "del final queda un {:.0} % de energía",
        kept * 100.0
    );
}
