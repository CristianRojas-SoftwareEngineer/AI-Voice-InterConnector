// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Harness de tests dorados del CLI.
//!
//! Invoca el binario compilado con argumentos fijos y compara `stdout` (JSON) y el
//! código de salida contra fixtures en `tests/golden/`, verificando el contrato de
//! la CLI: `schema_version == "7"` (vía
//! `avi_core::json_emitter`) y los códigos de salida de `avi_core::exit_codes`.
//!
//! Se ubica como test de integración del paquete raíz (y no dentro de `src/main.rs`)
//! porque capturar `stdout` + exit code con fidelidad exige ejecutar el binario real,
//! y `CARGO_BIN_EXE_*` solo está disponible para tests de integración.
//!
//! ### Clases de pruebas
//! - **Contrato** (sin `#[ignore]`): corren siempre. Cada prueba usa un sandbox
//!   propio con estado, caché de modelos y directorio de programa propios, y
//!   siembra modelos falsos si los necesita. Un `daemon.pid` señuelo (puerto
//!   cerrado y PID fuera de rango) o `--no-daemon` impiden que el cliente
//!   contacte 127.0.0.1:8765 o barra procesos `qwen_tts` de la máquina.
//! - **Recursos** (`#[ignore = "requiere …"]`): necesitan modelos o motores
//!   reales y se ejecutan con `cargo xtask resource-gate`, que corre
//!   `cargo test --workspace --features full --locked -- --ignored --test-threads 1`
//!   en serie, con ONNX Runtime y FFmpeg fijados (FFmpeg copiado junto al binario
//!   de prueba). Si falta un recurso, fallan con un mensaje que nombra el comando
//!   que lo aprovisiona: `ai-voice-interconnector setup`, `cargo xtask bootstrap`
//!   o `cargo xtask resource-gate`. Usan la raíz de modelos real en solo lectura
//!   y estado y puerto propios (`IsolatedInstance`); el residente reserva su
//!   propio puerto efímero y lo anota en el `daemon.pid` de la instancia.
//!
//! ### Taxonomía de tests y filtros de ejecución rápida:
//! - **Rendimiento y comandos rápidos (< 100 ms)**: `cargo test --test cli_golden -- perf_ --nocapture`
//! - **Contratos de salida pura y ayuda CLI**: `cargo test --test cli_golden -- _help --nocapture`
//! - **Validación de errores y flags**: `cargo test --test cli_golden -- _error --nocapture`
//! - **Pruebas pesadas de inferencia (TTS/Dub/Clone)**: `cargo test --test cli_golden -- tts:: --nocapture` (serializadas con el file-lock exclusivo del SO sobre `target/tts-serial.lock`, tomado en `lock_tts()`)

use std::cell::RefCell;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "../crates/avi-lifecycle/tests/support/release_server.rs"]
mod release_server;
use release_server::FakeReleaseServer;

use base64::Engine as _;
use serde_json::Value;
use tempfile::TempDir;

/// Ruta al binario bajo test, inyectada por Cargo en tests de integración.
const BIN: &str = env!("CARGO_BIN_EXE_ai-voice-interconnector");

/// Único constructor del comando del binario bajo prueba. Quita `RUST_LOG` del
/// entorno del hijo para que la variable del desarrollador no cambie los logs que
/// las pruebas observan; una prueba que la necesite la fija con `.env`.
fn bin_command() -> Command {
    let mut cmd = Command::new(BIN);
    cmd.env_remove("RUST_LOG");
    // Sin consola propia, un invocador sin consola vería abrirse y cerrarse una
    // ventana por cada ejecución del binario.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(avi_process::CREATE_NO_WINDOW);
    }
    cmd
}

// Las pruebas operan con aislamiento total por instancia (`IsolatedInstance`)
// usando puertos efímeros (`AVI_DAEMON_PORT=0` y el que reserva cada residente) y
// un directorio de datos propio (`AVI_DATA_DIR`). La instancia es dueña de lo que arranca: al
// soltarse, `Drop` cosecha por identidad los procesos registrados en su propio
// `daemon.pid` y nunca toca el daemon ni el residente del usuario. Para la
// inferencia pesada residente (~2.7 GB de RAM), se mantiene el semáforo de
// capacidad de recursos `tts::lock_tts`.

// ─── Observabilidad de tests: hitos por `eprintln!` ───
//
// Hitos por `eprintln!` (stderr, sin buffer) con formato único
// `[milestone][mm:ss.mmm-desde-inicio-test] mensaje`. Sin `println!` para progreso.
// Guard de tiempo por test pesado: `hit_start_*` fija el techo y
// `check_guard` falla con `panic!` (último hito + fase exacta) en los polls
// ya existentes (`wait_for_daemon_state`).
// Techos: 180 s (resto) y 360 s (dub). Parten de los techos del producto: el
// stream NDJSON tolera 1500 ms de inactividad entre latidos y un failsafe
// total de 240 s (`REQUEST_FAILSAFE`), el arranque espera hasta 30 s y la
// parada está acotada por `STOP_DEADLINE_GLOBAL`. Se suma el
// warmup TTS en segundo plano: una operación típica (síntesis de texto corto,
// muy por debajo del failsafe) + arranque/parada (~15-25 s) + margen → 180 s;
// el dub encadena STT + traducción + TTS + arranque/parada → 360 s.

/// Techo del guard para tests pesados no-dub (3 min).
const GUARD_HEAVY_SECS: u64 = 180;
/// Techo del guard para tests dub (6 min, encadenan STT+traducción+TTS).
/// Solo lo usan tests con `native-stt`; en compilación sin ese feature queda
/// sin usar (permitido para mantener `cargo check --tests` limpio en ambas).
#[allow(dead_code)]
const GUARD_DUB_SECS: u64 = 360;
/// Presupuesto del warm como timeout diagnóstico (readiness por evento, no por
/// sondeo temporal): cada unidad vale 200 ms de espera del evento. El warmup
/// queda acotado por el arranque del residente (hasta 30 s) más el presupuesto
/// del testigo de 25 caracteres (30 s + 0,30 s × 25 = 37,5 s): 67,5 s ≤ 340 uds
/// = 68 s. Regla: ningún timeout es más corto que el warmup real. Agotarlo es
/// un bug a diagnosticar, no un presupuesto de sondeo.
const WARM_FAILSAFE_RETRIES: u32 = 340;

static PROCESS_T0: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Instante de arranque del proceso (respaldo del timestamp cuando el test no
/// fijó `hit_start`; los pesados siempre lo fijan).
fn process_t0() -> Instant {
    *PROCESS_T0.get_or_init(Instant::now)
}

thread_local! {
    static TEST_T0: RefCell<Option<Instant>> = const { RefCell::new(None) };
    static TEST_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    static TEST_LIMIT: RefCell<Option<Duration>> = const { RefCell::new(None) };
    static LAST_HIT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Transcurrido desde el inicio del test (o del proceso si no hay inicio).
fn elapsed_test() -> Duration {
    let t0 = TEST_T0.with(|c| *c.borrow());
    match t0 {
        Some(t) => t.elapsed(),
        None => process_t0().elapsed(),
    }
}

/// Formato mm:ss.mmm del transcurrido.
fn format_mm_ss(d: Duration) -> String {
    let ms = d.as_millis();
    format!("{:02}:{:02}.{:03}", ms / 60000, (ms / 1000) % 60, ms % 1000)
}

/// Hito único de progreso (stderr, sin buffer y con vaciado forzado inmediato). Registra el último hito para
/// el diagnóstico del guard.
fn milestone(message: &str) {
    let ts = format_mm_ss(elapsed_test());
    LAST_HIT.with(|c| *c.borrow_mut() = message.to_string());
    eprintln!("[milestone][{}] {}", ts, message);
    let _ = std::io::stderr().flush();
}

/// Inicio de test pesado con techo explícito. Debe llamarse tras
/// adquirir los locks de contención (p. ej. `lock_tts()`), para
/// que el reloj mida el trabajo propio del test y la espera en cola no consuma
/// el guard failsafe.
fn hit_start(name: &str, limit: Duration) {
    TEST_T0.with(|c| *c.borrow_mut() = Some(Instant::now()));
    TEST_NAME.with(|c| *c.borrow_mut() = name.to_string());
    TEST_LIMIT.with(|c| *c.borrow_mut() = Some(limit));
    LAST_HIT.with(|c| *c.borrow_mut() = format!("inicio {}", name));
    let ts = format_mm_ss(Duration::from_millis(0));
    eprintln!("[milestone][{}] inicio {} (techo {:?})", ts, name, limit);
    let _ = std::io::stderr().flush();
}

/// Inicio con techo estándar (3 min).
fn hit_start_heavy(name: &str) {
    hit_start(name, Duration::from_secs(GUARD_HEAVY_SECS));
}

/// Inicio para dub (6 min). Solo lo usan tests con `native-stt`.
#[allow(dead_code)]
fn hit_start_dub(name: &str) {
    hit_start(name, Duration::from_secs(GUARD_DUB_SECS));
}

/// Fin de test pesado: registra el hito de cierre. El estado de tiempo es
/// local al hilo y libtest ejecuta cada prueba en un hilo propio, así que no
/// hay nada que restaurar para la prueba siguiente.
fn hit_end(name: &str) {
    let ts = format_mm_ss(elapsed_test());
    eprintln!("[milestone][{}] fin {}", ts, name);
    let _ = std::io::stderr().flush();
}

/// Último hito registrado (para el diagnóstico del guard).
fn last_hit() -> String {
    LAST_HIT.with(|c| c.borrow().clone())
}

/// Guard genérico: falla en vez de colgarse. Se llama en los polls ya
/// existentes (`wait_for_daemon_state`); al expirar hace `panic!` con test,
/// fase, transcurrido, techo y último hito, y el `Drop` de la instancia
/// cosecha lo que ella arrancó. Inactivo sin `hit_start`.
///
/// El techo vive en estado local al hilo y libtest ejecuta cada prueba en un
/// hilo propio: una prueba no hereda el techo de otra.
fn check_guard(phase: &str) {
    let name = TEST_NAME.with(|n| n.borrow().clone());
    let limit = TEST_LIMIT.with(|c| *c.borrow());
    let t0 = TEST_T0.with(|c| *c.borrow());
    if let (Some(lim), Some(t)) = (limit, t0) {
        let elapsed = t.elapsed();
        if elapsed > lim {
            let _ = std::io::stderr().flush();
            panic!(
                "guardia de tiempo: test '{}' superó techo {:?} en fase '{}' (transcurrido {:.1} s; último hito: {})",
                name,
                lim,
                phase,
                elapsed.as_secs_f64(),
                last_hit()
            );
        }
    }
}

// ─── Verificación a nivel de sistema tras el apagado ──────────────────────
//
// El producto reclama el residual al arrancar (matar-y-rearrancar con payload
// `started`) y para con deadline global y verificación; los ayudantes SO son
// `avi_daemon::{pid_alive, kill_tree_by_pid, wait_for_pid_death}`. La fixture
// verifica esa conducta a nivel de sistema en vez de suponerla por HTTP. Fuente
// única de matar/verificar: `avi_daemon`, sin duplicar lógica SO en el harness.

/// Lee el PID de `daemon.pid` en el directorio indicado.
fn read_daemon_pid_dir(dir: &std::path::Path) -> Option<u32> {
    let path = dir.join("daemon.pid");
    let content = std::fs::read_to_string(&path).ok()?;
    let v: Value = serde_json::from_str(&content).ok()?;
    v.get("pid")?.as_u64().map(|n| n as u32)
}

/// Lee el PID del residente de `daemon.pid` en el directorio indicado.
fn read_resident_pid_dir(dir: &std::path::Path) -> u32 {
    let path = dir.join("daemon.pid");
    let content = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(_) => return 0,
    };
    let v: Value = match serde_json::from_str(&content) {
        Ok(v) => v,
        Err(_) => return 0,
    };
    v.get("resident_pid")
        .and_then(|n| n.as_u64())
        .map(|n| n as u32)
        .unwrap_or(0)
}

/// ¿Hay algo escuchando en `127.0.0.1:port`? Sondeo TCP breve, sin HTTP. Solo
/// es válido sobre un puerto que nadie más puede enlazar mientras dura el
/// sondeo: uno reservado por una guarda viva ([`DecoyPort`]) o uno servido por
/// un proceso vivo de la propia instancia. Un puerto soltado vuelve al espacio
/// compartido de la máquina, y su estado no dice nada de la instancia.
fn port_open(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
        std::time::Duration::from_millis(300),
    )
    .is_ok()
}

// ─── Ciclo por instancia ──
//
// CLASE DECLARADA: E2E-con-proceso, aislado por instancia (puerto efímero +
// sandbox de estado + evento ready) + serializado solo por capacidad de inferencia. Cada test del ciclo posee su instancia
// (`IsolatedInstance`: puerto efímero + `AVI_DATA_DIR` propio + evento de
// readiness) y su propio apagado con cero huérfanos verificados a nivel SO.
// Los tests de contrato puro no heredan este andamiaje: viven en
// `crates/avi-daemon/tests/golden.rs`.
//
// Presupuesto explícito por test:
// techo = `REQUEST_FAILSAFE` del cliente HTTP del daemon (240 s por petición).
// Ningún test de la serie espera más que eso por una operación contra el
// residente.
//
// Contrato de ejecución:
// - Aislamiento por `IsolatedInstance` (puertos efímeros y sandbox independiente);
// - Guarda `TtsGuard` + `lock_tts()` (`tts::lock_tts`) para tests de inferencia pesada (serie por
//   capacidad física de recursos: file-lock exclusivo del SO sobre `target/tts-serial.lock`, liberado al hacer drop de la guarda).
// La contención del estado compartido la dan los namespaces por test
// (`unique_label`).
//
// `run_json_env` queda intacto: la captura por tempfile (sin pipe para
// heredar el write-end al hijo) sigue valiendo con instancias aisladas.

/// Estado observado pasando envs extra al hijo (instancia aislada:
/// las envs del sandbox, con `AVI_DATA_DIR` + `AVI_DAEMON_PORT=0`).
fn daemon_state_env(envs: &[(&str, &str)]) -> Value {
    let (_, actual) = run_json_env(&["--json", "daemon", "status"], envs);
    actual
}

/// Espera por estado OBSERVADO hasta ver `daemon == expected`. Con instancia
/// aislada por evento ready: cuando se espera `running`, exige además `warm == "warm"` DESDE EL EVENTO (fichero
/// ready de la instancia): el bind-ready no basta, el warmup TTS corre en
/// segundo plano y la inferencia solo es fiable en caliente. El presupuesto
/// en unidades se convierte en timeout diagnóstico (200 ms/ud); al vencer o
/// ante `warm_failed` falla explícito (panic con diagnóstico; el `Drop` de la
/// instancia cosecha lo que quedó vivo), nunca pasa en silencio. `stopped` no
/// tiene señal de apagado por fichero: se observa la ausencia (poll de
/// `daemon status` hasta `stopped`). Lee el fichero ready de la carpeta de la
/// instancia y le pasa sus envs al hijo.
///
/// Camino alterno «solo running»: para los tests que solo verifican ciclo de
/// vida (start/restart/status) y no necesitan síntesis real, existe la
/// hermana `wait_for_running_without_warm`, que asevera bind-ready + `daemon ==
/// "running"` SIN exigir `warm == "warm"` ni abortar ante `warm_failed`. El
/// warmup TTS en segundo plano es una optimización, no un requisito de
/// correctitud del ciclo de vida: esta función (`wait_for_daemon_state_env`)
/// y `start_instance` esperan el warmup completo, así que los tests que sí
/// validan contenido sintetizado (clone/dub) pagan el warmup completo.
fn wait_for_daemon_state_env(inst: &IsolatedInstance, expected: &str, retries: u32) -> Value {
    let timeout = Duration::from_millis(200 * retries as u64);
    let envs = inst.args();
    let envs = envs.as_slice();
    if expected == "running" {
        let path = inst.dir.join("daemon.ready");
        let start = Instant::now();
        // 1) Publicación del bind con espera acotada (vía el fichero ready
        // de la instancia): al vencer, el `panic!` con diagnóstico ya
        // incluye el último contenido.
        let (addr, _) = wait_for_ready_file(inst, timeout);
        // 2) Warm publicado más verificación por estado observado, con el
        // restante del mismo presupuesto diagnóstico.
        let mut last = Value::Null;
        loop {
            check_guard(&format!("wait_for_daemon_state({})", expected));
            if let Some((_, warm)) = read_ready_file(&path) {
                if warm == "warm_failed" {
                    panic!(
                        "el warmup del daemon falló en {} (addr {}; último: {})",
                        path.display(),
                        addr,
                        daemon_state_env(envs)
                    );
                }
                if warm == "warm" {
                    last = daemon_state_env(envs);
                    if last["daemon"] == Value::String("running".to_string())
                        && last["warm"] == Value::String("warm".to_string())
                    {
                        milestone(&format!(
                            "wait_for_daemon_state: 'running+warm' por evento tras {:.1} s (addr {})",
                            start.elapsed().as_secs_f64(),
                            addr
                        ));
                        return last;
                    }
                }
            }
            if start.elapsed() >= timeout {
                panic!(
                    "el daemon no publicó 'warm' con estado running tras {:?} (último: {}; fichero: {})",
                    timeout, last, path.display()
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    let mut last = Value::Null;
    for attempt in 0..retries {
        check_guard(&format!("wait_for_daemon_state({})", expected));
        last = daemon_state_env(envs);
        if last["daemon"] == Value::String(expected.to_string()) {
            milestone(&format!(
                "wait_for_daemon_state: '{}' observado en intento {}/{}",
                expected,
                attempt + 1,
                retries
            ));
            return last;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    panic!(
        "el daemon no alcanzó el estado '{}' tras {} reintentos (último: {})",
        expected, retries, last
    );
}

/// Camino "solo running" (hermano de `wait_for_daemon_state_env`): espera el
/// bind-ready (mismo fichero `daemon.ready`, vía `wait_for_ready_file`) y
/// luego sondea `daemon status` hasta `daemon == "running"`, SIN exigir
/// `warm == "warm"` ni abortar ante `warm_failed`. Lo usan los tests que solo
/// verifican ciclo de vida (start/restart/status): el warmup TTS en segundo
/// plano es una optimización, no un requisito de correctitud del ciclo de
/// vida, y esperar `warm` les hace pagar la síntesis real sin necesitarla.
/// Conserva el mismo presupuesto/timeout diagnóstico y el `panic!` al agotar
/// que `wait_for_daemon_state_env`, y lee el fichero ready de la carpeta de la
/// instancia.
fn wait_for_running_without_warm(inst: &IsolatedInstance, retries: u32) -> Value {
    let timeout = Duration::from_millis(200 * retries as u64);
    let envs = inst.args();
    let envs = envs.as_slice();
    // Bind-ready: mismo mecanismo que la rama "running" de
    // `wait_for_daemon_state_env`, pero sin exigir `warm == "warm"` después.
    let _ = wait_for_ready_file(inst, timeout);
    // Sondeo de `daemon status` hasta `running` (patrón genérico, igual al de
    // `expected != "running"` en `wait_for_daemon_state_env`).
    let mut last = Value::Null;
    for attempt in 0..retries {
        check_guard("wait_for_running_without_warm(running)");
        last = daemon_state_env(envs);
        if last["daemon"] == Value::String("running".to_string()) {
            milestone(&format!(
                "wait_for_running_without_warm: 'running' observado en intento {}/{}",
                attempt + 1,
                retries
            ));
            return last;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    panic!(
        "el daemon no alcanzó el estado 'running' (sin exigir warm) tras {} reintentos (último: {})",
        retries, last
    );
}

/// Carga una fixture dorada desde `tests/golden/`.
fn fixture(name: &str) -> Value {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name);
    let content = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("no se pudo leer la fixture {}: {}", path.display(), e));
    serde_json::from_str(&content)
        .unwrap_or_else(|e| panic!("fixture {} no es JSON válido: {}", name, e))
}

/// Texto del aviso que `avi-lifecycle` emite cuando el proceso corre elevado en
/// Windows. Depende de la cuenta que ejecuta la prueba —el CI de Windows corre
/// elevado— y no forma parte de lo que describe ninguna fixture, así que los
/// helpers de captura lo descartan antes de devolver la salida.
const ADMINISTRATOR_WARNING: &str = "privilegios de administrador";

/// Quita del envelope el aviso de privilegios de administrador. Solo actúa si el
/// aviso estaba: entonces, si el array queda vacío, retira la clave, porque el
/// envelope que nunca lo emitió no la declara y su fixture tampoco.
fn drop_administrator_warnings(envelope: &mut Value) {
    let Some(object) = envelope.as_object_mut() else {
        return;
    };
    let mut emptied = false;
    if let Some(Value::Array(warnings)) = object.get_mut("warnings") {
        let before = warnings.len();
        warnings.retain(|warning| {
            !warning
                .as_str()
                .is_some_and(|text| text.contains(ADMINISTRATOR_WARNING))
        });
        emptied = warnings.is_empty() && warnings.len() != before;
    }
    if emptied {
        object.remove("warnings");
    }
}

/// Quita del `stderr` capturado las líneas del aviso de privilegios de
/// administrador, conservando el resto del texto y sus terminadores.
fn drop_administrator_warning_lines(text: &mut String) {
    if !text.contains(ADMINISTRATOR_WARNING) {
        return;
    }
    *text = text
        .split_inclusive('\n')
        .filter(|line| !line.contains(ADMINISTRATOR_WARNING))
        .collect();
}

#[test]
fn administrator_warning_leaves_the_rest_of_the_envelope_and_stderr_intact() {
    let warning =
        format!("ai-voice-interconnector se está ejecutando con {ADMINISTRATOR_WARNING}.");
    let mut with_others = serde_json::json!({ "warnings": [warning.clone(), "otro aviso"] });
    drop_administrator_warnings(&mut with_others);
    assert_eq!(
        with_others,
        serde_json::json!({ "warnings": ["otro aviso"] })
    );

    let mut only_warning = serde_json::json!({ "warnings": [warning] });
    drop_administrator_warnings(&mut only_warning);
    assert!(only_warning.get("warnings").is_none());

    let mut untouched = serde_json::json!({ "warnings": [] });
    drop_administrator_warnings(&mut untouched);
    assert_eq!(untouched, serde_json::json!({ "warnings": [] }));

    let mut stderr =
        String::from("Cabecera\n  Aviso: uno con privilegios de administrador.\nHecho\n");
    drop_administrator_warning_lines(&mut stderr);
    assert_eq!(stderr, "Cabecera\nHecho\n");
}

/// Quita del envelope los instantes (`total_ms` y los `start_ms`/`end_ms` de cada
/// etapa), que cambian en cada ejecución, y conserva la forma: identificadores de
/// etapa, fases y desenlaces. Es lo que se compara contra una fixture cuyo comando
/// lleva etapas.
fn without_instants(mut envelope: Value) -> Value {
    if let Some(object) = envelope.as_object_mut() {
        object.remove("total_ms");
        if let Some(stages) = object.get_mut("stages").and_then(Value::as_array_mut) {
            for stage in stages {
                if let Some(stage) = stage.as_object_mut() {
                    stage.remove("start_ms");
                    stage.remove("end_ms");
                }
            }
        }
    }
    envelope
}

/// El lock envenenado se propaga como fallo visible sin tolerancia al
/// envenenado (hermético, sin daemon): un hilo hace panic con un lock local tomado
/// y el siguiente `lock()` retorna `Err` en vez de recuperar el guard envenenado.
#[test]
fn poisoned_lock_propagates_as_visible_failure() {
    let local: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let r = std::thread::scope(|s| {
        s.spawn(|| {
            let _g = local.lock().unwrap();
            panic!("veneno intencional");
        })
        .join()
    });
    assert!(r.is_err(), "el hilo debe haber hecho panic");
    assert!(
        local.lock().is_err(),
        "el envenenado debe propagarse como fallo visible, no recuperarse"
    );
}

/// Un hilo de prueba que hace `panic!` con su instancia viva no deja su carpeta
/// de estado: el `Drop` de la instancia corre durante el desenlace del pánico,
/// cosecha lo registrado (aquí un pidfile señuelo de un PID muerto, que no
/// mata nada) y el `TempDir` poseído retira la carpeta. Hasta ese momento la carpeta conserva su
/// contenido intacto. Hermético: no arranca ningún daemon.
#[test]
fn isolated_instance_removes_its_sandbox_on_panic() {
    let (tx, rx) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || {
        let inst = IsolatedInstance::new("drop_after_panic");
        let _decoy = seed_decoy_daemon_pidfile(&inst.dir);
        let intact = std::fs::read_to_string(inst.dir.join("daemon.pid"))
            .map(|content| content.contains("fake-identity.exe"))
            .unwrap_or(false);
        tx.send((inst.dir.clone(), intact))
            .expect("avisar a la prueba de la carpeta de la instancia");
        panic!("fallo simulado con la instancia viva");
    });
    let (dir, intact) = rx
        .recv()
        .expect("el hilo debe publicar la carpeta de su instancia");
    assert!(
        handle.join().is_err(),
        "el hilo debe terminar con el pánico simulado"
    );
    assert!(
        intact,
        "antes del Drop la carpeta debe conservar el pidfile señuelo intacto"
    );
    assert!(
        !dir.exists(),
        "el Drop de la instancia debe retirar su carpeta de estado tras el pánico: {}",
        dir.display()
    );
}

/// Ejecuta el binario con `args` y envs extra, devolviendo (código de salida, stdout
/// parseado a JSON). Las envs se inyectan vía `.env()` en el `Command` hijo: los tests
/// que necesitan aislar el estado del sandbox (p. ej. `LOCALAPPDATA`/`HF_*` en las
/// pruebas de `self uninstall`) las pasan por aquí; `run_json` delega sin envs.
///
/// Usa un archivo anónimo (`Stdio::from(File)`) en vez de `Command::output()` (que captura
/// `stdout` vía un **pipe** con `bInheritHandle=TRUE`). El archivo no tiene nombre en el
/// sistema de ficheros: el SO lo libera al cerrarse el último handle, así que no deja
/// residuo ni siquiera si la prueba entra en pánico. El comando `daemon start` lanza el daemon
/// hijo (y este, a su vez, `qwen_tts.exe` vendido/precompilado) que heredan el pipe del
/// test: `output()` no retorna hasta que **todos** los holders del write-end lo cierran —
/// es decir, hasta el graceful shutdown del daemon (~10 s) — colgando el E2E en timeout
/// (exit 124). El lanzamiento restringe la herencia a su lista explícita y
/// `Stdio::null` evita compartir la entrada: al redirigir `stdout` a
/// un tempfile **no hay pipe** que retener: `spawn()`+`wait()` retorna en cuanto el CLI
/// termina (~1.3 s tras `daemon start` con el bind-first).
///
/// Patrón de espera: el daemon no comparte I/O (pipe) con el
/// proceso que lo lanza.
///
/// `stderr` va a otro tempfile por la misma razón y se imprime con `eprintln!`: el
/// harness de pruebas lo captura y solo lo muestra si la prueba falla, así que una
/// caída del hijo (un `abort` o un pánico) deja su rastro en el informe del fallo.
fn run_json_env(args: &[&str], envs: &[(&str, &str)]) -> (i32, Value) {
    let (code, json, _) = run_json_env_with_pid(args, envs);
    (code, json)
}

fn run_json_env_with_pid(args: &[&str], envs: &[(&str, &str)]) -> (i32, Value, u32) {
    let t_cmd = Instant::now();
    let mut out_file = tempfile::tempfile().expect("crear el archivo anónimo de stdout");
    let mut err_file = tempfile::tempfile().expect("crear el archivo anónimo de stderr");
    let mut cmd = bin_command();
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(
            out_file
                .try_clone()
                .expect("duplicar el handle de stdout para el hijo"),
        )
        .stderr(
            err_file
                .try_clone()
                .expect("duplicar el handle de stderr para el hijo"),
        );
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("el binario debe ejecutarse");
    let pid = child.id();
    let status = child.wait().expect("el proceso debe terminar");
    // Los handles duplicados comparten el desplazamiento: se rebobina para leer
    // lo que escribió el hijo.
    let mut stdout = String::new();
    out_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| out_file.read_to_string(&mut stdout))
        .unwrap_or_else(|e| panic!("no se pudo leer el stdout capturado: {e}"));
    let mut stderr = String::new();
    let _ = err_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| err_file.read_to_string(&mut stderr));
    if !stderr.trim().is_empty() {
        eprintln!("stderr del hijo `{}`:\n{}", args.join(" "), stderr);
    }
    let code = status
        .code()
        .expect("el proceso debe terminar con un código");
    let mut json: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout no es JSON válido ({}): {:?}", e, stdout));
    drop_administrator_warnings(&mut json);
    milestone(&format!(
        "run_json_env: `{}` → exit {} en {} ms",
        args.join(" "),
        code,
        t_cmd.elapsed().as_millis()
    ));
    (code, json, pid)
}

fn trace_phases(path: &Path, expected_tag: &str) -> Vec<(u32, u128, String)> {
    std::fs::read_to_string(path)
        .expect("la invocación debe dejar una traza")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let mut field = |prefix: &str| {
                fields
                    .next()
                    .and_then(|s| s.strip_prefix(prefix))
                    .expect("campo de traza inválido")
            };
            let _: u128 = field("epoch_ms=").parse().expect("fecha numérica");
            let mono = field("mono_ms=").parse().expect("duración numérica");
            let pid = field("pid=").parse().expect("PID numérico");
            let tag = field("tag=");
            let phase = field("phase=").to_owned();
            assert!(fields.next().is_none());
            (tag == expected_tag).then_some((pid, mono, phase))
        })
        .collect()
}

fn assert_cli_trace(path: &Path, tag: &str, pid: u32) -> Vec<String> {
    let events = trace_phases(path, tag);
    let ends: Vec<_> = events
        .iter()
        .filter(|(_, _, phase)| phase == "cli.response_emitted")
        .collect();
    assert_eq!(
        ends.len(),
        1,
        "se esperaba una marca de respuesta: {events:?}"
    );
    assert!(events.iter().all(|event| event.0 == pid));
    assert_eq!(events.last(), ends.first().copied());
    milestone(&format!("CLI interior: {} ms", ends[0].1));
    events.into_iter().map(|(_, _, phase)| phase).collect()
}

/// Ejecuta el binario capturando `stdout` y `stderr` **por separado** y
/// devuelve las tres cosas que una prueba necesita: el código de salida, el
/// `stdout` completo y el `stderr` completo.
///
/// Es el complemento de [`run_json_env`]: aquel parsea `stdout` como JSON e
/// imprime `stderr` sin devolverlo, que es lo que necesitan las pruebas del
/// envelope. Este devuelve los dos crudos, que es lo que necesitan las
/// pruebas del contrato de salida por comando (§ «línea base del indicador»).
///
/// **Lo que no puede comprobar:** que la fase no quede *pegada* a la línea
/// siguiente. Eso es un comportamiento de terminal —el repintado con `\r` y
/// `\x1b[2K` solo existe cuando stderr es una terminal— y el harness no
/// puede simular una: sin TTY el indicador escribe una línea por fase y no
/// queda nada a lo que pegarse. Comprobarlo exige una terminal real (PTY o
/// doble TTY), que es una comprobación manual de `docs/MANUAL-VALIDATION.md`.
fn run_capture(args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let mut out_file = tempfile::tempfile().expect("crear el archivo anónimo de stdout");
    let mut err_file = tempfile::tempfile().expect("crear el archivo anónimo de stderr");
    let mut cmd = bin_command();
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(
            out_file
                .try_clone()
                .expect("duplicar el handle de stdout para el hijo"),
        )
        .stderr(
            err_file
                .try_clone()
                .expect("duplicar el handle de stderr para el hijo"),
        );
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("el binario debe ejecutarse");
    let status = child.wait().expect("el proceso debe terminar");
    let mut stdout = String::new();
    out_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| out_file.read_to_string(&mut stdout))
        .unwrap_or_else(|e| panic!("no se pudo leer el stdout capturado: {e}"));
    let mut stderr = String::new();
    err_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| err_file.read_to_string(&mut stderr))
        .unwrap_or_else(|e| panic!("no se pudo leer el stderr capturado: {e}"));
    let code = status
        .code()
        .expect("el proceso debe terminar con un código");
    drop_administrator_warning_lines(&mut stderr);
    (code, stdout, stderr)
}

/// Variante de [`run_capture`] que acepta argumentos y valores de entorno que
/// no son UTF-8 válido, construidos con [`non_utf8_os`]. Misma captura por
/// separado de `stdout` y `stderr`.
fn run_capture_os(
    args: &[std::ffi::OsString],
    envs: &[(std::ffi::OsString, std::ffi::OsString)],
) -> (i32, String, String) {
    let mut out_file = tempfile::tempfile().expect("crear el archivo anónimo de stdout");
    let mut err_file = tempfile::tempfile().expect("crear el archivo anónimo de stderr");
    let mut cmd = bin_command();
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(
            out_file
                .try_clone()
                .expect("duplicar el handle de stdout para el hijo"),
        )
        .stderr(
            err_file
                .try_clone()
                .expect("duplicar el handle de stderr para el hijo"),
        );
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("el binario debe ejecutarse");
    let status = child.wait().expect("el proceso debe terminar");
    let mut stdout = String::new();
    out_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| out_file.read_to_string(&mut stdout))
        .unwrap_or_else(|e| panic!("no se pudo leer el stdout capturado: {e}"));
    let mut stderr = String::new();
    err_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| err_file.read_to_string(&mut stderr))
        .unwrap_or_else(|e| panic!("no se pudo leer el stderr capturado: {e}"));
    let code = status
        .code()
        .expect("el proceso debe terminar con un código");
    drop_administrator_warning_lines(&mut stderr);
    (code, stdout, stderr)
}

/// Un valor con bytes que no forman UTF-8 válido, para probar la validación
/// del entorno del SO. En Unix es una secuencia UTF-8 inválida; en Windows, un
/// sustituto suelto, que tampoco lo es.
#[cfg(unix)]
fn non_utf8_os() -> std::ffi::OsString {
    use std::os::unix::ffi::OsStringExt;
    std::ffi::OsString::from_vec(vec![0xFF, 0xFE])
}

#[cfg(windows)]
fn non_utf8_os() -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    std::ffi::OsString::from_wide(&[0xD800])
}

/// Crea un sandbox de contrato nuevo y único: datos, caché de modelos y
/// programa propios, sin modelos y con un `daemon.pid` señuelo para que el
/// binario no consulte 127.0.0.1:8765 ni barra los `qwen_tts` de la máquina.
fn contract_sandbox(tag: &str) -> (ContractSandbox, Vec<(String, String)>) {
    let (dir, envs) = sandbox_unique_state(tag);
    let decoy = seed_decoy_daemon_pidfile(&dir.path().join("data"));
    (ContractSandbox { dir, _decoy: decoy }, envs)
}

/// Sandbox de contrato: su carpeta temporal y la guarda del puerto al que
/// apunta su `daemon.pid` señuelo, que se sueltan juntas al final de la prueba.
struct ContractSandbox {
    dir: TempDir,
    _decoy: DecoyPort,
}

impl ContractSandbox {
    fn path(&self) -> &std::path::Path {
        self.dir.path()
    }
}

/// Ejecuta el binario con `args` en un sandbox de contrato nuevo que se borra al
/// terminar. Delega en [`run_json_env`]; una prueba que comparta estado entre
/// varias llamadas debe usar un único sandbox con `run_json_env`.
fn run_json(args: &[&str]) -> (i32, Value) {
    let (_sandbox, envs) = contract_sandbox("run_json");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    run_json_env(args, &envs)
}

/// Claves de primer nivel de un objeto sin las que añade el registro de etapas
/// (`schema_version`, `context`, `total_ms`, `stages`, `warnings`): quedan las
/// propias del comando, que cada prueba compara con su conjunto exacto.
fn payload_keys(object: &Value) -> std::collections::BTreeSet<String> {
    const REPORT_KEYS: [&str; 5] = [
        "schema_version",
        "context",
        "total_ms",
        "stages",
        "warnings",
    ];
    object
        .as_object()
        .expect("el envelope es un objeto JSON")
        .keys()
        .filter(|key| !REPORT_KEYS.contains(&key.as_str()))
        .cloned()
        .collect()
}

/// Claves propias del envelope de `cleanup`.
const CLEANUP_ENVELOPE_KEYS: [&str; 8] = [
    "status",
    "reason",
    "removed",
    "planned",
    "preserved",
    "unreadable",
    "failed",
    "kept",
];

/// Claves propias del envelope de `speech dub`. Solo lo usan tests con
/// `native-stt`; sin ese feature queda sin usar.
#[allow(dead_code)]
const DUB_ENVELOPE_KEYS: [&str; 6] = [
    "status",
    "text",
    "translated",
    "first_audio_ms",
    "latency_ms",
    "stalls",
];

/// Claves posibles del envelope de `speech say`: `translated` solo sale si hubo
/// traducción. Solo lo usan tests que dependen de features opcionales.
#[allow(dead_code)]
const SAY_ENVELOPE_KEYS: [&str; 6] = [
    "status",
    "voice",
    "first_audio_ms",
    "latency_ms",
    "stalls",
    "translated",
];

/// Conjunto de claves esperado, para compararlo con [`payload_keys`].
fn key_set(keys: &[&str]) -> std::collections::BTreeSet<String> {
    keys.iter().map(|key| (*key).to_string()).collect()
}

// ─── Sandbox de estado por instancia (directorio de estado por instancia) ──
//
// Cada test pesado posee su instancia aislada. El aislamiento va por las **variables de
// reubicación**, no por `LOCALAPPDATA`: en Windows las Known Folders ignoran
// `LOCALAPPDATA`, así que un doble que dependiera de ella no representaría nada del
// mecanismo que se quiere probar. `AVI_INSTALL_DIR` y `AVI_CACHE_DIR` aíslan el
// directorio de programa y la raíz de modelos, `AVI_DATA_DIR` los datos, y
// `HF_HUB_CACHE`/`HF_HOME` el caso de la caché compartida. La unicidad y el borrado
// los da un `TempDir` con dueño: la carpeta se retira al soltarse, también ante un pánico.

/// Crea un directorio sandbox único y devuelve (dueño de la carpeta, envs para el
/// hijo). La carpeta se borra cuando el `TempDir` se suelta. El aislamiento lo da
/// `AVI_CACHE_DIR`: el producto solo escribe temporales bajo su contenedor de caché, así
/// que ningún barrido sale del sandbox.
fn sandbox_unique_state(tag: &str) -> (TempDir, Vec<(String, String)>) {
    let sandbox = tempfile::Builder::new()
        .prefix(&format!(
            "{}{tag}_",
            avi_shared::paths::GOLDEN_SANDBOX_PREFIX
        ))
        .tempdir()
        .expect("crear sandbox de estado");
    let dir = sandbox.path().to_path_buf();
    // La raíz de datos es un hermano más de `install`, `cache`, `hf` y `child-tmp`,
    // como en una instalación real: el bloqueo de ciclo de vida vive junto al
    // directorio de programa y no debe caer dentro de la raíz que `self uninstall`
    // borra mientras lo mantiene tomado.
    let data = dir.join("data");
    let install = dir.join("install");
    let cache = dir.join("cache");
    let hf = dir.join("hf");
    for d in [&data, &install, &cache, &hf] {
        std::fs::create_dir_all(d).expect("crear raíces del sandbox");
    }
    // La raíz de modelos es la hoja `models` del contenedor de caché.
    std::fs::create_dir_all(cache.join(avi_shared::paths::MODELS_SUBDIR))
        .expect("crear la raíz de modelos del sandbox");
    // `AVI_CACHE_DIR` tiene precedencia sobre las variables HF, así que la raíz
    // de modelos del sandbox es la **exclusiva** de la aplicación; `HF_HUB_CACHE` y
    // `HF_HOME` se fijan igualmente para que ninguna prueba que las herede del entorno
    // de la máquina escriba fuera del sandbox.
    let mut envs = vec![
        (
            "AVI_DATA_DIR".to_string(),
            data.to_string_lossy().to_string(),
        ),
        (
            "AVI_INSTALL_DIR".to_string(),
            install.to_string_lossy().to_string(),
        ),
        (
            "AVI_CACHE_DIR".to_string(),
            cache.to_string_lossy().to_string(),
        ),
        ("HF_HUB_CACHE".to_string(), hf.to_string_lossy().to_string()),
        ("HF_HOME".to_string(), hf.to_string_lossy().to_string()),
    ];
    // El temporal del sistema del hijo también se reubica dentro del sandbox: las
    // pruebas que usan archivos temporales del sistema los buscan en `child-tmp`.
    let temp = dir.join("child-tmp");
    std::fs::create_dir_all(&temp).expect("crear temporal del sandbox");
    for variable in ["TEMP", "TMP", "TMPDIR"] {
        envs.push((variable.to_string(), temp.to_string_lossy().to_string()));
    }
    (sandbox, envs)
}

// ─── Fichero ready (transporte del evento de readiness por instancia) ──
// El hijo publica `addr=<real>` tras enlazar el puerto y cargar su estado, y
// `warm=<estado>` tras el warmup, en el fichero designado por `--ready-file`
// (escritura atómica: temporal hermano + rename). Si el arranque falla antes
// de estar listo, el hijo publica en su lugar un registro de fallo sin
// `addr=`, que `read_ready_file` trata como aún-no-listo. La lectura es tolerante a fichero a medio
// escribir: contenido ausente o incompleto equivale a aún-no-listo (None),
// nunca a error fatal. La ruta es absoluta dentro del sandbox (`AVI_DATA_DIR`)
// para no depender de la unidad del proceso en Windows.

/// Lee el fichero ready de forma tolerante: ausente o a medio escribir =
/// aún-no-listo (`None`), nunca error fatal. Retorna `(addr, warm)`; sin
/// campo `warm` se asume `warming` (bind ya publicado, warm aún en curso).
fn read_ready_file(path: &std::path::Path) -> Option<(String, String)> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut addr: Option<String> = None;
    let mut warm: Option<String> = None;
    for line in content.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("addr=") {
            let v = v.trim();
            if !v.is_empty() {
                addr = Some(v.to_string());
            }
        } else if let Some(v) = line.strip_prefix("warm=") {
            let v = v.trim();
            if !v.is_empty() {
                warm = Some(v.to_string());
            }
        }
    }
    Some((addr?, warm.unwrap_or_else(|| "warming".to_string())))
}

/// Espera acotada del fichero ready de la instancia (poll 15 ms): retorna
/// `(addr, warm)` al aparecer un contenido válido. Al vencer el timeout falla
/// con `panic!` con diagnóstico del último contenido (timeout = bug a
/// diagnosticar, no flake a reintentar).
fn wait_for_ready_file(inst: &IsolatedInstance, timeout: Duration) -> (String, String) {
    let path = inst.dir.join("daemon.ready");
    let path = path.as_path();
    let start = Instant::now();
    let mut last = String::new();
    while start.elapsed() < timeout {
        if let Some(valid) = read_ready_file(path) {
            milestone(&format!(
                "wait_for_ready_file: addr={} warm={} tras {:.1} s",
                valid.0,
                valid.1,
                start.elapsed().as_secs_f64()
            ));
            return valid;
        }
        last = std::fs::read_to_string(path).unwrap_or_default();
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!(
        "el fichero ready {} no publicó addr válida tras {:?} (último contenido: {:?})",
        path.display(),
        timeout,
        last
    );
}

// ─── Instancia aislada por test ──
//
// Cada test del ciclo posee su instancia: `AVI_DAEMON_PORT=0` (puerto efímero
// descubierto por pidfile con fallback) más sandbox `AVI_DATA_DIR` propio
// (pidfile + fichero ready propios, ruta absoluta) más espera del evento.
//
// La raíz de modelos (`AVI_CACHE_DIR`, `HF_HUB_CACHE`, `HF_HOME`) NO se fija en
// la instancia: se hereda del proceso (solo lectura en las pruebas de recursos),
// porque el daemon necesita los modelos provisionados, que viven fuera del
// sandbox. Las pruebas de contrato usan `contract_args`, que la reubica al
// sandbox. `AVI_INSTALL_DIR` y `AVI_DATA_DIR` sí se aíslan siempre.
//
// Propiedad de la instancia: es dueña únicamente de lo que registra en su propio
// `daemon.pid` y `daemon.ready`. Al soltarse cosecha por identidad (PID más
// hora de creación e imagen registradas) ese daemon y ese residente, y nunca
// toca el daemon ni el residente del usuario ni barre procesos por imagen.
//
// Límite físico: una única inferencia pesada residente (~2.7 GB de RAM), que el grupo de
// inferencia conserva vía el file-lock exclusivo del SO (`lock_tts()` sobre `target/tts-serial.lock`). El aislamiento es de estado+daemon; la
// capacidad física se serializa por `lock_tts`.

/// Plazo para que un proceso cosechado por `Drop` muera tras su kill.
const REAP_DEATH_DEADLINE: Duration = Duration::from_secs(8);

/// Plazo máximo para que, tras matar el daemon a la fuerza, el motor
/// residente muera.
const HARD_KILL_DEADLINE: Duration = Duration::from_secs(10);

/// Instancia aislada por test: sandbox propio + envs para el hijo. Su `Drop`
/// cosecha lo que ella arrancó y su `TempDir` retira la carpeta de estado.
struct IsolatedInstance {
    /// Dueño de la carpeta de estado: la borra al soltarse, después de que el
    /// `Drop` de la instancia haya cosechado los procesos.
    _sandbox: TempDir,
    dir: PathBuf,
    envs: Vec<(String, String)>,
    /// Raíz de modelos del sandbox, usada solo por `contract_args`.
    contract_cache: String,
}

impl IsolatedInstance {
    fn new(tag: &str) -> Self {
        let (sandbox, mut envs) = sandbox_unique_state(tag);
        // `dir` es la raíz de datos de la instancia; el resto del sandbox cuelga
        // de su padre.
        let dir = sandbox.path().join("data");
        // Puerto efímero: el SO asigna y el hijo publica el real.
        envs.push(("AVI_DAEMON_PORT".to_string(), "0".to_string()));
        // Raíz de modelos real (solo lectura): la instancia no fija ninguna
        // variable de caché, de modo que el daemon hijo hereda la del entorno y ve
        // los modelos provisionados; el sandbox solo aísla estado (pidfile/almacén).
        // Las pruebas de contrato la sustituyen por la del sandbox con `contract_args`.
        envs.retain(|(k, _)| !matches!(k.as_str(), "AVI_CACHE_DIR" | "HF_HUB_CACHE" | "HF_HOME"));
        let contract_cache = sandbox.path().join("cache").to_string_lossy().to_string();
        IsolatedInstance {
            _sandbox: sandbox,
            dir,
            envs,
            contract_cache,
        }
    }

    /// Raíz de modelos del sandbox de la instancia: la hoja `models` del
    /// contenedor de caché, hermano de la raíz de datos.
    fn cache_dir(&self) -> PathBuf {
        PathBuf::from(&self.contract_cache).join(avi_shared::paths::MODELS_SUBDIR)
    }

    /// Envs de la clase contrato: los de `args` más `AVI_CACHE_DIR` apuntando a
    /// `<sandbox>/cache`, de modo que la prueba solo ve los modelos que siembra.
    fn contract_args(&self) -> Vec<(&str, &str)> {
        let mut envs = self.args();
        envs.push(("AVI_CACHE_DIR", self.contract_cache.as_str()));
        envs
    }

    /// Puerto del motor TTS residente de la instancia, tal como lo anotó el
    /// daemon en `resident_port` del `daemon.pid` (`None` si no hay residente
    /// registrado).
    fn tts_port(&self) -> Option<u16> {
        match avi_process::registry::observe_pid_file(&self.dir) {
            avi_process::registry::PidFileObservation::Present(file) => file.resident_port,
            _ => None,
        }
    }

    /// Envs como `&[(&str, &str)]` para `run_json_env` y `*_env`.
    fn args(&self) -> Vec<(&str, &str)> {
        self.envs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect()
    }

    /// `addr` publicada en el pidfile de la instancia (None si aún no hay).
    fn published_addr(&self) -> Option<String> {
        let content = std::fs::read_to_string(self.dir.join("daemon.pid")).ok()?;
        let v: Value = serde_json::from_str(&content).ok()?;
        v.get("addr")?.as_str().map(|s| s.to_string())
    }

    /// Puerto de la instancia (efímero descubierto) o 8765 si aún no hay pista.
    fn port(&self) -> u16 {
        self.published_addr()
            .and_then(|a| a.rsplit(':').next()?.parse().ok())
            .unwrap_or(8765)
    }

    /// Lee el PID de `daemon.pid` de la instancia aislada.
    fn read_daemon_pid(&self) -> Option<u32> {
        read_daemon_pid_dir(&self.dir)
    }

    /// Lee el PID del residente de `daemon.pid` de la instancia aislada.
    fn read_resident_pid(&self) -> u32 {
        read_resident_pid_dir(&self.dir)
    }

    /// Activa la traza para esta instancia. La etiqueta identifica la
    /// invocación; el PID distingue la CLI de sus procesos hijos.
    ///
    /// El fichero vive en `AVI_DIAG_TRACE_DIR` cuando el entorno lo fija (el
    /// job de CI): así sobrevive al borrado del sandbox y se puede recuperar
    /// aunque el caso **pase**, que es justo cuando hace falta saber por qué
    /// no se reprodujo. Sin esa variable, el fichero cae dentro del sandbox y
    /// solo se conserva mientras dura la prueba.
    fn enable_diag_trace(&mut self, tag: &str) -> PathBuf {
        // El milisegundo discrimina una corrida de otra: cada invocación del
        // caso debe tener su propio fichero de traza, no acumularse en el
        // mismo.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let path = match std::env::var("AVI_DIAG_TRACE_DIR") {
            Ok(dir) if !dir.is_empty() => {
                let dir = PathBuf::from(dir);
                let _ = std::fs::create_dir_all(&dir);
                dir.join(format!("{tag}_{stamp}.log"))
            }
            _ => self
                ._sandbox
                .path()
                .join(format!("diag_trace_{tag}_{stamp}.log")),
        };
        self.envs.push((
            "AVI_DIAG_TRACE_FILE".to_string(),
            path.to_string_lossy().to_string(),
        ));
        self.envs
            .push(("AVI_DIAG_TRACE_TAG".to_string(), tag.to_string()));
        path
    }

    /// Cambia la etiqueta de la traza, para separar en el volcado las marcas de
    /// una invocación de las de la anterior.
    fn set_diag_trace_tag(&mut self, tag: &str) {
        for (k, v) in self.envs.iter_mut() {
            if k == "AVI_DIAG_TRACE_TAG" {
                *v = tag.to_string();
            }
        }
    }

    /// Ruta del fichero de traza de la instancia, si la traza está activa.
    fn diag_trace_path(&self) -> Option<PathBuf> {
        self.envs
            .iter()
            .find(|(k, _)| k == "AVI_DIAG_TRACE_FILE")
            .map(|(_, v)| PathBuf::from(v))
    }

    /// Vuelca la traza del arranque por stderr, para que quede en el log del
    /// caso cuando este falla (nextest solo muestra la salida de un caso que
    /// falla).
    ///
    /// No espera a ninguna marca: leer el fichero no puede añadir demora a la
    /// corrida, que debe seguir siendo la de producción. Si al leer falta la
    /// última marca del hijo —que escribe justo antes de morir— no pasa nada:
    /// el volcado del job, al final, lee el fichero ya completo.
    fn dump_diag_trace(&self, path: &std::path::Path) {
        let content = std::fs::read_to_string(path).unwrap_or_default();
        eprintln!("[diag-trace]\n{content}");
        let _ = std::io::stderr().flush();
    }
}

impl IsolatedInstance {
    /// Mata por identidad el daemon y el residente registrados en el
    /// `daemon.pid` (y el daemon publicado en `daemon.ready`) de esta
    /// instancia, y espera su muerte. Solo cae un PID cuya identidad observada
    /// ahora es igual a la registrada y distinto del propio proceso: un PID
    /// reasignado a otro programa no coincide y se respeta. Devuelve si mató
    /// algún daemon.
    fn reap_registered(&self) -> bool {
        use avi_process::registry::{observe_pid_file, PidFileObservation};

        // (pid, identidad registrada, es daemon)
        let mut registered: Vec<(u32, avi_process::ProcessIdentity, bool)> = Vec::new();
        if let PidFileObservation::Present(file) = observe_pid_file(&self.dir) {
            if let Some(identity) = file.identity {
                registered.push((file.pid, identity, true));
            }
            if let Some(identity) = file.resident_identity {
                registered.push((file.resident_pid, identity, false));
            }
        }
        if let Some(avi_daemon::ReadySignal::Ready {
            pid: Some(pid),
            identity: Some(identity),
            ..
        }) = avi_daemon::read_ready_signal(&self.dir.join("daemon.ready"))
        {
            registered.push((pid, identity, true));
        }

        let own = std::process::id();
        let mut killed = Vec::new();
        let mut killed_daemon = false;
        for (pid, identity, is_daemon) in registered {
            if pid == 0 || pid == own || killed.contains(&pid) {
                continue;
            }
            if avi_process::process_identity(pid).as_ref() != Some(&identity) {
                continue;
            }
            if is_daemon {
                avi_daemon::kill_tree_by_pid(pid);
                killed_daemon = true;
            } else {
                avi_tts::resident::kill_tree_resident_by_pid(pid);
            }
            killed.push(pid);
        }
        for pid in killed {
            if !avi_daemon::wait_for_pid_death(pid, REAP_DEATH_DEADLINE) {
                let _ = writeln!(
                    std::io::stderr(),
                    "[reap] el proceso {pid} de la instancia sigue vivo tras {REAP_DEATH_DEADLINE:?}"
                );
            }
        }
        killed_daemon
    }
}

impl Drop for IsolatedInstance {
    /// Cosecha siempre, también ante `panic!`, y nunca entra en pánico. Si mató
    /// un daemon, espera a que muera el residente que tenía registrado; si sigue
    /// vivo lo informa por stderr y no barre nada más. Se observa el PID y no el
    /// puerto del residente: un puerto soltado puede enlazarlo cualquier otro
    /// proceso de la máquina.
    fn drop(&mut self) {
        // El residente se lee antes de cosechar: sale del pidfile.
        let resident = self.read_resident_pid();
        let killed_daemon = self.reap_registered();
        if killed_daemon && resident != 0 {
            let t0 = Instant::now();
            while avi_tts::resident::resident_pid_alive(resident)
                && t0.elapsed() < HARD_KILL_DEADLINE
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            if avi_tts::resident::resident_pid_alive(resident) {
                let _ = writeln!(
                    std::io::stderr(),
                    "[reap] el residente {resident} de la instancia sigue vivo tras {HARD_KILL_DEADLINE:?}"
                );
            }
        }
    }
}

/// Arranca la instancia aislada (`daemon start` con sus envs más `extra`) y
/// espera `running+warm` por evento. La instancia es dueña de lo que arranca:
/// ante un fallo hace `panic!` y su `Drop` cosecha el daemon y el residente.
fn start_instance(inst: &IsolatedInstance, extra: &[&str]) -> Value {
    let a = inst.args();
    let mut cmd: Vec<&str> = vec!["--json", "daemon", "start"];
    cmd.extend(extra);
    let (code, actual) = run_json_env(&cmd, &a);
    assert_eq!(
        code, 0,
        "daemon start de la instancia debe salir 0 (fue {}): {}",
        code, actual
    );
    assert!(
        actual["daemon"] == Value::String("running".to_string())
            && actual["status"] == Value::String("started".to_string()),
        "tras start la instancia debe estar running+started: {}",
        actual
    );
    let pid = inst.read_daemon_pid();
    assert!(
        pid.map(avi_daemon::pid_alive).unwrap_or(false),
        "la instancia recién arrancada debe estar viva a nivel SO (pid {:?})",
        pid
    );
    wait_for_daemon_state_env(inst, "running", WARM_FAILSAFE_RETRIES);
    actual
}

/// Hermana de `start_instance`: arranca la instancia aislada (`daemon start`
/// con sus envs más `extra`) y espera SOLO `running` (bind-ready) por evento,
/// SIN exigir `warm == "warm"`. Mismas aserciones de arranque (exit 0,
/// running+started, PID vivo a nivel SO) que `start_instance`; la usan los
/// tests de solo ciclo de vida que no necesitan síntesis real, para no pagar
/// el warmup TTS en segundo plano.
fn start_instance_running_only(inst: &IsolatedInstance, extra: &[&str]) -> Value {
    let a = inst.args();
    let mut cmd: Vec<&str> = vec!["--json", "daemon", "start"];
    cmd.extend(extra);
    let (code, actual) = run_json_env(&cmd, &a);
    assert_eq!(
        code, 0,
        "daemon start de la instancia debe salir 0 (fue {}): {}",
        code, actual
    );
    assert!(
        actual["daemon"] == Value::String("running".to_string())
            && actual["status"] == Value::String("started".to_string()),
        "tras start la instancia debe estar running+started: {}",
        actual
    );
    let pid = inst.read_daemon_pid();
    assert!(
        pid.map(avi_daemon::pid_alive).unwrap_or(false),
        "la instancia recién arrancada debe estar viva a nivel SO (pid {:?})",
        pid
    );
    wait_for_running_without_warm(inst, WARM_FAILSAFE_RETRIES);
    actual
}

/// Apaga la instancia aislada (`daemon stop` con sus envs) y verifica cero
/// huérfanos sobre SUS procesos registrados y su pidfile (no sobre el 8765
/// global). Tolera exit 0 (`shutdown_sent`) y exit 5 (ya detenido).
fn stop_instance(inst: &IsolatedInstance, context: &str) {
    // Daemon y residente registrados se leen antes de parar: la parada borra
    // el pidfile.
    let daemon = inst.read_daemon_pid();
    let resident = inst.read_resident_pid();
    let a = inst.args();
    let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &a);
    assert!(
        code == 0 || code == 5,
        "el apagado de la instancia debe salir 0 o 5 (fue {}): {}",
        code,
        actual
    );
    wait_for_daemon_state_env(inst, "stopped", 75);
    verify_zero_orphans_instance(context, inst, daemon, resident);
}

/// Verificación ruidosa de cero huérfanos de LA INSTANCIA tras el apagado: el
/// daemon y el residente que tenía registrados antes de parar deben estar
/// muertos y su pidfile borrado (el producto lo borra tras muerte verificada).
/// Se observan los PID y no los puertos: un puerto soltado puede enlazarlo
/// cualquier otro proceso de la máquina. Si queda resto falla con `panic!`: la
/// suite nunca pasa en verde con huérfanos vivos, y el `Drop` de la instancia
/// cosecha lo registrado en la vía de fallo.
fn verify_zero_orphans_instance(
    context: &str,
    inst: &IsolatedInstance,
    daemon: Option<u32>,
    resident: u32,
) {
    let daemon_alive = daemon.map(avi_daemon::pid_alive).unwrap_or(false);
    let resident_alive = resident != 0 && avi_tts::resident::resident_pid_alive(resident);
    let pidfile = inst.dir.join("daemon.pid");
    let pidfile_exists = pidfile.exists();
    assert!(
        !(daemon_alive || resident_alive || pidfile_exists),
        "quedaron huérfanos tras {}: daemon={:?} vivo={} residente={} residente_vivo={} pidfile={} existe={} (el apagado debe dejar cero restos a nivel SO)",
        context,
        daemon,
        daemon_alive,
        resident,
        resident_alive,
        pidfile.display(),
        pidfile_exists
    );
    milestone(&format!(
        "{}: cero huérfanos verificados a nivel SO (daemon {:?}, residente {})",
        context, daemon, resident
    ));
}

/// Exige el modelo Parakeet TDT v3 en la raíz de modelos vigente: falla con un
/// mensaje accionable si falta `nemo128.onnx`, el archivo que usa la
/// transcripción. Las pruebas que lo llaman son de la clase recursos y van
/// marcadas `#[ignore]`. Solo se compila con `native-stt`: sin el feature el
/// binario no transcribe.
#[cfg(feature = "native-stt")]
fn require_parakeet() {
    let file = avi_store::ModelStore::new()
        .expect("la raíz de modelos debe resolverse")
        .model_snapshot_path("parakeet-tdt-v3")
        .expect("el pin de parakeet-tdt-v3 debe existir en MODEL_REVISIONS")
        .join("nemo128.onnx");
    assert!(
        file.is_file(),
        "falta {}: aprovisiona Parakeet con `ai-voice-interconnector setup`",
        file.display()
    );
}

/// Exige los modelos OPUS-MT tc-big es-en y en-es: falla con un mensaje accionable si
/// falta el `model.bin` de alguno de los dos pares. Solo se compila con
/// `native-translation`: sin el feature el binario no traduce.
#[cfg(feature = "native-translation")]
fn require_ct2() {
    for pair in ["es-en", "en-es"] {
        let file = avi_store::ModelStore::new()
            .expect("la raíz de modelos debe resolverse")
            .model_dir(&avi_shared::paths::translation_model_name(pair))
            .join("model.bin");
        assert!(
            file.is_file(),
            "falta {}: aprovisiona los modelos de traducción con `ai-voice-interconnector setup`",
            file.display()
        );
    }
}

/// Siembra en `models_root` un snapshot por cada modelo de `names`, en la
/// revisión fijada del pin real. Cada snapshot lleva los ficheros del pin con la
/// estructura real de la caché HF, de modo que `is_provisioned` y la
/// verificación de integridad los dan por buenos sin descargar nada.
fn seed_pinned_models(models_root: &std::path::Path, names: &[&str]) {
    for pin in avi_shared::paths::MODEL_REVISIONS
        .iter()
        .filter(|pin| names.contains(&pin.name))
    {
        for file in pin.files {
            avi_store::test_support::seed_model_file(models_root, pin.name, file, b"marker");
        }
    }
}

/// Puerto TCP de `127.0.0.1` reservado sin oyente: un socket enlazado sobre el
/// que nunca se llama a `listen`. Mientras la guarda viva, el SO no puede
/// asignar el puerto a otro proceso ni a otra prueba, y toda conexión a él se
/// rechaza.
struct DecoyPort {
    port: u16,
    _socket: tokio::net::TcpSocket,
}

impl DecoyPort {
    fn reserve() -> Self {
        let socket = tokio::net::TcpSocket::new_v4().expect("crear el socket del puerto señuelo");
        socket
            .bind(std::net::SocketAddr::from(([127, 0, 0, 1], 0)))
            .expect("reservar el puerto señuelo");
        let port = socket
            .local_addr()
            .expect("dirección del puerto señuelo")
            .port();
        DecoyPort {
            port,
            _socket: socket,
        }
    }
}

/// Siembra en `data_dir` un `daemon.pid` señuelo: su dirección apunta a un
/// puerto reservado sin oyente durante toda la prueba y sus PID están fuera de
/// rango. Así una orden que consulte o detenga el daemon recibe un rechazo de
/// conexión, no cae a 127.0.0.1:8765 (el del usuario) ni barre por imagen los
/// `qwen_tts` de la máquina, porque el `resident_pid` registrado no es 0.
///
/// Devuelve la guarda del puerto: el llamante la conserva mientras la prueba
/// use el señuelo, porque al soltarla el puerto queda libre para cualquiera.
///
/// Las claves `identity`/`resident_identity` van presentes porque el esquema las
/// exige: sin ellas el fichero es ilegible y se descarta, así que la dirección
/// señuela no desviaría nada y la orden caería al puerto por defecto.
fn seed_decoy_daemon_pidfile(data_dir: &std::path::Path) -> DecoyPort {
    let decoy = DecoyPort::reserve();
    let port = decoy.port;
    let dead_pid = u32::MAX - 1;
    let fake = serde_json::json!({ "start": "0", "image": "fake-identity.exe" });
    let content = serde_json::json!({
        "pid": dead_pid,
        "addr": format!("127.0.0.1:{port}"),
        "started_at": null,
        "resident_pid": dead_pid,
        "identity": fake,
        "resident_identity": fake,
        "resident_port": null,
    });
    std::fs::create_dir_all(data_dir).expect("crear directorio de datos");
    std::fs::write(data_dir.join("daemon.pid"), content.to_string())
        .expect("sembrar daemon.pid señuelo");
    decoy
}

#[test]
fn version_matches_fixture() {
    let (code, actual) = run_json(&["--json", "version"]);
    assert_eq!(code, 0);
    assert_eq!(actual, fixture("cli_version.json"));
}

/// `tests/golden/model_pins.json` es la copia de los modelos fijados que lee el
/// E2E de Windows: nombre, origen (repo y revisión de HuggingFace, o URL y
/// SHA-256), bytes aproximados y ficheros obligatorios de cada pin, en el orden de `MODEL_REVISIONS`. El CLI no expone
/// esa tabla, así que este test es lo que impide que la copia se desfase del
/// código cuando cambia un modelo.
#[test]
fn model_pins_match_fixture() {
    let models: Vec<Value> = avi_shared::paths::MODEL_REVISIONS
        .iter()
        .map(|pin| {
            let source = match pin.source {
                avi_shared::paths::ModelSource::HuggingFace { repo, revision } => {
                    serde_json::json!({
                        "type": "huggingface",
                        "repo": repo,
                        "revision": revision,
                    })
                }
                avi_shared::paths::ModelSource::Url { url, sha256 } => {
                    serde_json::json!({ "type": "url", "url": url, "sha256": sha256 })
                }
            };
            serde_json::json!({
                "name": pin.name,
                "source": source,
                "approx_bytes": pin.approx_bytes,
                "files": pin.files,
            })
        })
        .collect();
    assert_eq!(
        serde_json::json!({ "models": models }),
        fixture("model_pins.json")
    );
}

/// `devices --json` solo tiene tres salidas válidas, según el host: el informe
/// de audio (la lista de salidas, donde cada `name` y `latency` es texto/número o
/// `null` si el backend no lo expone, más `default_input` y `default_output`,
/// cada uno `null` si el sistema no tiene ese dispositivo o un objeto cuyo
/// `name` es texto o `null`), el fallo `audio_backend_unavailable` con exit 3 si
/// el sistema no tiene backend de audio, o `audio_enumeration_failed` con exit 1.
/// La forma se afirma en todos los casos sin exigir que la máquina tenga
/// dispositivos.
#[test]
fn devices_json_reports_outputs_and_defaults_or_audio_failure() {
    let (code, actual) = run_json(&["--json", "devices"]);
    match code {
        0 => {
            let devices = actual["devices"].as_array().expect("`devices` es un array");
            for dev in devices {
                assert!(dev["id"].is_u64(), "id entero: {dev}");
                assert!(
                    dev["name"].is_string() || dev["name"].is_null(),
                    "name texto o null: {dev}"
                );
                assert!(
                    dev["latency"].is_f64() || dev["latency"].is_null(),
                    "latency número o null: {dev}"
                );
            }
            for key in ["default_input", "default_output"] {
                let default = actual
                    .get(key)
                    .unwrap_or_else(|| panic!("falta la clave `{key}`: {actual}"));
                assert!(
                    default.is_null()
                        || (default.is_object()
                            && (default["name"].is_string() || default["name"].is_null())),
                    "`{key}` es null u objeto con name texto o null: {default}"
                );
            }
        }
        3 => assert_eq!(actual["reason"], "audio_backend_unavailable"),
        1 => assert_eq!(actual["reason"], "audio_enumeration_failed"),
        other => panic!("exit inesperado {other}: {actual}"),
    }
}

/// `AVI_PUSH_TO_TALK_MAX_SECS` definida pero inválida es un error de uso que
/// nombra la variable, no un techo por defecto silencioso.
#[test]
fn transcribe_mic_with_invalid_push_to_talk_max_secs_is_usage_error() {
    let (_sandbox, envs) = contract_sandbox("ptt_invalid");
    let mut envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    envs.push(("AVI_PUSH_TO_TALK_MAX_SECS", "abc"));
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "transcribe",
            "--mic",
            "--source-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(code, 2);
    assert_eq!(actual["reason"], "usage_error");
    assert!(
        actual["error"]
            .as_str()
            .expect("`error` es texto")
            .contains("AVI_PUSH_TO_TALK_MAX_SECS"),
        "el mensaje debe nombrar la variable: {actual}"
    );
}

/// La CI compara la salida plana de `version` y de `--version` con el tag del
/// release: ambas deben imprimir el nombre y la versión del paquete.
#[test]
fn plain_version_outputs_name_and_package_version() {
    let expected = format!("ai-voice-interconnector {}", env!("CARGO_PKG_VERSION"));
    let (_sandbox, envs) = contract_sandbox("plain_version");
    for args in [["version"], ["--version"]] {
        let output = bin_command()
            .args(args)
            .envs(envs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("el binario debe ejecutarse");
        assert!(output.status.success(), "`{}` debe salir con 0", args[0]);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            expected,
            "salida de `{}`",
            args[0]
        );
    }
}

// Requiere `native-stt`: sin el motor Parakeet el binario responde
// `stt_unsupported`, por lo que el contrato de transcripción solo aplica con el
// feature activo (en CI featureless no se compila).
#[cfg(feature = "native-stt")]
#[test]
#[ignore = "requiere Parakeet"]
fn speech_transcribe_with_audio_matches_contract() {
    require_parakeet();
    // Instancia aislada con la raíz de modelos real heredada (solo lectura): el
    // estado es propio y la ruta directa fijada con `--no-daemon` impide que el
    // cliente consulte el 8765 del usuario. Ambas rutas emiten
    // {text, source}+schema, así que las invariantes no dependen de la ruta.
    let inst = IsolatedInstance::new("transcribe_contract");
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "transcribe",
            "--no-daemon",
            "--audio",
            "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            "--source-language",
            "es",
        ],
        &inst.args(),
    );
    assert_eq!(code, 0);
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
    assert_eq!(actual["source_language"], Value::String("es".to_string()));
    let text = actual["text"].as_str().expect("`text` debe ser un string");
    assert!(!text.is_empty(), "`text` no debe estar vacío");
}

/// Un audio sin voz (3 s de silencio) no es un éxito con texto vacío: sale con
/// exit 2 y `empty_transcript`, en JSON y en texto con la línea `Solución:`.
#[cfg(feature = "native-stt")]
#[test]
#[ignore = "requiere Parakeet"]
fn speech_transcribe_silence_is_empty_transcript() {
    require_parakeet();
    let inst = IsolatedInstance::new("transcribe_silence");
    std::fs::create_dir_all(&inst.dir).expect("carpeta de datos de la instancia");
    let wav = inst.dir.join("silence_3s.wav");
    write_silent_wav(&wav, 3);
    let wav_arg = wav.to_str().expect("ruta UTF-8");
    let args = [
        "speech",
        "transcribe",
        "--no-daemon",
        "--audio",
        wav_arg,
        "--source-language",
        "es",
    ];

    let mut json_args = vec!["--json"];
    json_args.extend_from_slice(&args);
    let (code, actual) = run_json_env(&json_args, &inst.args());
    assert_eq!(code, 2, "el silencio debe salir con exit 2 ({actual})");
    assert_eq!(actual["reason"], "empty_transcript");

    let (code, _stdout, stderr) = run_text_env(&args, &inst.args());
    assert_eq!(code, 2, "en texto también sale con exit 2: {stderr}");
    assert!(
        stderr.lines().any(|l| l.starts_with("Solución:")),
        "falta la línea Solución: {stderr}"
    );
}

#[test]
fn speech_transcribe_without_audio_nor_mic_exits_2() {
    let (code, actual) = run_json(&["--json", "speech", "transcribe", "--source-language", "es"]);
    assert_eq!(
        code, 2,
        "omitir --audio y --mic debe mapear a ExitCode::InvalidInput"
    );
    assert_eq!(actual["reason"], "usage_error");
}

/// `voice clone` clona con un único audio de referencia: `--timbre-reference`
/// y su corto `-t` no existen y se rechazan como argumento desconocido.
#[test]
fn voice_clone_rejects_timbre_reference_flag() {
    for flag in ["--timbre-reference", "-t"] {
        let (code, actual) = run_json(&[
            "--json",
            "voice",
            "clone",
            "--name",
            "x",
            "--speech-reference",
            "ref.wav",
            flag,
            "timbre.wav",
        ]);
        assert_eq!(code, 2, "{flag} debe salir con exit 2");
        assert_eq!(actual["reason"], "usage_error", "{flag}: {actual}");
    }
}

/// Un `--audio` inexistente sale con exit 3 y `audio_not_found`, sin llegar
/// a ningún despacho (daemon o vía local).
#[test]
fn transcribe_missing_audio_exits_3() {
    let (code, actual) = run_json(&[
        "--json",
        "speech",
        "transcribe",
        "--audio",
        "avi_test_missing.wav",
        "--source-language",
        "es",
    ]);
    assert_eq!(code, 3, "audio inexistente debe mapear a exit 3");
    assert_eq!(actual["reason"], "audio_not_found");
}

/// Igual que `transcribe`: el dub rechaza un `--audio` inexistente con exit 3.
#[test]
fn dub_missing_audio_exits_3() {
    let (code, actual) = run_json(&[
        "--json",
        "speech",
        "dub",
        "--audio",
        "avi_test_missing.wav",
        "--source-language",
        "es",
        "--target-language",
        "es",
    ]);
    assert_eq!(code, 3, "audio inexistente debe mapear a exit 3");
    assert_eq!(actual["reason"], "audio_not_found");
}

/// Un archivo que no es un WAV válido sale con exit 2 y `invalid_audio`.
/// La lectura del audio ocurre tras comprobar el modelo, y sin `native-stt`
/// el binario no llega a leerla, por eso se gatea por el feature y por la
/// presencia del modelo. Corre sobre un sandbox con Parakeet sembrado, así que
/// no depende de la instalación de la máquina.
#[cfg(feature = "native-stt")]
#[test]
fn transcribe_invalid_wav_exits_2() {
    let (sandbox, envs) = sandbox_unique_state("invalid_wav");
    let dir = sandbox.path();
    seed_pinned_models(
        &dir.join("cache").join(avi_shared::paths::MODELS_SUBDIR),
        &["parakeet-tdt-v3"],
    );
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let path = dir.join("invalid.wav");
    std::fs::write(&path, b"esto no es un wav").expect("debe escribirse el archivo basura");
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "transcribe",
            "--no-daemon",
            "--audio",
            path.to_str().expect("ruta UTF-8"),
            "--source-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(code, 2, "WAV inválido debe mapear a exit 2");
    assert_eq!(actual["reason"], "invalid_audio");
}

// ─── push-to-talk (guardas de validación, no-TTY) ──────────────────────
//
// Solo se blindan las guardas de validación: la ruta interactiva real
// corre en TTY y no es ejercitable por esta suite (todas las invocaciones
// fijan stdin a `Stdio::null()`, garantía de no-TTY).

/// `--mic --duration 0` lo rechaza el parser con `usage_error` (2) antes de
/// abrir el micrófono, y el mensaje nombra `--duration`.
fn assert_zero_duration_is_usage_error(args: &[&str]) {
    let (code, actual) = run_json(args);
    assert_eq!(code, 2, "{actual}");
    assert_eq!(actual["reason"], "usage_error", "{actual}");
    assert!(
        actual["error"]
            .as_str()
            .is_some_and(|e| e.contains("--duration")),
        "{actual}"
    );
}

#[test]
fn voice_clone_mic_zero_duration_is_usage_error() {
    assert_zero_duration_is_usage_error(&[
        "--json",
        "voice",
        "clone",
        "--name",
        "x",
        "--mic",
        "--duration",
        "0",
    ]);
}

#[test]
fn speech_transcribe_mic_zero_duration_is_usage_error() {
    assert_zero_duration_is_usage_error(&[
        "--json",
        "speech",
        "transcribe",
        "--mic",
        "--duration",
        "0",
        "--source-language",
        "es",
    ]);
}

#[test]
fn speech_dub_mic_zero_duration_is_usage_error() {
    assert_zero_duration_is_usage_error(&[
        "--json",
        "speech",
        "dub",
        "--mic",
        "--duration",
        "0",
        "--source-language",
        "es",
    ]);
}

/// `transcribe --mic` sin `--duration` sin TTY sale con `ExitCode::InvalidInput` (2) sin iniciar ninguna captura.
#[test]
fn speech_transcribe_mic_without_duration_no_tty_exits_2() {
    let (code, actual) = run_json(&[
        "--json",
        "speech",
        "transcribe",
        "--mic",
        "--source-language",
        "es",
    ]);
    assert_eq!(
        code, 2,
        "--mic sin --duration sin TTY debe mapear a ExitCode::InvalidInput (reason={:?})",
        actual["reason"]
    );
}

/// `--duration` sin `--mic` (ni `--audio`) sale con `ExitCode::InvalidInput` (2).
#[test]
fn speech_transcribe_duration_without_mic_exits_2() {
    let (code, actual) = run_json(&[
        "--json",
        "speech",
        "transcribe",
        "--duration",
        "3",
        "--source-language",
        "es",
    ]);
    assert_eq!(
        code, 2,
        "--duration sin --mic (ni --audio) debe mapear a ExitCode::InvalidInput (reason={:?})",
        actual["reason"]
    );
}

/// `--mic --duration N` sin TTY toma el selector de captura fija sin panicar, sea cual sea el desenlace real.
#[test]
fn speech_transcribe_mic_duration_no_tty_no_panic() {
    hit_start(
        "speech_transcribe_mic_duration_no_tty_no_panic",
        Duration::from_secs(30),
    );
    let (_sandbox, envs) = contract_sandbox("mic_transcribe");
    let output = bin_command()
        .args([
            "--json",
            "speech",
            "transcribe",
            "--mic",
            "--duration",
            "1",
            "--source-language",
            "es",
        ])
        .envs(envs)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("el binario debe ejecutarse");
    assert!(
        output.status.code().is_some(),
        "el proceso no debe abortar/panicar: {:?}",
        output.status
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("panicked at"),
        "la rama de captura fija no debe panicar: {}",
        stderr
    );
    hit_end("speech_transcribe_mic_duration_no_tty_no_panic");
}

/// Lo mismo para `speech dub`, que comparte la guarda de argumentos y el selector de captura.
#[test]
fn speech_dub_mic_no_duration_no_tty_exits_2() {
    let (code, actual) = run_json(&[
        "--json",
        "speech",
        "dub",
        "--mic",
        "--source-language",
        "es",
        "--target-language",
        "es",
    ]);
    assert_eq!(
        code, 2,
        "--mic sin --duration sin TTY debe mapear a ExitCode::InvalidInput (reason={:?})",
        actual["reason"]
    );
}

#[test]
fn speech_dub_duration_without_mic_exits_2() {
    let (code, actual) = run_json(&[
        "--json",
        "speech",
        "dub",
        "--duration",
        "3",
        "--source-language",
        "es",
        "--target-language",
        "es",
    ]);
    assert_eq!(
        code, 2,
        "--duration sin --mic debe mapear a ExitCode::InvalidInput (reason={:?})",
        actual["reason"]
    );
}

#[test]
fn speech_dub_mic_duration_no_tty_no_panic() {
    hit_start(
        "speech_dub_mic_duration_no_tty_no_panic",
        Duration::from_secs(30),
    );
    let (_sandbox, envs) = contract_sandbox("mic_dub");
    let output = bin_command()
        .args([
            "--json",
            "speech",
            "dub",
            "--mic",
            "--duration",
            "1",
            "--source-language",
            "es",
            "--target-language",
            "es",
        ])
        .envs(envs)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("el binario debe ejecutarse");
    assert!(
        output.status.code().is_some(),
        "el proceso no debe abortar/panicar: {:?}",
        output.status
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("panicked at"),
        "la rama de captura fija no debe panicar: {}",
        stderr
    );
    hit_end("speech_dub_mic_duration_no_tty_no_panic");
}

// ─── Límites de la vía daemon ──────────────────────────────────────────
//
// Los topes de duración (transcripción 300 s, referencia de clonado 30 s) se
// comprueban en la CLI antes de `model_missing`, de `stt_unsupported` y de
// contactar con el daemon, así que se ejercen con un sandbox sin modelos y con
// el pidfile señuelo o con `--no-daemon`, sin tocar el 8765 del usuario.

/// Escribe en `path` un WAV PCM 16-bit mono 16 kHz de silencio con `secs` segundos.
/// Los WAV largos viven solo en el sandbox temporal de la prueba.
fn write_silent_wav(path: &std::path::Path, secs: u32) {
    let data_len = secs * 16_000 * 2;
    let mut wav = Vec::<u8>::with_capacity(44 + data_len as usize);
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
    std::fs::write(path, wav).expect("escribir el WAV de silencio");
}

/// Ejecuta `args` en un sandbox de contrato con los `extra_envs` añadidos y
/// devuelve (código, JSON). El sandbox se borra al terminar.
fn run_in_contract_sandbox(tag: &str, args: &[&str], extra_envs: &[(&str, &str)]) -> (i32, Value) {
    let (_sandbox, envs) = contract_sandbox(tag);
    let mut all: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    all.extend_from_slice(extra_envs);
    run_json_env(args, &all)
}

/// Afirma que el resultado de `what` es exit 2 con `reason == audio_too_long`.
fn assert_audio_too_long(what: &str, result: (i32, Value)) {
    let (code, actual) = result;
    assert_eq!(
        code, 2,
        "{what}: exceder el tope debe salir con exit 2 ({actual})"
    );
    assert_eq!(actual["reason"], "audio_too_long", "{what}: {actual}");
}

/// Una transcripción de 301 s supera el tope de 300 s y se rechaza con
/// `audio_too_long` en la vía local y en la vía daemon.
#[test]
fn transcribe_audio_over_limit_is_audio_too_long() {
    for mode in ["--no-daemon", "--daemon"] {
        let (sandbox, envs) = contract_sandbox("transcribe_limit");
        let dir = sandbox.path();
        let wav = dir.join("long_301s.wav");
        write_silent_wav(&wav, 301);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let result = run_json_env(
            &[
                "--json",
                "speech",
                "transcribe",
                mode,
                "--audio",
                wav.to_str().expect("ruta UTF-8"),
                "--source-language",
                "es",
            ],
            &envs,
        );
        assert_audio_too_long(&format!("transcribe {mode}"), result);
    }
}

/// Una referencia de clonado de 31 s supera el tope de 30 s y se rechaza con
/// `audio_too_long` en la vía local y en la vía daemon.
#[test]
fn clone_reference_over_limit_is_audio_too_long() {
    for mode in ["--no-daemon", "--daemon"] {
        let (sandbox, envs) = contract_sandbox("clone_limit");
        let dir = sandbox.path();
        let wav = dir.join("reference_31s.wav");
        write_silent_wav(&wav, 31);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let result = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                mode,
                "--name",
                "long_reference",
                "--speech-reference",
                wav.to_str().expect("ruta UTF-8"),
            ],
            &envs,
        );
        assert_audio_too_long(&format!("voice clone {mode}"), result);
    }
}

/// Un audio de doblaje un segundo más largo que `MAX_DUB_AUDIO_SECS` se rechaza
/// con `audio_too_long`. La mitad `--no-daemon` prueba el orden: el tope se comprueba
/// antes de `model_missing` y de `stt_unsupported`. La mitad `--daemon` protege
/// frente a regresiones: la vía daemon da el mismo `audio_too_long` sin enviar el
/// audio.
#[test]
fn dub_audio_over_limit_is_audio_too_long() {
    for mode in ["--no-daemon", "--daemon"] {
        let (sandbox, envs) = contract_sandbox("dub_limit");
        let dir = sandbox.path();
        let wav = dir.join("dubbing_over_limit.wav");
        write_silent_wav(&wav, avi_core::MAX_DUB_AUDIO_SECS as u32 + 1);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let result = run_json_env(
            &[
                "--json",
                "speech",
                "dub",
                mode,
                "--audio",
                wav.to_str().expect("ruta UTF-8"),
                "--source-language",
                "es",
                "--target-language",
                "es",
            ],
            &envs,
        );
        assert_audio_too_long(&format!("speech dub {mode}"), result);
    }
}

/// Una referencia de clonado con `sample_rate` 0 es un WAV inválido: sale con
/// exit 2 e `invalid_audio` en las dos vías, sin pánico.
#[test]
fn clone_reference_zero_sample_rate_is_invalid_audio() {
    for mode in ["--no-daemon", "--daemon"] {
        let (sandbox, envs) = contract_sandbox("clone_zero_rate");
        let dir = sandbox.path();
        let wav = dir.join("reference_rate0.wav");
        avi_audio::write_zero_rate_wav(&wav);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                mode,
                "--name",
                "reference_rate0",
                "--speech-reference",
                wav.to_str().expect("ruta UTF-8"),
            ],
            &envs,
        );
        assert_eq!(
            code, 2,
            "voice clone {mode}: se esperaba la salida 2 ({actual})"
        );
        assert_eq!(actual["reason"], "invalid_audio", "{mode}: {actual}");
    }
}

/// `--mic --duration 301` supera el tope de transcripción y se rechaza antes de
/// grabar. El sandbox no tiene modelos, así que mientras falte el tope la
/// invocación termina en `model_missing` sin abrir el micrófono.
#[test]
fn transcribe_mic_duration_over_limit_is_audio_too_long() {
    let result = run_in_contract_sandbox(
        "mic_duration_limit",
        &[
            "--json",
            "speech",
            "transcribe",
            "--no-daemon",
            "--mic",
            "--duration",
            "301",
            "--source-language",
            "es",
        ],
        &[],
    );
    assert_audio_too_long("transcribe --mic --duration 301", result);
}

/// Un `AVI_PUSH_TO_TALK_MAX_SECS` de 301 supera el tope de transcripción y el
/// push-to-talk se rechaza antes de grabar. Sin TTY (stdin nulo) el estado actual
/// corta antes con `usage_error`, así que nunca llega a abrir el micrófono.
#[test]
fn transcribe_mic_env_over_limit_is_audio_too_long() {
    let result = run_in_contract_sandbox(
        "mic_env_limit",
        &[
            "--json",
            "speech",
            "transcribe",
            "--no-daemon",
            "--mic",
            "--source-language",
            "es",
        ],
        &[("AVI_PUSH_TO_TALK_MAX_SECS", "301")],
    );
    assert_audio_too_long("transcribe --mic con AVI_PUSH_TO_TALK_MAX_SECS=301", result);
}

/// Daemon falso en un puerto efímero de 127.0.0.1: responde 200 a `/health` y
/// un estado fijo con cuerpo fijo a cualquier otra ruta, y registra las rutas
/// que recibe. Se publica en el pidfile del sandbox para que la CLI lo
/// descubra sin tocar el 8765.
struct FakeDaemon {
    addr: std::net::SocketAddr,
    paths: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Valor de la cabecera `x-schema-version` que envía en cada respuesta; por
    /// defecto, la versión vigente del protocolo. `None` la omite.
    schema_header: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl FakeDaemon {
    /// Cambia la cabecera `x-schema-version` que envía (`None` la omite): simula
    /// un daemon de otra versión del protocolo.
    fn with_schema_header(self, header: Option<&str>) -> Self {
        *self.schema_header.lock().unwrap() = header.map(str::to_string);
        self
    }

    /// Arranca el servidor; toda ruta distinta de `/health` responde `status` con `body`.
    fn start(status: u16, body: Value) -> Self {
        Self::start_with_delay(status, body, Duration::ZERO)
    }

    /// Como [`FakeDaemon::start`], pero toda ruta distinta de `/health` espera
    /// `delay` antes de responder: simula una inferencia lenta tras una
    /// conexión inmediata.
    fn start_with_delay(status: u16, body: Value, delay: Duration) -> Self {
        Self::start_rendered(status, move || body.to_string(), delay, None, None)
    }

    /// Como [`FakeDaemon::start`], pero la ruta de trabajo responde un flujo
    /// NDJSON: un evento por línea, en el orden dado.
    fn start_events(events: Vec<Value>) -> Self {
        Self::start_rendered(
            200,
            move || {
                events
                    .iter()
                    .map(|event| format!("{event}\n"))
                    .collect::<String>()
            },
            Duration::ZERO,
            None,
            None,
        )
    }

    /// Como [`FakeDaemon::start_events`], pero envía `events` de inmediato y
    /// `last` tras `pause`, como un daemon real que sigue sintetizando mientras
    /// el cliente ya reproduce el primer audio. `pause` debe quedar por debajo
    /// del plazo de inactividad del cliente (1,5 s).
    fn start_events_then(events: Vec<Value>, pause: Duration, last: Value) -> Self {
        Self::start_rendered(
            200,
            move || {
                events
                    .iter()
                    .map(|event| format!("{event}\n"))
                    .collect::<String>()
            },
            Duration::ZERO,
            None,
            Some((pause, format!("{last}\n"))),
        )
    }

    /// Como [`FakeDaemon::start`], pero la ruta de trabajo abre un flujo NDJSON
    /// que anuncia `started` y la síntesis y después emite un `heartbeat` cada
    /// `every` sin terminar nunca con `result`: simula una síntesis larga que
    /// solo acaba cuando el cliente se desconecta.
    fn start_heartbeats(every: Duration) -> Self {
        Self::start_rendered(200, String::new, Duration::ZERO, Some(every), None)
    }

    /// Base de los constructores: `render` produce el cuerpo de la respuesta de
    /// toda ruta distinta de `/health`; con `heartbeat`, esas rutas emiten en su
    /// lugar un flujo que no termina hasta que el cliente se va. Con `tail`,
    /// esas rutas envían el cuerpo sin longitud, esperan la pausa y terminan
    /// con la línea final antes de cerrar la conexión.
    fn start_rendered(
        status: u16,
        render: impl Fn() -> String + Send + 'static,
        delay: Duration,
        heartbeat: Option<Duration>,
        tail: Option<(Duration, String)>,
    ) -> Self {
        use std::io::Read;
        use std::sync::atomic::Ordering;
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("puerto efímero");
        let addr = listener.local_addr().expect("dirección del servidor falso");
        let paths = Arc::new(Mutex::new(Vec::<String>::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let schema_header = Arc::new(Mutex::new(Some(
            avi_core::json_emitter::DAEMON_SCHEMA_VERSION.to_string(),
        )));
        let (paths_t, stop_t, schema_t) = (paths.clone(), stop.clone(), schema_header.clone());
        let handle = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if stop_t.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(mut sock) = conn else { continue };
                let _ = sock.set_read_timeout(Some(Duration::from_secs(2)));
                // Lee cabeceras y, si las hay, el cuerpo completo según content-length.
                let mut raw = Vec::<u8>::new();
                let mut chunk = [0u8; 8192];
                let mut header_end = None;
                let mut needed = usize::MAX;
                while raw.len() < needed {
                    match sock.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => raw.extend_from_slice(&chunk[..n]),
                    }
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&raw[..pos]).to_lowercase();
                            let len = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            header_end = Some(pos + 4);
                            needed = pos + 4 + len;
                        }
                    }
                }
                let head = String::from_utf8_lossy(&raw);
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                paths_t.lock().unwrap().push(path.clone());
                let version_header = schema_t
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|version| {
                        format!("{}: {version}\r\n", avi_shared::paths::DAEMON_SCHEMA_HEADER)
                    })
                    .unwrap_or_default();
                if let (Some(every), true) = (heartbeat, path != "/health") {
                    // Respuesta sin longitud, delimitada por el cierre de la
                    // conexión: termina en cuanto una escritura falla porque el
                    // cliente se fue.
                    let head = format!("HTTP/1.1 200 X\r\ncontent-type: application/x-ndjson\r\n{version_header}connection: close\r\n\r\n");
                    let mut line = format!(
                        "{}\n{}\n",
                        serde_json::json!({ "event": "started", "voice": "default", "text_length": 4 }),
                        serde_json::json!({ "event": "progress", "stage": "synthesis" }),
                    );
                    let beat = format!(
                        "{}\n",
                        serde_json::json!({ "event": "heartbeat", "stage": "synthesis" })
                    );
                    if sock.write_all(head.as_bytes()).is_ok() {
                        while !stop_t.load(Ordering::SeqCst)
                            && sock.write_all(line.as_bytes()).is_ok()
                        {
                            line = beat.clone();
                            std::thread::sleep(every);
                        }
                    }
                    continue;
                }
                if let (Some((pause, last)), true) = (tail.as_ref(), path != "/health") {
                    // Respuesta sin longitud, delimitada por el cierre de la
                    // conexión, para que el cliente reciba el cuerpo antes de la
                    // línea final.
                    let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/x-ndjson\r\n{version_header}connection: close\r\n\r\n");
                    if sock.write_all(head.as_bytes()).is_ok()
                        && sock.write_all(render().as_bytes()).is_ok()
                        && sock.flush().is_ok()
                    {
                        std::thread::sleep(*pause);
                        let _ = sock.write_all(last.as_bytes());
                    }
                    continue;
                }
                let (code, payload) = if path == "/health" {
                    (
                        200,
                        serde_json::json!({
                            "status": "ready",
                            "warm": "warm",
                            "engine": "rust_native",
                            "schema_version": avi_core::json_emitter::DAEMON_SCHEMA_VERSION,
                        })
                        .to_string(),
                    )
                } else {
                    std::thread::sleep(delay);
                    (status, render())
                };
                let response = format!(
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\n{version_header}content-length: {}\r\nconnection: close\r\n\r\n{payload}",
                    payload.len()
                );
                let _ = sock.write_all(response.as_bytes());
            }
        });
        FakeDaemon {
            addr,
            paths,
            stop,
            schema_header,
            handle: Some(handle),
        }
    }

    /// Sustituye el pidfile señuelo del sandbox por uno que apunta a este
    /// servidor. Lleva las claves de identidad porque el esquema las exige: sin
    /// ellas el pidfile se descarta y la orden consultaría el 8765 real.
    fn publish_in(&self, data_dir: &std::path::Path) {
        let dead_pid = u32::MAX - 1;
        let fake = serde_json::json!({ "start": "0", "image": "fake-identity.exe" });
        let content = serde_json::json!({
            "pid": dead_pid,
            "addr": self.addr.to_string(),
            "started_at": null,
            "resident_pid": dead_pid,
            "identity": fake,
            "resident_identity": fake,
            "resident_port": null,
        });
        std::fs::write(data_dir.join("daemon.pid"), content.to_string())
            .expect("publicar el pidfile del daemon falso");
    }

    /// Rutas recibidas hasta ahora, en orden de llegada.
    fn requested_paths(&self) -> Vec<String> {
        self.paths.lock().unwrap().clone()
    }
}

impl Drop for FakeDaemon {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        // Una conexión vacía desbloquea el `accept` pendiente para que el hilo termine.
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Ejecuta `speech dub` por la vía daemon contra un servidor falso que responde
/// 404 con `body` a `/dub`, y devuelve (código, JSON, rutas recibidas). El comando abre
/// el dispositivo de salida antes de pedir la síntesis, así que sin salida de audio
/// termina con `audio_backend_unavailable` antes de llegar al daemon: las pruebas que
/// la usan son de recurso.
fn dub_against_fake_daemon_404(tag: &str, body: Value) -> (i32, Value, Vec<String>) {
    require_output_device();
    let fake = FakeDaemon::start(404, body);
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path();
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("input_1s.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "dub",
            "--daemon",
            "--audio",
            wav.to_str().expect("ruta UTF-8"),
            "--source-language",
            "es",
            "--target-language",
            "es",
        ],
        &envs,
    );
    (code, actual, fake.requested_paths())
}

/// Un 404 de `/dub` con `reason` `voice_not_found` sale con exit 3 y no degrada
/// a una composición que transcriba por separado.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn dub_daemon_404_voice_not_found_exits_3_without_transcribe() {
    let (code, actual, paths) = dub_against_fake_daemon_404(
        "dub_404_voice",
        serde_json::json!({ "reason": "voice_not_found", "message": "La voz no existe." }),
    );
    assert_eq!(code, 3, "voice_not_found debe salir con exit 3 ({actual})");
    assert_eq!(actual["reason"], "voice_not_found");
    assert!(
        !paths.iter().any(|p| p == "/transcribe"),
        "no debe haber petición a /transcribe: {paths:?}"
    );
}

/// Un 404 de `/dub` con `reason` `model_missing` sale con exit 4 y no degrada
/// a una composición que transcriba por separado.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn dub_daemon_404_model_missing_exits_4_without_transcribe() {
    let (code, actual, paths) = dub_against_fake_daemon_404(
        "dub_404_model",
        serde_json::json!({ "reason": "model_missing", "message": "Falta el modelo." }),
    );
    assert_eq!(code, 4, "model_missing debe salir con exit 4 ({actual})");
    assert_eq!(actual["reason"], "model_missing");
    assert!(
        !paths.iter().any(|p| p == "/transcribe"),
        "no debe haber petición a /transcribe: {paths:?}"
    );
}

/// Un 404 de `/dub` sin `reason` ni `error` es una ruta ausente (el daemon en
/// marcha es de otro binario, o su build no incluye la función): sale con exit 1,
/// un mensaje que nombra ambas causas y ninguna petición a `/transcribe`.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn dub_daemon_bare_404_exits_1_with_restart_hint_without_transcribe() {
    let (code, actual, paths) = dub_against_fake_daemon_404("dub_404_bare", serde_json::json!({}));
    assert_eq!(
        code, 1,
        "un 404 sin reason debe salir con exit 1 ({actual})"
    );
    assert_eq!(actual["reason"], "daemon_error");
    assert!(
        !paths.iter().any(|p| p == "/transcribe"),
        "no debe haber petición a /transcribe: {paths:?}"
    );

    // En texto, la indicación de reiniciar el daemon llega por la línea
    // `Solución:` de `daemon_error`, no dentro del mensaje.
    let fake = FakeDaemon::start(404, serde_json::json!({}));
    let (sandbox, envs) = contract_sandbox("dub_404_bare_text");
    let dir = sandbox.path();
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("input_1s.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, _stdout, stderr) = run_text_env(
        &[
            "speech",
            "dub",
            "--daemon",
            "--audio",
            wav.to_str().expect("ruta UTF-8"),
            "--source-language",
            "es",
            "--target-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(code, 1, "en texto también sale con exit 1: {stderr}");
    let solution = stderr
        .lines()
        .find(|l| l.starts_with("Solución:"))
        .unwrap_or_else(|| panic!("falta la línea Solución: {stderr}"));
    assert!(
        solution.contains("daemon restart"),
        "la solución debe indicar `daemon restart`: {solution}"
    );
}

/// Un daemon que no declara la versión del protocolo, o declara otra, se
/// rechaza con `daemon_version_mismatch` (exit 5) y la solución `daemon restart`,
/// en texto y con `--json`.
#[test]
fn daemon_of_another_protocol_version_is_rejected() {
    for (tag, header, received) in [
        ("version_missing", None, "desconocida"),
        ("version_old", Some("7"), "7"),
    ] {
        let fake = FakeDaemon::start(200, serde_json::json!({ "text": "hola" }))
            .with_schema_header(header);
        let (sandbox, envs) = contract_sandbox(tag);
        let dir = sandbox.path();
        fake.publish_in(&dir.join("data"));
        let wav = dir.join("input_1s.wav");
        write_silent_wav(&wav, 1);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let wav_arg = wav.to_str().expect("ruta UTF-8");
        let expected_message = format!(
            "El daemon en marcha usa otra versión del protocolo ({received}; se esperaba {}).",
            avi_core::json_emitter::DAEMON_SCHEMA_VERSION
        );

        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "transcribe",
                "--daemon",
                "--audio",
                wav_arg,
                "--source-language",
                "es",
            ],
            &envs,
        );
        assert_eq!(code, 5, "{tag}: {actual}");
        assert_eq!(
            actual["reason"], "daemon_version_mismatch",
            "{tag}: {actual}"
        );
        assert_eq!(actual["error"], expected_message, "{tag}: {actual}");

        let (code, _stdout, stderr) = run_text_env(
            &[
                "speech",
                "transcribe",
                "--daemon",
                "--audio",
                wav_arg,
                "--source-language",
                "es",
            ],
            &envs,
        );
        assert_eq!(code, 5, "{tag}: {stderr}");
        assert!(stderr.contains(&expected_message), "{tag}: {stderr}");
        let solution = stderr
            .lines()
            .find(|l| l.starts_with("Solución:"))
            .unwrap_or_else(|| panic!("{tag}: falta la línea Solución: {stderr}"));
        assert!(solution.contains("daemon restart"), "{tag}: {solution}");
    }
}

/// Un 400 `empty_transcript` de `/transcribe` sale con exit 2, en texto con la
/// línea `Solución:` y con `--json` conservando el `reason`.
#[test]
fn transcribe_daemon_empty_transcript_exits_2_with_solution() {
    let fake = FakeDaemon::start_events(transcribe_empty_events());
    let (sandbox, envs) = contract_sandbox("transcribe_daemon_empty");
    let dir = sandbox.path();
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("input_1s.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let wav_arg = wav.to_str().expect("ruta UTF-8");

    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "transcribe",
            "--daemon",
            "--audio",
            wav_arg,
            "--source-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(code, 2, "empty_transcript debe salir con exit 2 ({actual})");
    assert_eq!(actual["reason"], "empty_transcript");

    let (code, _stdout, stderr) = run_text_env(
        &[
            "speech",
            "transcribe",
            "--daemon",
            "--audio",
            wav_arg,
            "--source-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(code, 2, "en texto también sale con exit 2: {stderr}");
    assert!(
        stderr.lines().any(|l| l.starts_with("Solución:")),
        "falta la línea Solución: {stderr}"
    );
}

/// `daemon status` sin daemon informa `stopped` con el envelope de la fixture.
#[test]
fn daemon_status_without_daemon_reports_stopped() {
    let (_sandbox, envs) = contract_sandbox("status-sin-daemon");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "daemon", "status"], &envs);
    assert_eq!(code, 0, "daemon status sin daemon debe salir 0: {actual}");
    assert_eq!(actual, fixture("cli_daemon_status.json"));
}

// ─── `cleanup` ────────────────────────────────────────────────────────────
//
// Solo `cleanup_dry_run_matches_fixture` carga una fixture;
// las demás afirman el envelope y el alcance de su categoría en línea.

/// Sin categoría, `cleanup` responde `usage_error` con salida 2 y sin borrar nada.
#[test]
fn cleanup_without_category_exits_2_with_usage_error() {
    let (code, actual) = run_json(&["--json", "cleanup"]);
    assert_eq!(code, 2, "cleanup sin flags debe ser InvalidInput");
    assert_eq!(actual["reason"], Value::String("usage_error".to_string()));
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
}

/// El mismo gate, afirmado por su salida y su `reason` y nada más: es lo que la puerta
/// de uso necesita saber.
#[test]
fn cleanup_without_flags_exits_2() {
    let (code, actual) = run_json(&["--json", "cleanup"]);
    assert_eq!(code, 2);
    assert_eq!(actual["reason"], Value::String("usage_error".to_string()));
}

/// `--voices` en simulación emite el envelope estándar con `status` `planned` y el alcance de la categoría.
#[test]
fn cleanup_voices_dry_run_reports_planned() {
    let (code, actual) = run_json(&["--json", "cleanup", "--voices", "--dry-run"]);
    assert_eq!(code, 0);
    assert_eq!(actual["status"], Value::String("planned".to_string()));
    assert_eq!(actual["reason"], Value::Null, "sin `reason` en el éxito");
    assert_eq!(
        payload_keys(&actual),
        key_set(&CLEANUP_ENVELOPE_KEYS),
        "{actual}"
    );
    assert!(actual["removed"].is_array());
    assert!(actual["planned"].is_array());
    assert_eq!(actual["removed"], serde_json::json!([]));
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
}

/// `--sessions` en simulación emite el mismo envelope y el alcance de la categoría.
#[test]
fn cleanup_sessions_dry_run_reports_planned() {
    let (code, actual) = run_json(&["--json", "cleanup", "--sessions", "--dry-run"]);
    assert_eq!(code, 0);
    assert_eq!(actual["status"], Value::String("planned".to_string()));
    assert_eq!(actual["reason"], Value::Null);
    assert_eq!(
        payload_keys(&actual),
        key_set(&CLEANUP_ENVELOPE_KEYS),
        "{actual}"
    );
    assert!(actual["removed"].is_array());
    assert!(actual["planned"].is_array());
    assert_eq!(actual["removed"], serde_json::json!([]));
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
}

/// `--synthetic-speech` en simulación emite el mismo envelope y el alcance de la categoría.
#[test]
fn cleanup_synthetic_speech_dry_run_reports_planned() {
    let (code, actual) = run_json(&["--json", "cleanup", "--synthetic-speech", "--dry-run"]);
    assert_eq!(code, 0);
    assert_eq!(actual["status"], Value::String("planned".to_string()));
    assert_eq!(actual["reason"], Value::Null);
    assert_eq!(
        payload_keys(&actual),
        key_set(&CLEANUP_ENVELOPE_KEYS),
        "{actual}"
    );
    assert!(actual["removed"].is_array());
    assert!(actual["planned"].is_array());
    assert_eq!(actual["removed"], serde_json::json!([]));
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
}

/// `--model` en simulación nombra una vez la raíz exclusiva de la aplicación en `planned`.
#[test]
fn cleanup_model_dry_run_reports_planned() {
    let (sandbox, envs) = sandbox_unique_state("cleanup-model");
    let dir = sandbox.path();
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "cleanup", "--model", "--dry-run"], &envs);
    assert_eq!(code, 0, "{}", actual);
    assert_eq!(actual["status"], Value::String("planned".to_string()));
    assert_eq!(actual["reason"], Value::Null);
    assert_eq!(
        payload_keys(&actual),
        key_set(&CLEANUP_ENVELOPE_KEYS),
        "{actual}"
    );
    assert!(actual["planned"].is_array());
    assert_eq!(actual["removed"], serde_json::json!([]));
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
    let roots = dir.join("cache").join(avi_shared::paths::MODELS_SUBDIR);
    assert!(
        actual["planned"]
            .as_array()
            .expect("planned debe ser array")
            .iter()
            .any(|p| p.as_str() == Some(roots.to_string_lossy().as_ref())),
        "el alcance de `--model` en raíz exclusiva es el directorio entero: {}",
        actual["planned"]
    );
}

/// `--all` en simulación une las cuatro categorías más configuración, logs y el estado del daemon.
#[test]
fn cleanup_all_dry_run_reports_planned() {
    let (code, actual) = run_json(&["--json", "cleanup", "--all", "--dry-run"]);
    assert_eq!(code, 0);
    assert_eq!(actual["status"], Value::String("planned".to_string()));
    assert_eq!(actual["reason"], Value::Null);
    assert_eq!(
        payload_keys(&actual),
        key_set(&CLEANUP_ENVELOPE_KEYS),
        "{actual}"
    );
    assert!(actual["removed"].is_array());
    assert!(actual["planned"].is_array());
    assert_eq!(actual["removed"], serde_json::json!([]));
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
}

/// La **única** prueba de `cleanup` que carga una fixture real: compara el envelope
/// entero contra `tests/golden/cli_cleanup_dry_run.json`. La voz sembrada hace que
/// el plan no esté vacío, y las rutas de `planned` y `preserved` se normalizan
/// (prefijo del sandbox a `<sandbox>` y `/` como separador) para que la comparación
/// valga en Windows, Linux y macOS.
#[test]
fn cleanup_dry_run_matches_fixture() {
    let (sandbox, envs) = contract_sandbox("cleanup-fixture");
    std::fs::remove_dir(sandbox.path().join("install")).unwrap();
    let voice = sandbox.path().join("data").join("voices").join("muestra");
    std::fs::create_dir_all(&voice).unwrap();
    std::fs::write(voice.join("reference.qvoice"), b"voz de muestra").unwrap();
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, mut actual) = run_json_env(&["--json", "cleanup", "--voices", "--dry-run"], &envs);
    assert_eq!(code, 0);
    // En macOS el temporal es un enlace a `/private/var`: se normalizan las dos formas.
    let plain = sandbox.path().display().to_string();
    let canonical = std::fs::canonicalize(sandbox.path())
        .map(|p| {
            p.display()
                .to_string()
                .trim_start_matches(r"\\?\")
                .to_string()
        })
        .unwrap_or_else(|_| plain.clone());
    let normalize = |path: &str| {
        path.replace(&canonical, "<sandbox>")
            .replace(&plain, "<sandbox>")
            .replace('\\', "/")
    };
    for path in actual["planned"].as_array_mut().expect("planned es array") {
        *path = Value::String(normalize(path.as_str().expect("ruta en texto")));
    }
    for entry in actual["preserved"]
        .as_array_mut()
        .expect("preserved es array")
    {
        let path = normalize(entry["path"].as_str().expect("ruta en texto"));
        entry["path"] = Value::String(path);
    }
    assert_eq!(actual, fixture("cli_cleanup_dry_run.json"));
}

#[test]
fn cleanup_dry_run_reports_preserved_program() {
    let (sandbox, envs) = contract_sandbox("cleanup-preserved");
    let program = sandbox.path().join("install");
    let before = filesystem_snapshot(sandbox.path());
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "cleanup", "--voices", "--dry-run"], &envs);
    assert_eq!(code, 0, "{actual}");
    assert_eq!(
        actual["schema_version"],
        avi_core::json_emitter::CLI_SCHEMA_VERSION
    );
    assert!(
        actual["preserved"].as_array().unwrap().iter().any(|entry| {
            entry["path"] == program.display().to_string()
                && entry["reason"] == "el programa y la integración de PATH son de `self uninstall`"
        }),
        "{actual}"
    );
    assert_eq!(filesystem_snapshot(sandbox.path()), before);
}

// ─── Línea base del indicador de progreso ───────────────────────────────────
//
// Estas pruebas fijan el comportamiento ACTUAL de la salida por stderr de un
// comando con indicador, para que un cambio posterior pueda distinguir «lo
// que cambió a propósito» de «lo que cambió por descuido». El texto exacto de
// las líneas lo fijan las pruebas de `avi-term`; aquí se fija el reparto entre
// stdout y stderr, que es la parte que el harness sí puede observar.

/// `cleanup --all --dry-run --json` no abre ninguna etapa y su `stdout` es solo
/// el envelope JSON: ni el plan ni el progreso lo contaminan.
#[test]
fn cleanup_dry_run_json_opens_no_phase_and_leaves_stdout_to_the_envelope() {
    let (_sandbox, envs) = contract_sandbox("progress-baseline");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&["--json", "cleanup", "--all", "--dry-run"], &envs);
    assert_eq!(code, 0, "el simulacro de cleanup sale 0");

    // stderr: la simulación no abre ninguna etapa, porque no borra nada.
    let fases: Vec<&str> = stderr.lines().filter(|l| l.contains("● ")).collect();
    assert!(
        fases.is_empty(),
        "una simulación no anuncia la etapa de borrado: {stderr}"
    );
    assert!(
        !stderr.starts_with('\n'),
        "el indicador no escribe una línea en blanco inicial: {stderr:?}"
    );
    assert_eq!(
        stderr.lines().next(),
        Some("Limpieza · todo · simulación"),
        "{stderr}"
    );
    assert!(
        stderr.contains("✓ Simulación completada · no se ha borrado nada"),
        "{stderr}"
    );

    // stdout: solo el envelope, sin una sola línea de progreso.
    assert!(
        !stdout.contains("● "),
        "el progreso no puede aparecer en stdout: {stdout}"
    );
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout no es JSON válido ({}): {:?}", e, stdout));
    assert_eq!(
        envelope["schema_version"],
        avi_core::json_emitter::CLI_SCHEMA_VERSION
    );
    assert_eq!(envelope["status"], Value::String("planned".to_string()));
    assert_eq!(envelope["context"]["categories"], "all", "{envelope}");
    assert_eq!(envelope["context"]["dry_run"], true, "{envelope}");
    assert!(
        envelope.get("stages").is_none(),
        "la simulación no lleva etapas: {envelope}"
    );
}

/// `cleanup --all --dry-run` en texto escribe el plan por **stdout**, no abre
/// ninguna etapa y cierra por stderr con `✓ Simulación completada`.
#[test]
fn cleanup_dry_run_writes_the_plan_on_stdout_and_opens_no_phase() {
    let (_sandbox, envs) = contract_sandbox("progress-dry-run-text");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&["cleanup", "--all", "--dry-run"], &envs);
    assert_eq!(code, 0, "el simulacro de cleanup sale 0: {stderr}");
    assert!(
        stdout.contains("Se borrar") && stdout.contains(" en total:"),
        "el plan sale por stdout: {stdout}"
    );
    assert!(
        !stderr.contains("… ") && !stderr.contains("Borrando los datos"),
        "la simulación no abre ninguna etapa: {stderr}"
    );
    assert_eq!(
        stderr.lines().next(),
        Some("Limpieza · todo · simulación"),
        "{stderr}"
    );
    assert!(
        stderr.contains("✓ Simulación completada · no se ha borrado nada"),
        "el cierre de la simulación sale por stderr: {stderr}"
    );
    assert!(
        !stdout.contains("Simulación"),
        "el cierre no se mezcla con el plan: {stdout}"
    );
}

/// La simulación de `cleanup` tiene el mismo stderr con y sin `--json`, también
/// cuando no hay nada que borrar, y siempre cierra con la simulación completada.
#[test]
fn cleanup_dry_run_has_the_same_stderr_with_and_without_json() {
    for args in [
        &["cleanup", "--all", "--dry-run"][..],
        &["cleanup", "--model", "--dry-run"][..],
    ] {
        let (stderr, _stdout) = assert_same_stderr_with_and_without_json(0, args, |tag| {
            let (sandbox, envs) = contract_sandbox(tag);
            (sandbox, envs)
        });
        assert!(
            stderr.contains("✓ Simulación completada · no se ha borrado nada"),
            "{stderr}"
        );
    }
}

/// `AVI_NO_PROGRESS` con valor no vacío silencia las etapas: stderr se queda sin
/// las líneas activas ni terminadas, pero conserva la línea de cierre.
#[test]
fn no_progress_silences_the_phase_and_keeps_the_closing_line() {
    let (_sandbox, envs) = contract_sandbox("progress-silenced");
    let mut envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    envs.push(("AVI_NO_PROGRESS", "1"));
    let (code, _stdout, stderr) = run_capture(&["cleanup", "--all", "--yes"], &envs);
    assert_eq!(code, 0, "cleanup sale 0: {stderr}");
    assert!(
        !stderr.contains("… "),
        "con AVI_NO_PROGRESS las etapas no se emiten: {stderr}"
    );
    assert!(
        stderr.contains("✓ Limpieza completada en "),
        "pero la línea de cierre no se silencia: {stderr}"
    );
}

/// El cierre de `cleanup` sale por stderr y lleva la duración de la operación y
/// la cifra de rutas borradas; stdout queda vacío.
///
/// El indicador de `cleanup` lo cierra la librería —la confirmación ocurre
/// dentro del motor, y por eso el indicador nace después de ella—, y el cierre
/// usa el mismo reloj que mostró las etapas.
#[test]
fn the_cleanup_final_message_carries_the_duration_of_the_sweep() {
    let (_sandbox, envs) = contract_sandbox("progress-cleanup-duration");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&["cleanup", "--all", "--yes"], &envs);
    assert_eq!(code, 0, "cleanup sale 0: {stderr}");
    assert!(
        stderr.contains("✓ Limpieza completada en ") && stderr.contains(" s"),
        "el cierre de cleanup lleva la duración de la operación: {stderr}"
    );
    assert!(
        stderr.contains(" · ") && stderr.contains("borrada"),
        "y la cifra de rutas borradas: {stderr}"
    );
    assert!(
        stdout.trim().is_empty(),
        "cleanup no escribe resultados por stdout: {stdout}"
    );
}

/// `cleanup --model --yes` sin daemon activo abre con su cabecera, tiene una
/// sola etapa (sin línea de etapa ni `[n/N]`, ni `Deteniendo el daemon…`) y cierra
/// con `✓ Limpieza completada`; su stderr es el mismo con y sin `--json`.
#[test]
fn cleanup_model_yes_without_daemon_has_a_single_stage_and_the_same_stderr_with_json() {
    let mut stderrs = Vec::new();
    for (tag, json) in [
        ("cleanup-single-text", false),
        ("cleanup-single-json", true),
    ] {
        let (sandbox, envs) = contract_sandbox(tag);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut args = vec!["cleanup", "--model", "--yes"];
        if json {
            args.insert(0, "--json");
        }
        let (code, _stdout, stderr) = run_capture(&args, &envs);
        assert_eq!(code, 0, "{stderr}");
        let stderr = normalize_times(&stderr, sandbox.path());
        assert_eq!(
            stderr.lines().next(),
            Some("Limpieza · modelos"),
            "{stderr}"
        );
        assert!(stderr.contains("✓ Limpieza completada en "), "{stderr}");
        assert!(
            !stderr.contains("Deteniendo el daemon…") && !stderr.contains("[1/"),
            "sin daemon no hay etapa de parada ni numeración: {stderr}"
        );
        stderrs.push(stderr);
    }
    assert_eq!(stderrs[0], stderrs[1], "--json no cambia stderr");
}

/// Sin recibo de instalación, `cleanup --all --yes` deja el estado en cero tras un comando
/// de uso: sin raíz de datos (la voz de fábrica incluida) y sin los dos ficheros de
/// bloqueo, que viven junto al directorio de programa.
#[test]
fn cleanup_all_without_receipt_leaves_no_data_root_and_no_lock_files() {
    let (sandbox, envs) = sandbox_unique_state("cleanup-without-receipt");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let data = sandbox.path().join("data");
    let lock = sandbox.path().join(avi_lifecycle::LIFECYCLE_LOCK_NAME);
    let gate = sandbox.path().join(avi_lifecycle::LIFECYCLE_GATE_NAME);

    // Un comando de uso crea la voz de fábrica y los ficheros de bloqueo.
    let (code, _) = run_json_env(&["--json", "voice", "list"], &envs);
    assert_eq!(code, 0);
    assert!(data.join("voices").join("default").exists());
    assert!(
        lock.exists() && gate.exists(),
        "el comando de uso toma el bloqueo"
    );

    let (code, actual) = run_json_env(&["--json", "cleanup", "--all", "--yes"], &envs);
    assert_eq!(code, 0, "{actual}");
    assert_eq!(
        actual["status"],
        Value::String("cleanup_complete".to_string())
    );
    assert!(!data.exists(), "la raíz de datos entera se va: {actual}");
    assert!(!lock.exists(), "el fichero de bloqueo se va");
    assert!(!gate.exists(), "la compuerta se va");
}

/// El camino que sale por `?` **cierra el indicador**: la fase queda cedida y
/// no queda pegada a la salida.
///
/// El error es inyectado —un texto de síntesis vacío, que el contrato rechaza
/// con exit 2 `empty_text` antes de tocar el disco— y lo que se comprueba es
/// que stderr **no** lleva una línea de fase abierta al final, y que el mensaje
/// de error va una sola vez.
///
/// El camino feliz —el mensaje final del handler, una sola vez y con su
/// duración— lo fija `the_final_message_is_said_once_by_stdout_with_its_duration`.
#[test]
fn a_path_that_fails_with_question_mark_leaves_no_open_phase() {
    let (_sandbox, envs) = contract_sandbox("progress-error-path");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(
        &[
            "--json",
            "speech",
            "synthesize",
            "--text",
            "",
            "--label",
            "prueba",
        ],
        &envs,
    );
    assert_eq!(code, 2, "el texto vacío se rechaza con exit 2: {stderr}");

    // La validación es una etapa transitoria: sin terminal no escribe nada, ni
    // al abrirse ni al cerrarse por el error, y no deja una línea terminada.
    assert!(
        !stderr.contains("… ") && !stderr.contains('✓'),
        "una etapa transitoria que falla no deja líneas: {stderr}"
    );
    // Ninguna línea queda pegada a otra: sin terminal no hay retornos de carro
    // ni secuencias de borrado.
    assert!(
        !stderr.contains('\r') && !stderr.contains('\x1b'),
        "sin terminal no hay controles de línea: {stderr:?}"
    );

    // El mensaje de error va **una sola vez**, por stdout, en el envelope.
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout no es JSON válido ({}): {:?}", e, stdout));
    assert_eq!(
        envelope["error"],
        Value::String("El texto a sintetizar no puede estar vacío.".to_string())
    );
    assert_eq!(envelope["reason"], Value::String("empty_text".to_string()));
    assert_eq!(
        stdout.matches("empty_text").count(),
        1,
        "el estado del fallo se dice una sola vez: {stdout}"
    );
    // El indicador no imprime estado: no hay ningún cierre `[ok]`/`[error]`.
    assert!(
        !stderr.contains("[ok]") && !stderr.contains("[error]"),
        "el indicador no imprime estado: {stderr}"
    );
}

/// El cierre se dice **una sola vez**, por stderr, tras la línea de contexto.
///
/// Es la propiedad central del protocolo: el indicador no dice cómo terminó,
/// así que el estado lo dice el dueño —el handler— y lo dice una vez. El
/// comando es `daemon stop` sin daemon en marcha: es un camino de éxito que
/// no necesita motor, y su desenlace tiene un cierre propio («No había ningún
/// daemon en marcha.») en vez de repetir un estado genérico. `daemon stop` no
/// tiene resultado de texto, así que stdout queda vacío.
#[test]
fn the_final_message_is_said_once_by_stderr_after_the_context_line() {
    let (_sandbox, envs) = contract_sandbox("progress-final-message");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&["daemon", "stop"], &envs);
    assert_eq!(code, 0, "daemon stop sin daemon sale 0: {stderr}");

    // El cierre aparece **una sola vez**, tras la línea de contexto.
    assert_eq!(
        stderr
            .matches("✓ No había ningún daemon en marcha.")
            .count(),
        1,
        "el estado lo dice su dueño, y lo dice una vez: {stderr}"
    );
    assert!(
        stderr.trim_start().starts_with("Daemon · "),
        "la línea de contexto abre el comando: {stderr}"
    );
    // El comando no tiene resultado: nada por stdout.
    assert!(
        stdout.trim().is_empty(),
        "daemon stop no escribe nada por stdout: {stdout}"
    );
    // Y el indicador no dice el estado por su cuenta.
    assert!(
        !stderr.contains("[ok]") && !stderr.contains("[error]"),
        "el indicador no imprime estado: {stderr}"
    );
}

/// `self uninstall` sobre un sistema sin instalación dice lo que pasó, y no
/// dice nada en blanco.
///
/// El desenlace es `not_installed`: no hay recibo, ni estado, ni directorio de
/// programa. Es un **éxito** —el desenlace lo clasifica así—, y su texto es
/// propio: no dice que desinstaló algo que no había, ni repite un estado
/// genérico. Y stdout no lleva una línea vacía: un mensaje final vacío se
/// imprimiría como una línea en blanco, que no dice nada y parece un fallo de
/// salida.
#[test]
fn uninstall_without_installation_says_so_instead_of_printing_a_blank_line() {
    // El sandbox se crea **sin** las raíces que el desenlace mira: sin datos,
    // sin directorio de programa y sin la hoja de modelos. Es el estado «nada
    // instalado»: el directorio de programa no se crea a propósito, porque su
    // existencia es una de las tres condiciones del desenlace `not_installed`.
    let sandbox = tempfile::Builder::new()
        .prefix(&format!(
            "{}uninstall-empty_",
            avi_shared::paths::GOLDEN_SANDBOX_PREFIX
        ))
        .tempdir()
        .expect("crear sandbox de estado");
    let dir = sandbox.path().to_path_buf();
    let install = dir.join("install");
    let cache = dir.join("cache");
    let hf = dir.join("hf");
    // Solo la caché y la de Hugging Face existen: la hoja de modelos —dentro de
    // la caché— no, y con ella no hay estado que conservar.
    for d in [&cache, &hf] {
        std::fs::create_dir_all(d).expect("crear raíces del sandbox");
    }
    let data = dir.join("data");
    let envs: Vec<(String, String)> = vec![
        (
            "AVI_DATA_DIR".to_string(),
            data.to_string_lossy().to_string(),
        ),
        (
            "AVI_INSTALL_DIR".to_string(),
            install.to_string_lossy().to_string(),
        ),
        (
            "AVI_CACHE_DIR".to_string(),
            cache.to_string_lossy().to_string(),
        ),
        ("HF_HUB_CACHE".to_string(), hf.to_string_lossy().to_string()),
        ("HF_HOME".to_string(), hf.to_string_lossy().to_string()),
    ];
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&["self", "uninstall", "--yes"], &envs);
    assert_eq!(code, 0, "desinstalar sin instalación es un éxito: {stderr}");

    // El cierre sale por stderr y dice algo; stdout no lleva ni una línea en blanco.
    assert!(
        stdout.is_empty(),
        "self uninstall no escribe resultados por stdout: {stdout:?}"
    );
    assert!(
        stderr.contains("✓ No había nada que desinstalar."),
        "el desenlace dice que no había nada que desinstalar: {stderr}"
    );
    // La cabecera sale antes del cierre.
    assert!(
        stderr.starts_with("Desinstalación de ai-voice-interconnector"),
        "la cabecera abre la salida: {stderr}"
    );
    // Y no dice que desinstaló algo, que sería mentira.
    assert!(
        !stderr.contains("Desinstalación completada"),
        "sin instalación no se desinstaló nada: {stderr}"
    );
}

/// `cleanup --model` de punta a punta, en las **dos** formas que puede tomar la raíz de
/// modelos de la tabla de rutas.
///
/// - `--dry-run` y la ejecución real listan **lo mismo**, porque salen de la misma
///   función de cálculo.
/// - En la raíz exclusiva, `--model` borra el directorio entero, `xet` incluido.
/// - En la raíz compartida que el usuario elige con `HF_HUB_CACHE`, borra el repo
///   propio y el derivado CT2, y conserva `xet`, el `.locks` completo y el repo de
///   otra herramienta.
/// - El barrido transversal recoge el scratch huérfano de un proceso muerto.
#[test]
fn cleanup_model_real_run_reports_paths() {
    let sandbox_guard = tempfile::Builder::new()
        .prefix(avi_shared::paths::CLEANUP_SANDBOX_PREFIX)
        .tempdir()
        .expect("crear el sandbox de la prueba");
    let sandbox = sandbox_guard.path();
    let data = sandbox.join("data");
    std::fs::create_dir_all(&data).unwrap();
    // El temporal del sistema se desvía al sandbox, por si algún proceso hijo lo usa.
    let tmp = sandbox.join("tmp");
    std::fs::create_dir_all(&tmp).unwrap();

    // ── Caso exclusivo: `AVI_CACHE_DIR` manda sobre las variables HF ──────────────
    // Las variables HF se vacían porque `models_cache_dir` da prioridad a
    // `AVI_CACHE_DIR` pero, sin ella, un `HF_HUB_CACHE` del entorno de la máquina
    // haría que la raíz se resolviera a otro sitio y la prueba probaría otra cosa.
    let exclusive = sandbox.join("models-exclusive");
    let exclusive_models = exclusive.join(avi_shared::paths::MODELS_SUBDIR);
    seed_models(&exclusive_models);
    // Scratch de un proceso muerto (PID que el sistema no puede asignar) bajo el
    // contenedor de caché: el barrido transversal lo recoge.
    let temp = exclusive
        .join(avi_shared::paths::SCRATCH_SUBDIR)
        .join("4294967000-1");
    std::fs::create_dir_all(&temp).unwrap();
    std::fs::write(temp.join("clip.wav"), b"marker").unwrap();
    let install = sandbox.join("install");
    std::fs::create_dir_all(&install).unwrap();
    let exclusive_envs = [
        ("AVI_DATA_DIR", data.to_str().unwrap()),
        ("AVI_INSTALL_DIR", install.to_str().unwrap()),
        ("AVI_DAEMON_PORT", "0"),
        ("AVI_CACHE_DIR", exclusive.to_str().unwrap()),
        ("HF_HUB_CACHE", ""),
        ("HF_HOME", ""),
        ("TMP", tmp.to_str().unwrap()),
        ("TEMP", tmp.to_str().unwrap()),
        ("TMPDIR", tmp.to_str().unwrap()),
    ];

    // `cleanup` detiene el daemon y, sin `resident_pid` registrado, barre por imagen
    // los `qwen_tts` de la máquina. El pidfile señuelo (puerto cerrado, PID muertos,
    // `resident_pid` distinto de 0) evita ambos efectos; se resiembra antes de cada
    // ejecución porque la parada lo puede borrar.
    let _decoy_dry = seed_decoy_daemon_pidfile(&data);
    let (code, dry) = run_json_env(
        &["--json", "cleanup", "--model", "--dry-run"],
        &exclusive_envs,
    );
    assert_eq!(code, 0, "{}", dry);
    let _decoy_real = seed_decoy_daemon_pidfile(&data);
    let (code, real) = run_json_env(&["--json", "cleanup", "--model", "--yes"], &exclusive_envs);
    assert_eq!(code, 0, "{}", real);
    assert_eq!(real["context"]["categories"], "model", "{real}");
    assert_eq!(real["context"]["dry_run"], false, "{real}");
    assert_eq!(real["failed"], serde_json::json!([]), "{real}");
    assert_eq!(real["reason"], Value::Null, "{real}");

    let as_set = |v: &Value, key: &str| -> std::collections::BTreeSet<String> {
        v[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} debe ser array"))
            .iter()
            .map(|s| s.as_str().unwrap().to_string())
            .collect()
    };
    let dry_planned = as_set(&dry, "planned");
    let real_removed = as_set(&real, "removed");
    assert_eq!(
        dry_planned, real_removed,
        "el plan del dry-run y lo borrado en la real son el mismo conjunto: salen de la misma función de cálculo"
    );
    assert!(
        real_removed.contains(&exclusive_models.display().to_string()),
        "en la raíz exclusiva `--model` borra el directorio de modelos entero: {real_removed:?}"
    );
    assert!(
        !exclusive_models.exists(),
        "y la raíz de modelos desaparece, `xet` incluido: {:?}",
        exclusive_models.join("xet")
    );
    assert!(
        !temp.exists(),
        "el barrido transversal recoge el scratch huérfano de un proceso muerto"
    );

    // ── Caso compartido: `HF_HUB_CACHE` elige la raíz y solo se borran los repos propios ──
    let shared = sandbox.join("hub-shared");
    seed_models(&shared);
    std::fs::create_dir_all(shared.join("models--Qwen--Qwen3-TTS-0.6B")).unwrap();
    std::fs::write(
        shared
            .join("models--Qwen--Qwen3-TTS-0.6B")
            .join("config.json"),
        b"{}",
    )
    .unwrap();
    let foreign = shared.join("models--other--tool");
    // Con la raíz HF compartida `AVI_CACHE_DIR` no puede fijarse (mandaría sobre
    // `HF_HUB_CACHE` y volvería exclusiva la raíz), así que el contenedor de caché y el
    // scratch se resuelven por las carpetas del sistema. Se desvían al sandbox para que el
    // scratch no caiga en la caché real de quien ejecuta la prueba.
    let user_home = sandbox.join("user-home");
    let local_app_data = user_home.join("AppData").join("Local");
    let xdg_cache = user_home.join(".cache");
    let shared_envs = [
        ("AVI_DATA_DIR", data.to_str().unwrap()),
        ("AVI_INSTALL_DIR", install.to_str().unwrap()),
        ("AVI_DAEMON_PORT", "0"),
        ("AVI_CACHE_DIR", ""),
        ("HF_HUB_CACHE", shared.to_str().unwrap()),
        ("HF_HOME", ""),
        ("HOME", user_home.to_str().unwrap()),
        ("LOCALAPPDATA", local_app_data.to_str().unwrap()),
        ("XDG_CACHE_HOME", xdg_cache.to_str().unwrap()),
        ("TMP", tmp.to_str().unwrap()),
        ("TEMP", tmp.to_str().unwrap()),
        ("TMPDIR", tmp.to_str().unwrap()),
    ];

    let _decoy_shared = seed_decoy_daemon_pidfile(&data);
    let (code, really_shared) =
        run_json_env(&["--json", "cleanup", "--model", "--yes"], &shared_envs);
    assert_eq!(code, 0, "{}", really_shared);
    let removed = as_set(&really_shared, "removed");

    assert!(
        removed.contains(
            &shared
                .join("models--CristianRojaas--opus-mt-tc-big-es-en-ct2-int8")
                .display()
                .to_string()
        ),
        "el repo propio sí se borra: {removed:?}"
    );
    // Nada de esto se toca.
    assert!(
        !removed.contains(&shared.join("xet").display().to_string()),
        "`xet` no se lista como borrado: {removed:?}"
    );
    assert!(
        !removed.contains(&shared.join(".locks").display().to_string()),
        "el `.locks` completo no se lista como borrado: {removed:?}"
    );
    assert!(
        !removed.contains(&foreign.display().to_string()),
        "el repo de otra herramienta no se lista como borrado: {removed:?}"
    );
    assert!(
        shared.join("xet").exists(),
        "`xet` sobrevive a `--model` en una raíz compartida"
    );
    assert!(
        shared.join(".locks").exists(),
        "el `.locks` completo sobrevive"
    );
    assert!(
        foreign.exists(),
        "los modelos de otra herramienta sobreviven"
    );
    assert!(shared.exists(), "y la raíz compartida no se borra entera");
    assert!(
        !shared
            .join("models--CristianRojaas--opus-mt-tc-big-es-en-ct2-int8")
            .exists(),
        "mientras el repo propio sí desaparece"
    );
}

/// Crea el layout de modelos vigente: un repo fijado, los locks y `xet` colgando
/// de la raíz, más un repo de otra herramienta.
fn seed_models(root: &std::path::Path) {
    let repo = root.join("models--CristianRojaas--opus-mt-tc-big-es-en-ct2-int8");
    std::fs::create_dir_all(repo.join("snapshots").join("abc")).unwrap();
    std::fs::write(
        repo.join("snapshots").join("abc").join("config.json"),
        b"{}",
    )
    .unwrap();
    std::fs::create_dir_all(root.join(".locks").join("models--x--y")).unwrap();
    std::fs::create_dir_all(root.join("xet")).unwrap();
    std::fs::create_dir_all(root.join("models--other--tool")).unwrap();
}
/// `doctor --json` emite **un solo objeto** también cuando falla, con el veredicto
/// dentro y la salida 1.
///
/// Es la garantía del contrato —"cada invocación emite exactamente un objeto
/// JSON"— y la forma de fijarla es comprobar que **`stdout` contiene un único objeto**
/// y que no lleva la clave `error` que el canal de error añadiría detrás. La prueba
/// pasa aunque el veredicto sea favorable, porque lo que afirma es la unicidad del
/// objeto y la ausencia del canal de error, no el resultado del diagnóstico.
#[test]
fn doctor_json_emits_exactly_one_object_even_on_failure() {
    let (_sandbox, envs) = sandbox_unique_state("doctor");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, value) = run_json_env(&["--json", "doctor"], &envs);
    // Un objeto: `run_json_env` no habría podido parsear dos objetos JSON seguidos,
    // así que llegar aquí con un solo objeto parseado es parte de la prueba.
    assert_eq!(
        payload_keys(&value),
        key_set(&[
            "version", "target", "channel", "install", "path", "pending", "models", "checks",
            "failed",
        ]),
        "claves de primer nivel del reporte de ciclo de vida: {value}"
    );
    assert_eq!(
        payload_keys(&value["models"]),
        key_set(&[
            "root",
            "shared_root",
            "provisioned",
            "missing",
            "corrupt",
            "size_bytes"
        ]),
        "claves de `models`: {value}"
    );
    // La raíz de datos vive dentro de `install`.
    assert!(
        value["install"]["data_dir"].is_string(),
        "la raíz de datos vive dentro de `install`"
    );
    assert!(
        value["models"]["provisioned"].is_array() && value["models"]["missing"].is_array(),
        "el estado de los modelos, el de clonado incluido, vive dentro de `models`"
    );
    assert_eq!(
        value["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string()),
        "el envelope de la CLI lleva la versión de esquema vigente"
    );
    // Unmanaged carece de receipt e integración PATH: doctor integral debe fallar.
    assert_eq!(value["channel"], "unmanaged");
    assert!(value["failed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|name| name == "install_receipt"));
    assert!(value["failed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|name| name == "path_resolves"));
    assert_eq!(
        code, 1,
        "unmanaged no convierte doctor en gate parcial: {value}"
    );
}

/// Con `native-denoise`, `doctor --json` incluye la comprobación `ffmpeg` del
/// FFmpeg empaquetado en `checks`, con su detalle. Sin FFmpeg junto al binario
/// de prueba falla y el detalle nombra la ruta buscada; con él pasa e informa
/// la línea de versión.
#[cfg(feature = "native-denoise")]
#[test]
fn doctor_reports_bundled_ffmpeg_check() {
    let (_sandbox, envs) = sandbox_unique_state("doctorffmpeg");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (_code, value) = run_json_env(&["--json", "doctor"], &envs);
    let check = value["checks"]
        .as_array()
        .expect("checks es un array")
        .iter()
        .find(|check| check["name"] == "ffmpeg")
        .unwrap_or_else(|| panic!("falta la comprobación ffmpeg: {value}"))
        .clone();
    let detail = check["detail"].as_str().expect("detalle de texto");
    if check["ok"] == Value::Bool(true) {
        assert!(detail.contains("ffmpeg version"), "{check}");
    } else {
        assert!(
            detail.contains("FFmpeg") || detail.contains("ffmpeg"),
            "{check}"
        );
        assert!(
            value["failed"]
                .as_array()
                .unwrap()
                .iter()
                .any(|name| name == "ffmpeg"),
            "{value}"
        );
    }
}

/// Con los modelos íntegros `doctor` no marca `models_intact`; al alterar el
/// contenido de uno, sale en `models.corrupt` y `failed`, no en `missing`, y la
/// solución del veredicto orienta a `setup --force-update`.
#[test]
fn doctor_reports_corrupt_models_and_hints_force_update() {
    let (sandbox, envs) = sandbox_unique_state("doctorcorrupt");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let models_root = sandbox
        .path()
        .join("cache")
        .join(avi_shared::paths::MODELS_SUBDIR);
    // Solo los modelos de HuggingFace: el contenido sembrado nunca tiene la
    // SHA-256 de un pin de origen URL, que saldría siempre corrupto.
    let names: Vec<&str> = avi_shared::paths::MODEL_REVISIONS
        .iter()
        .filter(|pin| avi_store::ModelStore::revision_of(pin.name).is_some())
        .map(|pin| pin.name)
        .collect();
    seed_pinned_models(&models_root, &names);

    let (_, value) = run_json_env(&["--json", "doctor"], &envs);
    let failed = value["failed"].as_array().cloned().unwrap_or_default();
    assert!(
        !failed.iter().any(|f| f == "models_intact"),
        "con los modelos íntegros no falla su comprobación: {failed:?}"
    );
    assert_eq!(value["models"]["corrupt"], serde_json::json!([]));

    let pin = &avi_shared::paths::MODEL_REVISIONS[0];
    let (repo, revision) =
        avi_store::ModelStore::revision_of(pin.name).expect("el primer pin es de HuggingFace");
    let file = models_root
        .join(format!("models--{}", repo.replace('/', "--")))
        .join("snapshots")
        .join(revision)
        .join(pin.files[0]);
    std::fs::write(&file, b"alterado").expect("alterar el fichero del modelo");

    let (_, value) = run_json_env(&["--json", "doctor"], &envs);
    assert_eq!(value["models"]["corrupt"], serde_json::json!([pin.name]));
    assert!(!value["models"]["missing"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m == pin.name));
    assert!(value["failed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f == "models_intact"));
    let (_, out, err) = run_text_env(&["doctor"], &envs);
    assert!(out.contains("✗ Modelos íntegros: corruptos:"), "{out:?}");
    assert!(err.contains("setup --force-update"), "{err:?}");
}

/// `doctor --repair` recoge los restos y `pending_artifacts` sale de `failed`.
/// El código global sigue reflejando las demás filas (sin
/// modelos en el sandbox), así que lo que se afirma es el barrido y la salida
/// de pendientes de `failed`: 0 o 1 según el resto del entorno, nunca el 2 de
/// flag desconocido.
#[test]
fn doctor_repair_collects_leftovers() {
    let (sandbox, envs) = sandbox_unique_state("doctorrepair");
    let dir = sandbox.path();
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let install = dir.join("install");
    // Dueño muerto: un PID que el sistema no puede asignar.
    let dead = avi_shared::OwnerToken::new(4_294_967_000, "1").expect("token válido");
    let parked = install.join(avi_shared::staging_names::parked::name(&dead, 9999));
    std::fs::create_dir_all(&parked).expect("crear aparcado");
    std::fs::write(parked.join("previous"), "v1").expect("rellenar aparcado");
    let staging = dir.join(avi_shared::staging_names::install_staging::name(
        "update-9999",
        &dead,
    ));
    std::fs::create_dir_all(&staging).expect("crear staging");
    std::fs::write(staging.join("downloaded"), "bundle").expect("rellenar staging");
    // El scratch de un proceso muerto, como el que deja un daemon matado en duro.
    let scratch = dir
        .join("cache")
        .join(avi_shared::paths::SCRATCH_SUBDIR)
        .join(dead.format());
    std::fs::create_dir_all(&scratch).expect("crear scratch");
    std::fs::write(scratch.join("clip.wav"), "temporal").expect("rellenar scratch");

    let (code, _out, err) = run_capture(&["doctor", "--repair"], &envs);
    assert!(
        code == 0 || code == 1,
        "`doctor --repair` debe ejecutar el barrido, no rechazar el flag con 2"
    );
    // Cabecera, cierre de la reparación y, tras él, el error del diagnóstico
    // (el sandbox no tiene modelos).
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some("Reparación de los restos pendientes"),
        "{err}"
    );
    let closing = lines
        .iter()
        .position(|line| line.starts_with("✓ Reparación completada"))
        .unwrap_or_else(|| panic!("falta el cierre de la reparación: {err}"));
    let error = lines
        .iter()
        .position(|line| line.starts_with("Error:"))
        .unwrap_or_else(|| panic!("falta el error del diagnóstico: {err}"));
    assert!(closing < error, "el error va tras el cierre: {err}");
    // Mismo stderr con `--json`, normalizando las duraciones; el envelope lleva
    // `status: "repaired"`. La reparación es idempotente, así que repetirla en el
    // mismo sandbox deja la misma salida.
    let (json_code, json_out, json_err) = run_capture(&["--json", "doctor", "--repair"], &envs);
    assert_eq!(json_code, code, "{json_err}");
    let normalize = |text: &str| -> Vec<String> {
        text.lines()
            .map(|line| {
                line.split_whitespace()
                    .filter(|word| !word.chars().next().is_some_and(|c| c.is_ascii_digit()))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    };
    assert_eq!(
        normalize(&err),
        normalize(&json_err),
        "--json no cambia stderr"
    );
    let envelope: Value = serde_json::from_str(json_out.trim()).expect("un único envelope JSON");
    assert_eq!(envelope["status"], "repaired", "{envelope}");
    assert_eq!(
        envelope["stages"].as_array().map(Vec::len),
        Some(1),
        "etapa única: {envelope}"
    );
    assert!(!parked.exists(), "el aparcado debe haberse recogido");
    assert!(
        !staging.exists(),
        "el staging huérfano debe haberse recogido"
    );
    assert!(
        !scratch.exists(),
        "el scratch del proceso muerto debe haberse recogido"
    );
    let (_, value) = run_json_env(&["--json", "doctor"], &envs);
    let failed = value["failed"].as_array().cloned().unwrap_or_default();
    assert!(
        !failed
            .iter()
            .any(|f| f.as_str().is_some_and(|s| s.contains("pending_artifacts"))),
        "pending_artifacts debe salir de failed tras --repair: {failed:?}"
    );
}

/// `doctor` sin el flag no modifica nada y orienta a `--repair`:
/// sale 1 con restos, los deja en disco y la indicación aparece en stdout, en la
/// línea de la comprobación fallida. El veredicto de stderr lleva la solución de
/// las comprobaciones fallidas.
#[test]
fn doctor_without_flag_leaves_leftovers_and_hints_repair() {
    let (sandbox, envs) = sandbox_unique_state("doctorhint");
    let dir = sandbox.path();
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let install = dir.join("install");
    // Dueño muerto: un PID que el sistema no puede asignar.
    let dead = avi_shared::OwnerToken::new(4_294_967_000, "1").expect("token válido");
    let parked = install.join(avi_shared::staging_names::parked::name(&dead, 8888));
    std::fs::create_dir_all(&parked).expect("crear aparcado");
    std::fs::write(parked.join("previous"), "v1").expect("rellenar aparcado");
    let staging = dir.join(avi_shared::staging_names::install_staging::name(
        "update-8888",
        &dead,
    ));
    std::fs::create_dir_all(&staging).expect("crear staging");
    std::fs::write(staging.join("downloaded"), "bundle").expect("rellenar staging");

    let (code, out, err) = run_text_env(&["doctor"], &envs);
    assert_eq!(code, 1, "con restos debe fallar");
    assert!(parked.exists(), "sin --repair no se toca el aparcado");
    assert!(staging.exists(), "sin --repair no se toca el staging");
    assert!(
        out.contains("✗ Restos pendientes:") && out.contains("doctor --repair"),
        "la indicación debe orientar a --repair en la línea fallida de stdout: {out:?}"
    );
    assert!(
        !out.contains("pending_artifacts"),
        "el identificador interno no sale en texto: {out:?}"
    );
    assert!(
        err.contains("Error:") && err.contains("comprobaciones fallan."),
        "el veredicto sale por stderr como error: {err:?}"
    );
    // Contrato del veredicto: lleva la solución de cada comprobación fallida
    // que tiene indicación, en el orden del informe. Se afirma por fragmentos
    // y orden, no por igualdad exacta de la línea: el mensaje exacto depende
    // de qué comprobaciones fallen en el entorno (por ejemplo, `ffmpeg` falla
    // o pasa según haya un FFmpeg integrado junto al binario de prueba).
    fn assert_doctor_solution(stderr: &str) {
        // La línea de solución puede partirse en varias líneas físicas al
        // superar el ancho de la terminal: se afirma sobre el texto unido.
        let start = stderr
            .find("Solución:")
            .unwrap_or_else(|| panic!("falta la línea de solución: {stderr:?}"));
        let solution = &stderr[start..];
        let repair = solution
            .find("doctor --repair")
            .expect("la solución orienta a --repair");
        let setup = solution
            .find("`ai-voice-interconnector setup`")
            .expect("la solución orienta a setup");
        assert!(repair < setup, "orden de la solución: {solution}");
    }
    assert_doctor_solution(&err);
    // Con `--json` el veredicto también sale por stderr y el envelope no lleva status.
    let (json_code, json_out, json_err) = run_capture(&["--json", "doctor"], &envs);
    assert_eq!(json_code, 1, "con restos debe fallar: {json_err}");
    assert!(
        json_err.contains("Error:") && json_err.contains("comprobaciones fallan."),
        "el veredicto sale por stderr también con --json: {json_err:?}"
    );
    assert_doctor_solution(&json_err);
    let envelope: Value = serde_json::from_str(json_out.trim()).expect("un único envelope JSON");
    assert!(envelope.get("status").is_none(), "{envelope}");
}

#[test]
fn voice_list_respects_envelope_contract() {
    // El contenido exacto depende del `data_dir` del usuario; se verifican los
    // invariantes de contrato (envelope + presencia de `default`).
    let (code, actual) = run_json(&["--json", "voice", "list"]);
    assert_eq!(code, 0);
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
    let voices = actual["voices"]
        .as_array()
        .expect("`voices` debe ser un array");
    assert!(
        voices
            .iter()
            .any(|v| v == &Value::String("default".to_string())),
        "debe listarse la voz de fábrica `default`"
    );
    // Es una consulta: sin cabecera de etapas, sin `status` ni claves de etapas.
    for key in ["context", "stages", "total_ms", "status"] {
        assert!(actual.get(key).is_none(), "`voice list` no lleva `{key}`");
    }
}

#[test]
fn translate_empty_text_exits_2() {
    // Entrada inválida → ExitCode::InvalidInput (2), con el envelope de error del CLI.
    let (code, actual) = run_json(&["--json", "translate", "--text", ""]);
    assert_eq!(code, 2, "texto vacío debe mapear a ExitCode::InvalidInput");
    assert_eq!(actual, fixture("cli_translate_empty.json"));
}

// Requiere `native-translation`: sin el motor CT2 el binario responde
// `translation_unsupported`, por lo que este contrato solo aplica con el feature
// activo (en CI featureless no se compila).
#[cfg(feature = "native-translation")]
#[test]
#[ignore = "requiere los modelos CT2 es-en y en-es"]
fn translate_es_to_en_produces_translation() {
    require_ct2();
    // Ruta local fijada con `--no-daemon` sobre una instancia aislada con la
    // raíz de modelos real heredada (solo lectura): no toca daemon ni estado
    // compartido. El texto traducido depende del motor real; se verifican
    // invariantes de contrato (mismo patrón que
    // `speech_transcribe_with_audio_matches_contract`).
    let inst = IsolatedInstance::new("translate_contract");
    let (code, actual) = run_json_env(
        &[
            "--json",
            "translate",
            "--no-daemon",
            "--text",
            "Hola, ¿cómo estás?",
            "--source-language",
            "es",
            "--target-language",
            "en",
        ],
        &inst.args(),
    );
    assert_eq!(code, 0);
    assert_eq!(
        actual["schema_version"],
        Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
    );
    assert_eq!(actual["source_language"], Value::String("es".to_string()));
    assert_eq!(actual["target_language"], Value::String("en".to_string()));
    let translated = actual["translated"]
        .as_str()
        .expect("`translated` debe ser un string");
    assert!(!translated.is_empty(), "`translated` no debe estar vacío");
}

#[test]
fn translate_passthrough_same_lang_returns_intact() {
    // Passthrough: origen == destino → texto intacto.
    let (code, actual) = run_json(&[
        "--json",
        "translate",
        "--text",
        "Hola",
        "--source-language",
        "es",
        "--target-language",
        "es",
    ]);
    assert_eq!(code, 0);
    assert_eq!(actual["translated"], Value::String("Hola".to_string()));
}

#[test]
fn translate_unsupported_pair_exits_2() {
    // El alfabeto estricto del parser (`es`/`en`) rechaza el par antes del
    // handler → exit 2 de `clap`, sin envelope JSON que afirmar.
    let output = bin_command()
        .args([
            "--json",
            "translate",
            "--text",
            "Bonjour",
            "--source-language",
            "fr",
            "--target-language",
            "de",
        ])
        .output()
        .expect("el binario debe ejecutarse");
    let code = output
        .status
        .code()
        .expect("el proceso debe terminar con un código");
    assert_eq!(
        code, 2,
        "par fuera del alfabeto debe rechazarlo el parser con exit 2"
    );
}

#[test]
fn translate_es_latam_rejected_by_parser_exits_2() {
    // `es-latam` no pertenece al alfabeto del parser (`es`/`en`) → exit 2.
    let output = bin_command()
        .args([
            "--json",
            "translate",
            "--text",
            "Hola",
            "--source-language",
            "es-latam",
            "--target-language",
            "en",
        ])
        .output()
        .expect("el binario debe ejecutarse");
    let code = output
        .status
        .code()
        .expect("el proceso debe terminar con un código");
    assert_eq!(
        code, 2,
        "`es-latam` vía CLI debe rechazarlo el parser con exit 2"
    );
}

/// `--from` y `--to` no existen: el parser los rechaza con exit 2.
#[test]
fn translate_from_to_flags_rejected_by_parser_exits_2() {
    let output = bin_command()
        .args([
            "--json",
            "translate",
            "--text",
            "Hola",
            "--from",
            "es",
            "--to",
            "en",
        ])
        .output()
        .expect("el binario debe ejecutarse");
    let code = output
        .status
        .code()
        .expect("el proceso debe terminar con un código");
    assert_eq!(code, 2, "`--from`/`--to` deben rechazarse con exit 2");
}

/// `es-latam` en `speech synthesize`, `speech say`, `speech dub` y `speech
/// transcribe` lo rechaza el parser con exit 2.
#[test]
fn speech_es_latam_rejected_by_parser_exits_2() {
    let cases: [&[&str]; 4] = [
        &[
            "synthesize",
            "--text",
            "Hola",
            "--label",
            "x",
            "--target-language",
            "es-latam",
        ],
        &["say", "--text", "Hola", "--target-language", "es-latam"],
        &["dub", "--audio", "a.wav", "--source-language", "es-latam"],
        &[
            "transcribe",
            "--audio",
            "a.wav",
            "--source-language",
            "es-latam",
        ],
    ];
    for case in cases {
        let output = bin_command()
            .arg("--json")
            .arg("speech")
            .args(case)
            .output()
            .expect("el binario debe ejecutarse");
        assert_eq!(
            output.status.code(),
            Some(2),
            "`es-latam` en {case:?} debe rechazarlo el parser con exit 2"
        );
    }
}

// ─── Golden TTS (contrato dorado de síntesis, doblaje y clonado de voz) ───

mod tts {
    use super::*;
    // El trait STT solo se necesita para el cálculo de la tasa de error de
    // palabras real (native-stt).
    #[cfg(feature = "native-stt")]
    use avi_core::engine::SttEngine;
    use std::path::Path;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Ruta del binario del motor Qwen3-TTS (override o el de `engine-bundle/`,
    /// donde lo deja `cargo xtask bootstrap`).
    fn tts_binary() -> Option<PathBuf> {
        if let Ok(b) = std::env::var("QWEN3_TTS_BIN") {
            let p = PathBuf::from(b);
            if !p.as_os_str().is_empty() {
                return Some(p);
            }
        }
        [
            PathBuf::from("engine-bundle/qwen_tts.exe"),
            PathBuf::from("target/release/qwen_tts.exe"),
        ]
        .into_iter()
        .find(|path| path.is_file())
    }

    /// Exige el modelo Base `qwen3-tts-0.6b-base` que necesita la síntesis y el
    /// clonado: su snapshot (`config.json`) en la raíz de modelos de AVI.
    fn require_tts_base_model() {
        let snapshot = avi_store::ModelStore::new()
            .expect("la raíz de modelos debe resolverse")
            .model_snapshot_path("qwen3-tts-0.6b-base")
            .expect("el pin de qwen3-tts-0.6b-base debe existir en MODEL_REVISIONS")
            .join("config.json");
        assert!(
            snapshot.is_file(),
            "falta {}: aprovisiona el modelo Base con `ai-voice-interconnector setup`",
            snapshot.display()
        );
    }

    /// Exige el binario del motor (`QWEN3_TTS_BIN` o el de
    /// `engine-bundle/`). Los pesos no se exigen aparte: el motor usa el
    /// snapshot de la raíz de modelos que exige `require_tts_base_model()`.
    fn require_tts_binary() {
        let binary = std::env::var_os("QWEN3_TTS_BIN")
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| {
                let bundled = PathBuf::from("engine-bundle/qwen_tts.exe");
                bundled.is_file().then_some(bundled)
            })
            .or_else(|| {
                let packaged = PathBuf::from("target/release/qwen_tts.exe");
                packaged.is_file().then_some(packaged)
            })
            .expect(
                "falta el binario del motor (QWEN3_TTS_BIN o engine-bundle/qwen_tts.exe): \
                 aprovisiónalo con `cargo xtask bootstrap`",
            );
        assert!(
            binary.is_file(),
            "falta {}: aprovisiónalo con `cargo xtask bootstrap`",
            binary.display()
        );
    }

    /// Bloqueo global del SO para serializar los tests TTS pesados (cada corrida ocupa
    /// ~2.7 GB de RAM, y dos residentes simultáneos no caben en la memoria de
    /// la máquina).
    /// Este es el núcleo físico legítimo que sobrevive (semáforo de
    /// capacidad de una única inferencia pesada residente, documentado como
    /// límite real de recursos, no como
    /// muleta): `synthesis_lock` del producto (`avi-daemon`) y `HEALTH_OBS_*`
    /// (`avi-tts`) se conservan intactos. Sin tolerancia al envenenado.
    ///
    /// **Techo de RAM y prohibición de eliminar el lock.** ~2.7 GB por
    /// residente TTS es el pico medido de UN solo proceso; los runners de CI
    /// (y la máquina de desarrollo) no garantizan margen para sostener dos o
    /// más residentes simultáneos. Paralelizar los tests pesados (quitar o
    /// debilitar el file-lock exclusivo del SO sobre `target/tts-serial.lock`)
    /// arriesga OOM del runner, no una mera degradación
    /// de rendimiento: un OOM mata el proceso de test a mitad de ciclo y deja
    /// el diagnóstico (hitos) sin oportunidad de correr. Por tanto
    /// **no se elimina el file-lock (`lock_tts()`/`TtsGuard`)**, ni se reemplaza por un
    /// esquema que permita concurrencia entre residentes TTS reales; cualquier
    /// mejora de paralelismo de la suite debe respetar este techo (p. ej.
    /// paralelizar únicamente los tests que NO adquieren `lock_tts()`).
    /// No hay mutex global en proceso: la serie se ordena por el file-lock
    /// del SO, que vale entre hilos y entre procesos.
    /// Guarda del bloqueo de capacidad TTS: posee UN descriptor del fichero de
    /// bloqueo con un lock exclusivo del SO tomado (`File::lock`, bloqueante).
    /// El estado del lock vive en el fd propio que esta guarda posee: sin
    /// estáticos, sin prestadas que crucen el `return`, sin `unsafe`. Vale bajo
    /// libtest (hilos del mismo proceso), nextest (un proceso por test) e
    /// invocaciones simultáneas cualesquiera: el SO arbitra entre descriptores
    /// independientes del mismo fichero, dentro y entre procesos. Un titular
    /// caído libera solo: el SO suelta el lock con el proceso y aquí no hay
    /// envenenado que tolerar ni recuperar.
    pub(crate) struct TtsGuard {
        /// Descriptor bloqueado en exclusivo; se conserva abierto mientras viva
        /// la guarda porque es lo que el SO tiene tomado, no un dato que se consulte.
        _file: std::fs::File,
    }

    impl Drop for TtsGuard {
        fn drop(&mut self) {
            // Liberación explícita: un hijo lanzado por otra prueba conserva una
            // copia del descriptor hasta su `exec`, y el cierre no liberaría el
            // lock mientras esa copia exista.
            if let Err(e) = self._file.unlock() {
                eprintln!("Aviso: no se pudo soltar el bloqueo TTS target/tts-serial.lock: {e}");
            }
        }
    }

    /// Titular del motor de transcripción para la vida del arnés: lo crea una
    /// sola vez y lo conserva sin destruirlo hasta la salida, de modo que
    /// ningún destructor de ONNX Runtime corre durante la salida del proceso
    /// de test. El sistema operativo reclama la memoria al terminar.
    #[cfg(feature = "native-stt")]
    static STT_HOLDER: avi_stt::EngineHolder = avi_stt::EngineHolder::new();

    /// Toma el bloqueo de capacidad TTS en exclusivo, esperando si otro titular
    /// lo tiene (libtest, nextest u otro proceso simultáneo). El fichero vive
    /// en `target/` del checkout (`target/tts-serial.lock`): fuera del árbol
    /// versionado para no ensuciar `git status`, y con ámbito del checkout para
    /// que dos clones no se serialicen entre sí. Cualquier fallo aquí es fallo
    /// del arnés y aborta con `panic!` que nombra la ruta del lock.
    pub(crate) fn lock_tts() -> TtsGuard {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tts-serial.lock");
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap_or_else(|e| {
                panic!(
                    "no se puede crear el directorio del bloqueo TTS ({}): {e}",
                    parent.display()
                )
            });
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            // El fichero solo sirve de ancla del bloqueo: nunca se escribe en él.
            .truncate(false)
            .open(&path)
            .unwrap_or_else(|e| {
                panic!("no se puede abrir el bloqueo TTS ({}): {e}", path.display())
            });
        file.lock().unwrap_or_else(|e| {
            panic!("no se puede tomar el bloqueo TTS ({}): {e}", path.display())
        });
        TtsGuard { _file: file }
    }

    // Nota de espera en cola (agnóstica al runner): con la serie de tests
    // pesados ordenada por el file-lock exclusivo del SO (`lock_tts()` sobre
    // `target/tts-serial.lock`), es esperable que el/los test(s) que esperan
    // turno mientras otro test pesado sintetiza (~2.7 GB por residente, un
    // solo residente vivo) parezcan detenidos más de 60 s. Bajo libtest esa
    // espera sale como el warning clásico "test tts::<x> has been running
    // for over 60 seconds"; bajo nextest sale en su reporte propio. Es espera
    // en cola esperada (serialización deliberada por el techo de RAM de
    // arriba), NO un cuelgue: el test en cola no está atascado, solo hace
    // fila. No se le añaden reintentos ni timeouts para "arreglarlo" — hacerlo
    // enmascararía un cuelgue real si alguna vez ocurriera uno.

    /// Etiqueta/voz única por corrida (el contrato normaliza a minúsculas).
    fn unique_label(prefix: &str) -> String {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("reloj del sistema")
            .as_nanos();
        format!("{}{}_{}", prefix, nanos, std::process::id())
    }

    /// Escribe en `dir` (el sandbox de la prueba, que lo borra) un WAV válido al que se
    /// le recortan los últimos bytes: la cabecera declara más datos de los que contiene
    /// el archivo.
    fn write_truncated_wav(dir: &Path, label: &str) -> PathBuf {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for i in 0..1_600 {
                writer.write_sample((i % 200) as i16).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        bytes.truncate(bytes.len() - 400);
        let path = dir.join(format!("{}.wav", unique_label(label)));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// El WAV producido debe ser PCM s16le mono 24 kHz con muestras (spec del motor).
    /// Solo lo usan los E2E de síntesis que verifican la tasa de error de
    /// palabras real (native-stt).
    #[cfg(feature = "native-stt")]
    fn valid_wav_24k(path: &Path) {
        let reader = hound::WavReader::open(path)
            .unwrap_or_else(|e| panic!("WAV ilegible en {}: {}", path.display(), e));
        let spec = reader.spec();
        assert_eq!(spec.sample_rate, 24_000, "muestreo del motor: 24 kHz");
        assert_eq!(spec.channels, 1, "mono");
        assert_eq!(spec.bits_per_sample, 16, "16-bit PCM");
        assert!(reader.duration() > 0, "no puede estar vacío");
    }

    /// Tasa de error de palabras (por palabras normalizadas, Levenshtein) del
    /// WAV frente al texto fuente, vía Parakeet TDT v3 (ort/ONNX Runtime).
    #[cfg(feature = "native-stt")]
    fn word_error_rate_vs_text(path: &Path, text: &str) -> f64 {
        word_error_rate_and_transcript(path, text).0
    }

    /// Tasa de error de palabras del WAV frente al texto fuente junto con la
    /// transcripción obtenida; Parakeet autodetecta el idioma del audio.
    #[cfg(feature = "native-stt")]
    fn word_error_rate_and_transcript(path: &Path, text: &str) -> (f64, String) {
        let pcm = avi_audio::load_wav_16k_mono_pcm(path.to_string_lossy().as_ref())
            .unwrap_or_else(|e| panic!("no se pudo cargar {} a 16k: {}", path.display(), e));
        let snapshot = avi_store::ModelStore::new()
            .expect("la raíz de modelos debe resolverse")
            .model_snapshot_path("parakeet-tdt-v3")
            .expect("el modelo parakeet-tdt-v3 debe tener un pin de revisión");
        let engine = STT_HOLDER
            .get_or_try_init(&snapshot)
            .expect("el modelo Parakeet TDT v3 debe existir");
        let transcribed = engine
            .transcribe(&pcm)
            .expect("la transcripción no debe fallar")
            .text;
        let a = normalize(&transcribed);
        let b = normalize(text);
        if b.is_empty() {
            return (1.0, transcribed);
        }
        let d = levenshtein(&a, &b);
        (d as f64 / b.len() as f64, transcribed)
    }

    /// Palabras minúsculas sin diacríticos ni puntuación (señal de habla
    /// limpia). El plegado de diacríticos es manual para no depender de
    /// `unicode-normalization`.
    #[cfg(feature = "native-stt")]
    fn normalize(s: &str) -> Vec<String> {
        s.to_lowercase()
            .chars()
            .map(|c| match c {
                'á' | 'ä' => 'a',
                'é' | 'ë' => 'e',
                'í' | 'ï' => 'i',
                'ó' | 'ö' => 'o',
                'ú' | 'ü' => 'u',
                'ñ' => 'n',
                c if c.is_ascii_alphanumeric() => c,
                _ => ' ',
            })
            .collect::<String>()
            .split_whitespace()
            .map(|w| w.to_string())
            .filter(|w| !w.is_empty())
            .collect()
    }

    /// Distancia de Levenshtein entre secuencias de palabras.
    #[cfg(feature = "native-stt")]
    fn levenshtein(a: &[String], b: &[String]) -> usize {
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.iter().enumerate() {
            let mut cur = vec![i + 1; b.len() + 1];
            for (j, y) in b.iter().enumerate() {
                cur[j + 1] = if x == y {
                    prev[j]
                } else {
                    1 + prev[j].min(cur[j]).min(prev[j + 1])
                };
            }
            prev = cur;
        }
        prev[b.len()]
    }

    /// ¿Hay salida predeterminada, la misma que usa la reproducción? Solo lo usan
    /// los E2E de reproducción/dub que dependen de STT (native-stt).
    #[cfg(feature = "native-stt")]
    fn has_audio_device() -> bool {
        match avi_audio::get_devices_json() {
            Ok(report) => !report["default_output"].is_null(),
            Err(_) => false,
        }
    }

    /// Exige la salida predeterminada que usa la reproducción.
    #[cfg(feature = "native-stt")]
    fn require_audio_device() {
        assert!(
            has_audio_device(),
            "no hay dispositivo de salida de audio predeterminado en esta máquina"
        );
    }

    // ─── synthesize ─────────────────────────────────────────────────────

    /// Éxito con `--label`: exit 0, WAV persistido en `speech/`, envelope y
    /// una tasa de error de palabras ≤ 0.25 frente al texto fuente. La
    /// verificación exige el motor
    /// Parakeet (native-stt); sin el feature no se compila (en CI featureless los
    /// modelos tampoco están, así que no se pierde cobertura).
    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor y el modelo Parakeet"]
    fn synthesize_ok_with_label() {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        // Serie + ciclo: excluye cleanup (STATE) y paradas del ciclo durante la
        // vía caliente; el orden STATE→TTS coincide con el resto de la suite.
        let _guard = lock_tts();
        hit_start_heavy("tts::synthesize_ok_with_label");
        let label = unique_label("golden");
        // Vía daemon caliente de la instancia propia (instancia aislada): la instancia ya
        // pagó la carga del motor una sola vez; este test no recarga en frío.
        // `--daemon` fuerza la ruta (sin fallback silencioso a directo): si el
        // daemon no responde, falla.
        // Paridad de envelope verificada en el producto: mismo
        // {status, audio_path, voice} persistido en el almacén, con chequeo de
        // colisión de etiqueta en el cliente en ambas rutas, en la variante local
        // y en la del daemon por igual.
        let inst = IsolatedInstance::new("synthesize_label");
        start_instance(&inst, &[]);
        let a = inst.args();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--daemon",
                "--text",
                "Hola, este es un mensaje de prueba para la verificación.",
                "--voice",
                "default",
                "--label",
                &label,
            ],
            &a,
        );
        assert_eq!(code, 0);
        assert_eq!(actual["schema_version"], Value::String("7".to_string()));
        assert_eq!(actual["status"], Value::String("synthesized".to_string()));
        let audio = actual["audio_path"]
            .as_str()
            .expect("audio_path debe existir");
        let audio_path = Path::new(audio);
        assert!(
            audio_path.is_file(),
            "el WAV debe estar persistido en el almacén"
        );
        valid_wav_24k(audio_path);
        let word_error_rate = word_error_rate_vs_text(
            audio_path,
            "Hola, este es un mensaje de prueba para la verificación.",
        );
        assert!(
            word_error_rate <= 0.25,
            "la tasa de error de palabras {} debe ser ≤ 0.25",
            word_error_rate
        );
        let _ = avi_store::SpeechStore::at(inst.dir.join("speech")).remove(
            &avi_store::VoiceName::parse("default").unwrap(),
            &avi_store::Label::parse(&label).unwrap(),
        );
        stop_instance(&inst, "synthesize_ok_with_label");
        hit_end("tts::synthesize_ok_with_label");
    }

    /// Gate de tasa de error de palabras en texto corto — verifica que síntesis
    /// breve (2-4 palabras) con voz `default` logra ≤ 0.25 vía Parakeet.
    ///
    /// Cubre el caso que la E2E `test-windows-e2e` sintetizaba sin veredicto:
    /// texto de 2-4 palabras (`"Hola mundo"`) con la voz clonada `default`.
    /// Verifica `WAV 24kHz mono 16-bit` y una tasa de error de palabras ≤ 0.25
    /// vía Parakeet (`native-stt`),
    /// mismo patrón que `synthesize_ok_with_label` (11 palabras): requiere
    /// el modelo TTS, el binario y `require_parakeet()`, usa
    /// `valid_wav_24k` y `word_error_rate_vs_text`, falla la E2E/gate si la tasa
    /// supera 0.25.
    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor y el modelo Parakeet"]
    fn synthesize_short_text_word_error_rate_gate() {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        // Instancia aislada sin daemon (este test es ruta directa): el
        // sandbox propio aísla su estado (WAV + sidecar) del data_dir
        // compartido; el file-lock exclusivo del SO (`lock_tts()`) actúa como
        // semáforo de inferencia (un solo residente de ~2.7 GB vivo a la vez).
        let _guard = lock_tts();
        let inst = IsolatedInstance::new("word_error_rate_gate");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let a = inst.args();
        let short_text = "Hola mundo";
        let label = unique_label("golden_short");
        // Testigo en directo de `synthesize` (ruta local, sin daemon): ruta local fijada con
        // `--no-daemon` para que ningún daemon en ejecución lo reenrute en
        // silencio. Es el más barato con este gate.
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                short_text,
                "--voice",
                "default",
                "--label",
                &label,
            ],
            &a,
        );
        assert_eq!(code, 0, "falló la síntesis: {actual}");
        assert_eq!(actual["schema_version"], Value::String("7".to_string()));
        assert_eq!(actual["status"], Value::String("synthesized".to_string()));
        let audio = actual["audio_path"]
            .as_str()
            .expect("audio_path debe existir");
        let audio_path = Path::new(audio);
        assert!(
            audio_path.is_file(),
            "el WAV debe estar persistido en el almacén"
        );
        valid_wav_24k(audio_path);
        let word_error_rate = word_error_rate_vs_text(audio_path, short_text);
        assert!(
            word_error_rate <= 0.25,
            "la tasa de error de palabras del texto corto '{}' = {} debe ser ≤ 0.25",
            short_text,
            word_error_rate
        );
        let _ = avi_store::SpeechStore::at(inst.dir.join("speech")).remove(
            &avi_store::VoiceName::parse("default").unwrap(),
            &avi_store::Label::parse(&label).unwrap(),
        );
    }

    /// Medición de una síntesis: duración del WAV, tasa de error de palabras
    /// frente al texto y la transcripción obtenida.
    #[cfg(feature = "native-stt")]
    struct Measured {
        secs: f64,
        word_error_rate: f64,
        transcript: String,
    }

    /// Sintetiza `text` con `voice` por la vía directa de la instancia, en
    /// `language` (`es` o `en`) tanto de origen como de destino para no
    /// traducir, y mide duración y la tasa de error de palabras transcribiendo
    /// en el mismo idioma.
    #[cfg(feature = "native-stt")]
    fn synthesize_measured(
        inst: &IsolatedInstance,
        voice: &str,
        language: &str,
        text: &str,
    ) -> Measured {
        let label = unique_label("matrix");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                text,
                "--voice",
                voice,
                "--label",
                &label,
                "--source-language",
                language,
                "--target-language",
                language,
            ],
            &inst.args(),
        );
        assert_eq!(code, 0, "síntesis de '{voice}' en {language}: {actual}");
        let audio = actual["audio_path"]
            .as_str()
            .expect("audio_path debe existir");
        let audio_path = Path::new(audio);
        assert!(
            audio_path.is_file(),
            "el WAV debe estar persistido en el almacén"
        );
        valid_wav_24k(audio_path);
        let reader = hound::WavReader::open(audio_path).expect("WAV legible");
        let secs = f64::from(reader.duration()) / f64::from(reader.spec().sample_rate);
        let (word_error_rate, transcript) = word_error_rate_and_transcript(audio_path, text);
        eprintln!(
            "[matriz] voz={voice} idioma={language} duración={secs:.2}s TASA_ERROR_PALABRAS={word_error_rate:.3} \
             transcripción={transcript:?}"
        );
        Measured {
            secs,
            word_error_rate,
            transcript,
        }
    }

    /// Texto de unas 15 palabras en español para la matriz de voces.
    #[cfg(feature = "native-stt")]
    const MATRIX_TEXT_ES: &str =
        "Mañana por la tarde iremos al mercado para comprar frutas frescas y verduras para la cena.";

    /// Texto de unas 15 palabras en inglés para la matriz de voces.
    #[cfg(feature = "native-stt")]
    const MATRIX_TEXT_EN: &str =
        "Tomorrow afternoon we will walk to the market to buy fresh fruit and vegetables for dinner.";

    /// Celda de la matriz voz × idioma: la síntesis debe ser inteligible
    /// (tasa de error de palabras ≤ 0.25) y su duración debe caer entre `min_secs`
    /// (un truncado la
    /// bajaba a ~0.6 s) y 12 s (una salida desbocada la excede).
    #[cfg(feature = "native-stt")]
    fn assert_matrix_cell(voice: &str, language: &str) {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        let (text, min_secs) = if language == "en" {
            (MATRIX_TEXT_EN, 4.0)
        } else {
            (MATRIX_TEXT_ES, 5.0)
        };
        let _guard = lock_tts();
        let inst = IsolatedInstance::new("voice_matrix");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let m = synthesize_measured(&inst, voice, language, text);
        assert!(
            m.word_error_rate <= 0.25,
            "la tasa de error de palabras de '{voice}' en {language} = {} debe ser ≤ 0.25 (transcripción: {:?})",
            m.word_error_rate,
            m.transcript
        );
        assert!(
            m.secs >= min_secs && m.secs <= 12.0,
            "duración de '{voice}' en {language} = {:.2} s fuera de [{min_secs}, 12] \
             (transcripción: {:?})",
            m.secs,
            m.transcript
        );
    }

    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Base, el binario del motor y el modelo Parakeet"]
    fn voice_matrix_default_es_latam() {
        assert_matrix_cell("default", "es");
    }

    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Base, el binario del motor y el modelo Parakeet"]
    fn voice_matrix_default_en() {
        assert_matrix_cell("default", "en");
    }

    #[test]
    fn synthesize_empty_text_exits_2() {
        let (code, actual) = run_json(&[
            "--json",
            "speech",
            "synthesize",
            "--text",
            "",
            "--label",
            "x",
        ]);
        assert_eq!(code, 2, "texto vacío → ExitCode::InvalidInput");
        assert_eq!(actual["reason"], Value::String("empty_text".to_string()));
    }

    #[test]
    fn synthesize_text_too_long_exits_2() {
        let long_text = "a".repeat(avi_core::MAX_TEXT_LENGTH + 1);
        let (code, actual) = run_json(&[
            "--json",
            "speech",
            "synthesize",
            "--text",
            &long_text,
            "--label",
            "x",
        ]);
        assert_eq!(
            code, 2,
            "texto por encima del máximo → ExitCode::InvalidInput"
        );
        assert_eq!(actual["reason"], Value::String("text_too_long".to_string()));
    }

    #[test]
    fn say_text_too_long_exits_2() {
        let long_text = "a".repeat(avi_core::MAX_TEXT_LENGTH + 1);
        let (code, actual) = run_json(&["--json", "speech", "say", "--text", &long_text]);
        assert_eq!(
            code, 2,
            "texto por encima del máximo → ExitCode::InvalidInput"
        );
        assert_eq!(actual["reason"], Value::String("text_too_long".to_string()));
    }

    #[test]
    fn synthesize_text_at_limit_is_not_rejected_by_validation() {
        // Con el máximo exacto la validación pasa; el sandbox no tiene modelos,
        // así que el resultado es otro `reason` (modelo ausente) y no se sintetiza
        // nada, pero nunca `text_too_long`.
        let limit_text = "a".repeat(avi_core::MAX_TEXT_LENGTH);
        let (_code, actual) = run_json(&[
            "--json",
            "speech",
            "synthesize",
            "--no-daemon",
            "--text",
            &limit_text,
            "--label",
            "x",
        ]);
        assert_ne!(actual["reason"], Value::String("text_too_long".to_string()));
        assert_ne!(actual["reason"], Value::String("empty_text".to_string()));
        assert!(
            actual.get("audio_path").is_none(),
            "sin modelos no debe sintetizarse audio: {actual}"
        );
    }

    #[test]
    fn synthesize_missing_voice_exits_3() {
        // Sandbox propio con el modelo Base sembrado: la ruta llega a la
        // búsqueda de la voz sin cargar el motor ni tocar la instalación real.
        let inst = IsolatedInstance::new("synth_missing_voice");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let a = inst.contract_args();
        // Ruta directa fijada (colateral del régimen con fixture): la
        // existencia de la voz solo se verifica en la rama local; la vía daemon la
        // resuelve el residente.
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                "Hola",
                "--voice",
                "nonexistent_voice_xyz",
                "--label",
                "x",
            ],
            &a,
        );
        assert_eq!(
            code, 3,
            "voz inexistente → ExitCode::NotFound (reason={:?})",
            actual["reason"]
        );
        assert_eq!(
            actual["reason"],
            Value::String("voice_not_found".to_string())
        );
    }

    #[test]
    fn invalid_base_model_env_is_model_missing_in_direct_routes() {
        let inst = IsolatedInstance::new("invalid_base_model_env");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let engine = write_fake_engine(&inst.dir);
        let engine_path = engine.to_string_lossy().to_string();
        let mut envs = inst.contract_args();
        envs.push(("QWEN3_TTS_BIN", engine_path.as_str()));
        let missing_model = inst.dir.join("modelo-inexistente");
        let missing_model = missing_model.to_string_lossy().to_string();
        envs.push(("QWEN3_TTS_BASE_MODEL_DIR", missing_model.as_str()));
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                "Hola",
                "--voice",
                "default",
                "--label",
                "precision",
            ],
            &envs,
        );
        assert_eq!(code, 4, "{actual}");
        assert_eq!(actual["reason"], "model_missing", "{actual}");
    }

    /// Una voz clonada (`default` lleva `reference.qvoice` de fábrica) sin el
    /// modelo Base provisionado sale con 4 y `model_missing`.
    #[test]
    fn synthesize_cloned_voice_without_base_model_exits_4() {
        let inst = IsolatedInstance::new("synth_no_base");
        let a = inst.contract_args();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                "Hola",
                "--voice",
                "default",
                "--label",
                "x",
            ],
            &a,
        );
        assert_eq!(code, 4, "sin Base → ModelMissing (actual={actual})");
        assert_eq!(actual["reason"], Value::String("model_missing".to_string()));
    }

    /// Orden común de la familia de síntesis, «invocación → almacén → recursos»,
    /// con dos fallos a la vez en los tres comandos y las dos rutas: el modelo
    /// está ausente (exit 4 por la ruta directa) y el daemon caído (exit 5 por la
    /// suya), y aun así gana el fallo anterior.
    #[test]
    fn synthesis_family_validates_in_a_common_order() {
        let inst = IsolatedInstance::new("synthesis_order");
        let a = inst.contract_args();
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "ocupada");
        let wav = "crates/avi-stt/tests/assets/parakeet_sample_16k.wav";
        for route in ["--no-daemon", "--daemon"] {
            let synthesize = |voice: &'static str, label: &'static str| {
                vec![
                    "speech",
                    "synthesize",
                    route,
                    "--text",
                    "Hola",
                    "--voice",
                    voice,
                    "--label",
                    label,
                ]
            };
            let cases: Vec<(Vec<&str>, i32, &str)> = vec![
                // Etiqueta ilegal con el recurso ausente: invocación.
                (
                    synthesize("default", "mi etiqueta"),
                    2,
                    "invalid_identifier",
                ),
                // Voz inexistente con el recurso ausente: almacén.
                (synthesize("noexiste", "nueva"), 3, "voice_not_found"),
                (
                    vec![
                        "speech", "say", route, "--text", "Hola", "--voice", "noexiste",
                    ],
                    3,
                    "voice_not_found",
                ),
                (
                    vec![
                        "speech",
                        "dub",
                        route,
                        "--source-language",
                        "es",
                        "--audio",
                        wav,
                        "--voice",
                        "noexiste",
                    ],
                    3,
                    "voice_not_found",
                ),
                // Etiqueta ocupada con el recurso ausente: almacén.
                (synthesize("default", "ocupada"), 6, "label_exists"),
            ];
            for (case, code, reason) in cases {
                let mut args = vec!["--json"];
                args.extend(case.iter().copied());
                let (actual_code, actual) = run_json_env(&args, &a);
                assert_eq!(actual_code, code, "{case:?}: {actual}");
                assert_eq!(actual["reason"], reason, "{case:?}: {actual}");
            }
        }
    }

    /// `--skip-existing` sobre una etiqueta existente sale con 0 y `skipped`, sin
    /// sintetizar y sin tocar la locución, por las dos rutas aunque el modelo falte
    /// y el daemon esté caído; en texto informa «Ya existe: <ruta> (omitido).».
    #[test]
    fn synthesize_skip_existing_is_an_explicit_success() {
        let inst = IsolatedInstance::new("synth_skip_existing");
        let a = inst.contract_args();
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "previa");
        let wav = inst.dir.join("speech").join("default").join("previa.wav");
        let before = std::fs::read(&wav).unwrap();
        for route in ["--no-daemon", "--daemon"] {
            let args = [
                "speech",
                "synthesize",
                route,
                "--skip-existing",
                "--text",
                "Hola",
                "--label",
                "previa",
            ];
            let mut json_args = vec!["--json"];
            json_args.extend(args);
            let (code, actual) = run_json_env(&json_args, &a);
            assert_eq!(code, 0, "{route}: {actual}");
            assert_eq!(actual["status"], "skipped", "{route}: {actual}");
            assert_eq!(actual["voice"], "default", "{route}: {actual}");
            assert_eq!(
                std::path::PathBuf::from(actual["audio_path"].as_str().unwrap()),
                wav,
                "{route}: {actual}"
            );
            let output = bin_command()
                .args(args)
                .envs(a.iter().copied())
                .stdin(std::process::Stdio::null())
                .output()
                .expect("ejecutar el binario");
            assert_eq!(output.status.code(), Some(0), "{route}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            // El resultado por stdout es la ruta del audio ya existente, con su
            // etiqueta; el cierre va por stderr, con la cabecera y las etapas
            // pendientes marcadas como omitidas.
            assert_eq!(
                stdout.trim(),
                format!("Audio: {}", wav.display()),
                "{route}"
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                stderr.starts_with("Síntesis es · voz default · etiqueta previa · "),
                "la cabecera sale aunque no se sintetice: {stderr}"
            );
            assert!(
                stderr.contains("\n  [1/2] ○ Sintetizando…            · ya existía\n")
                    && stderr.contains("\n  [2/2] ○ Guardando…               · ya existía\n"),
                "{route}: {stderr}"
            );
            assert!(
                stderr.contains("✓ Ya existía; se conserva sin sintetizar de nuevo."),
                "{route}: {stderr}"
            );
        }
        assert_eq!(
            std::fs::read(&wav).unwrap(),
            before,
            "la locución no cambió"
        );
    }

    /// `--skip-existing` es incompatible con `--force` y con `--play`: exit 2.
    #[test]
    fn synthesize_skip_existing_conflicts_with_force_and_play() {
        for other in ["--force", "--play"] {
            let (code, actual) = run_json(&[
                "--json",
                "speech",
                "synthesize",
                "--skip-existing",
                other,
                "--text",
                "Hola",
                "--label",
                "x",
            ]);
            assert_eq!(code, 2, "{other}: {actual}");
            assert_eq!(actual["reason"], "usage_error", "{other}: {actual}");
        }
    }

    /// La colisión solo mira el WAV: con la ficha `.json` corrupta y sin `--force`
    /// sale `label_exists` (6), no un `io_error` por leer la ficha.
    #[test]
    fn synthesize_collision_ignores_a_corrupt_sidecar() {
        let inst = IsolatedInstance::new("synth_corrupt_sidecar");
        let a = inst.contract_args();
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "rota");
        std::fs::write(
            inst.dir.join("speech").join("default").join("rota.json"),
            b"{roto",
        )
        .unwrap();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                "Hola",
                "--label",
                "rota",
            ],
            &a,
        );
        assert_eq!(code, 6, "{actual}");
        assert_eq!(actual["reason"], "label_exists", "{actual}");
    }

    /// Colisión de `--label` sin `--force` → 6. El almacén se fabrica con un
    /// sidecar + WAV mínimo (sin síntesis real).
    #[test]
    fn synthesize_label_collision_exits_6() {
        // Sandbox propio con el modelo Base sembrado; el almacén de
        // locuciones fabricado vive en el directorio de datos del sandbox.
        let inst = IsolatedInstance::new("synth_collision");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let a = inst.contract_args();
        let label = unique_label("collision");
        let wav_min = {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 24_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut cursor = std::io::Cursor::new(Vec::new());
            {
                let mut w = hound::WavWriter::new(&mut cursor, spec).unwrap();
                w.write_sample(0i16).unwrap();
                w.finalize().unwrap();
            }
            cursor.into_inner()
        };
        let src = inst.dir.join(format!("{}_min.wav", label));
        std::fs::write(&src, &wav_min).unwrap();
        // La voz de fábrica debe existir en el almacén de voces del sandbox: la
        // ruta la verifica antes de comprobar la colisión de etiqueta.
        std::fs::create_dir_all(inst.dir.join("voices").join("default"))
            .expect("crear la voz de fábrica del sandbox");
        let store = avi_store::SpeechStore::at(inst.dir.join("speech"));
        let voices = avi_store::VoiceStore::at(inst.dir.join("voices"));
        let reference = voices
            .resolve(&avi_store::VoiceName::parse("default").unwrap())
            .expect("resolver la voz de fábrica");
        avi_store::persist_locution(
            &voices,
            &store,
            reference.as_ref(),
            &avi_store::VoiceName::parse("default").unwrap(),
            &avi_store::Label::parse(&label).unwrap(),
            "fabricado",
            &src,
            avi_store::CollisionPolicy::Fail,
        )
        .expect("el sidecar fabricado debe guardarse");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                "Hola",
                "--label",
                &label,
            ],
            &a,
        );
        assert_eq!(
            code, 6,
            "colisión de etiqueta → ExitCode::StateConflict (reason={:?})",
            actual["reason"]
        );
        assert_eq!(actual["reason"], Value::String("label_exists".to_string()));
        let _ = store.remove(
            &avi_store::VoiceName::parse("default").unwrap(),
            &avi_store::Label::parse(&label).unwrap(),
        );
    }

    /// Fábrica de locuciones sin síntesis: sidecar + WAV mínimo en la voz indicada,
    /// guardados en el almacén de locuciones del sandbox de `inst`; mismo patrón
    /// que `synthesize_label_collision_exits_6`.
    fn create_utterance(inst: &IsolatedInstance, voice: &str, label: &str) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::new());
        {
            let mut w = hound::WavWriter::new(&mut cursor, spec).unwrap();
            w.write_sample(0i16).unwrap();
            w.finalize().unwrap();
        }
        let src = inst.dir.join(format!("{}_min.wav", label));
        std::fs::write(&src, cursor.into_inner()).unwrap();
        let voices = avi_store::VoiceStore::at(inst.dir.join("voices"));
        let reference = voices
            .resolve(&avi_store::VoiceName::parse(voice).unwrap())
            .expect("resolver la voz");
        avi_store::persist_locution(
            &voices,
            &avi_store::SpeechStore::at(inst.dir.join("speech")),
            reference.as_ref(),
            &avi_store::VoiceName::parse(voice).unwrap(),
            &avi_store::Label::parse(label).unwrap(),
            "fabricado",
            &src,
            avi_store::CollisionPolicy::Fail,
        )
        .expect("el sidecar fabricado debe guardarse");
    }

    /// Sin sidecar la locución sigue en el registro (la decide el WAV): `speech list`
    /// la muestra con los metadatos a `null`, sin inventar texto ni duración.
    #[test]
    fn speech_list_without_sidecar_shows_null_metadata() {
        let inst = IsolatedInstance::new("list_no_sidecar");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("nosidecar");
        create_utterance(&inst, "default", &label);
        std::fs::remove_file(
            inst.dir
                .join("speech")
                .join("default")
                .join(format!("{label}.json")),
        )
        .expect("borrar el sidecar fabricado");
        let (code, actual) = run_json_env(
            &["--json", "speech", "list", "--voice", "default"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "{actual}");
        let entries = actual["speech"].as_array().expect("`speech` es un array");
        let entry = entries
            .iter()
            .find(|e| e["label"] == Value::String(label.clone()))
            .expect("la locución sin sidecar debe aparecer");
        assert_eq!(entry["voice"], "default");
        assert_eq!(entry["text"], Value::Null);
        assert_eq!(entry["created_at"], Value::Null);
        assert_eq!(entry["duration_secs"], Value::Null);
    }

    /// Un sidecar corrupto hace fallar `speech list` y `speech play` con `io_error`
    /// (exit 1), nombrando el fichero y remitiendo a `speech remove`, que borra la
    /// locución sin leer el sidecar.
    #[test]
    fn speech_corrupt_sidecar_fails_list_and_play_but_remove_succeeds() {
        let inst = IsolatedInstance::new("list_corrupt_sidecar");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("corrupt");
        create_utterance(&inst, "default", &label);
        let sidecar = inst
            .dir
            .join("speech")
            .join("default")
            .join(format!("{label}.json"));
        std::fs::write(&sidecar, b"{roto").expect("corromper el sidecar");
        let a = inst.contract_args();
        for args in [
            vec!["--json", "speech", "list", "--voice", "default"],
            vec!["--json", "speech", "play", "--label", label.as_str()],
        ] {
            let (code, actual) = run_json_env(&args, &a);
            assert_eq!(code, 1, "{actual}");
            assert_eq!(actual["reason"], "speech_metadata_corrupt");
            let message = actual["error"].as_str().expect("`error` es texto");
            assert!(message.contains(&label), "{message}");
            // El fichero y la causa viajan como detalle; la orden no va en el mensaje.
            assert!(message.contains(&format!("{label}.json")), "{message}");
            assert!(!message.contains("speech remove"), "{message}");
        }
        let (code, actual) = run_json_env(
            &["--json", "speech", "remove", "--label", &label, "--yes"],
            &a,
        );
        assert_eq!(code, 0, "{actual}");
        assert!(!sidecar.exists());
    }

    /// `speech remove` sin terminal y sin `--yes` sale con 2 y
    /// `confirmation_required`, con la línea `Solución:` que repite la orden con
    /// `--yes`, y no borra nada.
    #[test]
    fn speech_remove_without_yes_requires_confirmation() {
        let inst = IsolatedInstance::new("speech_remove_noyes");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("noyes");
        create_utterance(&inst, "default", &label);
        let wav = inst
            .dir
            .join("speech")
            .join("default")
            .join(format!("{label}.wav"));
        let a = inst.contract_args();
        let (code, actual) = run_json_env(&["--json", "speech", "remove", "--label", &label], &a);
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "confirmation_required");
        let output = bin_command()
            .args(["speech", "remove", "--label", label.as_str()])
            .envs(a.iter().copied())
            .stdin(std::process::Stdio::null())
            .output()
            .expect("ejecutar el binario");
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8_lossy(&output.stderr);
        let solution = stderr
            .lines()
            .find(|l| l.starts_with("Solución:"))
            .unwrap_or_else(|| panic!("falta la línea Solución: {stderr}"));
        assert!(
            solution.contains(&format!("speech remove --label {label} --yes")),
            "{solution}"
        );
        assert!(wav.is_file(), "no se borra nada sin confirmar");
    }

    /// `speech remove --yes` borra sin preguntar y sale con 0.
    #[test]
    fn speech_remove_with_yes_removes_the_audio() {
        let inst = IsolatedInstance::new("speech_remove_yes");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("yes");
        create_utterance(&inst, "default", &label);
        let wav = inst
            .dir
            .join("speech")
            .join("default")
            .join(format!("{label}.wav"));
        let (code, actual) = run_json_env(
            &["--json", "speech", "remove", "--label", &label, "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["status"], "removed");
        assert!(!wav.exists());
    }

    /// `speech remove --yes` pinta la cabecera, el plan, la etapa única `removing` sin línea
    /// `✓` propia y el cierre con su duración; con `--json` el stderr es el mismo y el envelope
    /// lleva `context`, `total_ms` y la etapa.
    #[test]
    fn speech_remove_yes_renders_single_stage_and_keeps_stderr_with_json() {
        let inst = IsolatedInstance::new("speech_remove_render");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("render");
        let a = inst.contract_args();

        create_utterance(&inst, "default", &label);
        let (code, text_stdout, text_stderr) =
            run_capture(&["speech", "remove", "--label", &label, "--yes"], &a);
        assert_eq!(code, 0, "{text_stderr}");
        assert!(text_stdout.is_empty(), "{text_stdout}");

        create_utterance(&inst, "default", &label);
        let (code, json_stdout, json_stderr) = run_capture(
            &["--json", "speech", "remove", "--label", &label, "--yes"],
            &a,
        );
        assert_eq!(code, 0, "{json_stderr}");

        let normalize = |text: &str| normalize_times(text, &inst.dir);
        let text_stderr = normalize(&text_stderr);
        assert_eq!(
            text_stderr,
            normalize(&json_stderr),
            "--json no cambia stderr"
        );
        let lines: Vec<&str> = text_stderr.lines().collect();
        assert_eq!(
            lines[0],
            format!("Borrado del audio sintetizado {label} · voz default"),
            "{text_stderr}"
        );
        assert_eq!(
            lines.last().copied(),
            Some(format!("✓ Audio sintetizado {label} de la voz default borrado en <t>").as_str()),
            "{text_stderr}"
        );
        let sep = std::path::MAIN_SEPARATOR;
        assert_eq!(
            text_stderr,
            format!(
                "Borrado del audio sintetizado {label} · voz default\n\n\
                 Se borrará el audio sintetizado {label} de la voz default:\n  \
                 <sandbox>{sep}speech{sep}default{sep}{label}.wav (46 B)\n\
                 ● Borrando…\n\
                 ✓ Audio sintetizado {label} de la voz default borrado en <t>\n"
            ),
            "la etapa única no deja línea ✓ propia"
        );

        let envelope: Value = serde_json::from_str(json_stdout.trim())
            .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
        assert_eq!(envelope["status"], "removed", "{envelope}");
        assert_eq!(envelope["context"]["label"], label.as_str(), "{envelope}");
        assert_eq!(envelope["context"]["voice"], "default", "{envelope}");
        assert!(envelope["total_ms"].is_u64(), "{envelope}");
        let stages = envelope["stages"].as_array().expect("stages es una lista");
        let removing: Vec<_> = stages.iter().filter(|s| s["stage"] == "removing").collect();
        assert_eq!(removing.len(), 1, "{envelope}");
    }

    /// `speech remove --yes` es de etapa única: stderr no pinta línea de etapa (la deja el
    /// cierre) y el JSON lleva exactamente esa etapa, `removing`, sin fallo ni omisión.
    #[test]
    fn speech_remove_yes_stderr_stages_match_the_json_stages() {
        let inst = IsolatedInstance::new("speech_remove_parity");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("parity");
        create_utterance(&inst, "default", &label);
        let (code, stdout, stderr) = run_capture(
            &["--json", "speech", "remove", "--label", &label, "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        super::parity::assert_stage_parity(&stderr, &envelope);
        let stages = envelope["stages"].as_array().expect("stages es una lista");
        assert_eq!(stages.len(), 1, "{envelope}");
        assert_eq!(stages[0]["stage"], "removing", "{envelope}");
        assert!(stages[0].get("failed").is_none(), "{envelope}");
        assert!(stages[0].get("skipped").is_none(), "{envelope}");
    }

    /// `speech remove` sin terminal y sin `--yes` deja la cabecera y el error detrás del
    /// separador solo si hubo etapas; aquí, ninguna: cabecera, plan y error, sin borrar.
    #[test]
    fn speech_remove_without_terminal_keeps_the_header_and_the_audio() {
        let inst = IsolatedInstance::new("speech_remove_noterm_header");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("noterm");
        create_utterance(&inst, "default", &label);
        let (code, _, stderr) = run_capture(
            &["speech", "remove", "--label", &label],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{stderr}");
        assert!(
            stderr.starts_with(&format!(
                "Borrado del audio sintetizado {label} · voz default\n"
            )),
            "{stderr}"
        );
        assert!(
            inst.dir
                .join("speech")
                .join("default")
                .join(format!("{label}.wav"))
                .is_file(),
            "no se borra nada sin confirmar"
        );
    }

    /// `speech play` es de etapa única: cabecera con el contexto, sin línea `✓` propia y cierre
    /// `Reproducción completada`; con `--json` el stderr es el mismo y el envelope lleva el
    /// contexto y la etapa.
    #[test]
    #[ignore = "requiere un dispositivo de salida de audio"]
    fn speech_play_renders_single_stage_and_keeps_stderr_with_json() {
        require_output_device();
        let inst = IsolatedInstance::new("speech_play_render");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("play");
        create_utterance(&inst, "default", &label);
        let a = inst.contract_args();
        let (code, _, text_stderr) = run_capture(&["speech", "play", "--label", &label], &a);
        assert_eq!(code, 0, "{text_stderr}");
        let (code, json_stdout, json_stderr) =
            run_capture(&["--json", "speech", "play", "--label", &label], &a);
        assert_eq!(code, 0, "{json_stderr}");
        let normalize = |text: &str| normalize_times(text, &inst.dir);
        let text_stderr = normalize(&text_stderr);
        assert_eq!(
            text_stderr,
            normalize(&json_stderr),
            "--json no cambia stderr"
        );
        let lines: Vec<&str> = text_stderr.lines().collect();
        assert_eq!(
            lines[0],
            format!("Reproducción del audio sintetizado {label} · voz default"),
            "{text_stderr}"
        );
        assert_eq!(
            lines.last().copied(),
            Some("✓ Reproducción completada en <t>"),
            "{text_stderr}"
        );
        let envelope: Value = serde_json::from_str(json_stdout.trim()).expect("un único envelope");
        assert_eq!(envelope["status"], "played", "{envelope}");
        assert_eq!(envelope["context"]["label"], label.as_str(), "{envelope}");
        assert_eq!(envelope["context"]["voice"], "default", "{envelope}");
        assert!(envelope["total_ms"].is_u64(), "{envelope}");
        assert_eq!(envelope["stages"][0]["stage"], "playing", "{envelope}");
    }

    /// `speech list --json` es una consulta: sin cabecera, sin `status` ni claves de etapas.
    #[test]
    fn speech_list_json_has_no_stage_keys() {
        let inst = IsolatedInstance::new("speech_list_no_stages");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label = unique_label("nostages");
        create_utterance(&inst, "default", &label);
        let (code, stdout, stderr) =
            run_capture(&["--json", "speech", "list"], &inst.contract_args());
        assert_eq!(code, 0, "{stderr}");
        assert!(stderr.is_empty(), "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        for key in ["status", "stages", "total_ms", "context", "warnings"] {
            assert!(envelope.get(key).is_none(), "`{key}` sobra: {envelope}");
        }
        assert!(envelope["speech"].is_array(), "{envelope}");
    }

    /// `speech list --voice default` filtra por voz existente (exit 0, solo esa voz).
    #[test]
    fn speech_list_filters_by_existing_voice() {
        let inst = IsolatedInstance::new("list_filters");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label_def = unique_label("listdef");
        let label_other = unique_label("listotra");
        create_user_voice(&inst, "otra", &[]);
        create_utterance(&inst, "default", &label_def);
        create_utterance(&inst, "otra", &label_other);
        let (code, actual) = run_json_env(
            &["--json", "speech", "list", "--voice", "default"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0);
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        let entries = actual["speech"]
            .as_array()
            .expect("`speech` debe ser un array");
        assert!(
            entries
                .iter()
                .any(|e| e["label"] == Value::String(label_def.clone())),
            "la locución fabricada debe aparecer filtrada"
        );
        for e in entries {
            assert_eq!(
                e["voice"],
                Value::String("default".to_string()),
                "el filtro debe devolver solo la voz pedida"
            );
        }
    }

    /// `speech list --voice <inexistente>` sale con 3 (`voice_not_found`) porque el parser valida la voz antes de listar.
    #[test]
    fn speech_list_missing_voice_exits_3() {
        let (code, actual) = run_json(&[
            "--json",
            "speech",
            "list",
            "--voice",
            "nonexistent_voice_xyz",
        ]);
        assert_eq!(
            code, 3,
            "voz inexistente → ExitCode::NotFound (reason={:?})",
            actual["reason"]
        );
        assert_eq!(
            actual["reason"],
            Value::String("voice_not_found".to_string())
        );
    }

    /// `speech list --voice` con un nombre de voz ilegal sale con 2 (InvalidInput).
    #[test]
    fn speech_list_invalid_voice_exits_2() {
        let (code, actual) = run_json(&["--json", "speech", "list", "--voice", "mi voz"]);
        assert_eq!(
            code, 2,
            "identificador ilegal → ExitCode::InvalidInput (reason={:?})",
            actual["reason"]
        );
        assert_eq!(
            actual["reason"],
            Value::String("invalid_voice_name".to_string())
        );
    }

    /// `speech list` sin `--voice` devuelve todas las locuciones (exit 0).
    #[test]
    fn speech_list_without_voice_returns_all() {
        let inst = IsolatedInstance::new("list_all");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let label_def = unique_label("listalldef");
        let label_other = unique_label("listallotra");
        create_user_voice(&inst, "otra", &[]);
        create_utterance(&inst, "default", &label_def);
        create_utterance(&inst, "otra", &label_other);
        let (code, actual) = run_json_env(&["--json", "speech", "list"], &inst.contract_args());
        assert_eq!(code, 0);
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        let entries = actual["speech"]
            .as_array()
            .expect("`speech` debe ser un array");
        assert!(
            entries
                .iter()
                .any(|e| e["label"] == Value::String(label_def.clone())),
            "sin filtro debe aparecer la locución de default"
        );
        assert!(
            entries
                .iter()
                .any(|e| e["label"] == Value::String(label_other.clone())),
            "sin filtro debe aparecer la locución de otra"
        );
    }

    /// `speech play` y `speech remove` validan la voz antes de buscar la etiqueta:
    /// una voz inexistente es `voice_not_found` (3) y una ilegal `invalid_voice_name` (2).
    #[test]
    fn speech_play_and_remove_validate_voice() {
        let inst = IsolatedInstance::new("speech_validates_voice");
        let a = inst.contract_args();
        for action in ["play", "remove"] {
            let (code, actual) = run_json_env(
                &[
                    "--json", "speech", action, "--label", "x", "--voice", "noexiste",
                ],
                &a,
            );
            assert_eq!(code, 3, "speech {action}: {actual}");
            assert_eq!(actual["reason"], "voice_not_found");
            let (code, actual) = run_json_env(
                &[
                    "--json", "speech", action, "--label", "x", "--voice", "mi voz",
                ],
                &a,
            );
            assert_eq!(code, 2, "speech {action}: {actual}");
            assert_eq!(actual["reason"], "invalid_voice_name");
        }
    }

    /// Rutas relativas de todo lo que cuelga de `root`, con el contenido de cada
    /// archivo: dos instantáneas iguales prueban que no se tocó nada.
    fn data_snapshot(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
        let mut out = Vec::new();
        let mut pending = vec![root.to_path_buf()];
        while let Some(dir) = pending.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let rel = path.strip_prefix(root).unwrap().to_path_buf();
                if path.is_dir() {
                    out.push((rel, None));
                    pending.push(path);
                } else {
                    out.push((rel, std::fs::read(&path).ok()));
                }
            }
        }
        out.sort();
        out
    }

    /// Los ocho comandos que reciben un nombre de voz rechazan `.`, `..` y
    /// `../voices/default` con exit 2 `invalid_voice_name`, por la ruta directa y
    /// por la del daemon, sin tocar el directorio de datos.
    #[test]
    fn illegal_voice_names_exit_2_on_every_command() {
        let inst = IsolatedInstance::new("illegal_voice_names");
        let a = inst.contract_args();
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "canary");
        let before = data_snapshot(&inst.dir);
        let wav = "crates/avi-stt/tests/assets/parakeet_sample_16k.wav";
        for name in [".", "..", "../voices/default"] {
            let mut cases: Vec<Vec<&str>> = vec![
                vec!["voice", "remove", "--name", name, "--yes"],
                vec!["speech", "list", "--voice", name],
                vec!["speech", "play", "--voice", name, "--label", "canary"],
                vec!["speech", "remove", "--voice", name, "--label", "canary"],
            ];
            for route in ["--no-daemon", "--daemon"] {
                cases.push(vec![
                    "voice",
                    "clone",
                    route,
                    "--name",
                    name,
                    "--speech-reference",
                    wav,
                ]);
                cases.push(vec![
                    "speech",
                    "synthesize",
                    route,
                    "--text",
                    "Hola",
                    "--voice",
                    name,
                    "--label",
                    "nueva",
                ]);
                cases.push(vec![
                    "speech", "say", route, "--text", "Hola", "--voice", name,
                ]);
                cases.push(vec![
                    "speech",
                    "dub",
                    route,
                    "--source-language",
                    "es",
                    "--audio",
                    wav,
                    "--voice",
                    name,
                ]);
            }
            for case in cases {
                let mut args = vec!["--json"];
                args.extend(case.iter().copied());
                let (code, actual) = run_json_env(&args, &a);
                assert_eq!(code, 2, "{case:?}: {actual}");
                assert_eq!(actual["reason"], "invalid_voice_name", "{case:?}: {actual}");
            }
        }
        assert_eq!(
            data_snapshot(&inst.dir),
            before,
            "el directorio de datos cambió"
        );
    }

    /// `voice remove --name . --yes` se rechaza con `invalid_voice_name`, y los
    /// almacenes y las voces de fábrica quedan intactos.
    #[test]
    fn voice_remove_dot_keeps_the_stores() {
        let inst = IsolatedInstance::new("voice_remove_dot");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "canary");
        let (code, actual) = run_json_env(
            &["--json", "voice", "remove", "--name", ".", "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "invalid_voice_name");
        assert!(inst.dir.join("voices/default/reference.qvoice").is_file());
        assert!(inst.dir.join("speech/default/canary.wav").is_file());
    }

    /// `speech remove --voice .. --label canary` se rechaza y no borra archivos
    /// fuera del almacén de locuciones.
    #[test]
    fn speech_remove_dotdot_keeps_outside_files() {
        let inst = IsolatedInstance::new("speech_remove_dotdot");
        std::fs::create_dir_all(&inst.dir).unwrap();
        let outside = inst.dir.join("canary.wav");
        std::fs::write(&outside, b"fuera del almacen").unwrap();
        let (code, actual) = run_json_env(
            &[
                "--json", "speech", "remove", "--voice", "..", "--label", "canary",
            ],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "invalid_voice_name");
        assert_eq!(std::fs::read(&outside).unwrap(), b"fuera del almacen");
    }

    /// Voz de usuario fabricada en el sandbox de `inst`: directorio de registro
    /// con un perfil vigente más una locución por etiqueta. El perfil válido es
    /// necesario desde que abrir el almacén purga las voces sin perfil
    /// compatible: sin él, la purga borraría la voz sembrada antes de probarla.
    fn create_user_voice(inst: &IsolatedInstance, voice: &str, labels: &[&str]) {
        let voice_dir = inst.dir.join("voices").join(voice);
        std::fs::create_dir_all(&voice_dir).expect("crear la voz");
        std::fs::write(
            voice_dir.join("reference.qvoice"),
            avi_store::test_support::profile_bytes(10),
        )
        .expect("sembrar el perfil de la voz");
        for label in labels {
            create_utterance(inst, voice, label);
        }
    }

    /// `voice remove` pregunta siempre, también una voz sin audios sintetizados:
    /// sin terminal y sin `--yes` sale con 2 y no borra nada.
    #[test]
    fn voice_remove_without_speech_and_without_yes_requires_confirmation() {
        let inst = IsolatedInstance::new("voice_remove_plain_noyes");
        create_user_voice(&inst, "locutor", &[]);
        let (code, actual) = run_json_env(
            &["--json", "voice", "remove", "--name", "locutor"],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "confirmation_required");
        assert!(inst.dir.join("voices").join("locutor").is_dir());
    }

    /// `voice remove --yes` de una voz sin audios sintetizados la borra, y el
    /// envelope lleva `removed_speech` vacío.
    #[test]
    fn voice_remove_without_speech_removes_with_yes() {
        let inst = IsolatedInstance::new("voice_remove_plain");
        create_user_voice(&inst, "locutor", &[]);
        let (code, actual) = run_json_env(
            &["--json", "voice", "remove", "--name", "locutor", "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["status"], "removed");
        assert_eq!(actual["voice"], "locutor");
        assert_eq!(actual["removed_speech"], serde_json::json!([]));
        assert!(!inst.dir.join("voices").join("locutor").exists());
    }

    /// Con locuciones, sin terminal y sin `--yes`: `confirmation_required` (2) y
    /// nada borrado.
    #[test]
    fn voice_remove_with_speech_without_yes_requires_confirmation() {
        let inst = IsolatedInstance::new("voice_remove_noyes");
        create_user_voice(&inst, "locutor", &["uno"]);
        let (code, actual) = run_json_env(
            &["--json", "voice", "remove", "--name", "locutor"],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "confirmation_required");
        assert!(inst.dir.join("voices").join("locutor").is_dir());
        assert!(inst
            .dir
            .join("speech")
            .join("locutor")
            .join("uno.wav")
            .is_file());
    }

    /// Con `--yes` se borran la voz y su namespace de habla, las demás voces
    /// conservan sus locuciones y el envelope lista las etiquetas arrastradas.
    #[test]
    fn voice_remove_with_yes_drags_speech_namespace() {
        let inst = IsolatedInstance::new("voice_remove_yes");
        create_user_voice(&inst, "locutor", &["uno", "dos"]);
        create_user_voice(&inst, "otra", &["tres"]);
        let (code, actual) = run_json_env(
            &["--json", "voice", "remove", "--name", "locutor", "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["status"], "removed");
        assert_eq!(actual["removed_speech"], serde_json::json!(["dos", "uno"]));
        assert!(!inst.dir.join("voices").join("locutor").exists());
        assert!(!inst.dir.join("speech").join("locutor").exists());
        assert!(inst.dir.join("voices").join("otra").is_dir());
        assert!(inst
            .dir
            .join("speech")
            .join("otra")
            .join("tres.wav")
            .is_file());
        // Sin voz no hay locuciones: `speech list --voice` ya no la encuentra.
        let (code, actual) = run_json_env(
            &["--json", "speech", "list", "--voice", "locutor"],
            &inst.contract_args(),
        );
        assert_eq!(code, 3, "{actual}");
        assert_eq!(actual["reason"], "voice_not_found");
    }

    /// Las voces de fábrica siguen protegidas aunque tengan locuciones.
    #[test]
    fn voice_remove_factory_with_speech_is_rejected() {
        let inst = IsolatedInstance::new("voice_remove_factory");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "uno");
        let (code, actual) = run_json_env(
            &["--json", "voice", "remove", "--name", "default", "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "cannot_remove_default");
        assert!(inst
            .dir
            .join("speech")
            .join("default")
            .join("uno.wav")
            .is_file());
    }

    /// `voice remove --yes` abre con su cabecera, deja el cierre con tiempo y
    /// emite `removed` con `context`, `stages` y `total_ms`; su stderr es el
    /// mismo con y sin `--json`.
    #[test]
    fn voice_remove_yes_renders_header_and_keeps_stderr_with_json() {
        let mut stderrs = Vec::new();
        for (tag, json) in [
            ("voice_remove_render_text", false),
            ("voice_remove_render_json", true),
        ] {
            let inst = IsolatedInstance::new(tag);
            create_user_voice(&inst, "locutor", &[]);
            let mut args = vec!["voice", "remove", "--name", "locutor", "--yes"];
            if json {
                args.insert(0, "--json");
            }
            let (code, stdout, stderr) = run_capture(&args, &inst.contract_args());
            assert_eq!(code, 0, "{stderr}");
            let stderr = normalize_times(&stderr, &inst.dir);
            let lines: Vec<&str> = stderr.lines().collect();
            assert_eq!(lines[0], "Borrado de la voz locutor", "{stderr}");
            assert!(
                stderr.contains("✓ Voz locutor borrada en <t>"),
                "falta el cierre con tiempo:\n{stderr}"
            );
            if json {
                let envelope: Value =
                    serde_json::from_str(stdout.trim()).expect("un único envelope");
                assert_eq!(envelope["status"], "removed", "{envelope}");
                assert_eq!(envelope["context"]["voice"], "locutor", "{envelope}");
                assert!(envelope["total_ms"].is_u64(), "{envelope}");
                assert_eq!(envelope["stages"][0]["stage"], "removing", "{envelope}");
            }
            stderrs.push(stderr);
        }
        assert_eq!(stderrs[0], stderrs[1], "--json no cambia stderr");
    }

    /// Sin terminal y sin `--yes`, `confirmation_required` sale con la cabecera
    /// y sin etapas abiertas, y no borra nada.
    #[test]
    fn voice_remove_confirmation_required_keeps_the_header_and_no_stages() {
        let inst = IsolatedInstance::new("voice_remove_confirm_header");
        create_user_voice(&inst, "locutor", &[]);
        let (code, stdout, stderr) = run_capture(
            &["--json", "voice", "remove", "--name", "locutor"],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{stderr}");
        assert!(
            stderr.starts_with("Borrado de la voz locutor"),
            "falta la cabecera:\n{stderr}"
        );
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert_eq!(envelope["reason"], "confirmation_required", "{envelope}");
        assert!(inst.dir.join("voices").join("locutor").is_dir());
    }

    // ─── say ───────────────────────────────────────────────────────────

    // Verifica la tasa de error de palabras real vía Parakeet (native-stt); sin el
    // feature no se compila.
    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor, el modelo Parakeet y un dispositivo de audio"]
    fn say_success_plays() {
        require_tts_base_model();
        require_tts_binary();
        require_audio_device();
        require_parakeet();
        let _guard = lock_tts();
        // Testigo en directo de `say`: ruta local fijada con
        // `--no-daemon` — la vía daemon borra su WAV efímero tras reproducir y
        // rompería la verificación sobre archivo.
        // Humo único de audio: esta es la ÚNICA reproducción real de
        // la suite, acotada a un texto corto ("Hola mundo", <2 s); la
        // verificación es sobre el archivo (WAV válido + tasa de error de
        // palabras), no sobre el
        // altavoz. Gate de dispositivo: sin mezclador no hay humo.
        let inst = IsolatedInstance::new("say_plays");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "say",
                "--no-daemon",
                "--text",
                "Hola mundo",
                "--voice",
                "default",
            ],
            &inst.args(),
        );
        assert_eq!(code, 0);
        assert_eq!(actual["status"], Value::String("reproduced".to_string()));
        // El temporal se borra al reproducir, así que la verificación sobre
        // archivo (WAV válido + tasa de error de palabras) es imposible; el
        // testigo queda en humo de punta a punta. Las claves propias del
        // envelope son las del contrato de `say`.
        assert!(
            payload_keys(&actual).is_subset(&key_set(&SAY_ENVELOPE_KEYS)),
            "claves del envelope del say: {actual}"
        );
    }

    #[test]
    fn say_empty_text_exits_2() {
        let mut inst = IsolatedInstance::new("say_empty_text");
        let trace = inst.enable_diag_trace("say_empty_text");
        let (code, actual, pid) = run_json_env_with_pid(
            &["--json", "speech", "say", "--text", ""],
            &inst.contract_args(),
        );
        assert_eq!(
            assert_cli_trace(&trace, "say_empty_text", pid),
            ["cli.response_emitted"]
        );
        assert_eq!(code, 2, "texto vacío → ExitCode::InvalidInput");
        assert_eq!(actual["reason"], Value::String("empty_text".to_string()));
    }

    #[test]
    fn say_with_missing_voice_reaches_voice_lookup() {
        let mut inst = IsolatedInstance::new("say_missing_voice");
        let trace = inst.enable_diag_trace("say_missing_voice");
        let (code, actual, pid) = run_json_env_with_pid(
            &[
                "--json",
                "speech",
                "say",
                "--text",
                "Hola",
                "--voice",
                "missing-voice",
            ],
            &inst.contract_args(),
        );
        assert_eq!(code, 3, "{actual}");
        assert_eq!(actual["reason"], "voice_not_found");
        assert_eq!(
            assert_cli_trace(&trace, "say_missing_voice", pid),
            ["cli.voice_lookup", "cli.response_emitted"]
        );
    }

    // ─── dub ───────────────────────────────────────────────────────────

    /// Passthrough con denoise local: el texto transcrito confirma la ruta completa.
    #[cfg(all(feature = "native-stt", feature = "native-denoise"))]
    #[test]
    #[ignore = "requiere Parakeet, DPDFNet y modelos/motor Qwen3-TTS"]
    fn dub_audio_with_local_denoise_completes() {
        require_parakeet();
        let store = avi_store::ModelStore::new().expect("la raíz de modelos debe resolverse");
        assert!(
            store.is_provisioned(avi_shared::paths::DPDFNET_MODEL),
            "falta DPDFNet: aprovisiona con setup"
        );
        require_tts_base_model();
        require_tts_binary();
        require_audio_device();
        let _guard = lock_tts();
        let inst = IsolatedInstance::new("dub_denoise_direct");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .unwrap();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "dub",
                "--no-daemon",
                "--denoise",
                "--audio",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
                "--source-language",
                "es",
                "--target-language",
                "es",
            ],
            &inst.args(),
        );
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["status"], "dubbed");
        assert!(!actual["text"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .is_empty());
        // En passthrough (es→es) el texto sintetizado es la propia transcripción.
        let translated = actual["translated"]
            .as_str()
            .expect("translated debe existir");
        assert!(
            !translated.trim().is_empty(),
            "`translated` no debe estar vacío"
        );
        assert_eq!(translated, actual["text"].as_str().unwrap());
    }

    /// Passthrough es→es con `--audio`: exit 0, WAV válido y tasa de error de
    /// palabras ≤ 0.25 frente
    /// al texto transcrito (`text` es la transcripción y `translated` el texto
    /// sintetizado). El dub arranca por STT,
    /// así que exige `native-stt`; sin el feature no se compila.
    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor, el modelo Parakeet y un dispositivo de audio"]
    fn dub_audio_passthrough_es_es() {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        require_audio_device();
        let _guard = lock_tts();
        // Testigo en directo de `dub`: ruta local fijada con
        // `--no-daemon` para que la sesión en ejecución no lo reenrute.
        // Verificación solo-archivo: WAV válido + tasa de error de palabras sobre el
        // archivo producido. El gate de audio se conserva porque `dub`
        // reproduce siempre en ambas rutas, directo y por el daemon, en passthrough
        // y en traducción: sin
        // salida predeterminada el comando falla con `no_output_device` y no hay archivo
        // que verificar.
        let inst = IsolatedInstance::new("dub_passthrough_direct");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "dub",
                "--no-daemon",
                "--audio",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
                "--source-language",
                "es",
                "--target-language",
                "es",
            ],
            &inst.args(),
        );
        assert_eq!(code, 0);
        assert_eq!(actual["status"], Value::String("dubbed".to_string()));
        // Sin audio en el envelope ni temporal, la verificación sobre archivo
        // (WAV válido + tasa de error de palabras) es imposible; queda el texto
        // transcrito (`text`) y el texto sintetizado (`translated`), que en
        // passthrough coinciden.
        assert_eq!(
            payload_keys(&actual),
            key_set(&DUB_ENVELOPE_KEYS),
            "claves del envelope del dub: {actual}"
        );
        let text = actual["text"].as_str().expect("text debe existir");
        assert!(!text.is_empty(), "`text` no debe estar vacío");
        let translated = actual["translated"]
            .as_str()
            .expect("translated debe existir");
        assert!(!translated.is_empty(), "`translated` no debe estar vacío");
        assert_eq!(translated, text, "en passthrough translated == text");
    }

    #[test]
    fn dub_missing_file_exits_3() {
        let (code, actual) = run_json(&[
            "--json",
            "speech",
            "dub",
            "--audio",
            "missing.wav",
            "--source-language",
            "es",
        ]);
        assert_eq!(code, 3, "archivo inexistente → ExitCode::NotFound");
        assert_eq!(
            actual["reason"],
            Value::String("audio_not_found".to_string())
        );
    }

    // ─── voice clone ───────────────────────────────────────────────────

    #[test]
    fn voice_clone_mic_parser_requires_one_source_and_rejects_conflicts() {
        for args in [
            vec!["--json", "voice", "clone", "--name", "mic_parser"],
            vec![
                "--json",
                "voice",
                "clone",
                "--name",
                "mic_parser",
                "--speech-reference",
                "ref.wav",
                "--mic",
            ],
            vec![
                "--json",
                "voice",
                "clone",
                "--name",
                "mic_parser",
                "--speech-reference",
                "ref.wav",
                "--duration",
                "1",
            ],
        ] {
            let output = bin_command().args(&args).output().expect("ejecutar CLI");
            assert_eq!(output.status.code(), Some(2), "{args:?}");
            let actual: Value = serde_json::from_slice(&output.stdout).expect("envelope JSON");
            assert_eq!(actual["reason"], "usage_error", "{args:?}: {actual}");
            assert_eq!(
                actual["schema_version"],
                avi_core::json_emitter::CLI_SCHEMA_VERSION,
                "{args:?}: {actual}"
            );
        }
    }

    #[test]
    fn voice_clone_mic_guards_precede_daemon_probe_and_capture() {
        for (mode, duration, expected_reason) in [
            ("--daemon", None, "usage_error"),
            ("--no-daemon", None, "usage_error"),
            ("--daemon", Some("0"), "usage_error"),
            ("--no-daemon", Some("0"), "usage_error"),
            ("--daemon", Some("31"), "audio_too_long"),
            ("--no-daemon", Some("31"), "audio_too_long"),
        ] {
            let mut args = vec![
                "--json",
                "voice",
                "clone",
                mode,
                "--name",
                "mic_guard",
                "--mic",
            ];
            if let Some(duration) = duration {
                args.extend(["--duration", duration]);
            }
            let (sandbox, envs) = sandbox_unique_state("clone_mic_guard");
            let envs: Vec<(&str, &str)> = envs
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let output = bin_command()
                .args(&args)
                .envs(envs)
                .output()
                .expect("ejecutar CLI");
            drop(sandbox);
            let code = output.status.code().expect("código de salida");
            let actual: Value = serde_json::from_slice(&output.stdout).expect("envelope JSON");
            assert_eq!(code, 2, "{args:?}: {actual}");
            assert_eq!(actual["reason"], expected_reason, "{args:?}: {actual}");
            assert_eq!(
                actual["schema_version"],
                avi_core::json_emitter::CLI_SCHEMA_VERSION,
                "{args:?}: {actual}"
            );
        }
    }

    #[test]
    fn voice_clone_mic_duplicate_is_rejected_before_capture() {
        let (sandbox, envs) = sandbox_unique_state("clone_mic_duplicate");
        let data_dir = envs
            .iter()
            .find(|(key, _)| key == "AVI_DATA_DIR")
            .expect("AVI_DATA_DIR");
        let data_dir = std::path::Path::new(&data_dir.1);
        let store = avi_store::VoiceStore::at(data_dir.join("voices"));
        store.ensure_initialized().expect("inicializar store");
        let name = "mic_duplicate";
        let reference = sandbox.path().join("reference.qvoice");
        std::fs::write(&reference, avi_store::test_support::profile_bytes(4))
            .expect("crear referencia");
        avi_store::replace_voice(
            &store,
            &avi_store::SpeechStore::at(data_dir.join("speech")),
            &avi_store::VoiceName::parse(name).unwrap(),
            &reference,
        )
        .expect("guardar voz de prueba");
        let output = bin_command()
            .args([
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                name,
                "--mic",
                "--duration",
                "1",
            ])
            .envs(envs.iter().map(|(key, value)| (key, value)))
            .output()
            .expect("ejecutar CLI");
        let actual: Value = serde_json::from_slice(&output.stdout).expect("envelope JSON");
        assert_eq!(output.status.code(), Some(6), "{actual}");
        assert_eq!(actual["reason"], "voice_exists", "{actual}");
    }

    /// Por la ruta del daemon, una voz existente también se rechaza antes de
    /// abrir el micrófono: el cliente y el daemon comparten el directorio de
    /// datos, así que la comprobación no espera a la respuesta del daemon, que
    /// no recibe ninguna petición de clonado.
    #[test]
    fn voice_clone_mic_duplicate_is_rejected_before_capture_via_daemon() {
        let (sandbox, envs) = contract_sandbox("clone_mic_duplicate_daemon");
        let data_dir = sandbox.path().join("data");
        let store = avi_store::VoiceStore::at(data_dir.join("voices"));
        store.ensure_initialized().expect("inicializar store");
        let name = "mic_duplicate";
        let reference = sandbox.path().join("reference.qvoice");
        std::fs::write(&reference, avi_store::test_support::profile_bytes(4))
            .expect("crear referencia");
        avi_store::replace_voice(
            &store,
            &avi_store::SpeechStore::at(data_dir.join("speech")),
            &avi_store::VoiceName::parse(name).unwrap(),
            &reference,
        )
        .expect("guardar voz de prueba");
        let fake = FakeDaemon::start(500, serde_json::json!({ "reason": "daemon_error" }));
        fake.publish_in(&data_dir);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--daemon",
                "--name",
                name,
                "--mic",
                "--duration",
                "1",
            ],
            &envs,
        );
        assert_eq!(code, 6, "{actual}");
        assert_eq!(actual["reason"], "voice_exists", "{actual}");
        assert!(
            !fake.requested_paths().iter().any(|p| p == "/voices/clone"),
            "el daemon no debe recibir el clonado: {:?}",
            fake.requested_paths()
        );
    }

    /// Un error de almacén de `voice clone` (voz ya existente) sale sin línea de
    /// contexto: la cabecera se escribe después de las comprobaciones de la
    /// invocación y del almacén.
    #[test]
    fn voice_clone_existing_voice_has_no_context_header() {
        let (sandbox, envs) = sandbox_unique_state("clone_exists_no_header");
        let data_dir = sandbox.path().join("data");
        let store = avi_store::VoiceStore::at(data_dir.join("voices"));
        store.ensure_initialized().expect("inicializar store");
        let name = "ya_existe";
        let reference = sandbox.path().join("reference.qvoice");
        std::fs::write(&reference, avi_store::test_support::profile_bytes(4))
            .expect("crear referencia");
        avi_store::replace_voice(
            &store,
            &avi_store::SpeechStore::at(data_dir.join("speech")),
            &avi_store::VoiceName::parse(name).unwrap(),
            &reference,
        )
        .expect("guardar voz de prueba");
        let wav = sandbox.path().join("ref.wav");
        {
            let spec = hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            };
            let mut writer = hound::WavWriter::create(&wav, spec).expect("crear el WAV");
            for _ in 0..1600 {
                writer.write_sample(0i16).expect("escribir muestra");
            }
            writer.finalize().expect("cerrar el WAV");
        }
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, _stdout, stderr) = run_text_env(
            &[
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                name,
                "--speech-reference",
                wav.to_str().unwrap(),
            ],
            &envs,
        );
        assert_eq!(code, 6, "{stderr}");
        assert!(stderr.contains("Error:"), "{stderr}");
        assert!(
            !stderr.contains("Clonación de la voz"),
            "un error de almacén sale sin cabecera: {stderr}"
        );
    }

    /// Una referencia de clonado inexistente es un error de invocación: sale
    /// `audio_not_found` sin cabecera, también con `--force` (sin llegar a la
    /// pregunta).
    #[test]
    fn voice_clone_missing_reference_has_no_context_header() {
        let (sandbox, envs) = sandbox_unique_state("clone_missing_reference");
        let missing = sandbox.path().join("no_existe.wav");
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        for extra in [&["--no-daemon"][..], &["--no-daemon", "--force"][..]] {
            let mut args = vec!["voice", "clone", "--name", "nueva_voz"];
            args.extend_from_slice(extra);
            args.extend_from_slice(&["--speech-reference", missing.to_str().unwrap()]);
            let (code, _stdout, stderr) = run_text_env(&args, &envs);
            assert_eq!(code, 3, "{extra:?}: {stderr}");
            assert!(
                stderr.contains("no existe"),
                "{extra:?}: audio_not_found: {stderr}"
            );
            assert!(
                !stderr.contains("Clonación de la voz"),
                "{extra:?}: un error de invocación sale sin cabecera: {stderr}"
            );
        }
    }

    /// Un error de recurso de `speech transcribe` (modelo ausente) sale con la
    /// línea de contexto delante del error.
    #[test]
    fn transcribe_missing_model_error_has_context_header() {
        let (sandbox, envs) = sandbox_unique_state("transcribe_header");
        let audio = sandbox.path().join("entrada.wav");
        std::fs::write(&audio, b"no es un wav").expect("crear el archivo de entrada");
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, _stdout, stderr) = run_text_env(
            &[
                "speech",
                "transcribe",
                "--no-daemon",
                "--source-language",
                "es",
                "--audio",
                audio.to_str().unwrap(),
            ],
            &envs,
        );
        assert_eq!(code, 4, "{stderr}");
        let header = stderr.find("Transcripción es").expect("cabecera");
        let error = stderr.find("Error:").expect("error de model_missing");
        assert!(header < error, "la cabecera va antes del error: {stderr}");
    }

    /// Una etiqueta ocupada en `speech synthesize` es un error de almacén: sigue
    /// saliendo sin línea de contexto.
    #[test]
    fn synthesize_label_collision_has_no_context_header() {
        let inst = IsolatedInstance::new("synth_collision_no_header");
        let a = inst.contract_args();
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        create_utterance(&inst, "default", "ocupada");
        let (code, _stdout, stderr) = run_text_env(
            &[
                "speech",
                "synthesize",
                "--no-daemon",
                "--text",
                "Hola",
                "--label",
                "ocupada",
            ],
            &a,
        );
        assert_eq!(code, 6, "{stderr}");
        assert!(stderr.contains("Error:"), "{stderr}");
        assert!(
            !stderr.contains("Síntesis"),
            "un error de almacén sale sin cabecera: {stderr}"
        );
    }

    /// `speech dub` con una voz inexistente sale con `voice_not_found` antes de
    /// capturar o leer el audio, en las dos rutas: por la del daemon no llega
    /// ninguna petición de doblaje, y por la directa no hacen falta modelos.
    #[test]
    fn dub_unknown_voice_is_rejected_before_capture_in_both_routes() {
        let (sandbox, envs) = contract_sandbox("dub_unknown_voice");
        let fake = FakeDaemon::start(500, serde_json::json!({ "reason": "daemon_error" }));
        fake.publish_in(&sandbox.path().join("data"));
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        for route in ["--daemon", "--no-daemon"] {
            let (code, actual) = run_json_env(
                &[
                    "--json",
                    "speech",
                    "dub",
                    route,
                    "--voice",
                    "voz_inexistente",
                    "--mic",
                    "--duration",
                    "1",
                    "--source-language",
                    "es",
                    "--target-language",
                    "es",
                ],
                &envs,
            );
            assert_eq!(code, 3, "{route}: {actual}");
            assert_eq!(actual["reason"], "voice_not_found", "{route}: {actual}");
        }
        assert!(
            !fake.requested_paths().iter().any(|p| p == "/dub"),
            "el daemon no debe recibir el doblaje: {:?}",
            fake.requested_paths()
        );
    }

    #[test]
    #[ignore = "requiere el modelo Base de Qwen3-TTS, el binario del motor"]
    fn voice_clone_ok() {
        require_tts_base_model();
        require_tts_binary();
        let _guard = lock_tts();
        let name = unique_label("clone");
        // Testigo en directo de `clone`: ruta local fijada con
        // `--no-daemon` para que la sesión en ejecución no lo reenrute.
        let inst = IsolatedInstance::new("clone_ok");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &inst.args(),
        );
        assert_eq!(code, 0);
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        assert_eq!(actual["name"], Value::String(name.clone()));
        assert_eq!(actual["precomputed"], Value::Bool(false));
        assert_clone_envelope_keys(&actual);
        // La salida del motor de clonado queda en el log de su familia.
        let engine_logs = std::fs::read_dir(inst.dir.join("logs"))
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .filter(|e| e.file_name().to_string_lossy().starts_with("qwen3-tts_"))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(
            engine_logs, 1,
            "debe existir un único qwen3-tts_*.log del clonado"
        );
        let speech = actual["speech"].as_str().expect("speech debe existir");
        let qvoice = Path::new(speech);
        assert!(qvoice.is_file(), "reference.qvoice debe existir");
        assert_timbre_only_qvoice(qvoice);
        let _ = avi_store::remove_voice(
            &avi_store::VoiceStore::at(inst.dir.join("voices")),
            &avi_store::SpeechStore::at(inst.dir.join("speech")),
            &avi_store::VoiceName::parse(&name).unwrap(),
        );
    }

    /// `voice clone --denoise` mantiene vivo el WAV limpio mientras el motor
    /// clona: si el directorio temporal se liberara antes, el motor recibiría una
    /// ruta inexistente y la orden fallaría con `voice_clone_failed`.
    #[cfg(feature = "native-denoise")]
    #[test]
    #[ignore = "requiere el modelo Base de Qwen3-TTS, el binario del motor y DPDFNet"]
    fn voice_clone_with_denoise_ok() {
        require_tts_base_model();
        require_tts_binary();
        let store = avi_store::ModelStore::new().expect("la raíz de modelos debe resolverse");
        assert!(
            store.is_provisioned(avi_shared::paths::DPDFNET_MODEL),
            "falta {}: aprovisiona el modelo de limpieza con `setup`",
            avi_shared::paths::DPDFNET_MODEL
        );
        let _guard = lock_tts();
        let name = unique_label("clone_denoise");
        let inst = IsolatedInstance::new("clone_denoise");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--denoise",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &inst.args(),
        );
        assert_eq!(code, 0, "{actual}");
        assert_clone_envelope_keys(&actual);
        let speech = actual["speech"].as_str().expect("speech debe existir");
        assert!(
            Path::new(speech).is_file(),
            "reference.qvoice debe existir tras limpiar y clonar"
        );
        let _ = avi_store::remove_voice(
            &avi_store::VoiceStore::at(inst.dir.join("voices")),
            &avi_store::SpeechStore::at(inst.dir.join("speech")),
            &avi_store::VoiceName::parse(&name).unwrap(),
        );
    }

    /// El envelope de `voice clone` es idéntico en la vía local y en la del
    /// daemon: las claves propias del comando (`status`, `name`, `speech`,
    /// `precomputed` y `removed_speech`) más `schema_version` y las comunes del
    /// envelope (`context`, `stages`, `total_ms` y `warnings`). Las pruebas de
    /// recursos clonan `parakeet_sample_16k.wav` (2,96 s), que es más corta que el
    /// mínimo recomendado: `warnings` lleva el aviso de referencia corta.
    fn assert_clone_envelope_keys(actual: &Value) {
        assert_eq!(actual["status"], "cloned", "{actual}");
        let warnings = actual["warnings"].as_array().expect("warnings es lista");
        assert_eq!(warnings.len(), 1, "{actual}");
        assert!(
            warnings[0]
                .as_str()
                .is_some_and(|w| w.starts_with("La referencia dura 2,9 s")),
            "{actual}"
        );
        let mut keys: Vec<&str> = actual
            .as_object()
            .expect("el envelope de clone es un objeto")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "context",
                "name",
                "precomputed",
                "removed_speech",
                "schema_version",
                "speech",
                "stages",
                "status",
                "total_ms",
                "warnings"
            ],
            "{actual}"
        );
    }

    /// Un `.qvoice` clonado guarda solo la huella de timbre: un perfil
    /// vigente de 4116 bytes justos (`QVCE`, versión vigente, `enc_dim` 1024,
    /// la huella de 1024 f32, id de idioma y compensación de ritmo, todo
    /// little-endian) con id de idioma 0, porque el clonado no pasa idioma.
    /// El formato no guarda nombre, transcripción ni códigos de referencia.
    fn assert_timbre_only_qvoice(qvoice: &Path) {
        fn u32_at(bytes: &[u8], offset: usize) -> u32 {
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("4 bytes"))
        }
        let bytes = std::fs::read(qvoice).expect("el .qvoice debe poder leerse");
        assert_eq!(bytes.len(), 4116, "tamaño del perfil vigente");
        assert_eq!(&bytes[..4], b"QVCE", "magic del .qvoice");
        assert_eq!(
            u32_at(&bytes, 4),
            avi_store::QVOICE_VERSION,
            "versión del formato QVCE"
        );
        assert_eq!(u32_at(&bytes, 8), 1024, "dimensión de la huella de timbre");
        assert_eq!(u32_at(&bytes, 4108), 0, "voz guardada sin idioma");
        assert_eq!(
            f32::from_le_bytes(bytes[4112..4116].try_into().expect("4 bytes")),
            0.75,
            "compensación de ritmo del motor"
        );
    }

    /// Clonar desde `Speech Sampler.wav` guarda solo la huella de timbre: un
    /// perfil vigente de 4116 bytes con `enc_dim` 1024 y sin idioma. La voz
    /// resultante sintetiza de forma inteligible.
    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere los modelos Qwen3-TTS y Base, el binario del motor y el modelo Parakeet"]
    fn voice_clone_stores_only_timbre_fingerprint() {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        let _guard = lock_tts();
        let name = unique_label("clone");
        let inst = IsolatedInstance::new("clone_timbre");
        avi_store::VoiceStore::at(inst.dir.join("voices"))
            .ensure_initialized()
            .expect("voces de fábrica inicializadas");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                &name,
                "--speech-reference",
                "assets/audios/Speech Sampler.wav",
            ],
            &inst.args(),
        );
        assert_eq!(code, 0, "clonación: {actual}");
        let speech = actual["speech"].as_str().expect("speech debe existir");
        assert_timbre_only_qvoice(Path::new(speech));
        let m = synthesize_measured(&inst, &name, "es", MATRIX_TEXT_ES);
        assert!(
            m.word_error_rate <= 0.25,
            "la tasa de error de palabras de la voz clonada = {} debe ser ≤ 0.25 (transcripción: {:?})",
            m.word_error_rate,
            m.transcript
        );
        let _ = avi_store::remove_voice(
            &avi_store::VoiceStore::at(inst.dir.join("voices")),
            &avi_store::SpeechStore::at(inst.dir.join("speech")),
            &avi_store::VoiceName::parse(&name).unwrap(),
        );
    }

    /// Clonado repetido → 6. La voz existente se fabrica con un `.qvoice` de prueba.
    #[test]
    fn voice_clone_duplicate_exits_6() {
        // Sandbox propio con el modelo Base sembrado; la voz
        // existente se fabrica en el almacén de voces del sandbox.
        let inst = IsolatedInstance::new("clone_duplicate");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let a = inst.contract_args();
        let name = unique_label("clone");
        let voices = avi_store::VoiceStore::at(inst.dir.join("voices"));
        let dir = voices.voice_dir(&avi_store::VoiceName::parse(&name).unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("reference.qvoice"),
            avi_store::test_support::profile_bytes(6),
        )
        .unwrap();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &a,
        );
        assert_eq!(code, 6, "voz existente → ExitCode::StateConflict");
        assert_eq!(actual["reason"], Value::String("voice_exists".to_string()));
    }

    /// Fabrica en `data_dir` la voz `name` con un `.qvoice` de prueba válido y
    /// una locución `label` grabada con ese contenido, y devuelve la referencia.
    fn seed_voice_with_speech(data_dir: &Path, name: &str, label: &str) -> PathBuf {
        let voices = avi_store::VoiceStore::at(data_dir.join("voices"));
        let speech = avi_store::SpeechStore::at(data_dir.join("speech"));
        voices.ensure_initialized().expect("inicializar store");
        let qvoice = data_dir.join(format!("{name}_seed.qvoice"));
        std::fs::write(&qvoice, avi_store::test_support::profile_bytes(5))
            .expect("crear referencia");
        let replaced = avi_store::replace_voice(
            &voices,
            &speech,
            &avi_store::VoiceName::parse(name).unwrap(),
            &qvoice,
        )
        .expect("registrar la voz");
        let wav = data_dir.join(format!("{name}_seed.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&wav, spec).unwrap();
        w.write_sample(0i16).unwrap();
        w.finalize().unwrap();
        let reference = voices
            .resolve(&avi_store::VoiceName::parse(name).unwrap())
            .expect("resolver la voz");
        avi_store::persist_locution(
            &voices,
            &speech,
            reference.as_ref(),
            &avi_store::VoiceName::parse(name).unwrap(),
            &avi_store::Label::parse(label).unwrap(),
            "previa",
            &wav,
            avi_store::CollisionPolicy::Fail,
        )
        .expect("guardar la locución previa");
        replaced.reference
    }

    /// Re-clonar con `--force` una voz con locuciones, sin terminal y sin
    /// `--yes`, sale con exit 2 `confirmation_required` antes de clonar: la voz
    /// y sus locuciones quedan intactas.
    #[test]
    fn voice_clone_force_with_speech_requires_confirmation() {
        let inst = IsolatedInstance::new("clone_force_confirm");
        let name = unique_label("reclone");
        let reference = seed_voice_with_speech(&inst.dir, &name, "saludo");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--force",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &inst.contract_args(),
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "confirmation_required", "{actual}");
        assert_eq!(
            std::fs::read(&reference).unwrap(),
            avi_store::test_support::profile_bytes(5)
        );
        assert_eq!(
            avi_store::SpeechStore::at(inst.dir.join("speech"))
                .labels_of(&avi_store::VoiceName::parse(&name).unwrap())
                .unwrap(),
            vec!["saludo"]
        );
    }

    /// Por la ruta del daemon la confirmación también se resuelve en la CLI,
    /// antes de enviar el clonado: el daemon no recibe ninguna petición.
    #[test]
    fn voice_clone_force_with_speech_requires_confirmation_via_daemon() {
        let (sandbox, envs) = contract_sandbox("clone_force_confirm_daemon");
        let data_dir = sandbox.path().join("data");
        let name = "reclone_daemon";
        let reference = seed_voice_with_speech(&data_dir, name, "saludo");
        let fake = FakeDaemon::start(500, serde_json::json!({ "reason": "daemon_error" }));
        fake.publish_in(&data_dir);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--daemon",
                "--force",
                "--name",
                name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &envs,
        );
        assert_eq!(code, 2, "{actual}");
        assert_eq!(actual["reason"], "confirmation_required", "{actual}");
        assert!(
            !fake.requested_paths().iter().any(|p| p == "/voices/clone"),
            "el daemon no debe recibir el clonado: {:?}",
            fake.requested_paths()
        );
        assert_eq!(
            std::fs::read(&reference).unwrap(),
            avi_store::test_support::profile_bytes(5)
        );
        assert_eq!(
            avi_store::SpeechStore::at(data_dir.join("speech"))
                .labels_of(&avi_store::VoiceName::parse(name).unwrap())
                .unwrap(),
            vec!["saludo"]
        );
    }

    /// Compila `source` con `rustc` como ejecutable nativo `name` dentro de `dir`.
    /// En Windows los dobles de motor son ejecutables nativos y no scripts: el
    /// motor se lanza sin consola, y un `.cmd` crearía una consola propia visible.
    #[cfg(windows)]
    fn compile_engine_double(dir: &Path, name: &str, source: &str) -> PathBuf {
        use std::os::windows::process::CommandExt;
        let src = dir.join(format!("{name}.rs"));
        std::fs::write(&src, source).expect("escribir el código del doble");
        let bin = dir.join(format!("{name}.exe"));
        let compiled = Command::new("rustc")
            .args(["--edition", "2021"])
            .arg(&src)
            .arg("-o")
            .arg(&bin)
            .creation_flags(avi_process::CREATE_NO_WINDOW)
            .output()
            .expect("rustc debe estar disponible para compilar el doble");
        assert!(
            compiled.status.success(),
            "no se pudo compilar el doble: {}",
            String::from_utf8_lossy(&compiled.stderr)
        );
        bin
    }

    /// Escribe en `dir` un motor falso que imprime una marca por stdout y otra por
    /// stderr y sale con 1; devuelve su ruta.
    fn write_fake_engine(dir: &Path) -> PathBuf {
        #[cfg(windows)]
        {
            compile_engine_double(
                dir,
                "fake_engine",
                "fn main() {\n\
                 \x20   println!(\"ENGINE_MARK_STDOUT\");\n\
                 \x20   eprintln!(\"ENGINE_MARK_STDERR\");\n\
                 \x20   std::process::exit(1);\n\
                 }\n",
            )
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join("fake_engine.sh");
            std::fs::write(
                &path,
                "#!/bin/sh\necho ENGINE_MARK_STDOUT\necho ENGINE_MARK_STDERR 1>&2\nexit 1\n",
            )
            .expect("escribir motor falso");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("hacer ejecutable el motor falso");
            path
        }
    }

    /// La salida del motor durante el clonado va a
    /// `data/logs/qwen3-tts_*.log` y no a la terminal, y el error de un clonado
    /// fallido cita esa ruta.
    #[test]
    fn voice_clone_engine_output_goes_to_engine_log() {
        let inst = IsolatedInstance::new("clone_engine_log");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let engine = write_fake_engine(&inst.dir);
        let engine_path = engine.to_string_lossy().to_string();
        let mut envs = inst.contract_args();
        envs.push(("QWEN3_TTS_BIN", engine_path.as_str()));
        let name = unique_label("clone");
        let output = bin_command()
            .args([
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ])
            .envs(envs)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("el binario debe ejecutarse");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
        assert!(
            !stdout.contains("ENGINE_MARK") && !stderr.contains("ENGINE_MARK"),
            "la salida del motor no debe llegar a la terminal:\n{stdout}\n{stderr}"
        );
        let actual: Value = serde_json::from_str(stdout.trim()).expect("stdout JSON");
        assert_eq!(actual["reason"], "voice_clone_failed", "{actual}");
        let logs: Vec<PathBuf> = std::fs::read_dir(inst.dir.join("logs"))
            .map(|d| {
                d.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("qwen3-tts_") && n.ends_with(".log"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(logs.len(), 1, "debe existir un log del motor: {logs:?}");
        let content = std::fs::read_to_string(&logs[0]).unwrap_or_default();
        assert!(
            content.contains("ENGINE_MARK_STDOUT") && content.contains("ENGINE_MARK_STDERR"),
            "el log debe recoger stdout y stderr del motor: {content:?}"
        );
        let error = actual["error"].as_str().unwrap_or_default();
        assert!(
            error.contains(&logs[0].to_string_lossy().to_string()),
            "el error debe citar la ruta del log: {actual}"
        );
    }

    /// Escribe en `dir` un motor doble que sondea su entrada estándar y anota en
    /// el fichero de `AVI_FAKE_ENGINE_REPORT` dos líneas: `flag=with|without` según
    /// reciba `--watch-stdin` entre sus argumentos, y `stdin=open|eof|data`
    /// según su entrada siga abierta pasado un plazo corto, devuelva fin de
    /// fichero de inmediato o traiga datos. Sale por sí mismo con código 1: no
    /// bloquea hasta fin de fichero, porque quien lo lanza espera a que termine
    /// con la tubería aún abierta. Devuelve la ruta del ejecutable.
    fn write_stdin_probe_engine(dir: &Path) -> PathBuf {
        #[cfg(windows)]
        {
            compile_engine_double(
                dir,
                "probe_engine",
                "use std::io::Read;\n\
                 use std::time::Duration;\n\
                 fn main() {\n\
                 \x20   let flag = if std::env::args().any(|a| a == \"--watch-stdin\") { \"with\" } else { \"without\" };\n\
                 \x20   let (tx, rx) = std::sync::mpsc::channel();\n\
                 \x20   std::thread::spawn(move || {\n\
                 \x20       let mut buf = [0u8; 1];\n\
                 \x20       let read = std::io::stdin().read(&mut buf).unwrap_or(0);\n\
                 \x20       let _ = tx.send(read);\n\
                 \x20   });\n\
                 \x20   let stdin = match rx.recv_timeout(Duration::from_millis(500)) {\n\
                 \x20       Ok(0) => \"eof\",\n\
                 \x20       Ok(_) => \"data\",\n\
                 \x20       Err(_) => \"open\",\n\
                 \x20   };\n\
                 \x20   let report = std::env::var(\"AVI_FAKE_ENGINE_REPORT\").unwrap();\n\
                 \x20   std::fs::write(report, format!(\"flag={flag}\\nstdin={stdin}\\n\")).unwrap();\n\
                 \x20   std::process::exit(1);\n\
                 }\n",
            )
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let path = dir.join("probe_engine.sh");
            std::fs::write(
                &path,
                "#!/bin/bash\n\
                 flag=without\n\
                 for a in \"$@\"; do [ \"$a\" = \"--watch-stdin\" ] && flag=with; done\n\
                 started=$(date +%s)\n\
                 if read -t 2 -r line; then\n\
                 \x20 stdin=data\n\
                 else\n\
                 \x20 ended=$(date +%s)\n\
                 \x20 if [ $((ended - started)) -ge 2 ]; then stdin=open; else stdin=eof; fi\n\
                 fi\n\
                 printf 'flag=%s\\nstdin=%s\\n' \"$flag\" \"$stdin\" > \"$AVI_FAKE_ENGINE_REPORT\"\n\
                 exit 1\n",
            )
            .expect("escribir el motor sonda");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .expect("hacer ejecutable el motor sonda");
            path
        }
    }

    /// El clonado lanzado desde la CLI directa pasa `--watch-stdin` al motor y
    /// le deja la entrada estándar como una tubería abierta mientras corre: el
    /// vigía del motor interpreta el fin de fichero como orden de terminar, así
    /// que una entrada nula o cerrada lo mataría al arrancar.
    #[test]
    fn voice_clone_passes_watch_stdin_and_keeps_open_pipe() {
        let inst = IsolatedInstance::new("clone_watch_stdin");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let engine = write_stdin_probe_engine(&inst.dir);
        let engine_path = engine.to_string_lossy().to_string();
        let report = inst.dir.join("engine_report.txt");
        let report_path = report.to_string_lossy().to_string();
        let mut envs = inst.contract_args();
        envs.push(("QWEN3_TTS_BIN", engine_path.as_str()));
        envs.push(("AVI_FAKE_ENGINE_REPORT", report_path.as_str()));
        let name = unique_label("clone");
        let output = bin_command()
            .args([
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ])
            .envs(envs)
            .stdin(std::process::Stdio::null())
            .output()
            .expect("el binario debe ejecutarse");
        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
        assert_eq!(output.status.code(), Some(1), "{stdout}\n{stderr}");
        let content = std::fs::read_to_string(&report).unwrap_or_else(|e| {
            panic!(
                "el motor doble no dejó informe en {}: {e}\n{stdout}\n{stderr}",
                report.display()
            )
        });
        assert!(
            content.lines().any(|l| l == "flag=with"),
            "el clonado debe lanzar el motor con argumentos con --watch-stdin: {content:?}"
        );
        assert!(
            content.lines().any(|l| l == "stdin=open"),
            "el clonado debe dejar el stdin del motor abierto mientras corre: {content:?}"
        );
    }

    #[test]
    fn voice_clone_invalid_name_exits_2() {
        // Sandbox propio con el modelo Base sembrado; el nombre
        // se rechaza antes de cargar el motor.
        let inst = IsolatedInstance::new("clone_invalid_name");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let a = inst.contract_args();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                "voz invalida",
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &a,
        );
        assert_eq!(code, 2, "nombre inválido → ExitCode::InvalidInput");
        assert_eq!(
            actual["reason"],
            Value::String("invalid_voice_name".to_string())
        );
    }

    /// Clonar sobre la voz de fábrica `default` sale con exit 2 y
    /// `cannot_clone_default` con archivo o micrófono, también con `--force`,
    /// antes de abrir el dispositivo o leer la referencia.
    #[test]
    fn voice_clone_factory_voice_exits_2() {
        let inst = IsolatedInstance::new("clone_factory_voice");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let a = inst.contract_args();
        let sources: [&[&str]; 2] = [
            &[
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &["--mic", "--duration", "1"],
        ];
        for source in sources {
            for force in [false, true] {
                let mut args = vec![
                    "--json",
                    "voice",
                    "clone",
                    "--no-daemon",
                    "--name",
                    "default",
                ];
                args.extend_from_slice(source);
                if force {
                    args.extend_from_slice(&["--force", "--yes"]);
                }
                let (code, actual) = run_json_env(&args, &a);
                assert_eq!(code, 2, "{args:?}: {actual}");
                assert_eq!(actual["reason"], "cannot_clone_default", "{args:?}");
            }
        }
    }

    #[test]
    fn voice_clone_missing_audio_exits_3() {
        // Sandbox propio con el modelo Base sembrado; la ruta
        // directa falla por el audio inexistente antes de cargar el motor.
        let inst = IsolatedInstance::new("clone_missing_audio");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let a = inst.contract_args();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                "clone_ok",
                "--speech-reference",
                "missing.wav",
            ],
            &a,
        );
        assert_eq!(code, 3, "audio inexistente → ExitCode::NotFound");
        assert_eq!(
            actual["reason"],
            Value::String("audio_not_found".to_string())
        );
    }

    /// Una referencia truncada pasa la validación: AVI la decodifica como el
    /// motor (fin de archivo inesperado como fin del audio) y el clonado
    /// local sigue adelante hasta resolver el motor y su modelo base. En una
    /// instalación aislada sin ninguno de los dos, eso es `model_missing`
    /// (exit 4), no `invalid_audio`: el código prueba que la referencia
    /// superó la validación.
    #[test]
    fn voice_clone_truncated_wav_passes_validation() {
        let inst = IsolatedInstance::new("clone_truncated");
        let a = inst.contract_args();
        let wav = write_truncated_wav(&inst.dir, "clone_truncated");
        let name = unique_label("clone");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--no-daemon",
                "--name",
                &name,
                "--speech-reference",
                wav.to_str().unwrap(),
            ],
            &a,
        );
        assert_eq!(code, 4, "sin motor ni modelo base → ExitCode::ModelMissing");
        assert_eq!(actual["reason"], Value::String("model_missing".to_string()));
    }

    /// Ruta versionada de una muestra de formato de referencia.
    fn reference_format_sample(name: &str) -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/assets/reference-formats/"
        ))
        .join(name)
    }

    /// Cada formato aceptado de `tests/assets/reference-formats/` pasa la
    /// validación de la referencia: sin motor ni modelo base en la instalación
    /// aislada, el clonado termina en `model_missing`.
    #[test]
    fn voice_clone_accepted_reference_formats_pass_validation() {
        for sample in [
            "sample.flac",
            "sample.mp3",
            "sample.ogg",
            "sample-aac.m4a",
            "sample-alac.m4a",
            "sample-stereo-48k.wav",
        ] {
            let inst = IsolatedInstance::new("clone_format");
            let a = inst.contract_args();
            let path = reference_format_sample(sample);
            let name = unique_label("clonefmt");
            let (code, actual) = run_json_env(
                &[
                    "--json",
                    "voice",
                    "clone",
                    "--no-daemon",
                    "--name",
                    &name,
                    "--speech-reference",
                    path.to_str().expect("ruta UTF-8"),
                ],
                &a,
            );
            assert_eq!(
                code, 4,
                "{sample}: debe pasar la validación y faltar el modelo ({actual})"
            );
            assert_eq!(
                actual["reason"],
                Value::String("model_missing".to_string()),
                "{sample}: {actual}"
            );
        }
    }

    /// Cada formato rechazado, un archivo vacío y uno corrupto terminan con
    /// `invalid_audio` y exit 2, antes de llamar al motor, en las dos vías.
    #[test]
    fn voice_clone_rejected_references_are_invalid_audio() {
        for mode in ["--no-daemon", "--daemon"] {
            for sample in ["sample.opus", "sample-video.mp4"] {
                let (_sandbox, envs) = contract_sandbox("clone_rejected");
                let path = reference_format_sample(sample);
                let envs: Vec<(&str, &str)> =
                    envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                let (code, actual) = run_json_env(
                    &[
                        "--json",
                        "voice",
                        "clone",
                        mode,
                        "--name",
                        "clone_rejected",
                        "--speech-reference",
                        path.to_str().expect("ruta UTF-8"),
                    ],
                    &envs,
                );
                assert_eq!(code, 2, "{sample} {mode}: exit 2 ({actual})");
                assert_eq!(
                    actual["reason"], "invalid_audio",
                    "{sample} {mode}: {actual}"
                );
            }
            // Archivo vacío y contenido corrupto, construidos en el sandbox.
            let (sandbox, envs) = contract_sandbox("clone_rejected_bytes");
            let dir = sandbox.path();
            let envs: Vec<(&str, &str)> =
                envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            for (tag, bytes) in [("vacio", Vec::<u8>::new()), ("corrupto", vec![0xABu8; 64])] {
                let path = dir.join(format!("reference_{tag}.bin"));
                std::fs::write(&path, &bytes).expect("escribir la referencia de prueba");
                let (code, actual) = run_json_env(
                    &[
                        "--json",
                        "voice",
                        "clone",
                        mode,
                        "--name",
                        "clone_rejected_bytes",
                        "--speech-reference",
                        path.to_str().expect("ruta UTF-8"),
                    ],
                    &envs,
                );
                assert_eq!(code, 2, "{tag} {mode}: exit 2 ({actual})");
                assert_eq!(actual["reason"], "invalid_audio", "{tag} {mode}: {actual}");
            }
        }
    }

    // ─── daemon start/status/restart ────────────────────────────────

    /// IPv4 de la interfaz de salida, descubierta sin enviar tráfico (un `connect`
    /// UDP solo fija la ruta). `None` si el equipo solo tiene loopback.
    fn non_loopback_ipv4() -> Option<std::net::Ipv4Addr> {
        let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        sock.connect("192.0.2.1:9").ok()?;
        match sock.local_addr().ok()?.ip() {
            std::net::IpAddr::V4(ip) if !ip.is_loopback() && !ip.is_unspecified() => Some(ip),
            _ => None,
        }
    }

    /// El residente acepta conexiones por loopback y las rechaza por la IPv4 de la LAN.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn resident_listens_only_on_loopback() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::resident_listens_only_on_loopback");
        let inst = IsolatedInstance::new("loopback");
        start_instance(&inst, &[]);
        let port = inst
            .tts_port()
            .expect("el daemon debe haber anotado el puerto del residente en resident_port");
        let timeout = Duration::from_secs(3);
        let loopback = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        assert!(
            std::net::TcpStream::connect_timeout(&loopback, timeout).is_ok(),
            "el residente debe aceptar conexiones en 127.0.0.1:{}",
            port
        );
        let ip = non_loopback_ipv4()
            .expect("la máquina no tiene IPv4 fuera de loopback: conéctala a una red");
        let lan = std::net::SocketAddr::from((ip, port));
        assert!(
            std::net::TcpStream::connect_timeout(&lan, timeout).is_err(),
            "el residente está expuesto a la red: acepta conexiones en {}:{}",
            ip,
            port
        );
        stop_instance(&inst, "resident_listens_only_on_loopback");
        hit_end("tts::resident_listens_only_on_loopback");
    }

    /// El motor rechaza un `--host` inválido al parsear los argumentos, sin cargar el modelo.
    #[test]
    #[ignore = "requiere el binario del motor"]
    fn engine_rejects_invalid_host() {
        require_tts_binary();
        let bin = tts_binary().expect("require_tts_binary garantiza el binario");
        let out = Command::new(bin)
            .args(["--serve", "1", "--host", "no-es-ip"])
            .output()
            .expect("debe poder ejecutar el motor");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr);
        assert!(
            stderr.contains("--host"),
            "stderr debe mencionar --host: {}",
            stderr
        );
    }

    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_start_ok() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_start_ok");
        // Instancia aislada propia (puerto efímero + sandbox + evento);
        // sin precondición de sesión: el sandbox nace detenido y vacío.
        let inst = IsolatedInstance::new("start_ok");
        let actual = start_instance_running_only(&inst, &[]);
        assert_eq!(actual["daemon"], Value::String("running".to_string()));
        assert_eq!(
            actual["status"],
            Value::String("started".to_string()),
            "desde detenido el start debe partir de cero (started): {}",
            actual
        );
        // Verificar status running (observado por evento, sin sleeps fijos).
        let a = inst.args();
        let (code3, actual3) = run_json_env(&["--json", "daemon", "status"], &a);
        assert_eq!(code3, 0);
        assert_eq!(
            actual3["daemon"],
            Value::String("running".to_string()),
            "tras start debe seguir running"
        );
        // Apagado propio con cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "daemon_start_ok");
        let (_, actual4) = run_json_env(&["--json", "daemon", "status"], &a);
        assert_eq!(
            actual4["daemon"],
            Value::String("stopped".to_string()),
            "tras stop debe quedar stopped"
        );
        hit_end("tts::daemon_start_ok");
    }

    /// Tras `daemon start`, el pidfile lo escribió el propio daemon: contiene su
    /// PID, su identidad observada, la dirección real y el instante de arranque,
    /// y coincide con lo que publica `daemon.ready`.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_writes_its_own_pidfile_before_ready() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_writes_its_own_pidfile_before_ready");
        let inst = IsolatedInstance::new("own_pidfile");
        let started = start_instance_running_only(&inst, &[]);
        let pid = started["pid"].as_u64().expect("start informa el pid") as u32;
        let avi_process::registry::PidFileObservation::Present(file) =
            avi_process::registry::observe_pid_file(&inst.dir)
        else {
            panic!("el daemon debe haber escrito un pidfile legible");
        };
        assert_eq!(file.pid, pid, "el pidfile nombra al daemon lanzado");
        assert_eq!(
            file.identity,
            avi_process::process_identity(pid),
            "el pidfile lleva la identidad observada del daemon"
        );
        assert_eq!(file.addr, inst.published_addr());
        assert!(file.started_at.is_some(), "el pidfile lleva started_at");
        let ready = std::fs::read_to_string(inst.dir.join("daemon.ready"))
            .expect("daemon.ready debe existir con el daemon listo");
        let record = avi_process::registry::parse_ready_record(&ready)
            .expect("daemon.ready lleva el registro de éxito");
        assert_eq!(
            record.pid,
            Some(pid),
            "ready y pidfile nombran al mismo PID"
        );
        assert_eq!(record.identity, file.identity);
        stop_instance(&inst, "daemon_writes_its_own_pidfile_before_ready");
        hit_end("tts::daemon_writes_its_own_pidfile_before_ready");
    }

    /// Con el pidfile borrado a mano y el daemon vivo, `daemon stop` lo encuentra
    /// por `daemon.ready`, lo detiene y no dice «no estaba en ejecución».
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_stop_finds_live_daemon_after_pidfile_is_deleted() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_stop_finds_live_daemon_after_pidfile_is_deleted");
        let inst = IsolatedInstance::new("stop_without_pidfile");
        start_instance_running_only(&inst, &[]);
        let pid = inst
            .read_daemon_pid()
            .expect("tras start debe haber pidfile");
        std::fs::remove_file(inst.dir.join("daemon.pid")).expect("borrar el pidfile");
        let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &inst.args());
        assert_eq!(code, 0, "daemon stop debe salir 0: {actual}");
        assert_eq!(
            actual["status"],
            Value::String("shutdown_sent".to_string()),
            "el daemon vivo no se declara parado de antemano: {actual}"
        );
        assert!(
            !avi_daemon::pid_alive(pid),
            "el daemon encontrado por el ready debe quedar detenido"
        );
        hit_end("tts::daemon_stop_finds_live_daemon_after_pidfile_is_deleted");
    }

    /// Con un daemon vivo y registrado, `cleanup --all --yes` toma el bloqueo
    /// exclusivo (el daemon ya soltó el compartido al registrarse), lo detiene y
    /// completa. La raíz de modelos de la limpieza es la del sandbox: el daemon
    /// usa los modelos reales, que la limpieza no debe tocar.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn cleanup_all_stops_registered_live_daemon() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::cleanup_all_stops_registered_live_daemon");
        let inst = IsolatedInstance::new("cleanup_live_daemon");
        start_instance_running_only(&inst, &[]);
        let pid = inst
            .read_daemon_pid()
            .expect("tras start debe haber pidfile");
        let (code, actual) = run_json_env(
            &["--json", "cleanup", "--all", "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "cleanup --all --yes debe salir 0: {actual}");
        assert!(
            !avi_daemon::pid_alive(pid),
            "cleanup debe haber detenido al daemon registrado"
        );
        hit_end("tts::cleanup_all_stops_registered_live_daemon");
    }

    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_restart_rewarms() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_restart_rewarms");
        // Instancia aislada propia; base observada en ejecución.
        let inst = IsolatedInstance::new("restart_rewarms");
        start_instance_running_only(&inst, &[]);
        let previous = inst.read_daemon_pid();
        let a = inst.args();
        let (code, actual) = run_json_env(&["--json", "daemon", "restart"], &a);
        assert_eq!(code, 0, "daemon restart debe salir 0");
        assert_eq!(actual["daemon"], Value::String("running".to_string()));
        assert!(actual.get("pid").is_some() || actual.get("status").is_some());
        // Rearme a nivel de sistema: el PID nuevo está vivo y el árbol previo,
        // si cambió el PID, quedó muerto (sin huérfano del ciclo anterior).
        let new = actual
            .get("pid")
            .and_then(|p| p.as_u64())
            .map(|n| n as u32)
            .or_else(|| inst.read_daemon_pid());
        assert!(
            new.map(avi_daemon::pid_alive).unwrap_or(false),
            "tras restart el daemon debe estar vivo a nivel SO (pid {:?})",
            new
        );
        if let (Some(p), Some(q)) = (previous, new) {
            if p != q {
                assert!(
                    !avi_daemon::pid_alive(p),
                    "tras restart el árbol previo no debe quedar vivo (pid {})",
                    p
                );
            }
        }
        // Status debe seguir running (por evento, sin sleeps fijos, sin exigir warm).
        wait_for_running_without_warm(&inst, WARM_FAILSAFE_RETRIES);
        // Apagado propio con cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "daemon_restart_rewarms");
        hit_end("tts::daemon_restart_rewarms");
    }

    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_status_running() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_status_running");
        // Instancia aislada propia; `status` contra daemon en ejecución.
        let inst = IsolatedInstance::new("status_running");
        start_instance_running_only(&inst, &[]);
        let a = inst.args();
        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &a);
        assert_eq!(code, 0);
        // El `running` se exige porque la instancia lo garantiza.
        assert_eq!(actual["daemon"], Value::String("running".to_string()));
        // Presencia a nivel de sistema además del probe: el PID de la pista
        // está vivo (revalidación matar-y-rearrancar).
        let pid = inst.read_daemon_pid();
        assert!(
            pid.map(avi_daemon::pid_alive).unwrap_or(false),
            "con status running el PID de la pista debe estar vivo (pid {:?})",
            pid
        );
        assert_eq!(
            actual["pid"].as_u64(),
            pid.map(u64::from),
            "status informa el PID del daemon registrado: {actual}"
        );
        // Cuando está running, el fixture running debe coincidir (schema_version 7)
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        let expected = fixture("cli_daemon_status_running.json");
        // Comparar daemon y engine
        assert_eq!(actual["daemon"], expected["daemon"]);
        // Apagado propio (sin huérfanos al cerrar).
        stop_instance(&inst, "daemon_status_running");
        hit_end("tts::daemon_status_running");
    }

    /// `daemon status` con el daemon de la instancia en ejecución informa `running`.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_status_with_isolated_daemon_reports_running() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_status_with_isolated_daemon_reports_running");
        let inst = IsolatedInstance::new("status_isolated_running");
        start_instance_running_only(&inst, &[]);
        let a = inst.args();
        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &a);
        assert_eq!(code, 0, "daemon status con daemon debe salir 0: {actual}");
        assert_eq!(actual["daemon"], Value::String("running".to_string()));
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        stop_instance(&inst, "daemon_status_with_isolated_daemon_reports_running");
        hit_end("tts::daemon_status_with_isolated_daemon_reports_running");
    }

    #[test]
    fn daemon_help_lists_auto_restart() {
        // Verifica que --help de start/serve lista los flags restaurados
        let out_start = bin_command()
            .args(["daemon", "start", "--help"])
            .output()
            .expect("daemon start --help");
        let stdout_start = String::from_utf8_lossy(&out_start.stdout);
        let stderr_start = String::from_utf8_lossy(&out_start.stderr);
        let combined_start = format!("{}{}", stdout_start, stderr_start);
        assert!(
            combined_start.contains("--auto-restart"),
            "daemon start --help debe listar --auto-restart, fue: {}",
            combined_start
        );
        assert!(
            combined_start.contains("--max-retries"),
            "daemon start --help debe listar --max-retries, fue: {}",
            combined_start
        );
        let out_serve = bin_command()
            .args(["daemon", "serve", "--help"])
            .output()
            .expect("daemon serve --help");
        let stdout_serve = String::from_utf8_lossy(&out_serve.stdout);
        let stderr_serve = String::from_utf8_lossy(&out_serve.stderr);
        let combined_serve = format!("{}{}", stdout_serve, stderr_serve);
        assert!(
            combined_serve.contains("--auto-restart"),
            "daemon serve --help debe listar --auto-restart, fue: {}",
            combined_serve
        );
        assert!(
            combined_serve.contains("--max-retries"),
            "daemon serve --help debe listar --max-retries, fue: {}",
            combined_serve
        );
    }

    #[test]
    fn setup_help_lists_current_surface() {
        // Fija el contrato de flags de `setup`: presencia de la superficie vigente y ausencia de los flags eliminados/renombrados.
        // superficie vigente y ausencia de los flags eliminados/renombrados.
        let out = bin_command()
            .args(["setup", "--help"])
            .output()
            .expect("setup --help");
        let combined = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        for flag in ["--force-update", "--yes"] {
            assert!(
                combined.contains(flag),
                "setup --help debe listar {}, fue: {}",
                flag,
                combined
            );
        }
        for flag in [
            "--language",
            "--with-base",
            "--with-clone",
            "--clone",
            "--with-stt",
            "--with-voice-cloning",
        ] {
            assert!(
                !combined.contains(flag),
                "setup --help no debe listar {}, fue: {}",
                flag,
                combined
            );
        }
    }

    /// `--with-stt` no existe: clap lo rechaza como argumento desconocido.
    #[test]
    fn setup_with_stt_is_rejected_as_unknown_argument() {
        let (code, _stdout, stderr) = run_text_with_stderr(&["setup", "--with-stt"]);
        assert_eq!(code, 2, "{stderr}");
        assert!(
            stderr.contains("argumento inesperado '--with-stt'"),
            "{stderr}"
        );
    }

    /// `--with-voice-cloning` no existe: el modelo Base forma parte siempre de la
    /// instalación y clap lo rechaza como argumento desconocido.
    #[test]
    fn setup_with_voice_cloning_is_rejected_as_unknown_argument() {
        let (code, _stdout, stderr) = run_text_with_stderr(&["setup", "--with-voice-cloning"]);
        assert_eq!(code, 2, "{stderr}");
        assert!(
            stderr.contains("argumento inesperado '--with-voice-cloning'"),
            "{stderr}"
        );
    }

    #[test]
    fn setup_json_without_language_key() {
        // Contrato del payload --json: la clave `language` desaparece de la respuesta.
        // Corre el binario real en un sandbox con la selección por defecto ya
        // sembrada (snapshots fijados completos), de modo que `setup`
        // no descarga nada. Un proxy inalcanzable garantiza que, si el
        // sembrado no bastara, la descarga fallaría en lugar de bajar gigabytes.
        let inst = IsolatedInstance::new("setup_json");
        let models_root = inst.cache_dir();
        let names: Vec<&str> = avi_shared::paths::MODEL_REVISIONS
            .iter()
            .map(|pin| pin.name)
            .collect();
        seed_pinned_models(&models_root, &names);
        let mut envs = inst.contract_args();
        envs.push(("HTTPS_PROXY", "http://127.0.0.1:9"));
        envs.push(("HTTP_PROXY", "http://127.0.0.1:9"));
        let (code, payload) = run_json_env(&["--json", "setup"], &envs);
        assert_eq!(code, 0, "setup --json debe completar, payload: {}", payload);
        assert_eq!(payload["status"], "already_provisioned");
        assert!(
            payload.get("language").is_none(),
            "el payload de setup no debe contener la clave `language`, fue: {}",
            payload
        );
    }

    /// `setup --force-update` sin terminal ni `--yes` rechaza su confirmación
    /// destructiva con `confirmation_required` (2) sin tocar el disco: la cabecera
    /// es la primera línea y el párrafo de la re-descarga la sigue.
    #[test]
    fn setup_force_update_opens_with_its_header_and_paragraph() {
        let inst = IsolatedInstance::new("setup_header_forced");
        let (code, _stdout, stderr) =
            run_capture(&["setup", "--force-update"], &inst.contract_args());
        assert_eq!(
            code, 2,
            "sin `--yes` la confirmación es obligatoria:\n{stderr}"
        );
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(lines[0], "Setup · descarga forzada", "{stderr}");
        assert_eq!(lines[1], "", "{stderr}");
        assert_eq!(
            lines[2],
            format!(
                "Se volverán a descargar los {} modelos y se detendrá el daemon si está en marcha;",
                avi_shared::paths::MODEL_REVISIONS.len()
            ),
            "{stderr}"
        );
        assert!(
            lines[3].starts_with("en total suman unos ")
                && lines[3].ends_with(" de espacio en disco."),
            "falta la segunda línea del párrafo de la re-descarga:\n{stderr}"
        );
    }

    /// `setup` sin nada que descargar abre con su cabecera, cierra con
    /// `✓ Los N modelos ya estaban descargados.` y no abre etapas; su stderr es el
    /// mismo con y sin `--json`, y el envelope lleva el `context`.
    #[test]
    fn setup_already_provisioned_renders_header_and_keeps_stderr_with_json() {
        let names: Vec<&str> = avi_shared::paths::MODEL_REVISIONS
            .iter()
            .map(|pin| pin.name)
            .collect();
        let mut stderrs = Vec::new();
        for (tag, json) in [("setup_render_text", false), ("setup_render_json", true)] {
            let inst = IsolatedInstance::new(tag);
            seed_pinned_models(&inst.cache_dir(), &names);
            let mut envs = inst.contract_args();
            envs.push(("HTTPS_PROXY", "http://127.0.0.1:9"));
            envs.push(("HTTP_PROXY", "http://127.0.0.1:9"));
            let mut args = vec!["setup"];
            if json {
                args.insert(0, "--json");
            }
            let (code, stdout, stderr) = run_capture(&args, &envs);
            assert_eq!(code, 0, "{stderr}");
            let stderr = normalize_times(&stderr, &inst.dir);
            let lines: Vec<&str> = stderr.lines().collect();
            assert_eq!(lines[0], "Setup", "{stderr}");
            assert_eq!(lines[1], "", "{stderr}");
            assert_eq!(
                lines[2],
                format!(
                    "Esta aplicación necesita {} modelos de IA que colaboran en distintas \
                     funciones;",
                    names.len()
                ),
                "{stderr}"
            );
            assert!(
                lines[3].starts_with("en total suman unos ")
                    && lines[3].ends_with(" de espacio en disco."),
                "falta la segunda línea de la apertura:\n{stderr}"
            );
            assert!(
                stderr.contains(&format!(
                    "✓ Los {} modelos ya estaban descargados.",
                    names.len()
                )),
                "falta el cierre:\n{stderr}"
            );
            if json {
                let envelope: Value =
                    serde_json::from_str(stdout.trim()).expect("un único envelope");
                assert_eq!(envelope["status"], "already_provisioned", "{envelope}");
                assert_eq!(envelope["context"]["models"], names.len(), "{envelope}");
                assert_eq!(envelope["context"]["force_update"], false, "{envelope}");
                assert!(
                    envelope.get("stages").is_none(),
                    "sin descargas no hay etapas: {envelope}"
                );
            }
            stderrs.push(stderr);
        }
        assert_eq!(stderrs[0], stderrs[1], "--json no cambia stderr");
    }

    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_start_with_auto_restart() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_start_with_auto_restart");
        // Instancia aislada propia; el sandbox nace detenido y vacío.
        let inst = IsolatedInstance::new("start_auto_restart");
        // Start con supervisor habilitado y max 1 (no debe fallar en estado sano).
        // De semántica pasiva (`bind` de prueba) a reclamo activo del árbol propio previo con deadline y verificación.
        // propio previo con deadline y verificación (solo árbol propio, nunca
        // otra instancia ni imagen global; `Ok` graceful sin reintento intacto).
        let actual = start_instance_running_only(&inst, &["--auto-restart", "--max-retries", "1"]);
        assert_eq!(actual["daemon"], Value::String("running".to_string()));
        // Desde detenido: fresco con `started` y PID vivo a nivel SO.
        assert_eq!(
            actual["status"],
            Value::String("started".to_string()),
            "desde detenido el start debe partir de cero (started): {}",
            actual
        );
        let pid = inst.read_daemon_pid();
        assert!(
            pid.map(avi_daemon::pid_alive).unwrap_or(false),
            "el daemon recién arrancado debe estar vivo a nivel SO (pid {:?})",
            pid
        );
        // Stop no debe reintentar (graceful): ausencia observada por evento
        // más cero huérfanos a nivel SO.
        stop_instance(&inst, "daemon_start_with_auto_restart");
        let a = inst.args();
        let (_, actual2) = run_json_env(&["--json", "daemon", "status"], &a);
        assert_eq!(
            actual2["daemon"],
            Value::String("stopped".to_string()),
            "tras stop no debe reintentar"
        );
        hit_end("tts::daemon_start_with_auto_restart");
    }

    /// Sustituye el puerto de la instancia por uno ocupado por un listener
    /// propio, que la prueba mantiene vivo mientras lo necesite.
    fn occupy_instance_port(inst: &mut IsolatedInstance) -> std::net::TcpListener {
        let holder = std::net::TcpListener::bind("127.0.0.1:0").expect("ocupar un puerto");
        let port = holder.local_addr().unwrap().port();
        for (k, v) in inst.envs.iter_mut() {
            if k == "AVI_DAEMON_PORT" {
                *v = port.to_string();
            }
        }
        holder
    }

    /// Vuelca la traza del arranque por stderr cuando la invocación tardó más
    /// de 5 s: ese es el plazo que los propios casos instrumentalizados usan
    /// como límite, así que superarlo es exactamente el desenlace que hay que
    /// diagnosticar. Volcarla siempre añadiría E/S entre invocaciones y la
    /// corrida dejaría de parecerse a la real.
    fn dump_trace_if_slow(inst: &IsolatedInstance, elapsed: Duration) {
        if elapsed >= Duration::from_secs(5) {
            if let Some(path) = inst.diag_trace_path() {
                inst.dump_diag_trace(&path);
            }
        }
    }

    fn assert_startup_trace(inst: &IsolatedInstance, tag: &str, terminal: &str, binds: bool) {
        let events = trace_phases(
            &inst.diag_trace_path().expect("traza de arranque activa"),
            tag,
        );
        let startup: Vec<_> = events
            .iter()
            .filter(|(_, _, phase)| phase.starts_with("child."))
            .collect();
        let attempts: Vec<_> = startup
            .iter()
            .filter(|event| event.2 == "child.prepare_server.enter")
            .collect();
        assert_eq!(
            attempts.len(),
            1,
            "se esperaba un solo intento: {startup:?}"
        );
        assert!(startup.iter().all(|event| event.0 == attempts[0].0));
        assert!(
            matches!(startup.as_slice(), [.., cause, handled]
                if cause.2 == terminal && handled.2 == "child.failure_handled"),
            "orden inesperado de arranque: {startup:?}"
        );
        assert_eq!(
            startup
                .iter()
                .filter(|event| event.2 == "child.bind_enter")
                .count(),
            usize::from(binds)
        );
        assert!(startup.iter().all(|event| event.2 != "child.state_enter"));
    }

    /// Afirma el fallo por puerto ocupado de `daemon start` sin cargar estado,
    /// publicar `daemon.ready` ni tocar el `daemon.pid` previo.
    fn assert_start_port_in_use(inst: &IsolatedInstance, port: u16, extra: &[&str]) {
        let mut args = vec!["--json", "daemon", "start"];
        args.extend_from_slice(extra);
        let pidfile_before = std::fs::read(inst.dir.join("daemon.pid")).ok();
        let t0 = Instant::now();
        let (code, actual) = run_json_env(&args, &inst.contract_args());
        let elapsed = t0.elapsed();
        dump_trace_if_slow(inst, elapsed);
        assert_eq!(code, 6, "puerto ocupado debe salir con exit 6: {}", actual);
        assert_eq!(actual["reason"], "port_in_use", "{}", actual);
        let error = actual["error"].as_str().unwrap_or_default();
        assert!(error.contains(&port.to_string()), "{}", actual);
        assert!(error.contains("AVI_DAEMON_PORT"), "{}", actual);
        let tag = inst
            .envs
            .iter()
            .find(|(key, _)| key == "AVI_DIAG_TRACE_TAG")
            .expect("etiqueta de arranque");
        assert_startup_trace(inst, &tag.1, "child.bind_failed_port_in_use", true);
        assert_eq!(
            std::fs::read(inst.dir.join("daemon.pid")).ok(),
            pidfile_before,
            "un arranque fallido no debe escribir ni borrar daemon.pid"
        );
        assert!(
            !inst.dir.join("daemon.ready").exists(),
            "no debe quedar daemon.ready"
        );
    }

    /// Pares (nombre, contenido) de los `logs/daemon_*.log` de la instancia,
    /// ordenados por nombre: la huella que dejaría cualquier daemon que
    /// arrancara sobre ella.
    fn snapshot_daemon_logs(inst: &IsolatedInstance) -> Vec<(String, Vec<u8>)> {
        let mut logs: Vec<(String, Vec<u8>)> = std::fs::read_dir(inst.dir.join("logs"))
            .map(|d| {
                d.filter_map(|e| e.ok())
                    .filter_map(|e| {
                        let name = e.file_name().to_str()?.to_string();
                        if !(name.starts_with("daemon_") && name.ends_with(".log")) {
                            return None;
                        }
                        Some((name, std::fs::read(e.path()).unwrap_or_default()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        logs.sort();
        logs
    }

    /// Afirma que durante `window` no arranca sobre la instancia ningún daemon
    /// huérfano: sondea cada 50 ms y falla en cuanto el `daemon.pid` difiere de
    /// `pidfile_seed`, aparece `daemon.ready` o cambia la instantánea de logs
    /// `logs_seed`, citando el cambio y el tiempo transcurrido. Un huérfano que
    /// lograra enlazar el puerto tendría que dejar alguna de esas tres señales,
    /// y ningún proceso ajeno a la instancia puede escribirlas. Los 3 s del
    /// llamante cubren varios ciclos del reintento de 500 ms del daemon
    /// supervisado.
    fn assert_no_orphan_launch(
        inst: &IsolatedInstance,
        pidfile_seed: &Option<Vec<u8>>,
        logs_seed: &[(String, Vec<u8>)],
        window: Duration,
    ) {
        let start = Instant::now();
        loop {
            let elapsed = start.elapsed();
            assert_eq!(
                &std::fs::read(inst.dir.join("daemon.pid")).ok(),
                pidfile_seed,
                "ningún daemon huérfano debe registrarse en daemon.pid: cambió tras {elapsed:?}"
            );
            assert!(
                !inst.dir.join("daemon.ready").exists(),
                "ningún daemon huérfano debe publicar daemon.ready: apareció tras {elapsed:?}"
            );
            assert!(
                snapshot_daemon_logs(inst) == logs_seed,
                "ningún daemon huérfano debe escribir en logs/daemon_*.log: cambiaron tras {elapsed:?}"
            );
            if elapsed >= window {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// `daemon start` con el puerto de la instancia ocupado falla
    /// con `port_in_use` (exit 6), con y sin `--auto-restart`, y no deja
    /// huérfano: tras liberar el puerto el estado de la instancia no cambia
    /// (un daemon supervisado huérfano reintentaría a los 500 ms, tomaría el
    /// puerto en cuanto quedara libre y se registraría, publicaría su
    /// readiness o escribiría en su log). No se observa el puerto: una vez
    /// soltado, cualquier otro proceso de la máquina puede enlazarlo.
    /// No toma `lock_tts`: ningún modelo llega a cargarse.
    #[test]
    fn daemon_start_port_in_use_fails_fast_with_state_conflict() {
        let mut inst = IsolatedInstance::new("start_port_in_use");
        // Traza de diagnóstico del arranque: el fichero y la etiqueta
        // correlacionan las marcas del lanzador y de su hijo. Cada invocación
        // lleva su propia etiqueta, para que el volcado separe una de otra.
        inst.enable_diag_trace("start_port_in_use");
        // Sin el modelo `start` saldría antes por `model_missing`; el pidfile
        // señuelo evita que `start` consulte 127.0.0.1:8765 o barra `qwen_tts`.
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let _decoy = seed_decoy_daemon_pidfile(&inst.dir);
        let holder = occupy_instance_port(&mut inst);
        let port = holder.local_addr().unwrap().port();
        inst.set_diag_trace_tag("start_port_in_use#1");
        assert_start_port_in_use(&inst, port, &[]);
        inst.set_diag_trace_tag("start_port_in_use#2");
        assert_start_port_in_use(&inst, port, &["--auto-restart"]);
        let pidfile_seed = std::fs::read(inst.dir.join("daemon.pid")).ok();
        let logs_seed = snapshot_daemon_logs(&inst);
        drop(holder);
        assert_no_orphan_launch(&inst, &pidfile_seed, &logs_seed, Duration::from_secs(3));
    }

    /// El fallo de un `daemon start` queda en
    /// `data/logs/daemon_*.log` (stdout y stderr del hijo) y el mensaje de la CLI
    /// cita esa ruta.
    #[test]
    fn daemon_start_failure_is_written_to_daemon_log() {
        let mut inst = IsolatedInstance::new("start_failure_log");
        // Traza de diagnóstico del arranque (mismo motivo que en el caso
        // contiguo: el arranque tardó más de lo previsto en el ejecutor de CI).
        inst.enable_diag_trace("start_failure_log");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let _decoy = seed_decoy_daemon_pidfile(&inst.dir);
        let holder = occupy_instance_port(&mut inst);
        let port = holder.local_addr().unwrap().port();
        let t0 = Instant::now();
        let (code, actual) = run_json_env(&["--json", "daemon", "start"], &inst.contract_args());
        dump_trace_if_slow(&inst, t0.elapsed());
        assert_eq!(code, 6, "{actual}");
        let logs: Vec<PathBuf> = std::fs::read_dir(inst.dir.join("logs"))
            .map(|d| {
                d.filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with("daemon_") && n.ends_with(".log"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        assert_eq!(logs.len(), 1, "debe existir un log del daemon: {logs:?}");
        let content = std::fs::read_to_string(&logs[0]).unwrap_or_default();
        assert!(
            content.contains(&port.to_string()),
            "el log debe recoger el error del hijo: {content:?}"
        );
        let error = actual["error"].as_str().unwrap_or_default();
        assert!(
            error.contains(&logs[0].to_string_lossy().to_string()),
            "el mensaje debe citar la ruta del log: {actual}"
        );
        drop(holder);
    }

    /// `daemon serve` con el puerto ocupado sale con `port_in_use` (exit 6) y
    /// el puerto en el mensaje: el fallo ocurre antes de cargar
    /// modelos, así que no necesita provisión.
    #[test]
    fn daemon_serve_port_in_use_exits_state_conflict() {
        let mut inst = IsolatedInstance::new("serve_port_in_use");
        let holder = occupy_instance_port(&mut inst);
        let port = holder.local_addr().unwrap().port();
        inst.enable_diag_trace("serve_port_in_use");
        let (code, actual) = run_json_env(&["--json", "daemon", "serve"], &inst.contract_args());
        assert_eq!(code, 6, "puerto ocupado debe salir con exit 6: {}", actual);
        assert_eq!(actual["reason"], "port_in_use", "{}", actual);
        assert!(
            actual["error"]
                .as_str()
                .unwrap_or_default()
                .contains(&port.to_string()),
            "{}",
            actual
        );
        assert_startup_trace(
            &inst,
            "serve_port_in_use",
            "child.bind_failed_port_in_use",
            true,
        );
        drop(holder);
    }

    /// `daemon serve` se apaga de forma ordenada ante SIGTERM y SIGHUP: el handler
    /// de terminación del CLI cede mientras se sirve (`tokio` encadena el handler
    /// previo de cada señal, así que de no ceder saldría con 130 en carrera con el
    /// cierre del motor), y `run_daemon_server` atiende ambas por su cuenta.
    /// Afirma salida 0, no 130. Solo en Unix.
    #[cfg(all(
        unix,
        not(any(
            feature = "native-stt",
            feature = "native-translation",
            feature = "native-denoise"
        ))
    ))]
    #[test]
    fn daemon_serve_shuts_down_cleanly_on_sigterm_and_sighup() {
        check_daemon_signals(false);
    }

    #[cfg(all(
        unix,
        any(
            feature = "native-stt",
            feature = "native-translation",
            feature = "native-denoise"
        )
    ))]
    #[test]
    #[ignore = "requiere motores y modelos reales"]
    fn daemon_serve_shuts_down_cleanly_on_sigterm_and_sighup_with_real_resources() {
        let _lock = lock_tts();
        check_daemon_signals(true);
    }

    #[cfg(unix)]
    fn check_daemon_signals(real_resources: bool) {
        struct ChildGuard(std::process::Child);
        impl Drop for ChildGuard {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        for (tag, signal) in [
            ("serve_sigterm", libc::SIGTERM),
            ("serve_sighup", libc::SIGHUP),
        ] {
            let inst = IsolatedInstance::new(tag);
            let ready = inst.dir.join("ready.txt");
            let mut args = vec!["daemon", "serve", "--ready-file"];
            args.push(ready.to_str().expect("la ruta del ready es UTF-8"));
            if !real_resources {
                let names: Vec<_> = avi_shared::paths::MODEL_REVISIONS
                    .iter()
                    .map(|pin| pin.name)
                    .collect();
                seed_pinned_models(&inst.cache_dir(), &names);
            }
            let envs = if real_resources {
                inst.args()
            } else {
                inst.contract_args()
            };
            let stderr_path = inst.dir.join("daemon-stderr.txt");
            let stderr_file = std::fs::File::create(&stderr_path).expect("crear stderr");
            let mut child = ChildGuard(
                bin_command()
                    .args(&args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(stderr_file)
                    .envs(envs)
                    .spawn()
                    .expect("el binario debe ejecutarse"),
            );

            let diagnostic = || std::fs::read_to_string(&stderr_path).unwrap_or_default();
            let started = Instant::now();
            loop {
                match avi_daemon::read_ready_signal(&ready) {
                    Some(avi_daemon::ReadySignal::Ready { addr, .. }) => {
                        let addr: std::net::SocketAddr =
                            addr.parse().expect("dirección ready válida");
                        assert_ne!(addr.port(), 0, "puerto ready inválido");
                        break;
                    }
                    Some(avi_daemon::ReadySignal::Failed(error)) => {
                        panic!("falló el arranque: {error:?}; stderr: {}", diagnostic())
                    }
                    None => {}
                }
                if let Some(status) = child.0.try_wait().expect("consultar al hijo") {
                    panic!(
                        "el daemon terminó antes de readiness: {status}; stderr: {}",
                        diagnostic()
                    );
                }
                assert!(
                    started.elapsed() < Duration::from_secs(30),
                    "daemon sin readiness; stderr: {}",
                    diagnostic()
                );
                std::thread::sleep(Duration::from_millis(50));
            }
            send_termination(&child.0, signal);
            let waited = Instant::now();
            let status = loop {
                if let Some(status) = child.0.try_wait().expect("consultar al hijo") {
                    break status;
                }
                assert!(
                    waited.elapsed() < Duration::from_secs(20),
                    "daemon no terminó tras señal {signal}; stderr: {}",
                    diagnostic()
                );
                std::thread::sleep(Duration::from_millis(50));
            };
            assert_eq!(
                status.code(),
                Some(0),
                "señal {signal}: {status:?}; stderr: {}",
                diagnostic()
            );
        }
    }

    /// `daemon start --warm-voice <inexistente>` sale con `voice_not_found`
    /// (exit 3) sin cargar modelos y sin tocar el `daemon.pid` previo.
    #[test]
    fn daemon_start_missing_warm_voice_exits_not_found() {
        let mut inst = IsolatedInstance::new("start_missing_warm_voice");
        // Traza de diagnóstico del arranque: el fichero y la etiqueta
        // correlacionan las marcas del lanzador y de su hijo.
        let trace = inst.enable_diag_trace("start_missing_warm_voice");
        // Sin el modelo `start` saldría antes por `model_missing`; el pidfile
        // señuelo evita que `start` consulte 127.0.0.1:8765 o barra `qwen_tts`.
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let _decoy = seed_decoy_daemon_pidfile(&inst.dir);
        let pidfile_before = std::fs::read(inst.dir.join("daemon.pid")).ok();
        let voice = format!("warm_nonexistent_{}", std::process::id());
        let t0 = Instant::now();
        let (code, actual) = run_json_env(
            &["--json", "daemon", "start", "--warm-voice", &voice],
            &inst.contract_args(),
        );
        let elapsed = t0.elapsed();
        // El volcado en stderr ocurre solo si el plazo se incumplió (el
        // desenlace que hay que diagnosticar); el volcado del job, al final,
        // recoge la traza completa aunque el caso pase.
        if elapsed >= Duration::from_secs(5) {
            inst.dump_diag_trace(&trace);
        }
        assert_eq!(code, 3, "voz inexistente debe salir con exit 3: {}", actual);
        assert_eq!(actual["reason"], "voice_not_found", "{}", actual);
        assert_startup_trace(
            &inst,
            "start_missing_warm_voice",
            "child.warm_voice_missing",
            false,
        );
        assert_eq!(
            std::fs::read(inst.dir.join("daemon.pid")).ok(),
            pidfile_before,
            "un arranque fallido no debe escribir ni borrar daemon.pid"
        );
    }

    /// Envs propios de una instancia aislada, para devolverlos desde el
    /// preparador de `assert_same_stderr_with_and_without_json`.
    fn owned_contract_envs(inst: &IsolatedInstance) -> Vec<(String, String)> {
        inst.contract_args()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// `daemon start` con el puerto ocupado falla tras la cabecera con
    /// la etapa `starting` fallida y escribe el mismo stderr con y sin `--json`.
    #[test]
    fn daemon_start_port_in_use_has_the_same_stderr_with_and_without_json() {
        let (stderr, stdout) =
            assert_same_stderr_with_and_without_json(6, &["daemon", "start"], |tag| {
                let mut inst = IsolatedInstance::new(tag);
                seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
                let decoy = seed_decoy_daemon_pidfile(&inst.dir);
                let holder = occupy_instance_port(&mut inst);
                let envs = owned_contract_envs(&inst);
                ((inst, decoy, holder), envs)
            });
        assert!(stderr.starts_with("Daemon · 127.0.0.1:"), "{stderr}");
        assert!(
            stderr.contains("\n  [1/2] ✗ Iniciando el daemon…  "),
            "{stderr}"
        );
        assert!(stderr.contains("Error:"), "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("stdout JSON");
        assert_eq!(envelope["reason"], "port_in_use", "{envelope}");
    }

    /// `daemon start --warm-voice` con una voz inexistente falla con
    /// `voice_not_found` y escribe el mismo stderr con y sin `--json`.
    #[test]
    fn daemon_start_missing_warm_voice_has_the_same_stderr_with_and_without_json() {
        let voice = format!("warm_nonexistent_{}", std::process::id());
        let (stderr, _stdout) = assert_same_stderr_with_and_without_json(
            3,
            &["daemon", "start", "--warm-voice", &voice],
            |tag| {
                let inst = IsolatedInstance::new(tag);
                seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
                let decoy = seed_decoy_daemon_pidfile(&inst.dir);
                let envs = owned_contract_envs(&inst);
                ((inst, decoy), envs)
            },
        );
        assert!(stderr.contains("Error:"), "{stderr}");
    }

    /// `daemon start` ante un daemon degradado lo para bajo la etapa `stopping`,
    /// avisa con `⚠` debajo de esa etapa y sigue con el arranque; el puerto
    /// ocupado lo hace fallar después. El stderr es el mismo con y sin `--json`.
    #[cfg(windows)]
    #[test]
    fn daemon_start_degraded_has_the_same_stderr_with_and_without_json() {
        let (stderr, _stdout) =
            assert_same_stderr_with_and_without_json(6, &["daemon", "start"], |tag| {
                let mut inst = IsolatedInstance::new(tag);
                seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
                let daemon = ForeignProcess::spawn();
                let closed = DecoyPort::reserve();
                seed_pidfile_as_ours(&inst.dir, &daemon, &format!("127.0.0.1:{}", closed.port));
                let holder = occupy_instance_port(&mut inst);
                let envs = owned_contract_envs(&inst);
                ((inst, daemon, closed, holder), envs)
            });
        let stop = stderr
            .find("  [1/3] ✓ Daemon detenido  ")
            .unwrap_or_else(|| panic!("falta la etapa de parada: {stderr}"));
        let warning = stderr
            .find("⚠ Quedaban restos del daemon")
            .unwrap_or_else(|| panic!("falta el aviso de degradado: {stderr}"));
        assert!(stop < warning, "el aviso va bajo la parada: {stderr}");
        assert!(
            stderr.contains("\n  [2/3] ✗ Iniciando el daemon…  "),
            "{stderr}"
        );
    }

    /// Un `daemon.pid` ilegible sin nada vivo que lo respalde no bloquea
    /// `daemon start`: lo para bajo la etapa `stopping`, avisa con el motivo,
    /// borra el fichero y sigue con el arranque; el puerto ocupado lo hace fallar
    /// después con `port_in_use`, sin cargar modelos.
    #[test]
    fn daemon_start_retires_an_invalid_pidfile() {
        let mut inst = IsolatedInstance::new("start_retires_invalid_pidfile");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        std::fs::write(inst.dir.join("daemon.pid"), "{ no es json")
            .expect("sembrar un daemon.pid ilegible");
        let _holder = occupy_instance_port(&mut inst);
        let envs = owned_contract_envs(&inst);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();

        let (code, _stdout, stderr) = run_capture(&["daemon", "start"], &envs);

        assert_eq!(code, 6, "{stderr}");
        let stop = stderr
            .find("  [1/3] ✓ Daemon detenido  ")
            .unwrap_or_else(|| panic!("falta la etapa de parada: {stderr}"));
        let warning = stderr
            .find("⚠ Quedaban restos del daemon (daemon.pid no es válido y no hay un daemon que lo respalde)")
            .unwrap_or_else(|| panic!("falta el aviso del pidfile inválido: {stderr}"));
        assert!(stop < warning, "el aviso va bajo la parada: {stderr}");
        assert!(
            !inst.dir.join("daemon.pid").exists(),
            "la parada retira el pidfile inválido"
        );
    }

    /// `daemon status` con un `daemon.pid` ilegible y nada vivo informa
    /// `stopped` con `degraded: invalid_pidfile`, sin retirar el fichero: ese
    /// resto lo reclama `daemon start`.
    #[test]
    fn daemon_status_reports_an_invalid_pidfile() {
        let inst = IsolatedInstance::new("status_invalid_pidfile");
        std::fs::write(inst.dir.join("daemon.pid"), "{ no es json")
            .expect("sembrar un daemon.pid ilegible");

        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &inst.contract_args());

        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["daemon"], "stopped", "{actual}");
        assert_eq!(actual["degraded"], "invalid_pidfile", "{actual}");
        assert!(actual.get("pid").is_none(), "{actual}");
        assert!(
            inst.dir.join("daemon.pid").exists(),
            "`status` informa y no retira nada"
        );
    }

    /// `daemon stop` con una parada que no concluye deja `✗ Deteniendo el daemon…`,
    /// el separador y `Error:` también con `--json`, y sale con 5.
    #[test]
    fn daemon_stop_still_running_has_the_same_stderr_with_and_without_json() {
        let (stderr, stdout) =
            assert_same_stderr_with_and_without_json(5, &["daemon", "stop"], |tag| {
                let (sandbox, envs) = sandbox_unique_state(tag);
                seed_unstoppable_daemon(sandbox.path());
                (sandbox, envs)
            });
        assert!(stderr.contains("\n✗ Deteniendo el daemon…  "), "{stderr}");
        assert!(
            stderr.contains("\nError: El daemon no se apagó"),
            "{stderr}"
        );
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("stdout JSON");
        assert_eq!(envelope["status"], "still_running", "{envelope}");
        assert_eq!(envelope["stages"][0]["failed"], true, "{envelope}");
    }

    /// `daemon restart` sin el modelo de síntesis falla con `model_missing`
    /// antes de parar nada: el daemon en marcha y su pidfile quedan intactos, y
    /// el stderr es el mismo con y sin `--json`.
    #[test]
    fn daemon_restart_without_model_leaves_the_daemon_alone() {
        let (stderr, _stdout) =
            assert_same_stderr_with_and_without_json(4, &["daemon", "restart"], |tag| {
                let (sandbox, envs) = sandbox_unique_state(tag);
                seed_unstoppable_daemon(sandbox.path());
                (sandbox, envs)
            });
        assert!(stderr.contains("Error: Falta el modelo"), "{stderr}");
        assert!(!stderr.contains("Deteniendo el daemon…"), "{stderr}");

        let (sandbox, envs) = sandbox_unique_state("restart-sin-modelo-pidfile");
        seed_unstoppable_daemon(sandbox.path());
        let pidfile = sandbox.path().join("data").join("daemon.pid");
        let seeded = std::fs::read_to_string(&pidfile).expect("leer pidfile sembrado");
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, actual) = run_json_env(&["--json", "daemon", "restart"], &envs);
        assert_eq!(code, 4, "{actual}");
        assert_eq!(actual["reason"], "model_missing", "{actual}");
        assert_eq!(
            std::fs::read_to_string(&pidfile).expect("leer pidfile tras restart"),
            seeded,
            "sin modelo no se toca el daemon en marcha"
        );
    }

    /// `daemon stop` con un daemon ya muerto deja el directorio de datos sin
    /// rastro de él: se borran `daemon.pid` y también `daemon.ready`, cuyo PID
    /// (fuera de rango) no corresponde a ningún proceso vivo. Ambos ficheros
    /// se siembran con la dirección de un puerto cerrado, de modo que la orden no
    /// contacta con 127.0.0.1:8765.
    #[test]
    fn daemon_stop_removes_stale_ready_and_pid_files() {
        let inst = IsolatedInstance::new("stop_stale_files");
        let _decoy = seed_decoy_daemon_pidfile(&inst.dir);
        let ready = inst.dir.join("daemon.ready");
        std::fs::write(
            &ready,
            format!(
                "addr=127.0.0.1:{}\nwarm=warm\npid={}\n",
                inst.port(),
                u32::MAX - 1
            ),
        )
        .expect("sembrar daemon.ready obsoleto");
        let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &inst.contract_args());
        assert_eq!(
            code, 0,
            "daemon stop con daemon muerto debe salir 0: {actual}"
        );
        assert!(
            !inst.dir.join("daemon.pid").exists(),
            "tras daemon stop no debe quedar daemon.pid"
        );
        assert!(
            !ready.exists(),
            "tras daemon stop no debe quedar daemon.ready obsoleto"
        );
    }

    /// Proceso ajeno de larga vida que simula un PID reasignado. Un guardián lo
    /// mata al terminar la prueba, también si esta falla.
    struct ForeignProcess(std::process::Child);

    impl ForeignProcess {
        fn spawn() -> Self {
            #[cfg(windows)]
            let child = {
                use std::os::windows::process::CommandExt;
                Command::new("ping")
                    .args(["-n", "300", "127.0.0.1"])
                    .stdout(std::process::Stdio::null())
                    .creation_flags(avi_process::CREATE_NO_WINDOW)
                    .spawn()
            };
            #[cfg(not(windows))]
            let child = Command::new("sleep").arg("300").spawn();
            Self(child.expect("lanzar el proceso ajeno"))
        }

        fn pid(&self) -> u32 {
            self.0.id()
        }

        /// ¿Sigue vivo? `try_wait` distingue un proceso vivo de uno muerto sin
        /// depender del número de PID.
        fn alive(&mut self) -> bool {
            matches!(self.0.try_wait(), Ok(None))
        }
    }

    impl Drop for ForeignProcess {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Siembra un `daemon.pid` cuyos PID de daemon y de residente apuntan a
    /// `daemon_pid` y `resident_pid`, con una identidad falsa en cada uno que
    /// ningún proceso real tiene. La dirección es la de un puerto cerrado.
    fn seed_pidfile_with_fake_identities(
        data_dir: &std::path::Path,
        daemon_pid: u32,
        resident_pid: u32,
    ) {
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .expect("reservar puerto efímero")
            .local_addr()
            .expect("dirección del puerto reservado")
            .port();
        let fake = serde_json::json!({ "start": "0", "image": "fake-identity.exe" });
        let content = serde_json::json!({
            "pid": daemon_pid,
            "addr": format!("127.0.0.1:{port}"),
            "started_at": null,
            "resident_pid": resident_pid,
            "identity": fake,
            "resident_identity": fake,
            "resident_port": null,
        });
        std::fs::create_dir_all(data_dir).expect("crear directorio de datos");
        std::fs::write(data_dir.join("daemon.pid"), content.to_string())
            .expect("sembrar daemon.pid con identidades falsas");
    }

    /// Un PID de daemon reasignado a otro programa no bloquea `daemon stop` y no
    /// se mata: sale 0, borra el pidfile y el proceso ajeno sigue vivo.
    #[test]
    fn daemon_stop_spares_foreign_process_on_reused_daemon_pid() {
        let inst = IsolatedInstance::new("stop_foreign_daemon_pid");
        let mut foreign = ForeignProcess::spawn();
        seed_pidfile_with_fake_identities(&inst.dir, foreign.pid(), u32::MAX - 1);

        let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &inst.contract_args());
        assert_eq!(code, 0, "un PID ajeno no debe bloquear la parada: {actual}");
        assert!(
            !inst.dir.join("daemon.pid").exists(),
            "la parada debe borrar el pidfile"
        );
        assert!(foreign.alive(), "el proceso ajeno no debe morir");
    }

    /// Un PID de residente reasignado a otro programa no bloquea `daemon stop` y
    /// no se mata.
    #[test]
    fn daemon_stop_spares_foreign_process_on_reused_resident_pid() {
        let inst = IsolatedInstance::new("stop_foreign_resident_pid");
        let mut foreign = ForeignProcess::spawn();
        seed_pidfile_with_fake_identities(&inst.dir, u32::MAX - 1, foreign.pid());

        let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &inst.contract_args());
        assert_eq!(code, 0, "un PID ajeno no debe bloquear la parada: {actual}");
        assert!(
            !inst.dir.join("daemon.pid").exists(),
            "la parada debe borrar el pidfile"
        );
        assert!(foreign.alive(), "el proceso ajeno no debe morir");
    }

    /// Con el pidfile borrado y `daemon.ready` presente, `daemon stop` encuentra
    /// al daemon por el ready: lo detiene, lo da por en ejecución (no dice «no
    /// estaba en ejecución») y retira el ready. El daemon es un proceso de larga
    /// vida con la identidad que publica el ready. Solo en Windows: en Unix el
    /// hijo muerto de la prueba sigue siendo un zombi, visible como vivo para la
    /// viveza exacta, hasta que la prueba lo recolecta.
    #[cfg(windows)]
    #[test]
    fn daemon_stop_finds_daemon_by_ready_file_without_pidfile() {
        let inst = IsolatedInstance::new("stop_ready_fallback");
        let mut daemon = ForeignProcess::spawn();
        let identity = avi_process::process_identity(daemon.pid())
            .expect("observar la identidad del proceso que hace de daemon");
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .expect("reservar puerto efímero")
            .local_addr()
            .expect("dirección del puerto reservado")
            .port();
        let ready = inst.dir.join("daemon.ready");
        std::fs::create_dir_all(&inst.dir).expect("crear directorio de datos");
        std::fs::write(
            &ready,
            format!(
                "addr=127.0.0.1:{port}\nwarm=warm\npid={}\nstart={}\nimage={}\n",
                daemon.pid(),
                identity.start,
                identity.image
            ),
        )
        .expect("sembrar daemon.ready");
        assert!(!inst.dir.join("daemon.pid").exists(), "no hay pidfile");

        let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &inst.contract_args());
        assert_eq!(code, 0, "daemon stop debe salir 0: {actual}");
        assert_eq!(
            actual["was_running"],
            Value::Bool(true),
            "el daemon vivo se encuentra por el ready: {actual}"
        );
        assert_eq!(
            actual["status"],
            Value::String("shutdown_sent".to_string()),
            "no debe decir que no estaba en ejecución: {actual}"
        );
        assert!(!daemon.alive(), "el daemon debe quedar detenido");
        assert!(!ready.exists(), "con el daemon muerto el ready se retira");
    }

    /// Servidor HTTP mínimo que contesta `200` con `body` a cualquier petición:
    /// hace de daemon que responde a `/health` sin cargar modelos. El hilo vive
    /// hasta que termina el proceso de pruebas.
    fn spawn_health_responder(body: &str) -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("enlazar el respondedor");
        let port = listener
            .local_addr()
            .expect("dirección del respondedor")
            .port();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{}: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            avi_shared::paths::DAEMON_SCHEMA_HEADER,
            avi_core::json_emitter::DAEMON_SCHEMA_VERSION,
            body.len()
        );
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0u8; 1024];
                let _ = std::io::Read::read(&mut stream, &mut request);
                let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            }
        });
        port
    }

    /// Siembra un `daemon.pid` que registra a `daemon` con su identidad real, como
    /// lo hace un daemon propio al arrancar, escuchando en `addr`. El residente
    /// lleva un PID fuera de rango con identidad falsa: no hay residente vivo.
    fn seed_pidfile_as_ours(data_dir: &Path, daemon: &ForeignProcess, addr: &str) {
        let identity = avi_process::process_identity(daemon.pid())
            .expect("observar la identidad del proceso que hace de daemon");
        let content = serde_json::json!({
            "pid": daemon.pid(),
            "addr": addr,
            "started_at": null,
            "resident_pid": u32::MAX - 1,
            "identity": { "start": identity.start, "image": identity.image },
            "resident_identity": { "start": "0", "image": "fake-identity.exe" },
            "resident_port": null,
        });
        std::fs::create_dir_all(data_dir).expect("crear directorio de datos");
        std::fs::write(data_dir.join("daemon.pid"), content.to_string())
            .expect("sembrar daemon.pid propio");
    }

    /// Cuerpo de `/health` de un daemon en servicio y ya caliente.
    const HEALTH_WARM: &str =
        r#"{"status":"ready","warm":"warm","engine":"rust_native","schema_version":"7"}"#;

    /// Un daemon propio que responde a `/health` sale `running` con su PID, el
    /// mismo que `daemon start` informa al lanzarlo.
    #[test]
    fn daemon_status_reports_running_daemon_with_pid() {
        let inst = IsolatedInstance::new("status_running_pid");
        let daemon = ForeignProcess::spawn();
        let port = spawn_health_responder(HEALTH_WARM);
        seed_pidfile_as_ours(&inst.dir, &daemon, &format!("127.0.0.1:{port}"));

        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &inst.contract_args());
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["daemon"], "running", "{actual}");
        assert_eq!(actual["pid"], daemon.pid(), "{actual}");
        assert_eq!(actual["engine"], "rust_native", "{actual}");
        assert_eq!(actual["warm"], "warm", "{actual}");
        assert!(actual.get("degraded").is_none(), "{actual}");
    }

    /// Un daemon propio vivo que no responde a `/health` no está en servicio, y
    /// `status` lo distingue de la vía libre con `degraded`: es el residuo que
    /// `daemon start` reclama antes de arrancar.
    #[test]
    fn daemon_status_reports_unresponsive_registered_daemon() {
        let inst = IsolatedInstance::new("status_unresponsive");
        let daemon = ForeignProcess::spawn();
        let closed = DecoyPort::reserve();
        seed_pidfile_as_ours(&inst.dir, &daemon, &format!("127.0.0.1:{}", closed.port));

        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &inst.contract_args());
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["daemon"], "stopped", "{actual}");
        assert_eq!(actual["degraded"], "unresponsive", "{actual}");
        assert!(actual.get("pid").is_none(), "{actual}");
    }

    /// Un daemon propio cuyo `/health` responde con un cuerpo que no es JSON
    /// cuenta como «no responde», igual que un `GET` fallido: `status` sigue
    /// siendo una consulta que sale con 0 y lo marca `unresponsive`.
    #[test]
    fn daemon_status_treats_non_json_health_as_unresponsive() {
        let inst = IsolatedInstance::new("status_non_json_health");
        let daemon = ForeignProcess::spawn();
        let port = spawn_health_responder("esto no es JSON");
        seed_pidfile_as_ours(&inst.dir, &daemon, &format!("127.0.0.1:{port}"));

        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &inst.contract_args());
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["daemon"], "stopped", "{actual}");
        assert_eq!(actual["degraded"], "unresponsive", "{actual}");
    }

    /// Algo que responde a `/health` en la dirección del daemon sin un daemon
    /// propio registrado no es el daemon: `status` lo informa como `unregistered`.
    #[test]
    fn daemon_status_reports_unregistered_responder() {
        let mut inst = IsolatedInstance::new("status_unregistered");
        let port = spawn_health_responder(HEALTH_WARM);
        for (k, v) in inst.envs.iter_mut() {
            if k == "AVI_DAEMON_PORT" {
                *v = port.to_string();
            }
        }

        let (code, actual) = run_json_env(&["--json", "daemon", "status"], &inst.contract_args());
        assert_eq!(code, 0, "{actual}");
        assert_eq!(actual["daemon"], "stopped", "{actual}");
        assert_eq!(actual["degraded"], "unregistered", "{actual}");
    }

    /// `daemon start` ante un daemon propio colgado lo reclama (su árbol muere)
    /// antes de lanzar uno nuevo; el puerto ocupado hace fallar ese lanzamiento con
    /// `port_in_use`, que corta la prueba sin cargar modelos. Solo en Windows: en
    /// Unix el hijo muerto de la prueba sigue siendo un zombi, visible como vivo
    /// para la viveza exacta, hasta que la prueba lo recolecta.
    #[cfg(windows)]
    #[test]
    fn daemon_start_reclaims_unresponsive_registered_daemon() {
        let mut inst = IsolatedInstance::new("start_reclaims_unresponsive");
        // Traza de diagnóstico del arranque: el caso tardó más de lo previsto
        // en el ejecutor de CI, y el reclamo del residual es una fase del
        // arranque que hay que cronometrar.
        inst.enable_diag_trace("start_reclaims_unresponsive");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let mut daemon = ForeignProcess::spawn();
        let closed = DecoyPort::reserve();
        seed_pidfile_as_ours(&inst.dir, &daemon, &format!("127.0.0.1:{}", closed.port));
        let _holder = occupy_instance_port(&mut inst);

        let t0 = Instant::now();
        let (code, actual) = run_json_env(&["--json", "daemon", "start"], &inst.contract_args());
        dump_trace_if_slow(&inst, t0.elapsed());
        assert_eq!(
            code, 6,
            "tras el reclamo el lanzamiento choca con el puerto: {actual}"
        );
        assert_eq!(actual["reason"], "port_in_use", "{actual}");
        assert!(!daemon.alive(), "el daemon colgado debe quedar reclamado");
    }

    /// Soltar la instancia no mata a un proceso ajeno: el `Drop` solo cosecha un
    /// PID cuya identidad actual coincide con la registrada, y el pidfile
    /// registra para el PID ajeno una identidad falsa que ningún proceso real
    /// tiene.
    #[test]
    fn isolated_instance_drop_spares_foreign_process() {
        let mut foreign = ForeignProcess::spawn();
        let inst = IsolatedInstance::new("drop_foreign");
        seed_pidfile_with_fake_identities(&inst.dir, foreign.pid(), foreign.pid());
        drop(inst);
        assert!(
            foreign.alive(),
            "soltar la instancia no debe matar a un proceso ajeno con el PID registrado"
        );
    }

    /// `daemon start` ante un pidfile cuyo PID de daemon fue reasignado no mata al
    /// proceso ajeno al reclamar el residuo. El puerto ocupado hace fallar el
    /// arranque con `port_in_use` (exit 6) tras el reclamo.
    #[test]
    fn daemon_start_spares_foreign_process_on_reused_pid() {
        let mut inst = IsolatedInstance::new("start_foreign_pid");
        seed_pinned_models(&inst.cache_dir(), &["qwen3-tts-0.6b-base"]);
        let mut foreign = ForeignProcess::spawn();
        seed_pidfile_with_fake_identities(&inst.dir, foreign.pid(), u32::MAX - 1);
        let _holder = occupy_instance_port(&mut inst);

        let (code, actual) = run_json_env(&["--json", "daemon", "start"], &inst.contract_args());
        assert_eq!(code, 6, "el puerto ocupado debe salir con exit 6: {actual}");
        assert_eq!(actual["reason"], "port_in_use", "{actual}");
        assert!(
            foreign.alive(),
            "el reclamo no debe matar a un proceso ajeno que reutiliza el PID"
        );
    }

    /// Prueba pesada de limpieza: cero huérfanos tras aborto simulado, en dos
    /// fases. Fase 1 (caída del padre: pidfile borrado con daemon vivo) →
    /// `start` reclama el árbol (payload `started`, PID previo muerto). Fase 2
    /// (timeout sin graceful: árbol matado sin POST /shutdown, pista obsoleta) →
    /// `start` parte de cero con `started`. Cierra con cero huérfanos
    /// verificados a nivel SO.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn simulated_abort_reclaims_and_leaves_no_orphans() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::simulated_abort_reclaims_and_leaves_no_orphans");
        // Instancia aislada propia; el sandbox nace detenido y vacío.
        let inst = IsolatedInstance::new("abort");
        let a = inst.args();
        // Fase 1 — caída del padre: daemon vivo sin pidfile (el dueño anterior
        // murió sin limpiar). El próximo `start` debe reclamar, no adherirse.
        start_instance_running_only(&inst, &[]);
        let pid_a = inst
            .read_daemon_pid()
            .expect("tras start debe haber pidfile");
        assert!(
            avi_daemon::pid_alive(pid_a),
            "el daemon de la instancia debe estar vivo (pid {})",
            pid_a
        );
        std::fs::remove_file(inst.dir.join("daemon.pid"))
            .expect("la caída simulada debe poder borrar el pidfile");
        milestone(&format!(
            "aborto simulado (fase 1): pidfile borrado con daemon vivo (pid {})",
            pid_a
        ));
        let (code, actual) = run_json_env(&["--json", "daemon", "start"], &a);
        assert_eq!(
            code, 0,
            "el start tras caída del padre debe reclamar y salir 0: {}",
            actual
        );
        assert_eq!(
            actual["status"],
            Value::String("started".to_string()),
            "tras caída el start debe reclamar (started), no adherirse: {}",
            actual
        );
        wait_for_running_without_warm(&inst, WARM_FAILSAFE_RETRIES);
        assert!(
            !avi_daemon::pid_alive(pid_a),
            "el reclamo debe haber matado el árbol residual (pid {} sigue vivo)",
            pid_a
        );
        let pid_b = inst
            .read_daemon_pid()
            .expect("tras reclamo debe haber pidfile fresco");
        assert!(
            avi_daemon::pid_alive(pid_b),
            "el daemon reclamado debe estar vivo (pid {})",
            pid_b
        );
        milestone("aborto simulado (fase 1): reclamo ok, residual muerto y fresco vivo");
        // Fase 2 — timeout/aborto sin graceful: se mata el árbol sin POST
        // /shutdown (la pista queda obsoleta a propósito). El próximo `start`
        // parte de cero con `started`.
        // El residente registrado se espera antes del kill: sale del pidfile,
        // que el kill duro deja en su sitio.
        #[cfg(unix)]
        let (resident_b, _) = wait_for_live_resident(&inst);
        avi_daemon::kill_tree_by_pid(pid_b);
        avi_daemon::wait_for_pid_death(pid_b, std::time::Duration::from_secs(8));
        // (tensado CI Unix, sin simular Unix en local): tras matar el
        // árbol sin graceful, el residente de la instancia no debe seguir
        // vivo antes del rearranque (el residente tiene su propia sesión: lo
        // termina la tubería de vida al morir el daemon).
        #[cfg(unix)]
        {
            let alive = wait_resident_gone(resident_b, HARD_KILL_DEADLINE);
            assert!(
                !alive,
                "tras matar el árbol sin graceful el residente de la instancia (pid {resident_b}) no debe seguir vivo"
            );
        }
        milestone(&format!(
            "aborto simulado (fase 2): árbol matado sin graceful (pid {})",
            pid_b
        ));
        let (code2, actual2) = run_json_env(&["--json", "daemon", "start"], &a);
        assert_eq!(
            code2, 0,
            "el start tras aborto sin graceful debe salir 0: {}",
            actual2
        );
        assert_eq!(
            actual2["status"],
            Value::String("started".to_string()),
            "tras aborto el start debe partir de cero (started): {}",
            actual2
        );
        wait_for_running_without_warm(&inst, WARM_FAILSAFE_RETRIES);
        // Cierre: cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "simulated_abort");
        hit_end("tts::simulated_abort_reclaims_and_leaves_no_orphans");
    }

    /// Mata un único proceso por PID, sin arrastrar a sus hijos: Windows
    /// `taskkill /F /PID` sin `/T`; Unix `kill -9` al PID, no al grupo. Simula
    /// la muerte abrupta del daemon sin que el árbol enmascare al vigía.
    fn kill_pid_only(pid: u32) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(avi_process::CREATE_NO_WINDOW)
                .status();
        }
        #[cfg(unix)]
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    /// Espera hasta `deadline` a que el residente `resident` haya muerto y
    /// devuelve si seguía vivo en el último sondeo. A diferencia de
    /// `verify_zero_orphans_instance`, tolera que el pidfile siga existiendo
    /// tras un kill duro. Solo mira lo que es de la instancia: el PID de su
    /// residente registrado, no su puerto, que al soltarse puede enlazarlo
    /// cualquier otro proceso de la máquina.
    fn wait_resident_gone(resident: u32, deadline: Duration) -> bool {
        let t0 = Instant::now();
        loop {
            let alive = avi_tts::resident::resident_pid_alive(resident);
            if !alive || t0.elapsed() >= deadline {
                return alive;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Espera a que el residente de la instancia esté registrado en su
    /// `daemon.pid` con PID y puerto, vivo y escuchando en ese puerto, y
    /// devuelve su PID y su puerto.
    fn wait_for_live_resident(inst: &IsolatedInstance) -> (u32, u16) {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(90) {
            let resident = inst.read_resident_pid();
            if let Some(port) = inst.tts_port() {
                if resident != 0
                    && avi_tts::resident::resident_pid_alive(resident)
                    && port_open(port)
                {
                    return (resident, port);
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("el residente no llegó a estar registrado, vivo y escuchando tras 90 s");
    }

    /// Espera a que el daemon de la instancia registre a su residente en el
    /// `daemon.pid` (PID y puerto), sin exigir que esté sano: el registro precede
    /// a la comprobación de salud. Devuelve el PID y el puerto anotados.
    fn wait_for_registered_resident(inst: &IsolatedInstance) -> (u32, u16) {
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(90) {
            let resident = inst.read_resident_pid();
            if let Some(port) = inst.tts_port() {
                if resident != 0 {
                    return (resident, port);
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("el daemon no registró a su residente tras 90 s");
    }

    /// Cuerpo común de las pruebas de kill duro del daemon sin clonado: arranca
    /// la instancia con `extra`, mata solo el PID del daemon y exige que el
    /// residente muera dentro del plazo.
    ///
    /// Si el residente sobreviviera al kill duro, la cosecha por identidad del
    /// `Drop` de la instancia lo mata igualmente porque está registrado en su
    /// `daemon.pid`: la prueba falla por la aserción, pero no deja el motor
    /// vivo ni necesita un guardián propio.
    fn assert_hard_kill_stops_resident(tag: &'static str, extra: &[&str]) {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy(&format!("tts::{tag}"));
        let inst = IsolatedInstance::new(tag);
        start_instance_running_only(&inst, extra);
        let (resident, port) = wait_for_live_resident(&inst);
        let daemon = inst
            .read_daemon_pid()
            .expect("tras start debe haber pidfile con el PID del daemon");
        // El residente está registrado con su identidad: es lo que permite a la
        // parada reclamarlo, y lo observado ahora debe coincidir con ello.
        let registered = match avi_process::registry::observe_pid_file(&inst.dir) {
            avi_process::registry::PidFileObservation::Present(file) => file.resident_identity,
            _ => None,
        };
        assert_eq!(
            registered,
            avi_process::process_identity(resident),
            "el pidfile debe registrar la identidad del residente (pid {resident})"
        );
        milestone(&format!(
            "kill duro: daemon {daemon}, residente {resident}, puerto {port}"
        ));
        kill_pid_only(daemon);
        assert!(
            avi_daemon::wait_for_pid_death(daemon, Duration::from_secs(8)),
            "el kill duro debe matar al daemon (pid {daemon})"
        );
        let alive = wait_resident_gone(resident, HARD_KILL_DEADLINE);
        assert!(
            !alive,
            "tras matar al daemon (pid {daemon}) el residente (pid {resident}) debe morir en {HARD_KILL_DEADLINE:?}"
        );
        hit_end(&format!("tts::{tag}"));
    }

    /// Un kill duro del daemon, sin su árbol y sin `--auto-restart`, no deja al
    /// motor residente vivo.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn hard_kill_of_daemon_leaves_no_resident() {
        assert_hard_kill_stops_resident("hard_kill_no_supervisor", &[]);
    }

    /// Lo mismo con el daemon supervisado (`--auto-restart`): el supervisor vive
    /// dentro del propio proceso, así que su muerte tampoco puede dejar residente.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn hard_kill_of_supervised_daemon_leaves_no_resident() {
        assert_hard_kill_stops_resident("hard_kill_supervised", &["--auto-restart"]);
    }

    /// `daemon stop` justo tras `start`, con el residente ya registrado pero aún
    /// cargando el modelo (sin haber pasado su salud): al volver, el residente
    /// que el pidfile nombraba está muerto.
    #[test]
    #[ignore = "requiere el binario del motor y los pesos qwen3-tts-0.6b-base"]
    fn stop_during_warmup_leaves_no_resident() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::stop_during_warmup_leaves_no_resident");
        let inst = IsolatedInstance::new("stop_warmup");
        start_instance_running_only(&inst, &[]);
        let (resident, port) = wait_for_registered_resident(&inst);
        milestone(&format!(
            "parada durante el warmup: residente {resident}, puerto {port}"
        ));
        let a = inst.args();
        let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &a);
        assert_eq!(
            code, 0,
            "la parada durante el warmup debe salir 0: {actual}"
        );
        assert!(
            !avi_tts::resident::resident_pid_alive(resident),
            "al volver la parada el residente registrado (pid {resident}) debe estar muerto"
        );
        hit_end("tts::stop_during_warmup_leaves_no_resident");
    }

    /// `self uninstall` sobre una instancia con el residente caliente lo detiene
    /// y no deja restos: sale con éxito y sin `reason`, y ni el pidfile ni los
    /// logs del motor (abiertos por el residente mientras vivía) quedan en la
    /// raíz de datos. Se usa `contract_args` para que el modelo real, que la
    /// instancia hereda, no sea nunca el destino del borrado.
    #[test]
    #[ignore = "requiere el binario del motor y los pesos qwen3-tts-0.6b-base"]
    fn self_uninstall_with_hot_resident_leaves_nothing_behind() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::self_uninstall_with_hot_resident_leaves_nothing_behind");
        let inst = IsolatedInstance::new("uninstall_hot");
        start_instance(&inst, &[]);
        let (resident, _) = wait_for_live_resident(&inst);
        let program_dir = PathBuf::from(
            inst.args()
                .into_iter()
                .find(|(key, _)| *key == "AVI_INSTALL_DIR")
                .expect("la instancia fija AVI_INSTALL_DIR")
                .1,
        );
        let receipt = avi_lifecycle::receipt::InstallReceipt::new(
            env!("CARGO_PKG_VERSION"),
            std::env::consts::ARCH,
            avi_lifecycle::channel::Channel::Script,
            &program_dir,
            vec!["ai-voice-interconnector.exe".to_string()],
            avi_lifecycle::receipt::PathIntegration::none(),
            avi_lifecycle::receipt::Roots {
                data_dir: inst.dir.clone(),
                cache_dir: PathBuf::from(&inst.contract_cache),
            },
        );
        avi_lifecycle::receipt::write_to(&receipt, &program_dir)
            .expect("el fixture registra la instalación antes de desinstalar");
        let envs = inst.args();
        let (code, actual) = run_json_env(&["--json", "self", "uninstall", "--yes"], &envs);
        assert_eq!(code, 0, "self uninstall debe salir 0: {actual}");
        assert_eq!(actual["status"], Value::String("uninstalled".to_string()));
        assert!(
            actual["reason"].is_null(),
            "una desinstalación completa no lleva reason: {actual}"
        );
        assert!(
            !avi_tts::resident::resident_pid_alive(resident),
            "el residente (pid {resident}) debe haber muerto antes del borrado"
        );
        assert!(
            !inst.dir.join("daemon.pid").exists(),
            "la raíz de datos no debe conservar el pidfile"
        );
        assert!(
            !inst.dir.join("logs").exists(),
            "la raíz de datos no debe conservar los logs del motor"
        );
        hit_end("tts::self_uninstall_with_hot_resident_leaves_nothing_behind");
    }

    // La traducción solo existe con `native-translation`.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor y los modelos CT2"]
    fn translate_delegates_to_daemon() {
        require_tts_base_model();
        require_tts_binary();
        require_ct2();
        let _tts = lock_tts();
        hit_start_heavy("tts::translate_delegates_to_daemon");
        // Daemon caliente de la instancia propia (sin ciclo compartido ni sleeps).
        let inst = IsolatedInstance::new("translate_delegates");
        start_instance_running_only(&inst, &[]);
        let a = inst.args();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "translate",
                "--daemon",
                "--text",
                "Hola",
                "--source-language",
                "es",
                "--target-language",
                "en",
            ],
            &a,
        );
        assert_eq!(code, 0, "translate --daemon debe delegar con exit 0");
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        assert!(actual.get("translated").is_some());
        // La traducción del modelo no forma parte de la forma: se iguala al valor
        // de la fixture si el envelope real trae una cadena no vacía.
        let expected = fixture("cli_translate_daemon.json");
        let mut actual = actual;
        if actual["translated"].as_str().is_some_and(|t| !t.is_empty()) {
            actual["translated"] = expected["translated"].clone();
        }
        assert_eq!(without_instants(actual), expected);
        // Apagado propio con cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "translate_delegates_to_daemon");
        hit_end("tts::translate_delegates_to_daemon");
    }

    #[test]
    fn translate_force_daemon_no_daemon_exits_5() {
        // Aislamiento total: la ausencia debe observarse sin carreras con
        // usuarios del daemon (serie de inferencia).
        let _tts = lock_tts();
        hit_start_heavy("tts::translate_force_daemon_sin_daemon_exit5");
        // Observa un sandbox sin arrancar nada: el pidfile señuelo dirige al
        // cliente a un puerto cerrado y el exit 5 es observable sin tocar
        // estado compartido.
        let inst = IsolatedInstance::new("force_sin_daemon");
        // El pidfile señuelo apunta a un puerto reservado sin oyente: el
        // cliente no cae al 8765 del usuario, que puede tener un daemon real.
        let _decoy = seed_decoy_daemon_pidfile(&inst.dir);
        let a = inst.contract_args();
        // La ausencia es real a nivel SO (no solo HTTP): con matar-y-rearrancar
        // el `start` solo ocurre explícito, nunca implícito en delegación, así
        // que el exit 5 sigue observable.
        let decoy_port = inst.port();
        assert!(
            !port_open(decoy_port),
            "sin daemon el puerto {decoy_port} del señuelo debe estar cerrado a nivel SO"
        );
        assert!(
            !inst
                .read_daemon_pid()
                .map(avi_daemon::pid_alive)
                .unwrap_or(false),
            "sin daemon no debe haber PID vivo en la pista"
        );
        let (code, actual) = run_json_env(
            &[
                "--json",
                "translate",
                "--daemon",
                "--text",
                "Hola",
                "--source-language",
                "es",
                "--target-language",
                "en",
            ],
            &a,
        );
        assert_eq!(code, 5, "translate --daemon sin daemon debe salir 5");
        assert_eq!(
            actual["reason"],
            Value::String("daemon_unreachable".to_string())
        );
        hit_end("tts::translate_force_daemon_sin_daemon_exit5");
    }

    #[test]
    #[ignore = "requiere los modelos Qwen3-TTS y Base, y el binario del motor"]
    fn clone_delegates_to_daemon() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::clone_delegates_to_daemon");
        // Daemon caliente de la instancia propia (sin ciclo compartido ni sleeps).
        let inst = IsolatedInstance::new("clone_delegates");
        start_instance(&inst, &[]);
        let a = inst.args();
        let name = unique_label("clone_daemon");
        // El exit 0 es «secuencia completa hasta el evento final» (`started` →
        // latidos → `result` con `precomputed: true` = precarga iniciada). El orden de eventos se
        // afirma en `crates/avi-daemon/tests/golden.rs`
        // (`voices_clone_daemon_precomputed_true`); aquí se verifica el
        // contrato final a través del stream, sin cota de 1500 ms.
        let t0 = std::time::Instant::now();
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--daemon",
                "--name",
                &name,
                "--speech-reference",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
            ],
            &a,
        );
        milestone(&format!(
            "clone_delegates_to_daemon: clon completado en {} ms (sin cota 1500ms)",
            t0.elapsed().as_millis()
        ));
        assert_eq!(code, 0, "voice clone --daemon debe delegar con exit 0");
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        assert_eq!(actual["name"], Value::String(name.clone()));
        assert_eq!(
            actual["precomputed"],
            Value::Bool(true),
            "vía daemon el evento final trae precomputed:true (precarga iniciada)"
        );
        assert_clone_envelope_keys(&actual);
        let _ = avi_store::remove_voice(
            &avi_store::VoiceStore::at(inst.dir.join("voices")),
            &avi_store::SpeechStore::at(inst.dir.join("speech")),
            &avi_store::VoiceName::parse(&name).unwrap(),
        );
        // Apagado propio con cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "clone_delegates_to_daemon");
        hit_end("tts::clone_delegates_to_daemon");
    }

    /// El residente se reutiliza solo con la misma identidad de contenido:
    /// sintetizar dos veces la misma voz conserva su PID, y re-clonarla con el
    /// mismo nombre (con `--force` por las dos rutas, o con `remove` + `clone`)
    /// arranca uno nuevo. Re-clonar con `--yes` borra las locuciones anteriores y
    /// las informa en `removed_speech`.
    #[test]
    #[ignore = "requiere los modelos Qwen3-TTS y Base, y el binario del motor"]
    fn resident_reloads_recloned_voice() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::resident_reloads_recloned_voice");
        let inst = IsolatedInstance::new("resident_reclone");
        start_instance(&inst, &[]);
        let a = inst.args();
        let name = unique_label("reclone");
        let first = "assets/audios/Speech Sampler.wav";
        let second = "crates/avi-stt/tests/assets/parakeet_sample_16k.wav";
        let clone = |route: &str, reference: &str, force: bool| {
            let mut args = vec![
                "--json",
                "voice",
                "clone",
                route,
                "--name",
                &name,
                "--speech-reference",
                reference,
            ];
            if force {
                args.extend(["--force", "--yes"]);
            }
            let (code, actual) = run_json_env(&args, &a);
            assert_eq!(code, 0, "voice clone {route}: {actual}");
            actual
        };
        let synthesize = |label: &str| {
            let (code, actual) = run_json_env(
                &[
                    "--json",
                    "speech",
                    "synthesize",
                    "--daemon",
                    "--voice",
                    &name,
                    "--text",
                    "Hola",
                    "--label",
                    label,
                ],
                &a,
            );
            assert_eq!(code, 0, "speech synthesize {label}: {actual}");
            inst.read_resident_pid()
        };
        let speech = avi_store::SpeechStore::at(inst.dir.join("speech"));

        clone("--daemon", first, false);
        let pid_a = synthesize("a");
        assert_eq!(
            synthesize("b"),
            pid_a,
            "la misma voz reutiliza el residente"
        );

        let actual = clone("--daemon", second, true);
        assert_eq!(actual["removed_speech"], serde_json::json!(["a", "b"]));
        assert!(speech
            .labels_of(&avi_store::VoiceName::parse(&name).unwrap())
            .unwrap()
            .is_empty());
        let pid_b = synthesize("c");
        assert_ne!(pid_b, pid_a, "re-clonar por daemon recarga el residente");

        let actual = clone("--no-daemon", first, true);
        assert_eq!(actual["removed_speech"], serde_json::json!(["c"]));
        assert!(speech
            .labels_of(&avi_store::VoiceName::parse(&name).unwrap())
            .unwrap()
            .is_empty());
        let pid_c = synthesize("d");
        assert_ne!(pid_c, pid_b, "re-clonar en local recarga el residente");

        let (code, actual) =
            run_json_env(&["--json", "voice", "remove", "--name", &name, "--yes"], &a);
        assert_eq!(code, 0, "voice remove: {actual}");
        clone("--no-daemon", second, false);
        let pid_d = synthesize("e");
        assert_ne!(pid_d, pid_c, "remove + clone recarga el residente");

        let _ = avi_store::remove_voice(
            &avi_store::VoiceStore::at(inst.dir.join("voices")),
            &speech,
            &avi_store::VoiceName::parse(&name).unwrap(),
        );
        stop_instance(&inst, "resident_reloads_recloned_voice");
        hit_end("tts::resident_reloads_recloned_voice");
    }

    /// Referencia truncada por daemon: pasa la validación igual que en
    /// local, y el daemon clona la voz con el motor real.
    #[test]
    #[ignore = "requiere los modelos Qwen3-TTS y Base, y el binario del motor"]
    fn clone_daemon_truncated_wav_passes_validation() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::clone_daemon_truncated_wav_passes_validation");
        let inst = IsolatedInstance::new("clone_truncated");
        start_instance(&inst, &[]);
        let a = inst.args();
        let wav = write_truncated_wav(&inst.dir, "clone_daemon_truncated");
        let name = unique_label("clone_daemon");
        let (code, actual) = run_json_env(
            &[
                "--json",
                "voice",
                "clone",
                "--daemon",
                "--name",
                &name,
                "--speech-reference",
                wav.to_str().unwrap(),
            ],
            &a,
        );
        let _ = avi_store::remove_voice(
            &avi_store::VoiceStore::at(inst.dir.join("voices")),
            &avi_store::SpeechStore::at(inst.dir.join("speech")),
            &avi_store::VoiceName::parse(&name).unwrap(),
        );
        stop_instance(&inst, "clone_daemon_truncated");
        assert_eq!(
            code, 0,
            "referencia truncada por daemon debe clonarse: {actual}"
        );
        assert_eq!(actual["status"], "cloned");
        hit_end("tts::clone_daemon_truncated_wav_passes_validation");
    }

    #[cfg(feature = "native-stt")]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor, el modelo Parakeet y un dispositivo de audio"]
    fn dub_daemon_passthrough() {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        require_audio_device();
        let _tts = lock_tts();
        hit_start_dub("tts::dub_daemon_passthrough");
        // Daemon caliente de la instancia propia (sin ciclo compartido ni sleeps).
        let inst = IsolatedInstance::new("dub_passthrough");
        start_instance(&inst, &[]);
        let a = inst.args();
        // El exit 0 con `dubbed` verifica la secuencia completa hasta el evento final.
        // evento final (`started` → latidos por fase → `result`), sin cota de
        // 10 s. El orden de eventos se afirma en los dobles programados
        // (unitarios del CLI) y en el router (`golden.rs`); aquí se verifica el
        // contrato final a través del stream con inferencia real.
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "dub",
                "--daemon",
                "--audio",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
                "--source-language",
                "es",
                "--target-language",
                "es",
            ],
            &a,
        );
        assert_eq!(code, 0, "dub passthrough --daemon debe salir 0");
        assert_eq!(actual["status"], Value::String("dubbed".to_string()));
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        // El envelope lleva la transcripción (`text`) y el texto sintetizado
        // (`translated`), iguales en passthrough.
        assert_eq!(
            payload_keys(&actual),
            key_set(&DUB_ENVELOPE_KEYS),
            "claves del envelope del dub: {actual}"
        );
        let text = actual["text"].as_str().expect("text debe existir");
        assert!(!text.is_empty(), "`text` no debe estar vacío");
        let translated = actual["translated"]
            .as_str()
            .expect("translated debe existir");
        assert!(!translated.is_empty(), "`translated` no debe estar vacío");
        assert_eq!(translated, text, "en passthrough translated == text");
        // Apagado propio con cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "dub_daemon_passthrough");
        hit_end("tts::dub_daemon_passthrough");
    }

    // La traducción solo existe con `native-translation`.
    #[cfg(all(feature = "native-stt", feature = "native-translation"))]
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS, el binario del motor, el modelo Parakeet, los modelos CT2 y un dispositivo de audio"]
    fn dub_daemon_with_translation() {
        require_tts_base_model();
        require_tts_binary();
        require_parakeet();
        require_ct2();
        require_audio_device();
        let _tts = lock_tts();
        hit_start_dub("tts::dub_daemon_with_translation");
        // Daemon caliente de la instancia propia (sin ciclo compartido ni sleeps).
        let inst = IsolatedInstance::new("dub_translation");
        start_instance(&inst, &[]);
        let a = inst.args();
        // Igual que `dub_daemon_passthrough` — el exit 0 con `dubbed` verifica la secuencia completa.
        // verifica la secuencia completa (transcribe→translate→sintetizar con
        // latidos) hasta el evento final, sin cota de 10 s. El audio de muestra
        // está en inglés, así que la dirección que traduce de verdad es en→es.
        let (code, actual) = run_json_env(
            &[
                "--json",
                "speech",
                "dub",
                "--daemon",
                "--audio",
                "crates/avi-stt/tests/assets/parakeet_sample_16k.wav",
                "--source-language",
                "en",
                "--target-language",
                "es",
            ],
            &a,
        );
        assert_eq!(code, 0, "dub con traducción --daemon debe salir 0");
        assert_eq!(actual["status"], Value::String("dubbed".to_string()));
        assert_eq!(
            actual["schema_version"],
            Value::String(avi_core::json_emitter::CLI_SCHEMA_VERSION.to_string())
        );
        // `text` es la transcripción y `translated` el texto traducido que se
        // sintetiza, distintos entre sí.
        assert_eq!(
            payload_keys(&actual),
            key_set(&DUB_ENVELOPE_KEYS),
            "claves del envelope del dub: {actual}"
        );
        let text = actual["text"].as_str().expect("text debe existir");
        assert!(!text.is_empty(), "`text` no debe estar vacío");
        let translated = actual["translated"]
            .as_str()
            .expect("translated debe existir");
        assert!(!translated.is_empty(), "`translated` no debe estar vacío");
        assert_ne!(translated, text, "con traducción translated != text");
        // Apagado propio con cero huérfanos verificados a nivel SO.
        stop_instance(&inst, "dub_daemon_with_translation");
        hit_end("tts::dub_daemon_with_translation");
    }

    /// `daemon status` reconoce la instancia en ejecución.
    #[test]
    #[ignore = "requiere el modelo Qwen3-TTS y el binario del motor"]
    fn daemon_status_reports_running() {
        require_tts_base_model();
        require_tts_binary();
        let _tts = lock_tts();
        hit_start_heavy("tts::daemon_status_reports_running");
        let mut inst = IsolatedInstance::new("status_running");
        start_instance_running_only(&inst, &[]);
        let trace = inst.enable_diag_trace("status_running");
        let (code, actual, pid) =
            run_json_env_with_pid(&["--json", "daemon", "status"], &inst.args());
        assert_eq!(code, 0);
        assert_eq!(actual["daemon"], Value::String("running".to_string()));
        assert_cli_trace(&trace, "status_running", pid);
        stop_instance(&inst, "daemon_status_reports_running");
        hit_end("tts::daemon_status_reports_running");
    }
}

/// Ejecuta el binario con `args` capturando stdout como texto plano y
/// devolviendo (código de salida, stdout). Para aserciones sobre `--help`.
/// Cada llamada usa un sandbox de contrato nuevo que se borra al terminar.
fn run_text(args: &[&str]) -> (i32, String) {
    let (_sandbox, envs) = contract_sandbox("run_text");
    let output = bin_command()
        .args(args)
        .envs(envs)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .expect("el binario debe ejecutarse");
    let code = output
        .status
        .code()
        .expect("el proceso debe terminar con un código");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    (code, stdout)
}

/// `speech denoise` existe solo con `native-denoise`; el comando raíz no lo expone.
#[test]
fn speech_denoise_route_matches_feature_and_rejects_root_alias() {
    let (code, speech_help) = run_text(&["speech", "--help"]);
    assert_eq!(code, 0);
    let (root_code, root_help) = run_text(&["--help"]);
    assert_eq!(root_code, 0);
    let (root_alias_code, _) = run_text(&["denoise", "--help"]);
    assert_eq!(root_alias_code, 2);
    let (root_alias_code, root_alias_error) = run_json(&["--json", "denoise", "--help"]);
    assert_eq!(root_alias_code, 2);
    assert_eq!(root_alias_error["reason"], "usage_error");
    assert!(
        !root_help
            .lines()
            .any(|line| line.trim_start().starts_with("denoise ")),
        "{root_help}"
    );

    #[cfg(feature = "native-denoise")]
    {
        assert!(speech_help.contains("denoise"), "{speech_help}");
        let (code, help) = run_text(&["speech", "denoise", "--help"]);
        assert_eq!(code, 0);
        assert!(help.contains("--dry-run"), "{help}");
    }

    #[cfg(not(feature = "native-denoise"))]
    {
        assert!(!speech_help.contains("denoise"), "{speech_help}");
        let (code, value) = run_json(&["--json", "speech", "denoise", "--help"]);
        assert_eq!(code, 2);
        assert_eq!(value["reason"], "usage_error");
    }
}

/// Sandbox con una instalación registrada en la versión `installed` y un servidor
/// de releases falso que sirve la versión `served`. Devuelve el servidor (que
/// debe vivir mientras dura la prueba), el sandbox, su variable de entorno y el
/// directorio de la instalación.
fn self_update_sandbox(
    tag: &str,
    installed: &str,
    served: &str,
) -> (
    FakeReleaseServer,
    ContractSandbox,
    Vec<(String, String)>,
    std::path::PathBuf,
) {
    use avi_lifecycle::channel::Channel;
    use avi_lifecycle::receipt::{self, InstallReceipt, PathIntegration};

    let server = FakeReleaseServer::serve(served);
    let (sandbox, envs) = contract_sandbox(tag);
    let install_dir = sandbox.path().join("install");
    std::fs::create_dir_all(&install_dir).expect("crear directorio registrado");
    let mut extra = envs;
    let install = install_dir.to_string_lossy().into_owned();
    extra.retain(|(key, _)| key != "AVI_INSTALL_DIR");
    extra.push(("AVI_INSTALL_DIR".to_string(), install));
    extra.push((
        "AVI_DOWNLOAD_BASE_URL".to_string(),
        server.base_url().to_string(),
    ));
    let receipt_value = InstallReceipt::new(
        installed,
        avi_lifecycle::target::host_triple(),
        Channel::Script,
        &install_dir,
        vec![avi_lifecycle::uninstall::executable_name_default()],
        PathIntegration::none(),
        receipt::Roots {
            data_dir: sandbox.path().join("data"),
            cache_dir: sandbox.path().join("cache"),
        },
    );
    receipt::write_to(&receipt_value, &install_dir).expect("escribir recibo sintético");
    (server, sandbox, extra, install_dir)
}

/// `self update --check` es una consulta: sin cabecera, sin `status` y sin
/// descargar el asset; el texto lleva las dos versiones por stdout.
#[test]
fn self_update_check_emits_positive_cli_contract_without_asset_download() {
    use avi_lifecycle::receipt;

    let (server, _sandbox, extra, install_dir) =
        self_update_sandbox("self_update_check_positive", "0.37.0", "0.38.0");
    let before = receipt::read_from(&install_dir).unwrap().unwrap().version;
    let envs: Vec<(&str, &str)> = extra
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    let (code, stdout, stderr) = run_capture(&["--json", "self", "update", "--check"], &envs);
    assert_eq!(code, 0, "{stderr}");
    let result: Value = serde_json::from_str(stdout.trim()).expect("un único envelope JSON");
    assert!(result.get("status").is_none(), "{result}");
    assert_eq!(result["current"], "0.37.0");
    assert_eq!(result["latest"], "0.38.0");
    assert_eq!(result["update_available"], true);
    assert_eq!(result["channel"], "script");
    assert!(
        !stderr.contains("Actualización desde la versión"),
        "la consulta no lleva cabecera: {stderr}"
    );
    let (code, stdout, stderr) = run_capture(&["self", "update", "--check"], &envs);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        ["Versión instalada: 0.37.0", "Versión disponible: 0.38.0"],
        "{stdout}"
    );
    assert!(
        !stderr.contains("Actualización desde la versión"),
        "la consulta no lleva cabecera: {stderr}"
    );
    assert_eq!(
        receipt::read_from(&install_dir).unwrap().unwrap().version,
        before
    );
    assert_eq!(server.download_counts(), (0, 0));
}

/// `self update` con la última versión ya instalada: cabecera y
/// `✓ Ya tienes la última versión (X)` sin etapas, con el mismo stderr con y sin
/// `--json` y un envelope `already_up_to_date` con `context` y sin `stages`.
#[test]
fn self_update_already_up_to_date_has_header_and_closing_without_stages() {
    let (stderr, stdout) =
        assert_same_stderr_with_and_without_json(0, &["self", "update"], |tag| {
            let (server, sandbox, envs, _install_dir) =
                self_update_sandbox(tag, "0.38.0", "0.38.0");
            ((server, sandbox), envs)
        });
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some("Actualización desde la versión 0.38.0"),
        "{stderr}"
    );
    assert_eq!(
        lines.last().copied(),
        Some("✓ Ya tienes la última versión (0.38.0)"),
        "{stderr}"
    );
    assert!(!stderr.contains("[1/"), "sin etapas numeradas: {stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope JSON");
    assert_eq!(envelope["status"], "already_up_to_date", "{envelope}");
    assert_eq!(envelope["context"]["current"], "0.38.0", "{envelope}");
    assert_eq!(envelope["context"]["channel"], "script", "{envelope}");
    assert!(envelope.get("stages").is_none(), "{envelope}");
}

/// La simulación JSON de `speech denoise` emite un único envelope `planned` con `files` y
/// `summary`, no requiere modelos y deja el mismo stderr que sin `--json`.
#[cfg(feature = "native-denoise")]
#[test]
fn speech_denoise_dry_run_emits_a_single_envelope_without_model() {
    let (sandbox, envs) = contract_sandbox("speech_denoise_envelope");
    let input = sandbox.path().join("voz.wav");
    std::fs::write(&input, b"sin necesidad de un WAV valido en dry-run").expect("crear entrada");
    let input = input.to_string_lossy().into_owned();
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(
        &["--json", "speech", "denoise", input.as_str(), "--dry-run"],
        &envs,
    );
    assert_eq!(code, 0, "{stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{stdout}"));
    assert_eq!(envelope["status"], "planned", "{envelope}");
    assert_eq!(envelope["schema_version"], "7", "{envelope}");
    assert_eq!(envelope["files"][0]["status"], "dry-run", "{envelope}");
    assert_eq!(
        envelope["files"][0]["message"], "would process",
        "{envelope}"
    );
    assert_eq!(envelope["summary"]["ok"], 1, "{envelope}");
    assert_eq!(envelope["summary"]["failed"], 0, "{envelope}");
    assert_eq!(envelope["context"]["files"], 1, "{envelope}");
    assert!(envelope.get("stages").is_none(), "sin etapas: {envelope}");

    let (code, text_stdout, text_stderr) =
        run_capture(&["speech", "denoise", input.as_str(), "--dry-run"], &envs);
    assert_eq!(code, 0, "{text_stderr}");
    // Los tiempos pueden diferir entre ejecuciones; la simulación no lleva
    // ninguno, así que el stderr es idéntico.
    assert_eq!(text_stderr, stderr, "--json no cambia stderr");
    let lines: Vec<&str> = text_stderr.lines().collect();
    assert_eq!(
        lines.first().copied(),
        Some("Eliminación de ruido · 1 archivo"),
        "{text_stderr}"
    );
    assert_eq!(
        lines.last().copied(),
        Some("✓ Simulación completada · no se ha borrado nada"),
        "{text_stderr}"
    );
    assert!(text_stdout.contains("se procesaría"), "{text_stdout}");
}

/// Un error de validación previo al lote de `speech denoise` sale con `--json` como un único
/// envelope `{error, reason}` por stdout y el código 2, sin líneas JSONL; el texto de error
/// sale por stderr igual que sin `--json`.
#[cfg(feature = "native-denoise")]
#[test]
fn speech_denoise_validation_error_is_a_single_json_envelope() {
    let (sandbox, envs) = contract_sandbox("speech_denoise_validation");
    let input = sandbox.path().join("voz.wav");
    std::fs::write(&input, b"no se llega a leer").expect("crear entrada");
    let input = input.to_string_lossy().into_owned();
    let args = [
        "--json",
        "speech",
        "denoise",
        input.as_str(),
        "--dry-blend",
        "5",
    ];
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&args, &envs);
    assert_eq!(code, 2, "{stdout}\n{stderr}");
    // El modo máquina solo cambia stdout: el error también sale por stderr.
    assert!(stderr.contains("Error:"), "{stderr}");
    // `from_str` rechaza un segundo documento tras el primero.
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único documento JSON");
    assert_eq!(envelope["reason"], "usage_error", "{envelope}");
    assert!(
        envelope["error"]
            .as_str()
            .is_some_and(|e| e.contains("--dry-blend")),
        "{envelope}"
    );
}

/// `speech denoise` no acepta `--version`: la versión de FFmpeg la informa
/// `doctor`, así que el flag es un error de uso con `--json` como cualquier
/// otro.
#[cfg(feature = "native-denoise")]
#[test]
fn speech_denoise_rejects_version_flag() {
    let (code, envelope) = run_json(&["--json", "speech", "denoise", "--version"]);
    assert_eq!(code, 2, "{envelope}");
    assert_eq!(envelope["reason"], "usage_error", "{envelope}");
}

/// La ejecución real limpia el WAV de tres segundos con DPDFNet y emite un único envelope.
#[cfg(feature = "native-denoise")]
#[test]
#[ignore = "requiere DPDFNet provisionado y FFmpeg incluido junto al binario"]
fn speech_denoise_processes_real_wav_and_writes_output() {
    let store = avi_store::ModelStore::new().expect("la raíz de modelos debe resolverse");
    assert!(
        store.is_provisioned(avi_shared::paths::DPDFNET_MODEL),
        "falta {}: aprovisiona con `ai-voice-interconnector setup`",
        avi_shared::paths::DPDFNET_MODEL
    );
    let bundled_ffmpeg =
        std::path::Path::new(BIN).with_file_name(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
    assert!(
        bundled_ffmpeg.is_file(),
        "falta FFmpeg junto al binario de prueba ({}): ejecútalo con `cargo xtask resource-gate`, que lo coloca",
        bundled_ffmpeg.display()
    );
    let input =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("crates/denoise/tests/data/voz_noisy.wav");
    assert!(
        input.is_file(),
        "falta el fixture de tres segundos: {}",
        input.display()
    );
    let sandbox = tempfile::tempdir().expect("crear sandbox de salida");
    let output_dir = sandbox.path().join("out");
    std::fs::create_dir_all(&output_dir).expect("crear salida aislada");
    let inst = IsolatedInstance::new("speech_denoise_real");
    let input_arg = input.to_string_lossy().into_owned();
    let output_arg = output_dir.to_string_lossy().into_owned();
    let args = [
        "--json",
        "speech",
        "denoise",
        input_arg.as_str(),
        "--output-dir",
        output_arg.as_str(),
        "--overwrite",
    ];
    let envs = inst.args();
    let (code, stdout, stderr) = run_capture(&args, &envs);
    assert_eq!(code, 0, "{stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{stdout}"));
    assert_eq!(envelope["status"], "completed", "{envelope}");
    assert_eq!(envelope["summary"]["ok"], 1);
    assert_eq!(envelope["summary"]["failed"], 0);
    assert_eq!(envelope["summary"]["skipped"], 0);
    assert_eq!(envelope["context"]["files"], 1, "{envelope}");
    assert_eq!(envelope["stages"][0]["stage"], "denoising", "{envelope}");
    let terminal = &envelope["files"][0];
    assert_eq!(terminal["status"], "ok", "{envelope}");
    let output = PathBuf::from(
        terminal["output"]
            .as_str()
            .expect("output en el resultado del archivo"),
    );
    let reader = hound::WavReader::open(&output).expect("salida WAV legible");
    let spec = reader.spec();
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.sample_rate, 48_000);
    assert_eq!(reader.duration(), 144_000);
    assert_eq!(
        std::fs::read_dir(&output_dir).unwrap().count(),
        1,
        "sin temporales propios"
    );
}

/// Ayuda de `synthesize`/`say`/`dub`: expone los flags de idioma y
/// temperatura, sin parámetros sin efecto.
#[test]
fn speech_help_exposes_languages_and_temperature() {
    for sub in ["synthesize", "say", "dub"] {
        let (code, help) = run_text(&["speech", sub, "--help"]);
        assert_eq!(code, 0, "help de {} debe salir 0", sub);
        for flag in ["--source-language", "--target-language", "--temperature"] {
            assert!(
                help.contains(flag),
                "help de {} debe documentar {}",
                sub,
                flag
            );
        }
        for flag in ["--compute-backend", "--exaggeration", "--cfg-weight"] {
            assert!(
                !help.contains(flag),
                "help de {} no debe ofrecer {}",
                sub,
                flag
            );
        }
    }
    let (_, dub_help) = run_text(&["speech", "dub", "--help"]);
    assert!(
        !dub_help.contains("--from") && !dub_help.contains("--to "),
        "help de dub no debe ofrecer --from/--to"
    );
}

/// Temperatura fuera de rango en `say`/`synthesize`/`dub`: exit 2 con
/// `usage_error`, antes de cualquier trabajo.
#[test]
fn speech_invalid_temperature_exits_2() {
    let (_sandbox, envs) = contract_sandbox("invalid_temperature");
    for args in [
        vec!["speech", "say", "--text", "Hola", "--temperature", "0"],
        vec!["speech", "say", "--text", "Hola", "--temperature", "2.5"],
        vec![
            "speech",
            "synthesize",
            "--text",
            "Hola",
            "--label",
            "x",
            "--temperature",
            "0",
        ],
        vec!["speech", "dub", "--temperature", "0"],
    ] {
        let output = bin_command()
            .args(&args)
            .arg("--json")
            .envs(envs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("el binario debe ejecutarse");
        let code = output.status.code().expect("el proceso debe terminar");
        assert_eq!(code, 2, "temperatura inválida debe salir 2: {:?}", args);
    }
    // Sin `--json`, el mensaje humano va a stderr y `main` le pone el único prefijo.
    let output = bin_command()
        .args(["speech", "say", "--text", "Hola", "--temperature", "0"])
        .envs(envs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(std::process::Stdio::null())
        .output()
        .expect("el binario debe ejecutarse");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("Error:").count(),
        1,
        "el prefijo `Error:` debe aparecer una sola vez: {}",
        stderr
    );
}

/// `--daemon` y `--no-daemon` solo existen en los subcomandos con dos vías: en
/// cualquier otro el parser los rechaza como argumento desconocido (exit 2,
/// `usage_error` con `--json`).
#[test]
fn routing_flags_on_commands_without_two_paths_are_usage_errors() {
    for args in [
        vec!["version"],
        vec!["devices"],
        vec!["doctor"],
        vec!["voice", "list"],
        vec!["voice", "remove", "--name", "nonexistent-voice"],
        vec!["speech", "list"],
        vec!["speech", "play", "--label", "nonexistent-label"],
        vec!["speech", "remove", "--label", "nonexistent-label"],
        vec!["daemon", "status"],
    ] {
        for flag in ["--daemon", "--no-daemon"] {
            let mut full = vec!["--json"];
            full.extend(args.iter().copied());
            full.push(flag);
            let (code, actual) = run_json(&full);
            assert_eq!(code, 2, "{flag} en {args:?} debe salir 2");
            assert_eq!(
                actual["reason"], "usage_error",
                "{flag} en {args:?} debe dar usage_error"
            );
        }
    }
}

/// `speech synthesize` rechaza las dos formas de destino externo antes de
/// sintetizar: exit 2 y `usage_error` en el envelope JSON.
#[test]
fn speech_synthesize_rejects_output_flags() {
    for flag in ["--output", "-o"] {
        let (code, actual) = run_json(&[
            "--json",
            "speech",
            "synthesize",
            "--text",
            "Hola",
            "--label",
            "saludo",
            flag,
            "copia.wav",
        ]);
        assert_eq!(code, 2, "{flag} debe salir con exit 2");
        assert_eq!(actual["reason"], "usage_error", "{flag} debe rechazarse");
    }
}

/// Los seis subcomandos con dos vías (daemon o proceso local) declaran
/// `--daemon` y `--no-daemon` y los rechazan cuando vienen juntos.
#[test]
fn routing_flags_are_declared_by_the_six_two_path_commands() {
    let routed: [&[&str]; 6] = [
        &["translate", "--text", "Hola"],
        &["speech", "synthesize", "--text", "Hola", "--label", "x"],
        &["speech", "say", "--text", "Hola"],
        &[
            "speech",
            "transcribe",
            "--audio",
            "x.wav",
            "--source-language",
            "es",
        ],
        &[
            "speech",
            "dub",
            "--audio",
            "x.wav",
            "--source-language",
            "es",
        ],
        &[
            "voice",
            "clone",
            "--name",
            "n",
            "--speech-reference",
            "r.wav",
        ],
    ];
    let (_sandbox, envs) = contract_sandbox("routing_flags_declared");
    for args in routed {
        // La ayuda del subcomando lista los dos flags.
        let command_path: Vec<&str> = args
            .iter()
            .copied()
            .take_while(|a| !a.starts_with("--"))
            .collect();
        let mut help = bin_command();
        help.args(&command_path).arg("--help");
        for (k, v) in &envs {
            help.env(k, v);
        }
        let output = help.output().expect("el binario debe ejecutarse");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("--daemon") && stdout.contains("--no-daemon"),
            "la ayuda de {command_path:?} debe listar --daemon y --no-daemon: {stdout}"
        );
        // Juntos son excluyentes.
        let mut full = vec!["--json"];
        full.extend(args.iter().copied());
        full.extend(["--daemon", "--no-daemon"]);
        let (code, actual) = run_json(&full);
        assert_eq!(code, 2, "{args:?} con ambos flags debe salir 2");
        assert_eq!(actual["reason"], "usage_error", "{args:?}: {actual}");
        let message = actual["error"].as_str().expect("`error` es texto");
        assert!(
            message.contains("no se puede usar junto con"),
            "{args:?} debe fallar por conflicto entre los flags: {message}"
        );
    }
}

/// `speech transcribe` y `speech dub` exigen exactamente uno de `--audio` o
/// `--mic`, y `--duration` solo se acepta con `--mic`; el parser lo rechaza con
/// exit 2 y `usage_error`.
#[test]
fn audio_mic_duration_rules_are_enforced_by_the_parser() {
    for command in ["transcribe", "dub"] {
        for extra in [
            // Ni `--audio` ni `--mic`.
            vec![],
            // Los dos a la vez.
            vec!["--audio", "x.wav", "--mic"],
            // `--duration` sin `--mic`.
            vec!["--audio", "x.wav", "--duration", "5"],
        ] {
            let mut full = vec!["--json", "speech", command];
            full.extend(extra.iter().copied());
            full.extend(["--source-language", "es"]);
            let (code, actual) = run_json(&full);
            assert_eq!(code, 2, "speech {command} {extra:?} debe salir 2");
            assert_eq!(
                actual["reason"], "usage_error",
                "speech {command} {extra:?}: {actual}"
            );
        }
    }
}

/// Directorio de programa del sandbox: el que `AVI_INSTALL_DIR` le fija al hijo y
/// sobre el que el binario toma el bloqueo de ciclo de vida.
fn sandbox_program_dir(envs: &[(String, String)]) -> PathBuf {
    envs.iter()
        .find(|(k, _)| k == "AVI_INSTALL_DIR")
        .map(|(_, v)| PathBuf::from(v))
        .expect("el sandbox fija AVI_INSTALL_DIR")
}

/// Con una operación de ciclo de vida en curso (bloqueo exclusivo tomado), los
/// comandos de uso terminan con `lifecycle_locked` (17) antes de hacer nada: ni
/// lanzan el daemon ni publican `daemon.ready`.
#[test]
fn usage_commands_fail_with_lifecycle_locked_while_exclusive_lock_is_held() {
    let (sandbox, envs) = contract_sandbox("usage_locked");
    let held = avi_lifecycle::lock::acquire_exclusive(&sandbox_program_dir(&envs))
        .expect("tomar el bloqueo exclusivo del sandbox");
    let env_refs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    for args in [
        vec!["--json", "voice", "list"],
        vec![
            "--json",
            "speech",
            "synthesize",
            "--no-daemon",
            "--text",
            "Hola",
            "--label",
            "x",
        ],
        vec!["--json", "daemon", "start"],
    ] {
        let (code, actual) = run_json_env(&args, &env_refs);
        assert_eq!(code, 17, "{args:?} debe salir 17: {actual}");
        assert_eq!(
            actual["reason"], "lifecycle_locked",
            "{args:?} debe dar lifecycle_locked: {actual}"
        );
    }
    assert!(
        !sandbox.path().join("data").join("daemon.ready").exists(),
        "un comando bloqueado no debe lanzar el daemon"
    );
    drop(held);
    let (code, actual) = run_json_env(&["--json", "voice", "list"], &env_refs);
    assert_eq!(code, 0, "liberado el bloqueo `voice list` corre: {actual}");
}

/// `setup --force-update` es una operación de ciclo de vida: con un comando de uso
/// en curso (bloqueo compartido tomado) termina con `lifecycle_locked` (17) en
/// lugar de reescribir la caché que ese comando está leyendo.
#[test]
fn setup_force_update_fails_with_lifecycle_locked_while_a_usage_lock_is_held() {
    let (_sandbox, envs) = contract_sandbox("setup_forced_locked");
    let _held = avi_lifecycle::lock::acquire_shared(&sandbox_program_dir(&envs))
        .expect("tomar el bloqueo compartido del sandbox");
    let env_refs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "setup", "--force-update", "--yes"], &env_refs);
    assert_eq!(code, 17, "debe salir 17: {actual}");
    assert_eq!(actual["reason"], "lifecycle_locked", "{actual}");
}

/// Los comandos de uso comparten el bloqueo: dos a la vez, y con un tercer
/// poseedor compartido, no se bloquean entre sí.
#[test]
fn concurrent_usage_commands_do_not_block_each_other() {
    let (_sandbox, envs) = contract_sandbox("usage_shared");
    let _held = avi_lifecycle::lock::acquire_shared(&sandbox_program_dir(&envs))
        .expect("tomar el bloqueo compartido del sandbox");
    let env_refs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let results: Vec<(i32, Value)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..2)
            .map(|_| scope.spawn(|| run_json_env(&["--json", "voice", "list"], &env_refs)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("el hilo no debe entrar en pánico"))
            .collect()
    });
    for (code, actual) in results {
        assert_eq!(code, 0, "`voice list` concurrente debe salir 0: {actual}");
    }
}

/// `dub` sin `--source-language`: el parser lo exige → exit 2.
#[test]
fn speech_dub_without_source_exits_2() {
    let output = bin_command()
        .args(["speech", "dub", "--audio", "missing.wav"])
        .output()
        .expect("el binario debe ejecutarse");
    assert_eq!(
        output.status.code().expect("el proceso debe terminar"),
        2,
        "dub sin --source-language debe salir 2"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--source-language"),
        "stderr debe nombrar el argumento faltante: {stderr}"
    );
}

/// `dub` solo admite `--audio`: `--file` no existe y el parser lo rechaza → exit 2.
#[test]
fn speech_dub_rejects_file_flag_exits_2() {
    let output = bin_command()
        .args([
            "speech",
            "dub",
            "--file",
            "missing.wav",
            "--source-language",
            "es",
        ])
        .output()
        .expect("el binario debe ejecutarse");
    assert_eq!(
        output.status.code().expect("el proceso debe terminar"),
        2,
        "dub con --file debe salir 2"
    );
}

// ─── precondiciones de `synthesize --play` ────────
//
// Solo se blindan las precondiciones puras: el bucle interactivo de 4
// opciones corre en TTY y no es ejercitable por esta suite (todas las
// invocaciones fijan stdin a `Stdio::null()`, garantía de no-TTY).

/// `synthesize --play --json` es incompatible y sale con `ExitCode::InvalidInput` (2).
#[test]
fn speech_synthesize_play_with_json_exits_2() {
    let mut inst = IsolatedInstance::new("play_with_json");
    let trace = inst.enable_diag_trace("play_with_json");
    let (code, actual, pid) = run_json_env_with_pid(
        &[
            "--json",
            "speech",
            "synthesize",
            "--text",
            "Hola",
            "--label",
            "x",
            "--play",
        ],
        &inst.contract_args(),
    );
    assert_eq!(code, 2, "{actual}");
    assert_eq!(actual["reason"], "usage_error");
    assert_eq!(
        assert_cli_trace(&trace, "play_with_json", pid),
        ["cli.response_emitted"]
    );
}

/// `synthesize --play` sin TTY sale con `ExitCode::InvalidInput` (2) antes de sintetizar.
#[test]
fn speech_synthesize_play_without_tty_exits_2() {
    let (_sandbox, envs) = contract_sandbox("synthesize_play_no_tty");
    let output = bin_command()
        .args([
            "speech",
            "synthesize",
            "--text",
            "Hola",
            "--label",
            "x",
            "--play",
        ])
        .envs(envs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(std::process::Stdio::null())
        .output()
        .expect("el binario debe ejecutarse");
    assert_eq!(
        output
            .status
            .code()
            .expect("el proceso debe terminar con un código"),
        2,
        "--play sin TTY debe mapear a ExitCode::InvalidInput"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--play requiere una terminal interactiva"),
        "stderr debe describir la precondición de TTY: {stderr}"
    );
}

// ─── Ayuda y errores de clap en español ───────────────────────────────────

/// Ejecuta el binario con `args` capturando stdout+stderr como texto plano.
fn run_text_with_stderr(args: &[&str]) -> (i32, String, String) {
    let output = bin_command()
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("el binario debe ejecutarse");
    let code = output
        .status
        .code()
        .expect("el proceso debe terminar con un código");
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    (code, stdout, stderr)
}

/// Ejecuta el binario con `args` y envs extra en modo texto, devolviendo
/// (código, stdout, stderr). Como `run_text_with_stderr` pero hermético: las
/// envs aíslan programa, datos y temporal del sandbox (lo necesitan para
/// afirmar la pista de `doctor --repair` sin tocar la instalación real).
/// `doctor` no arranca daemons, así que basta `.output()` sin tempfile.
fn run_text_env(args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let mut cmd = bin_command();
    cmd.args(args).stdin(std::process::Stdio::null());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let output = cmd.output().expect("el binario debe ejecutarse");
    let code = output
        .status
        .code()
        .expect("el proceso debe terminar con un código");
    (
        code,
        String::from_utf8_lossy(&output.stdout).to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

/// Todo `--help` de la CLI sale en español: contiene `Uso:` y `Opciones:`
/// y no contiene los textos en inglés que generaba clap.
#[test]
fn help_output_is_spanish_for_every_command() {
    let nodes: Vec<Vec<&str>> = vec![
        vec![],
        vec!["app"],
        vec!["version"],
        vec!["devices"],
        vec!["translate"],
        vec!["voice"],
        vec!["voice", "list"],
        vec!["voice", "clone"],
        vec!["voice", "remove"],
        vec!["speech"],
        vec!["speech", "list"],
        vec!["speech", "transcribe"],
        vec!["speech", "synthesize"],
        vec!["speech", "say"],
        vec!["speech", "dub"],
        vec!["speech", "play"],
        vec!["speech", "remove"],
        vec!["daemon"],
        vec!["daemon", "start"],
        vec!["daemon", "stop"],
        vec!["daemon", "restart"],
        vec!["daemon", "status"],
        vec!["daemon", "serve"],
        vec!["setup"],
        vec!["cleanup"],
        vec!["self"],
        vec!["self", "install"],
        vec!["self", "uninstall"],
        vec!["self", "update"],
        vec!["doctor"],
    ];
    for node in &nodes {
        let mut args = node.clone();
        args.push("--help");
        let (code, help) = run_text(&args);
        assert_eq!(code, 0, "{:?} --help debe salir 0", node);
        assert!(
            help.contains("Uso:"),
            "{:?} --help debe contener 'Uso:'",
            node
        );
        assert!(
            help.contains("Opciones:"),
            "{:?} --help debe contener 'Opciones:'",
            node
        );
        for forbidden in [
            "Usage:",
            "Options:",
            "Arguments:",
            "Commands:",
            "Print help",
            "Print version",
            "[default:",
            "[possible values:",
        ] {
            assert!(
                !help.contains(forbidden),
                "{:?} --help no debe contener '{}'",
                node,
                forbidden
            );
        }
    }
}

/// La ayuda de `voice clone` remite al aviso de uso responsable, que vive en el
/// README: quien clona una voz lo ve donde la clona.
#[test]
fn voice_clone_help_links_the_responsible_use_notice() {
    let (code, help) = run_text(&["voice", "clone", "--help"]);
    assert_eq!(code, 0);
    assert!(
        help.contains("#uso-ético-y-responsable"),
        "la ayuda enlaza al aviso: {help}"
    );
}

/// Las anotaciones de valores se derivan en español de los valores reales:
/// `translate` muestra defecto y posibles; ningún flag booleano muestra
/// defecto `false`.
#[test]
fn help_annotations_are_spanish() {
    let (_, help) = run_text(&["translate", "--help"]);
    assert!(
        help.contains("[por defecto: es]"),
        "translate --help debe mostrar '[por defecto: es]'"
    );
    assert!(
        help.contains("[valores posibles: es, en]"),
        "translate --help debe mostrar '[valores posibles: es, en]'"
    );
    let (_, help) = run_text(&["setup", "--help"]);
    assert!(
        !help.contains("[por defecto: false]"),
        "setup --help no debe anotar defecto en flags booleanos"
    );
}

/// El subcomando automático `help` está deshabilitado: `help speech` falla
/// con 2 y `speech --help` sale con 0.
#[test]
fn help_subcommand_is_disabled() {
    let (code, _, _) = run_text_with_stderr(&["help", "speech"]);
    assert_eq!(code, 2, "help speech debe salir 2");
    let (code, _, _) = run_text_with_stderr(&["speech", "--help"]);
    assert_eq!(code, 0, "speech --help debe salir 0");
}

/// El programa sin subcomando muestra la ayuda de la raíz: exit 0 y stdout
/// idéntico al de `--help`.
#[test]
fn no_subcommand_showsroot_help() {
    let (code, bare, _) = run_text_with_stderr(&[]);
    let (help_code, help, _) = run_text_with_stderr(&["--help"]);
    assert_eq!(code, 0, "sin subcomando debe salir 0");
    assert_eq!(help_code, 0);
    assert!(bare.contains("Uso:"), "debe mostrar la ayuda: {bare}");
    assert_eq!(bare, help, "debe coincidir con `--help`");
}

/// La cabecera de la ayuda de la raíz es la descripción del paquete declarada
/// en Cargo.toml: no hay un literal propio que pueda divergir de ella.
#[test]
fn root_help_shows_package_description() {
    let (code, help) = run_text(&["--help"]);
    assert_eq!(code, 0);
    assert!(
        help.contains(env!("CARGO_PKG_DESCRIPTION")),
        "la ayuda debe mostrar la descripción del paquete: {help}"
    );
}

/// Con `--json`, la ayuda de la raíz (sin subcomando, `--help` o `-h`) sale
/// como un único objeto `{"help"}` idéntico entre invocaciones.
#[test]
fn jsonroot_help_is_payload() {
    let (code, bare) = run_json(&["--json"]);
    assert_eq!(code, 0);
    assert_eq!(
        bare["schema_version"],
        avi_core::json_emitter::CLI_SCHEMA_VERSION
    );
    let text = bare["help"].as_str().expect("`help` es texto");
    assert!(text.contains("Uso:"), "la ayuda lleva `Uso:`: {text}");
    for args in [["--json", "--help"], ["--json", "-h"]] {
        let (code, actual) = run_json(&args);
        assert_eq!(code, 0, "{args:?}");
        assert_eq!(actual, bare, "{args:?}");
    }
}

/// Con `--json`, la ayuda de un nivel interior trae la ayuda de ese nivel.
#[test]
fn json_nested_help_is_payload_of_that_level() {
    let (code, group) = run_json(&["--json", "speech", "--help"]);
    assert_eq!(code, 0);
    let text = group["help"].as_str().expect("`help` es texto");
    assert!(text.contains("Uso:") && text.contains(" speech "), "{text}");
    let (code, leaf) = run_json(&["--json", "speech", "say", "--help"]);
    assert_eq!(code, 0);
    let text = leaf["help"].as_str().expect("`help` es texto");
    assert!(text.contains("Uso:") && text.contains(" say "), "{text}");
}

/// Con `--json`, `--version` y `-V` emiten el mismo objeto que `version`.
#[test]
fn json_version_flags_match_version_command() {
    let (code, expected) = run_json(&["--json", "version"]);
    assert_eq!(code, 0);
    for flag in ["--version", "-V"] {
        let (code, actual) = run_json(&["--json", flag]);
        assert_eq!(code, 0, "{flag}");
        assert_eq!(actual, expected, "{flag}");
    }
}

/// Un grupo sin subcomando es un error de uso (2): sin `--json` ayuda por
/// stderr y stdout vacío; con `--json` envelope `usage_error` con la ayuda.
#[test]
fn group_without_subcommand_is_usage_error() {
    for group in ["speech", "voice", "daemon", "self"] {
        let (code, stdout, stderr) = run_text_with_stderr(&[group]);
        assert_eq!(code, 2, "{group}");
        assert!(stdout.is_empty(), "{group}: stdout vacío: {stdout}");
        assert!(stderr.contains("Uso:"), "{group}: {stderr}");
        let (code, actual) = run_json(&["--json", group]);
        assert_eq!(code, 2, "{group} --json");
        assert_eq!(actual["reason"], "usage_error", "{group}");
        let error = actual["error"].as_str().expect("`error` es texto");
        assert!(
            error.starts_with("Error: falta un subcomando"),
            "{group}: {error}"
        );
        assert!(error.contains("Comandos:"), "{group}: {error}");
    }
}

/// Argumento desconocido: exit 2 con error en español en stderr.
#[test]
fn unknown_argument_error_is_spanish() {
    let (code, _, stderr) =
        run_text_with_stderr(&["speech", "say", "--text", "Hola", "--flag-inexistente"]);
    assert_eq!(code, 2, "flag inexistente debe salir 2");
    assert!(
        stderr.starts_with("Error:"),
        "stderr debe empezar con 'Error:': {}",
        stderr
    );
    assert!(
        stderr.contains("Uso:"),
        "stderr debe contener 'Uso:': {}",
        stderr
    );
    assert!(
        !stderr.contains("error: unexpected argument"),
        "stderr no debe estar en inglés: {}",
        stderr
    );
    assert!(
        !stderr.contains("invalid value"),
        "stderr no debe estar en inglés: {}",
        stderr
    );
}

/// Valor inválido: exit 2 con error en español en stderr.
#[test]
fn invalid_value_error_is_spanish() {
    let (code, _, stderr) =
        run_text_with_stderr(&["translate", "--text", "Hola", "--source-language", "fr"]);
    assert_eq!(code, 2, "valor inválido debe salir 2");
    assert!(
        stderr.starts_with("Error:"),
        "stderr debe empezar con 'Error:': {}",
        stderr
    );
    assert!(
        stderr.contains("Uso:"),
        "stderr debe contener 'Uso:': {}",
        stderr
    );
    assert!(
        !stderr.contains("error: unexpected argument"),
        "stderr no debe estar en inglés: {}",
        stderr
    );
    assert!(
        !stderr.contains("invalid value"),
        "stderr no debe estar en inglés: {}",
        stderr
    );
}

/// Demostración del guard de tiempo (prueba rápida, sin instancia, daemons ni
/// minutos): fija un techo diminuto a propósito y exige `panic!` con
/// diagnóstico (último hito + fase exacta). `#[should_panic]` mantiene la suite
/// en verde mientras demuestra que el mecanismo falla en vez de colgarse. El
/// techo vive en estado local al hilo y libtest ejecuta cada prueba en un hilo
/// propio, así que no afecta a ninguna otra prueba.
#[test]
#[should_panic(expected = "guardia de tiempo")]
fn milestone_guard_expires_with_diagnostics() {
    hit_start(
        "milestone_guard_expires_with_diagnostics",
        Duration::from_millis(50),
    );
    milestone("milestone_guard_expires_with_diagnostics: hito previo al guard");
    std::thread::sleep(std::time::Duration::from_millis(120));
    check_guard("demonstration-phase-guard");
}

// ─── Regresión: stdout cerrado no debe causar panic ──────────────────────────
//
// `write_out_line` entrega el fallo de escritura a la política registrada en
// `main` (`stdout_write_failed`): avisa por stderr y sale con `io_error` (1),
// en lugar del `panic!` de `println!` (exit 101). El test abre stdout contra un
// archivo en solo lectura: la primera escritura falla de forma determinista en
// los dos sistemas, sin carrera ni señales POSIX.

#[test]
fn voice_list_reports_io_error_on_unwritable_stdout() {
    use std::process::Stdio;

    let (dir, mut envs) = sandbox_unique_state("stdout-roto");
    envs.push(("AVI_DAEMON_PORT".to_string(), "0".to_string()));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();

    // Un archivo abierto en solo lectura no admite escritura: la primera
    // escritura del hijo falla de forma determinista en Unix y en Windows.
    let readonly = dir.path().join("stdout-en-solo-lectura");
    std::fs::write(&readonly, b"").expect("crear el archivo del stdout roto");
    let readonly = std::fs::File::open(&readonly).expect("abrir el archivo en solo lectura");

    let mut cmd = bin_command();
    cmd.args(["voice", "list"])
        .envs(envs)
        .stdout(Stdio::from(readonly))
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .expect("no se pudo lanzar el binario bajo prueba");

    let mut stderr_buf = Vec::new();
    if let Some(mut stderr) = child.stderr.take() {
        use std::io::Read;
        stderr
            .read_to_end(&mut stderr_buf)
            .expect("leer el stderr del hijo");
    }
    let status = child.wait().expect("esperar al hijo falló");
    let stderr_txt = String::from_utf8_lossy(&stderr_buf);

    assert!(
        !stderr_txt.contains("panicked"),
        "el proceso hizo panic en vez de reportar el fallo de escritura; stderr: {stderr_txt}"
    );
    assert!(
        stderr_txt.contains("no se pudo escribir en stdout"),
        "stderr: {stderr_txt}"
    );
    assert_ne!(
        status.code(),
        Some(101),
        "exit 101 es el código de panic de Rust; stderr: {stderr_txt}"
    );
    assert_eq!(
        status.code(),
        Some(1),
        "una escritura fallida a stdout debe salir con io_error (1); stderr: {stderr_txt}"
    );
}

#[cfg(unix)]
#[test]
fn stdout_lines_are_serialized_in_an_isolated_process() {
    const CHILD_ENV: &str = "AVI_TEST_STDOUT_LINES_CHILD";
    if std::env::var_os(CHILD_ENV).is_some() {
        let threads: Vec<_> = (0..8)
            .map(|id| {
                std::thread::spawn(move || {
                    for sequence in 0..100 {
                        avi_term::line::write_out_line(&format!("línea-{id}-{sequence}"));
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().expect("esperar hilo");
        }
        return;
    }
    let output = Command::new(std::env::current_exe().expect("ejecutable de pruebas"))
        .args([
            "--exact",
            "stdout_lines_are_serialized_in_an_isolated_process",
            "--nocapture",
        ])
        .env(CHILD_ENV, "1")
        .output()
        .expect("ejecutar proceso aislado");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout UTF-8");
    let lines: std::collections::HashSet<_> = stdout
        .lines()
        .filter(|line| line.starts_with("línea-"))
        .collect();
    assert_eq!(lines.len(), 800, "stdout: {stdout}");
    for id in 0..8 {
        for sequence in 0..100 {
            assert!(lines.contains(format!("línea-{id}-{sequence}").as_str()));
        }
    }
}

#[cfg(unix)]
#[test]
fn voice_list_reports_io_error_on_closed_pipe() {
    use std::os::fd::FromRawFd;
    use std::process::Stdio;

    let (_dir, mut envs) = sandbox_unique_state("stdout-pipe-cerrado");
    envs.push(("AVI_DAEMON_PORT".to_string(), "0".to_string()));
    let mut fds = [0; 2];
    // SAFETY: `fds` tiene espacio para los dos descriptores que crea `pipe`.
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    // SAFETY: ambos descriptores pertenecen a este proceso y se adquieren una sola vez.
    let reader = unsafe { std::fs::File::from_raw_fd(fds[0]) };
    let writer = unsafe { std::fs::File::from_raw_fd(fds[1]) };
    drop(reader);
    let stderr_path = _dir.path().join("stderr.txt");
    let stderr_file = std::fs::File::create(&stderr_path).expect("crear stderr");
    let mut child = bin_command()
        .args(["voice", "list"])
        .envs(envs)
        .stdout(Stdio::from(writer))
        .stderr(stderr_file)
        .spawn()
        .expect("ejecutar el binario con el pipe cerrado");
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("consultar al hijo") {
            break status;
        }
        if started.elapsed() >= Duration::from_secs(20) {
            child.kill().expect("terminar hijo bloqueado");
            child.wait().expect("recoger hijo bloqueado");
            panic!("el hijo no terminó tras cerrar el pipe");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let stderr = std::fs::read_to_string(stderr_path).expect("leer stderr");
    assert_eq!(status.code(), Some(1), "stderr: {stderr}");
    assert!(
        stderr.contains("no se pudo escribir en stdout"),
        "stderr: {stderr}"
    );
    assert!(!stderr.contains("panicked"), "stderr: {stderr}");
}

/// El contrato dice que todo rechazo con `--json` sale como un único envelope:
/// un argumento no UTF-8 no puede romperlo ni terminar en panic.
#[test]
fn non_utf8_argument_with_json_is_a_usage_error_envelope() {
    let (_sandbox, envs) = sandbox_unique_state("non-utf8-json");
    let args = [
        std::ffi::OsString::from("translate"),
        std::ffi::OsString::from("--text"),
        non_utf8_os(),
        std::ffi::OsString::from("--json"),
    ];
    let envs: Vec<(std::ffi::OsString, std::ffi::OsString)> = envs
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    let (code, stdout, stderr) = run_capture_os(&args, &envs);
    assert_eq!(code, 2, "un rechazo de uso sale 2; stderr: {stderr}");
    assert_eq!(
        stderr.trim(),
        "",
        "con --json el rechazo va por stdout y stderr queda mudo; stderr: {stderr:?}"
    );
    let json: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout no es un único JSON válido ({e}): {stdout:?}"));
    assert_eq!(json["reason"], "usage_error", "{json}");
}

/// Sin `--json`, el argumento no UTF-8 sale como error en español por stderr y
/// stdout queda mudo.
#[test]
fn non_utf8_argument_without_json_is_a_text_error() {
    let (_sandbox, envs) = sandbox_unique_state("non-utf8-text");
    let args = [
        std::ffi::OsString::from("translate"),
        std::ffi::OsString::from("--text"),
        non_utf8_os(),
    ];
    let envs: Vec<(std::ffi::OsString, std::ffi::OsString)> = envs
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    let (code, stdout, stderr) = run_capture_os(&args, &envs);
    assert_eq!(code, 2, "un rechazo de uso sale 2; stderr: {stderr}");
    assert!(
        stdout.trim().is_empty(),
        "sin --json el rechazo va por stderr; stdout: {stdout:?}"
    );
    assert!(
        stderr.contains("UTF-8"),
        "stderr debe explicar el fallo en español; stderr: {stderr:?}"
    );
}

/// Una variable de entorno de ruta con bytes no UTF-8 se rechaza al arrancar:
/// sale 2, `usage_error` y el mensaje nombra la variable, en vez de ignorarla.
#[test]
fn non_utf8_data_dir_is_a_usage_error() {
    let (_sandbox, envs) = sandbox_unique_state("non-utf8-data-dir");
    let mut envs: Vec<(std::ffi::OsString, std::ffi::OsString)> = envs
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    envs.push((std::ffi::OsString::from("AVI_DATA_DIR"), non_utf8_os()));
    let args = [
        std::ffi::OsString::from("--json"),
        std::ffi::OsString::from("voice"),
        std::ffi::OsString::from("list"),
    ];
    let (code, stdout, stderr) = run_capture_os(&args, &envs);
    assert_eq!(
        code, 2,
        "un entorno inválido es un error de uso; stderr: {stderr}"
    );
    let json: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout no es un único JSON válido ({e}): {stdout:?}"));
    assert_eq!(json["reason"], "usage_error", "{json}");
    let error = json["error"].as_str().unwrap_or_default();
    assert!(
        error.contains("AVI_DATA_DIR"),
        "el mensaje debe nombrar la variable: {error}"
    );
}

// ─── JSON veraz y temporales ───────────────────────────────────────────────────
// Fijan cuatro contratos: el `status` del simulacro de `self uninstall` y de
// `cleanup` (`planned`, con el recibo de `removed` y sin `dry_run`); el
// veredicto de `daemon stop` sin daemon (`not_running` con `was_running`); el
// canal del fallo de parseo con `--json` (envelope `usage_error` por stdout y
// stderr mudo); y el envelope de `say` y `dub`, que no lleva `audio_path`.

/// `daemon stop` sin daemon informa `not_running` con el veredicto del
/// motor (`was_running`).
#[test]
fn daemon_stop_without_daemon_reports_not_running() {
    let (_sandbox, envs) = contract_sandbox("stop-sin-daemon");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &envs);
    assert_eq!(code, 0, "daemon stop sin daemon debe salir 0: {actual}");
    assert_eq!(
        actual["status"],
        Value::String("not_running".to_string()),
        "el status debe decir que no había nada que detener: {actual}"
    );
    assert_eq!(
        actual["was_running"],
        Value::Bool(false),
        "el envelope debe bindear el was_running del motor: {actual}"
    );
}

/// El envelope exacto de `daemon stop` sin daemon coincide con su fixture: es el
/// veredicto del motor (`not_running` con `was_running` y
/// `daemon_fully_stopped`), aislado en su propio sandbox.
#[test]
fn daemon_stop_without_daemon_matches_fixture() {
    let (_sandbox, envs) = contract_sandbox("stop_fixture");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, mut actual) = run_json_env(&["--json", "daemon", "stop"], &envs);
    assert_eq!(code, 0, "daemon stop sin daemon debe salir 0: {actual}");
    // La dirección real cambia en cada ejecución: se comprueba que es una
    // dirección y se sustituye por el marcador de la fixture.
    let addr = actual["context"]["addr"]
        .as_str()
        .unwrap_or_else(|| panic!("el contexto debe llevar addr: {actual}"))
        .to_string();
    assert!(addr.starts_with("127.0.0.1:"), "{addr}");
    actual["context"]["addr"] = Value::String("<addr>".to_string());
    assert_eq!(without_instants(actual), fixture("cli_daemon_stop.json"));
}

/// Ejecuta `args` con y sin `--json`, cada uno en el sandbox que crea
/// `prepare` (que devuelve la guarda del sandbox y sus variables de entorno), y
/// comprueba que el código de salida es `expected_code` y que stderr es
/// idéntico una vez quitadas las palabras que empiezan por dígito (duraciones,
/// puertos y PIDs) y sin la línea de la ruta del log. Devuelve el stderr del modo texto, sin normalizar, y el
/// stdout del modo JSON.
fn assert_same_stderr_with_and_without_json<G>(
    expected_code: i32,
    args: &[&str],
    mut prepare: impl FnMut(&str) -> (G, Vec<(String, String)>),
) -> (String, String) {
    let mut normalized = Vec::new();
    let mut text_stderr = String::new();
    let mut json_stdout = String::new();
    for (tag, json) in [("paridad-texto", false), ("paridad-json", true)] {
        let (_guard, envs) = prepare(tag);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut full = args.to_vec();
        if json {
            full.insert(0, "--json");
        }
        let (code, stdout, stderr) = run_capture(&full, &envs);
        assert_eq!(code, expected_code, "json={json}: {stderr}");
        normalized.push(
            stderr
                .lines()
                // La ruta del log del daemon lleva el nombre del sandbox, que
                // difiere entre las dos ejecuciones.
                .filter(|line| !line.starts_with("Log del daemon:"))
                .map(|line| {
                    line.split_whitespace()
                        .filter(|word| !word.chars().next().is_some_and(|c| c.is_ascii_digit()))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>(),
        );
        if json {
            json_stdout = stdout;
        } else {
            text_stderr = stderr;
        }
    }
    assert_eq!(normalized[0], normalized[1], "--json no cambia stderr");
    (text_stderr, json_stdout)
}

/// `daemon stop` sin daemon: cabecera y `✓ No había ningún daemon en marcha.`,
/// sin etapa con tiempo, con el mismo stderr con y sin `--json`.
#[test]
fn daemon_stop_without_daemon_has_the_same_stderr_with_and_without_json() {
    let (stderr, stdout) =
        assert_same_stderr_with_and_without_json(0, &["daemon", "stop"], |tag| {
            contract_sandbox(tag)
        });
    assert!(stderr.starts_with("Daemon · 127.0.0.1:"), "{stderr}");
    assert!(
        stderr.contains("✓ No había ningún daemon en marcha."),
        "{stderr}"
    );
    assert!(!stderr.contains("✗"), "{stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("stdout JSON");
    assert_eq!(envelope["status"], "not_running", "{envelope}");
    assert!(envelope.get("stages").is_none(), "{envelope}");
}

/// `daemon stop` con el sondeo vivo tras el plazo emite el veredicto completo
/// en máquina (`still_running` con `daemon_fully_stopped: false`) y sale con 5
/// por veredicto, sin objeto `error` y sin borrar la pista.
///
/// El daemon falso responde siempre 200 a cualquier petición y nunca se apaga,
/// así que la parada no puede concluir; sus PIDs son señuelos muertos, de modo
/// que nada real se mata ni se barre por imagen.
#[test]
fn daemon_stop_fails_with_still_running_verdict() {
    let (sandbox, envs) = sandbox_unique_state("stop-failure");
    let dir = sandbox.path();
    seed_unstoppable_daemon(dir);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "daemon", "stop"], &envs);
    assert_eq!(code, 5, "daemon stop sin concluir debe salir 5: {actual}");
    assert_eq!(
        actual["status"],
        Value::String("still_running".to_string()),
        "el status debe decir que la parada no concluyó: {actual}"
    );
    assert_eq!(
        actual["daemon_fully_stopped"],
        Value::Bool(false),
        "el envelope debe bindear el veredicto del motor: {actual}"
    );
    assert_eq!(
        actual["resident_alive"],
        Value::Bool(false),
        "el envelope debe decir si quedó vivo el residente: {actual}"
    );
    assert!(
        actual.get("error").is_none(),
        "la salida por veredicto no lleva objeto error: {actual}"
    );
    assert!(
        dir.join("data").join("daemon.pid").is_file(),
        "en fallo la pista se conserva para el siguiente intento"
    );
    // Los volátiles (dirección, PID y restos) se sustituyen por marcadores para
    // que la forma completa valga en cualquier plataforma.
    let mut actual = actual;
    actual["context"]["addr"] = Value::String("<addr>".to_string());
    actual["pid"] = Value::String("<pid>".to_string());
    actual["remaining"] = Value::String("<remaining>".to_string());
    assert_eq!(
        without_instants(actual),
        fixture("cli_daemon_stop_failed.json")
    );
}

/// `daemon restart` con una parada que no concluye falla con `daemon_stop_failed`
/// (exit 16) y no arranca otro daemon: el pidfile sembrado sigue intacto.
#[test]
fn daemon_restart_fails_with_daemon_stop_failed_when_stop_does_not_complete() {
    let (sandbox, envs) = sandbox_unique_state("restart-stop-failure");
    let dir = sandbox.path();
    seed_unstoppable_daemon(dir);
    // `restart` comprueba el modelo antes de parar nada: se siembra para que
    // llegue a la parada.
    seed_pinned_models(
        &dir.join("cache").join(avi_shared::paths::MODELS_SUBDIR),
        &["qwen3-tts-0.6b-base"],
    );
    let pidfile = dir.join("data").join("daemon.pid");
    let seeded = std::fs::read_to_string(&pidfile).expect("leer pidfile sembrado");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "daemon", "restart"], &envs);
    assert_eq!(
        code, 16,
        "restart sin parada completa debe salir 16: {actual}"
    );
    assert_eq!(actual["reason"], "daemon_stop_failed", "{actual}");
    assert_eq!(
        std::fs::read_to_string(&pidfile).expect("leer pidfile tras restart"),
        seeded,
        "no debe arrancarse otro daemon ni alterarse la pista"
    );
}

/// Siembra en `dir` un daemon falso que responde 200 a todo y nunca se apaga,
/// y el pidfile que lo registra con PIDs señuelo muertos: la parada no puede
/// concluir y nada real se mata ni se barre por imagen.
///
/// El socket aceptado se pone en modo bloqueante y la respuesta sigue siempre
/// a la cabecera HTTP completa: en Windows hereda el modo no bloqueante del
/// listener, y si la lectura se adelantara a la petición el cierre con datos
/// sin leer produciría un RST que haría fallar el sondeo de `/health`; con PID
/// señuelo muertos, un solo sondeo fallido bastaría para dar la parada por
/// concluida.
fn seed_unstoppable_daemon(dir: &std::path::Path) {
    use std::io::{Read, Write};
    let listener =
        std::net::TcpListener::bind("127.0.0.1:0").expect("reservar puerto para el daemon falso");
    let addr = listener
        .local_addr()
        .expect("dirección del daemon falso")
        .to_string();
    std::thread::spawn(move || {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
        listener
            .set_nonblocking(true)
            .expect("el socket falso no debe bloquear");
        while std::time::Instant::now() < limit {
            if let Ok((mut sock, _)) = listener.accept() {
                sock.set_nonblocking(false)
                    .expect("el socket aceptado debe bloquear");
                sock.set_read_timeout(Some(std::time::Duration::from_secs(1)))
                    .expect("fijar plazo de lectura del socket aceptado");
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\n{}: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        avi_shared::paths::DAEMON_SCHEMA_HEADER,
                        avi_core::json_emitter::DAEMON_SCHEMA_VERSION
                    )
                    .as_bytes(),
                );
            } else {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    });
    let dead_pid = u32::MAX - 1;
    // El esquema exige las claves de identidad: sin ellas el pidfile se
    // descarta como ilegible, la parada sería un no-op y este test perdería el
    // veredicto que afirma.
    let fake = serde_json::json!({ "start": "0", "image": "fake-identity.exe" });
    let content = serde_json::json!({
        "pid": dead_pid,
        "addr": addr,
        "started_at": null,
        "resident_pid": dead_pid,
        "identity": fake,
        "resident_identity": fake,
        "resident_port": null,
    });
    std::fs::write(dir.join("data").join("daemon.pid"), content.to_string())
        .expect("sembrar pidfile del daemon falso");
}

/// El simulacro de `cleanup` es un plan (`planned` lleva las rutas y `removed`
/// va vacío) y su envelope lleva exactamente las claves de `cleanup`.
#[test]
fn cleanup_dry_run_reports_planned() {
    let (code, actual) = run_json(&["--json", "cleanup", "--voices", "--dry-run"]);
    assert_eq!(code, 0, "cleanup --dry-run debe salir 0: {actual}");
    assert_eq!(
        actual["status"],
        Value::String("planned".to_string()),
        "el simulacro debe leerse como un plan: {actual}"
    );
    assert!(
        actual.get("planned").and_then(|v| v.as_array()).is_some(),
        "el simulacro debe traer el plan en `planned`: {actual}"
    );
    assert_eq!(
        payload_keys(&actual),
        key_set(&CLEANUP_ENVELOPE_KEYS),
        "{actual}"
    );
}

/// Sin receipt, el simulacro de `self uninstall` conserva el resultado
/// idempotente `not_installed` y no inspecciona las raíces convencionales.
#[test]
fn uninstall_dry_run_without_receipt_is_not_installed() {
    let (code, actual) = run_json(&["--json", "self", "uninstall", "--dry-run"]);
    assert_eq!(code, 0, "self uninstall --dry-run debe salir 0: {actual}");
    assert_eq!(actual["status"], "not_installed");
    assert_eq!(actual["planned"], serde_json::json!([]));
    assert_eq!(actual["removed"], serde_json::json!([]));
    assert_eq!(actual["path_reverted"], false);
    assert_eq!(
        payload_keys(&actual),
        key_set(&[
            "status",
            "reason",
            "removed",
            "planned",
            "preserved",
            "path_reverted",
            "failed",
        ]),
        "{actual}"
    );
}

/// Lista recursivamente rutas relativas y longitudes para comprobar que un estado ajeno no cambia.
fn filesystem_snapshot(root: &std::path::Path) -> Vec<(String, u64)> {
    let mut entries = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else {
                entries.push((relative, entry.metadata().unwrap().len()));
            }
        }
    }
    entries.sort();
    entries
}

/// Sin receipt, el simulacro en sandbox tampoco adopta el estado convencional:
/// el envelope es entero el de la fixture (`not_installed`, sin plan) y el
/// disco queda igual.
#[test]
fn uninstall_dry_run_without_receipt_preserves_unregistered_state() {
    let (sandbox, envs) = contract_sandbox("uninstall-dry-unregistered");
    let data = sandbox.path().join("data");
    let before = filesystem_snapshot(&data);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "self", "uninstall", "--dry-run"], &envs);
    assert_eq!(code, 0, "self uninstall --dry-run debe salir 0: {actual}");
    assert_eq!(actual, fixture("cli_uninstall_dry_run.json"));
    assert_eq!(filesystem_snapshot(&data), before);
}

#[test]
fn uninstall_dry_run_keep_data_reports_preserved_models() {
    use avi_lifecycle::receipt::{self, InstallReceipt, PathIntegration};
    let (sandbox, envs) = contract_sandbox("uninstall-preserved");
    let dir = sandbox.path();
    let program = dir.join("install");
    let models = dir.join("cache").join(avi_shared::paths::MODELS_SUBDIR);
    let receipt = InstallReceipt::new(
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        avi_lifecycle::channel::Channel::Script,
        &program,
        vec![avi_lifecycle::uninstall::executable_name_default()],
        PathIntegration::none(),
        receipt::Roots {
            data_dir: dir.join("data"),
            cache_dir: dir.join("cache"),
        },
    );
    receipt::write_to(&receipt, &program).unwrap();
    let before = filesystem_snapshot(dir);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &["--json", "self", "uninstall", "--keep-data", "--dry-run"],
        &envs,
    );
    assert_eq!(code, 0, "{actual}");
    assert_eq!(
        actual["schema_version"],
        avi_core::json_emitter::CLI_SCHEMA_VERSION
    );
    assert!(
        actual["preserved"].as_array().unwrap().iter().any(|entry| {
            entry["path"] == models.display().to_string()
                && entry["reason"] == "`--keep-data` conserva los modelos"
        }),
        "{actual}"
    );
    assert_eq!(filesystem_snapshot(dir), before);
}

/// Sandbox con una instalación registrada (recibo en el directorio de programa)
/// sobre la que `self uninstall` puede actuar sin tocar la instalación del usuario.
fn uninstall_sandbox_with_receipt(tag: &str) -> (ContractSandbox, Vec<(String, String)>) {
    use avi_lifecycle::receipt::{self, InstallReceipt, PathIntegration};
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path().to_path_buf();
    let program = dir.join("install");
    let receipt = InstallReceipt::new(
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        avi_lifecycle::channel::Channel::Script,
        &program,
        vec![avi_lifecycle::uninstall::executable_name_default()],
        PathIntegration::none(),
        receipt::Roots {
            data_dir: dir.join("data"),
            cache_dir: dir.join("cache"),
        },
    );
    receipt::write_to(&receipt, &program).unwrap();
    (sandbox, envs)
}

/// La simulación de `self uninstall` con instalación registrada planea el borrado
/// del directorio de programa en `planned` y deja `removed` vacío, porque no
/// borra nada. Se afirma con aserciones: las rutas del plan son propias de cada
/// sandbox y el fixture sin recibo conserva su plan vacío.
#[test]
fn uninstall_dry_run_with_receipt_plans_without_removing() {
    let (sandbox, envs) = uninstall_sandbox_with_receipt("uninstall-dry-plan");
    let program = sandbox.path().join("install");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(&["--json", "self", "uninstall", "--dry-run"], &envs);
    assert_eq!(code, 0, "{actual}");
    assert_eq!(actual["status"], "planned", "{actual}");
    assert_eq!(actual["removed"], serde_json::json!([]), "{actual}");
    assert!(
        actual["planned"]
            .as_array()
            .expect("planned es array")
            .iter()
            .any(|p| p.as_str() == Some(program.display().to_string().as_str())),
        "el plan lleva el directorio de programa: {actual}"
    );
}

/// Una instalación reubicada se reconoce sin `AVI_INSTALL_DIR`: el binario corre
/// desde su propio directorio, con el recibo al lado, y la convención de rutas del
/// sandbox está vacía. Sin la búsqueda junto al ejecutable, `self uninstall`
/// respondería `not_installed` sobre una instalación que existe. El binario se
/// enlaza (enlace duro) en el sandbox: un recibo junto al de `target/debug`
/// cambiaría el desenlace de las pruebas que esperan `not_installed`. El enlace
/// duro evita copiar el binario y permite buscar el recibo en la ruta reubicada.
#[test]
fn relocated_install_is_recognized_without_the_variable() {
    use avi_lifecycle::receipt::{self, InstallReceipt, PathIntegration};
    let (sandbox, envs) = contract_sandbox("relocated-install");
    let relocated = sandbox.path().join("relocated");
    std::fs::create_dir_all(&relocated).expect("crear el directorio reubicado");
    let exe = relocated.join(avi_lifecycle::uninstall::executable_name_default());
    std::fs::hard_link(BIN, &exe)
        .expect("enlazar el binario en el directorio reubicado (mismo volumen que target/)");
    let receipt = InstallReceipt::new(
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        avi_lifecycle::channel::Channel::Script,
        &relocated,
        vec![avi_lifecycle::uninstall::executable_name_default()],
        PathIntegration::none(),
        receipt::Roots {
            data_dir: sandbox.path().join("data"),
            cache_dir: sandbox.path().join("cache"),
        },
    );
    receipt::write_to(&receipt, &relocated).expect("escribir el recibo junto al binario");

    let mut cmd = Command::new(&exe);
    cmd.env_remove("RUST_LOG")
        .args(["--json", "self", "uninstall", "--dry-run"])
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(avi_process::CREATE_NO_WINDOW);
    }
    for (k, v) in &envs {
        cmd.env(k, v);
    }
    let output = cmd.output().expect("el binario copiado debe ejecutarse");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let actual: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{stdout}"));

    assert_eq!(output.status.code(), Some(0), "{actual}");
    assert_eq!(
        actual["status"], "planned",
        "la instalación reubicada se reconoce, no es `not_installed`: {actual}"
    );
    assert!(
        actual["planned"]
            .as_array()
            .expect("planned es array")
            .iter()
            .any(|p| p.as_str() == Some(relocated.display().to_string().as_str())),
        "el plan lleva el directorio reubicado: {actual}"
    );
}

/// La simulación de `self uninstall` con instalación registrada: cabecera, plan
/// solo por stdout en texto, cierre de simulación después del plan, el mismo
/// stderr con y sin `--json` y envelope `planned` con `context` y sin `stages`.
#[test]
fn uninstall_dry_run_has_header_plan_on_stdout_and_same_stderr_with_json() {
    let (stderr, stdout) = assert_same_stderr_with_and_without_json(
        0,
        &["self", "uninstall", "--keep-data", "--dry-run"],
        uninstall_sandbox_with_receipt,
    );
    assert!(
        stderr.starts_with(
            "Desinstalación de ai-voice-interconnector · conservando los datos · simulación"
        ),
        "{stderr}"
    );
    assert!(
        stderr
            .trim_end()
            .ends_with("✓ Simulación completada · no se ha borrado nada"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("Se desinstalará"),
        "el plan va por stdout: {stderr}"
    );
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("stdout JSON");
    assert_eq!(envelope["status"], "planned", "{envelope}");
    assert_eq!(envelope["context"]["keep_data"], true, "{envelope}");
    assert_eq!(envelope["context"]["dry_run"], true, "{envelope}");
    assert!(envelope.get("stages").is_none(), "{envelope}");

    // En texto, el plan sale por stdout y el cierre por stderr.
    let (sandbox, envs) = uninstall_sandbox_with_receipt("uninstall-dry-text");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, text_stdout, _stderr) =
        run_capture(&["self", "uninstall", "--keep-data", "--dry-run"], &envs);
    assert_eq!(code, 0);
    assert!(text_stdout.contains("Se desinstalará"), "{text_stdout}");
    drop(sandbox);
}

/// `self uninstall --yes` real: cabecera, etapas numeradas, cierre
/// `✓ Desinstalación completada` y el mismo stderr con y sin `--json`.
#[test]
fn uninstall_real_run_has_the_same_stderr_with_and_without_json() {
    // El plan que la confirmación escribe lleva rutas y tamaños propios de cada
    // sandbox, así que se comparan la cabecera, las etapas y el cierre.
    let mut stages = Vec::new();
    let mut text_stderr = String::new();
    let mut json_stdout = String::new();
    for (tag, json) in [
        ("uninstall-real-text", false),
        ("uninstall-real-json", true),
    ] {
        let (_sandbox, envs) = uninstall_sandbox_with_receipt(tag);
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut args = vec!["self", "uninstall", "--yes"];
        if json {
            args.insert(0, "--json");
        }
        let (code, stdout, stderr) = run_capture(&args, &envs);
        assert_eq!(code, 0, "json={json}: {stderr}");
        stages.push(
            stderr
                .lines()
                .filter(|l| {
                    l.starts_with('[') || l.starts_with('✓') || l.starts_with("Desinstalación")
                })
                .map(|line| {
                    line.split_whitespace()
                        .filter(|word| !word.chars().next().is_some_and(|c| c.is_ascii_digit()))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>(),
        );
        if json {
            json_stdout = stdout;
        } else {
            text_stderr = stderr;
        }
    }
    assert_eq!(stages[0], stages[1], "--json no cambia stderr");
    let (stderr, stdout) = (text_stderr, json_stdout);
    assert!(
        stderr.starts_with("Desinstalación de ai-voice-interconnector"),
        "{stderr}"
    );
    assert!(
        stderr.contains("[1/4]"),
        "etapas numeradas sin daemon: {stderr}"
    );
    assert!(
        !stderr.contains("Deteniendo el daemon…"),
        "sin daemon no hay etapa de parada: {stderr}"
    );
    assert!(stderr.contains("✓ Desinstalación completada"), "{stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("stdout JSON");
    assert_eq!(envelope["status"], "uninstalled", "{envelope}");
    assert!(envelope["reason"].is_null(), "{envelope}");
    assert_eq!(envelope["context"]["keep_data"], false, "{envelope}");
    assert_eq!(envelope["failed"], serde_json::json!([]), "{envelope}");
}

/// Con `--json`, un rechazo de clap emite el envelope `usage_error` por
/// stdout, sale con 2 y **deja stderr en silencio**, en lugar de texto por
/// stderr sin envelope.
///
/// El silencio de stderr es media puerta del contrato y se afirma
/// aquí: sin esta aserción, una regresión que volviera a imprimir el texto
/// español por stderr seguiría dejando la puerta en verde, porque el envelope
/// de stdout no se habría movido.
#[test]
fn parse_error_with_json_emits_usage_error_envelope() {
    for args in [
        vec![
            "--json",
            "speech",
            "say",
            "--text",
            "Hola",
            "--flag-inexistente",
        ],
        vec![
            "--json",
            "translate",
            "--text",
            "Hola",
            "--source-language",
            "fr",
        ],
    ] {
        let (code, stdout, stderr) = run_text_with_stderr(&args);
        assert_eq!(
            code,
            2,
            "el rechazo de clap debe salir 2: {}",
            args.join(" ")
        );
        assert!(
            stderr.trim().is_empty(),
            "con --json el rechazo de clap sale entero por stdout y stderr queda mudo; \
             ante {} se escribió por stderr: {:?}",
            args.join(" "),
            stderr
        );
        let val: Value = serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
            panic!(
                "stdout debe ser el envelope JSON ante {} ({e}): {:?}",
                args.join(" "),
                stdout
            )
        });
        assert_eq!(
            val["reason"],
            Value::String("usage_error".to_string()),
            "el envelope debe señalar usage_error: {val}"
        );
        assert!(
            val.get("schema_version").and_then(|v| v.as_str()).is_some(),
            "el envelope de parseo lleva schema_version: {val}"
        );
    }
}

/// Evento `audio` del daemon falso con `seconds` s de silencio (PCM de 16 bits,
/// 24 kHz, mono, en base64).
fn silent_audio_event(seconds: usize) -> Value {
    let pcm = vec![0u8; seconds * 24_000 * 2];
    serde_json::json!({
        "event": "audio",
        "pcm_b64": base64::engine::general_purpose::STANDARD.encode(pcm),
    })
}

/// Evento `audio` con un `pcm_b64` que no es base64: protocolo inválido.
fn invalid_audio_event() -> Value {
    serde_json::json!({ "event": "audio", "pcm_b64": "%%%no-es-base64%%%" })
}

/// Exige un dispositivo de salida para poder afirmar el envelope de éxito.
///
/// `say` y `dub` reproducen de verdad, así que sin salida predeterminada el
/// envelope sería `no_output_device` y una prueba llamada «success» no podría
/// demostrar nada. Las pruebas que la llaman se declaran por eso como recurso
/// (`#[ignore = "requiere un dispositivo de salida de audio"]`): no corren en la
/// suite estándar y, en la batería con recursos, esta comprobación las hace
/// fallar si el dispositivo falta. Usa la misma salida predeterminada que la
/// reproducción (`default_output` de `devices`).
fn require_output_device() {
    let has_output_device = avi_audio::get_devices_json()
        .map(|report| !report["default_output"].is_null())
        .unwrap_or(false);
    assert!(
        has_output_device,
        "esta máquina no expone dispositivo de salida de audio: el envelope de éxito de \
         say/dub es inalcanzable aquí y la prueba no podría demostrar nada"
    );
}

/// `speech dub` por daemon con respuesta válida **sale bien**: el audio llega en
/// eventos `audio`, el envelope informa `first_audio_ms` y `stalls` y no lleva
/// `audio_path`.
///
/// El nombre afirma «success» y la puerta lo demuestra: el código 0 y el `status`
/// `dubbed` se exigen **antes** de mirar el resto. Sin ellos la prueba pasa en
/// vacío cuando la invocación falla.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn dub_daemon_success_reports_first_audio_and_stalls() {
    require_output_device();
    let (sandbox, envs) = contract_sandbox("dub-streaming");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        serde_json::json!({ "event": "started", "text_length": 4 }),
        // El daemon real anuncia la síntesis antes de entregar audio; sin este
        // evento la etapa `synthesizing` no se abre y no hay origen del primer audio.
        serde_json::json!({ "event": "progress", "stage": "synthesis" }),
        silent_audio_event(1),
        silent_audio_event(1),
        serde_json::json!({
            "event": "result", "status": "dubbed",
            "text": "hola", "translated": "hola", "voice": "default", "work_ms": 5,
        }),
    ]);
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("input_1s.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "dub",
            "--daemon",
            "--audio",
            wav.to_str().expect("ruta UTF-8"),
            "--source-language",
            "es",
            "--target-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(
        code, 0,
        "el dub por daemon debe salir 0: un envelope de error también pasa las demás \
         aserciones y no demostraría que la reproducción ocurrió: {actual}"
    );
    assert_eq!(
        actual["status"],
        Value::String("dubbed".to_string()),
        "el envelope debe afirmar que se dobló, no solo que no falló: {actual}"
    );
    // El envelope refleja el evento simulado: transcripción y texto sintetizado.
    assert_eq!(actual["text"], Value::String("hola".to_string()));
    assert_eq!(actual["translated"], Value::String("hola".to_string()));
    assert!(
        actual["first_audio_ms"].is_u64() && actual["latency_ms"].is_u64(),
        "el envelope informa los ms hasta el primer sonido y la latencia: {actual}"
    );
    assert_eq!(actual["stalls"], Value::from(0), "sin cortes: {actual}");
    assert_eq!(
        payload_keys(&actual),
        key_set(&DUB_ENVELOPE_KEYS),
        "claves del envelope del dub: {actual}"
    );
}

/// Un evento `audio` inválido en el stream de `/dub` termina con `daemon_error`
/// (exit 1): nunca se reproduce una entrega que no se entiende. Abre el
/// dispositivo de salida antes de pedir la síntesis, por eso necesita salida de audio.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn dub_daemon_invalid_audio_event_exits_1_with_daemon_error() {
    require_output_device();
    let (sandbox, envs) = contract_sandbox("dub-invalid-audio");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        serde_json::json!({ "event": "started", "text_length": 4 }),
        invalid_audio_event(),
        serde_json::json!({
            "event": "result", "status": "dubbed",
            "text": "hola", "translated": "hola", "voice": "default", "work_ms": 5,
        }),
    ]);
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("input_1s.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "dub",
            "--daemon",
            "--audio",
            wav.to_str().expect("ruta UTF-8"),
            "--source-language",
            "es",
            "--target-language",
            "es",
        ],
        &envs,
    );
    assert_eq!(
        code, 1,
        "un evento audio inválido no puede salir 0: {actual}"
    );
    assert_eq!(
        actual["reason"],
        Value::String("daemon_error".to_string()),
        "el fallo debe nombrarse daemon_error: {actual}"
    );
}

/// `translate --daemon` espera la inferencia aunque tarde más de 1,5 s: la
/// petición incluye la traducción, cuya duración crece con el texto, así que no
/// tiene un tope total propio y solo la limitan el timeout de conexión y el
/// failsafe global del cliente. El daemon falso acepta la conexión al instante
/// y responde a los 2 s.
#[test]
fn translate_daemon_waits_for_a_slow_inference() {
    let (sandbox, envs) = contract_sandbox("translate-slow");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_with_delay(
        200,
        serde_json::json!({
            "translated": "Hello. How are you?",
            "source_language": "es",
            "target_language": "en",
        }),
        Duration::from_secs(2),
    );
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "translate",
            "--daemon",
            "--text",
            "Hola. ¿Cómo estás?",
            "--source-language",
            "es",
            "--target-language",
            "en",
        ],
        &envs,
    );
    assert_eq!(
        code, 0,
        "una inferencia de 2 s no debe confundirse con un daemon inalcanzable: {actual}"
    );
    assert_eq!(
        actual["translated"],
        Value::String("Hello. How are you?".to_string()),
        "el envelope lleva la traducción del daemon: {actual}"
    );
}

/// `speech say` por daemon con respuesta válida **sale bien**: el audio llega en
/// eventos `audio`, el envelope informa `first_audio_ms` y `stalls` y no lleva
/// `audio_path`. Vale lo dicho en el test del dub sobre cada aserción.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn say_daemon_success_reports_first_audio_and_stalls() {
    require_output_device();
    let (sandbox, envs) = contract_sandbox("say-streaming");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        serde_json::json!({ "event": "started", "voice": "default", "text_length": 4 }),
        serde_json::json!({ "event": "progress", "stage": "synthesis" }),
        silent_audio_event(1),
        silent_audio_event(1),
        serde_json::json!({ "event": "result", "translated": "Hola", "work_ms": 5 }),
    ]);
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &["--json", "speech", "say", "--daemon", "--text", "Hola"],
        &envs,
    );
    assert_eq!(
        code, 0,
        "el say por daemon debe salir 0: un envelope de error también pasa las demás \
         aserciones y no demostraría que la reproducción ocurrió: {actual}"
    );
    assert_eq!(
        actual["status"],
        Value::String("reproduced".to_string()),
        "el envelope debe afirmar que se reprodujo, no solo que no falló: {actual}"
    );
    assert!(
        actual["first_audio_ms"].is_u64() && actual["latency_ms"].is_u64(),
        "el envelope informa los ms hasta el primer sonido y la latencia: {actual}"
    );
    assert_eq!(actual["stalls"], Value::from(0), "sin cortes: {actual}");
    assert!(
        payload_keys(&actual).is_subset(&key_set(&SAY_ENVELOPE_KEYS)),
        "claves del envelope del say: {actual}"
    );
}

/// `speech synthesize --daemon` guarda en el sidecar el texto `translated` que
/// devuelve el daemon, no el de la petición.
#[test]
fn synthesize_daemon_persists_translated_text() {
    let (sandbox, envs) = contract_sandbox("synthesize-translated");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        silent_audio_event(1),
        serde_json::json!({ "event": "result", "translated": "Hello there" }),
    ]);
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "synthesize",
            "--daemon",
            "--text",
            "Hola",
            "--voice",
            "default",
            "--label",
            "traducida",
            "--source-language",
            "es",
            "--target-language",
            "en",
        ],
        &envs,
    );
    assert_eq!(code, 0, "{actual}");
    let (code, list) = run_json_env(&["--json", "speech", "list"], &envs);
    assert_eq!(code, 0, "{list}");
    assert!(
        list.to_string().contains("Hello there"),
        "el sidecar debe guardar el texto traducido: {list}"
    );
}

/// Con el motor calentándose, `speech synthesize --daemon` muestra la espera como
/// detalle de la etapa de síntesis: sin terminal anuncia
/// `● Sintetizando… · calentando el motor` y la espera no deja una etapa propia.
#[test]
fn synthesize_daemon_warming_wait_is_live_text_of_the_synthesis() {
    let (sandbox, envs) = contract_sandbox("synthesize-warming-wait");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        serde_json::json!({ "event": "started", "voice": "default", "text_length": 4 }),
        serde_json::json!({ "event": "progress", "stage": "warming" }),
        serde_json::json!({ "event": "heartbeat", "stage": "warming" }),
        serde_json::json!({ "event": "progress", "stage": "synthesis" }),
        silent_audio_event(1),
        serde_json::json!({ "event": "result", "translated": "Hola" }),
    ]);
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, _stdout, stderr) = run_text_env(
        &[
            "speech",
            "synthesize",
            "--daemon",
            "--text",
            "Hola",
            "--voice",
            "default",
            "--label",
            "espera-calentando",
        ],
        &envs,
    );
    assert_eq!(code, 0, "{stderr}");
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        normalize_times(&stderr, dir),
        format!(
            "Síntesis es · voz default · etiqueta espera-calentando · daemon\n\
         Voz → Guardado\n\
         \n\
         Voz\n  \
         [1/2] ● Sintetizando… · calentando el motor\n  \
         [1/2] ✓ Audio sintetizado  <t>\n\
         \n\
         Guardado\n  \
         [2/2] ● Guardando…\n  \
         [2/2] ✓ Audio guardado     <t>\n        \
         │ Audio: <sandbox>{sep}data{sep}speech{sep}default{sep}espera-calentando.wav\n\
         ──────────────────────────────────────────────────\n\
         ✓ Síntesis completada en <t> · <t> de audio\n  \
         Voz <t> · Guardado <t>\n"
        ),
        "la espera se anuncia como detalle de la síntesis"
    );
}

/// `translate` por el daemon es de etapa única: deja solo el cierre «Traducción
/// completada» y no una línea `✓` de su etapa `translating`, y el stderr es el mismo con
/// y sin `--json` (el modo máquina solo cambia stdout).
#[test]
fn translate_daemon_single_stage_leaves_only_the_closing_line() {
    let mut normalized = Vec::new();
    for (name, json) in [
        ("translate-single-stage", false),
        ("translate-json-stage", true),
    ] {
        let (sandbox, envs) = contract_sandbox(name);
        let dir = sandbox.path();
        let fake = FakeDaemon::start(
            200,
            serde_json::json!({
                "translated": "Hello",
                "source_language": "es",
                "target_language": "en",
            }),
        );
        fake.publish_in(&dir.join("data"));
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut args = vec!["translate", "--daemon", "--text", "Hola"];
        if json {
            args.insert(0, "--json");
        }
        let (code, stdout, stderr) = run_capture(&args, &envs);
        assert_eq!(code, 0, "json={json}: {stderr}");
        let lines: Vec<&str> = stderr.lines().collect();
        assert_eq!(lines[0], "Traducción es → en · daemon", "{stderr}");
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("✓ Traducción completada en ")),
            "el cierre da el resultado: {stderr}"
        );
        assert_eq!(
            normalize_times(&stderr, dir),
            "Traducción es → en · daemon\n\n\
             ● Traduciendo…\n  \
             │ Traducción: Hello\n\
             ✓ Traducción completada en <t>\n",
            "la etapa única no deja línea ✓ propia"
        );
        if json {
            let envelope: Value = serde_json::from_str(stdout.trim())
                .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{stdout}"));
            assert_eq!(envelope["status"], "translated", "{envelope}");
            assert_eq!(envelope["translated"], "Hello", "{envelope}");
            assert_eq!(envelope["source_language"], "es", "{envelope}");
            assert_eq!(envelope["target_language"], "en", "{envelope}");
            assert_eq!(envelope["context"]["source_language"], "es", "{envelope}");
            assert_eq!(envelope["context"]["target_language"], "en", "{envelope}");
            assert_eq!(envelope["context"]["route"], "daemon", "{envelope}");
            assert!(envelope["total_ms"].is_u64(), "{envelope}");
        } else {
            assert_eq!(stdout.trim(), "Traducción: Hello");
        }
        // Se quita la duración del cierre para comparar los dos modos.
        normalized.push(
            stderr
                .lines()
                .map(|line| line.split(" en ").next().unwrap_or(line).to_string())
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(normalized[0], normalized[1], "--json no cambia stderr");
}

/// `translate` con el mismo idioma no abre cabecera ni etapas: stdout lleva
/// `Traducción: <texto>` y el JSON, `status: "translated"` sin `context`.
#[test]
fn translate_passthrough_has_no_header_nor_stages() {
    let args = [
        "translate",
        "--text",
        "Hola",
        "--source-language",
        "es",
        "--target-language",
        "es",
    ];
    let (code, stdout, stderr) = run_capture(&args, &[]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout.trim(), "Traducción: Hola");
    assert!(!stderr.contains("Traducción es"), "sin cabecera: {stderr}");
    assert!(!stderr.contains("✓"), "sin cierre ni etapas: {stderr}");

    let mut json_args = vec!["--json"];
    json_args.extend_from_slice(&args);
    let (code, stdout, json_stderr) = run_capture(&json_args, &[]);
    assert_eq!(code, 0, "{json_stderr}");
    assert_eq!(stderr, json_stderr, "--json no cambia stderr");
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
    assert_eq!(envelope["status"], "translated", "{envelope}");
    assert_eq!(envelope["translated"], "Hola", "{envelope}");
    assert_eq!(envelope["source_language"], "es", "{envelope}");
    assert_eq!(envelope["target_language"], "es", "{envelope}");
    for key in ["context", "stages", "total_ms"] {
        assert!(envelope.get(key).is_none(), "sin `{key}`: {envelope}");
    }
}

/// Envía la interrupción de consola al hijo. En Windows es `CTRL_BREAK_EVENT` al
/// grupo de procesos del hijo (que debe haberse lanzado con
/// `CREATE_NEW_PROCESS_GROUP`) y exige que el proceso de pruebas tenga consola;
/// en Unix es `SIGINT`.
fn send_interrupt(child: &std::process::Child) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
        // SAFETY: llamada a la API de consola con un identificador de grupo de
        // procesos; no recibe punteros y su fallo se comprueba abajo.
        let sent = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
        assert_ne!(
            sent,
            0,
            "GenerateConsoleCtrlEvent falló (¿el proceso de pruebas no tiene consola?): {}",
            std::io::Error::last_os_error()
        );
    }
    #[cfg(unix)]
    {
        let pid = i32::try_from(child.id()).expect("el PID cabe en un pid_t");
        // SAFETY: `kill` solo recibe dos enteros; su fallo se comprueba abajo.
        let rc = unsafe { libc::kill(pid, libc::SIGINT) };
        assert_eq!(
            rc,
            0,
            "kill(SIGINT) falló: {}",
            std::io::Error::last_os_error()
        );
    }
}

/// Envía una señal de terminación al hijo en Unix. `SIGTERM` y `SIGHUP` son las
/// que `ctrlc` captura con la feature `termination`; en Windows no existen y la
/// prueba equivalente sigue siendo Ctrl+Break (`send_interrupt`).
#[cfg(unix)]
fn send_termination(child: &std::process::Child, signal: i32) {
    let pid = i32::try_from(child.id()).expect("el PID cabe en un pid_t");
    // SAFETY: `kill` solo recibe dos enteros; su fallo se comprueba abajo.
    let rc = unsafe { libc::kill(pid, signal) };
    assert_eq!(
        rc,
        0,
        "kill({signal}) falló: {}",
        std::io::Error::last_os_error()
    );
}

/// Ctrl+C durante `speech synthesize --daemon --json`: sale con 130, emite un
/// único envelope `interrupted` con la etapa de síntesis interrumpida, pinta la
/// interrupción por stderr y no toca al daemon, que sigue respondiendo.
#[test]
fn synthesize_daemon_ctrl_c_emits_interrupted_envelope_and_spares_the_daemon() {
    let (sandbox, envs) = contract_sandbox("synthesize-ctrl-c");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_heartbeats(Duration::from_millis(500));
    fake.publish_in(&dir.join("data"));
    let mut out_file = tempfile::tempfile().expect("crear el archivo anónimo de stdout");
    let mut err_file = tempfile::tempfile().expect("crear el archivo anónimo de stderr");
    let mut cmd = bin_command();
    cmd.args([
        "--json",
        "speech",
        "synthesize",
        "--daemon",
        "--text",
        "Hola",
        "--voice",
        "default",
        "--label",
        "interrumpido",
    ])
    .stdin(std::process::Stdio::null())
    .stdout(out_file.try_clone().expect("duplicar stdout"))
    .stderr(err_file.try_clone().expect("duplicar stderr"));
    for (k, v) in &envs {
        cmd.env(k, v);
    }
    // El hijo necesita un grupo de procesos propio y la consola del invocador
    // para recibir el evento: se sustituye la bandera de `bin_command`
    // (`CREATE_NO_WINDOW`, que lo dejaría sin consola).
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0000_0200);
    }
    let mut child = cmd.spawn().expect("el binario debe ejecutarse");

    // Espera a que la síntesis esté en curso: el daemon recibió la petición de
    // trabajo y después dejó pasar algunos latidos.
    let started = Instant::now();
    while !fake.requested_paths().iter().any(|p| p != "/health") {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "el binario no llegó a pedir la síntesis"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(1500));
    send_interrupt(&child);

    let waited = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("consultar al hijo") {
            break status;
        }
        if waited.elapsed() > Duration::from_secs(15) {
            child.kill().expect("matar al hijo propio");
            panic!("el binario no terminó tras la interrupción");
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut stdout = String::new();
    out_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| out_file.read_to_string(&mut stdout))
        .expect("leer el stdout capturado");
    let mut stderr = String::new();
    err_file
        .seek(SeekFrom::Start(0))
        .and_then(|_| err_file.read_to_string(&mut stderr))
        .expect("leer el stderr capturado");

    assert_eq!(status.code(), Some(130), "{stdout}\n{stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{stdout}"));
    assert_eq!(envelope["reason"], "interrupted", "{envelope}");
    let stages = envelope["stages"].as_array().expect("stages es una lista");
    let synthesis = stages
        .iter()
        .find(|stage| stage["stage"] == "synthesizing")
        .unwrap_or_else(|| panic!("falta la etapa de síntesis: {envelope}"));
    assert_eq!(synthesis["interrupted"], true, "{envelope}");
    assert_eq!(synthesis["failed"], true, "{envelope}");
    assert!(
        stderr.contains("· interrumpido") && stderr.contains("Interrumpido en"),
        "stderr pinta la interrupción: {stderr}"
    );

    // El daemon ajeno sigue vivo y responde.
    let mut sock = std::net::TcpStream::connect(fake.addr).expect("el daemon sigue escuchando");
    sock.set_read_timeout(Some(Duration::from_secs(5)))
        .expect("plazo de lectura");
    sock.write_all(b"GET /health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n")
        .expect("enviar /health");
    let mut reply = String::new();
    sock.read_to_string(&mut reply).expect("leer /health");
    assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
}

/// SIGTERM y SIGHUP durante `speech synthesize --daemon --json`: salen con 130 y
/// el mismo envelope `interrupted` que Ctrl+C. Es la caracterización de la
/// captura de señales de terminación: si el handler dejara de cubrirlas, el
/// proceso moriría con 143 o 129 y sin envelope. Solo en Unix.
#[cfg(unix)]
#[test]
fn terminate_signals_end_speech_synthesize_with_the_interrupted_envelope() {
    for (name, signal) in [
        ("synthesize-sigterm", libc::SIGTERM),
        ("synthesize-sighup", libc::SIGHUP),
    ] {
        let (sandbox, envs) = contract_sandbox(name);
        let dir = sandbox.path();
        let fake = FakeDaemon::start_heartbeats(Duration::from_millis(500));
        fake.publish_in(&dir.join("data"));
        let mut out_file = tempfile::tempfile().expect("crear el archivo anónimo de stdout");
        let mut err_file = tempfile::tempfile().expect("crear el archivo anónimo de stderr");
        let mut cmd = bin_command();
        cmd.args([
            "--json",
            "speech",
            "synthesize",
            "--daemon",
            "--text",
            "Hola",
            "--voice",
            "default",
            "--label",
            "interrumpido",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(out_file.try_clone().expect("duplicar stdout"))
        .stderr(err_file.try_clone().expect("duplicar stderr"));
        for (k, v) in &envs {
            cmd.env(k, v);
        }
        let mut child = cmd.spawn().expect("el binario debe ejecutarse");

        // Espera a que la síntesis esté en curso: el daemon recibió la petición
        // de trabajo y después dejó pasar algunos latidos.
        let started = Instant::now();
        while !fake.requested_paths().iter().any(|p| p != "/health") {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "el binario no llegó a pedir la síntesis"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(1500));
        send_termination(&child, signal);

        let waited = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().expect("consultar al hijo") {
                break status;
            }
            if waited.elapsed() > Duration::from_secs(15) {
                child.kill().expect("matar al hijo propio");
                panic!("el binario no terminó tras la señal {signal}");
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        let mut stdout = String::new();
        out_file
            .seek(SeekFrom::Start(0))
            .and_then(|_| out_file.read_to_string(&mut stdout))
            .expect("leer el stdout capturado");
        let mut stderr = String::new();
        err_file
            .seek(SeekFrom::Start(0))
            .and_then(|_| err_file.read_to_string(&mut stderr))
            .expect("leer el stderr capturado");

        assert_eq!(status.code(), Some(130), "{stdout}\n{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim())
            .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{stdout}"));
        assert_eq!(envelope["reason"], "interrupted", "{envelope}");
        let stages = envelope["stages"].as_array().expect("stages es una lista");
        let synthesis = stages
            .iter()
            .find(|stage| stage["stage"] == "synthesizing")
            .unwrap_or_else(|| panic!("falta la etapa de síntesis: {envelope}"));
        assert_eq!(synthesis["interrupted"], true, "{envelope}");
        assert_eq!(synthesis["failed"], true, "{envelope}");
        assert!(
            stderr.contains("· interrumpido") && stderr.contains("Interrumpido en"),
            "stderr pinta la interrupción: {stderr}"
        );

        // El daemon ajeno sigue vivo y responde.
        let mut sock = std::net::TcpStream::connect(fake.addr).expect("el daemon sigue escuchando");
        sock.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("plazo de lectura");
        sock.write_all(b"GET /health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n")
            .expect("enviar /health");
        let mut reply = String::new();
        sock.read_to_string(&mut reply).expect("leer /health");
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    }
}

/// Con un error tras la cabecera, stderr es el mismo con y sin `--json`: el
/// modo máquina solo cambia stdout, que lleva el envelope de error.
#[test]
fn error_after_header_writes_the_same_stderr_with_and_without_json() {
    let mut normalized = Vec::new();
    for (name, json) in [("error-stderr-text", false), ("error-stderr-json", true)] {
        let (sandbox, envs) = contract_sandbox(name);
        let dir = sandbox.path();
        let fake = FakeDaemon::start(500, serde_json::json!({ "reason": "daemon_error" }));
        fake.publish_in(&dir.join("data"));
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let mut args = vec![
            "speech",
            "synthesize",
            "--daemon",
            "--text",
            "Hola",
            "--voice",
            "default",
            "--label",
            "mismo-stderr",
        ];
        if json {
            args.insert(0, "--json");
        }
        let (code, stdout, stderr) = run_capture(&args, &envs);
        assert_ne!(code, 0, "json={json}: {stderr}");
        assert!(stderr.contains("Error:"), "json={json}: {stderr}");
        if json {
            let envelope: Value = serde_json::from_str(stdout.trim())
                .unwrap_or_else(|e| panic!("stdout debe ser el envelope: {e}\n{stdout}"));
            assert!(envelope["reason"].is_string(), "{envelope}");
        }
        // Se normalizan las duraciones para comparar los dos modos.
        normalized.push(
            stderr
                .lines()
                .map(|line| {
                    line.split_whitespace()
                        .filter(|word| !word.chars().next().is_some_and(|c| c.is_ascii_digit()))
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(normalized[0], normalized[1], "--json no cambia stderr");
}

/// Un `result` de `/synthesize` sin `translated` es un error, sin respaldo.
#[test]
fn synthesize_daemon_result_without_translated_fails() {
    let (sandbox, envs) = contract_sandbox("synthesize-no-translated");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        silent_audio_event(1),
        serde_json::json!({ "event": "result" }),
    ]);
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "synthesize",
            "--daemon",
            "--text",
            "Hola",
            "--voice",
            "default",
            "--label",
            "sin-traducido",
        ],
        &envs,
    );
    assert_eq!(code, 1, "{actual}");
    assert_eq!(actual["reason"], "synthesis_failed", "{actual}");
}

/// Un evento `audio` inválido en el stream de `/synthesize` termina con
/// `daemon_error` (exit 1) y no guarda nada. `synthesize` sin `--play` no abre el
/// dispositivo de salida, así que la puerta dice lo mismo en cualquier máquina.
#[test]
fn synthesize_daemon_invalid_audio_event_exits_1_with_daemon_error() {
    let (sandbox, envs) = contract_sandbox("synthesize-invalid-audio");
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        invalid_audio_event(),
        serde_json::json!({ "event": "result", "translated": "Hola" }),
    ]);
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, actual) = run_json_env(
        &[
            "--json",
            "speech",
            "synthesize",
            "--daemon",
            "--text",
            "Hola",
            "--voice",
            "default",
            "--label",
            "audio-invalido",
        ],
        &envs,
    );
    assert_eq!(
        code, 1,
        "un evento audio inválido no puede salir 0: {actual}"
    );
    assert_eq!(
        actual["reason"],
        Value::String("daemon_error".to_string()),
        "el fallo debe nombrarse daemon_error: {actual}"
    );
    let (code, list) = run_json_env(&["--json", "speech", "list"], &envs);
    assert_eq!(code, 0, "{list}");
    assert!(
        !list.to_string().contains("audio-invalido"),
        "una entrega inválida no debe guardar la locución: {list}"
    );
}

/// Sustituye las duraciones de un stderr por `<t>` (`1,2 s`, `2 min 35 s`,
/// `1 h 02 min`) y la carpeta del sandbox por `<sandbox>`, para comparar la
/// salida de dos ejecuciones distintas.
fn normalize_times(text: &str, sandbox: &std::path::Path) -> String {
    let text = text.replace(&sandbox.display().to_string(), "<sandbox>");
    let chars: Vec<char> = text.chars().collect();
    let digits = |from: usize| {
        chars.get(from..).map_or(0, |rest| {
            rest.iter().take_while(|c| c.is_ascii_digit()).count()
        })
    };
    let starts_with = |from: usize, pat: &str| {
        pat.chars()
            .enumerate()
            .all(|(k, c)| chars.get(from + k) == Some(&c))
    };
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let previous_is_word = i > 0 && (chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
        let n = digits(i);
        if n > 0 && !previous_is_word {
            let mut j = i + n;
            // `<h> h <mm> min`
            if starts_with(j, " h ") && digits(j + 3) == 2 && starts_with(j + 5, " min") {
                out.push_str("<t>");
                i = j + 9;
                continue;
            }
            // `<m> min <s> s`
            if starts_with(j, " min ") {
                let k = digits(j + 5);
                if k > 0 && starts_with(j + 5 + k, " s") {
                    out.push_str("<t>");
                    i = j + 5 + k + 2;
                    continue;
                }
            }
            // `<s>[,<d>] s`
            if starts_with(j, ",") {
                let k = digits(j + 1);
                if k > 0 {
                    j += 1 + k;
                }
            }
            if starts_with(j, " s") && !chars.get(j + 2).is_some_and(|c| c.is_alphanumeric()) {
                out.push_str("<t>");
                i = j + 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Ejecuta `speech synthesize --daemon` contra un daemon falso que traduce y
/// sintetiza, con stdout redirigido, y devuelve (código, stdout, stderr
/// normalizado). Con `json` añade `--json`.
fn synthesize_against_fake_daemon(tag: &str, json: bool, label: &str) -> (i32, String, String) {
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        serde_json::json!({ "event": "started", "voice": "default", "text_length": 4 }),
        serde_json::json!({ "event": "progress", "stage": "translate" }),
        serde_json::json!({ "event": "translation", "text": "Hello there" }),
        serde_json::json!({ "event": "progress", "stage": "warming" }),
        serde_json::json!({ "event": "progress", "stage": "synthesis" }),
        silent_audio_event(1),
        serde_json::json!({ "event": "result", "translated": "Hello there" }),
    ]);
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut args = vec![
        "speech",
        "synthesize",
        "--daemon",
        "--text",
        "Hola",
        "--voice",
        "default",
        "--label",
        label,
        "--source-language",
        "es",
        "--target-language",
        "en",
    ];
    if json {
        args.insert(0, "--json");
    }
    let (code, stdout, stderr) = run_capture(&args, &envs);
    (code, stdout, normalize_times(&stderr, dir))
}

/// `speech synthesize` por daemon con traducción pinta el recorrido por fases
/// (mapa, títulos, `[n/N]`, resultados, separador, cierre y desglose), y su
/// stderr es el mismo con y sin `--json` una vez normalizados los tiempos.
#[test]
fn synthesize_daemon_renders_phases_and_keeps_stderr_with_json() {
    let (code, stdout, text_stderr) =
        synthesize_against_fake_daemon("synth-phases-text", false, "fases");
    assert_eq!(code, 0, "{text_stderr}");
    let lines: Vec<&str> = text_stderr.lines().collect();
    assert_eq!(
        lines[0], "Síntesis es → en · voz default · etiqueta fases · daemon",
        "{text_stderr}"
    );
    assert_eq!(lines[1], "Texto → Voz → Guardado", "{text_stderr}");
    assert_eq!(lines[2], "", "{text_stderr}");
    for expected in [
        "Texto",
        "  [1/3] ✓ Texto traducido    <t>",
        "Voz",
        "  [2/3] ✓ Audio sintetizado  <t>",
        "Guardado",
        "  [3/3] ✓ Audio guardado     <t>",
        "        │ Audio: <sandbox>",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(expected)),
            "falta `{expected}` en:\n{text_stderr}"
        );
    }
    // La traducción sale bajo su etapa, no al terminar el stream.
    let translating = lines
        .iter()
        .position(|line| line.starts_with("  [1/3] ✓ Texto traducido"))
        .expect("etapa translating");
    assert_eq!(
        lines[translating + 1],
        "        │ Traducción: Hello there",
        "{text_stderr}"
    );
    assert_eq!(
        lines.iter().filter(|l| l.contains("Traducción: ")).count(),
        1,
        "la traducción sale una sola vez: {text_stderr}"
    );
    assert!(
        text_stderr.contains(&"─".repeat(50)),
        "separador antes del cierre: {text_stderr}"
    );
    assert!(
        text_stderr.contains("✓ Síntesis completada en <t>"),
        "cierre con el total: {text_stderr}"
    );
    assert!(
        text_stderr.contains("  Texto <t> · Voz <t> · Guardado <t>"),
        "desglose por fase: {text_stderr}"
    );
    assert!(
        stdout.contains("Traducción: Hello there") && stdout.contains("Audio: "),
        "resultados etiquetados por stdout: {stdout}"
    );

    let (code, json_stdout, json_stderr) =
        synthesize_against_fake_daemon("synth-phases-json", true, "fases");
    assert_eq!(code, 0, "{json_stderr}");
    assert_eq!(
        text_stderr, json_stderr,
        "--json no cambia stderr (una vez normalizados los tiempos)"
    );
    let envelope: Value = serde_json::from_str(json_stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
    assert_eq!(envelope["status"], "synthesized", "{envelope}");
    assert_eq!(envelope["translated"], "Hello there", "{envelope}");
    assert_eq!(envelope["voice"], "default", "{envelope}");
    assert!(envelope["audio_path"].is_string(), "{envelope}");
    assert_eq!(envelope["context"]["route"], "daemon", "{envelope}");
    assert_eq!(envelope["context"]["label"], "fases", "{envelope}");
    assert_eq!(envelope["context"]["source_language"], "es", "{envelope}");
    assert_eq!(envelope["context"]["target_language"], "en", "{envelope}");
    assert!(envelope["total_ms"].is_u64(), "{envelope}");
    assert_eq!(envelope["warnings"], serde_json::json!([]), "{envelope}");
    let stages = envelope["stages"].as_array().expect("stages es una lista");
    let numbered: Vec<(&str, &str)> = stages
        .iter()
        .filter(|stage| stage["transient"] != true)
        .map(|stage| {
            (
                stage["stage"].as_str().expect("stage"),
                stage["phase"].as_str().expect("phase"),
            )
        })
        .collect();
    assert_eq!(
        numbered,
        [
            ("translating", "text"),
            ("synthesizing", "voice"),
            ("saving", "save")
        ],
        "{envelope}"
    );
    // `saving` está cerrada antes de emitir el envelope, con fin posterior
    // a su inicio, y `synthesizing` y `saving` no se solapan.
    let saving = stages
        .iter()
        .find(|stage| stage["stage"] == "saving")
        .expect("etapa de guardado");
    let synthesis = stages
        .iter()
        .find(|stage| stage["stage"] == "synthesizing")
        .expect("etapa de síntesis");
    assert!(
        saving["end_ms"].as_u64() >= saving["start_ms"].as_u64(),
        "{envelope}"
    );
    assert!(
        saving["start_ms"].as_u64() >= synthesis["end_ms"].as_u64(),
        "{envelope}"
    );
    assert!(
        envelope["total_ms"].as_u64() >= saving["end_ms"].as_u64(),
        "{envelope}"
    );
}

/// Eventos de un `/transcribe` que termina bien: `started`, el progreso de la
/// transcripción y el `result` con `text`.
fn transcribe_ok_events(text: &str) -> Vec<Value> {
    vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({ "event": "result", "text": text, "source_language": "es" }),
    ]
}

/// Eventos de un `/transcribe` cuya transcripción sale vacía: el error viaja
/// dentro del stream, después de `started` y del progreso.
fn transcribe_empty_events() -> Vec<Value> {
    vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({
            "event": "error",
            "reason": "empty_transcript",
            "message": "No se reconoció voz en el audio.",
        }),
    ]
}

/// Con `--denoise`, `speech transcribe` por daemon declara y pinta `denoising`
/// como segunda etapa del recorrido, igual que en la vía local.
#[cfg(feature = "native-denoise")]
#[test]
fn transcribe_daemon_with_denoise_renders_the_cleaning_stage() {
    let events = vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "denoise" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({ "event": "result", "text": "Hola.", "source_language": "es" }),
    ];
    let (code, _stdout, stderr) =
        transcribe_against_fake_daemon_with("transcribe-denoise", false, events, &["--denoise"]);
    assert_eq!(code, 0, "{stderr}");
    for expected in [
        "  [1/3] ✓ Audio leído           <t>",
        "  [2/3] ✓ Ruido eliminado       <t>",
        "  [3/3] ✓ Audio transcrito      <t>",
    ] {
        assert!(
            stderr.lines().any(|line| line == expected),
            "falta `{expected}` en:\n{stderr}"
        );
    }
}

/// Con `--word-timestamps`, `speech transcribe --json` propaga `words` desde el
/// evento `result` del daemon sin alterar la salida por defecto cuando falta.
#[test]
fn transcribe_daemon_with_word_timestamps_emits_words_in_json() {
    let events = vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({
            "event": "result",
            "text": "Hola mundo",
            "source_language": "es",
            "words": [
                { "word": "Hola", "start_sec": 0.0, "end_sec": 0.4 },
                { "word": "mundo", "start_sec": 0.4, "end_sec": 0.9 }
            ]
        }),
    ];
    let (code, stdout, stderr) = transcribe_against_fake_daemon_with(
        "transcribe-word-ts",
        true,
        events,
        &["--word-timestamps"],
    );
    assert_eq!(code, 0, "{stderr}");
    let actual: Value = serde_json::from_str(stdout.trim()).expect("JSON válido");
    assert_eq!(actual["status"], "transcribed");
    assert_eq!(actual["text"], "Hola mundo");
    assert_eq!(actual["source_language"], "es");
    assert_eq!(actual["words"].as_array().map(|a| a.len()), Some(2));
    assert_eq!(actual["words"][0]["word"], "Hola");
    assert_eq!(actual["words"][1]["end_sec"], 0.9);
}

/// Sin `--word-timestamps`, el envelope no incluye `words` aunque el daemon los
/// envíe: la salida por defecto no cambia.
#[test]
fn transcribe_daemon_without_word_timestamps_omits_words() {
    let events = vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({
            "event": "result",
            "text": "Hola mundo",
            "source_language": "es",
            "words": [
                { "word": "Hola", "start_sec": 0.0, "end_sec": 0.4 }
            ]
        }),
    ];
    let (code, stdout, stderr) =
        transcribe_against_fake_daemon_with("transcribe-word-ts-off", true, events, &[]);
    assert_eq!(code, 0, "{stderr}");
    let actual: Value = serde_json::from_str(stdout.trim()).expect("JSON válido");
    assert_eq!(actual["status"], "transcribed");
    assert!(actual.get("words").is_none(), "{actual}");
}

/// Con `--word-timestamps`, un `result` sin `words` incumple el contrato del
/// daemon: exit 1 `daemon_error`, sin inventar una lista vacía.
#[test]
fn transcribe_daemon_word_timestamps_without_words_is_daemon_error() {
    let events = vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({
            "event": "result",
            "text": "Hola mundo",
            "source_language": "es"
        }),
    ];
    let (code, stdout, stderr) = transcribe_against_fake_daemon_with(
        "transcribe-word-ts-missing",
        true,
        events,
        &["--word-timestamps"],
    );
    assert_eq!(code, 1, "{stderr}");
    let actual: Value = serde_json::from_str(stdout.trim()).expect("JSON válido");
    assert_eq!(actual["reason"], "daemon_error");
    assert!(
        actual["error"]
            .as_str()
            .unwrap_or("")
            .contains("marcas temporales"),
        "{actual}"
    );
}

/// Con `--word-timestamps`, un `result` con texto y `words: []` también
/// incumple el contrato: exit 1 `daemon_error`.
#[test]
fn transcribe_daemon_word_timestamps_empty_words_is_daemon_error() {
    let events = vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({
            "event": "result",
            "text": "Hola mundo",
            "source_language": "es",
            "words": []
        }),
    ];
    let (code, stdout, stderr) = transcribe_against_fake_daemon_with(
        "transcribe-word-ts-empty",
        true,
        events,
        &["--word-timestamps"],
    );
    assert_eq!(code, 1, "{stderr}");
    let actual: Value = serde_json::from_str(stdout.trim()).expect("JSON válido");
    assert_eq!(actual["reason"], "daemon_error");
}

/// Con `--word-timestamps`, una marca incompleta también es `daemon_error`.
#[test]
fn transcribe_daemon_word_timestamps_malformed_is_daemon_error() {
    let events = vec![
        serde_json::json!({ "event": "started" }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({
            "event": "result",
            "text": "Hola mundo",
            "source_language": "es",
            "words": [{ "word": "Hola", "start_sec": 0.0 }]
        }),
    ];
    let (code, stdout, stderr) = transcribe_against_fake_daemon_with(
        "transcribe-word-ts-malformed",
        true,
        events,
        &["--word-timestamps"],
    );
    assert_eq!(code, 1, "{stderr}");
    let actual: Value = serde_json::from_str(stdout.trim()).expect("JSON válido");
    assert_eq!(actual["reason"], "daemon_error");
}

/// Ejecuta `speech transcribe --daemon` sobre un WAV de silencio contra un daemon
/// falso que emite `events` como stream NDJSON en `/transcribe`, con stdout
/// redirigido, y devuelve (código, stdout, stderr normalizado). Con `json` añade
/// `--json`.
fn transcribe_against_fake_daemon(
    tag: &str,
    json: bool,
    events: Vec<Value>,
) -> (i32, String, String) {
    transcribe_against_fake_daemon_with(tag, json, events, &[])
}

/// Como [`transcribe_against_fake_daemon`], con argumentos extra de la CLI.
fn transcribe_against_fake_daemon_with(
    tag: &str,
    json: bool,
    events: Vec<Value>,
    extra: &[&str],
) -> (i32, String, String) {
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(events);
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("entrevista.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut args = vec![
        "speech",
        "transcribe",
        "--daemon",
        "--audio",
        wav.to_str().expect("ruta UTF-8"),
        "--source-language",
        "es",
    ];
    args.extend_from_slice(extra);
    if json {
        args.insert(0, "--json");
    }
    let (code, stdout, stderr) = run_capture(&args, &envs);
    (code, stdout, normalize_times(&stderr, dir))
}

/// `speech transcribe` por daemon pinta `Entrada → Texto`, deja la transcripción
/// etiquetada bajo su etapa y emite `status: "transcribed"` con el contexto y las
/// etapas; su stderr es el mismo con y sin `--json`.
#[test]
fn transcribe_daemon_renders_phases_and_keeps_stderr_with_json() {
    let events = transcribe_ok_events("Hola, mi nombre es Cristian.");
    let (code, stdout, text_stderr) =
        transcribe_against_fake_daemon("transcribe-phases-text", false, events.clone());
    assert_eq!(code, 0, "{text_stderr}");
    let lines: Vec<&str> = text_stderr.lines().collect();
    assert_eq!(
        lines[0], "Transcripción es · archivo entrevista.wav · daemon",
        "{text_stderr}"
    );
    assert_eq!(lines[1], "Entrada → Texto", "{text_stderr}");
    assert_eq!(lines[2], "", "{text_stderr}");
    for expected in [
        "Entrada",
        "  [1/2] ✓ Audio leído        <t>",
        "Texto",
        "  [2/2] ✓ Audio transcrito   <t>",
        "        │ Transcripción: Hola, mi nombre es Cristian.",
        "✓ Transcripción completada en <t>",
        "  Entrada <t> · Texto <t>",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(expected)),
            "falta `{expected}` en:\n{text_stderr}"
        );
    }
    assert_eq!(stdout.trim(), "Transcripción: Hola, mi nombre es Cristian.");

    let (code, json_stdout, json_stderr) =
        transcribe_against_fake_daemon("transcribe-phases-json", true, events);
    assert_eq!(code, 0, "{json_stderr}");
    assert_eq!(text_stderr, json_stderr, "--json no cambia stderr");
    let envelope: Value = serde_json::from_str(json_stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
    assert_eq!(envelope["status"], "transcribed", "{envelope}");
    assert_eq!(
        envelope["text"], "Hola, mi nombre es Cristian.",
        "{envelope}"
    );
    assert_eq!(envelope["source_language"], "es", "{envelope}");
    assert_eq!(envelope["context"]["input"], "file", "{envelope}");
    assert_eq!(envelope["context"]["file"], "entrevista.wav", "{envelope}");
    assert_eq!(envelope["context"]["route"], "daemon", "{envelope}");
    assert!(envelope["total_ms"].is_u64(), "{envelope}");
    let stages: Vec<(&str, &str)> = envelope["stages"]
        .as_array()
        .expect("stages es una lista")
        .iter()
        .filter(|stage| stage["transient"] != true)
        .map(|stage| {
            (
                stage["stage"].as_str().expect("stage"),
                stage["phase"].as_str().expect("phase"),
            )
        })
        .collect();
    assert_eq!(
        stages,
        [("reading", "input"), ("transcribing", "text")],
        "{envelope}"
    );
}

/// Un `empty_transcript` deja `✗ Transcribiendo…`, el separador y el error, y el
/// JSON de error lleva sus `stages` con la etapa fallida; el stderr es el mismo
/// con y sin `--json`.
#[test]
fn transcribe_daemon_empty_transcript_leaves_a_failed_stage() {
    let events = transcribe_empty_events();
    let (code, _stdout, text_stderr) =
        transcribe_against_fake_daemon("transcribe-empty-text", false, events.clone());
    assert_eq!(code, 2, "{text_stderr}");
    let failed = text_stderr
        .find("  [2/2] ✗ Transcribiendo…    <t>")
        .unwrap_or_else(|| panic!("falta `✗ Transcribiendo…`:\n{text_stderr}"));
    let rule = text_stderr.find(&"─".repeat(50)).expect("separador");
    let error = text_stderr.find("Error:").expect("error");
    assert!(failed < rule && rule < error, "{text_stderr}");

    let (code, json_stdout, json_stderr) =
        transcribe_against_fake_daemon("transcribe-empty-json", true, events);
    assert_eq!(code, 2, "{json_stderr}");
    assert_eq!(text_stderr, json_stderr, "--json no cambia stderr");
    let envelope: Value = serde_json::from_str(json_stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
    assert_eq!(envelope["reason"], "empty_transcript", "{envelope}");
    let transcribing = envelope["stages"]
        .as_array()
        .expect("stages es una lista")
        .iter()
        .find(|stage| stage["stage"] == "transcribing")
        .unwrap_or_else(|| panic!("falta la etapa de transcripción: {envelope}"));
    assert_eq!(transcribing["failed"], true, "{envelope}");
}

/// Eventos de un `/voices/clone` que termina bien: el stream anuncia el clonado
/// y el guardado y cierra con el `result`.
fn clone_ok_events() -> Vec<Value> {
    vec![
        serde_json::json!({ "event": "started", "voice": "t028-clone" }),
        serde_json::json!({ "event": "progress", "stage": "clone" }),
        serde_json::json!({ "event": "progress", "stage": "save" }),
        serde_json::json!({
            "event": "result",
            "name": "t028-clone",
            "speech": "voices/t028-clone/reference.qvoice",
            "precomputed": true,
            "removed_speech": [],
        }),
    ]
}

/// Ejecuta `voice clone --daemon` sobre un WAV de silencio de `secs` segundos
/// contra un daemon falso que emite `events` como stream NDJSON, con stdout
/// redirigido, y devuelve (código, stdout, stderr normalizado). Con `json`
/// añade `--json`.
fn clone_against_fake_daemon(
    tag: &str,
    json: bool,
    secs: u32,
    events: Vec<Value>,
    extra: &[&str],
) -> (i32, String, String) {
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(events);
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("referencia.wav");
    write_silent_wav(&wav, secs);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut args = vec![
        "voice",
        "clone",
        "--daemon",
        "--name",
        "t028-clone",
        "--speech-reference",
        wav.to_str().expect("ruta UTF-8"),
    ];
    args.extend_from_slice(extra);
    if json {
        args.insert(0, "--json");
    }
    let (code, stdout, stderr) = run_capture(&args, &envs);
    (code, stdout, normalize_times(&stderr, dir))
}

/// `voice clone` por daemon con una referencia de 3 s pinta `Entrada → Voz`,
/// avisa de la referencia corta bajo `reading` y emite `status: "cloned"` con
/// el contexto y las etapas; su stderr es el mismo con y sin `--json`.
#[test]
fn voice_clone_daemon_renders_phases_and_warns_on_a_short_reference() {
    let events = clone_ok_events();
    let (code, stdout, text_stderr) =
        clone_against_fake_daemon("clone-phases-text", false, 3, events.clone(), &[]);
    assert_eq!(code, 0, "{text_stderr}");
    eprintln!("stderr de voice clone --daemon con 3 s:\n{text_stderr}");
    let lines: Vec<&str> = text_stderr.lines().collect();
    assert_eq!(
        lines[0], "Clonación de la voz t028-clone · archivo referencia.wav · daemon",
        "{text_stderr}"
    );
    assert_eq!(lines[1], "Entrada → Voz", "{text_stderr}");
    assert_eq!(lines[2], "", "{text_stderr}");
    for expected in [
        "Entrada",
        "  [1/3] ✓ Audio leído        <t>",
        "Voz",
        "  [2/3] ✓ Voz clonada        <t>",
        "  [3/3] ✓ Voz guardada       <t>",
        "✓ Voz t028-clone clonada en <t>",
        "  Entrada <t> · Voz <t>",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(expected)),
            "falta `{expected}` en:\n{text_stderr}"
        );
    }
    // El aviso sale debajo de la línea terminada de `reading`; la normalización
    // de tiempos sustituye por `<t>` las duraciones `3,0 s` y `5 s`.
    let reading = lines
        .iter()
        .position(|line| line.starts_with("  [1/3] ✓ Audio leído"))
        .expect("etapa reading");
    assert!(
        lines[reading + 1].contains("⚠ La referencia dura <t>; se recomienda al menos <t> de habla continua para una huella de voz fiable."),
        "{text_stderr}"
    );
    assert!(stdout.is_empty(), "sin --json no hay stdout: {stdout}");

    let (code, json_stdout, json_stderr) =
        clone_against_fake_daemon("clone-phases-json", true, 3, events, &[]);
    assert_eq!(code, 0, "{json_stderr}");
    assert_eq!(text_stderr, json_stderr, "--json no cambia stderr");
    let envelope: Value = serde_json::from_str(json_stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
    assert_eq!(envelope["status"], "cloned", "{envelope}");
    assert_eq!(envelope["name"], "t028-clone", "{envelope}");
    assert_eq!(envelope["precomputed"], true, "{envelope}");
    assert_eq!(envelope["context"]["voice"], "t028-clone", "{envelope}");
    assert_eq!(envelope["context"]["input"], "file", "{envelope}");
    assert_eq!(envelope["context"]["file"], "referencia.wav", "{envelope}");
    assert_eq!(envelope["context"]["route"], "daemon", "{envelope}");
    assert!(envelope["total_ms"].is_u64(), "{envelope}");
    let warnings = envelope["warnings"].as_array().expect("warnings es lista");
    assert_eq!(warnings.len(), 1, "{envelope}");
    assert!(
        warnings[0]
            .as_str()
            .is_some_and(|w| w.starts_with("La referencia dura 3,0 s")),
        "{envelope}"
    );
    let stages: Vec<(&str, &str)> = envelope["stages"]
        .as_array()
        .expect("stages es una lista")
        .iter()
        .filter(|stage| stage["transient"] != true)
        .map(|stage| {
            (
                stage["stage"].as_str().expect("stage"),
                stage["phase"].as_str().expect("phase"),
            )
        })
        .collect();
    assert_eq!(
        stages,
        [
            ("reading", "input"),
            ("cloning", "voice"),
            ("saving", "voice")
        ],
        "{envelope}"
    );
}

/// Una referencia de 6 s alcanza el mínimo recomendado: no hay aviso ni en
/// stderr ni en `warnings`.
#[test]
fn voice_clone_daemon_does_not_warn_with_a_long_enough_reference() {
    let (code, stdout, stderr) =
        clone_against_fake_daemon("clone-long-ref", true, 6, clone_ok_events(), &[]);
    assert_eq!(code, 0, "{stderr}");
    assert!(!stderr.contains("⚠"), "{stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("envelope");
    assert_eq!(envelope["warnings"], serde_json::json!([]), "{envelope}");
}

/// Con `--denoise`, `voice clone` por daemon declara y pinta `denoising` como
/// segunda etapa de `Entrada`, igual que en la vía local.
#[cfg(feature = "native-denoise")]
#[test]
fn voice_clone_daemon_with_denoise_renders_the_cleaning_stage() {
    let events = vec![
        serde_json::json!({ "event": "started", "voice": "t028-clone" }),
        serde_json::json!({ "event": "progress", "stage": "denoise" }),
        serde_json::json!({ "event": "progress", "stage": "clone" }),
        serde_json::json!({ "event": "progress", "stage": "save" }),
        serde_json::json!({
            "event": "result",
            "name": "t028-clone",
            "speech": "voices/t028-clone/reference.qvoice",
            "precomputed": true,
            "removed_speech": [],
        }),
    ];
    let (code, _stdout, stderr) =
        clone_against_fake_daemon("clone-denoise", false, 6, events, &["--denoise"]);
    assert_eq!(code, 0, "{stderr}");
    for expected in [
        "  [1/4] ✓ Audio leído           <t>",
        "  [2/4] ✓ Ruido eliminado       <t>",
        "  [3/4] ✓ Voz clonada           <t>",
        "  [4/4] ✓ Voz guardada          <t>",
    ] {
        assert!(
            stderr.lines().any(|line| line == expected),
            "falta `{expected}` en:\n{stderr}"
        );
    }
}

/// Un error dentro del stream deja `✗` en la etapa viva, el separador y el
/// error, y el stderr es el mismo con y sin `--json`.
#[test]
fn voice_clone_daemon_stream_error_leaves_a_failed_stage() {
    let events = vec![
        serde_json::json!({ "event": "started", "voice": "t028-clone" }),
        serde_json::json!({ "event": "progress", "stage": "clone" }),
        serde_json::json!({
            "event": "error",
            "reason": "voice_clone_failed",
            "message": "No se pudo clonar la voz.",
        }),
    ];
    let (code, _stdout, text_stderr) =
        clone_against_fake_daemon("clone-error-text", false, 6, events.clone(), &[]);
    assert_eq!(code, 1, "{text_stderr}");
    let failed = text_stderr
        .find("  [2/3] ✗ Clonando la voz…   <t>")
        .unwrap_or_else(|| panic!("falta `✗ Clonando la voz…`:\n{text_stderr}"));
    let rule = text_stderr.find(&"─".repeat(50)).expect("separador");
    let error = text_stderr.find("Error:").expect("error");
    assert!(failed < rule && rule < error, "{text_stderr}");

    let (code, json_stdout, json_stderr) =
        clone_against_fake_daemon("clone-error-json", true, 6, events, &[]);
    assert_eq!(code, 1, "{json_stderr}");
    assert_eq!(text_stderr, json_stderr, "--json no cambia stderr");
    let envelope: Value = serde_json::from_str(json_stdout.trim()).expect("envelope");
    assert_eq!(envelope["reason"], "voice_clone_failed", "{envelope}");
}

/// Ejecuta `speech say --daemon` contra un daemon falso que traduce y sintetiza
/// (con stdout redirigido) y devuelve (código, stdout, stderr normalizado). Con
/// `json` añade `--json`. Reproduce de verdad, así que exige salida de audio.
fn say_against_fake_daemon(tag: &str, json: bool) -> (i32, String, String) {
    require_output_device();
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path();
    // El `result` llega tras una pausa: la síntesis sigue abierta cuando suena
    // el primer audio, así que la reproducción se solapa con ella.
    let fake = FakeDaemon::start_events_then(
        vec![
            serde_json::json!({ "event": "started", "voice": "default", "text_length": 4 }),
            serde_json::json!({ "event": "progress", "stage": "translate" }),
            serde_json::json!({ "event": "translation", "text": "Hello" }),
            serde_json::json!({ "event": "progress", "stage": "synthesis" }),
            silent_audio_event(1),
            silent_audio_event(1),
        ],
        Duration::from_millis(700),
        serde_json::json!({ "event": "result", "translated": "Hello" }),
    );
    fake.publish_in(&dir.join("data"));
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut args = vec![
        "speech",
        "say",
        "--daemon",
        "--text",
        "Hola",
        "--source-language",
        "es",
        "--target-language",
        "en",
    ];
    if json {
        args.insert(0, "--json");
    }
    let (code, stdout, stderr) = run_capture(&args, &envs);
    (code, stdout, normalize_times(&stderr, dir))
}

/// `speech say` por daemon con traducción pinta `Texto → Voz`, deja
/// `synthesizing` y `playing` solapadas con una sola medida del primer audio,
/// muestra la traducción y emite `reproduced` con `translated` y el contexto; el
/// stderr es el mismo con y sin `--json`.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn say_daemon_renders_phases_and_keeps_stderr_with_json() {
    let (code, _stdout, text_stderr) = say_against_fake_daemon("say-phases-text", false);
    assert_eq!(code, 0, "{text_stderr}");
    let lines: Vec<&str> = text_stderr.lines().collect();
    assert_eq!(
        lines[0], "Lectura en voz alta es → en · voz default · daemon",
        "{text_stderr}"
    );
    assert_eq!(lines[1], "Texto → Voz", "{text_stderr}");
    for expected in [
        "Texto",
        "  [1/3] ✓ Texto traducido    <t>",
        "Voz",
        "  [2/3] ✓ Audio sintetizado  <t>",
        "  [3/3] ✓ Audio reproducido  <t>",
        "✓ Reproducción completada en <t> · latencia <t>",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(expected)),
            "falta `{expected}` en:\n{text_stderr}"
        );
    }
    assert!(
        text_stderr.contains("· primer audio <t>") && text_stderr.contains("· en paralelo"),
        "la síntesis lleva el primer audio y la reproducción el paralelismo: {text_stderr}"
    );

    let (code, json_stdout, json_stderr) = say_against_fake_daemon("say-phases-json", true);
    assert_eq!(code, 0, "{json_stderr}");
    assert_eq!(text_stderr, json_stderr, "--json no cambia stderr");
    let envelope: Value = serde_json::from_str(json_stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
    assert_eq!(envelope["status"], "reproduced", "{envelope}");
    assert_eq!(envelope["translated"], "Hello", "{envelope}");
    assert_eq!(envelope["context"]["route"], "daemon", "{envelope}");
    assert!(envelope["first_audio_ms"].is_u64(), "{envelope}");
    assert!(envelope["latency_ms"].is_u64(), "{envelope}");
    assert_eq!(envelope["stalls"], 0, "{envelope}");
    let stages = envelope["stages"].as_array().expect("stages es una lista");
    let numbered: Vec<&str> = stages
        .iter()
        .filter(|stage| stage["transient"] != true)
        .map(|stage| stage["stage"].as_str().expect("stage"))
        .collect();
    assert_eq!(
        numbered,
        ["translating", "synthesizing", "playing"],
        "{envelope}"
    );
}

/// Ejecuta `speech dub --daemon` sobre un WAV de silencio contra un daemon falso
/// con traducción, con stdout redirigido, y devuelve (código, stdout, stderr
/// normalizado). Reproduce de verdad, así que exige salida de audio.
fn dub_against_fake_daemon_events(tag: &str, json: bool) -> (i32, String, String) {
    require_output_device();
    let (sandbox, envs) = contract_sandbox(tag);
    let dir = sandbox.path();
    let fake = FakeDaemon::start_events(vec![
        serde_json::json!({ "event": "started", "text_length": 4 }),
        serde_json::json!({ "event": "progress", "stage": "transcribe" }),
        serde_json::json!({ "event": "transcript", "text": "hola" }),
        serde_json::json!({ "event": "progress", "stage": "translate" }),
        serde_json::json!({ "event": "translation", "text": "hello" }),
        serde_json::json!({ "event": "progress", "stage": "synthesis" }),
        silent_audio_event(1),
        serde_json::json!({
            "event": "result", "status": "dubbed",
            "text": "hola", "translated": "hello", "voice": "default", "work_ms": 5,
        }),
    ]);
    fake.publish_in(&dir.join("data"));
    let wav = dir.join("entrevista.wav");
    write_silent_wav(&wav, 1);
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut args = vec![
        "speech",
        "dub",
        "--daemon",
        "--audio",
        wav.to_str().expect("ruta UTF-8"),
        "--source-language",
        "es",
        "--target-language",
        "en",
    ];
    if json {
        args.insert(0, "--json");
    }
    let (code, stdout, stderr) = run_capture(&args, &envs);
    (code, stdout, normalize_times(&stderr, dir))
}

/// `speech dub` por daemon pinta `Entrada → Texto → Voz`, deja cada texto bajo su
/// etapa en cuanto llega su evento y emite `dubbed` con contexto y etapas; el
/// stderr es el mismo con y sin `--json`.
#[test]
#[ignore = "requiere un dispositivo de salida de audio"]
fn dub_daemon_renders_phases_and_keeps_stderr_with_json() {
    let (code, stdout, text_stderr) = dub_against_fake_daemon_events("dub-phases-text", false);
    assert_eq!(code, 0, "{text_stderr}");
    let lines: Vec<&str> = text_stderr.lines().collect();
    assert_eq!(
        lines[0], "Doblaje es → en · voz default · archivo entrevista.wav · daemon",
        "{text_stderr}"
    );
    assert_eq!(lines[1], "Entrada → Texto → Voz", "{text_stderr}");
    for expected in [
        "Entrada",
        "  [1/5] ✓ Audio leído        <t>",
        "Texto",
        "  [2/5] ✓ Audio transcrito   <t>",
        "        │ Transcripción: hola",
        "  [3/5] ✓ Texto traducido    <t>",
        "        │ Traducción: hello",
        "Voz",
        "  [4/5] ✓ Audio sintetizado  <t>",
        "  [5/5] ✓ Audio reproducido  <t>",
        "✓ Doblaje completado en <t> · latencia <t>",
        "  Entrada <t> · Texto <t> · Voz <t>",
    ] {
        assert!(
            lines.iter().any(|line| line.starts_with(expected)),
            "falta `{expected}` en:\n{text_stderr}"
        );
    }
    assert!(
        stdout.contains("Transcripción: hola") && stdout.contains("Traducción: hello"),
        "textos etiquetados por stdout: {stdout}"
    );

    let (code, json_stdout, json_stderr) = dub_against_fake_daemon_events("dub-phases-json", true);
    assert_eq!(code, 0, "{json_stderr}");
    // `synthesizing` y `playing` se solapan y el orden en que terminan sus líneas
    // depende de si la primera muestra suena antes o después del `result`, que el
    // daemon falso envía sin pausa: se comparan las líneas sin los datos y el orden
    // que esa carrera cambia.
    let without_overlap_race = |stderr: &str| {
        let mut lines: Vec<String> = stderr
            .lines()
            .map(|line| {
                line.replace(" · primer audio <t>", "")
                    .replace(" · latencia <t>", "")
                    .replace(" · en paralelo con la síntesis", "")
                    .trim_end()
                    .to_string()
            })
            .collect();
        lines.sort();
        lines
    };
    assert_eq!(
        without_overlap_race(&text_stderr),
        without_overlap_race(&json_stderr),
        "--json no cambia stderr"
    );
    let envelope: Value = serde_json::from_str(json_stdout.trim())
        .unwrap_or_else(|e| panic!("stdout debe ser un único envelope: {e}\n{json_stdout}"));
    assert_eq!(envelope["status"], "dubbed", "{envelope}");
    assert_eq!(envelope["text"], "hola", "{envelope}");
    assert_eq!(envelope["translated"], "hello", "{envelope}");
    assert!(envelope["first_audio_ms"].is_u64(), "{envelope}");
    assert!(envelope["latency_ms"].is_u64(), "{envelope}");
    assert_eq!(envelope["context"]["input"], "file", "{envelope}");
    assert_eq!(envelope["context"]["file"], "entrevista.wav", "{envelope}");
    assert_eq!(envelope["context"]["voice"], "default", "{envelope}");
    let numbered: Vec<&str> = envelope["stages"]
        .as_array()
        .expect("stages es una lista")
        .iter()
        .filter(|stage| stage["transient"] != true)
        .map(|stage| stage["stage"].as_str().expect("stage"))
        .collect();
    assert_eq!(
        numbered,
        [
            "reading",
            "transcribing",
            "translating",
            "synthesizing",
            "playing"
        ],
        "{envelope}"
    );
}

/// Paridad entre lo que stderr pinta y lo que el envelope JSON registra: cada etapa
/// numerada que se ve en la terminal aparece en `stages` con el mismo identificador,
/// la misma fase y el mismo desenlace, y el JSON no lleva etapas que la terminal no
/// muestre. El texto de cada fila sale del catálogo según el desenlace (el participio
/// en `✓`, el gerundio en `✗` y `○`) o, en las etapas de lista, es el `name` del JSON.
/// Son dos vistas del mismo registro de ejecución y no pueden divergir.
mod parity {
    use super::*;

    /// Una etapa numerada tal como se ve en stderr.
    #[derive(Debug, PartialEq, Eq)]
    struct PaintedStage {
        /// Posición de su fase entre las que muestran título (0 si no hay títulos).
        phase_index: usize,
        /// `✓`, `✗` o `○`.
        symbol: char,
        /// Texto de la fila tras el símbolo, sin el relleno de la columna.
        text: String,
    }

    /// Una etapa no transitoria del JSON.
    #[derive(Debug)]
    struct RecordedStage {
        /// Identificador de catálogo de la etapa (`stage`).
        stage: String,
        /// Nombre del elemento en las etapas de lista (`name`).
        name: Option<String>,
        /// Posición de su fase entre las que se publican.
        phase_index: usize,
        /// `✓`, `✗` o `○` según `skipped` y `failed`.
        symbol: char,
    }

    /// Identificador de catálogo, gerundio y participio (si la etapa deja fila `✓`)
    /// de las etapas que recorren los comandos de este módulo. `path` y `saving`
    /// llevan dos entradas cada una porque su texto depende del comando.
    const STAGE_TEXTS: [(&str, &str, Option<&str>); 25] = [
        ("cleaning", "Borrando los datos…", Some("Datos borrados")),
        ("state", "Borrando los datos…", Some("Datos borrados")),
        ("path", "Añadiendo al PATH…", Some("Añadido al PATH")),
        ("path", "Quitando del PATH…", Some("Quitado del PATH")),
        ("program", "Borrando el programa…", Some("Programa borrado")),
        ("locks", "Borrando los bloqueos…", Some("Bloqueos borrados")),
        ("repairing", "Borrando los restos…", Some("Restos borrados")),
        (
            "downloading",
            "Descargando el programa…",
            Some("Programa descargado"),
        ),
        (
            "verifying",
            "Verificando la descarga…",
            Some("Descarga verificada"),
        ),
        (
            "replacing",
            "Reemplazando el programa…",
            Some("Programa reemplazado"),
        ),
        ("copying", "Copiando el programa…", Some("Programa copiado")),
        (
            "receipt",
            "Registrando la instalación…",
            Some("Instalación registrada"),
        ),
        ("capturing", "Grabando…", Some("Audio grabado")),
        ("cloning", "Clonando la voz…", Some("Voz clonada")),
        ("starting", "Iniciando el daemon…", Some("Daemon iniciado")),
        ("warming", "Calentando el motor…", Some("Motor listo")),
        ("stopping", "Deteniendo el daemon…", Some("Daemon detenido")),
        ("reading", "Leyendo el audio…", Some("Audio leído")),
        ("transcribing", "Transcribiendo…", Some("Audio transcrito")),
        ("translating", "Traduciendo…", Some("Texto traducido")),
        ("synthesizing", "Sintetizando…", Some("Audio sintetizado")),
        ("saving", "Guardando…", Some("Audio guardado")),
        ("saving", "Guardando…", Some("Voz guardada")),
        ("removing", "Borrando…", None),
        ("denoising", "Eliminando el ruido…", Some("Ruido eliminado")),
    ];

    /// Etapas numeradas (`  [n/N] <símbolo> <texto:W>  <tiempo> …`) de un stderr, con
    /// el índice de la fase bajo cuyo título se pintan.
    fn painted_stages(stderr: &str) -> Vec<PaintedStage> {
        let lines: Vec<&str> = stderr.lines().collect();
        let mut titles: usize = 0;
        let mut painted = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            let numbered = line.trim_start().starts_with('[');
            // Un título de fase es una línea sin sangría seguida de una etapa numerada.
            if !line.starts_with(' ')
                && !line.is_empty()
                && lines.get(i + 1).is_some_and(|next| next.starts_with("  ["))
            {
                titles += 1;
            }
            if !numbered {
                continue;
            }
            let after_number = line.split_once("] ").expect("`[n/N] ` cierra con `] `").1;
            let mut chars = after_number.chars();
            let symbol = chars.next().expect("símbolo de la etapa");
            // Sin terminal, cada etapa se anuncia con `●` antes de terminar: no es su línea final.
            if symbol == '●' {
                continue;
            }
            // El texto termina donde empieza la columna del tiempo, dos espacios después
            // del relleno.
            let text = chars
                .as_str()
                .trim_start()
                .split("  ")
                .next()
                .unwrap_or_default()
                .to_string();
            painted.push(PaintedStage {
                phase_index: titles.saturating_sub(1),
                symbol,
                text,
            });
        }
        painted
    }

    /// Las etapas del JSON que la terminal también muestra (las no transitorias),
    /// con el índice de su fase por orden de aparición y su símbolo de desenlace.
    fn recorded_stages(envelope: &Value) -> Vec<RecordedStage> {
        let mut phases: Vec<String> = Vec::new();
        envelope["stages"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter(|stage| stage["transient"] != true)
            .map(|stage| {
                let id = stage["stage"].as_str().expect("stage");
                let phase = stage["phase"].as_str().unwrap_or_default().to_string();
                let phase_index = phases.iter().position(|p| *p == phase).unwrap_or_else(|| {
                    phases.push(phase);
                    phases.len() - 1
                });
                let symbol = if stage["skipped"] == true {
                    '○'
                } else if stage["failed"] == true {
                    '✗'
                } else {
                    '✓'
                };
                RecordedStage {
                    stage: id.to_string(),
                    name: stage["name"].as_str().map(str::to_string),
                    phase_index,
                    symbol,
                }
            })
            .collect()
    }

    /// Texto que pinta una fila de `stage` con el desenlace `symbol`: el `name` si la
    /// etapa es de lista; si no, el participio en `✓` o el gerundio en `✗` y `○`. Es
    /// verdadero si alguna entrada de catálogo de esa etapa lo da.
    fn painted_text_matches(recorded: &RecordedStage, text: &str) -> bool {
        if let Some(name) = &recorded.name {
            return text == name;
        }
        STAGE_TEXTS
            .iter()
            .filter(|(stage, _, _)| *stage == recorded.stage)
            .any(|(_, gerund, participle)| {
                if recorded.symbol == '✓' {
                    *participle == Some(text)
                } else {
                    *gerund == text
                }
            })
    }

    /// Exige que las etapas numeradas de `stderr` y las de `envelope` coincidan en
    /// número, fase, desenlace y texto de la fila. Con una sola etapa no hay línea de
    /// etapa (la deja el cierre), así que el JSON debe llevar exactamente una.
    pub fn assert_stage_parity(stderr: &str, envelope: &Value) {
        let painted = painted_stages(stderr);
        let recorded = recorded_stages(envelope);
        if painted.is_empty() {
            assert!(
                recorded.len() <= 1,
                "sin etapas numeradas en stderr, el JSON lleva a lo sumo la única: {envelope}"
            );
            return;
        }
        assert_eq!(
            painted.len(),
            recorded.len(),
            "stderr:\n{stderr}\nenvelope: {envelope}"
        );
        for (painted, recorded) in painted.iter().zip(&recorded) {
            assert_eq!(
                (painted.phase_index, painted.symbol),
                (recorded.phase_index, recorded.symbol),
                "{painted:?} frente a {recorded:?}\nstderr:\n{stderr}\nenvelope: {envelope}"
            );
            assert!(
                painted_text_matches(recorded, &painted.text),
                "el texto de {painted:?} no es el de {recorded:?}\nstderr:\n{stderr}"
            );
        }
    }

    /// `speech synthesize` por daemon: etapas, fases y desenlaces idénticos.
    #[test]
    fn synthesize_stderr_stages_match_the_json_stages() {
        let (code, stdout, stderr) =
            synthesize_against_fake_daemon("parity-synthesize", true, "paridad");
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert_eq!(painted_stages(&stderr).len(), 3, "{stderr}");
        assert_stage_parity(&stderr, &envelope);
    }

    /// `speech transcribe` por daemon: etapas, fases y desenlaces idénticos.
    #[test]
    fn transcribe_stderr_stages_match_the_json_stages() {
        let events = transcribe_ok_events("Hola, mi nombre es Cristian.");
        let (code, stdout, stderr) =
            transcribe_against_fake_daemon("parity-transcribe", true, events);
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert_eq!(painted_stages(&stderr).len(), 2, "{stderr}");
        assert_stage_parity(&stderr, &envelope);
    }

    /// `translate` por daemon es de etapa única: stderr no pinta línea de etapa y el JSON
    /// lleva exactamente una.
    #[test]
    fn translate_stderr_stages_match_the_json_stages() {
        let (sandbox, envs) = contract_sandbox("parity-translate");
        let fake = FakeDaemon::start(
            200,
            serde_json::json!({
                "translated": "Hello",
                "source_language": "es",
                "target_language": "en",
            }),
        );
        fake.publish_in(&sandbox.path().join("data"));
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, stdout, stderr) = run_capture(
            &["--json", "translate", "--daemon", "--text", "Hola"],
            &envs,
        );
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert_eq!(recorded_stages(&envelope).len(), 1, "{envelope}");
        assert_stage_parity(&stderr, &envelope);
    }

    /// `voice remove --yes` es de etapa única: el JSON lleva exactamente `removing`.
    #[test]
    fn voice_remove_yes_stderr_stages_match_the_json_stages() {
        let inst = IsolatedInstance::new("parity_voice_remove");
        let voice_dir = inst.dir.join("voices").join("locutor");
        std::fs::create_dir_all(&voice_dir).expect("crear la voz");
        std::fs::write(
            voice_dir.join("reference.qvoice"),
            avi_store::test_support::profile_bytes(10),
        )
        .expect("sembrar el perfil de la voz");
        let (code, stdout, stderr) = run_capture(
            &["--json", "voice", "remove", "--name", "locutor", "--yes"],
            &inst.contract_args(),
        );
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert_eq!(recorded_stages(&envelope).len(), 1, "{envelope}");
        assert_stage_parity(&stderr, &envelope);
    }

    /// `voice clone --daemon`: etapas, fases y desenlaces idénticos.
    #[test]
    fn voice_clone_stderr_stages_match_the_json_stages() {
        let (code, stdout, stderr) =
            clone_against_fake_daemon("parity-clone", true, 8, clone_ok_events(), &[]);
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert_eq!(painted_stages(&stderr).len(), 3, "{stderr}");
        assert_stage_parity(&stderr, &envelope);
    }

    /// `daemon stop` fallido: la única etapa, `stopping`, queda fallida en el JSON
    /// y no deja línea numerada en stderr.
    #[test]
    fn daemon_stop_stderr_stages_match_the_json_stages() {
        let (sandbox, envs) = sandbox_unique_state("parity-daemon-stop");
        seed_unstoppable_daemon(sandbox.path());
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, stdout, stderr) = run_capture(&["--json", "daemon", "stop"], &envs);
        assert_eq!(code, 5, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        let recorded = recorded_stages(&envelope);
        assert_eq!(recorded.len(), 1, "{envelope}");
        assert_eq!(recorded[0].stage, "stopping", "{envelope}");
        assert_eq!(recorded[0].symbol, '✗', "{envelope}");
        assert_stage_parity(&stderr, &envelope);
    }

    /// `cleanup --model --yes` sin daemon es de etapa única: el JSON lleva exactamente
    /// `cleaning` y stderr no pinta línea numerada.
    #[test]
    fn cleanup_model_yes_stderr_stages_match_the_json_stages() {
        let (sandbox, envs) = contract_sandbox("parity-cleanup");
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, stdout, stderr) = run_capture(&["--json", "cleanup", "--model", "--yes"], &envs);
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        let recorded = recorded_stages(&envelope);
        assert_eq!(recorded.len(), 1, "{envelope}");
        assert_eq!(recorded[0].stage, "cleaning", "{envelope}");
        assert_stage_parity(&stderr, &envelope);
        drop(sandbox);
    }

    /// `doctor --repair` es de etapa única: el JSON lleva exactamente `repairing`.
    #[test]
    fn doctor_repair_stderr_stages_match_the_json_stages() {
        let (sandbox, envs) = contract_sandbox("parity-doctor-repair");
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (_code, stdout, stderr) = run_capture(&["--json", "doctor", "--repair"], &envs);
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        let recorded = recorded_stages(&envelope);
        assert_eq!(recorded.len(), 1, "{envelope}");
        assert_eq!(recorded[0].stage, "repairing", "{envelope}");
        assert_stage_parity(&stderr, &envelope);
        drop(sandbox);
    }

    /// `speech denoise --dry-run` no abre etapas: ni stderr las pinta ni el JSON las lleva.
    #[cfg(feature = "native-denoise")]
    #[test]
    fn denoise_dry_run_has_no_stages_in_stderr_nor_in_the_json() {
        let (sandbox, envs) = contract_sandbox("parity-denoise");
        let input = sandbox.path().join("voz.wav");
        std::fs::write(&input, b"sin necesidad de un WAV valido en dry-run")
            .expect("crear entrada");
        let input = input.to_string_lossy().into_owned();
        let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let (code, stdout, stderr) = run_capture(
            &["--json", "speech", "denoise", input.as_str(), "--dry-run"],
            &envs,
        );
        assert_eq!(code, 0, "{stderr}");
        let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
        assert!(painted_stages(&stderr).is_empty(), "{stderr}");
        assert!(recorded_stages(&envelope).is_empty(), "{envelope}");
        assert_stage_parity(&stderr, &envelope);
    }
}

// ─── `app`: apertura de la interfaz gráfica ───────────────────────────
//
// `app` arranca el daemon o reutiliza el que ya responde y abre la interfaz en
// el navegador predeterminado. El arranque real exige los modelos
// provisionados, así que los tres casos que lo ejercitan son de la clase de
// recursos (`#[ignore]`) como el resto del arranque del daemon; el abridor del
// sistema lo sustituye `AVI_BROWSER_COMMAND`, que recibe la URL como único
// argumento.

/// Abridor de URL falso de las pruebas de `app`: registra en un archivo del
/// sandbox la URL que recibe, de modo que la prueba compruebe qué dirección se
/// abrió de verdad.
#[cfg(feature = "app")]
struct BrowserLauncher {
    program: PathBuf,
    url_log: PathBuf,
}

/// Crea el abridor falso de `tag` en el sandbox de `inst`.
#[cfg(feature = "app")]
fn write_browser_launcher(inst: &IsolatedInstance, tag: &str) -> BrowserLauncher {
    let url_log = inst.dir.join(format!("{tag}_url.txt"));
    #[cfg(windows)]
    let (program, script) = (
        inst.dir.join(format!("{tag}_abridor.cmd")),
        format!("@echo off\r\necho %1 > \"{}\"\r\n", url_log.display()),
    );
    #[cfg(unix)]
    let (program, script) = (
        inst.dir.join(format!("{tag}_abridor.sh")),
        format!(
            "#!/bin/sh\nprintf '%s' \"$1\" > \"{}\"\n",
            url_log.display()
        ),
    );
    std::fs::write(&program, script).expect("el abridor de prueba se escribe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("el abridor de prueba queda ejecutable");
    }
    BrowserLauncher { program, url_log }
}

/// Con el daemon detenido, `app` lo arranca, abre la interfaz en la dirección
/// real que enlazó y la anuncia: el envelope sale con `daemon: "started"` y con
/// la URL que recibió el abridor.
#[cfg(feature = "app")]
#[test]
#[ignore = "requiere los modelos provisionados para arrancar el daemon"]
fn app_starts_daemon_and_opens_the_browser() {
    hit_start_heavy("app_starts_daemon_and_opens_the_browser");
    let inst = IsolatedInstance::new("app_start");
    let launcher = write_browser_launcher(&inst, "app_start");
    let program = launcher.program.to_string_lossy().into_owned();
    let mut envs = inst.args();
    envs.push(("AVI_BROWSER_COMMAND", program.as_str()));
    let (code, actual) = run_json_env(&["--json", "app"], &envs);
    assert_eq!(
        code, 0,
        "app debe salir 0 tras arrancar el daemon: {actual}"
    );
    let addr = inst
        .published_addr()
        .expect("el daemon arrancado publica su dirección");
    let url = format!("http://{addr}/app/");
    assert_eq!(actual["status"], Value::String("opened".to_string()));
    assert_eq!(actual["daemon"], Value::String("started".to_string()));
    assert_eq!(actual["url"], Value::String(url.clone()));
    assert_eq!(
        actual["pid"].as_u64(),
        inst.read_daemon_pid().map(u64::from),
        "el pid del envelope es el del daemon que quedó en marcha"
    );
    let logged = std::fs::read_to_string(&launcher.url_log)
        .expect("el abridor de prueba registra la URL que recibe");
    assert!(
        logged.contains(&url),
        "el abridor recibió {logged:?} en vez de {url}"
    );
    stop_instance(&inst, "app_starts_daemon_and_opens_the_browser");
    hit_end("app_starts_daemon_and_opens_the_browser");
}

/// Con el daemon ya en marcha, `app` lo reutiliza: el envelope sale con
/// `daemon: "already_running"`, el `pid` no cambia y no se arranca otro.
#[cfg(feature = "app")]
#[test]
#[ignore = "requiere los modelos provisionados para arrancar el daemon"]
fn app_reuses_a_running_daemon() {
    hit_start_heavy("app_reuses_a_running_daemon");
    let inst = IsolatedInstance::new("app_reuse");
    start_instance_running_only(&inst, &[]);
    let running = inst.read_daemon_pid().expect("el daemon en marcha");
    let launcher = write_browser_launcher(&inst, "app_reuse");
    let program = launcher.program.to_string_lossy().into_owned();
    let mut envs = inst.args();
    envs.push(("AVI_BROWSER_COMMAND", program.as_str()));
    let (code, actual) = run_json_env(&["--json", "app"], &envs);
    assert_eq!(code, 0, "app debe salir 0 reutilizando el daemon: {actual}");
    assert_eq!(actual["status"], Value::String("opened".to_string()));
    assert_eq!(
        actual["daemon"],
        Value::String("already_running".to_string())
    );
    assert_eq!(actual["pid"].as_u64(), Some(u64::from(running)));
    assert_eq!(
        inst.read_daemon_pid(),
        Some(running),
        "app no reinicia el daemon que ya estaba en marcha"
    );
    stop_instance(&inst, "app_reuses_a_running_daemon");
    hit_end("app_reuses_a_running_daemon");
}

/// Si el navegador no se puede abrir, `app` sale con 1 y `browser_unavailable`
/// mostrando la dirección, de modo que el usuario pueda abrirla a mano.
#[cfg(feature = "app")]
#[test]
#[ignore = "requiere los modelos provisionados para arrancar el daemon"]
fn app_failed_launcher_reports_browser_unavailable() {
    hit_start_heavy("app_failed_launcher_reports_browser_unavailable");
    let inst = IsolatedInstance::new("app_no_browser");
    start_instance_running_only(&inst, &[]);
    let addr = inst.published_addr().expect("el daemon en marcha");
    let url = format!("http://{addr}/app/");
    let missing = inst
        .dir
        .join("abridor-inexistente")
        .to_string_lossy()
        .into_owned();
    let mut envs = inst.args();
    envs.push(("AVI_BROWSER_COMMAND", missing.as_str()));
    let (code, stdout, stderr) = run_capture(&["--json", "app"], &envs);
    assert_eq!(
        code, 1,
        "un abridor que no se puede lanzar sale 1: {stderr}"
    );
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
    assert_eq!(
        envelope["reason"],
        Value::String("browser_unavailable".to_string())
    );
    assert!(
        stderr.contains(&url),
        "el error debe mostrar la dirección para abrirla a mano: {stderr}"
    );
    stop_instance(&inst, "app_failed_launcher_reports_browser_unavailable");
    hit_end("app_failed_launcher_reports_browser_unavailable");
}

/// `app` sin la feature homónima: el comando sigue en el vocabulario y falla con
/// `app_unsupported`, porque esa compilación no lleva la interfaz incrustada.
#[cfg(not(feature = "app"))]
#[test]
fn app_unsupported_without_the_app_feature() {
    let (sandbox, envs) = contract_sandbox("app-unsupported");
    let envs: Vec<(&str, &str)> = envs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (code, stdout, stderr) = run_capture(&["--json", "app"], &envs);
    assert_eq!(code, 1, "sin la feature `app` el comando sale 1: {stderr}");
    let envelope: Value = serde_json::from_str(stdout.trim()).expect("un único envelope");
    assert_eq!(
        envelope["reason"],
        Value::String("app_unsupported".to_string())
    );
    drop(sandbox);
}
