// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

use std::time::Duration;

use crate::exit_codes::{CliError, ExitCode};

/// Longitud máxima, en caracteres Unicode (no bytes), del texto que se sintetiza.
/// Es la mayor longitud comprobada: con la voz de fábrica, en español y en
/// inglés, textos de hasta 1000 caracteres se sintetizan completos y sin
/// degradación del habla. Por encima no hay medición, así que se rechaza la
/// entrada antes de despacharla.
pub const MAX_TEXT_LENGTH: usize = 1000;

/// Duración máxima, en segundos, del audio que acepta `speech dub`. Igual a la de
/// la referencia de `voice clone`. Treinta segundos de habla son unos 500
/// caracteres, de modo que el texto traducido queda con margen bajo
/// `MAX_TEXT_LENGTH` aunque la traducción lo alargue.
pub const MAX_DUB_AUDIO_SECS: u64 = 30;

/// Duración máxima, en segundos, del audio que acepta `speech transcribe`.
pub const MAX_TRANSCRIBE_AUDIO_SECS: u64 = 300;

/// Duración máxima, en segundos, de la referencia de voz de `voice clone`.
pub const MAX_CLONE_REFERENCE_SECS: u64 = 30;

/// Duración mínima recomendada, en segundos, de la referencia de voz de
/// `voice clone`. Es una recomendación medida (por debajo de ella la huella de la
/// voz deja de ser estable) y no un límite: una referencia más corta se acepta y
/// solo produce un aviso.
pub const RECOMMENDED_CLONE_REFERENCE_SECS: u64 = 5;

/// Límite de cuerpo, en bytes, de una ruta que recibe audio: el tamaño de
/// `secs` segundos a `bytes_per_sec` codificado en base64 (factor 4/3, redondeado
/// hacia arriba) más 1 MiB de holgura para el resto del JSON.
pub fn body_limit_for(secs: u64, bytes_per_sec: u64) -> usize {
    const HEADROOM: u64 = 1024 * 1024;
    let raw = secs * bytes_per_sec;
    (raw * 4).div_ceil(3).saturating_add(HEADROOM) as usize
}

/// Tiempo fijo del presupuesto de síntesis, en milisegundos: cubre el arranque de
/// la petición con independencia de la longitud del texto, incluida la primera
/// inferencia de un motor residente recién lanzado, que tarda bastante más que las
/// siguientes.
const SYNTHESIS_BASE_MS: u64 = 30_000;

/// Tiempo adicional del presupuesto de síntesis por cada carácter, en milisegundos.
const SYNTHESIS_PER_CHAR_MS: u64 = 300;

/// Holgura, en milisegundos, que el techo del cliente suma al presupuesto máximo
/// para cubrir el calentamiento del motor, la transcripción y la traducción del dub.
const FAILSAFE_MARGIN_MS: u64 = 60_000;

/// Valida el texto a sintetizar: debe tener alguna letra o cifra, porque el motor
/// pronuncia un signo suelto como un golpe de voz, y no superar `MAX_TEXT_LENGTH`
/// caracteres. Es la única fuente de esta regla para la CLI, el daemon y el
/// doblaje, de modo que todas las vías devuelven el mismo `reason`.
pub fn validate_synthesis_text(text: &str) -> Result<(), CliError> {
    let length = text.chars().count();
    if length > MAX_TEXT_LENGTH {
        return Err(CliError::new(
            ExitCode::InvalidInput,
            "text_too_long",
            format!("El texto tiene {length} caracteres y el máximo es {MAX_TEXT_LENGTH}."),
        ));
    }
    if !text.contains(char::is_alphanumeric) {
        return Err(CliError::new(
            ExitCode::InvalidInput,
            "empty_text",
            "El texto a sintetizar no tiene letras ni cifras.",
        ));
    }
    Ok(())
}

/// Tiempo máximo de síntesis para un texto de `chars` caracteres: 30 s fijos más
/// 300 ms por carácter, proporcional a lo que se pide sintetizar.
pub const fn synthesis_budget(chars: usize) -> Duration {
    Duration::from_millis(SYNTHESIS_BASE_MS + SYNTHESIS_PER_CHAR_MS * chars as u64)
}

/// Techo total de una petición del cliente: el presupuesto del texto más largo
/// permitido más una holgura de 60 s para el calentamiento del motor y, en el dub,
/// la transcripción y la traducción.
pub const REQUEST_FAILSAFE: Duration = Duration::from_millis(
    SYNTHESIS_BASE_MS + SYNTHESIS_PER_CHAR_MS * MAX_TEXT_LENGTH as u64 + FAILSAFE_MARGIN_MS,
);

#[cfg(test)]
mod tests {
    use super::*;

    fn reason_of(result: Result<(), CliError>) -> (ExitCode, String) {
        let err = result.expect_err("se esperaba un error de validación");
        (err.code, err.reason)
    }

    #[test]
    fn empty_text_is_rejected() {
        let (code, reason) = reason_of(validate_synthesis_text(""));
        assert_eq!(code, ExitCode::InvalidInput);
        assert_eq!(reason, "empty_text");
    }

    #[test]
    fn whitespace_only_text_is_rejected() {
        let (code, reason) = reason_of(validate_synthesis_text("  \t\n "));
        assert_eq!(code, ExitCode::InvalidInput);
        assert_eq!(reason, "empty_text");
    }

    #[test]
    fn text_without_letters_or_digits_is_rejected() {
        for text in [".", "…", "¿?", "—", "%", "😀"] {
            let (code, reason) = reason_of(validate_synthesis_text(text));
            assert_eq!(code, ExitCode::InvalidInput, "{text}");
            assert_eq!(reason, "empty_text", "{text}");
        }
        for text in ["7", "¿Y?", "ñ"] {
            assert!(validate_synthesis_text(text).is_ok(), "{text}");
        }
    }

    #[test]
    fn text_at_limit_is_accepted() {
        assert!(validate_synthesis_text(&"a".repeat(MAX_TEXT_LENGTH)).is_ok());
    }

    #[test]
    fn text_over_limit_is_rejected_with_lengths_in_message() {
        let err = validate_synthesis_text(&"a".repeat(MAX_TEXT_LENGTH + 1)).unwrap_err();
        assert_eq!(err.code, ExitCode::InvalidInput);
        assert_eq!(err.reason, "text_too_long");
        assert_eq!(
            err.message,
            "El texto tiene 1001 caracteres y el máximo es 1000."
        );
    }

    #[test]
    fn multibyte_text_is_counted_in_chars_not_bytes() {
        // El máximo de caracteres, aunque ocupe más bytes que caracteres, se acepta.
        let at_limit = "ñ".repeat(MAX_TEXT_LENGTH / 2) + &"😀".repeat(MAX_TEXT_LENGTH / 2);
        assert_eq!(at_limit.chars().count(), MAX_TEXT_LENGTH);
        assert!(at_limit.len() > MAX_TEXT_LENGTH);
        assert!(validate_synthesis_text(&at_limit).is_ok());

        let over = "😀".repeat(MAX_TEXT_LENGTH + 1);
        let (_, reason) = reason_of(validate_synthesis_text(&over));
        assert_eq!(reason, "text_too_long");
    }

    #[test]
    fn synthesis_budget_scales_with_chars() {
        assert_eq!(synthesis_budget(0), Duration::from_secs(30));
        assert_eq!(synthesis_budget(20), Duration::from_secs(36));
        assert_eq!(synthesis_budget(500), Duration::from_secs(180));
    }

    #[test]
    fn body_limit_is_base64_size_plus_one_mebibyte() {
        // 10 s a 32000 B/s = 320000 B; en base64 son 426667 B (redondeo hacia arriba).
        assert_eq!(body_limit_for(10, 32_000), 426_667 + 1_048_576);
    }

    #[test]
    fn transcribe_body_limit_exceeds_twelve_point_eight_megabytes() {
        // PCM de 16 kHz, mono, 16 bits: 32000 B/s durante el tope de transcripción.
        let limit = body_limit_for(MAX_TRANSCRIBE_AUDIO_SECS, 32_000);
        assert!(limit > 12_800_000, "límite insuficiente: {limit}");
    }

    #[test]
    fn request_failsafe_covers_max_budget_plus_margin() {
        assert_eq!(
            REQUEST_FAILSAFE,
            synthesis_budget(MAX_TEXT_LENGTH) + Duration::from_secs(60)
        );
    }
}
