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
//!   en unidades cerradas, transcribiendo cada pieza entre pausas una sola
//!   vez y cerrando según la puntuación de Parakeet y el largo de la unidad,
//!   contando el tiempo por muestras a 16 kHz.
//! - [`events`]: mensajes JSON y tramas binarias del protocolo de la sesión, con
//!   su codificación y decodificación.
//! - [`tempo`]: elige por frase el ritmo de síntesis del doblaje para no
//!   acumular retraso, sin exponerlo en ninguna interfaz pública.
//!
//! Sobre ellas se apoyan dos piezas con hilos:
//!
//! - [`pipeline`]: recorrido de un segmento (transcripción, traducción y
//!   síntesis), que sirve a la sesión en vivo y a un segmento suelto.
//! - [`live`]: la sesión en vivo, que recibe el audio, lo segmenta
//!   transcribiendo cada pieza en un hilo propio, entrega el texto conservado
//!   al recorrido y registra todo en el almacén de la sesión.

pub mod events;
pub mod export;
pub mod generation;
pub mod live;
pub mod pipeline;
pub mod segmenter;
mod silence;
pub mod tempo;
pub mod timeline;
