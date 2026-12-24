// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Pruebas de contrato del canal de audio y control de la sesión en vivo
//! (`GET /app/ws/session`).
//!
//! Cada prueba levanta el router real sobre un socket TCP local y se conecta con
//! un cliente WebSocket. El estado es el de contrato, sin inferencia: los
//! motores de transcripción, traducción y síntesis y el detector de actividad
//! vocal son dobles deterministas inyectados con
//! `DaemonState::with_session_doubles`, así que las pruebas no necesitan
//! modelos ni las features nativas.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use avi_core::engine::{InputLanguage, PassthroughDenoise, SttEngine, TranslationEngine};
use avi_core::{
    SpeechSynthesizer, SynthesisRequest, SynthesisStep, VadModel, VoiceActivityDetector,
};
use avi_daemon::DaemonState;
use avi_session::events::AudioIn;
use avi_session::pipeline::SessionEngines;
use avi_store::{SessionId, SessionMeta, SessionStatus, SessionVersion, SpeechStore, VoiceStore};
use axum::body::Body;
use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const WINDOW: usize = 512;

/// La misma ventana a los 48 kHz con que se capturan las sesiones de prueba. Es
/// la frecuencia del limpiador: sin remuestreo de ida y vuelta, cada ventana
/// llega entera al detector.
const NATIVE_WINDOW: usize = 3 * WINDOW;

/// Detector doble: la probabilidad de cada ventana sale de un guion y, pasado el
/// guion, es silencio.
struct ScriptedVad(Vec<f32>);

struct ScriptedDetector {
    script: Vec<f32>,
    next: usize,
}

impl VadModel for ScriptedVad {
    fn detector(&self) -> anyhow::Result<Box<dyn VoiceActivityDetector>> {
        Ok(Box::new(ScriptedDetector {
            script: self.0.clone(),
            next: 0,
        }))
    }
}

impl VoiceActivityDetector for ScriptedDetector {
    fn window_len(&self) -> usize {
        WINDOW
    }

    fn speech_probability(&mut self, _window: &[f32]) -> anyhow::Result<f32> {
        let p = self.script.get(self.next).copied().unwrap_or(0.0);
        self.next += 1;
        Ok(p)
    }

    fn reset(&mut self) {
        self.next = 0;
    }
}

/// Guion con habla en las ventanas `[from, to)` y silencio en el resto.
fn script(len: usize, speech: &[(usize, usize)]) -> Vec<f32> {
    (0..len)
        .map(|i| {
            if speech.iter().any(|(from, to)| (*from..*to).contains(&i)) {
                0.9
            } else {
                0.1
            }
        })
        .collect()
}

/// Transcribe siempre el mismo texto tras una espera.
struct FixedStt(Duration);

impl SttEngine for FixedStt {
    /// La palabra ocupa el último milisegundo del audio: cae dentro del
    /// segmento y no en el contexto previo que lo acompaña.
    fn transcribe(
        &self,
        audio_pcm: &[i16],
        _language: InputLanguage,
    ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
        std::thread::sleep(self.0);
        let text = "hola".to_string();
        let start_sec = audio_pcm.len() as f64 / 16_000.0 - 0.001;
        Ok(avi_core::engine::TranscriptWithWords {
            words: vec![avi_core::engine::WordTimestamp {
                word: text.clone(),
                start_sec,
                end_sec: start_sec + 0.0005,
            }],
            text,
        })
    }
}

struct PrefixTranslator(&'static str);

impl TranslationEngine for PrefixTranslator {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        Ok(format!("{}{text}", self.0))
    }

    fn translate_continuation(
        &self,
        _previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String> {
        Ok(format!("{}{current}", self.0))
    }
}

/// Sintetiza dos bloques de 10 ms con voz (el recorte de silencio de los
/// bordes descartaría un audio por debajo del umbral).
struct ChunkSynth;

impl SpeechSynthesizer for ChunkSynth {
    fn synthesize_streaming(
        &self,
        _request: &SynthesisRequest,
        _cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        _on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()> {
        sink(&[1000; 240])?;
        sink(&[2000; 240])
    }

    fn sample_rate(&self) -> u32 {
        24_000
    }
}

/// Sintetizador que se queda bloqueado hasta que la prueba lo libera, y avisa
/// de que ya recibió trabajo.
struct BlockedSynth {
    entered: Arc<AtomicBool>,
    release: Arc<AtomicBool>,
}

impl SpeechSynthesizer for BlockedSynth {
    fn synthesize_streaming(
        &self,
        _request: &SynthesisRequest,
        _cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        _on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()> {
        self.entered.store(true, Ordering::SeqCst);
        while !self.release.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(10));
        }
        sink(&[1000; 240])
    }

    fn sample_rate(&self) -> u32 {
        24_000
    }
}

fn engines(stt_delay: Duration) -> SessionEngines {
    engines_with(stt_delay, Arc::new(ChunkSynth))
}

fn engines_with(stt_delay: Duration, synthesizer: Arc<dyn SpeechSynthesizer>) -> SessionEngines {
    SessionEngines {
        stt: Arc::new(FixedStt(stt_delay)),
        vad: None,
        es_to_en: Arc::new(PrefixTranslator("EN:")),
        en_to_es: Arc::new(PrefixTranslator("ES:")),
        synthesizer,
    }
}

type Client = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Servidor local con su estado y su carpeta temporal.
struct Harness {
    _dir: tempfile::TempDir,
    state: Arc<DaemonState>,
    port: u16,
}

/// Levanta el router real con el guion de detector indicado.
async fn harness(vad: Vec<f32>, stt_delay: Duration, handshake: Option<Duration>) -> Harness {
    harness_with(vad, engines(stt_delay), handshake, None).await
}

/// Como [`harness`], con los motores y el tope de la parada ordenada a elección.
async fn harness_with(
    vad: Vec<f32>,
    session_engines: SessionEngines,
    handshake: Option<Duration>,
    drain_stall_cap: Option<Duration>,
) -> Harness {
    let dir = tempfile::tempdir().expect("directorio temporal");
    let mut state = DaemonState::for_contract_tests(
        VoiceStore::at(dir.path().join("voices")),
        SpeechStore::at(dir.path().join("speech")),
    )
    .expect("estado de contrato")
    .with_session_doubles(
        session_engines,
        Arc::new(PassthroughDenoise),
        Arc::new(ScriptedVad(vad)),
    );
    if let Some(timeout) = handshake {
        state = state.with_session_handshake_timeout(timeout);
    }
    if let Some(cap) = drain_stall_cap {
        state = state.with_session_drain_stall_cap(cap);
    }
    let state = Arc::new(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("puerto local");
    let port = listener.local_addr().expect("dirección").port();
    state.set_graphic_port(port);
    let app = avi_daemon::build_router_with_state(state.clone());
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("servidor");
    });
    Harness {
        _dir: dir,
        state,
        port,
    }
}

impl Harness {
    fn token(&self) -> String {
        self.state.graphic_token().as_str().to_string()
    }

    /// Conecta con el `Origin` indicado; `None` envía el del propio servicio.
    async fn connect_with_origin(
        &self,
        origin: Option<&str>,
    ) -> Result<Client, tokio_tungstenite::tungstenite::Error> {
        let mut request = format!("ws://127.0.0.1:{}/app/ws/session", self.port)
            .into_client_request()
            .expect("petición de saludo");
        let origin = origin
            .map(str::to_string)
            .unwrap_or_else(|| format!("http://127.0.0.1:{}", self.port));
        request
            .headers_mut()
            .insert("origin", origin.parse().expect("origen"));
        let (client, _) = tokio_tungstenite::connect_async(request).await?;
        Ok(client)
    }

    async fn connect(&self) -> Client {
        self.connect_with_origin(None).await.expect("saludo")
    }

    fn start_message(&self, mode: &str) -> Value {
        json!({
            "type": "session.start", "v": 1, "token": self.token(),
            "input_language": "es", "voice": "default",
            "mode": mode, "sample_rate": 48000
        })
    }

    /// Espera a que se libere la reserva de los motores y la sesión activa.
    async fn wait_idle(&self) {
        for _ in 0..500 {
            if self.state.cli_lease().is_ok() && self.state.session_phase().label() == "idle" {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("la reserva de los motores no se liberó");
    }
}

/// Lo que el servidor envía por el socket.
#[derive(Debug)]
enum Frame {
    Json(Value),
    Binary(Vec<u8>),
    Closed,
}

impl Frame {
    fn kind(&self) -> String {
        match self {
            Frame::Json(value) => value["type"].as_str().unwrap_or("?").to_string(),
            Frame::Binary(_) => "binary".to_string(),
            Frame::Closed => "closed".to_string(),
        }
    }
}

async fn next_frame(client: &mut Client) -> Frame {
    loop {
        let received = tokio::time::timeout(Duration::from_secs(20), client.next())
            .await
            .expect("el servidor respondió a tiempo");
        match received {
            None | Some(Err(_)) | Some(Ok(Message::Close(_))) => return Frame::Closed,
            Some(Ok(Message::Text(text))) => {
                return Frame::Json(serde_json::from_str(&text).expect("JSON del protocolo"))
            }
            Some(Ok(Message::Binary(bytes))) => return Frame::Binary(bytes),
            Some(Ok(_)) => {}
        }
    }
}

/// Lee hasta el cierre y devuelve todo lo recibido, sin el cierre.
async fn read_until_closed(client: &mut Client) -> Vec<Frame> {
    let mut frames = Vec::new();
    loop {
        match next_frame(client).await {
            Frame::Closed => return frames,
            frame => frames.push(frame),
        }
    }
}

async fn send_json(client: &mut Client, value: Value) {
    client
        .send(Message::Text(value.to_string()))
        .await
        .expect("envío");
}

/// Entrega `count` ventanas de audio a 48 kHz desde la ventana `first`.
async fn push_windows(client: &mut Client, first: usize, count: usize) {
    for i in first..first + count {
        let frame = AudioIn {
            seq: i as u32,
            first_sample: (i * NATIVE_WINDOW) as u64,
            pcm: vec![100; NATIVE_WINDOW],
        };
        client
            .send(Message::Binary(frame.encode()))
            .await
            .expect("envío de audio");
    }
}

fn error_reason(frame: &Frame) -> String {
    match frame {
        Frame::Json(value) if value["type"] == "error" => {
            value["reason"].as_str().unwrap().to_string()
        }
        other => panic!("se esperaba un error y llegó {other:?}"),
    }
}

/// Un token incorrecto en el primer mensaje se rechaza y se cierra.
#[tokio::test]
async fn start_with_wrong_token_is_unauthorized() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let mut client = h.connect().await;
    let mut start = h.start_message("original");
    start["token"] = json!("0".repeat(64));
    send_json(&mut client, start).await;
    assert_eq!(error_reason(&next_frame(&mut client).await), "unauthorized");
    assert!(matches!(next_frame(&mut client).await, Frame::Closed));
    assert_eq!(h.state.session_phase().label(), "idle");
}

/// Cualquier mensaje anterior al `session.start` se rechaza sin atenderlo.
#[tokio::test]
async fn message_before_start_is_unauthorized() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let mut client = h.connect().await;
    send_json(&mut client, json!({"type": "mode.request", "mode": "en"})).await;
    assert_eq!(error_reason(&next_frame(&mut client).await), "unauthorized");
    assert!(matches!(next_frame(&mut client).await, Frame::Closed));

    let mut client = h.connect().await;
    client
        .send(Message::Binary(vec![1, 0, 0]))
        .await
        .expect("envío");
    assert_eq!(error_reason(&next_frame(&mut client).await), "unauthorized");
}

/// Un saludo con un `Origin` ajeno no llega a abrir el WebSocket.
#[tokio::test]
async fn foreign_origin_is_refused_at_the_handshake() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let result = h.connect_with_origin(Some("https://evil.example")).await;
    assert!(
        matches!(
            result,
            Err(tokio_tungstenite::tungstenite::Error::Http(ref response))
                if response.status() == 403
        ),
        "el saludo con origen ajeno debe responder 403"
    );
}

/// Si el primer mensaje no llega en el plazo, el servidor cierra.
#[tokio::test]
async fn silent_connection_is_closed_after_the_deadline() {
    let h = harness(Vec::new(), Duration::ZERO, Some(Duration::from_millis(300))).await;
    let mut client = h.connect().await;
    assert!(matches!(next_frame(&mut client).await, Frame::Closed));
}

#[tokio::test]
async fn unsupported_version_is_reported_and_closed() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let mut client = h.connect().await;
    let mut start = h.start_message("original");
    start["v"] = json!(2);
    send_json(&mut client, start).await;
    assert_eq!(
        error_reason(&next_frame(&mut client).await),
        "unsupported_version"
    );
    assert!(matches!(next_frame(&mut client).await, Frame::Closed));
}

#[tokio::test]
async fn unknown_voice_is_reported() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let mut client = h.connect().await;
    let mut start = h.start_message("original");
    start["voice"] = json!("nadie");
    send_json(&mut client, start).await;
    assert_eq!(
        error_reason(&next_frame(&mut client).await),
        "voice_not_found"
    );
    assert!(matches!(next_frame(&mut client).await, Frame::Closed));
    h.wait_idle().await;
}

/// Una trama binaria corta es una trama inválida: se informa, se cierra y la
/// sesión se finaliza igual.
#[tokio::test]
async fn short_binary_frame_is_invalid_and_closes_the_session() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("original")).await;
    let Frame::Json(ready) = next_frame(&mut client).await else {
        panic!("se esperaba session.ready");
    };
    assert_eq!(ready["type"], "session.ready");
    assert_eq!(ready["v"], 1);
    client
        .send(Message::Binary(vec![1, 0, 0]))
        .await
        .expect("envío");
    let frames = read_until_closed(&mut client).await;
    assert_eq!(error_reason(&frames[0]), "invalid_frame");
    h.wait_idle().await;
    let id = SessionId::parse(ready["session_id"].as_str().unwrap()).unwrap();
    let meta = h.state.session_store().load(&id).expect("ficha");
    assert_eq!(meta.status, SessionStatus::Finalized);
}

/// Con los motores reservados por otra operación el inicio se rechaza sin
/// esperar y sin crear la sesión.
#[tokio::test]
async fn start_with_engines_reserved_is_rejected() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let lease = h.state.cli_lease().expect("reserva de la CLI");
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("original")).await;
    assert_eq!(
        error_reason(&next_frame(&mut client).await),
        "engines_reserved"
    );
    assert!(matches!(next_frame(&mut client).await, Frame::Closed));
    assert!(h.state.session_store().list().is_empty());
    drop(lease);
    // Liberada la reserva, la misma petición arranca.
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("original")).await;
    assert_eq!(next_frame(&mut client).await.kind(), "session.ready");
    assert_eq!(h.state.session_phase().label(), "active");
    assert!(h.state.reserved_session_id().is_some());
}

/// CA-23: el corte del canal sin `session.stop` vacía la salida pendiente,
/// finaliza la sesión y libera la reserva.
#[tokio::test]
async fn dropped_connection_drains_finalizes_and_releases() {
    // La transcripción tarda, así que al cortar queda salida pendiente.
    let h = harness(script(80, &[(10, 30)]), Duration::from_millis(400), None).await;
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("en")).await;
    let Frame::Json(ready) = next_frame(&mut client).await else {
        panic!("se esperaba session.ready");
    };
    push_windows(&mut client, 0, 60).await;
    // Cortar sin `session.stop`.
    drop(client);
    h.wait_idle().await;

    let id = SessionId::parse(ready["session_id"].as_str().unwrap()).unwrap();
    let store = h.state.session_store();
    let meta = store.load(&id).expect("ficha");
    assert_eq!(meta.status, SessionStatus::Finalized);
    // El segmento pendiente se sintetizó: dos bloques de 240 muestras.
    let live_output =
        std::fs::metadata(store.session_dir(&id).join("live-output.pcm")).expect("salida en vivo");
    assert_eq!(live_output.len(), 960);
    let original =
        std::fs::metadata(store.session_dir(&id).join("original.pcm")).expect("audio original");
    assert_eq!(original.len(), 60 * NATIVE_WINDOW as u64 * 2);
}

/// CA-03: dos segmentos con un cambio de modo salen en orden, y el cierre de la
/// sesión va al final.
#[tokio::test]
async fn two_segments_with_a_mode_change_keep_their_event_order() {
    let h = harness(script(130, &[(10, 30), (70, 90)]), Duration::ZERO, None).await;
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("original")).await;
    assert_eq!(next_frame(&mut client).await.kind(), "session.ready");
    push_windows(&mut client, 0, 15).await;
    send_json(&mut client, json!({"type": "mode.request", "mode": "en"})).await;
    push_windows(&mut client, 15, 115).await;
    send_json(&mut client, json!({"type": "session.stop"})).await;
    let frames = read_until_closed(&mut client).await;
    // La reserva ya está libre cuando llega el cierre.
    assert!(h.state.cli_lease().is_ok());

    let position = |kind: &str, segment_id: u64| {
        frames
            .iter()
            .position(|f| {
                matches!(f, Frame::Json(v) if v["type"] == kind && v["segment_id"] == segment_id)
            })
            .unwrap_or_else(|| panic!("falta {kind} del segmento {segment_id}"))
    };
    let applied = frames
        .iter()
        .position(|f| matches!(f, Frame::Json(v) if v["type"] == "mode.applied"))
        .expect("falta mode.applied");
    match &frames[applied] {
        Frame::Json(v) => {
            assert_eq!(v["mode"], "en");
            assert_eq!(v["from_segment_id"], 1);
        }
        _ => unreachable!(),
    }
    assert!(applied < position("segment.closed", 1));
    assert!(position("segment.closed", 0) < position("output.started", 0));
    assert!(position("output.started", 0) < position("output.ended", 0));
    assert!(position("output.ended", 0) < position("output.started", 1));
    assert!(position("output.started", 1) < position("output.ended", 1));
    match &frames[position("segment.closed", 0)] {
        Frame::Json(v) => assert_eq!(v["mode"], "original"),
        _ => unreachable!(),
    }
    match &frames[position("segment.closed", 1)] {
        Frame::Json(v) => assert_eq!(v["mode"], "en"),
        _ => unreachable!(),
    }

    // Solo el segundo segmento produce audio, entre su inicio y su fin.
    let audio: Vec<(usize, &Vec<u8>)> = frames
        .iter()
        .enumerate()
        .filter_map(|(i, f)| match f {
            Frame::Binary(bytes) => Some((i, bytes)),
            _ => None,
        })
        .collect();
    assert_eq!(audio.len(), 2);
    for (index, bytes) in &audio {
        assert_eq!(bytes[0], 2);
        assert_eq!(u32::from_le_bytes(bytes[1..5].try_into().unwrap()), 1);
        assert!(*index > position("output.started", 1) && *index < position("output.ended", 1));
    }

    // El cierre: vaciado y fin, en ese orden, y nada después del fin. Entre los
    // dos pueden llegar los mensajes de una frase que seguía pendiente.
    let kinds: Vec<String> = frames.iter().map(Frame::kind).collect();
    let closing: Vec<&String> = kinds
        .iter()
        .filter(|kind| matches!(kind.as_str(), "session.draining" | "session.ended"))
        .collect();
    assert_eq!(closing, ["session.draining", "session.ended"]);
    let last = kinds.iter().rfind(|kind| *kind != "backlog");
    assert_eq!(last.map(String::as_str), Some("session.ended"));
    let Some(Frame::Json(ended)) = frames
        .iter()
        .find(|f| matches!(f, Frame::Json(v) if v["type"] == "session.ended"))
    else {
        panic!("falta session.ended");
    };
    assert_eq!(ended["emitted"], 2);
    assert_eq!(ended["omitted"], 0);
    assert_eq!(ended["final_input_sample"], 130 * NATIVE_WINDOW as u64);
}

// ─── Canal de video ──────────────────────────────────────────────────

impl Harness {
    /// Conecta al canal de video con el `Origin` del propio servicio.
    async fn connect_video(&self) -> Client {
        let mut request = format!("ws://127.0.0.1:{}/app/ws/video", self.port)
            .into_client_request()
            .expect("petición de saludo");
        request.headers_mut().insert(
            "origin",
            format!("http://127.0.0.1:{}", self.port)
                .parse()
                .expect("origen"),
        );
        let (client, _) = tokio_tungstenite::connect_async(request)
            .await
            .expect("saludo");
        client
    }

    /// Abre una sesión de audio y devuelve su cliente y su identificador.
    async fn live_session(&self) -> (Client, SessionId) {
        let mut client = self.connect().await;
        send_json(&mut client, self.start_message("original")).await;
        let Frame::Json(ready) = next_frame(&mut client).await else {
            panic!("se esperaba session.ready");
        };
        let id = SessionId::parse(ready["session_id"].as_str().unwrap()).unwrap();
        (client, id)
    }

    fn video_start(&self, id: &SessionId, mime: &str) -> Value {
        json!({
            "type": "video.start", "session_id": id.as_str(),
            "token": self.token(), "mime_type": mime
        })
    }

    /// Abre el canal de video de la sesión con el tipo por defecto.
    async fn open_video(&self, id: &SessionId) -> Client {
        let mut video = self.connect_video().await;
        send_json(&mut video, self.video_start(id, "video/webm")).await;
        video
    }

    fn video_file(&self, id: &SessionId) -> Vec<u8> {
        std::fs::read(
            self.state
                .session_store()
                .session_dir(id)
                .join("video.webm"),
        )
        .expect("archivo de video")
    }

    /// Eventos `video.chunk_written` del registro como `(seq, bytes acumulados)`.
    fn written_chunks(&self, id: &SessionId) -> Vec<(u64, u64)> {
        let text = std::fs::read_to_string(
            self.state
                .session_store()
                .session_dir(id)
                .join("events.jsonl"),
        )
        .expect("registro de eventos");
        text.lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("línea JSON"))
            .filter(|event| event["type"] == "video.chunk_written")
            .map(|event| {
                (
                    event["seq"].as_u64().unwrap(),
                    event["cumulative_bytes"].as_u64().unwrap(),
                )
            })
            .collect()
    }
}

async fn send_chunk(client: &mut Client, seq: u32, bytes: &[u8]) {
    let chunk = avi_session::events::VideoChunk {
        seq,
        bytes: bytes.to_vec(),
    };
    client
        .send(Message::Binary(chunk.encode()))
        .await
        .expect("envío de trozo");
}

async fn expect_ack(client: &mut Client, seq: u32) {
    match next_frame(client).await {
        Frame::Json(value) => {
            assert_eq!(value["type"], "video.ack", "{value}");
            assert_eq!(value["seq"], seq);
        }
        other => panic!("se esperaba video.ack y llegó {other:?}"),
    }
}

/// Todo primer mensaje que no sea un `video.start` válido para una sesión viva
/// se rechaza y se cierra.
#[tokio::test]
async fn invalid_first_video_message_is_rejected() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let (_audio, id) = h.live_session().await;

    // Token incorrecto.
    let mut video = h.connect_video().await;
    let mut start = h.video_start(&id, "video/webm");
    start["token"] = json!("0".repeat(64));
    send_json(&mut video, start).await;
    assert_eq!(error_reason(&next_frame(&mut video).await), "unauthorized");
    assert!(matches!(next_frame(&mut video).await, Frame::Closed));

    // Otro mensaje antes del inicio.
    let mut video = h.connect_video().await;
    send_json(&mut video, json!({"type": "video.end", "last_seq": 0})).await;
    assert_eq!(error_reason(&next_frame(&mut video).await), "unauthorized");
    let mut video = h.connect_video().await;
    send_chunk(&mut video, 0, b"x").await;
    assert_eq!(error_reason(&next_frame(&mut video).await), "unauthorized");

    // Sesión inexistente.
    let mut video = h.connect_video().await;
    let other = SessionId::parse("20000101t000000z-abcdef").unwrap();
    send_json(&mut video, h.video_start(&other, "video/webm")).await;
    assert_eq!(
        error_reason(&next_frame(&mut video).await),
        "invalid_identifier"
    );
    assert!(matches!(next_frame(&mut video).await, Frame::Closed));

    // Contenedor distinto del de la sesión.
    let mut video = h.connect_video().await;
    send_json(&mut video, h.video_start(&id, "video/mp4")).await;
    assert_eq!(error_reason(&next_frame(&mut video).await), "invalid_frame");
    assert!(matches!(next_frame(&mut video).await, Frame::Closed));

    // Un tipo con parámetros de códec del mismo contenedor se acepta.
    let mut video = h.connect_video().await;
    send_json(&mut video, h.video_start(&id, "video/webm;codecs=vp9,opus")).await;
    send_chunk(&mut video, 0, b"a").await;
    expect_ack(&mut video, 0).await;
}

/// Si el primer mensaje no llega en el plazo, el servidor cierra.
#[tokio::test]
async fn silent_video_connection_is_closed_after_the_deadline() {
    let h = harness(Vec::new(), Duration::ZERO, Some(Duration::from_millis(300))).await;
    let mut video = h.connect_video().await;
    assert!(matches!(next_frame(&mut video).await, Frame::Closed));
}

/// El `video.ack` llega con el trozo ya en el archivo y anotado en el registro.
#[tokio::test]
async fn ack_arrives_after_the_chunk_is_persisted_and_logged() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let (_audio, id) = h.live_session().await;
    let mut video = h.open_video(&id).await;
    send_chunk(&mut video, 0, b"abc").await;
    expect_ack(&mut video, 0).await;
    assert_eq!(h.video_file(&id), b"abc");
    assert_eq!(h.written_chunks(&id), vec![(0, 3)]);
    send_chunk(&mut video, 1, b"de").await;
    expect_ack(&mut video, 1).await;
    assert_eq!(h.video_file(&id), b"abcde");
    assert_eq!(h.written_chunks(&id), vec![(0, 3), (1, 5)]);
}

/// Un trozo ya escrito se confirma de nuevo sin escribirlo otra vez.
#[tokio::test]
async fn duplicate_chunk_is_discarded_and_acknowledged() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let (_audio, id) = h.live_session().await;
    let mut video = h.open_video(&id).await;
    send_chunk(&mut video, 0, b"abc").await;
    expect_ack(&mut video, 0).await;
    send_chunk(&mut video, 1, b"de").await;
    expect_ack(&mut video, 1).await;
    send_chunk(&mut video, 0, b"zzz").await;
    expect_ack(&mut video, 0).await;
    assert_eq!(h.video_file(&id), b"abcde");
    assert_eq!(h.written_chunks(&id), vec![(0, 3), (1, 5)]);
}

/// Un salto de secuencia se rechaza y no escribe nada.
#[tokio::test]
async fn sequence_gap_is_rejected_as_invalid_frame() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let (_audio, id) = h.live_session().await;
    let mut video = h.open_video(&id).await;
    send_chunk(&mut video, 0, b"abc").await;
    expect_ack(&mut video, 0).await;
    send_chunk(&mut video, 2, b"fg").await;
    assert_eq!(error_reason(&next_frame(&mut video).await), "invalid_frame");
    assert!(matches!(next_frame(&mut video).await, Frame::Closed));
    assert_eq!(h.video_file(&id), b"abc");
    assert_eq!(h.written_chunks(&id), vec![(0, 3)]);
}

/// Tras una reconexión el navegador reenvía desde el último trozo confirmado:
/// el duplicado se descarta y el archivo queda sin repeticiones.
#[tokio::test]
async fn reconnection_resumes_without_duplicating_bytes() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let (_audio, id) = h.live_session().await;
    let mut video = h.open_video(&id).await;
    send_chunk(&mut video, 0, b"abc").await;
    expect_ack(&mut video, 0).await;
    send_chunk(&mut video, 1, b"de").await;
    expect_ack(&mut video, 1).await;
    drop(video);

    // La reserva del canal se libera al cortarse; se reintenta hasta entonces.
    let mut video = loop {
        let mut candidate = h.open_video(&id).await;
        send_chunk(&mut candidate, 1, b"de").await;
        match next_frame(&mut candidate).await {
            Frame::Json(ack) if ack["type"] == "video.ack" => {
                assert_eq!(ack["seq"], 1);
                break candidate;
            }
            _ => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    };
    send_chunk(&mut video, 2, b"fgh").await;
    expect_ack(&mut video, 2).await;
    send_json(&mut video, json!({"type": "video.end", "last_seq": 2})).await;
    assert!(matches!(next_frame(&mut video).await, Frame::Closed));

    assert_eq!(h.video_file(&id), b"abcdefgh");
    assert_eq!(h.written_chunks(&id), vec![(0, 3), (1, 5), (2, 8)]);
}

/// Un segundo canal de video de la misma sesión se rechaza mientras el primero
/// está abierto; `video.end` con un último trozo que no es el escrito, también.
#[tokio::test]
async fn second_video_channel_and_wrong_end_are_rejected() {
    let h = harness(Vec::new(), Duration::ZERO, None).await;
    let (_audio, id) = h.live_session().await;
    let mut first = h.open_video(&id).await;
    send_chunk(&mut first, 0, b"abc").await;
    expect_ack(&mut first, 0).await;

    let mut second = h.open_video(&id).await;
    assert_eq!(error_reason(&next_frame(&mut second).await), "usage_error");
    assert!(matches!(next_frame(&mut second).await, Frame::Closed));

    send_json(&mut first, json!({"type": "video.end", "last_seq": 5})).await;
    assert_eq!(error_reason(&next_frame(&mut first).await), "invalid_frame");
}

/// El video se acepta mientras la sesión vacía y se rechaza cuando ya está
/// finalizada.
#[tokio::test]
async fn video_is_accepted_while_draining_and_rejected_after_finalize() {
    // La transcripción tarda, así que la sesión permanece en vaciado un rato.
    let h = harness(script(80, &[(10, 30)]), Duration::from_millis(800), None).await;
    let (mut audio, id) = h.live_session().await;
    push_windows(&mut audio, 0, 60).await;
    send_json(&mut audio, json!({"type": "session.stop"})).await;
    for _ in 0..500 {
        if h.state.session_phase().label() == "draining" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(h.state.session_phase().label(), "draining");
    let mut video = h.open_video(&id).await;
    send_chunk(&mut video, 0, b"abc").await;
    expect_ack(&mut video, 0).await;
    drop(video);
    read_until_closed(&mut audio).await;
    h.wait_idle().await;

    let mut late = h.open_video(&id).await;
    assert_eq!(
        error_reason(&next_frame(&mut late).await),
        "invalid_identifier"
    );
    assert_eq!(h.video_file(&id), b"abc");
}

// ─── Parada ordenada ─────────────────────────────────────────────────

impl Harness {
    /// Envía `POST /shutdown` por HTTP a pelo y devuelve el cuerpo de la respuesta.
    async fn post_shutdown(&self) -> Value {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = TcpStream::connect(("127.0.0.1", self.port))
            .await
            .expect("conexión HTTP");
        let request = format!(
            "POST /shutdown HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            self.port
        );
        stream
            .write_all(request.as_bytes())
            .await
            .expect("envío de la petición");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .await
            .expect("lectura de la respuesta");
        let body = response.split_once("\r\n\r\n").expect("cuerpo").1;
        serde_json::from_str(body).expect("cuerpo JSON")
    }

    /// Espera la señal de apagado del daemon y devuelve cuánto tardó.
    async fn wait_shutdown_signal(&self) -> Duration {
        let started = std::time::Instant::now();
        tokio::time::timeout(
            Duration::from_secs(20),
            self.state.shutdown_notify.notified(),
        )
        .await
        .expect("el daemon notificó el apagado a tiempo");
        started.elapsed()
    }
}

/// `/shutdown` con una sesión activa responde `draining` de inmediato, vacía la
/// salida pendiente, finaliza la sesión y solo entonces notifica el apagado.
#[tokio::test]
async fn shutdown_with_an_active_session_drains_finalizes_and_then_shuts_down() {
    // La transcripción tarda, así que al pedir el apagado queda salida pendiente.
    let h = harness(script(80, &[(10, 30)]), Duration::from_millis(400), None).await;
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("en")).await;
    let Frame::Json(ready) = next_frame(&mut client).await else {
        panic!("se esperaba session.ready");
    };
    push_windows(&mut client, 0, 60).await;

    let body = h.post_shutdown().await;
    assert_eq!(body["status"], "draining");
    h.wait_shutdown_signal().await;

    // Al notificar el apagado la sesión ya terminó: finalizada y con su salida.
    assert_eq!(h.state.session_phase().label(), "idle");
    let id = SessionId::parse(ready["session_id"].as_str().unwrap()).unwrap();
    let store = h.state.session_store();
    assert_eq!(
        store.load(&id).expect("ficha").status,
        SessionStatus::Finalized
    );
    let live_output =
        std::fs::metadata(store.session_dir(&id).join("live-output.pcm")).expect("salida en vivo");
    assert_eq!(live_output.len(), 960);
}

/// Sin progreso durante el tope, el daemon se apaga con la sesión sin finalizar:
/// el siguiente arranque la recupera como `Recoverable`.
#[tokio::test]
async fn shutdown_gives_up_after_the_stall_cap_and_leaves_the_session_recoverable() {
    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let blocked = BlockedSynth {
        entered: entered.clone(),
        release: release.clone(),
    };
    let cap = Duration::from_millis(300);
    let h = harness_with(
        script(80, &[(10, 30)]),
        engines_with(Duration::ZERO, Arc::new(blocked)),
        None,
        Some(cap),
    )
    .await;
    let mut client = h.connect().await;
    send_json(&mut client, h.start_message("en")).await;
    let Frame::Json(ready) = next_frame(&mut client).await else {
        panic!("se esperaba session.ready");
    };
    // 80 ventanas: el fin de turno (32 de silencio) cierra la unidad y su
    // síntesis queda bloqueada a la espera.
    push_windows(&mut client, 0, 80).await;
    for _ in 0..500 {
        if entered.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        entered.load(Ordering::SeqCst),
        "la síntesis no recibió trabajo"
    );

    let body = h.post_shutdown().await;
    assert_eq!(body["status"], "draining");
    let waited = h.wait_shutdown_signal().await;
    assert!(waited >= cap - Duration::from_millis(50), "{waited:?}");

    // La sesión sigue sin finalizar, y la recuperación del arranque la deja
    // `Recoverable`.
    let id = SessionId::parse(ready["session_id"].as_str().unwrap()).unwrap();
    let store = h.state.session_store();
    assert_ne!(
        store.load(&id).expect("ficha").status,
        SessionStatus::Finalized
    );
    assert_eq!(
        store.recover_unfinished().expect("recuperación"),
        vec![id.clone()]
    );
    assert_eq!(
        store.load(&id).expect("ficha").status,
        SessionStatus::Recoverable
    );
    release.store(true, Ordering::SeqCst);
}

// ─── Revisión y generación ───────────────────────────────────────────────

const REVIEW_PORT: u16 = 8765;

struct ReviewHarness {
    dir: tempfile::TempDir,
    state: Arc<DaemonState>,
}

fn review_state(
    session_engines: SessionEngines,
    vad_script: Vec<f32>,
    ffmpeg: PathBuf,
) -> ReviewHarness {
    let dir = tempfile::tempdir().expect("directorio temporal");
    let state = DaemonState::for_contract_tests(
        VoiceStore::at(dir.path().join("voices")),
        SpeechStore::at(dir.path().join("speech")),
    )
    .expect("estado de contrato")
    .with_session_doubles(
        session_engines.clone(),
        Arc::new(PassthroughDenoise),
        Arc::new(ScriptedVad(vad_script.clone())),
    )
    .with_generation_doubles(session_engines, Arc::new(ScriptedVad(vad_script)), ffmpeg);
    let state = Arc::new(state);
    state.set_graphic_port(REVIEW_PORT);
    ReviewHarness { dir, state }
}

fn missing_ffmpeg() -> PathBuf {
    PathBuf::from("ffmpeg-inexistente-para-pruebas")
}

fn seed_review_session(harness: &ReviewHarness, id_text: &str, status: SessionStatus) -> SessionId {
    let store = harness.state.session_store();
    let id = SessionId::parse(id_text).unwrap();
    let fingerprint = harness
        .state
        .voice_store
        .voice_fingerprint("default")
        .expect("huella default");
    let mut writer = store
        .create(SessionMeta {
            id: id.clone(),
            input_language: "es".to_string(),
            voice: "default".to_string(),
            voice_sha256: fingerprint,
            status: SessionStatus::Recording,
            sample_rate: 48_000,
            video_mime: "video/webm".to_string(),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            keep: false,
            versions: Vec::new(),
        })
        .unwrap();
    writer.append_original(&vec![1000i16; 48_000]).unwrap();
    writer.finalize(status).unwrap();
    let events = [
        r#"{"type":"segment.closed","segment_id":0,"start_sample":0,"end_sample":24000,"mode":"es","session_ms":500,"input_sample":24000,"live_output_bytes":0}"#,
        r#"{"type":"segment.transcribed","segment_id":0,"text":"hola","session_ms":510,"input_sample":24000,"live_output_bytes":0}"#,
        r#"{"type":"output.started","segment_id":0,"mode":"es","session_ms":520,"input_sample":24000,"live_output_bytes":0}"#,
        r#"{"type":"output.played","segment_id":0,"input_sample":24000,"reported_input_sample":0,"session_ms":530,"live_output_bytes":48000}"#,
        r#"{"type":"output.ended","segment_id":0,"status":"complete","session_ms":1500,"input_sample":48000,"live_output_bytes":48000}"#,
        r#"{"type":"segment.closed","segment_id":1,"start_sample":24000,"end_sample":48000,"mode":"es","session_ms":1000,"input_sample":48000,"live_output_bytes":48000}"#,
        r#"{"type":"segment.transcribed","segment_id":1,"text":"mundo","session_ms":1010,"input_sample":48000,"live_output_bytes":48000}"#,
        r#"{"type":"take.mark","action":"start","session_ms":260,"input_sample":12000,"live_output_bytes":0}"#,
        r#"{"type":"take.mark","action":"end","session_ms":760,"input_sample":36000,"live_output_bytes":0}"#,
        r#"{"type":"session.ended","final_input_sample":48000,"emitted":2,"omitted":0,"session_ms":2000,"input_sample":48000,"live_output_bytes":48000}"#,
    ]
    .join("\n")
        + "\n";
    std::fs::write(store.events_path(&id), events).unwrap();
    std::fs::write(store.video_path(&id).unwrap(), b"video-de-prueba").unwrap();
    std::fs::write(store.live_output_path(&id), vec![0u8; 96_000]).unwrap();
    id
}

async fn review_request(
    state: &Arc<DaemonState>,
    method: axum::http::Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    use axum::http::Request;
    use http_body_util::BodyExt as _;
    use tower::ServiceExt as _;

    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", format!("127.0.0.1:{REVIEW_PORT}"))
        .header("origin", format!("http://127.0.0.1:{REVIEW_PORT}"))
        .header("x-avi-token", state.graphic_token().as_str());
    let text = body.map(|value| value.to_string()).unwrap_or_default();
    if !text.is_empty() {
        builder = builder.header("content-type", "application/json");
    }
    let response = avi_daemon::build_router_with_state(state.clone())
        .oneshot(builder.body(Body::from(text)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

async fn wait_generation(state: &Arc<DaemonState>, gid: &str, wanted: &str) -> Value {
    let mut last = Value::Null;
    for _ in 0..250 {
        let (_, body) =
            review_request(state, axum::http::Method::GET, "/app/api/generations", None).await;
        last = body.clone();
        if let Some(version) = body["versions"]
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .find(|version| version["gid"] == gid)
        {
            if version["status"] == wanted {
                return version.clone();
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("la versión {gid} no llegó a {wanted}: {last}");
}

/// Al recuperar una sesión interrumpida, queda guardada como las demás: si
/// siguiera como recuperable, la aplicación preguntaría por ella en cada
/// apertura.
#[tokio::test]
async fn recovered_session_is_no_longer_offered_for_recovery() {
    use axum::http::{Method, StatusCode};

    let harness = review_state(engines(Duration::ZERO), script(128, &[]), missing_ffmpeg());
    let id = seed_review_session(&harness, "sesion-caida", SessionStatus::Recoverable);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/recover"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "finalized");

    let (status, body) =
        review_request(&harness.state, Method::GET, "/app/api/sessions", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sessions"][0]["status"], "finalized");
}

#[tokio::test]
async fn review_routes_list_detail_check_keep_and_discard() {
    use axum::http::{Method, StatusCode};

    let harness = review_state(engines(Duration::ZERO), script(128, &[]), missing_ffmpeg());
    let id = seed_review_session(&harness, "sesion-revision", SessionStatus::Finalized);

    let (status, body) =
        review_request(&harness.state, Method::GET, "/app/api/sessions", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["sessions"][0]["id"], id.as_str());

    let (status, body) = review_request(
        &harness.state,
        Method::GET,
        &format!("/app/api/sessions/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["final_sample"], 48_000);
    assert_eq!(body["segments"].as_array().unwrap().len(), 2);
    assert_eq!(body["takes"][0]["index"], 1);
    assert_eq!(body["takes"][0]["start_sample"], 12_000);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/check-selection"),
        Some(json!({"start_sample": 12_000, "end_sample": 36_000})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["included"].as_array().unwrap().len(), 0);
    assert_eq!(body["crossing"].as_array().unwrap().len(), 2);
    assert_eq!(body["model_missing"], false);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/keep"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["keep"], true);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/discard"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "usage_error");

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/discard"),
        Some(json!({"force": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["discarded"], true);

    let (status, _) = review_request(
        &harness.state,
        Method::GET,
        &format!("/app/api/sessions/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn generation_validation_and_ffmpeg_failure_keep_the_session() {
    use axum::http::{Method, StatusCode};

    let harness = review_state(engines(Duration::ZERO), script(128, &[]), missing_ffmpeg());
    let id = seed_review_session(&harness, "sesion-generacion", SessionStatus::Finalized);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations",
        Some(json!({
            "session_id": id.as_str(),
            "selection": "session",
            "variants": ["original"],
            "boundary_decisions": {"start": "keep_original", "end": "keep_original"}
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let gid = body["jobs"][0]["gid"].as_str().unwrap().to_string();
    let failed = wait_generation(&harness.state, &gid, "failed").await;
    assert_eq!(failed["reason"], "ffmpeg_failed");

    let (status, body) = review_request(
        &harness.state,
        Method::GET,
        &format!("/app/api/sessions/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["versions"][0]["status"], "failed");

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations",
        Some(json!({
            "session_id": id.as_str(),
            "selection": "session",
            "variants": ["klingon"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, _) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations",
        Some(json!({
            "session_id": id.as_str(),
            "selection": "take-9",
            "variants": ["original"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let recording = seed_review_session(&harness, "sesion-grabando", SessionStatus::Recording);
    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations",
        Some(json!({
            "session_id": recording.as_str(),
            "selection": "session",
            "variants": ["original"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["reason"], "usage_error");
}

#[tokio::test]
async fn replaced_voice_fails_only_the_artificial_variant_first() {
    use axum::http::{Method, StatusCode};

    let harness = review_state(engines(Duration::ZERO), script(128, &[]), missing_ffmpeg());
    let id = seed_review_session(&harness, "sesion-voz", SessionStatus::Finalized);
    harness
        .state
        .session_store()
        .update_meta(&id, |meta| {
            meta.voice_sha256 = "huella-distinta".to_string()
        })
        .unwrap();

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations",
        Some(json!({
            "session_id": id.as_str(),
            "selection": "session",
            "variants": ["es", "original"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let artificial = body["jobs"][0]["gid"].as_str().unwrap().to_string();
    let original = body["jobs"][1]["gid"].as_str().unwrap().to_string();
    let artificial = wait_generation(&harness.state, &artificial, "failed").await;
    assert_eq!(artificial["reason"], "voice_not_found");
    let original = wait_generation(&harness.state, &original, "failed").await;
    assert_eq!(original["reason"], "ffmpeg_failed");
}

#[tokio::test]
async fn discard_is_rejected_while_a_generation_is_live() {
    use axum::http::{Method, StatusCode};

    let harness = review_state(engines(Duration::ZERO), script(128, &[]), missing_ffmpeg());
    let id = seed_review_session(&harness, "sesion-descarte", SessionStatus::Finalized);
    harness
        .state
        .session_store()
        .update_meta(&id, |meta| {
            meta.versions.push(SessionVersion {
                gid: "gen-99".to_string(),
                variant: "original".to_string(),
                selection: "session".to_string(),
                status: "queued".to_string(),
                reason: String::new(),
                path: PathBuf::new(),
                start_sample: 0,
                end_sample: 48_000,
            });
        })
        .unwrap();

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/discard"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["reason"], "engines_reserved");

    let (status, _) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations/gen-99/abandon",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/discard"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

fn packaged_ffmpeg() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ffmpeg-bundle/ffmpeg.exe")
}

fn seed_real_media(harness: &ReviewHarness, id: &SessionId, ffmpeg: &PathBuf) {
    let store = harness.state.session_store();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/assets/reference-formats/sample-video.mp4");
    std::fs::copy(&sample, store.video_path(id).unwrap()).expect("copiar el vídeo de muestra");
    let decoded = std::process::Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-i",
            &sample.to_string_lossy(),
            "-f",
            "s16le",
            "-ac",
            "1",
            "-ar",
            "48000",
            "-acodec",
            "pcm_s16le",
            "-",
        ])
        .output()
        .expect("decodificar la muestra");
    assert!(decoded.status.success(), "ffmpeg no decodificó la muestra");
    let mut original = decoded.stdout;
    original.resize(96_000, 0);
    std::fs::write(store.original_path(id), &original).expect("guardar el original");
}

#[tokio::test]
#[ignore = "requiere el ffmpeg empaquetado"]
async fn generation_with_packaged_ffmpeg_abandons_and_preserves_outputs() {
    use axum::http::{Method, StatusCode};

    let ffmpeg = packaged_ffmpeg();
    assert!(ffmpeg.is_file(), "falta {}", ffmpeg.display());
    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let blocked = BlockedSynth {
        entered: entered.clone(),
        release: release.clone(),
    };
    let harness = review_state(
        engines_with(Duration::ZERO, Arc::new(blocked)),
        script(256, &[(0, 200)]),
        ffmpeg.clone(),
    );
    // El MP4 va al directorio temporal, no a los videos del usuario.
    std::env::set_var("AVI_VIDEOS_DIR", harness.dir.path().join("videos"));
    let id = seed_review_session(&harness, "sesion-real", SessionStatus::Finalized);
    seed_real_media(&harness, &id, &ffmpeg);

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        "/app/api/generations",
        Some(json!({
            "session_id": id.as_str(),
            "selection": "session",
            "variants": ["es", "original"]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let artificial = body["jobs"][0]["gid"].as_str().unwrap().to_string();
    let original = body["jobs"][1]["gid"].as_str().unwrap().to_string();

    for _ in 0..250 {
        if entered.load(Ordering::SeqCst) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        entered.load(Ordering::SeqCst),
        "la síntesis no recibió trabajo"
    );

    let (status, body) =
        review_request(&harness.state, Method::GET, "/app/api/generations", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, body) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/sessions/{id}/discard"),
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");

    let (status, _) = review_request(
        &harness.state,
        Method::POST,
        &format!("/app/api/generations/{artificial}/abandon"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    release.store(true, Ordering::SeqCst);

    wait_generation(&harness.state, &artificial, "abandoned").await;
    let done = wait_generation(&harness.state, &original, "done").await;
    let path = done["path"].as_str().expect("ruta del MP4");
    assert!(!path.is_empty());
    assert!(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 0);
}

#[test]
#[ignore = "requiere el ffmpeg empaquetado"]
fn render_with_positive_offset_keeps_the_corrected_frame() {
    use avi_session::export::{render_mp4, TrackPlan};
    use std::sync::atomic::AtomicBool;

    let ffmpeg = packaged_ffmpeg();
    assert!(ffmpeg.is_file(), "falta {}", ffmpeg.display());
    let dir = tempfile::tempdir().expect("directorio temporal");
    let video = dir.path().join("colores.mp4");
    let created = std::process::Command::new(&ffmpeg)
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:size=64x64:rate=10:duration=1",
            "-f",
            "lavfi",
            "-i",
            "color=green:size=64x64:rate=10:duration=1",
            "-f",
            "lavfi",
            "-i",
            "color=blue:size=64x64:rate=10:duration=1",
            "-filter_complex",
            "[0][1][2]concat=n=3:v=1:a=0[v]",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3",
            "-map",
            "[v]",
            "-map",
            "3:a",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
            &video.to_string_lossy(),
        ])
        .output()
        .expect("crear el vídeo de colores");
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );

    let track = TrackPlan {
        samples: vec![1000; 144_000],
        duration_secs: 3.0,
    };
    let cancel = AtomicBool::new(false);
    let encoded = std::cell::Cell::new(0.0);
    let rendered = render_mp4(
        &ffmpeg,
        &video,
        &track,
        dir.path(),
        "fragment-0-144000",
        "original",
        "gen-1",
        (0.3, 0.0),
        0.0,
        &cancel,
        &|part| encoded.set(part),
    )
    .expect("renderizar con desfase positivo");
    assert!(encoded.get() > 0.0, "FFmpeg informa su avance");
    assert!(rendered.is_file());

    let info = std::process::Command::new(&ffmpeg)
        .args(["-hide_banner", "-i", &rendered.to_string_lossy()])
        .output()
        .expect("inspeccionar el MP4");
    let text = String::from_utf8_lossy(&info.stderr);
    assert!(text.contains("Video: h264"), "{text}");
    assert!(text.contains("Audio: aac"), "{text}");

    let frame = std::process::Command::new(&ffmpeg)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            "1.15",
            "-i",
            &rendered.to_string_lossy(),
            "-frames:v",
            "1",
            "-vf",
            "scale=1x1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgb24",
            "-",
        ])
        .output()
        .expect("extraer el fotograma");
    assert!(
        frame.status.success(),
        "{}",
        String::from_utf8_lossy(&frame.stderr)
    );
    assert!(frame.stdout.len() >= 3);
    assert!(frame.stdout[0] > 200, "rojo={:?}", frame.stdout);
    assert!(
        frame.stdout[1] < 80 && frame.stdout[2] < 80,
        "rgb={:?}",
        frame.stdout
    );
}
