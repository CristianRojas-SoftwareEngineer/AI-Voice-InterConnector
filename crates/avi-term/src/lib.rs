// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Núcleo de presentación en terminal de la CLI: el único sitio que da formato
//! a duraciones, tamaños y plurales, emite color, gestiona la línea de fase y
//! dibuja las etapas de trabajo.
//!
//! Crate hoja: no depende de ningún otro crate del workspace. Usa `windows-sys`
//! en Windows y `libc` en Unix para acceder a las primitivas del sistema.
//!
//! - [`fmt`]: formateadores puros (duraciones, tamaños, plurales, medidor).
//! - [`style`]: paleta y reglas del color.
//! - [`line`]: estado global de la salida y líneas de contexto, aviso y error.
//! - [`stage`]: catálogo único de etapas.
//! - [`progress`]: el indicador de fases [`progress::PhaseProgress`].
//! - [`report`]: registro de ejecución del proceso, fuente única del texto, del
//!   JSON y del manejador de Ctrl+C.
//! - `cli_spanish`: ayuda y errores de `clap` en español, tras la feature `cli`.

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

#[cfg(feature = "cli")]
pub mod cli_spanish;
pub mod download;
pub mod fmt;
pub mod line;
pub mod progress;
pub mod report;
pub mod stage;
pub mod style;
