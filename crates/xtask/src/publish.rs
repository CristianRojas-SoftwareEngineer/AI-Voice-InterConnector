// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! `xtask publish`: commit, tag anotado y push de un corte ya aplicado.
//!
//! Hace la parte irreversible de la publicación en un orden fijo: commit de los
//! seis archivos del corte, tag anotado, push de `main` y push del tag. Cada paso
//! consulta a git si ya ocurrió antes de actuar, de modo que repetir el comando
//! tras una interrupción continúa donde quedó, sin fichero de estado. No sigue
//! el pipeline de CI ni recupera un tag fallido: eso exige leer los logs.

use anyhow::{anyhow, bail, Result};
use regex::Regex;
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use crate::cut::{parse_version, patron_de, VERSION_HOLDERS};
use crate::validate_changelog_text;

/// Remoto al que se publica.
const REMOTE: &str = "origin";
/// Única rama desde la que se publica.
const BRANCH: &str = "main";
/// Cabeceras que el cuerpo del mensaje debe tener, en este orden.
const MESSAGE_HEADERS: [&str; 3] = ["Propósito", "Objetivos", "Resumen de cambios"];

/// Qué hizo un paso: actuó o ya estaba hecho.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(crate) enum StepOutcome {
    Executed,
    Skipped,
}

/// Ejecuta git sobre `root` y devuelve la salida estándar; un código distinto de
/// cero es un error con el mensaje de git.
pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if !out.status.success() {
        bail!(
            "git {} falló: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8(out.stdout)?)
}

/// Como `git`, pero un código distinto de cero es `None`: para preguntar si una
/// referencia existe.
fn git_optional(root: &Path, args: &[&str]) -> Result<Option<String>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()?;
    if !out.status.success() {
        return Ok(None);
    }
    Ok(Some(String::from_utf8(out.stdout)?))
}

/// Valida el mensaje del commit de release: primera línea `release: vX.Y.Z`,
/// segunda línea vacía y las tres cabeceras del cuerpo en orden.
pub(crate) fn validate_message(version: &str, message: &str) -> Result<()> {
    let lines: Vec<&str> = message.lines().collect();
    let expected = format!("release: v{version}");
    if lines.first().copied() != Some(expected.as_str()) {
        bail!("el mensaje debe empezar por la línea `{expected}`");
    }
    if lines.get(1).copied() != Some("") {
        bail!("la segunda línea del mensaje debe estar vacía");
    }
    let mut from = 2;
    for header in MESSAGE_HEADERS {
        let found = lines[from..]
            .iter()
            .position(|line| line.trim_end() == header)
            .ok_or_else(|| {
                anyhow!("al mensaje le falta la cabecera `{header}`, o no está en orden")
            })?;
        from += found + 1;
    }
    Ok(())
}

/// Precondiciones que no tocan nada: versión canónica, mensaje válido, rama
/// `main`, portador `VERSION` y CHANGELOG ya cortados para `version`.
fn check_preconditions(root: &Path, version: &str, message: &str) -> Result<()> {
    if parse_version(version).is_none() {
        bail!("versión inválida '{version}': debe ser X.Y.Z canónico");
    }
    validate_message(version, message)?;
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if branch.trim() != BRANCH {
        bail!(
            "se publica desde `{BRANCH}` y la rama actual es `{}`",
            branch.trim()
        );
    }
    let main_rs = std::fs::read_to_string(root.join("src/main.rs"))?;
    let pattern = Regex::new(patron_de("src/main.rs"))?;
    let carried = pattern
        .captures(&main_rs)
        .and_then(|caps| caps.get(2))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| anyhow!("no se pudo leer VERSION de src/main.rs"))?;
    if carried != version {
        bail!("src/main.rs lleva la versión {carried}, no {version}: aplica antes `cargo xtask cut {version}`");
    }
    let changelog = std::fs::read_to_string(root.join("CHANGELOG.md"))?;
    validate_changelog_text(&changelog, version)
}

/// Los seis archivos del corte como conjunto.
fn holder_set() -> BTreeSet<String> {
    VERSION_HOLDERS.iter().map(|p| p.to_string()).collect()
}

/// Commit de los seis archivos del corte con el mensaje del fichero. Se omite si
/// el árbol está limpio y el commit de release ya está en la historia; en
/// cualquier otro estado, incluidos archivos ajenos o cambios preparados, aborta
/// sin commitear.
fn commit_step(root: &Path, version: &str, message_file: &Path) -> Result<StepOutcome> {
    let status = git(root, &["status", "--porcelain", "-uall"])?;
    let holders = holder_set();
    if status.trim().is_empty() {
        // Árbol limpio: el commit de release debe estar ya en la historia, sea en
        // `HEAD` o, tras reutilizar un tag fallido, bajo los commits de corrección.
        let subject = format!("release: v{version}");
        let log = git(root, &["log", "--format=%H\t%s"])?;
        let release = log
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .find(|(_, s)| *s == subject)
            .map(|(sha, _)| sha.to_string())
            .ok_or_else(|| {
                anyhow!(
                    "no hay cambios del corte pendientes ni un commit `{subject}` en la historia"
                )
            })?;
        let files: BTreeSet<String> = git(root, &["show", "--name-only", "--format=", &release])?
            .lines()
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        if files != holders {
            bail!("el commit `{subject}` no toca exactamente los seis archivos del corte");
        }
        return Ok(StepOutcome::Skipped);
    }
    let mut pending = BTreeSet::new();
    for line in status.lines() {
        if line.len() < 4 || &line[..2] != " M" {
            bail!("hay cambios que no son modificaciones sin preparar del corte: `{line}`");
        }
        pending.insert(line[3..].trim().to_string());
    }
    if pending != holders {
        bail!(
            "los cambios pendientes no son exactamente los seis archivos del corte: {:?}",
            pending
        );
    }
    let mut add = vec!["add", "--"];
    add.extend(VERSION_HOLDERS);
    git(root, &add)?;
    let file = message_file
        .to_str()
        .ok_or_else(|| anyhow!("la ruta del fichero de mensaje no es UTF-8"))?;
    git(root, &["commit", "-F", file])?;
    Ok(StepOutcome::Executed)
}

/// Tag anotado `vX.Y.Z` sobre `HEAD`. Se omite si ya existe sobre `HEAD`; si
/// apunta a otro commit, aborta.
fn tag_step(root: &Path, version: &str) -> Result<StepOutcome> {
    let tag = format!("v{version}");
    let head = git(root, &["rev-parse", "HEAD"])?;
    let existing = git_optional(
        root,
        &[
            "rev-parse",
            "-q",
            "--verify",
            &format!("refs/tags/{tag}^{{commit}}"),
        ],
    )?;
    match existing {
        Some(commit) if commit.trim() == head.trim() => Ok(StepOutcome::Skipped),
        Some(commit) => bail!(
            "el tag {tag} local apunta a {}, no a HEAD ({})",
            commit.trim(),
            head.trim()
        ),
        None => {
            git(root, &["tag", "-a", &tag, "-m", &tag])?;
            Ok(StepOutcome::Executed)
        }
    }
}

/// Push de `main`. Se omite si el remoto ya está en `HEAD`; un rechazo por no ser
/// avance rápido aborta con el error de git.
fn push_main_step(root: &Path) -> Result<StepOutcome> {
    let head = git(root, &["rev-parse", "HEAD"])?;
    let remote = git(
        root,
        &["ls-remote", REMOTE, &format!("refs/heads/{BRANCH}")],
    )?;
    if remote.split_whitespace().next() == Some(head.trim()) {
        return Ok(StepOutcome::Skipped);
    }
    git(root, &["push", REMOTE, BRANCH])?;
    Ok(StepOutcome::Executed)
}

/// Push del tag, nunca con `--tags`. Se omite si el remoto ya lo tiene sobre
/// `HEAD`; si lo tiene sobre otro commit, aborta.
fn push_tag_step(root: &Path, version: &str) -> Result<StepOutcome> {
    let tag = format!("v{version}");
    let reference = format!("refs/tags/{tag}");
    let peeled = format!("{reference}^{{}}");
    let head = git(root, &["rev-parse", "HEAD"])?;
    let listing = git(root, &["ls-remote", REMOTE, &reference, &peeled])?;
    let mut direct = None;
    let mut resolved = None;
    for line in listing.lines() {
        let mut parts = line.split_whitespace();
        match (parts.next(), parts.next()) {
            (Some(sha), Some(name)) if name == peeled => resolved = Some(sha.to_string()),
            (Some(sha), Some(name)) if name == reference => direct = Some(sha.to_string()),
            _ => {}
        }
    }
    match resolved.or(direct) {
        Some(commit) if commit == head.trim() => Ok(StepOutcome::Skipped),
        Some(commit) => bail!(
            "el tag {tag} remoto apunta a {commit}, no a HEAD ({}): retíralo antes de publicar",
            head.trim()
        ),
        None => {
            git(root, &["push", REMOTE, &tag])?;
            Ok(StepOutcome::Executed)
        }
    }
}

/// Núcleo de `publish` con la raíz del repositorio como entrada: comprueba las
/// precondiciones y encadena los cuatro pasos, devolviendo el resultado de cada
/// uno.
pub(crate) fn run_at(
    root: &Path,
    version: &str,
    message_file: &Path,
) -> Result<Vec<(&'static str, StepOutcome)>> {
    let message = std::fs::read_to_string(message_file)?;
    check_preconditions(root, version, &message)?;
    // Ruta absoluta sin el prefijo `\\?\` de `canonicalize`, que git no lee en Windows.
    let message_file = std::path::absolute(message_file)?;
    Ok(vec![
        ("commit", commit_step(root, version, &message_file)?),
        ("tag", tag_step(root, version)?),
        ("push de main", push_main_step(root)?),
        ("push del tag", push_tag_step(root, version)?),
    ])
}

/// Punto de entrada de `cargo xtask publish X.Y.Z --message-file <ruta>`.
pub(crate) fn run(version: &str, message_file: &Path) -> Result<()> {
    for (step, outcome) in run_at(Path::new("."), version, message_file)? {
        match outcome {
            StepOutcome::Executed => println!("{step}: hecho"),
            StepOutcome::Skipped => println!("{step}: ya estaba hecho, se omite"),
        }
    }
    println!("publicación de v{version} enviada; sigue el workflow build-all del tag");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const OLD: &str = "0.1.0";
    const NEW: &str = "0.2.0";

    /// Mensaje de release bien formado para `NEW`.
    fn good_message() -> String {
        [
            "release: v0.2.0",
            "",
            "Propósito",
            "Publicar la versión.",
            "",
            "Objetivos",
            "- Promover el CHANGELOG.",
            "",
            "Resumen de cambios",
            "- Los seis archivos del corte.",
            "",
        ]
        .join("\n")
    }

    /// CHANGELOG ya promovido a `NEW`, con índice, ancla y enlace válidos.
    fn promoted_changelog() -> String {
        let anchor = crate::slug(NEW, "2026-12-05");
        format!(
            "# Changelog\n\n## Tabla de contenidos\n\n- [{NEW} — 2026-12-05](#{anchor})\n\n\
             ## [{NEW}] — 2026-12-05\n\n### Cambiado\n\n- cambio.\n\n\
             [{NEW}]: https://example.invalid/compare/v{OLD}...v{NEW}\n"
        )
    }

    /// Contenido de un portador para una versión dada.
    fn holder_content(path: &str, version: &str) -> String {
        match path {
            "src/main.rs" => format!("const VERSION: &str = \"{version}\";\n"),
            "CHANGELOG.md" if version == NEW => promoted_changelog(),
            "CHANGELOG.md" => "# Changelog\n".to_string(),
            other => format!("{other} {version}\n"),
        }
    }

    struct Fixture {
        work: TempDir,
        remote: TempDir,
        scratch: TempDir,
    }

    impl Fixture {
        fn root(&self) -> &Path {
            self.work.path()
        }

        /// Repositorio con los seis portadores en `OLD`, confirmados y empujados a
        /// un remoto local desnudo.
        fn new() -> Fixture {
            let fixture = Fixture {
                work: TempDir::new().unwrap(),
                remote: TempDir::new().unwrap(),
                scratch: TempDir::new().unwrap(),
            };
            let remote = fixture.remote.path().to_str().unwrap().to_string();
            git(fixture.remote.path(), &["init", "--bare", "-b", BRANCH]).unwrap();
            let root = fixture.root();
            git(root, &["init", "-b", BRANCH]).unwrap();
            git(root, &["config", "user.email", "test@example.invalid"]).unwrap();
            git(root, &["config", "user.name", "Prueba"]).unwrap();
            git(root, &["config", "commit.gpgsign", "false"]).unwrap();
            git(root, &["config", "tag.gpgsign", "false"]).unwrap();
            git(root, &["remote", "add", REMOTE, &remote]).unwrap();
            fixture.write_holders(OLD);
            git(root, &["add", "-A"]).unwrap();
            git(root, &["commit", "-m", "base"]).unwrap();
            git(root, &["push", REMOTE, BRANCH]).unwrap();
            fixture
        }

        fn write_holders(&self, version: &str) {
            for path in VERSION_HOLDERS {
                let file = self.root().join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, holder_content(path, version)).unwrap();
            }
        }

        /// Simula el corte: los seis portadores pasan a `NEW` sin commitear.
        fn cut(&self) {
            self.write_holders(NEW);
        }

        /// Fichero de mensaje fuera del árbol de trabajo.
        fn message_file(&self, text: &str) -> std::path::PathBuf {
            let file = self.scratch.path().join("message.txt");
            std::fs::write(&file, text).unwrap();
            file
        }

        fn head(&self) -> String {
            git(self.root(), &["rev-parse", "HEAD"])
                .unwrap()
                .trim()
                .to_string()
        }

        /// Commit al que apunta `reference` en el remoto, resolviendo tags anotados.
        fn remote_commit(&self, reference: &str) -> Option<String> {
            git_optional(
                self.remote.path(),
                &[
                    "rev-parse",
                    "-q",
                    "--verify",
                    &format!("{reference}^{{commit}}"),
                ],
            )
            .unwrap()
            .map(|s| s.trim().to_string())
        }
    }

    /// Un mensaje bien formado se acepta.
    #[test]
    fn message_with_headers_in_order_is_valid() {
        validate_message(NEW, &good_message()).unwrap();
    }

    /// Cada defecto del mensaje se rechaza con su motivo.
    #[test]
    fn malformed_messages_are_rejected() {
        let wrong_subject = good_message().replace("release: v0.2.0", "release: v0.3.0");
        assert!(validate_message(NEW, &wrong_subject).is_err());
        let no_blank = good_message().replacen("\n\n", "\n", 1);
        assert!(validate_message(NEW, &no_blank).is_err());
        let missing = good_message().replace("Objetivos", "Metas");
        assert!(validate_message(NEW, &missing).is_err());
        let swapped = good_message()
            .replace("Propósito", "TMP")
            .replace("Objetivos", "Propósito")
            .replace("TMP", "Objetivos");
        assert!(validate_message(NEW, &swapped).is_err());
    }

    /// Fuera de `main` aborta antes de commitear.
    #[test]
    fn other_branch_aborts_without_effects() {
        let fx = Fixture::new();
        fx.cut();
        git(fx.root(), &["checkout", "-b", "trabajo"]).unwrap();
        let before = fx.head();
        let file = fx.message_file(&good_message());
        let err = run_at(fx.root(), NEW, &file).unwrap_err().to_string();
        assert!(err.contains("main"), "{err}");
        assert_eq!(fx.head(), before);
    }

    /// Sin el corte aplicado, el portador conserva la versión anterior.
    #[test]
    fn uncut_carrier_aborts_without_effects() {
        let fx = Fixture::new();
        let file = fx.message_file(&good_message());
        let err = run_at(fx.root(), NEW, &file).unwrap_err().to_string();
        assert!(err.contains("cargo xtask cut"), "{err}");
    }

    /// Un archivo ajeno junto a los seis impide el commit.
    #[test]
    fn extra_file_aborts_without_commit() {
        let fx = Fixture::new();
        fx.cut();
        std::fs::write(fx.root().join("ajeno.txt"), "x").unwrap();
        let before = fx.head();
        let file = fx.message_file(&good_message());
        assert!(run_at(fx.root(), NEW, &file).is_err());
        assert_eq!(fx.head(), before);
    }

    /// Un cambio ya preparado en el índice impide el commit.
    #[test]
    fn staged_change_aborts_without_commit() {
        let fx = Fixture::new();
        fx.cut();
        git(fx.root(), &["add", "Cargo.toml"]).unwrap();
        let before = fx.head();
        let file = fx.message_file(&good_message());
        assert!(run_at(fx.root(), NEW, &file).is_err());
        assert_eq!(fx.head(), before);
    }

    /// Publicación completa: un commit con los seis archivos, tag anotado y ambos
    /// push en el remoto; repetirla omite los cuatro pasos.
    #[test]
    fn full_publication_is_idempotent() {
        let fx = Fixture::new();
        fx.cut();
        let file = fx.message_file(&good_message());
        let first = run_at(fx.root(), NEW, &file).unwrap();
        assert!(
            first.iter().all(|(_, o)| *o == StepOutcome::Executed),
            "{first:?}"
        );

        let head = fx.head();
        let files: BTreeSet<String> = git(fx.root(), &["show", "--name-only", "--format=", "HEAD"])
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        assert_eq!(files, holder_set());
        assert_eq!(
            git(fx.root(), &["cat-file", "-t", "refs/tags/v0.2.0"])
                .unwrap()
                .trim(),
            "tag"
        );
        assert_eq!(
            fx.remote_commit("refs/heads/main").as_deref(),
            Some(head.as_str())
        );
        assert_eq!(
            fx.remote_commit("refs/tags/v0.2.0").as_deref(),
            Some(head.as_str())
        );

        let second = run_at(fx.root(), NEW, &file).unwrap();
        assert!(
            second.iter().all(|(_, o)| *o == StepOutcome::Skipped),
            "{second:?}"
        );
    }

    /// Reutilizar un tag fallido: con el tag retirado y un commit de corrección
    /// sobre el de release, repetir omite el commit y recrea y empuja el tag sobre
    /// el nuevo `HEAD`.
    #[test]
    fn retag_after_fix_commit_reuses_release_commit() {
        let fx = Fixture::new();
        fx.cut();
        let file = fx.message_file(&good_message());
        run_at(fx.root(), NEW, &file).unwrap();
        git(fx.root(), &["tag", "-d", "v0.2.0"]).unwrap();
        git(fx.root(), &["push", REMOTE, ":refs/tags/v0.2.0"]).unwrap();
        std::fs::write(fx.root().join("arreglo.txt"), "x").unwrap();
        git(fx.root(), &["add", "arreglo.txt"]).unwrap();
        git(fx.root(), &["commit", "-m", "fix: arreglo"]).unwrap();

        let steps = run_at(fx.root(), NEW, &file).unwrap();
        let outcomes: Vec<StepOutcome> = steps.iter().map(|(_, o)| *o).collect();
        assert_eq!(
            outcomes,
            [
                StepOutcome::Skipped,
                StepOutcome::Executed,
                StepOutcome::Executed,
                StepOutcome::Executed
            ]
        );
        let head = fx.head();
        assert_eq!(
            fx.remote_commit("refs/tags/v0.2.0").as_deref(),
            Some(head.as_str())
        );
    }

    /// Tras commit y tag locales, repetir solo ejecuta los dos push.
    #[test]
    fn resume_after_local_steps_only_pushes() {
        let fx = Fixture::new();
        fx.cut();
        let file = fx.message_file(&good_message());
        assert_eq!(
            commit_step(fx.root(), NEW, &file).unwrap(),
            StepOutcome::Executed
        );
        assert_eq!(tag_step(fx.root(), NEW).unwrap(), StepOutcome::Executed);
        let steps = run_at(fx.root(), NEW, &file).unwrap();
        let outcomes: Vec<StepOutcome> = steps.iter().map(|(_, o)| *o).collect();
        assert_eq!(
            outcomes,
            [
                StepOutcome::Skipped,
                StepOutcome::Skipped,
                StepOutcome::Executed,
                StepOutcome::Executed
            ]
        );
    }

    /// Un tag local sobre otro commit aborta antes de empujar nada.
    #[test]
    fn local_tag_on_another_commit_aborts() {
        let fx = Fixture::new();
        git(fx.root(), &["tag", "v0.2.0"]).unwrap();
        fx.cut();
        let file = fx.message_file(&good_message());
        assert!(run_at(fx.root(), NEW, &file).is_err());
        assert_eq!(fx.remote_commit("refs/tags/v0.2.0"), None);
    }

    /// Un tag remoto sobre otro commit aborta sin sobrescribirlo.
    #[test]
    fn remote_tag_on_another_commit_aborts() {
        let fx = Fixture::new();
        let base = fx.head();
        git(fx.root(), &["tag", "v0.2.0"]).unwrap();
        git(fx.root(), &["push", REMOTE, "v0.2.0"]).unwrap();
        git(fx.root(), &["tag", "-d", "v0.2.0"]).unwrap();
        fx.cut();
        let file = fx.message_file(&good_message());
        let err = run_at(fx.root(), NEW, &file).unwrap_err().to_string();
        assert!(err.contains("remoto"), "{err}");
        assert_eq!(
            fx.remote_commit("refs/tags/v0.2.0").as_deref(),
            Some(base.as_str())
        );
    }
}
