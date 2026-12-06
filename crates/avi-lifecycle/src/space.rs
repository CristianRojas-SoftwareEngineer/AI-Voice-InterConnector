// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Sonda de espacio libre compartida por las operaciones que escriben en disco:
//! la provisión de modelos (`setup`), la copia del bundle de `self install` y la
//! descarga de `self update`.
//!
//! Los tres rechazan antes de transferir, porque un volumen lleno falla a mitad
//! de la escritura y deja al usuario con un mensaje del sistema operativo en
//! lugar de una cifra. La medición es una sola y se hace sobre el ancestro
//! existente más cercano: el directorio de programa o la raíz de modelos pueden
//! no existir todavía, y medir su padre es medir el mismo volumen.
//!
//! El fallo es siempre `io_error` (1) en el contrato: no es red, y reintentar no
//! lo resuelve.

use std::path::{Path, PathBuf};

use crate::LifecycleError;

/// Un volumen al que le falta espacio para lo pendiente, con las dos cifras ya
/// medidas. Cada operación decide cómo propagar el error en su resultado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortfall {
    /// El ancestro existente cuyo volumen se midió.
    pub volume: PathBuf,
    /// Lo que se va a escribir, en bytes.
    pub needed: u64,
    /// Lo que el volumen tiene libre, en bytes.
    pub available: u64,
}

/// Comprueba, antes de escribir nada, que el volumen de `path` tiene espacio
/// para `needed` bytes. Devuelve `Ok(None)` si cabe y la falta medida si no.
///
/// `free` se inyecta para que las pruebas fuercen el rechazo sin un volumen
/// pequeño real; en producción es [`free_bytes`].
pub fn check_space(
    path: &Path,
    needed: u64,
    free: impl FnOnce(&Path) -> std::io::Result<u64>,
) -> std::io::Result<Option<Shortfall>> {
    let volume = nearest_existing(path).to_path_buf();
    let available = free(&volume)?;
    if needed > available {
        Ok(Some(Shortfall {
            volume,
            needed,
            available,
        }))
    } else {
        Ok(None)
    }
}

/// Mensaje de un volumen sin espacio para lo pendiente. Nombra el volumen y las
/// dos cifras, que es todo lo que el usuario necesita para liberar espacio.
///
/// Único texto para las tres rutas: el diagnóstico no cambia según quién
/// escriba, y un mensaje por capa acabaría diciendo cosas distintas de lo mismo.
pub fn insufficient_space_message(volume: &Path, needed: u64, available: u64) -> String {
    format!(
        "no hay espacio suficiente en el volumen de '{}': hacen falta {} y hay {} libres; \
         libera espacio y repite la operación",
        volume.display(),
        avi_term::fmt::bytes(needed),
        avi_term::fmt::bytes(available)
    )
}

/// Error de contrato de un volumen sin espacio para lo pendiente: `io_error`.
pub fn insufficient_space_error(volume: &Path, needed: u64, available: u64) -> LifecycleError {
    LifecycleError::io_error(insufficient_space_message(volume, needed, available))
}

/// Bytes libres para el usuario en el volumen que contiene `path`: el del
/// ancestro existente más cercano, porque el directorio puede no existir
/// todavía.
#[cfg(unix)]
pub fn free_bytes(path: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let probe = nearest_existing(path);
    let c_path = std::ffi::CString::new(probe.as_os_str().as_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    // SAFETY: `statvfs` es una estructura de enteros para la que cero es un valor
    // válido, y `c_path` es una cadena C terminada en nulo que vive toda la llamada.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((stat.f_bavail as u64).saturating_mul(stat.f_frsize as u64))
}

/// Bytes libres para el usuario en el volumen que contiene `path`: el del
/// ancestro existente más cercano, porque el directorio puede no existir
/// todavía.
#[cfg(windows)]
pub fn free_bytes(path: &Path) -> std::io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let probe = nearest_existing(path);
    let wide: Vec<u16> = probe.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut available = 0u64;
    // SAFETY: `wide` es una cadena ancha terminada en nulo que vive toda la
    // llamada y `available` es un destino válido; los otros dos son opcionales.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(available)
}

/// El ancestro más cercano de `path` que existe (o `path` si ya existe).
fn nearest_existing(path: &Path) -> &Path {
    path.ancestors()
        .find(|ancestor| ancestor.exists())
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// El espacio libre de un directorio existente es positivo, y el de una ruta
    /// que aún no existe se mide en el volumen de su ancestro existente.
    #[test]
    fn free_bytes_measures_the_nearest_existing_ancestor() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_bytes(dir.path()).unwrap() > 0);
        assert!(free_bytes(&dir.path().join("aun").join("no-existe")).unwrap() > 0);
    }

    /// `check_space` no rechaza lo que cabe y devuelve las dos cifras de lo que
    /// no cabe, con el volumen ya resuelto al ancestro existente.
    #[test]
    fn check_space_reports_only_a_shortfall() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_space(dir.path(), 10, |_| Ok(100)).unwrap().is_none());
        assert!(check_space(dir.path(), 100, |_| Ok(100)).unwrap().is_none());
        let short = check_space(dir.path(), 100, |_| Ok(10)).unwrap().unwrap();
        assert_eq!(short.needed, 100);
        assert_eq!(short.available, 10);
        assert!(short.volume.exists());
    }

    /// El mensaje nombra el volumen y las dos cifras, y pide liberar espacio.
    #[test]
    fn insufficient_space_message_names_the_volume_and_both_figures() {
        let message =
            insufficient_space_message(Path::new("/datos/programa"), 3_000_000_000, 1_000_000_000);
        assert!(message.contains("/datos/programa"), "{message}");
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

    /// El error de contrato de un volumen lleno es `io_error` y conserva el
    /// mensaje con las cifras.
    #[test]
    fn insufficient_space_error_is_io_error() {
        let error = insufficient_space_error(Path::new("/datos/programa"), 10, 1);
        assert_eq!(error.reason, "io_error");
        assert!(
            error.message.contains("/datos/programa"),
            "{}",
            error.message
        );
    }
}
