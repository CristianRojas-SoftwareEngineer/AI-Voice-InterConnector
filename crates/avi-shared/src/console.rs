// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Consola del proceso: los avisos por stderr.
//!
//! La implementación vive en `avi_term::line`, que cede la superficie que el
//! indicador tiene abierta antes de escribir; este módulo solo reexporta el
//! aviso para los crates que dependen de `avi_shared::console`.

pub use avi_term::line::warn;
