// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Comprobación de privilegios: ninguna operación de ciclo de vida pide
//! elevación.
//!
//! El principio es *nunca se eleva*, y se hace verificable por
//! plataforma, y no con el mismo gesto en las dos:
//!
//! - **Unix**: si se detecta ejecución vía `sudo` (uid 0 con `SUDO_USER`
//!   definido) se **aborta**. La instalación es per-user y con `sudo` acabaría
//!   en el perfil de root, donde el usuario que la pidió no la encuentra. Root
//!   *sin* `SUDO_USER` sí se permite: es el caso de los contenedores, donde
//!   root es el usuario real y no una elevación.
//! - **Windows**: un proceso elevado **no aborta**, pero avisa por stderr de que
//!   la instalación se hará en el perfil de la cuenta que ejecuta, que es lo que
//!   evita el diagnóstico de "no aparece en el PATH".
//!
//! **La decisión es una función pura.** `is_sudo` recibe si el proceso es
//! superusuario y el valor de `SUDO_USER`. Así la regla se afirma en cualquier
//! plataforma y en cualquier momento, sin depender de estar dentro de un
//! contenedor, elevada o no. Lo que sí es de plataforma son las dos lecturas que
//! la alimentan.

use crate::LifecycleError;

/// Veredicto de la comprobación de privilegios, y el aviso que hay que emitir
/// cuando corresponde.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// El proceso se ejecuta con privilegios de superusuario: en Unix,
    /// `euid == 0`; en Windows, el token está elevado.
    pub elevated: bool,
    /// La elevación vino de `sudo` (superusuario con `SUDO_USER` definido), no
    /// del modo root propio de un contenedor. Siempre `false` en Windows.
    pub via_sudo: bool,
    /// Aviso para stderr. `None` cuando no hay nada que avisar.
    pub warning: Option<String>,
}

/// Inspecciona el proceso actual sin abortar nada.
///
/// Es la forma que usan las operaciones que solo avisan (Windows) y la que
/// precede a la comprobación de las que abortan, para poder ordenar los avisos.
pub fn inspect() -> Report {
    let elevated = elevated();
    let sudo_user = std::env::var("SUDO_USER").ok();
    let mut report = Report {
        elevated,
        via_sudo: cfg!(unix) && is_sudo(elevated, sudo_user.as_deref()),
        warning: None,
    };
    report.warning = warning_for(&report);
    report
}

/// Comprueba los privilegios antes de una operación. Aborta en Unix si la
/// ejecución vino de `sudo`; en Windows solo avisa, sin abortar.
pub fn ensure_per_user() -> Result<Report, LifecycleError> {
    let report = inspect();
    if report.via_sudo {
        return Err(LifecycleError::new("sudo_not_supported", sudo_message()));
    }
    Ok(report)
}

/// Regla de Unix como función pura: es `sudo` un superusuario con `SUDO_USER`
/// definido, y nada más.
///
/// Root sin `SUDO_USER` es el contenedor, donde root es el usuario real y
/// abortar dejaría la imagen sin poder instalar nada. `SUDO_USER` sin ser root es
/// una variable heredada en la sesión de un usuario normal. `sudo` es lo que
/// convierte a root en *otra* persona, y esa es la condición que hay que rechazar.
fn is_sudo(superuser: bool, sudo_user: Option<&str>) -> bool {
    superuser && sudo_user.is_some_and(|user| !user.is_empty())
}

/// Mensaje de rechazo de `sudo`.
fn sudo_message() -> String {
    format!(
        "{} se instala por usuario, no en el sistema: con `sudo` el programa \
         acabaría en el perfil de root y no en el tuyo. Vuelve a ejecutarlo sin \
         elevación.",
        crate::APP_NAME
    )
}

/// Aviso para un proceso elevado en Windows. `None` fuera de Windows: en
/// Unix la elevación por `sudo` aborta, así que no hay nada que avisar.
fn warning_for(report: &Report) -> Option<String> {
    if cfg!(windows) && report.elevated {
        return Some(format!(
            "{} se está ejecutando con privilegios de administrador. La \
             instalación se hará en el perfil de la cuenta que ejecuta, no en el \
             de todos los usuarios.",
            crate::APP_NAME
        ));
    }
    None
}

/// ¿El proceso se ejecuta como superusuario? En Unix, `euid == 0`; en Windows,
/// el token del proceso está elevado (`TokenElevation`, que distingue "elevado
/// de verdad" de un token con el grupo de administradores pero sin elevación
/// activa).
fn elevated() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: `geteuid` no toma argumentos ni toca memoria.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(windows)]
    {
        windows_elevated()
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

/// Detección de elevación en Windows con `GetTokenInformation` y
/// `TokenElevation`, la consulta del token del proceso.
#[cfg(windows)]
fn windows_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    // SAFETY: `OpenProcessToken` sobre el pseudo-handle del proceso actual pide
    // un token de consulta, que existe siempre para el propio proceso. El handle
    // devuelto se cierra antes de salir, también en la rama de error.
    unsafe {
        let mut token: HANDLE = 0;
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            std::ptr::addr_of_mut!(elevation).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        ) != 0;
        CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La regla afirmada como tabla y no como caso: se enumera toda la
    /// combinación de superusuario y `SUDO_USER` y se dice qué hace cada una.
    #[test]
    fn privileges_abort_under_sudo_and_allow_plain_root() {
        assert!(
            is_sudo(true, Some("ana")),
            "root con SUDO_USER es `sudo` y aborta"
        );
        assert!(
            !is_sudo(true, Some("")),
            "SUDO_USER vacío no es una elevación: es root del contenedor"
        );
        assert!(
            !is_sudo(true, None),
            "root sin SUDO_USER es el caso de los contenedores y se permite"
        );
        assert!(
            !is_sudo(false, Some("ana")),
            "un usuario normal puede heredar SUDO_USER del entorno sin estar elevado"
        );
        assert!(!is_sudo(false, None));

        // El mensaje explica el porqué, no solo el qué: sin esto el
        // usuario ve un rechazo sin motivo y concluye que el programa no funciona.
        let message = sudo_message();
        assert!(message.contains("por usuario"), "{message}");
        assert!(message.contains("perfil de root"), "{message}");
        assert!(message.contains("sin elevación"), "{message}");

        // El caso real de la máquina: el veredicto de la operación es el de la
        // regla, con el `reason` del contrato cuando se rechaza.
        let report = inspect();
        assert!(!report.via_sudo || (cfg!(unix) && report.elevated));
        if report.via_sudo {
            let err = ensure_per_user().expect_err("con sudo se aborta");
            assert_eq!(err.reason, "sudo_not_supported");
        } else {
            assert!(ensure_per_user().is_ok());
        }
    }

    /// El aviso de Windows solo existe si el proceso está elevado, y su texto
    /// dice dónde va a instalarse: es la mitad de la regla que no aborta.
    #[test]
    fn privileges_warn_only_when_elevated() {
        let unelevated = Report {
            elevated: false,
            via_sudo: false,
            warning: None,
        };
        let elevated = Report {
            elevated: true,
            via_sudo: false,
            warning: None,
        };
        if cfg!(windows) {
            assert!(
                warning_for(&unelevated).is_none(),
                "sin elevación no hay aviso"
            );
            let warning = warning_for(&elevated).expect("elevado avisa");
            assert!(
                warning.contains("perfil de la cuenta que ejecuta"),
                "{warning}"
            );
        } else {
            // En Unix el proceso elevado aborta, así que no hay aviso que
            // emitir: la misma regla, leída al revés.
            assert!(warning_for(&unelevated).is_none());
            assert!(warning_for(&elevated).is_none());
        }
    }

    /// La detección de elevación no tiene estado ni efectos: se puede repetir
    /// sin que la segunda lectura difiera, y `inspect` y el predicado coinciden.
    #[cfg(windows)]
    #[test]
    fn privileges_elevated_probe_is_safe_and_idempotent() {
        let first = windows_elevated();
        let second = windows_elevated();
        assert_eq!(
            first, second,
            "la detección no tiene estado: dos llamadas dan lo mismo"
        );
        assert_eq!(
            inspect().elevated,
            first,
            "`inspect` y el predicado coinciden"
        );
    }
}
