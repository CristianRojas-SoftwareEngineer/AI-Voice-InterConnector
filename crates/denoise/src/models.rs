// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Modelo DPDFNet: resolución del artefacto provisionado por AVI.
//!
//! El catálogo (`avi-shared::paths`) fija repositorio y revisión, y `avi-store`
//! descarga y verifica. Este módulo no mantiene caché ni descarga: resuelve el
//! archivo validado y falla si no está provisionado, de modo que una operación de
//! limpieza nunca dispara una descarga silenciosa.
//!
//! Licencia del modelo: Apache 2.0 (Ceva-IP/DPDFNet).

use crate::errors::E;
use avi_shared::paths::{DPDFNET_MODEL, DPDFNET_MODEL_FILE};
use std::path::PathBuf;

/// Ruta absoluta al archivo ONNX del modelo, ya verificado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPaths {
    pub onnx: PathBuf,
}

/// Resuelve el modelo en la caché de AVI y comprueba su integridad. No descarga:
/// la provisión es de `setup`.
pub fn resolve_model() -> Result<ModelPaths, E> {
    let store = avi_store::ModelStore::new().map_err(|e| {
        E::EModelMissing(format!("No se pudo abrir la caché de modelos de AVI: {e}"))
    })?;
    if !store.is_provisioned(DPDFNET_MODEL) {
        return Err(E::EModelMissing(format!(
            "El modelo de limpieza de ruido {DPDFNET_MODEL} no está provisionado."
        )));
    }
    store.verify_integrity(DPDFNET_MODEL).map_err(|e| {
        E::EModelMissing(format!(
            "El modelo de limpieza de ruido {DPDFNET_MODEL} no supera la verificación de integridad: {e}."
        ))
    })?;
    Ok(ModelPaths {
        onnx: store.model_dir(DPDFNET_MODEL).join(DPDFNET_MODEL_FILE),
    })
}
