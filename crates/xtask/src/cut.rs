// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! `xtask cut`: prepara una versión sin tocar git.
//!
//! El corte calcula los seis archivos portadores en memoria, los valida como
//! conjunto y solo entonces escribe. La escritura deja un registro en el
//! directorio git (nunca en el árbol de trabajo) con los bytes originales y los
//! esperados de cada archivo, de modo que un corte interrumpido se reconoce al
//! arrancar de nuevo y se completa o se deshace sin sobrescribir cambios ajenos.

use anyhow::{anyhow, bail, Result};
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::publish::git;
use crate::{
    last_tag, promote_changelog_text, render_source_offer, source_offer_inputs_at, today_iso,
    validate_changelog_text, CURATOR_MARKER,
};

/// Los seis archivos del corte, en el orden en que se escriben.
pub(crate) const VERSION_HOLDERS: [&str; 6] = [
    "src/main.rs",
    "Cargo.toml",
    "Cargo.lock",
    "tests/golden/cli_version.json",
    "SOURCE-OFFER.md",
    "CHANGELOG.md",
];

/// Patrón que localiza la versión en un portador de texto: grupo 1 y grupo 3 son
/// los bytes ajenos al reemplazo, grupo 2 es la versión.
pub(crate) fn patron_de(rel_path: &str) -> &'static str {
    match rel_path {
        "src/main.rs" => r#"(const VERSION:\s*&str\s*=\s*")([^"]+)(")"#,
        "Cargo.toml" => {
            r#"(name\s*=\s*"ai-voice-interconnector"\s*\n[^\[]*?version\s*=\s*")([^"]+)(")"#
        }
        "Cargo.lock" => r#"(name\s*=\s*"ai-voice-interconnector"\s*\nversion\s*=\s*")([^"]+)(")"#,
        "tests/golden/cli_version.json" => r#"("version":\s*")([^"]+)(")"#,
        _ => "",
    }
}

/// Un archivo del corte con el contenido anterior y el esperado.
#[derive(Debug)]
pub(crate) struct PlannedFile {
    pub path: PathBuf,
    pub original: String,
    pub expected: String,
}

/// El conjunto que el corte escribiría, calculado sin tocar el disco de escritura.
#[derive(Debug)]
pub(crate) struct CutPlan {
    pub version: String,
    pub files: Vec<PlannedFile>,
}

/// El estado del repositorio que la prevalidación necesita, resuelto una vez para
/// que el cálculo y la validación trabajen sobre la misma foto.
pub(crate) struct RepoState {
    pub last_tag: String,
    pub porcelain: String,
    pub commits_since_tag: usize,
    pub changelog: String,
    pub date: String,
}

/// Qué encontró la reanudación al arrancar.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ResumeOutcome {
    /// No había registro de un corte anterior.
    NoRegistry,
    /// Un corte interrumpido se había deshecho por completo: el registro se retiró.
    RolledBack,
    /// Un corte interrumpido se completó hacia el conjunto esperado.
    Resumed,
    /// El corte ya estaba aplicado por completo: el registro se retiró.
    AlreadyApplied,
}

/// Convierte `X.Y.Z` canónico en su terna numérica. Rechaza ceros a la izquierda,
/// sufijos, signos y longitudes distintas de tres componentes.
pub(crate) fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0u64; 3];
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if part.len() > 1 && part.starts_with('0') {
            return None;
        }
        out[i] = part.parse().ok()?;
    }
    Some((out[0], out[1], out[2]))
}

/// Comprueba que `CHANGELOG.md` está listo para promoverlo: una sola cabecera
/// `## [No publicado]` y ningún marcador pendiente en su cuerpo.
pub(crate) fn check_curated(changelog: &str) -> Result<()> {
    let heading = "## [No publicado]";
    let count = changelog
        .lines()
        .filter(|l| l.trim_start().starts_with(heading))
        .count();
    if count == 0 {
        bail!(
            "no se encontró la sección ## [No publicado] en CHANGELOG.md — cura la sección antes del corte"
        );
    }
    if count > 1 {
        bail!(
            "CHANGELOG.md tiene {} cabeceras ## [No publicado]; deja una sola antes del corte",
            count
        );
    }
    let pos = crate::find_heading_offset(changelog, heading)
        .ok_or_else(|| anyhow!("no se pudo localizar la cabecera ## [No publicado]"))?;
    let after = &changelog[pos + heading.len()..];
    let body_end = after.find("\n## [").unwrap_or(after.len());
    if after[..body_end].contains(CURATOR_MARKER) {
        bail!(
            "la sección ## [No publicado] conserva marcadores `<!-- TODO: curar -->`: cúrala antes del corte"
        );
    }
    Ok(())
}

/// Valida lo barato y determinista antes de calcular nada que escriba: versión,
/// árbol, commits desde el último tag y curación del CHANGELOG. La rama no se
/// exige aquí: el corte no tiene efectos remotos.
pub(crate) fn prevalidate(version: &str, state: &RepoState) -> Result<()> {
    let Some(new_version) = parse_version(version) else {
        bail!(
            "versión inválida '{}': debe ser X.Y.Z canónico, sin ceros a la izquierda ni sufijos (ej. 0.51.0)",
            version
        );
    };
    let Some(ultima) = parse_version(state.last_tag.trim_start_matches('v')) else {
        bail!(
            "el último tag '{}' no es X.Y.Z canónico; no se puede comparar la versión",
            state.last_tag
        );
    };
    if new_version <= ultima {
        bail!(
            "la versión {} no es mayor que el último tag v{}",
            version,
            state.last_tag
        );
    }
    if !state.porcelain.trim().is_empty() {
        bail!(
            "working tree con cambios pendientes, incluidos no rastreados: commitea o stashea antes del corte\n{}",
            state.porcelain.trim()
        );
    }
    if state.commits_since_tag == 0 {
        bail!(
            "no hay commits desde el tag v{} — el rango está vacío; commitea antes del corte",
            state.last_tag
        );
    }
    check_curated(&state.changelog)
}

/// Sustituye la versión en un portador de texto. Exige exactamente una
/// coincidencia y conserva el resto de los bytes: la transformación es pura.
pub(crate) fn bump_text(rel_path: &str, text: &str, version: &str) -> Result<String> {
    let patron = patron_de(rel_path);
    if patron.is_empty() {
        bail!("no hay patrón de versión para {}", rel_path);
    }
    let re = Regex::new(patron)?;
    let apariciones = re.find_iter(text).count();
    if apariciones == 0 {
        bail!("no se encontró la versión en {}", rel_path);
    }
    if apariciones > 1 {
        bail!(
            "{} tiene {} apariciones de la versión; el corte exige una sola y no elige por su cuenta",
            rel_path,
            apariciones
        );
    }
    let result = re.replace_all(text, |caps: &regex::Captures| {
        format!("{}{}{}", &caps[1], version, &caps[3])
    });
    Ok(result.into_owned())
}

/// Calcula los cuatro portadores de texto desde el directorio del repositorio.
fn plan_holders(root: &Path, version: &str) -> Result<Vec<PlannedFile>> {
    let mut files = Vec::with_capacity(4);
    for rel_path in [
        "src/main.rs",
        "Cargo.toml",
        "Cargo.lock",
        "tests/golden/cli_version.json",
    ] {
        let original = std::fs::read_to_string(root.join(rel_path))?;
        let expected = bump_text(rel_path, &original, version)?;
        files.push(PlannedFile {
            path: PathBuf::from(rel_path),
            original,
            expected,
        });
    }
    Ok(files)
}

/// Calcula los seis contenidos del corte a partir de una foto del repositorio,
/// sin escribir nada.
pub(crate) fn plan_cut(root: &Path, version: &str, state: &RepoState) -> Result<CutPlan> {
    let mut files = plan_holders(root, version)?;

    let (pins, mpl_crates) = source_offer_inputs_at(root)?;
    let offer_original = std::fs::read_to_string(root.join("SOURCE-OFFER.md"))?;
    let offer_expected = render_source_offer(version, &pins, &mpl_crates)?;
    files.push(PlannedFile {
        path: PathBuf::from("SOURCE-OFFER.md"),
        original: offer_original,
        expected: offer_expected,
    });

    let changelog_expected =
        promote_changelog_text(&state.changelog, version, &state.last_tag, &state.date)?;
    files.push(PlannedFile {
        path: PathBuf::from("CHANGELOG.md"),
        original: state.changelog.clone(),
        expected: changelog_expected,
    });

    Ok(CutPlan {
        version: version.to_string(),
        files,
    })
}

/// Valida el plan completo en memoria: conjunto exacto de archivos, ningún
/// portador inmóvil y CHANGELOG promovido coherente.
pub(crate) fn validate_plan(plan: &CutPlan) -> Result<()> {
    let mut planned_paths: Vec<String> = plan
        .files
        .iter()
        .map(|f| f.path.to_string_lossy().replace('\\', "/"))
        .collect();
    planned_paths.sort();
    let mut expected_paths: Vec<String> = VERSION_HOLDERS.iter().map(|p| p.to_string()).collect();
    expected_paths.sort();
    if planned_paths != expected_paths {
        bail!(
            "el corte prevé {:?}; se esperaban exactamente los seis portadores {:?}",
            planned_paths,
            expected_paths
        );
    }
    for f in &plan.files {
        if f.original == f.expected {
            bail!(
                "{} no cambiaría con la versión {}: el portador ya la contiene o no la contiene",
                f.path.display(),
                plan.version
            );
        }
    }
    let changelog = plan
        .files
        .iter()
        .find(|f| f.path.to_string_lossy().ends_with("CHANGELOG.md"))
        .map(|f| f.expected.as_str())
        .ok_or_else(|| anyhow!("el plan no incluye CHANGELOG.md"))?;
    validate_changelog_text(changelog, &plan.version)
}

/// Directorio del registro de corte dentro del directorio git del worktree, de
/// modo que sobreviva a `clean` y no aparezca nunca en `git status`.
fn registry_dir() -> Result<PathBuf> {
    let dir = git(Path::new("."), &["rev-parse", "--absolute-git-dir"])?;
    Ok(PathBuf::from(dir.trim()).join("avi-cut"))
}

/// Clave estable para guardar las copias dentro del registro: la ruta
/// normalizada sin raíz ni unidad, de modo que una ruta absoluta nunca escape
/// del directorio del registro.
fn storage_key(rel_path: &str) -> String {
    rel_path
        .replace('\\', "/")
        .replace(':', "")
        .trim_start_matches('/')
        .to_string()
}

/// Guarda el manifest y las copias de originales y esperados.
fn save_registry(reg: &Path, plan: &CutPlan) -> Result<()> {
    std::fs::create_dir_all(reg.join("original"))?;
    std::fs::create_dir_all(reg.join("expected"))?;
    let mut entries = Vec::with_capacity(plan.files.len());
    for f in &plan.files {
        let rel_path = f.path.to_string_lossy().replace('\\', "/");
        for (dir, content) in [("original", &f.original), ("expected", &f.expected)] {
            let dest = reg.join(dir).join(storage_key(&rel_path));
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&dest, content)?;
        }
        entries.push(serde_json::json!({
            "path": rel_path,
            "key": storage_key(&rel_path),
            "original_sha256": avi_store::sha256_hex(f.original.as_bytes()),
            "expected_sha256": avi_store::sha256_hex(f.expected.as_bytes()),
            "estado": "pendiente",
        }));
    }
    let manifest = serde_json::json!({
        "version": plan.version,
        "files": entries,
    });
    std::fs::write(
        reg.join("manifest.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    Ok(())
}

/// Marca en el manifest que un archivo ya se escribió.
fn mark_written(reg: &Path, path: &Path) -> Result<()> {
    let manifest_path = reg.join("manifest.json");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(&manifest_path)?)?;
    let rel = path.to_string_lossy().replace('\\', "/");
    if let Some(files) = manifest["files"].as_array_mut() {
        for entry in files.iter_mut() {
            if entry["path"].as_str() == Some(rel.as_str()) {
                entry["estado"] = Value::String("escrito".to_string());
            }
        }
    }
    std::fs::write(manifest_path, serde_json::to_string_pretty(&manifest)?)?;
    Ok(())
}

/// Escribe el plan con registro. Re-verifica los bytes y el índice antes del
/// primer reemplazo y actualiza el registro después de cada uno: seis escrituras
/// independientes no son atómicas y el registro lo dice.
pub(crate) fn apply_plan(plan: &CutPlan) -> Result<()> {
    for f in &plan.files {
        let actual = std::fs::read_to_string(&f.path)?;
        if actual != f.original {
            bail!(
                "{} cambió desde que se calculó el plan: no se escribe nada",
                f.path.display()
            );
        }
    }
    let index = std::process::Command::new("git")
        .args(["diff", "--cached", "--quiet"])
        .status()?;
    if !index.success() {
        bail!(
            "el índice de git tiene cambios preparados: confírmalos o descártalos antes del corte"
        );
    }
    apply_with(plan, &registry_dir()?)
}

/// Núcleo de escritura, con el directorio del registro como entrada para poder
/// probar la recuperación sin tocar el repositorio real. El registro solo sirve
/// para reanudar un corte interrumpido: se retira al escribir el último archivo,
/// porque si quedara, el corte de la versión siguiente vería sus archivos como
/// ajenos y se detendría.
pub(crate) fn apply_with(plan: &CutPlan, reg: &Path) -> Result<()> {
    save_registry(reg, plan)?;
    for f in &plan.files {
        std::fs::write(&f.path, &f.expected).map_err(|e| {
            anyhow!(
                "no se pudo escribir {}: {} — el registro de corte en {} permite reanudar",
                f.path.display(),
                e,
                reg.display()
            )
        })?;
        mark_written(reg, &f.path)?;
    }
    std::fs::remove_dir_all(reg)?;
    Ok(())
}

/// Clasifica el estado actual de cada archivo del registro y reanuda: deshace,
/// completa o se detiene ante bytes ajenos.
pub(crate) fn recover_at(reg: &Path) -> Result<ResumeOutcome> {
    let manifest_path = reg.join("manifest.json");
    if !manifest_path.exists() {
        return Ok(ResumeOutcome::NoRegistry);
    }
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path)?).map_err(|e| {
            anyhow!(
                "registro de corte ilegible en {}: {} — consérvalo y revísalo a mano",
                manifest_path.display(),
                e
            )
        })?;
    let files = manifest["files"]
        .as_array()
        .ok_or_else(|| anyhow!("registro de corte sin lista de archivos"))?;

    let mut originales = 0usize;
    let mut escritos = 0usize;
    let mut ajenos: Vec<String> = Vec::new();
    for entry in files {
        let rel_path = entry["path"]
            .as_str()
            .ok_or_else(|| anyhow!("registro de corte con entrada sin ruta"))?;
        let sha_actual = match std::fs::read_to_string(rel_path) {
            Ok(text) => avi_store::sha256_hex(text.as_bytes()),
            Err(_) => {
                ajenos.push(rel_path.to_string());
                continue;
            }
        };
        if sha_actual == entry["original_sha256"].as_str().unwrap_or_default() {
            originales += 1;
        } else if sha_actual == entry["expected_sha256"].as_str().unwrap_or_default() {
            escritos += 1;
        } else {
            ajenos.push(rel_path.to_string());
        }
    }
    if !ajenos.is_empty() {
        bail!(
            "el registro de corte encontró bytes ajenos en {:?}: no se sobrescribe nada; revisa esos archivos y retira el registro en {} cuando decidas",
            ajenos,
            manifest_path.display()
        );
    }
    if escritos == files.len() {
        std::fs::remove_dir_all(reg)?;
        return Ok(ResumeOutcome::AlreadyApplied);
    }
    if originales == files.len() {
        std::fs::remove_dir_all(reg)?;
        return Ok(ResumeOutcome::RolledBack);
    }
    for entry in files {
        let rel_path = entry["path"].as_str().unwrap_or_default();
        let sha_actual = avi_store::sha256_hex(std::fs::read_to_string(rel_path)?.as_bytes());
        if sha_actual == entry["expected_sha256"].as_str().unwrap_or_default() {
            continue;
        }
        let key = entry["key"]
            .as_str()
            .ok_or_else(|| anyhow!("registro de corte sin clave de copia"))?;
        let expected = std::fs::read_to_string(reg.join("expected").join(key))?;
        std::fs::write(rel_path, expected)?;
    }
    std::fs::remove_dir_all(reg)?;
    Ok(ResumeOutcome::Resumed)
}

/// Resuelve la foto del repositorio que la prevalidación y el cálculo comparten.
fn load_state(root: &Path) -> Result<RepoState> {
    let last = last_tag()?;
    let porcelain = git(root, &["status", "--porcelain"])?;
    let commits = git(root, &["rev-list", "--count", &format!("v{last}..HEAD")])?;
    let commits_since_tag = commits.trim().parse().unwrap_or(0);
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md"))?;
    let date = today_iso()?;
    Ok(RepoState {
        last_tag: last,
        porcelain,
        commits_since_tag,
        changelog,
        date,
    })
}

/// Prevalidación, plan y validación en memoria. No ejecuta puertas ni escribe.
pub(crate) fn up_to_gates(
    root: &Path,
    version: &str,
    state: &RepoState,
    gates: &dyn Fn() -> Result<()>,
) -> Result<CutPlan> {
    prevalidate(version, state)?;
    let plan = plan_cut(root, version, state)?;
    validate_plan(&plan)?;
    gates()?;
    Ok(plan)
}

/// Punto de entrada de `cargo xtask cut X.Y.Z`.
pub(crate) fn run(version: &str) -> Result<()> {
    run_with_deps(
        Path::new("."),
        version,
        &crate::pins::ensure_nextest,
        &crate::gates::run_gate_set,
    )
}

/// Punto de entrada con las dependencias externas inyectables: la comprobación
/// del arnés corre primero, y solo después la recuperación y las puertas.
pub(crate) fn run_with_deps(
    root: &Path,
    version: &str,
    preconditions: &dyn Fn() -> Result<()>,
    gates: &dyn Fn() -> Result<()>,
) -> Result<()> {
    preconditions()?;
    match recover_at(&registry_dir()?)? {
        ResumeOutcome::AlreadyApplied => {
            println!("el corte de esta versión ya estaba aplicado; registro retirado");
            return Ok(());
        }
        ResumeOutcome::Resumed => println!("se completó un corte interrumpido"),
        ResumeOutcome::RolledBack => {
            println!("un corte interrumpido se había deshecho por completo; registro retirado")
        }
        ResumeOutcome::NoRegistry => {}
    }
    let state = load_state(root)?;
    let plan = up_to_gates(root, version, &state, gates)?;
    apply_plan(&plan)?;
    println!(
        "corte {} aplicado en {} archivos; revisa el diff y publica con `cargo xtask publish {} --message-file <ruta>`",
        version,
        plan.files.len(),
        version
    );
    println!("{}", tests_os_line(std::env::consts::OS));
    Ok(())
}

/// Línea final del corte: nombra el SO del host, el único en el que se
/// ejecutaron las pruebas, para que la cobertura de ese SO sea visible.
fn tests_os_line(os: &str) -> String {
    format!("las pruebas se ejecutaron en {os}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::first_party::repo_root;

    /// La línea final nombra el SO recibido y dice que en él corrieron las pruebas.
    #[test]
    fn tests_os_line_names_the_host_os() {
        let line = tests_os_line("windows");
        assert!(line.contains("windows"), "{line}");
        assert!(line.contains("pruebas"), "{line}");
    }

    /// Raíz del repositorio, resuelta desde el manifiesto del crate.
    /// Versión de ensayo derivada del portador `src/main.rs`: la siguiente
    /// minor. Las pruebas leen portadores reales, así que no pueden fijar la
    /// versión: en CI el árbol está en el tag recién cortado y un valor fijo
    /// dejaría de cambiar el portador.
    fn probe_version(root: &Path) -> String {
        let text = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
        let re = Regex::new(r#"const VERSION:\s*&str\s*=\s*"(\d+)\.(\d+)\.\d+""#).unwrap();
        let caps = re.captures(&text).expect("VERSION legible en src/main.rs");
        let major: u32 = caps[1].parse().unwrap();
        let minor: u32 = caps[2].parse().unwrap();
        format!("{}.{}.0", major, minor + 1)
    }

    /// CHANGELOG curado con una sección pendiente y una ya publicada.
    fn curated_changelog() -> String {
        [
            "# Changelog",
            "",
            "## Tabla de contenidos",
            "",
            "- [No publicado](#no-publicado)",
            "- [0.50.0 — 2026-11-01](#0500--2026-11-01)",
            "",
            "## [No publicado]",
            "",
            "### Cambiado",
            "",
            "- cambio curado a mano.",
            "",
            "## [0.50.0] — 2026-11-01",
            "",
            "### Cambiado",
            "",
            "- release previa ya publicada.",
            "",
            "[0.50.0]: https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/compare/v0.49.0...v0.50.0",
            "",
        ]
        .join("\n")
    }

    fn state(last: &str, changelog: String) -> RepoState {
        RepoState {
            last_tag: last.to_string(),
            porcelain: String::new(),
            commits_since_tag: 3,
            changelog,
            date: "2026-12-02".to_string(),
        }
    }

    fn git(root: &Path, args: &[&str]) -> String {
        crate::publish::git(root, args).unwrap()
    }

    /// Crea un repositorio temporal con versiones reales en los seis portadores.
    fn isolated_cut_repo() -> (tempfile::TempDir, PathBuf, String, String) {
        let work = tempfile::TempDir::new().unwrap();
        let root = work.path().to_path_buf();
        git(&root, &["init", "-b", "main"]).to_string();
        git(&root, &["config", "user.email", "prueba@ejemplo.invalid"]);
        git(&root, &["config", "user.name", "Prueba"]);
        git(&root, &["config", "commit.gpgsign", "false"]);
        write_probe_holders(&root);
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "-m", "base"]);
        git(&root, &["tag", "-a", "v0.50.0", "-m", "base"]);
        let head = git(&root, &["rev-parse", "HEAD"]).trim().to_string();
        let tags = git(&root, &["tag", "--list"]);
        (work, root, head, tags)
    }

    fn write_probe_holders(root: &Path) {
        let current = probe_version(&repo_root());
        let (major, minor, _) = parse_version(&current).unwrap();
        let probe = format!("{major}.{}.0", minor - 1);
        for rel_path in VERSION_HOLDERS {
            let content = match rel_path {
                "src/main.rs" => format!(
                    "const VERSION: &str = \"{probe}\";\n"
                ),
                "Cargo.toml" => format!(
                    "[package]\nname = \"ai-voice-interconnector\"\nversion = \"{probe}\"\n\n[workspace]\n\n[features]\nfull = []\n"
                ),
                "Cargo.lock" => format!(
                    "[[package]]\nname = \"ai-voice-interconnector\"\nversion = \"{probe}\"\n"
                ),
                "tests/golden/cli_version.json" => {
                    format!("{{\"version\": \"{probe}\"}}\n")
                }
                "SOURCE-OFFER.md" => {
                    std::fs::read_to_string(repo_root().join("SOURCE-OFFER.md")).unwrap()
                }
                "CHANGELOG.md" => curated_changelog(),
                _ => unreachable!(),
            };
            let path = root.join(rel_path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let pins = repo_root().join("packaging").join("pins.json");
        let bundle_manifest = repo_root().join("packaging").join("bundle-manifest.json");
        let manifest = repo_root().join("crates").join("xtask").join("Cargo.toml");
        for source in [pins, bundle_manifest, manifest] {
            let rel = source.strip_prefix(repo_root()).unwrap();
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::copy(source, path).unwrap();
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let base = avi_shared::paths::system_temp_dir().expect("temporal del sistema");
        let dir = base.join(format!("avi-cut-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_plan(base: &Path) -> CutPlan {
        let a = base.join("a.txt");
        let b = base.join("b.txt");
        std::fs::write(&a, "original-a").unwrap();
        std::fs::write(&b, "original-b").unwrap();
        CutPlan {
            version: "0.51.0".to_string(),
            files: vec![
                PlannedFile {
                    path: a,
                    original: "original-a".to_string(),
                    expected: "esperado-a".to_string(),
                },
                PlannedFile {
                    path: b,
                    original: "original-b".to_string(),
                    expected: "esperado-b".to_string(),
                },
            ],
        }
    }

    #[test]
    fn parse_version_rejects_non_canonical() {
        assert_eq!(parse_version("0.51.0"), Some((0, 51, 0)));
        for invalid in [
            "0.051.0",
            "1.2",
            "1.2.3.4",
            "1.2.3-rc1",
            "v1.2.3",
            "",
            "1..3",
        ] {
            assert_eq!(parse_version(invalid), None, "{}", invalid);
        }
    }

    /// La comprobación del arnés corre antes que las puertas: si falla, ninguna
    /// puerta se ejecuta y no se escribe nada.
    #[test]
    fn nextest_pin_check_runs_before_gates() {
        let order = std::cell::RefCell::new(Vec::new());
        let preconditions = || {
            order.borrow_mut().push("pin");
            Err(anyhow::anyhow!(
                "cargo nextest 0.9.152 no coincide con el pin 0.9.148"
            ))
        };
        let gates = || {
            order.borrow_mut().push("puertas");
            Ok(())
        };
        let err = run_with_deps(&repo_root(), "0.51.0", &preconditions, &gates)
            .expect_err("el pin distinto debe abortar el corte");
        assert!(err.to_string().contains("0.9.148"), "{err}");
        assert_eq!(order.borrow().as_slice(), ["pin"]);
    }

    #[test]
    fn cut_prevalidates_before_running_gates() {
        let calls = std::cell::Cell::new(0);
        let gates = || {
            calls.set(calls.get() + 1);
            Ok(())
        };

        let err = up_to_gates(
            &repo_root(),
            "0.50.0",
            &state("0.50.0", curated_changelog()),
            &gates,
        )
        .unwrap_err();
        assert!(err.to_string().contains("no es mayor"), "{}", err);

        let mut dirty = state("0.50.0", curated_changelog());
        dirty.porcelain = " M src/main.rs\n".to_string();
        assert!(up_to_gates(&repo_root(), &probe_version(&repo_root()), &dirty, &gates).is_err());

        let mut no_commits = state("0.50.0", curated_changelog());
        no_commits.commits_since_tag = 0;
        assert!(up_to_gates(
            &repo_root(),
            &probe_version(&repo_root()),
            &no_commits,
            &gates
        )
        .is_err());

        let uncurated = "# Changelog\n\n## [No publicado]\n\n<!-- TODO: curar -->\n";
        assert!(up_to_gates(
            &repo_root(),
            &probe_version(&repo_root()),
            &state("0.50.0", uncurated.to_string()),
            &gates
        )
        .is_err());

        assert_eq!(
            calls.get(),
            0,
            "ninguna puerta debe ejecutarse al prevalidar"
        );
    }

    #[test]
    fn cut_validates_all_portadores_in_memory() {
        let root = repo_root();
        let before: Vec<String> = VERSION_HOLDERS
            .iter()
            .map(|p| std::fs::read_to_string(root.join(p)).unwrap_or_default())
            .collect();

        let probe = probe_version(&root);
        let plan = plan_cut(&root, &probe, &state("0.50.0", curated_changelog())).unwrap();
        validate_plan(&plan).unwrap();

        assert_eq!(plan.files.len(), 6);
        let mut planned_paths: Vec<String> = plan
            .files
            .iter()
            .map(|f| f.path.to_string_lossy().replace('\\', "/"))
            .collect();
        planned_paths.sort();
        let mut expected_paths: Vec<String> =
            VERSION_HOLDERS.iter().map(|p| p.to_string()).collect();
        expected_paths.sort();
        assert_eq!(planned_paths, expected_paths);
        for f in &plan.files {
            assert_ne!(f.original, f.expected, "{} no cambiaria", f.path.display());
            assert!(
                f.expected.contains(&probe),
                "{} sin versión nueva",
                f.path.display()
            );
        }

        let after: Vec<String> = VERSION_HOLDERS
            .iter()
            .map(|p| std::fs::read_to_string(root.join(p)).unwrap_or_default())
            .collect();
        assert_eq!(before, after, "el cálculo no debe escribir ningún byte");
    }

    #[test]
    fn cut_preserves_portadores_and_index_on_validation_failure() {
        let (_work, root, head, _tags) = isolated_cut_repo();
        let before: Vec<String> = VERSION_HOLDERS
            .iter()
            .map(|p| std::fs::read_to_string(root.join(p)).unwrap_or_default())
            .collect();

        let mut plan = plan_cut(
            &root,
            &probe_version(&root),
            &state("0.50.0", curated_changelog()),
        )
        .unwrap();
        plan.files[0].expected = plan.files[0].original.clone();
        assert!(validate_plan(&plan).is_err());

        let after: Vec<String> = VERSION_HOLDERS
            .iter()
            .map(|p| std::fs::read_to_string(root.join(p)).unwrap_or_default())
            .collect();
        assert_eq!(
            before, after,
            "un fallo de validación no debe tocar los portadores"
        );
        assert_eq!(git(&root, &["rev-parse", "HEAD"]).trim(), head.trim());
        assert!(git(&root, &["diff", "--cached", "--name-only"])
            .trim()
            .is_empty());
    }

    #[test]
    fn cut_uses_each_gate_once() {
        let calls = std::cell::Cell::new(0);
        let gates = || {
            calls.set(calls.get() + 1);
            Ok(())
        };
        let plan = up_to_gates(
            &repo_root(),
            &probe_version(&repo_root()),
            &state("0.50.0", curated_changelog()),
            &gates,
        )
        .unwrap();
        assert_eq!(
            calls.get(),
            1,
            "el conjunto de puertas se ejecuta una sola vez"
        );
        assert_eq!(plan.files.len(), 6);
    }

    #[test]
    fn cut_changes_exactly_six_paths_without_git_side_effects() {
        let (_work, root, head, tags) = isolated_cut_repo();

        let plan = up_to_gates(
            &root,
            &probe_version(&repo_root()),
            &state("0.50.0", curated_changelog()),
            &|| Ok(()),
        )
        .unwrap();
        assert_eq!(plan.files.len(), 6);

        assert_eq!(
            git(&root, &["rev-parse", "HEAD"]).trim(),
            head.trim(),
            "sin commits nuevos"
        );
        assert_eq!(git(&root, &["tag", "--list"]), tags, "sin tags nuevos");
        assert_eq!(
            git(&root, &["status", "--porcelain"]),
            "",
            "sin efectos en el árbol"
        );
    }

    #[test]
    fn cut_writes_plan_and_retires_registry() {
        let base = temp_dir("escritura");
        let plan = sample_plan(&base);
        let reg = base.join("registro");
        apply_with(&plan, &reg).unwrap();

        for f in &plan.files {
            assert_eq!(std::fs::read_to_string(&f.path).unwrap(), f.expected);
        }
        assert!(!reg.exists(), "un corte completo no deja registro");
        assert_eq!(recover_at(&reg).unwrap(), ResumeOutcome::NoRegistry);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cut_recovers_after_partial_write() {
        let base = temp_dir("recuperacion");
        let plan = sample_plan(&base);
        let reg = base.join("registro");
        save_registry(&reg, &plan).unwrap();
        std::fs::write(&plan.files[0].path, &plan.files[0].expected).unwrap();
        mark_written(&reg, &plan.files[0].path).unwrap();

        assert_eq!(recover_at(&reg).unwrap(), ResumeOutcome::Resumed);
        for f in &plan.files {
            assert_eq!(std::fs::read_to_string(&f.path).unwrap(), f.expected);
        }
        assert!(!reg.exists(), "el registro se retira al quedar completo");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cut_recovery_preserves_external_edits() {
        let base = temp_dir("ajenos");
        let plan = sample_plan(&base);
        let reg = base.join("registro");
        save_registry(&reg, &plan).unwrap();
        std::fs::write(&plan.files[0].path, &plan.files[0].expected).unwrap();
        std::fs::write(&plan.files[1].path, "ajeno").unwrap();

        let err = recover_at(&reg).unwrap_err();
        assert!(err.to_string().contains("bytes ajenos"), "{}", err);
        assert_eq!(
            std::fs::read_to_string(&plan.files[1].path).unwrap(),
            "ajeno",
            "los bytes ajenos no se sobrescriben"
        );
        assert!(
            reg.join("manifest.json").exists(),
            "el registro se conserva"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cut_recovery_restores_when_everything_is_original() {
        let base = temp_dir("deshecho");
        let plan = sample_plan(&base);
        let reg = base.join("registro");
        save_registry(&reg, &plan).unwrap();

        assert_eq!(recover_at(&reg).unwrap(), ResumeOutcome::RolledBack);
        assert!(!reg.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
