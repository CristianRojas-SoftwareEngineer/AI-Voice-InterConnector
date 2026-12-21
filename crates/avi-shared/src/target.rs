// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Tabla de targets soportados y nombre convencional del archivo de release.
//!
//! Es la única definición de la tabla y de la convención
//! `ai-voice-interconnector-<ver>-<arch>-<os>.<ext>`: la consumen la
//! validación del bundle y la descarga de `self update` (vía
//! `avi-lifecycle`) y el empaquetado del release (vía `cargo xtask
//! package`). Que las tres coincidan es lo que impide que un bundle se
//! valide con una lista y se publique con otra. Vive en este crate puro
//! porque `xtask` no puede depender de `avi-lifecycle` (arrastra el árbol
//! de `hf-hub` vía `avi-store`), así que cualquier definición en el
//! lifecycle obligaría a replicarla en el tooling.
//!
//! La detección del target en ejecución no vive aquí: el binario ya sabe
//! con qué triple se compiló, y preguntar por la máquina sería una segunda
//! fuente que puede discrepar. [`triple_for_platform`] solo traduce el par
//! arquitectura/sistema que el tooling deriva de su propia plataforma de
//! compilación.

use crate::paths::APP_NAME;

/// Triples soportados. Es la tabla en código: la validación del manifiesto
/// exige una sección por cada uno, y el nombre del archivo de release se
/// deriva de esta misma lista.
pub const SUPPORTED_TARGETS: [&str; 4] = [
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
];

/// Repositorio del producto en GitHub (`<propietario>/<proyecto>`): la única
/// definición. La consumen la resolución de `self update` (vía `avi-lifecycle`)
/// y el tooling de release de `xtask`.
pub const GITHUB_REPO: &str = "CristianRojas-SoftwareEngineer/AI-Voice-InterConnector";

/// `true` si el triple está en la tabla de targets soportados.
pub fn is_supported(triple: &str) -> bool {
    SUPPORTED_TARGETS.contains(&triple)
}

/// Raíz del target: su arquitectura tal como la nombra el archivo de
/// release, que no coincide con el prefijo del triple en arm64
/// (`aarch64-*` → `arm64`). `None` si el triple queda fuera de la tabla.
pub fn release_arch(triple: &str) -> Option<&'static str> {
    match triple {
        "x86_64-pc-windows-msvc" | "x86_64-unknown-linux-gnu" => Some("x86_64"),
        "aarch64-unknown-linux-gnu" | "aarch64-apple-darwin" => Some("arm64"),
        _ => None,
    }
}

/// Etiqueta de sistema operativo y extensión del archivo de release de un
/// triple: la segunda mitad de la convención
/// `ai-voice-interconnector-<ver>-<arch>-<os>.<ext>`. `None` si el triple
/// queda fuera de la tabla.
pub fn release_os(triple: &str) -> Option<(&'static str, &'static str)> {
    match triple {
        "x86_64-pc-windows-msvc" => Some(("windows", "zip")),
        "x86_64-unknown-linux-gnu" | "aarch64-unknown-linux-gnu" => Some(("linux", "tar.gz")),
        "aarch64-apple-darwin" => Some(("macos", "tar.gz")),
        _ => None,
    }
}

/// Nombre convencional del archivo de release de `triple` para `version`:
/// `ai-voice-interconnector-<ver>-<arch>-<os>.<ext>`, sin la `v` del tag.
/// `None` si el triple queda fuera de la tabla.
pub fn release_asset_name(triple: &str, version: &str) -> Option<String> {
    let arch = release_arch(triple)?;
    let (os, ext) = release_os(triple)?;
    Some(format!("{APP_NAME}-{version}-{arch}-{os}.{ext}"))
}

/// Triple que corresponde al par arquitectura/sistema de una plataforma de
/// compilación, según la tabla. `None` si el par queda fuera de la tabla.
pub fn triple_for_platform(arch: &str, os: &str) -> Option<&'static str> {
    match (arch, os) {
        ("x86_64", "windows") => Some("x86_64-pc-windows-msvc"),
        ("x86_64", "linux") => Some("x86_64-unknown-linux-gnu"),
        ("aarch64", "linux") => Some("aarch64-unknown-linux-gnu"),
        ("aarch64", "macos") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}
