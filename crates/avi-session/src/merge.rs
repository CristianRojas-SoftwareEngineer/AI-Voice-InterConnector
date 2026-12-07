// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Unión del texto de dos ventanas que comparten audio.
//!
//! Un corte forzado puede partir una palabra y el segmento siguiente vuelve a
//! reconocer el contexto compartido, así que concatenar sin más repite o inventa
//! palabras junto al borde. La unión alinea el final del texto acumulado con el
//! inicio del texto nuevo por las palabras normalizadas, sin fiarse de las
//! marcas de tiempo, que cada ventana estima por separado.
//!
//! La unión solo se aplica entre un segmento cerrado por corte forzado
//! (`forced_cut`) y el segmento que lo continúa. Entre segmentos separados por un
//! silencio no hay audio compartido: sus textos se concatenan sin alinear.

use avi_core::engine::WordTimestamp;
use avi_core::normalize_text;

/// Cantidad de palabras finales del texto acumulado que se comparan.
pub const ACCUMULATED_TAIL_WORDS: usize = 10;
/// Cantidad de palabras iniciales del texto nuevo que se comparan.
pub const INCOMING_HEAD_WORDS: usize = 12;
/// Largo mínimo preferido del bloque coincidente; con uno menor solo se acepta
/// un bloque de una palabra si no hay otro.
pub const PREFERRED_BLOCK_WORDS: usize = 2;

/// Palabra reconocida. Los tiempos son opcionales porque no todos los motores de
/// transcripción los entregan; no intervienen en la alineación.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
}

impl Word {
    /// Palabra sin marcas de tiempo.
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            start_sec: None,
            end_sec: None,
        }
    }

    /// Texto normalizado con `avi_core::normalize_text` y sin espacios, o vacío
    /// si la palabra solo contenía puntuación.
    fn key(&self) -> String {
        normalize_text(&self.text).trim().to_string()
    }
}

impl From<&WordTimestamp> for Word {
    fn from(word: &WordTimestamp) -> Self {
        Self {
            text: word.word.clone(),
            start_sec: Some(word.start_sec),
            end_sec: Some(word.end_sec),
        }
    }
}

/// Resultado de unir el texto nuevo con el acumulado.
#[derive(Debug, Clone, PartialEq)]
pub struct MergeResult {
    /// Texto unido: las palabras acumuladas hasta el final del bloque coincidente
    /// (o todas, si no hubo coincidencia) seguidas del resto del texto nuevo.
    pub words: Vec<Word>,
    /// Cuántas palabras del texto acumulado se conservan al comienzo de `words`.
    pub kept_accumulated: usize,
    /// Desde qué palabra del texto nuevo se añadió en `words`.
    pub incoming_from: usize,
    /// Palabras del bloque coincidente; 0 si no hubo coincidencia y se concatenó.
    pub matched_words: usize,
}

impl MergeResult {
    /// El texto unido, con las palabras separadas por un espacio.
    pub fn text(&self) -> String {
        self.words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Bloque de palabras iguales en la cola acumulada y la cabeza nueva.
struct Block {
    /// Fin exclusivo del bloque en el texto acumulado completo.
    accumulated_end: usize,
    /// Fin exclusivo del bloque en el texto nuevo.
    incoming_end: usize,
    len: usize,
}

/// Une `incoming` con `accumulated` alineando por texto normalizado: compara las
/// últimas [`ACCUMULATED_TAIL_WORDS`] palabras acumuladas con las primeras
/// [`INCOMING_HEAD_WORDS`] nuevas y toma el último bloque coincidente de al menos
/// [`PREFERRED_BLOCK_WORDS`] palabras, o de una si no hay otro. Se descarta lo
/// acumulado tras ese bloque y se añade lo nuevo tras él. Sin coincidencia se
/// concatenan los dos textos.
///
/// El último bloque es el de mayor final en el texto acumulado y, a igualdad, el
/// de mayor final en el nuevo. Las palabras que normalizadas quedan vacías no
/// coinciden con nada.
pub fn merge_window_text(accumulated: &[Word], incoming: &[Word]) -> MergeResult {
    let tail_start = accumulated.len().saturating_sub(ACCUMULATED_TAIL_WORDS);
    let tail: Vec<String> = accumulated[tail_start..].iter().map(Word::key).collect();
    let head: Vec<String> = incoming
        .iter()
        .take(INCOMING_HEAD_WORDS)
        .map(Word::key)
        .collect();

    let mut preferred: Option<Block> = None;
    let mut single: Option<Block> = None;
    for i in 0..tail.len() {
        for j in 0..head.len() {
            // Solo se parte de la primera pareja de cada diagonal para medir
            // bloques maximales.
            let starts_block = i == 0 || j == 0 || tail[i - 1] != head[j - 1];
            if !starts_block || tail[i].is_empty() || tail[i] != head[j] {
                continue;
            }
            let mut len = 1;
            while i + len < tail.len()
                && j + len < head.len()
                && !tail[i + len].is_empty()
                && tail[i + len] == head[j + len]
            {
                len += 1;
            }
            let block = Block {
                accumulated_end: tail_start + i + len,
                incoming_end: j + len,
                len,
            };
            let slot = if len >= PREFERRED_BLOCK_WORDS {
                &mut preferred
            } else {
                &mut single
            };
            let is_later = slot.as_ref().is_none_or(|best| {
                (block.accumulated_end, block.incoming_end)
                    >= (best.accumulated_end, best.incoming_end)
            });
            if is_later {
                *slot = Some(block);
            }
        }
    }

    match preferred.or(single) {
        Some(block) => {
            let mut words = accumulated[..block.accumulated_end].to_vec();
            words.extend_from_slice(&incoming[block.incoming_end..]);
            MergeResult {
                words,
                kept_accumulated: block.accumulated_end,
                incoming_from: block.incoming_end,
                matched_words: block.len,
            }
        }
        None => {
            let mut words = accumulated.to_vec();
            words.extend_from_slice(incoming);
            MergeResult {
                words,
                kept_accumulated: accumulated.len(),
                incoming_from: 0,
                matched_words: 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Word> {
        text.split_whitespace().map(Word::plain).collect()
    }

    fn merged(accumulated: &str, incoming: &str) -> MergeResult {
        merge_window_text(&words(accumulated), &words(incoming))
    }

    /// Corte dentro de «tiempo»: la ventana siguiente repite el contexto y la
    /// palabra completa; el bloque de tres palabras se conserva una sola vez.
    #[test]
    fn cut_inside_tiempo_keeps_the_shared_block_once() {
        let result = merged(
            "la voz se traduce casi en tiempo",
            "casi en tiempo real mientras sigues hablando",
        );
        assert_eq!(
            result.text(),
            "la voz se traduce casi en tiempo real mientras sigues hablando"
        );
        assert_eq!(result.matched_words, 3);
        assert_eq!(result.kept_accumulated, 7);
        assert_eq!(result.incoming_from, 3);
    }

    /// Corte dentro de «y»: la conjunción aparece al final de una ventana y al
    /// comienzo del contexto de la siguiente.
    #[test]
    fn cut_inside_y_does_not_repeat_the_conjunction() {
        let result = merged(
            "el sistema procesa el audio y",
            "el audio y luego lo traduce al inglés",
        );
        assert_eq!(
            result.text(),
            "el sistema procesa el audio y luego lo traduce al inglés"
        );
        assert_eq!(result.matched_words, 3);
    }

    /// Corte dentro de «artificial»: la primera ventana reconoce mal la palabra
    /// partida; se descarta esa cola y se toma la versión de la ventana nueva.
    #[test]
    fn cut_inside_artificial_replaces_the_truncated_word() {
        let result = merged(
            "trabaja con inteligencia artifical",
            "con inteligencia artificial para clonar la voz",
        );
        assert_eq!(
            result.text(),
            "trabaja con inteligencia artificial para clonar la voz"
        );
        assert_eq!(result.matched_words, 2);
        assert_eq!(result.kept_accumulated, 3);
        assert_eq!(result.incoming_from, 2);
    }

    #[test]
    fn matching_ignores_case_accents_and_punctuation() {
        let result = merged("Dice: «Canción», ¡Ya!", "cancion ya, otra más");
        assert_eq!(result.matched_words, 2);
        assert_eq!(result.text(), "Dice: «Canción», ¡Ya! otra más");
    }

    #[test]
    fn without_a_match_both_texts_are_concatenated() {
        let result = merged("uno dos tres", "cuatro cinco");
        assert_eq!(result.matched_words, 0);
        assert_eq!(result.text(), "uno dos tres cuatro cinco");
        assert_eq!(result.kept_accumulated, 3);
        assert_eq!(result.incoming_from, 0);
    }

    #[test]
    fn a_single_word_block_is_used_when_there_is_no_longer_one() {
        let result = merged("hablamos de la cámara", "cámara y micrófono");
        assert_eq!(result.matched_words, 1);
        assert_eq!(result.text(), "hablamos de la cámara y micrófono");
    }

    #[test]
    fn a_longer_block_wins_over_a_later_single_word() {
        let result = merged("a b c d x", "b c d y x z");
        assert_eq!(result.matched_words, 3);
        assert_eq!(result.text(), "a b c d y x z");
    }

    #[test]
    fn repeated_phrase_aligns_with_the_last_occurrence() {
        let result = merged("dice que sí que sí", "que sí y después no");
        assert_eq!(result.matched_words, 2);
        assert_eq!(result.text(), "dice que sí que sí y después no");
    }

    #[test]
    fn only_the_tail_and_the_head_are_compared() {
        let accumulated = "m n o p q r s t u v w x";
        // «m» queda fuera de las 10 palabras finales del acumulado y también fuera
        // de las 12 primeras del nuevo, igual que «w».
        let incoming = "a b c d e f g h i j k l m w";
        let result = merged(accumulated, incoming);
        assert_eq!(result.matched_words, 0);
        assert_eq!(result.words.len(), 12 + 14);
    }

    #[test]
    fn empty_inputs_are_handled() {
        assert_eq!(merged("", "hola mundo").text(), "hola mundo");
        assert_eq!(merged("hola mundo", "").text(), "hola mundo");
    }

    #[test]
    fn words_keep_their_timestamps_when_converted() {
        let word = Word::from(&WordTimestamp {
            word: "hola".to_string(),
            start_sec: 0.5,
            end_sec: 0.9,
        });
        assert_eq!(word.start_sec, Some(0.5));
        assert_eq!(word.end_sec, Some(0.9));
    }
}
