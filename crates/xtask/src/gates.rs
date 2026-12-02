// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Puertas locales del corte y de la publicación: licencias, calidad de código y
//! suite con recursos fijados. El conjunto vive aquí, y no en la raíz del crate,
//! porque es el único sitio que ejecuta la suite completa: aislar el arnés en un
//! módulo deja el cambio de runner en un diff de una línea y hace verificable la
//! huella de cualquier medición que dependa de este archivo.

use anyhow::{anyhow, Result};
use std::path::PathBuf;

use crate::{diff_licenses_doc, doctor, package, render_licenses_regions, LICENSES_DOC};

/// Ejecuta el conjunto interno de puertas una vez cada una y en este orden:
/// licencias, calidad de código y pruebas con recursos. Es el único camino que
/// ejecuta las tres, y lo consumen el corte, la etapa de corte de la publicación
/// y el recorte de un tag publicado.
pub(crate) fn run_gate_set() -> Result<()> {
    check_licenses_gate()?;
    check_code_quality_gate()?;
    check_resource_tests_gate()?;
    Ok(())
}

/// Gate de licencias: falla con el diff si las regiones de inventario o de avisos de
/// `THIRD-PARTY-LICENSES.md` difieren de las generadas (paquetes, versiones,
/// licencias, familias, totales o textos). Envoltura de E/S sobre `diff_licenses_doc`.
pub(crate) fn check_licenses_gate() -> Result<()> {
    let (inventory, notices) = render_licenses_regions()?;
    let current = std::fs::read_to_string(LICENSES_DOC)?;
    diff_licenses_doc(&current, &inventory, &notices).map_err(|msg| anyhow!(msg))
}

/// Gate de calidad de código: `cargo fmt --all --check` y
/// `cargo clippy --all-targets -- -D warnings`, con la salida heredada para que
/// el diff o los avisos queden visibles.
pub(crate) fn check_code_quality_gate() -> Result<()> {
    let fmt_status = std::process::Command::new("cargo")
        .args(["fmt", "--all", "--check"])
        .status()?;
    if !fmt_status.success() {
        anyhow::bail!(
            "código sin formatear: ejecuta `cargo fmt --all` y commitea el resultado antes de cortar"
        );
    }
    let clippy_status = std::process::Command::new("cargo")
        .args(["clippy", "--all-targets", "--", "-D", "warnings"])
        .status()?;
    if !clippy_status.success() {
        anyhow::bail!(
            "clippy reporta avisos: corrígelos y commitea antes de cortar (`cargo clippy --all-targets -- -D warnings`)"
        );
    }
    Ok(())
}

/// Carpeta de compilación que informa `cargo metadata` (`target_directory`).
/// Así respeta `CARGO_TARGET_DIR` y `build.target-dir` sin replicar la lógica
/// de resolución de cargo.
fn cargo_target_dir() -> Result<PathBuf> {
    let out = std::process::Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .output()
        .map_err(|e| anyhow!("no se pudo invocar cargo metadata: {}", e))?;
    if !out.status.success() {
        anyhow::bail!(
            "cargo metadata falló: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let json: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    json["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("cargo metadata no devolvió `target_directory`"))
}

/// Gate de pruebas con recursos: ejecuta toda la suite del workspace, incluidas
/// las pruebas marcadas como `#[ignore]` (modelos, daemon, instalación real),
/// con el entorno y la salida heredados. No tiene modo de omisión.
///
/// La gate asegura los recursos fijados (ONNX Runtime en `ort-bundle/`, FFmpeg
/// en `ffmpeg-bundle/` y el motor TTS en `engine-bundle/`) con
/// `ensure_pinned_bundles`, la misma función que usa el aprovisionamiento, y
/// exporta la ruta del fichero de la librería, que prevalece sobre el valor por
/// defecto de la configuración de cargo, de modo que valida el mismo runtime
/// que se distribuye.
///
/// Además apunta `QWEN3_TTS_BIN` al motor fijado en `engine-bundle/`, para que
/// las pruebas y los hijos CLI que lanzan lo resuelvan sin exigir un programa
/// instalado. Sin esa variable, un entorno limpio falla las pruebas del motor
/// aunque el bundle esté aprovisionado, porque el cwd de cada crate no es la
/// raíz del repositorio.
///
/// La CLI solo busca FFmpeg junto a su propio ejecutable, así que la gate lo copia a la
/// carpeta de binarios de prueba (`<target_directory>/debug`); y como las
/// pruebas del crate `denoise` lo resuelven por `PATH`, antepone la carpeta
/// del bundle al `PATH` del proceso de pruebas, igual que la CI. Ni una ni otra
/// vía depende del FFmpeg del sistema.
pub(crate) fn check_resource_tests_gate() -> Result<()> {
    let root = std::env::current_dir()?;
    let pins = doctor::load_pins(&root)?;
    let triple = package::host_triple()?;
    let bundles = package::ensure_pinned_bundles(&root, triple, &pins)?;
    let ort_dylib = package::ort_dylib_path(&bundles.ort, triple)?;
    let engine_bin = bundles.engine.join(package::engine_binary_name(triple)?);
    package::stage_ffmpeg_beside(&bundles.ffmpeg, &cargo_target_dir()?.join("debug"), triple)?;
    let status = std::process::Command::new("cargo")
        .env("ORT_DYLIB_PATH", &ort_dylib)
        .env("QWEN3_TTS_BIN", &engine_bin)
        .env(
            "PATH",
            package::path_with_prepended(&bundles.ffmpeg, std::env::var_os("PATH").as_deref())?,
        )
        .args([
            "test",
            "--workspace",
            "--features",
            "full",
            "--",
            "--include-ignored",
        ])
        .status()?;
    if !status.success() {
        anyhow::bail!(
            "las pruebas con recursos fallaron y no se ha modificado nada: corrígelas antes de cortar (reprodúcelo con `cargo xtask resource-gate`)"
        );
    }
    Ok(())
}
