// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Pines versionados del repositorio (`packaging/pins.json`).
//!
//! La CI y Rust leen este archivo tal cual; nadie replica sus valores en el
//! código. `ort` es la versión de ONNX Runtime que empaqueta `xtask package` y
//! que el motor espera, y `ort_nupkg_sha256` el SHA-256 del paquete NuGet
//! oficial de esa versión; `rust` fija la toolchain (`rust-toolchain.toml`). `qwen_tts_engine`
//! fija la release del motor TTS que se distribuye y `qwen_tts_engine_sha256`
//! el SHA-256 de su paquete por target; `qwen_tts_engine_source_sha256` es el
//! hash del archivo de fuentes de esa release.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Manifiesto de pines, relativo a la raíz del repositorio.
pub const PINS_REL: &str = "packaging/pins.json";

/// Pines versionados: un campo por clave del fichero. Cada clave de versión
/// tiene su parámetro espejo en la CI salvo `sccache`, que no tiene parámetro y
/// solo lo leen los pasos de instalación, y `ort_nupkg_sha256`, que no es una
/// versión sino el hash que verifica la descarga de ONNX Runtime. Tampoco son
/// versiones, y no tienen parámetro, `ci_tool_sha256`, `bats_commit` y
/// `gh_keyring_fingerprint`: los lee directamente cada paso de la CI.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Pins {
    pub rust: String,
    pub ort: String,
    /// SHA-256 (hexadecimal en minúsculas) del paquete NuGet oficial
    /// `Microsoft.ML.OnnxRuntime` de la versión `ort`. Una descarga cuyo hash
    /// no coincide es un error.
    pub ort_nupkg_sha256: String,
    /// Versión de FFmpeg que `xtask package` integra junto al ejecutable.
    pub ffmpeg: String,
    /// SHA-256 del artefacto de FFmpeg de la versión `ffmpeg`, indexado por
    /// triple de Rust. Una descarga cuyo hash no coincide, o un triple sin
    /// entrada, es un error.
    pub ffmpeg_sha256: BTreeMap<String, String>,
    /// SHA-256 de cada asset de fuentes de FFmpeg que se publica con el release
    /// (el tarball upstream y los scripts de build del compilador cuyo
    /// repositorio los publica), indexado por nombre de asset. Una descarga cuyo
    /// hash no coincide, o un asset sin entrada, es un error.
    pub ffmpeg_source_sha256: BTreeMap<String, String>,
    /// Versión de la release del motor TTS `qwen-tts-engine` que se descarga y
    /// se distribuye junto al ejecutable.
    pub qwen_tts_engine: String,
    /// SHA-256 (hexadecimal en minúsculas) del paquete publicado del motor de la
    /// versión `qwen_tts_engine`, indexado por triple de Rust de AVI. Una
    /// descarga cuyo hash no coincide, o un triple sin entrada, es un error.
    pub qwen_tts_engine_sha256: BTreeMap<String, String>,
    /// SHA-256 (hexadecimal en minúsculas) del archivo de fuentes que la
    /// release del motor publica para esa versión.
    pub qwen_tts_engine_source_sha256: String,
    pub sccache: String,
    pub ninja: String,
    pub bats: String,
    pub pwsh: String,
    pub pester: String,
    pub nextest: String,
    /// Versión de `cargo-llvm-cov` que instala `test-shared-process`; la CI la
    /// interpola como parámetro y la clave `shared` la incluye para que un cambio
    /// de versión no reutilice target instrumentado por otra.
    pub llvm_cov: String,
    /// Versión de la imagen `windows-server-2022-gui` de los jobs de Windows de
    /// la CI: fija el compilador MSVC y el redist del que salen las DLL de VC++.
    pub windows_image: String,
    /// Versión de `rustup` cuyo `rustup-init` descargan los jobs que instalan la
    /// toolchain, en lugar del instalador flotante, que siempre sirve la última.
    pub rustup: String,
    /// Versión de Node que compila la interfaz gráfica. `cargo xtask ui` exige
    /// que la versión mayor del `node` del `PATH` coincida con esta, y la CI
    /// instala la misma versión verificada por SHA-256.
    pub node: String,
    /// SHA-256 de cada herramienta que la CI descarga, indexado por la URL exacta
    /// de descarga: es el único nombre que identifica el asset sin ambigüedad
    /// (`ninja-win.zip` y `rustup-init` no llevan versión en el nombre). El
    /// conjunto de URL lo derivan de las versiones los pasos de la CI y
    /// `cargo xtask pins --check`.
    pub ci_tool_sha256: BTreeMap<String, String>,
    /// Commit (40 hexadecimales) al que apunta el tag `v<bats>` de bats-core: el
    /// paso de instalación aborta si el clon no resuelve a él.
    pub bats_commit: String,
    /// Huella (40 hexadecimales en mayúsculas) de la llave con la que GitHub CLI
    /// firma su repositorio apt: el paso de instalación solo instala la llave
    /// descargada si la contiene.
    pub gh_keyring_fingerprint: String,
}

/// Parsea el texto de `pins.json`.
pub fn parse_text(text: &str) -> Result<Pins, String> {
    serde_json::from_str(text).map_err(|e| format!("pins.json no es JSON válido: {e}"))
}

/// Lee los pines desde un archivo.
pub fn load_from_file(path: &Path) -> Result<Pins, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
    parse_text(&text)
}

/// Lee los pines desde la raíz del repositorio.
pub fn load_from_root(root: &Path) -> Result<Pins, String> {
    load_from_file(&root.join(PathBuf::from(PINS_REL)))
}
