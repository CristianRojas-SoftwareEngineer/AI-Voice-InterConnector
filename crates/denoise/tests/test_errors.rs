// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! Test de errores y taxonomía de salidas.
//!
//! Requiere el FFmpeg fijado en `PATH` (para probe; `cargo xtask resource-gate`
//! lo antepone). No necesita red ni modelo.

#[path = "common/ffmpeg.rs"]
mod ffmpeg;

use clap::Parser;
use denoise::cli::{
    execute, expand_inputs, process_batch, resolve_outputs, BatchOutcome, BatchParams, Cli,
    ResolvedItem,
};
use denoise::errors::E;
use denoise::ffmpeg_io::{probe, StreamKind};
use denoise::preset::Preset;
use ffmpeg::pinned_ffmpeg;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Parser)]
struct TestCli {
    #[command(flatten)]
    cli: Cli,
}

#[test]
fn test_no_audio_error() {
    let ffmpeg = pinned_ffmpeg();
    let tmp_dir = std::env::temp_dir().join("denoise_err_no_audio");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let video_no_audio = tmp_dir.join("silent.mp4");
    // Generar video sintético de 1s sin audio
    let status = Command::new(&ffmpeg)
        .arg("-y")
        .arg("-v")
        .arg("error")
        .arg("-f")
        .arg("lavfi")
        .arg("-i")
        .arg("testsrc=size=320x240:rate=10:duration=1")
        .arg("-c:v")
        .arg("libx264")
        .arg("-pix_fmt")
        .arg("yuv420p")
        .arg(&video_no_audio)
        .status()
        .expect("Generar video sin audio");

    assert!(status.success());

    let res = probe(&ffmpeg, &video_no_audio);
    assert!(res.is_err());
    match res.unwrap_err() {
        E::ENoAudio => {}
        err => panic!("Esperado ENoAudio, obtenido: {:?}", err),
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_invalid_input_error() {
    let ffmpeg = pinned_ffmpeg();
    let tmp_dir = std::env::temp_dir().join("denoise_err_invalid_input");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    // 1. Archivo 0B
    let zero_file = tmp_dir.join("empty.mp4");
    File::create(&zero_file).unwrap();
    let res_zero = probe(&ffmpeg, &zero_file);
    assert!(res_zero.is_err());
    let zero_error = res_zero.unwrap_err().to_cli_error();
    assert_eq!(zero_error.reason, "invalid_audio");
    assert_eq!(zero_error.code.code(), 2);

    // 2. Ruta inexistente: `audio_not_found` con código 3, como en `transcribe` y `dub`.
    let non_existent = tmp_dir.join("missing.mp4");
    let res_missing = expand_inputs(&[non_existent], false, None, "_denoised", false, &tmp_dir);
    assert!(res_missing.is_err());
    let missing_error = res_missing.unwrap_err().to_cli_error();
    assert_eq!(missing_error.reason, "audio_not_found");
    assert_eq!(missing_error.code.code(), 3);

    // 3. Extensión no soportada
    let unsupported = tmp_dir.join("document.pdf");
    File::create(&unsupported).unwrap();
    let res_unsupp = expand_inputs(&[unsupported], false, None, "_denoised", false, &tmp_dir);
    assert!(res_unsupp.is_err());
    let unsupported_error = res_unsupp.unwrap_err().to_cli_error();
    assert_eq!(unsupported_error.reason, "invalid_audio");
    assert_eq!(unsupported_error.code.code(), 2);

    // 4. Archivo corrupto (sin streams de medios) con extensión soportada
    let corrupt = tmp_dir.join("corrupt.mp4");
    fs::write(&corrupt, b"esto no es un contenedor de medios").unwrap();
    let res_corrupt = probe(&ffmpeg, &corrupt);
    assert!(res_corrupt.is_err());
    match res_corrupt.unwrap_err() {
        E::EInvalidInput(_) => {}
        err => panic!("Esperado EInvalidInput para corrupto, obtenido: {:?}", err),
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_audio_only_input_accepted() {
    let ffmpeg = pinned_ffmpeg();
    let tmp_dir = std::env::temp_dir().join("denoise_err_audio_only");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    // Solo audio es una entrada válida y se clasifica como StreamKind::Audio
    let audio_only = tmp_dir.join("audio.mp4");
    let status = Command::new(&ffmpeg)
        .arg("-y")
        .arg("-v")
        .arg("error")
        .arg("-f")
        .arg("lavfi")
        .arg("-i")
        .arg("sine=frequency=440:sample_rate=48000:duration=1")
        .arg("-c:a")
        .arg("aac")
        .arg(&audio_only)
        .status()
        .expect("Generar solo-audio");
    assert!(status.success());

    let res_audio =
        probe(&ffmpeg, &audio_only).expect("Un archivo de solo audio debe ser aceptado");
    assert_eq!(res_audio.stream_kind, StreamKind::Audio);

    let _ = fs::remove_dir_all(&tmp_dir);
}

/// `reason` con el que la CLI rechaza `args` sobre una entrada que no existe.
fn rejection(args: &[&str]) -> String {
    let args = ["denoise", "no-existe.wav"].iter().chain(args);
    let cli = TestCli::try_parse_from(args)
        .expect("argumentos válidos")
        .cli;
    execute(cli, false, &AtomicBool::new(false))
        .expect_err("la entrada no existe")
        .reason
        .to_string()
}

/// Un valor fuera de rango es un error de uso, y sale antes de mirar la entrada. Uno
/// dentro del rango, extremos incluidos, pasa la validación y llega a la entrada.
#[test]
fn test_numeric_options_are_validated_before_the_input() {
    for (option, rejected, accepted) in [
        ("--audio-bitrate", ["63", "321"], ["64", "320"]),
        ("--dry-blend", ["-0.01", "1.01"], ["0", "1"]),
        ("--pause-gate-db", ["-40.1", "0.1"], ["-40", "0"]),
        ("--target-lufs", ["-36.1", "-11.9"], ["-36", "-12"]),
    ] {
        for value in rejected {
            let arg = format!("{option}={value}");
            assert_eq!(rejection(&[&arg]), "usage_error", "{arg}");
        }
        for value in accepted {
            let arg = format!("{option}={value}");
            assert_eq!(rejection(&[&arg]), "audio_not_found", "{arg}");
        }
    }
}

/// En lote, el error representativo es el primero que no es de la clase de
/// entrada: un archivo corrupto (`invalid_audio`, 2) seguido de uno válido sin
/// modelo (`model_missing`, 4) sale con el `reason` y el código del modelo.
#[test]
fn test_batch_exit_code_follows_the_representative_reason() {
    let ffmpeg = pinned_ffmpeg();
    let tmp_dir = std::env::temp_dir().join("denoise_err_batch_code");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let corrupt = tmp_dir.join("a_corrupt.wav");
    fs::write(&corrupt, b"esto no es un contenedor de medios").unwrap();
    let valid = tmp_dir.join("b_valid.wav");
    let status = Command::new(&ffmpeg)
        .args(["-y", "-v", "error", "-f", "lavfi", "-i"])
        .arg("sine=frequency=440:sample_rate=48000:duration=1")
        .arg(&valid)
        .status()
        .expect("Generar WAV válido");
    assert!(status.success());

    let items: Vec<ResolvedItem> = [&corrupt, &valid]
        .into_iter()
        .map(|input| ResolvedItem {
            input: input.clone(),
            output: tmp_dir.join(format!(
                "{}_out.wav",
                input.file_stem().unwrap().to_string_lossy()
            )),
        })
        .collect();
    let params = BatchParams {
        ffmpeg: &ffmpeg,
        resolve_model: || Err(E::EModelMissing("Modelo no provisionado.".to_string())),
        egress: Preset::Studio.egress_params(),
        overwrite: false,
        skip_existing: false,
        json_mode: false,
        verbose: false,
        cancel_flag: &AtomicBool::new(false),
    };
    match process_batch(&items, &params) {
        BatchOutcome::Failed { error, summary, .. } => {
            assert_eq!(error.reason, "model_missing");
            assert_eq!(error.code.code(), 4);
            assert_eq!(summary.failed, 2);
        }
        outcome => panic!("Esperado BatchOutcome::Failed, obtenido: {:?}", outcome),
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_output_name_lot_multi_error() {
    let cwd = Path::new("/workspace");
    let inputs = vec![
        PathBuf::from("/workspace/a.mp4"),
        PathBuf::from("/workspace/b.mp4"),
    ];
    let err =
        resolve_outputs(&inputs, Some("final"), None, None, None, false, cwd, false).unwrap_err();
    assert_eq!(err.to_cli_error().code.code(), 2);
    match err {
        E::EInvalidInput(_) => {}
        _ => panic!("Esperado EInvalidInput"),
    }
}

#[test]
fn test_output_name_self_reference_error() {
    let cwd = Path::new("/workspace");
    let input = PathBuf::from("/workspace/a.mp4");
    let err =
        resolve_outputs(&[input], Some("a.mp4"), None, None, None, false, cwd, false).unwrap_err();
    assert_eq!(err.to_cli_error().code.code(), 2);
    match err {
        E::EInvalidInput(_) => {}
        _ => panic!("Esperado EInvalidInput"),
    }
}
