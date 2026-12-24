// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![allow(clippy::disallowed_methods)]

//! Test rápido de egresión de audio (sin modelo ONNX).
//!
//! Verifica la matriz de códecs de `encode_audio` y la verificación ligera
//! adaptada a `StreamKind::Audio`. Requiere el FFmpeg fijado en `PATH`
//! (`cargo xtask resource-gate` lo antepone), con los códecs de la matriz
//! (`libmp3lame`, `aac`, `flac`, `libvorbis`, `libopus`).

#[path = "common/ffmpeg.rs"]
mod ffmpeg;

use denoise::ffmpeg_io::{encode_audio, probe, verify_output_lightweight, StreamKind};
use ffmpeg::pinned_ffmpeg;
use hound::{WavSpec, WavWriter};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn write_clean_wav(path: &Path, duration_secs: usize) {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec).expect("Crear WAV limpio");
    for i in 0..(duration_secs * 48_000) {
        let sample = ((i as f32 * 0.05).sin() * 10_000.0) as i16;
        writer.write_sample(sample).expect("Escribir muestra WAV");
    }
    writer.finalize().expect("Finalizar WAV");
}

fn audio_codec_tag(ffmpeg: &Path, path: &Path) -> String {
    let output = Command::new(ffmpeg)
        .arg("-hide_banner")
        .arg("-i")
        .arg(path)
        .output()
        .expect("Ejecutar ffmpeg para leer el códec");
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .find_map(|line| line.split("Audio: ").nth(1))
        .and_then(|rest| rest.split(',').next())
        .map(|codec| codec.trim().to_string())
        .unwrap_or_default()
}

fn audio_sample_rate(ffmpeg: &Path, path: &Path) -> u32 {
    let output = Command::new(ffmpeg)
        .arg("-hide_banner")
        .arg("-i")
        .arg(path)
        .output()
        .expect("Ejecutar ffmpeg para leer la tasa");
    let stderr = String::from_utf8_lossy(&output.stderr);
    stderr
        .lines()
        .find(|line| line.contains("Audio:"))
        .and_then(|line| {
            line.split_once(" Hz,")
                .and_then(|(before, _)| before.split(|c: char| !c.is_ascii_digit()).next_back())
        })
        .and_then(|rate| rate.parse().ok())
        .unwrap_or(0)
}

fn assert_decodable(ffmpeg: &Path, path: &Path) {
    let status = Command::new(ffmpeg)
        .arg("-v")
        .arg("error")
        .arg("-i")
        .arg(path)
        .arg("-f")
        .arg("null")
        .arg("-")
        .status()
        .expect("Ejecutar decodificación ffmpeg");
    assert!(
        status.success(),
        "La salida no es decodificable: {:?}",
        path
    );
}

#[test]
fn test_encode_audio_codec_matrix() {
    let ffmpeg = pinned_ffmpeg();
    let tmp_dir = std::env::temp_dir().join("denoise_audio_egress");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("Crear directorio temporal del test");

    let clean_wav = tmp_dir.join("clean.wav");
    write_clean_wav(&clean_wav, 1);

    // (extensión final, prefijo del códec esperado en ffmpeg -i)
    let cases = [
        ("wav", "pcm_s16le"),
        ("mp3", "mp3"),
        ("m4a", "aac"),
        ("aac", "aac"),
        ("flac", "flac"),
        ("ogg", "vorbis"),
        ("opus", "opus"),
    ];

    for (ext, expected_codec) in cases {
        let out_part: PathBuf = tmp_dir.join(format!("audio.part.{}", ext));
        encode_audio(&ffmpeg, &clean_wav, &clean_wav, &out_part)
            .unwrap_or_else(|e| panic!("encode_audio falló para .{}: {:?}", ext, e));

        let meta = fs::metadata(&out_part).expect("La salida de audio debe existir");
        assert!(meta.len() > 0, "La salida .{} está vacía", ext);

        let probed = probe(&ffmpeg, &out_part)
            .unwrap_or_else(|e| panic!("probe falló para .{}: {:?}", ext, e));
        assert_eq!(
            probed.stream_kind,
            StreamKind::Audio,
            "La salida .{ext} no debe tener video"
        );

        let codec = audio_codec_tag(&ffmpeg, &out_part);
        assert!(
            codec.starts_with(expected_codec),
            "Códec inesperado para .{}: '{}' (esperado '{}')",
            ext,
            codec,
            expected_codec
        );

        assert_decodable(&ffmpeg, &out_part);

        let verified = verify_output_lightweight(&ffmpeg, &out_part, 1.0, StreamKind::Audio)
            .unwrap_or_else(|e| panic!("Verificación falló para .{}: {:?}", ext, e));
        assert!(
            verified,
            "La salida .{} no pasó la verificación ligera",
            ext
        );
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn test_loudness_filter_keeps_48k_in_lossy_formats() {
    let ffmpeg = pinned_ffmpeg();
    let tmp_dir = std::env::temp_dir().join("denoise_audio_egress_rate");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("Crear directorio temporal del test");

    let clean_wav = tmp_dir.join("clean.wav");
    write_clean_wav(&clean_wav, 1);

    // `.ogg` falla si loudnorm deja la señal a 192 kHz y AAC pierde bitrate
    // efectivo a 96 kHz; ambos deben salir normalizados a 48 kHz.
    for ext in ["m4a", "ogg"] {
        let out_part = tmp_dir.join(format!("rate.part.{ext}"));
        encode_audio(&ffmpeg, &clean_wav, &clean_wav, &out_part)
            .unwrap_or_else(|e| panic!("encode_audio falló para .{}: {:?}", ext, e));

        assert_eq!(
            audio_sample_rate(&ffmpeg, &out_part),
            48_000,
            "La salida .{ext} debe quedar a 48 kHz"
        );
        assert_decodable(&ffmpeg, &out_part);
    }

    let _ = fs::remove_dir_all(&tmp_dir);
}

/// Sonoridad integrada de `path` en LUFS, medida por FFmpeg.
fn integrated_loudness(ffmpeg: &Path, path: &Path) -> f64 {
    let output = Command::new(ffmpeg)
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args(["-af", "ebur128", "-f", "null", "-"])
        .output()
        .expect("Ejecutar ffmpeg para medir la sonoridad");
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("I:")?.trim().strip_suffix("LUFS"))
        .and_then(|value| value.trim().parse().ok())
        .expect("FFmpeg informa la sonoridad integrada")
}

#[test]
fn test_volume_is_brought_to_minus_16_lufs() {
    let ffmpeg = pinned_ffmpeg();
    let voice = Path::new("tests/data/voz65s_clean.wav");
    let output = std::env::temp_dir().join(format!("denoise_loudness_{}.wav", std::process::id()));
    encode_audio(&ffmpeg, voice, voice, &output).expect("encode_audio");
    let (before, after) = (
        integrated_loudness(&ffmpeg, voice),
        integrated_loudness(&ffmpeg, &output),
    );
    assert!(
        (before + 16.0).abs() > 3.0,
        "la muestra ya está a {before} LUFS"
    );
    assert!(
        (after + 16.0).abs() <= 1.5,
        "la salida queda a {after} LUFS"
    );
    let _ = fs::remove_file(&output);
}
