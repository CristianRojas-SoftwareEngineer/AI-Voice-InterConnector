// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! `self install`: instalar, reparar y rechazar por bundle incompleto.
//!
//! Son los tres modos de la operación, distinguidos por la posición del ejecutable que
//! se invoca, y los once pasos de su flujo en orden. La operación sabe qué debe haber
//! alrededor del binario, registra qué se integró en el `PATH`, deja recibo, repara una
//! instalación existente y distingue ejecutar desde un bundle extraído a mano de
//! ejecutar desde la propia instalación.
//!
//! **El canal del recibo** es `script` cuando el recibo se crea por primera vez, y el
//! del recibo anterior cuando se repara o se reemplaza una instalación, de modo que
//! reparar no reescriba el canal. `cargo xtask install` empaqueta un staging hermano
//! y delega aquí, igual que cualquier otra instalación.
//!
//! **El `PATH` se modifica en Unix**, se anuncia en el
//! resumen y se revierte exactamente al desinstalar; `--no-modify-path` lo
//! desactiva. Lo que se registra en el recibo es lo que se hizo de verdad, no lo que
//! se pensaba hacer: si el directorio del enlace ya estaba en el `PATH`, el recibo
//! dice que no se integró nada y `self uninstall` no toca el perfil.
//!
//! **El control de procesos entra por parámetro**, como en `daemon_stop`: el motor no
//! puede matar un árbol sin arrastrar `avi-daemon` y `avi-tts`. El binario pasa el
//! suyo, que son las funciones que implementan el protocolo.

use crate::channel::Channel;
use crate::daemon_stop::{self, ProcessControl, StopOutcome};
use crate::manifest;
use crate::path_unix;
use crate::receipt::{self, InstallReceipt, PathIntegration, Roots};
use crate::removal::{retire, PathRemover, Retirement};
use crate::transaction;
use crate::{confirm, privileges, quarantine, setup, target, LifecycleError};
use avi_process::{OwnerToken, Scheduling};
use avi_term::progress::PhaseProgress;
use avi_term::stage;
use std::path::{Path, PathBuf};

/// Los dos modos de ejecución por posición del ejecutable. El tercero —
/// ejecutable sin bundle alrededor— no es un modo sino un desenlace de la
/// validación del bundle, y por eso lo produce [`crate::manifest::validate_bundle`]
/// con `bundle_invalid` y no [`Mode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Fuera del directorio de programa: instalación, o reemplazo si ya hay una
    /// versión.
    Install,
    /// Dentro del directorio de programa: reparación. Se reaplican integración de
    /// `PATH`, permisos, cuarentena y recibo **sin copiar archivos**.
    Repair,
}

impl Mode {
    /// Literal del `status` del envelope, que es lo que el contrato de la CLI ve.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Install => "installed",
            Self::Repair => "repaired",
        }
    }
}

/// Entorno de la operación. Todo lo que las rutas del sistema resuelven va aquí como
/// dato y no como llamada a `avi-store`, por dos razones: las pruebas aisladas tienen
/// que funcionar con las raíces reubicadas a temporales, y en Windows las Known Folders
/// ignoran `LOCALAPPDATA`, así que sin parámetros el sandbox no aislaría las rutas
/// reales.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Env {
    /// Ejecutable que se invoca, ya resuelto a ruta real: es lo que decide el modo.
    pub exe: PathBuf,
    pub version: String,
    /// Triple del target, que es lo que la validación del bundle contrasta con el
    /// manifiesto.
    pub target: String,
    /// Directorio de programa.
    pub program_dir: PathBuf,
    /// Directorio del enlace. En Windows es el propio directorio de programa, y la
    /// entrada del `PATH` es esa misma ruta.
    pub bin_dir: PathBuf,
    /// Raíz de datos, donde vive el pidfile del daemon.
    pub data_dir: PathBuf,
    /// Raíz de modelos. Es la que anuncia el resumen; el almacén la resuelve por
    /// `avi-store`, así que en una prueba reubicada tiene que ser
    /// `<AVI_CACHE_DIR>/models` para que ambas coincidan.
    pub models_dir: PathBuf,
    /// Contenedor de caché de la aplicación, del que cuelgan `models` y `tmp`. Es
    /// la raíz de caché que se registra en el recibo.
    pub cache_dir: PathBuf,
    /// Raíz de los scratch por proceso, que es donde vive lo que el barrido
    /// recoge de los procesos muertos.
    pub scratch_root: PathBuf,
    /// `$HOME`, del que cuelgan los perfiles de shell. En Windows existe para que
    /// `Env` tenga la misma forma en los cuatro targets; la parte de perfiles no se
    /// usa allí.
    pub home: PathBuf,
    /// `PATH` de la sesión en la que corre, para decidir si hace falta el bloque.
    pub path_env: String,
    /// Shell de `$SHELL`, que decide qué archivo de arranque recibe el bloque del
    /// `PATH` en Unix.
    pub shell: path_unix::Shell,
    /// `$ZDOTDIR`, si el usuario la define.
    pub zdotdir: Option<PathBuf>,
    /// Subclave de registro donde se integra el `PATH` en Windows. Parámetro para que
    /// la prueba de integración opere sobre una clave propia en vez de la del
    /// usuario. Vacía en Unix, donde no hay registro.
    pub registry_subkey: String,
    /// Valor `Path` de la subclave, leído al construir el entorno, para que el plan
    /// anuncie solo lo que va a cambiar. `None` si la clave o el valor no existen.
    #[cfg(windows)]
    pub registry_path: Option<crate::path_windows::RawPath>,
    /// Estado del enlace del comando, clasificado al construir el entorno contra el
    /// ejecutable del directorio de programa.
    #[cfg(unix)]
    pub link_state: path_unix::Existing,
    /// Dirección a la que se conecta el protocolo de parada cuando no hay pidfile.
    /// Parámetro por lo mismo que en `daemon_stop::stop`.
    pub daemon_addr: String,
    /// Proceso que retiene el aparcado del reemplazo: el `self update` viejo en un
    /// traspaso, que sigue corriendo desde su ejecutable aparcado, o el propio en
    /// una instalación directa. La retirada del aparcado espera a que termine.
    pub parked_holder: OwnerToken,
}

impl Env {
    /// Entorno con las raíces ya resueltas, que es lo que usa el binario.
    ///
    /// `product_version` es la versión del producto que declara el binario
    /// (espejo de `Cargo.toml` raíz): el recibo debe guardar esa y no la del
    /// crate de librería, que es donde se compila este constructor.
    ///
    /// `exe` se guarda **tal cual**, con el prefijo verbatim que la API de Windows
    /// pueda devolver. No hace falta quitarlo aquí: `canonical_path_key` —la fuente
    /// única de la semántica de comparación de rutas— lo hace antes de normalizar, así
    /// que `detect_mode` reconoce el directorio de programa aunque las dos rutas lleguen
    /// en formas distintas. Normalizarlo aquí además duplicaría esa regla y la dejaría
    /// fuera de sitio el día que aparezca otro consumidor.
    pub fn from_current_exe(
        exe: PathBuf,
        product_version: &str,
        parked_holder: OwnerToken,
    ) -> anyhow::Result<Self> {
        let target = target::host_triple();
        target::ensure_supported(target)?;
        let program_dir = crate::install_dir().map_err(path_error)?;
        let bin_dir = crate::bin_dir().map_err(path_error)?;
        let registry_subkey = registry_subkey_default();
        // Un registro ilegible se trata igual que al aplicar: `path_conflict`.
        #[cfg(windows)]
        let registry_path = crate::path_windows::read_path(&registry_subkey)
            .map_err(|e| LifecycleError::path_conflict(format!("integración del PATH: {e}")))?;
        // Se clasifica contra el mismo ejecutable que `run` pasa a `apply_path`.
        #[cfg(unix)]
        let link_state = path_unix::classify_existing(
            &bin_dir.join(crate::APP_NAME),
            &program_dir.join(manifest::target_section(target)?.executable_path()),
        );
        Ok(Self {
            exe,
            version: product_version.to_string(),
            target: target.to_string(),
            program_dir,
            bin_dir,
            data_dir: crate::data_dir().map_err(path_error)?,
            models_dir: crate::models_cache_dir().map_err(path_error)?,
            cache_dir: crate::cache_container().map_err(path_error)?,
            scratch_root: crate::scratch_root().map_err(path_error)?,
            // Sin directorio de usuario no hay sobre qué decidir perfiles ni rutas
            // protegidas. La autoridad única es `avi_shared::paths::home_dir`.
            home: avi_shared::paths::home_dir().map_err(path_error)?,
            path_env: std::env::var("PATH").unwrap_or_default(),
            shell: path_unix::Shell::from_env(std::env::var("SHELL").ok().as_deref()),
            zdotdir: std::env::var_os("ZDOTDIR").map(PathBuf::from),
            registry_subkey,
            #[cfg(windows)]
            registry_path,
            #[cfg(unix)]
            link_state,
            daemon_addr: daemon_stop::default_addr(),
            parked_holder,
        })
    }
}

/// Subclave de registro del `PATH` del usuario, o cadena vacía donde no hay
/// registro.
#[cfg(windows)]
fn registry_subkey_default() -> String {
    crate::path_windows::ENV_SUBKEY.to_string()
}

#[cfg(not(windows))]
fn registry_subkey_default() -> String {
    String::new()
}

/// Error de instalación por una ruta del producto que no se puede resolver.
fn path_error(e: std::io::Error) -> LifecycleError {
    LifecycleError::new("self_install_failed", e.to_string())
}

/// Opciones de `self install`. El parseo se queda en el binario, que es quien ve
/// los argumentos.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    /// `--yes`: omite la confirmación. Instalar es no destructivo, así que sin
    /// terminal procede igual; con terminal, `--yes` la salta.
    pub assume_yes: bool,
    /// `--no-setup`: no provisiona modelos.
    pub no_setup: bool,
    /// `--no-modify-path`: no toca ningún perfil ni el registro.
    pub no_modify_path: bool,
    /// `--force`: resuelve un `path_conflict` del enlace simbólico. No es el
    /// `--force` de `uninstall`.
    pub force: bool,
    /// Lo lanzó el traspaso de `self update`: no declara recorrido ni escribe cierre, y
    /// sus etapas salen sin numerar y anidadas dentro de la etapa del proceso padre.
    pub handover: bool,
}

impl Options {
    /// Opciones de una instalación desatendida, que es lo que el bootstrap invoca.
    pub fn unattended() -> Self {
        Self {
            assume_yes: true,
            ..Self::default()
        }
    }
}

/// Estado de los modelos tras la operación: una de las cuatro líneas del resumen
/// final.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelsState {
    /// `--no-setup`: no se provisionó nada.
    Skipped,
    /// Ya estaba todo provisionado y no se descargó nada.
    AlreadyProvisioned,
    /// Se provisionó lo que faltaba: cuántos modelos, cuántos bytes y en cuánto
    /// tiempo.
    Provisioned {
        count: usize,
        bytes: u64,
        elapsed: std::time::Duration,
    },
    /// Se empezó a provisionar y falló. El programa queda instalado, que es lo que se
    /// llama éxito parcial de `setup_failed`.
    ///
    /// `cause` es el fallo **de la provisión**, con su propio `reason`:
    /// `model_unavailable` si el Hub rechaza el modelo fijado (reintentar no lo
    /// resuelve) y `network_error` si falla el transporte (reintentar con `setup` puede
    /// resolverlo). No es el `reason` de la operación, que es
    /// `setup_failed` y vive en [`Outcome::lifecycle_error`]: uno dice *qué* falló y el
    /// otro *qué dejó de completarse*, y confundirlos perdería el `reason` que la tabla
    /// de reasons reserva a cada caso.
    Failed { cause: LifecycleError },
}

impl ModelsState {
    /// Literal del contrato `--json`: no se usa en el texto, que describe el estado con
    /// [`ModelsState::describe`].
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Skipped => "skipped",
            Self::AlreadyProvisioned => "already_provisioned",
            Self::Provisioned { .. } => "provisioned",
            Self::Failed { .. } => "failed",
        }
    }

    /// Descripción en español para el resumen de texto.
    pub fn describe(&self) -> String {
        match self {
            Self::Skipped => "no se provisionaron (--no-setup)".to_string(),
            Self::AlreadyProvisioned => "ya estaban provisionados".to_string(),
            Self::Provisioned {
                count,
                bytes,
                elapsed,
            } => format!(
                "{} {}, {} en {}",
                if *count == 1 {
                    "se descargó"
                } else {
                    "se descargaron"
                },
                avi_term::fmt::count(*count as u64, "modelo", "modelos"),
                avi_term::fmt::bytes(*bytes),
                avi_term::fmt::duration(*elapsed)
            ),
            Self::Failed { .. } => "falló la provisión".to_string(),
        }
    }
}

/// Desenlace de `self install`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// `installed` o `repaired`.
    pub status: &'static str,
    pub mode: Mode,
    /// Recibo escrito. En reparación es un recibo nuevo con los mismos valores de
    /// versión y canal: reaplicar el recibo es uno de los pasos de la
    /// instalación.
    pub receipt: InstallReceipt,
    /// Textos de los avisos que el propio flujo emitió, en el orden en que salieron.
    pub warnings: Vec<String>,
    /// Resumen previo, el que se mostró **antes** de confirmar. Se
    /// conserva porque es el que anuncia los cambios y con el que el binario compone
    /// el envelope; el final es el estado.
    pub summary_before: Vec<String>,
    /// Estado de la integración del `PATH`, tal como queda en el recibo y como lo
    /// revierte `self uninstall`. Registra el estado, no el diff de esta pasada.
    pub path_integration: PathIntegration,
    /// `true` si esta pasada **reescribió** el `PATH` —el enlace, el bloque de perfil o
    /// el valor del registro—. Es lo que decide si el resumen pide una terminal nueva,
    /// y no coincide con `path_integration.modify_path` cuando la entrada ya estaba.
    pub path_rewritten: bool,
    pub models: ModelsState,
    /// Desenlace de la parada del daemon, que el resumen necesita para indicar cómo
    /// reiniciarlo en el resumen final.
    pub daemon: StopOutcome,
    /// Una instalación ajena detectada, que la detección de instalación previa solo
    /// avisa: coexistir con un Cask no bloquea.
    pub foreign_in_path: Option<PathBuf>,
    /// Archivos que la recuperación no pudo limpiar.
    pub recovery_kept: Vec<PathBuf>,
    /// Cómo quedó el aparcado que el reemplazo transaccional no pudo
    /// borrar por tener algo en uso, tras retirarlo como unidad. `None` en
    /// reparación (sin reemplazo) y cuando nada quedó pendiente.
    pub parked: Option<Retirement>,
}

impl Outcome {
    /// `true` si la integración del `PATH` está en pie, esté o no la haya escrito
    /// esta pasada. Es el estado que el recibo registra.
    pub fn path_integrated(&self) -> bool {
        self.path_integration.modify_path
    }

    /// `true` si esta pasada reescribió el `PATH`, que es lo que hace que el resumen
    /// pida abrir una terminal nueva: el proceso que ejecutó `curl | sh` no puede
    /// cambiar el `PATH` de su shell padre.
    pub fn path_changed(&self) -> bool {
        self.path_rewritten
    }

    /// `true` si el resumen tiene que pedir una terminal nueva.
    pub fn needs_new_terminal(&self) -> bool {
        self.path_changed()
    }

    /// `reason` de contrato y código de salida de la operación cuando el desenlace **no**
    /// es un éxito limpio, y `None` cuando lo es.
    ///
    /// `setup_failed` es **éxito parcial** con código propio —`SetupFailed =
    /// 11` de la tabla cerrada—, no un error: el programa está instalado y lo único que
    /// falta es la provisión. Por eso vive aquí y no como `Err` de [`install`], que
    /// perdería el resumen final y dejaría al usuario sin el estado de su
    /// instalación. Quien cablea decide qué hacer con él: emitir el envelope y salir por
    /// veredicto con el código, que es lo que hace `self install`.
    ///
    /// Es el **único** sitio donde se decide el `reason` de la operación, de modo que
    /// `self update` no tenga que reinventarlo.
    pub fn lifecycle_error(&self) -> Option<LifecycleError> {
        match &self.models {
            ModelsState::Failed { cause } => Some(LifecycleError::setup_failed(
                setup_failed_message(&self.receipt.install_dir, cause),
            )),
            _ => None,
        }
    }

    /// Cancelación: el usuario dijo que no y la tabla de `reason` **no** la lista,
    /// así que es salida 0 y ningún `reason`. El producto ya responde `Cancelado.`, y
    /// por eso esto es un desenlace y no un error.
    ///
    /// No hay recibo ni nada tocado en este punto: todavía no se ha confirmado y el
    /// primer cambio en disco es del reemplazo transaccional.
    fn cancelled(env: &Env, mode: Mode) -> Self {
        Self {
            status: "cancelled",
            mode,
            receipt: InstallReceipt::new(
                &env.version,
                &env.target,
                Channel::Script,
                &env.program_dir,
                Vec::new(),
                PathIntegration::none(),
                Roots {
                    data_dir: env.data_dir.clone(),
                    cache_dir: env.cache_dir.clone(),
                },
            ),
            // El cierre de la cancelación ya lo escribió `install`.
            warnings: Vec::new(),
            summary_before: Vec::new(),
            path_integration: PathIntegration::none(),
            path_rewritten: false,
            models: ModelsState::Skipped,
            daemon: StopOutcome::default(),
            foreign_in_path: None,
            recovery_kept: Vec::new(),
            parked: None,
        }
    }
}

/// Modo de la operación, por posición del ejecutable.
///
/// La comparación es canónica y no de cadenas porque las dos rutas llegan de
/// resoluciones distintas —el ejecutable en ejecución suele venir ya resuelto por el
/// sistema y el directorio de programa por `AVI_INSTALL_DIR`— y una barra final de
/// más daría un modo equivocado sin dar ningún error.
pub fn detect_mode(exe: &Path, program_dir: &Path) -> Mode {
    let directory = exe.parent().unwrap_or(Path::new(""));
    if crate::canonical_path_entry_matches(directory, program_dir) {
        Mode::Repair
    } else {
        Mode::Install
    }
}

/// Compara dos versiones por sus tres números.
///
/// Devuelve `Ordering` y no un booleano porque el plan necesita distinguir los tres
/// casos: instalar una versión menor es una degradación y se confirma como operación
/// destructiva.
///
/// Una componente que no es un número (o una versión vacía) es `usage_error`: no se
/// sustituye por cero, porque eso compararía como iguales dos versiones distintas.
pub fn compare_versions(a: &str, b: &str) -> Result<std::cmp::Ordering, LifecycleError> {
    let numbers = |v: &str| -> Result<Vec<u64>, LifecycleError> {
        v.split(['-', '+'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|p| {
                p.parse().map_err(|_| {
                    LifecycleError::usage_error(format!(
                        "la versión '{v}' tiene la componente '{p}', que no es un número"
                    ))
                })
            })
            .collect()
    };
    let (left, right) = (numbers(a)?, numbers(b)?);
    for i in 0..left.len().max(right.len()) {
        let ord = left
            .get(i)
            .copied()
            .unwrap_or(0)
            .cmp(&right.get(i).copied().unwrap_or(0));
        if ord != std::cmp::Ordering::Equal {
            return Ok(ord);
        }
    }
    Ok(std::cmp::Ordering::Equal)
}

/// Directorio donde vive el bundle alrededor del ejecutable, que es el que se
/// valida contra el manifiesto antes de instalar.
pub fn bundle_dir(exe: &Path) -> PathBuf {
    exe.parent().unwrap_or(Path::new(".")).to_path_buf()
}

/// Etiqueta del staging que `self install` crea junto al programa.
const SELF_INSTALL_STAGING_LABEL: &str = "self-install";

/// Staging propio de esta operación: un directorio hermano del programa cuyo nombre
/// lleva el token de este proceso, de donde parte el reemplazo transaccional.
///
/// Si el bundle ya está en un staging con el token de este proceso se usa tal cual y
/// no se copia ni se borra: lo creó quien lo preparó y a él le toca retirarlo. Si el
/// bundle está en cualquier otro sitio (descargado por el bootstrap en un temporal,
/// extraído en un staging ajeno), se copia a un staging nuevo, que se borra al soltar
/// el valor; un fallo al borrarlo se avisa con la ruta y no cambia el resultado.
///
/// La copia lleva solo los archivos obligatorios (`required`). El staging propio ya
/// preparado no se filtra: quien lo prepara (`self update`) lo deja con el bundle y
/// nada más.
///
/// La copia se escribe en el volumen del programa, así que ese volumen tiene que
/// poder con el bundle completo: se comprueba antes de crear el staging, porque
/// un volumen lleno falla a mitad de la copia y dejaría el rechazo para después
/// de haber escrito. El rechazo es `io_error`, con el volumen y las dos cifras
/// en el mensaje.
struct OwnStaging {
    dir: PathBuf,
    /// `true` si esta operación creó el directorio y por tanto debe borrarlo.
    created: bool,
}

impl OwnStaging {
    fn prepare(program_dir: &Path, bundle: &Path, required: &[String]) -> anyhow::Result<Self> {
        Self::prepare_with_free(program_dir, bundle, required, crate::space::free_bytes)
    }

    /// [`Self::prepare`] con la medición de espacio inyectada, para que una
    /// prueba fuerce el rechazo sin un volumen pequeño real.
    fn prepare_with_free(
        program_dir: &Path,
        bundle: &Path,
        required: &[String],
        free: impl FnOnce(&Path) -> std::io::Result<u64>,
    ) -> anyhow::Result<Self> {
        let owner = avi_process::current_owner_token()?;
        let parent = program_dir.parent().unwrap_or(Path::new("."));
        let bundle_is_own = bundle
            .parent()
            .is_some_and(|p| crate::canonical_path_entry_matches(p, parent))
            && bundle
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(avi_shared::staging_names::install_staging::owner_of)
                .is_some_and(|o| o == owner);
        if bundle_is_own {
            return Ok(Self {
                dir: bundle.to_path_buf(),
                created: false,
            });
        }
        // Antes de crear nada: el volumen del programa tiene que poder con el
        // bundle completo. Se mide el volumen de `parent`, donde se escribe la
        // copia, y no el del bundle de origen, que puede estar en otro.
        let needed = bundle_bytes(bundle, required);
        let shortfall = crate::space::check_space(parent, needed, free).map_err(|e| {
            LifecycleError::io_error(format!(
                "no se pudo comprobar el espacio libre de {}: {e}",
                parent.display()
            ))
        })?;
        if let Some(short) = shortfall {
            return Err(crate::space::insufficient_space_error(
                &short.volume,
                short.needed,
                short.available,
            )
            .into());
        }
        let dir = parent.join(avi_shared::staging_names::install_staging::name(
            SELF_INSTALL_STAGING_LABEL,
            &owner,
        ));
        // `create_dir` falla si ya existe: un staging con este nombre sería de otra
        // operación del mismo proceso y mezclarlo corrompería el bundle.
        std::fs::create_dir_all(parent)?;
        std::fs::create_dir(&dir).map_err(|e| {
            LifecycleError::new(
                "self_install_failed",
                format!("no se pudo crear el staging {}: {e}", dir.display()),
            )
        })?;
        let staged = Self { dir, created: true };
        // Si la copia falla, `staged` se suelta aquí y borra lo copiado a medias.
        copy_bundle(bundle, &staged.dir, required).map_err(|e| {
            LifecycleError::io_error(format!(
                "no se pudo copiar el bundle de {} a {}: {e}",
                bundle.display(),
                staged.dir.display()
            ))
        })?;
        Ok(staged)
    }

    fn dir(&self) -> &Path {
        &self.dir
    }
}

impl Drop for OwnStaging {
    fn drop(&mut self) {
        if !self.created {
            return;
        }
        if let Err(e) = std::fs::remove_dir_all(&self.dir) {
            if e.kind() != std::io::ErrorKind::NotFound {
                avi_term::line::warn(format!(
                    "No se pudo borrar la copia temporal {}: {e}",
                    self.dir.display()
                ));
            }
        }
    }
}

/// Bytes que ocupará la copia del bundle: la suma de los archivos obligatorios.
/// Es la cifra exacta, no una estimación: la copia es un `std::fs::copy` de esa
/// lista y nada más. Un archivo que no se pueda leer suma cero y lo reporta
/// `copy_bundle`, que es quien falla.
fn bundle_bytes(bundle: &Path, required: &[String]) -> u64 {
    required
        .iter()
        .filter_map(|relative| {
            let relative = avi_shared::manifest::relative_path(relative);
            std::fs::metadata(bundle.join(relative))
                .ok()
                .map(|meta| meta.len())
        })
        .fold(0u64, u64::saturating_add)
}

/// Copia a `dest` exactamente los archivos obligatorios del bundle, con su ruta
/// relativa. Lo instalado es lo que lista el manifiesto, y el recibo lo registra así:
/// el directorio de donde sale el bundle puede traer más (una extracción manual dentro
/// de una carpeta con otros archivos), y eso no es del programa.
fn copy_bundle(src: &Path, dest: &Path, required: &[String]) -> std::io::Result<()> {
    for relative in required {
        let relative = avi_shared::manifest::relative_path(relative);
        let to = dest.join(&relative);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(src.join(&relative), &to)?;
    }
    Ok(())
}

/// Ejecuta `self install` completo.
pub async fn install(
    env: &Env,
    options: &Options,
    control: &dyn ProcessControl,
    remover: &dyn PathRemover,
) -> anyhow::Result<Outcome> {
    // Ninguna operación pide elevación: en Unix `sudo` aborta aquí, antes
    // de tocar el disco, y en Windows se avisa por stderr.
    // Textos de los avisos que el propio flujo emite, en el orden en que salen.
    let mut warnings: Vec<String> = Vec::new();
    let report = privileges::ensure_per_user()?;
    if let Some(warning) = report.warning {
        warn_recorded(&mut warnings, warning);
    }

    // ── Recuperación y bloqueo ────────────────────────────────────────
    // La recuperación va con el bloqueo tomado: si no, el barrido podría llevarse por
    // delante el staging que otra operación está usando. El staging propio de esta
    // operación (el bundle ya preparado o la copia que se hace más abajo) no corre
    // peligro: lleva el token de este proceso vivo, y el barrido solo borra stagings
    // de dueño muerto.
    let lock = crate::lock::acquire_exclusive(&env.program_dir)?;
    let bundle = bundle_dir(&env.exe);
    let recovery = crate::recovery::recover(crate::recovery::Roots {
        program_dir: &env.program_dir,
        scratch_root: &env.scratch_root,
        data_dir: &env.data_dir,
        bin_dir: &env.bin_dir,
    })?;

    // ── Modo, por posición del ejecutable ─────────────────────────────────────
    let mode = detect_mode(&env.exe, &env.program_dir);

    // ── Validar el bundle, sin modificar nada antes ───────────────────
    let files = manifest::validate_bundle(&env.target, &bundle)?;
    let executable = manifest::target_section(&env.target)?.executable_path();

    // ── Detectar la instalación previa ────────────────────────────────
    // Un recibo ilegible aborta la instalación: solo la ausencia del fichero equivale
    // a «sin instalación previa».
    let previous = receipt::read_from(&env.program_dir)
        .map_err(|e| LifecycleError::new("self_install_failed", e.to_string()))?;
    let replaces = previous.as_ref().map(|r| r.version.clone());
    // Una instalación ajena solo genera aviso de coexistencia y precedencia: no
    // bloquea; `externally_managed` para Homebrew lo produce el canal.
    let foreign_in_path = previous
        .as_ref()
        .filter(|r| r.install_dir != env.program_dir)
        .map(|r| r.install_dir.clone());
    let degradation = match &previous {
        Some(r) => compare_versions(&env.version, &r.version)? == std::cmp::Ordering::Less,
        None => false,
    };

    // ── Resumen previo y confirmación ─────────────────────────────────
    let pending = pending_models()?;
    let path_plan = plan_path(env, options);
    let previous_summary = compose_summary(env, options, mode, &replaces, &path_plan, &pending);
    // Una degradación se confirma como operación destructiva, aunque
    // instalar no borre nada por sí mismo.
    let kind = if degradation {
        confirm::Kind::Destructive
    } else {
        confirm::Kind::NonDestructive
    };
    let entries: Vec<confirm::PlanEntry> = if degradation {
        vec![confirm::PlanEntry::of(&env.program_dir)]
    } else {
        Vec::new()
    };
    let question = match mode {
        Mode::Install => "¿Instalar el programa?",
        Mode::Repair => "¿Reparar la instalación?",
    };
    // Avisos previos, antes de la pregunta: salen como `Aviso:` porque aún no hay
    // ninguna etapa a la que ligarlos.
    if let Some(root) = &foreign_in_path {
        warn_recorded(
            &mut warnings,
            format!(
                "Hay otra instalación de {} en {}; en el PATH tiene precedencia la primera que \
                 aparezca.",
                crate::APP_NAME,
                root.display()
            ),
        );
    }
    if !recovery.kept.is_empty() {
        warn_recorded(
            &mut warnings,
            format!(
                "No se pudo limpiar {} de una operación anterior; `ai-voice-interconnector \
                 doctor` informa de ello.",
                avi_term::fmt::count(recovery.kept.len() as u64, "recurso", "recursos")
            ),
        );
    }

    // Recorrido de una fase con N fijo. Se mira el daemon antes de declarar. Con
    // Con `handover` el hijo declara igualmente el recorrido, para reservar el ancho
    // de la columna, pero sus etapas salen sin numerar y anidadas dentro de la
    // etapa del proceso padre.
    let daemon_active = daemon_stop::is_active(&env.data_dir, &env.daemon_addr, control).await;
    let mut stages: Vec<&'static stage::Stage> = Vec::new();
    if daemon_active {
        stages.push(&stage::STOPPING);
    }
    if mode == Mode::Install {
        stages.push(if replaces.is_some() {
            &stage::REPLACING
        } else {
            &stage::COPYING
        });
    }
    if !options.no_modify_path {
        stages.push(&stage::PATH_ADD);
    }
    stages.push(&stage::RECEIPT);
    if !options.no_setup {
        stages.extend(std::iter::repeat_n(
            &stage::DOWNLOADING,
            pending.models.len(),
        ));
    }
    let stage_count = stages.len();
    if options.handover {
        avi_term::line::set_nested(true);
    }
    avi_term::report::declare(avi_term::report::Pipeline::new(vec![
        avi_term::report::PhaseSpec {
            id: "install",
            title: "Instalación",
            stages,
        },
    ]));
    if !options.no_setup {
        avi_term::report::declare_items(&stage::DOWNLOADING, &pending.models);
    }

    let decision = confirm(question, &previous_summary, &entries, kind, options)?;
    if decision == confirm::Decision::Cancelled {
        avi_term::line::special_closing(kind.cancelled_closing());
        return Ok(Outcome::cancelled(env, mode));
    }

    // El indicador nace tras la confirmación (lo que la precede es rápido y el
    // prompt no debe intercalar con una línea de progreso) y termina tras la
    // provisión de modelos, cuyas descargas son etapas suyas.
    //
    // El cierre es **explícito** y vive fuera del bloque de trabajo: `close`
    // consume el indicador, así que cerrarlo dentro de un `map_err` lo
    // consumiría en una rama que puede no ejecutarse, y dejaría al resto del
    // flujo sin poder usarlo. El patrón es el del plan: el trabajo que puede
    // fallar en un bloque, y el cierre fuera, sobre el resultado ya obtenido.
    let progress = if stage_count == 1 && !options.handover {
        PhaseProgress::new().single_stage()
    } else {
        PhaseProgress::new()
    };
    let work: anyhow::Result<_> = async {
        // ── Parar el daemon; si no se detiene, nada modificado ─────────
        // La etapa solo existe si había un daemon activo; la parada se hace igual.
        if daemon_active {
            crate::progress::beat_stage();
            progress.phase(&stage::STOPPING);
        }
        let daemon =
            daemon_stop::stop_announcing(&env.data_dir, &env.daemon_addr, control, &|| {
                progress.phase(&stage::DRAINING)
            })
            .await;
        daemon_stop::require_stopped(&daemon)?;
        if daemon_active {
            progress.end_stage();
        }
        if daemon.was_running {
            warn_recorded(
                &mut warnings,
                "El daemon estaba en marcha y se detuvo; vuelve a iniciarlo con \
                 `ai-voice-interconnector daemon start`",
            );
        }

        // ── Reemplazo transaccional ───────────────────────────────────
        // En reparación **no se copia nada**: se reaplican integración, permisos,
        // cuarentena y recibo sobre lo que ya está.
        let mut parked = None;
        let mut parked_warning = None;
        if mode == Mode::Install {
            // Una instalación nueva copia el programa; sobre una existente lo
            // reemplaza.
            crate::progress::beat_stage();
            progress.phase(if replaces.is_some() {
                &stage::REPLACING
            } else {
                &stage::COPYING
            });
            // El reemplazo parte siempre de un staging propio junto al programa, para
            // cumplir sus precondiciones; la copia que se haga se borra al salir de
            // este bloque, haya salido bien o mal.
            let staged = OwnStaging::prepare(&env.program_dir, &bundle, &files)?;
            let outcome = transaction::replace(&env.program_dir, staged.dir())?;
            // El aparcado que algo en uso impidió borrar se retira como unidad:
            // lo retiene `parked_holder`, y cuando termine el limpiador borra la
            // carpeta entera.
            if let Some(dir) = outcome.pending_parked {
                let retirement = retire(&dir, remover, &env.parked_holder);
                parked_warning = parked_message(&dir, retirement);
                parked = Some(retirement);
            }
            progress.note(&match &replaces {
                Some(version) => format!("{} · reemplaza {version}", env.program_dir.display()),
                None => env.program_dir.display().to_string(),
            });
            progress.end_stage();
            // El aviso del aparcado va debajo de su etapa, ya cerrada.
            if let Some(message) = parked_warning {
                warn_recorded(&mut warnings, message);
            }
        }

        // ── Cuarentena, en macOS ──────────────────────────────────────
        // No es un fallo de la instalación: la cuarentena que no se quita degrada el
        // arranque, y el aviso lo informa. Es rápida y no fatal, así que no abre
        // fase propia.
        let quarantine = quarantine::strip(&env.program_dir);
        for (path, reason) in &quarantine.failed {
            warn_recorded(
                &mut warnings,
                format!(
                    "No se pudo limpiar la cuarentena de {}: {reason}",
                    path.display()
                ),
            );
        }

        // ── Integración del PATH ───────────────────────────────────────
        // Con `--no-modify-path` no hay etapa: `apply_path` no toca nada.
        crate::faults::trip(crate::faults::FaultPoint::BeforePathIntegration)?;
        if !options.no_modify_path {
            crate::progress::beat_stage();
            progress.phase(&stage::PATH_ADD);
        }
        let program_exe = env.program_dir.join(&executable);
        let (path_integration, path_rewritten) = apply_path(env, options, &program_exe)?;
        if !options.no_modify_path {
            // Sin nota si la integración ya estaba: no se tocó nada.
            if path_rewritten {
                progress.note(&format!("se añadió {}", env.bin_dir.display()));
            }
            progress.end_stage();
            if path_rewritten {
                warn_recorded(
                    &mut warnings,
                    if cfg!(unix) {
                        format!(
                            "Las terminales que ya estaban abiertas no verán el PATH; en esta, \
                             ejecuta: {}",
                            path_unix::session_line(&env.bin_dir, &env.home)
                        )
                    } else {
                        "Las terminales que ya estaban abiertas no verán el PATH hasta \
                         reiniciarse."
                            .to_string()
                    },
                );
            }
            if fish_line_pending(env) {
                warn_recorded(
                    &mut warnings,
                    format!(
                        "fish no lee el bloque del PATH; ejecuta: {}",
                        path_unix::fish_line(&env.bin_dir, &env.home)
                    ),
                );
            }
        }

        // ── Recibo atómico ─────────────────────────────────────────────
        crate::faults::trip(crate::faults::FaultPoint::BeforeReceipt)?;
        crate::progress::beat_stage();
        progress.phase(&stage::RECEIPT);
        let receipt = InstallReceipt::new(
            &env.version,
            &env.target,
            previous.as_ref().map_or(Channel::Script, |r| r.channel),
            &env.program_dir,
            files,
            path_integration.clone(),
            Roots {
                data_dir: env.data_dir.clone(),
                cache_dir: env.cache_dir.clone(),
            },
        );
        receipt::write_to(&receipt, &env.program_dir)?;
        progress.end_stage();
        Ok((daemon, parked, path_integration, path_rewritten, receipt))
    }
    .await;
    let (daemon, parked, path_integration, path_rewritten, receipt) = match work {
        Ok(done) => done,
        Err(e) => {
            progress.fail();
            return Err(e);
        }
    };

    // ── `setup` en el mismo proceso, salvo `--no-setup` ──────────────
    // El bloqueo exclusivo se retiene hasta aquí: `setup` escribe en la caché de
    // modelos, y ningún comando de uso ni otra operación puede cruzarse con esa
    // escritura. Las
    // descargas son etapas del mismo indicador, que se cierra después.
    let models = if options.no_setup {
        ModelsState::Skipped
    } else {
        provision(&setup::HubProvisioner, &progress).await
    };
    drop(lock);

    // ── Cierre ───────────────────────────────────────────────────────
    // Con la provisión fallida, la etapa de descarga ya quedó `✗` y el cierre lo
    // escribe quien convierte el desenlace en error (`setup_failed`). Con
    // `handover`, el cierre es del proceso padre.
    if matches!(models, ModelsState::Failed { .. }) || options.handover {
        progress.close();
    } else {
        progress.finish(&closing_action(env, mode), &[]);
    }

    Ok(Outcome {
        status: mode.as_str(),
        mode,
        receipt,
        warnings,
        summary_before: previous_summary,
        path_integration,
        path_rewritten,
        models,
        daemon,
        foreign_in_path,
        recovery_kept: recovery.kept,
        parked,
    })
}

/// Aviso de la retirada del aparcado, o `None` si se borró ya. Si el limpiador
/// quedó dependiente del proceso anfitrión, añade que la recuperación de la
/// siguiente operación recoge el resto.
fn parked_message(parked: &Path, retirement: Retirement) -> Option<String> {
    match retirement {
        Retirement::Removed => None,
        Retirement::Scheduled(scheduling) => {
            let base = format!(
                "El programa anterior se borrará al terminar el proceso que lo retiene: {}",
                parked.display()
            );
            Some(match scheduling {
                Scheduling::Detached => base,
                Scheduling::Attached => format!(
                    "{base}. Si el proceso que ejecuta el comando se cierra antes, lo recoge la recuperación de la siguiente operación."
                ),
            })
        }
        Retirement::Kept => Some(format!(
            "No se pudo borrar {}: lo recogerá la recuperación de la siguiente operación",
            parked.display()
        )),
    }
}

/// Aplica la tabla de confirmaciones. `stdin` y `stderr` se toman aquí porque son la
/// única entrada y salida del prompt, y el prompt va a stderr para no contaminar el
/// envelope `--json`.
fn confirm(
    question: &str,
    summary: &[String],
    entries: &[confirm::PlanEntry],
    kind: confirm::Kind,
    options: &Options,
) -> anyhow::Result<confirm::Decision> {
    let stdin = std::io::stdin();
    let mut entry = stdin.lock();
    confirm::ask(
        &confirm::Confirmation {
            kind,
            question,
            summary,
            entries,
            assume_yes: options.assume_yes,
            stdin_is_terminal: std::io::IsTerminal::is_terminal(&stdin),
        },
        &mut entry,
        &mut std::io::stderr(),
    )
}

/// Qué se va a hacer con el `PATH`, para el resumen previo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathPlan {
    /// Archivos de arranque a los que se añade el bloque, en Unix: el del shell
    /// detectado y los de otros shells que ya existen. Vacío si el directorio ya
    /// está en el `PATH` o si el shell es fish, que no recibe el bloque.
    pub blocks: Vec<PathBuf>,
    /// `true` si se va a añadir la entrada del directorio de programa al registro.
    pub registry: bool,
    /// `true` si se va a crear el enlace simbólico.
    pub symlink: bool,
}

impl PathPlan {
    /// `true` si el plan no toca nada: el caso de `--no-modify-path` y el de una
    /// integración que ya está hecha.
    pub fn is_noop(&self) -> bool {
        !self.registry && !self.symlink && self.blocks.is_empty()
    }
}

/// ¿Hay que indicarle al usuario de fish la línea que añade el directorio al
/// `PATH`? Fish no interpreta el bloque POSIX, así que el instalador no lo
/// escribe para él y le muestra `fish_add_path`.
fn fish_line_pending(env: &Env) -> bool {
    cfg!(unix)
        && env.shell == path_unix::Shell::Fish
        && path_unix::needs_block(&env.path_env, &env.bin_dir, &env.home)
}

/// Lista de rutas en prosa: `a`, `a y b`, `a, b y c`.
fn join_paths_es(paths: &[PathBuf]) -> String {
    let names: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} y {last}", rest.join(", ")),
    }
}

/// Calcula el plan de `PATH` sin tocar nada, a partir del estado que `Env` leyó del
/// registro (Windows) o del enlace (Unix): anuncia solo lo que va a cambiar, y es el
/// mismo cálculo que usa [`apply_path`].
pub fn plan_path(env: &Env, options: &Options) -> PathPlan {
    if options.no_modify_path {
        return PathPlan::default();
    }
    let blocks = if cfg!(unix) && path_unix::needs_block(&env.path_env, &env.bin_dir, &env.home) {
        path_unix::profile_targets(&env.home, env.zdotdir.as_deref(), env.shell, |p| p.exists())
    } else {
        Vec::new()
    };
    PathPlan {
        #[cfg(windows)]
        registry: crate::path_windows::plan_integrate(env.registry_path.as_ref(), &env.bin_dir)
            .changed,
        #[cfg(unix)]
        symlink: !matches!(env.link_state, path_unix::Existing::Ours(_)),
        blocks,
        ..PathPlan::default()
    }
}

/// Aplica la integración de `PATH` y devuelve **qué queda registrado en el recibo** y
/// **si el valor se ha reescrito**.
///
/// Son dos datos distintos y no se deben confundir. El recibo registra el **estado**
/// de la integración, no el diff de esta pasada: si registrara solo lo que se cambió,
/// una segunda instalación desde el mismo bundle escribiría un recibo sin entrada de
/// `PATH` y `self uninstall` no podría revertir la que puso la primera, dejando
/// residuo. El `bool` sí es el diff, y es lo que decide si el resumen pide una
/// terminal nueva.
pub fn apply_path(
    env: &Env,
    options: &Options,
    program_exe: &Path,
) -> anyhow::Result<(PathIntegration, bool)> {
    if options.no_modify_path {
        return Ok((PathIntegration::none(), false));
    }
    #[cfg(unix)]
    {
        let link = env.bin_dir.join(crate::APP_NAME);
        let link_was_ours = matches!(env.link_state, path_unix::Existing::Ours(_));
        path_unix::create_symlink(&link, program_exe, options.force)?;
        let plan = plan_path(env, options);
        let change =
            path_unix::write_blocks(&plan.blocks, &env.bin_dir, &env.home).map_err(|failure| {
                // Una instalación abortada no deja el enlace que ella misma creó; el
                // de una instalación previa válida no se toca.
                if !link_was_ours {
                    path_unix::revert_symlink(&link, program_exe);
                }
                let unrestored = if failure.unrestored.is_empty() {
                    String::new()
                } else {
                    format!(
                        "; no se pudo devolver a su estado original: {}",
                        join_paths_es(&failure.unrestored)
                    )
                };
                LifecycleError::io_error(format!(
                    "no se pudo escribir {}: {}{unrestored}",
                    failure.failed.display(),
                    failure.source
                ))
            })?;
        // Se registran todos aunque no hayan cambiado: el bloque está en el perfil, y
        // revertirlo es lo que hace `self uninstall`.
        Ok((PathIntegration::unix(link, plan.blocks), change))
    }
    #[cfg(windows)]
    {
        let _ = program_exe;
        let outcome = crate::path_windows::integrate(&env.registry_subkey, &env.bin_dir)
            .map_err(|e| LifecycleError::path_conflict(format!("integración del PATH: {e}")))?;
        // La entrada se registra siempre que la integración se aplicó: después de la
        // operación está en el `PATH`, y eso es lo que hay que revertir. El
        // `changed` es el diff, y vive aparte.
        Ok((
            PathIntegration::windows(env.bin_dir.clone()),
            outcome.changed,
        ))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (env, program_exe);
        Ok((PathIntegration::none(), false))
    }
}

/// Modelos pendientes de provisionar: solo alimenta el resumen previo a la
/// confirmación.
/// No gobierna la ejecución: la provisión decide con el estado real del almacén.
///
/// El almacén se construye por `avi-store`, que resuelve la raíz de modelos por
/// `AVI_CACHE_DIR`; `Env::models_dir` tiene que coincidir con ella, y en producción
/// ambas salen de `crate::models_cache_dir()`. En una prueba reubicada, las dos
/// salen de la variable, que es justo el mecanismo que declara el aislamiento.
fn pending_models() -> Result<setup::Pending, LifecycleError> {
    let store = avi_store::ModelStore::new().map_err(|e| {
        LifecycleError::new(
            "self_install_failed",
            format!("no se pudo resolver la raíz de modelos: {e}"),
        )
    })?;
    Ok(setup::pending(&store))
}

/// Provisión de modelos: la misma que `setup` (descarga de la selección según el
/// estado real del almacén y poda de lo que la versión ya no fija), sin la
/// confirmación, que ya mostró el resumen previo.
///
/// Un fallo **no** es un `Err`: `setup_failed` es éxito parcial con el
/// programa instalado, así que es un estado del desenlace y
/// no un fallo de la instalación. El `reason` de la operación lo decide
/// [`Outcome::lifecycle_error`]; lo que viaja aquí es el **fallo de la provisión**, con su
/// propio `reason`, que es lo que la tabla de reasons reserva a cada caso:
/// `model_unavailable` si el Hub rechaza el modelo fijado y `network_error` si falla el
/// transporte; reintentar con `setup` solo sirve en el segundo caso.
async fn provision(provisioner: &impl setup::Provisioner, progress: &PhaseProgress) -> ModelsState {
    let store = match avi_store::ModelStore::new() {
        Ok(store) => store,
        Err(e) => {
            return ModelsState::Failed {
                cause: LifecycleError::io_error(format!(
                    "no se pudo resolver la raíz de modelos: {e}"
                )),
            }
        }
    };
    // La instalación solo descarga lo que falta: nunca fuerza la re-descarga.
    match setup::provision(&store, provisioner, progress, false).await {
        Ok(done) => {
            // Lo que no se pueda borrar no invalida lo provisionado: se avisa.
            match setup::prune_obsolete() {
                Ok(pruned) => setup::warn_prune_failures(&pruned),
                Err(e) => {
                    return ModelsState::Failed {
                        cause: LifecycleError::io_error(format!(
                            "no se pudo resolver la raíz de modelos: {e}"
                        )),
                    }
                }
            }
            match done.stats {
                None => ModelsState::AlreadyProvisioned,
                Some(stats) => ModelsState::Provisioned {
                    count: done.downloaded.len(),
                    bytes: stats.bytes,
                    elapsed: stats.elapsed,
                },
            }
        }
        Err(setup::ProvisionError::Download { name, cause }) => ModelsState::Failed {
            cause: setup::map_download_failure(&name, &cause),
        },
        Err(error) => ModelsState::Failed {
            cause: LifecycleError::io_error(error.to_string()),
        },
    }
}

/// Prosa de `setup_failed`: el programa queda instalado, con el consejo que
/// [`setup::retry_advice`] decide según la causa (reintentar con `setup` solo
/// cuando puede resolverlo).
///
/// **Una sola fuente** para el resumen final y para el `reason` del envelope, para que
/// las dos salidas no puedan divergir: es la razón de que el mensaje viva aquí y no en las
/// dos ramas que lo imprimen.
fn setup_failed_message(program_dir: &Path, cause: &LifecycleError) -> String {
    format!(
        "La provisión de modelos no se completó ({}: {}). El programa queda instalado en {} \
         y {}",
        cause.reason,
        cause.message,
        program_dir.display(),
        setup::retry_advice(cause.reason)
    )
}

/// Ruta del ejecutable del comando tal como existe en disco, con la extensión
/// del sistema (`.exe` en Windows), para que sea copiable.
fn command_path(env: &Env) -> PathBuf {
    env.bin_dir.join(format!(
        "{}{}",
        crate::APP_NAME,
        std::env::consts::EXE_SUFFIX
    ))
}

/// Resumen previo a la confirmación.
fn compose_summary(
    env: &Env,
    options: &Options,
    mode: Mode,
    replaces: &Option<String>,
    path_plan: &PathPlan,
    pending: &setup::Pending,
) -> Vec<String> {
    let verb = match mode {
        Mode::Install => "Se instalará",
        Mode::Repair => "Se reparará",
    };
    let mut out = vec![format!(
        "{verb} {} {} ({})",
        crate::APP_NAME,
        env.version,
        env.target
    )];
    out.push(match (mode, replaces) {
        (Mode::Install, Some(v)) => {
            format!(
                "  Programa:  {}   (reemplaza {v})",
                env.program_dir.display()
            )
        }
        (Mode::Install, None) => format!("  Programa:  {}", env.program_dir.display()),
        (Mode::Repair, _) => format!(
            "  Programa:  {}   (reparación: no se copian archivos)",
            env.program_dir.display()
        ),
    });
    out.push(format!("  Comando:   {}", command_path(env).display()));
    out.push(if options.no_modify_path {
        "  PATH:      no se modifica (--no-modify-path); invoca el comando por su ruta \
         completa."
            .to_string()
    } else if path_plan.blocks.is_empty() && fish_line_pending(env) {
        "  PATH:      fish no se modifica; al terminar se indica la línea que debes ejecutar."
            .to_string()
    } else if path_plan.is_noop() {
        "  PATH:      ya está en el PATH de tu usuario; no se modifica.".to_string()
    } else if !path_plan.blocks.is_empty() {
        format!(
            "  PATH:      se añadirá {} en {}",
            env.bin_dir.display(),
            join_paths_es(&path_plan.blocks)
        )
    } else if path_plan.registry {
        format!(
            "  PATH:      se añadirá {} en el PATH del usuario",
            env.bin_dir.display()
        )
    } else {
        format!(
            "  PATH:      se creará el enlace {}",
            env.bin_dir.join(crate::APP_NAME).display()
        )
    });
    out.push(if options.no_setup {
        "  Modelos:   no se provisionan (--no-setup)".to_string()
    } else if pending.is_empty() {
        format!(
            "  Modelos:   ya están provisionados en {}",
            env.models_dir.display()
        )
    } else {
        format!(
            "  Modelos:   se descargarán unos {} en {}",
            avi_term::fmt::bytes(pending.estimated_bytes()),
            env.models_dir.display()
        )
    });
    out
}

/// Acción del cierre de `self install`: `<programa> <versión> instalado` o
/// `<programa> <versión> reparado`. La duración la añade el cierre del indicador.
pub fn closing_action(env: &Env, mode: Mode) -> String {
    format!(
        "{} {} {}",
        crate::APP_NAME,
        env.version,
        match mode {
            Mode::Install => "instalado",
            Mode::Repair => "reparado",
        }
    )
}

/// Emite un aviso `⚠` y guarda su texto en `warnings`, en el orden en que sale.
fn warn_recorded(warnings: &mut Vec<String>, text: impl Into<String>) {
    let text = text.into();
    avi_term::line::warn(&text);
    warnings.push(text);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un bundle fuera de un staging propio se copia a un staging hermano del programa
    /// con el token de este proceso, el original queda intacto y la copia se borra al
    /// soltar el valor.
    #[test]
    fn own_staging_copies_foreign_bundle_and_removes_the_copy() {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("opt").join("programa");
        let bundle = root.path().join("descarga");
        std::fs::create_dir_all(bundle.join("vendor")).unwrap();
        std::fs::write(bundle.join("exe"), "binario").unwrap();
        std::fs::write(bundle.join("vendor").join("lib"), "libreria").unwrap();

        // Junto al bundle hay archivos ajenos a él (el archivo descargado, sus sumas, una
        // carpeta de otro uso): no son del programa y no deben copiarse.
        std::fs::write(bundle.join("paquete.zip"), "zip").unwrap();
        std::fs::write(bundle.join("SHA256SUMS.txt"), "sumas").unwrap();
        std::fs::create_dir_all(bundle.join("otra")).unwrap();
        std::fs::write(bundle.join("otra").join("x"), "x").unwrap();
        let required = vec!["exe".to_string(), "vendor/lib".to_string()];

        let staged = OwnStaging::prepare(&program, &bundle, &required).unwrap();
        let dir = staged.dir().to_path_buf();
        let mut copied: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        copied.sort();
        assert_eq!(copied, ["exe", "vendor"], "solo lo que lista el manifiesto");
        assert_eq!(dir.parent(), program.parent(), "hermano del programa");
        let owner = avi_process::current_owner_token().unwrap();
        assert_eq!(
            avi_shared::staging_names::install_staging::owner_of(
                &dir.file_name().unwrap().to_string_lossy()
            ),
            Some(owner)
        );
        assert_eq!(std::fs::read_to_string(dir.join("exe")).unwrap(), "binario");
        assert_eq!(
            std::fs::read_to_string(dir.join("vendor").join("lib")).unwrap(),
            "libreria"
        );
        assert!(bundle.join("exe").is_file(), "el original no se toca");

        drop(staged);
        assert!(!dir.exists(), "la copia desaparece al soltarla");
        assert!(bundle.join("exe").is_file());
    }

    /// El resumen previo no anuncia una descarga que `--no-setup` desactiva.
    #[test]
    fn summary_does_not_announce_download_with_no_setup() {
        let env = test_env();
        let pending = setup::Pending {
            models: setup::selection().into_iter().map(String::from).collect(),
        };
        let options = Options {
            no_setup: true,
            ..Options::unattended()
        };
        let summary = compose_summary(
            &env,
            &options,
            Mode::Install,
            &None,
            &PathPlan::default(),
            &pending,
        );
        assert!(
            summary.contains(&"  Modelos:   no se provisionan (--no-setup)".to_string()),
            "{summary:?}"
        );
        assert!(
            !summary.iter().any(|l| l.contains("se descargarán")),
            "{summary:?}"
        );
    }

    /// Un bundle que ya está en un staging con el token de este proceso se usa tal
    /// cual: no se copia a otro directorio ni se borra al soltar el valor.
    #[test]
    fn own_staging_does_not_recopy_a_bundle_already_in_it() {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("opt").join("programa");
        let owner = avi_process::current_owner_token().unwrap();
        let bundle =
            root.path()
                .join("opt")
                .join(avi_shared::staging_names::install_staging::name(
                    "descarga", &owner,
                ));
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("exe"), "binario").unwrap();

        let staged = OwnStaging::prepare(&program, &bundle, &["exe".to_string()]).unwrap();
        assert_eq!(staged.dir(), bundle);
        let siblings = std::fs::read_dir(root.path().join("opt")).unwrap().count();
        assert_eq!(siblings, 1, "no apareció ningún staging nuevo");

        drop(staged);
        assert!(
            bundle.join("exe").is_file(),
            "el dueño del staging lo retira"
        );
    }

    /// Un volumen sin espacio para el bundle rechaza la preparación antes de
    /// crear el staging, con `io_error` y las cifras en el mensaje:
    /// no queda nada copiado a medias.
    #[test]
    fn own_staging_rejects_a_bundle_that_does_not_fit() {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("opt").join("programa");
        let bundle = root.path().join("descarga");
        // El directorio de programa no existe todavía; su padre sí, y es el
        // volumen que se mide.
        std::fs::create_dir_all(root.path().join("opt")).unwrap();
        std::fs::create_dir_all(&bundle).unwrap();
        std::fs::write(bundle.join("exe"), "binario").unwrap();

        let error =
            match OwnStaging::prepare_with_free(&program, &bundle, &["exe".to_string()], |_| Ok(0))
            {
                Ok(_) => panic!("un volumen sin espacio no puede aceptar el bundle"),
                Err(error) => error.to_string(),
            };
        assert!(error.contains("[io_error]"), "{error}");
        assert!(error.contains("opt"), "{error}");
        assert!(error.contains("libera espacio"), "{error}");
        assert_eq!(
            std::fs::read_dir(root.path().join("opt")).unwrap().count(),
            0,
            "no se creó el staging"
        );
    }

    /// Con un almacén vacío, la provisión de install descarga los dos modelos de
    #[test]
    fn install_provision_downloads_translation_from_empty_store() {
        let _registry = avi_term::report::test_guard();
        let (_guard, root) = setup::tests::cache_relocated("install-provision-empty");
        std::env::set_var("AVI_DATA_DIR", root.join("data"));
        let plan = setup::pending(&avi_store::ModelStore::new().unwrap());
        for pair in ["opus-mt-tc-big-es-en", "opus-mt-tc-big-en-es"] {
            assert!(plan.models.contains(&pair.to_string()));
        }
        let models = setup::tests::test_runtime().block_on(provision(
            &setup::tests::FakeProvisioner,
            &PhaseProgress::new(),
        ));
        assert!(
            matches!(models, ModelsState::Provisioned { .. }),
            "{models:?}"
        );
        for pair in ["opus-mt-tc-big-es-en", "opus-mt-tc-big-en-es"] {
            assert!(
                avi_store::ModelStore::new().unwrap().is_provisioned(pair),
                "{pair}"
            );
        }
        std::fs::remove_dir_all(&root).ok();
    }

    /// Instalar o actualizar retira los modelos que la versión ya no fija: la
    /// revisión anterior de un repositorio y el repositorio entero que dejó de
    /// usarse.
    #[test]
    fn install_provision_removes_models_of_the_previous_version() {
        let _registry = avi_term::report::test_guard();
        let (_guard, root) = setup::tests::cache_relocated("install-provision-prune");
        std::env::set_var("AVI_DATA_DIR", root.join("data"));
        let models_dir = crate::models_cache_dir().unwrap();
        let pinned = avi_shared::paths::MODEL_REVISIONS[0]
            .repo
            .replace('/', "--");
        let old_revision = models_dir
            .join(format!("models--{pinned}"))
            .join("snapshots/obsolete-0000");
        let old_repo = models_dir.join("models--Retired--model");
        for dir in [&old_revision, &old_repo] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("weights.bin"), "versión anterior").unwrap();
        }
        let models = setup::tests::test_runtime().block_on(provision(
            &setup::tests::FakeProvisioner,
            &PhaseProgress::new(),
        ));
        assert!(
            matches!(models, ModelsState::Provisioned { .. }),
            "{models:?}"
        );
        assert!(!old_revision.exists(), "la revisión anterior sigue ahí");
        assert!(!old_repo.exists(), "el repositorio retirado sigue ahí");
        std::fs::remove_dir_all(&root).ok();
    }

    /// El modo depende **solo** de la posición del ejecutable, y la comparación es
    /// canónica: una barra final de más no puede dar un modo equivocado sin dar ningún
    /// error.
    #[test]
    fn mode_depends_only_on_the_executable_position() {
        let program = Path::new("/home/ana/.local/opt/ai-voice-interconnector");
        let inner = program.join("ai-voice-interconnector");
        assert_eq!(detect_mode(&inner, program), Mode::Repair);
        assert_eq!(
            detect_mode(
                &inner,
                Path::new("/home/ana/.local/opt/ai-voice-interconnector/")
            ),
            Mode::Repair,
            "una barra final de más no cambia el modo"
        );
        assert_eq!(
            detect_mode(
                &inner,
                Path::new("/home/ana/.local/opt/ai-voice-interconnector/./")
            ),
            Mode::Install,
            "un `./` final **sí** cambia el resultado, y es una limitación declarada: \
             `avi_store::canonical_path_key` normaliza por cadenas —separadores, \
             mayúsculas, `trim`— y no por componentes de `Path`, así que no resuelve \
             `.` ni `..`. No lo resuelve nadie: la ruta del ejecutable la da el \
             sistema, ya normalizada, y la del directorio de programa viene de una \
             variable de reubicación. Cambiarlo sería tocar `avi-store`."
        );
        // El prefijo verbatim de Windows lo quita `canonical_path_key`, que es la
        // fuente única de la semántica de comparación de rutas.
        //
        // La rama va con `#[cfg(windows)]` y no con `cfg!(windows)`: en Unix el prefijo
        // no existe, `canonical_path_key` no lo quita, y la aserción sería falsa por
        // construcción en lugar de estar ausente.
        #[cfg(windows)]
        {
            assert_eq!(
                detect_mode(
                    Path::new(
                        r"\\?\C:\home\ana\.local\opt\ai-voice-interconnector\ai-voice-interconnector"
                    ),
                    Path::new(r"C:\home\ana\.local\opt\ai-voice-interconnector")
                ),
                Mode::Repair,
                "con el prefijo solo en el ejecutable, que es como llega de la API de \
                 Windows, el modo sigue siendo reparación"
            );
            assert_eq!(
                detect_mode(
                    Path::new(
                        r"\\?\C:\home\ana\.local\opt\ai-voice-interconnector\ai-voice-interconnector"
                    ),
                    Path::new(r"\\?\C:\home\ana\.local\opt\ai-voice-interconnector")
                ),
                Mode::Repair,
                "y también cuando las dos rutas lo llevan"
            );
        }
        assert_eq!(
            detect_mode(Path::new("/opt/staging/ai-voice-interconnector"), program),
            Mode::Install,
            "un staging hermano es instalación"
        );
        assert_eq!(
            detect_mode(
                Path::new("/repo/target/release/ai-voice-interconnector"),
                program
            ),
            Mode::Install,
            "`target/release` no es el directorio de programa"
        );
        assert_eq!(Mode::Install.as_str(), "installed");
        assert_eq!(Mode::Repair.as_str(), "repaired");
        assert_eq!(
            bundle_dir(&inner),
            program,
            "el bundle es el directorio del exe"
        );
    }

    /// El texto describe cada estado en español y nunca imprime el literal del contrato.
    #[test]
    fn models_describe_in_spanish_and_never_the_contract_literal() {
        let cause = LifecycleError::network_error("sin red");
        let cases = [
            (ModelsState::Skipped, "no se provisionaron (--no-setup)"),
            (ModelsState::AlreadyProvisioned, "ya estaban provisionados"),
            (
                ModelsState::Provisioned {
                    count: 6,
                    bytes: 3_694_195_790,
                    elapsed: std::time::Duration::from_secs(119),
                },
                "se descargaron 6 modelos, 3,7 GB en 1 min 59 s",
            ),
            (
                ModelsState::Provisioned {
                    count: 1,
                    bytes: 1_000_000_000,
                    elapsed: std::time::Duration::from_secs(10),
                },
                "se descargó 1 modelo, 1,0 GB en 10,0 s",
            ),
            (ModelsState::Failed { cause }, "falló la provisión"),
        ];
        for (state, text) in cases {
            assert_eq!(state.describe(), text);
            assert!(
                !state.describe().contains(state.as_str()),
                "la descripción de {state:?} contiene su literal de contrato"
            );
        }
    }

    /// El mensaje del éxito parcial solo recomienda reintentar cuando puede servir.
    #[test]
    fn setup_failed_message_advises_by_cause() {
        let program = Path::new("programa");
        let rejected = setup_failed_message(
            program,
            &LifecycleError::model_unavailable("modelo: 404".to_string()),
        );
        assert!(!rejected.contains("puedes reintentarlo"), "{rejected}");
        assert!(rejected.contains("reintentar no lo resuelve"), "{rejected}");
        let transport = setup_failed_message(
            program,
            &LifecycleError::network_error("modelo: sin red".to_string()),
        );
        assert!(
            transport.ends_with("y puedes reintentarlo con `ai-voice-interconnector setup`"),
            "{transport}"
        );
    }

    /// La degradación se distingue de la actualización y de la misma versión, que es
    /// lo que la confirmación necesita para decidir su clase.
    #[test]
    fn version_ordering_separates_downgrade() {
        use std::cmp::Ordering;
        let cmp = |a: &str, b: &str| compare_versions(a, b).expect("versiones numéricas");
        assert_eq!(cmp("0.24.0", "0.23.1"), Ordering::Greater);
        assert_eq!(cmp("0.23.1", "0.24.0"), Ordering::Less, "degradación");
        assert_eq!(cmp("0.24.0", "0.24.0"), Ordering::Equal);
        assert_eq!(
            cmp("0.24.0", "0.24.0-rc.1"),
            Ordering::Equal,
            "el sufijo de precompilado no cuenta"
        );
        assert_eq!(cmp("1.0.0", "0.99.99"), Ordering::Greater);
        assert_eq!(
            cmp("0.24", "0.24.0"),
            Ordering::Equal,
            "un componente falta es 0"
        );
        assert_eq!(cmp("0.24.1", "0.24"), Ordering::Greater);
    }

    /// Una componente que no es un número, o una versión vacía, es `usage_error` y
    /// no se compara como cero.
    #[test]
    fn version_comparison_rejects_non_numeric_components() {
        for (a, b) in [("0.x.0", "0.0.0"), ("0.0.0", "0.24.beta"), ("", "0.0.0")] {
            let error = compare_versions(a, b).expect_err("componente no numérica");
            assert_eq!(error.reason, "usage_error", "{a} contra {b}");
        }
    }

    /// `--no-modify-path` no toca nada en ninguna plataforma, y sin él el plan nombra
    /// el archivo de arranque que se va a tocar: es la línea que el resumen anuncia.
    #[test]
    fn path_plan_respects_no_modify_path() {
        let env = test_env();
        let locked = Options {
            no_modify_path: true,
            ..Options::default()
        };
        assert!(
            plan_path(&env, &locked).is_noop(),
            "`--no-modify-path` no toca nada en ninguna plataforma"
        );
        let (integration, changed) = apply_path(&env, &locked, Path::new("/x")).unwrap();
        assert_eq!(integration, PathIntegration::none());
        assert!(
            !integration.modify_path,
            "y el recibo dice que no se integró nada"
        );
        assert!(!changed, "ni se reescribió nada");
    }

    /// El constructor del binario estampa la versión del producto recibida, no la
    /// del crate de librería: con una versión ficticia se distingue el origen.
    #[test]
    fn from_current_exe_stamps_product_version() {
        let env = Env::from_current_exe(
            PathBuf::from("/opt/staging/exe"),
            "9.9.9",
            avi_process::current_owner_token().unwrap(),
        )
        .expect("el entorno se construye");
        assert_eq!(env.version, "9.9.9");
        assert_ne!(env.version, env!("CARGO_PKG_VERSION"));
    }

    /// El resumen previo anuncia la descarga con el tamaño de la tabla de pines en
    /// escala decimal: los seis modelos de la selección suman 3 683 631 199 bytes, que
    /// son 3,7 GB. La línea del comando
    /// lleva la extensión del sistema, que es la ruta que existe en disco.
    #[test]
    fn summary_announces_the_pinned_download_size() {
        let env = test_env();
        let pending = setup::Pending {
            models: setup::selection().into_iter().map(String::from).collect(),
        };
        let summary = compose_summary(
            &env,
            &Options::unattended(),
            Mode::Install,
            &None,
            &PathPlan::default(),
            &pending,
        );
        assert!(
            summary.contains(&format!(
                "  Modelos:   se descargarán unos 3,7 GB en {}",
                env.models_dir.display()
            )),
            "{summary:?}"
        );
        let command = format!("{}{}", crate::APP_NAME, std::env::consts::EXE_SUFFIX);
        assert!(
            summary
                .iter()
                .any(|l| l.starts_with("  Comando:   ") && l.ends_with(&command)),
            "{summary:?}"
        );
    }

    /// `Env` de pruebas. Las rutas son de Unix a propósito: solo se usan en cálculos
    /// que no tocan el disco, y los valores absolutos no tienen que existir para que
    /// la comparación canónica funcione.
    pub(crate) fn test_env() -> Env {
        Env {
            exe: PathBuf::from("/opt/staging/ai-voice-interconnector"),
            version: "0.24.0".to_string(),
            target: "x86_64-unknown-linux-gnu".to_string(),
            program_dir: PathBuf::from("/home/ana/.local/opt/ai-voice-interconnector"),
            bin_dir: PathBuf::from("/home/ana/.local/bin"),
            data_dir: PathBuf::from("/home/ana/.local/share/ai-voice-interconnector"),
            models_dir: PathBuf::from("/home/ana/.cache/ai-voice-interconnector/models"),
            cache_dir: PathBuf::from("/home/ana/.cache/ai-voice-interconnector"),
            scratch_root: PathBuf::from("/home/ana/.cache/ai-voice-interconnector/tmp"),
            home: PathBuf::from("/home/ana"),
            path_env: "/usr/bin:/bin".to_string(),
            shell: path_unix::Shell::Bash,
            zdotdir: None,
            registry_subkey: String::new(),
            #[cfg(windows)]
            registry_path: None,
            #[cfg(unix)]
            link_state: path_unix::Existing::Absent,
            daemon_addr: "127.0.0.1:1".to_string(),
            parked_holder: avi_process::current_owner_token().unwrap(),
        }
    }

    /// Resumen previo de `Env` con las opciones por defecto y sin nada pendiente de
    /// descargar.
    fn summary_of(env: &Env) -> Vec<String> {
        compose_summary(
            env,
            &Options::default(),
            Mode::Install,
            &None,
            &plan_path(env, &Options::default()),
            &setup::Pending { models: Vec::new() },
        )
    }

    /// Con la integración pendiente el plan la anuncia y no es un no-op.
    #[test]
    fn path_plan_announces_the_pending_integration() {
        let env = test_env();
        let plan = plan_path(&env, &Options::default());
        assert!(!plan.is_noop(), "{plan:?}");
        let summary = summary_of(&env);
        assert!(
            summary.iter().any(|l| l.contains("PATH:      se ")),
            "{summary:?}"
        );
    }

    /// El resumen nombra todos los archivos de arranque del plan, no solo el primero.
    #[test]
    fn summary_names_every_startup_file() {
        let env = test_env();
        let blocks = vec![
            PathBuf::from("/home/ana/.bash_profile"),
            PathBuf::from("/home/ana/.bashrc"),
            PathBuf::from("/home/ana/.zshrc"),
        ];
        let summary = compose_summary(
            &env,
            &Options::default(),
            Mode::Install,
            &None,
            &PathPlan {
                blocks,
                ..PathPlan::default()
            },
            &setup::Pending { models: Vec::new() },
        );
        let line = summary
            .iter()
            .find(|l| l.contains("PATH:"))
            .expect("hay línea de PATH");
        assert!(
            line.ends_with("en /home/ana/.bash_profile, /home/ana/.bashrc y /home/ana/.zshrc"),
            "{line}"
        );
    }

    /// La lista en prosa usa coma entre los primeros y «y» antes del último.
    #[test]
    fn paths_are_joined_in_prose() {
        let p = |s: &str| PathBuf::from(s);
        assert_eq!(join_paths_es(&[p("/a")]), "/a");
        assert_eq!(join_paths_es(&[p("/a"), p("/b")]), "/a y /b");
        assert_eq!(join_paths_es(&[p("/a"), p("/b"), p("/c")]), "/a, /b y /c");
    }

    /// Fish no recibe el bloque: el plan queda sin archivos y se pide la línea manual.
    #[cfg(unix)]
    #[test]
    fn fish_gets_a_manual_line_instead_of_a_block() {
        let mut env = test_env();
        env.shell = path_unix::Shell::Fish;
        let plan = plan_path(&env, &Options::default());
        assert!(plan.blocks.is_empty(), "{plan:?}");
        assert!(fish_line_pending(&env));
        assert!(
            summary_of(&env)
                .iter()
                .any(|l| l.contains("fish no se modifica")),
            "{:?}",
            summary_of(&env)
        );
    }

    /// Con la integración ya hecha el plan es un no-op y el resumen lo dice.
    #[test]
    fn path_plan_is_noop_when_already_integrated() {
        let mut env = test_env();
        #[cfg(windows)]
        {
            env.registry_path = Some(crate::path_windows::RawPath {
                value: format!(r"C:\Windows;{}", env.bin_dir.display()),
                kind: windows_sys::Win32::System::Registry::REG_EXPAND_SZ,
            });
        }
        #[cfg(unix)]
        {
            env.link_state = path_unix::Existing::Ours(env.program_dir.join("avi"));
            env.path_env = format!("/usr/bin:{}", env.bin_dir.display());
        }
        let plan = plan_path(&env, &Options::default());
        assert!(plan.is_noop(), "{plan:?}");
        let expected = "  PATH:      ya está en el PATH de tu usuario; no se modifica.".to_string();
        let summary = summary_of(&env);
        assert!(summary.contains(&expected), "{summary:?}");
    }
}
