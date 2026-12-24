// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! FFmpeg de las pruebas que lo ejecutan. Lo declaran con
//! `#[path = "common/ffmpeg.rs"] mod ffmpeg;`.

use std::path::PathBuf;

/// FFmpeg fijado por el repositorio, buscado en el `PATH`.
pub fn pinned_ffmpeg() -> PathBuf {
    which::which("ffmpeg").expect(
        "falta el FFmpeg fijado en PATH: ejecútalo con `cargo xtask resource-gate` o antepón al \
         PATH la carpeta que imprime `cargo xtask ffmpeg`",
    )
}
