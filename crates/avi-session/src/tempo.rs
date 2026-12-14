// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Control de tempo por frase para el doblaje en vivo.
//!
//! Cada frase doblada puede durar más que su original, y el exceso se
//! acumula como retraso. Este componente puro, sin E/S, elige un `rate` por
//! frase antes de sintetizarla: estima la duración natural del texto
//! traducido con un coeficiente por carácter según el idioma de destino,
//! fija una duración objetivo que recupera la mitad del retraso pendiente y
//! acota la velocidad para no ralentizar nunca ni superar el máximo medido.
//! Tras cada frase sintetizada con éxito ajusta el coeficiente con la
//! duración realmente entregada y actualiza la cuenta del retraso.
//!
//! Los parámetros se midieron con el motor 2.1.2 sobre el corpus de la
//! puerta del doblaje: los coeficientes iniciales salen de ajustar la
//! duración natural por carácter en cada idioma, y el tope de velocidad es
//! el mayor valor que conservó la inteligibilidad de la voz `default`.

/// Duración natural estimada por carácter en español, en segundos: el
/// coeficiente inicial del control para el idioma de destino `es`, medido
/// con el motor 2.1.2 sobre el corpus de la puerta.
pub const SECONDS_PER_CHAR_ES: f64 = 0.06303337;

/// Duración natural estimada por carácter en inglés, en segundos: el
/// coeficiente inicial del control para el idioma de destino `en`, medido
/// con el motor 2.1.2 sobre el corpus de la puerta.
pub const SECONDS_PER_CHAR_EN: f64 = 0.06033216;

/// Peso del ajuste del coeficiente tras cada frase: el coeficiente vigente
/// conserva el 70 % y la medición nueva aporta el 30 %.
pub const ADJUSTMENT_WEIGHT: f64 = 0.3;

/// Fracción del retraso pendiente que la duración objetivo de cada frase
/// intenta recuperar: la mitad.
pub const RECOVERY_FACTOR: f64 = 0.5;

/// Ritmo mínimo que pide el control: el ritmo natural. Nunca se ralentiza.
pub const MIN_RATE: f32 = 1.0;

/// Ritmo máximo que pide el control: el mayor valor medido que conservó la
/// inteligibilidad de la voz `default` con el motor 2.1.2.
pub const MAX_RATE: f32 = 1.40;

/// Control de tempo con estado: el coeficiente vigente por idioma de destino
/// y el retraso pendiente, en segundos. Se usa igual en la sesión en vivo,
/// en `/dub` y en la vía local del doblaje, siempre con un controlador nuevo
/// por flujo.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoController {
    coefficient_es: f64,
    coefficient_en: f64,
    lag_secs: f64,
}

impl TempoController {
    /// Control nuevo: coeficientes iniciales medidos por idioma y ningún
    /// retraso pendiente.
    pub fn new() -> Self {
        Self {
            coefficient_es: SECONDS_PER_CHAR_ES,
            coefficient_en: SECONDS_PER_CHAR_EN,
            lag_secs: 0.0,
        }
    }

    /// Elige el `rate` de una frase: estima su duración natural (coeficiente
    /// del idioma por caracteres del texto ya recortado), fija el objetivo
    /// `max(original − 0,5 × retraso, 0,5 × original)` y acota el cociente
    /// estimada/objetivo entre [`MIN_RATE`] y [`MAX_RATE`]. Un texto vacío,
    /// una duración no positiva o un idioma distinto de `es`/`en` dan el
    /// ritmo natural.
    pub fn plan(&self, text: &str, language: &str, original_secs: f64) -> f32 {
        let Some(chars) = counted_chars(text) else {
            return MIN_RATE;
        };
        let Some(coefficient) = self.coefficient(language) else {
            return MIN_RATE;
        };
        if original_secs <= 0.0 {
            return MIN_RATE;
        }
        let estimated = coefficient * chars as f64;
        let target =
            (original_secs - RECOVERY_FACTOR * self.lag_secs).max(RECOVERY_FACTOR * original_secs);
        (estimated / target).clamp(f64::from(MIN_RATE), f64::from(MAX_RATE)) as f32
    }

    /// Actualiza el estado tras sintetizar una frase con éxito: ajusta el
    /// coeficiente del idioma hacia la duración natural medida
    /// (`entregada × rate / caracteres`) con peso [`ADJUSTMENT_WEIGHT`] y
    /// suma el exceso entregado a la cuenta del retraso, sin bajar de cero.
    /// Los casos degenerados de [`Self::plan`] no alteran el estado.
    pub fn observe(
        &mut self,
        text: &str,
        language: &str,
        original_secs: f64,
        delivered_secs: f64,
        rate: f32,
    ) {
        let Some(chars) = counted_chars(text) else {
            return;
        };
        if original_secs <= 0.0 || self.coefficient(language).is_none() {
            return;
        }
        let measured = delivered_secs * f64::from(rate) / chars as f64;
        match language {
            "es" => {
                self.coefficient_es =
                    (1.0 - ADJUSTMENT_WEIGHT) * self.coefficient_es + ADJUSTMENT_WEIGHT * measured;
            }
            "en" => {
                self.coefficient_en =
                    (1.0 - ADJUSTMENT_WEIGHT) * self.coefficient_en + ADJUSTMENT_WEIGHT * measured;
            }
            _ => return,
        }
        self.lag_secs = (self.lag_secs + delivered_secs - original_secs).max(0.0);
    }

    /// Coeficiente vigente del idioma de destino.
    fn coefficient(&self, language: &str) -> Option<f64> {
        match language {
            "es" => Some(self.coefficient_es),
            "en" => Some(self.coefficient_en),
            _ => None,
        }
    }
}

impl Default for TempoController {
    fn default() -> Self {
        Self::new()
    }
}

/// Caracteres del texto ya recortado, o `None` si queda vacío: es la base de
/// la estimación y del ajuste.
fn counted_chars(text: &str) -> Option<usize> {
    let chars = text.trim().chars().count();
    (chars > 0).then_some(chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Texto de `n` caracteres sin espacios extremos.
    fn text_of(n: usize) -> String {
        "a".repeat(n)
    }

    /// Estimada, objetivo y cociente a mano: 100 caracteres en `es` estiman
    /// 6,303337 s; con un original de 5 s y sin retraso el cociente es
    /// 1,2606674, dentro de los topes.
    #[test]
    fn plan_uses_estimated_over_original_without_lag() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(100), "es", 5.0);
        let expected = (SECONDS_PER_CHAR_ES * 100.0 / 5.0) as f32;
        assert!(
            (rate - expected).abs() < 1e-6,
            "rate {rate} != esperado {expected}"
        );
        assert!((rate - 1.2606674).abs() < 1e-6, "rate {rate}");
    }

    /// Con retraso pendiente el objetivo se acorta en la mitad del retraso:
    /// inyectando 2 s de retraso (una frase que entrega 7 s contra un
    /// original de 5 s), un original de 5 s tiene objetivo 4 s. El valor
    /// esperado se calcula a mano con el coeficiente vigente tras la
    /// observación inyectada.
    #[test]
    fn plan_recovers_half_the_lag() {
        let mut controller = TempoController::new();
        controller.observe("a", "es", 5.0, 7.0, 1.0);
        assert!((controller.lag_secs - 2.0).abs() < 1e-12);
        let rate = controller.plan(&text_of(80), "es", 5.0);
        let coefficient = controller.coefficient_es;
        let expected = ((coefficient * 80.0) / 4.0).clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
    }

    /// Sin retraso y con la estimada por debajo del original, el cociente cae
    /// bajo el mínimo y el control pide el ritmo natural: nunca ralentiza.
    #[test]
    fn plan_never_slow_below_natural_rate() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(10), "en", 5.0);
        assert_eq!(rate, MIN_RATE);
    }

    /// Una estimada muy superior al original topa en el máximo medido.
    #[test]
    fn plan_caps_at_max_rate() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(1000), "es", 1.0);
        assert_eq!(rate, MAX_RATE);
    }

    /// El retraso no puede empujar el objetivo bajo la mitad del original:
    /// con 100 s de retraso el objetivo de un original de 5 s es 2,5 s.
    #[test]
    fn plan_target_floors_at_half_the_original() {
        let mut controller = TempoController::new();
        controller.observe("a", "es", 5.0, 105.0, 1.0);
        assert!((controller.lag_secs - 100.0).abs() < 1e-9);
        // 40 caracteres ajustados por la observación anterior: el cociente
        // crudo supera el tope, pero lo que se verifica es el suelo del
        // objetivo usando el coeficiente vigente.
        let rate = controller.plan(&text_of(40), "es", 5.0);
        let expected = ((controller.coefficient_es * 40.0) / 2.5)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
    }

    /// `observe` ajusta el coeficiente hacia la duración natural medida y el
    /// retraso suma el exceso, sin bajar de cero.
    #[test]
    fn observe_updates_coefficient_and_lag() {
        let mut controller = TempoController::new();
        // 100 caracteres en `en`, entregados en 6,0 s con rate 1,2: natural
        // medida 7,2/100 = 0,072 s/carácter. Nuevo coeficiente:
        // 0,7 × 0,06033216 + 0,3 × 0,072.
        controller.observe(&text_of(100), "en", 5.0, 6.0, 1.2);
        // El `rate` viaja en `f32`: 1,2 en f32 es 1,20000004768… en f64, así
        // que la medición es 6,0 × rate_en_f64 / 100, no exactamente 0,072.
        let expected = 0.7 * SECONDS_PER_CHAR_EN + 0.3 * (6.0 * f64::from(1.2f32) / 100.0);
        assert!(
            (controller.coefficient_en - expected).abs() < 1e-12,
            "coeficiente {} != {expected}",
            controller.coefficient_en
        );
        assert_eq!(controller.coefficient_es, SECONDS_PER_CHAR_ES);
        assert!((controller.lag_secs - 1.0).abs() < 1e-12);

        // Una frase más corta que su original no deja el retraso negativo.
        controller.observe(&text_of(100), "en", 5.0, 4.0, 1.0);
        assert_eq!(controller.lag_secs, 0.0);
    }

    /// Los casos degenerados piden el ritmo natural y no alteran el estado.
    #[test]
    fn degenerate_inputs_are_natural_and_stateless() {
        let controller = TempoController::new();
        assert_eq!(controller.plan("", "es", 5.0), MIN_RATE);
        assert_eq!(controller.plan("   ", "es", 5.0), MIN_RATE);
        assert_eq!(controller.plan("hola", "es", 0.0), MIN_RATE);
        assert_eq!(controller.plan("hola", "es", -1.0), MIN_RATE);
        assert_eq!(controller.plan("hola", "fr", 5.0), MIN_RATE);

        let mut observed = TempoController::new();
        observed.observe("", "es", 5.0, 9.0, 1.4);
        observed.observe("hola", "es", 0.0, 9.0, 1.4);
        observed.observe("hola", "fr", 5.0, 9.0, 1.4);
        assert_eq!(observed, TempoController::new());
    }

    /// Secuencia de tres segmentos: el retraso y el coeficiente ajustado se
    /// arrastran a la planificación siguiente, con valores calculados a mano.
    #[test]
    fn three_segment_sequence_carries_state() {
        let mut controller = TempoController::new();

        // 1) `es`, 100 caracteres, original 5 s, sin retraso:
        //    estimada 6,303337 → rate 1,2606674 (verificado arriba).
        let first = controller.plan(&text_of(100), "es", 5.0);
        assert!((first - 1.2606674).abs() < 1e-6, "primer rate {first}");
        // Se entrega en 5,5 s (medio segundo de más): el retraso queda en
        // 0,5 s y el coeficiente pasa a 0,7 × 0,06303337 + 0,3 × (5,5 × rate/100).
        controller.observe(&text_of(100), "es", 5.0, 5.5, first);
        let coefficient_after_first =
            0.7 * SECONDS_PER_CHAR_ES + 0.3 * (5.5 * f64::from(first) / 100.0);
        assert!((controller.coefficient_es - coefficient_after_first).abs() < 1e-12);
        assert!((controller.lag_secs - 0.5).abs() < 1e-12);

        // 2) `es`, 90 caracteres, original 5 s: estimada con el coeficiente
        //    ajustado y objetivo 5 − 0,25 = 4,75 s.
        let second = controller.plan(&text_of(90), "es", 5.0);
        let expected_second = ((coefficient_after_first * 90.0) / 4.75)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!(
            (second - expected_second).abs() < 1e-6,
            "segundo rate {second} != {expected_second}"
        );

        // Se entrega en 4,8 s: el retraso baja a 0,5 + 4,8 − 5 = 0,3 s.
        controller.observe(&text_of(90), "es", 5.0, 4.8, second);
        assert!((controller.lag_secs - 0.3).abs() < 1e-9);

        // 3) `en` conserva su coeficiente inicial: 100 caracteres estiman
        //    6,033216 s; objetivo 5 − 0,15 = 4,85 s → cociente acotado.
        let third = controller.plan(&text_of(100), "en", 5.0);
        let expected_third =
            ((SECONDS_PER_CHAR_EN * 100.0) / 4.85).clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!(
            (third - expected_third).abs() < 1e-6,
            "tercer rate {third} != {expected_third}"
        );
        assert_eq!(controller.coefficient_en, SECONDS_PER_CHAR_EN);
    }
}
