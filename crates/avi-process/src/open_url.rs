// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Apertura de una URL en el navegador predeterminado del usuario.
//!
//! Es la única apertura de navegador del producto: el comando `app` la usa para
//! mostrar la interfaz gráfica que el daemon ya sirve. En Windows la delegación
//! va al shell del sistema, que resuelve la aplicación asociada al esquema
//! `http`; en macOS y Linux se lanza el abridor del escritorio y se espera su
//! código de salida, de modo que un abridor que falla no se confunda con una
//! apertura correcta.

use std::io;

/// Variable con la que una prueba sustituye el abridor del sistema por el suyo,
/// que recibe la URL como único argumento. No es una variable de usuario: una
/// apertura real siempre usa el abridor del escritorio.
const BROWSER_COMMAND_ENV: &str = "AVI_BROWSER_COMMAND";

/// Abre `url` en el navegador predeterminado. La URL llega completa, con su
/// esquema (`http://127.0.0.1:8765/app/`), y el abridor la recibe tal cual.
pub fn open_url(url: &str) -> io::Result<()> {
    match std::env::var_os(BROWSER_COMMAND_ENV) {
        Some(program) if !program.is_empty() => wait_for_launcher(program, url),
        _ => platform_open(url),
    }
}

/// Lanza `program` con la URL como argumento y espera su fin: un abridor que
/// termina con error no abrió ninguna ventana, y darlo por bueno dejaría al
/// usuario sin interfaz y sin aviso.
fn wait_for_launcher(program: impl AsRef<std::ffi::OsStr>, url: &str) -> io::Result<()> {
    let mut command = std::process::Command::new(program);
    command.arg(url);
    // Sin consola propia, un invocador sin consola vería abrirse y cerrarse una
    // ventana por cada apertura.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(crate::CREATE_NO_WINDOW);
    }
    let status = command.status()?;
    if status.success() {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "el abridor de URL terminó con {status}"
    )))
}

/// Abre la URL con el shell del sistema. `ShellExecuteW` devuelve un valor menor
/// o igual que 32 ante un fallo —los códigos de error clásicos del shell— y un
/// handle mayor cuando aceptó la apertura.
#[cfg(windows)]
fn platform_open(url: &str) -> io::Result<()> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let operation = null_terminated("open");
    let target = null_terminated(url);
    // SAFETY: los dos punteros apuntan a cadenas anchas terminadas en nulo que
    // viven hasta que la llamada vuelve; los parámetros restantes son nulos, que
    // el shell interpreta como «sin argumentos, sin directorio y sin ventana
    // padre».
    let result = unsafe {
        ShellExecuteW(
            0,
            operation.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result > 32 {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "el shell rechazó la apertura de la URL (código {result})"
    )))
}

/// Cadena ancha terminada en nulo, como la esperan las funciones del shell.
#[cfg(windows)]
fn null_terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Abre la URL con el abridor del escritorio y espera su código de salida. macOS
/// lo trae de serie (`open`); Linux usa `xdg-open`, del escritorio del usuario.
#[cfg(unix)]
fn platform_open(url: &str) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    const LAUNCHER: &str = "open";
    #[cfg(not(target_os = "macos"))]
    const LAUNCHER: &str = "xdg-open";
    wait_for_launcher(LAUNCHER, url)
}
