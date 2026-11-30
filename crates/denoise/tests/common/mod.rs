// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

/// Módulo `tests/common` — utilidades compartidas entre tests de integración.
///
/// Incluye `si_sdr.rs` (implementación Rust puro de SI-SDR).

// Re-exporta el módulo si_sdr para que cada test pueda usarlo con
// `#[path = "common/si_sdr.rs"] mod si_sdr;`
pub mod si_sdr;
