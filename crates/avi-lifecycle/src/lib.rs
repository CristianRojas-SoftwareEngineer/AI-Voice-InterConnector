// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Motor del ciclo de vida del usuario: `self install` con reparación,
//! `self uninstall`, `cleanup` y la sección de ciclo de vida de `doctor`.
//!
//! Este crate concentra los cuerpos de `uninstall`, `cleanup` y `setup`, el
//! protocolo de parada del daemon y los ayudantes de pidfile; el binario le
//! pasa el parseo y el cableado, de modo que cada regla de rutas tenga una única
//! implementación por target.
//!
//! Es una biblioteca sin punto de entrada propio: el parseo de la CLI y el
//! cableado se quedan en el binario, que es quien conoce `clap` y el envelope
//! `--json`.
//!
//! Las rutas y los recursos del producto no se definen aquí: `avi-shared` es la
//! fuente única y este crate las reexporta para que el motor tenga una
//! sola forma de nombrarlas.

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

pub mod channel;
pub mod cleanup;
pub mod confirm;
pub mod daemon_stop;
pub mod doctor;
pub mod faults;
pub mod install;
pub mod lock;
pub mod manifest;
pub mod ownership;
pub mod path_unix;
#[cfg(windows)]
pub mod path_windows;
pub mod privileges;
pub mod progress;
pub mod quarantine;
pub mod receipt;
pub mod recovery;
pub mod removal;
pub mod setup;
pub mod space;
pub mod target;
pub mod transaction;
pub mod uninstall;
pub mod update;
pub mod update_fetch;
pub mod update_resolve;

pub use avi_shared::logs::create_log;
pub use avi_shared::paths::{
    bin_dir, cache_container, data_dir, install_dir, logs_dir_in, models_cache_dir,
    models_root_is_shared, scratch_root, shared_hf_root, APP_NAME, LIFECYCLE_GATE_NAME,
    LIFECYCLE_LOCK_NAME, MODELS_SUBDIR, MODELS_XET_SUBDIR, PARKED_DIR_PREFIX, STAGING_DIR_PREFIX,
};
pub use avi_store::{canonical_path_entry_matches, canonical_path_key};

/// Superficie pública que el binario necesita para cablear el grupo `self` y para
/// delegar `cleanup` y `doctor`. Los módulos internos siguen siendo públicos
/// porque las pruebas de integración los necesitan, pero el cableado entra por aquí y
/// no por dentro del motor.
pub mod prelude {
    pub use crate::cleanup::{self, Roots as CleanupRoots};
    pub use crate::daemon_stop::{self, ProcessControl};
    pub use crate::doctor::{self, Env as DoctorEnv};
    pub use crate::install::{self, Env as InstallEnv, Options as InstallOptions};
    pub use crate::receipt::{self, InstallReceipt};
    pub use crate::uninstall::{self, Env as UninstallEnv, Options as UninstallOptions};
    pub use crate::LifecycleError;
}

/// Lista canónica de archivos del bundle, embebida desde el archivo de datos del
/// repositorio. Vive fuera de `avi-store` a propósito: aquel crate depende de
/// `hf-hub`, y un manifiesto alojado ahí obligaría a `xtask` a compilar el árbol
/// TLS completo.
pub const BUNDLE_MANIFEST: &str = include_str!("../../../packaging/bundle-manifest.json");

/// Fallo de una operación de ciclo de vida que la especificación declara como
/// `reason` de contrato de máquina.
///
/// El error solo lleva el `reason` de contrato y el `message` legible. El código de
/// salida no viaja aquí: lo resuelve la tabla única `ExitCode::from_reason` de
/// `avi-core`, de modo que existe un solo mapeo de `reason` a código.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LifecycleError {
    pub reason: &'static str,
    pub message: String,
}

impl LifecycleError {
    /// Constructor común. Es `pub(crate)` y no público porque la mayoría de los
    /// `reason` de contrato viven como constructores con nombre justo debajo; lo usan
    /// directamente los módulos cuyo `reason` es específico de su plataforma o de su
    /// operación y por eso no merece una variante con nombre propio.
    pub(crate) fn new(reason: &'static str, message: String) -> Self {
        Self { reason, message }
    }

    /// Target no soportado.
    pub fn unsupported_platform(message: impl Into<String>) -> Self {
        Self::new("unsupported_platform", message.into())
    }

    /// Falta un archivo obligatorio del bundle al validarlo. Nada modificado.
    pub fn bundle_invalid(message: impl Into<String>) -> Self {
        Self::new("bundle_invalid", message.into())
    }

    /// Hay otra operación de ciclo de vida en curso.
    pub fn lifecycle_locked(message: impl Into<String>) -> Self {
        Self::new("lifecycle_locked", message.into())
    }

    /// La copia la gestiona otra herramienta, con el comando correcto en el mensaje.
    pub fn externally_managed(message: impl Into<String>) -> Self {
        Self::new("externally_managed", message.into())
    }

    /// No se pudo detener el daemon y nada se ha modificado.
    pub fn daemon_stop_failed(message: impl Into<String>) -> Self {
        Self::new("daemon_stop_failed", message.into())
    }

    /// Operación destructiva sin terminal y sin `--yes`. Error de uso.
    pub fn confirmation_required(message: impl Into<String>) -> Self {
        Self::new("confirmation_required", message.into())
    }

    /// Invocación sin la categoría obligatoria (`cleanup` sin categoría).
    /// Error de uso.
    pub fn usage_error(message: impl Into<String>) -> Self {
        Self::new("usage_error", message.into())
    }

    /// Fallo durante el reemplazo con la versión anterior restaurada.
    pub fn rolled_back(message: impl Into<String>) -> Self {
        Self::new("rolled_back", message.into())
    }

    /// En la ruta del enlace hay un archivo ajeno. Error, salvo
    /// `--force`.
    pub fn path_conflict(message: impl Into<String>) -> Self {
        Self::new("path_conflict", message.into())
    }

    /// El programa quedó instalado pero la provisión de modelos falló. Es un
    /// **éxito parcial** con código propio; reintentar con `setup` sirve salvo que la
    /// causa sea `model_unavailable`.
    pub fn setup_failed(message: impl Into<String>) -> Self {
        Self::new("setup_failed", message.into())
    }

    /// El resto de la desinstalación se completó y el directorio de programa sigue en
    /// disco: no se pudo borrar ni programar su borrado.
    pub fn program_dir_kept(message: impl Into<String>) -> Self {
        Self::new("program_dir_kept", message.into())
    }

    /// `cleanup` borró lo que pudo y quedaron rutas sin borrar: **éxito parcial** con
    /// código propio; cerrar los programas que las usan y repetir el comando lo
    /// completa.
    pub fn cleanup_incomplete(message: impl Into<String>) -> Self {
        Self::new("cleanup_incomplete", message.into())
    }

    /// `self uninstall` desinstaló lo que pudo y quedaron rutas sin borrar: **éxito
    /// parcial** con código propio; cerrar los programas que las usan y repetir el
    /// comando lo completa.
    pub fn uninstall_incomplete(message: impl Into<String>) -> Self {
        Self::new("uninstall_incomplete", message.into())
    }

    /// El binario descargado no arranca o no informa la versión objetivo.
    pub fn binary_incompatible(message: impl Into<String>) -> Self {
        Self::new("binary_incompatible", message.into())
    }

    /// Fallo de transporte o del servidor acotado por los reintentos (resolver la
    /// versión, descargar el bundle y descargar modelos): reintentar puede
    /// resolverlo.
    pub fn network_error(message: impl Into<String>) -> Self {
        Self::new("network_error", message.into())
    }

    /// Hugging Face rechaza un modelo fijado (401, 403 o 404): el repositorio, la
    /// revisión o el archivo no existe o dejó de ser público. Reintentar no lo
    /// resuelve; hace falta una versión que vuelva a fijar el modelo.
    pub fn model_unavailable(message: impl Into<String>) -> Self {
        Self::new("model_unavailable", message.into())
    }

    /// GitHub responde 404 a la versión o al asset pedido: no existe para esta
    /// plataforma. Reintentar no lo resuelve.
    pub fn release_unavailable(message: impl Into<String>) -> Self {
        Self::new("release_unavailable", message.into())
    }

    /// Fallo del disco local (crear, escribir, leer o borrar un archivo); no es
    /// un fallo de red.
    pub fn io_error(message: impl Into<String>) -> Self {
        Self::new("io_error", message.into())
    }

    /// El archivo descargado no coincide con `SHA256SUMS.txt`: hash distinto
    /// o entrada ausente. Nada más queda modificado y el staging se borra.
    pub fn checksum_mismatch(message: impl Into<String>) -> Self {
        Self::new("checksum_mismatch", message.into())
    }

    /// Residuo de la clasificación de un fallo de descarga: la causa no encaja en
    /// rechazo del Hub, integridad, E/S local ni transporte. Sale con el código
    /// genérico (1) y sin consejo de reintento.
    pub fn download_failed(message: impl Into<String>) -> Self {
        Self::new("download_failed", message.into())
    }
}

impl std::fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.reason, self.message)
    }
}

impl std::error::Error for LifecycleError {}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Duration;

    /// Serializa las pruebas que tocan el entorno del proceso: el entorno es
    /// global, así que dos pruebas que lo mutan a la vez se contaminarían. Las
    /// de `avi-store` usan su propio candado; este cubre las de este crate.
    pub static ENV_LOCK: Mutex<()> = Mutex::new(());

    /// Directorio de trabajo de una prueba con dueño: se borra al soltarse el
    /// valor, también cuando la prueba falla o entra en pánico.
    pub struct Scratch(tempfile::TempDir);

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            self.0.path()
        }
    }

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            self.0.path()
        }
    }

    /// Directorio de trabajo limpio y único para una prueba, con dueño que lo
    /// borra al soltarse. Es un sandbox aparte del scratch del producto: la
    /// recuperación solo barre nombres con token de propietario dentro de sus
    /// raíces, así que un barrido de prueba nunca alcanza a otro sandbox.
    pub fn scratch(tag: &str) -> Scratch {
        Scratch(
            tempfile::Builder::new()
                .prefix(&format!("lifecycle-test-{tag}-"))
                .tempdir()
                .expect("se puede crear el sandbox de la prueba"),
        )
    }

    /// Escribe un fichero con `contenido`, creando los directorios intermedios.
    pub fn write_file(path: &std::path::Path, content: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("se puede crear el directorio padre");
        }
        std::fs::write(path, content).expect("se puede escribir el fichero");
    }

    /// Lista recursivamente `(ruta relativa, tamaño)` de un directorio, para
    /// afirmar que una operación no modificó el disco.
    pub fn snapshot(root: &std::path::Path) -> Vec<(String, u64)> {
        let mut out = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let entries = match std::fs::read_dir(&dir) {
                Ok(entries) => entries,
                Err(_) => continue,
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let meta = match entry.metadata() {
                    Ok(meta) => meta,
                    Err(_) => continue,
                };
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if meta.is_dir() {
                    out.push((rel, 0));
                    stack.push(path);
                } else {
                    out.push((rel, meta.len()));
                }
            }
        }
        out.sort();
        out
    }

    /// Respuesta enlatada de un servidor HTTP local de prueba: estado, cuerpo y
    /// cabeceras adicionales (p. ej. `Location` para una redirección).
    pub struct FakeResponse {
        pub status: u16,
        pub body: Vec<u8>,
        pub extra_headers: Vec<(String, String)>,
        /// El cuerpo se sirve en tramos de este tamaño, con `chunk_pause` entre
        /// ellos: así una prueba puede alargar el total sin alargar cada lectura.
        pub chunk_size: Option<usize>,
        /// Pausa entre tramos.
        pub chunk_pause: Duration,
        /// Sirve las cabeceras con un `Content-Length` grande y luego calla sin
        /// cerrar: el cliente ve un cuerpo que no llega.
        pub silent_after_headers: bool,
        /// `Content-Length` declarado, cuando no es el del cuerpo.
        pub declared_length: Option<u64>,
    }

    impl FakeResponse {
        /// Respuesta con solo estado y cuerpo, sin cabeceras adicionales.
        pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
            Self {
                status,
                body: body.into(),
                extra_headers: Vec::new(),
                chunk_size: None,
                chunk_pause: Duration::from_millis(1),
                silent_after_headers: false,
                declared_length: None,
            }
        }

        /// Respuesta con estado, cuerpo y cabeceras adicionales.
        pub fn with_headers(
            status: u16,
            body: impl Into<Vec<u8>>,
            extra_headers: Vec<(String, String)>,
        ) -> Self {
            Self {
                extra_headers,
                ..Self::new(status, body)
            }
        }

        /// Redirección 302 hacia `location`, con cuerpo vacío.
        pub fn redirect(location: &str) -> Self {
            Self {
                status: 302,
                body: Vec::new(),
                extra_headers: vec![("Location".to_string(), location.to_string())],
                chunk_size: None,
                chunk_pause: Duration::from_millis(1),
                silent_after_headers: false,
                declared_length: None,
            }
        }

        /// Sirve `body_size` bytes en tramos de `chunk_size` con `pause` entre
        /// ellos, para probar un plazo de silencio que no es un plazo total.
        pub fn in_chunks(chunk_size: usize, pause: Duration, body_size: usize) -> Self {
            Self {
                chunk_size: Some(chunk_size),
                chunk_pause: pause,
                ..Self::new(200, vec![b'x'; body_size])
            }
        }

        /// Sirve las cabeceras con un `Content-Length` de `content_length` bytes
        /// y luego calla sin cerrar: el cliente ve un cuerpo que no llega.
        pub fn silent_after_headers(content_length: u64) -> Self {
            Self {
                silent_after_headers: true,
                declared_length: Some(content_length),
                ..Self::new(200, Vec::new())
            }
        }
    }

    /// Sirve `responses` en orden a conexiones locales, una respuesta por
    /// conexión, y devuelve la URL base más las rutas pedidas en orden.
    ///
    /// Es el mock de red a nivel de cliente con el que se prueba `self update`:
    /// ninguna prueba de resolución o descarga sale a internet. Solo atiende
    /// `GET` sin cuerpo: lee hasta el fin de las cabeceras, anota la ruta de la
    /// primera línea y responde con `Content-Length` y cierre de conexión, que es
    /// lo que un cliente HTTP necesita para no quedarse esperando.
    pub async fn serve_responses(
        responses: Vec<FakeResponse>,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("se puede enlazar el servidor local de la prueba");
        let addr = listener
            .local_addr()
            .expect("el servidor local tiene dirección");
        let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let handle = {
            let seen = std::sync::Arc::clone(&seen);
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                for canned in responses {
                    let Ok((mut conn, _)) = listener.accept().await else {
                        return;
                    };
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
                    let path = String::from_utf8_lossy(&request)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_string();
                    seen.lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(path);
                    let reason = match canned.status {
                        200 => "OK",
                        302 => "Found",
                        404 => "Not Found",
                        500 => "Internal Server Error",
                        _ => "OK",
                    };
                    let declared = canned.declared_length.unwrap_or(canned.body.len() as u64);
                    let mut head = format!("HTTP/1.1 {} {reason}\r\n", canned.status);
                    if !canned
                        .extra_headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("Transfer-Encoding"))
                    {
                        head.push_str(&format!("Content-Length: {declared}\r\n"));
                    }
                    head.push_str("Connection: close\r\n");
                    for (name, value) in &canned.extra_headers {
                        head.push_str(&format!("{name}: {value}\r\n"));
                    }
                    head.push_str("\r\n");
                    {
                        let _ = conn.write_all(head.as_bytes()).await;
                        if canned.silent_after_headers {
                            // Se anuncia el cuerpo y no se envía nada: la prueba
                            // espera el plazo de silencio del cliente.
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            continue;
                        }
                        match canned.chunk_size {
                            Some(size) if size > 0 && !canned.body.is_empty() => {
                                for piece in canned.body.chunks(size) {
                                    if conn.write_all(piece).await.is_err() {
                                        break;
                                    }
                                    tokio::time::sleep(canned.chunk_pause).await;
                                }
                            }
                            _ => {
                                let _ = conn.write_all(&canned.body).await;
                            }
                        }
                        let _ = conn.flush().await;
                    }
                }
            })
        };
        (format!("http://{addr}"), seen, handle)
    }

    /// Como [`serve_responses`], pero parte la respuesta de cada conexión en
    /// segmentos TCP de `segment_size` bytes con `pause` entre ellos: así una
    /// cabecera partida entre segmentos se lee igual que una entera.
    pub async fn serve_responses_segmented(
        responses: Vec<FakeResponse>,
        segment_size: usize,
        pause: Duration,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("se puede enlazar el servidor local de la prueba");
        let addr = listener
            .local_addr()
            .expect("el servidor local tiene dirección");
        let seen: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
        let handle = {
            let seen = std::sync::Arc::clone(&seen);
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                for canned in responses {
                    let Ok((mut conn, _)) = listener.accept().await else {
                        return;
                    };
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
                    let path = String::from_utf8_lossy(&request)
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_string();
                    seen.lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push(path);
                    let reason = match canned.status {
                        200 => "OK",
                        302 => "Found",
                        404 => "Not Found",
                        500 => "Internal Server Error",
                        _ => "OK",
                    };
                    let declared = canned.declared_length.unwrap_or(canned.body.len() as u64);
                    let mut head = format!("HTTP/1.1 {} {reason}\r\n", canned.status);
                    if !canned
                        .extra_headers
                        .iter()
                        .any(|(name, _)| name.eq_ignore_ascii_case("Transfer-Encoding"))
                    {
                        head.push_str(&format!("Content-Length: {declared}\r\n"));
                    }
                    head.push_str("Connection: close\r\n");
                    for (name, value) in &canned.extra_headers {
                        head.push_str(&format!("{name}: {value}\r\n"));
                    }
                    head.push_str("\r\n");
                    let wire: Vec<u8> = head.bytes().chain(canned.body.iter().copied()).collect();
                    for piece in wire.chunks(segment_size.max(1)) {
                        if conn.write_all(piece).await.is_err() {
                            break;
                        }
                        tokio::time::sleep(pause).await;
                    }
                    let _ = conn.flush().await;
                }
            })
        };
        (format!("http://{addr}"), seen, handle)
    }

    /// Puerto efímero que se enlaza y se suelta: garantiza que no hay nada
    /// escuchando, sin depender de que 8765 esté libre en la máquina que ejecuta la
    /// prueba.
    pub fn dead_port() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("se enlaza un puerto");
        let addr = listener.local_addr().expect("dirección local");
        drop(listener);
        addr.to_string()
    }

    /// Identidad de proceso con el instante de arranque y la imagen dados.
    pub fn identity_of(start: &str, image: &str) -> crate::daemon_stop::ProcessIdentity {
        crate::daemon_stop::ProcessIdentity {
            start: start.to_string(),
            image: image.to_string(),
        }
    }

    /// Escribe un pidfile completo del daemon, sin residente registrado salvo su
    /// PID.
    pub fn set_pid_file(
        data_dir: &Path,
        pid: u32,
        addr: &str,
        resident_pid: u32,
        identity: crate::daemon_stop::ProcessIdentity,
    ) -> anyhow::Result<()> {
        avi_process::registry::write_pid_file(
            data_dir,
            &avi_process::registry::PidFile {
                pid,
                addr: Some(addr.to_string()),
                started_at: None,
                resident_pid,
                identity: Some(identity),
                resident_identity: None,
                resident_port: None,
            },
        )
    }

    /// Control que dice que un PID dado vive siempre: sirve para el caso del
    /// pidfile obsoleto, donde la parada no puede concluir.
    pub struct Alive {
        pub pid: u32,
        pub identity: Option<crate::daemon_stop::ProcessIdentity>,
    }

    impl crate::daemon_stop::ProcessControl for Alive {
        fn pid_alive(&self, pid: u32) -> bool {
            pid == self.pid
        }
        fn kill_tree_by_pid(&self, _pid: u32) -> bool {
            false
        }
        fn resident_pid_alive(&self, _pid: u32) -> bool {
            false
        }
        fn kill_tree_resident_by_pid(&self, _pid: u32) -> bool {
            false
        }
        fn identity(&self, pid: u32) -> Option<crate::daemon_stop::ProcessIdentity> {
            if pid == self.pid {
                return self.identity.clone();
            }
            None
        }
    }

    /// Control con procesos vivos e identidades configurables. Matar un PID lo
    /// retira de los vivos y se cuentan los kills, para afirmar a quién se mató.
    pub struct Observed {
        alive: Mutex<Vec<u32>>,
        identities: Vec<(u32, crate::daemon_stop::ProcessIdentity)>,
        pub killed: std::sync::atomic::AtomicU32,
    }

    impl Observed {
        pub fn new(
            alive: &[u32],
            identities: &[(u32, crate::daemon_stop::ProcessIdentity)],
        ) -> Self {
            Self {
                alive: Mutex::new(alive.to_vec()),
                identities: identities.to_vec(),
                killed: std::sync::atomic::AtomicU32::new(0),
            }
        }

        pub fn is_alive(&self, pid: u32) -> bool {
            self.alive.lock().unwrap().contains(&pid)
        }

        fn kill(&self, pid: u32) -> bool {
            self.killed
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.alive.lock().unwrap().retain(|p| *p != pid);
            true
        }
    }

    impl crate::daemon_stop::ProcessControl for Observed {
        fn pid_alive(&self, pid: u32) -> bool {
            self.is_alive(pid)
        }
        fn kill_tree_by_pid(&self, pid: u32) -> bool {
            self.kill(pid)
        }
        fn resident_pid_alive(&self, pid: u32) -> bool {
            self.is_alive(pid)
        }
        fn kill_tree_resident_by_pid(&self, pid: u32) -> bool {
            self.kill(pid)
        }
        fn identity(&self, pid: u32) -> Option<crate::daemon_stop::ProcessIdentity> {
            if !self.is_alive(pid) {
                return None;
            }
            self.identities
                .iter()
                .find(|(p, _)| *p == pid)
                .map(|(_, id)| id.clone())
        }
    }
}
