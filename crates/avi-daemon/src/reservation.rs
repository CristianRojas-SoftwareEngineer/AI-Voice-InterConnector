// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Reserva de los motores del daemon.
//!
//! Los motores (CPU y la única voz cargada del TTS residente) no admiten que una
//! sesión en vivo o una generación de videos compita con las operaciones de la
//! CLI. La reserva es explícita y de rechazo inmediato: quien llega en conflicto
//! recibe [`EnginesReserved`] sin esperar. Varias operaciones de la CLI pueden
//! convivir; una sesión o una generación es exclusiva frente a cualquier otra
//! reserva. Cada guarda libera su reserva al soltarse, también si el trabajo
//! termina por error o por desconexión del cliente.

use std::sync::{Arc, MutexGuard, PoisonError};

use crate::DaemonState;

/// Quién tiene reservados los motores.
pub(crate) enum EngineReservation {
    /// Nadie: cualquier petición puede reservar.
    Idle,
    /// Operaciones de la CLI en curso (siempre al menos una).
    Cli(usize),
    /// Una sesión en vivo, identificada por su id.
    Session(String),
    /// Una generación de videos.
    Generation,
}

/// Los motores están reservados por otro uso incompatible.
#[derive(Debug, PartialEq, Eq)]
pub struct EnginesReserved;

/// Reserva de una operación de la CLI; se libera al soltarse.
pub struct CliLease {
    state: Arc<DaemonState>,
}

/// Reserva exclusiva de una sesión en vivo; se libera al soltarse.
pub struct SessionLease {
    state: Arc<DaemonState>,
}

/// Reserva exclusiva de una generación de videos; se libera al soltarse.
pub struct GenerationLease {
    state: Arc<DaemonState>,
}

impl DaemonState {
    fn reservation(&self) -> MutexGuard<'_, EngineReservation> {
        // El estado de la reserva es un valor simple que nunca queda a medias:
        // un hilo caído no lo invalida.
        self.engine_reservation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Reserva los motores para una operación de la CLI. Falla si hay una sesión
    /// o una generación activas.
    pub fn cli_lease(self: &Arc<Self>) -> Result<CliLease, EnginesReserved> {
        let mut reservation = self.reservation();
        match &mut *reservation {
            EngineReservation::Idle => *reservation = EngineReservation::Cli(1),
            EngineReservation::Cli(count) => *count += 1,
            EngineReservation::Session(_) | EngineReservation::Generation => {
                return Err(EnginesReserved)
            }
        }
        Ok(CliLease {
            state: Arc::clone(self),
        })
    }

    /// Reserva los motores para la sesión en vivo `session_id`. Falla si hay
    /// cualquier otra reserva activa.
    pub fn session_lease(
        self: &Arc<Self>,
        session_id: String,
    ) -> Result<SessionLease, EnginesReserved> {
        let mut reservation = self.reservation();
        if !matches!(*reservation, EngineReservation::Idle) {
            return Err(EnginesReserved);
        }
        *reservation = EngineReservation::Session(session_id);
        Ok(SessionLease {
            state: Arc::clone(self),
        })
    }

    /// Identificador de la sesión en vivo que tiene reservados los motores.
    pub fn reserved_session_id(&self) -> Option<String> {
        match &*self.reservation() {
            EngineReservation::Session(id) => Some(id.clone()),
            _ => None,
        }
    }

    /// Reserva los motores para una generación de videos. Falla si hay
    /// cualquier otra reserva activa.
    pub fn generation_lease(self: &Arc<Self>) -> Result<GenerationLease, EnginesReserved> {
        let mut reservation = self.reservation();
        if !matches!(*reservation, EngineReservation::Idle) {
            return Err(EnginesReserved);
        }
        *reservation = EngineReservation::Generation;
        Ok(GenerationLease {
            state: Arc::clone(self),
        })
    }
}

impl Drop for CliLease {
    fn drop(&mut self) {
        let mut reservation = self.state.reservation();
        *reservation = match *reservation {
            EngineReservation::Cli(count) if count > 1 => EngineReservation::Cli(count - 1),
            _ => EngineReservation::Idle,
        };
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        *self.state.reservation() = EngineReservation::Idle;
    }
}

impl Drop for GenerationLease {
    fn drop(&mut self) {
        *self.state.reservation() = EngineReservation::Idle;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avi_store::{SpeechStore, VoiceStore};

    fn state() -> (tempfile::TempDir, Arc<DaemonState>) {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let state = DaemonState::for_contract_tests(
            VoiceStore::at(dir.path().join("voices")),
            SpeechStore::at(dir.path().join("speech")),
        )
        .expect("estado de contrato");
        (dir, Arc::new(state))
    }

    #[test]
    fn several_cli_leases_coexist_and_release() {
        let (_dir, state) = state();
        let first = state.cli_lease().expect("primera reserva");
        let second = state.cli_lease().expect("segunda reserva");
        assert!(state.session_lease("s1".into()).is_err());
        drop(first);
        assert!(state.session_lease("s1".into()).is_err());
        drop(second);
        assert!(state.session_lease("s1".into()).is_ok());
    }

    #[test]
    fn session_lease_is_exclusive_and_releases_on_drop() {
        let (_dir, state) = state();
        let session = state.session_lease("s1".into()).expect("sesión");
        assert!(state.cli_lease().is_err());
        assert!(state.generation_lease().is_err());
        assert!(state.session_lease("s2".into()).is_err());
        drop(session);
        assert!(state.cli_lease().is_ok());
    }

    #[test]
    fn generation_lease_is_exclusive_and_releases_on_drop() {
        let (_dir, state) = state();
        let generation = state.generation_lease().expect("generación");
        assert!(state.cli_lease().is_err());
        assert!(state.session_lease("s1".into()).is_err());
        assert!(state.generation_lease().is_err());
        drop(generation);
        assert!(state.generation_lease().is_ok());
    }
}
