// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Instrucciones que el programa exige al procesador.
//!
//! El motor de voz no arranca sin ellas y la limpieza de ruido las usa siempre.
//! Esta es la única comprobación: la comparten la instalación, los comandos que
//! usan los motores, `doctor` y la limpieza.

use std::fmt;

/// Al procesador le faltan instrucciones exigidas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedCpu {
    /// Nombres de las instrucciones que faltan, al menos uno.
    pub missing: Vec<&'static str>,
}

impl fmt::Display for UnsupportedCpu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Al procesador de este equipo le faltan las instrucciones {}, y sin ellas el \
             programa no puede generar voz",
            enumerate(&self.missing)
        )
    }
}

impl std::error::Error for UnsupportedCpu {}

/// Comprueba que este procesador tiene todas las instrucciones exigidas.
pub fn ensure_supported() -> Result<(), UnsupportedCpu> {
    check(&required())
}

/// Nombres de las instrucciones exigidas en esta arquitectura, en una frase.
pub fn required_names() -> String {
    enumerate(&required().map(|(name, _)| name))
}

/// Instrucciones exigidas en esta arquitectura y si el procesador las tiene.
#[cfg(target_arch = "x86_64")]
fn required() -> [(&'static str, bool); 3] {
    [
        ("AVX2", is_x86_feature_detected!("avx2")),
        ("FMA", is_x86_feature_detected!("fma")),
        ("F16C", is_x86_feature_detected!("f16c")),
    ]
}

/// Instrucciones exigidas en esta arquitectura y si el procesador las tiene.
#[cfg(target_arch = "aarch64")]
fn required() -> [(&'static str, bool); 1] {
    [(
        "dotprod",
        std::arch::is_aarch64_feature_detected!("dotprod"),
    )]
}

fn check(features: &[(&'static str, bool)]) -> Result<(), UnsupportedCpu> {
    let missing: Vec<&'static str> = features
        .iter()
        .filter(|(_, present)| !present)
        .map(|(name, _)| *name)
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(UnsupportedCpu { missing })
    }
}

/// Une los nombres con comas y una «y» antes del último.
fn enumerate(names: &[&str]) -> String {
    match names {
        [first @ .., last] if !first.is_empty() => format!("{} y {last}", first.join(", ")),
        _ => names.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_processor_with_every_instruction_is_supported() {
        assert_eq!(check(&[("AVX2", true), ("FMA", true)]), Ok(()));
    }

    /// El rechazo nombra solo lo que falta, en el orden en que se exige.
    #[test]
    fn a_processor_without_an_instruction_is_rejected_naming_what_is_missing() {
        for (features, missing, named) in [
            (
                vec![("AVX2", false), ("FMA", false), ("F16C", false)],
                vec!["AVX2", "FMA", "F16C"],
                "AVX2, FMA y F16C",
            ),
            (
                vec![("AVX2", false), ("FMA", true), ("F16C", false)],
                vec!["AVX2", "F16C"],
                "AVX2 y F16C",
            ),
            (vec![("dotprod", false)], vec!["dotprod"], "dotprod"),
        ] {
            let error = check(&features).unwrap_err();
            assert_eq!(error.missing, missing);
            assert_eq!(
                error.to_string(),
                format!(
                    "Al procesador de este equipo le faltan las instrucciones {named}, y sin \
                     ellas el programa no puede generar voz"
                )
            );
        }
    }

    /// Quien ejecuta las pruebas ya necesita un procesador admitido: el motor de
    /// voz de las demás pruebas no arrancaría sin él.
    #[test]
    fn this_processor_is_supported() {
        assert_eq!(ensure_supported(), Ok(()));
    }
}
