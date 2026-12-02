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
    package::stage_ffmpeg_beside(&bundles.ffmpeg, &staged_binaries_dir()?, triple)?;
    let status = resource_gate_command(&ort_dylib, &engine_bin, &bundles.ffmpeg)?.status()?;
    if !status.success() {
        anyhow::bail!(
            "las pruebas con recursos fallaron y no se ha modificado nada: corrígelas antes de cortar (reprodúcelo con `cargo xtask resource-gate`)"
        );
    }
    Ok(())
}

/// Programa y argumentos del arnés con el que la puerta ejecuta la suite: una
/// sola llamada `cargo nextest run` que corre las pruebas ordinarias y las
/// ignoradas, con las mismas features que la puerta anterior. `-j 1` mantiene un
/// binario de pruebas a la vez, como hacía `cargo test`: con varios en paralelo
/// las síntesis compiten por la CPU y agotan su presupuesto.
pub(crate) fn resource_harness_args() -> [&'static str; 9] {
    [
        "nextest",
        "run",
        "--workspace",
        "--features",
        "full",
        "--run-ignored",
        "all",
        "-j",
        "1",
    ]
}

/// Directorio donde las pruebas del producto buscan FFmpeg junto a su ejecutable.
pub(crate) fn staged_binaries_dir() -> Result<PathBuf> {
    Ok(cargo_target_dir()?.join("debug"))
}

/// Construye el proceso hijo de la puerta con el entorno que las pruebas del
/// producto resuelven: ORT, binario del motor y FFmpeg al inicio de `PATH`. El
/// directorio de compilación no se fija aquí: se hereda `CARGO_TARGET_DIR`.
pub(crate) fn resource_gate_command(
    ort_dylib: &std::path::Path,
    engine_bin: &std::path::Path,
    ffmpeg_dir: &std::path::Path,
) -> Result<std::process::Command> {
    let mut command = std::process::Command::new("cargo");
    command
        .env("ORT_DYLIB_PATH", ort_dylib)
        .env("QWEN3_TTS_BIN", engine_bin)
        .env(
            "PATH",
            package::path_with_prepended(ffmpeg_dir, std::env::var_os("PATH").as_deref())?,
        )
        .args(resource_harness_args());
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La puerta ejecuta el arnés una sola vez, con las features completas y las
    /// pruebas ignoradas incluidas: `cargo nextest run --run-ignored all`.
    #[test]
    fn resource_gate_uses_one_nextest_invocation_with_full_features() {
        assert_eq!(
            resource_harness_args().to_vec(),
            vec![
                "nextest",
                "run",
                "--workspace",
                "--features",
                "full",
                "--run-ignored",
                "all",
                "-j",
                "1"
            ]
        );
    }

    /// El proceso hijo conserva las tres variables que las pruebas del producto
    /// resuelven, no fija el directorio de compilación y deja los binarios de
    /// prueba en `<target>/debug`, junto al FFmpeg que copia la puerta.
    #[test]
    fn resource_gate_preserves_ort_ffmpeg_and_target_env() {
        let command = resource_gate_command(
            std::path::Path::new("/ort/libonnxruntime.so"),
            std::path::Path::new("/engine/qwen_tts"),
            std::path::Path::new("/bundles/ffmpeg"),
        )
        .expect("el comando debe construirse");
        let envs: Vec<(String, String)> = command
            .get_envs()
            .map(|(key, value)| {
                (
                    key.to_string_lossy().into_owned(),
                    value.unwrap_or_default().to_string_lossy().into_owned(),
                )
            })
            .collect();
        let get = |name: &str| {
            envs.iter()
                .find(|(key, _)| key == name)
                .map(|(_, v)| v.clone())
        };
        assert_eq!(
            get("ORT_DYLIB_PATH").as_deref(),
            Some("/ort/libonnxruntime.so")
        );
        assert_eq!(get("QWEN3_TTS_BIN").as_deref(), Some("/engine/qwen_tts"));
        let path = get("PATH").expect("PATH debe estar presente");
        assert!(path.starts_with("/bundles/ffmpeg"), "PATH = {path}");
        assert!(
            get("CARGO_TARGET_DIR").is_none(),
            "el directorio de compilación se hereda, no se fija"
        );
        assert_eq!(
            staged_binaries_dir()
                .expect("debe resolverse")
                .file_name()
                .expect("debe tener nombre"),
            std::ffi::OsStr::new("debug")
        );
    }
}
