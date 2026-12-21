// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Estado del sandbox sin los ficheros del bloqueo. Lo declaran las pruebas
//! que afirman «nada modificado» sobre el disco tras una operación que toma
//! el bloqueo, con `#[path = "support/lock_snapshot.rs"] mod lock_snapshot;`.

use crate::support::Sandbox;

/// Estado del sandbox sin el archivo de bloqueo, que la operación crea al
/// tomar el bloqueo —al comienzo, antes de la recuperación— y que no es
/// «nada modificado» sino el mecanismo que serializa las operaciones.
pub fn state_without_lock(sandbox: &Sandbox) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = sandbox
        .snapshot()
        .into_iter()
        .filter(|(path, _)| {
            ![
                avi_lifecycle::LIFECYCLE_LOCK_NAME,
                avi_lifecycle::LIFECYCLE_GATE_NAME,
            ]
            .contains(&path.rsplit('/').next().unwrap_or_default())
        })
        .collect();
    out.sort();
    out
}
