// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `errors.rs` — enum `E_*`, testeable puro sin I/O.
//! Cada variante nombra la clase de fallo y la traduce a su `reason` del
//! contrato de la CLI (`reason()`) y a un `CliError` (`to_cli_error()`), que
//! comparten la raíz, el daemon y `speech denoise`. El código de salida no se
//! fija aquí: sale siempre de la tabla común a partir del `reason`, también
//! en lote.

use avi_core::exit_codes::{CliError, ExitCode};
use thiserror::Error;

#[derive(Error, Debug)]
pub enum E {
    #[error("{0}")]
    EInvalidInput(String),
    /// Una ruta de entrada que no existe.
    #[error("{0}")]
    EInputNotFound(String),
    /// Lleva la ruta del archivo de salida que ya existe.
    #[error("Ya existe el archivo de salida {0}.")]
    EOutputExists(String),
    #[error("El archivo no contiene audio.")]
    ENoAudio,
    #[error("{0}")]
    EFfmpegNotFound(String),
    #[error("{0}")]
    EModelMissing(String),
    /// Al procesador le faltan instrucciones exigidas.
    #[error("{0}")]
    EUnsupportedCpu(#[from] avi_shared::cpu::UnsupportedCpu),
    #[error("{0}")]
    EFfmpegFailed(String),
    /// El texto del error del sistema no sale en el mensaje: va al detalle.
    #[error("No se pudo completar una operación con archivos.")]
    EIo(#[from] std::io::Error),
    #[error("Cancelado por el usuario.")]
    ECancelled,
}

impl E {
    /// `reason` del contrato de la CLI para este error. La cancelación no pasa
    /// por aquí en la práctica (la gestiona la ruta de cancelación del lote);
    /// si llegara, cae en `denoise_failed`.
    pub fn reason(&self) -> &'static str {
        match self {
            E::EModelMissing(_) => "model_missing",
            E::EUnsupportedCpu(_) => "unsupported_platform",
            E::EInputNotFound(_) => "audio_not_found",
            E::EInvalidInput(_) | E::ENoAudio => "invalid_audio",
            E::EOutputExists(_) => "output_exists",
            E::EIo(_) => "io_error",
            E::EFfmpegNotFound(_) | E::EFfmpegFailed(_) | E::ECancelled => "denoise_failed",
        }
    }

    /// Detalle técnico que no se muestra en el texto: el error del sistema de
    /// una operación de E/S.
    pub fn detail(&self) -> Option<String> {
        match self {
            E::EIo(source) => Some(source.to_string()),
            _ => None,
        }
    }

    /// Error de la CLI equivalente: su `reason` es el de `reason()` y su código
    /// el que la tabla común asigna a ese `reason` (2 para entrada y destino, 3
    /// para la entrada inexistente, 4 para el modelo ausente, 18 para un
    /// procesador incompatible y 1 para el resto). Es la única fuente del código
    /// de salida de `speech denoise`.
    pub fn to_cli_error(&self) -> CliError {
        let reason = self.reason();
        let error = CliError::new(ExitCode::from_reason(reason), reason, self.to_string());
        match self.detail() {
            Some(detail) => error.with_detail(detail),
            None => error,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::E;
    use avi_core::exit_codes::ExitCode;

    /// Tabla de mapeo de cada variante a su `reason`; el código de su
    /// `CliError` es siempre el que la tabla común asigna a ese `reason`.
    #[test]
    fn every_variant_maps_to_its_reason_and_exit_code() {
        let io = || E::EIo(std::io::Error::other("fallo"));
        let old_cpu = avi_shared::cpu::UnsupportedCpu {
            missing: vec!["AVX2"],
        };
        let table: Vec<(E, &str, i32)> = vec![
            (E::EModelMissing("x".into()), "model_missing", 4),
            (E::from(old_cpu), "unsupported_platform", 18),
            (E::EInputNotFound("x".into()), "audio_not_found", 3),
            (E::EInvalidInput("x".into()), "invalid_audio", 2),
            (E::ENoAudio, "invalid_audio", 2),
            (E::EOutputExists("x".into()), "output_exists", 2),
            (io(), "io_error", 1),
            (E::EFfmpegNotFound("x".into()), "denoise_failed", 1),
            (E::EFfmpegFailed("x".into()), "denoise_failed", 1),
            (E::ECancelled, "denoise_failed", 1),
        ];
        for (error, reason, code) in table {
            assert_eq!(error.reason(), reason, "{error:?}");
            let cli_error = error.to_cli_error();
            assert_eq!(
                cli_error.code.code(),
                ExitCode::from_reason(reason).code(),
                "{error:?}"
            );
            assert_eq!(cli_error.code.code(), code, "{error:?}");
        }
    }

    /// El `CliError` toma el código de su `reason` y manda el error del
    /// sistema al detalle, no al mensaje.
    #[test]
    fn cli_error_keeps_the_batch_code_and_moves_library_text_to_detail() {
        let invalid = E::EInvalidInput("Archivo no encontrado: a.wav".into()).to_cli_error();
        assert_eq!(invalid.code.code(), 2);
        assert_eq!(invalid.reason, "invalid_audio");
        assert_eq!(invalid.message, "Archivo no encontrado: a.wav");
        assert!(invalid.detail.is_none());

        let io = E::EIo(std::io::Error::other("os error 5")).to_cli_error();
        assert_eq!(io.code.code(), 1);
        assert_eq!(io.reason, "io_error");
        assert!(!io.message.contains("os error 5"));
        assert_eq!(io.detail.as_deref(), Some("os error 5"));

        let missing = E::EModelMissing("Falta el modelo.".into()).to_cli_error();
        assert_eq!(missing.code.code(), 4);
        assert_eq!(missing.reason, "model_missing");
    }

    #[test]
    fn messages_carry_no_internal_prefixes() {
        assert_eq!(
            E::EOutputExists("a.wav".into()).to_string(),
            "Ya existe el archivo de salida a.wav."
        );
        assert_eq!(E::ENoAudio.to_string(), "El archivo no contiene audio.");
    }
}
