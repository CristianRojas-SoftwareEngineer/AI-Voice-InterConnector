// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Harness de tests dorados del daemon.
//!
//! CLASE DECLARADA: contratos y recursos reales de solo lectura, con estado global
//! por proceso y cerrojos específicos para barridos de recursos compartidos.
//! Levanta el `Router` de Axum vía [`avi_daemon::build_router_with_state`] y lo
//! ejerce con `tower::ServiceExt::oneshot` (sin abrir socket TCP real), comparando
//! cada respuesta contra fixtures fijas en `tests/golden/` de la raíz del repo.
//! Detecta regresiones de contrato (formato JSON, `schema_version`, textos de
//! estado/error) entre el runtime nativo y lo que el resto del sistema espera.
//!
//! REGLA DE CLASES: el contrato corre en toda combinación de features; solo las
//! pruebas que ejercitan el motor llevan `#[ignore = "requiere …"]` y, cuando se
//! ejecutan, fallan con el mensaje de aprovisionamiento si el recurso falta.
//! Ninguna prueba se omite por activar un feature: no existe
//! `#[cfg_attr(feature = …, ignore = …)]` en este fichero, porque activando
//! `full` la clase de contrato no se invierte.
//!
//! Las pruebas de recursos consultan la caché heredada en solo lectura; los
//! casos que requieren ausencia de modelos viven en un target de integración
//! separado con una caché temporal propia. `AVI_CACHE_DIR` no se cambia aquí.
//!
//! Las pruebas de contrato usan `DaemonState::for_contract_tests`: arma el
//! estado común sin cargar inferencia STT ni CT2. El constructor de producción
//! `DaemonState::with_stores` exige los modelos obligatorios y carga los motores; solo
//! las pruebas de recursos llaman a `resource_state`, que comprueba Parakeet
//! antes de construir el estado de producción y declara los recursos. El evento
//! `started` de `/dub` precede a la transcripción, por lo que su contrato puede
//! verificarse sin Parakeet y sin convertir el estado de prueba en estado del producto.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Once;
use std::sync::OnceLock;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use base64::Engine;
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;

use avi_daemon::{build_router_with_state, DaemonState, WarmState};
use avi_store::{SpeechStore, VoiceStore};

/// Nombre de voz de prueba ya validado.
fn vn(raw: &str) -> avi_store::VoiceName {
    avi_store::VoiceName::parse(raw).unwrap()
}

/// Raíz temporal única de este proceso de pruebas: `<temp>/golden-avi-daemon/<pid>`.
/// Con la configuración de cargo, `<temp>` es el temporal confinado dentro de
/// `target/`, que vacían `cargo clean` y `cargo xtask clean`.
/// Los estados estáticos no ejecutan `Drop`, así que sus carpetas no pueden
/// tener dueño; en su lugar viven bajo esta raíz y la siguiente ejecución
/// barre las raíces de procesos que ya no existen.
fn process_root() -> &'static std::path::Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        // Prueba: raíz propia bajo el temporal del sistema, ajena al scratch del producto.
        #[allow(clippy::disallowed_methods)]
        let parent = std::env::temp_dir().join(avi_shared::paths::GOLDEN_DAEMON_DIR_NAME);
        sweep_dead_process_dirs(&parent);
        let root = parent.join(std::process::id().to_string());
        std::fs::create_dir_all(&root).expect("crear la raíz temporal del proceso");
        root
    })
}

/// Borra de `parent` solo las carpetas cuyo nombre es un PID sin vida. Un PID
/// reutilizado por un proceso vivo se respeta, y cualquier otro nombre se deja.
fn sweep_dead_process_dirs(parent: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if !avi_process::pid_alive_exact(pid) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// El barrido borra solo la carpeta de un PID muerto: la de otro formato y la
/// de un PID vivo (el propio) quedan intactas. Opera sobre un padre temporal
/// propio para no tocar la raíz compartida de otras ejecuciones.
#[test]
fn sweep_removes_only_dead_pid_dirs() {
    let parent = tempfile::tempdir().expect("directorio temporal");
    let dead = parent.path().join("2000000000");
    let other = parent.path().join("otro-formato");
    let alive = parent.path().join(std::process::id().to_string());
    for dir in [&dead, &other, &alive] {
        std::fs::create_dir_all(dir.join("sub")).expect("crear carpeta de prueba");
    }
    sweep_dead_process_dirs(parent.path());
    assert!(!dead.exists(), "la carpeta del PID muerto debe borrarse");
    assert!(other.is_dir(), "una carpeta de otro formato no se toca");
    assert!(alive.is_dir(), "la carpeta de un PID vivo no se toca");
}

/// Prepara una sola vez por proceso el entorno que comparten los dos estados:
/// `AVI_DATA_DIR` apunta a la raíz temporal propia del proceso para que los
/// logs del motor residente que lanza el clonado no caigan en el directorio de
/// datos del usuario y el registro del daemon (`daemon.pid`) no escriba en la
/// raíz real. Cada residente que lanza el motor reserva su propio puerto
/// efímero, así que no hay puerto que fijar.
fn prepare_shared_env() {
    static PREPARED: Once = Once::new();
    PREPARED.call_once(|| {
        std::env::set_var("AVI_DATA_DIR", process_root().join("data"));
    });
}

/// Estado de contrato único, reutilizable entre tests. Los almacenes de voces y
/// de habla se anclan en un directorio temporal propio del proceso. Su motor TTS
/// no tiene binario (`binary_path = None`) aunque exista vendor, `qwen_tts` en
/// el `PATH` o `QWEN3_TTS_BIN`, así que ninguna prueba de contrato puede lanzar
/// el motor real. No carga Parakeet ni CT2. `warm` nace en `Warming` porque aquí no corre `run_daemon_server`
/// (sin bind ni warmup real); los tests de contrato leen el estado tal cual.
static TEST_STATE: OnceLock<Arc<DaemonState>> = OnceLock::new();

fn test_state() -> Arc<DaemonState> {
    TEST_STATE
        .get_or_init(|| {
            prepare_shared_env();
            Arc::new(contract_state(&process_root().join("state")))
        })
        .clone()
}

/// Estado de contrato con los almacenes bajo la carpeta `tmp` y el motor TTS
/// sin binario.
fn contract_state(tmp: &std::path::Path) -> DaemonState {
    let mut state = DaemonState::for_contract_tests(
        VoiceStore::at(tmp.join("voices")),
        SpeechStore::at(tmp.join("speech")),
    )
    .expect("estado del daemon con almacenes temporales");
    state.tts_engine.binary_path = None;
    state
}

/// Estado de contrato sin modelo Base de clonado, para que una prueba que debe
/// cortar antes de buscarlo no pueda lanzar el clonado real aunque el modelo
/// esté provisionado en el equipo.
fn state_without_base_model() -> Arc<DaemonState> {
    prepare_shared_env();
    let mut state = contract_state(&process_root().join("reflimit"));
    state.tts_engine.base_model_dir = None;
    Arc::new(state)
}

/// Estado de contrato para rutas de clonado: no carga inferencia STT ni CT2.
/// Usa almacenes en otro directorio temporal propio del proceso y su motor TTS
/// apunta a `QWEN3_TTS_BIN` si está definida o, si no, al binario de
/// `engine-bundle/`, porque el cwd del crate no ve el bundle del workspace.
/// El clonado y el arranque del residente buscan el binario en `QWEN3_TTS_BIN`
/// y no en el campo, así que se fija también la variable; el estado de contrato
/// no la ve porque su `binary_path = None` corta `/synthesize` antes del motor.
static CLONE_STATE: OnceLock<Arc<DaemonState>> = OnceLock::new();

fn clone_state() -> Arc<DaemonState> {
    CLONE_STATE
        .get_or_init(|| {
            prepare_shared_env();
            let tmp = process_root().join("clone");
            let mut state = DaemonState::for_contract_tests(
                VoiceStore::at(tmp.join("voices")),
                SpeechStore::at(tmp.join("speech")),
            )
            .expect("estado del daemon con almacenes temporales");
            state.tts_engine.binary_path = Some(engine_binary());
            // Segunda voz clonada, copia de la de fábrica: cambiar de voz entre
            // las dos obliga a reemplazar el residente.
            let voices = &state.voice_store;
            voices
                .ensure_initialized()
                .expect("materializar la voz de fábrica");
            let reference = voices.voice_dir(&vn("default")).join("reference.qvoice");
            let mirror = voices.voice_dir(&vn("espejo"));
            std::fs::create_dir_all(&mirror).expect("crear la segunda voz");
            std::fs::copy(&reference, mirror.join("reference.qvoice"))
                .expect("copiar la referencia de la segunda voz");
            Arc::new(state)
        })
        .clone()
}

/// Binario del motor de las pruebas con el motor real: `QWEN3_TTS_BIN` si está
/// definida o, si no, el de `engine-bundle/`, porque el cwd del crate no ve el
/// bundle del workspace. Fija también la variable, que es donde el clonado y el
/// arranque del residente buscan el binario.
fn engine_binary() -> PathBuf {
    let binary = std::env::var_os("QWEN3_TTS_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(bundled_binary);
    std::env::set_var("QWEN3_TTS_BIN", &binary);
    binary
}

/// Carga una fixture dorada desde `tests/golden/` en la raíz del workspace.
fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(name);
    let content = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("no se pudo leer la fixture {}: {}", path.display(), e));
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("fixture {} no es JSON válido: {}", name, e))
}

/// Envía una petición al router y devuelve (status, cuerpo crudo en bytes).
async fn send(req: Request<Body>) -> (StatusCode, Vec<u8>) {
    send_to(test_state(), req).await
}

/// Envía una petición al router construido sobre el estado indicado.
async fn send_to(state: Arc<DaemonState>, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let response = build_router_with_state(state)
        .oneshot(req)
        .await
        .expect("el router debe responder");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("el cuerpo debe poder leerse")
        .to_bytes()
        .to_vec();
    (status, bytes)
}

/// Petición GET simple.
fn get(uri: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .header("host", "127.0.0.1:8765")
        .body(Body::empty())
        .unwrap()
}

/// Petición POST con cuerpo JSON.
fn post_json(uri: &str, body: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header("host", "127.0.0.1:8765")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

// Límite deliberado del harness: `send`/`get`/`post_json` ejercen el contrato
// JSON vía `oneshot` sin abrir socket, sin lanzar procesos, sin señales, sin
// puertos reales ni pidfile; por tanto no prueban la ausencia de huérfanos
// (árbol de procesos, PID, puertos), ni la ventana entre el lanzamiento y la
// escritura del pidfile, ni el manejo de señales durante el lanzamiento, ni un
// crash con el puerto ocupado y un reclamo activo del árbol previo (este
// último solo aplica en `run_supervised`). No reproducen el ciclo de vida real
// del proceso. La ausencia real de huérfanos a nivel de sistema operativo solo
// la verifica la serie de tests pesada, con la cosecha por identidad de la
// instancia aislada.

/// Exige `nemo128.onnx` del snapshot de Parakeet: la raíz de modelos vive fuera
/// del repo y la provisiona `ai-voice-interconnector setup`. El constructor de
/// recursos llama esta puerta antes de cargar los motores;
/// los contratos que no transcriben no necesitan el recurso.
#[cfg(feature = "native-stt")]
fn require_parakeet() {
    let model_dir = avi_store::ModelStore::new()
        .expect("la raíz de modelos debe resolverse")
        .model_snapshot_path("parakeet-tdt-v3")
        .expect("el modelo parakeet-tdt-v3 debe tener un pin de revisión");
    let preprocessor = model_dir.join("nemo128.onnx");
    std::fs::metadata(&preprocessor).unwrap_or_else(|e| {
        panic!(
            "requiere Parakeet: falta {} ({e}): provisiona Parakeet con `ai-voice-interconnector setup`",
            preprocessor.display()
        )
    });
}

/// La puerta del recurso precede a la construcción que carga los motores; un
/// estado de contrato nunca se emplea para la inferencia STT. El motor TTS usa el
/// mismo binario que `clone_state`: sin fijarlo, su resolución depende de que otra
/// prueba del proceso haya definido antes `QWEN3_TTS_BIN`, y una prueba ejecutada
/// sola o en otro orden recibe `model_missing`.
#[cfg(feature = "native-stt")]
fn resource_state() -> Arc<DaemonState> {
    require_parakeet();
    prepare_shared_env();
    let mut state = DaemonState::with_stores(
        VoiceStore::at(process_root().join("resource/voices")),
        SpeechStore::at(process_root().join("resource/speech")),
    )
    .expect("requiere modelos provisionados para cargar los motores del daemon");
    state.tts_engine.binary_path = Some(engine_binary());
    Arc::new(state)
}

/// Exige `model.safetensors` del snapshot del modelo Base de clonado: lo
/// provisiona `ai-voice-interconnector setup`.
fn require_base_model() {
    let model_dir = avi_store::ModelStore::new()
        .expect("la raíz de modelos debe resolverse")
        .model_snapshot_path("qwen3-tts-0.6b-base")
        .expect("el modelo qwen3-tts-0.6b-base debe tener un pin de revisión");
    let weights = model_dir.join("model.safetensors");
    std::fs::metadata(&weights).unwrap_or_else(|e| {
        panic!(
            "falta {} ({e}): provisiona el modelo Base con `ai-voice-interconnector setup`",
            weights.display()
        )
    });
}

/// Binario del motor en `engine-bundle/` del workspace.
fn bundled_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(if cfg!(windows) {
        "../../engine-bundle/qwen_tts.exe"
    } else {
        "../../engine-bundle/qwen_tts"
    })
}

/// Candado de las pruebas que usan el motor real. Todas comparten un único
/// residente (`clone_state`), que se relanza al cambiar de voz y atiende una
/// síntesis cada vez: ejecutadas en paralelo, una prueba corta la entrega de
/// otra o altera su audio. El candado las serializa; la prueba lo conserva
/// hasta que termina.
static ENGINE_EXCLUSIVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn engine_exclusive() -> tokio::sync::MutexGuard<'static, ()> {
    ENGINE_EXCLUSIVE.lock().await
}

/// Exige el binario del motor, salvo que `QWEN3_TTS_BIN` ya apunte a otro. Lo
/// deja `cargo xtask bootstrap`.
fn require_clone_binary() {
    if std::env::var_os("QWEN3_TTS_BIN").is_some() {
        return;
    }
    let binary = bundled_binary();
    assert!(
        binary.is_file(),
        "falta {}: aprovisiónalo con `cargo xtask bootstrap`",
        binary.display()
    );
}

#[tokio::test]
async fn health_matches_fixture() {
    // Los almacenes del estado deben anclarse bajo un directorio temporal propio
    // y no en el directorio de datos del usuario; se afirma antes de escribir.
    let tmp = process_root();
    let state = test_state();
    assert!(
        state.voice_store.root().starts_with(tmp),
        "raíz de voces fuera del temporal: {}",
        state.voice_store.root().display()
    );
    assert!(
        state.speech_store.root().starts_with(tmp),
        "raíz de habla fuera del temporal: {}",
        state.speech_store.root().display()
    );
    let (status, bytes) = send(get("/health")).await;
    assert_eq!(status, StatusCode::OK);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    let fixture_val = fixture("daemon_health.json");
    assert_eq!(actual["status"], fixture_val["status"]);
    assert_eq!(actual["warm"], fixture_val["warm"]);
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::DAEMON_SCHEMA_VERSION.to_string())
    );
    // Las claves aditivas `ct2` y `stt` no cambian `schema_version`.
    assert_eq!(actual["engine"], fixture_val["engine"]);
    // Sin sesión en vivo, la parada ordenada no tiene progreso que observar.
    assert_eq!(actual["session"], fixture_val["session"]);
    assert_eq!(actual["drain_progress"], fixture_val["drain_progress"]);
}

#[cfg(feature = "native-stt")]
#[tokio::test]
async fn transcribe_matches_fixture() {
    // Payload `{}` (campo audio_b64 ausente) → rama de error de campo ausente
    // diseñada a propósito (no un stub `transcription_pending`), con estado 400.
    let (status, bytes) = send(post_json("/transcribe", serde_json::json!({}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual, fixture("daemon_transcribe.json"));
}

/// Una petición válida a un estado sin motores no debe causar un panic ni
/// intentar cargar Parakeet: informa un fallo del estado de prueba.
#[cfg(feature = "native-stt")]
#[tokio::test]
async fn transcribe_contract_state_rejects_inference() {
    let audio = base64::engine::general_purpose::STANDARD.encode([0u8, 0u8]);
    let (status, bytes) = send(post_json(
        "/transcribe",
        serde_json::json!({
            "audio_b64": audio, "source_language": "es"
        }),
    ))
    .await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let body: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(body["reason"], "daemon_error");
}

/// `word_timestamps` es un booleano opcional: un valor no booleano es un error
/// de entrada antes de abrir el stream, igual que `denoise`.
#[cfg(feature = "native-stt")]
#[tokio::test]
async fn transcribe_non_boolean_word_timestamps_is_usage_error() {
    let audio = base64::engine::general_purpose::STANDARD.encode([0u8, 0u8]);
    let (status, bytes) = send(post_json(
        "/transcribe",
        serde_json::json!({
            "audio_b64": audio,
            "source_language": "es",
            "word_timestamps": "sí"
        }),
    ))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let body: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(body["reason"], "usage_error");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or("")
            .contains("word_timestamps"),
        "{body}"
    );
}

#[tokio::test]
async fn synthesize_empty_text_is_contract_error() {
    let (status, bytes) = send(post_json("/synthesize", serde_json::json!({ "text": "" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual, fixture("daemon_synthesize_empty.json"));
}

/// Texto un carácter más largo que el máximo: el daemon lo rechaza con 400 y
/// `text_too_long`.
#[tokio::test]
async fn synthesize_text_too_long_is_contract_error() {
    let (status, bytes) = send(post_json(
        "/synthesize",
        serde_json::json!({ "text": "a".repeat(avi_core::MAX_TEXT_LENGTH + 1) }),
    ))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual, fixture("daemon_synthesize_too_long.json"));
}

/// Con una sesión en vivo reservando los motores, las rutas que los usan se
/// rechazan de inmediato con `engines_reserved`, `/health` sigue respondiendo y,
/// al soltar la reserva, la petición vuelve a admitirse.
#[tokio::test]
async fn engines_reserved_rejects_engine_routes_while_a_session_holds_them() {
    prepare_shared_env();
    let state = Arc::new(contract_state(&process_root().join("engines_reserved")));
    let session = state
        .session_lease("sesion-de-prueba".to_string())
        .expect("la sesión reserva los motores");
    let expected = fixture("daemon_engines_reserved.json");

    let mut routes = vec!["/synthesize", "/dub", "/voices/clone"];
    if cfg!(feature = "native-stt") {
        routes.push("/transcribe");
    }
    if cfg!(feature = "native-translation") {
        routes.push("/translate");
    }
    for route in routes {
        let (status, bytes) = send_to(
            state.clone(),
            post_json(route, serde_json::json!({ "text": "" })),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{route}");
        let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
        assert_eq!(actual, expected, "{route}");
    }

    let (status, _) = send_to(state.clone(), get("/health")).await;
    assert_eq!(status, StatusCode::OK);

    drop(session);
    let (status, bytes) = send_to(
        state,
        post_json("/synthesize", serde_json::json!({ "text": "" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual, fixture("daemon_synthesize_empty.json"));
}

/// El texto se valida antes que los demás campos: un payload mínimo con texto
/// vacío recibe el error de contrato de texto vacío.
#[tokio::test]
async fn synthesize_minimal_payload_rejects_empty_text() {
    let (status, bytes) = send(post_json(
        "/synthesize",
        serde_json::json!({ "text": "", "voice": "default" }),
    ))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual, fixture("daemon_synthesize_empty.json"));
}

/// Temperatura fuera de rango (`0`): el stream NDJSON termina en error con
/// motivo `usage_error`, sin llegar a la síntesis.
#[tokio::test]
async fn synthesize_invalid_temperature_is_usage_error() {
    let (status, bytes) = send(post_json(
        "/synthesize",
        serde_json::json!({
            "text": "hola", "voice": "default",
            "source_language": "es", "target_language": "es",
            "temperature": 0.0
        }),
    ))
    .await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect();
    let final_event = events.last().expect("debe haber al menos un evento");
    assert_eq!(final_event["event"], Value::String("error".to_string()));
    assert_eq!(
        final_event["reason"],
        Value::String("usage_error".to_string())
    );
}

#[tokio::test]
async fn synthesize_emits_contract_ndjson_stream() {
    let (status, bytes) = send(post_json(
        "/synthesize",
        serde_json::json!({
            "text": "hola", "voice": "default",
            "source_language": "es", "target_language": "es"
        }),
    ))
    .await;
    assert_eq!(status, StatusCode::OK);

    // El cuerpo es NDJSON: una línea JSON por evento (started/progress/result|error).
    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect();
    assert!(!events.is_empty(), "debe haber al menos un evento");

    // Invariante de envelope: todo evento lleva el schema_version vigente del daemon.
    for e in &events {
        assert_eq!(
            e["schema_version"],
            Value::String(avi_core::json_emitter::DAEMON_SCHEMA_VERSION.to_string()),
            "todo evento NDJSON lleva schema_version"
        );
    }

    // Invariante: el primer evento es `started`.
    assert_eq!(
        events.first().unwrap()["event"],
        Value::String("started".to_string()),
        "el stream NDJSON debe comenzar con `started`"
    );

    assert_events_carry_no_human_text(&events);

    // Invariante: evento final `error` por falta de motor.
    // El estado de contrato no tiene binario del motor, así que el evento final
    // es `error` con `reason` `model_missing`. La síntesis real con audio
    // verdadero se verifica por separado contra el motor.
    let final_event = events.last().unwrap();
    assert_eq!(
        final_event["event"],
        Value::String("error".to_string()),
        "evento final insuficiente: {:?}",
        final_event
    );
    assert_eq!(
        final_event["reason"],
        Value::String("model_missing".to_string()),
        "evento final insuficiente: {:?}",
        final_event
    );
}

/// Audio largo (~22 s, concatenación de 4 corpus): Parakeet no necesita chunking VAD
/// (RTF ~0.11 lineal); se transcribe de una sola pasada y se verifica el texto unido.
#[cfg(feature = "native-stt")]
#[tokio::test]
#[ignore = "requiere Parakeet"]
async fn transcribe_long_audio_transcribes_in_one_pass() {
    let state = resource_state();
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../avi-stt/tests/assets");
    let corpus = [
        "corpus_synthesis_16k.wav",
        "corpus_watermark_16k.wav",
        "corpus_responses_16k.wav",
        "parakeet_sample_16k.wav",
    ];
    let mut pcm: Vec<i16> = Vec::new();
    for wav in corpus {
        let seg = avi_audio::load_wav_16k_mono_pcm(assets.join(wav))
            .expect("el WAV corpus debe cargarse");
        pcm.extend_from_slice(&seg);
    }
    assert!(
        pcm.len() > 240_000,
        "el audio concatenado debe superar los 15 s de una sola pasada"
    );

    let audio_bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (status, bytes) = send_to(
        state,
        post_json(
            "/transcribe",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio_bytes),
                "source_language": "es",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    let result = events.last().expect("el stream no está vacío");
    assert_eq!(result["event"], "result", "stream: {events:?}");
    assert_eq!(result["source_language"], "es");
    let text = result["text"].as_str().unwrap_or("");
    let norm = text.to_lowercase();
    // Frases de cada corpus que el modelo transcribe bien (el sintético
    // `sintesis` tiene pronunciación defectuosa → se usan palabras estables).
    // "hola" se descuenta: el fixture `parakeet_sample` es un saludo breve en
    // inglés y se transcribe en inglés correctamente, por lo que el español
    // "hola" no aparece en el texto unido aunque el resto del audio
    // (watermark/sintesis/respuestas) sí se transcribe en español. "voz" no
    // se exige estricta: "esténtesis" puede dropearla.
    for phrase in ["marca de agua", "usuario", "espajo"] {
        assert!(
            norm.contains(phrase),
            "el texto unido debe contener {:?}: {text:?}",
            phrase
        );
    }
}

/// Audio de ~80 s de voz real (PCM 16 kHz mono, ~3,4 MB de cuerpo en base64):
/// supera el límite de cuerpo por defecto de 2 MiB pero cabe en el tope de
/// transcripción de 300 s, así que `/transcribe` debe procesarlo y responder 200
/// con texto. Se usa voz y no silencio porque un audio sin voz emite el evento
/// `error` `empty_transcript`.
#[cfg(feature = "native-stt")]
#[tokio::test]
#[ignore = "requiere Parakeet"]
async fn transcribe_audio_over_default_body_limit_is_accepted() {
    let state = resource_state();
    let sample = avi_audio::load_wav_16k_mono_pcm(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../avi-stt/tests/assets/parakeet_sample_16k.wav"),
    )
    .expect("el WAV de muestra debe cargarse");
    let target_samples = 80 * 16_000;
    let mut pcm: Vec<i16> = Vec::with_capacity(target_samples + sample.len());
    while pcm.len() < target_samples {
        pcm.extend_from_slice(&sample);
    }
    let audio_bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (status, bytes) = send_to(
        state,
        post_json(
            "/transcribe",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio_bytes),
                "source_language": "es",
            }),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "cuerpo: {}",
        String::from_utf8_lossy(&bytes)
    );
    let events = ndjson_events(&bytes);
    let result = events.last().expect("el stream no está vacío");
    assert_eq!(result["event"], "result", "stream: {events:?}");
    assert!(
        !result["text"].as_str().unwrap_or("").is_empty(),
        "`text` no debe estar vacío: {result}"
    );
}

/// El orden de eventos de `/transcribe` sin limpieza: `started`, `progress`
/// de `transcribe` (con latidos del mismo `stage`) y `result` con el texto y el
/// idioma de origen.
#[cfg(feature = "native-stt")]
#[tokio::test]
#[ignore = "requiere Parakeet"]
async fn transcribe_emits_started_transcribe_result_in_order() {
    let state = resource_state();
    let pcm = avi_audio::load_wav_16k_mono_pcm(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../avi-stt/tests/assets/parakeet_sample_16k.wav"),
    )
    .expect("el WAV de muestra debe cargarse");
    let audio_bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (status, bytes) = send_to(
        state,
        post_json(
            "/transcribe",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio_bytes),
                "source_language": "es",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    assert_eq!(events.first().unwrap()["event"], "started");
    assert_eq!(events[1]["event"], "progress");
    assert_eq!(events[1]["stage"], "transcribe");
    for middle in &events[2..events.len() - 1] {
        assert_eq!(middle["event"], "heartbeat", "stream: {events:?}");
        assert_eq!(middle["stage"], "transcribe");
    }
    let result = events.last().unwrap();
    assert_eq!(result["event"], "result");
    assert_eq!(result["source_language"], "es");
    assert!(result["text"].is_string());
}

/// Con limpieza, `denoise` precede a `transcribe`: `started`, `progress`
/// `denoise` y luego `progress` `transcribe` y `result`.
#[cfg(all(feature = "native-stt", feature = "native-denoise"))]
#[tokio::test]
#[ignore = "requiere Parakeet y el modelo de limpieza"]
async fn transcribe_with_denoise_emits_denoise_before_transcribe() {
    let state = resource_state();
    let pcm = avi_audio::load_wav_16k_mono_pcm(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../avi-stt/tests/assets/parakeet_sample_16k.wav"),
    )
    .expect("el WAV de muestra debe cargarse");
    let audio_bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (status, bytes) = send_to(
        state,
        post_json(
            "/transcribe",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio_bytes),
                "source_language": "es",
                "denoise": true,
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    let stages: Vec<&str> = events
        .iter()
        .filter(|e| e["event"] == "progress")
        .map(|e| e["stage"].as_str().unwrap())
        .collect();
    assert_eq!(stages, ["denoise", "transcribe"], "stream: {events:?}");
    assert_eq!(events.last().unwrap()["event"], "result");
}

/// Un audio sin voz (3 s de ceros) emite un evento `error` con
/// `empty_transcript` y el mensaje común dentro del stream (HTTP 200), no un
/// resultado con texto vacío.
#[cfg(feature = "native-stt")]
#[tokio::test]
#[ignore = "requiere Parakeet"]
async fn transcribe_silence_emits_empty_transcript_event() {
    let state = resource_state();
    let silence = vec![0u8; 3 * 16_000 * 2];
    let (status, bytes) = send_to(
        state,
        post_json(
            "/transcribe",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&silence),
                "source_language": "es",
            }),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "cuerpo: {}",
        String::from_utf8_lossy(&bytes)
    );
    let events = ndjson_events(&bytes);
    let error = events.last().expect("el stream no está vacío");
    assert_eq!(error["event"], "error", "stream: {events:?}");
    assert_eq!(error["reason"], "empty_transcript");
    assert_eq!(error["message"], "No se reconoció voz en el audio.");
}

/// WAV PCM 16-bit mono 16 kHz de silencio con la duración indicada.
fn silent_wav(secs: u32) -> Vec<u8> {
    let data_len = secs * 16_000 * 2;
    let mut wav = Vec::<u8>::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&32_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(wav.len() + data_len as usize, 0);
    wav
}

/// Un cuerpo de más de 2 MiB con nombre de voz inválido se valida y responde 400
/// `invalid_voice_name`: el límite de cuerpo de la ruta no puede cortar antes con 413.
#[tokio::test]
async fn voices_clone_oversized_body_reports_invalid_name_not_413() {
    let oversized = vec![0u8; 3 * 1024 * 1024];
    let (status, bytes) = send(post_json(
        "/voices/clone",
        serde_json::json!({
            "name": "../invalid",
            "audio_b64": base64::engine::general_purpose::STANDARD.encode(&oversized),
        }),
    ))
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "cuerpo: {}",
        String::from_utf8_lossy(&bytes)
    );
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual["reason"], "invalid_voice_name");
}

/// Clonar sobre la voz de fábrica `default`, con o sin `force`, responde 400
/// `cannot_clone_default`: su contenido es el asset embebido.
#[tokio::test]
async fn voices_clone_factory_voice_is_rejected() {
    for force in [false, true] {
        let (status, bytes) = send(post_json(
            "/voices/clone",
            serde_json::json!({ "name": "default", "audio_b64": "", "force": force }),
        ))
        .await;
        assert_eq!(
            status,
            StatusCode::BAD_REQUEST,
            "force={force}, cuerpo: {}",
            String::from_utf8_lossy(&bytes)
        );
        let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
        assert_eq!(actual["reason"], "cannot_clone_default", "force={force}");
    }
}

/// Una referencia WAV de 31 s supera el tope de 30 s y se rechaza con 400
/// `audio_too_long` antes de buscar el modelo Base. El estado se construye sin
/// modelo Base para que la prueba no pueda lanzar el clonado real aunque el
/// modelo esté provisionado en el equipo.
#[tokio::test]
async fn voices_clone_reference_over_limit_is_audio_too_long() {
    let (status, bytes) = send_to(
        state_without_base_model(),
        post_json(
            "/voices/clone",
            serde_json::json!({
                "name": "long_reference",
                "force": true,
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(silent_wav(31)),
            }),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "cuerpo: {}",
        String::from_utf8_lossy(&bytes)
    );
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual["reason"], "audio_too_long");
}

/// El `started` de `/voices/clone` nombra la voz y no lleva texto humano: el
/// cliente es el dueño de los textos de fase, así que no hay `operation` ni
/// `message` que mostrar.
///
/// La emisión del `started` ocurre **antes** del trabajo pesado, así que la
/// prueba no necesita el motor: monta un estado con un modelo Base presente
/// —su contenido no se usa, porque el clonado acabará fallando— y lee el
/// primer evento del stream. Así la forma de `started` de esta ruta queda
/// verificada fuera de la puerta que exige el modelo provisioned.
#[tokio::test]
async fn voices_clone_started_event_names_the_voice_without_human_text() {
    let tmp = tempfile::Builder::new()
        .prefix("avi_daemon_clone_operation_")
        .tempdir()
        .expect("directorio temporal del estado");
    let mut state = DaemonState::for_contract_tests(
        VoiceStore::at(tmp.path().join("voices")),
        SpeechStore::at(tmp.path().join("speech")),
    )
    .expect("daemon state");
    // El modelo Base solo tiene que estar *presente*: el handler lo comprueba
    // antes de abrir el stream y, con el clonado fallando después, el
    // `started` ya salió.
    state.tts_engine.base_model_dir = Some(tmp.path().join("base-model"));
    let state = Arc::new(state);

    // Un WAV mínimo y válido: la cabecera se lee antes del modelo.
    let audio_b64 = base64::engine::general_purpose::STANDARD.encode(minimal_wav());
    let (status, bytes) = send_to(
        state,
        post_json(
            "/voices/clone",
            serde_json::json!({
                "name": "viva_clonacion",
                "force": true,
                "audio_b64": audio_b64,
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "el handler abre el stream");

    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect();
    assert!(!events.is_empty(), "debe haber al menos un evento");
    let started = &events[0];
    assert_eq!(
        started["event"],
        Value::String("started".to_string()),
        "el stream debe comenzar con `started`"
    );
    assert_events_carry_no_human_text(&events);
    assert_eq!(
        started["name"],
        Value::String("viva_clonacion".to_string()),
        "`started` nombra la voz"
    );
}

/// Sin limpieza, un clonado que falla emite `started`, el `progress` de
/// `clone` y el `error` final; nunca `denoise` ni `save`, que solo se anuncian
/// cuando esa etapa empieza.
#[tokio::test]
async fn voices_clone_without_denoise_emits_started_clone_then_error() {
    let tmp = tempfile::Builder::new()
        .prefix("avi_daemon_clone_order_")
        .tempdir()
        .expect("directorio temporal del estado");
    let mut state = DaemonState::for_contract_tests(
        VoiceStore::at(tmp.path().join("voices")),
        SpeechStore::at(tmp.path().join("speech")),
    )
    .expect("daemon state");
    // El modelo Base solo tiene que estar presente: el clonado falla después.
    state.tts_engine.base_model_dir = Some(tmp.path().join("base-model"));
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/voices/clone",
            serde_json::json!({
                "name": "orden_clonacion",
                "force": true,
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(minimal_wav()),
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    let sequence: Vec<(&str, Option<&str>)> = events
        .iter()
        .filter(|e| e["event"] != "heartbeat")
        .map(|e| (e["event"].as_str().unwrap(), e["stage"].as_str()))
        .collect();
    assert_eq!(
        sequence,
        [
            ("started", None),
            ("progress", Some("clone")),
            ("error", None)
        ],
        "stream: {events:?}"
    );
}

/// Las validaciones baratas de `/transcribe` responden en JSON plano y con el
/// HTTP de siempre, antes de abrir el stream.
#[cfg(feature = "native-stt")]
#[tokio::test]
async fn transcribe_cheap_validations_answer_before_the_stream() {
    let audio = base64::engine::general_purpose::STANDARD.encode([0u8, 0u8]);
    let too_long = base64::engine::general_purpose::STANDARD.encode(vec![
        0u8;
        (avi_core::MAX_TRANSCRIBE_AUDIO_SECS
            as usize
            + 1)
            * 16_000
            * 2
    ]);
    for (body, reason) in [
        (
            serde_json::json!({ "audio_b64": "no es base64!", "source_language": "es" }),
            "invalid_audio",
        ),
        (
            serde_json::json!({ "audio_b64": audio, "source_language": "fr" }),
            "usage_error",
        ),
        (
            serde_json::json!({ "audio_b64": too_long, "source_language": "es" }),
            "audio_too_long",
        ),
    ] {
        let (status, bytes) = send(post_json("/transcribe", body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "razón esperada: {reason}");
        let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON plana");
        assert_eq!(actual["reason"], reason);
    }
}

/// Toda respuesta del daemon, de error o de `/health`, lleva la cabecera
/// `x-schema-version` con la versión del protocolo.
#[tokio::test]
async fn every_response_carries_the_schema_version_header() {
    let expected = avi_core::json_emitter::DAEMON_SCHEMA_VERSION;
    for request in [
        get("/health"),
        get("/ruta-inexistente"),
        post_json("/synthesize", serde_json::json!({})),
    ] {
        let response = build_router_with_state(test_state())
            .oneshot(request)
            .await
            .expect("el router debe responder");
        assert_eq!(
            response
                .headers()
                .get("x-schema-version")
                .and_then(|v| v.to_str().ok()),
            Some(expected)
        );
    }
}

/// Invariante del protocolo: los eventos del stream no llevan texto humano. El
/// cliente es el dueño de los textos de fase, así que `started` no nombra la
/// operación y ningún `progress` lleva `message` ni un `percent` inerte; solo
/// la etapa en `stage`. Los eventos `transcript` y `translation` llevan texto
/// del usuario, no de interfaz: exactamente las claves `event`, `text` y
/// `schema_version`.
fn assert_events_carry_no_human_text(events: &[Value]) {
    for e in events {
        match e["event"].as_str() {
            Some("transcript") | Some("translation") => {
                let mut keys: Vec<&str> = e
                    .as_object()
                    .expect("el evento es un objeto")
                    .keys()
                    .map(String::as_str)
                    .collect();
                keys.sort_unstable();
                assert_eq!(
                    keys,
                    ["event", "schema_version", "text"],
                    "forma de `transcript` y `translation`: {e:?}"
                );
                assert!(e["text"].is_string(), "`text` es una cadena: {e:?}");
            }
            Some("started") => {
                assert!(
                    e.get("operation").is_none(),
                    "`started` sin `operation`: {e:?}"
                );
                assert!(e.get("message").is_none(), "`started` sin `message`: {e:?}");
            }
            Some("progress") => {
                assert!(
                    e.get("message").is_none(),
                    "`progress` sin `message`: {e:?}"
                );
                assert!(
                    e.get("percent").is_none(),
                    "`progress` sin `percent`: {e:?}"
                );
            }
            _ => {}
        }
    }
}

/// Un WAV de un segundo de silencio: la cabecera que el handler mide antes
/// de buscar el modelo.
fn minimal_wav() -> Vec<u8> {
    let samples: Vec<i16> = vec![0; 16_000];
    let samples = samples
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect::<Vec<u8>>();
    let mut wav = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&16_000u32.to_le_bytes()); // frecuencia
    wav.extend_from_slice(&32_000u32.to_le_bytes()); // bytes por segundo
    wav.extend_from_slice(&2u16.to_le_bytes()); // alineación
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits por muestra
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(samples.len() as u32).to_le_bytes());
    wav.extend_from_slice(&samples);
    wav
}

/// Warm-on-clone: `POST /voices/clone` por daemon sirve un stream
/// NDJSON (`started` → latidos → `result`), y el evento final conserva
/// `precomputed: true` («precarga en caliente iniciada»; la completitud se
/// refleja en `/health`). Con `force` sobre una voz que ya tiene locuciones,
/// las borra con su contenido anterior y las informa en `removed_speech`. El
/// test solo pasa si la secuencia completa llega hasta el final.
/// Requiere el modelo Base de clonado: sin él el handler retorna
/// `model_missing` en vez de clonar.
#[tokio::test]
#[ignore = "requiere el modelo Base de clonado y el binario del motor"]
async fn voices_clone_daemon_precomputed_true() {
    require_base_model();
    let _engine = engine_exclusive().await;
    require_clone_binary();
    let wav = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../avi-stt/tests/assets/parakeet_sample_16k.wav");
    let audio_bytes = std::fs::read(&wav).expect("el WAV de muestra debe leerse");
    let name = format!("clone_warm_{}", std::process::id());
    // Voz previa con una locución grabada con su contenido.
    let seed_state = clone_state();
    let fixtures = tempfile::tempdir().expect("directorio temporal");
    let previous = fixtures.path().join("previa.qvoice");
    std::fs::write(&previous, avi_store::test_support::profile_bytes(7))
        .expect("escribir fixture qvoice");
    avi_store::replace_voice(
        &seed_state.voice_store,
        &seed_state.speech_store,
        &vn(&name),
        &previous,
    )
    .expect("registrar la voz previa");
    let reference = seed_state
        .voice_store
        .resolve(&vn(&name))
        .expect("resolver la voz previa");
    avi_store::persist_locution(
        &seed_state.voice_store,
        &seed_state.speech_store,
        reference.as_ref(),
        &vn(&name),
        &avi_store::Label::parse("saludo").unwrap(),
        "Hola",
        &wav,
        avi_store::CollisionPolicy::Fail,
    )
    .expect("guardar la locución previa");
    let (status, bytes) = send_to(
        clone_state(),
        post_json(
            "/voices/clone",
            serde_json::json!({
                "name": name,
                "force": true,
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio_bytes),
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // El cuerpo es NDJSON: una línea JSON por evento.
    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect();
    // Un clonado con éxito deja en segundo plano una precarga que arranca el
    // motor residente; se espera a que termine y se detiene el residente antes
    // de las aserciones para que no sobreviva al proceso de pruebas.
    if events.last().is_some_and(|e| e["event"] == "result") {
        let state = clone_state();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        while matches!(*state.warm.read().unwrap(), WarmState::Warming) {
            assert!(
                std::time::Instant::now() < deadline,
                "la precarga del clon no terminó en 300 s"
            );
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        }
        state.tts_engine.shutdown();
    }
    assert!(!events.is_empty(), "debe haber al menos un evento");
    // Invariante de envelope: todo evento lleva el schema_version vigente del daemon.
    for e in &events {
        assert_eq!(
            e["schema_version"],
            Value::String(avi_core::json_emitter::DAEMON_SCHEMA_VERSION.to_string()),
            "todo evento NDJSON lleva schema_version"
        );
    }
    // Aceptación inmediata: el primer evento es `started` con el nombre.
    assert_eq!(
        events.first().unwrap()["event"],
        Value::String("started".to_string()),
        "el stream debe comenzar con `started`"
    );
    assert_events_carry_no_human_text(&events);
    assert_eq!(events.first().unwrap()["name"], Value::String(name.clone()));
    // Evento final `result` con la forma contractual actual (`precomputed: true`).
    let final_event = events.last().unwrap();
    assert_eq!(
        final_event["event"],
        Value::String("result".to_string()),
        "el stream debe terminar con `result`: {:?}",
        final_event
    );
    assert_eq!(final_event["name"], Value::String(name.clone()));
    assert_eq!(final_event["precomputed"], Value::Bool(true));
    assert_eq!(final_event["removed_speech"], serde_json::json!(["saludo"]));
    assert!(
        !seed_state.speech_store.voice_dir(&vn(&name)).exists(),
        "las locuciones del contenido anterior se borran"
    );
    // La precarga sigue en segundo plano tras el `result`, así que el clonado
    // no la anuncia como etapa.
    assert!(
        !events
            .iter()
            .any(|e| e["event"] == "progress" && e["stage"] == "warmup"),
        "el clonado no emite `progress{{warmup}}`: {events:?}"
    );
    // Intermedios: solo latidos o progreso (nunca un segundo `started`/`result`).
    if events.len() > 2 {
        for e in &events[1..events.len() - 1] {
            let ev = e["event"].as_str().unwrap_or("");
            assert!(
                ev == "heartbeat" || ev == "progress",
                "evento intermedio debe ser latido o progreso: {:?}",
                e
            );
        }
    }
    // Sin limpieza solo se anuncian el clonado y el guardado, en ese orden.
    let stages: Vec<&str> = events
        .iter()
        .filter(|e| e["event"] == "progress")
        .map(|e| e["stage"].as_str().unwrap())
        .collect();
    assert_eq!(stages, ["clone", "save"], "stream: {events:?}");
    let state = clone_state();
    let _ = avi_store::remove_voice(&state.voice_store, &state.speech_store, &vn(&name));
}

/// Con `denoise`, el clonado anuncia sus etapas en el orden `denoise`, `clone`,
/// `save` y termina en `result`.
#[cfg(feature = "native-denoise")]
#[tokio::test]
#[ignore = "requiere el modelo Base de clonado, el modelo de limpieza y el binario del motor"]
async fn voices_clone_with_denoise_emits_denoise_clone_save_result_in_order() {
    require_base_model();
    let _engine = engine_exclusive().await;
    require_clone_binary();
    let wav = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../avi-stt/tests/assets/parakeet_sample_16k.wav");
    let audio_bytes = std::fs::read(&wav).expect("el WAV de muestra debe leerse");
    let name = format!("clone_denoise_{}", std::process::id());
    let (status, bytes) = send_to(
        clone_state(),
        post_json(
            "/voices/clone",
            serde_json::json!({
                "name": name,
                "force": true,
                "denoise": true,
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio_bytes),
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    // La precarga en segundo plano arranca el motor residente: se espera y se
    // detiene antes de las aserciones para que no sobreviva a la prueba.
    let state = clone_state();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
    while matches!(*state.warm.read().unwrap(), WarmState::Warming) {
        assert!(
            std::time::Instant::now() < deadline,
            "la precarga del clon no terminó en 300 s"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    state.tts_engine.shutdown();
    let stages: Vec<&str> = events
        .iter()
        .filter(|e| e["event"] == "progress")
        .map(|e| e["stage"].as_str().unwrap())
        .collect();
    assert_eq!(stages, ["denoise", "clone", "save"], "stream: {events:?}");
    assert_eq!(events.last().unwrap()["event"], "result");
    let _ = avi_store::remove_voice(&state.voice_store, &state.speech_store, &vn(&name));
}

/// Una referencia WAV truncada (la cabecera declara más datos de los que hay)
/// pasa la validación por decodificación, igual que la acepta el motor, y el
/// clonado procede: el flujo termina con el evento `result`, no con un error
/// `invalid_audio`.
/// Requiere el modelo Base de clonado: sin él el handler responde
/// `model_missing` antes de llegar a la carga del audio.
#[tokio::test]
#[ignore = "requiere el modelo Base de clonado"]
async fn voices_clone_truncated_wav_passes_validation() {
    require_base_model();
    // WAV PCM 16-bit mono 16 kHz: cabecera de 44 bytes que declara 3200 bytes de
    // datos y solo 1000 presentes.
    let mut wav = Vec::<u8>::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + 3200).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&32_000u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&3200u32.to_le_bytes());
    wav.extend_from_slice(&[0u8; 1000]);
    let name = format!("clone_truncated_{}", std::process::id());
    let (status, bytes) = send(post_json(
        "/voices/clone",
        serde_json::json!({
            "name": name,
            "force": true,
            "audio_b64": base64::engine::general_purpose::STANDARD.encode(&wav),
        }),
    ))
    .await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect();
    let last = events.last().expect("el stream no debe estar vacío");
    assert_eq!(
        last["event"],
        Value::String("result".to_string()),
        "la referencia truncada debe clonarse; stream: {events:?}"
    );
    let state = test_state();
    let _ = avi_store::remove_voice(&state.voice_store, &state.speech_store, &vn(&name));
}

/// Warm-voice configurable: `run_daemon_server` con una `--warm-voice`
/// inexistente aborta con `StartupError::WarmVoiceMissing`, porque la voz se
/// valida antes de enlazar y de cargar modelos (por eso esta prueba no
/// necesita modelos provisionados), y una voz existente pasa la validación de
/// arranque. La rama de aceptación se verifica sobre el mismo predicado que
/// usa la guarda (`exists(...)`): arrancar el servidor real
/// con voz válida bloquearía sirviendo, así que no se invoca.
#[tokio::test]
async fn warm_voice_rejected_before_bind_and_acceptance() {
    // Guarda de arranque: voz inexistente → Err antes del bind.
    let addr: std::net::SocketAddr = "127.0.0.1:0".parse().unwrap();
    let nonexistent_voice = format!("warm_nonexistent_{}", std::process::id());
    let dir = tempfile::tempdir().expect("directorio temporal");
    let tmp = dir.path();
    let res = avi_daemon::run_daemon_server(
        addr,
        vn(&nonexistent_voice),
        VoiceStore::at(tmp.join("voices")),
        SpeechStore::at(tmp.join("speech")),
        None,
    )
    .await;
    let err = res.expect_err("una --warm-voice inexistente debe abortar el arranque");
    assert_eq!(
        err.downcast_ref::<avi_daemon::StartupError>(),
        Some(&avi_daemon::StartupError::WarmVoiceMissing {
            voice: nonexistent_voice.clone()
        })
    );
    assert!(
        err.to_string().contains("--warm-voice"),
        "el error de arranque debe mencionar --warm-voice: {err}"
    );

    // Aceptación: una voz existente satisface el predicado de la guarda.
    let ok_dir = tempfile::tempdir().expect("directorio temporal");
    let store = VoiceStore::at(ok_dir.path().join("voices"));
    let qvoice = ok_dir.path().join("warm_ok.qvoice");
    std::fs::write(&qvoice, avi_store::test_support::profile_bytes(8))
        .expect("escribir fixture qvoice");
    let name = format!("warm_ok_{}", std::process::id());
    avi_store::replace_voice(
        &store,
        &SpeechStore::at(ok_dir.path().join("speech")),
        &vn(&name),
        &qvoice,
    )
    .expect("registrar voz de prueba");
    assert!(
        store.exists(&vn(&name)).expect("resolver la voz de prueba"),
        "la voz registrada debe pasar la validación de --warm-voice"
    );
    // Una carpeta sin `reference.qvoice` ya no es una voz: la purga de
    // `ensure_initialized` la elimina al abrir el almacén, así que no pasa
    // la validación de --warm-voice.
    std::fs::create_dir_all(store.root().join("sin_ref"))
        .expect("registrar una carpeta sin referencia");
    assert!(
        !store
            .exists(&vn("sin_ref"))
            .expect("resolver la carpeta sin referencia"),
        "una carpeta sin perfil no es una voz y no debe pasar la validación de --warm-voice"
    );
}

/// Puerto ocupado: `run_daemon_server` devuelve `StartupError::PortInUse` con
/// el puerto pedido sin necesitar modelos aprovisionados.
#[tokio::test]
async fn port_in_use_fails_before_loading_models() {
    let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("ocupar un puerto");
    let busy = holder.local_addr().unwrap();
    let dir = tempfile::tempdir().expect("directorio temporal");
    let err = avi_daemon::run_daemon_server(
        busy,
        vn("default"),
        VoiceStore::at(dir.path().join("voices")),
        SpeechStore::at(dir.path().join("speech")),
        None,
    )
    .await
    .expect_err("un puerto ocupado debe abortar el arranque");
    assert_eq!(
        err.downcast_ref::<avi_daemon::StartupError>(),
        Some(&avi_daemon::StartupError::PortInUse { port: busy.port() })
    );
}

/// La supervisión no reintenta un fallo previo a estar listo: con el puerto
/// ocupado, `run_supervised` con `--auto-restart` devuelve `PortInUse`.
#[tokio::test]
async fn supervised_startup_failure_is_terminal() {
    let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("ocupar un puerto");
    let busy = holder.local_addr().unwrap();
    let dir = tempfile::tempdir().expect("directorio temporal");
    let err = avi_daemon::run_supervised(
        busy,
        true,
        3,
        vn("default"),
        VoiceStore::at(dir.path().join("voices")),
        SpeechStore::at(dir.path().join("speech")),
        None,
    )
    .await
    .expect_err("un puerto ocupado debe abortar la supervisión");
    assert_eq!(
        err.downcast_ref::<avi_daemon::StartupError>(),
        Some(&avi_daemon::StartupError::PortInUse { port: busy.port() })
    );
}

/// Proceso de larga vida distinto del de la prueba; muere al soltarse, también
/// si la prueba falla.
struct Sleeper(std::process::Child);

impl Sleeper {
    fn spawn() -> Self {
        #[cfg(windows)]
        let child = std::process::Command::new("ping")
            .args(["-n", "120", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn();
        #[cfg(not(windows))]
        let child = std::process::Command::new("sleep").arg("120").spawn();
        Self(child.expect("lanzar el proceso de larga vida"))
    }
}

impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Las pruebas del binario comparten la raíz de datos (`AVI_DATA_DIR`) y con
/// ella `daemon.pid`, que reescribe el registro de cualquier estado cuyo motor
/// lance un residente real al anotarlo y al anularlo. La prueba que afirma que
/// el pidfile no cambia y las que lanzan un residente real se serializan con
/// este cerrojo; si no, una escritura del residente entre sus dos lecturas la
/// haría fallar.
static REGISTRY_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Toma el cerrojo de `daemon.pid` del binario de pruebas.
async fn lock_registry() -> tokio::sync::MutexGuard<'static, ()> {
    REGISTRY_LOCK.lock().await
}

/// Un segundo daemon no puede registrar un pidfile que ya pertenece a uno vivo
/// con identidad coincidente: falla nombrando al otro daemon, sin modificarlo.
/// La comprobación del registro no necesita cargar modelos.
#[tokio::test]
async fn second_daemon_is_rejected_while_a_live_one_is_registered() {
    let _registry = lock_registry().await;
    prepare_shared_env();
    let data_dir = process_root().join("data");
    std::fs::create_dir_all(&data_dir).expect("crear la raíz de datos de la prueba");

    let peer = Sleeper::spawn();
    let peer_pid = peer.0.id();
    let peer_file = avi_process::registry::PidFile {
        pid: peer_pid,
        addr: Some("127.0.0.1:1".to_string()),
        started_at: None,
        resident_pid: 0,
        identity: Some(
            avi_process::process_identity(peer_pid).expect("observar la identidad del otro daemon"),
        ),
        resident_identity: None,
        resident_port: None,
    };
    avi_process::registry::write_pid_file(&data_dir, &peer_file).expect("registrar al otro daemon");
    let pidfile_before = std::fs::read(avi_process::registry::pid_path(&data_dir)).unwrap();

    let registry = avi_daemon::registry::DaemonRegistry::new(data_dir.clone());
    let err = registry
        .register_daemon(&"127.0.0.1:0".parse().unwrap())
        .expect_err("con otro daemon vivo registrado el registro debe fallar");
    assert!(
        err.to_string().contains(&peer_pid.to_string()),
        "el fallo debe nombrar al otro daemon: {err}"
    );
    let pidfile_after = std::fs::read(avi_process::registry::pid_path(&data_dir)).unwrap();
    let _ = std::fs::remove_file(avi_process::registry::pid_path(&data_dir));
    assert_eq!(
        pidfile_before, pidfile_after,
        "el pidfile del daemon vivo no se modifica"
    );
}

/// Envía `body` a `/translate` y afirma 400 con `usage_error`: la validación de
/// los campos corre antes de tocar el modelo, sin CT2 ni TCP.
#[cfg(feature = "native-translation")]
async fn assert_translate_usage_error(body: Value) {
    let (status, bytes) = send(post_json("/translate", body.clone())).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "cuerpo: {body}");
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual["reason"], Value::String("usage_error".to_string()));
}

/// Un idioma fuera de `es`/`en` vía IPC → 400 con `usage_error`.
#[cfg(feature = "native-translation")]
#[tokio::test]
async fn translate_unknown_language_returns_usage_error() {
    assert_translate_usage_error(serde_json::json!({
        "text": "Bonjour", "source_language": "fr", "target_language": "de"
    }))
    .await;
}

/// `es-latam` no pertenece al vocabulario del daemon → 400 con `usage_error`.
#[cfg(feature = "native-translation")]
#[tokio::test]
async fn translate_es_latam_returns_usage_error() {
    assert_translate_usage_error(serde_json::json!({
        "text": "Hola", "source_language": "es-latam", "target_language": "es"
    }))
    .await;
}

/// Un idioma ausente o enviado con una clave alias (`from`/`to`, `source`/`target`)
/// → 400 con `usage_error`.
#[cfg(feature = "native-translation")]
#[tokio::test]
async fn translate_missing_or_aliased_language_returns_usage_error() {
    for body in [
        serde_json::json!({ "text": "Hola", "target_language": "en" }),
        serde_json::json!({ "text": "Hola", "source_language": "es" }),
        serde_json::json!({ "text": "Hola", "from": "es", "to": "en" }),
        serde_json::json!({ "text": "Hola", "source": "es", "target": "en" }),
    ] {
        assert_translate_usage_error(body).await;
    }
}

/// Con el mismo idioma de origen y destino la vía daemon devuelve el texto
/// intacto y los idiomas bajo las claves `source_language`/`target_language`.
#[cfg(feature = "native-translation")]
#[tokio::test]
async fn translate_same_language_passthrough_returns_intact_text() {
    let (status, bytes) = send(post_json(
        "/translate",
        serde_json::json!({ "text": "Hola", "source_language": "es", "target_language": "es" }),
    ))
    .await;
    assert_eq!(status, StatusCode::OK);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual["translated"], Value::String("Hola".to_string()));
    assert_eq!(actual["source_language"], Value::String("es".to_string()));
    assert_eq!(actual["target_language"], Value::String("es".to_string()));
}

/// `/synthesize` rechaza con `usage_error` (400 plano) un campo ausente, un
/// idioma `es-latam`, una clave alias (`from`/`to`) y un tipo inválido en
/// `voice` o `temperature`.
#[tokio::test]
async fn synthesize_invalid_fields_return_usage_error() {
    let valid = serde_json::json!({
        "text": "hola", "voice": "default",
        "source_language": "es", "target_language": "es"
    });
    let mut cases: Vec<Value> = Vec::new();
    for missing in ["voice", "source_language", "target_language"] {
        let mut body = valid.clone();
        body.as_object_mut().unwrap().remove(missing);
        cases.push(body);
    }
    for (key, value) in [
        ("source_language", serde_json::json!("es-latam")),
        ("target_language", serde_json::json!("es-latam")),
        ("voice", serde_json::json!(7)),
        ("temperature", serde_json::json!("alta")),
        ("seed", serde_json::json!("x")),
        ("seed", serde_json::json!(-1)),
        ("seed", serde_json::json!(2147483648u64)),
    ] {
        let mut body = valid.clone();
        body[key] = value;
        cases.push(body);
    }
    cases.push(serde_json::json!({
        "text": "hola", "voice": "default", "from": "es", "to": "es"
    }));
    for body in cases {
        let (status, bytes) = send(post_json("/synthesize", body.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "cuerpo: {body}");
        let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
        assert_eq!(
            actual["reason"],
            Value::String("usage_error".to_string()),
            "cuerpo: {body}"
        );
    }
}

/// `/dub` rechaza con `usage_error` (400 plano) un campo ausente, un idioma
/// `es-latam`, una clave alias (`from`/`to`) y un tipo inválido en `voice` o
/// `temperature`. Los campos se validan antes de medir o procesar el audio.
#[tokio::test]
async fn dub_invalid_fields_return_usage_error() {
    let valid = serde_json::json!({
        "audio_b64": base64::engine::general_purpose::STANDARD.encode([0u8; 4]),
        "voice": "default",
        "source_language": "es", "target_language": "es"
    });
    let mut cases: Vec<Value> = Vec::new();
    for missing in ["voice", "source_language", "target_language"] {
        let mut body = valid.clone();
        body.as_object_mut().unwrap().remove(missing);
        cases.push(body);
    }
    for (key, value) in [
        ("source_language", serde_json::json!("es-latam")),
        ("target_language", serde_json::json!("es-latam")),
        ("voice", serde_json::json!(7)),
        ("temperature", serde_json::json!("alta")),
    ] {
        let mut body = valid.clone();
        body[key] = value;
        cases.push(body);
    }
    let mut aliased = valid.clone();
    let object = aliased.as_object_mut().unwrap();
    object.remove("source_language");
    object.remove("target_language");
    object.insert("from".into(), serde_json::json!("es"));
    object.insert("to".into(), serde_json::json!("es"));
    cases.push(aliased);
    for body in cases {
        let (status, bytes) = send(post_json("/dub", body.clone())).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "cuerpo: {body}");
        let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
        assert_eq!(
            actual["reason"],
            Value::String("usage_error".to_string()),
            "cuerpo: {body}"
        );
    }
}

/// `/dub` emite un stream NDJSON que empieza por `started` y cuyos eventos no
/// llevan texto humano: el cliente es el dueño de los textos de fase.
///
/// El motor TTS y la voz deben figurar como
/// presentes para que `/dub` abra el stream; sus rutas ficticias impiden lanzar
/// el motor real si la transcripción llega a la síntesis.
///
/// Sin `native-stt`, `/dub` responde `stt_unsupported` en JSON plano antes de
/// abrir el stream: esta prueba solo corre localmente con ese feature, no en la
/// CI sin features. El `started` sale antes de la transcripción y el estado de
/// contrato no carga Parakeet.
#[cfg(feature = "native-stt")]
#[tokio::test]
async fn dub_emits_contract_ndjson_stream_without_human_text() {
    let tmp = tempfile::tempdir().expect("directorio temporal del estado");
    let mut state = contract_state(tmp.path());
    let missing_engine = tmp.path().join("motor-inexistente");
    state.tts_engine.binary_path = Some(missing_engine.clone());
    state.tts_engine.base_model_dir = Some(missing_engine);
    let voice = "default";
    assert!(
        state
            .voice_store
            .exists(&vn(voice))
            .expect("inicializar las voces de fábrica"),
        "la voz predeterminada debe existir"
    );

    let pcm: Vec<u8> = vec![0i16; 16_000]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/dub",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&pcm),
                "source_language": "es",
                "target_language": "es",
                "voice": voice,
            }),
        ),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "cuerpo: {}",
        String::from_utf8_lossy(&bytes)
    );

    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let events: Vec<Value> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect();
    assert!(!events.is_empty(), "debe haber al menos un evento");

    // Invariante de envelope: todo evento lleva el schema_version vigente del daemon.
    for e in &events {
        assert_eq!(
            e["schema_version"],
            Value::String(avi_core::json_emitter::DAEMON_SCHEMA_VERSION.to_string()),
            "todo evento NDJSON lleva schema_version"
        );
    }

    // Invariante: el primer evento es `started`, y ningún evento lleva texto
    // humano.
    let first = events.first().expect("debe haber un primer evento");
    assert_eq!(
        first["event"],
        Value::String("started".to_string()),
        "el stream NDJSON debe comenzar con `started`"
    );
    assert_events_carry_no_human_text(&events);
    let last = events.last().expect("debe haber un evento final");
    assert_eq!(last["reason"], "daemon_error");
}

/// `/voices/clone` rechaza con `usage_error` un `force` que no es booleano.
#[tokio::test]
async fn voices_clone_non_boolean_force_returns_usage_error() {
    let (status, bytes) = send(post_json(
        "/voices/clone",
        serde_json::json!({ "name": "voz-prueba", "audio_b64": "AAAA", "force": "si" }),
    ))
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual["reason"], Value::String("usage_error".to_string()));
}

/// `/dub` procesa el mismo PCM ruidoso con y sin Denoise, transcribe, traduce
/// y entrega el audio doblado por eventos `audio` en ambos casos.
/// Usa el router con motores reales, no un proceso daemon HTTP independiente.
#[cfg(all(
    feature = "native-stt",
    feature = "native-translation",
    feature = "native-denoise"
))]
#[tokio::test]
#[ignore = "requiere Parakeet, DPDFNet y el binario del motor Qwen3-TTS"]
async fn dub_control_and_denoise_deliver_audio_events() {
    let _registry = lock_registry().await;
    let _engine = engine_exclusive().await;
    require_clone_binary();
    let state = resource_state();
    let input =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../denoise/tests/data/voz_noisy.wav");
    let pcm = avi_audio::load_wav_16k_mono_pcm(input).expect("WAV ruidoso válido");
    let audio: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    for denoise in [false, true] {
        let (status, bytes) = send_to(
            state.clone(),
            post_json(
                "/dub",
                serde_json::json!({
                    "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio),
                    "source_language": "es",
                    "target_language": "en",
                    "voice": "default",
                    "denoise": denoise,
                }),
            ),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "respuesta: {}",
            String::from_utf8_lossy(&bytes)
        );
        let events = ndjson_events(&bytes);
        let result = events.last().expect("debe haber evento final");
        assert_eq!(result["event"], "result", "evento final: {result:?}");
        assert_eq!(result["status"], "dubbed");
        assert!(!result["text"].as_str().unwrap_or("").is_empty());
        assert!(!result["translated"].as_str().unwrap_or("").is_empty());
        if denoise {
            assert!(
                events
                    .iter()
                    .any(|event| { event["event"] == "heartbeat" && event["stage"] == "denoise" }),
                "Denoise prolongado debe mantener vivo el stream"
            );
        }
        let pcm = delivered_pcm(&events);
        assert!(!pcm.is_empty(), "el doblaje no debe estar vacío");
    }
}

/// Con dos doblajes con limpieza a la vez, el que espera su turno anuncia
/// `progress` de `denoise_queue` (con latidos mientras espera) y termina en
/// `result`, igual que el que tomó el turno.
#[cfg(all(
    feature = "native-stt",
    feature = "native-translation",
    feature = "native-denoise"
))]
#[tokio::test]
#[ignore = "requiere Parakeet, DPDFNet y el binario del motor Qwen3-TTS"]
async fn dub_waiting_for_the_denoise_turn_announces_denoise_queue() {
    let _registry = lock_registry().await;
    let _engine = engine_exclusive().await;
    require_clone_binary();
    let state = resource_state();
    let input =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../denoise/tests/data/voz_noisy.wav");
    let pcm = avi_audio::load_wav_16k_mono_pcm(input).expect("WAV ruidoso válido");
    let audio: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let request = || {
        post_json(
            "/dub",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio),
                "source_language": "es",
                "target_language": "es",
                "voice": "default",
                "denoise": true,
            }),
        )
    };
    let ((status_a, bytes_a), (status_b, bytes_b)) = tokio::join!(
        send_to(state.clone(), request()),
        send_to(state.clone(), request())
    );
    assert_eq!(status_a, StatusCode::OK);
    assert_eq!(status_b, StatusCode::OK);
    let streams = [ndjson_events(&bytes_a), ndjson_events(&bytes_b)];
    let queued = streams
        .iter()
        .filter(|events| {
            events
                .iter()
                .any(|e| e["event"] == "progress" && e["stage"] == "denoise_queue")
        })
        .count();
    assert_eq!(queued, 1, "solo el segundo doblaje espera turno");
    for events in &streams {
        assert_eq!(events.last().unwrap()["event"], "result", "{events:?}");
    }
}

// ─── síntesis con el motor real ─────────────────────────────────────────

/// Eventos NDJSON de un cuerpo de respuesta.
fn ndjson_events(bytes: &[u8]) -> Vec<Value> {
    String::from_utf8(bytes.to_vec())
        .expect("NDJSON debe ser UTF-8")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect()
}

/// PCM (16 bits, 24 kHz, mono) que entregan los eventos `audio` de una síntesis, en
/// orden. Exige que el evento final sea un `result` sin `audio_b64`: el audio llega en
/// los eventos `audio`.
fn delivered_pcm(events: &[Value]) -> Vec<u8> {
    let result = events.last().expect("debe haber un evento final");
    assert_eq!(result["event"], "result", "evento final: {result:?}");
    assert!(
        result.get("audio_b64").is_none(),
        "el resultado no lleva el audio: {result:?}"
    );
    let mut pcm = Vec::new();
    for event in events.iter().filter(|e| e["event"] == "audio") {
        let chunk = base64::engine::general_purpose::STANDARD
            .decode(event["pcm_b64"].as_str().expect("pcm_b64"))
            .expect("pcm_b64 debe decodificar");
        assert_eq!(chunk.len() % 2, 0, "un fragmento de PCM de 16 bits es par");
        pcm.extend(chunk);
    }
    pcm
}

/// Camino feliz de `/synthesize` con el motor real: una voz clonada se
/// sintetiza en el residente y el handler entrega el audio por eventos `audio`.
#[tokio::test]
#[ignore = "requiere el binario del motor y el modelo Base"]
async fn synthesize_delivers_audio_events() {
    let _engine = engine_exclusive().await;
    require_clone_binary();
    require_base_model();
    let (status, bytes) = send_to(
        clone_state(),
        post_json(
            "/synthesize",
            serde_json::json!({
                "text": "Hola, esto es una prueba.", "voice": "default",
                "source_language": "es", "target_language": "es"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    let audio = delivered_pcm(&events);
    assert!(!audio.is_empty(), "el audio no debe estar vacío");

    // El estado es compartido entre pruebas, así que el residente puede venir ya
    // con `default`. Pedir `espejo` justo después obliga a arrancar otro
    // residente: la fase anuncia `loading_voice` antes del primer `audio` y
    // `synthesis` cuando el residente está sano.
    let (status, switch_bytes) = send_to(
        clone_state(),
        post_json(
            "/synthesize",
            serde_json::json!({
                "text": "Hola, esto es una prueba.", "voice": "espejo",
                "source_language": "es", "target_language": "es"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let switch_events = ndjson_events(&switch_bytes);
    let first_audio = switch_events
        .iter()
        .position(|e| e["event"] == "audio")
        .expect("hay audio");
    let loading = switch_events
        .iter()
        .position(|e| e["event"] == "progress" && e["stage"] == "loading_voice")
        .expect("se anuncia `loading_voice`");
    let synthesis_after_loading = switch_events
        .iter()
        .rposition(|e| e["event"] == "progress" && e["stage"] == "synthesis")
        .expect("se anuncia `synthesis`");
    assert!(
        loading < synthesis_after_loading && synthesis_after_loading < first_audio,
        "`loading_voice`, luego `synthesis`, luego el primer audio: {switch_events:?}"
    );
    // Mismo idioma de origen y destino: `translated` es el texto de la petición.
    let result = events.last().expect("evento final");
    assert_eq!(result["translated"], "Hola, esto es una prueba.");
    assert!(result.get("t3_time").is_none());
    assert!(result.get("s3gen_time").is_none());

    // El seed enviado gobierna la toma: mismo seed, mismo audio, byte a byte, aunque
    // entre las dos tomas iguales se intercale otra; otro seed, otro audio.
    let seed_state = clone_state();
    let with_seed = |seed: u64| {
        let state = seed_state.clone();
        async move {
            let (status, bytes) = send_to(
                state,
                post_json(
                    "/synthesize",
                    serde_json::json!({
                        "text": "Hola, esto es una prueba.", "voice": "default",
                        "source_language": "es", "target_language": "es",
                        "seed": seed
                    }),
                ),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            delivered_pcm(&ndjson_events(&bytes))
        }
    };
    let a = with_seed(11).await;
    let c = with_seed(12).await;
    let b = with_seed(11).await;
    assert_eq!(a, b, "el mismo seed debe dar el mismo audio");
    assert_ne!(a, c, "otro seed debe dar otro audio");
}

/// Un cliente que se va a media síntesis la cancela y libera el lock: la
/// petición siguiente sintetiza de inmediato (`progress` `synthesis`, sin
/// `queued` ni `warming` en los primeros 2 s) en vez de esperar a que acabe la
/// síntesis cortada. Es lo que permite que Ctrl+C en un comando cliente deje el
/// daemon listo para el siguiente.
#[tokio::test]
#[ignore = "requiere el binario del motor y el modelo Base"]
async fn synthesize_client_disconnect_cancels_and_frees_the_lock() {
    let _engine = engine_exclusive().await;
    require_clone_binary();
    require_base_model();
    let state = clone_state();
    let long_text = "Esta es una frase bastante larga que el motor tarda en sintetizar, \
        porque contiene muchas palabras seguidas y ninguna pausa que permita terminar pronto. \
        Sigue hablando de cosas cotidianas, de la casa, del trabajo, del viaje de ayer y de \
        los planes de la semana próxima, hasta completar alrededor de sesenta palabras en total.";

    // Primera petición: se lee el stream hasta el primer `audio` y se suelta.
    let response = build_router_with_state(state.clone())
        .oneshot(post_json(
            "/synthesize",
            serde_json::json!({
                "text": long_text, "voice": "default",
                "source_language": "es", "target_language": "es"
            }),
        ))
        .await
        .expect("el router debe responder");
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let started = std::time::Instant::now();
    let mut received = Vec::new();
    loop {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(120), body.frame())
            .await
            .expect("el primer audio debe llegar en 120 s")
            .expect("el stream no puede terminar antes del primer audio")
            .expect("el frame debe leerse");
        if let Some(data) = frame.data_ref() {
            received.extend_from_slice(data);
        }
        if String::from_utf8_lossy(&received).contains("\"event\":\"audio\"") {
            break;
        }
    }
    let first_audio = started.elapsed();
    drop(body);

    // La fase abandona el lock en cuanto detecta la desconexión.
    let dropped = std::time::Instant::now();
    loop {
        if state.synthesis_lock.try_lock().is_ok() {
            break;
        }
        assert!(
            dropped.elapsed() < std::time::Duration::from_secs(5),
            "el lock de síntesis no se liberó tras la desconexión del cliente"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let released = dropped.elapsed();

    // Segunda petición: sintetiza ya, sin esperar turno.
    let response = build_router_with_state(state.clone())
        .oneshot(post_json(
            "/synthesize",
            serde_json::json!({
                "text": "Hola.", "voice": "default",
                "source_language": "es", "target_language": "es"
            }),
        ))
        .await
        .expect("el router debe responder");
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let second_started = std::time::Instant::now();
    let mut second = Vec::new();
    let mut waited_in_first_2s = false;
    let mut second_first_audio = None;
    loop {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(120), body.frame())
            .await
            .expect("la segunda síntesis debe avanzar")
            .map(|frame| frame.expect("el frame debe leerse"));
        let Some(frame) = frame else { break };
        if let Some(data) = frame.data_ref() {
            second.extend_from_slice(data);
            let text = String::from_utf8_lossy(data);
            if second_started.elapsed() < std::time::Duration::from_secs(2)
                && (text.contains("\"stage\":\"queued\"") || text.contains("\"stage\":\"warming\""))
            {
                waited_in_first_2s = true;
            }
            if second_first_audio.is_none() && text.contains("\"event\":\"audio\"") {
                second_first_audio = Some(second_started.elapsed());
            }
        }
    }
    eprintln!(
        "primer audio de la cortada: {first_audio:?}; lock liberado a los {released:?}; \
         primer audio de la segunda: {second_first_audio:?}; total de la segunda: {:?}",
        second_started.elapsed()
    );
    assert!(
        !waited_in_first_2s,
        "la segunda petición esperó turno: {}",
        String::from_utf8_lossy(&second)
    );
    let events = ndjson_events(&second);
    assert_eq!(events.last().expect("evento final")["event"], "result");
}

/// `/synthesize` con idiomas distintos traduce antes de sintetizar: anuncia la
/// etapa `translate` antes de la etapa `synthesis`, y el texto traducido de
/// varias oraciones coincide con el de la ruta directa, porque las dos
/// segmentan igual.
#[cfg(feature = "native-translation")]
#[tokio::test]
#[ignore = "requiere el binario del motor, todos los modelos provisionados y CT2"]
async fn synthesize_announces_translation_and_matches_the_direct_route() {
    let _engine = engine_exclusive().await;
    require_clone_binary();
    require_base_model();
    prepare_shared_env();
    let root = process_root().join("translated-synthesis");
    let mut state = DaemonState::with_stores(
        VoiceStore::at(root.join("voices")),
        SpeechStore::at(root.join("speech")),
    )
    .expect("requiere modelos provisionados para cargar los motores del daemon");
    let binary = std::env::var_os("QWEN3_TTS_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(bundled_binary);
    std::env::set_var("QWEN3_TTS_BIN", &binary);
    state.tts_engine.binary_path = Some(binary);
    let text = "Hola, esto es una prueba. ¿Cómo estás hoy?";
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/synthesize",
            serde_json::json!({
                "text": text, "voice": "default",
                "source_language": "es", "target_language": "en"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    assert_events_carry_no_human_text(&events);
    let first_translate = events
        .iter()
        .position(|e| e["event"] == "progress" && e["stage"] == "translate");
    let synthesis = events
        .iter()
        .position(|e| e["event"] == "progress" && e["stage"] == "synthesis")
        .expect("la etapa de síntesis se anuncia");
    assert!(
        first_translate.is_some_and(|t| t < synthesis),
        "la etapa `translate` debe anunciarse antes de la síntesis: {events:?}"
    );
    let local = avi_translation::translate(
        text,
        avi_store::ModelStore::new()
            .expect("la raíz de modelos debe resolverse")
            .model_dir("opus-mt-tc-big-es-en"),
    )
    .expect("traducción por la ruta directa");
    let result = events.last().expect("evento final");
    assert_eq!(
        result["translated"],
        Value::String(local),
        "el daemon traduce igual que la ruta directa: {result}"
    );
}

/// `/dub` emite `transcript` justo después de la transcripción y `translation`
/// justo después de la traducción, los dos antes del primer `audio`: el cliente
/// los muestra antes de que suene el doblaje. El motor de síntesis apunta a un
/// binario inexistente, así que el stream termina con error tras los textos y la
/// prueba no necesita reproducir nada.
#[cfg(all(feature = "native-stt", feature = "native-translation"))]
#[tokio::test]
#[ignore = "requiere Parakeet y los modelos de traducción"]
async fn dub_emits_transcript_and_translation_in_order() {
    let mut state = DaemonState::with_stores(
        VoiceStore::at(process_root().join("dub-texts/voices")),
        SpeechStore::at(process_root().join("dub-texts/speech")),
    )
    .expect("requiere modelos provisionados para cargar los motores del daemon");
    #[allow(clippy::disallowed_methods)]
    let missing = std::env::temp_dir().join("avi_golden_nonexistent_engine");
    state.tts_engine.binary_path = Some(missing.clone());
    state.tts_engine.base_model_dir = Some(missing);
    prepare_shared_env();
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../avi-stt/tests/assets");
    let pcm = avi_audio::load_wav_16k_mono_pcm(assets.join("corpus_responses_16k.wav"))
        .expect("el WAV corpus debe cargarse");
    let audio: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/dub",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio),
                "source_language": "es",
                "target_language": "en",
                "voice": "default",
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    assert_events_carry_no_human_text(&events);
    let position = |pred: &dyn Fn(&Value) -> bool| events.iter().position(pred);
    let transcribe_last = events
        .iter()
        .rposition(|e| e["event"] == "progress" && e["stage"] == "transcribe")
        .expect("la etapa de transcripción se anuncia");
    let transcript = position(&|e| e["event"] == "transcript").expect("evento transcript");
    let translate_first = position(&|e| e["event"] == "progress" && e["stage"] == "translate")
        .expect("la etapa de traducción se anuncia");
    let translate_last = events
        .iter()
        .rposition(|e| e["event"] == "progress" && e["stage"] == "translate")
        .expect("la etapa de traducción se anuncia");
    let translation = position(&|e| e["event"] == "translation").expect("evento translation");
    assert!(transcribe_last < transcript, "{events:?}");
    assert!(transcript < translate_first, "{events:?}");
    assert!(translate_last < translation, "{events:?}");
    if let Some(first_audio) = position(&|e| e["event"] == "audio") {
        assert!(translation < first_audio, "{events:?}");
    }
}

/// El idioma de destino `es` y `en` de una voz clonada producen audio no vacío.
#[tokio::test]
#[ignore = "requiere el binario del motor y el modelo Base"]
async fn synthesize_in_each_language_delivers_audio() {
    let _engine = engine_exclusive().await;
    require_clone_binary();
    require_base_model();
    for (token, text) in [
        ("es", "Hola, esto es una prueba."),
        ("en", "Hello, this is a test."),
    ] {
        let (status, bytes) = send_to(
            clone_state(),
            post_json(
                "/synthesize",
                serde_json::json!({
                    "text": text, "voice": "default",
                    "source_language": token, "target_language": token
                }),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "idioma {token}");
        let audio = delivered_pcm(&ndjson_events(&bytes));
        assert!(
            !audio.is_empty(),
            "idioma {token}: el audio no debe estar vacío"
        );
    }
}

/// Recorrido común de la salida por desconexión: el cliente lee hasta el primer evento
/// `audio` (la síntesis ya entrega), corta el stream y se afirma que la cancelación
/// libera el motor: una segunda síntesis sobre el mismo estado termina bien.
async fn disconnect_cancels_synthesis(state: Arc<DaemonState>, response: axum::response::Response) {
    assert_eq!(response.status(), StatusCode::OK);
    let mut body = response.into_body();
    let mut delivering = false;
    while let Some(frame) = body.frame().await {
        let frame = frame.expect("el fotograma debe leerse");
        if frame
            .data_ref()
            .is_some_and(|data| String::from_utf8_lossy(data).contains("\"event\":\"audio\""))
        {
            delivering = true;
            break;
        }
    }
    assert!(delivering, "la síntesis debe llegar a entregar audio");
    // El cliente corta a mitad de la entrega.
    drop(body);
    let (status, bytes) = tokio::time::timeout(
        std::time::Duration::from_secs(180),
        send_to(
            state,
            post_json(
                "/synthesize",
                serde_json::json!({
                    "text": "Hola.", "voice": "default",
                    "source_language": "es", "target_language": "es"
                }),
            ),
        ),
    )
    .await
    .expect("la cancelación debe liberar el motor para la siguiente síntesis");
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    assert!(!delivered_pcm(&events).is_empty());
}

/// Al cortar el cliente el stream de `/synthesize`, la síntesis se cancela y el
/// motor queda libre para la siguiente.
#[tokio::test]
#[ignore = "requiere el binario del motor y el modelo Base"]
async fn synthesize_disconnect_cancels_the_engine_work() {
    let _engine = engine_exclusive().await;
    require_clone_binary();
    require_base_model();
    let state = clone_state();
    let response = build_router_with_state(state.clone())
        .oneshot(post_json(
            "/synthesize",
            serde_json::json!({
                "text": "Esta es una frase algo más larga para que la síntesis tarde un poco y el cliente pueda cortar a mitad del trabajo.",
                "voice": "default",
                "source_language": "es", "target_language": "es"
            }),
        ))
        .await
        .expect("el router debe responder");
    disconnect_cancels_synthesis(state, response).await;
}

/// En `/dub`: misma salida por desconexión sobre la ruta de doblaje, que transcribe
/// antes de sintetizar.
#[cfg(feature = "native-stt")]
#[tokio::test]
#[ignore = "requiere Parakeet, el binario del motor y el modelo Base"]
async fn dub_disconnect_cancels_the_engine_work() {
    let state = resource_state();
    let _engine = engine_exclusive().await;
    require_clone_binary();
    require_base_model();
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../avi-stt/tests/assets");
    let pcm = avi_audio::load_wav_16k_mono_pcm(assets.join("corpus_responses_16k.wav"))
        .expect("el WAV corpus debe cargarse");
    let audio: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let response = build_router_with_state(state.clone())
        .oneshot(post_json(
            "/dub",
            serde_json::json!({
                "audio_b64": base64::engine::general_purpose::STANDARD.encode(&audio),
                "source_language": "es",
                "target_language": "es",
                "voice": "default",
            }),
        ))
        .await
        .expect("el router debe responder");
    disconnect_cancels_synthesis(state, response).await;
}

/// Eventos NDJSON de la respuesta de `/synthesize` para `voice`, con un estado
/// cuyo motor tiene un binario inexistente y, si `with_base_model`, también un
/// modelo Base inexistente; sin él, el modelo Base no está resuelto. Ninguna
/// síntesis puede llegar a lanzar un motor real: sin modelo Base el daemon
/// responde antes de mirar la voz, y con él la voz se comprueba antes de
/// lanzar el motor.
async fn synthesize_events_without_engine(
    dir_prefix: &str,
    voice: &str,
    with_base_model: bool,
) -> Vec<Value> {
    prepare_shared_env();
    let mut state = contract_state(&process_root().join(dir_prefix));
    // Prueba: ruta inexistente bajo el temporal del sistema, sin crear nada.
    #[allow(clippy::disallowed_methods)]
    let missing = std::env::temp_dir().join("avi_golden_nonexistent_engine");
    state.tts_engine.binary_path = Some(missing.clone());
    state.tts_engine.base_model_dir = with_base_model.then_some(missing);
    std::fs::create_dir_all(state.voice_store.root().join("sin_referencia"))
        .expect("registrar una voz sin referencia");
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/synthesize",
            serde_json::json!({
                "text": "hola", "voice": voice,
                "source_language": "es", "target_language": "es"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("cada línea debe ser JSON"))
        .collect()
}

/// Con idiomas iguales no hay traducción: `/synthesize` no emite `translation`.
#[tokio::test]
async fn synthesize_without_translation_emits_no_translation_event() {
    let events =
        synthesize_events_without_engine("avi_golden_no_translation", "default", true).await;
    assert!(
        events.iter().all(|e| e["event"] != "translation"),
        "{events:?}"
    );
}

/// `/synthesize` con idiomas distintos emite `translation` justo después de
/// traducir y antes del primer `audio`. El motor de síntesis apunta a un
/// binario inexistente, así que el stream termina con error tras el texto y la
/// prueba no necesita sintetizar nada.
#[cfg(feature = "native-translation")]
#[tokio::test]
#[ignore = "requiere los modelos de traducción"]
async fn synthesize_emits_translation_before_audio() {
    let mut state = DaemonState::with_stores(
        VoiceStore::at(process_root().join("synthesize-translation/voices")),
        SpeechStore::at(process_root().join("synthesize-translation/speech")),
    )
    .expect("requiere modelos provisionados para cargar los motores del daemon");
    #[allow(clippy::disallowed_methods)]
    let missing = std::env::temp_dir().join("avi_golden_nonexistent_engine");
    state.tts_engine.binary_path = Some(missing.clone());
    state.tts_engine.base_model_dir = Some(missing);
    prepare_shared_env();
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/synthesize",
            serde_json::json!({
                "text": "Hola, mi nombre es Cristian.", "voice": "default",
                "source_language": "es", "target_language": "en"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = ndjson_events(&bytes);
    assert_events_carry_no_human_text(&events);
    let translation = events
        .iter()
        .position(|e| e["event"] == "translation")
        .expect("evento translation");
    assert!(
        events[translation]["text"]
            .as_str()
            .is_some_and(|t| !t.is_empty()),
        "{events:?}"
    );
    if let Some(first_audio) = events.iter().position(|e| e["event"] == "audio") {
        assert!(translation < first_audio, "{events:?}");
    }
}

/// Una voz sin el modelo Base provisionado responde `model_missing`: el motor
/// falla antes de lanzar nada porque toda síntesis exige el Base.
#[tokio::test]
async fn synthesize_cloned_voice_without_base_model_is_model_missing() {
    let events = synthesize_events_without_engine("avi_golden_no_base", "default", false).await;
    let last = events.last().expect("debe haber un evento final");
    assert_eq!(last["event"], "error", "evento final: {last:?}");
    assert_eq!(last["reason"], "model_missing", "evento final: {last:?}");
}

/// Una carpeta sin `reference.qvoice` ya no es una voz: la purga la elimina
/// al abrir el almacén y sintetizar con su nombre responde `voice_not_found`
/// con el motor provisionado, igual que con una voz inexistente.
#[tokio::test]
async fn synthesize_voice_without_reference_is_voice_not_found() {
    let events =
        synthesize_events_without_engine("avi_golden_no_reference", "sin_referencia", true).await;
    let last = events.last().expect("debe haber un evento final");
    assert_eq!(last["event"], "error", "evento final: {last:?}");
    assert_eq!(last["reason"], "voice_not_found", "evento final: {last:?}");
}

/// Sin binario ni modelo Base resueltos, `/synthesize` responde `model_missing`:
/// la falta de motor y la de voz se distinguen.
#[tokio::test]
async fn synthesize_without_engine_is_model_missing() {
    prepare_shared_env();
    let mut state = contract_state(&process_root().join("avi_golden_no_engine"));
    state.tts_engine.binary_path = None;
    state.tts_engine.base_model_dir = None;
    let (status, bytes) = send_to(
        Arc::new(state),
        post_json(
            "/synthesize",
            serde_json::json!({
                "text": "hola", "voice": "default",
                "source_language": "es", "target_language": "es"
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let text = String::from_utf8(bytes).expect("NDJSON debe ser UTF-8");
    let last: Value = serde_json::from_str(text.lines().last().expect("evento final"))
        .expect("cada línea debe ser JSON");
    assert_eq!(last["event"], "error", "evento final: {last:?}");
    assert_eq!(last["reason"], "model_missing", "evento final: {last:?}");
}

/// `denoise` debe ser booleano: cualquier otro valor es `usage_error` (400)
/// en `/transcribe`, `/voices/clone` y `/dub`, con o sin `native-denoise`.
#[cfg(feature = "native-stt")]
#[tokio::test]
async fn denoise_non_boolean_is_usage_error() {
    for (path, body) in [
        (
            "/transcribe",
            serde_json::json!({
                "audio_b64": "AQACAA==",
                "source_language": "es",
                "denoise": "si",
            }),
        ),
        (
            "/voices/clone",
            serde_json::json!({ "name": "v", "audio_b64": "AAAA", "denoise": "si" }),
        ),
        (
            "/dub",
            serde_json::json!({
                "audio_b64": "AQACAA==",
                "source_language": "es",
                "target_language": "es",
                "voice": "v",
                "denoise": "si",
            }),
        ),
    ] {
        let (status, bytes) = send(post_json(path, body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "path: {path}");
        let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
        assert_eq!(actual["reason"], "usage_error", "path: {path}");
    }
}

/// Sin `native-denoise`, `denoise: true` en `/voices/clone` responde 501
/// `denoise_unsupported` y nunca omite la limpieza en silencio.
#[cfg(not(feature = "native-denoise"))]
#[tokio::test]
async fn denoise_true_without_feature_is_unsupported() {
    let (status, bytes) = send(post_json(
        "/voices/clone",
        serde_json::json!({ "name": "v", "audio_b64": "AAAA", "denoise": true }),
    ))
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    let actual: Value = serde_json::from_slice(&bytes).expect("respuesta JSON");
    assert_eq!(actual["reason"], "denoise_unsupported");
}
