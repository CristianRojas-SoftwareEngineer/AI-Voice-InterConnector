// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! `xtask ui`: compila la interfaz gráfica con la versión de Node fijada en
//! `packaging/pins.json`.
//!
//! Antes de invocar `npm` exige que la versión mayor del `node` del `PATH`
//! coincida con la fijada: un Node de otra mayor puede cambiar el resultado de
//! la compilación sin que el repositorio lo registre. Después ejecuta `npm ci`
//! y `npm run build` para producir `web/dist/`, o `npm test` con `--test`.

use anyhow::{anyhow, bail, Result};
use std::path::Path;
use std::process::Command;

use crate::doctor;

/// Directorio del proyecto de la interfaz, relativo a la raíz del repositorio.
const WEB_REL: &str = "web";

/// Caché de contenido de `npm`, relativa a la raíz del repositorio.
const NPM_CACHE_REL: &str = ".npm-cache";

/// Ejecuta el subcomando: compila la interfaz o, con `test`, corre sus pruebas.
pub(crate) fn run(test: bool) -> Result<()> {
    let root = std::env::current_dir()?;
    let web = root.join(WEB_REL);
    if !web.join("package.json").is_file() {
        bail!(
            "no se encontró {WEB_REL}/package.json: ejecuta `cargo xtask ui` desde la raíz del repositorio"
        );
    }
    let pins = doctor::load_pins(&root)?;
    check_node_version(&pins.node)?;
    if test {
        npm(&root, &web, &["test"])
    } else {
        npm(&root, &web, &["ci"])?;
        npm(&root, &web, &["run", "build"])
    }
}

/// Versión mayor de un texto de versión `X.Y.Z` o `vX.Y.Z`.
fn major_of(version: &str) -> Option<&str> {
    version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .next()
        .filter(|major| !major.is_empty() && major.bytes().all(|b| b.is_ascii_digit()))
}

/// Exige que la versión mayor de `observed` coincida con la de `pinned`; ambas
/// pueden venir con o sin la `v` inicial de `node --version`.
fn check_major(observed: &str, pinned: &str) -> Result<()> {
    let wanted = major_of(pinned)
        .ok_or_else(|| anyhow!("la versión fijada de Node no es válida: {pinned:?}"))?;
    let found = major_of(observed)
        .ok_or_else(|| anyhow!("no se pudo leer la versión de Node de {observed:?}"))?;
    if found != wanted {
        bail!(
            "se requiere Node {wanted}.x (fijado en packaging/pins.json); el `node` del PATH informa {observed:?}: instala la versión fijada"
        );
    }
    Ok(())
}

/// Lee la versión del `node` del `PATH` y la contrasta con la fijada.
fn check_node_version(pinned: &str) -> Result<()> {
    let output = Command::new("node")
        .arg("--version")
        .output()
        .map_err(|e| {
            anyhow!(
                "no se encontró `node` en el PATH (se requiere Node {pinned}): instálalo para compilar la interfaz ({e})"
            )
        })?;
    if !output.status.success() {
        bail!("`node --version` falló (se requiere Node {pinned}): revisa la instalación de Node");
    }
    let observed = String::from_utf8_lossy(&output.stdout);
    check_major(observed.trim(), pinned)
}

/// Nombre del ejecutable de `npm`. En Windows es el lanzador `npm.cmd`: un
/// `Command::new("npm")` no lo resuelve porque la búsqueda no aplica `PATHEXT`.
fn npm_program() -> &'static str {
    if cfg!(windows) {
        "npm.cmd"
    } else {
        "npm"
    }
}

/// Ejecuta `npm` con estos argumentos dentro de `web`, heredando la salida.
///
/// La caché de contenido de `npm` se desvía a `.npm-cache/` en la raíz del
/// repositorio: es la única caché que `npm ci` aprovecha, porque `npm ci`
/// borra `node_modules` antes de instalar y restaurarlo no ahorraría nada. Al
/// fijar la ruta aquí, la misma carpeta sirve en las tres plataformas y la CI
/// puede cachearla con una clave que no dependa del sistema operativo.
fn npm(root: &Path, web: &Path, args: &[&str]) -> Result<()> {
    let status = Command::new(npm_program())
        .args(args)
        .env("npm_config_cache", root.join(NPM_CACHE_REL))
        .current_dir(web)
        .status()
        .map_err(|e| anyhow!("no se pudo ejecutar `npm {}`: {e}", args.join(" ")))?;
    if !status.success() {
        bail!("`npm {}` falló (exit {:?})", args.join(" "), status.code());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn major_is_read_with_or_without_v_prefix() {
        assert_eq!(major_of("v24.19.0"), Some("24"));
        assert_eq!(major_of("24.19.0"), Some("24"));
        assert_eq!(major_of("basura"), None);
    }

    #[test]
    fn mismatched_major_is_rejected() {
        assert!(check_major("v24.19.0", "24.19.0").is_ok());
        let error = check_major("v22.11.0", "24.19.0").expect_err("una mayor distinta falla");
        assert!(error.to_string().contains("24.x"), "{error}");
    }
}
