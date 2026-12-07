// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Protocolo de parada del daemon y del proceso residente. Lo usan la instalación,
//! la desinstalación y la limpieza antes de borrar o reemplazar nada.
//!
//! El protocolo es: `daemon.pid` con esquema plano, `POST /shutdown` acotado,
//! árbol preciso por PID con guarda anti-auto-muerte, verificación a nivel de
//! sistema y plazo global. Los plazos son **8 s** de plazo global y **1500 ms**
//! para el `POST /shutdown`. Si `/health` informa que el daemon vacía una sesión
//! en vivo, la espera no se corta a los 8 s: se reinicia con cada avance del
//! progreso de vaciado y solo vence tras [`DRAIN_STALL_CAP`] sin avance.
//!
//! **El control de procesos no vive aquí.** Matar un árbol en Windows es
//! `taskkill /T` y en Unix es matar el grupo de sesión, y esa lógica está en
//! `avi-daemon` (`kill_tree_by_pid`, `pid_alive`) y en `avi-tts` (`resident::*`).
//! Este crate no depende de ninguno de los dos: el primero arrastra el árbol de
//! `avi-stt` y el segundo el motor TTS, y `avi-lifecycle` se construye sin cliente
//! HTTP ni árbol de runtime pesado. Por eso el control de procesos entra por
//! [`ProcessControl`], que implementa el binario con esas funciones. El
//! **protocolo** sí vive aquí.
//!
//! **El `pidfile` está en la raíz de datos vigente.** Un daemon vivo cuyo pidfile
//! esté en otra raíz no se encuentra.
//!
//! **No hay cliente HTTP.** Este crate se construye sin él, así que los dos puntos
//! del protocolo —`POST /shutdown` y `GET /health`— viajan por
//! `tokio::net::TcpStream` con HTTP/1.1 a pelo: cuatro líneas de petición y la
//! lectura de la línea de estado y las cabeceras bastan, sin las dependencias de
//! un cliente.
//!
//! **La sonda exige identidad.** Un 2xx no basta: la respuesta debe traer la
//! cabecera [`DAEMON_SCHEMA_HEADER`], que el daemon estampa en toda respuesta. Así
//! un servicio ajeno en el mismo puerto no bloquea `start`, `cleanup` ni
//! `uninstall`, ni recibe el `POST /shutdown`. No se exige igualdad de versión,
//! para seguir deteniendo un daemon anterior durante `self update`.

use crate::LifecycleError;
use avi_process::loopback::Connection;
use avi_process::registry::{
    observe_pid_file, parse_ready_record, pid_path, PidFile, PidFileObservation, Registered,
    READY_FILE,
};
use avi_process::IdentityObservation;
pub use avi_process::ProcessIdentity;
use avi_shared::paths::DAEMON_SCHEMA_HEADER;
use std::path::Path;
use std::time::Duration;

/// Plazo global de la parada. Es el presupuesto de todo el protocolo y **fuente
/// única**: el lanzador lo toma de aquí en lugar de declararlo por su cuenta, de
/// modo que los 8 s del protocolo se afirmen en un solo sitio.
pub const STOP_DEADLINE_GLOBAL: Duration = Duration::from_secs(8);

/// Tiempo máximo sin progreso que la parada espera mientras `/health` informa
/// que el daemon vacía una sesión en vivo (`session == "draining"`). Cada cambio
/// de `drain_progress` reinicia el plazo; sin cambios durante este tope más el
/// margen de [`POST_SHUTDOWN_WAIT`], la parada reclama el árbol por PID. Sin
/// vaciado en curso rige [`STOP_DEADLINE_GLOBAL`].
pub const DRAIN_STALL_CAP: Duration = Duration::from_secs(30);

/// Margen que la parada espera, tras el `POST /shutdown`, a que el daemon deje
/// de responder.
const POST_SHUTDOWN_WAIT: Duration = Duration::from_secs(3);

/// Cadencia con la que la parada sondea `/health` mientras espera el apagado.
const SHUTDOWN_POLL: Duration = Duration::from_millis(200);

/// Presupuesto del `POST /shutdown` acotado. El daemon puede tardar en cerrar; si
/// no llega, el reclamo del árbol por PID lo resuelve.
pub const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(1500);

/// Presupuesto del sondeo de vida y del POST: ninguno de los dos puede heredar el
/// timeout largo del cliente de la CLI.
pub const PROBE_TIMEOUT: Duration = Duration::from_millis(500);

/// Tope de bytes leídos de la respuesta: las cabeceras del daemon son pocas y
/// cortas, así que un tope amplio acota una respuesta que no termina sin
/// descartar cabeceras legítimas.
const MAX_HEADER_BYTES: usize = 16 * 1024;

/// Dirección por defecto cuando no hay pidfile. También **fuente única**: es la
/// que publica el binario, que la toma de aquí en lugar de escribir un literal
/// propio.
pub const DEFAULT_ADDR: &str = "127.0.0.1:8765";

/// Variable de entorno que desvía el puerto del daemon por instancia. Vive aquí
/// con la resolución que la lee, que es su única usuaria: el binario no la
/// nombra por su cuenta.
pub const DAEMON_PORT_ENV: &str = "AVI_DAEMON_PORT";

/// Emite el aviso de un pidfile descartado, con lo que se hará con él:
/// `consequence` distingue al lector, que lo trata como ausente, de la parada,
/// que lo borra tras verificar que no queda nada vivo.
fn warn_discarded(data_dir: &Path, reason: &str, consequence: &str) {
    avi_term::line::warn(format!(
        "{} descartado, {}: {}",
        pid_path(data_dir).display(),
        reason,
        consequence
    ));
}

/// Lee el pidfile completo. `None` si no hay —ausencia normal—, y también si
/// está ilegible o es un esquema que no se entiende (p. ej. sin identidad, el
/// campo obligatorio): ese descarte se avisa, y el llamante cae al valor por
/// defecto sin que el protocolo falle.
pub fn read_pid_file(data_dir: &Path) -> Option<PidFile> {
    match observe_pid_file(data_dir) {
        PidFileObservation::Present(file) => Some(file),
        PidFileObservation::Absent => None,
        PidFileObservation::Discarded(reason) => {
            warn_discarded(data_dir, &reason, "se trata como ausente");
            None
        }
    }
}

/// Lectura silenciosa: el fichero válido, o `None` en ausencia y en descarte.
fn read_pid_file_silent(data_dir: &Path) -> Option<PidFile> {
    match observe_pid_file(data_dir) {
        PidFileObservation::Present(file) => Some(file),
        PidFileObservation::Absent | PidFileObservation::Discarded(_) => None,
    }
}

/// PID del daemon registrado, o `None` si no hay pidfile, es ilegible o el esquema
/// no trae `pid`.
pub fn read_pid(data_dir: &Path) -> Option<u32> {
    read_pid_file_silent(data_dir)
        .map(|f| f.pid)
        .filter(|pid| *pid != 0)
}

/// PID del residente registrado: `0`, que significa desconocido, si el pidfile
/// falta o no trae el campo. Un pidfile descartado se avisa.
pub fn read_resident_pid(data_dir: &Path) -> u32 {
    read_pid_file(data_dir).map(|f| f.resident_pid).unwrap_or(0)
}

/// Igual que [`read_resident_pid`] sin avisar del descarte, para los pasos del
/// protocolo que ya lo avisaron al empezar.
fn read_resident_pid_silent(data_dir: &Path) -> u32 {
    read_pid_file_silent(data_dir)
        .map(|f| f.resident_pid)
        .unwrap_or(0)
}

/// Dirección publicada en el pidfile. Un pidfile ausente, descartado (con aviso) o
/// sin el campo da `None`, y el llamante cae al valor por defecto.
pub fn read_addr(data_dir: &Path) -> Option<String> {
    read_pid_file(data_dir)
        .and_then(|f| f.addr)
        .map(|addr| addr.trim().to_string())
        .filter(|addr| !addr.is_empty())
}

/// Dirección del cliente: la del pidfile cuando existe, y cuando no la derivada de
/// [`DAEMON_PORT_ENV`] (`DEFAULT_ADDR` si la variable falta o no es un puerto).
///
/// La raíz de datos es la vigente: un daemon con su pidfile en otra raíz no se
/// encuentra y la conexión va a la dirección derivada del entorno.
///
/// Es el **único** resolver con esta semántica: el lanzador no declara otro.
pub fn resolve_client_addr(data_dir: &Path) -> String {
    resolve_client_addr_with(data_dir, port_env_value().as_deref())
}

/// Valor crudo de [`DAEMON_PORT_ENV`], leído sin descartar un valor no UTF-8:
/// el arranque ya lo rechaza con `usage_error`, así que aquí solo se traduce.
fn port_env_value() -> Option<String> {
    std::env::var_os(DAEMON_PORT_ENV).map(|value| value.to_string_lossy().into_owned())
}

/// Variante de [`resolve_client_addr`] que recibe el valor crudo de
/// [`DAEMON_PORT_ENV`] en lugar de leer el entorno, para poder probarla sin
/// tocar variables del proceso.
pub fn resolve_client_addr_with(data_dir: &Path, port_env: Option<&str>) -> String {
    read_addr(data_dir).unwrap_or_else(|| addr_for_port_env(port_env))
}

/// Dirección a partir del valor crudo de [`DAEMON_PORT_ENV`]: el daemon escucha en
/// `127.0.0.1:<puerto>` con el puerto recortado (`0` pide uno efímero), y un valor
/// ausente o que no es un `u16` deja la dirección por defecto.
pub fn addr_for_port_env(raw: Option<&str>) -> String {
    match raw.and_then(|value| value.trim().parse::<u16>().ok()) {
        Some(port) => format!("127.0.0.1:{port}"),
        None => DEFAULT_ADDR.to_string(),
    }
}

/// Dirección del daemon en la que listen el binario y se para, según
/// [`DAEMON_PORT_ENV`] del entorno. Es el **único** resolver con esta semántica:
/// el lanzador lo usa también para escuchar, en vez de rederivar el puerto.
pub fn default_addr() -> String {
    addr_for_port_env(port_env_value().as_deref())
}

/// Borra el pidfile. Solo lo hace quien ha comprobado que el daemon está
/// muerto: borrarlo con el daemon vivo dejaría sin pista al siguiente `start`.
pub fn remove_pid_file(data_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(pid_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Control de procesos del sistema, que el motor no trae porque no lo puede
/// implementar sin arrastrar `avi-daemon` y `avi-tts`.
///
/// Lo implementa el binario, con las funciones que ya endurecieron el protocolo:
/// `avi_daemon::pid_alive` y `kill_tree_by_pid`, y
/// `avi_tts::resident::{resident_pid_alive, kill_tree_resident_by_pid}`.
pub trait ProcessControl {
    /// ¿Vive el proceso de ese PID?
    fn pid_alive(&self, pid: u32) -> bool;
    /// Reclama el árbol exacto de ese PID. Nunca por imagen: el daemon comparte
    /// imagen con el CLI, y matar por imagen mataría al propio invocador.
    fn kill_tree_by_pid(&self, pid: u32) -> bool;
    /// ¿Vive el proceso residente con ese PID?
    fn resident_pid_alive(&self, pid: u32) -> bool;
    /// Reclama el árbol del residente por su PID registrado.
    fn kill_tree_resident_by_pid(&self, pid: u32) -> bool;
    /// Identidad observada del proceso con ese PID, o `None` si no existe o no se
    /// puede observar. Por defecto no se observa nada.
    fn identity(&self, _pid: u32) -> Option<ProcessIdentity> {
        None
    }
    /// Observación de la identidad que separa «no existe» de «no se puede
    /// observar». Por defecto se deriva de [`identity`](Self::identity), que no
    /// distingue y por tanto nunca da `Denied`; el control del producto la
    /// sobrescribe con la observación real del sistema.
    fn observe_identity(&self, pid: u32) -> IdentityObservation {
        match self.identity(pid) {
            Some(identity) => IdentityObservation::Present(identity),
            None => IdentityObservation::Gone,
        }
    }
}

/// Desenlace de la parada, que es lo que permite producir `daemon_stop_failed` y
/// lo que necesita el resumen de la operación para decir cómo reiniciar el daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StopOutcome {
    /// El daemon estaba en ejecución antes de parar. Es el dato que el resumen
    /// necesita para indicar cómo reiniciarlo.
    pub was_running: bool,
    /// La parada se completó: no queda daemon ni residente registrado vivos. Con
    /// el pidfile perdido no hay PID de residente que verificar.
    pub stopped: bool,
    /// Veredicto completo de la verificación a nivel de sistema, formado por los tres
    /// hechos que el motor observa por separado en el paso final: el daemon no
    /// responde, su PID registrado no está vivo y el residente tampoco. Vale `false`
    /// cuando la parada no concluye, y entonces es lo que distingue «el árbol sigue
    /// vivo» de «solo quedó vivo el residente». Es el dato que el envelope de la CLI
    /// expone como `daemon_fully_stopped`, sin sondeos fuera del motor.
    pub daemon_fully_stopped: bool,
    /// El residente registrado en el pidfile sigue vivo: el predicado
    /// `resident_alive_by_pid` que la verificación a nivel de sistema ya evaluó,
    /// expuesto como campo para que quien lee el desenlace no tenga que deducirlo de
    /// la frase de `remaining`.
    pub resident_alive: bool,
    /// PID del daemon registrado, si lo había.
    pub pid: Option<u32>,
    /// El pidfile se borró, lo que solo ocurre tras muerte verificada.
    pub pidfile_removed: bool,
    /// El fichero ready ya no existe tras una parada verificada. Es `false` si el
    /// borrado falló o si se conservó porque el PID que publica sigue vivo.
    pub ready_removed: bool,
    /// Lo que quedó vivo cuando `stopped` es `false`. `None` si la parada fue
    /// completa.
    pub remaining: Option<String>,
}

impl StopOutcome {
    /// Sin daemon ni pidfile: la parada es un no-op verificable. Es el caso que
    /// afirma `stop_is_noop_without_pidfile`.
    pub fn is_noop(&self) -> bool {
        !self.was_running && self.stopped
    }
}

/// Traduce un desenlace que no paró a `daemon_stop_failed`, que es un error
/// con **nada modificado**: la operación que llama aborta antes de tocar el disco.
pub fn require_stopped(outcome: &StopOutcome) -> Result<(), LifecycleError> {
    if outcome.stopped {
        return Ok(());
    }
    Err(LifecycleError::new(
        "daemon_stop_failed",
        format!(
            "no se pudo detener el daemon de {}: {}",
            crate::APP_NAME,
            outcome.remaining.as_deref().unwrap_or("sigue en ejecución")
        ),
    ))
}

/// Ejecuta el protocolo completo de parada sobre `data_dir`.
///
/// `default_addr` es la dirección a la que se conecta cuando no hay pidfile: es un
/// parámetro, y no la constante, porque una prueba necesita apuntar a un puerto
/// donde no hay nada en lugar de al daemon de la máquina que la ejecuta.
pub async fn stop(
    data_dir: &Path,
    default_addr: &str,
    control: &dyn ProcessControl,
) -> StopOutcome {
    stop_announcing(data_dir, default_addr, control, &|| {}).await
}

/// Igual que [`stop`], y avisa con `on_draining` la primera vez que el daemon
/// informa que vacía una sesión en vivo, para que quien llama anuncie la etapa
/// `DRAINING` mientras dure la espera.
pub async fn stop_announcing(
    data_dir: &Path,
    default_addr: &str,
    control: &dyn ProcessControl,
    on_draining: &(dyn Fn() + Sync),
) -> StopOutcome {
    stop_timed(
        data_dir,
        default_addr,
        control,
        StopTiming::PRODUCT,
        on_draining,
    )
    .await
}

/// Plazos de la parada. Los del producto son las constantes del módulo; las
/// pruebas los reducen para no esperar segundos reales.
#[derive(Clone, Copy)]
struct StopTiming {
    /// Plazo global sin vaciado de sesión.
    global: Duration,
    /// Margen de espera tras el `POST /shutdown`.
    post_shutdown_wait: Duration,
    /// Tope sin progreso del vaciado de la sesión.
    drain_stall_cap: Duration,
    /// Cadencia del sondeo de `/health`.
    poll: Duration,
}

impl StopTiming {
    const PRODUCT: Self = Self {
        global: STOP_DEADLINE_GLOBAL,
        post_shutdown_wait: POST_SHUTDOWN_WAIT,
        drain_stall_cap: DRAIN_STALL_CAP,
        poll: SHUTDOWN_POLL,
    };
}

async fn stop_timed(
    data_dir: &Path,
    default_addr: &str,
    control: &dyn ProcessControl,
    timing: StopTiming,
    on_draining: &(dyn Fn() + Sync),
) -> StopOutcome {
    let start = std::time::Instant::now();
    // Un pidfile descartado se avisa una sola vez por parada; el resto de las
    // lecturas del protocolo son silenciosas. La parada lo borra al verificar que
    // no queda nada vivo, y el aviso lo dice.
    if let PidFileObservation::Discarded(reason) = observe_pid_file(data_dir) {
        warn_discarded(
            data_dir,
            &reason,
            "se borra al verificar que no queda nada en marcha",
        );
    }
    // El daemon se busca en el pidfile y, si falta, en `daemon.ready`: con el
    // pidfile borrado a mano el daemon vivo sigue siendo encontrable.
    let addr = recorded_daemon(data_dir)
        .and_then(|daemon| daemon.addr)
        .unwrap_or_else(|| default_addr.to_string());
    let (previous_pid, previous_state) = daemon_registered(data_dir, control);
    // "Estaba en ejecución" se decide antes de tocar nada: es lo que el resumen de
    // la operación necesita para decir cómo reiniciarlo, y no puede depender de si
    // la parada tuvo éxito.
    let was_running = previous_state == Registered::Ours || probe(&addr).await;
    // Un punto de fallo armado aborta la parada antes de tocar nada: el desenlace
    // dice que no concluyó y la operación que llama falla con `daemon_stop_failed`.
    if let Err(fault) = crate::faults::trip(crate::faults::FaultPoint::OnDaemonStop) {
        return StopOutcome {
            was_running,
            pid: previous_pid,
            remaining: Some(format!("{fault:#}")),
            ..StopOutcome::default()
        };
    }

    // 1) Graceful acotado si responde (no hereda el timeout largo del cliente).
    // Si el daemon vació una sesión en vivo, la verificación final cuenta con el
    // mismo margen que la espera tras el `POST /shutdown`, en lugar del resto del
    // plazo global, que el vaciado ya consumió.
    let mut verify_deadline = start + timing.global;
    if probe(&addr).await {
        #[expect(
            clippy::let_underscore_must_use,
            reason = "el apagado ordenado es un intento: su fallo o su vencimiento lo resuelve el árbol por PID y lo juzga la verificación"
        )]
        let _ = tokio::time::timeout(SHUTDOWN_TIMEOUT, post_shutdown(&addr)).await;
        let remaining = timing
            .global
            .checked_sub(start.elapsed())
            .unwrap_or(Duration::from_millis(500));
        let first_wait = remaining.min(timing.post_shutdown_wait);
        if wait_shutdown(&addr, first_wait, timing, on_draining).await {
            verify_deadline =
                verify_deadline.max(std::time::Instant::now() + timing.post_shutdown_wait);
        }
    }

    // 2) Árbol preciso por PID si sigue vivo, en las dos plataformas, con la
    // guarda `pid != process::id()`. Sin ella, un pidfile obsoleto con el PID del
    // propio invocador lo mataría.
    // Solo se mata un proceso nuestro: un PID reasignado a otro programa cuenta
    // como muerto y se respeta.
    let (pid, state) = daemon_registered(data_dir, control);
    if state == Registered::Ours {
        if let Some(pid) = pid {
            if pid != std::process::id() {
                control.kill_tree_by_pid(pid);
            }
        }
    }

    // 2b) Residente por identidad estable. Con PID registrado se mata su árbol
    // preciso; sin PID registrado no hay residente que reclamar y nada se mata
    // por imagen. Que el `resident_pid` haya muerto lo confirma la comprobación
    // final del protocolo.
    let resident = read_resident_pid_silent(data_dir);
    if resident != 0
        && resident != std::process::id()
        && resident_registered(data_dir, control) == Registered::Ours
    {
        control.kill_tree_resident_by_pid(resident);
    }

    // 3) Verificación con lo que queda del plazo global. El bucle se queda con la
    // observación con la que rompe; si el plazo se agota sin romper, se observa una
    // vez más para el veredicto.
    let mut settled = None;
    while std::time::Instant::now() < verify_deadline {
        let seen = observe_stop(data_dir, &addr, control).await;
        if seen.fully_stopped() {
            settled = Some(seen);
            break;
        }
        tokio::time::sleep(timing.poll).await;
    }
    // Los tres hechos de la verificación a nivel de sistema vienen de una sola
    // observación: el veredicto completo, la frase de lo que quedó vivo y el
    // borrado del pidfile se apoyan en ella, en lugar de repetir sondeos que pueden
    // discrepar entre sí y que consumen plazo.
    let seen = match settled {
        Some(seen) => seen,
        None => observe_stop(data_dir, &addr, control).await,
    };

    // 4) Veredicto y borrado del pidfile solo tras muerte verificada.
    // El veredicto completo: el daemon no responde, su PID registrado no está vivo y
    // el residente tampoco. Lo afirma el motor también cuando la parada no concluye, y
    // entonces vale `false`: quien recibe el desenlace necesita saber si lo que quedó
    // vivo es el residente.
    let daemon_fully_stopped = seen.fully_stopped();
    let resident_alive = seen.resident_alive;
    // `stopped` es el mismo veredicto aplicado a las mutaciones del protocolo: sin él
    // el pidfile se conserva como pista y el fichero ready no se borra.
    let stopped = daemon_fully_stopped;
    let remaining = if stopped {
        None
    } else {
        let mut parts = Vec::new();
        if let (Some(pid), true) = (seen.pid, seen.daemon_alive) {
            parts.push(format!("daemon pid {pid}"));
        }
        if seen.responding {
            parts.push(format!("el daemon en {addr} responde"));
        }
        if resident_alive {
            parts.push(format!(
                "residente pid {}",
                read_resident_pid_silent(data_dir)
            ));
        }
        Some(parts.join("; "))
    };
    let pidfile_removed = stopped
        && match remove_pid_file(data_dir) {
            Ok(()) => true,
            Err(error) => {
                avi_term::line::warn(format!(
                    "No se pudo borrar {}: {error}",
                    pid_path(data_dir).display()
                ));
                false
            }
        };
    // El fichero ready se borra con la parada verificada, salvo que el PID que
    // publica el propio fichero siga vivo: entonces es la única pista de ese
    // proceso. Es obsoleto un ready ilegible, sin PID, con el PID del propio proceso,
    // con un PID vivo pero sin las líneas `start=` e `image=` (no declara a su PID
    // como propio: cuenta como muerto) o con un PID que el sistema reasignó a otro
    // programa (la identidad observada no coincide con la registrada).
    let ready_removed = stopped
        && !ready_file_owner_alive(data_dir, control)
        && match remove_ready_file(data_dir) {
            Ok(()) => true,
            Err(error) => {
                avi_term::line::warn(format!(
                    "No se pudo borrar {}: {error}",
                    data_dir.join(READY_FILE).display()
                ));
                false
            }
        };

    StopOutcome {
        was_running,
        stopped,
        daemon_fully_stopped,
        resident_alive,
        pid: previous_pid,
        pidfile_removed,
        ready_removed,
        remaining,
    }
}

/// Los tres hechos de la verificación a nivel de sistema, observados una vez:
/// el estado del daemon registrado, el del residente y si el daemon responde.
struct StopObservation {
    /// PID del daemon registrado, si lo hay.
    pid: Option<u32>,
    /// El daemon registrado vive y es nuestro.
    daemon_alive: bool,
    /// El residente registrado vive y es nuestro.
    resident_alive: bool,
    /// El daemon responde en su dirección.
    responding: bool,
}

impl StopObservation {
    /// Nada queda vivo: el daemon no responde y ni su PID ni el residente viven.
    fn fully_stopped(&self) -> bool {
        !self.responding && !self.daemon_alive && !self.resident_alive
    }
}

/// Observa una vez los tres hechos de la verificación.
async fn observe_stop(
    data_dir: &Path,
    addr: &str,
    control: &dyn ProcessControl,
) -> StopObservation {
    let (pid, state) = daemon_registered(data_dir, control);
    StopObservation {
        pid,
        daemon_alive: state == Registered::Ours,
        resident_alive: resident_alive_by_pid(data_dir, control),
        responding: probe(addr).await,
    }
}

/// Verificación del residente por su PID registrado, que es el predicado que
/// la tabla de comprobaciones llama "verificación a nivel de sistema".
fn resident_alive_by_pid(data_dir: &Path, control: &dyn ProcessControl) -> bool {
    resident_registered(data_dir, control) == Registered::Ours
}

/// Decide si un PID registrado es nuestro con la identidad que observa
/// `control`. La regla vive en `avi_process::registry::classify_registered`;
/// aquí solo se le da la observación del control de procesos.
pub fn classify_registered(
    control: &dyn ProcessControl,
    pid: u32,
    alive: bool,
    recorded: Option<&ProcessIdentity>,
) -> Registered {
    avi_process::registry::classify_registered(pid, alive, recorded, || {
        control.observe_identity(pid)
    })
}

/// Daemon registrado: sus datos de identidad y su dirección, de donde se hayan
/// podido leer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedDaemon {
    pub pid: u32,
    /// Identidad con la que se registró; sin ella no se clasifica como nuestro.
    pub identity: Option<ProcessIdentity>,
    /// Dirección real publicada, si la trae.
    pub addr: Option<String>,
}

/// Daemon registrado: el del pidfile y, si falta o no es legible, el que publica
/// `daemon.ready`. El daemon escribe ambos antes de servir, así que borrar el
/// pidfile a mano no lo deja sin pista.
pub fn recorded_daemon(data_dir: &Path) -> Option<RecordedDaemon> {
    if let Some(file) = read_pid_file_silent(data_dir).filter(|f| f.pid != 0) {
        return Some(RecordedDaemon {
            pid: file.pid,
            identity: file.identity,
            addr: file
                .addr
                .map(|addr| addr.trim().to_string())
                .filter(|addr| !addr.is_empty()),
        });
    }
    let text = std::fs::read_to_string(data_dir.join(READY_FILE)).ok()?;
    let record = parse_ready_record(&text)?;
    Some(RecordedDaemon {
        pid: record.pid?,
        identity: record.identity,
        addr: Some(record.addr),
    })
}

/// PID del daemon registrado y su clasificación.
fn daemon_registered(data_dir: &Path, control: &dyn ProcessControl) -> (Option<u32>, Registered) {
    let Some(daemon) = recorded_daemon(data_dir) else {
        return (None, Registered::Absent);
    };
    let state = classify_registered(
        control,
        daemon.pid,
        control.pid_alive(daemon.pid),
        daemon.identity.as_ref(),
    );
    (Some(daemon.pid), state)
}

/// Clasificación del residente del pidfile.
fn resident_registered(data_dir: &Path, control: &dyn ProcessControl) -> Registered {
    let Some(file) = read_pid_file_silent(data_dir) else {
        return Registered::Absent;
    };
    classify_registered(
        control,
        file.resident_pid,
        file.resident_pid != 0 && control.resident_pid_alive(file.resident_pid),
        file.resident_identity.as_ref(),
    )
}

/// Estado del daemon tal como lo observan `daemon status` y `daemon start`: un único
/// criterio para los dos, de modo que lo que `status` informa es lo que `start` hará.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonState {
    /// Daemon propio registrado, vivo y que responde a `/health`: en servicio.
    Running { pid: u32 },
    /// Hay restos que no forman un daemon en servicio; `daemon start` los reclama
    /// antes de arrancar.
    Degraded(Degradation),
    /// Ni daemon ni residente: vía libre.
    Stopped,
}

/// Qué resto impide dar el daemon por en servicio o por detenido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Degradation {
    /// El daemon propio registrado sigue vivo pero no responde a `/health`.
    Unresponsive,
    /// Algo responde a `/health` en la dirección del daemon sin un daemon propio
    /// registrado vivo.
    Unregistered,
    /// El residente registrado sigue vivo sin daemon.
    OrphanResident,
    /// `daemon.pid` existe pero está ilegible o es de un esquema que no se
    /// entiende, y nada vivo lo respalda: la parada lo retira tras verificar que
    /// no queda nada en marcha.
    InvalidPidfile,
}

impl Degradation {
    /// Código estable del envelope `--json`.
    pub fn code(self) -> &'static str {
        match self {
            Degradation::Unresponsive => "unresponsive",
            Degradation::Unregistered => "unregistered",
            Degradation::OrphanResident => "orphan_resident",
            Degradation::InvalidPidfile => "invalid_pidfile",
        }
    }

    /// Descripción para la salida de texto.
    pub fn describe(self) -> &'static str {
        match self {
            Degradation::Unresponsive => {
                "el proceso registrado sigue vivo y no atiende las peticiones"
            }
            Degradation::Unregistered => {
                "algo responde en la dirección del daemon sin un daemon registrado"
            }
            Degradation::OrphanResident => "el motor residente sigue vivo sin daemon",
            Degradation::InvalidPidfile => {
                "daemon.pid no es válido y no hay un daemon que lo respalde"
            }
        }
    }
}

/// Clasifica el daemon de `data_dir`. `responds` es el resultado del sondeo de
/// `/health` que hace quien llama, porque `status` necesita además el cuerpo de esa
/// respuesta y así no se sondea dos veces.
///
/// Un pidfile descartado no oculta a un daemon vivo: este se busca también en
/// `daemon.ready`, y solo sin daemon propio, sin respuesta y sin residente el
/// pidfile inválido se clasifica como resto (`InvalidPidfile`) en lugar de vía
/// libre.
pub fn observe(data_dir: &Path, control: &dyn ProcessControl, responds: bool) -> DaemonState {
    let (pid, state) = daemon_registered(data_dir, control);
    let ours = pid.filter(|_| state == Registered::Ours);
    match (ours, responds) {
        (Some(pid), true) => DaemonState::Running { pid },
        (Some(_), false) => DaemonState::Degraded(Degradation::Unresponsive),
        (None, true) => DaemonState::Degraded(Degradation::Unregistered),
        (None, false) if resident_alive_by_pid(data_dir, control) => {
            DaemonState::Degraded(Degradation::OrphanResident)
        }
        (None, false) if matches!(observe_pid_file(data_dir), PidFileObservation::Discarded(_)) => {
            DaemonState::Degraded(Degradation::InvalidPidfile)
        }
        (None, false) => DaemonState::Stopped,
    }
}

/// ¿Hay un daemon (sano o degradado) que parar? Resuelve la dirección igual que
/// `stop` y clasifica con `observe`: todo estado distinto de `Stopped` cuenta,
/// incluido un `daemon.pid` inválido, que la parada retira.
/// Decide si el recorrido declara la etapa de parada; el aviso de que el daemon
/// estaba en marcha lo decide después `StopOutcome::was_running`.
pub async fn is_active(data_dir: &Path, default_addr: &str, control: &dyn ProcessControl) -> bool {
    let addr = recorded_daemon(data_dir)
        .and_then(|daemon| daemon.addr)
        .unwrap_or_else(|| default_addr.to_string());
    !matches!(
        observe(data_dir, control, probe(&addr).await),
        DaemonState::Stopped
    )
}

/// ¿Vive el proceso cuyo PID publica el fichero ready (línea `pid=<n>`)? Un
/// fichero ausente, ilegible, sin esa línea o con el PID del propio proceso no
/// tiene dueño vivo: es obsoleto. También lo es el que lleva un PID vivo pero sin
/// las líneas `start=` e `image=` (no declara a su PID como propio y cuenta como
/// muerto) y el que lleva un PID que el sistema reasignó a otro programa (la
/// identidad observada no coincide con la registrada).
fn ready_file_owner_alive(data_dir: &Path, control: &dyn ProcessControl) -> bool {
    let Ok(text) = std::fs::read_to_string(data_dir.join(READY_FILE)) else {
        return false;
    };
    let Some(record) = parse_ready_record(&text) else {
        return false;
    };
    let Some(pid) = record.pid else {
        return false;
    };
    pid != std::process::id()
        && classify_registered(
            control,
            pid,
            control.pid_alive(pid),
            record.identity.as_ref(),
        ) == Registered::Ours
}

/// Borra el fichero ready, tolerando que ya no exista.
fn remove_ready_file(data_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(data_dir.join(READY_FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Sondea `GET /health` con deadline corto. Exige una respuesta 2xx **y** la
/// cabecera `x-schema-version`, que el daemon estampa en toda respuesta: así un
/// servicio ajeno en el mismo puerto no se confunde con el daemon ni recibe el
/// `POST /shutdown`. No se exige que la versión coincida con la propia, para
/// seguir pudiendo detener un daemon anterior durante `self update`. `false` en
/// cualquier fallo, incluido el de conexión rechazada, que es el caso de "no hay
/// daemon". El rechazo es inmediato en todas las plataformas; el plazo solo acota
/// a un oyente que no responde.
pub async fn probe(addr: &str) -> bool {
    probe_health(addr).await.is_some()
}

/// Lo que `/health` informa de la sesión en vivo del daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct HealthReading {
    /// `session == "draining"`: el daemon vacía y finaliza la sesión en vivo.
    draining: bool,
    /// `drain_progress`: crece mientras el vaciado avanza.
    drain_progress: u64,
}

/// Sondea `GET /health` con las mismas exigencias que [`probe`] y devuelve la
/// lectura de la sesión. Un cuerpo ilegible o sin esas claves cuenta como sin
/// vaciado: lo que decide si hay daemon es el estado y la cabecera.
async fn probe_health(addr: &str) -> Option<HealthReading> {
    let health = request(addr, "GET", "/health", Connection::Probe, true);
    let response = match tokio::time::timeout(PROBE_TIMEOUT, health).await {
        Ok(Ok(response)) => response,
        _ => return None,
    };
    if !(status_is_success(&response) && has_schema_header(&response)) {
        return None;
    }
    let body = response.split_once("\r\n\r\n").map_or("", |(_, body)| body);
    let value: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    Some(HealthReading {
        draining: value["session"] == "draining",
        drain_progress: value["drain_progress"].as_u64().unwrap_or(0),
    })
}

/// `POST /shutdown` acotado. El cuerpo de la respuesta se ignora: lo que importa
/// es que el daemon lo haya recibido, y la muerte la confirma la comprobación
/// final del protocolo.
pub async fn post_shutdown(addr: &str) -> std::io::Result<()> {
    request(addr, "POST", "/shutdown", Connection::Work, false)
        .await
        .map(|_| ())
}

/// Una petición HTTP/1.1 y, por respuesta, la línea de estado y las cabeceras.
///
/// No hay cliente HTTP en este crate, y el daemon expone solo cuatro rutas HTTP en
/// `127.0.0.1` sin TLS: una cabecera, un cuerpo de longitud cero y leer hasta el
/// fin de las cabeceras bastan para ambos usos. Con `Connection: close` el servidor
/// cierra después de responder, así que leer hasta el fin de las cabeceras no
/// espera a un cuerpo que puede no llegar. Con `with_body` sigue leyendo hasta
/// el cierre de la conexión o el tope de bytes, para quien necesita el cuerpo.
///
/// `connection` decide cómo se conecta: una sonda falla al instante si nadie
/// escucha; una petición de trabajo conserva los reintentos de conexión del
/// sistema. Se prueban por orden las direcciones a las que resuelve `addr` y se
/// devuelve el error de la última si ninguna conecta.
async fn request(
    addr: &str,
    method: &str,
    path: &str,
    connection: Connection,
    with_body: bool,
) -> std::io::Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpSocket;

    let mut last_error = None;
    let mut connected = None;
    for resolved in tokio::net::lookup_host(addr).await? {
        let socket = if resolved.is_ipv4() {
            TcpSocket::new_v4()?
        } else {
            TcpSocket::new_v6()?
        };
        avi_process::loopback::prepare(&socket, connection)?;
        match socket.connect(resolved).await {
            Ok(stream) => {
                connected = Some(stream);
                break;
            }
            Err(error) => last_error = error.into(),
        }
    }
    let Some(mut stream) = connected else {
        return Err(last_error.unwrap_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AddrNotAvailable,
                format!("{addr} no resuelve a ninguna dirección"),
            )
        }));
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    // Las cabeceras pueden llegar repartidas entre segmentos: se lee hasta el
    // fin de las cabeceras o hasta el tope, lo que ocurra antes.
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..read]);
        let headers_done = buf.windows(4).any(|w| w == b"\r\n\r\n");
        if (headers_done && !with_body) || buf.len() >= MAX_HEADER_BYTES {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// `true` si la respuesta es de la familia 2xx.
fn status_is_success(head: &str) -> bool {
    head.lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .is_some_and(|code| (200..300).contains(&code))
}

/// `true` si la respuesta trae la cabecera de identidad del daemon, con
/// cualquier valor: se comprueba su presencia, no su igualdad con la versión
/// propia.
fn has_schema_header(head: &str) -> bool {
    head.lines().skip(1).any(|line| {
        line.split_once(':')
            .is_some_and(|(name, _)| name.trim().eq_ignore_ascii_case(DAEMON_SCHEMA_HEADER))
    })
}

/// Espera a que el daemon deje de responder. El plazo es `first_wait`, y mientras
/// `/health` informa vaciado de la sesión se reinicia cada vez que cambia
/// `drain_progress`, hasta `drain_stall_cap` más el margen de espera sin cambios.
/// Avisa con `on_draining` la primera vez que ve el vaciado y devuelve si lo vio.
async fn wait_shutdown(
    addr: &str,
    first_wait: Duration,
    timing: StopTiming,
    on_draining: &(dyn Fn() + Sync),
) -> bool {
    let mut deadline = std::time::Instant::now() + first_wait;
    let mut last_progress = None;
    let mut seen_draining = false;
    loop {
        match probe_health(addr).await {
            None => return seen_draining,
            Some(reading) if reading.draining => {
                if !seen_draining {
                    seen_draining = true;
                    on_draining();
                }
                if last_progress != Some(reading.drain_progress) {
                    last_progress = Some(reading.drain_progress);
                    deadline = std::time::Instant::now()
                        + timing.drain_stall_cap
                        + timing.post_shutdown_wait;
                }
            }
            Some(_) => {}
        }
        if std::time::Instant::now() >= deadline {
            return seen_draining;
        }
        tokio::time::sleep(timing.poll).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{dead_port, identity_of, scratch, set_pid_file, Alive, Observed};
    use avi_core::exit_codes::ExitCode;
    use avi_process::registry::write_pid_file;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// Control de procesos que no hace nada: `pid_alive` dice que no vive nadie, y
    /// se cuentan las llamadas para poder afirmar que el protocolo ni siquiera
    /// llegó a reclamar.
    struct Inert {
        killed: AtomicU32,
    }

    impl Inert {
        fn new() -> Self {
            Self {
                killed: AtomicU32::new(0),
            }
        }
    }

    impl ProcessControl for Inert {
        fn pid_alive(&self, _pid: u32) -> bool {
            false
        }
        fn kill_tree_by_pid(&self, _pid: u32) -> bool {
            self.killed.fetch_add(1, Ordering::Relaxed);
            true
        }
        fn resident_pid_alive(&self, _pid: u32) -> bool {
            false
        }
        fn kill_tree_resident_by_pid(&self, _pid: u32) -> bool {
            self.killed.fetch_add(1, Ordering::Relaxed);
            true
        }
    }

    /// Tokio necesita un runtime: el protocolo es asíncrono y la prueba también.
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("se construye el runtime de la prueba")
    }

    /// Sin daemon, la sonda contesta al instante. En Windows un rechazo sin fallo
    /// rápido tarda ~2 s y consumiría el plazo entero de la sonda.
    #[tokio::test]
    async fn probe_to_dead_port_fails_fast() {
        let addr = dead_port();
        let started = std::time::Instant::now();
        assert!(!probe(&addr).await, "sin oyente no hay daemon");
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_millis(200),
            "la sonda tardó {elapsed:?}"
        );
    }

    /// Sin pidfile ni nada escuchando en la dirección, no hay daemon que parar.
    #[tokio::test]
    async fn is_active_is_false_without_pidfile_or_listener() {
        let data = scratch("is-active-none");
        assert!(!is_active(&data, &dead_port(), &Inert::new()).await);
    }

    /// Sin pidfile ni daemon, la parada es un no-op verificable: no es un error,
    /// no toca el disco y no reclama ningún árbol.
    #[tokio::test]
    async fn stop_is_noop_without_pidfile() {
        let data = scratch("noop");
        let control = Inert::new();
        let outcome = stop(&data, &dead_port(), &control).await;

        assert!(!outcome.was_running, "no había daemon en ejecución");
        assert!(outcome.stopped, "parar nada es parar bien");
        assert!(
            outcome.daemon_fully_stopped,
            "sin nada vivo la parada está completa según el motor"
        );
        assert!(
            !outcome.resident_alive,
            "sin pidfile no hay residente registrado que pueda quedar vivo"
        );
        assert_eq!(outcome.pid, None, "no hay PID que registrar");
        assert!(
            outcome.remaining.is_none(),
            "no queda nada vivo que nombrar"
        );
        assert!(outcome.is_noop(), "es un no-op, y `is_noop` lo reconoce");
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "sin PID no se reclama ningún árbol"
        );
        assert!(
            !pid_path(&data).exists(),
            "no se crea un pidfile para poder pararlo"
        );
        // Y `require_stopped` lo acepta: un no-op no produce `daemon_stop_failed`.
        assert!(require_stopped(&outcome).is_ok());

        // Con un pidfile que apunta a un proceso muerto, el desenlace es el mismo
        // salvo que ahora sí hubo un PID: es lo que permite al resumen decir que
        // no hace falta reiniciar nada.
        set_pid_file(
            &data,
            999_999,
            "127.0.0.1:1",
            0,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(!outcome.was_running, "el PID registrado no está vivo");
        assert_eq!(
            outcome.pid,
            Some(999_999),
            "pero se conserva para el resumen"
        );
        assert!(outcome.stopped);
        assert!(
            outcome.daemon_fully_stopped,
            "con el PID muerto la parada está completa según el motor"
        );
        assert!(
            outcome.pidfile_removed,
            "el pidfile se borra tras verificar"
        );
        assert!(!pid_path(&data).exists());
    }

    /// La dirección de parada sigue el puerto de `AVI_DAEMON_PORT` como el
    /// arranque del daemon: recorta espacios, acepta `0` y cae al valor por
    /// defecto si falta o no es un puerto válido.
    #[test]
    fn addr_for_port_env_follows_daemon_port() {
        assert_eq!(addr_for_port_env(Some("9123")), "127.0.0.1:9123");
        assert_eq!(addr_for_port_env(Some("0")), "127.0.0.1:0");
        assert_eq!(addr_for_port_env(Some(" 9123 ")), "127.0.0.1:9123");
        assert_eq!(addr_for_port_env(None), DEFAULT_ADDR);
        assert_eq!(addr_for_port_env(Some("abc")), DEFAULT_ADDR);
    }

    /// Sin pidfile, la parada busca al daemon en la dirección derivada de
    /// `AVI_DAEMON_PORT` y no en la de por defecto: un daemon que escucha en un
    /// puerto desviado responde, recibe el `POST /shutdown` y la parada lo da por
    /// detenido cuando deja de responder.
    #[tokio::test]
    async fn stop_without_pidfile_targets_daemon_port() {
        use crate::test_support::{serve_responses, FakeResponse};
        let data = scratch("stop-port");
        // Dos sondeos de salud y el apagado; después el servidor cierra y el
        // daemon deja de responder.
        let (base, seen, server) = serve_responses(vec![
            FakeResponse::with_headers(
                200,
                "ok",
                vec![(DAEMON_SCHEMA_HEADER.to_string(), "8".to_string())],
            ),
            FakeResponse::with_headers(
                200,
                "ok",
                vec![(DAEMON_SCHEMA_HEADER.to_string(), "8".to_string())],
            ),
            FakeResponse::new(200, ""),
        ])
        .await;
        let port = base.rsplit(':').next().expect("la URL lleva puerto");
        let addr = addr_for_port_env(Some(port));
        assert_ne!(addr, DEFAULT_ADDR, "el puerto está desviado");

        let control = Inert::new();
        let outcome = stop(&data, &addr, &control).await;
        server.await.expect("el servidor termina");

        assert!(
            outcome.was_running,
            "el daemon del puerto desviado respondía"
        );
        assert!(outcome.stopped, "dejó de responder tras el apagado");
        let seen = seen.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert_eq!(seen, ["/health", "/health", "/shutdown"]);
    }

    /// Una respuesta 2xx sin la cabecera de identidad no es el daemon: la sonda
    /// la rechaza para no confundir un servicio ajeno con el daemon.
    #[tokio::test]
    async fn probe_rejects_a_2xx_without_the_schema_header() {
        use crate::test_support::{serve_responses, FakeResponse};
        let (base, _, server) = serve_responses(vec![FakeResponse::new(200, "ok")]).await;
        let addr = addr_for_port_env(Some(base.rsplit(':').next().expect("puerto")));
        assert!(!probe(&addr).await, "sin la cabecera no es el daemon");
        server.await.expect("el servidor termina");
    }

    /// Con la cabecera de identidad la sonda reconoce al daemon, sea cual sea su
    /// valor: no se exige igualdad con la versión propia.
    #[tokio::test]
    async fn probe_accepts_a_2xx_with_the_schema_header() {
        use crate::test_support::{serve_responses, FakeResponse};
        let (base, _, server) = serve_responses(vec![FakeResponse::with_headers(
            200,
            "ok",
            vec![(DAEMON_SCHEMA_HEADER.to_string(), "1".to_string())],
        )])
        .await;
        let addr = addr_for_port_env(Some(base.rsplit(':').next().expect("puerto")));
        assert!(probe(&addr).await, "con la cabecera es el daemon");
        server.await.expect("el servidor termina");
    }

    /// La cabecera partida entre segmentos TCP se reconoce igual que una entera.
    #[tokio::test]
    async fn probe_accepts_a_header_split_across_segments() {
        use crate::test_support::{serve_responses_segmented, FakeResponse};
        let (base, _, server) = serve_responses_segmented(
            vec![FakeResponse::with_headers(
                200,
                "ok",
                vec![(DAEMON_SCHEMA_HEADER.to_string(), "8".to_string())],
            )],
            8,
            Duration::from_millis(2),
        )
        .await;
        let addr = addr_for_port_env(Some(base.rsplit(':').next().expect("puerto")));
        assert!(probe(&addr).await, "la cabecera llega repartida");
        server.await.expect("el servidor termina");
    }

    /// `stop` no envía `POST /shutdown` a un servicio sin la cabecera: lo trata
    /// como si no hubiera daemon.
    #[tokio::test]
    async fn stop_does_not_post_shutdown_to_a_service_without_the_header() {
        use crate::test_support::{serve_responses, FakeResponse};
        let data = scratch("stop-sin-cabecera");
        let (base, seen, server) = serve_responses(vec![
            FakeResponse::new(200, "ok"),
            FakeResponse::new(200, ""),
        ])
        .await;
        let port = base.rsplit(':').next().expect("la URL lleva puerto");
        let addr = addr_for_port_env(Some(port));

        let control = Inert::new();
        let outcome = stop(&data, &addr, &control).await;
        server.await.expect("el servidor termina");

        assert!(!outcome.was_running, "un 2xx sin cabecera no es el daemon");
        let seen = seen.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert!(
            !seen.iter().any(|path| path == "/shutdown"),
            "no se envía /shutdown a un ajeno: {seen:?}"
        );
    }

    /// Sin pidfile, el cliente busca el daemon en el puerto de `AVI_DAEMON_PORT`;
    /// con pidfile manda la dirección publicada en él.
    #[test]
    fn client_addr_without_pidfile_follows_daemon_port() {
        let data = scratch("client-addr-port");
        assert_eq!(
            resolve_client_addr_with(&data, Some("9123")),
            "127.0.0.1:9123"
        );
        assert_eq!(resolve_client_addr_with(&data, None), DEFAULT_ADDR);

        set_pid_file(
            &data,
            4242,
            "127.0.0.1:7001",
            77,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        assert_eq!(
            resolve_client_addr_with(&data, Some("9123")),
            "127.0.0.1:7001",
            "el pidfile prevalece sobre la variable"
        );
    }

    /// El pidfile sobrevive a un fichero a medio escribir, y el protocolo no se
    /// cae: lectura tolerante, escritura atómica y ninguna mezcla de datos entre
    /// dos escrituras.
    #[test]
    fn pidfile_survives_partial_write() {
        let data = scratch("pidfile");
        let path = pid_path(&data);
        let control = Inert::new();

        // 1. Un pidfile truncado —el caso que deja un corte a mitad de escritura—
        //    se lee como ausente, no como un error ni como un PID de basura.
        crate::test_support::write_file(&path, "{\"pid\": 4242, \"addr\": \"127.0.0.1:876");
        assert_eq!(read_pid(&data), None, "un JSON truncado no da PID");
        assert_eq!(read_resident_pid(&data), 0, "ni PID de residente");
        assert_eq!(read_addr(&data), None, "ni dirección");
        assert_eq!(
            resolve_client_addr_with(&data, None),
            DEFAULT_ADDR,
            "se cae al valor por defecto"
        );
        assert!(
            read_pid_file(&data).is_none(),
            "y el parseo entero falla limpio"
        );

        // 2. Un fichero al que le faltan claves se descarta como ilegible: se
        //    propaga como ausencia, nunca como un PID sin contrastar.
        crate::test_support::write_file(&path, r#"{"pid": 4242}"#);
        assert_eq!(read_pid(&data), None, "sin identidad no hay PID legítimo");
        assert_eq!(read_resident_pid(&data), 0, "ni PID de residente");
        assert_eq!(read_addr(&data), None);
        assert_eq!(resolve_client_addr_with(&data, None), DEFAULT_ADDR);
        assert!(read_pid_file(&data).is_none());

        // 3. Un `pid` inválido no se interpreta.
        for garbage in ["{}", r#"{"pid": "x"}"#, "[]", "no soy json", ""] {
            crate::test_support::write_file(&path, garbage);
            assert_eq!(read_pid(&data), None, "basura: {garbage:?}");
        }

        // 4. La escritura es atómica: temporal hermano y renombrado, sin residuo.
        set_pid_file(
            &data,
            4242,
            "127.0.0.1:8765",
            77,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(
            serde_json::from_str::<PidFile>(&written).is_ok(),
            "lo que hay en disco es JSON completo, nunca medio: {written}"
        );
        assert_eq!(read_pid(&data), Some(4242));
        assert_eq!(read_resident_pid(&data), 77);
        assert_eq!(read_addr(&data).as_deref(), Some("127.0.0.1:8765"));
        assert_eq!(
            std::fs::read_dir(&data).unwrap().count(),
            1,
            "solo queda el pidfile"
        );

        // 5. Intercalar muchas escrituras y lecturas: cada lectura devuelve un
        //    estado completo y coherente, nunca una mezcla de dos escrituras.
        for round in 0..64u32 {
            let pid = 1000 + round;
            set_pid_file(
                &data,
                pid,
                "127.0.0.1:9",
                round,
                identity_of("111", "daemon.exe"),
            )
            .unwrap();
            if let (Some(loaded), Some(addr)) = (read_pid(&data), read_addr(&data)) {
                assert_eq!(loaded, pid, "el PID leído es el último escrito");
                assert_eq!(
                    addr, "127.0.0.1:9",
                    "la dirección leída es la última escrita"
                );
                assert_eq!(read_resident_pid(&data), round, "el residente también");
            }
        }

        // 6. Con el pidfile truncado, la parada sigue siendo un no-op: es el
        //    contrato de "nada modificado" del que depende `daemon_stop_failed`.
        crate::test_support::write_file(&path, "{\"pid\": 4242, \"add");
        let outcome = runtime().block_on(stop(&data, &dead_port(), &control));
        assert!(!outcome.was_running);
        assert!(
            outcome.stopped,
            "un pidfile ilegible no impide parar: no hay daemon"
        );
        assert_eq!(outcome.pid, None);
    }

    /// La guarda anti-auto-muerte: un pidfile obsoleto que lleva el PID del propio
    /// proceso **no** lo mata, porque la comprobación no es "si el PID existe,
    /// mátalo".
    #[tokio::test]
    async fn stop_never_kills_its_own_process() {
        let data = scratch("self-guard");
        let control = Inert::new();
        let own = std::process::id();
        set_pid_file(
            &data,
            own,
            &dead_port(),
            own,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();

        let outcome = stop(&data, &dead_port(), &control).await;
        assert_eq!(
            outcome.pid,
            Some(own),
            "el PID obsoleto se conserva en el desenlace"
        );
        assert!(
            outcome.stopped,
            "no hay nada que parar más allá del propio proceso"
        );
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "la guarda `pid != process::id()` impide reclamar el árbol propio"
        );
    }

    /// Un daemon que no se puede parar produce `daemon_stop_failed` con el código
    /// de la tabla cerrada, y no se toca nada.
    #[tokio::test]
    async fn unstoppable_daemon_yields_daemon_stop_failed() {
        let data = scratch("failure");
        let pid = 424_242;
        let control = Alive {
            pid,
            identity: Some(identity_of("111", "daemon.exe")),
        };
        set_pid_file(
            &data,
            pid,
            &dead_port(),
            0,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(outcome.was_running, "el daemon seguía vivo");
        assert!(!outcome.stopped, "y no se pudo parar");
        assert!(
            !outcome.daemon_fully_stopped,
            "con el daemon vivo la parada no está completa según el motor"
        );
        assert!(
            !outcome.resident_alive,
            "lo que sigue vivo es el árbol del daemon, no el residente"
        );
        assert!(
            !outcome.pidfile_removed,
            "el pidfile se conserva como pista"
        );
        assert!(pid_path(&data).exists(), "el pidfile sigue en disco");
        let remaining = outcome
            .remaining
            .as_deref()
            .expect("se nombra lo que quedó vivo");
        assert!(remaining.contains(&pid.to_string()), "{remaining}");

        let err = require_stopped(&outcome).expect_err("sin parada no hay `self install`");
        assert_eq!(err.reason, "daemon_stop_failed");
        assert_eq!(
            ExitCode::from_reason(err.reason).code(),
            16,
            "`DaemonStopFailed = 16` de la tabla única"
        );
    }

    /// Sin `resident_pid` registrado no se mata ningún proceso por imagen: un
    /// residente vivo no registrado sobrevive a la parada y el motor no lo
    /// reclama, porque solo se reclama lo que el pidfile identifica.
    #[tokio::test]
    async fn stop_without_registered_resident_kills_nothing() {
        let data = scratch("resident");
        let unregistered = 888_888;
        set_pid_file(
            &data,
            999_999,
            &dead_port(),
            0,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let control = Observed::new(
            &[unregistered],
            &[(unregistered, identity_of("222", "qwen_tts.exe"))],
        );

        let outcome = stop(&data, &dead_port(), &control).await;
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "sin PID de residente registrado no se mata nada"
        );
        assert!(
            control.is_alive(unregistered),
            "el residente no registrado sigue vivo: no se barre por imagen"
        );
        assert!(
            !outcome.resident_alive,
            "el veredicto solo ve al residente que el pidfile registra"
        );
    }

    /// Control con el daemon muerto y un residente que sigue vivo pase lo que
    /// pase: reclamar su árbol no lo mata.
    struct ResidentSurvives {
        resident: u32,
        identity: ProcessIdentity,
    }

    impl ProcessControl for ResidentSurvives {
        fn pid_alive(&self, _pid: u32) -> bool {
            false
        }
        fn kill_tree_by_pid(&self, _pid: u32) -> bool {
            false
        }
        fn resident_pid_alive(&self, pid: u32) -> bool {
            pid == self.resident
        }
        fn kill_tree_resident_by_pid(&self, _pid: u32) -> bool {
            false
        }
        fn identity(&self, pid: u32) -> Option<ProcessIdentity> {
            if pid == self.resident {
                return Some(self.identity.clone());
            }
            None
        }
    }

    /// Contenido del fichero ready de éxito tal como lo publica el daemon.
    fn ready_content(pid: u32) -> String {
        format!("addr={}\nwarm=ok\npid={pid}\n", dead_port())
    }

    /// Tras una parada verificada, el fichero ready desaparece junto al pidfile:
    /// un ready obsoleto haría creer al siguiente arranque que el daemon sigue listo.
    #[tokio::test]
    async fn stop_removes_ready_file_after_verified_stop() {
        let data = scratch("ready-deleted");
        set_pid_file(
            &data,
            999_999,
            &dead_port(),
            0,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        crate::test_support::write_file(&data.join(READY_FILE), &ready_content(999_999));

        let outcome = stop(&data, &dead_port(), &Inert::new()).await;
        assert!(outcome.stopped, "el daemon está muerto");
        assert!(!pid_path(&data).exists(), "el pidfile se borra");
        assert!(
            !data.join(READY_FILE).exists(),
            "el fichero ready se borra tras la parada verificada"
        );
    }

    /// Si el PID que contiene el propio fichero ready sigue vivo, el fichero no se
    /// borra aunque el pidfile no lo mencione: es la única pista de ese proceso.
    #[tokio::test]
    async fn stop_keeps_ready_file_while_its_pid_is_alive() {
        let data = scratch("ready-alive");
        let ready_pid = 777_001;
        // El pidfile nombra a un daemon muerto: lo vivo que publica el ready no es
        // el daemon que se para, y su fichero es la única pista de ese proceso.
        set_pid_file(
            &data,
            999_999,
            &dead_port(),
            0,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        crate::test_support::write_file(
            &data.join(READY_FILE),
            &format!(
                "addr=127.0.0.1:8765\nwarm=ok\npid={ready_pid}\nstart=111\nimage=daemon.exe\n"
            ),
        );
        let control = Observed::new(
            &[ready_pid],
            &[(ready_pid, identity_of("111", "daemon.exe"))],
        );

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(
            outcome.stopped,
            "el daemon del pidfile está muerto y no responde: no hay nada que parar"
        );
        assert!(
            data.join(READY_FILE).exists(),
            "el PID del ready sigue vivo: el fichero se conserva"
        );
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "solo se reclama al daemon registrado en el pidfile"
        );
    }

    /// Con el pidfile borrado y el ready presente, `stop` encuentra al daemon por
    /// el ready: lo detiene, lo cuenta como en ejecución y borra el ready.
    #[tokio::test]
    async fn stop_finds_daemon_by_ready_file_when_pidfile_is_missing() {
        let data = scratch("ready-fallback");
        let daemon = 777_002;
        crate::test_support::write_file(
            &data.join(READY_FILE),
            &format!(
                "addr={}\nwarm=ok\npid={daemon}\nstart=111\nimage=daemon.exe\n",
                dead_port()
            ),
        );
        let control = Observed::new(&[daemon], &[(daemon, identity_of("111", "daemon.exe"))]);
        assert!(!pid_path(&data).exists(), "el pidfile no existe");

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(
            outcome.was_running,
            "el daemon vivo se encuentra aunque falte el pidfile"
        );
        assert_eq!(outcome.pid, Some(daemon));
        assert!(outcome.stopped, "el daemon queda detenido");
        assert!(!control.is_alive(daemon), "se reclamó su árbol");
        assert_eq!(control.killed.load(Ordering::Relaxed), 1);
        assert!(
            !data.join(READY_FILE).exists(),
            "con el daemon muerto el ready deja de ser pista"
        );
    }

    /// Un ready con un PID reasignado a otro programa no hace matar nada.
    #[tokio::test]
    async fn stop_spares_ready_file_pid_with_foreign_identity() {
        let data = scratch("ready-foreign");
        let pid = 777_003;
        crate::test_support::write_file(
            &data.join(READY_FILE),
            &format!(
                "addr={}\nwarm=ok\npid={pid}\nstart=111\nimage=daemon.exe\n",
                dead_port()
            ),
        );
        let control = Observed::new(&[pid], &[(pid, identity_of("999", "otro.exe"))]);

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(outcome.stopped, "un PID ajeno cuenta como muerto");
        assert_eq!(control.killed.load(Ordering::Relaxed), 0);
        assert!(control.is_alive(pid), "el proceso ajeno sigue vivo");
    }

    /// Control cuyo residente tarda en morir tras reclamar su árbol: sigue vivo
    /// durante algunos sondeos y luego desaparece.
    struct SlowDyingResident {
        resident: u32,
        identity: ProcessIdentity,
        killed: AtomicU32,
        polls_after_kill: AtomicU32,
    }

    impl ProcessControl for SlowDyingResident {
        fn pid_alive(&self, _pid: u32) -> bool {
            false
        }
        fn kill_tree_by_pid(&self, _pid: u32) -> bool {
            false
        }
        fn resident_pid_alive(&self, pid: u32) -> bool {
            if pid != self.resident {
                return false;
            }
            if self.killed.load(Ordering::Relaxed) == 0 {
                return true;
            }
            self.polls_after_kill.fetch_add(1, Ordering::Relaxed) < 3
        }
        fn kill_tree_resident_by_pid(&self, _pid: u32) -> bool {
            self.killed.fetch_add(1, Ordering::Relaxed);
            true
        }
        fn identity(&self, pid: u32) -> Option<ProcessIdentity> {
            (pid == self.resident).then(|| self.identity.clone())
        }
    }

    /// El veredicto con un residente registrado vivo espera a su muerte: la
    /// parada no concluye hasta que el residente deja de vivir.
    #[tokio::test]
    async fn stop_waits_for_registered_resident_death() {
        let data = scratch("resident-wait");
        let resident = 888_889;
        let resident_id = identity_of("222", "qwen_tts.exe");
        set_pid_file(
            &data,
            999_999,
            &dead_port(),
            resident,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let mut file = read_pid_file(&data).unwrap();
        file.resident_identity = Some(resident_id.clone());
        file.resident_port = Some(40_123);
        write_pid_file(&data, &file).unwrap();
        let control = SlowDyingResident {
            resident,
            identity: resident_id,
            killed: AtomicU32::new(0),
            polls_after_kill: AtomicU32::new(0),
        };

        let outcome = stop(&data, &dead_port(), &control).await;
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            1,
            "se reclama el árbol del residente registrado"
        );
        assert!(
            control.polls_after_kill.load(Ordering::Relaxed) >= 3,
            "el veredicto sondeó hasta ver morir al residente"
        );
        assert!(
            outcome.stopped,
            "con el residente muerto la parada concluye"
        );
        assert!(!outcome.resident_alive);
        assert!(outcome.pidfile_removed);
    }

    /// Un fichero ready ilegible o con el PID del propio proceso es obsoleto y se
    /// borra, incluso si el control de procesos diera ese PID por vivo.
    #[tokio::test]
    async fn stop_removes_stale_ready_file() {
        let data = scratch("ready-stale");
        let ready = data.join(READY_FILE);
        let own = std::process::id();

        crate::test_support::write_file(&ready, "basura sin formato");
        let outcome = stop(&data, &dead_port(), &Inert::new()).await;
        assert!(outcome.stopped);
        assert!(!ready.exists(), "un ready ilegible es obsoleto y se borra");

        crate::test_support::write_file(&ready, &ready_content(own));
        let outcome = stop(
            &data,
            &dead_port(),
            &Alive {
                pid: own,
                identity: None,
            },
        )
        .await;
        assert!(outcome.stopped);
        assert!(
            !ready.exists(),
            "un ready con el PID del propio proceso es obsoleto y se borra"
        );
    }

    /// Un residente registrado que sigue vivo tras los intentos de parada impide
    /// dar la parada por completa, aunque el daemon haya muerto: se conserva el
    /// pidfile como pista y se nombra al residente.
    #[tokio::test]
    async fn surviving_resident_prevents_complete_stop() {
        let data = scratch("resident-alive");
        let resident = 888_888;
        let resident_id = identity_of("222", "qwen_tts.exe");
        set_pid_file(
            &data,
            999_999,
            &dead_port(),
            resident,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let mut file = read_pid_file(&data).unwrap();
        file.resident_identity = Some(resident_id.clone());
        write_pid_file(&data, &file).unwrap();

        let outcome = stop(
            &data,
            &dead_port(),
            &ResidentSurvives {
                resident,
                identity: resident_id,
            },
        )
        .await;
        assert!(
            !outcome.stopped,
            "el residente sigue vivo: la parada no está completa"
        );
        assert!(
            !outcome.daemon_fully_stopped,
            "con el residente vivo la parada no está completa según el motor"
        );
        assert!(
            outcome.resident_alive,
            "el predicado del motor lo dice sin que haya que leer la frase de `remaining`"
        );
        assert!(
            !outcome.pidfile_removed,
            "el pidfile se conserva mientras viva el residente"
        );
        assert!(pid_path(&data).exists(), "el pidfile sigue en disco");
        let remaining = outcome
            .remaining
            .as_deref()
            .expect("se nombra lo que quedó vivo");
        assert!(remaining.contains(&resident.to_string()), "{remaining}");
    }

    /// Control donde nadie vive y que cuenta cada consulta de viveza del daemon y
    /// del residente.
    struct CountingDead {
        daemon_checks: AtomicU32,
        resident_checks: AtomicU32,
    }

    impl ProcessControl for CountingDead {
        fn pid_alive(&self, _pid: u32) -> bool {
            self.daemon_checks.fetch_add(1, Ordering::Relaxed);
            false
        }
        fn kill_tree_by_pid(&self, _pid: u32) -> bool {
            true
        }
        fn resident_pid_alive(&self, _pid: u32) -> bool {
            self.resident_checks.fetch_add(1, Ordering::Relaxed);
            false
        }
        fn kill_tree_resident_by_pid(&self, _pid: u32) -> bool {
            true
        }
    }

    /// El veredicto reutiliza la observación con la que rompe la verificación: con
    /// todo muerto desde la primera vuelta, el daemon registrado se consulta tres
    /// veces (antes de parar, antes de reclamar su árbol y en la verificación) y
    /// el residente dos (antes de reclamarlo y en la verificación), sin una
    /// cuarta y una tercera consulta para el veredicto.
    #[tokio::test]
    async fn stop_verdict_reuses_breaking_observation() {
        let data = scratch("single-observation");
        set_pid_file(
            &data,
            999_998,
            &dead_port(),
            999_997,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let control = CountingDead {
            daemon_checks: AtomicU32::new(0),
            resident_checks: AtomicU32::new(0),
        };
        let outcome = stop(&data, &dead_port(), &control).await;

        assert!(outcome.stopped && outcome.daemon_fully_stopped);
        assert_eq!(control.daemon_checks.load(Ordering::Relaxed), 3);
        assert_eq!(control.resident_checks.load(Ordering::Relaxed), 2);
    }

    /// Pidfile con el daemon `daemon` y el residente `resident`, cada uno con su
    /// identidad registrada.
    fn set_pid_file_with_resident(data_dir: &Path, daemon: u32, resident: u32) {
        write_pid_file(
            data_dir,
            &PidFile {
                pid: daemon,
                addr: Some("127.0.0.1:1".to_string()),
                started_at: None,
                resident_pid: resident,
                identity: Some(identity_of("111", "daemon.exe")),
                resident_identity: Some(identity_of("222", "qwen_tts.exe")),
                resident_port: None,
            },
        )
        .unwrap();
    }

    /// Con un daemon propio registrado y vivo, la respuesta de `/health` decide
    /// entre en servicio (con su PID) y colgado.
    #[test]
    fn observe_registered_daemon_by_health() {
        let data = scratch("observe-registered");
        set_pid_file_with_resident(&data, 10, 20);
        let control = Observed::new(&[10], &[(10, identity_of("111", "daemon.exe"))]);

        assert_eq!(
            observe(&data, &control, true),
            DaemonState::Running { pid: 10 }
        );
        assert_eq!(
            observe(&data, &control, false),
            DaemonState::Degraded(Degradation::Unresponsive)
        );
    }

    /// Sin daemon propio registrado vivo, que algo responda a `/health` no lo
    /// convierte en el daemon; si nada responde es vía libre.
    #[test]
    fn observe_without_registered_daemon() {
        let empty = scratch("observe-empty");
        let control = Observed::new(&[], &[]);
        assert_eq!(observe(&empty, &control, false), DaemonState::Stopped);
        assert_eq!(
            observe(&empty, &control, true),
            DaemonState::Degraded(Degradation::Unregistered)
        );

        let dead = scratch("observe-dead-daemon");
        set_pid_file_with_resident(&dead, 10, 20);
        assert_eq!(
            observe(&dead, &control, true),
            DaemonState::Degraded(Degradation::Unregistered)
        );
        assert_eq!(observe(&dead, &control, false), DaemonState::Stopped);
    }

    /// Un residente registrado vivo sin daemon no es vía libre.
    #[test]
    fn observe_orphan_resident() {
        let data = scratch("observe-orphan-resident");
        set_pid_file_with_resident(&data, 10, 20);
        let control = Observed::new(&[20], &[(20, identity_of("222", "qwen_tts.exe"))]);

        assert_eq!(
            observe(&data, &control, false),
            DaemonState::Degraded(Degradation::OrphanResident)
        );
    }

    /// Un pidfile ilegible sin nada vivo que lo respalde no es vía libre: es un
    /// resto que `daemon start` reclama con la parada.
    #[test]
    fn observe_invalid_pidfile_is_degraded() {
        let data = scratch("observe-invalid-pidfile");
        crate::test_support::write_file(&pid_path(&data), "{ no es json");
        let control = Observed::new(&[], &[]);

        assert_eq!(
            observe(&data, &control, false),
            DaemonState::Degraded(Degradation::InvalidPidfile)
        );
        assert_eq!(Degradation::InvalidPidfile.code(), "invalid_pidfile");
    }

    /// Un daemon propio vivo registrado en `daemon.ready` no queda oculto por un
    /// pidfile inválido: se clasifica por su respuesta, no como pidfile roto.
    #[test]
    fn observe_prefers_the_ready_daemon_over_an_invalid_pidfile() {
        let data = scratch("observe-invalid-pidfile-ready");
        let daemon = 777_010;
        crate::test_support::write_file(&pid_path(&data), "{ no es json");
        crate::test_support::write_file(
            &data.join(READY_FILE),
            &format!(
                "addr={}\nwarm=ok\npid={daemon}\nstart=111\nimage=daemon.exe\n",
                dead_port()
            ),
        );
        let control = Observed::new(&[daemon], &[(daemon, identity_of("111", "daemon.exe"))]);

        assert_eq!(
            observe(&data, &control, false),
            DaemonState::Degraded(Degradation::Unresponsive)
        );
        assert_eq!(
            observe(&data, &control, true),
            DaemonState::Running { pid: daemon }
        );
    }

    /// Un pidfile inválido cuenta como algo que parar: `cleanup` y
    /// `setup --force-update` declaran la etapa de parada.
    #[tokio::test]
    async fn is_active_is_true_with_an_invalid_pidfile() {
        let data = scratch("is-active-invalid-pidfile");
        crate::test_support::write_file(&pid_path(&data), "{ no es json");
        assert!(is_active(&data, &dead_port(), &Inert::new()).await);
    }

    /// La parada retira el pidfile inválido cuando verifica que no queda nada
    /// vivo, y la operación que llama no ve un fallo.
    #[tokio::test]
    async fn stop_removes_an_invalid_pidfile_without_a_live_daemon() {
        let data = scratch("stop-invalid-pidfile");
        crate::test_support::write_file(&pid_path(&data), "{ no es json");

        let outcome = stop(&data, &dead_port(), &Inert::new()).await;
        assert!(outcome.stopped, "no hay nada vivo que impida la parada");
        assert!(!pid_path(&data).exists(), "el pidfile inválido se borra");
        assert!(require_stopped(&outcome).is_ok());
    }

    /// Un pidfile con las claves de identidad presentes pero en `null` se
    /// lee, pero no habilita clasificación `Ours`: el ausente no es nuestro.
    #[test]
    fn pid_file_with_null_identities_does_not_classify_as_ours() {
        let data = scratch("null-identities");
        crate::test_support::write_file(
            &pid_path(&data),
            r#"{"pid": 4242, "addr": "127.0.0.1:7001", "started_at": null, "resident_pid": 77, "identity": null, "resident_identity": null, "resident_port": null}"#,
        );
        let file = read_pid_file(&data).expect("las claves presentes se leen");
        assert_eq!(file.identity, None);
        let control = Observed::new(&[4242], &[]);
        assert_eq!(
            classify_registered(&control, file.pid, true, file.identity.as_ref()),
            Registered::Absent
        );
    }

    /// Si el fichero ready no se puede borrar tras una parada verificada, el
    /// desenlace lo refleja en `ready_removed` en lugar de darlo por borrado.
    #[tokio::test]
    async fn stop_reports_ready_file_removal_failure() {
        let data = scratch("ready-undeletable");
        // Un directorio con el nombre del fichero ready: existe y no se puede
        // borrar con `remove_file`.
        std::fs::create_dir_all(data.join(READY_FILE)).expect("se crea el obstáculo");

        let outcome = stop(&data, &dead_port(), &Inert::new()).await;
        assert!(outcome.stopped, "la parada concluye sin daemon registrado");
        assert!(
            !outcome.ready_removed,
            "el borrado fallido del ready no se da por hecho"
        );
    }

    /// Con la parada verificada y sin fichero ready, el desenlace lo da por
    /// retirado.
    #[tokio::test]
    async fn stop_reports_ready_file_removed() {
        let data = scratch("ready-absent");

        let outcome = stop(&data, &dead_port(), &Inert::new()).await;
        assert!(outcome.stopped);
        assert!(outcome.ready_removed, "no queda fichero ready");
    }

    /// Un punto de fallo armado en la parada la aborta antes de tocar nada y el
    /// desenlace dice que no concluyó y por qué.
    #[cfg(feature = "faults")]
    #[tokio::test]
    async fn stop_injected_fault_aborts_without_stopping() {
        let data = scratch("fault-stop");
        let _guard = crate::faults::armed(crate::faults::FaultPoint::OnDaemonStop);

        let control = Inert::new();
        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(!outcome.stopped, "el fallo inyectado impide concluir");
        assert!(
            outcome
                .remaining
                .as_deref()
                .is_some_and(|text| text.contains("on_daemon_stop")),
            "la causa queda en el desenlace: {:?}",
            outcome.remaining
        );
        assert_eq!(control.killed.load(Ordering::Relaxed), 0);
    }

    /// Un PID de daemon reasignado a otro programa no bloquea la parada y no se mata.
    #[tokio::test]
    async fn stop_spares_daemon_pid_with_foreign_identity() {
        let data = scratch("foreign-daemon");
        let pid = 424_243;
        set_pid_file(
            &data,
            pid,
            &dead_port(),
            0,
            identity_of("111", "ai-voice-interconnector.exe"),
        )
        .unwrap();
        let control = Observed::new(&[pid], &[(pid, identity_of("999", "other.exe"))]);

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(!outcome.was_running, "el PID registrado es de un ajeno");
        assert!(outcome.stopped, "un proceso ajeno no bloquea la parada");
        assert!(outcome.pidfile_removed);
        assert!(outcome.remaining.is_none());
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "no se mata al ajeno"
        );
        assert!(control.is_alive(pid));
    }

    /// Un PID de residente reasignado a otro programa no bloquea la parada y no se mata.
    #[tokio::test]
    async fn stop_spares_resident_pid_with_foreign_identity() {
        let data = scratch("foreign-resident");
        let resident = 424_244;
        set_pid_file(
            &data,
            999_999,
            &dead_port(),
            resident,
            identity_of("111", "daemon.exe"),
        )
        .unwrap();
        let mut file = read_pid_file(&data).unwrap();
        file.resident_identity = Some(identity_of("222", "qwen_tts.exe"));
        write_pid_file(&data, &file).unwrap();
        let control = Observed::new(&[resident], &[(resident, identity_of("999", "other.exe"))]);

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(outcome.stopped, "un proceso ajeno no bloquea la parada");
        assert!(outcome.pidfile_removed);
        assert!(outcome.remaining.is_none());
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "no se mata al ajeno"
        );
        assert!(control.is_alive(resident));
    }

    /// Con la identidad registrada coincidente, el daemon es nuestro y se mata.
    #[tokio::test]
    async fn stop_kills_daemon_pid_with_matching_identity() {
        let data = scratch("own-daemon");
        let pid = 424_245;
        let id = identity_of("111", "ai-voice-interconnector.exe");
        set_pid_file(&data, pid, &dead_port(), 0, id.clone()).unwrap();
        let control = Observed::new(&[pid], &[(pid, id)]);

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(outcome.was_running);
        assert!(outcome.stopped);
        assert_eq!(control.killed.load(Ordering::Relaxed), 1);
        assert!(!control.is_alive(pid));
    }

    /// Un pidfile sin identidad, aunque su PID siga vivo, no es nuestro: la
    /// lectura lo descarta como ausente (con aviso) y la parada no lo mata.
    #[tokio::test]
    async fn pidfile_without_identity_is_not_classified_as_ours_nor_killed() {
        let data = scratch("no-identity");
        let pid = 424_248;
        crate::test_support::write_file(
            &pid_path(&data),
            &format!(r#"{{"pid": {pid}, "addr": "127.0.0.1:7001", "resident_pid": 0}}"#),
        );
        let control = Observed::new(&[pid], &[(pid, identity_of("999", "other.exe"))]);

        assert!(
            read_pid_file(&data).is_none(),
            "un fichero sin identidad es ilegible, se propaga como ausencia"
        );
        assert_eq!(
            classify_registered(&control, pid, true, None),
            Registered::Absent,
            "sin identidad registrada no hay clasificación Ours"
        );
        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(
            !outcome.was_running,
            "sin identidad no se declara el daemon en ejecución"
        );
        assert_eq!(
            control.killed.load(Ordering::Relaxed),
            0,
            "un PID vivo sin identidad registrada no se mata"
        );
        assert!(control.is_alive(pid));
    }

    /// Un ready cuyo PID pertenece ya a otro programa es obsoleto y se borra.
    #[tokio::test]
    async fn stop_removes_ready_file_whose_pid_is_foreign() {
        let data = scratch("foreign-ready");
        let pid = 424_247;
        crate::test_support::write_file(
            &data.join(READY_FILE),
            &format!(
                "{}start=111\nimage=ai-voice-interconnector.exe\n",
                ready_content(pid)
            ),
        );
        let control = Observed::new(&[pid], &[(pid, identity_of("999", "other.exe"))]);

        let outcome = stop(&data, &dead_port(), &control).await;
        assert!(outcome.stopped);
        assert!(
            !data.join(READY_FILE).exists(),
            "el PID del ready es de un ajeno: el fichero es obsoleto"
        );
        assert_eq!(control.killed.load(Ordering::Relaxed), 0);
    }

    /// Los plazos del protocolo y la dirección por defecto tienen los valores
    /// fijados, y el presupuesto está anidado.
    #[test]
    fn protocol_deadlines_are_preserved() {
        assert_eq!(STOP_DEADLINE_GLOBAL, Duration::from_secs(8));
        assert_eq!(SHUTDOWN_TIMEOUT, Duration::from_millis(1500));
        assert_eq!(PROBE_TIMEOUT, Duration::from_millis(500));
        assert!(
            PROBE_TIMEOUT < SHUTDOWN_TIMEOUT && SHUTDOWN_TIMEOUT < STOP_DEADLINE_GLOBAL,
            "el presupuesto está anidado: un sondeo no puede agotar el del POST, ni el POST el global"
        );
        assert_eq!(DEFAULT_ADDR, "127.0.0.1:8765");
    }

    /// Los dos resolvers de dirección convergen sin pidfile: el del cliente
    /// (pidfile primero) y el del entorno (parada y escucha) dan la dirección
    /// por defecto del protocolo.
    #[test]
    fn address_resolvers_converge_without_pidfile() {
        let data = scratch("resolvers");
        assert_eq!(
            resolve_client_addr_with(&data, None),
            addr_for_port_env(None)
        );
        assert_eq!(addr_for_port_env(None), DEFAULT_ADDR);
    }

    /// La línea de estado se interpreta bien, que es de lo que depende que un
    /// `200` cuente como vivo y un `503` como muerto.
    #[test]
    fn status_line_parsing() {
        assert!(status_is_success("HTTP/1.1 200 OK"));
        assert!(status_is_success("HTTP/1.1 204 No Content"));
        assert!(!status_is_success("HTTP/1.1 503 Service Unavailable"));
        assert!(!status_is_success("HTTP/1.1 500 Internal Server Error"));
        assert!(!status_is_success(""));
        assert!(!status_is_success("basura"));
    }

    /// Plazos reducidos para no esperar segundos reales: el plazo global es
    /// menor que la duración del vaciado simulado.
    const FAST_TIMING: StopTiming = StopTiming {
        global: Duration::from_millis(150),
        post_shutdown_wait: Duration::from_millis(100),
        drain_stall_cap: Duration::from_millis(300),
        poll: Duration::from_millis(20),
    };

    /// Respuesta de `/health` del daemon simulado, con su cuerpo.
    fn health_response(session: &str, progress: u64) -> crate::test_support::FakeResponse {
        crate::test_support::FakeResponse::with_headers(
            200,
            format!(r#"{{"session":"{session}","drain_progress":{progress}}}"#),
            vec![(DAEMON_SCHEMA_HEADER.to_string(), "8".to_string())],
        )
    }

    /// Las tres primeras respuestas de toda parada: el sondeo previo, el del
    /// paso del apagado y la respuesta al `POST /shutdown`.
    fn stop_preamble() -> Vec<crate::test_support::FakeResponse> {
        vec![
            health_response("active", 0),
            health_response("active", 0),
            crate::test_support::FakeResponse::new(200, ""),
        ]
    }

    /// Mientras el progreso del vaciado avanza, la parada espera más que el
    /// plazo global y que el margen posterior al `POST /shutdown`, y anuncia el
    /// vaciado una sola vez.
    #[tokio::test]
    async fn stop_waits_beyond_the_global_deadline_while_draining_advances() {
        use crate::test_support::serve_responses;
        let data = scratch("stop-draining-advances");
        let mut responses = stop_preamble();
        responses.extend((1..=40).map(|progress| health_response("draining", progress)));
        let (base, _, server) = serve_responses(responses).await;
        let addr = addr_for_port_env(Some(base.rsplit(':').next().expect("puerto")));
        let announced = AtomicU32::new(0);

        let started = std::time::Instant::now();
        let outcome = stop_timed(&data, &addr, &Inert::new(), FAST_TIMING, &|| {
            announced.fetch_add(1, Ordering::Relaxed);
        })
        .await;
        let elapsed = started.elapsed();
        server.await.expect("el servidor termina");

        assert!(outcome.stopped, "el daemon terminó tras vaciar la sesión");
        assert!(
            elapsed > FAST_TIMING.global + FAST_TIMING.post_shutdown_wait,
            "la parada no esperó el vaciado: {elapsed:?}"
        );
        assert_eq!(announced.load(Ordering::Relaxed), 1);
    }

    /// Sin avance del progreso, la parada corta tras el tope más el margen y
    /// reclama el árbol: el daemon que sigue respondiendo no se da por parado.
    #[tokio::test]
    async fn stop_gives_up_after_the_stall_cap_without_progress() {
        use crate::test_support::serve_responses;
        let data = scratch("stop-draining-stalls");
        let mut responses = stop_preamble();
        responses.extend((0..400).map(|_| health_response("draining", 7)));
        let (base, _, server) = serve_responses(responses).await;
        let addr = addr_for_port_env(Some(base.rsplit(':').next().expect("puerto")));

        let started = std::time::Instant::now();
        let outcome = stop_timed(&data, &addr, &Inert::new(), FAST_TIMING, &|| {}).await;
        let elapsed = started.elapsed();
        server.abort();

        assert!(
            elapsed >= FAST_TIMING.drain_stall_cap + FAST_TIMING.post_shutdown_wait,
            "la parada cortó antes del tope: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "la parada no cortó: {elapsed:?}"
        );
        assert!(
            !outcome.stopped,
            "el daemon seguía respondiendo, no está parado"
        );
    }
}
