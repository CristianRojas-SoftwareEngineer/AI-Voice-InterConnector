// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `preset.rs` — definición de presets de calidad para empaquetado y post-procesamiento.
//!
//! Un preset **no modifica el núcleo DSP** (el modelo DPDFNet es siempre el mismo).
//! Solo agrupa una combinación coherente de opciones de empaquetado y
//! post-procesamiento en la frontera de entrada (CLI).
//!
//! `cli::resolve_egress_params` parte del preset (`studio` si no se pasa
//! `--preset`) y aplica encima las flags individuales que el usuario pase.

use clap::ValueEnum;

use crate::df::GATE_CRUSH_DB;

/// Bitrate de audio solicitado en la frontera de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioBitrate {
    /// 192 kbps en códecs con pérdida; sin pérdida no lleva.
    Fixed192,
    /// Receta `studio`: automático por códec (MP3/AAC 320, Vorbis 192, Opus 256).
    Auto,
    /// Override explícito del usuario, validado contra el códec antes de ffmpeg.
    Explicit(u32),
}

/// Parámetros de empaquetado y post-procesamiento resueltos.
///
/// Reúne los valores que afectan a la frontera de salida (egress)
/// sin tocar el núcleo DSP.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EgressParams {
    /// Bitrate de audio de salida; el códec decide si aplica y cuál es el
    /// automático (MP3/AAC 320, Vorbis 192, Opus 256).
    pub audio_bitrate: AudioBitrate,
    /// Activar filtro pasa-altos a 70 Hz.
    pub highpass: bool,
    /// Nivel objetivo de sonoridad en LUFS (-36 a -12). None = sin normalizar.
    pub target_lufs: Option<f64>,
    /// Nivel de atenuación de pausas sin voz en dB (-40 a 0; 0 desactiva el gate).
    pub pause_gate_db: f64,
    /// Fracción de mezcla con audio original (0.0 = 100% limpio, 1.0 = 100% original).
    pub dry_blend: f32,
    /// Preservar audio estéreo de 2 canales.
    pub stereo: bool,
}

/// Presets de calidad disponibles en la CLI. Sin `--preset` rige `studio`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Preset {
    /// Perfil `default`: 192 kbps con pérdida, sin normalización ni highpass.
    #[value(name = "default")]
    Default,
    /// Preset `studio`: empaquetado y post-procesamiento de calidad máxima.
    ///
    /// - `audio_bitrate`: automático por códec (MP3/AAC 320, Vorbis 192, Opus 256).
    /// - `highpass`: activado (filtro pasa-altos 70 Hz contra rumble subgrave).
    /// - `target_lufs`: -16.0 LUFS (normalización EBU R128 web/podcast).
    /// - `pause_gate_db`: -25.0 dB (atenuación de pausas sin voz).
    /// - `dry_blend`: 0.0 (100% señal procesada).
    /// - `stereo`: false (seguir la entrada; no forzar estéreo).
    Studio,
}

impl Preset {
    /// Devuelve los parámetros de egress/post-procesamiento del preset.
    ///
    /// El preset **no modifica el núcleo DSP** (DPDFNet es siempre el mismo);
    /// solo define empaquetado y post-procesamiento.
    pub fn egress_params(&self) -> EgressParams {
        match self {
            Preset::Default => EgressParams {
                audio_bitrate: AudioBitrate::Fixed192,
                highpass: false,
                target_lufs: None,
                pause_gate_db: GATE_CRUSH_DB,
                dry_blend: 0.0,
                stereo: false,
            },
            Preset::Studio => EgressParams {
                audio_bitrate: AudioBitrate::Auto,
                highpass: true,
                target_lufs: Some(-16.0),
                pause_gate_db: GATE_CRUSH_DB,
                dry_blend: 0.0,
                stereo: false,
            },
        }
    }
}
