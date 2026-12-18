// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Segmentador de audio en unidades lingüísticas completas.
//!
//! Recibe la probabilidad de voz de ventanas consecutivas y entrega segmentos.
//! Todas las posiciones son índices de muestra a 16 kHz desde el inicio de la
//! sesión, y los contadores avanzan según las muestras de cada ventana, no
//! según el número ni el ritmo de las llamadas. El segmentador no guarda audio
//! ni transcribe: decide intervalos y, cuando necesita saber dónde termina una
//! oración, pide una transcripción con [`Step::Decide`].
//!
//! Una pausa de 300 ms cierra el segmento. Si el hablante no hace esa pausa, el
//! segmento no se corta por tiempo a ciegas: un corte así cae dentro del habla,
//! parte palabras y frases, y con habla continua lleva el error de
//! reconocimiento de un 2–4 % a un 7–9 %. En su lugar, al terminar cualquier
//! pausa breve se transcribe el segmento con contexto y se corta en el hueco
//! entre palabras que cierra una oración, siempre que el detector confirme ahí
//! no-voz. Solo un segmento largo admite el fin de una cláusula, y solo uno muy
//! largo, el hueco más largo; un tope corta en la pausa más larga. Como todo
//! corte cae en no-voz, cada segmento empieza y termina en silencio, y su texto
//! se transcribe solo con su propio audio, sin contexto ni unión con el
//! vecino.

use avi_core::engine::WordTimestamp;

use crate::events::OutputMode;

/// Frecuencia de muestreo del audio que recibe el segmentador.
pub const SAMPLE_RATE: u64 = 16_000;

/// Probabilidad mínima, inclusive, con que una ventana se clasifica como habla.
const SPEECH_THRESHOLD: f32 = 0.5;
/// Habla consecutiva que confirma el inicio de un segmento.
const START_CONFIRM_MS: u64 = 100;
/// Audio previo al inicio del habla que se incluye en el segmento.
const PRE_ROLL_MS: u64 = 200;
/// No-voz consecutiva que cierra un segmento, en su mitad. En habla continua la
/// pausa mediana ronda los 336 ms en voz sintetizada y los 352 ms en voz real.
const CLOSE_SILENCE_MS: u64 = 300;
/// Audio previo al segmento que acompaña a la transcripción que decide un
/// corte, para que el reconocedor puntúe bien sus primeras palabras.
const PRIOR_CONTEXT_MS: u64 = 2_000;
/// Segmento mínimo para empezar a decidir cortes con el reconocedor.
const DECISION_MIN_SEGMENT_MS: u64 = 1_000;
/// Audio que se espera tras el fin de una pausa antes de decidir: da contexto
/// derecho al reconocedor para puntuar la palabra anterior.
const DECISION_RIGHT_AUDIO_MS: u64 = 600;
/// Separación mínima entre dos decisiones de un mismo segmento, y espera hasta
/// el reintento cuando una decisión deja un límite por confirmar.
const DECISION_SPACING_MS: u64 = 500;
/// Segmento desde el que se admite cortar en el fin de una cláusula.
const CLAUSE_SEGMENT_MS: u64 = 10_000;
/// Segmento desde el que se admite cortar en el hueco más largo.
const GAP_SEGMENT_MS: u64 = 14_000;
/// Tope de un segmento: se corta en su pausa más larga.
const MAX_SEGMENT_MS: u64 = 20_000;
/// Holgura, en segundos, alrededor de un hueco entre palabras al buscar la
/// no-voz que lo confirma.
const GAP_SLACK_S: f64 = 0.10;
/// Antigüedad máxima, en segundos, de un límite sin confirmar para que valga
/// la pena reintentar: uno antiguo sin no-voz no se confirmará nunca.
const RETRY_RECENT_S: f64 = 2.0;

fn ms_to_samples(ms: u64) -> u64 {
    ms * SAMPLE_RATE / 1_000
}

/// Motivo por el que se cerró un segmento.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutKind {
    /// Pausa de al menos 300 ms.
    Natural,
    /// Fin de oración confirmado por no-voz.
    Sentence,
    /// Fin de cláusula confirmado por no-voz, en un segmento largo.
    Clause,
    /// Hueco entre palabras más largo, en un segmento muy largo.
    LongestGap,
    /// Tope del segmento.
    Safety,
    /// Fin de la entrada.
    End,
}

impl CutKind {
    /// Nombre del motivo en el registro de la sesión.
    pub fn as_str(self) -> &'static str {
        match self {
            CutKind::Natural => "natural",
            CutKind::Sentence => "sentence",
            CutKind::Clause => "clause",
            CutKind::LongestGap => "longest_gap",
            CutKind::Safety => "safety",
            CutKind::End => "end",
        }
    }
}

/// Segmento cerrado, listo para el recorrido. Se entrega una sola vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosedSegment {
    /// Identificador creciente, desde 0, asignado al abrir el segmento.
    pub id: u32,
    /// Inicio del intervalo propio.
    pub own_start: u64,
    /// Fin exclusivo del intervalo propio. Los intervalos de dos segmentos no
    /// se solapan.
    pub own_end: u64,
    /// Modo de salida vigente al abrir el segmento.
    pub mode: OutputMode,
    pub cut: CutKind,
}

/// Resultado de procesar una ventana.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Continue,
    /// Hay que transcribir `[from, to)` con marcas por palabra y entregar el
    /// resultado a [`AudioSegmenter::decide`] antes de la siguiente ventana.
    Decide {
        from: u64,
        to: u64,
    },
    Closed(ClosedSegment),
}

/// Segmento abierto.
struct OpenSegment {
    id: u32,
    own_start: u64,
    /// Límite de texto del segmento: son suyas las palabras de una decisión
    /// cuyo punto medio no queda antes. Tras un corte decidido es el centro del
    /// hueco entre la última palabra del segmento anterior y la primera de
    /// este, según la transcripción que lo decidió, no el punto acústico del
    /// corte: el reconocedor puede marcar el inicio de una palabra antes de que
    /// suene, y la no-voz que confirma un hueco puede ser el cierre de una
    /// oclusiva de la palabra siguiente.
    text_from: f64,
    mode: OutputMode,
    /// Inicio de la no-voz en curso.
    silence_start: Option<u64>,
    /// Rachas de no-voz ya terminadas dentro del segmento.
    pauses: Vec<(u64, u64)>,
    /// Fin de la ventana de la última decisión.
    last_decision_at: Option<u64>,
    /// Palabras de la última decisión, en segundos desde el inicio de la sesión.
    last_words: Vec<WordTimestamp>,
    /// Muestra desde la que toca la próxima decisión.
    scheduled: Option<u64>,
    /// Rachas terminadas en el momento de la última decisión.
    pauses_at_decision: usize,
}

/// Segmentador de audio. Distinto de `avi_core::engine::Segmenter`, que divide
/// texto.
pub struct AudioSegmenter {
    window_len: u64,
    mode: OutputMode,
    next_id: u32,
    open: Option<OpenSegment>,
    /// Inicio del habla consecutiva aún sin confirmar, sin segmento abierto.
    run_start: Option<u64>,
    /// Fin del último segmento: ninguno empieza antes.
    boundary: u64,
    last_end: u64,
    /// Fin de la ventana cuya decisión se espera.
    awaiting: Option<u64>,
}

impl AudioSegmenter {
    /// Crea un segmentador para ventanas de `window_len` muestras a 16 kHz y
    /// con el modo de salida inicial indicado.
    pub fn new(window_len: usize, initial_mode: OutputMode) -> Self {
        Self {
            window_len: window_len as u64,
            mode: initial_mode,
            next_id: 0,
            open: None,
            run_start: None,
            boundary: 0,
            last_end: 0,
            awaiting: None,
        }
    }

    /// Solicita un modo de salida. Se aplica al siguiente segmento que se
    /// abra, no al que esté abierto, y si hay varias solicitudes antes de ese
    /// límite gana la última.
    pub fn request_mode(&mut self, mode: OutputMode) {
        self.mode = mode;
    }

    /// Identificador que recibirá el próximo segmento que se abra, y por tanto
    /// el primero al que se aplica un modo solicitado ahora.
    pub fn next_segment_id(&self) -> u32 {
        self.next_id
    }

    /// Identificador del segmento abierto, si hay uno: el de la decisión
    /// pendiente cuando `awaiting` está presente.
    pub fn current_segment_id(&self) -> Option<u32> {
        self.open.as_ref().map(|open| open.id)
    }

    /// Muestras que hay que conservar para extraer el audio de cualquier
    /// transcripción: el segmento más largo, el contexto previo de una decisión
    /// y la ventana que lo cierra.
    pub fn max_span_samples(&self) -> u64 {
        ms_to_samples(MAX_SEGMENT_MS + PRIOR_CONTEXT_MS) + 2 * self.window_len
    }

    /// Procesa la siguiente ventana, que empieza en `start_sample_16k`.
    pub fn push_window(&mut self, probability: f32, start_sample_16k: u64) -> Step {
        assert!(
            self.awaiting.is_none(),
            "una decisión pendiente se resuelve antes de la siguiente ventana"
        );
        let end = start_sample_16k + self.window_len;
        self.last_end = end;
        let speech = probability >= SPEECH_THRESHOLD;

        let Some(open) = self.open.as_mut() else {
            if speech {
                self.run_start.get_or_insert(start_sample_16k);
            } else {
                self.run_start = None;
            }
            if let Some(voice_start) = self.run_start {
                if end - voice_start >= ms_to_samples(START_CONFIRM_MS) {
                    let own_start = voice_start
                        .saturating_sub(ms_to_samples(PRE_ROLL_MS))
                        .max(self.boundary);
                    self.run_start = None;
                    self.open_segment(own_start, None, own_start as f64 / SAMPLE_RATE as f64);
                }
            }
            return Step::Continue;
        };

        let mut ended_pause = None;
        if speech {
            if let Some(silence_start) = open.silence_start.take() {
                open.pauses.push((silence_start, start_sample_16k));
                ended_pause = Some(start_sample_16k);
            }
        } else {
            let silence_start = *open.silence_start.get_or_insert(start_sample_16k);
            if end - silence_start >= ms_to_samples(CLOSE_SILENCE_MS) {
                let point = silence_start + (end - silence_start) / 2;
                return Step::Closed(self.cut(point, CutKind::Natural, None));
            }
        }
        // En modo original no hay nada que doblar: basta la pausa natural y el
        // tope.
        if open.mode != OutputMode::Original {
            if let Some(pause_end) = ended_pause {
                if end - open.own_start >= ms_to_samples(DECISION_MIN_SEGMENT_MS) {
                    let at = pause_end + ms_to_samples(DECISION_RIGHT_AUDIO_MS);
                    open.scheduled = Some(open.scheduled.map_or(at, |s| s.min(at)));
                }
            }
            let spaced = open
                .last_decision_at
                .is_none_or(|at| end - at >= ms_to_samples(DECISION_SPACING_MS));
            if open.scheduled.is_some_and(|at| end >= at) && spaced {
                open.scheduled = None;
                self.awaiting = Some(end);
                return Step::Decide {
                    from: open
                        .own_start
                        .saturating_sub(ms_to_samples(PRIOR_CONTEXT_MS)),
                    to: end,
                };
            }
        }
        self.cap(end)
    }

    /// Recibe las palabras de la transcripción pedida, con tiempos en segundos
    /// desde el inicio de la sesión, y decide si el segmento se corta. Un
    /// audio sin palabras reconocidas se entrega como una lista vacía; un
    /// fallo del reconocedor se resuelve con [`AudioSegmenter::decide_failed`].
    pub fn decide(&mut self, words: Vec<WordTimestamp>) -> Step {
        let end = self
            .awaiting
            .take()
            .expect("solo se decide tras pedirlo con Step::Decide");
        let open = self
            .open
            .as_mut()
            .expect("una decisión pendiente tiene su segmento abierto");
        open.last_decision_at = Some(end);
        open.last_words = words;
        let mut pending = false;
        let chosen = choose_boundary(open, end, &mut pending);
        let counted = open.pauses.len();
        if let Some((point, cut, text_end)) = chosen {
            return Step::Closed(self.cut(point, cut, Some(text_end)));
        }
        // Sin corte, pero con un límite por confirmar o con pausas nuevas:
        // otra decisión tras medio segundo de audio.
        if pending || counted > open.pauses_at_decision {
            let at = end + ms_to_samples(DECISION_SPACING_MS);
            open.scheduled = Some(open.scheduled.map_or(at, |s| s.min(at)));
        }
        open.pauses_at_decision = counted;
        self.cap(end)
    }

    /// Resuelve la decisión pendiente cuando la transcripción falló: consume
    /// la espera, fija el instante de la última decisión, conserva las
    /// palabras de la última decisión válida, no programa ninguna decisión
    /// nueva y evalúa el tope duro. Nunca corta por la decisión fallida; el
    /// segmento sigue abierto hasta su pausa natural o el tope.
    pub fn decide_failed(&mut self) -> Step {
        let end = self
            .awaiting
            .take()
            .expect("solo se resuelve un fallo tras pedirlo con Step::Decide");
        let open = self
            .open
            .as_mut()
            .expect("una decisión pendiente tiene su segmento abierto");
        open.last_decision_at = Some(end);
        self.cap(end)
    }

    /// Termina la entrada. Cierra el segmento abierto con las muestras
    /// recibidas; una candidata de inicio aún sin confirmar se descarta.
    pub fn finish(&mut self) -> Option<ClosedSegment> {
        let open = self.open.take()?;
        Some(ClosedSegment {
            id: open.id,
            own_start: open.own_start,
            own_end: self.last_end,
            mode: open.mode,
            cut: CutKind::End,
        })
    }

    fn open_segment(&mut self, own_start: u64, silence_start: Option<u64>, text_from: f64) {
        let id = self.next_id;
        self.next_id += 1;
        self.open = Some(OpenSegment {
            id,
            own_start,
            text_from,
            mode: self.mode,
            silence_start,
            pauses: Vec::new(),
            last_decision_at: None,
            last_words: Vec::new(),
            scheduled: None,
            pauses_at_decision: 0,
        });
    }

    /// Cierra el segmento abierto en `point`. Tras un corte dentro del habla, el
    /// siguiente se abre de inmediato en el mismo punto, con su límite de texto
    /// en `text_end`, el centro del hueco entre palabras donde se cortó, si se
    /// conoce.
    fn cut(&mut self, point: u64, cut: CutKind, text_end: Option<f64>) -> ClosedSegment {
        let open = self.open.take().expect("solo se corta un segmento abierto");
        self.boundary = point;
        if cut != CutKind::Natural {
            let silence_start = open.silence_start.map(|s| s.max(point));
            let text_from = text_end.unwrap_or(point as f64 / SAMPLE_RATE as f64);
            self.open_segment(point, silence_start, text_from);
        }
        ClosedSegment {
            id: open.id,
            own_start: open.own_start,
            own_end: point,
            mode: open.mode,
            cut,
        }
    }

    /// Corta el segmento que alcanzó el tope en su pausa más larga, incluida la
    /// no-voz en curso; sin pausas, en el fin de palabra más cercano al tope.
    fn cap(&mut self, end: u64) -> Step {
        let Some(open) = self.open.as_ref() else {
            return Step::Continue;
        };
        if end - open.own_start < ms_to_samples(MAX_SEGMENT_MS) {
            return Step::Continue;
        }
        let longest = open
            .pauses
            .iter()
            .copied()
            .chain(open.silence_start.map(|start| (start, end)))
            .max_by_key(|(a, b)| b - a);
        let point = match longest {
            Some((a, b)) => a + (b - a) / 2,
            None => {
                let target =
                    (open.own_start + ms_to_samples(MAX_SEGMENT_MS)) as f64 / SAMPLE_RATE as f64;
                open.last_words
                    .iter()
                    .map(|w| w.end_sec)
                    .min_by(|x, y| (x - target).abs().total_cmp(&(y - target).abs()))
                    .map_or(end, |end_s| {
                        ((end_s * SAMPLE_RATE as f64) as u64).clamp(open.own_start + 1, end)
                    })
            }
        };
        Step::Closed(self.cut(point, CutKind::Safety, None))
    }
}

/// Clase del límite que deja una palabra según su puntuación final.
fn boundary_class(word: &str) -> Option<CutKind> {
    if word.ends_with(['.', '?', '!']) {
        Some(CutKind::Sentence)
    } else if word.ends_with([',', ';', ':']) {
        Some(CutKind::Clause)
    } else {
        None
    }
}

/// Elige el corte de una decisión: el hueco entre palabras más reciente que
/// cierra una oración; si el segmento es largo, una cláusula; si es muy largo,
/// el hueco más largo. Cada hueco vale solo si lo toca una racha de no-voz y ya
/// se oyeron 600 ms tras ella. Marca `pending` si un límite reciente que podría
/// cortar aún no tiene esa confirmación. Devuelve el punto de corte, su motivo y
/// el centro del hueco entre palabras.
fn choose_boundary(
    open: &OpenSegment,
    window_end: u64,
    pending: &mut bool,
) -> Option<(u64, CutKind, f64)> {
    let rate = SAMPLE_RATE as f64;
    let kept: Vec<&WordTimestamp> = open
        .last_words
        .iter()
        .filter(|w| owns_word(open.text_from, w))
        .collect();
    let length = window_end - open.own_start;
    let runs: Vec<(u64, u64)> = open
        .pauses
        .iter()
        .copied()
        .chain(open.silence_start.map(|start| (start, window_end)))
        .collect();
    // (índice de la palabra anterior al hueco, corte, largo de la racha, clase)
    let mut boundaries: Vec<(usize, u64, u64, Option<CutKind>)> = Vec::new();
    for i in 0..kept.len().saturating_sub(1) {
        let class = boundary_class(&kept[i].word);
        let relevant = class == Some(CutKind::Sentence)
            || (class == Some(CutKind::Clause) && length >= ms_to_samples(CLAUSE_SEGMENT_MS));
        let recent = window_end as f64 / rate - kept[i].end_sec < RETRY_RECENT_S;
        let lo = kept[i].end_sec - GAP_SLACK_S;
        let hi = kept[i + 1].start_sec + GAP_SLACK_S;
        let mut best: Option<(u64, u64)> = None;
        for &(a, b) in &runs {
            if !((a as f64 / rate) < hi && (b as f64 / rate) > lo) {
                continue;
            }
            let (a, b) = (a.max(open.own_start), b.min(window_end));
            if b > a && best.is_none_or(|(x, y)| b - a > y - x) {
                best = Some((a, b));
            }
        }
        let Some((a, b)) = best else {
            if relevant && recent {
                *pending = true;
            }
            continue;
        };
        if window_end - b < ms_to_samples(DECISION_RIGHT_AUDIO_MS) {
            if relevant {
                *pending = true;
            }
            continue;
        }
        boundaries.push((i, a + (b - a) / 2, b - a, class));
    }
    let latest = |class: CutKind| {
        boundaries
            .iter()
            .rev()
            .find(|b| b.3 == Some(class))
            .copied()
    };
    let (chosen, cut) = if let Some(b) = latest(CutKind::Sentence) {
        (b, CutKind::Sentence)
    } else if let Some(b) = (length >= ms_to_samples(CLAUSE_SEGMENT_MS))
        .then(|| latest(CutKind::Clause))
        .flatten()
    {
        (b, CutKind::Clause)
    } else if length >= ms_to_samples(GAP_SEGMENT_MS) {
        (
            boundaries.iter().copied().max_by_key(|b| b.2)?,
            CutKind::LongestGap,
        )
    } else {
        return None;
    };
    // El límite de texto del segmento siguiente es el centro del hueco entre
    // las dos palabras: deja la misma tolerancia a ambos lados para las
    // diferencias de tiempos entre transcripciones.
    let gap_center = (kept[chosen.0].end_sec + kept[chosen.0 + 1].start_sec) / 2.0;
    Some((chosen.1, cut, gap_center))
}

/// Una palabra pertenece al segmento con límite de texto `text_from` si su
/// punto medio no queda antes: el punto medio tolera que el reconocedor marque
/// el inicio de la palabra antes de que suene.
fn owns_word(text_from: f64, word: &WordTimestamp) -> bool {
    (word.start_sec + word.end_sec) / 2.0 >= text_from
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 512;
    const SPEECH: f32 = 0.9;
    const SILENCE: f32 = 0.1;

    /// Alimenta el segmentador y responde cada decisión con las palabras
    /// guionadas, o con un fallo si `fail_decisions` está activo.
    struct Harness {
        segmenter: Option<AudioSegmenter>,
        next_start: u64,
        closed: Vec<ClosedSegment>,
        decisions: Vec<(u64, u64)>,
        words: Vec<WordTimestamp>,
        fail_decisions: bool,
    }

    impl Harness {
        fn new(mode: OutputMode, words: Vec<WordTimestamp>) -> Self {
            Self {
                segmenter: Some(AudioSegmenter::new(WINDOW, mode)),
                next_start: 0,
                closed: Vec::new(),
                decisions: Vec::new(),
                words,
                fail_decisions: false,
            }
        }

        fn feed(&mut self, probability: f32, windows: usize) {
            for _ in 0..windows {
                let segmenter = self.segmenter.as_mut().unwrap();
                let mut step = segmenter.push_window(probability, self.next_start);
                if let Step::Decide { from, to } = step {
                    self.decisions.push((from, to));
                    step = if self.fail_decisions {
                        segmenter.decide_failed()
                    } else {
                        segmenter.decide(self.words.clone())
                    };
                }
                if let Step::Closed(segment) = step {
                    self.closed.push(segment);
                }
                self.next_start += WINDOW as u64;
            }
        }
    }

    fn window_end(index: u64) -> u64 {
        index * WINDOW as u64
    }

    fn word(text: &str, start_sec: f64, end_sec: f64) -> WordTimestamp {
        WordTimestamp {
            word: text.to_string(),
            start_sec,
            end_sec,
        }
    }

    #[test]
    fn short_speech_burst_never_opens_a_segment() {
        let mut harness = Harness::new(OutputMode::En, Vec::new());
        harness.feed(SPEECH, 2);
        harness.feed(SILENCE, 20);
        assert!(harness.closed.is_empty());
        assert!(harness.segmenter.take().unwrap().finish().is_none());
    }

    #[test]
    fn long_pause_closes_a_natural_segment() {
        let mut harness = Harness::new(OutputMode::En, Vec::new());
        harness.feed(SPEECH, 40);
        harness.feed(SILENCE, 20);
        assert!(harness.decisions.is_empty());
        assert_eq!(harness.closed.len(), 1);
        let segment = &harness.closed[0];
        assert_eq!(segment.cut, CutKind::Natural);
        assert_eq!(segment.own_start, 0);
        assert!(segment.own_end > window_end(40) && segment.own_end < window_end(50));
    }

    #[test]
    fn cuts_a_confirmed_sentence_end() {
        // Pausa breve de 160 ms entre 1,92 s y 2,08 s, tras «Hola mundo.».
        let words = vec![
            word("Hola", 0.25, 0.9),
            word("mundo.", 1.0, 1.85),
            word("Sigue", 2.1, 2.6),
        ];
        let mut harness = Harness::new(OutputMode::En, words);
        harness.feed(SPEECH, 60);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 40);
        assert_eq!(harness.decisions.len(), 1);
        // La decisión llega tras 600 ms de audio posterior a la pausa.
        let (from, to) = harness.decisions[0];
        assert_eq!(from, 0);
        assert!(to >= window_end(65) + ms_to_samples(600));
        assert_eq!(harness.closed.len(), 1);
        let segment = &harness.closed[0];
        assert_eq!(segment.cut, CutKind::Sentence);
        assert_eq!(segment.own_end, (window_end(60) + window_end(65)) / 2);
        // El segmento siguiente se abre en el punto de corte.
        let next = harness.segmenter.take().unwrap().finish().unwrap();
        assert_eq!((next.id, next.own_start), (1, segment.own_end));
        assert_eq!(next.cut, CutKind::End);
    }

    /// Un fallo de la decisión no corta, conserva las palabras de la última
    /// decisión válida y deja el segmento abierto hasta su pausa natural.
    #[test]
    fn failed_decision_does_not_cut_and_keeps_last_words() {
        let words = vec![
            word("Hola", 0.25, 0.9),
            word("mundo,", 1.0, 1.85),
            word("sigue", 2.1, 2.6),
        ];
        let mut harness = Harness::new(OutputMode::En, words.clone());
        harness.feed(SPEECH, 60);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 40);
        assert!(!harness.decisions.is_empty());
        assert!(harness.closed.is_empty());
        assert_eq!(
            harness
                .segmenter
                .as_ref()
                .unwrap()
                .open
                .as_ref()
                .unwrap()
                .last_words,
            words
        );
        let decisions = harness.decisions.len();
        harness.fail_decisions = true;
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 40);
        assert!(
            harness.decisions.len() > decisions,
            "la segunda pausa pide otra decisión"
        );
        assert!(harness.closed.is_empty(), "el fallo no corta");
        assert_eq!(
            harness
                .segmenter
                .as_ref()
                .unwrap()
                .open
                .as_ref()
                .unwrap()
                .last_words,
            words,
            "el fallo conserva las palabras de la última decisión válida"
        );
        harness.fail_decisions = false;
        harness.feed(SILENCE, 20);
        // La pausa natural cierra el mismo segmento (id 0), sin corte decidido.
        assert_eq!(harness.closed.len(), 1);
        let segment = &harness.closed[0];
        assert_eq!(segment.id, 0);
        assert_eq!(segment.cut, CutKind::Natural);
    }

    /// Tras una decisión fallida el tope de 20 s sigue aplicando en la pausa
    /// más larga.
    #[test]
    fn failed_decision_still_hits_the_safety_cap() {
        let mut harness = Harness::new(OutputMode::En, Vec::new());
        harness.fail_decisions = true;
        // Una pausa breve dispara la decisión (que falla); luego habla
        // continua hasta superar el tope.
        harness.feed(SPEECH, 60);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 40);
        assert!(
            !harness.decisions.is_empty(),
            "la pausa breve pide una decisión"
        );
        assert!(harness.closed.is_empty());
        harness.feed(SPEECH, 700);
        let safety: Vec<&ClosedSegment> = harness
            .closed
            .iter()
            .filter(|s| s.cut == CutKind::Safety)
            .collect();
        assert!(!safety.is_empty(), "el tope debe cortar pese al fallo");
        assert_eq!(safety[0].id, 0);
        assert!(safety[0].own_end - safety[0].own_start <= ms_to_samples(MAX_SEGMENT_MS));
    }

    /// Una palabra cuyo inicio el reconocedor marcó antes del límite sigue
    /// siendo del segmento si su punto medio no queda antes.
    #[test]
    fn word_belongs_to_the_segment_by_its_midpoint() {
        assert!(owns_word(2.0, &word("pongo", 1.9, 2.3)));
        assert!(!owns_word(2.0, &word("pimientos,", 1.2, 1.9)));
    }

    #[test]
    fn short_clause_is_not_cut() {
        let words = vec![
            word("Hola", 0.25, 0.9),
            word("mundo,", 1.0, 1.85),
            word("sigue", 2.1, 2.6),
        ];
        let mut harness = Harness::new(OutputMode::En, words);
        harness.feed(SPEECH, 60);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 40);
        assert!(!harness.decisions.is_empty());
        assert!(harness.closed.is_empty());
    }

    #[test]
    fn segment_shorter_than_a_second_asks_no_decision() {
        let mut harness = Harness::new(OutputMode::En, Vec::new());
        harness.feed(SPEECH, 10);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        harness.feed(SILENCE, 20);
        assert!(harness.decisions.is_empty());
        assert_eq!(harness.closed.len(), 1);
        assert_eq!(harness.closed[0].cut, CutKind::Natural);
    }

    #[test]
    fn original_mode_never_decides_and_caps_at_the_longest_pause() {
        let mut harness = Harness::new(OutputMode::Original, Vec::new());
        // Habla con pausas breves; la tercera es la más larga.
        for pause in [5, 5, 8, 5, 5, 5, 5, 5, 5, 5, 5] {
            harness.feed(SPEECH, 60);
            harness.feed(SILENCE, pause);
        }
        assert!(harness.decisions.is_empty());
        let segment = &harness.closed[0];
        assert_eq!(segment.cut, CutKind::Safety);
        let pause_start = window_end(60 + 5 + 60 + 5 + 60);
        assert_eq!(segment.own_end, pause_start + window_end(8) / 2);
        assert!(segment.own_end - segment.own_start <= ms_to_samples(MAX_SEGMENT_MS));
    }

    #[test]
    fn mode_request_applies_to_the_next_segment() {
        let mut harness = Harness::new(OutputMode::En, Vec::new());
        harness.feed(SPEECH, 40);
        harness
            .segmenter
            .as_mut()
            .unwrap()
            .request_mode(OutputMode::Es);
        assert_eq!(harness.segmenter.as_ref().unwrap().next_segment_id(), 1);
        harness.feed(SILENCE, 20);
        harness.feed(SPEECH, 40);
        harness.feed(SILENCE, 20);
        let modes: Vec<OutputMode> = harness.closed.iter().map(|s| s.mode).collect();
        assert_eq!(modes, vec![OutputMode::En, OutputMode::Es]);
    }

    /// El historial de audio de la sesión se dimensiona con `max_span_samples`:
    /// ha de cubrir el segmento más largo con el contexto de su decisión.
    #[test]
    fn max_span_covers_the_longest_decision_window() {
        let segmenter = AudioSegmenter::new(WINDOW, OutputMode::En);
        assert!(
            segmenter.max_span_samples()
                >= ms_to_samples(MAX_SEGMENT_MS + PRIOR_CONTEXT_MS) + WINDOW as u64
        );
    }
}
