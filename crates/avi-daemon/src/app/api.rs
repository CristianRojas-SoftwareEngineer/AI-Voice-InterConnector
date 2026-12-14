// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Operaciones HTTP de la interfaz gráfica bajo `/app/api`. La autorización la
//! aplica el router que monta estas rutas.

use std::collections::HashMap;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};

use crate::{
    clone_voice_response, engines_reserved_response, with_sv, DaemonState,
    CLONE_REFERENCE_BYTES_PER_SEC,
};

pub(super) fn router() -> Router<Arc<DaemonState>> {
    Router::new().route(
        "/voices",
        get(list_voices)
            .post(clone_voice)
            .layer(DefaultBodyLimit::max(avi_core::body_limit_for(
                avi_core::MAX_CLONE_REFERENCE_SECS,
                CLONE_REFERENCE_BYTES_PER_SEC,
            ))),
    )
}

/// GET /app/api/voices — mismo cuerpo que `voice list --json`: `{"voices": [...]}`.
async fn list_voices(State(state): State<Arc<DaemonState>>) -> Response {
    match state.voice_store.list() {
        Ok(voices) => {
            let names: Vec<&str> = voices.iter().map(|v| v.name.as_str()).collect();
            Json(with_sv(json!({ "voices": names }))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(with_sv(json!({
                "status": "error",
                "reason": "voice_list_failed",
                "message": e.to_string(),
            }))),
        )
            .into_response(),
    }
}

/// Lee un parámetro booleano opcional de la query; ausente es `None`.
fn optional_bool(
    query: &HashMap<String, String>,
    key: &str,
) -> Result<Option<bool>, Box<Response>> {
    match query.get(key).map(String::as_str) {
        None => Ok(None),
        Some("true") => Ok(Some(true)),
        Some("false") => Ok(Some(false)),
        Some(_) => Err(Box::new(
            (
                StatusCode::BAD_REQUEST,
                Json(with_sv(json!({
                    "error": "usage_error",
                    "reason": "usage_error",
                    "message": format!("El parámetro '{key}' debe ser true o false."),
                }))),
            )
                .into_response(),
        )),
    }
}

/// POST /app/api/voices — clona una voz desde una referencia de audio.
/// El cuerpo es la referencia de audio en binario, en un formato admitido
/// (WAV, FLAC, MP3, Ogg Vorbis o M4A); `name` (obligatorio), `force` y `denoise`
/// (`true`/`false`) viajan en la query. La respuesta es el stream NDJSON del
/// clonado de la CLI.
async fn clone_voice(
    State(state): State<Arc<DaemonState>>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let Ok(lease) = state.cli_lease() else {
        return engines_reserved_response();
    };
    let mut payload = json!({ "name": query.get("name").cloned().unwrap_or_default() });
    for key in ["force", "denoise"] {
        match optional_bool(&query, key) {
            Ok(Some(value)) => payload[key] = Value::Bool(value),
            Ok(None) => {}
            Err(response) => return *response,
        }
    }
    clone_voice_response(state, lease, &payload, || Ok(body.to_vec()))
}
