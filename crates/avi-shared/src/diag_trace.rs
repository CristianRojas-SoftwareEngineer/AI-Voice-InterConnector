// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Traza optativa de la CLI y del arranque del daemon.
//!
//! Registra la emisión de la respuesta, las fronteras de acceso a recursos y
//! las fases del lanzador (`daemon start`) y de su hijo (`daemon serve`). Sin
//! `AVI_DIAG_TRACE_FILE` no escribe archivos. No escribe en stdout ni cambia
//! el protocolo, los plazos, el código de salida ni el `reason`.
//!
//! Cada marca lleva dos relojes: uno monotónico (`mono_ms`), cuyo origen fija
//! la CLI antes de inicializar Tokio y que solo mide dentro del mismo proceso,
//! y uno de pared (`epoch_ms`), que permite ordenar en una sola cronología las
//! marcas de procesos distintos (el lanzador y su hijo). El PID y la etiqueta
//! correlacionan los procesos; no se escribe ninguna ruta ni ningún dato de
//! estado.

use std::io::Write;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Variable de entorno con la ruta del fichero donde se acumulan las marcas.
pub const TRACE_FILE_ENV: &str = "AVI_DIAG_TRACE_FILE";

/// Variable de entorno con la etiqueta que correlaciona las marcas de una
/// misma prueba.
pub const TRACE_TAG_ENV: &str = "AVI_DIAG_TRACE_TAG";

/// Origen monotónico del proceso: todas sus marcas comparten referencia.
static ORIGIN: OnceLock<Instant> = OnceLock::new();

fn origin() -> &'static Instant {
    ORIGIN.get_or_init(Instant::now)
}

/// Fija el origen antes de inicializar el runtime, sin escribir al disco.
pub fn init_origin() {
    if std::env::var_os(TRACE_FILE_ENV).is_some_and(|path| !path.is_empty()) {
        origin();
    }
}

/// Escribe una marca de fase en el fichero de traza, si el entorno la pide.
///
/// Es deliberadamente silenciosa ante cualquier fallo: una traza que no se
/// pudo escribir no puede alterar el desenlace de la operación observada.
pub fn mark(phase: &str) {
    let Ok(path) = std::env::var(TRACE_FILE_ENV) else {
        return;
    };
    if path.is_empty() {
        return;
    }
    let tag = std::env::var(TRACE_TAG_ENV).unwrap_or_default();
    append_line(&path, phase, &tag);
}

/// Añade una marca al fichero indicado. Es la forma comprobable de la
/// escritura: no depende del entorno y por eso se puede probar en aislamiento.
fn append_line(path: &str, phase: &str, tag: &str) {
    let epoch_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mono_ms = origin().elapsed().as_millis();
    let pid = std::process::id();
    let line = format!("epoch_ms={epoch_ms} mono_ms={mono_ms} pid={pid} tag={tag} phase={phase}\n");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        // El fallo de escritura se ignora a propósito: una traza que no se
        // pudo escribir no puede alterar el desenlace de la operación
        // observada.
        file.write_all(line.as_bytes()).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::append_line;

    /// Una marca escribe una línea con sus dos relojes, su PID y su etiqueta:
    /// es lo que permite ordenar en una cronología las marcas de procesos
    /// distintos.
    #[test]
    fn append_line_writes_the_phase_with_both_clocks() {
        let file = tempfile::NamedTempFile::new().expect("fichero temporal");
        append_line(
            file.path().to_str().unwrap(),
            "launch_daemon.enter",
            "tag_a",
        );
        let content = std::fs::read_to_string(file.path()).expect("leer la traza");
        let line = content.lines().next().expect("una línea de traza");
        assert!(line.contains("phase=launch_daemon.enter"), "{line}");
        assert!(line.contains("tag=tag_a"), "{line}");
        assert!(line.contains("mono_ms="), "{line}");
        assert!(line.contains("epoch_ms="), "{line}");
    }

    /// Varias marcas en el mismo fichero se acumulan en orden: el fichero es
    /// el registro compartido entre el lanzador y su hijo.
    #[test]
    fn append_line_accumulates_marks_in_order() {
        let file = tempfile::NamedTempFile::new().expect("fichero temporal");
        let path = file.path().to_str().unwrap();
        append_line(path, "start.enter", "tag_b");
        append_line(path, "child.port_bound", "tag_b");
        let content = std::fs::read_to_string(file.path()).expect("leer la traza");
        let marks: Vec<&str> = content
            .lines()
            .filter_map(|l| l.split("phase=").nth(1))
            .collect();
        assert_eq!(marks, vec!["start.enter", "child.port_bound"]);
    }
}
