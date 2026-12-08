// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Recursos de la interfaz gráfica incrustados en el binario con `rust-embed`.
//!
//! `/app/` sirve `index.html` sustituyendo el token y el puerto que la pantalla
//! necesita para autenticarse; `/app/assets/*` sirve el resto de archivos con su
//! tipo MIME. Estas rutas no exigen el token: solo son alcanzables en loopback y
//! la página que sirven es la que lo lleva dentro.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;

use crate::DaemonState;

/// Archivos compilados por `cargo xtask ui` en `web/dist/`.
#[derive(rust_embed::Embed)]
#[folder = "../../web/dist/"]
struct Assets;

/// Rutas de los recursos incrustados. Se montan solo con el feature `app`.
pub(crate) fn router() -> Router<Arc<DaemonState>> {
    Router::new()
        .route("/app/", get(index))
        .route("/app/assets/*path", get(asset))
}

/// Sirve `index.html` con el token y el puerto inyectados.
async fn index(State(state): State<Arc<DaemonState>>) -> Response {
    let Some(file) = Assets::get("index.html") else {
        return (StatusCode::NOT_FOUND, "index.html no está incrustado").into_response();
    };
    let port = state.graphic_port.load(Ordering::Relaxed).to_string();
    let html = String::from_utf8_lossy(&file.data)
        .replace("%AVI_TOKEN%", state.graphic_token().as_str())
        .replace("%AVI_PORT%", &port);
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
}

/// Sirve un recurso de `/app/assets/*` con su tipo MIME.
async fn asset(Path(path): Path<String>) -> Response {
    let Some(file) = Assets::get(&format!("assets/{path}")) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    ([(header::CONTENT_TYPE, mime_for(&path))], file.data).into_response()
}

/// Tipo MIME por extensión de un recurso de la interfaz.
fn mime_for(path: &str) -> &'static str {
    match std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js") | Some("mjs") => "text/javascript",
        Some("css") => "text/css",
        Some("json") | Some("map") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("wasm") => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(all(test, feature = "app"))]
mod tests {
    use super::*;
    use crate::build_router_with_state;
    use avi_store::{SpeechStore, VoiceStore};
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    const PORT: u16 = 8765;

    fn state() -> (tempfile::TempDir, Arc<DaemonState>) {
        let dir = tempfile::tempdir().expect("directorio temporal");
        let state = DaemonState::for_contract_tests(
            VoiceStore::at(dir.path().join("voices")),
            SpeechStore::at(dir.path().join("speech")),
        )
        .expect("estado de contrato");
        state.set_graphic_port(PORT);
        (dir, Arc::new(state))
    }

    async fn get(
        state: &Arc<DaemonState>,
        uri: &str,
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let request = axum::http::Request::builder()
            .uri(uri)
            .method(axum::http::Method::GET)
            .body(Body::empty())
            .unwrap();
        let response = build_router_with_state(state.clone())
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec();
        (status, headers, bytes)
    }

    /// `/app/` inyecta el token y el puerto y deja de contener los marcadores.
    #[tokio::test]
    async fn index_injects_token_and_port() {
        let (_dir, state) = state();
        let (status, headers, bytes) = get(&state, "/app/").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers.get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        let body = String::from_utf8_lossy(&bytes);
        assert!(body.contains(state.graphic_token().as_str()), "{body}");
        assert!(body.contains(&PORT.to_string()), "{body}");
        assert!(!body.contains("%AVI_TOKEN%"), "{body}");
        assert!(!body.contains("%AVI_PORT%"), "{body}");
    }

    /// Un recurso inexistente responde 404.
    #[tokio::test]
    async fn missing_asset_is_404() {
        let (_dir, state) = state();
        let (status, _, _) = get(&state, "/app/assets/no-existe.js").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
