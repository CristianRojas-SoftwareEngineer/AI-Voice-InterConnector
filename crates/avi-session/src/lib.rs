// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

//! Lógica de la sesión en vivo, independiente del transporte.
//!
//! El crate no depende de ningún motor concreto ni del servidor: solo usa los
//! contratos de `avi-core`. Reúne tres piezas puras y deterministas:
//!
//! - [`segmenter`]: convierte las probabilidades de voz de ventanas consecutivas
//!   en segmentos acotados, contando el tiempo por muestras a 16 kHz.
//! - [`merge`]: une el texto de dos ventanas que comparten audio tras un corte
//!   forzado, alineando las palabras por su texto normalizado.
//! - [`events`]: mensajes JSON y tramas binarias del protocolo de la sesión, con
//!   su codificación y decodificación.

pub mod events;
pub mod merge;
pub mod segmenter;
