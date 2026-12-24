// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Puertas locales del corte y de la publicación: disponibilidad de las descargas
//! externas, licencias, calidad de código y suite con recursos fijados. El
//! conjunto vive aquí, y no en la raíz del crate,
//! porque es el único sitio que ejecuta la suite completa: aislar el arnés en un
//! módulo deja el cambio de runner en un diff de una línea y hace verificable la
//! huella de cualquier medición que dependa de este archivo.

use anyhow::{anyhow, Result};
use std::path::PathBuf;

use crate::{diff_licenses_doc, doctor, package, render_licenses_regions, LICENSES_DOC};

/// Ejecuta el conjunto interno de puertas una vez cada una y en este orden:
/// disponibilidad de las descargas externas, licencias, calidad de código y
/// pruebas con recursos. Es el único camino que ejecuta las cuatro, y lo
/// consumen el corte, la etapa de corte de la publicación y el recorte de un tag
/// publicado. La primera es la más barata y la que más sentido tiene antes de
/// etiquetar: un origen retirado se descubre aquí y no en la CI del tag.
pub(crate) fn run_gate_set() -> Result<()> {
    crate::ui::run(false)?;
    check_download_sources_gate()?;
    check_licenses_gate()?;
    check_code_quality_gate()?;
    check_resource_tests_gate()?;
    Ok(())
}

/// Gate de disponibilidad: comprueba con una petición `HEAD` cada descarga externa
/// que consume el empaquetado o que promete la oferta de fuentes
/// (`package::external_download_urls`) y, además, descarga el archivo de fuentes del
/// motor para verificar su SHA-256 fijado, que es el que anuncia `SOURCE-OFFER.md`.
/// Es de solo lectura sobre orígenes públicos.
pub(crate) fn check_download_sources_gate() -> Result<()> {
    let pins = doctor::load_pins(&std::env::current_dir()?)?;
    let urls = package::external_download_urls(&pins)?;
    check_download_sources(&urls, &package::probe_https)?;
    package::verify_engine_source(&pins)
}

/// Recorre todas las `urls` con `probe` y falla con la lista completa de las que
/// no responden, no solo con la primera: quien corta ve de una vez qué orígenes
/// hay que sustituir. Separada de la E/S para probarla sin red.
fn check_download_sources(urls: &[String], probe: &dyn Fn(&str) -> Result<()>) -> Result<()> {
    let failures: Vec<String> = urls
        .iter()
        .filter_map(|url| probe(url).err().map(|e| format!("- {url}: {e:#}")))
        .collect();
    if failures.is_empty() {
        return Ok(());
    }
    anyhow::bail!(
        "{} de {} descargas externas no están disponibles y no se ha modificado nada: sustituye el origen o corrige el pin antes de cortar\n{}",
        failures.len(),
        urls.len(),
        failures.join("\n")
    )
}

/// Gate de licencias: falla con el diff si las regiones de inventario o de avisos de
/// `THIRD-PARTY-LICENSES.md` difieren de las generadas (paquetes, versiones,
/// licencias, familias, totales o textos). Envoltura de E/S sobre `diff_licenses_doc`.
pub(crate) fn check_licenses_gate() -> Result<()> {
    let (inventory, notices) = render_licenses_regions()?;
    let current = std::fs::read_to_string(LICENSES_DOC)?;
    diff_licenses_doc(&current, &inventory, &notices).map_err(|msg| anyhow!(msg))
}

/// Argumentos de `cargo` para `clippy`: sin features y, con `full`, con las
/// features completas, que es el conjunto que se distribuye y que el mismo corte
/// prueba. Sin la segunda variante, el código bajo `#[cfg(feature = ...)]` no se
/// lintearía en ningún sitio.
pub(crate) fn clippy_args(full: bool) -> Vec<&'static str> {
    let mut args = vec!["clippy", "--all-targets"];
    if full {
        args.extend(["--features", "full"]);
    }
    args.extend(["--locked", "--", "-D", "warnings"]);
    args
}

/// Gate de calidad de código: `cargo fmt --all --check` y `cargo clippy` sin
/// features y con `--features full`, con la salida heredada para que el diff o
/// los avisos queden visibles.
pub(crate) fn check_code_quality_gate() -> Result<()> {
    crate::ui::run(true)?;
    let fmt_status = std::process::Command::new("cargo")
        .args(["fmt", "--all", "--check"])
        .status()?;
    if !fmt_status.success() {
        anyhow::bail!(
            "código sin formatear: ejecuta `cargo fmt --all` y commitea el resultado antes de cortar"
        );
    }
    for (full, variant) in [(false, "sin features"), (true, "con `--features full`")] {
        let status = std::process::Command::new("cargo")
            .args(clippy_args(full))
            .status()?;
        if !status.success() {
            anyhow::bail!(
                "clippy {variant} reporta avisos: corrígelos y commitea antes de cortar (`cargo {}`)",
                clippy_args(full).join(" ")
            );
        }
    }
    Ok(())
}

/// Carpeta de compilación que informa `cargo metadata` (`target_directory`).
/// Así respeta `CARGO_TARGET_DIR` y `build.target-dir` sin replicar la lógica
/// de resolución de cargo.
fn cargo_target_dir() -> Result<PathBuf> {
    let out = std::process::Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps", "--locked"])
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

/// Ejecuta las pruebas ordinarias con FFmpeg fijado en el PATH, luego las
/// ignoradas que usan los recursos del producto y, en Windows, la E2E web.
/// Las dos fases de Rust son disjuntas y excluyen las mediciones de rendimiento.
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
    let ordinary = ordinary_gate_command(&bundles.ffmpeg)?.status()?;
    if !ordinary.success() {
        anyhow::bail!(
            "las pruebas ordinarias fallaron y no se ha modificado nada: corrígelas antes de cortar (reprodúcelo con `cargo xtask resource-gate`)"
        );
    }
    let ort_dylib = package::ort_dylib_path(&bundles.ort, triple)?;
    let engine_bin = bundles.engine.join(package::engine_binary_name(triple)?);
    package::stage_ffmpeg_beside(&bundles.ffmpeg, &staged_binaries_dir()?, triple)?;
    let status = resource_gate_command(&ort_dylib, &engine_bin, &bundles.ffmpeg)?.status()?;
    if !status.success() {
        anyhow::bail!(
            "las pruebas con recursos fallaron y no se ha modificado nada: corrígelas antes de cortar (reprodúcelo con `cargo xtask resource-gate`)"
        );
    }
    check_web_e2e_gate(&root, &ort_dylib, &engine_bin, &bundles.ffmpeg)
}

/// Paso final de la puerta de recursos: la suite E2E web sobre el binario
/// compilado con la feature completa. Solo se afirma en Windows; fuera de
/// esa plataforma se omite siempre con aviso, sin detectar canales.
fn check_web_e2e_gate(
    root: &std::path::Path,
    ort_dylib: &std::path::Path,
    engine_bin: &std::path::Path,
    ffmpeg_dir: &std::path::Path,
) -> Result<()> {
    if !cfg!(windows) {
        eprintln!("aviso: la suite E2E web solo se afirma en Windows; se omite en esta plataforma");
        return Ok(());
    }
    let status = web_e2e_command(root, ort_dylib, engine_bin, ffmpeg_dir)?.status()?;
    if !status.success() {
        anyhow::bail!(
            "la suite E2E web falló y no se ha modificado nada: corrígela antes de cortar (reprodúcelo con `npm run test:e2e` en web/)"
        );
    }
    Ok(())
}

/// Construye el proceso de la suite E2E web con el mismo entorno de bundles
/// que la fase de recursos.
pub(crate) fn web_e2e_command(
    root: &std::path::Path,
    ort_dylib: &std::path::Path,
    engine_bin: &std::path::Path,
    ffmpeg_dir: &std::path::Path,
) -> Result<std::process::Command> {
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let mut command = std::process::Command::new(npm);
    command
        .args(["run", "test:e2e"])
        .current_dir(root.join("web"))
        .env("ORT_DYLIB_PATH", ort_dylib)
        .env("QWEN3_TTS_BIN", engine_bin)
        .env(
            "PATH",
            package::path_with_prepended(ffmpeg_dir, std::env::var_os("PATH").as_deref())?,
        );
    Ok(command)
}

/// Argumentos de las pruebas ordinarias. `nextest` las ejecuta en paralelo:
/// algunas usan FFmpeg, pero ninguna necesita modelos ni el motor de síntesis.
pub(crate) fn ordinary_harness_args() -> [&'static str; 6] {
    [
        "nextest",
        "run",
        "--workspace",
        "--features",
        "full",
        "--locked",
    ]
}

/// Prefijo común de las mediciones del doblaje en vivo.
const LIVE_SESSION_MEASUREMENTS: &str = "live_session_gate_";

/// Programa y argumentos de la segunda fase: solo las pruebas ignoradas, con
/// `libtest` serial. `--test-threads 1` es obligatorio aquí y no en la fase
/// ordinaria: estas pruebas comparten el motor y, en paralelo, agotan el
/// presupuesto de síntesis. `nextest` lanza un proceso por prueba y cada uno
/// vuelve a arrancar el motor, así que en esta fase cuesta un 8 % más.
///
/// Las mediciones del doblaje en vivo quedan fuera: exigen compilación
/// optimizada y equipo limpio, duran más de una hora y la de voz real necesita
/// grabaciones que no se versionan. Se ejecutan a mano al cambiar ese recorrido.
pub(crate) fn resource_harness_args() -> [&'static str; 11] {
    [
        "test",
        "--workspace",
        "--features",
        "full",
        "--locked",
        "--",
        "--ignored",
        "--skip",
        LIVE_SESSION_MEASUREMENTS,
        "--test-threads",
        "1",
    ]
}

/// Anteponer el FFmpeg fijado evita ejercitar el binario del sistema. Las
/// variables del motor y de ONNX Runtime no se heredan en esta fase.
pub(crate) fn ordinary_gate_command(ffmpeg_dir: &std::path::Path) -> Result<std::process::Command> {
    let mut command = std::process::Command::new("cargo");
    command
        .env_remove("ORT_DYLIB_PATH")
        .env_remove("QWEN3_TTS_BIN")
        .env(
            "PATH",
            package::path_with_prepended(ffmpeg_dir, std::env::var_os("PATH").as_deref())?,
        )
        .args(ordinary_harness_args());
    Ok(command)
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

    /// La puerta de disponibilidad nombra todas las descargas que no responden y
    /// no se detiene en la primera.
    #[test]
    fn download_sources_gate_lists_every_unavailable_url() {
        let urls: Vec<String> = [
            "https://a.example/x",
            "https://b.example/y",
            "https://c.example/z",
        ]
        .iter()
        .map(|url| url.to_string())
        .collect();
        let probe = |url: &str| -> Result<()> {
            if url.contains("b.example") || url.contains("c.example") {
                anyhow::bail!("HTTP 404");
            }
            Ok(())
        };

        let error = check_download_sources(&urls, &probe)
            .unwrap_err()
            .to_string();

        assert!(error.starts_with("2 de 3 descargas externas no están disponibles"));
        assert!(error.contains("- https://b.example/y: HTTP 404"), "{error}");
        assert!(error.contains("- https://c.example/z: HTTP 404"), "{error}");
        assert!(!error.contains("a.example"), "{error}");
    }

    /// Con todas las descargas disponibles la puerta pasa.
    #[test]
    fn download_sources_gate_passes_when_all_respond() {
        let urls = vec!["https://a.example/x".to_string()];
        assert!(check_download_sources(&urls, &|_| Ok(())).is_ok());
    }

    /// La puerta de calidad lintea con `clippy` sin features y con `full`, ambas
    /// con `--locked` y avisos como error.
    #[test]
    fn quality_gate_runs_clippy_without_features_and_with_full() {
        assert_eq!(
            clippy_args(false),
            vec![
                "clippy",
                "--all-targets",
                "--locked",
                "--",
                "-D",
                "warnings"
            ]
        );
        assert_eq!(
            clippy_args(true),
            vec![
                "clippy",
                "--all-targets",
                "--features",
                "full",
                "--locked",
                "--",
                "-D",
                "warnings"
            ]
        );
    }

    /// La fase ordinaria corre con `nextest` en paralelo y con las features
    /// completas; no pide las pruebas ignoradas, que pertenecen a la otra fase.
    #[test]
    fn resource_gate_ordinary_phase_uses_nextest_with_full_features() {
        assert_eq!(
            ordinary_harness_args().to_vec(),
            vec![
                "nextest",
                "run",
                "--workspace",
                "--features",
                "full",
                "--locked"
            ]
        );
        assert!(
            !resource_harness_args().contains(&"--run-ignored"),
            "la fase de recursos no usa nextest"
        );
    }

    /// La fase de recursos corre solo las ignoradas con `libtest` serial: es el
    /// único arnés donde el paralelismo no paga porque cada prueba comparte el
    /// motor. Deja fuera las mediciones del doblaje en vivo, que sin optimizar
    /// se niegan a correr.
    #[test]
    fn resource_gate_resource_phase_runs_libtest_serially() {
        assert_eq!(
            resource_harness_args().to_vec(),
            vec![
                "test",
                "--workspace",
                "--features",
                "full",
                "--locked",
                "--",
                "--ignored",
                "--skip",
                "live_session_gate_",
                "--test-threads",
                "1"
            ]
        );
    }

    /// Las dos fases particionan la suite: la ordinaria no puede seleccionar
    /// ignoradas y la de recursos solo puede seleccionar ignoradas, de modo que
    /// ninguna prueba se ejecuta dos veces. Solo quedan sin ejecutar las
    /// mediciones del doblaje en vivo.
    #[test]
    fn resource_gate_partitions_suite_without_repetition() {
        let ordinary = ordinary_harness_args();
        let resources = resource_harness_args();
        assert!(!ordinary.contains(&"--ignored"), "{ordinary:?}");
        assert!(!ordinary.contains(&"--include-ignored"), "{ordinary:?}");
        assert!(resources.contains(&"--ignored"), "{resources:?}");
        let ignored_position = resources
            .iter()
            .position(|arg| *arg == "--ignored")
            .expect("la fase de recursos declara --ignored");
        assert!(
            resources[..ignored_position].contains(&"--"),
            "el filtro de libtest debe ir tras `--`: {resources:?}"
        );
    }

    /// La fase ordinaria usa FFmpeg del bundle y no hereda las variables del motor.
    #[test]
    fn resource_gate_ordinary_phase_uses_pinned_ffmpeg_without_engine_env() {
        let ffmpeg_dir = std::path::Path::new("/bundles/ffmpeg");
        let command = ordinary_gate_command(ffmpeg_dir).expect("el comando debe construirse");
        let path = command
            .get_envs()
            .find_map(|(key, value)| (key == "PATH").then_some(value).flatten())
            .expect("PATH debe estar presente");
        assert_eq!(
            std::env::split_paths(path).next().as_deref(),
            Some(ffmpeg_dir)
        );
        let envs: Vec<(String, bool)> = command
            .get_envs()
            .map(|(key, value)| (key.to_string_lossy().into_owned(), value.is_none()))
            .collect();
        let removed = |name: &str| envs.iter().any(|(key, unset)| key == name && *unset);
        assert!(removed("ORT_DYLIB_PATH"), "{envs:?}");
        assert!(removed("QWEN3_TTS_BIN"), "{envs:?}");
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ordinary_harness_args().to_vec());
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

    /// La suite web corre con `npm run test:e2e` en `web/`, con el mismo
    /// entorno de bundles que la fase de recursos.
    #[test]
    fn web_e2e_command_runs_npm_script_with_the_resource_env() {
        let root = std::path::Path::new("/repo");
        let command = web_e2e_command(
            root,
            std::path::Path::new("/ort/libonnxruntime.so"),
            std::path::Path::new("/engine/qwen_tts"),
            std::path::Path::new("/bundles/ffmpeg"),
        )
        .expect("el comando debe construirse");
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["run", "test:e2e"]);
        assert_eq!(
            command.get_current_dir(),
            Some(std::path::Path::new("/repo/web"))
        );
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
        assert!(get("PATH").is_some_and(|path| path.starts_with("/bundles/ffmpeg")));
    }

    /// Todo `cargo` de `xtask` que resuelve dependencias lleva `--locked`: ante un
    /// `Cargo.lock` inconsistente, Cargo lo reescribiría en vez de fallar. La
    /// prueba recorre las invocaciones y falla si una nueva omite el flag, en
    /// lugar de añadirlo a un solo sitio.
    #[test]
    fn every_cargo_invocation_that_resolves_dependencies_is_locked() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut checked = 0usize;
        for entry in std::fs::read_dir(&dir).expect("se lee el directorio de xtask") {
            let path = entry.expect("se lee la entrada").path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("se lee el fuente");
            for (index, line) in text.lines().enumerate() {
                if !line.contains("Command::new(\"cargo\")") {
                    continue;
                }
                checked += 1;
                let window: String = text
                    .lines()
                    .skip(index)
                    .take(12)
                    .collect::<Vec<_>>()
                    .join("\n");
                // `cargo nextest --version` solo consulta el arnés instalado: no
                // resuelve dependencias y no necesita `--locked`.
                let resolves = [
                    "build",
                    "clippy",
                    "nextest\", \"run",
                    "test\", \"--workspace",
                    "metadata",
                    "fetch",
                ]
                .iter()
                .any(|sub| window.contains(sub));
                // Los argumentos de `clippy` vienen de `clippy_args`, cuya prueba
                // fija `--locked` en ambas variantes.
                if resolves {
                    assert!(
                        window.contains("\"--locked\"") || window.contains("clippy_args("),
                        "{}:{} invoca cargo sin --locked: {window}",
                        path.display(),
                        index + 1
                    );
                }
            }
        }
        assert!(checked > 0, "debe haber invocaciones de cargo que revisar");
    }
}
