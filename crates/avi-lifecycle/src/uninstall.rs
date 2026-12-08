// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! `self uninstall`: los nueve pasos, en orden, sobre la instalación
//! registrada y no sobre la posición del ejecutable.
//!
//! Tres reglas la gobiernan:
//!
//! - Nunca borra el **directorio padre del ejecutable** por ser el padre: el directorio
//!   de programa se decide por la regla de [`program_dir_is_removable`]. Lanzado desde
//!   el árbol de desarrollo, el padre sería `target/debug`, un directorio del
//!   repositorio.
//! - La integración de `PATH` en Windows conserva el tipo y la forma del valor
//!   (`%VAR%` no se aplana a la ruta expandida), y la reversión exacta se deriva del
//!   recibo.
//! - La parada del daemon, la lectura del pidfile y el borrado diferido de Windows
//!   comparten una sola regla, la del módulo [`crate::daemon_stop`].
//!
//! **Sobre qué actúa.** Sobre la instalación registrada, sea cual sea la
//! copia del binario que invoque el comando. Las raíces efectivas salen del recibo
//! ([`Roots::from_receipt`](crate::cleanup::Roots::from_receipt)), de modo que
//! desinstalar funciona aunque `AVI_DATA_DIR` o `AVI_CACHE_DIR` ya no estén
//! definidas.
//!
//! **La regla del directorio de programa** gobierna el borrado del directorio de
//! programa y por eso tiene su propia función pública ([`program_dir_is_removable`]):
//! el directorio de programa solo se borra si contiene el recibo o el ejecutable, y
//! nunca si es la raíz de una unidad, `$HOME`, un ancestro de `$HOME` o una de las
//! otras raíces del producto. Ni una variable de reubicación ni un recibo manipulado
//! pueden ampliar el alcance. Se aplica en [`compose_plan`] y no solo al ejecutar el
//! borrado: el plan no puede prometer un directorio que la ejecución real conservaría,
//! así que cuando la regla lo rechaza entra como `preserved`.
//!
//! **Idempotencia**: sin recibo de instalación, éxito con `not_installed` y sin
//! adoptar ni modificar las raíces convencionales del perfil.
//! **Residuo**: cero dentro de las raíces de propiedad exclusiva, y
//! lo compartido que no se borra se informa.

use crate::channel::Channel;
use crate::cleanup::{self, Category, DeletionPlan, Roots};
use crate::confirm::{self, Confirmation, Decision, Kind, PlanEntry};
use crate::daemon_stop::{self, ProcessControl};
use crate::ownership;
use crate::path_unix;
use crate::receipt::{self, InstallReceipt, PathIntegration};
use crate::recovery::SweepPreview;
use crate::removal::PathRemover;
use crate::LifecycleError;
use avi_process::Scheduling;
use avi_term::progress::PhaseProgress;
use avi_term::stage;
use std::path::{Path, PathBuf};

/// Comando de Homebrew que sustituye a la desinstalación de la copia del Cask,
/// que se detecta nada más empezar.
pub const HOMEBREW_UNINSTALL: &str = "brew uninstall --cask --zap ai-voice-interconnector";

/// Opciones de `self uninstall`. El parseo se queda en el binario, que es quien ve
/// los argumentos.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    /// `--keep-data`: conserva modelos, voces y habla sintetizada.
    pub keep_data: bool,
    /// `--dry-run`: imprime el plan y no modifica el disco.
    pub dry_run: bool,
    /// `--yes`: omite la confirmación destructiva.
    pub assume_yes: bool,
}

/// Borrado del directorio de programa cuando el ejecutable en uso puede estar dentro.
///
/// El mecanismo de borrado es el único del ciclo, [`PathRemover`]; este rasgo solo
/// añade la pregunta sobre el proceso que la política del programa en uso necesita.
/// Lo que es del motor es la **decisión**: cuándo se borra ya y cuándo se programa, y
/// que el resultado difiera (`uninstalled` contra `removal_scheduled`). En el caso
/// diferido el destino programado es el directorio de programa o, si vive dentro de
/// contenedores que quedarían vacíos, el más externo de ellos.
pub trait ProgramDirRemover: PathRemover {
    /// `true` si el ejecutable en uso está dentro de `program_dir`, que es el caso en
    /// que el borrado directo es imposible en Windows. `Err` si no puede determinarse
    /// (por ejemplo, no se resuelve la ruta del ejecutable o del directorio): no se
    /// supone ninguna de las dos respuestas.
    fn exe_lives_inside(&self, program_dir: &Path) -> anyhow::Result<bool>;
}

/// Plan que se compone antes de la confirmación destructiva.
///
/// El estado **no** se recalcula: sale del planificador de `cleanup`, con **una**
/// diferencia deliberada —sin `--keep-data` el destino es la raíz de datos entera y no
/// la lista de categorías, porque al desinstalar desaparece el programa y con él las
/// voces de fábrica—. Dos alcances implementados por separado divergirían en cuanto
/// uno cambiara, así que la desviación se aplica una sola vez, en [`compose_plan`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Estado de usuario: con `--keep-data`, el plan de `cleanup --all` filtrado; sin
    /// él, la raíz de datos entera.
    pub state: DeletionPlan,
    /// Directorio de programa con su tamaño, que es un destino propio de la
    /// desinstalación.
    pub program_dir: Option<PlanEntry>,
    /// Lo que se conserva a propósito, con el motivo: recursos compartidos y, si la regla
    /// del directorio de programa lo impide, el propio directorio.
    pub preserved: Vec<Preserved>,
    /// Cómo se revierte la integración de `PATH` según el recibo. Es una acción del plan y
    /// no un recurso conservado: el enlace, el bloque del perfil o la entrada del registro
    /// se **retiran**, y anunciarlos como «no se tocará» diría lo contrario.
    pub path_revert: Vec<PathRevert>,
    /// Destino del plan que se lleva el directorio de programa cuando la regla de
    /// [`program_dir_is_removable`] le impide borrarlo por su cuenta. Va en el plan porque
    /// cambia lo que el comando afirma: si el directorio de programa vive dentro de una
    /// raíz que el propio plan borra —típico, con `AVI_INSTALL_DIR` dentro de la raíz de
    /// datos— entonces **sí** se borra, y anunciarlo como conservado afirmaría una
    /// preservación que la operación no cumple. Con `None` y `program_dir` a `None`, la
    /// regla lo preserva de verdad.
    pub program_dir_swallowed_by: Option<PathBuf>,
    /// Versión del recibo, con la que el plan enlaza la documentación de cómo borrar los
    /// datos que el sistema operativo guarda por su cuenta. `None` sin recibo: sin versión
    /// no hay documentación a la que enlazar, y el plan no lleva el aviso.
    pub docs_version: Option<String>,
}

impl Plan {
    /// Entradas con tamaños que hay que listar antes de una operación destructiva.
    pub fn entries(&self) -> Vec<PlanEntry> {
        let mut out: Vec<PlanEntry> = self
            .state
            .targets
            .iter()
            .map(|t| PlanEntry {
                path: t.path.clone(),
                size: Some(t.size),
            })
            .collect();
        out.extend(self.state.ownership.prune.iter().map(|path| PlanEntry {
            path: path.clone(),
            size: None,
        }));
        if let Some(program_dir) = &self.program_dir {
            out.push(program_dir.clone());
        }
        out
    }
}

/// Recurso compartido que la operación deja intacto a propósito, con su motivo.
pub type Preserved = cleanup::Preserved;

/// Una reversión de la integración de `PATH`: qué se retira y dónde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathRevert {
    /// Enlace, archivo de perfil o, en Windows, la entrada que se retira del `PATH` de
    /// usuario (la ruta del directorio de programa).
    pub target: PathBuf,
    /// Qué se hace con él, hasta antes de la ruta.
    pub action: &'static str,
    /// Lo que sigue a la ruta en la frase, vacío si nada.
    pub after: &'static str,
}

impl std::fmt::Display for PathRevert {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "PATH: {} {}{}.",
            self.action,
            self.target.display(),
            self.after
        )
    }
}

/// Estado de partida de la operación, tal como lo ve el binario.
pub struct Env<'a> {
    /// Raíces efectivas sobre las que se opera. Las resuelve el binario con
    /// [`Roots::from_receipt`], que es donde el recibo manda sobre las variables de
    /// entorno: van como dato para que la operación sea una función de sus entradas y
    /// para que las pruebas aisladas puedan apartarlas a temporales.
    pub roots: Roots,
    /// Recibo de la instalación registrada, si lo hay. `None` es el caso
    /// `not_installed`.
    pub receipt: Option<&'a InstallReceipt>,
    /// Canal de la copia que se está ejecutando, que decide si la operación puede
    /// actuar.
    pub channel: Channel,
    /// Directorio de programa **registrado**, que es sobre el que se opera y no sobre
    /// la posición del ejecutable.
    pub program_dir: PathBuf,
    /// Dirección del protocolo de parada, con el mismo override que el resto del
    /// producto.
    pub daemon_addr: String,
    /// `$HOME` del usuario.
    ///
    /// Va como dato y no se lee del entorno porque los bloques delimitados del `PATH`
    /// se escribieron con el `$HOME` **de aquel momento**: `remove_block` reconstruye el
    /// texto del bloque para compararlo, y con el `$HOME` equivocado no lo quitaría. El
    /// llamador lo pasa porque es quien sabe cuál es —en producción, el mismo que usan
    /// las rutas del producto—.
    pub home: PathBuf,
}

/// Cómo se borró el directorio de programa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removal {
    /// Borrado ya, de forma síncrona.
    Now,
    /// Programado para cuando termine el proceso en curso, como exige Windows con el
    /// ejecutable en uso.
    Scheduled {
        /// Ruta que borrará el limpiador.
        target: PathBuf,
        /// Cómo quedó el limpiador respecto al proceso anfitrión.
        scheduling: Scheduling,
    },
}

/// Desenlace de `self uninstall`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// `uninstalled`, `removal_scheduled`, `not_installed`, `cancelled` o `planned`
    /// (simulacro).
    pub status: &'static str,
    /// Rutas borradas en esta ejecución, incluido el directorio de programa; vacío
    /// en el simulacro.
    pub removed: Vec<String>,
    /// Recibo del plan anunciado: lo que la simulación y la ejecución real
    /// borrarían, salido de [`compose_plan`].
    pub planned: Vec<String>,
    /// Del barrido transversal.
    pub swept: Vec<String>,
    /// Lo que no se pudo borrar.
    pub kept: Vec<String>,
    /// Recursos compartidos que se conservan, con el motivo.
    pub preserved: Vec<Preserved>,
    /// `true` si se invirtió algo de la integración de `PATH`.
    ///
    /// Lo publica el mismo predicado en las dos ramas
    /// ([`path_would_be_reverted`](fn@path_would_be_reverted)), consultado **antes** de
    /// revertir: la marca `modify_path` del recibo dice que se integró el `PATH`, no que
    /// quede algo que revertir, y un plan que afirmara lo contrario sería un plan que
    /// miente.
    pub path_reverted: bool,
    /// `true` si el directorio de programa se borró de verdad; `false` si quedó
    /// programado para después de salir, o si la regla del directorio de programa lo
    /// impidió.
    pub program_dir_removed: bool,
    /// Mensaje (ruta y causa) si no se pudo borrar ni programar el directorio de
    /// programa. La exclusión por la regla del directorio de programa no cuenta: es
    /// preservación deliberada.
    pub program_dir_kept: Option<String>,
    pub dry_run: bool,
    pub daemon_was_running: bool,
    pub failed: Vec<String>,
    /// Plan legible de la simulación, una línea por elemento, para que el binario
    /// lo escriba por stdout. Vacío fuera de la simulación.
    pub plan_lines: Vec<String>,
}

impl Outcome {
    /// `reason` de contrato y código de salida del éxito parcial, y `None` en cualquier
    /// otro desenlace.
    ///
    /// Es éxito parcial con código propio: el resto de la desinstalación se completó y
    /// quedaron rutas sin borrar. Si entre ellas está el directorio de programa (no se
    /// pudo borrarlo ni programar su borrado) el `reason` es `program_dir_kept`, que
    /// tiene prioridad; si no, es `uninstall_incomplete`. La exclusión por la regla del
    /// directorio de programa no es un fallo sino preservación deliberada, así que no
    /// llega aquí. Quien cablea emite el envelope con este `reason` y sale por veredicto
    /// con su código, como hace `self install`.
    pub fn lifecycle_error(&self) -> Option<LifecycleError> {
        if let Some(detail) = &self.program_dir_kept {
            return Some(LifecycleError::program_dir_kept(format!(
                "el resto de la desinstalación se completó, pero no se pudo borrar ni programar \
                 el borrado del directorio de programa ({detail}); bórralo a mano cuando ningún \
                 proceso lo use"
            )));
        }
        (!self.failed.is_empty()).then(|| {
            LifecycleError::uninstall_incomplete(format!(
                "No se pudo borrar {}.",
                avi_term::fmt::count(self.failed.len() as u64, "ruta", "rutas")
            ))
        })
    }
}

/// Ejecuta `self uninstall`.
///
/// El orden importa en dos momentos, que conviene dejar escritos: la recuperación y
/// el barrido ocurren **antes** de que se componga el plan, para que el plan que el
/// usuario ve y confirma sea el que queda; y la parada del daemon ocurre **después**
/// de la confirmación, de modo que un `daemon_stop_failed` no deja nada borrado, que
/// es lo que la operación exige.
pub async fn run(
    env: &Env<'_>,
    options: &Options,
    remover: &dyn ProgramDirRemover,
    control: &dyn ProcessControl,
) -> anyhow::Result<Outcome> {
    // ── El canal decide si se puede actuar; luego, recuperación y bloqueo ─
    if env.channel == Channel::Homebrew {
        return Err(LifecycleError::new(
            "externally_managed",
            format!(
                "esta copia la gestiona Homebrew: ejecuta `{HOMEBREW_UNINSTALL}`, y \
                 `cleanup --all` para el estado de usuario"
            ),
        )
        .into());
    }

    let receipt = env.receipt;
    let roots = &env.roots;
    let program_dir = env.program_dir.clone();

    // Sin recibo, esta copia no está registrada: no se adoptan ni borran las raíces
    // convencionales del usuario, aunque contengan datos de otra instalación.
    if receipt.is_none() {
        return Ok(Outcome {
            status: "not_installed",
            ..Outcome::default()
        });
    }

    // ── `--dry-run`: plan impreso, disco intacto ──────────────────────────
    // Antes del bloqueo a propósito: tomar el bloqueo crea el archivo, y una
    // simulación que deja un archivo detrás no es una simulación.
    if options.dry_run {
        return Ok(simulate(roots, receipt, &program_dir, &env.home, options));
    }

    // Ninguna operación pide elevación.
    let report = crate::privileges::ensure_per_user()?;
    if let Some(warning) = report.warning {
        avi_term::line::warn(warning);
    }
    let lock = crate::lock::acquire_exclusive(&roots.program_dir)?;
    let recovery = crate::recovery::recover(roots.recovery_roots())?;

    // ── Plan ──────────────────────────────────────────────────────────────
    let plan = compose_plan(roots, receipt, &program_dir, options);
    let entries = plan.entries();
    // El recibo del plan, que el desenlace publica para comparar el simulacro con
    // la ejecución real.
    let planned: Vec<String> = entries
        .iter()
        .map(|e| e.path.display().to_string())
        .collect();

    // ── Recorrido ─────────────────────────────────────────────────────────────────
    // Una sola fase: la parada del daemon solo si había uno activo, y los cuatro
    // pasos de borrado. Se mira el daemon antes de declarar para que N quede fijo.
    let daemon_active = daemon_stop::is_active(&roots.data_dir, &env.daemon_addr, control).await;
    let mut stages = Vec::new();
    if daemon_active {
        stages.push(&stage::STOPPING);
    }
    stages.extend([
        &stage::STATE,
        &stage::PATH_REVERT,
        &stage::PROGRAM,
        &stage::LOCKS,
    ]);
    avi_term::report::declare(avi_term::report::Pipeline::new(vec![
        avi_term::report::PhaseSpec {
            id: "uninstall",
            title: "Desinstalación",
            stages,
        },
    ]));

    // ── Confirmación destructiva, fuera del reloj del comando ────────────
    let summary = plan_lines(&plan, options, None);
    let decision = confirm(&summary, options)?;
    if decision == Decision::Cancelled {
        avi_term::line::special_closing(Kind::Destructive.cancelled_closing());
        return Ok(Outcome {
            status: "cancelled",
            planned,
            preserved: plan.preserved,
            ..Outcome::default()
        });
    }

    // El indicador nace tras la confirmación destructiva: ni `--dry-run` ni la
    // cancelación emiten progreso.
    //
    // El cierre es **explícito** y vive fuera del bloque de trabajo: `close`
    // consume el indicador, así que cerrarlo dentro de un `map_err` lo
    // consumiría en una rama que puede no ejecutarse.
    let progress = PhaseProgress::new();
    let work: anyhow::Result<_> = async {
        // ── Parar el daemon; si falla, `daemon_stop_failed` sin borrar nada ──
        // La etapa solo existe si había un daemon activo; la parada se hace igual.
        if daemon_active {
            progress.phase(&stage::STOPPING);
        }
        let daemon =
            daemon_stop::stop_announcing(&roots.data_dir, &env.daemon_addr, control, &|| {
                progress.phase(&stage::DRAINING)
            })
            .await;
        daemon_stop::require_stopped(&daemon)?;
        if daemon_active {
            progress.end_stage();
        }
        if daemon.was_running {
            avi_term::line::warn(
                "El daemon estaba en marcha y se detuvo; vuelve a iniciarlo con \
                 `ai-voice-interconnector daemon start`",
            );
        }

        let mut removed = Vec::new();
        let mut failed = Vec::new();

        // ── Borrar el estado: la raíz de datos entera salvo `--keep-data` ─
        progress.phase(&stage::STATE);
        let report = ownership::execute(&roots.ownership_tree(), &plan.state.ownership);
        removed.extend(report.removed.iter().map(|p| p.display().to_string()));
        removed.extend(report.pruned.iter().map(|p| p.display().to_string()));
        let step_failures: Vec<String> = report
            .failed
            .iter()
            .map(|(path, e)| format!("No se pudo borrar {}: {e}", path.display()))
            .collect();
        failed.extend(
            report
                .failed
                .iter()
                .map(|(path, _)| path.display().to_string()),
        );
        close_step(&progress, &step_failures);

        // ── Revertir el `PATH` exactamente según el recibo ───────────────
        // El valor que se publica sale del mismo predicado que usa el simulacro, y se
        // consulta **antes** de revertir: después no quedaría nada que prever, y la
        // reversión —que sí se hace, y siempre— es la que decide qué se tocó.
        progress.phase(&stage::PATH_REVERT);
        let path_pending = path_would_be_reverted(receipt, &env.home);
        let revert_report = revert_path(receipt, &env.home);
        let step_failures: Vec<String> = revert_report
            .failures
            .iter()
            .map(|failure| format!("No se pudo revertir el PATH: {failure}"))
            .collect();
        failed.extend(revert_report.failures.iter().cloned());
        close_step(&progress, &step_failures);
        let path_reverted = revert_report.touched && path_pending;

        // ── Borrar el directorio de programa según la regla de borrado ───
        // La decisión no se vuelve a tomar aquí: sale del plan, que ya la aplicó al
        // componerse. `program_dir` solo es destino si la regla del directorio de
        // programa lo permite, y esa regla exige recibo o ejecutable **dentro** del
        // directorio, así que ser destino implica que el directorio existe.
        // Los contenedores del árbol que solo retienen el programa y sus archivos de
        // bloqueo se planifican aquí, sobre el disco ya sin estado: el estado se borró
        // antes y no pudo podarlos porque el programa seguía dentro.
        progress.phase(&stage::PROGRAM);
        let tree = roots.ownership_tree();
        let tail = if plan.program_dir.is_some() {
            ownership::plan(&tree, &program_departing(&program_dir))
        } else {
            ownership::Plan::default()
        };
        let mut program_dir_kept = None;
        let mut step_failures = Vec::new();
        let mut scheduled_warning = None;
        let (program_dir_removed, status) = if plan.program_dir.is_some() {
            // El borrado del programa puede tardar: el contador avanza mientras
            // dura.
            match progress.while_running(|| remove_program_dir(remover, &program_dir, &tail)) {
                Ok(Removal::Now) => {
                    removed.push(program_dir.display().to_string());
                    (true, "uninstalled")
                }
                Ok(Removal::Scheduled { target, scheduling }) => {
                    scheduled_warning = Some(scheduled_program_message(&target, scheduling));
                    (false, "removal_scheduled")
                }
                Err(e) => {
                    step_failures.push(format!("No se pudo borrar {}: {e}", program_dir.display()));
                    failed.push(program_dir.display().to_string());
                    program_dir_kept = Some(format!("{}: {e}", program_dir.display()));
                    (false, "uninstalled")
                }
            }
        } else {
            // Sin destino propio: o la regla lo conserva, y el plan ya lo anunció una vez
            // como `preserved`, o un destino del plan se lo lleva y el destino que lo hace
            // ya está en `removed` si lo consiguió.
            (false, "uninstalled")
        };
        close_step(&progress, &step_failures);
        // El aviso del borrado diferido va debajo de la etapa ya cerrada.
        if let Some(message) = scheduled_warning {
            avi_term::line::warn(message);
        }

        // ── Borrar el archivo de bloqueo y la compuerta ───────────────────
        // Viven en el hermano del directorio de programa, así que se borran también cuando
        // ese quedó programado: el bloqueo es del ciclo de vida, no del directorio.
        // Es el último paso con efectos y se hace con el bloqueo aún tomado. En Unix la
        // verificación de inodo de cada toma hace seguro el borrado: quien abrió el
        // fichero antes de desvincularlo y lo bloquea después ve que su inodo ya no es
        // el de la ruta y falla. En Windows los ficheros se abren sin permitir su
        // borrado, así que `remove_files` suelta primero los descriptores propios; si otro
        // proceso los abrió en ese instante, el borrado falla y el fichero se queda, sin
        // consecuencias (su dueño bloquea el fichero que está en la ruta). Un fallo se
        // informa como cualquier otro resto que no se pudo borrar.
        progress.phase(&stage::LOCKS);
        let mut step_failures = Vec::new();
        for (path, error) in lock.remove_files() {
            step_failures.push(format!("No se pudo borrar {}: {error}", path.display()));
            failed.push(path.display().to_string());
        }

        // Con el programa ya retirado y sin archivos de bloqueo, se podan los contenedores
        // que solo los retenían. En el borrado diferido el programa sigue en disco y los
        // poda el limpiador, que recibió el contenedor más externo como destino. Sus
        // fallos cuentan para esta etapa, que es la que está abierta.
        if program_dir_removed {
            let report = ownership::execute(&tree, &tail);
            removed.extend(report.pruned.iter().map(|p| p.display().to_string()));
            for (path, e) in &report.failed {
                step_failures.push(format!("No se pudo borrar {}: {e}", path.display()));
                failed.push(path.display().to_string());
            }
        }
        close_step(&progress, &step_failures);

        Ok((
            daemon,
            removed,
            failed,
            status,
            path_reverted,
            program_dir_removed,
            program_dir_kept,
        ))
    }
    .await;
    let (daemon, removed, failed, status, path_reverted, program_dir_removed, program_dir_kept) =
        match work {
            Ok(done) => done,
            Err(e) => {
                progress.fail();
                return Err(e);
            }
        };
    // Los pasos 6 a 9 no abortan, solo recogen: el cierre lo decide `failed`. Con
    // fallos, cada etapa afectada ya quedó `✗` con sus avisos debajo y el cierre lo
    // escribe quien convierte el desenlace en error.
    if failed.is_empty() {
        progress.finish("Desinstalación completada", &[]);
    } else {
        progress.close();
    }

    Ok(Outcome {
        status,
        removed,
        planned,
        swept: recovery
            .removed()
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        kept: recovery
            .kept
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        preserved: plan.preserved,
        path_reverted,
        program_dir_removed,
        program_dir_kept,
        dry_run: false,
        daemon_was_running: daemon.was_running,
        failed,
        plan_lines: Vec::new(),
    })
}

/// Cierra la etapa en curso de un paso de borrado: sin fallos, la termina; con
/// fallos, la marca `✗` y escribe un aviso por fallo debajo de su línea.
fn close_step(progress: &PhaseProgress, failures: &[String]) {
    if failures.is_empty() {
        progress.end_stage();
    } else {
        progress.fail_current();
        for failure in failures {
            avi_term::line::warn(failure);
        }
    }
}

/// Compone el plan que se muestra antes de la confirmación destructiva.
///
/// El estado se compone con el planificador de `cleanup` y no con un segundo alcance en
/// paralelo: dos implementaciones de un mismo alcance divergirían en cuanto una cambiara.
/// Hay **una** diferencia deliberada, y es la protección de las voces de fábrica:
///
/// `cleanup --all` no borra `voices/default` porque va embebida en
/// el binario y el programa sigue instalado: si se borran, `setup` las vuelve a
/// materializar. En una desinstalación el programa **desaparece**, así que dejarlas
/// sería residuo dentro de una raíz de propiedad exclusiva, y la desinstalación no deja
/// residuo ahí. Por eso, sin `--keep-data`, el destino del estado es la raíz de datos
/// **entera** —que se puede borrar entera porque es exclusiva del producto— en vez de la
/// lista de categorías. Con `--keep-data` sí se aplica el plan de `cleanup --all`
/// filtrado, que es lo coherente: el usuario ha pedido conservar el estado.
///
/// El directorio de programa es el otro destino, y lo decide [`program_dir_is_removable`]
/// —y lo decide aquí, no al ejecutar el borrado— porque es la misma regla la que gobierna
/// las dos ramas: si no lo permite, el plan lo anuncia como `preserved` en vez de
/// listarlo como destino, que es lo que la ejecución real hace al conservarlo.
pub fn compose_plan(
    roots: &Roots,
    receipt: Option<&InstallReceipt>,
    program_dir: &Path,
    options: &Options,
) -> Plan {
    let mut preserved = Vec::new();
    let mut targets = if options.keep_data {
        // `--keep-data` conserva **modelos, voces, sesiones y habla**, así que las cuatro
        // categorías de datos quedan fuera de la selección. De la de `cleanup --all`
        // solo se queda lo que es estado de ejecución: configuración, logs y pidfile.
        let (all, _) = cleanup::select(
            roots,
            &cleanup::Options {
                all: true,
                ..Default::default()
            },
        );
        for (path, reason) in [
            (
                roots.models_dir.clone(),
                "`--keep-data` conserva los modelos",
            ),
            (
                roots.data_dir.join("voices"),
                "`--keep-data` conserva las voces",
            ),
            (
                avi_shared::paths::sessions_dir_in(&roots.data_dir),
                "`--keep-data` conserva las sesiones",
            ),
            (
                roots.data_dir.join("speech"),
                "`--keep-data` conserva los audios sintetizados",
            ),
        ]
        .into_iter()
        .chain(
            roots
                .shared_models_dir
                .clone()
                .map(|shared| (shared, "`--keep-data` conserva los modelos")),
        ) {
            if path.exists() {
                preserved.push(Preserved { path, reason });
            }
        }
        all.into_iter()
            .filter(|t| {
                !matches!(
                    t.category,
                    Category::Model
                        | Category::Voices
                        | Category::Sessions
                        | Category::SyntheticSpeech
                )
            })
            .collect()
    } else {
        // Sin `--keep-data`: los modelos según la regla de recursos compartidos y la
        // hoja de datos entera.
        let (mut models, shared) = cleanup::select(
            roots,
            &cleanup::Options {
                model: true,
                ..Default::default()
            },
        );
        preserved = shared;
        models.extend(cleanup::scratch_target(roots));
        if roots.data_dir.is_dir() {
            models.push(cleanup::Target {
                path: roots.data_dir.clone(),
                category: Category::UserData,
                size: cleanup::path_size(&roots.data_dir),
            });
        }
        models
    };
    targets.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| a.path.cmp(&b.path))
    });
    // Si el directorio de programa se borra por su cuenta, sale del disco después del
    // estado, junto con sus archivos de bloqueo. Un contenedor del árbol que
    // solo lo retiene a él se prevé podado, y no se informa como ajeno.
    let departing = if program_dir_is_removable(roots, program_dir) && program_dir.is_dir() {
        program_departing(program_dir)
    } else {
        Vec::new()
    };
    let mut state = cleanup::finish(roots, targets, preserved, &departing);
    let mut preserved = std::mem::take(&mut state.preserved);
    let path_revert = receipt.map(describe_path_integration).unwrap_or_default();
    // La regla del directorio de programa gobierna el borrado, y el plan no puede
    // prometer lo que ella impide: un directorio de programa dentro de una raíz del
    // producto, de `$HOME` o de una unidad no se borraría por su cuenta, así que no
    // entra como destino. Pero la regla dice «no lo borro yo», no «no se borra»: si el directorio vive dentro de una raíz que
    // este mismo plan borra, la operación se lo lleva igual, y anunciarlo como
    // conservado afirmaría una preservación que la operación no cumple. La pregunta
    // que decide es de cobertura —¿lo recorre ya algún destino?— y se responde sobre
    // los destinos del plan, no sobre las reglas. La decisión vive en el planificador
    // del que salen las dos ramas —simulacro y ejecución real— para que `--dry-run` no
    // anuncie más de lo que la operación hace.
    let (program_dir_entry, program_dir_swallowed_by) =
        if program_dir_is_removable(roots, program_dir) {
            (
                program_dir.is_dir().then(|| PlanEntry::of(program_dir)),
                None,
            )
        } else if let Some(swallower) = target_covering(&state.targets, program_dir) {
            (None, Some(swallower))
        } else {
            // Solo se anuncia lo que existe: un directorio de programa ausente no
            // se conserva, simplemente no está.
            if program_dir.is_dir() {
                preserved.push(Preserved {
                    path: program_dir.to_path_buf(),
                    reason: PROGRAM_DIR_PRESERVED_REASON,
                });
            }
            (None, None)
        };
    Plan {
        state,
        program_dir: program_dir_entry,
        preserved,
        path_revert,
        program_dir_swallowed_by,
        docs_version: receipt.map(|r| r.version.clone()),
    }
}

/// Rutas que salen del disco con el directorio de programa: él mismo y el archivo de
/// bloqueo y la compuerta, que viven en su hermano.
fn program_departing(program_dir: &Path) -> Vec<PathBuf> {
    vec![
        program_dir.to_path_buf(),
        crate::lock::lock_path_for(program_dir),
        crate::lock::gate_path_for(program_dir),
    ]
}

/// Destino del plan que contiene —o es— el directorio de programa, si alguno lo
/// contiene.
///
/// Es la pregunta de cobertura que decide si se preserva o no: la regla impide borrar
/// el directorio de programa cuando vive dentro de una raíz del producto, y casi
/// siempre esa raíz es un destino del propio plan.
fn target_covering(targets: &[cleanup::Target], program_dir: &Path) -> Option<PathBuf> {
    let key = crate::canonical_path_key(program_dir);
    targets
        .iter()
        .find(|t| is_same_or_descendant(&key, &crate::canonical_path_key(&t.path)))
        .map(|t| t.path.clone())
}

/// Las reversiones de la integración de `PATH` que el recibo registra, como acciones del
/// plan.
fn describe_path_integration(receipt: &InstallReceipt) -> Vec<PathRevert> {
    if !receipt.path_integration.modify_path {
        return Vec::new();
    }
    let integration: &PathIntegration = &receipt.path_integration;
    let mut out = Vec::new();
    if let Some(symlink) = &integration.symlink {
        out.push(PathRevert {
            target: symlink.clone(),
            action: "se quitará el enlace",
            after: "",
        });
    }
    for block in integration.profile_blocks.iter().flatten() {
        out.push(PathRevert {
            target: block.clone(),
            action: "se quitará el bloque que añadió la instalación en",
            after: ", sin borrar el archivo",
        });
    }
    if let Some(entry) = &integration.registry_entry {
        out.push(PathRevert {
            target: entry.clone(),
            action: "se quitará la entrada",
            after: " del PATH de tu usuario",
        });
    }
    out
}

/// La simulación.
///
/// Es el mismo plan que la ejecución real, serializado con `status: "planned"`: el
/// recibo (`planned`) sale de [`compose_plan`] y `removed` va vacío porque no se
/// borra nada, el barrido va separado en `swept` como en la ejecución, y `path_reverted` es lo que
/// [`path_would_be_reverted`] prevé que se revertiría —el mismo predicado que gobierna
/// ese valor en la ejecución real—, sin tocar el disco. Nunca pide confirmación: es de
/// solo lectura y `cancelled` no existe en el simulacro.
///
/// `home` va como parámetro y no se deduce de `roots` por el motivo que explica
/// [`Env::home`]: los bloques delimitados se escribieron con el `$HOME` de aquel momento
/// y compararlos contra otro no los encontraría.
pub fn simulate(
    roots: &Roots,
    receipt: Option<&InstallReceipt>,
    program_dir: &Path,
    home: &Path,
    options: &Options,
) -> Outcome {
    let plan = compose_plan(roots, receipt, program_dir, options);
    let preview = crate::recovery::preview(roots.recovery_roots());
    // El plan es el resultado de la simulación: no se escribe aquí, lo devuelve
    // el desenlace para que el binario lo imprima por stdout o lo meta en el
    // envelope.
    let plan_lines = plan_lines(&plan, options, Some(&preview));
    // `planned` es el plan: las entradas, en el orden del plan; `swept` es el
    // barrido transversal previsto, separado en las dos ramas para que la
    // simulación y la ejecución real se puedan comparar. Una simulación no borra
    // nada, así que `removed` va vacío.
    let planned: Vec<String> = plan
        .entries()
        .iter()
        .map(|e| e.path.display().to_string())
        .collect();
    Outcome {
        status: "planned",
        removed: Vec::new(),
        planned,
        swept: preview
            .all()
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        kept: preview
            .undecided()
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        preserved: plan.preserved,
        path_reverted: path_would_be_reverted(receipt, home),
        program_dir_removed: false,
        program_dir_kept: None,
        dry_run: true,
        daemon_was_running: false,
        failed: Vec::new(),
        plan_lines,
    }
}

/// Plan legible: la única composición del plan de `self uninstall`, que imprimen
/// igual la simulación y la confirmación previa. Cada entrada del plan aparece
/// una vez, con la categoría de su destino cuando la tiene y su tamaño cuando
/// existe; después, el barrido que se haría (solo en la simulación, que recibe
/// `preview`), la reversión del `PATH` y lo que se conserva.
fn plan_lines(plan: &Plan, options: &Options, preview: Option<&SweepPreview>) -> Vec<String> {
    let mut out = vec![format!(
        "Se desinstalará {}{}.",
        crate::APP_NAME,
        if options.keep_data {
            ", conservando los modelos, las voces y los audios sintetizados"
        } else {
            ", incluido el estado de usuario"
        }
    )];
    let entries = plan.entries();
    out.push(format!(
        "{} a tocar y {}:",
        avi_term::fmt::count(entries.len() as u64, "ruta", "rutas"),
        avi_term::fmt::count(
            plan.preserved.len() as u64,
            "ruta conservada",
            "rutas conservadas"
        )
    ));
    for entry in &entries {
        // Toda ruta sale con su etiqueta: la categoría del destino, `programa`
        // para el directorio de programa y `carpeta vacía` para los
        // contenedores que quedan vacíos y se podan.
        let is_program_dir = plan
            .program_dir
            .as_ref()
            .is_some_and(|program_dir| program_dir.path == entry.path);
        let category = match plan.state.targets.iter().find(|t| t.path == entry.path) {
            Some(target) => target.category.describe(),
            None if is_program_dir => "programa",
            None => "carpeta vacía",
        };
        let mut line = format!("  {category}: {}", entry.path.display());
        if let Some(size) = entry.size {
            line.push_str(&format!(" ({})", avi_term::fmt::bytes(size)));
        }
        out.push(line);
    }
    if let Some(preview) = preview {
        for path in preview.all() {
            out.push(format!("  barrido {}", path.display()));
        }
    }
    for revert in &plan.path_revert {
        out.push(format!("  {revert}"));
    }
    for item in &plan.preserved {
        out.push(format!(
            "  no se tocará {}: {}",
            item.path.display(),
            item.reason
        ));
    }
    if let Some(version) = &plan.docs_version {
        out.push(format!(
            "  no se tocará: los datos que el sistema operativo guarda por su cuenta (permisos, \
             reglas del firewall, preferencias de audio); cómo borrarlos: \
             https://github.com/{}/blob/v{version}/docs/CLI/commands/SELF.md#datos-del-sistema-operativo",
            crate::update_resolve::GITHUB_REPO
        ));
    }
    out
}

/// Aplica la confirmación destructiva.
fn confirm(summary: &[String], options: &Options) -> anyhow::Result<Decision> {
    let stdin = std::io::stdin();
    let mut entry = stdin.lock();
    let question = if options.keep_data {
        "¿Desinstalar el programa y borrar lo indicado, conservando tus datos?"
    } else {
        "¿Desinstalar el programa y borrar lo indicado?"
    };
    confirm::ask(
        &Confirmation {
            kind: Kind::Destructive,
            question,
            summary,
            entries: &[],
            assume_yes: options.assume_yes,
            stdin_is_terminal: std::io::IsTerminal::is_terminal(&stdin),
        },
        &mut entry,
        &mut std::io::stderr(),
    )
}

/// ¿Revertiría algo la reversión del `PATH`?
///
/// Es el predicado que gobierna `path_reverted` en **las dos ramas** —el simulacro y la
/// ejecución real—, y por eso no es `modify_path`: la marca del recibo dice que se
/// integró el `PATH`, no que quede algo que revertir. Un recibo con `modify_path: true` al
/// que ya no le queda enlace, bloque delimitado ni entrada de registro no invierte nada,
/// y un plan que afirmara lo contrario sería un plan que miente.
///
/// Solo lee. Delega en las mismas reglas que usa [`revert_path`] —el enlace solo si
/// apunta al directorio de programa, el bloque delimitado si está al final del perfil, la
/// entrada del registro con la comparación canónica—, pero sin escribir, y devuelve
/// exactamente lo que cada una de ellas tocaría: por eso el valor que publica el
/// simulacro es el mismo que publicaría la ejecución real.
pub fn path_would_be_reverted(receipt: Option<&InstallReceipt>, home: &Path) -> bool {
    let Some(receipt) = receipt else {
        return false;
    };
    if !receipt.path_integration.modify_path {
        return false;
    }
    let integration: &PathIntegration = &receipt.path_integration;
    let mut would = false;

    #[cfg(unix)]
    if let Some(symlink) = &integration.symlink {
        match executable_name(receipt) {
            Ok(name) => {
                let program_exe = receipt.install_dir.join(name);
                would |= matches!(
                    path_unix::classify_existing(symlink, &program_exe),
                    path_unix::Existing::Ours(_)
                );
            }
            // Un recibo sin el ejecutable no permite evaluar el enlace: la
            // ejecución real publicará el fallo, así que el plan no afirma que no
            // haya nada que revertir.
            Err(_) => would = true,
        }
    }
    if let Some(blocks) = &integration.profile_blocks {
        match receipt_bin_dir(receipt) {
            Ok(bin_dir) => {
                for block in blocks {
                    would |= block_would_be_removed(block, &bin_dir, home);
                }
            }
            // Sin el directorio del enlace no se puede evaluar: la ejecución real
            // lo intentará y publicará el fallo, así que el plan no afirma que no
            // haya nada que revertir.
            Err(_) => would |= !blocks.is_empty(),
        }
    }
    #[cfg(windows)]
    if let Some(entry) = &integration.registry_entry {
        would |= match crate::path_windows::read_path(crate::path_windows::ENV_SUBKEY) {
            Ok(actual) => crate::path_windows::plan_revert(actual.as_ref(), entry).changed,
            Err(_) => false,
        };
    }
    would
}

/// `true` si el bloque delimitado está al final del perfil, que es la única forma en que
/// [`path_unix::remove_block`] lo quitaría.
///
/// Reproduce su criterio —el sufijo exacto, con el separador que `append` pone delante o
/// sin él— sin escribir: el simulacro no puede tocar el disco.
fn block_would_be_removed(path: &Path, bin_dir: &Path, home: &Path) -> bool {
    let Ok(content) = std::fs::read_to_string(path) else {
        return false;
    };
    let block = path_unix::block_text(bin_dir, home);
    content.strip_suffix(&block).is_some()
        || content
            .strip_suffix(&format!("\n{block}"))
            .is_some_and(|before| !before.is_empty())
}

/// Revertir el `PATH` exactamente según el recibo.
///
/// Unix: el enlace, **solo si apunta al directorio de programa** —un enlace que apunta
/// a otro sitio pertenece a otra instalación y no se toca—, y los bloques delimitados
/// de los perfiles. Windows: la entrada del registro con comparación canónica, que
/// `path_windows` hace conservando el tipo del valor y propagando
/// `WM_SETTINGCHANGE`.
///
/// Devuelve si **tocó** algo, que no es lo mismo que la marca del recibo:
/// [`path_would_be_reverted`] es lo que responde a la pregunta de qué se va a revertir, y
/// la reversión del `PATH` lo consulta antes de tocar nada. Los fallos de cada
/// reversión no se tragan:
/// quedan en [`PathRevertReport::failures`], uno por resto que no se pudo revertir.
///
/// `--no-modify-path` dejó `modify_path: false` en el recibo: no hay nada que
/// revertir, y por eso el desenlace es «no tocó nada» y no un error.
pub fn revert_path(receipt: Option<&InstallReceipt>, home: &Path) -> PathRevertReport {
    let mut revert_report = PathRevertReport::default();
    let Some(receipt) = receipt else {
        return revert_report;
    };
    if !receipt.path_integration.modify_path {
        return revert_report;
    }
    let integration: &PathIntegration = &receipt.path_integration;
    let touched = &mut revert_report.touched;
    let failures = &mut revert_report.failures;

    // El enlace simbólico es un mecanismo de Unix: en Windows el recibo lo registra
    // como `null` y la integración es la entrada del registro de abajo.
    #[cfg(unix)]
    if let Some(symlink) = &integration.symlink {
        match executable_name(receipt) {
            Ok(name) => {
                let program_exe = receipt.install_dir.join(name);
                if path_unix::revert_symlink(symlink, &program_exe) {
                    *touched = true;
                }
            }
            Err(e) => failures.push(format!("{}: {e}", symlink.display())),
        }
    }
    if let Some(blocks) = &integration.profile_blocks {
        match receipt_bin_dir(receipt) {
            Ok(bin_dir) => {
                for block in blocks {
                    match path_unix::remove_block(block, &bin_dir, home) {
                        Ok(changed) => *touched |= changed,
                        Err(e) => failures.push(format!("{}: {e}", block.display())),
                    }
                }
            }
            Err(e) => {
                for block in blocks {
                    failures.push(format!(
                        "{}: no se pudo resolver el directorio del enlace: {e}",
                        block.display()
                    ));
                }
            }
        }
    }
    #[cfg(windows)]
    if let Some(entry) = &integration.registry_entry {
        match crate::path_windows::revert(crate::path_windows::ENV_SUBKEY, entry) {
            Ok(outcome) => *touched |= outcome.changed,
            Err(e) => failures.push(format!(
                "entrada del PATH en el registro de {}: {e}",
                crate::path_windows::ENV_SUBKEY
            )),
        }
    }
    revert_report
}

/// Resultado de [`revert_path`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PathRevertReport {
    /// Se invirtió algo de la integración de `PATH`.
    pub touched: bool,
    /// Restos de la integración que no se pudieron revertir, con su causa.
    pub failures: Vec<String>,
}

/// Nombre del ejecutable registrado, deducido del recibo.
///
/// Solo lo usa la reversión del enlace, que es un mecanismo de Unix; en Windows el
/// ejecutable no hace falta porque la reversión es la entrada del registro.
///
/// El recibo guarda las rutas de los archivos colocados y el ejecutable es el
/// único cuyo nombre lleva el de la aplicación; se busca entre ellos. Un recibo que
/// no lo lista no es válido para esta operación y es un error, no un nombre
/// supuesto. Deducirlo del recibo y no de `std::env::current_exe` es lo que permite
/// que la reversión apunte a la instalación registrada y no a la copia que invoca el
/// comando.
#[cfg(unix)]
fn executable_name(receipt: &InstallReceipt) -> Result<String, String> {
    receipt
        .files
        .iter()
        .find_map(|f| {
            let name = f.rsplit('/').next().unwrap_or(f);
            name.starts_with(crate::APP_NAME).then(|| name.to_string())
        })
        .ok_or_else(|| {
            format!(
                "el recibo no lista el ejecutable '{}' entre sus archivos",
                crate::APP_NAME
            )
        })
}

/// Nombre del ejecutable en la plataforma actual.
pub fn executable_name_default() -> String {
    if cfg!(windows) {
        format!("{}.exe", crate::APP_NAME)
    } else {
        crate::APP_NAME.to_string()
    }
}

/// Directorio del enlace que registró el recibo, deducido de la ruta del enlace.
///
/// Los bloques de perfil se escribieron con el `bin_dir` del momento de instalar, y
/// `remove_block` necesita exactamente ese valor para quitar el bloque: con el
/// `bin_dir` de hoy, un bloque escrito por una instalación anterior no se quitaría. El
/// recibo no lo guarda como campo propio —registra el enlace, no su
/// directorio—, así que se deduce de la ruta del enlace, que sí está.
///
/// Si el recibo no registra enlace se usa el de la convención de rutas, y que no
/// se pueda resolver es un error.
fn receipt_bin_dir(receipt: &InstallReceipt) -> std::io::Result<PathBuf> {
    match receipt
        .path_integration
        .symlink
        .as_ref()
        .and_then(|s| s.parent())
    {
        Some(parent) => Ok(parent.to_path_buf()),
        None => crate::bin_dir(),
    }
}

/// Motivo con el que se conserva el directorio de programa cuando
/// [`program_dir_is_removable`] lo rechaza.
///
/// Lo comparten las dos ramas: el plan lo anuncia como `preserved` y el borrado real lo
/// avisa por stderr, así que el motivo que ve el usuario es el mismo en el simulacro y
/// en la ejecución real.
pub const PROGRAM_DIR_PRESERVED_REASON: &str = "no se borra un directorio de programa sin \
                                        recibo ni ejecutable, ni uno que sea raíz del sistema \
                                        o del perfil";

/// ¿Se puede borrar este directorio de programa?
///
/// Exige las dos mitades de la regla. La positiva: el directorio contiene el recibo o
/// el ejecutable, que es lo que lo convierte *en* el directorio de programa y no en un
/// directorio cualquiera. La negativa: nunca es la raíz de una unidad, `$HOME`, un
/// ancestro de `$HOME` ni coincide con otra raíz del producto, de modo que ni una
/// variable de reubicación ni un recibo manipulado puedan ampliar el alcance.
/// Colgar del perfil no protege: el directorio de programa vive bajo `$HOME` en
/// todas las plataformas, así que esa pertenencia no puede rechazarlo; lo que
/// nunca puede ser es el propio `$HOME` o un ancestro suyo.
pub fn program_dir_is_removable(roots: &Roots, program_dir: &Path) -> bool {
    if program_dir.as_os_str().is_empty() {
        return false;
    }
    // Raíz de una unidad o del sistema: `/`, `C:\`, `\\servidor\recurso`.
    if program_dir.parent().is_none() {
        return false;
    }
    // Las comparaciones van por la **clave canónica**, que normaliza separadores a `\`
    // y minúsculas en las dos plataformas, así que el prefijo se busca con ese
    // separador y no con el de la ruta: comparar con `/` en Windows, o con `Path::
    // starts_with` en Unix —donde la clave es un único componente porque lleva `\`, no
    // `/`— desactivaría la regla justo donde más importa.
    let key = crate::canonical_path_key(program_dir);
    for protected in [
        roots.data_dir.as_path(),
        roots.models_dir.as_path(),
        roots.effective_models_dir(),
        roots.scratch_root.as_path(),
    ] {
        if protected.as_os_str().is_empty() {
            continue;
        }
        if is_same_or_descendant(&key, &crate::canonical_path_key(protected)) {
            return false;
        }
    }
    // `$HOME` o un ancestro suyo (`/`, `/home`, `C:\Users\ana`): borrarlo se lleva
    // el perfil entero. La igualdad se rechaza aquí porque el bucle de arriba ya no
    // cubre `$HOME` a propósito: el programa cuelga del perfil en todas las
    // plataformas y esa pertenencia no lo protege.
    if !roots.home.as_os_str().is_empty() {
        let home = crate::canonical_path_key(&roots.home);
        if home == key || is_same_or_descendant(&home, &key) {
            return false;
        }
    }
    // La parte positiva: el recibo o el ejecutable.
    receipt::receipt_path(program_dir).is_file()
        || program_dir.join(executable_name_default()).is_file()
}

/// Borra el directorio de programa, o lo programa si el ejecutable en uso
/// está dentro.
///
/// En el caso diferido el destino programado es el contenedor más externo de `tail` (el
/// que, retirado el programa y sus bloqueos, queda vacío) y, si no hay ninguno, el propio
/// programa. Es seguro porque `tail` solo poda un contenedor cuyo contenido restante es
/// el programa y contenedores a su vez vacíos: nunca hay entradas ajenas dentro.
fn remove_program_dir(
    remover: &dyn ProgramDirRemover,
    program_dir: &Path,
    tail: &ownership::Plan,
) -> anyhow::Result<Removal> {
    if !program_dir.is_dir() {
        return Ok(Removal::Now);
    }
    if remover.exe_lives_inside(program_dir)? {
        // Windows: el ejecutable en uso impide el borrado directo. Se pide el
        // limpiador propio (desacoplado si el anfitrión lo permite) con reintentos acotados; si no puede
        // programarse, el error sube y el directorio queda intacto: borrar aquí
        // sería un borrado parcial con el ejecutable en uso.
        let own = avi_process::current_owner_token()?;
        let target = tail.prune.last().map_or(program_dir, PathBuf::as_path);
        let scheduling = remover.schedule(target, &own)?;
        return Ok(Removal::Scheduled {
            target: target.to_path_buf(),
            scheduling,
        });
    }
    remover.remove_now(program_dir)?;
    Ok(Removal::Now)
}

/// Mensaje del borrado programado del directorio de programa. Si el limpiador
/// quedó dependiente del proceso anfitrión, añade qué hacer a mano: tras
/// desinstalar no hay una operación siguiente que recoja el resto.
fn scheduled_program_message(target: &Path, scheduling: Scheduling) -> String {
    let base = format!(
        "El directorio se borrará al terminar este proceso: {}",
        target.display()
    );
    match scheduling {
        Scheduling::Detached => base,
        Scheduling::Attached => format!(
            "{base}. El borrado depende del proceso que ejecuta el comando; si se cierra antes de terminar, borra esa ruta a mano."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_message_detached_has_no_manual_hint() {
        let msg = scheduled_program_message(Path::new("C:\\avi"), Scheduling::Detached);
        assert_eq!(
            msg,
            "El directorio se borrará al terminar este proceso: C:\\avi"
        );
    }

    #[test]
    fn scheduled_message_attached_asks_for_manual_removal() {
        let msg = scheduled_program_message(Path::new("C:\\avi"), Scheduling::Attached);
        assert!(msg.starts_with("El directorio se borrará al terminar este proceso: C:\\avi"));
        assert!(msg.contains("depende del proceso que ejecuta el comando"));
        assert!(msg.contains("borra esa ruta a mano"));
    }

    fn reason_of(outcome: &Outcome) -> Option<String> {
        outcome.lifecycle_error().map(|e| e.reason.to_string())
    }

    #[test]
    fn lifecycle_error_is_none_without_leftovers() {
        assert_eq!(reason_of(&Outcome::default()), None);
    }

    #[test]
    fn lifecycle_error_is_uninstall_incomplete_with_failed_paths() {
        let outcome = Outcome {
            failed: vec!["a".to_string(), "b".to_string()],
            ..Outcome::default()
        };
        assert_eq!(reason_of(&outcome).as_deref(), Some("uninstall_incomplete"));
    }

    #[test]
    fn program_dir_kept_wins_over_uninstall_incomplete() {
        let outcome = Outcome {
            failed: vec!["a".to_string()],
            program_dir_kept: Some("a: en uso".to_string()),
            ..Outcome::default()
        };
        assert_eq!(reason_of(&outcome).as_deref(), Some("program_dir_kept"));
    }
}

/// `true` si `key` es `ancestor` o cuelga de él, sobre claves canónicas.
///
/// El separador del prefijo es `\` porque es el que `canonical_path_key` produce en las
/// dos plataformas. Una clave vacía —la de la raíz, que `trim_matches` reduce a nada— no
/// es ancestro de nadie: sin esta guarda, `""` sería prefijo de todas.
fn is_same_or_descendant(key: &str, ancestor: &str) -> bool {
    if ancestor.is_empty() {
        return false;
    }
    key == ancestor || key.starts_with(&format!("{ancestor}\\"))
}

#[cfg(test)]
mod program_dir_rule_tests {
    //! El directorio de programa cuelga de `$HOME` en todas las plataformas, así que
    //! esa pertenencia no puede rechazarlo; lo que la regla impide es que sea el propio `$HOME`, un ancestro suyo u otra raíz.

    use super::*;
    use crate::test_support::{scratch, Scratch};

    fn sandbox(tag: &str) -> Scratch {
        scratch(&format!("uninstall-r2-{tag}"))
    }

    fn roots(home: &Path, program: &Path) -> Roots {
        Roots {
            program_dir: program.to_path_buf(),
            data_dir: home.join("data"),
            cache_container: home.join("cache"),
            app_container: None,
            models_dir: home.join("models"),
            scratch_root: home.join("temp"),
            bin_dir: home.join("bin"),
            home: home.to_path_buf(),
            shared_models_dir: None,
        }
    }

    fn with_receipt(program: &Path) {
        std::fs::create_dir_all(program).expect("se crea el programa");
        std::fs::write(receipt::receipt_path(program), "{}").expect("se escribe el recibo");
    }

    #[test]
    fn program_under_home_with_receipt_is_removable() {
        let root = sandbox("under-home");
        let home = root.join("home").join("ana");
        let program = home.join("programs").join("ai-voice-interconnector");
        with_receipt(&program);
        assert!(
            program_dir_is_removable(&roots(&home, &program), &program),
            "el caso real de todas las plataformas no puede rechazarse"
        );
    }

    #[test]
    fn home_as_program_dir_is_not_removable() {
        let root = sandbox("home-equal");
        let home = root.join("home").join("ana");
        with_receipt(&home);
        assert!(
            !program_dir_is_removable(&roots(&home, &home), &home),
            "el propio $HOME nunca es borrable"
        );
    }

    #[test]
    fn home_ancestor_is_not_removable() {
        let root = sandbox("ancestor");
        let home = root.join("home").join("ana");
        with_receipt(&root);
        assert!(
            !program_dir_is_removable(&roots(&home, &root), &root),
            "un ancestro de $HOME se llevaría el perfil"
        );
    }

    #[test]
    fn data_root_is_not_removable() {
        let root = sandbox("data");
        let home = root.join("home").join("ana");
        let data = home.join("data");
        with_receipt(&data);
        let r = roots(&home, &data);
        assert!(
            !program_dir_is_removable(&r, &data),
            "otra raíz del producto nunca es borrable"
        );
    }

    #[test]
    fn without_receipt_or_exe_is_not_removable() {
        let root = sandbox("no-receipt");
        let home = root.join("home").join("ana");
        let program = home.join("programs").join("ai-voice-interconnector");
        std::fs::create_dir_all(&program).expect("se crea el programa");
        assert!(
            !program_dir_is_removable(&roots(&home, &program), &program),
            "la mitad positiva exige recibo o ejecutable"
        );
    }

    /// El plan lista cada ruta una vez, la raíz de datos como `datos de usuario` y
    /// sin literales internos, y la simulación y la ejecución muestran el mismo.
    #[test]
    fn plan_lines_list_each_path_once_in_spanish() {
        let root = sandbox("plan-lines");
        let home = root.join("home").join("ana");
        let program = home.join("programs").join("ai-voice-interconnector");
        with_receipt(&program);
        crate::test_support::write_file(&home.join("data").join("voices").join("v.wav"), "voz");
        crate::test_support::write_file(&home.join("models").join("m.bin"), "pesos");
        let r = roots(&home, &program);
        let options = Options::default();

        let plan = compose_plan(&r, None, &program, &options);
        let lines = plan_lines(&plan, &options, None);
        for entry in plan.entries() {
            let shown = entry.path.display().to_string();
            assert_eq!(
                lines
                    .iter()
                    .filter(|l| l.contains(&shown) && !l.contains("no se tocará"))
                    .count(),
                1,
                "{shown}: {lines:?}"
            );
        }
        let data = r.data_dir.display().to_string();
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with(&format!("  datos de usuario: {data} ("))),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .all(|l| !l.contains("  config ") && !l.contains("  model ")),
            "{lines:?}"
        );

        let preview = crate::recovery::preview(r.recovery_roots());
        assert!(
            preview.all().is_empty(),
            "el sandbox no tiene nada que barrer"
        );
        assert_eq!(
            plan_lines(&plan, &options, Some(&preview)),
            plan_lines(&compose_plan(&r, None, &program, &options), &options, None),
            "la simulación y la ejecución muestran el mismo plan"
        );
        assert!(
            lines
                .iter()
                .all(|l| !l.contains("el sistema operativo guarda")),
            "sin recibo no hay versión a la que enlazar: {lines:?}"
        );
    }

    /// Con recibo, la última línea del plan avisa de lo que el sistema operativo conserva
    /// y enlaza la documentación de la versión instalada.
    #[test]
    fn plan_lines_end_with_the_operating_system_data_notice_when_there_is_a_receipt() {
        let root = sandbox("plan-lines-os-notice");
        let home = root.join("home").join("ana");
        let program = home.join("programs").join("ai-voice-interconnector");
        with_receipt(&program);
        let r = roots(&home, &program);
        let options = Options::default();
        let receipt = receipt::InstallReceipt::new(
            "9.9.9",
            "x86_64-unknown-linux-gnu",
            crate::channel::Channel::Script,
            &program,
            Vec::new(),
            receipt::PathIntegration::none(),
            receipt::Roots {
                data_dir: r.data_dir.clone(),
                cache_dir: r.cache_container.clone(),
            },
        );

        let plan = compose_plan(&r, Some(&receipt), &program, &options);
        let lines = plan_lines(&plan, &options, None);
        assert_eq!(
            lines.last().unwrap(),
            "  no se tocará: los datos que el sistema operativo guarda por su cuenta (permisos, \
             reglas del firewall, preferencias de audio); cómo borrarlos: \
             https://github.com/CristianRojas-SoftwareEngineer/AI-Voice-InterConnector/blob/v9.9.9/docs/CLI/commands/SELF.md#datos-del-sistema-operativo"
        );
    }
}
