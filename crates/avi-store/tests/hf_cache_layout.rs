// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Prueba de integración del layout de caché de `hf-hub` a través de su API
//! pública, contra un servidor HTTP local (sin red externa).

use tokio::io::{AsyncReadExt, AsyncWriteExt};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const ETAG: &str = "d41d8cd98f00b204e9800998ecf8427e";
const BODY: &[u8] = b"{\"modelo\": \"de prueba\"}";

/// Atiende conexiones indefinidamente: responde a `HEAD` solo con cabeceras y a
/// `GET` con el cuerpo, ambos con los metadatos que `hf-hub` exige para una
/// descarga no-xet (`ETag`, `x-repo-commit` y `Content-Length`). Con
/// `truncated`, el `GET` anuncia el cuerpo entero pero envía solo la mitad y
/// cierra: es un corte de red a mitad de la descarga.
async fn serve_model_file(truncated: bool) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("se puede enlazar el servidor local de la prueba");
    let addr = listener
        .local_addr()
        .expect("el servidor local tiene dirección");
    tokio::spawn(async move {
        loop {
            let Ok((mut conn, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut chunk = [0u8; 1024];
                while let Ok(read) = conn.read(&mut chunk).await {
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&chunk[..read]);
                    if request.len() > 8192 || request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let is_head = request.starts_with(b"HEAD ");
                let head = format!(
                    "HTTP/1.1 200 OK\r\nETag: \"{ETAG}\"\r\nx-repo-commit: {COMMIT}\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n",
                    BODY.len()
                );
                let _ = conn.write_all(head.as_bytes()).await;
                if !is_head {
                    let sent = if truncated {
                        &BODY[..BODY.len() / 2]
                    } else {
                        BODY
                    };
                    let _ = conn.write_all(sent).await;
                }
            });
        }
    });
    format!("http://{addr}")
}

/// Descarga `config.json` de `owner/model` contra `endpoint` sobre la caché
/// `cache`, con el cliente de producción; `force` la repite aunque esté en caché.
async fn download(
    endpoint: &str,
    cache: &std::path::Path,
    force: bool,
) -> Result<std::path::PathBuf, hf_hub::HFError> {
    let client = avi_store::hub_client_builder(
        avi_store::download_http_client().expect("el cliente HTTP de descargas se construye"),
    )
    .endpoint(endpoint)
    .cache_dir(cache)
    .build()
    .expect("el cliente se construye con endpoint y caché explícitos");
    client
        .model("owner", "model")
        .download_file()
        .filename("config.json")
        .revision("main")
        .force_download(force)
        .send()
        .await
}

/// El puntero de `snapshots/` y el blob de `blobs/` deben ser el mismo archivo:
/// en Unix lo prueba el symlink y en Windows el enlace duro que aplica el parche
/// vendorizado de `hf-hub`. Si fueran copias, cada modelo ocuparía el doble de
/// disco.
#[tokio::test(flavor = "current_thread")]
async fn pointer_and_blob_are_the_same_file() {
    let endpoint = serve_model_file(false).await;
    // Caché con dueño: se borra al salir, también si una aserción falla.
    let cache_guard = tempfile::Builder::new()
        .prefix("avi_store_hf_layout_")
        .tempdir()
        .expect("directorio temporal de la caché");
    let cache = cache_guard.path().to_path_buf();

    let pointer = download(&endpoint, &cache, false)
        .await
        .expect("la descarga contra el servidor local termina");

    let repo_dir = cache.join("models--owner--model");
    let blob = repo_dir.join("blobs").join(ETAG);
    assert_eq!(
        pointer,
        repo_dir.join("snapshots").join(COMMIT).join("config.json")
    );
    assert_eq!(std::fs::read(&blob).expect("el blob existe"), BODY);
    assert!(
        same_file::is_same_file(&pointer, &blob).expect("puntero y blob son comparables"),
        "el puntero debe ser el mismo archivo que el blob, no una copia"
    );
}

/// Una descarga forzada que se corta a mitad del cuerpo falla sin tocar la copia
/// previa: `hf-hub` escribe en `.incomplete` y solo renombra al terminar. Es la
/// garantía en la que descansa `setup --force-update`, que vuelve a descargar
/// sobre los modelos existentes en lugar de borrarlos antes.
#[tokio::test(flavor = "current_thread")]
async fn forced_download_cut_midway_keeps_the_previous_file() {
    let cache_guard = tempfile::Builder::new()
        .prefix("avi_store_hf_forced_")
        .tempdir()
        .expect("directorio temporal de la caché");
    let cache = cache_guard.path().to_path_buf();

    let pointer = download(&serve_model_file(false).await, &cache, false)
        .await
        .expect("la primera descarga termina");
    let cut = download(&serve_model_file(true).await, &cache, true).await;
    assert!(cut.is_err(), "la descarga forzada cortada debe fallar");

    let blob = cache.join("models--owner--model").join("blobs").join(ETAG);
    assert_eq!(
        std::fs::read(&blob).expect("el blob sigue"),
        BODY,
        "el blob previo queda intacto"
    );
    assert_eq!(
        std::fs::read(&pointer).expect("el puntero sigue"),
        BODY,
        "el puntero previo queda intacto"
    );
}
