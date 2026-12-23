// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Motor de traducción (OPUS-MT tc-big vía `ct2rs`).
//!
//! Expone `Ct2TranslationEngine`, implementación de
//! `avi_core::engine::TranslationEngine` que carga un modelo OPUS-MT
//! tc-big convertido a CT2 y traduce texto con la tokenización del
//! contrato del motor: SentencePiece embebido, cuya codificación añade la
//! marca de fin de frase (no se añade texto a la fuente), sin
//! `sacremoses` ni `MarianTokenizer`. Además de traducir por oraciones,
//! sabe continuar una traducción a partir de las unidades anteriores ya
//! emitidas de la misma sesión.

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

use avi_core::engine::{HierarchicalSegmenter, Segmenter};
// Estos símbolos solo los consume el motor real (`Ct2TranslationEngine`),
// gateado tras `native-translation`; sin el feature quedarían sin uso, por eso
// el import se gatea junto con él.
#[cfg(feature = "native-translation")]
use avi_core::engine::{available_threads, TranslationEngine};
#[cfg(feature = "native-translation")]
use ct2rs::{ComputeType, Config, Translator};

/// Motor de traducción real sobre un modelo OPUS-MT tc-big en formato CT2.
#[cfg(feature = "native-translation")]
pub struct Ct2TranslationEngine {
    translator: Translator<ct2rs::tokenizers::sentencepiece::Tokenizer>,
    // Procesador de destino aparte: el tokenizador del traductor no lo
    // expone y el prefijo de una continuación se tokeniza con target.spm.
    target: sentencepiece::SentencePieceProcessor,
}

#[cfg(feature = "native-translation")]
impl Ct2TranslationEngine {
    /// Carga el modelo CT2 ubicado en `model_dir`.
    pub fn new(model_dir: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        let model_dir = model_dir.as_ref();
        let translator = Translator::with_tokenizer(
            model_dir,
            ct2rs::tokenizers::sentencepiece::Tokenizer::new(model_dir)?,
            &Config {
                compute_type: ComputeType::INT8,
                // Núcleos físicos del equipo del usuario: más hilos que núcleos
                // físicos degradan el throughput de CT2.
                num_threads_per_replica: available_threads(),
                ..Default::default()
            },
        )?;
        let target = sentencepiece::SentencePieceProcessor::open(model_dir.join("target.spm"))?;
        Ok(Self { translator, target })
    }

    /// Traduce un lote de oraciones en una única llamada a `translate_batch`,
    /// replicando el pre/post procesamiento por ítem de `translate`:
    /// construye las opciones una sola vez y sanea cada hipótesis (marca
    /// final de fin de frase + espacios).
    fn translate_sentence_batch(&self, sentences: &[String]) -> anyhow::Result<Vec<String>> {
        // La dirección de traducción la fija el modelo con el que se construyó
        // el motor (`opus-mt-tc-big-es-en` u `opus-mt-tc-big-en-es`). No se
        // añade texto a la fuente: el tokenizador SentencePiece añade la
        // marca de fin de frase al codificar cada oración.
        // `beam_size: 1` fija la búsqueda voraz de forma explícita en toda
        // llamada, y `disable_unk` suprime la generación del token `<unk>`
        // en la hipótesis, para que no aparezca `<unk>` crudo en la salida
        // ante vocabulario fuera de cobertura.
        let options = ct2rs::TranslationOptions {
            beam_size: 1,
            disable_unk: true,
            ..Default::default()
        };
        let results = self.translator.translate_batch(sentences, &options, None)?;
        if results.len() != sentences.len() {
            anyhow::bail!(
                "translate_batch devolvió {} resultados para {} oraciones",
                results.len(),
                sentences.len()
            );
        }
        Ok(results
            .into_iter()
            .map(|(translated, _)| {
                // La hipótesis del decoder termina con el token `</s>` (EOS),
                // que el detokenizador de ct2rs reconstruye como texto literal;
                // el contrato lo elimina al decodificar con el SentencePiece
                // destino (los símbolos de control decodifican a cadena vacía).
                // Se sanea aquí para preservar la salida esperada.
                translated.trim_end_matches("</s>").trim_end().to_string()
            })
            .collect())
    }
}

#[cfg(feature = "native-translation")]
impl TranslationEngine for Ct2TranslationEngine {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        // Esta ruta y la función libre `translate` comparten la segmentación:
        // el texto se parte en párrafos y oraciones, se traduce por lotes con
        // `translate_sentence_batch` (haz 1 y marca del tokenizador, hipótesis
        // saneada) y se reensambla igual en ambas.
        translate_segmented(text, &|sentences: &[String]| {
            self.translate_sentence_batch(sentences)
        })
    }

    fn translate_continuation(
        &self,
        previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String> {
        let source = continuation_source(previous, current);
        let prefix_text = continuation_prefix(previous);
        // Prefijo duro: las traducciones ya emitidas tokenizadas con el
        // SentencePiece de destino. El motor continúa desde ahí y solo
        // devuelve lo que sigue al prefijo.
        let pieces: Vec<String> = if prefix_text.is_empty() {
            Vec::new()
        } else {
            self.target
                .encode(&prefix_text)
                .map_err(|e| anyhow::anyhow!("tokenizar el prefijo de destino: {e}"))?
                .into_iter()
                .map(|piece| piece.piece)
                .collect()
        };
        let options = ct2rs::TranslationOptions {
            beam_size: 1,
            disable_unk: true,
            ..Default::default()
        };
        let results = self.translator.translate_batch_with_target_prefix(
            &[source.as_str()],
            &vec![pieces],
            &options,
            None,
        )?;
        let (translated, _) = results.into_iter().next().ok_or_else(|| {
            anyhow::anyhow!("translate_batch_with_target_prefix no devolvió ninguna hipótesis")
        })?;
        Ok(translated.trim_end_matches("</s>").trim().to_string())
    }
}

/// Fuente de una continuación: las fuentes anteriores y la actual unidas
/// por un espacio. Lógica pura: se mantiene compilable/testeable sin el
/// feature `native-translation`.
#[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
fn continuation_source(previous: &[(String, String)], current: &str) -> String {
    previous
        .iter()
        .map(|(source, _)| source.as_str())
        .chain([current])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Prefijo de destino en texto de una continuación: las traducciones ya
/// emitidas de las unidades anteriores, unidas por un espacio.
#[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
fn continuation_prefix(previous: &[(String, String)]) -> String {
    previous
        .iter()
        .map(|(_, emitted)| emitted.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Tope de oraciones por lote de traducción: un párrafo con más oraciones se
/// parte en grupos de `MAX_SENTENCES_PER_BATCH` para acotar la memoria y la
/// latencia de cada llamada a `translate_batch`.
///
/// Lógica pura: se mantiene compilable/testeable sin el feature
/// `native-translation`; `allow(dead_code)` evita el warning-as-error cuando su
/// único consumidor de producción (`translate`) queda fuera del build.
#[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
const MAX_SENTENCES_PER_BATCH: usize = 10;

/// Traduce los párrafos agrupando sus oraciones en lotes de a lo sumo
/// `MAX_SENTENCES_PER_BATCH`, una llamada a `translator` por lote, y devuelve el
/// mismo anidamiento de párrafos que la entrada. Las oraciones vacías (p. ej.
/// los párrafos generados por `"\n\n"` consecutivos) no se traducen pero el
/// párrafo conserva su posición como lista vacía para no alterar el
/// reensamblado posterior.
#[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
#[allow(clippy::type_complexity)]
fn translate_batches_by_paragraph(
    paragraphs: Vec<Vec<String>>,
    translator: &dyn Fn(&[String]) -> anyhow::Result<Vec<String>>,
) -> anyhow::Result<Vec<Vec<String>>> {
    let mut result = Vec::with_capacity(paragraphs.len());
    for paragraph in paragraphs {
        let sentences: Vec<String> = paragraph.into_iter().filter(|s| !s.is_empty()).collect();
        let mut translated = Vec::with_capacity(sentences.len());
        for batch in sentences.chunks(MAX_SENTENCES_PER_BATCH) {
            translated.extend(translator(batch)?);
        }
        result.push(translated);
    }
    Ok(result)
}

/// Segmenta `text` jerárquicamente, traduce cada párrafo por lotes con
/// `translator` (una llamada por lote, ver `translate_batches_by_paragraph`) y
/// reensambla: oraciones unidas con espacio dentro de cada párrafo y párrafos
/// unidos con `"\n\n"`. Es la única traducción segmentada: la comparten la
/// función libre `translate` y el motor que usa el daemon.
#[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
#[allow(clippy::type_complexity)]
fn translate_segmented(
    text: &str,
    translator: &dyn Fn(&[String]) -> anyhow::Result<Vec<String>>,
) -> anyhow::Result<String> {
    let paragraphs = HierarchicalSegmenter::default().segment(text);
    let translated = translate_batches_by_paragraph(paragraphs, translator)?;
    Ok(translated
        .into_iter()
        .map(|sentences| sentences.join(" "))
        .collect::<Vec<_>>()
        .join("\n\n"))
}

/// Traduce `text` con el modelo de `model_dir` (que fija la dirección del par)
/// segmentando jerárquicamente y reensamblando el resultado: segmentos unidos
/// con espacio dentro de cada párrafo y párrafos unidos con `"\n\n"`.
/// Precondición: el idioma de origen y el de destino difieren; el passthrough
/// se resuelve en la capa CLI antes de llamar a esta función.
#[cfg(feature = "native-translation")]
pub fn translate(text: &str, model_dir: impl AsRef<std::path::Path>) -> anyhow::Result<String> {
    let engine = Ct2TranslationEngine::new(model_dir)?;
    translate_segmented(text, &|sentences: &[String]| {
        engine.translate_sentence_batch(sentences)
    })
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    // `HierarchicalSegmenter`/`Segmenter` los usan los tests puros de lote; el
    // trait `TranslationEngine` solo lo usan los tests del motor real (gateados).
    #[cfg(feature = "native-translation")]
    use avi_core::engine::{levenshtein_words, TranslationEngine};
    use avi_core::engine::{HierarchicalSegmenter, Segmenter};

    /// Directorio del snapshot del modelo de traducción del par, exigiendo
    /// `model.bin`. La caché de modelos vive fuera del repo y la provisiona
    /// `ai-voice-interconnector setup`.
    #[cfg(feature = "native-translation")]
    fn require_ct2(pair: &str) -> std::path::PathBuf {
        let model_dir = avi_store::ModelStore::new()
            .expect("la raíz de modelos debe resolverse")
            .model_dir(&avi_shared::paths::translation_model_name(pair));
        let weights = model_dir.join("model.bin");
        std::fs::metadata(&weights).unwrap_or_else(|e| {
            panic!(
                "falta {} ({e}): provisiona el modelo CT2 con `ai-voice-interconnector setup`",
                weights.display()
            )
        });
        model_dir
    }

    /// Carga el modelo OPUS-MT tc-big es→en real (ya convertido a CT2 y
    /// provisionado) vía `Ct2TranslationEngine` y traduce un texto corto,
    /// verificando que el resultado no esté vacío.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo CT2 es-en"]
    fn ct2translationengine_translates_real_text() {
        use crate::Ct2TranslationEngine;

        let model_dir = require_ct2("es-en");

        let engine = Ct2TranslationEngine::new(&model_dir)
            .expect("el modelo opus-mt-tc-big-es-en debe cargar pesos CT2 reales desde disco");
        let translated = engine
            .translate("Hola, ¿cómo estás?")
            .expect("la traducción debe completarse");

        assert!(
            !translated.trim().is_empty(),
            "la traducción no debe estar vacía"
        );
        assert!(
            !translated.contains("</s>"),
            "el token EOS de origen no debe filtrarse a la salida"
        );
    }

    /// Un texto corto de varias oraciones se traduce entero: el modelo
    /// descarta lo que siga a la primera si las recibe juntas.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere los modelos CT2 es-en y en-es"]
    fn ct2translationengine_keeps_every_short_sentence() {
        use crate::Ct2TranslationEngine;

        for (pair, text, expected) in [
            (
                "es-en",
                "Y eso es todo. Gracias por escucharme.",
                ["it", "Thank"],
            ),
            (
                "es-en",
                "No es mi parte favorita. Pongo música.",
                ["favorite", "music"],
            ),
            (
                "en-es",
                "Can you believe it? Thank you for listening.",
                ["creer", "racias"],
            ),
        ] {
            let engine =
                Ct2TranslationEngine::new(require_ct2(pair)).expect("el modelo CT2 debe cargar");
            let translated = engine.translate(text).expect("la traducción se completa");
            for word in expected {
                assert!(
                    translated.contains(word),
                    "falta {word:?} al traducir {text:?}: {translated:?}"
                );
            }
        }
    }

    /// Carga un modelo CT2 real (OPUS-MT tc-big es→en, ya convertido y
    /// validado en disco) construido como el motor —`with_tokenizer` con el
    /// tokenizador SentencePiece— y ejecuta una traducción corta sin añadir
    /// texto a la fuente, verificando que la salida no esté vacía. Reside
    /// en este crate porque usa `ct2rs::Translator`, el runtime CT2 de la
    /// traducción.
    ///
    /// La marca de fin de frase la añade el tokenizador SentencePiece de
    /// ct2rs al codificar el origen: la fuente va sin ningún agregado y el
    /// modelo recibe la marca real como token, no como texto escrito a mano.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo CT2 es-en"]
    fn ct2rs_loads_tc_big_model_and_translates() {
        use ct2rs::{Config, Translator};

        let model_dir = require_ct2("es-en");

        let translator = Translator::with_tokenizer(
            &model_dir,
            ct2rs::tokenizers::sentencepiece::Tokenizer::new(&model_dir)
                .expect("el tokenizador SentencePiece del modelo debe cargar"),
            &Config::default(),
        )
        .expect("el modelo opus-mt-tc-big-es-en debe cargar pesos CT2 reales desde disco");

        let sources = vec!["Hola, ¿cómo estás?"];
        let options = ct2rs::TranslationOptions {
            beam_size: 1,
            ..Default::default()
        };
        let results = translator
            .translate_batch(&sources, &options, None)
            .expect("translate_batch debe ejecutar sobre el modelo cargado");

        assert!(!results.is_empty(), "debe producirse al menos un resultado");
        let (translated, _) = &results[0];
        assert!(
            !translated.trim().is_empty(),
            "la traducción no debe estar vacía"
        );
    }

    /// Con el primer fragmento ya traducido como contexto, la continuación
    /// del segundo devuelve solo lo que sigue: no repite la primera salida
    /// ni lleva la marca de fin de frase. El contexto que se guarda es la
    /// traducción emitida tras la regla de signo de la sesión (la fuente
    /// termina en coma y la salida en punto se guarda con coma): un
    /// prefijo terminado en punto hace que el modelo emita el fin de
    /// secuencia y la continuación salga vacía.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo tc-big es-en"]
    fn ct2_translation_continuation_returns_only_the_continuation() {
        use crate::Ct2TranslationEngine;
        use avi_core::engine::TranslationEngine;

        let engine = Ct2TranslationEngine::new(require_ct2("es-en"))
            .expect("el modelo opus-mt-tc-big-es-en debe cargar pesos CT2 reales desde disco");

        let first_source = "Cuando apago la luz, la casa queda en completo silencio,";
        let first = engine
            .translate_continuation(&[], first_source)
            .expect("la primera traducción debe completarse");
        assert!(
            !first.trim().is_empty(),
            "la primera salida no debe estar vacía"
        );
        assert!(
            !first.contains("</s>"),
            "la marca no debe filtrarse: {first}"
        );

        // Traducción guardada tras la regla de signo: si la fuente termina
        // en coma y la salida en punto, se sustituye el signo final.
        let mut stored_first = first.clone();
        if first_source.ends_with(',') && stored_first.ends_with('.') {
            stored_first.pop();
            stored_first.push(',');
        }

        let second = engine
            .translate_continuation(
                &[(first_source.to_string(), stored_first)],
                "y solo se escucha el tráfico lejano de la calle.",
            )
            .expect("la continuación debe completarse");

        assert!(
            !second.trim().is_empty(),
            "la continuación no debe estar vacía"
        );
        assert!(
            !second.contains("</s>"),
            "la marca no debe filtrarse: {second}"
        );
        assert_ne!(
            second.trim(),
            first.trim(),
            "la continuación repite la primera salida"
        );
        assert!(
            !second.contains(first.trim()),
            "la continuación no debe repetir la primera salida: {second}"
        );
    }

    /// `Ct2TranslationEngine::new` sobre una ruta de modelo inexistente debe
    /// devolver `Err`.
    #[cfg(feature = "native-translation")]
    #[test]
    fn ct2translationengine_new_with_nonexistent_path_returns_err() {
        use crate::Ct2TranslationEngine;

        let result = Ct2TranslationEngine::new("path/that/does/not/exist/opus-mt-tc-big-es-en");
        assert!(
            result.is_err(),
            "una ruta de modelo inexistente debe fallar"
        );
    }

    /// Un dir con solo `model.bin` (sin tokenizador) lo rechaza el loader con
    /// `Err`, sin depender de modelos reales.
    #[cfg(feature = "native-translation")]
    #[test]
    fn ct2_dir_with_only_model_bin_loader_fails() {
        use crate::Ct2TranslationEngine;

        let guard = tempfile::Builder::new()
            .prefix("avi_ct2_broken_")
            .tempdir()
            .expect("crear dir temporal");
        let dir = guard.path().to_path_buf();
        std::fs::write(dir.join("model.bin"), b"senyuelo-sin-tokenizador")
            .expect("escribir model.bin señuelo");

        assert!(
            Ct2TranslationEngine::new(&dir).is_err(),
            "el loader debe rechazar un dir sin tokenizador"
        );
    }

    /// Test de conformidad funcional contra el corpus de referencia.
    ///
    /// El corpus de referencia son pares `{input, expected}` sobre textos
    /// reales del repositorio, en ambas direcciones es↔en: la entrada es el
    /// texto tal cual y la salida esperada es la del modelo tc-big con haz 1.
    ///
    /// La conformidad es FUNCIONAL, no byte a byte: el motor busca calidad y
    /// eficiencia, no reproducir literalmente cada hipótesis. El corpus se usa
    /// como referencia de CALIDAD, no como verdad esperada: sobre estos textos
    /// la varianza de paráfrasis entre dos hipótesis igualmente válidas
    /// alcanza una tasa de error de palabras de 0.19 de media (p. ej. «Don't» vs «Do not», «a watermark»
    /// vs «any watermark», «Optimizar para la claridad externa» vs la forma
    /// conjugada de la referencia). Por eso
    /// los umbrales separan «variación válida» de «motor roto» (modelo
    /// equivocado, tokenización rota o salida degradada dispararían la tasa de
    /// error de palabras
    /// medio muy por encima de 0.35), y se complementan con checks
    /// funcionales: salida no vacía, sin `</s>` ni `<unk>`.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere los modelos CT2 es-en y en-es"]
    fn ct2translationengine_matches_reference() {
        use crate::Ct2TranslationEngine;

        require_ct2("es-en");
        require_ct2("en-es");

        // Pares (nombre de modelo, fixture del corpus de referencia),
        // ambos dentro de la raíz del crate.
        let corpus: [(String, &str); 2] = [
            (
                avi_shared::paths::translation_model_name("es-en"),
                "translate_es_en.reference.json",
            ),
            (
                avi_shared::paths::translation_model_name("en-es"),
                "translate_en_es.reference.json",
            ),
        ];

        let mut word_error_rate_total = 0.0;
        let mut n_items = 0usize;

        for (model, fixture) in corpus {
            let model_dir = avi_store::ModelStore::new()
                .expect("la raíz de modelos debe resolverse")
                .model_dir(&model);
            let fixture_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/assets")
                .join(fixture);

            let engine =
                Ct2TranslationEngine::new(model_dir).expect("el modelo OPUS-MT tc-big debe cargar");
            let reference_pairs: Vec<ReferencePair> = serde_json::from_str(
                &std::fs::read_to_string(fixture_path)
                    .expect("el corpus de referencia debe existir"),
            )
            .expect("el corpus de referencia debe ser JSON válido");

            for reference_pair in &reference_pairs {
                let actual = engine
                    .translate(&reference_pair.input)
                    .expect("la traducción debe completarse")
                    .trim()
                    .to_string();

                assert!(
                    !actual.is_empty(),
                    "traducción vacía en {} para {:?}",
                    model,
                    reference_pair.input
                );
                assert!(
                    !actual.contains("</s>"),
                    "el token EOS no debe filtrarse a la salida en {} para {:?}",
                    model,
                    reference_pair.input
                );
                assert!(
                    !actual.contains("<unk>"),
                    "el token desconocido no debe filtrarse a la salida en {} para {:?}",
                    model,
                    reference_pair.input
                );

                let expected = reference_pair.expected.trim();
                let ref_words: Vec<&str> = expected.split_whitespace().collect();
                let hyp_words: Vec<&str> = actual.split_whitespace().collect();
                let distance = levenshtein_words(&ref_words, &hyp_words);
                let word_error_rate = distance as f64 / ref_words.len().max(1) as f64;

                assert!(
                    word_error_rate <= 0.6,
                    "la tasa de error de palabras por ítem {:.4} supera el tope 0.6 en {} ({:?}): esperado {:?}, obtenido {:?}",
                    word_error_rate,
                    model,
                    reference_pair.input,
                    expected,
                    actual
                );

                word_error_rate_total += word_error_rate;
                n_items += 1;
                eprintln!(
                    "[corpus] {} | TASA_ERROR_PALABRAS {:.4} | {:?} -> {:?}",
                    model, word_error_rate, reference_pair.input, actual
                );
            }
        }

        let average_word_error_rate = word_error_rate_total / n_items.max(1) as f64;
        assert!(
            average_word_error_rate <= 0.35,
            "la tasa de error de palabras media del corpus {:.4} supera el umbral 0.35 (motor degradado)",
            average_word_error_rate
        );
    }

    /// Un par del corpus de referencia: texto de entrada y su traducción de
    /// referencia.
    #[cfg(feature = "native-translation")]
    #[derive(serde::Deserialize)]
    struct ReferencePair {
        input: String,
        expected: String,
    }

    /// End-to-end con el modelo real: un texto multi-párrafo (`"\n\n"` presente
    /// en la entrada) se traduce sin panic, con resultado no vacío y
    /// preservando la separación de párrafos en la salida.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo CT2 es-en"]
    fn translate_multi_paragraph_preserves_separators() {
        let result = crate::translate(
            "Hola, ¿cómo estás?\n\nBuenos días, señor.",
            require_ct2("es-en"),
        );

        let translated = result.expect("la traducción multi-párrafo debe completarse");
        assert!(
            !translated.trim().is_empty(),
            "el resultado no debe estar vacío"
        );
        assert!(
            translated.contains("\n\n"),
            "la separación de párrafos debe preservarse en la salida"
        );
    }

    /// Cobertura del exit 9 (`TranslationFailed`): un `model_dir`
    /// inexistente hace fallar el pipeline con `Err`
    /// (defensa en profundidad; no sustituye el chequeo `Path::exists` de la
    /// capa CLI).
    #[cfg(feature = "native-translation")]
    #[test]
    fn translate_with_nonexistent_model_dir_returns_err() {
        let result = crate::translate(
            "Hola, ¿cómo estás?",
            "path/that/does/not/exist/opus-mt-tc-big-es-en",
        );
        assert!(result.is_err(), "un model_dir inexistente debe fallar");
    }

    /// La fuente de una continuación une las fuentes anteriores y la actual
    /// con un espacio, y el prefijo de destino une las traducciones ya
    /// emitidas con un espacio.
    #[test]
    fn continuation_joins_previous_sources_and_emitted_translations() {
        let previous = vec![
            (
                "Cuando apago la luz,".to_string(),
                "When I turn off the light,".to_string(),
            ),
            (
                "la casa queda en silencio,".to_string(),
                "the house goes quiet,".to_string(),
            ),
        ];

        assert_eq!(
            super::continuation_source(&previous, "y se oye la calle."),
            "Cuando apago la luz, la casa queda en silencio, y se oye la calle."
        );
        assert_eq!(
            super::continuation_prefix(&previous),
            "When I turn off the light, the house goes quiet,"
        );
    }

    /// Sin anteriores, la fuente es solo el texto actual y el prefijo queda
    /// vacío: la continuación se traduce en una sola llamada sin prefijo.
    #[test]
    fn continuation_without_previous_is_the_current_text() {
        assert_eq!(super::continuation_source(&[], "Hola."), "Hola.");
        assert_eq!(super::continuation_prefix(&[]), "");
    }

    /// Doble de traducción por lotes: `calls` cuenta las invocaciones y
    /// `sizes` acumula el número de oraciones de cada lote; las hipótesis se
    /// derivan como `"T:<oración>"`, lo que permite verificar partición, orden
    /// y reensamblado sin depender de ningún modelo.
    fn translator_double<'a>(
        calls: &'a Cell<usize>,
        sizes: &'a RefCell<Vec<usize>>,
    ) -> impl for<'x> Fn(&'x [String]) -> anyhow::Result<Vec<String>> + 'a {
        move |batch: &[String]| {
            calls.set(calls.get() + 1);
            sizes.borrow_mut().push(batch.len());
            Ok(batch
                .iter()
                .map(|sentence| format!("T:{}", sentence))
                .collect())
        }
    }

    /// Párrafo artificial de `n` oraciones distintas para las pruebas del lote.
    fn paragraph_of_n_sentences(n: usize) -> Vec<String> {
        (1..=n)
            .map(|i| format!("Oración número {} de la prueba.", i))
            .collect()
    }

    #[test]
    fn batch_translates_paragraph_of_5_sentences_in_one_call() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        let result =
            super::translate_batches_by_paragraph(vec![paragraph_of_n_sentences(5)], &double)
                .expect("un párrafo de 5 oraciones no debe fallar");

        assert_eq!(
            calls.get(),
            1,
            "5 oraciones deben traducirse en una sola llamada"
        );
        assert_eq!(*sizes.borrow(), vec![5], "el lote debe tener 5 oraciones");
        assert_eq!(
            result,
            vec![(1..=5)
                .map(|i| format!("T:Oración número {} de la prueba.", i))
                .collect::<Vec<_>>()],
            "el orden de las oraciones debe preservarse"
        );
    }

    #[test]
    fn translate_segmented_batches_per_paragraph_and_reassembles() {
        let batches = RefCell::new(Vec::<Vec<String>>::new());
        let uppercase = |batch: &[String]| -> anyhow::Result<Vec<String>> {
            batches.borrow_mut().push(batch.to_vec());
            Ok(batch.iter().map(|s| s.to_uppercase()).collect())
        };

        // Todo párrafo se parte en oraciones, también el que cabe en la
        // longitud máxima del segmentador (512).
        let long_paragraph = paragraph_of_n_sentences(20);
        let text = format!("{}\n\nHola mundo. Adiós ahora.", long_paragraph.join(" "));

        let result = super::translate_segmented(&text, &uppercase)
            .expect("la traducción segmentada no debe fallar");

        assert_eq!(
            *batches.borrow(),
            vec![
                long_paragraph[..10].to_vec(),
                long_paragraph[10..].to_vec(),
                vec!["Hola mundo.".to_string(), "Adiós ahora.".to_string()],
            ],
            "el párrafo largo se traduce en lotes de 10 y el corto en uno propio"
        );
        assert_eq!(
            result,
            text.to_uppercase(),
            "oraciones unidas con espacio y párrafos con salto doble"
        );
    }

    #[test]
    fn batch_splits_paragraph_of_11_sentences_into_2_calls() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        let result =
            super::translate_batches_by_paragraph(vec![paragraph_of_n_sentences(11)], &double)
                .expect("un párrafo de 11 oraciones no debe fallar");

        assert_eq!(
            calls.get(),
            2,
            "11 oraciones deben partirse en 2 lotes por el tope de 10"
        );
        assert_eq!(
            *sizes.borrow(),
            vec![10, 1],
            "los lotes deben ser de 10 y 1"
        );
        assert_eq!(
            result,
            vec![(1..=11)
                .map(|i| format!("T:Oración número {} de la prueba.", i))
                .collect::<Vec<_>>()],
            "el orden global debe preservarse tras la partición"
        );
    }

    #[test]
    fn batch_splits_paragraph_of_20_sentences_into_2_calls() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        let result =
            super::translate_batches_by_paragraph(vec![paragraph_of_n_sentences(20)], &double)
                .expect("un párrafo de 20 oraciones no debe fallar");

        assert_eq!(
            calls.get(),
            2,
            "20 oraciones deben partirse en 2 lotes exactos de 10"
        );
        assert_eq!(*sizes.borrow(), vec![10, 10]);
        assert_eq!(
            result,
            vec![(1..=20)
                .map(|i| format!("T:Oración número {} de la prueba.", i))
                .collect::<Vec<_>>()],
            "el orden global debe preservarse tras la partición"
        );
    }

    #[test]
    fn batch_text_of_one_sentence_makes_one_call() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        let result =
            super::translate_batches_by_paragraph(vec![paragraph_of_n_sentences(1)], &double)
                .expect("un párrafo de 1 oración no debe fallar");

        assert_eq!(calls.get(), 1, "1 oración debe suponer 1 llamada");
        assert_eq!(*sizes.borrow(), vec![1]);
        assert_eq!(
            result,
            vec![vec!["T:Oración número 1 de la prueba.".to_string()]]
        );
    }

    #[test]
    fn batch_empty_text_does_not_invoke_translator() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        // `HierarchicalSegmenter` con `""` devuelve un párrafo sin oraciones:
        // no debe invocar al traductor y el párrafo conserva su posición para
        // no alterar el reensamblado.
        let paragraphs = HierarchicalSegmenter::default().segment("");
        let result = super::translate_batches_by_paragraph(paragraphs, &double)
            .expect("un texto vacío no debe fallar");

        assert_eq!(
            calls.get(),
            0,
            "un texto vacío no debe invocar al traductor"
        );
        assert!(sizes.borrow().is_empty(), "no debe registrarse ningún lote");
        assert_eq!(
            result,
            vec![Vec::<String>::new()],
            "el párrafo vacío debe conservar su posición"
        );
    }

    #[test]
    fn batch_empty_paragraph_preserves_its_position_without_invoking() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        // Los `"\n\n"` consecutivos producen párrafos vacíos intermedios
        // (comportamiento real de `HierarchicalSegmenter`); no deben invocar al
        // traductor ni alterar el reensamblado posterior.
        let paragraphs = HierarchicalSegmenter::default().segment("Hola.\n\n\n\nAdiós.");
        let result = super::translate_batches_by_paragraph(paragraphs, &double)
            .expect("párrafos con huecos vacíos no deben fallar");

        assert_eq!(calls.get(), 2, "solo los párrafos no vacíos deben invocar");
        assert_eq!(
            result.len(),
            3,
            "los 3 párrafos deben conservar su posición"
        );
        assert!(result[1].is_empty(), "el párrafo vacío no debe traducirse");
    }

    #[test]
    fn batch_preserves_paragraph_and_sentence_order_in_multi_paragraph() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());
        let double = translator_double(&calls, &sizes);

        let result = super::translate_batches_by_paragraph(
            vec![paragraph_of_n_sentences(5), paragraph_of_n_sentences(11)],
            &double,
        )
        .expect("el multipárrafo no debe fallar");

        assert_eq!(calls.get(), 3, "5 + 11 oraciones deben suponer 3 lotes");
        assert_eq!(*sizes.borrow(), vec![5, 10, 1], "lotes de 5, 10 y 1");
        assert_eq!(
            result,
            vec![
                (1..=5)
                    .map(|i| format!("T:Oración número {} de la prueba.", i))
                    .collect::<Vec<_>>(),
                (1..=11)
                    .map(|i| format!("T:Oración número {} de la prueba.", i))
                    .collect::<Vec<_>>(),
            ],
            "el orden global y por párrafo debe preservarse"
        );

        // Reensamblado equivalente al del pipeline: oraciones con `" "` y
        // párrafos con `"\n\n"`.
        let assembled: Vec<String> = result.iter().map(|p| p.join(" ")).collect();
        let text = assembled.join("\n\n");
        assert_eq!(
            text.matches("\n\n").count(),
            1,
            "debe haber un separador de párrafos"
        );
        assert!(
            text.starts_with("T:Oración número 1 de la prueba. T:Oración número 2"),
            "el primer párrafo debe encabezar el texto"
        );
        assert!(
            text.ends_with("T:Oración número 11 de la prueba."),
            "el último párrafo debe cerrar el texto"
        );
    }

    #[test]
    fn batch_propagates_translator_errors() {
        let calls = Cell::new(0usize);
        let sizes = RefCell::new(Vec::new());

        // Doble que falla en la segunda llamada: el error debe propagarse sin
        // pánico ni resultado parcial.
        let double = |batch: &[String]| {
            calls.set(calls.get() + 1);
            sizes.borrow_mut().push(batch.len());
            if calls.get() == 2 {
                Err(anyhow::anyhow!("fallo deliberado de la segunda llamada"))
            } else {
                Ok(batch
                    .iter()
                    .map(|sentence| format!("T:{}", sentence))
                    .collect())
            }
        };

        let result = super::translate_batches_by_paragraph(
            vec![paragraph_of_n_sentences(5), paragraph_of_n_sentences(11)],
            &double,
        );

        assert!(result.is_err(), "el error del traductor debe propagarse");
        assert_eq!(
            calls.get(),
            2,
            "debe detenerse en la llamada que falla sin continuar"
        );
    }

    /// End-to-end con el modelo real (es→en): un párrafo de 11 oraciones
    /// (supera los 512 caracteres del segmentador, forzando la partición a
    /// oraciones) se traduce completo en dos lotes (10 + 1) sin perder
    /// contenido: salida no vacía, sin `</s>`/`<unk>` y con longitud acorde a
    /// la entrada (el corpus de referencia solo cubre una oración por ítem, por
    /// eso esta cobertura del lote se añade aquí).
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo CT2 es-en"]
    fn translate_paragraph_of_11_sentences_splits_without_losing_text() {
        let model_dir = require_ct2("es-en");
        let sentences: Vec<String> = (1..=11)
            .map(|i| {
                format!(
                    "La reunión del día {} de la semana quedó programada para las diez \
                     de la mañana en la oficina central de la empresa.",
                    i
                )
            })
            .collect();
        let text = sentences.join(" ");

        let translated =
            crate::translate(&text, model_dir).expect("el párrafo de 11 oraciones debe traducirse");

        assert!(
            !translated.trim().is_empty(),
            "la traducción no debe estar vacía"
        );
        assert!(
            !translated.contains("</s>"),
            "el token EOS no debe filtrarse a la salida"
        );
        assert!(
            !translated.contains("<unk>"),
            "el token desconocido no debe filtrarse a la salida"
        );
        // Sin pérdida de contenido: la salida conserva al menos la mitad de las
        // palabras de la entrada (umbral laxo que tolera la paráfrasis del
        // modelo pero dispararía ante la pérdida de oraciones completas).
        let input_words = text.split_whitespace().count();
        let output_words = translated.split_whitespace().count();
        assert!(
            output_words * 2 >= input_words,
            "la salida perdió contenido: {} palabras de entrada frente a {} de salida",
            input_words,
            output_words
        );
        // Y conserva la mayoría de las frases de la entrada (11 oraciones →
        // al menos 9 frases en la salida, tolerando fusiones del modelo).
        let output_phrases = translated
            .split(['.', '!', '?'])
            .filter(|f| !f.trim().is_empty())
            .count();
        assert!(
            output_phrases >= 9,
            "la salida debe conservar la mayoría de las 11 oraciones, obtuvo {} frases",
            output_phrases
        );
    }

    /// End-to-end con el modelo real (es→en): 3 párrafos (el central de 12
    /// oraciones, por encima de los 512 caracteres) se traducen preservando
    /// los dos separadores `"\n\n"` y sin filtrar `</s>`/`<unk>`.
    #[cfg(feature = "native-translation")]
    #[test]
    #[ignore = "requiere el modelo CT2 es-en"]
    fn translate_long_multi_paragraph_preserves_paragraphs() {
        let model_dir = require_ct2("es-en");
        let sentences: Vec<String> = (1..=12)
            .map(|i| {
                format!(
                    "El equipo técnico del proyecto {} revisó los resultados \
                     de la última prueba durante toda la mañana.",
                    i
                )
            })
            .collect();
        let text = format!(
            "Hola, buenos días.\n\n{}\n\nHasta luego.",
            sentences.join(" ")
        );

        let translated =
            crate::translate(&text, model_dir).expect("el multipárrafo largo debe traducirse");

        assert!(
            !translated.trim().is_empty(),
            "la traducción no debe estar vacía"
        );
        assert!(
            !translated.contains("</s>"),
            "el token EOS no debe filtrarse a la salida"
        );
        assert!(
            !translated.contains("<unk>"),
            "el token desconocido no debe filtrarse a la salida"
        );
        assert_eq!(
            translated.matches("\n\n").count(),
            2,
            "los dos separadores de párrafo deben preservarse"
        );
    }
}
