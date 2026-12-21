// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Control de tempo por frase para el doblaje en vivo.
//!
//! Cada frase doblada puede durar más que su original, y el exceso se
//! acumula como atraso de la reproducción. Este componente puro, sin E/S,
//! elige un `rate` por frase antes de sintetizarla: estima la duración
//! natural del texto que se envía al motor (ya verbalizado, con las cifras
//! en palabras) con el modelo `estimada = a + b × caracteres + c ×
//! límites`, donde `a` es el coste fijo por frase, `b` el coste por
//! carácter y `c` la pausa y el alargamiento prosódico de cada límite de
//! frase; los tres dependen del idioma de destino. Después fija una
//! duración objetivo que recupera la mitad del atraso que excede los 3 s
//! de objetivo y acota la velocidad para no ralentizar nunca ni superar el
//! máximo medido. El atraso que entra a `plan` es el real proyectado de la
//! línea de reproducción, no una suma de excesos. Tras cada frase sintetizada
//! con éxito ajusta el coste por
//! carácter con la duración realmente entregada. La adaptación es lenta
//! para no perseguir el ruido de una sola frase.
//!
//! Los parámetros se calibraron con un corpus controlado independiente, con
//! la voz `default` a ritmo 1 y los silencios de los bordes recortados a
//! 0,10 s; el tope de velocidad es el mayor valor que conservó la
//! inteligibilidad de esa voz.

/// Coste fijo por frase en inglés, en segundos.
pub const INTERCEPT_SECS_EN: f64 = 0.3639;

/// Coste fijo por frase en español, en segundos.
pub const INTERCEPT_SECS_ES: f64 = 0.3398;

/// Duración natural estimada por carácter en inglés, en segundos: el
/// coeficiente inicial del control para el idioma de destino `en`.
pub const SECONDS_PER_CHAR_EN: f64 = 0.0518;

/// Duración natural estimada por carácter en español, en segundos: el
/// coeficiente inicial del control para el idioma de destino `es`.
pub const SECONDS_PER_CHAR_ES: f64 = 0.0563;

/// Coste de cada límite de frase en inglés, en segundos: la pausa y el
/// alargamiento prosódico que añade una coma o un punto interior.
pub const SECONDS_PER_BOUNDARY_EN: f64 = 0.2808;

/// Coste de cada límite de frase en español, en segundos.
pub const SECONDS_PER_BOUNDARY_ES: f64 = 0.2670;

/// Peso del ajuste del coeficiente por carácter tras cada frase: el
/// coeficiente vigente conserva el 95 % y la medición nueva aporta el 5 %,
/// para no perseguir el ruido de una sola frase.
pub const ADJUSTMENT_WEIGHT: f64 = 0.05;

/// Atraso objetivo de la reproducción, en segundos: por debajo de él la
/// duración objetivo de cada frase es su original; lo que lo excede se
/// recupera a medias en cada frase siguiente.
pub const TARGET_LAG_SECS: f64 = 3.0;

/// Fracción del atraso sobre el objetivo que la duración objetivo de cada
/// frase intenta recuperar: la mitad.
pub const RECOVERY_FACTOR: f64 = 0.5;

/// Ritmo mínimo que pide el control: el ritmo natural. Nunca se ralentiza.
pub const MIN_RATE: f32 = 1.0;

/// Ritmo máximo que pide el control: el mayor valor medido que conservó la
/// inteligibilidad de la voz `default` con el motor 2.1.2.
pub const MAX_RATE: f32 = 1.40;

/// Duración objetivo máxima de una frase larga, en segundos. La
/// reproducción es en serie: una frase de 15 s entregada a ritmo natural
/// impone su duración entera a la siguiente, y si esta es corta hereda un
/// atraso casi igual a aquella menos su propio largo, que el control solo
/// puede recuperar en las frases siguientes. Acotar el objetivo de las
/// frases largas reparte ese coste en la propia frase larga (a lo sumo al
/// ritmo máximo) en vez de descargarlo en las cortas que la siguen.
pub const LONG_SEGMENT_TARGET_SECS: f64 = 10.0;

/// Control de tempo con estado: el coeficiente por carácter vigente por
/// idioma de destino. Se usa igual en la sesión en vivo, en `/dub` y en la
/// vía local del doblaje, siempre con un controlador nuevo por flujo.
#[derive(Debug, Clone, PartialEq)]
pub struct TempoController {
    coefficient_es: f64,
    coefficient_en: f64,
}

impl TempoController {
    /// Control nuevo: coeficientes iniciales medidos por idioma.
    pub fn new() -> Self {
        Self {
            coefficient_es: SECONDS_PER_CHAR_ES,
            coefficient_en: SECONDS_PER_CHAR_EN,
        }
    }

    /// Elige el `rate` de una frase: estima su duración natural
    /// (`a + b × caracteres + c × límites` del texto ya recortado), fija el
    /// objetivo `max(original − 0,5 × max(0, atraso − 3), 0,5 × original)`
    /// a partir del atraso proyectado de la reproducción, lo acota a
    /// [`LONG_SEGMENT_TARGET_SECS`] para que una frase larga no bloquee la
    /// reproducción de las siguientes, y acota el cociente
    /// estimada/objetivo entre [`MIN_RATE`] y [`MAX_RATE`]. Un texto vacío,
    /// una duración no positiva o un idioma distinto de `es`/`en` dan el
    /// ritmo natural.
    pub fn plan(
        &self,
        text: &str,
        language: &str,
        original_secs: f64,
        projected_lag_secs: f64,
    ) -> f32 {
        let Some(chars) = counted_chars(text) else {
            return MIN_RATE;
        };
        let (Some(coefficient), Some((intercept, per_boundary))) =
            (self.coefficient(language), fixed_costs(language))
        else {
            return MIN_RATE;
        };
        if original_secs <= 0.0 {
            return MIN_RATE;
        }
        let estimated =
            intercept + coefficient * chars as f64 + per_boundary * phrase_boundaries(text) as f64;
        let excess = (projected_lag_secs - TARGET_LAG_SECS).max(0.0);
        let target =
            (original_secs - RECOVERY_FACTOR * excess).max(RECOVERY_FACTOR * original_secs);
        let target = target.min(LONG_SEGMENT_TARGET_SECS);
        (estimated / target).clamp(f64::from(MIN_RATE), f64::from(MAX_RATE)) as f32
    }

    /// Actualiza el estado tras sintetizar una frase con éxito: ajusta el
    /// coeficiente por carácter del idioma hacia el valor medido
    /// (`(entregada × rate − a − c × límites) / caracteres`) con peso
    /// [`ADJUSTMENT_WEIGHT`]. Los casos degenerados de [`Self::plan`] no
    /// alteran el estado.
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
        let Some((intercept, per_boundary)) = fixed_costs(language) else {
            return;
        };
        if original_secs <= 0.0 {
            return;
        }
        let measured = (delivered_secs * f64::from(rate)
            - intercept
            - per_boundary * phrase_boundaries(text) as f64)
            / chars as f64;
        let coefficient = match language {
            "es" => &mut self.coefficient_es,
            _ => &mut self.coefficient_en,
        };
        *coefficient = (1.0 - ADJUSTMENT_WEIGHT) * *coefficient + ADJUSTMENT_WEIGHT * measured;
    }

    /// Coeficiente por carácter vigente del idioma de destino.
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

/// Coste fijo por frase y coste por límite del idioma de destino.
fn fixed_costs(language: &str) -> Option<(f64, f64)> {
    match language {
        "es" => Some((INTERCEPT_SECS_ES, SECONDS_PER_BOUNDARY_ES)),
        "en" => Some((INTERCEPT_SECS_EN, SECONDS_PER_BOUNDARY_EN)),
        _ => None,
    }
}

/// Caracteres del texto recortado, o `None` si queda vacío: es la base de la
/// estimación y del ajuste.
fn counted_chars(text: &str) -> Option<usize> {
    let chars = text.trim().chars().count();
    (chars > 0).then_some(chars)
}

/// Límites de frase del texto recortado: cada `, ; : —` y cada `. ! ?`
/// seguido de un espacio, sin contar el signo con el que termina el texto.
fn phrase_boundaries(text: &str) -> usize {
    let chars: Vec<char> = text.trim().chars().collect();
    let Some(last) = chars.len().checked_sub(1) else {
        return 0;
    };
    (0..last)
        .filter(|&i| match chars[i] {
            ',' | ';' | ':' | '—' => true,
            '.' | '!' | '?' => chars[i + 1].is_whitespace(),
            _ => false,
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Texto de `n` caracteres sin espacios extremos ni límites de frase.
    fn text_of(n: usize) -> String {
        "a".repeat(n)
    }

    /// Estimada, objetivo y cociente a mano: 100 caracteres en `es` estiman
    /// 0,3398 + 5,63 = 5,9698 s; con un original de 5 s y sin atraso el
    /// cociente es 1,19396, dentro de los topes.
    #[test]
    fn plan_uses_estimated_over_original_without_lag() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(100), "es", 5.0, 0.0);
        let expected = ((INTERCEPT_SECS_ES + SECONDS_PER_CHAR_ES * 100.0) / 5.0) as f32;
        assert!(
            (rate - expected).abs() < 1e-6,
            "rate {rate} != esperado {expected}"
        );
        assert!((rate - 1.19396).abs() < 1e-6, "rate {rate}");
    }

    /// Por debajo del objetivo de 3 s el atraso no acorta la duración
    /// objetivo: con 2,9 s de atraso proyectado el objetivo sigue siendo el
    /// original, y el cociente es el de sin atraso.
    #[test]
    fn plan_below_target_lag_ignores_the_lag() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(100), "es", 5.0, TARGET_LAG_SECS - 0.1);
        let expected = ((INTERCEPT_SECS_ES + SECONDS_PER_CHAR_ES * 100.0) / 5.0) as f32;
        assert!(
            (rate - expected).abs() < 1e-6,
            "rate {rate} != esperado {expected}"
        );
    }

    /// Por encima del objetivo el objetivo se acorta en la mitad del exceso:
    /// con 5 s de atraso proyectado el exceso es 2 s y el objetivo de un
    /// original de 5 s es 4 s.
    #[test]
    fn plan_recovers_half_the_excess_above_target() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(80), "es", 5.0, TARGET_LAG_SECS + 2.0);
        let expected = ((INTERCEPT_SECS_ES + SECONDS_PER_CHAR_ES * 80.0) / 4.0)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
    }

    /// Cada límite de frase suma su coste: «uno, dos. tres» tiene 14
    /// caracteres y 2 límites en `en`: 0,3639 + 0,7252 + 0,5616 = 1,6507 s;
    /// con un original de 1,4 s el cociente es 1,17907.
    #[test]
    fn plan_adds_the_boundary_cost() {
        let controller = TempoController::new();
        let rate = controller.plan("uno, dos. tres", "en", 1.4, 0.0);
        let expected = ((INTERCEPT_SECS_EN
            + SECONDS_PER_CHAR_EN * 14.0
            + SECONDS_PER_BOUNDARY_EN * 2.0)
            / 1.4) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
        assert!((rate - 1.17907).abs() < 1e-4, "rate {rate}");
    }

    #[test]
    fn counts_phrase_boundaries() {
        assert_eq!(phrase_boundaries("hola"), 0);
        // El signo final no cuenta.
        assert_eq!(phrase_boundaries("hola."), 0);
        assert_eq!(phrase_boundaries("hola,"), 0);
        assert_eq!(phrase_boundaries("  hola?  "), 0);
        assert_eq!(
            phrase_boundaries("uno, dos; tres: cuatro — cinco. seis!"),
            5
        );
        // Un punto sin espacio posterior no es un límite.
        assert_eq!(phrase_boundaries("3.5 y 4.5"), 0);
        assert_eq!(phrase_boundaries("a. b! c? d"), 3);
        assert_eq!(phrase_boundaries(""), 0);
    }

    /// Sin atraso y con la estimada por debajo del original, el cociente cae
    /// bajo el mínimo y el control pide el ritmo natural: nunca ralentiza.
    #[test]
    fn plan_never_slow_below_natural_rate() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(10), "en", 5.0, 0.0);
        assert_eq!(rate, MIN_RATE);
    }

    /// Una estimada muy superior al original topa en el máximo medido.
    #[test]
    fn plan_caps_at_max_rate() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(1000), "es", 1.0, 0.0);
        assert_eq!(rate, MAX_RATE);
    }

    /// El atraso no puede empujar el objetivo bajo la mitad del original:
    /// con 103 s de atraso proyectado el exceso es 100 s y el objetivo de
    /// un original de 5 s es 2,5 s.
    #[test]
    fn plan_target_floors_at_half_the_original() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(40), "es", 5.0, TARGET_LAG_SECS + 100.0);
        let expected = ((INTERCEPT_SECS_ES + SECONDS_PER_CHAR_ES * 40.0) / 2.5)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
    }

    /// Una frase larga (15 s de original) sin atraso proyectado no sale a
    /// ritmo natural: su objetivo se acota a 10 s y el cociente acelera,
    /// para que su reproducción no imponga su duración entera a la frase
    /// corta siguiente.
    #[test]
    fn plan_long_segment_caps_the_target_at_ten_seconds() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(200), "es", 15.0, 0.0);
        let expected = ((INTERCEPT_SECS_ES + SECONDS_PER_CHAR_ES * 200.0)
            / LONG_SEGMENT_TARGET_SECS)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
        assert!(rate > MIN_RATE, "rate {rate} debe acelerar la frase larga");
    }

    /// Una frase dentro del tope conserva su objetivo sin cambios: con
    /// 9 s de original el objetivo sigue siendo 9 s aunque la estimada
    /// supere ligeramente el tope.
    #[test]
    fn plan_segment_below_the_cap_keeps_its_target() {
        let controller = TempoController::new();
        let rate = controller.plan(&text_of(160), "es", 9.0, 0.0);
        let expected = ((INTERCEPT_SECS_ES + SECONDS_PER_CHAR_ES * 160.0) / 9.0)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!((rate - expected).abs() < 1e-6, "rate {rate} != {expected}");
    }

    /// `observe` ajusta el coeficiente hacia el valor medido.
    #[test]
    fn observe_updates_coefficient() {
        let mut controller = TempoController::new();
        // 100 caracteres en `en` sin límites, entregados en 6,0 s con rate
        // 1,2: medido (7,2 − 0,3639)/100 = 0,068361 s/carácter. Nuevo
        // coeficiente: 0,95 × 0,0518 + 0,05 × 0,068361.
        controller.observe(&text_of(100), "en", 5.0, 6.0, 1.2);
        // El `rate` viaja en `f32`: 1,2 en f32 es 1,20000004768… en f64, así
        // que la medición usa ese valor, no exactamente 1,2.
        let expected = 0.95 * SECONDS_PER_CHAR_EN
            + 0.05 * ((6.0 * f64::from(1.2f32) - INTERCEPT_SECS_EN) / 100.0);
        assert!(
            (controller.coefficient_en - expected).abs() < 1e-12,
            "coeficiente {} != {expected}",
            controller.coefficient_en
        );
        assert_eq!(controller.coefficient_es, SECONDS_PER_CHAR_ES);
    }

    /// La medición descuenta el coste de los límites de frase.
    #[test]
    fn observe_discounts_the_boundary_cost() {
        let mut controller = TempoController::new();
        // 14 caracteres y 2 límites en `es`, entregados en 2,0 s a rate 1.
        controller.observe("uno, dos. tres", "es", 5.0, 2.0, 1.0);
        let measured = (2.0 - INTERCEPT_SECS_ES - 2.0 * SECONDS_PER_BOUNDARY_ES) / 14.0;
        let expected = 0.95 * SECONDS_PER_CHAR_ES + 0.05 * measured;
        assert!((controller.coefficient_es - expected).abs() < 1e-12);
    }

    /// Los casos degenerados piden el ritmo natural y no alteran el estado.
    #[test]
    fn degenerate_inputs_are_natural_and_stateless() {
        let controller = TempoController::new();
        assert_eq!(controller.plan("", "es", 5.0, 0.0), MIN_RATE);
        assert_eq!(controller.plan("   ", "es", 5.0, 0.0), MIN_RATE);
        assert_eq!(controller.plan("hola", "es", 0.0, 0.0), MIN_RATE);
        assert_eq!(controller.plan("hola", "es", -1.0, 0.0), MIN_RATE);
        assert_eq!(controller.plan("hola", "fr", 5.0, 0.0), MIN_RATE);

        let mut observed = TempoController::new();
        observed.observe("", "es", 5.0, 9.0, 1.4);
        observed.observe("hola", "es", 0.0, 9.0, 1.4);
        observed.observe("hola", "fr", 5.0, 9.0, 1.4);
        assert_eq!(observed, TempoController::new());
    }

    /// Secuencia de tres segmentos: el coeficiente ajustado se arrastra a
    /// la planificación siguiente y el atraso entra explícito en cada
    /// llamada, con valores calculados a mano.
    #[test]
    fn three_segment_sequence_carries_state() {
        let mut controller = TempoController::new();

        // 1) `es`, 100 caracteres, original 5 s, sin atraso:
        //    estimada 5,9698 → rate 1,19396 (verificado arriba).
        let first = controller.plan(&text_of(100), "es", 5.0, 0.0);
        assert!((first - 1.19396).abs() < 1e-6, "primer rate {first}");
        // Se entrega en 5,5 s: el coeficiente pasa a
        // 0,95 × 0,0563 + 0,05 × ((5,5 × rate − 0,3398)/100).
        controller.observe(&text_of(100), "es", 5.0, 5.5, first);
        let coefficient_after_first = 0.95 * SECONDS_PER_CHAR_ES
            + 0.05 * ((5.5 * f64::from(first) - INTERCEPT_SECS_ES) / 100.0);
        assert!((controller.coefficient_es - coefficient_after_first).abs() < 1e-12);

        // 2) `es`, 90 caracteres, original 5 s, atraso proyectado 3,5 s:
        //    estimada con el coeficiente ajustado y objetivo
        //    5 − 0,5 × 0,5 = 4,75 s.
        let second = controller.plan(&text_of(90), "es", 5.0, TARGET_LAG_SECS + 0.5);
        let expected_second = ((INTERCEPT_SECS_ES + coefficient_after_first * 90.0) / 4.75)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!(
            (second - expected_second).abs() < 1e-6,
            "segundo rate {second} != {expected_second}"
        );

        controller.observe(&text_of(90), "es", 5.0, 4.8, second);

        // 3) `en` conserva su coeficiente inicial: 100 caracteres estiman
        //    0,3639 + 5,18 = 5,5439 s; con 3,3 s de atraso el objetivo es
        //    5 − 0,15 = 4,85 s → cociente 1,14308.
        let third = controller.plan(&text_of(100), "en", 5.0, TARGET_LAG_SECS + 0.3);
        let expected_third = ((INTERCEPT_SECS_EN + SECONDS_PER_CHAR_EN * 100.0) / 4.85)
            .clamp(MIN_RATE as f64, MAX_RATE as f64) as f32;
        assert!(
            (third - expected_third).abs() < 1e-6,
            "tercer rate {third} != {expected_third}"
        );
        assert!((third - 1.14308).abs() < 1e-5, "tercer rate {third}");
        assert_eq!(controller.coefficient_en, SECONDS_PER_CHAR_EN);
    }
}
