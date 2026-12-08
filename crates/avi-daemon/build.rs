// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Comprobación previa del feature `app`: la interfaz compilada debe existir
//! antes de que `rust-embed` la incruste. Este script no la compila; solo avisa
//! con una instrucción accionable cuando falta.

use std::path::Path;

fn main() {
    // La incrustación depende del contenido de `web/dist/`, así que un cambio en
    // esa carpeta debe volver a ejecutar este script y recompilar el crate.
    println!("cargo:rerun-if-changed=../../web/dist");
    if std::env::var_os("CARGO_FEATURE_APP").is_none() {
        return;
    }
    if !Path::new("../../web/dist/index.html").is_file() {
        panic!("falta la interfaz compilada en web/dist: ejecuta `cargo xtask ui`");
    }
}
