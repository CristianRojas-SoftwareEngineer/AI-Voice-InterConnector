// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Puerta de medición de la sesión en vivo con los motores reales.
//!
//! Cada prueba sintetiza (o carga) habla continua, la envía por
//! `/app/ws/session` en bloques de 20 ms a ritmo de tiempo real y a 48 kHz, y
//! mide la estabilidad de la reproducción, la carga del equipo y las palabras
//! afectadas en los bordes de los cortes forzados. Debe correrse compilada en
//! release, con el equipo limpio: sin optimizar, los tiempos no representan al
//! producto. Todas las pruebas de medición fallan al arrancar si se compilaron sin optimizar.
//!
//! El lector emula un navegador que reproduce en serie: al llegar el primer
//! bloque de un segmento calcula cuándo empezaría a sonar — el mayor entre su
//! llegada y el fin del segmento anterior — y programa el `output.played` para
//! ese instante. Ese mensaje alimenta el control de tempo de la sesión y debe
//! tener la semántica real, no la de la llegada.
//!
//! La estabilidad se juzga por repetición sobre el atraso de la línea de
//! reproducción, `L_i = inicio_i − fin_propio_i`, y cada repetición debe
//! cumplir todo:
//!
//! - **Δ atraso:** la media de `L_i` en el último minuto menos la del
//!   segundo (por el fin propio de cada segmento) es ≤ 3 s. El primer minuto
//!   se excluye porque ahí la cola se está cebando desde vacía: con
//!   segmentos de varios segundos, esa rampa inicial sola supera la cota
//!   aunque la cola luego se mantenga constante, como se comprobó al medir
//!   el atraso por minuto en sesiones con segmentos largos. Una cola que
//!   deriva de verdad sigue creciendo medido desde el segundo minuto.
//! - **Ocupación:** la suma de lo entregado entre la duración de la entrada es
//!   ≤ 0,95. Cerca de 1 la línea de salida no tiene margen y el atraso crece
//!   en sesiones largas.
//! - **p95 del atraso:** el percentil 95 de `L_i` es ≤ 11 s.
//! - **Unión:** como máximo un 2 % de palabras afectadas y ninguna palabra con
//!   oclusiva inicial omitida junto a un corte forzado. Un error junto a un
//!   borde solo cuenta si la transcripción sin cortar de ±4 s tampoco lo
//!   comete: si el reconocedor falla también sin cortar, el error es suyo y no
//!   del corte; si el propio reconocedor sin cortar falla, la prueba se
//!   detiene con su error.
//!
//! Cada repetición informa además, solo como diagnóstico, la latencia
//! dicha→oída de cada segmento con la misma reproducción en serie: la de su
//! primera palabra (`inicio_i` menos el envío de su inicio propio) y la de la
//! última (`inicio_i + entregado_i` menos el envío de su fin propio), y la
//! carga del reconocedor: el audio que recibió y el tiempo que ocupó, por
//! segundo de entrada. Al cerrar cada configuración se imprime la media de
//! las tres repeticiones de esas cifras y de la latencia dicha→oída.
//!
//! Un caso aparte alterna frases cortas con silencios largos: el silencio entre
//! intervenciones no puede hacer que el reconocedor omita una frase.
//!
//! El texto confirmado de cada segmento se lee de `segment.transcribed` en el
//! registro de la sesión, y el motivo de cada corte de `segment.cut`. Cualquier
//! incidencia en una repetición invalida su medición: un segmento omitido no
//! puede aprobar la estabilidad en silencio.
//!
//! Tres casos miden la limpieza de ruido de la entrada. El texto y los cortes, y
//! los errores con ruido de fondo, no dependen del reloj y se miden a máxima
//! velocidad; el atraso que añade, a ritmo real. Lo que se compara con no limpiar
//! usa el mismo audio y el mismo binario.
//!
//! El audio sintetizado o grabado vive solo en memoria y en un directorio
//! temporal que se borra al terminar: la voz `default` es la voz clonada del
//! mantenedor y nada de ese audio se versiona. Los casos de la limpieza lo
//! reutilizan entre ejecuciones desde `AVI_GATE_DIR`, una carpeta de fuera del
//! repositorio.
//!
//! Comando (con `ORT_DYLIB_PATH`, `QWEN3_TTS_BIN` y `ffmpeg-bundle` en `PATH`):
//! `cargo test --release --locked -p avi-daemon --features native-stt,native-translation --test live_session_gate -- --ignored --exact live_session_gate_synthetic_corpus --nocapture`

#![cfg(all(feature = "native-stt", feature = "native-translation"))]

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use avi_core::engine::{InputLanguage, PassthroughDenoise, SttEngine, TranslationEngine};
use avi_core::{
    normalize_text, DenoiseModel, NoiseCleaner, SpeechSynthesizer, SynthesisRequest, SynthesisStep,
    VoiceSelection,
};
use avi_daemon::DaemonState;
use avi_session::events::{AudioIn, AudioOut, OutputMode, ServerMessage};
use avi_session::live::{LiveSession, SessionConfig, SessionSink};
use avi_session::pipeline::SessionEngines;
use avi_store::{
    SessionId, SessionMeta, SessionStatus, SessionStore, SpeechStore, VoiceName, VoiceStore,
};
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
/// Máximo de palabras afectadas, en porcentaje de las palabras del texto fuente.
const MAX_AFFECTED_PERCENT: f64 = 2.0;
/// Δ atraso máximo entre el segundo y el último minuto, en segundos. Con
/// los casos medidos (HEAD en release, el corpus derivante y la simulación
/// del lazo de tempo) 3 s separa lo que deriva de lo que es estable con
/// margen frente al ruido entre corridas (±0,5–1 s en el p95). El primer
/// minuto no cuenta: ahí la cola se ceba desde vacía y su media baja mete
/// la rampa inicial en la diferencia aunque luego no haya deriva.
const MAX_LAG_RISE_SECS: f64 = 3.0;
/// Ocupación de reproducción máxima: Σ entregado / duración de la entrada.
/// 0,95 deja un mínimo de margen para absorber la variabilidad por frase sin
/// que la línea de salida quede al límite, como en el en→es medido (0,974).
const MAX_PLAYBACK_OCCUPANCY: f64 = 0.95;
/// Percentil 95 máximo del atraso de reproducción, en segundos.
const MAX_LAG_P95_SECS: f64 = 11.0;
/// Velocidad en el tope del control de tempo, para la proporción de frases que
/// lo alcanzan en el diagnóstico: la misma cota que aplica el producto.
const TEMPO_CAP_RATE: f64 = avi_session::tempo::MAX_RATE as f64;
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
    /// Una entrada por llamada al reconocedor: muestras a 16 kHz que
    /// recibió y tiempo que ocupó la llamada.
    stt_calls: Mutex<Vec<(usize, Duration)>>,
}

impl Recorder {
    fn take(&self) -> Vec<(usize, Duration)> {
        std::mem::take(&mut *self.stt_calls.lock().unwrap())
    }
}

struct RecordingStt {
    inner: Arc<dyn SttEngine>,
    recorder: Arc<Recorder>,
}

impl SttEngine for RecordingStt {
    fn transcribe(
        &self,
        audio_pcm: &[i16],
        language: InputLanguage,
    ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
        let started = Instant::now();
        let result = self.inner.transcribe(audio_pcm, language);
        self.recorder
            .stt_calls
            .lock()
            .unwrap()
            .push((audio_pcm.len(), started.elapsed()));
        result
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
    cleaning: Arc<SwitchableCleaning>,
}

/// Limpieza de producción que se puede apagar, para comparar con y sin ella el
/// mismo audio en el mismo binario.
struct SwitchableCleaning {
    model: denoise::models::DpdfModel,
    enabled: AtomicBool,
}

impl DenoiseModel for SwitchableCleaning {
    fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>> {
        if self.enabled.load(Ordering::SeqCst) {
            self.model.cleaner()
        } else {
            PassthroughDenoise.cleaner()
        }
    }
}

/// Lo que comparten los dos montajes: motores, limpieza y detector.
struct States {
    scratch: tempfile::TempDir,
    engines: Arc<DaemonState>,
    state: DaemonState,
    cleaning: Arc<SwitchableCleaning>,
}

fn silero(engines: &DaemonState) -> avi_stt::SileroVadModel {
    let path = engines
        .model_store
        .model_dir(avi_shared::paths::SILERO_VAD_MODEL)
        .join(avi_shared::paths::SILERO_VAD_MODEL_FILE);
    avi_stt::SileroVadModel::new(path).expect("modelo de Silero")
}

fn build_states(recorder: Arc<Recorder>) -> States {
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
    let vad = silero(&engines);
    let cleaning = Arc::new(SwitchableCleaning {
        model: denoise::models::resolve_model().expect("modelo de limpieza"),
        enabled: AtomicBool::new(true),
    });

    let plain = engines.session_engines();
    let session_engines = SessionEngines {
        stt: Arc::new(RecordingStt {
            inner: plain.stt,
            recorder,
        }),
        vad: plain.vad.clone(),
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
    .with_session_doubles(session_engines, cleaning.clone(), Arc::new(vad));
    States {
        scratch,
        engines,
        state,
        cleaning,
    }
}

async fn rig() -> Rig {
    let recorder = Arc::new(Recorder::default());
    let States {
        scratch,
        engines,
        state,
        cleaning,
    } = {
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
        cleaning,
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
    language: InputLanguage,
}

impl UncutTranscriber {
    fn new(engines: &Arc<DaemonState>, audio48: &[i16], language: &str) -> Self {
        let samples: Vec<f32> = audio48.iter().map(|s| f32::from(*s) / 32768.0).collect();
        let audio16 = avi_audio::resample_antialias(&samples, NATIVE_RATE, 16_000)
            .expect("remuestreo a 16 kHz")
            .iter()
            .map(|s| (s * 32768.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect();
        Self {
            stt: engines.session_engines().stt,
            audio16,
            language: InputLanguage::from_code(language).expect("idioma del audio"),
        }
    }

    /// Texto de ±4 s alrededor de la muestra nativa `native`. Un fallo del
    /// reconocedor detiene la prueba con su error: atribuir con un texto
    /// vacío inventado sesgaría la unión.
    fn transcribe(&self, native: u64) -> String {
        let center = (native / u64::from(NATIVE_RATE / 16_000)) as usize;
        let from = center.saturating_sub(UNCUT_REACH_SAMPLES_16K);
        let to = (center + UNCUT_REACH_SAMPLES_16K).min(self.audio16.len());
        self.stt
            .transcribe(&self.audio16[from..to], self.language)
            .map(|outcome| outcome.text)
            .expect("el reconocedor sin cortar debe transcribir para atribuir la unión")
    }
}

/// Pausa máxima de la variante de habla continua: quien encadena las frases sin
/// las pausas de 300 ms que cierran un segmento.
const CONTINUOUS_PAUSE_MS: usize = 150;

/// Variante de habla continua del corpus: cada racha de no-voz de Silero más
/// larga que `CONTINUOUS_PAUSE_MS` se acorta a ese largo, quitando su centro y
/// conservando mitades iguales en los extremos. El habla no se toca.
fn compress_pauses(engines: &DaemonState, pcm48: &[i16]) -> Vec<i16> {
    let mut detector = avi_core::VadModel::detector(&silero(engines)).expect("detector de Silero");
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

/// Lo que llega del servidor, con el instante de llegada. Solo el audio se
/// usa: las magnitudes se calculan del audio y del registro de la sesión.
enum Received {
    Audio(AudioOut),
}

/// Registro bruto de una repetición.
struct RepetitionLog {
    /// Muestras que la sesión guardó en `original.pcm`.
    kept_samples: u64,
    /// Instante de envío de cada bloque de audio.
    block_sent: Vec<Instant>,
    received: Vec<(Instant, Received)>,
    events: Vec<Value>,
    stt_calls: Vec<(usize, Duration)>,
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

    // Origen del reloj emulado, definido antes de lanzar el lector: es el
    // instante del primer bloque que enviará el escritor, y el lector lo
    // comparte para programar cada `output.played` en su inicio de
    // reproducción.
    let t0 = Instant::now();

    // Lector: anota todo y emula la reproducción en serie de un navegador.
    // Al llegar el primer bloque de un segmento calcula su inicio (`max` entre
    // la llegada y el fin del anterior, ya completo porque la síntesis es en
    // serie) y lanza una tarea que envía `output.played` en ese instante, con
    // la muestra calculada desde el reloj emulado y nunca desde el contador
    // de enviadas — un retardo del escritor no debe fechar el mensaje.
    let reader = {
        let sink = sink.clone();
        let total_samples = audio.len() as u64;
        tokio::spawn(async move {
            let mut received = Vec::new();
            let mut played = std::collections::HashSet::new();
            let mut delivered_by_segment: BTreeMap<u32, usize> = BTreeMap::new();
            let mut previous_start: f64 = 0.0;
            let mut previous_delivered_secs: f64;
            while let Some(message) = stream.next().await {
                let at = Instant::now();
                match message {
                    Ok(Message::Text(_)) => {}
                    // Los mensajes JSON solo confirman el canal: el audio y
                    // el registro de la sesión llevan las magnitudes.
                    Ok(Message::Binary(bytes)) => {
                        let block = AudioOut::decode(&bytes).expect("bloque audio.out");
                        if played.insert(block.segment_id) {
                            let arrival_s = at.duration_since(t0).as_secs_f64();
                            // El segmento anterior con audio ya está completo
                            // (la síntesis es en serie): su duración entregada
                            // es la acumulada hasta ahora, la del mayor
                            // identificador menor que el actual, y entra en el
                            // cálculo del inicio ANTES de usarla.
                            previous_delivered_secs =
                                previous_delivered_secs_of(&delivered_by_segment, block.segment_id);
                            let start_s = arrival_s.max(previous_start + previous_delivered_secs);
                            let segment_id = block.segment_id;
                            let played_at = t0 + Duration::from_secs_f64(start_s);
                            let sink = sink.clone();
                            tokio::spawn(async move {
                                tokio::time::sleep_until(tokio::time::Instant::from_std(played_at))
                                    .await;
                                let sample = emulated_sample(start_s, total_samples);
                                let played_msg = json!({
                                    "type": "output.played",
                                    "segment_id": segment_id,
                                    "input_sample": sample,
                                });
                                sink.lock()
                                    .await
                                    .send(Message::Text(played_msg.to_string()))
                                    .await
                                    .ok();
                            });
                            previous_start = start_s;
                        }
                        *delivered_by_segment.entry(block.segment_id).or_default() +=
                            block.pcm.len();
                        received.push((at, Received::Audio(block)));
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            received
        })
    };

    let t0 = tokio::time::Instant::from_std(t0);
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
    let stt_calls = rig.recorder.take();
    let original = rig.state.session_store().original_path(&session_id);
    let kept_samples = std::fs::metadata(original).expect("audio guardado").len() / 2;
    RepetitionLog {
        kept_samples,
        block_sent,
        received,
        events,
        stt_calls,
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

/// Duración entregada (s) del último segmento con audio anterior al
/// indicado: al llegar el primer bloque de un segmento, el anterior ya se
/// entregó entero (la síntesis es en serie), así que su acumulada es la del
/// mayor identificador menor.
fn previous_delivered_secs_of(delivered_by_segment: &BTreeMap<u32, usize>, segment_id: u32) -> f64 {
    delivered_by_segment
        .range(..segment_id)
        .next_back()
        .map_or(0.0, |(_, samples)| *samples as f64 / f64::from(TTS_RATE))
}

/// Muestra de entrada que corresponde a un inicio de reproducción emulado:
/// el tiempo emulado por la frecuencia nativa, acotado por el total enviado.
fn emulated_sample(start_secs: f64, total_samples: u64) -> u64 {
    ((start_secs * f64::from(NATIVE_RATE)) as u64).min(total_samples)
}

/// Estilo del veredicto de un criterio.
fn verdict(ok: bool) -> &'static str {
    if ok {
        "CUMPLE"
    } else {
        "NO CUMPLE"
    }
}

/// Mediana y percentil 95 de una serie, o `(NaN, NaN)` si está vacía.
fn median_p95(values: &[f64]) -> (f64, f64) {
    if values.is_empty() {
        (f64::NAN, f64::NAN)
    } else {
        (median(values), percentile(values, 0.95))
    }
}

/// Magnitudes de estabilidad de una repetición, calculadas sobre la
/// reproducción en serie.
#[derive(Debug, Clone, PartialEq)]
struct Stability {
    /// Atraso por segmento con audio, en segundos, en orden de segmento.
    lags_secs: Vec<f64>,
    /// Identificador de cada segmento con audio, en el mismo orden.
    segment_ids: Vec<u32>,
    /// Duración entregada de cada segmento con audio, en el mismo orden.
    delivered_per_segment: Vec<f64>,
    /// Fin propio de cada segmento, en segundos desde el primer bloque.
    own_end_secs: Vec<f64>,
    /// Δ atraso: media del último minuto menos la del segundo.
    lag_rise_secs: f64,
    /// Media del atraso por minuto de fin propio, en orden: el diagnóstico
    /// que separa una cola que deriva de una que se estabiliza alta.
    lag_by_minute_secs: Vec<f64>,
    /// Ocupación de la reproducción: Σ entregado / duración de la entrada.
    occupancy: f64,
    /// Percentil 95 del atraso.
    lag_p95_secs: f64,
    /// Latencia dicha→oída por segmento con audio, en segundos, solo como
    /// diagnóstico: la de su primera palabra (inicio de su reproducción menos
    /// el envío de su inicio propio) y la de la última (fin de su
    /// reproducción menos el envío de su fin propio).
    first_word_latency_secs: Vec<f64>,
    last_word_latency_secs: Vec<f64>,
}

impl Stability {
    /// Límites que no se cumplen, cada uno con su valor. Una magnitud que no se
    /// pudo calcular tampoco cumple el suyo.
    fn breaches(&self) -> Vec<String> {
        [
            (
                "aumento del atraso (s)",
                self.lag_rise_secs,
                MAX_LAG_RISE_SECS,
            ),
            ("ocupación", self.occupancy, MAX_PLAYBACK_OCCUPANCY),
            ("p95 del atraso (s)", self.lag_p95_secs, MAX_LAG_P95_SECS),
        ]
        .into_iter()
        .filter(|(_, value, limit)| value.is_nan() || value > limit)
        .map(|(name, value, limit)| format!("{name} {value:.3}, con límite {limit}"))
        .collect()
    }
}

/// Calcula las magnitudes de estabilidad con la recursión de la reproducción
/// en serie sobre los segmentos con audio, en orden de `segment_id`.
/// `fin_propio` es el instante de envío del bloque que contiene el fin del
/// segmento, relativo a `t0`. Las ventanas del Δ son el segundo minuto y
/// los últimos 60 s por ese fin (el primero se excluye: ahí la cola se ceba
/// desde vacía), con al menos 3 segmentos por ventana.
fn stability_magnitudes(
    segments: &[Segment],
    first_audio: &BTreeMap<u32, Instant>,
    delivered_samples: &BTreeMap<u32, usize>,
    block_sent: &[Instant],
    t0: Instant,
    audio_seconds: f64,
) -> Stability {
    let mut lags_secs = Vec::new();
    let mut segment_ids = Vec::new();
    let mut delivered_per_segment = Vec::new();
    let mut own_end_secs = Vec::new();
    let mut first_word_latency_secs = Vec::new();
    let mut last_word_latency_secs = Vec::new();
    let mut previous_start = 0.0_f64;
    let mut previous_delivered_secs = 0.0_f64;
    let mut delivered_total_secs = 0.0_f64;
    for segment in segments {
        let (Some(first), Some(samples)) = (
            first_audio.get(&segment.id),
            delivered_samples.get(&segment.id),
        ) else {
            continue;
        };
        if *samples == 0 {
            continue;
        }
        let delivered_secs = *samples as f64 / f64::from(TTS_RATE);
        let arrival_s = first.duration_since(t0).as_secs_f64();
        let start_s = arrival_s.max(previous_start + previous_delivered_secs);
        let block = ((segment.end.max(1) - 1) as usize / BLOCK_SAMPLES).min(block_sent.len() - 1);
        let own_end_s = block_sent[block].duration_since(t0).as_secs_f64();
        let start_block = (segment.start as usize / BLOCK_SAMPLES).min(block_sent.len() - 1);
        let own_start_s = block_sent[start_block].duration_since(t0).as_secs_f64();
        lags_secs.push(start_s - own_end_s);
        segment_ids.push(segment.id);
        delivered_per_segment.push(delivered_secs);
        own_end_secs.push(own_end_s);
        first_word_latency_secs.push(start_s - own_start_s);
        last_word_latency_secs.push(start_s + delivered_secs - own_end_s);
        delivered_total_secs += delivered_secs;
        previous_start = start_s;
        previous_delivered_secs = delivered_secs;
    }
    let second_window: Vec<f64> = lags_secs
        .iter()
        .zip(&own_end_secs)
        .filter(|(_, end)| **end >= 60.0 && **end < 120.0)
        .map(|(lag, _)| *lag)
        .collect();
    let last_window: Vec<f64> = lags_secs
        .iter()
        .zip(&own_end_secs)
        .filter(|(_, end)| **end > audio_seconds - 60.0)
        .map(|(lag, _)| *lag)
        .collect();
    // Sin segmentos en alguna ventana (una lectura breve de ~60 s no tiene
    // segundo minuto) el Δ es NaN: la media de una ventana vacía lo
    // propaga y `stability_ok` lo juzga incumplido, nunca aprobado. La
    // puerta de voz real descarta estas magnitudes y juzga solo la unión.
    let minute_count = (audio_seconds / 60.0).ceil() as usize;
    let lag_by_minute_secs: Vec<f64> = (0..minute_count)
        .map(|minute| {
            let from = minute as f64 * 60.0;
            let in_minute: Vec<f64> = lags_secs
                .iter()
                .zip(&own_end_secs)
                .filter(|(_, end)| **end >= from && **end < from + 60.0)
                .map(|(lag, _)| *lag)
                .collect();
            if in_minute.is_empty() {
                f64::NAN
            } else {
                mean(&in_minute)
            }
        })
        .collect();
    Stability {
        lag_rise_secs: mean(&last_window) - mean(&second_window),
        lag_by_minute_secs,
        occupancy: delivered_total_secs / audio_seconds,
        lag_p95_secs: percentile(&lags_secs, 0.95),
        lags_secs,
        segment_ids,
        delivered_per_segment,
        own_end_secs,
        first_word_latency_secs,
        last_word_latency_secs,
    }
}

/// Diagnóstico por etapa de una repetición, desde `session_ms` del registro:
/// cuánto tarda cada tramo y cuánto espera la reproducción, las decisiones
/// por resultado y la velocidad elegida.
#[derive(Debug, Clone, PartialEq)]
struct StageDiagnostics {
    /// Cierre → `segment.transcribed`: espera hasta que el hilo de
    /// confirmación entrega el texto ya conservado por el segmentador.
    /// No mide reconocimiento (ese ya ocurrió pieza a pieza antes del
    /// cierre): es la espera en la cola del recorrido.
    close_to_transcribed_ms: Vec<f64>,
    /// → `segment.translated`.
    transcribed_to_translated_ms: Vec<f64>,
    /// → primer audio (`output.started`).
    translated_to_first_audio_ms: Vec<f64>,
    /// Espera de reproducción: `L_i` en milisegundos.
    playback_wait_ms: Vec<f64>,
    /// Decisiones por resultado: (conteo, segundos de audio del tramo,
    /// cuyas muestras viajan a la frecuencia nativa en el registro).
    decisions: BTreeMap<String, (usize, f64)>,
    /// Velocidad media elegida y proporción en el tope.
    tempo_mean_rate: f64,
    tempo_cap_fraction: f64,
    tempo_count: usize,
    /// (segmento, rate, duración propia, atraso proyectado) de cada evento
    /// `segment.tempo`, en orden de registro.
    tempo_rows: Vec<(u32, f64, f64, f64)>,
}

fn stage_diagnostics(
    events: &[Value],
    lags_secs: &[f64],
    segment_ids_with_audio: &[u32],
) -> StageDiagnostics {
    let ms_of = |event: &Value| event["session_ms"].as_f64().unwrap_or(f64::NAN);
    let find = |segment_id: u32, kind: &str| {
        events
            .iter()
            .find(|e| e["type"] == kind && e["segment_id"].as_u64() == Some(u64::from(segment_id)))
    };
    let mut close_to_transcribed_ms = Vec::new();
    let mut transcribed_to_translated_ms = Vec::new();
    let mut translated_to_first_audio_ms = Vec::new();
    for &segment_id in segment_ids_with_audio {
        let Some(closed) = find(segment_id, "segment.closed") else {
            continue;
        };
        let Some(transcribed) = find(segment_id, "segment.transcribed") else {
            continue;
        };
        close_to_transcribed_ms.push(ms_of(transcribed) - ms_of(closed));
        if let Some(translated) = find(segment_id, "segment.translated") {
            transcribed_to_translated_ms.push(ms_of(translated) - ms_of(transcribed));
            if let Some(started) = find(segment_id, "output.started") {
                translated_to_first_audio_ms.push(ms_of(started) - ms_of(translated));
            }
        }
    }
    let playback_wait_ms = lags_secs.iter().map(|lag| lag * 1_000.0).collect();
    let mut decisions: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    for event in events.iter().filter(|e| e["type"] == "segment.decision") {
        let outcome = event["outcome"].as_str().unwrap_or("?").to_string();
        let audio_s = (event["to_sample"].as_f64().unwrap_or(0.0)
            - event["from_sample"].as_f64().unwrap_or(0.0))
            / f64::from(NATIVE_RATE);
        let entry = decisions.entry(outcome).or_default();
        entry.0 += 1;
        entry.1 += audio_s;
    }
    let tempo_rows: Vec<(u32, f64, f64, f64)> = events
        .iter()
        .filter(|e| e["type"] == "segment.tempo")
        .map(|e| {
            (
                e["segment_id"].as_u64().unwrap_or(0) as u32,
                e["rate"].as_f64().unwrap_or(f64::NAN),
                e["original_secs"].as_f64().unwrap_or(f64::NAN),
                e["projected_lag_secs"].as_f64().unwrap_or(f64::NAN),
            )
        })
        .collect();
    let rates: Vec<f64> = tempo_rows.iter().map(|row| row.1).collect();
    let tempo_count = rates.len();
    let tempo_mean_rate = if rates.is_empty() {
        f64::NAN
    } else {
        mean(&rates)
    };
    let tempo_cap_fraction = if rates.is_empty() {
        f64::NAN
    } else {
        rates.iter().filter(|r| **r >= TEMPO_CAP_RATE).count() as f64 / rates.len() as f64
    };
    StageDiagnostics {
        close_to_transcribed_ms,
        transcribed_to_translated_ms,
        translated_to_first_audio_ms,
        playback_wait_ms,
        decisions,
        tempo_mean_rate,
        tempo_cap_fraction,
        tempo_count,
        tempo_rows,
    }
}

/// Resultado de una repetición.
struct Metrics {
    segments: usize,
    forced_cuts: usize,
    /// Llamadas al reconocedor y audio que recibió, en segundos a 16 kHz.
    stt_calls: usize,
    stt_audio_s: f64,
    /// Tiempo total ocupado por las llamadas, en segundos, y ambas
    /// magnitudes por segundo de entrada: el informe de carga de la
    /// repetición, sin veredicto.
    stt_time_s: f64,
    stt_audio_per_s: f64,
    stt_time_per_s: f64,
    incidents: usize,
    /// Incidencias por etapa y motivo.
    incident_reasons: BTreeMap<String, usize>,
    /// Detalle de cada incidencia (segmento, etapa, motivo, mensaje y
    /// detalle si lo hay): se imprime siempre, para poder diagnosticar un
    /// fallo irreproducible sin perder su causa.
    incident_details: Vec<String>,
    first_audio_s: f64,
    /// Magnitudes de estabilidad de la reproducción en serie; `None` solo en
    /// la puerta de voz real, que juzga únicamente la unión.
    stability: Option<Stability>,
    /// Diagnóstico por etapa desde `session_ms`.
    stages: StageDiagnostics,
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

    /// La repetición cumple la estabilidad: cada magnitud bajo su cota. Sin
    /// magnitudes calculadas no hay estabilidad que juzgar.
    fn stability_ok(&self) -> bool {
        self.stability
            .as_ref()
            .is_some_and(|stability| stability.breaches().is_empty())
    }

    /// La repetición cumple la unión: afectadas y oclusivas bajo su criterio.
    fn join_ok(&self) -> bool {
        self.affected_percent() <= MAX_AFFECTED_PERCENT && self.join.lost_plosives.is_empty()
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
    let TextReport {
        segments,
        forced,
        incidents,
        source_words,
        join,
        raw,
    } = text_report(&log.events, source, language, transcribe_uncut);

    // Tiempos: primer audio por segmento y muestras entregadas, para las
    // magnitudes de estabilidad de la reproducción en serie.
    let t0 = log.block_sent[0];
    let mut first_audio: BTreeMap<u32, Instant> = BTreeMap::new();
    let mut delivered_samples: BTreeMap<u32, usize> = BTreeMap::new();
    for (at, item) in &log.received {
        let Received::Audio(block) = item;
        first_audio.entry(block.segment_id).or_insert(*at);
        *delivered_samples.entry(block.segment_id).or_default() += block.pcm.len();
    }
    let first_audio_s = first_audio
        .values()
        .min()
        .map_or(f64::NAN, |at| at.duration_since(t0).as_secs_f64());
    let stability = stability_magnitudes(
        &segments,
        &first_audio,
        &delivered_samples,
        &log.block_sent,
        t0,
        log.audio_seconds,
    );
    let segment_ids_with_audio: Vec<u32> = segments
        .iter()
        .filter(|s| {
            delivered_samples
                .get(&s.id)
                .is_some_and(|samples| *samples > 0)
        })
        .map(|s| s.id)
        .collect();
    let stages = stage_diagnostics(&log.events, &stability.lags_secs, &segment_ids_with_audio);

    let stt_audio_s = log
        .stt_calls
        .iter()
        .map(|(samples, _)| *samples)
        .sum::<usize>() as f64
        / 16_000.0;
    let stt_time_s: f64 = log
        .stt_calls
        .iter()
        .map(|(_, elapsed)| elapsed.as_secs_f64())
        .sum();
    Metrics {
        segments: segments.len(),
        forced_cuts: forced.iter().filter(|f| **f).count(),
        stt_calls: log.stt_calls.len(),
        stt_audio_s,
        stt_time_s,
        stt_audio_per_s: stt_audio_s / log.audio_seconds,
        stt_time_per_s: stt_time_s / log.audio_seconds,
        incidents: incidents.len(),
        incident_reasons: incidents.iter().fold(BTreeMap::new(), |mut acc, e| {
            *acc.entry(format!("{}:{}", e["stage"], e["reason"]))
                .or_default() += 1;
            acc
        }),
        incident_details: incidents
            .iter()
            .map(|e| {
                let detail = e["detail"]
                    .as_str()
                    .filter(|d| !d.is_empty())
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default();
                format!(
                    "segmento {} {}/{}: {}{}",
                    e["segment_id"],
                    e["stage"],
                    e["reason"],
                    e["message"].as_str().unwrap_or(""),
                    detail
                )
            })
            .collect(),
        first_audio_s,
        stability: Some(stability),
        stages,
        source_words,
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

/// Lo que se mide del texto de una sesión, sin depender de sus tiempos.
struct TextReport<'a> {
    segments: Vec<Segment>,
    /// Si cada segmento terminó en un corte forzado.
    forced: Vec<bool>,
    incidents: Vec<&'a Value>,
    source_words: usize,
    /// Unión con los números deletreados, y sin deletrearlos.
    join: JoinStats,
    raw: JoinStats,
}

/// Compara con el texto fuente lo que el registro de una sesión confirmó.
fn text_report<'a>(
    events: &'a [Value],
    source: &str,
    language: &str,
    transcribe_uncut: &dyn Fn(u64) -> String,
) -> TextReport<'a> {
    let segments: Vec<Segment> = events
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
            events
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
    let incidents: Vec<&Value> = events.iter().filter(|e| e["type"] == "incident").collect();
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
            let parts: Vec<&str> = events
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
    TextReport {
        segments,
        forced,
        incidents,
        source_words: reference.len(),
        join,
        raw,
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

/// Una repetición solo mide la sesión si no hubo ninguna incidencia: un
/// segmento omitido por cualquier etapa dejaría la reproducción liviana sin
/// esfuerzo y los criterios se cumplirían sin haber medido nada.
fn assert_valid(m: &Metrics) {
    assert_eq!(
        m.incidents,
        0,
        "medición no válida: {} incidencias ({:?}): {}",
        m.incidents,
        m.incident_reasons,
        m.incident_details.join(" | ")
    );
}

/// La puerta solo mide tiempos con la compilación optimizada: sin optimizar,
/// la CPU de la puerta no representa al producto. Falla al arrancar.
#[allow(clippy::assertions_on_constants)]
fn assert_release_build() {
    assert!(
        !cfg!(debug_assertions),
        "esta puerta debe correr compilada en release (--release): sin optimizar los tiempos no representan al producto"
    );
}

fn print_repetition(label: &str, index: usize, m: &Metrics) {
    let (lag_rise, occupancy, lag_p95) = match &m.stability {
        Some(stability) => (
            stability.lag_rise_secs,
            stability.occupancy,
            stability.lag_p95_secs,
        ),
        None => (f64::NAN, f64::NAN, f64::NAN),
    };
    println!(
        "| {label} | {} | {} | {} | {} | {:.2} | {:.2} | {:.3} | {:.2} | {} ({:.2} %) | {} ({:.2} %) | {:.2} % / {:.2} % | {} | {} | {:.0} / {:.0} | {} | {} |",
        index + 1,
        m.segments,
        m.forced_cuts,
        m.incidents,
        m.first_audio_s,
        lag_rise,
        occupancy,
        lag_p95,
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
        verdict(m.stability_ok()),
        verdict(m.join_ok()),
    );
    println!(
        "  reconocedor: {} llamadas, {:.1} s de audio, {:.1} s de tiempo ({:.2} s de audio por s de entrada, {:.2} s de reconocedor por s de entrada)",
        m.stt_calls, m.stt_audio_s, m.stt_time_s, m.stt_audio_per_s, m.stt_time_per_s
    );
    // Diagnóstico por etapa, sin criterio: dónde nace el atraso si lo hay.
    let (close_t, close_p) = median_p95(&m.stages.close_to_transcribed_ms);
    let (trans_t, trans_p) = median_p95(&m.stages.transcribed_to_translated_ms);
    let (first_t, first_p) = median_p95(&m.stages.translated_to_first_audio_ms);
    let (wait_t, wait_p) = median_p95(&m.stages.playback_wait_ms);
    println!(
        "  etapas (ms, mediana/p95): cierre→transcrito {:.0}/{:.0} · transcrito→traducido {:.0}/{:.0} · traducido→primer audio {:.0}/{:.0} · espera de reproducción {:.0}/{:.0}",
        close_t, close_p, trans_t, trans_p, first_t, first_p, wait_t, wait_p
    );
    if let Some(stability) = &m.stability {
        let by_minute: Vec<String> = stability
            .lag_by_minute_secs
            .iter()
            .map(|lag| format!("{lag:.2}"))
            .collect();
        println!("  atraso por minuto (s): [{}]", by_minute.join(", "));
        let by_segment: Vec<String> = stability
            .lags_secs
            .iter()
            .map(|lag| format!("{lag:.2}"))
            .collect();
        println!("  atraso por segmento (s): [{}]", by_segment.join(", "));
        let tempo_by_id: BTreeMap<u32, (f64, f64, f64)> = m
            .stages
            .tempo_rows
            .iter()
            .map(|row| (row.0, (row.1, row.2, row.3)))
            .collect();
        for (index, id) in stability.segment_ids.iter().enumerate() {
            if let Some((rate, own, projected)) = tempo_by_id.get(id) {
                println!(
                    "  segmento {id}: propio {own:.2} entregada {:.2} rate {rate:.3} proyectado {projected:.2} atraso {:.2}",
                    stability.delivered_per_segment[index], stability.lags_secs[index]
                );
            }
        }
    }
    // Lo que vive quien escucha, sin criterio: cuánto tarda en oírse doblada
    // la primera y la última palabra de cada segmento.
    if let Some(stability) = &m.stability {
        let (first_m, first_p) = median_p95(&stability.first_word_latency_secs);
        let (last_m, last_p) = median_p95(&stability.last_word_latency_secs);
        println!(
            "  latencia dicha→oída (s, mediana/p95): primera palabra {first_m:.2}/{first_p:.2} · última palabra {last_m:.2}/{last_p:.2}"
        );
    }
    for (outcome, (count, audio_s)) in &m.stages.decisions {
        println!("  decisiones {outcome}: {count} ({audio_s:.1} s de audio)");
    }
    println!(
        "  tempo: velocidad media {:.3}, en el tope {:.1} % de {} frases",
        m.stages.tempo_mean_rate,
        100.0 * m.stages.tempo_cap_fraction,
        m.stages.tempo_count
    );
    if !m.incident_reasons.is_empty() {
        println!("  incidencias por etapa y motivo: {:?}", m.incident_reasons);
        for detail in &m.incident_details {
            println!("  incidencia: {detail}");
        }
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

const TABLE_HEADER: &str = "| Dirección | Rep. | Segmentos | Cortes forzados | Incidencias | Primer audio (s) | Δ atraso (s) | Ocupación | p95 atraso (s) | Afectadas | Afectadas sin deletrear números | WER global / sin deletrear | Oclusivas omitidas | Bordes en oclusiva | CPU media / máx. (%) | Estabilidad | Unión |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|";

/// Referencias de la unión sin deletrear números, solo como diagnóstico: la
/// atribución al corte de cada repetición ya se imprime por repetición.
fn print_join_references(results: &[Metrics]) {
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
}

/// Media de las repeticiones de una configuración: la carga del reconocedor
/// y la latencia dicha→oída (mediana y p95 de cada repetición, promediadas),
/// las cifras que se comparan con los valores de referencia del producto.
fn print_config_summary(label: &str, results: &[Metrics]) {
    let first_median: Vec<f64> = results
        .iter()
        .map(|m| {
            m.stability
                .as_ref()
                .map_or(f64::NAN, |s| median_p95(&s.first_word_latency_secs).0)
        })
        .collect();
    let first_p95: Vec<f64> = results
        .iter()
        .map(|m| {
            m.stability
                .as_ref()
                .map_or(f64::NAN, |s| median_p95(&s.first_word_latency_secs).1)
        })
        .collect();
    let last_median: Vec<f64> = results
        .iter()
        .map(|m| {
            m.stability
                .as_ref()
                .map_or(f64::NAN, |s| median_p95(&s.last_word_latency_secs).0)
        })
        .collect();
    let last_p95: Vec<f64> = results
        .iter()
        .map(|m| {
            m.stability
                .as_ref()
                .map_or(f64::NAN, |s| median_p95(&s.last_word_latency_secs).1)
        })
        .collect();
    println!(
        "{label} (media de las repeticiones): audio transcrito {:.2} s/s · reconocedor {:.2} s/s · primera palabra mediana/p95 {:.2}/{:.2} s · última palabra mediana/p95 {:.2}/{:.2} s",
        mean(
            &results
                .iter()
                .map(|m| m.stt_audio_per_s)
                .collect::<Vec<_>>()
        ),
        mean(
            &results
                .iter()
                .map(|m| m.stt_time_per_s)
                .collect::<Vec<_>>()
        ),
        mean(&first_median),
        mean(&first_p95),
        mean(&last_median),
        mean(&last_p95),
    );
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

/// Puerta de estabilidad y unión con el corpus sintético: `es` con modo `en`
/// y `en` con modo `es`, tres repeticiones por configuración. Cada repetición
/// debe cumplir la unión y las tres magnitudes de estabilidad.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
async fn live_session_gate_synthetic_corpus() {
    assert_release_build();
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
        let uncut = UncutTranscriber::new(&rig.engines, audio, language);
        for index in 0..REPETITIONS {
            let log = run_repetition(&rig, audio, language, mode).await;
            let metrics = compute(&log, source, language, &|native| uncut.transcribe(native));
            print_repetition(&label, index, &metrics);
            assert_valid(&metrics);
            results.push(metrics);
        }
        print_join_references(&results);
        print_config_summary(&label, &results);
        let stability_ok = results.iter().all(Metrics::stability_ok);
        let join_ok = results.iter().all(Metrics::join_ok);
        let first_audio: Vec<f64> = results.iter().map(|m| m.first_audio_s).collect();
        println!(
            "{label}: estabilidad por repetición → {}; unión por repetición → {}; primer audio mediana {:.2} s, máximo {:.2} s",
            verdict(stability_ok),
            verdict(join_ok),
            median(&first_audio),
            first_audio.iter().copied().fold(f64::NAN, f64::max),
        );
        verdicts.push((label, stability_ok, join_ok));
    }
    let passed = verdicts
        .iter()
        .all(|(_, stability, join)| *stability && *join);
    println!(
        "Veredicto de la puerta: {}",
        if passed { "CUMPLE" } else { "NO CUMPLE" }
    );
    assert!(passed, "la puerta no se cumple: {verdicts:?}");
}

/// Silencios, en segundos, que siguen por turno a cada frase corta.
const SHORT_PHRASE_GAPS_SECS: [usize; 5] = [2, 6, 12, 3, 20];

/// Frases cortas separadas por silencios largos: ninguna se omite. El
/// reconocedor recibe voz anterior como contexto, y el silencio que la separa
/// de la frase no debe hacerle perder palabras ni retrasar la decisión.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
async fn live_session_gate_short_phrases_between_long_silences() {
    assert_release_build();
    let rig = rig().await;
    let corpus = corpus();
    let mut omitted = Vec::new();
    for (language, mode) in [("es", "en"), ("en", "es")] {
        let phrases = corpus[&format!("{language}_short")].clone();
        let engines = rig.engines.clone();
        let sources = phrases.clone();
        let audio = tokio::task::spawn_blocking(move || {
            let mut audio = Vec::new();
            for (phrase, gap) in sources
                .iter()
                .zip(SHORT_PHRASE_GAPS_SECS.into_iter().cycle())
            {
                audio.extend(synthesize_corpus(
                    &engines,
                    std::slice::from_ref(phrase),
                    language,
                ));
                audio.resize(audio.len() + gap * NATIVE_RATE as usize, 0);
            }
            audio
        })
        .await
        .expect("síntesis del corpus");
        let log = run_repetition(&rig, &audio, language, mode).await;
        let of_type = |kind: &'static str| log.events.iter().filter(move |e| e["type"] == kind);
        let incidents: Vec<&Value> = of_type("incident").collect();
        assert!(incidents.is_empty(), "hubo incidencias: {incidents:?}");
        let heard: Vec<String> = of_type("segment.transcribed")
            .flat_map(|e| words(e["text"].as_str().expect("texto confirmado")))
            .collect();
        let slowest_ms = of_type("segment.decision")
            .filter_map(|e| e["elapsed_ms"].as_u64())
            .max()
            .expect("hay decisiones");
        println!("{language}→{mode} frases cortas: decisión más lenta {slowest_ms} ms");

        omitted.extend(omitted_phrases(phrases.iter().map(String::as_str), &heard));
    }
    assert!(omitted.is_empty(), "frases omitidas: {omitted:?}");
}

/// Frases omitidas: aquellas de las que no se reconoció ninguna palabra.
fn omitted_phrases<'a>(phrases: impl Iterator<Item = &'a str>, heard: &[String]) -> Vec<String> {
    let phrases: Vec<(&str, Vec<String>)> = phrases.map(|p| (p, words(p))).collect();
    let reference: Vec<String> = phrases.iter().flat_map(|(_, w)| w.clone()).collect();
    let matched: std::collections::HashSet<usize> = align(&reference, heard)
        .iter()
        .filter(|op| op.kind == OpKind::Match)
        .filter_map(|op| op.reference)
        .collect();
    let mut omitted = Vec::new();
    let mut first = 0;
    for (phrase, phrase_words) in &phrases {
        let end = first + phrase_words.len();
        if !(first..end).any(|word| matched.contains(&word)) {
            omitted.push(phrase.to_string());
        }
        first = end;
    }
    omitted
}

/// Confirmación de la unión con la voz real del mantenedor: WAV de
/// cualquier tasa de muestreo y cualquier número de canales en
/// `AVI_GATE_REAL_AUDIO` (el cargador lo convierte). `AVI_GATE_REAL_DIRECTION`
/// fija el sentido, `es-en` por defecto o `en-es`, y `AVI_GATE_REAL_TEXT` el
/// texto leído, `live_session_real_voice_es.txt` por defecto.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y el equipo limpio"]
async fn live_session_gate_real_voice() {
    assert_release_build();
    let path = std::env::var_os("AVI_GATE_REAL_AUDIO").expect(
        "AVI_GATE_REAL_AUDIO debe apuntar al WAV de la lectura (cualquier tasa y canales; \
         en la práctica, assets/audios/Voice Sampler.wav)",
    );
    let audio = avi_audio::load_wav_48k_mono_pcm(&path).expect("WAV de la lectura");
    let direction = std::env::var("AVI_GATE_REAL_DIRECTION").unwrap_or_else(|_| "es-en".into());
    let (language, mode) = match direction.as_str() {
        "es-en" => ("es", "en"),
        "en-es" => ("en", "es"),
        other => panic!("AVI_GATE_REAL_DIRECTION debe ser es-en o en-es, no {other}"),
    };
    let text = std::env::var_os("AVI_GATE_REAL_TEXT").map_or_else(
        || {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/assets/live_session_real_voice_es.txt")
        },
        std::path::PathBuf::from,
    );
    let source = std::fs::read_to_string(text).expect("texto de la lectura");
    let rig = rig().await;
    print_cpu_baseline(&cpu_baseline().await);
    println!("{TABLE_HEADER}");
    let mut results = Vec::new();
    let uncut = UncutTranscriber::new(&rig.engines, &audio, language);
    for index in 0..REPETITIONS {
        let log = run_repetition(&rig, &audio, language, mode).await;
        let mut metrics = compute(&log, &source, language, &|native| uncut.transcribe(native));
        // Con 60 s las ventanas del Δ coinciden: la voz real juzga solo la
        // unión, sin magnitudes de estabilidad.
        metrics.stability = None;
        print_repetition(&format!("voz real {language}→{mode}"), index, &metrics);
        assert_valid(&metrics);
        results.push(metrics);
    }
    print_join_references(&results);
    let join_ok = results.iter().all(Metrics::join_ok);
    println!("Voz real: unión por repetición → {}", verdict(join_ok));
    assert!(join_ok, "la unión con voz real no se cumple");
}

// ─── Limpieza de la entrada ──────────────────────────────────────────

/// Habla continua, en segundos, con la que se mide la limpieza: el mínimo para
/// comparar el atraso del segundo minuto con el del último.
const CLEANING_SPEECH_SECS: usize = 240;
/// Nivel de la voz sobre el ruido, en decibelios.
const NOISE_SNR_DB: f64 = 5.0;
/// Palabras seguidas sin reconocer a partir de las que se perdió una frase.
const LOST_PHRASE_WORDS: usize = 4;
/// Lo que la limpieza puede sumar a la mediana del atraso, en segundos.
const MAX_ADDED_LAG_SECS: f64 = 0.5;
/// Silencio que precede al audio al medir el atraso: 10,7 ms.
const SHIFT_SAMPLES: usize = 512;
/// Distancia, en segundos, por debajo de la que dos cortes son el mismo.
const SAME_CUT_SECS: f64 = 0.35;
/// Muestras de cada entrega a máxima velocidad: 100 ms.
const UNPACED_BLOCK: usize = 4_800;

/// Carpeta de trabajo de las mediciones de la limpieza, fuera del repositorio:
/// contiene `ruido.wav` y, por idioma y con su texto en `.txt`, la lectura
/// `lectura-<idioma>.wav` y las de varias personas `voces-<idioma>.wav`. Ahí se
/// guarda también el habla sintetizada, para no repetirla en cada medición.
fn cleaning_dir() -> std::path::PathBuf {
    std::env::var_os("AVI_GATE_DIR")
        .expect("AVI_GATE_DIR debe ser la carpeta con ruido.wav y las lecturas")
        .into()
}

/// Audio de `name` en la carpeta de trabajo, que se sintetiza la primera vez, y
/// el texto que lleva.
fn cached_speech(name: &str, synthesize: impl FnOnce() -> (Vec<i16>, String)) -> Speech {
    let wav = cleaning_dir().join(format!("{name}.wav"));
    let txt = wav.with_extension("txt");
    if !wav.is_file() {
        let (audio, text) = synthesize();
        std::fs::write(&txt, text).expect("texto del habla");
        let bytes = avi_audio::encode_pcm_mono_wav(&audio, NATIVE_RATE).expect("WAV del habla");
        std::fs::write(&wav, bytes).expect("audio del habla");
    }
    Speech {
        audio: avi_audio::load_wav_48k_mono_pcm(&wav).expect("audio del habla"),
        text: std::fs::read_to_string(&txt).expect("texto del habla"),
    }
}

struct Speech {
    audio: Vec<i16>,
    text: String,
}

/// Habla continua de [`CLEANING_SPEECH_SECS`] como mínimo, en párrafos enteros
/// del corpus.
fn continuous_speech(engines: &DaemonState, language: &str) -> Speech {
    cached_speech(&format!("continua-{language}"), || {
        let mut audio = Vec::new();
        let mut text = Vec::new();
        for paragraph in &corpus()[language] {
            if audio.len() >= CLEANING_SPEECH_SECS * NATIVE_RATE as usize {
                break;
            }
            let spoken = synthesize_corpus(engines, std::slice::from_ref(paragraph), language);
            audio.extend(compress_pauses(engines, &spoken));
            text.push(paragraph.clone());
        }
        (audio, text.join("\n"))
    })
}

/// Frases cortas separadas por silencios largos, una por línea del texto.
fn short_phrases(engines: &DaemonState, language: &str) -> Speech {
    cached_speech(&format!("frases-{language}"), || {
        let phrases = &corpus()[&format!("{language}_short")];
        let mut audio = Vec::new();
        for (phrase, gap) in phrases
            .iter()
            .zip(SHORT_PHRASE_GAPS_SECS.into_iter().cycle())
        {
            audio.extend(synthesize_corpus(
                engines,
                std::slice::from_ref(phrase),
                language,
            ));
            audio.resize(audio.len() + gap * NATIVE_RATE as usize, 0);
        }
        (audio, phrases.join("\n"))
    })
}

/// Suma `noise`, repetido, con la voz [`NOISE_SNR_DB`] por encima.
fn with_noise(speech: &[i16], noise: &[i16]) -> Vec<i16> {
    let power = |samples: &[i16]| {
        samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64
    };
    let gain = (power(speech) / power(noise) / 10f64.powf(NOISE_SNR_DB / 10.0)).sqrt();
    speech
        .iter()
        .zip(noise.iter().cycle())
        .map(|(s, n)| (f64::from(*s) + gain * f64::from(*n)).clamp(-32768.0, 32767.0) as i16)
        .collect()
}

/// Traductor y sintetizador que no hacen nada: ni el texto confirmado ni los
/// cortes dependen de ellos.
struct IdleOutput;

impl TranslationEngine for IdleOutput {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        Ok(text.to_string())
    }

    fn translate_continuation(
        &self,
        _previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String> {
        Ok(current.to_string())
    }
}

impl SpeechSynthesizer for IdleOutput {
    fn synthesize_streaming(
        &self,
        _request: &SynthesisRequest,
        _cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        _on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()> {
        sink(&[1000; 240])
    }

    fn sample_rate(&self) -> u32 {
        TTS_RATE
    }
}

impl SessionSink for IdleOutput {
    fn message(&self, _message: ServerMessage) {}
    fn audio(&self, _block: AudioOut) {}
}

/// Pasa un audio por una sesión tan rápido como se procesa y devuelve su
/// registro. Comprueba que se guardaron todas las muestras y que no hubo
/// incidencias.
fn run_unpaced(
    engines: &Arc<DaemonState>,
    denoise: Arc<dyn DenoiseModel>,
    audio: &[i16],
    language: &str,
) -> Vec<Value> {
    let dir = tempfile::tempdir().expect("directorio temporal");
    let store = SessionStore::at(dir.path().to_path_buf());
    let id = SessionId::generate().expect("identificador");
    let writer = store
        .create(SessionMeta {
            id: id.clone(),
            input_language: language.to_string(),
            voice: "default".to_string(),
            voice_sha256: String::new(),
            status: SessionStatus::Recording,
            sample_rate: NATIVE_RATE,
            video_mime: "video/webm".to_string(),
            created_at: String::new(),
            keep: false,
            versions: Vec::new(),
        })
        .expect("sesión");
    let output = Arc::new(IdleOutput);
    let mut session = LiveSession::start(
        SessionConfig {
            input_language: InputLanguage::from_code(language).expect("idioma"),
            voice: VoiceSelection {
                name: "default".to_string(),
                reference: None,
            },
            native_sample_rate: NATIVE_RATE,
            initial_mode: if language == "es" {
                OutputMode::En
            } else {
                OutputMode::Es
            },
        },
        SessionEngines {
            stt: engines.session_engines().stt,
            vad: None,
            es_to_en: output.clone(),
            en_to_es: output.clone(),
            synthesizer: output.clone(),
        },
        denoise,
        Arc::new(silero(engines)),
        writer,
        output,
    )
    .expect("sesión");
    for (i, block) in audio.chunks(UNPACED_BLOCK).enumerate() {
        session
            .push_audio(i as u32, (i * UNPACED_BLOCK) as u64, block)
            .expect("entrega de audio");
    }
    session.stop().expect("fin de la sesión");
    let kept = std::fs::metadata(store.original_path(&id)).expect("audio guardado");
    assert_eq!(kept.len(), audio.len() as u64 * 2, "se perdió audio");
    let events = store.event_lines(&id).expect("registro de la sesión");
    let incidents = events.iter().filter(|e| e["type"] == "incident").count();
    assert_eq!(incidents, 0, "{language}: hubo incidencias");
    events
}

/// Palabras del texto fuente seguidas y sin reconocer: el tramo más largo.
fn longest_omission(events: &[Value], source: &str, language: &str) -> usize {
    let heard: Vec<String> = events
        .iter()
        .filter(|e| e["type"] == "segment.transcribed")
        .flat_map(|e| words(e["text"].as_str().expect("texto confirmado")))
        .flat_map(|word| spell_number(&word, language))
        .collect();
    let mut longest = 0;
    let mut current = 0;
    for op in align(&words(source), &heard) {
        current = if op.kind == OpKind::Deletion {
            current + 1
        } else {
            0
        };
        longest = longest.max(current);
    }
    longest
}

/// El texto y los cortes de la sesión con la entrada limpia, en los dos idiomas
/// y a máxima velocidad: los cortes no pierden palabras, y no se pierde ninguna
/// frase corta entre silencios largos ni en las lecturas reales.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y AVI_GATE_DIR"]
async fn live_session_gate_cleaning_text() {
    assert_release_build();
    let rig = rig().await;
    let (engines, cleaning) = (rig.engines.clone(), rig.cleaning.clone());
    let failures = tokio::task::spawn_blocking(move || cleaning_text(&engines, &cleaning.model))
        .await
        .expect("medición");
    assert!(failures.is_empty(), "no se cumple: {failures:#?}");
}

fn cleaning_text(engines: &Arc<DaemonState>, model: &denoise::models::DpdfModel) -> Vec<String> {
    let cleaner: Arc<dyn DenoiseModel> = Arc::new(model.clone());
    let failures = Mutex::new(Vec::new());
    let check = |ok: bool, what: String| {
        println!("{}: {what}", verdict(ok));
        if !ok {
            failures.lock().unwrap().push(what);
        }
    };
    // Los idiomas se preparan uno tras otro, porque comparten el sintetizador, y
    // se miden a la vez: aquí no cuenta el tiempo.
    let prepared = ["es", "en"].map(|language| {
        (
            language,
            continuous_speech(engines, language),
            short_phrases(engines, language),
        )
    });
    let measured = Instant::now();
    std::thread::scope(|scope| {
        for (language, speech, phrases) in &prepared {
            let (cleaner, check) = (&cleaner, &check);
            let run = move |audio: &[i16]| run_unpaced(engines, cleaner.clone(), audio, language);
            scope.spawn(move || {
                let events = run(&speech.audio);
                let clean = denoise::service::clean_for_recognition(&speech.audio).expect("limpieza");
                let uncut = UncutTranscriber {
                    stt: engines.session_engines().stt,
                    audio16: clean,
                    language: InputLanguage::from_code(language).expect("idioma"),
                };
                let report = text_report(&events, &speech.text, language, &|native| {
                    uncut.transcribe(native)
                });
                let affected = 100.0 * report.join.affected as f64 / report.source_words as f64;
                check(
                    affected <= MAX_AFFECTED_PERCENT && report.join.lost_plosives.is_empty(),
                    format!(
                        "{language}, cortes con limpieza: {affected:.2} % de {} palabras afectadas en {} segmentos ({} cortes forzados), oclusivas omitidas {:?}, palabras erróneas {:.2} %",
                        report.source_words,
                        report.segments.len(),
                        report.forced.iter().filter(|f| **f).count(),
                        report.join.lost_plosives,
                        100.0 * report.join.wer
                    ),
                );
            });
            scope.spawn(move || {
                let events = run(&phrases.audio);
                let heard: Vec<String> = events
                    .iter()
                    .filter(|e| e["type"] == "segment.transcribed")
                    .flat_map(|e| words(e["text"].as_str().expect("texto confirmado")))
                    .collect();
                let lost = omitted_phrases(phrases.text.lines(), &heard);
                check(
                    lost.is_empty(),
                    format!("{language}, frases cortas perdidas con limpieza: {lost:?}"),
                );

                let reading = cleaning_dir().join(format!("lectura-{language}.wav"));
                let audio = avi_audio::load_wav_48k_mono_pcm(&reading).expect("lectura");
                let text = std::fs::read_to_string(reading.with_extension("txt")).expect("texto");
                let longest = longest_omission(&run(&audio), &text, language);
                check(
                    longest < LOST_PHRASE_WORDS,
                    format!(
                        "{language}, lectura real con limpieza: {longest} palabras seguidas sin reconocer como máximo"
                    ),
                );
            });
        }
    });
    println!("medido en {:.0} s", measured.elapsed().as_secs_f64());
    failures.into_inner().unwrap()
}

/// Con ruido de fondo, la sesión comete menos errores que sin limpieza, en los
/// dos idiomas. Se mide con lecturas de varias personas, porque la voz `default`
/// es tan clara que a este nivel de ruido casi no hay errores que comparar.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, y AVI_GATE_DIR"]
async fn live_session_gate_cleaning_noise() {
    assert_release_build();
    let rig = rig().await;
    let (engines, cleaning) = (rig.engines.clone(), rig.cleaning.clone());
    let failures = tokio::task::spawn_blocking(move || {
        let noise =
            avi_audio::load_wav_48k_mono_pcm(cleaning_dir().join("ruido.wav")).expect("ruido");
        let mut failures = Vec::new();
        for language in ["es", "en"] {
            let Speech { audio, text } = cached_speech(&format!("voces-{language}"), || {
                panic!("faltan las lecturas de varias personas en AVI_GATE_DIR")
            });
            let noisy = with_noise(&audio, &noise);
            // Las dos sesiones van a la vez: aquí no cuenta el tiempo.
            let [with, without] = std::thread::scope(|scope| {
                let models: [Arc<dyn DenoiseModel>; 2] =
                    [Arc::new(cleaning.model.clone()), Arc::new(PassthroughDenoise)];
                models
                    .map(|denoise| scope.spawn(|| run_unpaced(&engines, denoise, &noisy, language)))
                    .map(|session| session.join().expect("sesión"))
            })
            .map(|events| {
                let report = text_report(&events, &text, language, &|_| String::new());
                (100.0 * report.join.wer, report.source_words)
            });
            let ok = with.0 < without.0;
            let result = format!(
                "{language}, ruido a {NOISE_SNR_DB} dB, {} palabras: {:.2} % erróneas con limpieza y {:.2} % sin ella",
                with.1, with.0, without.0
            );
            println!("{}: {result}", verdict(ok));
            if !ok {
                failures.push(result);
            }
        }
        failures
    })
    .await
    .expect("medición");
    assert!(failures.is_empty(), "no se cumple: {failures:#?}");
}

/// Dónde termina cada segmento de una sesión, en segundos. No cuenta el último,
/// que termina con el audio.
fn cut_positions(events: &[Value]) -> Vec<f64> {
    let mut cuts: Vec<f64> = events
        .iter()
        .filter(|e| e["type"] == "segment.closed")
        .map(|e| e["end_sample"].as_u64().unwrap() as f64 / f64::from(NATIVE_RATE))
        .collect();
    cuts.pop();
    cuts
}

/// Cortes que solo tiene una de las dos sesiones.
fn changed_cuts(one: &[f64], other: &[f64]) -> Vec<f64> {
    let only_in = |cuts: &[f64], rest: &[f64]| {
        let mut cuts = cuts.to_vec();
        cuts.retain(|cut| {
            rest.iter()
                .all(|other| (cut - other).abs() >= SAME_CUT_SECS)
        });
        cuts
    };
    [only_in(one, other), only_in(other, one)].concat()
}

/// Lo que la limpieza suma al atraso, a ritmo real, con habla continua y con un
/// navegador grabando a la vez. De inglés a español, el sentido con menos margen,
/// van dos sesiones con ella entre dos sin ella; en el centro, una con ella de
/// español a inglés. Con ese orden simétrico, un equipo que cambia poco a poco
/// afecta igual a los dos casos.
///
/// Un equipo ocupado da el mismo resultado que un programa que incumple, y las
/// sesiones sin limpieza los distinguen: si una de ellas incumple un límite, la
/// medición no vale, ni para aprobar ni para rechazar. Si las dos cumplen, las
/// limpias han de cumplir los mismos límites, y la mediana del atraso apenas ha
/// de subir. Se juzga al final, para tener los datos de las cinco sesiones aunque
/// alguna incumpla.
///
/// Solo se mide el gasto de limpiar. El detector de voz mira el audio en tramos
/// fijos, así que cualquier cambio, también mover el audio unas muestras, puede
/// quitar o poner un corte en una pausa dudosa, y ese azar suma o resta hasta
/// 0,3 s que no son gasto. El audio va desplazado [`SHIFT_SAMPLES`], donde limpiar
/// no cambia ningún corte; si dejara de ser así, la medición tampoco vale.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requiere los modelos de setup, incluido Silero, AVI_GATE_DIR y el equipo limpio"]
async fn live_session_gate_cleaning_lag() {
    assert_release_build();
    let rig = rig().await;
    let engines = rig.engines.clone();
    let speech = tokio::task::spawn_blocking(move || {
        let speech = ["en", "es"].map(|language| {
            let mut speech = continuous_speech(&engines, language);
            speech.audio.splice(0..0, [0; SHIFT_SAMPLES]);
            speech
        });
        // La primera síntesis arranca el motor de voz: que no cuente.
        synthesize_corpus(&engines, &["Hola.".to_string()], "es");
        speech
    })
    .await
    .expect("preparación");
    print_cpu_baseline(&cpu_baseline().await);
    println!("{TABLE_HEADER}");
    let [en, es] = &speech;
    let mut medians = Vec::new();
    // Cortes de la primera sesión de inglés, que va sin limpieza.
    let mut reference = None;
    // Lo que invalida la medición, que son los límites que incumplen las sesiones
    // sin limpieza y los cortes que cambian, y lo que incumplen las limpias.
    let mut unfit = Vec::new();
    let mut failures = Vec::new();
    for (index, (speech, language, mode, clean)) in [
        (en, "en", "es", false),
        (en, "en", "es", true),
        (es, "es", "en", true),
        (en, "en", "es", true),
        (en, "en", "es", false),
    ]
    .into_iter()
    .enumerate()
    {
        rig.cleaning.enabled.store(clean, Ordering::SeqCst);
        let log = run_repetition(&rig, &speech.audio, language, mode).await;
        // La unión se juzga a máxima velocidad: aquí no se atribuye al corte.
        let metrics = compute(&log, &speech.text, language, &|_| String::new());
        let label = format!(
            "{language}→{mode} {} limpieza",
            if clean { "con" } else { "sin" }
        );
        print_repetition(&label, index, &metrics);
        let stability = metrics.stability.as_ref().expect("magnitudes");
        let lag = median(&stability.lags_secs);
        println!("{label}: atraso mediano {lag:.2} s");
        medians.push(lag);

        let mut breaches = stability.breaches();
        if metrics.incidents > 0 {
            breaches.push(format!("{} incidencias", metrics.incidents));
        }
        if log.kept_samples != speech.audio.len() as u64 {
            breaches.push(format!(
                "guardó {} de {} muestras",
                log.kept_samples,
                speech.audio.len()
            ));
        }
        let found = if clean { &mut failures } else { &mut unfit };
        found.extend(
            breaches
                .into_iter()
                .map(|breach| format!("sesión {}, {label}: {breach}", index + 1)),
        );
        if language == "en" {
            let cuts = cut_positions(&log.events);
            let changed = changed_cuts(reference.get_or_insert_with(|| cuts.clone()), &cuts);
            if !changed.is_empty() {
                unfit.push(format!(
                    "sesión {}, {label}: cambian los cortes de los segundos {changed:.2?}",
                    index + 1
                ));
            }
        }
    }
    let added = (medians[1] + medians[3] - medians[0] - medians[4]) / 2.0;
    println!("La limpieza suma {added:+.2} s a la mediana del atraso");
    assert!(
        unfit.is_empty(),
        "medición no válida: el equipo no estaba en condiciones o los cortes no son los mismos: {unfit:#?}"
    );
    if added > MAX_ADDED_LAG_SECS {
        failures.push(format!(
            "en→es: la limpieza suma {added:.2} s a la mediana del atraso, con límite {MAX_ADDED_LAG_SECS}"
        ));
    }
    assert!(failures.is_empty(), "no se cumple: {failures:#?}");
}

// ─── Pruebas unitarias de las magnitudes ─────────────────────────────

/// Montaje sintético de las pruebas de magnitudes.
struct MagnitudeFixture {
    segments: Vec<Segment>,
    first_audio: BTreeMap<u32, Instant>,
    delivered_samples: BTreeMap<u32, usize>,
    block_sent: Vec<Instant>,
    t0: Instant,
    audio_seconds: f64,
}

/// Segmentos sintéticos para las pruebas: `count` segmentos de `own_secs`
/// seguidos desde la muestra 0, con su llegada y su entregado por segmento.
fn magnitude_fixture(
    count: u32,
    own_secs: f64,
    arrivals_s: &[f64],
    delivered_secs: &[f64],
) -> MagnitudeFixture {
    let t0 = Instant::now();
    let mut segments = Vec::new();
    let mut first_audio = BTreeMap::new();
    let mut delivered = BTreeMap::new();
    let mut block_sent = Vec::new();
    let samples_per_segment = (own_secs * f64::from(NATIVE_RATE)) as u64;
    for id in 0..count {
        let start = u64::from(id) * samples_per_segment;
        let end = start + samples_per_segment;
        segments.push(Segment { id, start, end });
        first_audio.insert(id, t0 + Duration::from_secs_f64(arrivals_s[id as usize]));
        delivered.insert(
            id,
            (delivered_secs[id as usize] * f64::from(TTS_RATE)) as usize,
        );
    }
    // Los bloques enviados se indexan por muestras a 20 ms, como en la puerta
    // real: el bloque `k` contiene las muestras `[k·960, (k+1)·960)`.
    let total_blocks =
        (f64::from(count) * own_secs * f64::from(NATIVE_RATE)) as usize / BLOCK_SAMPLES;
    for block in 0..total_blocks {
        block_sent.push(t0 + BLOCK * block as u32);
    }
    MagnitudeFixture {
        segments,
        first_audio,
        delivered_samples: delivered,
        block_sent,
        t0,
        audio_seconds: f64::from(count) * own_secs,
    }
}

/// Caso estable: llegadas por delante de la reproducción y duración entregada
/// igual a la propia, sin solape: el atraso es la demora de llegada y no
/// crece — las ventanas del Δ coinciden.
#[test]
fn stable_series_has_no_lag_rise_and_full_occupancy_margin() {
    // 10 segmentos de 12 s: fin propio en 12, 24, …, 120; el primero vence la
    // ventana del primer minuto, el último la del último.
    let arrivals: Vec<f64> = (0..10).map(|i| 3.0 + (i as f64 + 1.0) * 12.0).collect();
    let delivered = vec![12.0; 10];
    let fixture = magnitude_fixture(10, 12.0, &arrivals, &delivered);
    let stability = stability_magnitudes(
        &fixture.segments,
        &fixture.first_audio,
        &fixture.delivered_samples,
        &fixture.block_sent,
        fixture.t0,
        fixture.audio_seconds,
    );
    // Cada segmento llega 3 s después de su fin propio y la reproducción no
    // se solapa: atraso constante de 3 s y Δ nulo.
    assert!(
        (stability.lag_rise_secs).abs() < 1e-9,
        "Δ {} != 0",
        stability.lag_rise_secs
    );
    assert!((stability.occupancy - 1.0).abs() < 1e-9);
    // El fin propio se fecha en el envío del bloque que contiene el fin,
    // 20 ms antes del borde nominal: el atraso es 3,02 s, no 3,00 s.
    assert!(
        (stability.lag_p95_secs - 3.02).abs() < 1e-6,
        "p95 {}",
        stability.lag_p95_secs
    );
}

/// Una lectura breve (50 s) no tiene segundo minuto: el Δ es NaN en vez de
/// un pánico, y NaN no cumple ninguna cota al compararse.
#[test]
fn short_audio_has_no_lag_rise() {
    let arrivals: Vec<f64> = (0..5).map(|i| 2.0 + (i as f64 + 1.0) * 10.0).collect();
    let delivered = vec![5.0; 5];
    let fixture = magnitude_fixture(5, 10.0, &arrivals, &delivered);
    let stability = stability_magnitudes(
        &fixture.segments,
        &fixture.first_audio,
        &fixture.delivered_samples,
        &fixture.block_sent,
        fixture.t0,
        fixture.audio_seconds,
    );
    assert!(
        stability.lag_rise_secs.is_nan(),
        "Δ {}",
        stability.lag_rise_secs
    );
}

/// Latencia dicha→oída con reproducción en serie: cada segmento de 12 s
/// empieza a sonar 3 s después de su fin propio y dura lo mismo que el propio,
/// así que su primera palabra se oye 15 s después de dicha y la última
/// 15,02 s (su fin se fecha en el envío del bloque que lo contiene, 20 ms
/// antes del borde nominal).
#[test]
fn serial_playback_gives_known_spoken_to_heard_latency() {
    let arrivals: Vec<f64> = (0..10).map(|i| 3.0 + (i as f64 + 1.0) * 12.0).collect();
    let delivered = vec![12.0; 10];
    let fixture = magnitude_fixture(10, 12.0, &arrivals, &delivered);
    let stability = stability_magnitudes(
        &fixture.segments,
        &fixture.first_audio,
        &fixture.delivered_samples,
        &fixture.block_sent,
        fixture.t0,
        fixture.audio_seconds,
    );
    assert_eq!(stability.first_word_latency_secs.len(), 10);
    for (first, last) in stability
        .first_word_latency_secs
        .iter()
        .zip(&stability.last_word_latency_secs)
    {
        assert!((first - 15.0).abs() < 1e-6, "primera palabra {first}");
        assert!((last - 15.02).abs() < 1e-6, "última palabra {last}");
    }
}

/// Caso que deriva: el entregado (15 s) supera al propio (12 s), así que con
/// solape cada segmento empieza al fin del anterior y el atraso crece 3 s por
/// segmento — el Δ entre el segundo y el último minuto lo delata. La serie
/// es larga (30 segmentos) para que la ventana del segundo minuto no
/// coincida con la del último.
#[test]
fn overlapping_series_rises() {
    // Llegadas pegadas al inicio (0, 1, 2, …): la reproducción manda desde el
    // segundo segmento.
    let arrivals: Vec<f64> = (0..30).map(|i| i as f64).collect();
    let delivered = vec![15.0; 30];
    let fixture = magnitude_fixture(30, 12.0, &arrivals, &delivered);
    let stability = stability_magnitudes(
        &fixture.segments,
        &fixture.first_audio,
        &fixture.delivered_samples,
        &fixture.block_sent,
        fixture.t0,
        fixture.audio_seconds,
    );
    assert!(
        stability.lag_rise_secs > MAX_LAG_RISE_SECS,
        "Δ {} debe superar la cota",
        stability.lag_rise_secs
    );
    assert!(stability.lag_p95_secs > MAX_LAG_P95_SECS);
}

#[test]
fn emulated_start_uses_the_previous_segment_delivered_duration() {
    // El inicio emulado del segmento 5 espera a que termine el 4 (10,13 s
    // entregadas desde su inicio en 33,99), no al acumulado del segmento 3:
    // con la llegada en 39,48 el arranque correcto es 44,12.
    let delivered: BTreeMap<u32, usize> = [
        (3, (4.21 * f64::from(TTS_RATE)) as usize),
        (4, (10.13 * f64::from(TTS_RATE)) as usize),
    ]
    .into_iter()
    .collect();
    let previous = previous_delivered_secs_of(&delivered, 5);
    assert!((previous - 10.13).abs() < 0.01, "anterior: {previous}");
    let start = 39.48_f64.max(33.99 + previous);
    assert!((start - 44.12).abs() < 0.01, "inicio: {start}");
    // Con hueco de identificadores manda el último segmento con audio.
    let previous = previous_delivered_secs_of(&delivered, 7);
    assert!(
        (previous - 10.13).abs() < 0.01,
        "anterior con hueco: {previous}"
    );
    assert_eq!(previous_delivered_secs_of(&delivered, 0), 0.0);
}

#[test]
fn changed_cuts_are_those_of_only_one_session() {
    assert!(changed_cuts(&[4.0, 9.0], &[4.2, 9.0]).is_empty());
    assert_eq!(changed_cuts(&[4.0, 9.0], &[4.0, 6.5]), [9.0, 6.5]);
}

#[test]
fn emulated_sample_is_clamped_to_the_total() {
    assert_eq!(emulated_sample(1.5, 1_000_000), 72_000);
    assert_eq!(emulated_sample(1_000.0, 1_000_000), 1_000_000);
}
