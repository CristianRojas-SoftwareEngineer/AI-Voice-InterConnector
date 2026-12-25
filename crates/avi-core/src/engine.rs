// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

use crate::exit_codes::{CliError, ExitCode};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

/// Palabra reconocida con su intervalo temporal dentro del audio transcrito.
/// Los tiempos se expresan en segundos desde el inicio del audio.
#[derive(Debug, Clone, PartialEq)]
pub struct WordTimestamp {
    pub word: String,
    pub start_sec: f64,
    pub end_sec: f64,
}

impl WordTimestamp {
    /// Serializa la marca temporal de palabra al contrato JSON (`word`, `start_sec`, `end_sec`).
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "word": self.word,
            "start_sec": self.start_sec,
            "end_sec": self.end_sec,
        })
    }
}

/// Resultado de una transcripción: el texto completo y la lista ordenada de
/// palabras con sus tiempos. Si el texto no está vacío tras `trim`, la lista
/// nunca está vacía: es el invariante del contrato del reconocedor.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptWithWords {
    pub text: String,
    pub words: Vec<WordTimestamp>,
}

/// Idioma que se habla en el audio de entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum InputLanguage {
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "en")]
    En,
}

impl InputLanguage {
    /// Idioma de un código `es` o `en`; `None` si es otro.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "es" => Some(Self::Es),
            "en" => Some(Self::En),
            _ => None,
        }
    }

    /// Código del idioma: `es` o `en`.
    pub fn code(self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }
}

pub trait SttEngine: Send + Sync {
    /// Transcribe el audio devolviendo el texto y las marcas temporales por
    /// palabra. Las marcas permiten alinear texto y audio en subtítulos,
    /// resaltados, búsqueda o análisis.
    ///
    /// `language` es el idioma que se habla: sin él, el reconocedor lo elige
    /// solo y puede escribir en inglés un audio en español.
    fn transcribe(
        &self,
        audio_pcm: &[i16],
        language: InputLanguage,
    ) -> anyhow::Result<TranscriptWithWords>;
}

fn map_stt_result(
    res: anyhow::Result<TranscriptWithWords>,
) -> Result<TranscriptWithWords, CliError> {
    let outcome = res.map_err(|e| -> CliError {
        // Un motor que distingue causas devuelve ya el `CliError` tipado
        // (por ejemplo `stt_unsupported` sin soporte compilado): se conserva
        // tal cual y nunca se degrada al genérico de transcripción.
        if let Some(cli) = e.downcast_ref::<CliError>() {
            CliError {
                code: cli.code,
                reason: cli.reason.clone(),
                message: cli.message.clone(),
                detail: cli.detail.clone(),
            }
        } else {
            CliError::new(
                ExitCode::TranscriptionFailed,
                "transcription_failed",
                "No se pudo transcribir el audio.",
            )
            .with_detail(format!("{e:#}"))
        }
    })?;
    if outcome.text.trim().is_empty() {
        return Err(empty_transcript());
    }
    if outcome.words.is_empty() {
        return Err(CliError::new(
            ExitCode::TranscriptionFailed,
            "transcription_failed",
            "No se pudo transcribir el audio.",
        )
        .with_detail(
            "El motor devolvió texto sin marcas temporales por palabra, \
             incumpliendo el contrato del reconocedor.",
        ));
    }
    Ok(outcome)
}

/// Error de un audio en el que no se reconoció ninguna palabra.
fn empty_transcript() -> CliError {
    CliError::new(
        ExitCode::InvalidInput,
        "empty_transcript",
        "No se reconoció voz en el audio.",
    )
}

/// Única fuente de la regla de transcripción para la CLI y el daemon: transcribe
/// con el motor, trata el texto vacío como un error y da el error en el formato
/// común. Ningún otro sitio de producción llama a `SttEngine::transcribe`.
///
/// Devuelve el texto y las palabras tal como los dio el motor, o un error:
/// - `empty_transcript` (código 2, sin detalle) si el texto queda vacío tras
///   `trim`, es decir, el motor no reconoció voz;
/// - `transcription_failed` (código 10) si el motor falla, con la cadena de
///   causas de la biblioteca solo en `detail`, nunca en el mensaje;
/// - `transcription_failed` si hay texto sin palabras, con la causa solo en
///   `detail`: el motor incumplió el contrato y nunca se fabrican palabras.
pub fn transcribe_speech(
    engine: &dyn SttEngine,
    pcm: &[i16],
    language: InputLanguage,
) -> Result<TranscriptWithWords, CliError> {
    map_stt_result(engine.transcribe(pcm, language))
}

/// Probabilidad mínima, inclusive, con que una ventana se tiene por voz al
/// buscar la primera voz de un audio. Es el mismo umbral que clasifica las
/// ventanas del segmentador de la sesión en vivo.
pub const SPEECH_THRESHOLD: f32 = 0.5;

/// Desplazamiento en muestras hasta la primera ventana de voz de `pcm`:
/// recorre ventanas del tamaño que declara el detector y se detiene en la
/// primera con probabilidad de voz de al menos [`SPEECH_THRESHOLD`], sin
/// mirar el resto del audio. Resetea el detector al empezar, para que un
/// detector reutilizado entre trabajos no arrastre estado. Si ninguna
/// ventana completa tiene voz, devuelve `pcm.len()` (el audio recortado
/// queda vacío y el llamador lo trata como transcripción vacía). Si el
/// detector falla a mitad del escaneo, deja de recortar en la ventana en
/// curso y devuelve su inicio, para transcribir el resto tal cual.
pub fn leading_voice_offset(pcm: &[i16], detector: &mut dyn VoiceActivityDetector) -> usize {
    detector.reset();
    let window_len = detector.window_len();
    if window_len == 0 {
        return 0;
    }
    let mut start = 0usize;
    while start + window_len <= pcm.len() {
        let window: Vec<f32> = pcm[start..start + window_len]
            .iter()
            .map(|s| *s as f32 / 32768.0)
            .collect();
        match detector.speech_probability(&window) {
            Ok(probability) if probability >= SPEECH_THRESHOLD => return start,
            Ok(_) => start += window_len,
            Err(_) => return start,
        }
    }
    pcm.len()
}

/// Silencio que se garantiza tras la última voz de un audio completo antes
/// de entregarlo al reconocedor, en muestras a 16 kHz (600 ms). Un archivo
/// que termina justo al final de una palabra, o a mitad de ella porque ahí
/// se acaba la fuente, puede dejar la última palabra a medias sin este
/// silencio.
pub const TRAILING_SILENCE_SAMPLES: usize = 9_600;

/// Añade el silencio final garantizado a un audio completo que ya se va a
/// entregar al reconocedor.
pub fn ensure_trailing_silence(pcm: &mut Vec<i16>) {
    pcm.resize(pcm.len() + TRAILING_SILENCE_SAMPLES, 0);
}

/// Silencio que se antepone al reintentar un audio con voz del que el
/// reconocedor no dio ninguna palabra, en muestras a 16 kHz (512 ms).
const RETRY_LEADING_SILENCE_SAMPLES: usize = 8_192;

/// Transcribe un audio completo a 16 kHz: recorta el silencio anterior a la
/// primera voz, garantiza el silencio final y da las marcas de palabra en el
/// tiempo del audio original. Sin detector se transcribe el audio tal cual.
///
/// Un audio corto que empieza en plena voz puede salir vacío. Si el detector
/// encontró voz, se reintenta una vez con silencio antepuesto, que recupera
/// unas seis de cada diez de esas transcripciones. No se antepone siempre
/// para no alterar los audios que ya se reconocen bien. La sesión en vivo no
/// usa esta función: su ventana siguiente repite el audio.
pub fn transcribe_complete(
    engine: &dyn SttEngine,
    detector: Option<&mut (dyn VoiceActivityDetector + 'static)>,
    mut pcm: Vec<i16>,
    language: InputLanguage,
) -> Result<TranscriptWithWords, CliError> {
    let detects_voice = detector.is_some();
    let trim = detector.map_or(0, |detector| leading_voice_offset(&pcm, detector));
    if trim >= pcm.len() {
        return Err(empty_transcript());
    }
    pcm.drain(..trim);
    ensure_trailing_silence(&mut pcm);
    let voice_start = trim as f64 / 16_000.0;
    let mut origin = voice_start;
    let mut outcome = transcribe_speech(engine, &pcm, language);
    if detects_voice && matches!(&outcome, Err(e) if e.reason == "empty_transcript") {
        pcm.splice(0..0, [0; RETRY_LEADING_SILENCE_SAMPLES]);
        origin -= RETRY_LEADING_SILENCE_SAMPLES as f64 / 16_000.0;
        outcome = transcribe_speech(engine, &pcm, language);
    }
    outcome.map(|mut transcript| {
        for word in &mut transcript.words {
            word.start_sec = (word.start_sec + origin).max(voice_start);
            word.end_sec = (word.end_sec + origin).max(voice_start);
        }
        transcript
    })
}

pub trait TranslationEngine: Send + Sync {
    fn translate(&self, text: &str) -> anyhow::Result<String>;

    /// Traduce `current` continuando la traducción ya emitida de la misma
    /// oración.
    ///
    /// `previous` son hasta dos pares en orden (texto fuente de un trozo
    /// anterior, traducción ya emitida de ese trozo). La fuente combina
    /// esas fuentes con `current` y el destino parte de las traducciones
    /// ya emitidas como prefijo, de modo que el motor continúa donde iba:
    /// un trozo corto que empieza a mitad de una oración conserva el
    /// sujeto y el modo de los anteriores en vez de traducirse aislado.
    ///
    /// Devuelve solo la continuación que corresponde a `current`, sin el
    /// prefijo ya emitido, sin la marca final de fin de frase y recortada.
    /// `current` contiene a lo sumo una oración: el modelo descarta lo que
    /// siga a la primera, así que quien llama parte antes el texto.
    fn translate_continuation(
        &self,
        previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String>;
}

/// Paso de la síntesis que el sintetizador avisa a quien lo llama.
///
/// - `LoadingVoice`: se está arrancando el motor con la voz pedida (primer uso,
///   cambio de voz o rearranque de un residente degradado); la síntesis aún no
///   empezó y tarda varios segundos.
/// - `Synthesizing`: el motor recién arrancado está sano y empieza a sintetizar.
///   Solo se avisa después de un `LoadingVoice`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynthesisStep {
    LoadingVoice,
    Synthesizing,
}

/// Voz elegida para una síntesis: su nombre y, si la tiene, la ruta de su
/// referencia `.qvoice` junto con la huella de su contenido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceSelection {
    pub name: String,
    pub reference: Option<(PathBuf, String)>,
}

/// Frecuencia de muestreo, en Hz, del PCM mono de 16 bits que entrega el motor
/// de síntesis. Es la única definición de esa tasa en el workspace.
pub const ENGINE_SAMPLE_RATE: u32 = 24_000;

/// Petición de síntesis independiente del motor concreto. `temperature` y
/// `seed` en `None` dejan los valores de producción del sintetizador.
#[derive(Debug, Clone, PartialEq)]
pub struct SynthesisRequest {
    pub text: String,
    pub voice: VoiceSelection,
    /// Idioma de destino en token del producto (`es` o `en`).
    pub language: String,
    pub temperature: Option<f32>,
    pub seed: Option<u64>,
    /// Ritmo pedido al motor: mayor que 1 acorta el audio sin cambiar el tono
    /// (el motor lo estira sobre el audio ya generado); `None` deja el ritmo
    /// natural. El control de tempo de la sesión y del doblaje lo calcula; no
    /// se expone en ninguna interfaz pública.
    pub rate: Option<f32>,
}

/// Sintetizador de voz con entrega en streaming de PCM mono de 16 bits.
pub trait SpeechSynthesizer: Send + Sync {
    /// Sintetiza `request` entregando los fragmentos de audio a `sink` a medida
    /// que se generan. Al activarse `cancel` la entrega se aborta con error; si
    /// `sink` falla, la síntesis se detiene y propaga ese error. `on_step` avisa
    /// cuándo el motor arranca con la voz pedida.
    fn synthesize_streaming(
        &self,
        request: &SynthesisRequest,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()>;

    /// Frecuencia de muestreo, en Hz, del audio que entrega `synthesize_streaming`.
    fn sample_rate(&self) -> u32;
}

/// Detector de actividad de voz con estado propio, para una sola secuencia de
/// audio.
pub trait VoiceActivityDetector: Send {
    /// Número de muestras (mono, f32) que debe tener cada ventana.
    fn window_len(&self) -> usize;

    /// Probabilidad, entre 0 y 1, de que la ventana contenga voz.
    fn speech_probability(&mut self, window: &[f32]) -> anyhow::Result<f32>;

    /// Descarta el estado acumulado para empezar una secuencia nueva.
    fn reset(&mut self);
}

/// Modelo de detección de voz ya cargado; crea detectores independientes que
/// comparten sus pesos.
pub trait VadModel: Send + Sync {
    fn detector(&self) -> anyhow::Result<Box<dyn VoiceActivityDetector>>;
}

/// Frecuencia de muestreo, en Hz, del audio que recibe y entrega un limpiador.
/// Limpiar a 48 kHz y reducir después reconoce mejor que limpiar a 16 kHz.
pub const CLEANER_SAMPLE_RATE: u32 = 48_000;

/// Audio limpio en dos señales de la misma longitud, alineadas muestra a
/// muestra con la entrada.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CleanAudio {
    /// La voz sin ruido: la que se oye, se guarda y se clona.
    pub voice: Vec<f32>,
    /// La voz con una parte del original, solo para reconocer: con la señal
    /// limpia pura el reconocedor se equivoca más.
    pub for_recognizer: Vec<f32>,
}

impl CleanAudio {
    /// Añade a continuación el audio de `next`.
    pub fn append(&mut self, mut next: CleanAudio) {
        self.voice.append(&mut next.voice);
        self.for_recognizer.append(&mut next.for_recognizer);
    }
}

/// Limpiador de ruido con estado propio, para una sola secuencia de audio mono
/// a [`CLEANER_SAMPLE_RATE`]. Entre todas sus salidas suma exactamente las
/// muestras recibidas, sea cual sea el tamaño de los bloques.
pub trait NoiseCleaner: Send {
    /// Recibe el bloque siguiente y devuelve lo que ya está limpio, que va
    /// retrasado respecto de lo recibido.
    fn push(&mut self, block: &[f32]) -> anyhow::Result<CleanAudio>;

    /// Cierra la secuencia y devuelve el audio que quedaba retenido.
    fn finish(self: Box<Self>) -> anyhow::Result<CleanAudio>;
}

/// Modelo de limpieza de ruido; crea limpiadores independientes.
pub trait DenoiseModel: Send + Sync {
    fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>>;
}

/// Limpiador que devuelve la entrada sin cambios y sin retraso: el doble de las
/// pruebas que no miden la limpieza.
#[cfg(any(test, feature = "test-support"))]
pub struct PassthroughDenoise;

#[cfg(any(test, feature = "test-support"))]
impl DenoiseModel for PassthroughDenoise {
    fn cleaner(&self) -> anyhow::Result<Box<dyn NoiseCleaner>> {
        Ok(Box::new(PassthroughDenoise))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl NoiseCleaner for PassthroughDenoise {
    fn push(&mut self, block: &[f32]) -> anyhow::Result<CleanAudio> {
        Ok(CleanAudio {
            voice: block.to_vec(),
            for_recognizer: block.to_vec(),
        })
    }

    fn finish(self: Box<Self>) -> anyhow::Result<CleanAudio> {
        Ok(CleanAudio::default())
    }
}

pub trait Segmenter: Send + Sync {
    fn segment(&self, text: &str) -> Vec<Vec<String>>;
}

/// Segmentador jerárquico de cuatro niveles (párrafo → oración → puntuación
/// fuerte → tokens). Los dos primeros se aplican siempre, porque el modelo de
/// traducción trabaja por oración y descarta lo que siga a la primera; los dos
/// últimos, solo a las oraciones que exceden `max_length`. Ningún nivel rompe
/// una palabra ni pierde texto.
///
/// El nivel de oración usa una regla determinista propia (escaneo manual de
/// caracteres). No maneja abreviaturas ni decimales (p. ej. "Sr.", "3.14"): es
/// una limitación conocida y aceptada, no un defecto a corregir.
pub struct HierarchicalSegmenter {
    max_length: usize,
}

impl HierarchicalSegmenter {
    pub fn new(max_length: usize) -> Self {
        Self { max_length }
    }
}

impl Default for HierarchicalSegmenter {
    fn default() -> Self {
        Self::new(512)
    }
}

impl Segmenter for HierarchicalSegmenter {
    fn segment(&self, text: &str) -> Vec<Vec<String>> {
        text.split("\n\n")
            .map(|p| self.segment_paragraph(p))
            .collect()
    }
}

impl HierarchicalSegmenter {
    /// Nivel 1→2: parte el párrafo en oraciones, y cada oración que exceda
    /// `max_length` cae al nivel de puntuación fuerte.
    fn segment_paragraph(&self, paragraph: &str) -> Vec<String> {
        let mut segments = Vec::new();
        for sentence in split_sentences(paragraph) {
            if sentence.chars().count() <= self.max_length {
                segments.push(sentence);
            } else {
                segments.extend(split_strong_punctuation(&sentence, self.max_length));
            }
        }
        segments
    }
}

/// Nivel 2 (oración, regla determinista propia): escaneo manual de caracteres
/// que corta tras una racha de `.`/`!`/`?` seguida de espacio en blanco o fin
/// de texto, conservando la puntuación terminal en el segmento.
fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    let mut pending = false;
    for c in text.chars() {
        if pending && c.is_whitespace() {
            sentences.push(current.trim().to_string());
            current = String::new();
            pending = false;
            continue;
        }
        current.push(c);
        pending = c == '.' || c == '!' || c == '?';
    }
    if !current.trim().is_empty() {
        sentences.push(current.trim().to_string());
    }
    sentences
}

/// Nivel 3 (puntuación fuerte): separa tras cada `,`/`;`/`:` seguida de
/// espacio en blanco, conservando la puntuación en el fragmento precedente
/// (equivale a cortar con la regex `(?<=[,;:])\s+`). Si no hay nada que
/// particionar, delega directo a `split_tokens`; si no, cada parte que aún
/// exceda `max_length` cae al nivel de tokens y el resto se deja intacto.
fn split_strong_punctuation(text: &str, max_length: usize) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut prev_is_punct = false;
    for c in text.chars() {
        if prev_is_punct && c.is_whitespace() {
            parts.push(current.trim().to_string());
            current = String::new();
            prev_is_punct = false;
            continue;
        }
        current.push(c);
        prev_is_punct = c == ',' || c == ';' || c == ':';
    }
    if !current.trim().is_empty() {
        parts.push(current.trim().to_string());
    }

    if parts.len() <= 1 {
        return split_tokens(text, max_length);
    }
    let mut segments = Vec::new();
    for part in parts {
        if part.chars().count() <= max_length {
            segments.push(part);
        } else {
            segments.extend(split_tokens(&part, max_length));
        }
    }
    segments
}

/// Nivel 4 (tokens, último recurso): separa por espacio simple y empaqueta
/// tokens consecutivos en fragmentos unidos por `' '` que no excedan
/// `max_length`, sin partir ningún token individual (replica `_token_split`).
fn split_tokens(text: &str, max_length: usize) -> Vec<String> {
    let tokens: Vec<&str> = text.split(' ').collect();
    let mut chunks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut current_len = 0;
    for token in tokens {
        let token_len = token.chars().count();
        let added_len = token_len + if current.is_empty() { 0 } else { 1 };
        if !current.is_empty() && current_len + added_len > max_length {
            chunks.push(current.join(" "));
            current = Vec::new();
            current_len = 0;
        }
        current.push(token);
        current_len += token_len + if current.len() > 1 { 1 } else { 0 };
    }
    if !current.is_empty() {
        chunks.push(current.join(" "));
    }
    chunks
}

/// Núcleos físicos del equipo, para dimensionar el paralelismo de los motores
/// (ONNX Runtime para el STT y CTranslate2 vía ct2rs para la traducción). Se
/// usan físicos y no lógicos a propósito: los hilos de estos motores hacen
/// busy-wait en las barreras de sincronización, y lanzar más hilos que núcleos
/// físicos (SMT/Hyper-Threading) sobre-suscribe las unidades SIMD y degrada el
/// throughput manteniendo el 100% de CPU. Los
/// motores usan los recursos del equipo del usuario, no una máquina de
/// desarrollo fija.
pub fn available_threads() -> usize {
    num_cpus::get_physical().max(1)
}

/// Normaliza texto: minúsculas, plegado de diacríticos (á→a, …) y `ñ`→`n`,
/// eliminando puntuación.
pub fn normalize_text(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'ä' => 'a',
            'é' | 'ë' => 'e',
            'í' | 'ï' => 'i',
            'ó' | 'ö' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        })
        .collect()
}

/// Distancia de Levenshtein a nivel de palabra entre `reference` e
/// `hypothesis`: la entrada de la tasa de error de palabras con la que las
/// pruebas de paridad de los motores miden la fidelidad de la transcripción
/// y la traducción.
#[cfg(any(test, feature = "test-support"))]
pub fn levenshtein_words(reference: &[&str], hypothesis: &[&str]) -> usize {
    let n = reference.len();
    let m = hypothesis.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];

    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            if reference[i - 1] == hypothesis[j - 1] {
                dp[i][j] = dp[i - 1][j - 1];
            } else {
                dp[i][j] = 1 + dp[i - 1][j - 1].min(dp[i - 1][j]).min(dp[i][j - 1]);
            }
        }
    }
    dp[n][m]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exit_codes::ExitCode;

    /// Motor falso que devuelve siempre el resultado configurado. En la rama
    /// `Ok` se dan tantas palabras como términos del texto, salvo en el caso
    /// explícito de texto sin palabras (`NoWords`), que viola el contrato.
    enum FakeOutcome {
        Words(&'static str),
        NoWords(&'static str),
        Failure(&'static str),
    }

    struct FakeStt(FakeOutcome);

    impl SttEngine for FakeStt {
        fn transcribe(
            &self,
            _audio_pcm: &[i16],
            _language: InputLanguage,
        ) -> anyhow::Result<TranscriptWithWords> {
            match &self.0 {
                FakeOutcome::Words(text) => Ok(TranscriptWithWords {
                    text: text.to_string(),
                    words: text
                        .split_whitespace()
                        .enumerate()
                        .map(|(k, word)| WordTimestamp {
                            word: word.to_string(),
                            start_sec: k as f64 * 0.5,
                            end_sec: k as f64 * 0.5 + 0.4,
                        })
                        .collect(),
                }),
                FakeOutcome::NoWords(text) => Ok(TranscriptWithWords {
                    text: text.to_string(),
                    words: Vec::new(),
                }),
                FakeOutcome::Failure(cause) => {
                    Err(anyhow::anyhow!(cause.to_string()).context("fallo de la sesión"))
                }
            }
        }
    }

    #[test]
    fn empty_or_blank_text_is_empty_transcript_without_detail() {
        for text in ["", "  \n"] {
            let engine = FakeStt(FakeOutcome::Words(text));
            let err = transcribe_speech(&engine, &[0; 16], InputLanguage::Es).unwrap_err();
            assert_eq!(err.code, ExitCode::InvalidInput);
            assert_eq!(err.reason, "empty_transcript");
            assert_eq!(err.message, "No se reconoció voz en el audio.");
            assert!(err.detail.is_none());
        }
    }

    #[test]
    fn engine_failure_is_transcription_failed_with_chained_cause_in_detail() {
        let engine = FakeStt(FakeOutcome::Failure("causa interna"));
        let err = transcribe_speech(&engine, &[0; 16], InputLanguage::Es).unwrap_err();
        assert_eq!(err.code, ExitCode::TranscriptionFailed);
        assert_eq!(err.reason, "transcription_failed");
        assert_eq!(err.message, "No se pudo transcribir el audio.");
        let detail = err.detail.expect("el fallo del motor lleva detalle");
        assert!(detail.contains("causa interna"), "detalle: {detail}");
    }

    #[test]
    fn normalize_text_folds_diacritics_and_punctuation() {
        assert_eq!(normalize_text("¡Canción, ÁÉÍÓÚ üñ!"), " cancion  aeiou un ");
    }

    #[test]
    fn normal_text_passes_through_untouched() {
        let engine = FakeStt(FakeOutcome::Words(" hola mundo "));
        let out = transcribe_speech(&engine, &[0; 16], InputLanguage::Es).unwrap();
        assert_eq!(out.text, " hola mundo ");
        assert_eq!(
            out.words
                .iter()
                .map(|w| w.word.as_str())
                .collect::<Vec<_>>(),
            ["hola", "mundo"]
        );
    }

    /// Un `CliError` tipado que devuelve el motor se conserva tal cual: nunca
    /// se degrada al genérico de transcripción.
    #[test]
    fn typed_cli_error_from_the_engine_is_preserved() {
        struct Unsupported;
        impl SttEngine for Unsupported {
            fn transcribe(
                &self,
                _audio_pcm: &[i16],
                _language: InputLanguage,
            ) -> anyhow::Result<TranscriptWithWords> {
                Err(CliError::new(
                    ExitCode::Error,
                    "stt_unsupported",
                    "Este binario se compiló sin soporte de transcripción.",
                )
                .into())
            }
        }
        let err = transcribe_speech(&Unsupported, &[0; 16], InputLanguage::Es).unwrap_err();
        assert_eq!(err.reason, "stt_unsupported");
        assert_eq!(err.code, ExitCode::Error);
        assert_eq!(
            err.message,
            "Este binario se compiló sin soporte de transcripción."
        );
    }

    /// Detector falso con guion de probabilidades y ventanas de 4 muestras:
    /// cuenta los resets y cuántas ventanas se leyeron.
    struct ScriptedVad {
        probs: Vec<f32>,
        index: usize,
        resets: usize,
    }

    impl ScriptedVad {
        fn new(probs: &[f32]) -> Self {
            Self {
                probs: probs.to_vec(),
                index: 0,
                resets: 0,
            }
        }
    }

    impl VoiceActivityDetector for ScriptedVad {
        fn window_len(&self) -> usize {
            4
        }

        fn speech_probability(&mut self, _window: &[f32]) -> anyhow::Result<f32> {
            let prob = self.probs[self.index];
            self.index += 1;
            Ok(prob)
        }

        fn reset(&mut self) {
            self.index = 0;
            self.resets += 1;
        }
    }

    #[test]
    fn leading_voice_offset_skips_leading_silence_and_stops_at_first_voice() {
        // Dos ventanas de silencio y la tercera ya es voz: el desplazamiento
        // salta las dos primeras y el escaneo no lee ninguna más.
        let mut vad = ScriptedVad::new(&[0.1, 0.2, 0.9, 0.0]);
        let pcm = vec![0i16; 16];
        assert_eq!(leading_voice_offset(&pcm, &mut vad), 8);
        assert_eq!(vad.resets, 1);
        assert_eq!(vad.index, 3);
    }

    #[test]
    fn leading_voice_offset_is_zero_when_audio_starts_with_voice() {
        let mut vad = ScriptedVad::new(&[0.9, 0.0]);
        let pcm = vec![0i16; 8];
        assert_eq!(leading_voice_offset(&pcm, &mut vad), 0);
        assert_eq!(vad.index, 1);
    }

    #[test]
    fn leading_voice_offset_returns_full_length_without_voice() {
        // Sin voz en ninguna ventana completa: desplazamiento completo, con
        // la ventana final incompleta ignorada (no se lee).
        let mut vad = ScriptedVad::new(&[0.1, 0.1, 0.1, 0.1]);
        let pcm = vec![0i16; 18];
        assert_eq!(leading_voice_offset(&pcm, &mut vad), 18);
        assert_eq!(vad.index, 4);
    }

    #[test]
    fn leading_voice_offset_ignores_the_final_incomplete_window() {
        // Una ventana completa de silencio y dos muestras sueltas: el
        // desplazamiento completo pasa solo por la ventana leída.
        let mut vad = ScriptedVad::new(&[0.1]);
        let pcm = vec![0i16; 6];
        assert_eq!(leading_voice_offset(&pcm, &mut vad), 6);
        assert_eq!(vad.index, 1);
    }

    /// Motor falso que no reconoce nada salvo en audios que empiezan con el
    /// silencio del reintento, y anota el largo y el idioma de cada llamada.
    struct EmptyWithoutLeadingSilence(std::sync::Mutex<Vec<(usize, InputLanguage)>>);

    impl SttEngine for EmptyWithoutLeadingSilence {
        fn transcribe(
            &self,
            pcm: &[i16],
            language: InputLanguage,
        ) -> anyhow::Result<TranscriptWithWords> {
            self.0.lock().unwrap().push((pcm.len(), language));
            let padded = pcm[..RETRY_LEADING_SILENCE_SAMPLES.min(pcm.len())]
                .iter()
                .all(|s| *s == 0);
            FakeStt(FakeOutcome::Words(if padded { "hola mundo" } else { "" }))
                .transcribe(pcm, language)
        }
    }

    #[test]
    fn complete_audio_with_voice_is_retried_once_when_it_comes_out_empty() {
        // Una ventana sin voz (4 muestras) y después voz: la primera llamada
        // sale vacía y el reintento lleva el silencio antepuesto. Las marcas
        // vuelven al tiempo original sin bajar del inicio de la voz. Las dos
        // llamadas reciben el idioma pedido.
        let engine = EmptyWithoutLeadingSilence(Default::default());
        let mut vad = ScriptedVad::new(&[0.1, 0.9]);
        let language = InputLanguage::En;
        let out = transcribe_complete(&engine, Some(&mut vad), vec![7; 20_000], language).unwrap();
        assert_eq!(out.text, "hola mundo");
        let first = 20_000 - 4 + TRAILING_SILENCE_SAMPLES;
        assert_eq!(
            *engine.0.lock().unwrap(),
            [
                (first, language),
                (first + RETRY_LEADING_SILENCE_SAMPLES, language)
            ]
        );
        let voice_start = 4.0 / 16_000.0;
        assert_eq!(out.words[0].start_sec, voice_start);
        assert!((out.words[1].end_sec - (0.9 - 0.512 + voice_start)).abs() < 1e-9);
    }

    #[test]
    fn complete_audio_without_detected_voice_is_not_retried() {
        // Sin detector no consta que haya voz, y sin voz detectada no se
        // llega a transcribir.
        let engine = EmptyWithoutLeadingSilence(Default::default());
        let language = InputLanguage::Es;
        let err = transcribe_complete(&engine, None, vec![7; 20_000], language).unwrap_err();
        assert_eq!(err.reason, "empty_transcript");
        assert_eq!(engine.0.lock().unwrap().len(), 1);
        let mut silent = ScriptedVad::new(&[0.1, 0.1]);
        let err =
            transcribe_complete(&engine, Some(&mut silent), vec![7; 8], language).unwrap_err();
        assert_eq!(err.reason, "empty_transcript");
        assert_eq!(engine.0.lock().unwrap().len(), 1);
    }

    #[test]
    fn trailing_silence_appends_the_guaranteed_silence() {
        let mut pcm = vec![7i16; 100];
        ensure_trailing_silence(&mut pcm);
        assert_eq!(pcm.len(), 100 + TRAILING_SILENCE_SAMPLES);
        assert!(pcm[..100].iter().all(|s| *s == 7));
        assert!(pcm[100..].iter().all(|s| *s == 0));
    }

    #[test]
    fn text_without_words_is_transcription_failed_with_cause_in_detail() {
        let engine = FakeStt(FakeOutcome::NoWords("hola mundo"));
        let err = transcribe_speech(&engine, &[0; 16], InputLanguage::Es).unwrap_err();
        assert_eq!(err.code, ExitCode::TranscriptionFailed);
        assert_eq!(err.reason, "transcription_failed");
        assert_eq!(err.message, "No se pudo transcribir el audio.");
        let detail = err.detail.expect("el incumplimiento lleva detalle");
        assert!(
            detail.contains("sin marcas temporales"),
            "detalle: {detail}"
        );
    }
}
