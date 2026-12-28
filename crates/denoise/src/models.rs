// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Modelo DPDFNet: resolución del artefacto provisionado por AVI.
//!
//! El catálogo (`avi-shared::paths`) fija repositorio y revisión, y `avi-store`
//! descarga y verifica. Este módulo no mantiene caché ni descarga: carga el
//! archivo validado y falla si no está provisionado, de modo que una operación de
//! limpieza nunca dispara una descarga silenciosa.
//!
//! Licencia del modelo: Apache 2.0 (Ceva-IP/DPDFNet).

use crate::df::net::Network;
use crate::df::stft::{FFT_SIZE, HOP_SIZE, NB_BINS, SR};
use crate::df::weights::WeightsFile;
use crate::df::Kernel;
use crate::errors::E;
use avi_shared::paths::{DPDFNET_MODEL, DPDFNET_MODEL_FILE};
use std::path::Path;
use std::sync::Arc;

/// Modelo de limpieza ya leído y validado. Copiarlo no copia los pesos.
#[derive(Clone)]
pub struct DpdfModel(Arc<Network>);

impl DpdfModel {
    fn load(path: &Path) -> Result<Self, E> {
        let kernel = Kernel::detect()?;
        let network = std::fs::read(path)
            .map_err(|e| e.to_string())
            .and_then(|file| read_network(kernel, &file))
            .map_err(|e| E::EModelMissing(format!("No se pudo cargar {}: {e}", path.display())))?;
        Ok(Self(Arc::new(network)))
    }

    pub(crate) fn network(&self) -> Arc<Network> {
        self.0.clone()
    }
}

/// Lee los pesos y comprueba que el modelo es el que espera la STFT.
fn read_network(kernel: Kernel, file: &[u8]) -> Result<Network, String> {
    let weights = WeightsFile::parse(file)?;
    for (key, expected) in [
        ("sample_rate", SR),
        ("n_fft", FFT_SIZE),
        ("hop_length", HOP_SIZE),
        ("freq_bins", NB_BINS),
    ] {
        weights.expect(key, expected)?;
    }
    Network::load(kernel, &weights)
}

/// Resuelve el modelo en la caché de AVI, comprueba su integridad y lo carga. No
/// descarga: la provisión es de `setup`.
pub fn resolve_model() -> Result<DpdfModel, E> {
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
    DpdfModel::load(&store.model_dir(DPDFNET_MODEL).join(DPDFNET_MODEL_FILE))
}
