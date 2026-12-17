// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Puerta de medición de la sesión en vivo con los motores reales.
//!
//! Cada prueba sintetiza (o carga) habla continua, la envía por
//! `/app/ws/session` en bloques de 20 ms a ritmo de tiempo real y a 48 kHz, y
//! mide la cola, las demoras, la carga del equipo y las palabras afectadas en
//! los bordes de los cortes forzados. Los criterios son fijos:
//!
//! - **Cola:** la mediana de `backlog.pending_segments` muestreado cada segundo
//!   en los últimos 60 s no supera en más del 20 % la de los primeros 60 s; si
//!   la de los primeros es 0, la de los últimos debe ser 0. Se aplica a la
//!   mediana de las repeticiones de cada dirección.
//! - **Unión:** como máximo un 2 % de palabras afectadas (mediana de las
//!   repeticiones) y ninguna palabra con oclusiva inicial omitida junto a un
//!   corte forzado en ninguna repetición.
//! - **Sincronía:** el cociente entre la duración del audio doblado de un
//!   segmento y la de su intervalo propio debe tener mediana ≤ 1,0 y
//!   percentil 95 ≤ 1,10, calculados sobre la mediana de las tres
//!   repeticiones de cada dirección. Es lo que persigue el control de tempo:
//!   que ninguna frase doblada se alargue sobre su original y arrastre
//!   retraso a la cola.
//!
//! El audio sintetizado o grabado vive solo en memoria y en un directorio
//! temporal que se borra al terminar: la voz `default` es la voz clonada del
//! mantenedor y nada de ese audio se versiona.
//!
//! El texto confirmado de cada segmento no figura en el registro de la sesión:
//! se captura con un envoltorio del traductor, que recibe exactamente ese texto
//! en el orden de los segmentos, porque en estas pruebas el modo de salida
//! siempre es el otro idioma. Un envoltorio del reconocedor anota cuántas
//! muestras recibe cada segmento: si recibe más que su intervalo propio, el
//! segmento anterior terminó en corte forzado.

#![cfg(all(feature = "native-stt", feature = "native-translation"))]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avi_core::engine::SttEngine;
use avi_core::{normalize_text, SpeechSynthesizer, SynthesisRequest, VoiceSelection};
use avi_daemon::DaemonState;
use avi_session::events::{AudioIn, AudioOut};
use avi_session::pipeline::SessionEngines;
use avi_store::{SessionId, SpeechStore, VoiceName, VoiceStore};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

/// Frecuencia a la que se envía el audio, la de un micrófono de navegador.
const NATIVE_RATE: u32 = 48_000;
/// Frecuencia del audio que entrega el sintetizador.
const TTS_RATE: u32 = 24_000;
/// Muestras de un bloque de 20 ms a 48 kHz.
const BLOCK_SAMPLES: usize = 960;
const BLOCK: Duration = Duration::from_millis(20);
const REPETITIONS: usize = 3;
/// Semilla fija con la que se sintetiza el corpus.
const CORPUS_SEED: u64 = 4;
/// Segundos de cola que se comparan al principio y al final.
const QUEUE_WINDOW_SECONDS: usize = 60;
/// Tolerancia de la cola: los últimos 60 s pueden superar a los primeros en un
/// 20 % como máximo.
const QUEUE_TOLERANCE: f64 = 1.2;
/// Máximo de palabras afectadas, en porcentaje de las palabras del texto fuente.
const MAX_AFFECTED_PERCENT: f64 = 2.0;
/// Mediana máxima del cociente duración doblada / propia del segmento.
const MAX_SYNC_MEDIAN: f64 = 1.0;
/// Percentil 95 máximo del mismo cociente.
const MAX_SYNC_P95: f64 = 1.10;
/// Distancia máxima, en palabras, a un borde de corte forzado.
const BOUNDARY_REACH: usize = 3;
/// Tiempo máximo que se espera el vaciado tras `session.stop`.
const DRAIN_TIMEOUT: Duration = Duration::from_secs(20 * 60);
// La sesión dobla siempre con la voz `default`: el motor comprime la
// referencia al clonar y el control de tempo ajusta el ritmo por frase,
// así que una voz acelerada a mano comprimiría dos veces y falsearía la
// medición.

// ─── Motores con registro ────────────────────────────────────────────

/// Lo que los envoltorios anotan durante una repetición.
#[derive(Default)]
struct Recorder {
    /// Muestras a 16 kHz que recibe el reconocedor, una entrada por llamada:
    /// las que deciden un corte y las de los segmentos.
    stt_inputs: Mutex<Vec<usize>>,
}

impl Recorder {
    fn take(&self) -> Vec<usize> {
        std::mem::take(&mut *self.stt_inputs.lock().unwrap())
    }
}

struct RecordingStt {
    inner: Arc<dyn SttEngine>,
    recorder: Arc<Recorder>,
}

impl SttEngine for RecordingStt {
    fn transcribe(&self, audio_pcm: &[i16]) -> anyhow::Result<String> {
        self.recorder
            .stt_inputs
            .lock()
            .unwrap()
            .push(audio_pcm.len());
        self.inner.transcribe(audio_pcm)
    }

    fn transcribe_with_words(
        &self,
        audio_pcm: &[i16],
    ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
        self.recorder
            .stt_inputs
            .lock()
            .unwrap()
            .push(audio_pcm.len());
        self.inner.transcribe_with_words(audio_pcm)
    }
}

// ─── Montaje ─────────────────────────────────────────────────────────

/// Servidor con los motores reales.
///
/// `engines` carga los motores de producción con la voz `default` real; su
/// directorio de datos (`AVI_DATA_DIR`) se desvía a un temporal para que el
/// registro del residente y las sesiones no toquen los datos del usuario.
/// `state` es el estado que sirve el router: sus motores de sesión son los
/// residentes de `engines` tal como los usa el daemon, envueltos solo para
/// anotar, y su detector es Silero real.
struct Rig {
    _scratch: tempfile::TempDir,
    engines: Arc<DaemonState>,
    state: Arc<DaemonState>,
    port: u16,
    recorder: Arc<Recorder>,
}

fn build_states(recorder: Arc<Recorder>) -> (tempfile::TempDir, Arc<DaemonState>, DaemonState) {
    let real_voices = avi_shared::paths::data_dir()
        .expect("directorio de datos")
        .join("voices");
    let scratch = tempfile::tempdir().expect("directorio temporal");
    let data = scratch.path().join("data");
    std::fs::create_dir_all(&data).expect("datos temporales");
    std::env::set_var("AVI_DATA_DIR", &data);

    let engines = Arc::new(
        DaemonState::with_stores(
            VoiceStore::at(real_voices.clone()),
            SpeechStore::at(scratch.path().join("engine-speech")),
        )
        .expect("motores de producción: ejecuta setup"),
    );
    let silero = engines
        .model_store
        .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
        .expect("falta el modelo de Silero: ejecuta setup")
        .join(avi_shared::paths::SILERO_VAD_MODEL_FILE);
    let vad = avi_stt::SileroVadModel::new(silero).expect("modelo de Silero");

    let plain = engines.session_engines();
    let session_engines = SessionEngines {
        stt: Arc::new(RecordingStt {
            inner: plain.stt,
            recorder,
        }),
        es_to_en: plain.es_to_en,
        en_to_es: plain.en_to_es,
        synthesizer: plain.synthesizer,
    };
    // La comprobación de existencia de la voz del canal de sesión consulta este
    // almacén, y la sesión puede doblar con una voz que no es la de fábrica: ha
    // de ver el almacén real. Las escrituras siguen desviadas.
    let state = DaemonState::for_contract_tests(
        VoiceStore::at(real_voices),
        SpeechStore::at(scratch.path().join("speech")),
    )
    .expect("estado del servidor")
    .with_session_doubles(session_engines, Arc::new(vad));
    (scratch, engines, state)
}

async fn rig() -> Rig {
    let recorder = Arc::new(Recorder::default());
    let (scratch, engines, state) = {
        let recorder = recorder.clone();
        tokio::task::spawn_blocking(move || build_states(recorder))
            .await
            .expect("montaje")
    };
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
    Rig {
        _scratch: scratch,
        engines,
        state,
        port,
        recorder,
    }
}

/// Audio, a cada lado de un borde, que transcribe sin cortar la referencia con
/// que se atribuye un error de unión al corte.
const UNCUT_REACH_SAMPLES_16K: usize = 4 * 16_000;

/// Transcribe sin cortar el audio alrededor de una posición de la entrada, con
/// el mismo reconocedor que la sesión. Un error junto a un borde que esta
/// transcripción también comete es del reconocedor, no del corte.
struct UncutTranscriber {
    stt: Arc<dyn SttEngine>,
    /// La entrada enviada, a 16 kHz.
    audio16: Vec<i16>,
}

impl UncutTranscriber {
    fn new(engines: &Arc<DaemonState>, audio48: &[i16]) -> Self {
        let samples: Vec<f32> = audio48.iter().map(|s| f32::from(*s) / 32768.0).collect();
        let audio16 = avi_audio::resample_antialias(&samples, NATIVE_RATE, 16_000)
            .expect("remuestreo a 16 kHz")
            .iter()
            .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect();
        Self {
            stt: engines.session_engines().stt,
            audio16,
        }
    }

    /// Texto de ±4 s alrededor de la muestra nativa `native`; vacío si el
    /// reconocedor falla.
    fn transcribe(&self, native: u64) -> String {
        let center = (native / u64::from(NATIVE_RATE / 16_000)) as usize;
        let from = center.saturating_sub(UNCUT_REACH_SAMPLES_16K);
        let to = (center + UNCUT_REACH_SAMPLES_16K).min(self.audio16.len());
        self.stt
            .transcribe(&self.audio16[from..to])
            .unwrap_or_default()
    }
}

/// Pausa máxima de la variante de habla continua: quien encadena las frases sin
/// las pausas de 300 ms que cierran un segmento.
const CONTINUOUS_PAUSE_MS: usize = 150;

/// Variante de habla continua del corpus: cada racha de no-voz de Silero más
/// larga que `CONTINUOUS_PAUSE_MS` se acorta a ese largo, quitando su centro y
/// conservando mitades iguales en los extremos. El habla no se toca.
fn compress_pauses(engines: &DaemonState, pcm48: &[i16]) -> Vec<i16> {
    let silero = engines
        .model_store
        .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)
        .expect("falta el modelo de Silero: ejecuta setup")
        .join(avi_shared::paths::SILERO_VAD_MODEL_FILE);
    let model = avi_stt::SileroVadModel::new(silero).expect("modelo de Silero");
    let mut detector = avi_core::VadModel::detector(&model).expect("detector de Silero");
    let window = detector.window_len();
    let samples: Vec<f32> = pcm48.iter().map(|s| f32::from(*s) / 32768.0).collect();
    let pcm16 =
        avi_audio::resample_antialias(&samples, NATIVE_RATE, 16_000).expect("remuestreo a 16 kHz");
    let speech: Vec<bool> = pcm16
        .chunks_exact(window)
        .map(|w| {
            detector
                .speech_probability(w)
                .expect("inferencia de Silero")
                >= 0.5
        })
        .collect();
    // Con 48 kHz cada muestra de 16 kHz son exactamente tres nativas.
    let ratio = (NATIVE_RATE / 16_000) as usize;
    let span = window * ratio;
    let keep = CONTINUOUS_PAUSE_MS * NATIVE_RATE as usize / 1_000;
    let mut out = Vec::with_capacity(pcm48.len());
    let mut i = 0;
    while i < speech.len() {
        let mut j = i;
        while j < speech.len() && speech[j] == speech[i] {
            j += 1;
        }
        let (a, b) = (i * span, (j * span).min(pcm48.len()));
        if !speech[i] && b - a > keep {
            out.extend_from_slice(&pcm48[a..a + keep / 2]);
            out.extend_from_slice(&pcm48[b - keep / 2..b]);
        } else {
            out.extend_from_slice(&pcm48[a..b]);
        }
        i = j;
    }
    out.extend_from_slice(&pcm48[(speech.len() * span).min(pcm48.len())..]);
    out
}

/// Sintetiza los párrafos con la voz `default` y la semilla fija, los concatena
/// sin silencio añadido y los lleva a 48 kHz.
fn synthesize_corpus(engines: &DaemonState, paragraphs: &[String], language: &str) -> Vec<i16> {
    let name = VoiceName::parse("default").expect("nombre de voz");
    let reference = engines
        .voice_store
        .resolve(&name)
        .expect("almacén de voces")
        .expect("la voz default no tiene referencia");
    let voice = VoiceSelection {
        name: "default".to_string(),
        reference: Some((reference.path, reference.fingerprint)),
    };
    let mut pcm = Vec::new();
    for paragraph in paragraphs {
        let request = SynthesisRequest {
            text: paragraph.clone(),
            voice: voice.clone(),
            language: language.to_string(),
            temperature: None,
            seed: Some(CORPUS_SEED),
            rate: None,
        };
        SpeechSynthesizer::synthesize_streaming(
            &engines.tts_engine,
            &request,
            &AtomicBool::new(false),
            &mut |chunk| {
                pcm.extend_from_slice(chunk);
                Ok(())
            },
            &mut |_| {},
        )
        .expect("síntesis del corpus");
    }
    let samples: Vec<f32> = pcm.iter().map(|s| f32::from(*s) / 32768.0).collect();
    avi_audio::resample_antialias(&samples, TTS_RATE, NATIVE_RATE)
        .expect("remuestreo a 48 kHz")
        .iter()
        .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

// ─── Carga del equipo ────────────────────────────────────────────────

/// Muestreo de la carga total de CPU una vez por segundo con `typeperf`. El
/// contador se nombra por sus índices (238, procesador; 6, porcentaje de tiempo
/// de procesador), que no dependen del idioma del sistema.
struct CpuSampler {
    child: Child,
    reader: std::thread::JoinHandle<Vec<f64>>,
}

impl CpuSampler {
    fn start() -> Self {
        let mut child = Command::new("typeperf")
            .args([r"\238(_Total)\6", "-si", "1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("muestreo de CPU");
        let stdout = child.stdout.take().expect("salida del muestreo");
        // Cada muestra es una línea CSV `"fecha","valor"`; la cabecera y los
        // avisos no tienen un segundo campo numérico.
        let reader = std::thread::spawn(move || {
            BufReader::new(stdout)
                .lines()
                .map_while(Result::ok)
                .filter_map(|line| {
                    let value = line.split(',').nth(1)?;
                    value.trim().trim_matches('"').parse::<f64>().ok()
                })
                .collect()
        });
        Self { child, reader }
    }

    fn stop(mut self) -> Vec<f64> {
        self.child.kill().ok();
        self.child.wait().ok();
        self.reader.join().expect("lector del muestreo")
    }
}

// ─── Repetición ──────────────────────────────────────────────────────

/// Lo que llega del servidor, con el instante de llegada.
enum Received {
    Json(Value),
    Audio(AudioOut),
}

/// Registro bruto de una repetición.
struct RepetitionLog {
    /// Instante de envío de cada bloque de audio.
    block_sent: Vec<Instant>,
    received: Vec<(Instant, Received)>,
    events: Vec<Value>,
    stt_inputs: Vec<usize>,
    cpu: Vec<f64>,
    audio_seconds: f64,
}

async fn run_repetition(
    rig: &Rig,
    audio: &[i16],
    input_language: &str,
    mode: &str,
) -> RepetitionLog {
    let mut request = format!("ws://127.0.0.1:{}/app/ws/session", rig.port)
        .into_client_request()
        .expect("petición de saludo");
    request.headers_mut().insert(
        "origin",
        format!("http://127.0.0.1:{}", rig.port)
            .parse()
            .expect("origen"),
    );
    let (mut client, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("saludo");
    let start = json!({
        "type": "session.start", "v": 1, "token": rig.state.graphic_token().as_str(),
        "input_language": input_language, "voice": "default",
        "mode": mode, "sample_rate": NATIVE_RATE
    });
    client
        .send(Message::Text(start.to_string()))
        .await
        .expect("session.start");
    let session_id = loop {
        match client.next().await {
            Some(Ok(Message::Text(text))) => {
                let value: Value = serde_json::from_str(&text).expect("JSON del protocolo");
                assert_eq!(value["type"], "session.ready", "{value}");
                break SessionId::parse(value["session_id"].as_str().expect("identificador"))
                    .expect("identificador válido");
            }
            Some(Ok(_)) => {}
            other => panic!("la sesión no arrancó: {other:?}"),
        }
    };

    let (sink, mut stream) = client.split();
    let sink = Arc::new(tokio::sync::Mutex::new(sink));
    let sent_samples = Arc::new(AtomicU64::new(0));
    let cpu = CpuSampler::start();

    // Lector: anota todo y responde `output.played` al primer bloque de cada
    // salida con la muestra de entrada enviada hasta ese momento.
    let reader = {
        let sink = sink.clone();
        let sent_samples = sent_samples.clone();
        tokio::spawn(async move {
            let mut received = Vec::new();
            let mut played = std::collections::HashSet::new();
            while let Some(message) = stream.next().await {
                let at = Instant::now();
                match message {
                    Ok(Message::Text(text)) => {
                        let value: Value = serde_json::from_str(&text).expect("JSON del protocolo");
                        received.push((at, Received::Json(value)));
                    }
                    Ok(Message::Binary(bytes)) => {
                        let block = AudioOut::decode(&bytes).expect("bloque audio.out");
                        if played.insert(block.segment_id) {
                            let played_msg = json!({
                                "type": "output.played",
                                "segment_id": block.segment_id,
                                "input_sample": sent_samples.load(Ordering::SeqCst),
                            });
                            sink.lock()
                                .await
                                .send(Message::Text(played_msg.to_string()))
                                .await
                                .ok();
                        }
                        received.push((at, Received::Audio(block)));
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            received
        })
    };

    let t0 = tokio::time::Instant::now();
    let mut block_sent = Vec::with_capacity(audio.len() / BLOCK_SAMPLES + 1);
    for (i, pcm) in audio.chunks(BLOCK_SAMPLES).enumerate() {
        tokio::time::sleep_until(t0 + BLOCK * i as u32).await;
        let frame = AudioIn {
            seq: i as u32,
            first_sample: (i * BLOCK_SAMPLES) as u64,
            pcm: pcm.to_vec(),
        };
        sink.lock()
            .await
            .send(Message::Binary(frame.encode()))
            .await
            .expect("envío de audio");
        block_sent.push(Instant::now());
        sent_samples.store(((i * BLOCK_SAMPLES) + pcm.len()) as u64, Ordering::SeqCst);
    }
    sink.lock()
        .await
        .send(Message::Text(json!({"type": "session.stop"}).to_string()))
        .await
        .expect("session.stop");
    let received = tokio::time::timeout(DRAIN_TIMEOUT, reader)
        .await
        .expect("la sesión se vació a tiempo")
        .expect("lector");
    let cpu = tokio::task::spawn_blocking(move || cpu.stop())
        .await
        .expect("muestreo de CPU");

    let log = std::fs::read_to_string(
        rig.state
            .session_store()
            .session_dir(&session_id)
            .join("events.jsonl"),
    )
    .expect("registro de la sesión");
    let events = log
        .lines()
        .map(|line| serde_json::from_str(line).expect("línea JSON"))
        .collect();
    let stt_inputs = rig.recorder.take();
    RepetitionLog {
        block_sent,
        received,
        events,
        stt_inputs,
        cpu,
        audio_seconds: audio.len() as f64 / f64::from(NATIVE_RATE),
    }
}

// ─── Alineación de palabras ──────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OpKind {
    Match,
    Substitution,
    Deletion,
    Insertion,
}

/// Paso de la alineación. `reference` es el índice de la palabra fuente y
/// `hypothesis` el de la palabra recompuesta; una omisión no tiene palabra
/// recompuesta y se sitúa en el hueco `gap`, antes de la palabra recompuesta
/// de ese índice.
#[derive(Debug, Clone, Copy)]
struct Op {
    kind: OpKind,
    reference: Option<usize>,
    hypothesis: Option<usize>,
    gap: usize,
}

/// Alineación de distancia de edición mínima a nivel de palabra, con costo 1
/// para sustitución, omisión e inserción.
fn align(reference: &[String], hypothesis: &[String]) -> Vec<Op> {
    let (n, m) = (reference.len(), hypothesis.len());
    let mut cost = vec![vec![0u32; m + 1]; n + 1];
    for (i, row) in cost.iter_mut().enumerate() {
        row[0] = i as u32;
    }
    cost[0] = (0..=m).map(|j| j as u32).collect();
    for i in 1..=n {
        for j in 1..=m {
            let diagonal = cost[i - 1][j - 1] + u32::from(reference[i - 1] != hypothesis[j - 1]);
            cost[i][j] = diagonal.min(cost[i - 1][j] + 1).min(cost[i][j - 1] + 1);
        }
    }
    let mut ops = Vec::new();
    let (mut i, mut j) = (n, m);
    while i > 0 || j > 0 {
        if i > 0 && j > 0 {
            let same = reference[i - 1] == hypothesis[j - 1];
            if cost[i][j] == cost[i - 1][j - 1] + u32::from(!same) {
                ops.push(Op {
                    kind: if same {
                        OpKind::Match
                    } else {
                        OpKind::Substitution
                    },
                    reference: Some(i - 1),
                    hypothesis: Some(j - 1),
                    gap: j - 1,
                });
                i -= 1;
                j -= 1;
                continue;
            }
        }
        if i > 0 && cost[i][j] == cost[i - 1][j] + 1 {
            ops.push(Op {
                kind: OpKind::Deletion,
                reference: Some(i - 1),
                hypothesis: None,
                gap: j,
            });
            i -= 1;
        } else {
            ops.push(Op {
                kind: OpKind::Insertion,
                reference: None,
                hypothesis: Some(j - 1),
                gap: j - 1,
            });
            j -= 1;
        }
    }
    ops.reverse();
    ops
}

/// Palabras normalizadas de un texto.
fn words(text: &str) -> Vec<String> {
    normalize_text(text)
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// La palabra normalizada empieza por una consonante oclusiva: p, t, k, b, d,
/// g ante a, o, u o consonante, c ante a, o, u, l o r, y qu. En inglés no
/// cuentan th, ph, kn, ps ni pn, que no suenan como oclusiva, ni g ante y.
fn plosive_initial(word: &str, language: &str) -> bool {
    if language == "en"
        && ["th", "ph", "kn", "ps", "pn"]
            .iter()
            .any(|p| word.starts_with(p))
    {
        return false;
    }
    let mut chars = word.chars();
    let first = chars.next();
    let second = chars.next();
    match first {
        Some('p' | 't' | 'k' | 'b' | 'd') => true,
        Some('g') => {
            !(matches!(second, Some('e' | 'i')) || (language == "en" && second == Some('y')))
        }
        Some('c') => matches!(second, Some('a' | 'o' | 'u' | 'l' | 'r')),
        Some('q') => second == Some('u'),
        _ => false,
    }
}

/// Distancia, en palabras, de un paso de la alineación a un borde situado
/// antes de la palabra recompuesta `boundary`. La última palabra anterior y la
/// primera posterior están a distancia 1; una omisión justo en el borde, a 0.
fn distance_to_boundary(op: &Op, boundary: usize) -> usize {
    match op.hypothesis {
        Some(p) if p < boundary => boundary - p,
        Some(p) => p - boundary + 1,
        None => op.gap.abs_diff(boundary),
    }
}

// ─── Métricas ────────────────────────────────────────────────────────

fn median(values: &[f64]) -> f64 {
    assert!(!values.is_empty(), "mediana de una serie vacía");
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    } else {
        sorted[mid]
    }
}

fn percentile(values: &[f64], fraction: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = ((fraction * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

/// Resultado de una repetición.
struct Metrics {
    segments: usize,
    forced_cuts: usize,
    /// Llamadas al reconocedor y audio que recibió, en segundos a 16 kHz.
    stt_calls: usize,
    stt_audio_s: f64,
    incidents: usize,
    /// Incidencias por etapa y motivo.
    incident_reasons: BTreeMap<String, usize>,
    first_audio_s: f64,
    delays_s: Vec<f64>,
    /// Cociente duración doblada / propia por segmento con audio.
    sync_ratios: Vec<f64>,
    backlog: Vec<u32>,
    queue_first: f64,
    queue_last: f64,
    source_words: usize,
    /// Unión con los números en cifras deletreados: la que juzga el criterio.
    join: JoinStats,
    /// Unión sin deletrear los números, solo como referencia.
    raw: JoinStats,
    cpu_mean: f64,
    cpu_max: f64,
}

/// Errores de la unión de una repetición.
struct JoinStats {
    /// Errores junto a un borde atribuidos al corte.
    affected: usize,
    wer: f64,
    /// Oclusivas omitidas junto a un borde atribuidas al corte.
    lost_plosives: Vec<String>,
    plosive_boundaries: usize,
    boundary_errors: Vec<String>,
    /// Errores y oclusivas omitidas junto a un borde, atribuidos o no.
    unattributed_affected: usize,
    unattributed_plosives: Vec<String>,
}

impl Metrics {
    fn affected_percent(&self) -> f64 {
        100.0 * self.join.affected as f64 / self.source_words as f64
    }

    fn raw_affected_percent(&self) -> f64 {
        100.0 * self.raw.affected as f64 / self.source_words as f64
    }

    /// Mediana del cociente de sincronía; `NaN` si ningún segmento entregó audio.
    fn sync_median(&self) -> f64 {
        if self.sync_ratios.is_empty() {
            f64::NAN
        } else {
            median(&self.sync_ratios)
        }
    }

    /// Percentil 95 del cociente de sincronía; `NaN` si no hubo audio.
    fn sync_p95(&self) -> f64 {
        if self.sync_ratios.is_empty() {
            f64::NAN
        } else {
            percentile(&self.sync_ratios, 0.95)
        }
    }
}

/// Segmento cerrado según el registro de la sesión.
struct Segment {
    id: u32,
    start: u64,
    end: u64,
}

/// `transcribe_uncut` transcribe, sin cortar, el audio alrededor de una
/// posición nativa de la entrada; con él la unión solo cuenta los errores
/// atribuibles al corte.
fn compute(
    log: &RepetitionLog,
    source: &str,
    language: &str,
    transcribe_uncut: &dyn Fn(u64) -> String,
) -> Metrics {
    let segments: Vec<Segment> = log
        .events
        .iter()
        .filter(|e| e["type"] == "segment.closed")
        .map(|e| Segment {
            id: e["segment_id"].as_u64().unwrap() as u32,
            start: e["start_sample"].as_u64().unwrap(),
            end: e["end_sample"].as_u64().unwrap(),
        })
        .collect();
    // Un borde cae dentro del habla si el segmento no terminó en una pausa
    // natural ni en el fin de la entrada: ahí puede perderse una palabra.
    let cuts: Vec<&str> = segments
        .iter()
        .map(|s| {
            log.events
                .iter()
                .find(|e| e["type"] == "segment.cut" && e["segment_id"] == s.id)
                .expect("cada segmento registra el motivo de su corte")["cut"]
                .as_str()
                .unwrap()
        })
        .collect();
    let forced: Vec<bool> = cuts
        .iter()
        .map(|cut| !matches!(*cut, "natural" | "end"))
        .collect();
    let incidents: Vec<&Value> = log
        .events
        .iter()
        .filter(|e| e["type"] == "incident")
        .collect();
    let failed_transcription: std::collections::HashSet<u32> = incidents
        .iter()
        .filter(|e| e["stage"] == "transcription")
        .map(|e| e["segment_id"].as_u64().unwrap() as u32)
        .collect();
    let confirmed_ids: Vec<usize> = (0..segments.len())
        .filter(|k| !failed_transcription.contains(&segments[*k].id))
        .collect();
    // El texto confirmado de un segmento es la unión, en orden, de las partes
    // que el registro de la sesión anotó para él.
    let confirmed: Vec<String> = confirmed_ids
        .iter()
        .filter_map(|k| {
            let parts: Vec<&str> = log
                .events
                .iter()
                .filter(|e| {
                    e["type"] == "segment.transcribed" && e["segment_id"] == segments[*k].id
                })
                .map(|e| e["text"].as_str().unwrap())
                .collect();
            (!parts.is_empty()).then(|| parts.join(" "))
        })
        .collect();
    assert_eq!(
        confirmed_ids.len(),
        confirmed.len(),
        "cada segmento sin incidencia de transcripción confirma un texto"
    );

    let reference = words(source);
    let segment_texts: Vec<(usize, &String)> =
        confirmed_ids.iter().copied().zip(&confirmed).collect();
    // Palabras, con los números deletreados, de la transcripción sin cortar
    // alrededor del borde con que empieza el segmento `k`.
    let starts: Vec<u64> = segments.iter().map(|s| s.start).collect();
    let uncut = |k: usize| -> Vec<String> {
        words(&transcribe_uncut(starts[k]))
            .iter()
            .flat_map(|w| spell_number(w, language))
            .collect()
    };
    let join = join_stats(
        &reference,
        &segment_texts,
        &forced,
        Some(language),
        language,
        Some(&uncut),
    );
    let raw = join_stats(&reference, &segment_texts, &forced, None, language, None);

    // Tiempos: primer audio y demora desde el fin de cada segmento. De paso
    // se acumulan las muestras dobladas por segmento para el cociente de
    // sincronía.
    let t0 = log.block_sent[0];
    let mut first_audio: BTreeMap<u32, Instant> = BTreeMap::new();
    let mut delivered_samples: BTreeMap<u32, usize> = BTreeMap::new();
    let mut backlog_changes = Vec::new();
    for (at, item) in &log.received {
        match item {
            Received::Audio(block) => {
                first_audio.entry(block.segment_id).or_insert(*at);
                *delivered_samples.entry(block.segment_id).or_default() += block.pcm.len();
            }
            Received::Json(value) if value["type"] == "backlog" => {
                backlog_changes.push((*at, value["pending_segments"].as_u64().unwrap() as u32));
            }
            Received::Json(_) => {}
        }
    }
    let first_audio_s = first_audio
        .values()
        .min()
        .map_or(f64::NAN, |at| at.duration_since(t0).as_secs_f64());
    let delays_s: Vec<f64> = segments
        .iter()
        .filter_map(|s| {
            let at = first_audio.get(&s.id)?;
            let block = ((s.end.max(1) - 1) as usize / BLOCK_SAMPLES).min(log.block_sent.len() - 1);
            Some(
                at.saturating_duration_since(log.block_sent[block])
                    .as_secs_f64(),
            )
        })
        .collect();

    // Sincronía: por segmento con audio, duración doblada (muestras a
    // TTS_RATE) entre la propia (muestras nativas a NATIVE_RATE).
    let sync_ratios: Vec<f64> = segments
        .iter()
        .filter_map(|s| {
            let samples = *delivered_samples.get(&s.id)?;
            if samples == 0 || s.end <= s.start {
                return None;
            }
            let delivered = samples as f64 / f64::from(TTS_RATE);
            let own = (s.end - s.start) as f64 / f64::from(NATIVE_RATE);
            Some(delivered / own)
        })
        .collect();

    // Cola: valor vigente de `pending_segments` en cada segundo del envío.
    let seconds = log.audio_seconds.floor() as usize;
    let backlog: Vec<u32> = (1..=seconds)
        .map(|k| {
            let instant = t0 + Duration::from_secs(k as u64);
            backlog_changes
                .iter()
                .take_while(|(at, _)| *at <= instant)
                .last()
                .map_or(0, |(_, pending)| *pending)
        })
        .collect();
    let as_f64 = |values: &[u32]| values.iter().map(|v| f64::from(*v)).collect::<Vec<_>>();
    let window = QUEUE_WINDOW_SECONDS.min(backlog.len());
    let queue_first = median(&as_f64(&backlog[..window]));
    let queue_last = median(&as_f64(&backlog[backlog.len() - window..]));

    Metrics {
        segments: segments.len(),
        forced_cuts: forced.iter().filter(|f| **f).count(),
        stt_calls: log.stt_inputs.len(),
        stt_audio_s: log.stt_inputs.iter().sum::<usize>() as f64 / 16_000.0,
        incidents: incidents.len(),
        incident_reasons: incidents.iter().fold(BTreeMap::new(), |mut acc, e| {
            *acc.entry(format!("{}:{}", e["stage"], e["reason"]))
                .or_default() += 1;
            acc
        }),
        first_audio_s,
        delays_s,
        sync_ratios,
        backlog,
        queue_first,
        queue_last,
        source_words: reference.len(),
        join,
        raw,
        cpu_mean: if log.cpu.is_empty() {
            f64::NAN
        } else {
            mean(&log.cpu)
        },
        cpu_max: log.cpu.iter().copied().fold(f64::NAN, f64::max),
    }
}

/// Recompone el texto de los segmentos confirmados, con los números escritos
/// en cifras deletreados en `spell` o tal como llegaron con `None`, y devuelve
/// también los bordes de corte forzado en posiciones de palabra. Un borde
/// entre dos textos confirmados es de corte forzado si alguno de los segmentos
/// que separa terminó así, también cuando un segmento intermedio quedó sin
/// texto.
fn recompose(
    segment_texts: &[(usize, &String)],
    forced: &[bool],
    spell: Option<&str>,
) -> (Vec<String>, Vec<(usize, usize)>) {
    let mut hypothesis = Vec::new();
    // (posición de palabra, índice del segmento que empieza en el borde)
    let mut boundaries = Vec::new();
    let mut previous: Option<usize> = None;
    for (k, text) in segment_texts {
        if let Some(prev) = previous {
            if forced[prev..*k].iter().any(|f| *f) {
                boundaries.push((hypothesis.len(), *k));
            }
        }
        for word in words(text) {
            match spell {
                Some(language) => hypothesis.extend(spell_number(&word, language)),
                None => hypothesis.push(word),
            }
        }
        previous = Some(*k);
    }
    (hypothesis, boundaries)
}

/// Errores de la unión del texto recompuesto frente al texto fuente.
///
/// Con `uncut`, que devuelve las palabras de la transcripción sin cortar del
/// audio alrededor del borde con que empieza el segmento indicado, un error
/// junto a un borde solo se atribuye al corte si esa transcripción no lo
/// comete: una omisión o sustitución, si la palabra fuente sale bien en ella;
/// una inserción, si ella no inserta la misma palabra. Así la unión mide lo
/// que pierde el corte y no el error propio del reconocedor, que cambia de
/// lugar con la ventana y cae junto a un borde más a menudo cuanto más bordes
/// hay. Sin `uncut` todo error junto a un borde cuenta.
fn join_stats(
    reference: &[String],
    segment_texts: &[(usize, &String)],
    forced: &[bool],
    spell: Option<&str>,
    language: &str,
    uncut: Option<&dyn Fn(usize) -> Vec<String>>,
) -> JoinStats {
    let (hypothesis, boundaries) = recompose(segment_texts, forced, spell);
    let ops = align(reference, &hypothesis);
    let near = |op: &Op| {
        boundaries
            .iter()
            .find(|(b, _)| distance_to_boundary(op, *b) <= BOUNDARY_REACH)
            .map(|(_, k)| *k)
    };
    let errors = ops.iter().filter(|op| op.kind != OpKind::Match).count();
    let mut stats = JoinStats {
        affected: 0,
        wer: errors as f64 / reference.len() as f64,
        lost_plosives: Vec::new(),
        plosive_boundaries: 0,
        boundary_errors: Vec::new(),
        unattributed_affected: 0,
        unattributed_plosives: Vec::new(),
    };
    let mut uncut_ops: BTreeMap<usize, (Vec<String>, Vec<Op>)> = BTreeMap::new();
    for op in ops.iter().filter(|op| op.kind != OpKind::Match) {
        let Some(k) = near(op) else {
            continue;
        };
        let source_word = op.reference.map(|i| reference[i].as_str()).unwrap_or("-");
        let heard = op.hypothesis.map(|j| hypothesis[j].as_str()).unwrap_or("-");
        let lost_plosive = op.kind == OpKind::Deletion && plosive_initial(source_word, language);
        stats.unattributed_affected += 1;
        if lost_plosive {
            stats.unattributed_plosives.push(source_word.to_string());
        }
        let attributed = match uncut {
            None => true,
            Some(uncut) => {
                let (uncut_words, uncut_alignment) = uncut_ops.entry(k).or_insert_with(|| {
                    let words = uncut(k);
                    let alignment = align(reference, &words);
                    (words, alignment)
                });
                match op.reference {
                    Some(i) => uncut_alignment
                        .iter()
                        .any(|u| u.reference == Some(i) && u.kind == OpKind::Match),
                    None => !uncut_alignment.iter().any(|u| {
                        u.kind == OpKind::Insertion
                            && u.hypothesis.map(|j| uncut_words[j].as_str()) == Some(heard)
                    }),
                }
            }
        };
        stats.boundary_errors.push(format!(
            "{:?} {source_word} -> {heard}{}",
            op.kind,
            if attributed {
                ""
            } else {
                " (también sin cortar)"
            }
        ));
        if attributed {
            stats.affected += 1;
            if lost_plosive {
                stats.lost_plosives.push(source_word.to_string());
            }
        }
    }
    let boundaries: Vec<usize> = boundaries.iter().map(|(b, _)| *b).collect();
    // Un borde cae en una oclusiva si la palabra fuente alineada con la última
    // palabra anterior o la primera posterior, o una omitida justo en él,
    // empieza por oclusiva.
    stats.plosive_boundaries = boundaries
        .iter()
        .filter(|b| {
            ops.iter().any(|op| {
                let at_boundary = match op.hypothesis {
                    Some(p) => p + 1 == **b || p == **b,
                    None => op.gap == **b,
                };
                at_boundary
                    && op
                        .reference
                        .is_some_and(|i| plosive_initial(&reference[i], language))
            })
        })
        .count();
    stats
}

/// Deletrea un número entre 0 y 100 escrito en cifras, tal como lo lee el
/// texto fuente; cualquier otra palabra queda igual. El reconocedor escribe en
/// cifras los números que el texto fuente escribe con letras.
fn spell_number(word: &str, language: &str) -> Vec<String> {
    const ES_UNITS: [&str; 30] = [
        "cero",
        "uno",
        "dos",
        "tres",
        "cuatro",
        "cinco",
        "seis",
        "siete",
        "ocho",
        "nueve",
        "diez",
        "once",
        "doce",
        "trece",
        "catorce",
        "quince",
        "dieciseis",
        "diecisiete",
        "dieciocho",
        "diecinueve",
        "veinte",
        "veintiuno",
        "veintidos",
        "veintitres",
        "veinticuatro",
        "veinticinco",
        "veintiseis",
        "veintisiete",
        "veintiocho",
        "veintinueve",
    ];
    const ES_TENS: [&str; 10] = [
        "",
        "",
        "",
        "treinta",
        "cuarenta",
        "cincuenta",
        "sesenta",
        "setenta",
        "ochenta",
        "noventa",
    ];
    const EN_UNITS: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const EN_TENS: [&str; 10] = [
        "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let Some(n) = word
        .parse::<usize>()
        .ok()
        .filter(|n| *n <= 100 && word.chars().all(|c| c.is_ascii_digit()))
    else {
        return vec![word.to_string()];
    };
    let spelled: Vec<&str> = match (language, n) {
        ("es", 100) => vec!["cien"],
        ("es", n) if n < 30 => vec![ES_UNITS[n]],
        ("es", n) if n % 10 == 0 => vec![ES_TENS[n / 10]],
        ("es", n) => vec![ES_TENS[n / 10], "y", ES_UNITS[n % 10]],
        (_, 100) => vec!["one", "hundred"],
        (_, n) if n < 20 => vec![EN_UNITS[n]],
        (_, n) if n % 10 == 0 => vec![EN_TENS[n / 10]],
        (_, n) => vec![EN_TENS[n / 10], EN_UNITS[n % 10]],
    };
    spelled.into_iter().map(str::to_string).collect()
}

/// Una repetición solo mide la sesión si cada segmento llegó a sintetizarse:
/// con la síntesis fallando la cola queda vacía sin esfuerzo y los criterios se
/// cumplirían sin haber medido nada.
fn assert_valid(m: &Metrics) {
    let synthesis_failures: usize = m
        .incident_reasons
        .iter()
        .filter(|(key, _)| key.starts_with("\"synthesis\""))
        .map(|(_, count)| count)
        .sum();
    assert_eq!(
        synthesis_failures, 0,
        "medición no válida: la síntesis falló en {synthesis_failures} segmentos ({:?})",
        m.incident_reasons
    );
}

fn print_repetition(label: &str, index: usize, m: &Metrics) {
    let (delay_median, delay_p95, delay_max) = if m.delays_s.is_empty() {
        (f64::NAN, f64::NAN, f64::NAN)
    } else {
        (
            median(&m.delays_s),
            percentile(&m.delays_s, 0.95),
            m.delays_s.iter().copied().fold(f64::NAN, f64::max),
        )
    };
    println!(
        "| {label} | {} | {} | {} | {} | {:.2} | {:.2} / {:.2} / {:.2} | {:.1} | {:.1} | {} ({:.2} %) | {} ({:.2} %) | {:.2} % / {:.2} % | {} | {} | {:.0} / {:.0} | {:.3} / {:.3} |",
        index + 1,
        m.segments,
        m.forced_cuts,
        m.incidents,
        m.first_audio_s,
        delay_median,
        delay_p95,
        delay_max,
        m.queue_first,
        m.queue_last,
        m.join.affected,
        m.affected_percent(),
        m.raw.affected,
        m.raw_affected_percent(),
        100.0 * m.join.wer,
        100.0 * m.raw.wer,
        m.join.lost_plosives.len(),
        m.join.plosive_boundaries,
        m.cpu_mean,
        m.cpu_max,
        m.sync_median(),
        m.sync_p95(),
    );
    println!(
        "  reconocedor: {} llamadas, {:.1} s de audio",
        m.stt_calls, m.stt_audio_s
    );
    println!("  backlog por segundo: {:?}", m.backlog);
    if !m.incident_reasons.is_empty() {
        println!("  incidencias por etapa y motivo: {:?}", m.incident_reasons);
    }
    if !m.join.lost_plosives.is_empty() {
        println!(
            "  oclusivas omitidas en un borde: {:?}",
            m.join.lost_plosives
        );
    }
    for error in &m.join.boundary_errors {
        println!("  error junto a un borde: {error}");
    }
    if !m.raw.lost_plosives.is_empty() {
        println!(
            "  oclusivas omitidas en un borde sin deletrear números: {:?}",
            m.raw.lost_plosives
        );
    }
}

const TABLE_HEADER: &str = "| Dirección | Rep. | Segmentos | Cortes forzados | Incidencias | Primer audio (s) | Demora fin→salida mediana / p95 / máx. (s) | Cola primeros 60 s | Cola últimos 60 s | Afectadas | Afectadas sin deletrear números | WER global / sin deletrear | Oclusivas omitidas | Bordes en oclusiva | CPU media / máx. (%) | Sincronía mediana / p95 |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|";

/// Veredicto de la cola sobre las medianas de las repeticiones.
fn queue_verdict(first: f64, last: f64) -> bool {
    if first == 0.0 {
        last == 0.0
    } else {
        last <= first * QUEUE_TOLERANCE
    }
}

/// Veredicto de la unión: mediana de palabras afectadas y ninguna oclusiva
/// omitida en ninguna repetición.
fn join_verdict(results: &[Metrics]) -> (f64, usize, bool) {
    let affected = median(
        &results
            .iter()
            .map(Metrics::affected_percent)
            .collect::<Vec<_>>(),
    );
    let lost: usize = results.iter().map(|m| m.join.lost_plosives.len()).sum();
    println!(
        "  sin atribuir al corte: afectadas mediana {:.2} %, oclusivas omitidas {}",
        median(
            &results
                .iter()
                .map(|m| 100.0 * m.join.unattributed_affected as f64 / m.source_words as f64)
                .collect::<Vec<_>>()
        ),
        results
            .iter()
            .map(|m| m.join.unattributed_plosives.len())
            .sum::<usize>()
    );
    println!(
        "  referencia sin deletrear números: afectadas mediana {:.2} %, oclusivas omitidas {}",
        median(
            &results
                .iter()
                .map(Metrics::raw_affected_percent)
                .collect::<Vec<_>>()
        ),
        results
            .iter()
            .map(|m| m.raw.lost_plosives.len())
            .sum::<usize>()
    );
    (
        affected,
        lost,
        affected <= MAX_AFFECTED_PERCENT && lost == 0,
    )
}

/// Veredicto de sincronía: la mediana de las medianas del cociente no supera
/// 1,0 y la mediana de los p95 no supera 1,10. Sin segmentos con audio no hay
/// veredicto: se cumple solo si la síntesis entregó todo, que `assert_valid`
/// ya exige.
fn sync_verdict(results: &[Metrics]) -> (f64, f64, bool) {
    let median_of_medians = median(&results.iter().map(Metrics::sync_median).collect::<Vec<_>>());
    let median_of_p95 = median(&results.iter().map(Metrics::sync_p95).collect::<Vec<_>>());
    (
        median_of_medians,
        median_of_p95,
        median_of_medians <= MAX_SYNC_MEDIAN && median_of_p95 <= MAX_SYNC_P95,
    )
}

fn print_cpu_baseline(samples: &[f64]) {
    println!(
        "CPU de fondo antes de medir ({} muestras): media {:.1} %, máxima {:.1} %",
        samples.len(),
        mean(samples),
        samples.iter().copied().fold(f64::NAN, f64::max)
    );
}

async fn cpu_baseline() -> Vec<f64> {
    let sampler = CpuSampler::start();
    tokio::time::sleep(Duration::from_secs(11)).await;
    tokio::task::spawn_blocking(move || sampler.stop())
        .await
        .expect("muestreo de CPU")
}

fn corpus() -> BTreeMap<String, Vec<String>> {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/assets/live_session_corpus.json"),
    )
    .expect("corpus de la puerta");
    serde_json::from_str(&text).expect("corpus JSON")
}

/// Puerta de cola y unión con el corpus sintético: `es` con modo `en` y `en`
/// con modo `es`, tres repeticiones por dirección.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
async fn live_session_gate_synthetic_corpus() {
    let rig = rig().await;
    let corpus = corpus();
    let directions = [("es", "en"), ("en", "es")];
    let mut audios = Vec::new();
    for (language, _) in directions {
        let paragraphs = corpus[language].clone();
        let engines = rig.engines.clone();
        let started = Instant::now();
        let audio =
            tokio::task::spawn_blocking(move || synthesize_corpus(&engines, &paragraphs, language))
                .await
                .expect("síntesis del corpus");
        let source = corpus[language].join(" ");
        let source_words = words(&source);
        let plosives = source_words
            .iter()
            .filter(|w| plosive_initial(w, language))
            .count();
        let continuous = compress_pauses(&rig.engines, &audio);
        println!(
            "Corpus {language}: {} palabras, {:.1} % con oclusiva inicial, {:.1} s de audio ({:.1} s en habla continua), sintetizado en {:.0} s",
            source_words.len(),
            100.0 * plosives as f64 / source_words.len() as f64,
            audio.len() as f64 / f64::from(NATIVE_RATE),
            continuous.len() as f64 / f64::from(NATIVE_RATE),
            started.elapsed().as_secs_f64()
        );
        audios.push((language, source.clone(), "original", audio));
        audios.push((language, source, "continua", continuous));
    }

    print_cpu_baseline(&cpu_baseline().await);
    println!("{TABLE_HEADER}");
    let mut verdicts = Vec::new();
    for (language, source, variant, audio) in &audios {
        let language = *language;
        let mode = directions
            .iter()
            .find(|(l, _)| *l == language)
            .map(|(_, m)| *m)
            .unwrap();
        let label = format!("{language}→{mode} {variant}");
        let mut results = Vec::new();
        let uncut = UncutTranscriber::new(&rig.engines, audio);
        for index in 0..REPETITIONS {
            let log = run_repetition(&rig, audio, language, mode).await;
            let metrics = compute(&log, source, language, &|native| uncut.transcribe(native));
            print_repetition(&label, index, &metrics);
            assert_valid(&metrics);
            results.push(metrics);
        }
        let first = median(&results.iter().map(|m| m.queue_first).collect::<Vec<_>>());
        let last = median(&results.iter().map(|m| m.queue_last).collect::<Vec<_>>());
        let queue_ok = queue_verdict(first, last);
        let (affected, lost, join_ok) = join_verdict(&results);
        let (sync_median, sync_p95, sync_ok) = sync_verdict(&results);
        let first_audio: Vec<f64> = results.iter().map(|m| m.first_audio_s).collect();
        println!(
            "{label}: cola mediana primeros 60 s {first:.1}, últimos 60 s {last:.1} → {}; afectadas mediana {affected:.2} %, oclusivas omitidas {lost} → {}; primer audio mediana {:.2} s, máximo {:.2} s; sincronía mediana {sync_median:.3}, p95 {sync_p95:.3} → {}",
            if queue_ok { "CUMPLE" } else { "NO CUMPLE" },
            if join_ok { "CUMPLE" } else { "NO CUMPLE" },
            median(&first_audio),
            first_audio.iter().copied().fold(f64::NAN, f64::max),
            if sync_ok { "CUMPLE" } else { "NO CUMPLE" },
        );
        verdicts.push((label, queue_ok, join_ok, sync_ok));
    }
    let passed = verdicts
        .iter()
        .all(|(_, queue, join, sync)| *queue && *join && *sync);
    println!(
        "Veredicto de la puerta: {}",
        if passed { "CUMPLE" } else { "NO CUMPLE" }
    );
    assert!(passed, "la puerta no se cumple: {verdicts:?}");
}

/// Confirmación de la unión con 1 minuto de voz real leída por el mantenedor:
/// WAV mono a 16 kHz en `AVI_GATE_REAL_AUDIO`, con el texto de
/// `live_session_real_voice_es.txt`, `es` con modo `en`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
async fn live_session_gate_real_voice() {
    let path = std::env::var_os("AVI_GATE_REAL_AUDIO")
        .expect("AVI_GATE_REAL_AUDIO debe apuntar al WAV mono de 16 kHz de la lectura");
    let audio = avi_audio::load_wav_48k_mono_pcm(&path).expect("WAV de la lectura");
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/assets/live_session_real_voice_es.txt"),
    )
    .expect("texto de la lectura");
    let rig = rig().await;
    print_cpu_baseline(&cpu_baseline().await);
    println!("{TABLE_HEADER}");
    let mut results = Vec::new();
    let uncut = UncutTranscriber::new(&rig.engines, &audio);
    for index in 0..REPETITIONS {
        let log = run_repetition(&rig, &audio, "es", "en").await;
        let metrics = compute(&log, &source, "es", &|native| uncut.transcribe(native));
        print_repetition("voz real es→en", index, &metrics);
        assert_valid(&metrics);
        results.push(metrics);
    }
    let (affected, lost, join_ok) = join_verdict(&results);
    println!(
        "Voz real: afectadas mediana {affected:.2} %, oclusivas omitidas {lost} → {}",
        if join_ok { "CUMPLE" } else { "NO CUMPLE" }
    );
    assert!(join_ok, "la unión con voz real no se cumple");
}
