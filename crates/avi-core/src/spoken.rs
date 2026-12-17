// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Verbalización de cifras del texto que se sintetiza.
//!
//! El motor de voz pronuncia mal las cifras (en inglés las lee con las reglas
//! del español, y los números grandes salen alterados), mientras que escritas
//! en palabras se pronuncian bien. Por eso el texto que se envía al motor ya
//! va verbalizado en el idioma de destino y el control de tempo cuenta
//! exactamente ese texto.

/// Mayor entero que se verbaliza; los mayores quedan como están.
const MAX_CARDINAL: u64 = 999_999_999;

/// Texto tal como se pronuncia en el idioma de destino (`es` o `en`; con otro
/// idioma queda sin cambios). Reemplaza solo las cifras delimitadas, es decir,
/// no las que forman parte de una palabra alfanumérica como «MP3», y conserva
/// la puntuación adyacente:
///
/// - Horas `H:MM` y `HH:MM` (0–23 y 00–59).
/// - Porcentajes `N%` con `N` entero o decimal.
/// - Decimales, dígito a dígito: punto en inglés, coma en español (en español
///   también el punto cuando no es separador de miles).
/// - Separador de miles: coma en inglés y punto en español, en grupos exactos
///   de tres dígitos.
/// - Años en inglés de cuatro cifras entre 1100 y 1999 y entre 2010 y 2099,
///   dichos por pares.
/// - Cardinales hasta 999.999.999.
pub fn spoken_text(text: &str, language: &str) -> String {
    if language != "es" && language != "en" {
        return text.to_string();
    }
    let lang = Lang::of(language);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 16);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let starts_number = c.is_ascii_digit() && (i == 0 || !chars[i - 1].is_alphanumeric());
        if !starts_number {
            out.push(c);
            i += 1;
            continue;
        }
        match parse_number(&chars, i, lang) {
            Some((spoken, end)) => {
                out.push_str(&spoken);
                i = end;
            }
            None => {
                // No es una cifra delimitada: se copia la racha de dígitos
                // sin tocar.
                let end = digits_end(&chars, i);
                out.extend(&chars[i..end]);
                i = end;
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Es,
    En,
}

impl Lang {
    fn of(language: &str) -> Self {
        if language == "es" {
            Lang::Es
        } else {
            Lang::En
        }
    }

    fn thousands_separator(self) -> char {
        match self {
            Lang::Es => '.',
            Lang::En => ',',
        }
    }

    fn decimal_separator(self) -> char {
        match self {
            Lang::Es => ',',
            Lang::En => '.',
        }
    }
}

/// Fin exclusivo de la racha de dígitos que empieza en `start`.
fn digits_end(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while end < chars.len() && chars[end].is_ascii_digit() {
        end += 1;
    }
    end
}

/// Si `chars[at..]` es un separador seguido de exactamente tres dígitos que
/// no continúan con otro, devuelve el fin del grupo.
fn group_end(chars: &[char], at: usize, separator: char) -> Option<usize> {
    if chars.get(at) != Some(&separator) {
        return None;
    }
    let end = digits_end(chars, at + 1);
    (end - (at + 1) == 3).then_some(end)
}

/// Interpreta la cifra que empieza en `start` (ya delimitada por la
/// izquierda). Devuelve su texto hablado y el fin exclusivo, o `None` si no
/// está delimitada por la derecha o no se sabe verbalizar.
fn parse_number(chars: &[char], start: usize, lang: Lang) -> Option<(String, usize)> {
    let first_end = digits_end(chars, start);

    // Hora `H:MM` o `HH:MM`.
    if first_end - start <= 2
        && chars.get(first_end) == Some(&':')
        && digits_end(chars, first_end + 1) - (first_end + 1) == 2
    {
        let end = first_end + 3;
        if is_delimited_end(chars, end) {
            let hour: u64 = collect(chars, start, first_end).parse().ok()?;
            let minutes: u64 = collect(chars, first_end + 1, end).parse().ok()?;
            if hour <= 23 && minutes <= 59 {
                return Some((time_words(hour, minutes, lang), end));
            }
            // Fuera de rango no es una hora reconocible: se deja entera, sin
            // leer por separado lo que sigue a los dos puntos.
            return Some((collect(chars, start, end), end));
        }
        return None;
    }

    // Parte entera con grupos de miles. El primer grupo tiene de 1 a 3
    // dígitos para que haya separador de miles.
    let mut int_digits = collect(chars, start, first_end);
    let mut end = first_end;
    let mut grouped = false;
    if first_end - start <= 3 {
        while let Some(next) = group_end(chars, end, lang.thousands_separator()) {
            int_digits.push_str(&collect(chars, end + 1, next));
            end = next;
            grouped = true;
        }
    }

    // Decimales: separador del idioma (y el punto en español) seguido de
    // dígitos.
    let mut decimals: Option<String> = None;
    let decimal_ok = |c: char| c == lang.decimal_separator() || (lang == Lang::Es && c == '.');
    if let Some(&c) = chars.get(end) {
        if decimal_ok(c) {
            let dec_end = digits_end(chars, end + 1);
            if dec_end > end + 1 {
                decimals = Some(collect(chars, end + 1, dec_end));
                end = dec_end;
            }
        }
    }

    let percent = chars.get(end) == Some(&'%');
    if percent {
        end += 1;
    }
    if !is_delimited_end(chars, end) {
        return None;
    }

    let span = collect(chars, start, end);
    let value: u64 = int_digits.parse().ok()?;
    if value > MAX_CARDINAL {
        return Some((span, end));
    }
    let mut spoken = match &decimals {
        Some(digits) => {
            let mut words = cardinal(value, lang);
            words.push_str(match lang {
                Lang::En => " point",
                Lang::Es => " coma",
            });
            for d in digits.chars() {
                words.push(' ');
                words.push_str(&cardinal(u64::from(d.to_digit(10)?), lang));
            }
            words
        }
        None if !grouped && lang == Lang::En && is_year(value, first_end - start) => {
            year_words_en(value)
        }
        None if lang == Lang::Es && !percent => {
            let next = next_word(chars, end);
            if is_feminine_noun(&next) {
                cardinal_es_feminine(value)
            } else if counts_a_noun(&next) {
                apocope(&cardinal(value, lang))
            } else {
                cardinal(value, lang)
            }
        }
        None => cardinal(value, lang),
    };
    if percent {
        spoken.push_str(match lang {
            Lang::En => " percent",
            Lang::Es => " por ciento",
        });
    }
    Some((spoken, end))
}

/// Palabra que sigue a la cifra tras los espacios, en minúsculas; vacía si
/// sigue puntuación o el fin del texto.
fn next_word(chars: &[char], end: usize) -> String {
    let mut i = end;
    while chars.get(i).is_some_and(|c| *c == ' ') {
        i += 1;
    }
    chars[i.min(chars.len())..]
        .iter()
        .take_while(|c| c.is_alphabetic())
        .collect::<String>()
        .to_lowercase()
}

/// La palabra que sigue es un sustantivo contado y no una palabra funcional:
/// ante él, «uno» se apocopa («un libro», «veintiún días»), pero no en
/// «uno de enero» ni en «uno y dos».
fn counts_a_noun(word: &str) -> bool {
    const FUNCTION_WORDS: [&str; 18] = [
        "de", "del", "y", "e", "o", "u", "a", "al", "en", "por", "para", "con", "sin", "que",
        "como", "más", "menos", "entre",
    ];
    !word.is_empty() && !FUNCTION_WORDS.contains(&word)
}

/// En español el número concuerda en género con el sustantivo que cuenta:
/// «doscientas copias», «veintiuna personas». La palabra que sigue a la cifra
/// se toma por femenina si termina en «a»/«as» (salvo masculinos frecuentes
/// como «día» o «problema») o en «dad», «ción», «sión», «tud» o «umbre» y sus
/// plurales. Es una heurística: los femeninos en «e» («noche», «gente») se
/// leen en masculino.
fn is_feminine_noun(word: &str) -> bool {
    const MASCULINE_IN_A: [&str; 14] = [
        "día", "mapa", "problema", "programa", "sistema", "tema", "idioma", "clima", "planeta",
        "poema", "esquema", "dilema", "drama", "pijama",
    ];
    const FEMININE_ENDINGS: [&str; 10] = [
        "dad", "dades", "ción", "ciones", "sión", "siones", "tud", "tudes", "umbre", "umbres",
    ];
    if word.is_empty() {
        return false;
    }
    let singular = word.strip_suffix('s').unwrap_or(word);
    if MASCULINE_IN_A.contains(&singular) {
        return false;
    }
    singular.ends_with('a') || FEMININE_ENDINGS.iter().any(|e| word.ends_with(e))
}

/// Cardinal femenino en español: los cientos y el «uno» final de la parte
/// menor que un millón concuerdan («doscientas mil», «ciento una»); los
/// millones siguen en masculino porque cuentan «millones».
fn cardinal_es_feminine(n: u64) -> String {
    let millions = n / 1_000_000;
    let low = n % 1_000_000;
    let mut parts: Vec<String> = Vec::new();
    if millions > 0 {
        parts.push(cardinal(millions * 1_000_000, Lang::Es));
    }
    if low > 0 {
        let mut words = cardinal(low, Lang::Es).replace("ientos", "ientas");
        if let Some(stem) = words.strip_suffix("uno") {
            words = format!("{stem}una");
        }
        parts.push(words);
    }
    if parts.is_empty() {
        return cardinal(n, Lang::Es);
    }
    parts.join(" ")
}

/// La cifra no continúa con una letra o un dígito.
fn is_delimited_end(chars: &[char], end: usize) -> bool {
    chars.get(end).is_none_or(|c| !c.is_alphanumeric())
}

fn collect(chars: &[char], from: usize, to: usize) -> String {
    chars[from..to].iter().collect()
}

fn time_words(hour: u64, minutes: u64, lang: Lang) -> String {
    let hour_words = cardinal(hour, lang);
    match (lang, minutes) {
        (Lang::En, 0) => format!("{hour_words} o'clock"),
        (Lang::En, 1..=9) => format!("{hour_words} oh {}", cardinal(minutes, lang)),
        (Lang::En, _) => format!("{hour_words} {}", cardinal(minutes, lang)),
        (Lang::Es, 0) => format!("{hour_words} en punto"),
        (Lang::Es, _) => format!("{hour_words} y {}", cardinal(minutes, lang)),
    }
}

/// Un entero de cuatro cifras sin separadores que se lee como año.
fn is_year(value: u64, digits: usize) -> bool {
    digits == 4 && ((1100..=1999).contains(&value) || (2010..=2099).contains(&value))
}

/// Año en inglés por pares: «nineteen ninety-nine», «twenty twenty-five»,
/// «nineteen hundred», «nineteen oh five».
fn year_words_en(year: u64) -> String {
    let (high, low) = (year / 100, year % 100);
    let high_words = cardinal(high, Lang::En);
    match low {
        0 => format!("{high_words} hundred"),
        1..=9 => format!("{high_words} oh {}", cardinal(low, Lang::En)),
        _ => format!("{high_words} {}", cardinal(low, Lang::En)),
    }
}

/// Cardinal de 0 a 999.999.999 en palabras.
fn cardinal(n: u64, lang: Lang) -> String {
    if n == 0 {
        return match lang {
            Lang::En => "zero".to_string(),
            Lang::Es => "cero".to_string(),
        };
    }
    let millions = n / 1_000_000;
    let thousands = n / 1_000 % 1_000;
    let rest = n % 1_000;
    let mut parts: Vec<String> = Vec::new();
    match lang {
        Lang::En => {
            if millions > 0 {
                parts.push(format!("{} million", below_thousand_en(millions)));
            }
            if thousands > 0 {
                parts.push(format!("{} thousand", below_thousand_en(thousands)));
            }
            if rest > 0 {
                parts.push(below_thousand_en(rest));
            }
        }
        Lang::Es => {
            if millions == 1 {
                parts.push("un millón".to_string());
            } else if millions > 1 {
                parts.push(format!(
                    "{} millones",
                    apocope(&below_thousand_es(millions))
                ));
            }
            if thousands == 1 {
                parts.push("mil".to_string());
            } else if thousands > 1 {
                parts.push(format!("{} mil", apocope(&below_thousand_es(thousands))));
            }
            if rest > 0 {
                parts.push(below_thousand_es(rest));
            }
        }
    }
    parts.join(" ")
}

/// Apocopa el «uno» final antes de «mil» y «millones».
fn apocope(words: &str) -> String {
    if let Some(stem) = words.strip_suffix("veintiuno") {
        format!("{stem}veintiún")
    } else if let Some(stem) = words.strip_suffix("uno") {
        format!("{stem}un")
    } else {
        words.to_string()
    }
}

/// Palabras de 1 a 999 en inglés, sin «and».
fn below_thousand_en(n: u64) -> String {
    const UNITS: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let below_hundred = |n: u64| -> String {
        if n < 20 {
            UNITS[n as usize].to_string()
        } else if n.is_multiple_of(10) {
            TENS[(n / 10 - 2) as usize].to_string()
        } else {
            format!(
                "{}-{}",
                TENS[(n / 10 - 2) as usize],
                UNITS[(n % 10) as usize]
            )
        }
    };
    if n < 100 {
        below_hundred(n)
    } else if n.is_multiple_of(100) {
        format!("{} hundred", UNITS[(n / 100) as usize])
    } else {
        format!(
            "{} hundred {}",
            UNITS[(n / 100) as usize],
            below_hundred(n % 100)
        )
    }
}

/// Palabras de 1 a 999 en español.
fn below_thousand_es(n: u64) -> String {
    const UNITS: [&str; 30] = [
        "cero",
        "uno",
        "dos",
        "tres",
        "cuatro",
        "cinco",
        "seis",
        "siete",
        "ocho",
        "nueve",
        "diez",
        "once",
        "doce",
        "trece",
        "catorce",
        "quince",
        "dieciséis",
        "diecisiete",
        "dieciocho",
        "diecinueve",
        "veinte",
        "veintiuno",
        "veintidós",
        "veintitrés",
        "veinticuatro",
        "veinticinco",
        "veintiséis",
        "veintisiete",
        "veintiocho",
        "veintinueve",
    ];
    const TENS: [&str; 7] = [
        "treinta",
        "cuarenta",
        "cincuenta",
        "sesenta",
        "setenta",
        "ochenta",
        "noventa",
    ];
    const HUNDREDS: [&str; 9] = [
        "ciento",
        "doscientos",
        "trescientos",
        "cuatrocientos",
        "quinientos",
        "seiscientos",
        "setecientos",
        "ochocientos",
        "novecientos",
    ];
    let below_hundred = |n: u64| -> String {
        if n < 30 {
            UNITS[n as usize].to_string()
        } else if n.is_multiple_of(10) {
            TENS[(n / 10 - 3) as usize].to_string()
        } else {
            format!(
                "{} y {}",
                TENS[(n / 10 - 3) as usize],
                UNITS[(n % 10) as usize]
            )
        }
    };
    if n < 100 {
        below_hundred(n)
    } else if n == 100 {
        "cien".to_string()
    } else if n.is_multiple_of(100) {
        // Las centenas exactas no llevan «ciento».
        HUNDREDS[(n / 100 - 1) as usize].to_string()
    } else {
        format!(
            "{} {}",
            HUNDREDS[(n / 100 - 1) as usize],
            below_hundred(n % 100)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verbalizes_times_in_english() {
        assert_eq!(spoken_text("at 7:15 sharp", "en"), "at seven fifteen sharp");
        assert_eq!(spoken_text("at 7:05.", "en"), "at seven oh five.");
        assert_eq!(spoken_text("at 12:00", "en"), "at twelve o'clock");
        assert_eq!(spoken_text("at 23:59", "en"), "at twenty-three fifty-nine");
    }

    #[test]
    fn verbalizes_times_in_spanish() {
        assert_eq!(spoken_text("a las 7:15", "es"), "a las siete y quince");
        assert_eq!(spoken_text("a las 7:05,", "es"), "a las siete y cinco,");
        assert_eq!(spoken_text("a las 12:00", "es"), "a las doce en punto");
    }

    #[test]
    fn invalid_times_are_not_times() {
        // Hora fuera de rango: no es una hora y queda entera.
        assert_eq!(spoken_text("24:00", "en"), "24:00");
        assert_eq!(spoken_text("7:15pm", "en"), "7:15pm");
    }

    #[test]
    fn verbalizes_percentages() {
        assert_eq!(
            spoken_text("up 45% today", "en"),
            "up forty-five percent today"
        );
        assert_eq!(
            spoken_text("un 45% más", "es"),
            "un cuarenta y cinco por ciento más"
        );
        assert_eq!(spoken_text("3.5%", "en"), "three point five percent");
        assert_eq!(spoken_text("3,5%", "es"), "tres coma cinco por ciento");
    }

    #[test]
    fn verbalizes_decimals_digit_by_digit() {
        assert_eq!(spoken_text("3.5", "en"), "three point five");
        assert_eq!(spoken_text("3.25 now", "en"), "three point two five now");
        assert_eq!(spoken_text("3,5", "es"), "tres coma cinco");
        assert_eq!(spoken_text("3,05", "es"), "tres coma cero cinco");
        // En español el punto también es decimal si no agrupa tres dígitos.
        assert_eq!(spoken_text("3.5", "es"), "tres coma cinco");
    }

    #[test]
    fn thousands_separators_group_exactly_three_digits() {
        assert_eq!(spoken_text("2,500", "en"), "two thousand five hundred");
        assert_eq!(spoken_text("2.500", "es"), "dos mil quinientos");
        assert_eq!(
            spoken_text("1,200,000", "en"),
            "one million two hundred thousand"
        );
        assert_eq!(spoken_text("1.200.000", "es"), "un millón doscientos mil");
        assert_eq!(
            spoken_text("1.234,5", "es"),
            "mil doscientos treinta y cuatro coma cinco"
        );
        // Un grupo de más de tres dígitos no es separador de miles.
        assert_eq!(spoken_text("2,5000", "en"), "two,five thousand");
    }

    #[test]
    fn english_years_are_read_in_pairs() {
        assert_eq!(spoken_text("in 1999", "en"), "in nineteen ninety-nine");
        assert_eq!(spoken_text("in 2025", "en"), "in twenty twenty-five");
        assert_eq!(spoken_text("in 1900", "en"), "in nineteen hundred");
        assert_eq!(spoken_text("in 1905", "en"), "in nineteen oh five");
        assert_eq!(spoken_text("in 2000", "en"), "in two thousand");
        assert_eq!(spoken_text("in 2005", "en"), "in two thousand five");
        // Fuera de los rangos de años es un cardinal.
        assert_eq!(spoken_text("1050", "en"), "one thousand fifty");
        assert_eq!(spoken_text("2100", "en"), "two thousand one hundred");
    }

    #[test]
    fn spanish_years_are_cardinals() {
        assert_eq!(
            spoken_text("en 1999", "es"),
            "en mil novecientos noventa y nueve"
        );
        assert_eq!(spoken_text("en 2025", "es"), "en dos mil veinticinco");
    }

    #[test]
    fn english_cardinals() {
        assert_eq!(spoken_text("0", "en"), "zero");
        assert_eq!(
            spoken_text("21 and 105", "en"),
            "twenty-one and one hundred five"
        );
        assert_eq!(spoken_text("2500", "en"), "two thousand five hundred");
        assert_eq!(spoken_text("999", "en"), "nine hundred ninety-nine");
        assert_eq!(
            spoken_text("999999999", "en"),
            "nine hundred ninety-nine million nine hundred ninety-nine thousand nine hundred ninety-nine"
        );
    }

    #[test]
    fn spanish_cardinals() {
        assert_eq!(spoken_text("0", "es"), "cero");
        assert_eq!(spoken_text("21", "es"), "veintiuno");
        assert_eq!(spoken_text("32", "es"), "treinta y dos");
        assert_eq!(spoken_text("100", "es"), "cien");
        assert_eq!(spoken_text("101", "es"), "ciento uno");
        assert_eq!(spoken_text("1000", "es"), "mil");
        assert_eq!(spoken_text("21000", "es"), "veintiún mil");
        assert_eq!(spoken_text("31000", "es"), "treinta y un mil");
        assert_eq!(spoken_text("101000", "es"), "ciento un mil");
        assert_eq!(spoken_text("100000", "es"), "cien mil");
        assert_eq!(spoken_text("2500", "es"), "dos mil quinientos");
        assert_eq!(spoken_text("1000000", "es"), "un millón");
        assert_eq!(spoken_text("21000000", "es"), "veintiún millones");
        assert_eq!(spoken_text("2000000", "es"), "dos millones");
    }

    #[test]
    fn large_numbers_and_other_languages_stay_untouched() {
        assert_eq!(spoken_text("1000000000", "en"), "1000000000");
        assert_eq!(spoken_text("1.000.000.000", "es"), "1.000.000.000");
        assert_eq!(spoken_text("in 2024", "fr"), "in 2024");
        assert_eq!(spoken_text("a 7:15", "fr"), "a 7:15");
    }

    #[test]
    fn only_delimited_digits_are_replaced() {
        assert_eq!(spoken_text("MP3 player", "en"), "MP3 player");
        assert_eq!(spoken_text("3x faster", "en"), "3x faster");
        assert_eq!(spoken_text("a1 b22", "en"), "a1 b22");
        assert_eq!(spoken_text("(5) and \"7\".", "en"), "(five) and \"seven\".");
        assert_eq!(spoken_text("costs 3.", "en"), "costs three.");
        assert_eq!(spoken_text("1, 2 y 3.", "es"), "uno, dos y tres.");
    }

    #[test]
    fn spanish_numbers_agree_with_feminine_nouns() {
        assert_eq!(
            spoken_text("2500 copias", "es"),
            "dos mil quinientas copias"
        );
        assert_eq!(
            spoken_text("1.200.000 unidades", "es"),
            "un millón doscientas mil unidades"
        );
        assert_eq!(spoken_text("21 personas", "es"), "veintiuna personas");
        assert_eq!(spoken_text("101 ciudades", "es"), "ciento una ciudades");
        assert_eq!(spoken_text("300 canciones", "es"), "trescientas canciones");
        assert_eq!(
            spoken_text("200 millones de personas", "es"),
            "doscientos millones de personas"
        );
    }

    #[test]
    fn spanish_masculine_nouns_take_apocope() {
        assert_eq!(spoken_text("200 libros", "es"), "doscientos libros");
        assert_eq!(spoken_text("21 días", "es"), "veintiún días");
        assert_eq!(spoken_text("1 libro", "es"), "un libro");
        assert_eq!(spoken_text("300 problemas", "es"), "trescientos problemas");
        // Ante una palabra funcional o sin sustantivo, «uno» se mantiene.
        assert_eq!(spoken_text("el 1 de enero", "es"), "el uno de enero");
        assert_eq!(spoken_text("1, 2 y 3.", "es"), "uno, dos y tres.");
    }
}
