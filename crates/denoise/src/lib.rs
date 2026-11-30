// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

/// Módulos públicos de `denoise` — lib accesible desde tests de integración.
pub mod cli;
pub mod df;
pub mod errors;
pub mod ffmpeg_io;
pub mod models;
pub mod pipeline;
pub mod preset;
pub mod service;

// Re-exporta la abstracción canónica de medios.
pub use ffmpeg_io::{ProbeResult, StreamKind};

// Re-exporta los tipos canónicos de presets de calidad.
pub use preset::{EgressParams, Preset};
