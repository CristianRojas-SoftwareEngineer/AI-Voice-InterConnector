// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Canal de video de la sesión en vivo: `GET /app/ws/video`.
//!
//! Va aparte del canal de audio y control para que un trozo grande no retrase
//! los bloques de audio. El saludo valida el `Host` y el `Origin` exactos y el
//! primer mensaje, `video.start`, lleva el token; si no llega a tiempo se cierra
//! la conexión. El canal solo se abre para la sesión que está activa o en
//! vaciado y solo admite uno a la vez por sesión.
//!
//! Cada trozo se escribe y se vuelca a disco, se anota en `events.jsonl` y solo
//! entonces se confirma con `video.ack`. Un número de secuencia ya escrito se
//! confirma de nuevo sin escribirlo, y un salto se rechaza. Tras una
//! reconexión el siguiente número esperado sale del último trozo anotado en la
//! sesión, de modo que el navegador reenvía desde el último confirmado y los
//! duplicados se descartan. Un canal ya abierto sigue aceptando trozos hasta
//! `video.end` aunque la sesión termine de vaciarse, para no perder la cola de
//! la grabación.

use std::sync::Arc;

use avi_session::events::{
    JsonMessage, ServerMessage, VideoChunk, VideoClientMessage, VideoServerMessage,
};
use avi_store::{SessionId, VideoAppender};
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde_json::Value;

use crate::DaemonState;

use super::session_channel::{invalid_frame, Failure};
use super::{VideoChannelClaim, VideoClaimError};

pub(super) fn router() -> Router<Arc<DaemonState>> {
    Router::new().route("/app/ws/video", get(upgrade))
}

/// Saludo: valida `Host` y `Origin` antes de aceptar el WebSocket. El `Origin`
/// es obligatorio porque todo navegador lo envía.
async fn upgrade(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    ws: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if !super::host_and_origin_valid(&state, &headers, true) {
        return super::unauthorized_response();
    }
    match ws {
        Ok(ws) => ws.on_upgrade(move |socket| serve(state, socket)),
        Err(rejection) => rejection.into_response(),
    }
}

/// Cómo termina el saludo sin canal.
enum HandshakeEnd {
    /// El cliente cerró, el plazo venció o el socket falló: se cierra sin más.
    Closed,
    /// El primer mensaje no es válido: se informa y se cierra.
    Rejected(Failure),
}

/// Canal abierto: la reserva de la sesión y el acceso de añadir al video.
struct Opened {
    _claim: VideoChannelClaim,
    appender: VideoAppender,
}

fn unauthorized() -> Failure {
    Failure {
        reason: "unauthorized",
        message: "El primer mensaje debe ser video.start con un token válido.".into(),
    }
}

/// Espera el primer mensaje y lo valida: debe ser `video.start` con el token de
/// este proceso, para una sesión viva, con un tipo de video que coincida con el
/// de la sesión y sin otro canal de video abierto.
async fn handshake(
    state: &Arc<DaemonState>,
    socket: &mut WebSocket,
) -> Result<Opened, HandshakeEnd> {
    let deadline = tokio::time::Instant::now() + state.session_handshake_timeout;
    let text = loop {
        match tokio::time::timeout_at(deadline, socket.recv()).await {
            Err(_) | Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => {
                return Err(HandshakeEnd::Closed)
            }
            Ok(Some(Ok(Message::Ping(_) | Message::Pong(_)))) => {}
            Ok(Some(Ok(Message::Binary(_)))) => {
                return Err(HandshakeEnd::Rejected(unauthorized()));
            }
            Ok(Some(Ok(Message::Text(text)))) => break text,
        }
    };
    // Sin token válido no se revela nada más: ni los campos ni la sesión.
    let value: Value =
        serde_json::from_str(&text).map_err(|_| HandshakeEnd::Rejected(unauthorized()))?;
    let token_valid = value.get("type").and_then(Value::as_str) == Some("video.start")
        && value
            .get("token")
            .and_then(Value::as_str)
            .is_some_and(|token| super::token_valid(state, token));
    if !token_valid {
        return Err(HandshakeEnd::Rejected(unauthorized()));
    }
    let (session_id, mime_type) = match VideoClientMessage::decode(&text) {
        Ok(VideoClientMessage::VideoStart {
            session_id,
            mime_type,
            ..
        }) => (session_id, mime_type),
        Ok(VideoClientMessage::VideoEnd { .. }) => {
            unreachable!("el tipo ya se comprobó como video.start")
        }
        Err(e) => return Err(HandshakeEnd::Rejected(invalid_frame(e.to_string()))),
    };
    open_channel(state, &session_id, &mime_type)
        .await
        .map_err(HandshakeEnd::Rejected)
}

fn session_not_found(session_id: &str) -> Failure {
    Failure {
        reason: "invalid_identifier",
        message: format!("No hay una sesión activa con el identificador '{session_id}'."),
    }
}

/// Reserva el canal de la sesión y abre el acceso de añadir al video. Corre el
/// trabajo de disco en un hilo de bloqueo.
async fn open_channel(
    state: &Arc<DaemonState>,
    session_id: &str,
    mime_type: &str,
) -> Result<Opened, Failure> {
    let id = SessionId::parse(session_id).map_err(|_| session_not_found(session_id))?;
    let claim = state
        .claim_video_channel(id.as_str())
        .map_err(|e| match e {
            VideoClaimError::NotFound => session_not_found(session_id),
            VideoClaimError::Busy => Failure {
                reason: "usage_error",
                message: "La sesión ya tiene un canal de video abierto.".into(),
            },
        })?;
    let store = state.session_store().clone();
    let mime_type = mime_type.to_string();
    let appender = tokio::task::spawn_blocking(move || {
        let meta = store.load(&id).map_err(|e| Failure {
            reason: "daemon_error",
            message: format!("No se pudo leer la sesión: {e}"),
        })?;
        // El archivo de video se creó con el contenedor de la sesión y no se
        // cambia: un tipo con otro contenedor se rechaza.
        if !avi_store::same_video_container(&meta.video_mime, &mime_type) {
            return Err(invalid_frame(format!(
                "El tipo de video '{mime_type}' no coincide con el de la sesión '{}'.",
                meta.video_mime
            )));
        }
        store.open_video(&id).map_err(|e| Failure {
            reason: "daemon_error",
            message: format!("No se pudo abrir el video de la sesión: {e}"),
        })
    })
    .await
    .map_err(|e| Failure {
        reason: "daemon_error",
        message: format!("La apertura del video falló: {e}"),
    })??;
    Ok(Opened {
        _claim: claim,
        appender,
    })
}

/// Envía un mensaje de error y cierra el socket.
async fn reject(socket: &mut WebSocket, failure: Failure) {
    let message: ServerMessage = failure.into_message();
    socket.send(Message::Text(message.encode())).await.ok();
    socket.send(Message::Close(None)).await.ok();
}

async fn serve(state: Arc<DaemonState>, mut socket: WebSocket) {
    let opened = match handshake(&state, &mut socket).await {
        Ok(opened) => opened,
        Err(end) => {
            if let HandshakeEnd::Rejected(failure) = end {
                reject(&mut socket, failure).await;
            } else {
                socket.send(Message::Close(None)).await.ok();
            }
            return;
        }
    };
    let Opened {
        _claim: claim,
        mut appender,
    } = opened;

    loop {
        let Some(Ok(message)) = socket.recv().await else {
            break;
        };
        match message {
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) => {}
            Message::Binary(bytes) => {
                let chunk = match VideoChunk::decode(&bytes) {
                    Ok(chunk) => chunk,
                    Err(e) => {
                        reject(&mut socket, invalid_frame(e.to_string())).await;
                        break;
                    }
                };
                let seq = u64::from(chunk.seq);
                let next = appender.next_seq();
                if seq > next {
                    reject(
                        &mut socket,
                        invalid_frame(format!("Falta el trozo de video {next}: llegó el {seq}.")),
                    )
                    .await;
                    break;
                }
                // Un trozo ya escrito no se vuelve a escribir, solo se confirma.
                if seq == next {
                    let (returned, written) = tokio::task::spawn_blocking(move || {
                        let written = appender.append(seq, &chunk.bytes);
                        (appender, written)
                    })
                    .await
                    .expect("la escritura del video no entra en pánico");
                    appender = returned;
                    if let Err(e) = written {
                        let failure = Failure {
                            reason: "daemon_error",
                            message: format!("No se pudo guardar el trozo de video: {e}"),
                        };
                        reject(&mut socket, failure).await;
                        break;
                    }
                }
                let ack = VideoServerMessage::VideoAck { seq: chunk.seq };
                if socket.send(Message::Text(ack.encode())).await.is_err() {
                    break;
                }
            }
            Message::Text(text) => match VideoClientMessage::decode(&text) {
                Ok(VideoClientMessage::VideoEnd { last_seq }) => {
                    if appender.next_seq().checked_sub(1) == Some(u64::from(last_seq)) {
                        socket.send(Message::Close(None)).await.ok();
                    } else {
                        let failure = invalid_frame(format!(
                            "video.end declara el último trozo {last_seq}, pero el último escrito es otro."
                        ));
                        reject(&mut socket, failure).await;
                    }
                    break;
                }
                Ok(VideoClientMessage::VideoStart { .. }) => {
                    reject(
                        &mut socket,
                        invalid_frame("El canal de video ya está iniciado.".into()),
                    )
                    .await;
                    break;
                }
                Err(e) => {
                    reject(&mut socket, invalid_frame(e.to_string())).await;
                    break;
                }
            },
        }
    }
    drop(claim);
}
