// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Cierre de una sesión: prepara su video definitivo y la da por terminada.
//!
//! El video que graba el navegador lleva el sonido del micrófono sin limpiar.
//! Cuando han terminado el audio y el video, ese sonido se usa una última vez
//! para sincronizar, se sustituye por la voz limpia y la captura se borra. Los
//! motores ya están libres mientras tanto, así que puede empezar otra sesión.
//!
//! Si algo falla, la sesión queda recuperable y conserva la captura: recuperarla
//! repite este mismo cierre.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use anyhow::Context as _;
use avi_session::export::{replace_sound, ALIGNMENT_EVENT};
use avi_store::{SessionId, SessionStatus};
use serde_json::json;

use super::ClosingGuard;
use crate::DaemonState;

/// Cierra la sesión en un hilo propio. La reserva `guard` la mantiene registrada
/// hasta que termina.
pub(super) fn spawn(guard: ClosingGuard) {
    let spawned = std::thread::Builder::new()
        .name("avi-session-closing".into())
        .spawn(move || {
            if let Err(e) = run(&guard) {
                eprintln!("aviso: no se pudo cerrar la sesión {}: {e:#}", guard.id);
            }
        });
    if let Err(e) = spawned {
        eprintln!("aviso: no se pudo crear el hilo de cierre de la sesión: {e}");
    }
}

/// Prepara el video definitivo y marca la sesión como finalizada, o como
/// recuperable si falla.
pub(super) fn run(guard: &ClosingGuard) -> anyhow::Result<()> {
    let store = &guard.state.session_store;
    // En vaciado nadie puede descartar la sesión mientras se prepara su video.
    store.update_meta(&guard.id, |meta| meta.status = SessionStatus::Draining)?;
    let outcome = prepare_video(&guard.state, &guard.id, &guard.progress);
    let status = match outcome {
        Ok(()) => SessionStatus::Finalized,
        Err(_) => SessionStatus::Recoverable,
    };
    let published = store.update_meta(&guard.id, |meta| meta.status = status);
    outcome.and(published.map(|_| ()))
}

/// Sustituye la captura del navegador por el video con la voz limpia. Una sesión
/// sin video no tiene nada que preparar.
fn prepare_video(
    state: &DaemonState,
    id: &SessionId,
    progress: &Arc<AtomicU64>,
) -> anyhow::Result<()> {
    let store = &state.session_store;
    let capture = store.capture_path(id)?;
    let recorded = match std::fs::metadata(&capture) {
        Ok(metadata) => metadata.len(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e).context("no se pudo leer la captura de video"),
    };
    if recorded == 0 {
        return store.discard_capture(id);
    }
    let ffmpeg = state.ffmpeg_path().map_err(anyhow::Error::msg)?;
    let measured = replace_sound(
        &ffmpeg,
        &capture,
        &store.original_path(id),
        store.load(id)?.sample_rate,
        &store.pending_video_path(id)?,
        &|| {
            progress.fetch_add(1, Ordering::Relaxed);
        },
    )?;
    let (offset_secs, drift_ppm) = measured.unwrap_or_default();
    // Antes de publicar: con el video definitivo ya no se podría volver a medir
    // contra el sonido del micrófono.
    store.append_event(
        id,
        &json!({
            "type": ALIGNMENT_EVENT,
            "offset_secs": offset_secs,
            "drift_ppm": drift_ppm,
            "measured": measured.is_some(),
        }),
    )?;
    store.publish_video(id)
}
