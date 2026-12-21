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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use avi_core::engine::{SttEngine, TranslationEngine};
use avi_core::{
    SpeechSynthesizer, SynthesisRequest, SynthesisStep, VadModel, VoiceActivityDetector,
};
use avi_daemon::DaemonState;
use avi_session::events::AudioIn;
use avi_session::pipeline::SessionEngines;
use avi_store::{SessionId, SessionStatus, SpeechStore, VoiceStore};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

const WINDOW: usize = 512;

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
    .with_session_doubles(session_engines, Arc::new(ScriptedVad(vad)));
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
            "mode": mode, "sample_rate": 16000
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

/// Entrega `count` ventanas de audio a 16 kHz desde la ventana `first`.
async fn push_windows(client: &mut Client, first: usize, count: usize) {
    for i in first..first + count {
        let frame = AudioIn {
            seq: i as u32,
            first_sample: (i * WINDOW) as u64,
            pcm: vec![100; WINDOW],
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
    assert!(h.state.session_store().list().expect("lista").is_empty());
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
    assert_eq!(original.len(), 60 * WINDOW as u64 * 2);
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

    // El cierre: vaciado y fin, en ese orden y al final.
    let tail: Vec<String> = frames
        .iter()
        .map(Frame::kind)
        .filter(|kind| kind != "backlog")
        .rev()
        .take(2)
        .collect();
    assert_eq!(tail, vec!["session.ended", "session.draining"]);
    let Some(Frame::Json(ended)) = frames
        .iter()
        .find(|f| matches!(f, Frame::Json(v) if v["type"] == "session.ended"))
    else {
        panic!("falta session.ended");
    };
    assert_eq!(ended["emitted"], 2);
    assert_eq!(ended["omitted"], 0);
    assert_eq!(ended["final_input_sample"], 130 * WINDOW as u64);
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
