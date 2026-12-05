// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Los tres canales en las operaciones de este ciclo.
//!
//! La tabla de canales tiene una columna por operación y una fila por canal. Las celdas de
//! `self update` las cubre este archivo en lo que le es propio —la
//! detección—, mientras que la negativa sin tocar nada vive en `tests/update.rs`. Son
//! cuatro cosas distintas que conviene no mezclar:
//!
//! 1. **Cómo se origina cada canal.** La precedencia —Homebrew sobre el recibo, el
//!    recibo sobre `unmanaged`— y el hecho de que `self install` escriba el canal en el
//!    recibo y de que una reparación conserve el del recibo anterior.
//! 2. **Qué puede hacer cada canal.** `homebrew` es `externally_managed` con el comando
//!    correcto y sin tocar nada; `script` y `unmanaged` pueden desinstalar. Para
//!    `self update`, `homebrew` es `externally_managed`: la detección es la misma
//!    de la tabla de canales, y la ejercitan los puntos 1 y 4 de este archivo.
//! 3. **Sobre qué opera la desinstalación.** `self uninstall` actúa siempre
//!    sobre la **instalación registrada**, sea cual sea la copia del binario que ejecute el
//!    comando. Es la propiedad que hace que `self uninstall` funcione desde `target/`, y es
//!    la que ninguna otra prueba del ciclo cubre de punta a punta.
//! 4. **Qué ve `self update` en cada canal.** El brazo `Update` se niega antes de tocar la
//!    red o el disco cuando la detección dice `homebrew`; `script` y `unmanaged`
//!    siguen adelante. Es la misma detección de los puntos anteriores, ejercitada con las
//!    entradas que ese brazo distingue.

#![allow(clippy::disallowed_methods)]

#[path = "support/bundle.rs"]
mod bundle;
#[path = "support/inert.rs"]
mod inert;
#[path = "support/inspect.rs"]
mod inspect;
#[path = "support/install_env.rs"]
mod install_env;
#[path = "support/net.rs"]
mod net;
#[path = "support/process_env.rs"]
mod process_env;
#[path = "support/registered.rs"]
mod registered;
#[path = "support/repo.rs"]
mod repo;
#[path = "support/runtime.rs"]
mod runtime;
mod support;

use avi_core::exit_codes::ExitCode;
use avi_lifecycle::channel::{self, Channel};
use avi_lifecycle::cleanup;
use avi_lifecycle::install;
use avi_lifecycle::receipt::{self, PathIntegration};
use avi_lifecycle::uninstall;
use inert::Inert;
use registered::Now;
use support::Sandbox;

/// Los tres canales se comportan como la tabla dice, en las operaciones de este
/// ciclo.
#[test]
fn channels_behave_per_spec() {
    let _guard = process_env::exclusively();
    let _registry = avi_term::report::test_guard();
    let runtime = runtime::runtime();

    // ── 1. Cómo se origina cada canal ──────────────────────────────────────────
    // La precedencia: Homebrew sobre el recibo, el recibo sobre `unmanaged`.
    // Homebrew gana porque el Cask no deja recibo —lo gestiona otra herramienta— y porque
    // una copia del Cask ejecutándose dentro de otra instalación sigue siendo de Homebrew:
    // es el prefijo el que manda, no el papel del directorio.
    let sandbox = Sandbox::new("channels");
    sandbox.seed_env();
    let caskroom = sandbox.root.join("opt").join("homebrew").join("Caskroom");
    let cask_exe = caskroom.join("ai-voice-interconnector");

    let script = sandbox.install_registered(PathIntegration::none());
    assert_eq!(script.channel, Channel::Script, "por defecto, `script`");
    assert_eq!(
        channel::detect(
            &sandbox.program_dir.join("ai-voice-interconnector"),
            Some(&script)
        ),
        Channel::Script,
        "sin Cask, manda el recibo"
    );
    assert_eq!(
        channel::detect(&cask_exe, Some(&script)),
        Channel::Homebrew,
        "y el prefijo de Homebrew gana sobre el recibo"
    );
    assert_eq!(
        channel::detect(&sandbox.staging().join("ai-voice-interconnector"), None),
        Channel::Unmanaged,
        "sin recibo y sin Cask, `unmanaged`"
    );
    // `unmanaged` es el canal de un binario ejecutado fuera de una instalación, y por eso
    // `self install` funciona desde `target/`: instala si el bundle es válido.
    let from_staging = sandbox.write_bundle(&sandbox.staging());
    let installed = runtime
        .block_on(install::install(
            &sandbox.install_env(&from_staging),
            &Sandbox::install_options(),
            &Inert,
            &crate::install_env::RemovesNow,
        ))
        .expect("`self install` desde fuera de una instalación instala");
    assert_eq!(
        installed.receipt.channel,
        Channel::Script,
        "el valor por defecto es `script`"
    );

    // ── Una reinstalación conserva el canal del recibo anterior ────────────────
    let exe = sandbox.write_bundle(&sandbox.staging());
    let second = runtime
        .block_on(install::install(
            &sandbox.install_env(&exe),
            &Sandbox::install_options(),
            &Inert,
            &crate::install_env::RemovesNow,
        ))
        .expect("la segunda pasada se completa");
    assert_eq!(second.receipt.channel, Channel::Script);
    let on_disk = receipt::read_from(&sandbox.program_dir)
        .expect("se lee el recibo")
        .expect("el recibo existe");
    assert_eq!(
        on_disk.channel,
        Channel::Script,
        "y el recibo de disco lo dice"
    );

    // ── 2. `homebrew` es `externally_managed` y no toca nada ────────────────────
    // Las dos operaciones que declaran el canal `homebrew` con comando propio.
    let hb = Sandbox::new("channel-homebrew");
    hb.seed_env();
    hb.seed_state();
    let hb_receipt = hb.install_registered(PathIntegration::none());
    let before = hb.snapshot();

    let error = runtime
        .block_on(uninstall::run(
            &hb.env_uninstall(Some(&hb_receipt), Channel::Homebrew),
            &uninstall::Options {
                assume_yes: true,
                ..Default::default()
            },
            &Now,
            &Inert,
        ))
        .expect_err("`homebrew` no se desinstala desde aquí");
    let failure = error
        .downcast_ref::<avi_lifecycle::LifecycleError>()
        .expect("el fallo declara un `reason`");
    assert_eq!(failure.reason, "externally_managed");
    assert_eq!(
        ExitCode::from_reason(failure.reason).code(),
        12,
        "`ExternallyManaged = 12` de la tabla única"
    );
    assert!(
        failure.message.contains(uninstall::HOMEBREW_UNINSTALL),
        "el mensaje lleva el comando de Homebrew exacto: {}",
        failure.message
    );
    assert!(
        failure.message.contains("cleanup --all"),
        "y sugiere `cleanup --all` para el estado de usuario"
    );
    assert_eq!(
        hb.snapshot(),
        before,
        "y nada se toca, ni programa, ni estado, ni modelos"
    );

    // `cleanup` sí opera en los tres canales: no depende del canal, y el estado de
    // usuario es del usuario.
    for channel in [Channel::Script, Channel::Homebrew, Channel::Unmanaged] {
        let s = Sandbox::new(&format!("cleanup-{channel}"));
        s.seed_env();
        s.seed_state();
        s.install_registered(PathIntegration::none());
        assert_eq!(s.env_uninstall(None, channel).channel, channel, "{channel}");
        let outcome = runtime
            .block_on(cleanup::run(
                &s.roots(),
                &cleanup::Options {
                    all: true,
                    assume_yes: true,
                    ..Default::default()
                },
                &Inert,
            ))
            .expect("`cleanup` se ejecuta en cualquier canal");
        assert_eq!(outcome.status, "cleanup_complete", "{channel}");
        assert!(
            !inspect::exists(&s.models_dir),
            "{channel}: borra los modelos"
        );
        assert!(
            inspect::exists(&s.program_dir),
            "{channel}: y nunca borra el programa"
        );
    }

    // ── 3. `self uninstall` opera sobre la instalación registrada ──────────────
    // La fila de la tabla dice, para los cuatro canales, que `self uninstall` actúa sobre la
    // instalación registrada. La prueba lo monta al revés de lo habitual: el recibo apunta
    // a un directorio y la operación se invoca con `program_dir` de otro sitio, que es lo
    // que pasa cuando el comando corre desde `target/` o desde el bundle extraído a mano.
    let registered = Sandbox::new("registered");
    registered.seed_env();
    registered.seed_state();
    let registered_receipt = registered.install_registered(PathIntegration::none());

    let bare = Sandbox::new("bare");
    bare.seed_env();
    bare.seed_state();
    bare.install_registered(PathIntegration::none());

    let env = env_over_registered(&registered, &registered_receipt);
    let outcome = runtime
        .block_on(uninstall::run(
            &env,
            &uninstall::Options {
                assume_yes: true,
                ..Default::default()
            },
            &Now,
            &Inert,
        ))
        .expect("la desinstalación se ejecuta");
    assert_eq!(outcome.status, "uninstalled");
    assert!(
        !inspect::exists(&registered.program_dir),
        "se borra la instalación **registrada**, que es la del recibo"
    );
    assert!(
        inspect::exists(&bare.program_dir),
        "y la copia de la que se invoca el comando no se toca, porque no es la \
         instalación registrada"
    );
    assert!(
        inspect::exists(&bare.data_dir) && inspect::exists(&bare.models_dir),
        "tampoco sus raíces, porque el recibo manda sobre dónde se resuelven ahora: es \
         lo que permite que la actualización y la desinstalación operen sobre las mismas \
         ubicaciones aunque la variable ya no esté definida"
    );
    assert!(
        registered.program_dir != bare.program_dir,
        "los dos directorios son distintos, que es lo que hace la prueba significativa"
    );

    // Y el directorio de programa sobre el que se opera sale del recibo, no de la
    // resolución por convención: con `AVI_INSTALL_DIR` apuntando al otro sitio, la
    // operación sigue intentando el registrado.
    let resolved = channel::registered_install_dir(Some(&registered_receipt))
        .expect("el recibo declara el directorio de programa");
    assert_eq!(
        resolved, registered.program_dir,
        "`registered_install_dir` devuelve el del recibo, no el de `AVI_INSTALL_DIR`"
    );
    assert_ne!(
        resolved, bare.program_dir,
        "y son distintos, que es justo lo que la operación tiene que ignorar"
    );
    assert_eq!(
        std::env::var("AVI_INSTALL_DIR").ok().as_deref(),
        Some(bare.program_dir.to_string_lossy().as_ref()),
        "la reubicación por variable apunta al otro sitio, que es la trampa"
    );

    // El sandbox de la trampa se crea y se destruye aquí: su `Drop` restaura
    // `AVI_INSTALL_DIR`, que el montaje de la trampa quita a mano.
    {
        let bare = Sandbox::new("bare");
        bare.seed_env();
    }

    // ── 4. Una instalación reubicada se reconoce sin `AVI_INSTALL_DIR` ─────────
    // El recibo viaja junto al ejecutable: si la convención no lo tiene, se busca
    // ahí. Es lo que evita que `self update` y `self uninstall` respondan
    // `not_installed` sobre una instalación que existe.
    //
    // La convención se desvía a un directorio vacío del sandbox, y
    // `LOCALAPPDATA` se reubica: si la convención apuntara al directorio real
    // de instalación, el recibo de la máquina que ejecuta la prueba ganaría y
    // el caso no se ejercería.
    let relocated = Sandbox::new("relocated-receipt");
    relocated.seed_env();
    let exe_dir = avi_shared::paths::program_dir().expect("la prueba conoce su directorio");
    let empty_conventional = relocated.root.join("convencion-vacia");
    std::fs::create_dir_all(&empty_conventional).expect("se crea la convención vacía");
    std::env::set_var("AVI_INSTALL_DIR", &empty_conventional);
    std::env::set_var("LOCALAPPDATA", relocated.root.join("LocalAppData"));
    relocated.install_registered(PathIntegration::none());
    let seeded = receipt::read_from(&relocated.program_dir)
        .expect("se lee el recibo sembrado")
        .expect("el recibo sembrado existe");
    std::fs::remove_dir_all(&empty_conventional).expect("se quita la convención vacía");
    // El directorio del ejecutable es el del binario de pruebas: el recibo
    // sembrado viaja ahí y basta para resolver la instalación. Se retira al salir.
    let moved_receipt = exe_dir.join(avi_lifecycle::receipt::RECEIPT_NAME);
    receipt::write_to(&seeded, &exe_dir).expect("se escribe el recibo junto al ejecutable");
    std::env::remove_var("AVI_INSTALL_DIR");

    assert_eq!(
        channel::registered_program_dir().expect("resuelve por el recibo del ejecutable"),
        relocated.program_dir,
        "sin convención, el recibo que viaja junto al ejecutable da la instalación registrada"
    );

    std::fs::remove_file(&moved_receipt).expect("se retira el recibo junto al ejecutable");

    // ── 5. La convención manda sobre el directorio del ejecutable ─────────────
    // Con recibo en los dos sitios, gana el de la convención: una instalación
    // registrada no se desvía porque se ejecute otra copia del binario.
    let both = Sandbox::new("both-receipts");
    both.seed_env();
    std::env::set_var("LOCALAPPDATA", both.root.join("LocalAppData"));
    both.install_registered(PathIntegration::none());
    let both_exe_dir = avi_shared::paths::program_dir().expect("el directorio del ejecutable");
    let both_moved = both_exe_dir.join(avi_lifecycle::receipt::RECEIPT_NAME);
    let other = receipt::InstallReceipt::new(
        "0.24.0",
        avi_lifecycle::target::host_triple(),
        Channel::Script,
        &both.root.join("otra").join(avi_lifecycle::APP_NAME),
        vec![avi_lifecycle::uninstall::executable_name_default()],
        PathIntegration::none(),
        receipt::Roots {
            data_dir: both.data_dir.clone(),
            cache_dir: both.cache_dir.clone(),
        },
    );
    receipt::write_to(&other, &both_exe_dir).expect("se escribe el recibo del ejecutable");
    assert_eq!(
        channel::registered_program_dir().expect("resuelve por la convención"),
        both.program_dir,
        "con recibo en la convención, ese manda sobre el del ejecutable"
    );
    std::fs::remove_file(&both_moved).expect("se retira el recibo del ejecutable");
}

/// `Env` de desinstalación tal como lo compone el binario en `handle_self`: el directorio
/// de programa y las raíces de datos y modelos salen del recibo, y solo el directorio del
/// enlace es el del sandbox.
///
/// El `bin_dir` es la única diferencia con `cleanup::Roots::from_receipt`, y es
/// deliberada: el recibo no lo registra y el del entorno apuntaría al de la máquina que
/// ejecuta las pruebas, que es el mismo motivo por el que las pruebas exigen raíces
/// reubicadas.
fn env_over_registered<'a>(
    registered: &'a Sandbox,
    receipt: &'a receipt::InstallReceipt,
) -> uninstall::Env<'a> {
    uninstall::Env {
        roots: cleanup::Roots {
            program_dir: receipt.install_dir.clone(),
            data_dir: receipt.roots.data_dir.clone(),
            cache_container: receipt.roots.cache_dir.clone(),
            app_container: Some(registered.app_dir.clone()),
            models_dir: receipt.roots.cache_dir.join("models"),
            scratch_root: receipt.roots.cache_dir.join("tmp"),
            bin_dir: registered.bin_dir.clone(),
            home: registered.home.clone(),
            shared_models_dir: registered.shared_hub.clone(),
        },
        program_dir: channel::registered_install_dir(Some(receipt))
            .expect("el recibo declara el directorio de programa"),
        receipt: Some(receipt),
        channel: Channel::Unmanaged,
        daemon_addr: "127.0.0.1:0".to_string(),
        home: registered.home.clone(),
    }
}

/// Lo que `self update` ve en cada canal: `homebrew` es el que el brazo `Update`
/// declara `externally_managed`, y `script` y `unmanaged` los que
/// siguen adelante. Es la misma detección de la prueba grande, ejercitada con las
/// entradas que ese brazo distingue; la negativa sin tocar nada vive en
/// `tests/update.rs`.
#[test]
fn update_detects_managed_channels() {
    let _guard = process_env::exclusively();

    let sandbox = Sandbox::new("channel-update");
    sandbox.seed_env();
    let script = sandbox.install_registered(PathIntegration::none());
    let cask_exe = sandbox
        .root
        .join("opt")
        .join("homebrew")
        .join("Caskroom")
        .join("ai-voice-interconnector");
    assert_eq!(
        channel::detect(&cask_exe, Some(&script)),
        Channel::Homebrew,
        "`self update` ve `homebrew` bajo el prefijo, aunque haya recibo de `script`"
    );

    assert_eq!(
        channel::detect(
            &sandbox.program_dir.join("ai-voice-interconnector"),
            Some(&script)
        ),
        Channel::Script,
        "y `script` sigue adelante"
    );
    assert_eq!(
        channel::detect(&sandbox.staging().join("ai-voice-interconnector"), None),
        Channel::Unmanaged,
        "como `unmanaged` sin recibo"
    );
}
