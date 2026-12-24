// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Tests para presets de calidad y resolución de parámetros de egress.

use clap::Parser;
use denoise::cli::{resolve_egress_params, Cli};
use denoise::preset::{AudioBitrate, EgressParams, Preset};

/// Parámetros que resuelve la CLI con `args` y una entrada cualquiera.
fn resolve(args: &[&str]) -> EgressParams {
    #[derive(Parser)]
    struct TestCli {
        #[command(flatten)]
        cli: Cli,
    }
    let args = ["denoise", "dummy"].iter().chain(args);
    let parsed = TestCli::try_parse_from(args).expect("argumentos válidos");
    resolve_egress_params(&parsed.cli)
}

/// Valores de cada preset.
#[test]
fn test_preset_values() {
    assert_eq!(
        Preset::Studio.egress_params(),
        EgressParams {
            audio_bitrate: AudioBitrate::Auto,
            highpass: true,
            target_lufs: Some(-16.0),
            pause_gate_db: -25.0,
            dry_blend: 0.0,
            stereo: false,
        }
    );
    assert_eq!(
        Preset::Default.egress_params(),
        EgressParams {
            audio_bitrate: AudioBitrate::Fixed192,
            highpass: false,
            target_lufs: None,
            pause_gate_db: -25.0,
            dry_blend: 0.0,
            stereo: false,
        }
    );
}

/// Sin `--preset` rige `studio`; con él, el que se pide.
#[test]
fn test_preset_selection() {
    let studio = Preset::Studio.egress_params();
    assert_eq!(resolve(&[]), studio);
    assert_eq!(resolve(&["--preset", "studio"]), studio);
    assert_eq!(
        resolve(&["--preset", "default"]),
        Preset::Default.egress_params()
    );
}

/// Las flags individuales ganan al preset y dejan intacto el resto.
#[test]
fn test_individual_flags_override_the_preset() {
    assert_eq!(
        resolve(&["--audio-bitrate", "128"]),
        EgressParams {
            audio_bitrate: AudioBitrate::Explicit(128),
            ..Preset::Studio.egress_params()
        }
    );
    assert_eq!(
        resolve(&[
            "--preset",
            "default",
            "--audio-bitrate",
            "256",
            "--highpass",
            "--stereo",
            "--dry-blend",
            "0.1",
            // Con `=`, para que clap no tome el valor negativo por una flag.
            "--pause-gate-db=-30",
        ]),
        EgressParams {
            audio_bitrate: AudioBitrate::Explicit(256),
            highpass: true,
            target_lufs: None,
            pause_gate_db: -30.0,
            dry_blend: 0.1,
            stereo: true,
        }
    );
}

/// `--normalize` fija −16 LUFS y `--target-lufs` gana sobre él y sobre el preset.
#[test]
fn test_loudness_flags() {
    let default = ["--preset", "default"];
    let lufs = |args: &[&str]| resolve(&[&default, args].concat()).target_lufs;
    assert_eq!(lufs(&["--normalize"]), Some(-16.0));
    assert_eq!(lufs(&["--normalize", "--target-lufs=-14"]), Some(-14.0));
    assert_eq!(resolve(&["--target-lufs=-14"]).target_lufs, Some(-14.0));
}
