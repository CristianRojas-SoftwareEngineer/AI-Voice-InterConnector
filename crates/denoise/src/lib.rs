// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Limpieza de ruido con DPDFNet: la CLI de archivos (`speech denoise`) y el
//! servicio que usan la transcripción, el doblaje y la clonación de voz.

pub mod cli;
pub mod df;
pub mod errors;
pub mod ffmpeg_io;
pub mod models;
pub mod pipeline;
pub mod preset;
pub mod service;
