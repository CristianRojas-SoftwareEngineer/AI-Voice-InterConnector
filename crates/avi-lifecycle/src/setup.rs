// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! `setup` en el motor: provisión de modelos, que `self install` y `self update`
//! ejecutan también tras escribir el recibo.
//!
//! Reúne la selección de modelos, la idempotencia por presencia del snapshot y
//! la re-descarga de `--force-update`.
//!
//! **La selección es siempre la tabla de pines completa**: todos los modelos,
//! incluido el Base de clonado, forman parte de la instalación. No hay modelos
//! opcionales, así que no existe una selección persistida que recordar.
//!
//! **Lo que `self update` necesita, y dónde.** La **poda de revisiones
//! obsoletas** vive en este módulo: la necesita una actualización.
//!
//! **Dónde queda `HF_XET_CACHE`.** Toda la provisión pasa por
//! `ModelStore::new()`, que ya la fija al subdirectorio `xet` de la raíz de modelos
//! exclusiva antes de construir el cliente (`avi-store`). No
//! hay nada que hacer aquí para cumplirlo, y no se toca: si se fijara también desde
//! el motor, habría dos sitios decidiendo lo mismo.
//!
//! **`--force-update` repara sin borrar antes.** Vuelve a descargar cada modelo de
//! la selección sobre la copia existente: cada fichero se escribe aparte y solo
//! sustituye al anterior al terminar, así que un corte de red o de disco deja los
//! modelos previos utilizables. Como reescribe la caché que el daemon y los
//! comandos de uso leen, es una operación de ciclo de vida: toma el bloqueo
//! exclusivo y detiene el daemon antes de descargar, igual que `cleanup`.

use crate::progress::{
    bytes_per_second, download_detail, ModelTransfer, ProvisionStats, SpeedWindow,
    DOWNLOAD_SPEED_WINDOW,
};
use crate::LifecycleError;
use avi_store::TransferObserver;
use avi_term::download::{DownloadModel, DownloadSample};
use avi_term::progress::PhaseProgress;
use avi_term::report::{PhaseSpec, Pipeline};
use avi_term::stage;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Cada cuánto se refresca la línea viva de una descarga mientras espera.
const LIVE_REFRESH: Duration = Duration::from_millis(250);

/// Opciones de `setup` que el motor necesita conocer. El resto de la superficie
/// (`--json`) se queda en el binario, que es quien parsea la CLI.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// `--force-update`: vuelve a descargar todos los modelos de la selección
    /// sobre la copia existente, con el daemon detenido. Sustituye los modelos en
    /// disco y por eso pide una confirmación destructiva.
    pub force_update: bool,
    /// `--yes`: omite la confirmación destructiva de `--force-update` y la del
    /// tamaño pendiente.
    pub assume_yes: bool,
}

/// Plan de lo que falta provisionar. Alimenta el resumen previo y la
/// confirmación de tamaño; la ejecución no se decide con él, porque [`provision`]
/// mira el estado real del almacén tras cada descarga.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pending {
    /// Repos de los que hay que descargar, con el nombre corto que usa el producto.
    pub models: Vec<String>,
}

impl Pending {
    /// `true` si no hay nada que hacer, que es la condición de idempotencia
    /// y la que hace que `setup` no descargue nada cuando todo está provisionado.
    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    /// Tamaño estimado de la descarga pendiente, en bytes: la suma de
    /// `approx_bytes` de los modelos pendientes, medida en la revisión fijada de
    /// cada uno. Es una estimación declarada, no una cifra contable.
    pub fn estimated_bytes(&self) -> u64 {
        self.models
            .iter()
            .filter_map(|name| {
                avi_shared::paths::MODEL_REVISIONS
                    .iter()
                    .find(|pin| pin.name == name)
            })
            .map(|pin| pin.approx_bytes)
            .sum()
    }
}

/// Repos de la selección: todos los pines de la tabla, sin excepción. Es la lista
/// que comparten `setup`, la provisión de `self install` y `doctor`.
pub fn selection() -> Vec<&'static str> {
    avi_shared::paths::MODEL_REVISIONS
        .iter()
        .map(|pin| pin.name)
        .collect()
}

/// Calcula lo pendiente contra un almacén ya construido. El almacén se pasa
/// inyectado para que la función sea comprobable con un directorio de pruebas y no
/// necesite red.
pub fn pending(store: &avi_store::ModelStore) -> Pending {
    let mut out = Pending::default();
    for name in selection() {
        if !store.is_provisioned(name) {
            out.models.push(name.to_string());
        }
    }
    out
}

/// Qué podó la poda de revisiones obsoletas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PruneOutcome {
    /// Revisiones obsoletas borradas, como `nombre/snapshots/<hash>`, y
    /// contenidos que ya no usa ninguna, como `nombre/blobs/<hash>`.
    pub removed: Vec<String>,
    /// Lo que no se pudo borrar, con su motivo.
    pub failures: Vec<(String, String)>,
}

impl PruneOutcome {
    /// `true` si no hubo ningún fallo. Una poda con fallos no es un error de
    /// la operación —lo provisionado queda igual— pero sí se informa.
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty()
    }
}

/// Poda tras éxito: elimina las revisiones de los repos
/// propios que están fuera del pin vigente de `MODEL_REVISIONS` y el contenido
/// que dejan sin uso.
///
/// Con la carpeta de modelos **exclusiva**, que es de la aplicación y solo contiene
/// modelos fijados, retira además todo repo `models--*` que `MODEL_REVISIONS` ya no
/// fija, con su carpeta en `.locks`: un modelo que una versión deja de fijar se retira
/// en el siguiente `setup` (que también encadenan `self install` y `self update`). En
/// una caché compartida solo se tocan los snapshots de los repos fijados, que son
/// atribuibles a la aplicación; nunca `xet`, `.locks` ni repos de otras herramientas.
/// Idempotente: una segunda pasada no encuentra nada que borrar.
///
/// La poda no pregunta por su cuenta: corre tras un éxito ya confirmado.
///
/// Falla si la raíz de modelos no se puede resolver.
pub fn prune_obsolete() -> std::io::Result<PruneOutcome> {
    let root = crate::models_cache_dir()?;
    Ok(prune_obsolete_at(
        &root,
        !crate::cleanup::is_shared_models_root(&root),
    ))
}

/// Núcleo comprobable de [`prune_obsolete`], con la raíz de modelos y su carácter
/// exclusivo como datos.
pub fn prune_obsolete_at(models_root: &Path, exclusive: bool) -> PruneOutcome {
    let mut outcome = PruneOutcome::default();
    if exclusive {
        prune_unpinned_repos(models_root, &mut outcome);
    }
    for pin in avi_shared::paths::MODEL_REVISIONS {
        let repo_dir = models_root.join(format!("models--{}", pin.repo.replace('/', "--")));
        let snapshots = repo_dir.join("snapshots");
        let live = live_snapshot_name(&snapshots, pin.revision);
        let entries = match std::fs::read_dir(&snapshots) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let child = entry.file_name().to_string_lossy().to_string();
            if live.as_deref() == Some(child.as_str()) {
                continue;
            }
            let label = format!("{}/snapshots/{child}", pin.name);
            match std::fs::remove_dir_all(&path) {
                Ok(()) => outcome.removed.push(label),
                Err(e) => outcome.failures.push((label, e.to_string())),
            }
        }
        prune_unused_blobs(&repo_dir, pin.name, &mut outcome);
    }
    outcome.removed.sort();
    outcome
}

/// Borra de `blobs/` el contenido que no usa ninguna revisión presente.
///
/// Un fichero de una revisión es un enlace a su blob o, donde el sistema no deja
/// enlazar, una copia. Un blob del tamaño de una copia se conserva: puede ser el
/// suyo, y sin él la revisión no pasaría la comprobación de integridad. Las
/// descargas a medias (`*.incomplete`) no se tocan.
fn prune_unused_blobs(repo_dir: &Path, name: &str, outcome: &mut PruneOutcome) {
    let files = files_under(&repo_dir.join("snapshots"));
    let blobs = files_under(&repo_dir.join("blobs"));
    let linked = |file: &Path, blob: &Path| same_file::is_same_file(file, blob).unwrap_or(false);
    let size = |path: &Path| std::fs::metadata(path).map(|m| m.len()).ok();
    let copies: Vec<_> = files
        .iter()
        .filter(|file| !blobs.iter().any(|blob| linked(file, blob)))
        .map(|file| size(file))
        .collect();
    for blob in &blobs {
        if blob.extension().is_some()
            || files.iter().any(|file| linked(file, blob))
            || copies.contains(&size(blob))
        {
            continue;
        }
        let hash = blob.file_name().unwrap_or_default().to_string_lossy();
        let label = format!("{name}/blobs/{hash}");
        match std::fs::remove_file(blob) {
            Ok(()) => outcome.removed.push(label),
            Err(e) => outcome.failures.push((label, e.to_string())),
        }
    }
}

/// Ficheros bajo `dir`, a cualquier profundidad; ninguno si no existe.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files
}

/// Retira de la carpeta exclusiva cada repo `models--*` que `MODEL_REVISIONS` no fija,
/// con su carpeta de `.locks`. Deja `xet`, el resto de `.locks` y toda entrada que no
/// empiece por `models--`.
fn prune_unpinned_repos(models_root: &Path, outcome: &mut PruneOutcome) {
    let pinned: Vec<String> = avi_shared::paths::MODEL_REVISIONS
        .iter()
        .map(|pin| format!("models--{}", pin.repo.replace('/', "--")))
        .collect();
    let Ok(entries) = std::fs::read_dir(models_root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("models--") || pinned.contains(&name) || !entry.path().is_dir() {
            continue;
        }
        let locks = models_root.join(".locks").join(&name);
        let mut deleted = true;
        for path in [entry.path(), locks] {
            if !path.exists() {
                continue;
            }
            if let Err(e) = std::fs::remove_dir_all(&path) {
                outcome.failures.push((name.clone(), e.to_string()));
                deleted = false;
                break;
            }
        }
        if deleted {
            outcome.removed.push(name);
        }
    }
}

/// Nombre del snapshot vivo de un repo: la revisión pinneada si está
/// materializada, y si no la que resuelve el `refs/` (layout estándar de HF
/// hub, el mismo que `ModelStore::model_snapshot_path` replica). `None` si el
/// pin no está en disco: entonces toda revisión presente es obsoleta.
fn live_snapshot_name(snapshots: &Path, revision: &str) -> Option<String> {
    if snapshots.join(revision).is_dir() {
        return Some(revision.to_string());
    }
    let hash = std::fs::read_to_string(snapshots.parent()?.join("refs").join(revision)).ok()?;
    let hash = hash.trim();
    if !hash.is_empty() && snapshots.join(hash).is_dir() {
        return Some(hash.to_string());
    }
    None
}

/// Traduce un fallo de descarga de un modelo al `reason` de contrato que
/// corresponde a su causa real, clasificada de forma positiva por
/// [`avi_store::classify_download_failure`].
///
/// - `model_unavailable` cuando Hugging Face rechaza el modelo fijado (401, 403
///   o 404): el repositorio, la revisión o el archivo no existe o dejó de ser
///   público, y reintentar no lo resuelve.
/// - `checksum_mismatch` cuando el contenido descargado no coincide con el
///   nombre de su blob en la caché.
/// - `io_error` cuando el fallo es del disco local.
/// - `network_error` para el transporte o el servidor: reintentar con `setup`
///   puede resolverlo.
/// - `download_failed` para el residuo, sin un tipo que lo explique.
///
/// La traducción vive aquí para que `setup`, `self install` y `self update`
/// publiquen la misma causa sin distinguir el origen del fallo.
pub fn map_download_failure(model: &str, cause: &anyhow::Error) -> LifecycleError {
    let message = format!("{model}: {cause}");
    let class = avi_store::classify_download_failure(cause);
    LifecycleError::new(class.reason(), message)
}

/// Consejo para el usuario tras un éxito parcial, decidido a partir del `reason`
/// de la causa de provisión. Con `model_unavailable` el Hub rechazó el modelo
/// fijado y con `checksum_mismatch` el contenido no es el revisado: en ambos
/// reintentar no lo resuelve. Con cualquier otra causa (transporte, servidor o
/// disco) reintentar con `setup` puede completar la provisión. Es la única
/// fuente del consejo para los mensajes de `self install` y `self update`.
pub fn retry_advice(cause_reason: &str) -> &'static str {
    match cause_reason {
        "model_unavailable" => {
            "reintentar no lo resuelve: el modelo fijado ya no está disponible en Hugging \
             Face y hace falta una versión que vuelva a fijarlo"
        }
        "checksum_mismatch" => {
            "reintentar no lo resuelve: el archivo descargado no coincide con el hash del Hub \
             y hace falta repetirlo con `setup --force-update` o revisar el pin"
        }
        _ => "puedes reintentarlo con `ai-voice-interconnector setup`",
    }
}

/// Costura de la provisión: la descarga (red) se inyecta para poder comprobar la
/// regla sin ella.
#[allow(async_fn_in_trait)]
pub trait Provisioner {
    /// Descarga el modelo `name` al almacén y le cuenta el progreso a `observer`.
    /// Con `force` lo vuelve a descargar sobre la copia existente aunque ya esté
    /// provisionado.
    async fn download(
        &self,
        name: &str,
        force: bool,
        observer: Arc<dyn TransferObserver>,
    ) -> anyhow::Result<()>;
}

/// Implementación de producción: `ModelStore::ensure_downloaded`.
pub struct HubProvisioner;

impl Provisioner for HubProvisioner {
    async fn download(
        &self,
        name: &str,
        force: bool,
        observer: Arc<dyn TransferObserver>,
    ) -> anyhow::Result<()> {
        avi_store::ModelStore::ensure_downloaded(name, force, observer)
            .await
            .map(|_| ())
    }
}

/// Lo que hizo [`provision`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Provisioned {
    /// Repos de la selección, en el orden en que se procesaron.
    pub provisioned: Vec<String>,
    /// Repos que hubo que descargar en esta pasada.
    pub downloaded: Vec<String>,
    /// Bytes y duración de lo descargado; `None` si no hubo nada que descargar.
    pub stats: Option<ProvisionStats>,
}

/// Fallo de [`provision`], sin traducir todavía al `reason` de contrato: cada
/// llamador conserva su propio código de error.
#[derive(Debug)]
pub enum ProvisionError {
    /// Falló la descarga de `name`.
    Download { name: String, cause: anyhow::Error },
    /// El volumen de modelos no tiene espacio para lo pendiente: se rechaza antes
    /// de transferir nada. `needed` es una cota inferior de lo que ocupará.
    InsufficientSpace {
        volume: PathBuf,
        needed: u64,
        available: u64,
    },
    /// No se pudo resolver la raíz de modelos ni medir su espacio libre.
    SpaceCheck { cause: anyhow::Error },
}

impl std::fmt::Display for ProvisionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Download { name, cause } => write!(f, "{name}: {cause}"),
            Self::InsufficientSpace {
                volume,
                needed,
                available,
            } => f.write_str(&crate::space::insufficient_space_message(
                volume, *needed, *available,
            )),
            Self::SpaceCheck { cause } => write!(
                f,
                "no se pudo comprobar el espacio libre del volumen de modelos: {cause}"
            ),
        }
    }
}

/// Cota inferior de lo que ocupará la provisión de `pending`: la suma de los
/// tamaños fijados de los modelos que no están presentes y, con `force`, además
/// el mayor fichero presente de la selección, porque cada fichero se reescribe
/// aparte y convive con su copia previa hasta renombrarse. No incluye el
/// sobrecoste temporal de `xet`.
fn required_bytes(store: &avi_store::ModelStore, pending: &[&str], force: bool) -> u64 {
    let mut needed = 0u64;
    let mut largest_present = 0u64;
    for name in pending {
        let Some(pin) = avi_shared::paths::MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == *name)
        else {
            continue;
        };
        if !store.is_provisioned(name) {
            needed += pin.approx_bytes;
        } else if force {
            if let Some(snapshot) = store.model_snapshot_path(name) {
                for file in pin.files {
                    if let Ok(metadata) = std::fs::metadata(snapshot.join(file)) {
                        largest_present = largest_present.max(metadata.len());
                    }
                }
            }
        }
    }
    needed + largest_present
}

/// Provisión compartida por `setup` y `self install`: descarga la selección no
/// provisionada o, con `force`, la selección completa sobre la copia existente.
/// No confirma nada ni escribe la selección.
///
/// Es el único punto que conoce la selección pendiente, así que es quien
/// entrega a `progress` la tabla de descargas, con el tamaño esperado de cada
/// modelo según su pin, y una muestra (completado, total, velocidad reciente y
/// tiempo) por cada latido de espera. Cada modelo pendiente es una etapa
/// `downloading` anclada a su nombre, y su detalle con porcentaje y velocidad
/// sirve a los modos de una línea. La nota de la línea terminada (tamaño y
/// velocidad media) la produce `progress` a partir de la muestra final.
/// Devuelve el total descargado y su duración. El llamador declaró en su
/// recorrido una etapa `downloading` por cada modelo pendiente y sus nombres
/// como elementos.
pub async fn provision(
    store: &avi_store::ModelStore,
    provisioner: &impl Provisioner,
    progress: &PhaseProgress,
    force: bool,
) -> Result<Provisioned, ProvisionError> {
    let names = selection();
    let pending: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| force || !store.is_provisioned(name))
        .collect();
    let mut out = Provisioned {
        provisioned: names.iter().map(|name| name.to_string()).collect(),
        ..Provisioned::default()
    };
    if pending.is_empty() {
        return Ok(out);
    }

    // Antes de transferir nada: lo que no cabe fallaría a mitad de la descarga.
    let volume = crate::models_cache_dir().map_err(|error| ProvisionError::SpaceCheck {
        cause: anyhow::Error::from(error),
    })?;
    let needed = required_bytes(store, &pending, force);
    let shortfall =
        crate::space::check_space(&volume, needed, crate::space::free_bytes).map_err(|error| {
            ProvisionError::SpaceCheck {
                cause: anyhow::Error::from(error),
            }
        })?;
    if let Some(short) = shortfall {
        return Err(ProvisionError::InsufficientSpace {
            volume: short.volume,
            needed: short.needed,
            available: short.available,
        });
    }

    let models: Vec<DownloadModel<'_>> = pending
        .iter()
        .map(|name| DownloadModel {
            name,
            expected_bytes: avi_shared::paths::MODEL_REVISIONS
                .iter()
                .find(|pin| pin.name == *name)
                .map(|pin| pin.approx_bytes),
        })
        .collect();
    progress.download_block(&models);

    let started = Instant::now();
    let mut total_bytes = 0u64;
    for name in &pending {
        crate::progress::beat_stage();
        // La fila nace activa para que el primer fotograma ya la muestre en curso.
        progress.download_sample(name, DownloadSample::default());
        progress.phase_item(&stage::DOWNLOADING, name, "descargando");
        let transfer = Arc::new(ModelTransfer::new());
        let model_started = Instant::now();
        let mut window = SpeedWindow::new(DOWNLOAD_SPEED_WINDOW);
        let download = provisioner.download(
            name,
            force,
            Arc::clone(&transfer) as Arc<dyn TransferObserver>,
        );
        tokio::pin!(download);
        // Mientras espera, refresca el detalle de la fila (con terminal) o deja el
        // latido del núcleo con el porcentaje (sin ella).
        let result = loop {
            match tokio::time::timeout(LIVE_REFRESH, &mut download).await {
                Ok(result) => break result,
                Err(_) => {
                    let (completed, total) = transfer.snapshot();
                    window.push(Instant::now(), completed);
                    progress.live_detail(
                        &stage::DOWNLOADING,
                        &download_detail(completed, total, window.rate()),
                    );
                    progress.download_sample(
                        name,
                        DownloadSample {
                            completed,
                            total,
                            speed: window.rate(),
                            elapsed: model_started.elapsed(),
                        },
                    );
                    progress.tick();
                }
            }
        };
        if let Err(cause) = result {
            progress.fail_current();
            return Err(ProvisionError::Download {
                name: name.to_string(),
                cause,
            });
        }
        let (bytes, total) = transfer.snapshot();
        total_bytes += bytes;
        let elapsed = model_started.elapsed();
        progress.download_settled(
            name,
            DownloadSample {
                completed: bytes,
                total: if total == 0 { bytes } else { total },
                speed: bytes_per_second(bytes, elapsed),
                elapsed,
            },
        );
        progress.end_stage();
        out.downloaded.push(name.to_string());
    }
    out.stats = Some(ProvisionStats {
        bytes: total_bytes,
        elapsed: started.elapsed(),
    });
    Ok(out)
}

/// Desenlace de `setup`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Revisiones obsoletas podadas tras el éxito. Vacío si no
    /// había ninguna fuera del pin vigente.
    pub pruned: PruneOutcome,
    /// Repos de la selección, en el orden en que se procesaron. Es lo que el resumen
    /// publica como `models_provisioned`, y no distingue los que se descargaron de los
    /// que ya estaban: el contrato solo promete el conjunto disponible.
    pub provisioned: Vec<String>,
    /// Cuántos de esos repos hubo que descargar en esta pasada.
    pub downloaded: usize,
    /// Estado del contrato: `completed` si descargó algo, `already_provisioned` si
    /// todo estaba ya descargado y `cancelled` si el usuario rechazó la
    /// confirmación (entonces no se tocó el disco).
    pub status: &'static str,
}

impl Default for Outcome {
    fn default() -> Self {
        Self {
            pruned: PruneOutcome::default(),
            provisioned: Vec::new(),
            downloaded: 0,
            status: "completed",
        }
    }
}

/// Ejecuta `setup` con la secuencia plan, confirmación única, descarga y poda; con
/// `--force-update`, además, bloqueo exclusivo al empezar y parada del daemon tras
/// confirmar.
///
/// Es el punto de entrada que el binario cablea, con el descargador y el control
/// de procesos de producción. La descarga vive en [`provision`], compartida con
/// `self install`; `run` añade el plan, el recorrido declarado, la confirmación,
/// la parada del daemon y la poda. El binario escribe antes la cabecera y después
/// el envelope `--json`, porque el parseo de la CLI y el emisor no viven en este
/// crate.
///
/// El plan es la selección completa con `--force-update` y lo pendiente sin él.
/// Sin `--force-update` y sin nada pendiente no hay recorrido ni pregunta: poda,
/// escribe `✓ Los N modelos ya estaban descargados.` y devuelve
/// `already_provisioned`. En otro caso declara una fase `Modelos` (la etapa
/// `stopping` si `--force-update` encuentra el daemon activo y una etapa
/// `downloading` por modelo del plan) y una sola confirmación, fuera del reloj,
/// cubre la operación. Si se rechaza, pinta el cierre de cancelación y devuelve un
/// [`Outcome`] `cancelled` sin parar el daemon, descargar ni podar nada.
///
/// Con `--force-update` falla con `lifecycle_locked` si otra operación o un
/// comando de uso retiene el bloqueo, y con `daemon_stop_failed` si el daemon no
/// se detiene; en ambos casos antes de descargar nada.
pub async fn run(
    store: &avi_store::ModelStore,
    options: &Options,
    provisioner: &impl Provisioner,
    control: &dyn crate::daemon_stop::ProcessControl,
) -> anyhow::Result<Outcome> {
    let mut outcome = Outcome::default();

    // 1. Exclusividad de `--force-update`: reescribe la caché que leen el daemon y
    //    los comandos de uso, así que toma el bloqueo exclusivo antes de mirar
    //    nada y lo retiene hasta terminar. Sin `--force-update`, el binario ya
    //    tomó el compartido.
    let _lock = if options.force_update {
        let program_dir = crate::channel::registered_program_dir()?;
        Some(crate::lock::acquire_exclusive(&program_dir)?)
    } else {
        None
    };

    // 2. Plan: con `--force-update` es la selección completa (se vuelve a bajar
    //    todo sobre la copia existente); sin él, solo lo pendiente.
    let plan = if options.force_update {
        Pending {
            models: selection().into_iter().map(String::from).collect(),
        }
    } else {
        pending(store)
    };

    // 3. Nada que descargar sin `--force-update`: no hay recorrido ni pregunta.
    if !options.force_update && plan.is_empty() {
        outcome.provisioned = selection().into_iter().map(String::from).collect();
        outcome.pruned = prune_obsolete()?;
        warn_prune_failures(&outcome.pruned);
        for line in opening_paragraph() {
            eprintln!("{line}");
        }
        avi_term::line::ok(&format!(
            "Los {}.",
            avi_term::fmt::count(
                outcome.provisioned.len() as u64,
                "modelo ya estaba descargado",
                "modelos ya estaban descargados"
            )
        ));
        outcome.status = "already_provisioned";
        return Ok(outcome);
    }

    // 4. Recorrido de una fase con N fijo: la parada del daemon (solo con
    //    `--force-update` y un daemon activo, que se mira antes de declarar) y una
    //    descarga por modelo del plan.
    let daemon_data_dir = if options.force_update {
        Some(crate::data_dir()?)
    } else {
        None
    };
    let daemon_active = match &daemon_data_dir {
        Some(data_dir) => {
            crate::daemon_stop::is_active(data_dir, &crate::daemon_stop::default_addr(), control)
                .await
        }
        None => false,
    };
    let mut stages: Vec<&'static stage::Stage> = Vec::new();
    if daemon_active {
        stages.push(&stage::STOPPING);
    }
    stages.extend(std::iter::repeat_n(&stage::DOWNLOADING, plan.models.len()));
    let stage_count = stages.len();
    avi_term::report::declare(Pipeline::new(vec![PhaseSpec {
        id: "models",
        title: "Modelos",
        stages,
    }]));
    avi_term::report::declare_items(&stage::DOWNLOADING, &plan.models);

    // 5. Confirmación única, antes de tocar el disco: rechazarla no detiene el
    //    daemon ni descarga nada.
    if let Some(kind) = confirm_plan(&plan, options)? {
        avi_term::line::special_closing(kind.cancelled_closing());
        outcome.status = "cancelled";
        return Ok(outcome);
    }

    let progress = if stage_count == 1 {
        PhaseProgress::new().single_stage()
    } else {
        PhaseProgress::new()
    };

    // 6. Parada del daemon de `--force-update`, ya confirmada: si no se detiene,
    //    `daemon_stop_failed` y no se descarga nada. No se reinicia al terminar.
    if let Some(data_dir) = &daemon_data_dir {
        if daemon_active {
            progress.phase(&stage::STOPPING);
        }
        let daemon = crate::daemon_stop::stop_announcing(
            data_dir,
            &crate::daemon_stop::default_addr(),
            control,
            &|| progress.phase(&stage::DRAINING),
        )
        .await;
        if let Err(failure) = crate::daemon_stop::require_stopped(&daemon) {
            progress.fail();
            return Err(failure.into());
        }
        if daemon_active {
            progress.end_stage();
        }
        if daemon.was_running {
            avi_term::line::warn(
                "El daemon estaba en marcha y se detuvo; vuelve a iniciarlo con \
                 `ai-voice-interconnector daemon start`",
            );
        }
    }

    // 7. Provisión compartida: lo pendiente o, con `--force-update`, todo.
    let provisioned = match provision(store, provisioner, &progress, options.force_update).await {
        Ok(provisioned) => provisioned,
        Err(ProvisionError::Download { name, cause }) => {
            progress.fail();
            return Err(anyhow::Error::from(map_download_failure(&name, &cause)));
        }
        Err(error) => {
            progress.fail();
            return Err(anyhow::Error::from(LifecycleError::io_error(
                error.to_string(),
            )));
        }
    };
    outcome.provisioned = provisioned.provisioned;
    outcome.downloaded = provisioned.downloaded.len();

    // 8. Poda tras éxito: las revisiones fuera del pin vigente.
    //    Un fallo aquí no invalida lo provisionado: se informa y se sigue.
    outcome.pruned = match prune_obsolete() {
        Ok(pruned) => pruned,
        Err(e) => {
            progress.fail();
            return Err(e.into());
        }
    };
    warn_prune_failures(&outcome.pruned);

    // 9. Cierre común.
    progress.finish(
        "Setup completado",
        &[closing_detail(&provisioned.downloaded)],
    );
    Ok(outcome)
}

/// Avisa de cada revisión antigua que la poda no pudo borrar.
pub(crate) fn warn_prune_failures(pruned: &PruneOutcome) {
    for (name, reason) in &pruned.failures {
        // Se nombra el modelo, no la ruta de su revisión.
        let model = name.split('/').next().unwrap_or(name);
        avi_term::line::warn(format!(
            "No se pudo podar una revisión antigua de {model}: {reason}"
        ));
    }
}

/// La selección completa como plan: de ella salen el número de modelos y el
/// tamaño total que anuncian los textos.
fn full_selection() -> Pending {
    Pending {
        models: selection().into_iter().map(String::from).collect(),
    }
}

/// Frase del espacio en disco que suma la selección completa. Cierra el párrafo
/// de apertura y el de la re-descarga, que dicen lo mismo del tamaño.
fn total_size_sentence() -> String {
    format!(
        "en total suman unos {} de espacio en disco.",
        avi_term::fmt::bytes(full_selection().estimated_bytes())
    )
}

/// Párrafo de apertura, en dos líneas: cuántos modelos necesita la aplicación y
/// cuánto espacio en disco suman en total.
fn opening_paragraph() -> Vec<String> {
    vec![
        format!(
            "Esta aplicación necesita {} modelos de IA que colaboran en distintas funciones;",
            full_selection().models.len()
        ),
        total_size_sentence(),
    ]
}

/// Línea de lo que falta por descargar cuando es menos que la selección completa.
fn missing_line(pending: &Pending) -> String {
    let verb = if pending.models.len() == 1 {
        "Falta"
    } else {
        "Faltan"
    };
    format!(
        "{verb} {} de ellos, unos {}.",
        pending.models.len(),
        avi_term::fmt::bytes(pending.estimated_bytes())
    )
}

/// Detalle del cierre de `setup`: cuántos modelos se descargaron y el espacio en
/// disco que suman según su pin.
fn closing_detail(downloaded: &[String]) -> String {
    let size = Pending {
        models: downloaded.to_vec(),
    }
    .estimated_bytes();
    format!(
        "{}, {} de espacio en disco",
        avi_term::fmt::count(downloaded.len() as u64, "modelo", "modelos"),
        avi_term::fmt::bytes(size)
    )
}

/// Compone la confirmación única de `setup` a partir del plan. Devuelve `None`
/// cuando no hay nada que preguntar y, si no, el tipo de confirmación con su resumen.
///
/// - Con `--force-update` (`forced`) la confirmación es destructiva y se pregunta
///   siempre, porque sustituye los modelos en disco y detiene el daemon. La lleva
///   un único párrafo: la re-descarga con la parada y el espacio total.
/// - Sin `--force-update` es no destructiva: sin terminal procede, y no se
///   pregunta si el plan no descarga nada. Su resumen es el párrafo de apertura y,
///   si falta solo una parte de la selección, la línea de lo que falta.
fn confirmation_summary(
    plan: &Pending,
    forced: bool,
) -> Option<(crate::confirm::Kind, Vec<String>)> {
    let all = full_selection();
    if forced {
        let paragraph = vec![
            format!(
                "Se volverán a descargar los {} modelos y se detendrá el daemon si está en marcha;",
                all.models.len()
            ),
            total_size_sentence(),
        ];
        return Some((crate::confirm::Kind::Destructive, paragraph));
    }
    if plan.estimated_bytes() == 0 {
        return None;
    }
    let mut summary = opening_paragraph();
    if plan.models.len() < all.models.len() {
        summary.push(missing_line(plan));
    }
    Some((crate::confirm::Kind::NonDestructive, summary))
}

/// Pide la confirmación única de `setup`, fuera del reloj del comando. Devuelve
/// `None` si se puede proceder y `Some(tipo)` si el usuario dijo que no, que la
/// tabla de `reason` no cuenta como error; el tipo decide el texto de la
/// cancelación.
fn confirm_plan(plan: &Pending, options: &Options) -> anyhow::Result<Option<crate::confirm::Kind>> {
    let Some((kind, summary)) = confirmation_summary(plan, options.force_update) else {
        return Ok(None);
    };
    let question = if options.force_update {
        "¿Deseas continuar?"
    } else {
        "¿Deseas continuar con la descarga?"
    };
    let decision = crate::confirm::ask(
        &crate::confirm::Confirmation {
            kind,
            question,
            summary: &summary,
            entries: &[],
            assume_yes: options.assume_yes,
            stdin_is_terminal: std::io::IsTerminal::is_terminal(&std::io::stdin()),
        },
        &mut std::io::stdin().lock(),
        &mut std::io::stderr(),
    )?;
    Ok((decision == crate::confirm::Decision::Cancelled).then_some(kind))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_support::{scratch, write_file, ENV_LOCK};
    use avi_shared::paths::{CLONING_MODEL, MODEL_REVISIONS};
    use std::path::PathBuf;
    use std::sync::MutexGuard;

    #[test]
    fn retry_advice_depends_on_the_cause() {
        let rejected = retry_advice("model_unavailable");
        assert!(rejected.contains("reintentar no lo resuelve"), "{rejected}");
        assert!(!rejected.contains("puedes reintentarlo"), "{rejected}");
        let checksum = retry_advice("checksum_mismatch");
        assert!(checksum.contains("reintentar no lo resuelve"), "{checksum}");
        assert!(!checksum.contains("puedes reintentarlo"), "{checksum}");
        assert_eq!(
            retry_advice("network_error"),
            "puedes reintentarlo con `ai-voice-interconnector setup`"
        );
        assert_eq!(
            retry_advice("io_error"),
            "puedes reintentarlo con `ai-voice-interconnector setup`"
        );
    }

    #[test]
    fn hub_rejection_maps_to_model_unavailable() {
        let cause = anyhow::Error::from(hf_hub::HFError::RepoNotFound {
            repo_id: "owner/model".to_string(),
            context: None,
        });
        let error = map_download_failure("modelo", &cause);
        assert_eq!(error.reason, "model_unavailable");
        assert_eq!(
            avi_core::exit_codes::ExitCode::from_reason(error.reason),
            avi_core::exit_codes::ExitCode::Error
        );
        assert!(error.message.starts_with("modelo: "), "{}", error.message);
    }

    /// El transporte (`HFError::Request`, el 429 y el 5xx) es `network_error`, no
    /// el residuo. El 429 se produce contra un servidor local que lo responde.
    #[tokio::test]
    async fn transport_failure_maps_to_network_error() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("se enlaza el servidor local");
        let addr = listener.local_addr().expect("dirección local");
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            loop {
                let Ok((mut conn, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut request = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while let Ok(read) = conn.read(&mut chunk).await {
                        if read == 0 {
                            break;
                        }
                        request.extend_from_slice(&chunk[..read]);
                        if request.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    let _ = conn
                        .write_all(
                            b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .await;
                });
            }
        });
        let cache = tempfile::tempdir().expect("directorio temporal de la caché");
        let client = avi_store::hub_client_builder(
            avi_store::download_http_client_with(std::time::Duration::from_secs(5))
                .expect("el cliente HTTP de descargas se construye"),
        )
        .endpoint(format!("http://{addr}"))
        .cache_dir(cache.path())
        .retry_max_attempts(0)
        .build()
        .expect("el cliente se construye con endpoint y caché explícitos");
        let cause = anyhow::Error::from(
            client
                .model("owner", "model")
                .snapshot_download()
                .maybe_revision(Some("main".to_string()))
                .send()
                .await
                .expect_err("el servidor responde 429"),
        );
        let error = map_download_failure("modelo", &cause);
        assert_eq!(error.reason, "network_error", "{cause:?}");
        assert_eq!(
            avi_core::exit_codes::ExitCode::from_reason(error.reason),
            avi_core::exit_codes::ExitCode::NetworkError
        );
    }

    /// Un disco lleno es `io_error`, no `network_error`: el integrador no debe
    /// reintentar una descarga que no cabe.
    #[test]
    fn local_io_failure_maps_to_io_error() {
        let cause = anyhow::Error::from(hf_hub::HFError::Io(std::io::Error::new(
            std::io::ErrorKind::StorageFull,
            "no queda espacio",
        )));
        let error = map_download_failure("modelo", &cause);
        assert_eq!(error.reason, "io_error");
        assert_eq!(
            avi_core::exit_codes::ExitCode::from_reason(error.reason),
            avi_core::exit_codes::ExitCode::Error
        );
    }

    /// El residuo de la clasificación sale como `download_failed` (código 1).
    #[test]
    fn unclassified_failure_maps_to_download_failed() {
        let cause = anyhow::anyhow!("fallo sin tipo");
        let error = map_download_failure("modelo", &cause);
        assert_eq!(error.reason, "download_failed");
        assert_eq!(
            avi_core::exit_codes::ExitCode::from_reason(error.reason),
            avi_core::exit_codes::ExitCode::Error
        );
    }

    /// Provisionador simulado: la descarga escribe el snapshot pinneado, sin red,
    /// y le cuenta al observador un total y un completado iguales a lo escrito.
    pub(crate) struct FakeProvisioner;

    impl Provisioner for FakeProvisioner {
        async fn download(
            &self,
            name: &str,
            _force: bool,
            observer: Arc<dyn TransferObserver>,
        ) -> anyhow::Result<()> {
            if !MODEL_REVISIONS.iter().any(|pin| pin.name == name) {
                anyhow::bail!("sin pin: {name}");
            }
            let dir = fake_snapshot(name);
            let written = crate::test_support::snapshot(&dir)
                .iter()
                .map(|(_, size)| size)
                .sum();
            observer.heartbeat(written, written);
            observer.update(written, written);
            Ok(())
        }
    }

    /// La provisión devuelve el tamaño y la duración de lo descargado, y no
    /// abre la vista ni devuelve estadísticas cuando todo estaba provisionado.
    #[test]
    fn provision_reports_stats_only_when_it_downloads() {
        let _registry = avi_term::report::test_guard();
        let (_guard, _root) = cache_relocated("setup-provision-stats");
        let store = avi_store::ModelStore::new().unwrap();
        let runtime = test_runtime();

        let first = runtime
            .block_on(provision(
                &store,
                &FakeProvisioner,
                &PhaseProgress::new(),
                false,
            ))
            .expect("la provisión simulada se completa");
        assert_eq!(first.downloaded.len(), selection().len());
        let stats = first.stats.expect("hubo descarga, hay estadísticas");
        assert!(stats.bytes > 0, "{stats:?}");

        let second = runtime
            .block_on(provision(
                &store,
                &FakeProvisioner,
                &PhaseProgress::new(),
                false,
            ))
            .expect("la segunda pasada se completa");
        assert!(second.downloaded.is_empty());
        assert_eq!(second.provisioned.len(), selection().len());
        assert_eq!(second.stats, None);
    }

    /// Runtime de las pruebas de provisión: la espera de cada descarga usa un
    /// temporizador y la sonda del daemon de `--force-update` abre conexiones, así
    /// que necesita los controladores de tiempo y de E/S.
    pub(crate) fn test_runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime de la prueba")
    }

    /// Provisionador que descarga bien los modelos salvo `failing`, que falla.
    struct FailingProvisioner {
        failing: &'static str,
    }

    impl Provisioner for FailingProvisioner {
        async fn download(
            &self,
            name: &str,
            force: bool,
            observer: Arc<dyn TransferObserver>,
        ) -> anyhow::Result<()> {
            if name == self.failing {
                anyhow::bail!("sin red");
            }
            FakeProvisioner.download(name, force, observer).await
        }
    }

    /// Siembra todos los modelos salvo `missing`, que quedan pendientes.
    fn seed_all_except(missing: &[&str]) {
        for pin in MODEL_REVISIONS {
            if !missing.contains(&pin.name) {
                fake_snapshot(pin.name);
            }
        }
    }

    /// Cada modelo pendiente es una etapa `downloading` con su nombre.
    #[test]
    fn provision_opens_one_downloading_stage_per_model() {
        let _registry = avi_term::report::test_guard();
        let (_guard, _root) = cache_relocated("setup-provision-stages");
        let pending_names = [MODEL_REVISIONS[0].name, MODEL_REVISIONS[1].name];
        seed_all_except(&pending_names);
        let store = avi_store::ModelStore::new().unwrap();
        let runtime = test_runtime();

        let progress = PhaseProgress::new();
        runtime
            .block_on(provision(&store, &FakeProvisioner, &progress, false))
            .expect("la provisión simulada se completa");
        progress.close();
        let stages = avi_term::report::snapshot().stages;
        assert_eq!(stages.len(), 2, "{stages:?}");
        for (record, name) in stages.iter().zip(pending_names) {
            assert_eq!(record.label, "downloading");
            assert_eq!(record.item.as_deref(), Some(name));
            assert_eq!(record.outcome, avi_term::report::StageOutcome::Ok);
            assert!(record.note.is_some(), "lleva tamaño y velocidad");
        }
    }

    /// Provisionador que, durante cada descarga, anota el elemento y el cierre de
    /// la última etapa del registro.
    struct SnapshotProvisioner {
        seen: std::sync::Mutex<Vec<(Option<String>, Option<Instant>)>>,
    }

    impl Provisioner for SnapshotProvisioner {
        async fn download(
            &self,
            name: &str,
            force: bool,
            observer: Arc<dyn TransferObserver>,
        ) -> anyhow::Result<()> {
            let stages = avi_term::report::snapshot().stages;
            let last = stages.last().expect("la etapa de la descarga está abierta");
            self.seen
                .lock()
                .unwrap()
                .push((last.item.clone(), last.end));
            FakeProvisioner.download(name, force, observer).await
        }
    }

    /// La etapa de cada modelo lleva su nombre desde que se abre, antes de que la
    /// descarga empiece, y sigue abierta mientras descarga.
    #[test]
    fn provision_names_each_model_from_the_start() {
        let _registry = avi_term::report::test_guard();
        let (_guard, _root) = cache_relocated("setup-provision-named");
        let pending_names = [MODEL_REVISIONS[0].name, MODEL_REVISIONS[1].name];
        seed_all_except(&pending_names);
        let store = avi_store::ModelStore::new().unwrap();
        let runtime = test_runtime();
        let provisioner = SnapshotProvisioner {
            seen: std::sync::Mutex::new(Vec::new()),
        };

        let progress = PhaseProgress::new();
        runtime
            .block_on(provision(&store, &provisioner, &progress, false))
            .expect("la provisión simulada se completa");
        progress.close();
        let seen = provisioner.seen.lock().unwrap();
        assert_eq!(seen.len(), 2, "{seen:?}");
        for ((item, end), name) in seen.iter().zip(pending_names) {
            assert_eq!(item.as_deref(), Some(name));
            assert_eq!(*end, None);
        }
    }

    /// Si el segundo modelo falla, su etapa queda `Failed` y la primera `Ok`.
    #[test]
    fn provision_marks_the_failing_model_stage_as_failed() {
        let _registry = avi_term::report::test_guard();
        let (_guard, _root) = cache_relocated("setup-provision-failure");
        let pending_names = [MODEL_REVISIONS[0].name, MODEL_REVISIONS[1].name];
        seed_all_except(&pending_names);
        let store = avi_store::ModelStore::new().unwrap();
        let runtime = test_runtime();
        let progress = PhaseProgress::new();
        let result = runtime.block_on(provision(
            &store,
            &FailingProvisioner {
                failing: pending_names[1],
            },
            &progress,
            false,
        ));
        assert!(matches!(result, Err(ProvisionError::Download { .. })));
        progress.fail();
        let stages = avi_term::report::snapshot().stages;
        assert_eq!(stages.len(), 2, "{stages:?}");
        assert_eq!(stages[0].outcome, avi_term::report::StageOutcome::Ok);
        assert_eq!(stages[1].outcome, avi_term::report::StageOutcome::Failed);
    }

    /// Fija `AVI_CACHE_DIR` a un directorio de pruebas y devuelve el guard que lo
    /// restaura. `avi-store` resuelve la raíz de modelos por esa variable, así que
    /// sin ella la prueba tocaría la caché de quien la ejecuta.
    pub(crate) fn cache_relocated(
        tag: &str,
    ) -> (MutexGuard<'static, ()>, crate::test_support::Scratch) {
        let guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = scratch(tag);
        std::env::set_var("AVI_CACHE_DIR", &*dir);
        (guard, dir)
    }

    /// Crea un snapshot falso del modelo `name` en su ubicación fijada.
    ///
    /// Lleva los ficheros que declara el pin, con la estructura real del
    /// almacén, de modo que el snapshot satisface el contrato del modelo y supera
    /// la verificación de integridad.
    pub(crate) fn fake_snapshot(name: &str) -> PathBuf {
        let pin = MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == name)
            .expect("el modelo simulado tiene pin");
        let root = crate::models_cache_dir().unwrap();
        for file in pin.files {
            avi_store::test_support::seed_model_file(
                &root,
                pin.name,
                file,
                format!("fixture {} {file}", pin.name).as_bytes(),
            );
        }
        avi_store::ModelStore::at(root)
            .model_snapshot_path(name)
            .expect("el modelo simulado tiene snapshot resoluble")
    }

    /// Lo necesario suma los tamaños fijados de lo ausente y, solo con `force`,
    /// el mayor fichero presente de la selección.
    #[test]
    fn required_bytes_counts_missing_models_and_the_largest_present_file_on_force() {
        let (_guard, _root) = cache_relocated("setup-required-bytes");
        let store = avi_store::ModelStore::new().unwrap();
        let seeded = MODEL_REVISIONS
            .iter()
            .find(|pin| pin.name == "opus-mt-tc-big-es-en")
            .unwrap();
        fake_snapshot(seeded.name);
        let pending = selection();
        let absent: u64 = MODEL_REVISIONS
            .iter()
            .filter(|pin| pin.name != seeded.name)
            .map(|pin| pin.approx_bytes)
            .sum();
        let largest = seeded
            .files
            .iter()
            .map(|file| format!("fixture {} {file}", seeded.name).len() as u64)
            .max()
            .unwrap();

        assert_eq!(required_bytes(&store, &pending, false), absent);
        assert_eq!(
            required_bytes(&store, &pending, true),
            absent + largest,
            "con `force` se suma el mayor fichero presente"
        );
    }

    /// El rechazo nombra el volumen y las dos cifras, y pide liberar espacio,
    /// con el mensaje que comparte la sonda del crate.
    #[test]
    fn insufficient_space_message_names_the_volume_and_both_figures() {
        let message = ProvisionError::InsufficientSpace {
            volume: PathBuf::from("/datos/modelos"),
            needed: 3_000_000_000,
            available: 1_000_000_000,
        }
        .to_string();
        assert!(message.contains("/datos/modelos"), "{message}");
        assert!(
            message.contains(&avi_term::fmt::bytes(3_000_000_000)),
            "{message}"
        );
        assert!(
            message.contains(&avi_term::fmt::bytes(1_000_000_000)),
            "{message}"
        );
        assert!(message.contains("libera espacio"), "{message}");
    }

    /// El párrafo de apertura anuncia el número de modelos de la selección y la
    /// suma de los tamaños fijados en la tabla de pines, en escala decimal:
    /// 3 683 860 608 bytes los 6 modelos, el Base de clonado, DPDFNet y Silero VAD
    /// incluidos.
    #[test]
    fn opening_paragraph_announces_the_total_of_the_selection() {
        assert_eq!(full_selection().estimated_bytes(), 3_683_860_608);
        assert_eq!(
            opening_paragraph(),
            [
                "Esta aplicación necesita 6 modelos de IA que colaboran en distintas funciones;",
                "en total suman unos 3,7 GB de espacio en disco.",
            ]
        );
    }

    /// En una instalación limpia todo está pendiente: el resumen es solo el
    /// párrafo de apertura, sin línea de lo que falta, y la pregunta no destructiva
    /// es la de continuar con la descarga.
    #[test]
    fn clean_install_confirms_with_the_opening_paragraph_only() {
        let (kind, summary) =
            confirmation_summary(&full_selection(), false).expect("hay descarga que anunciar");
        assert_eq!(kind, crate::confirm::Kind::NonDestructive);
        assert_eq!(summary, opening_paragraph());
    }

    /// Con una parte de la selección pendiente el resumen añade la línea de lo
    /// que falta, con el verbo en singular o plural según cuántos son y su tamaño.
    #[test]
    fn partial_install_adds_the_missing_line() {
        let one = Pending {
            models: vec![CLONING_MODEL.to_string()],
        };
        let (_, summary) = confirmation_summary(&one, false).expect("hay descarga");
        assert_eq!(
            summary,
            [
                opening_paragraph()[0].clone(),
                opening_paragraph()[1].clone(),
                format!(
                    "Falta 1 de ellos, unos {}.",
                    avi_term::fmt::bytes(one.estimated_bytes())
                ),
            ]
        );
        assert_eq!(summary[2], "Falta 1 de ellos, unos 2,5 GB.");

        let two = Pending {
            models: vec![
                "opus-mt-tc-big-es-en".to_string(),
                "opus-mt-tc-big-en-es".to_string(),
            ],
        };
        let (_, summary) = confirmation_summary(&two, false).expect("hay descarga");
        assert_eq!(summary[2], "Faltan 2 de ellos, unos 490,4 MB.");
    }

    /// Sin nada pendiente no se pregunta.
    #[test]
    fn plain_setup_does_not_ask_without_an_announced_download() {
        assert!(confirmation_summary(&Pending::default(), false).is_none());
    }

    /// Con `--force-update` la confirmación es una sola, destructiva, y su
    /// resumen es un único párrafo con la re-descarga, la parada del daemon y el
    /// espacio total, cuya segunda línea es la misma frase del tamaño que cierra
    /// la apertura.
    #[test]
    fn force_update_composes_one_destructive_paragraph() {
        let (kind, summary) = confirmation_summary(&full_selection(), true)
            .expect("la re-descarga siempre se confirma");
        assert_eq!(kind, crate::confirm::Kind::Destructive);
        assert_eq!(
            summary,
            [
                "Se volverán a descargar los 6 modelos y se detendrá el daemon si está en marcha;",
                "en total suman unos 3,7 GB de espacio en disco.",
            ]
        );
        assert_eq!(summary[1], opening_paragraph()[1]);
    }

    /// El detalle del cierre cuenta los modelos descargados y suma sus pines, no
    /// los bytes recibidos por red.
    #[test]
    fn closing_detail_sums_the_pins_of_the_downloaded_models() {
        let names = vec![
            "opus-mt-tc-big-es-en".to_string(),
            "opus-mt-tc-big-en-es".to_string(),
        ];
        let expected: u64 = MODEL_REVISIONS
            .iter()
            .filter(|pin| names.iter().any(|name| name == pin.name))
            .map(|pin| pin.approx_bytes)
            .sum();
        assert_eq!(
            closing_detail(&names),
            format!(
                "2 modelos, {} de espacio en disco",
                avi_term::fmt::bytes(expected)
            )
        );
        assert_eq!(
            closing_detail(&names),
            "2 modelos, 490,4 MB de espacio en disco"
        );
        assert_eq!(
            closing_detail(&names[..1]),
            "1 modelo, 245,0 MB de espacio en disco"
        );
    }

    /// La selección es la tabla de pines completa: el modelo Base de clonado
    /// siempre forma parte de ella.
    #[test]
    fn selection_is_every_pin_including_the_cloning_model() {
        let names = selection();
        assert_eq!(names.len(), MODEL_REVISIONS.len());
        assert!(names.contains(&CLONING_MODEL));
    }

    /// La provisión no hace trabajo cuando todo está ya provisionado:
    /// `pending` queda vacío y no se toca el disco. Es la idempotencia de `setup`,
    /// que es lo que permite que `self install` lo invoque sin preguntar.
    #[test]
    fn provisioning_is_idempotent() {
        let (_guard, _root) = cache_relocated("setup-idempotent");
        let store = avi_store::ModelStore::new().unwrap();

        // 1. Sin nada provisionado, todo está pendiente.
        let initial = pending(&store);
        assert_eq!(initial.models.len(), selection().len());
        assert!(!initial.is_empty(), "nada provisionado, todo pendiente");
        assert!(initial.estimated_bytes() > 0, "hay tamaño que anunciar");

        // 2. Se provisiona todo lo de la selección: `pending` queda vacío.
        for name in selection() {
            fake_snapshot(name);
        }
        let after = pending(&store);
        assert!(
            after.is_empty(),
            "con todo provisionado no queda nada pendiente: {after:?}"
        );
        assert_eq!(after.estimated_bytes(), 0, "y no hay tamaño que anunciar");

        // 3. Volver a calcular no cambia nada: la función es un inspeccionador.
        assert_eq!(pending(&store), after);
    }

    /// Sin el modelo Base provisionado, `pending` lo reporta: no es opcional.
    #[test]
    fn missing_cloning_model_is_pending() {
        let (_guard, _root) = cache_relocated("setup-cloning-pending");
        for pin in MODEL_REVISIONS {
            if pin.name != CLONING_MODEL {
                fake_snapshot(pin.name);
            }
        }
        let store = avi_store::ModelStore::new().unwrap();
        assert_eq!(pending(&store).models, vec![CLONING_MODEL.to_string()]);
    }

    /// Con todos los pines de la tabla provisionados no queda nada pendiente: los
    /// modelos de traducción se publican ya convertidos, así que ningún derivado
    /// local falta por producir.
    #[test]
    fn nothing_is_pending_when_every_pin_is_provisioned() {
        let (_guard, _root) = cache_relocated("setup-all-pinned");
        for pin in MODEL_REVISIONS {
            fake_snapshot(pin.name);
        }
        let store = avi_store::ModelStore::new().unwrap();
        let plan = pending(&store);
        assert!(
            plan.is_empty(),
            "con todos los pines sembrados no queda nada: {plan:?}"
        );
    }

    /// Sandbox completo de `run`: caché, datos e instalación bajo un directorio
    /// de pruebas, y el daemon apuntado a un puerto donde no escucha nadie, de modo
    /// que ni el bloqueo ni la parada alcanzan los de quien ejecuta la prueba. Al
    /// soltarse retira las variables que fijó además de la caché.
    struct RunSandbox {
        root: crate::test_support::Scratch,
        _guard: MutexGuard<'static, ()>,
    }

    impl RunSandbox {
        fn new(tag: &str) -> Self {
            let (guard, root) = cache_relocated(tag);
            std::env::set_var("AVI_DATA_DIR", root.join("data"));
            std::env::set_var("AVI_INSTALL_DIR", root.join("install"));
            let port = crate::test_support::dead_port();
            let port = port.rsplit(':').next().expect("la dirección lleva puerto");
            std::env::set_var("AVI_DAEMON_PORT", port);
            Self {
                root,
                _guard: guard,
            }
        }

        fn data_dir(&self) -> PathBuf {
            self.root.join("data")
        }
    }

    impl Drop for RunSandbox {
        fn drop(&mut self) {
            for var in ["AVI_DATA_DIR", "AVI_INSTALL_DIR", "AVI_DAEMON_PORT"] {
                std::env::remove_var(var);
            }
        }
    }

    /// Provisionador que anota cada llamada —modelo, si se forzó y si el modelo
    /// seguía provisionado en ese momento— y comprueba, si se le da un daemon, que
    /// ya no vive cuando empieza a descargar.
    struct RecordingProvisioner<'a> {
        calls: std::sync::Mutex<Vec<(String, bool, bool)>>,
        daemon: Option<(&'a crate::test_support::Observed, u32)>,
    }

    impl<'a> RecordingProvisioner<'a> {
        fn new(daemon: Option<(&'a crate::test_support::Observed, u32)>) -> Self {
            Self {
                calls: std::sync::Mutex::new(Vec::new()),
                daemon,
            }
        }
    }

    impl Provisioner for RecordingProvisioner<'_> {
        async fn download(
            &self,
            name: &str,
            force: bool,
            observer: Arc<dyn TransferObserver>,
        ) -> anyhow::Result<()> {
            if let Some((control, pid)) = self.daemon {
                assert!(
                    !control.is_alive(pid),
                    "el daemon sigue vivo al descargar {name}"
                );
            }
            let present = avi_store::ModelStore::new().unwrap().is_provisioned(name);
            self.calls
                .lock()
                .unwrap()
                .push((name.to_string(), force, present));
            FakeProvisioner.download(name, force, observer).await
        }
    }

    /// Opciones de `--force-update --yes`.
    fn forced() -> Options {
        Options {
            force_update: true,
            assume_yes: true,
        }
    }

    /// Siembra la selección completa en la caché de la prueba.
    fn seed_all() {
        seed_all_except(&[]);
    }

    /// `reason` de contrato del error de `run`.
    fn reason_of(error: &anyhow::Error) -> &'static str {
        error
            .downcast_ref::<LifecycleError>()
            .expect("el error es de contrato")
            .reason
    }

    /// Con `--force-update` se vuelven a descargar todos los modelos aunque ya
    /// estén, y ninguno se borra antes: cada uno sigue en disco cuando empieza su
    /// descarga, que es lo que deja la copia previa si la descarga falla.
    #[test]
    fn force_update_redownloads_every_model_without_deleting_any() {
        let _registry = avi_term::report::test_guard();
        let _sandbox = RunSandbox::new("setup-force-redownload");
        seed_all();
        let store = avi_store::ModelStore::new().unwrap();
        let provisioner = RecordingProvisioner::new(None);
        let nobody = crate::test_support::Observed::new(&[], &[]);

        let outcome = test_runtime()
            .block_on(run(&store, &forced(), &provisioner, &nobody))
            .expect("la re-descarga simulada se completa");
        assert_eq!(outcome.status, "completed");
        let calls = provisioner.calls.lock().unwrap();
        let names: Vec<&str> = calls.iter().map(|(name, _, _)| name.as_str()).collect();
        assert_eq!(names, selection(), "se descarga la selección completa");
        for (name, force, present) in calls.iter() {
            assert!(*force, "{name} se descarga forzado");
            assert!(*present, "{name} seguía en disco al empezar su descarga");
        }
    }

    /// Con `--force-update` y un comando de uso en curso, que retiene el bloqueo
    /// compartido, `run` falla con `lifecycle_locked` sin descargar nada.
    #[test]
    fn force_update_fails_with_lifecycle_locked_under_a_shared_lock() {
        let _registry = avi_term::report::test_guard();
        let _sandbox = RunSandbox::new("setup-force-locked");
        seed_all();
        let store = avi_store::ModelStore::new().unwrap();
        let program_dir = crate::channel::registered_program_dir().unwrap();
        let _usage = crate::lock::acquire_shared(&program_dir).expect("el uso toma su bloqueo");
        let provisioner = RecordingProvisioner::new(None);
        let nobody = crate::test_support::Observed::new(&[], &[]);

        let error = test_runtime()
            .block_on(run(&store, &forced(), &provisioner, &nobody))
            .expect_err("el bloqueo exclusivo no se puede tomar");
        assert_eq!(reason_of(&error), "lifecycle_locked");
        assert!(provisioner.calls.lock().unwrap().is_empty());
    }

    /// Con `--force-update` y el daemon en marcha, la parada es una etapa del
    /// recorrido y ocurre antes de la primera descarga.
    #[test]
    fn force_update_stops_the_daemon_before_downloading() {
        let _registry = avi_term::report::test_guard();
        let sandbox = RunSandbox::new("setup-force-stops");
        seed_all();
        let pid = 424_242;
        let identity = crate::test_support::identity_of("111", "daemon.exe");
        crate::test_support::set_pid_file(
            &sandbox.data_dir(),
            pid,
            &crate::test_support::dead_port(),
            0,
            identity.clone(),
        )
        .unwrap();
        let control = crate::test_support::Observed::new(&[pid], &[(pid, identity)]);
        let store = avi_store::ModelStore::new().unwrap();
        let provisioner = RecordingProvisioner::new(Some((&control, pid)));

        test_runtime()
            .block_on(run(&store, &forced(), &provisioner, &control))
            .expect("la re-descarga con el daemon parado se completa");
        assert!(
            control.killed.load(std::sync::atomic::Ordering::Relaxed) > 0,
            "el daemon se detuvo"
        );
        assert_eq!(provisioner.calls.lock().unwrap().len(), selection().len());
        let stages = avi_term::report::snapshot().stages;
        assert_eq!(stages[0].label, "stopping", "{stages:?}");
    }

    /// Con `--force-update` y un daemon que no se deja detener, `run` falla con
    /// `daemon_stop_failed` sin descargar nada.
    #[test]
    fn force_update_without_a_stoppable_daemon_fails_without_downloading() {
        let _registry = avi_term::report::test_guard();
        let sandbox = RunSandbox::new("setup-force-unstoppable");
        seed_all();
        let pid = 424_243;
        let identity = crate::test_support::identity_of("111", "daemon.exe");
        crate::test_support::set_pid_file(
            &sandbox.data_dir(),
            pid,
            &crate::test_support::dead_port(),
            0,
            identity.clone(),
        )
        .unwrap();
        let control = crate::test_support::Alive {
            pid,
            identity: Some(identity),
        };
        let store = avi_store::ModelStore::new().unwrap();
        let provisioner = RecordingProvisioner::new(None);

        let error = test_runtime()
            .block_on(run(&store, &forced(), &provisioner, &control))
            .expect_err("el daemon no se detiene");
        assert_eq!(reason_of(&error), "daemon_stop_failed");
        assert!(provisioner.calls.lock().unwrap().is_empty());
    }

    /// Sin `--force-update`, `setup` coexiste con el daemon: no lo detiene ni
    /// declara la etapa de parada, aunque descargue.
    #[test]
    fn setup_without_force_update_ignores_the_daemon() {
        let _registry = avi_term::report::test_guard();
        let sandbox = RunSandbox::new("setup-plain-daemon");
        seed_all_except(&[MODEL_REVISIONS[0].name]);
        let pid = 424_244;
        let identity = crate::test_support::identity_of("111", "daemon.exe");
        crate::test_support::set_pid_file(
            &sandbox.data_dir(),
            pid,
            &crate::test_support::dead_port(),
            0,
            identity.clone(),
        )
        .unwrap();
        let control = crate::test_support::Observed::new(&[pid], &[(pid, identity)]);
        let store = avi_store::ModelStore::new().unwrap();
        let provisioner = RecordingProvisioner::new(None);
        let options = Options {
            force_update: false,
            assume_yes: true,
        };

        test_runtime()
            .block_on(run(&store, &options, &provisioner, &control))
            .expect("la descarga pendiente se completa");
        assert_eq!(control.killed.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(control.is_alive(pid), "el daemon sigue en marcha");
        let calls = provisioner.calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "solo se descarga lo pendiente");
        assert!(!calls[0].1, "sin forzar");
        let stages = avi_term::report::snapshot().stages;
        assert!(
            stages.iter().all(|stage| stage.label != "stopping"),
            "{stages:?}"
        );
    }

    /// Con toda la selección provisionada, `run` se completa sin red y sin
    /// descargar nada.
    #[test]
    fn run_with_everything_provisioned_needs_no_network() {
        let _registry = avi_term::report::test_guard();
        let (_guard, _root) = cache_relocated("setup-run-offline");
        let store = avi_store::ModelStore::new().unwrap();
        for name in selection() {
            fake_snapshot(name);
        }
        let options = Options {
            force_update: false,
            assume_yes: true,
        };
        let nobody = crate::test_support::Observed::new(&[], &[]);

        let outcome = test_runtime()
            .block_on(run(&store, &options, &FakeProvisioner, &nobody))
            .expect("el setup sin red se completa");
        assert_eq!(outcome.provisioned.len(), selection().len());
        assert_eq!(outcome.status, "already_provisioned");
        assert!(
            avi_term::report::snapshot().stages.is_empty(),
            "sin nada que descargar no se abre ninguna etapa"
        );
    }

    /// La poda elimina justo las revisiones fuera del pin: la pinneada se
    /// queda, la obsoleta se va (incluso con el pin por `refs/`), los
    /// ficheros sueltos se ignoran, y una segunda pasada no encuentra nada.
    #[test]
    fn prune_removes_only_obsolete_revisions() {
        let root = scratch("setup-prune");
        let (repo, revision) = avi_store::ModelStore::revision_of("qwen3-tts-0.6b-base")
            .expect("el modelo base tiene pin");
        let snapshots = root
            .join(format!("models--{}", repo.replace('/', "--")))
            .join("snapshots");
        let old = "abc123abc123abc123abc123abc123abc123abcd";
        assert_ne!(old, revision, "la fixture obsoleta no es el pin");
        write_file(&snapshots.join(revision).join("config.json"), "{}");
        write_file(&snapshots.join(old).join("config.json"), "{}");
        write_file(&snapshots.join("README.txt"), "no es un snapshot");

        // Pin por `refs/`: el hash vivo se conserva y el resto se poda.
        let (translation_repo, translation_rev) =
            avi_store::ModelStore::revision_of("opus-mt-tc-big-es-en")
                .expect("opus-mt-tc-big-es-en tiene pin");
        let translation_snaps = root
            .join(format!("models--{}", translation_repo.replace('/', "--")))
            .join("snapshots");
        let live_hash = "def456def456def456def456def456def456def4";
        let stale_hash = "0011220011220011220011220011220011220011";
        write_file(
            &root
                .join(format!("models--{}", translation_repo.replace('/', "--")))
                .join("refs")
                .join(translation_rev),
            live_hash,
        );
        write_file(&translation_snaps.join(live_hash).join("config.json"), "{}");
        write_file(
            &translation_snaps.join(stale_hash).join("config.json"),
            "{}",
        );

        let outcome = prune_obsolete_at(&root, true);
        assert_eq!(
            outcome.removed,
            vec![
                format!("opus-mt-tc-big-es-en/snapshots/{stale_hash}"),
                format!("qwen3-tts-0.6b-base/snapshots/{old}"),
            ],
            "poda exacta: solo lo obsoleto, en orden"
        );
        assert!(outcome.is_clean(), "sin fallos: {:?}", outcome.failures);
        assert!(snapshots.join(revision).is_dir(), "el pin se queda");
        assert!(
            translation_snaps.join(live_hash).is_dir(),
            "el vivo por `refs/` se queda"
        );
        assert!(!snapshots.join(old).exists(), "lo obsoleto se va");
        assert!(
            snapshots.join("README.txt").is_file(),
            "los ficheros sueltos se ignoran"
        );

        let again = prune_obsolete_at(&root, true);
        assert!(
            again.removed.is_empty() && again.is_clean(),
            "idempotente: la segunda pasada no encuentra nada"
        );
    }

    /// Al retirar una revisión se va también el contenido que solo usaba ella. Se
    /// quedan el que comparte con la vigente, el de una copia y el de una descarga
    /// a medias.
    #[test]
    fn prune_removes_blobs_that_no_revision_uses() {
        let root = scratch("setup-prune-blobs");
        let (repo, revision) =
            avi_store::ModelStore::revision_of("parakeet-tdt-v3").expect("parakeet tiene pin");
        let repo_dir = root.join(format!("models--{}", repo.replace('/', "--")));
        let (blobs, snapshots) = (repo_dir.join("blobs"), repo_dir.join("snapshots"));
        for (name, contents) in [
            ("old", "pesos viejos"),
            ("shared", "vocabulario"),
            ("new", "pesos nuevos y más largos"),
            ("copied", "copia"),
            ("partial.incomplete", "a medias, sin terminar"),
        ] {
            write_file(&blobs.join(name), contents);
        }
        let (old, live) = (snapshots.join("obsolete-0000"), snapshots.join(revision));
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&live).unwrap();
        for (blob, file) in [
            ("old", old.join("encoder")),
            ("shared", old.join("vocab")),
            ("new", live.join("encoder")),
            ("shared", live.join("vocab")),
        ] {
            std::fs::hard_link(blobs.join(blob), file).unwrap();
        }
        write_file(&live.join("features"), "copia");

        let outcome = prune_obsolete_at(&root, true);
        assert_eq!(
            outcome.removed,
            [
                "parakeet-tdt-v3/blobs/old",
                "parakeet-tdt-v3/snapshots/obsolete-0000"
            ]
        );
        assert!(outcome.is_clean(), "{:?}", outcome.failures);
        for kept in ["shared", "new", "copied", "partial.incomplete"] {
            assert!(blobs.join(kept).is_file(), "{kept} se queda");
        }
        assert!(prune_obsolete_at(&root, true).removed.is_empty());
    }

    /// En raíz compartida la poda solo toca los snapshots propios: `xet` y
    /// `.locks` son de todos y no se borran —la poda ni los contempla.
    #[test]
    fn prune_shared_root_keeps_unattributable() {
        let root = scratch("setup-prune-shared");
        let (repo, revision) =
            avi_store::ModelStore::revision_of("parakeet-tdt-v3").expect("parakeet tiene pin");
        let snapshots = root
            .join(format!("models--{}", repo.replace('/', "--")))
            .join("snapshots");
        let old = "9998887776665554443332221110009998887776";
        write_file(
            &snapshots.join(revision).join("encoder-model.int8.onnx"),
            "x",
        );
        write_file(&snapshots.join(old).join("encoder-model.int8.onnx"), "x");
        write_file(&root.join("xet").join("sentinel"), "caché global");
        write_file(&root.join(".locks").join("sentinel"), "locks globales");

        let outcome = prune_obsolete_at(&root, false);
        assert_eq!(
            outcome.removed,
            vec![format!("parakeet-tdt-v3/snapshots/{old}")],
            "solo el snapshot obsoleto propio"
        );
        assert!(outcome.is_clean());
        assert!(
            root.join("xet").join("sentinel").is_file(),
            "`xet` no se toca en raíz compartida"
        );
        assert!(
            root.join(".locks").join("sentinel").is_file(),
            "ni `.locks`"
        );
    }

    /// En la carpeta exclusiva la poda retira además el repo que `MODEL_REVISIONS` ya no
    /// fija, con su carpeta de `.locks`; conserva los repos fijados vivos, `xet` y el resto
    /// de `.locks`, y una segunda pasada no borra nada. En una raíz no exclusiva el mismo
    /// repo se conserva.
    #[test]
    fn prune_exclusive_root_removes_unpinned_repos() {
        const RETIRED: &str = "models--Qwen--Qwen3-TTS-12Hz-0.6B-CustomVoice";
        let root = scratch("setup-prune-unpinned");
        let (repo, revision) = avi_store::ModelStore::revision_of("qwen3-tts-0.6b-base")
            .expect("el modelo base tiene pin");
        let pinned = format!("models--{}", repo.replace('/', "--"));
        write_file(
            &root.join(RETIRED).join("snapshots").join("x").join("f"),
            "viejo",
        );
        write_file(&root.join(".locks").join(RETIRED).join("l"), "");
        write_file(
            &root
                .join(&pinned)
                .join("snapshots")
                .join(revision)
                .join("config.json"),
            "{}",
        );
        write_file(&root.join("xet").join("sentinel"), "caché global");
        write_file(&root.join(".locks").join("sentinel"), "locks globales");

        // Raíz no exclusiva: el repo no fijado se conserva.
        let shared = prune_obsolete_at(&root, false);
        assert!(shared.removed.is_empty(), "{:?}", shared.removed);
        assert!(root.join(RETIRED).is_dir());

        let outcome = prune_obsolete_at(&root, true);
        assert_eq!(outcome.removed, vec![RETIRED.to_string()]);
        assert!(outcome.is_clean(), "sin fallos: {:?}", outcome.failures);
        assert!(!root.join(RETIRED).exists(), "el repo retirado se va");
        assert!(
            !root.join(".locks").join(RETIRED).exists(),
            "y su carpeta de locks"
        );
        assert!(
            root.join(&pinned).join("snapshots").join(revision).is_dir(),
            "el repo fijado vivo se queda"
        );
        assert!(
            root.join("xet").join("sentinel").is_file(),
            "`xet` se queda"
        );
        assert!(
            root.join(".locks").join("sentinel").is_file(),
            "y el resto de `.locks`"
        );

        let again = prune_obsolete_at(&root, true);
        assert!(again.removed.is_empty() && again.is_clean(), "idempotente");
    }
}
