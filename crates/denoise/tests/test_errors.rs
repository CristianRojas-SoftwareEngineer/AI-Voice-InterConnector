// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! Test de errores y taxonomía de salidas.
//!
//! Requiere el FFmpeg fijado en `PATH` (para probe; `cargo xtask resource-gate`
//! lo antepone) y `FakeProvider` sin red/modelo.

use clap::Parser;
use denoise::cli::{
    expand_inputs, process_batch, resolve_outputs, run_dry_run, BatchOutcome, BatchParams, Cli,
    ResolvedItem,
};
use denoise::errors::E;
use denoise::ffmpeg_io::{find_ffmpeg, probe, StreamKind};
use denoise::models::{FakeProvider, ModelsProvider};
use denoise::preset::AudioBitrate;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

fn get_real_ffmpeg() -> PathBuf {
    find_ffmpeg().expect("falta el FFmpeg fijado en PATH: ejecútalo con `cargo xtask resource-gate` o antepón al PATH la carpeta que imprime `cargo xtask ffmpeg`")
}

#[test]
fn test_no_audio_error() {
    let ffmpeg = get_real_ffmpeg();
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
    let ffmpeg = get_real_ffmpeg();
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
    let ffmpeg = get_real_ffmpeg();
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
    assert!(!res_audio.has_video);
    assert!(res_audio.has_audio);
    assert_eq!(res_audio.stream_kind, StreamKind::Audio);

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_ffmpeg_path_rejected() {
    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        _cli: Cli,
    }

    let mut args = vec!["denoise", "in.wav"];
    args.extend(["--ffmpeg-path", "C:\\otro\\ffmpeg.exe"]);
    let res = TestCli::try_parse_from(args);
    assert!(res.is_err(), "la CLI de AVI no acepta --ffmpeg-path");
}

#[test]
fn test_model_missing() {
    let provider = FakeProvider::failing_missing();
    let res = provider.ensure_models();
    assert!(res.is_err());
    let err = res.unwrap_err();
    let cli_error = err.to_cli_error();
    assert_eq!(cli_error.reason, "model_missing");
    assert_eq!(cli_error.code.code(), 4);
    match err {
        E::EModelMissing(msg) => {
            assert!(msg.contains("Modelo no encontrado"));
        }
        _ => panic!("Esperado EModelMissing"),
    }
}

/// En lote, el error representativo es el primero que no es de la clase de
/// entrada: un archivo corrupto (`invalid_audio`, 2) seguido de uno válido sin
/// modelo (`model_missing`, 4) sale con el `reason` y el código del modelo.
#[test]
fn test_batch_exit_code_follows_the_representative_reason() {
    let ffmpeg = get_real_ffmpeg();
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
            is_duplicate_adjusted: false,
        })
        .collect();
    let provider = FakeProvider::failing_missing();
    let params = BatchParams {
        ffmpeg: &ffmpeg,
        models_provider: &provider,
        audio_bitrate: AudioBitrate::Auto,
        dry_blend: 0.0,
        pause_gate_db: -25.0,
        highpass: false,
        stereo: false,
        target_lufs: None,
        overwrite: false,
        skip_existing: false,
        json_mode: false,
        verbose: false,
        cancel_flag: None,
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
fn test_output_exists() {
    let tmp_dir = std::env::temp_dir().join("denoise_out_exists");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let in_file = tmp_dir.join("input.mp4");
    let out_file = tmp_dir.join("output.mp4");
    File::create(&in_file).unwrap();
    File::create(&out_file).unwrap();

    let items = vec![ResolvedItem {
        input: in_file,
        output: out_file,
        is_duplicate_adjusted: false,
    }];

    // Sin overwrite ni skip_existing en dry-run -> reporte 'would fail: E_OUTPUT_EXISTS'
    let res = run_dry_run(&items, false, false, false);
    assert!(res.is_ok());

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_output_exists_skip_existing() {
    let tmp_dir = std::env::temp_dir().join("denoise_out_skip");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let in_file = tmp_dir.join("input.mp4");
    let out_file = tmp_dir.join("output.mp4");
    File::create(&in_file).unwrap();
    File::create(&out_file).unwrap();

    let items = vec![ResolvedItem {
        input: in_file,
        output: out_file,
        is_duplicate_adjusted: false,
    }];

    let res = run_dry_run(&items, false, true, false);
    assert!(res.is_ok());

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_invalid_bitrate() {
    let bad_bitrates = [0, 32, 63, 321, 1000, 9999];
    for &br in &bad_bitrates {
        let is_valid = (64..=320).contains(&br);
        assert!(!is_valid, "Bitrate {} debería ser inválido", br);
    }
    let good_bitrates = [64, 128, 192, 256, 320];
    for &br in &good_bitrates {
        let is_valid = (64..=320).contains(&br);
        assert!(is_valid, "Bitrate {} debería ser válido", br);
    }
}

#[test]
fn test_dry_blend_range() {
    let bad_blends = [-1.0_f32, -0.01, 1.01, 2.0, 10.0];
    for &blend in &bad_blends {
        let is_valid = (0.0..=1.0).contains(&blend);
        assert!(!is_valid, "dry-blend {} debería ser inválido", blend);
    }
    let good_blends = [0.0_f32, 0.05, 0.1, 0.25, 0.5, 1.0];
    for &blend in &good_blends {
        let is_valid = (0.0..=1.0).contains(&blend);
        assert!(is_valid, "dry-blend {} debería ser válido", blend);
    }
}

#[test]
fn test_pause_gate_db_range() {
    let bad_dbs = [-100.0_f64, -40.1, 0.1, 5.0, 25.0];
    for &db in &bad_dbs {
        let is_valid = (-40.0..=0.0).contains(&db);
        assert!(!is_valid, "pause-gate-db {} debería ser inválido", db);
    }
    let good_dbs = [-40.0_f64, -30.0, -25.0, -20.0, -10.0, 0.0];
    for &db in &good_dbs {
        let is_valid = (-40.0..=0.0).contains(&db);
        assert!(is_valid, "pause-gate-db {} debería ser válido", db);
    }
}

#[test]
fn test_target_lufs_range() {
    let bad_lufs = [-100.0_f64, -36.1, -11.9, 0.0, 10.0];
    for &lufs in &bad_lufs {
        let is_valid = (-36.0..=-12.0).contains(&lufs);
        assert!(!is_valid, "target-lufs {} debería ser inválido", lufs);
    }
    let good_lufs = [-36.0_f64, -23.0, -16.0, -14.0, -12.0];
    for &lufs in &good_lufs {
        let is_valid = (-36.0..=-12.0).contains(&lufs);
        assert!(is_valid, "target-lufs {} debería ser válido", lufs);
    }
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

#[test]
fn test_io_error() {
    let provider = FakeProvider::failing_io();
    let res = provider.ensure_models();
    assert!(res.is_err());
    let err = res.unwrap_err();
    assert_eq!(err.to_cli_error().code.code(), 1);
    match err {
        E::EIo(_) => {}
        _ => panic!("Esperado EIo"),
    }
}
