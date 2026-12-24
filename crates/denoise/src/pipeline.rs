// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `pipeline.rs` — Orquestación del pipeline completo por medio (video o audio).

use crate::df::{denoise_wav, PostFilter};
use crate::errors::E;
use crate::ffmpeg_io::{
    egress_file, extract_audio48k, probe, resolve_audio_bitrate, verify_output_lightweight,
};
use crate::models::ModelPaths;
use crate::preset::EgressParams;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Estado de procesamiento de un elemento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStatus {
    Ok,
    Skipped,
}

/// Parámetros para procesar un medio individual.
pub struct PipelineParams<'a> {
    pub ffmpeg: &'a Path,
    pub input: &'a Path,
    pub output: &'a Path,
    pub egress: EgressParams,
    /// Resuelve y verifica el modelo provisionado.
    pub resolve_model: fn() -> Result<ModelPaths, E>,
    pub overwrite: bool,
    pub skip_existing: bool,
    /// Conserva los temporales para depurar.
    pub verbose: bool,
    pub cancel_flag: &'a AtomicBool,
}

impl PipelineParams<'_> {
    fn ensure_not_cancelled(&self) -> Result<(), E> {
        if self.cancel_flag.load(Ordering::SeqCst) {
            return Err(E::ECancelled);
        }
        Ok(())
    }
}

/// Borra los archivos temporales al soltarse, haya salido bien o mal el trabajo,
/// salvo que se pida conservarlos.
struct TempCleaner {
    paths: Vec<PathBuf>,
    preserve: bool,
}

impl Drop for TempCleaner {
    fn drop(&mut self) {
        if !self.preserve {
            for p in &self.paths {
                let _ = fs::remove_file(p);
            }
        }
    }
}

/// Procesa un único archivo (vídeo o audio) de principio a fin: sondeo,
/// extracción a 48 kHz, DSP, egresión a un temporal del mismo volumen y
/// verificación ligera.
///
/// `progress_cb` recibe el porcentaje:
/// - 0: inicio
/// - 1-5: extracción de audio con ffmpeg
/// - 6-80: limpieza con DPDFNet
/// - 81-95: egresión con ffmpeg a `<output_stem>.part.<ext>` y renombrado atómico
/// - 96: verificación ligera
/// - 100: completado
pub fn clean_file(params: &PipelineParams, progress_cb: impl Fn(u32)) -> Result<ProcessStatus, E> {
    params.ensure_not_cancelled()?;

    // Crear directorios padre si no existen
    if let Some(parent) = params.output.parent() {
        if !parent.exists() {
            fs::create_dir_all(parent).map_err(E::EIo)?;
        }
    }

    if params.output.exists() {
        if params.skip_existing {
            return Ok(ProcessStatus::Skipped);
        } else if !params.overwrite {
            return Err(E::EOutputExists(params.output.display().to_string()));
        }
    }

    progress_cb(0);

    // El bitrate se valida contra el códec de salida antes de ejecutar ffmpeg.
    let output_ext = params
        .output
        .extension()
        .map(|f| f.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    resolve_audio_bitrate(&output_ext, params.egress.audio_bitrate)?;

    let probe_res = probe(params.ffmpeg, params.input)?;
    let model = (params.resolve_model)()?;

    // Rutas de temporales junto a la salida; el parcial conserva stem y extensión finales.
    let out_file_name = params
        .output
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "out.mp4".to_string());
    let out_stem = params
        .output
        .file_stem()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "out".to_string());
    let out_ext = params
        .output
        .extension()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mp4".to_string());

    let tmp_in_wav = params
        .output
        .with_file_name(format!("{}.tmp.in.wav", out_file_name));
    let tmp_out_wav = params
        .output
        .with_file_name(format!("{}.tmp.out.wav", out_file_name));
    let out_part = params
        .output
        .with_file_name(format!("{}.part.{}", out_stem, out_ext));

    let _cleaner = TempCleaner {
        paths: vec![tmp_in_wav.clone(), tmp_out_wav.clone(), out_part.clone()],
        preserve: params.verbose,
    };

    // Extracción de audio 48k PCM16 (mono o estéreo según flag y contenedor)
    progress_cb(1);
    let channels = if params.egress.stereo && probe_res.channels == 2 {
        2
    } else {
        1
    };
    extract_audio48k(params.ffmpeg, params.input, &tmp_in_wav, channels)?;
    progress_cb(5);
    params.ensure_not_cancelled()?;

    // Limpieza con DPDFNet
    progress_cb(6);
    denoise_wav(
        &tmp_in_wav,
        &tmp_out_wav,
        &model,
        PostFilter {
            dry_blend: params.egress.dry_blend,
            pause_gate_db: params.egress.pause_gate_db,
            highpass: params.egress.highpass,
        },
        &|cur_secs, total_secs| {
            if total_secs > 0.0 {
                let ratio = (cur_secs / total_secs).clamp(0.0, 1.0);
                progress_cb(6 + (ratio * 74.0).round() as u32);
            }
        },
        Some(params.cancel_flag),
    )?;
    progress_cb(80);
    params.ensure_not_cancelled()?;

    // Egresión especializada según StreamKind a `<out_stem>.part.<ext>`
    progress_cb(81);
    egress_file(
        params.ffmpeg,
        probe_res.stream_kind,
        params.input,
        &tmp_out_wav,
        &out_part,
        params.egress.audio_bitrate,
        probe_res.duration,
        params.egress.target_lufs,
    )?;
    progress_cb(90);

    // Rename atómico al archivo final
    fs::rename(&out_part, params.output).map_err(E::EIo)?;
    progress_cb(95);

    // Verificación ligera adaptada al medio
    progress_cb(96);
    let verified = verify_output_lightweight(
        params.ffmpeg,
        params.output,
        probe_res.duration,
        probe_res.stream_kind,
    )?;
    if !verified {
        return Err(E::EFfmpegFailed(format!(
            "Verificación ligera falló para {}",
            params.output.display()
        )));
    }
    progress_cb(100);
    Ok(ProcessStatus::Ok)
}
