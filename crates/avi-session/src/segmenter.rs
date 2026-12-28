// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Segmentador de audio en unidades lingüísticas completas, por piezas.
//!
//! Recibe la probabilidad de voz de ventanas consecutivas y entrega unidades
//! cerradas. Todas las posiciones son índices de muestra a 16 kHz desde el
//! inicio de la sesión, y los contadores avanzan según las muestras de cada
//! ventana, no según el número ni el ritmo de las llamadas. El segmentador no
//! guarda audio ni transcribe: decide intervalos y pide transcripciones con
//! [`Step::Decide`].
//!
//! Cada pieza —el audio entre dos pausas tenidas en cuenta— se transcribe una
//! sola vez. La ventana de una pieza lleva hasta 600 ms de lo que sigue tras
//! el fin de la pausa, para que el reconocedor oiga cómo continúa la voz y
//! puntúe bien su última palabra, y empieza en un corte de pausa pasado
//! elegido para que el tramo incluya al menos 1 s de voz antes de la pieza
//! cuando la sesión ya la tiene: sin voz previa en el tramo, el reconocedor
//! puede fundir palabras o no dar ninguna, porque juzga cada tramo desde
//! cero. Empezar en una pausa
//! deja además cada pieza anterior completa dentro del tramo, que es lo que
//! la alineación por texto supone al quitar el audio previo. Si el fin
//! previsto cae dentro de una racha de voz, el tramo retrocede al inicio de
//! esa racha: nunca termina a mitad de una palabra. Las palabras del anticipo posterior
//! pasan a la pieza siguiente por tiempo, y las del audio previo se quitan
//! alineando por texto. La clase de una pausa es la puntuación de la última
//! palabra conservada de su pieza, y la unidad se cierra según esa clase y
//! su largo. El texto de la unidad cerrada es la unión de las palabras de
//! sus piezas: no hay una segunda transcripción al cerrar.

use std::collections::VecDeque;

use avi_core::engine::{normalize_text, WordTimestamp, SPEECH_THRESHOLD};

use crate::events::{InputLanguage, OutputMode};

/// Frecuencia de muestreo del audio que recibe el segmentador.
pub const SAMPLE_RATE: u64 = 16_000;

/// Habla consecutiva que confirma el inicio de una unidad tras un silencio:
/// 100 ms de voz seguida, empezando la unidad 200 ms antes de esa voz.
const START_CONFIRM_MS: u64 = 100;
const PRE_ROLL_MS: u64 = 200;
/// Una racha de no-voz con voz a ambos lados es una pausa desde 4 ventanas
/// (128 ms); su corte cae 2 ventanas después del inicio de la racha. Una
/// racha de 2 o 3 ventanas es una pausa breve, con el corte en su centro.
const PAUSE_MIN_WINDOWS: u32 = 4;
const BRIEF_MIN_WINDOWS: u32 = 2;
/// Una racha que llega a 32 ventanas (1 s) es un fin de turno: su pieza se
/// transcribe en ese momento, sin esperar a que vuelva la voz, y la racha no
/// genera otra pausa cuando la voz vuelve.
const TURN_MIN_WINDOWS: u32 = 32;
/// Audio posterior al fin de una pausa que se incluye en la ventana de su
/// pieza, para que el reconocedor oiga cómo sigue y puntúe bien.
const RIGHT_AUDIO_MS: u64 = 600;
/// Voz previa mínima que debe incluir la ventana de una pieza, contada solo
/// en ventanas de voz entre el corte elegido y la pieza. Sin ella, el
/// reconocedor funde palabras.
const PRIOR_MIN_MS: u64 = 1_000;
/// Una palabra que empieza cuando la voz ya paró pertenece a la pieza
/// siguiente: el reconocedor marca a veces el inicio de la palabra que vuelve
/// hasta 0,36 s antes del fin de la pausa. El margen antes de ese fin es, por
/// tanto, la duración de la pausa, con estos límites. Un margen fijo falla en
/// los dos sentidos: con 450 ms, una pausa corta pasa a la pieza siguiente la
/// última palabra anterior y el signo que cierra la oración; con 200 ms, una
/// pausa larga se queda con la palabra que vuelve y ese signo deja de verse.
const RIGHT_SPLIT_MIN_MS: u64 = 200;
const RIGHT_SPLIT_MAX_MS: u64 = 450;
/// Largo mínimo de una unidad para cerrarla en un fin de oración.
const SENTENCE_MIN_MS: u64 = 2_000;
/// Largo mínimo de una unidad para cerrarla en el fin de una cláusula,
/// según el idioma de entrada: con 2,5 s en inglés la latencia y la carga
/// empeoraban frente a 3 s.
const CLAUSE_MIN_ES_MS: u64 = 2_500;
const CLAUSE_MIN_EN_MS: u64 = 3_000;
/// Desde este largo, una pausa breve también se tiene en cuenta: sin este
/// suelo, el habla continua puede pasar más de 13 s sin una pausa entera.
const BRIEF_MIN_UNIT_MS: u64 = 8_000;
/// Desde este largo, cualquier pausa cierra la unidad con motivo de
/// seguridad, haya clase o no.
const SAFETY_PAUSE_MS: u64 = 14_000;
/// Tope absoluto de una unidad abierta sin una pausa tenida en cuenta: se
/// transcribe la pieza en curso y se corta por puntuación o por el hueco
/// entre palabras de menor voz, nunca dentro de una palabra.
const SAFETY_CAP_MS: u64 = 20_000;
/// Audio que hay que retener para servir cualquier tramo: el previo (una
/// pieza de hasta 20 s más 1 s) más la pieza (hasta 20 s) y su anticipo.
const RETAIN_MS: u64 = 42_000;

fn ms_to_samples(ms: u64) -> u64 {
    ms * SAMPLE_RATE / 1_000
}

/// Motivo por el que se cerró una unidad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutKind {
    /// Fin de turno: una racha de no-voz de al menos 1 s.
    Natural,
    /// Fin de oración, incluida la mayúscula que lo revela en la pieza
    /// siguiente.
    Sentence,
    /// Fin de cláusula en una unidad ya larga.
    Clause,
    /// Largo excesivo: cualquier pausa desde 14 s, o el tope de 20 s sin
    /// pausa utilizable.
    Safety,
    /// Fin de la entrada.
    End,
}

impl CutKind {
    /// Nombre del motivo en el registro de la sesión y en la puerta.
    pub fn as_str(self) -> &'static str {
        match self {
            CutKind::Natural => "natural",
            CutKind::Sentence => "sentence",
            CutKind::Clause => "clause",
            CutKind::Safety => "safety",
            CutKind::End => "end",
        }
    }
}

/// Unidad cerrada, lista para el recorrido. Se entrega una sola vez, con el
/// texto y las palabras conservadas de sus piezas, en segundos de sesión.
#[derive(Debug, Clone, PartialEq)]
pub struct ClosedSegment {
    /// Identificador creciente, asignado al abrir la unidad. Una unidad
    /// doblada sin palabras no se emite y su identificador queda sin usar.
    pub id: u32,
    /// Inicio del intervalo propio.
    pub own_start: u64,
    /// Fin exclusivo del intervalo propio. Los intervalos de dos unidades
    /// emitidas no se solapan y son contiguos tras un cierre que no es de
    /// fin de turno.
    pub own_end: u64,
    /// Modo de salida vigente al abrir la unidad.
    pub mode: OutputMode,
    pub cut: CutKind,
    /// Texto de la unidad: palabras conservadas de sus piezas, unidas con
    /// espacios.
    pub text: String,
    /// Palabras conservadas de la unidad, con sus marcas en segundos desde
    /// el inicio de la sesión.
    pub words: Vec<WordTimestamp>,
}

/// Resultado de procesar una ventana o una decisión.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Continue,
    /// Hay que transcribir `[from, to)` con marcas por palabra y entregar el
    /// resultado a [`AudioSegmenter::decide`] antes de la siguiente ventana.
    /// Solo hay una transcripción pendiente a la vez.
    Decide {
        from: u64,
        to: u64,
    },
    /// Una o dos unidades cerradas en orden: dos cuando una transcripción
    /// cierra la unidad anterior por la mayúscula de la pieza nueva y
    /// también la suya. Una unidad doblada sin palabras no se emite, así
    /// que el vector puede traer menos unidades de las que se cerraron.
    Closed(Vec<ClosedSegment>),
}

/// Pieza en cola: su pausa ya terminó y aún no se transcribió. Se resuelve en
/// orden, una a la vez, cuando su vencimiento (fin de la pausa + 600 ms, o
/// inmediato en un fin de turno) alcanza el audio recibido.
#[derive(Debug, Clone)]
struct PendingPiece {
    /// Corte de la pausa que termina la pieza.
    cut: u64,
    /// Inicio de la racha de no-voz de esa pausa.
    pause_start: u64,
    /// Fin de la racha de no-voz de esa pausa. En un fin de turno el fin
    /// guardado es el inicio más 1 s: la voz aún no volvió.
    pause_end: u64,
    brief: bool,
    turn: bool,
    /// Fin del tramo a transcribir: vencimiento con el audio ya recibido.
    due_to: u64,
    /// Inicio efectivo de la pieza, para elegir el audio previo.
    piece_start: u64,
    /// Modo de la unidad abierta al enmendar la pieza.
    unit_mode: OutputMode,
}

/// Transcripción pendiente de resolver.
enum Awaiting {
    Piece {
        piece: PendingPiece,
        from: u64,
    },
    /// Corte de seguridad de 20 s: el tramo llega al instante actual.
    Safety {
        piece_start: u64,
        from: u64,
    },
    /// Último tramo al cerrar la entrada, hasta el final del audio recibido.
    Final {
        from: u64,
    },
}

/// Unidad abierta, con las palabras conservadas de sus piezas.
struct OpenUnit {
    id: u32,
    own_start: u64,
    mode: OutputMode,
    words: Vec<WordTimestamp>,
    /// Probabilidad de cada ventana recibida con la unidad abierta, para
    /// buscar el hueco de menor voz en el corte de seguridad.
    probs: Vec<(u64, f32)>,
}

/// Racha de no-voz en curso.
struct SilenceRun {
    start: u64,
    windows: u32,
    /// Ya se enmendó como fin de turno: al volver la voz no genera otra pausa.
    consumed_turn: bool,
}

/// Segmentador de audio. Distinto de `avi_core::engine::Segmenter`, que divide
/// texto.
pub struct AudioSegmenter {
    window_len: u64,
    input_language: InputLanguage,
    /// Modo solicitado: se aplica a la siguiente unidad que se abra.
    mode: OutputMode,
    next_id: u32,
    open: Option<OpenUnit>,
    /// Fin de la última unidad cerrada: ninguna se abre antes.
    boundary: u64,
    last_end: u64,
    /// Inicio efectivo de la pieza en curso.
    piece_start: u64,
    queue: VecDeque<PendingPiece>,
    /// Ventanas recientes con su clasificación de voz, para contar la voz
    /// previa de cada tramo y no terminarlo dentro de una racha de voz. Se
    /// conserva solo la retención máxima de audio.
    recent_windows: VecDeque<(u64, bool)>,
    /// Cortes de toda pausa tenida en cuenta y de los cortes de seguridad:
    /// el inicio de cada tramo cae en uno de ellos.
    past_cuts: Vec<u64>,
    /// Palabras conservadas por pieza, con su corte, ya normalizadas: son el
    /// texto contra el que se alinean las palabras del audio previo.
    history: Vec<(u64, Vec<String>)>,
    /// Corte de la pieza anterior si terminó sin clase y su unidad no se
    /// cerró en ese corte: una mayúscula en la pieza nueva lo cierra como
    /// oración con una pieza de retraso.
    unpunctuated: Option<u64>,
    silence_run: Option<SilenceRun>,
    /// Inicio del habla consecutiva aún sin confirmar, sin unidad abierta.
    speech_run_start: Option<u64>,
    awaiting: Option<Awaiting>,
    finished: bool,
}

impl AudioSegmenter {
    /// Crea un segmentador para ventanas de `window_len` muestras a 16 kHz,
    /// con el modo de salida inicial indicado y el idioma de entrada, del
    /// que depende el largo mínimo para cerrar en una cláusula.
    pub fn new(window_len: usize, initial_mode: OutputMode, input_language: InputLanguage) -> Self {
        Self {
            window_len: window_len as u64,
            input_language,
            mode: initial_mode,
            next_id: 0,
            open: None,
            boundary: 0,
            last_end: 0,
            piece_start: 0,
            queue: VecDeque::new(),
            recent_windows: VecDeque::new(),
            past_cuts: vec![0],
            history: Vec::new(),
            unpunctuated: None,
            silence_run: None,
            speech_run_start: None,
            awaiting: None,
            finished: false,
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
    /// transcripción: el tramo más largo posible (audio previo de una pieza
    /// más la pieza más su anticipo) con dos ventanas de margen.
    pub fn max_span_samples(&self) -> u64 {
        ms_to_samples(RETAIN_MS) + 2 * self.window_len
    }

    /// Procesa la siguiente ventana, que empieza en `start_sample_16k`.
    pub fn push_window(&mut self, probability: f32, start_sample_16k: u64) -> Step {
        assert!(
            self.awaiting.is_none(),
            "una decisión pendiente se resuelve antes de la siguiente ventana"
        );
        assert!(
            !self.finished,
            "no se reciben ventanas tras el fin de la entrada"
        );
        let end = start_sample_16k + self.window_len;
        self.last_end = end;
        let speech = probability >= SPEECH_THRESHOLD;
        self.recent_windows.push_back((start_sample_16k, speech));
        let retain_from = end.saturating_sub(ms_to_samples(RETAIN_MS));
        while let Some(&(front, _)) = self.recent_windows.front() {
            if front >= retain_from {
                break;
            }
            self.recent_windows.pop_front();
        }
        if self.open.is_some() {
            self.record_probability(start_sample_16k, probability);
        }

        if speech {
            // Al volver la voz se cierra la racha: puede enmendar una pieza.
            if let Some(run) = self.silence_run.take() {
                if !run.consumed_turn {
                    self.classify_ended_run(run, start_sample_16k);
                }
            }
            // Sin unidad abierta, el habla confirma la siguiente a los
            // 100 ms, y empieza 200 ms antes de esa voz, nunca antes del
            // último corte.
            if self.open.is_none() {
                let voice_start = *self.speech_run_start.get_or_insert(start_sample_16k);
                if end - voice_start >= ms_to_samples(START_CONFIRM_MS) {
                    let own_start = voice_start
                        .saturating_sub(ms_to_samples(PRE_ROLL_MS))
                        .max(self.boundary);
                    self.speech_run_start = None;
                    self.open_unit(own_start, self.mode);
                    self.piece_start = own_start;
                    self.record_probability(start_sample_16k, probability);
                }
            } else {
                self.speech_run_start = None;
            }
            // Tope de seguridad: con la unidad en 20 s y sin pausa tenida en
            // cuenta ni pieza en cola, se transcribe la pieza en curso. Con
            // una racha en curso se espera a que se resuelva (rama silencio).
            if self.queue.is_empty() {
                if let Some(open) = self.open.as_ref() {
                    if end - open.own_start >= ms_to_samples(SAFETY_CAP_MS) {
                        let piece_start = self.piece_start;
                        let from = self.window_from(piece_start);
                        self.awaiting = Some(Awaiting::Safety { piece_start, from });
                        return Step::Decide { from, to: end };
                    }
                }
            }
        } else {
            self.speech_run_start = None;
            let run = self.silence_run.get_or_insert(SilenceRun {
                start: start_sample_16k,
                windows: 0,
                consumed_turn: false,
            });
            run.windows += 1;
            // Fin de turno: al segundo de no-voz la pieza se transcribe ya,
            // sin esperar a que vuelva la voz, y la racha queda consumida.
            if !run.consumed_turn && run.windows >= TURN_MIN_WINDOWS {
                if let Some(unit_mode) = self.open.as_ref().map(|open| open.mode) {
                    let piece = PendingPiece {
                        cut: pause_cut(run.start, PAUSE_MIN_WINDOWS, self.window_len),
                        pause_start: run.start,
                        pause_end: run.start + ms_to_samples(1_000),
                        brief: false,
                        turn: true,
                        due_to: run.start + ms_to_samples(1_000),
                        piece_start: self.piece_start,
                        unit_mode,
                    };
                    self.past_cuts.push(piece.cut);
                    self.queue.push_back(piece);
                    run.consumed_turn = true;
                }
            }
        }

        // Pieza vencida con el audio ya recibido: se pide su tramo.
        if let Some(piece) = self.queue.pop_front_if(|piece| piece.due_to <= end) {
            return self.issue_piece(piece);
        }
        Step::Continue
    }

    /// Recibe las palabras de la transcripción pedida, con tiempos en segundos
    /// desde el inicio de la sesión, y las aplica a la pieza pendiente: las
    /// reparte, puede cerrar una o dos unidades y pide la siguiente pieza si
    /// ya venció con el audio recibido. Un audio sin palabras reconocidas se
    /// entrega como una lista vacía; un fallo del reconocedor se resuelve con
    /// [`AudioSegmenter::decide_failed`].
    pub fn decide(&mut self, words: Vec<WordTimestamp>) -> Step {
        let awaiting = self
            .awaiting
            .take()
            .expect("solo se decide tras pedirlo con Step::Decide");
        let emitted = match awaiting {
            Awaiting::Piece { piece, from } => self.process_piece(&piece, from, words),
            Awaiting::Safety { piece_start, from } => self.process_safety(piece_start, from, words),
            Awaiting::Final { from } => self.process_final(from, words),
        };
        self.after_processing(emitted)
    }

    /// Resuelve la decisión pendiente cuando la transcripción falló: la pieza
    /// no aporta palabras y su entrada en el historial queda vacía, su pausa
    /// queda sin clase (la mayúscula de la pieza siguiente no la cierra) y la
    /// unidad sigue abierta con el texto que tenga, salvo que su clase y
    /// largo cierren igual sin palabras (un fin de turno cierra siempre).
    /// El fallo es una incidencia visible del hilo que llama y la sesión
    /// continúa.
    pub fn decide_failed(&mut self) -> Step {
        let awaiting = self
            .awaiting
            .take()
            .expect("solo se resuelve un fallo tras pedirlo con Step::Decide");
        let emitted = match awaiting {
            Awaiting::Piece { piece, from } => self.process_piece(&piece, from, Vec::new()),
            // Sin palabras no hay punto de corte preferente: el tope se
            // reintenta con la ventana siguiente.
            Awaiting::Safety { .. } => Vec::new(),
            Awaiting::Final { from } => self.process_final(from, Vec::new()),
        };
        self.after_processing(emitted)
    }

    /// Termina la entrada. Devuelve el paso pendiente y se llama de nuevo tras
    /// atender cada paso, hasta que devuelve [`Step::Continue`]: primero se
    /// transcriben en orden las piezas en cola; si queda audio sin transcribir
    /// en la unidad abierta se pide su tramo hasta el final, y la unidad se
    /// cierra con motivo de fin de entrada.
    pub fn finish(&mut self) -> Step {
        assert!(
            self.awaiting.is_none(),
            "una decisión pendiente se resuelve antes de cerrar la entrada"
        );
        self.finished = true;
        if let Some(step) = self.issue_next_piece() {
            return step;
        }
        if self.open.is_some() && self.piece_start < self.last_end {
            let from = self.window_from(self.piece_start);
            self.awaiting = Some(Awaiting::Final { from });
            return Step::Decide {
                from,
                to: self.last_end,
            };
        }
        self.close_at_end()
    }

    /// Clasifica una racha de no-voz que acaba de terminar con la vuelta de
    /// la voz y, si se tiene en cuenta, enmenda su pieza en la cola.
    fn classify_ended_run(&mut self, run: SilenceRun, pause_end: u64) {
        if run.windows < BRIEF_MIN_WINDOWS {
            return;
        }
        let brief = run.windows < PAUSE_MIN_WINDOWS;
        let cut = pause_cut(run.start, run.windows, self.window_len);
        let Some(open) = self.open.as_ref() else {
            // Sin unidad abierta la pausa no genera pieza: el audio anterior
            // a la confirmación de voz se descarta.
            return;
        };
        // Una pausa breve solo se tiene en cuenta con la unidad ya larga; si
        // no, su audio queda dentro de la pieza en curso.
        if brief && cut - open.own_start < ms_to_samples(BRIEF_MIN_UNIT_MS) {
            return;
        }
        let piece = PendingPiece {
            cut,
            pause_start: run.start,
            pause_end,
            brief,
            turn: false,
            due_to: pause_end + ms_to_samples(RIGHT_AUDIO_MS),
            piece_start: self.piece_start,
            unit_mode: open.mode,
        };
        self.past_cuts.push(cut);
        self.queue.push_back(piece);
        self.piece_start = cut.max(pause_end.saturating_sub(ms_to_samples(PRE_ROLL_MS)));
    }

    /// Aplica una pieza transcrita: quita el audio previo, reparte por la
    /// derecha, puede cerrar la unidad anterior por mayúscula y la suya por
    /// su clase y largo, y devuelve las unidades emitidas en orden.
    fn process_piece(
        &mut self,
        piece: &PendingPiece,
        from: u64,
        raw: Vec<WordTimestamp>,
    ) -> Vec<ClosedSegment> {
        if self.open.is_none() {
            // Defensivo: la pieza se enmendó con una unidad abierta y el
            // orden de la cola la mantiene abierta o reabierta al procesarla.
            self.open_unit(piece.piece_start, piece.unit_mode);
        }
        let aligned = self.align_left(from, raw);
        let kept = piece_words(aligned, piece.pause_start, piece.pause_end, piece.turn);
        self.history
            .push((piece.cut, kept.iter().map(|w| word_key(&w.word)).collect()));

        let mut emitted = Vec::new();
        // Fin de oración sin punto: la pieza anterior terminó sin clase y su
        // unidad no se cerró en ese corte; si esta empieza con mayúscula, la
        // unidad se cierra como oración en el corte anterior.
        if let Some(prev_cut) = self.unpunctuated {
            if let Some(first) = kept.first() {
                if starts_with_capital(&first.word) {
                    let (own_start, has_text) = {
                        let open = self.open.as_ref().expect("unidad abierta");
                        (open.own_start, !open.words.is_empty())
                    };
                    if prev_cut > own_start && has_text {
                        if let Some(closed) = self.close_unit(prev_cut, CutKind::Sentence) {
                            emitted.push(closed);
                        }
                        self.open_unit(prev_cut, self.mode);
                    }
                }
            }
        }

        let class = kept.last().and_then(|word| pause_class(&word.word));
        {
            let open = self.open.as_mut().expect("unidad abierta");
            open.words.extend(kept.iter().cloned());
        }
        let kept_empty = kept.is_empty();
        let length = piece.cut - self.open.as_ref().expect("unidad abierta").own_start;
        let kind = close_kind(
            piece.turn,
            piece.brief,
            class,
            length,
            self.clause_min_samples(),
        );
        if let Some(kind) = kind {
            if let Some(closed) = self.close_unit(piece.cut, kind) {
                emitted.push(closed);
            }
            if kind != CutKind::Natural {
                // Tras un cierre que no es fin de turno, la siguiente unidad
                // empieza exactamente en el corte y se abre de inmediato.
                self.open_unit(piece.cut, self.mode);
            }
        }
        self.unpunctuated = if kind.is_none() && class.is_none() && !kept_empty {
            Some(piece.cut)
        } else {
            None
        };
        emitted
    }

    /// Aplica la transcripción del corte de seguridad: conserva las palabras
    /// anteriores al punto elegido, lo anota como pieza en el historial y
    /// cierra la unidad con motivo de seguridad.
    fn process_safety(
        &mut self,
        piece_start: u64,
        from: u64,
        raw: Vec<WordTimestamp>,
    ) -> Vec<ClosedSegment> {
        let Some(open) = self.open.as_ref() else {
            return Vec::new();
        };
        let own_start = open.own_start;
        let probs = open.probs.clone();
        let aligned = self.align_left(from, raw);
        let (point, kept_count) =
            safety_point(&aligned, &probs, own_start, piece_start, self.last_end);
        let kept: Vec<WordTimestamp> = aligned.into_iter().take(kept_count).collect();
        self.history
            .push((point, kept.iter().map(|w| word_key(&w.word)).collect()));
        self.past_cuts.push(point);
        {
            let open = self.open.as_mut().expect("unidad abierta");
            open.words.extend(kept);
        }
        let emitted = self
            .close_unit(point, CutKind::Safety)
            .into_iter()
            .collect::<Vec<_>>();
        self.open_unit(point, self.mode);
        self.piece_start = point;
        self.unpunctuated = None;
        emitted
    }

    /// Aplica el último tramo al cerrar la entrada y cierra la unidad abierta
    /// con motivo de fin de entrada.
    fn process_final(&mut self, from: u64, raw: Vec<WordTimestamp>) -> Vec<ClosedSegment> {
        if self.open.is_none() {
            return Vec::new();
        }
        let aligned = self.align_left(from, raw);
        {
            let open = self.open.as_mut().expect("unidad abierta");
            open.words.extend(aligned);
        }
        self.close_unit(self.last_end, CutKind::End)
            .into_iter()
            .collect()
    }

    /// Siguiente paso tras procesar una decisión: lo emitido manda; si no se
    /// emitió nada, la pieza siguiente ya vencida, el tramo final al cerrar
    /// la entrada, o seguir.
    fn after_processing(&mut self, emitted: Vec<ClosedSegment>) -> Step {
        if !emitted.is_empty() {
            return Step::Closed(emitted);
        }
        if let Some(piece) = self
            .queue
            .pop_front_if(|piece| piece.due_to <= self.last_end)
        {
            return self.issue_piece(piece);
        }
        if self.finished {
            if let Some(step) = self.issue_next_piece() {
                return step;
            }
            if self.open.is_some() && self.piece_start < self.last_end {
                let from = self.window_from(self.piece_start);
                self.awaiting = Some(Awaiting::Final { from });
                return Step::Decide {
                    from,
                    to: self.last_end,
                };
            }
            return self.close_at_end();
        }
        Step::Continue
    }

    /// Cierra la unidad abierta al final de la entrada, si queda tramo sin
    /// transcribir ya resuelto; una unidad doblada sin palabras no se emite.
    fn close_at_end(&mut self) -> Step {
        if self.open.is_none() {
            return Step::Continue;
        }
        match self.close_unit(self.last_end, CutKind::End) {
            Some(segment) => Step::Closed(vec![segment]),
            None => Step::Continue,
        }
    }

    /// Saca la pieza más antigua de la cola y pide su tramo, recortado al
    /// audio recibido si la entrada ya terminó antes de su vencimiento.
    fn issue_next_piece(&mut self) -> Option<Step> {
        let piece = self.queue.pop_front()?;
        Some(self.issue_piece(piece))
    }

    fn issue_piece(&mut self, piece: PendingPiece) -> Step {
        let from = self.window_from(piece.piece_start);
        let to = self.window_to(piece.due_to.min(self.last_end), from);
        self.awaiting = Some(Awaiting::Piece { piece, from });
        Step::Decide { from, to }
    }

    /// Inicio del tramo de una pieza: un corte pasado (una pausa) elegido
    /// para que el tramo incluya al menos 1 s de voz antes de la pieza
    /// cuando la sesión ya la tiene. Empezar en una pausa deja cada pieza
    /// anterior completa dentro del tramo, que es lo que la alineación por
    /// texto supone al quitar el audio previo; empezar a mitad de una pieza
    /// dejaba el contexto cortado y la alineación se comía palabras buenas
    /// del comienzo de la pieza. Si ningún corte deja 1 s de voz previa (sin
    /// voz suficiente en la historia retenida), se usa el corte pasado más
    /// reciente que deja al menos 1 s de audio previo, como antes.
    fn window_from(&self, piece_start: u64) -> u64 {
        let limit = piece_start.saturating_sub(ms_to_samples(PRIOR_MIN_MS));
        let mut fallback: Option<u64> = None;
        for cut in self
            .past_cuts
            .iter()
            .rev()
            .copied()
            .filter(|cut| *cut <= limit)
        {
            if fallback.is_none() {
                fallback = Some(cut);
            }
            if self.voiced_samples_between(cut, piece_start) >= ms_to_samples(PRIOR_MIN_MS) {
                return cut;
            }
        }
        fallback.unwrap_or(0)
    }

    /// Muestras clasificadas como voz entre `from` y `to` sobre las ventanas
    /// recientes retenidas.
    fn voiced_samples_between(&self, from: u64, to: u64) -> u64 {
        self.recent_windows
            .iter()
            .filter(|(start, speech)| *speech && *start >= from && *start < to)
            .count() as u64
            * self.window_len
    }

    /// Fin del tramo de una pieza: el previsto, salvo si cae dentro de una
    /// racha de voz, caso en el que retrocede al inicio de esa racha. Nunca
    /// termina a mitad de una palabra si ya se recibió audio suficiente
    /// para saber dónde empezó la racha en curso.
    fn window_to(&self, planned_to: u64, from: u64) -> u64 {
        if planned_to <= from {
            return planned_to;
        }
        let last = planned_to - 1;
        if !self.window_voiced_at(last) {
            return planned_to;
        }
        match self.voiced_run_start_at_or_before(last) {
            Some(run_start) if run_start > from => run_start,
            _ => planned_to,
        }
    }

    /// Si la ventana que contiene `sample` está clasificada como voz.
    fn window_voiced_at(&self, sample: u64) -> bool {
        self.recent_windows
            .iter()
            .rev()
            .find(|(start, _)| *start <= sample)
            .map(|(start, speech)| *speech && sample < start + self.window_len)
            .unwrap_or(false)
    }

    /// Inicio de la racha de voz continua que contiene la última ventana de
    /// voz en o antes de `limit`, o `None` si no hubo voz hasta ahí.
    fn voiced_run_start_at_or_before(&self, limit: u64) -> Option<u64> {
        let mut index = self.recent_windows.len();
        while index > 0 {
            index -= 1;
            let (start, speech) = self.recent_windows[index];
            if start <= limit && speech {
                let mut run_start = start;
                while index > 0 {
                    let (prev_start, prev_speech) = self.recent_windows[index - 1];
                    if prev_speech && prev_start + self.window_len == run_start {
                        run_start = prev_start;
                        index -= 1;
                    } else {
                        break;
                    }
                }
                return Some(run_start);
            }
        }
        None
    }

    /// Quita las palabras del audio previo alineando por texto: se descarta
    /// el prefijo más corto de la transcripción que esté a mínima distancia
    /// de edición de las palabras ya conservadas de las piezas que cubre. La
    /// última descartada se oye ahora con lo que le sigue, y puede traer el
    /// signo que le faltaba.
    fn align_left(&mut self, from: u64, mut raw: Vec<WordTimestamp>) -> Vec<WordTimestamp> {
        let context: Vec<String> = self
            .history
            .iter()
            .filter(|(cut, _)| *cut > from)
            .flat_map(|(_, keys)| keys.iter().cloned())
            .collect();
        if context.is_empty() {
            return raw;
        }
        let keys: Vec<String> = raw.iter().map(|w| word_key(&w.word)).collect();
        let kept = raw.split_off(context_end(&context, &keys));
        if let Some(heard) = raw.last() {
            self.recover_sign(&heard.word);
        }
        kept
    }

    /// Añade a la última palabra de la unidad abierta el signo final con que
    /// se la vuelve a oír, si es la misma y no llevaba ninguno. Sin él, una
    /// oración terminada pasaría a la traducción como abierta.
    fn recover_sign(&mut self, heard: &str) {
        let last = self.open.as_mut().and_then(|open| open.words.last_mut());
        let Some(last) = last else { return };
        if pause_class(heard).is_some()
            && last.word.ends_with(char::is_alphanumeric)
            && same_word(&word_key(&last.word), &word_key(heard))
        {
            last.word.extend(heard.chars().last());
        }
    }

    fn clause_min_samples(&self) -> u64 {
        match self.input_language {
            InputLanguage::Es => ms_to_samples(CLAUSE_MIN_ES_MS),
            InputLanguage::En => ms_to_samples(CLAUSE_MIN_EN_MS),
        }
    }

    fn open_unit(&mut self, own_start: u64, mode: OutputMode) {
        let id = self.next_id;
        self.next_id += 1;
        self.open = Some(OpenUnit {
            id,
            own_start,
            mode,
            words: Vec::new(),
            probs: Vec::new(),
        });
    }

    /// Cierra la unidad abierta en `point`. Una unidad doblada sin palabras
    /// no se emite (su identificador queda sin usar); en modo original se
    /// emite aunque no tenga palabras, porque su audio se conserva.
    fn close_unit(&mut self, point: u64, cut: CutKind) -> Option<ClosedSegment> {
        let open = self.open.take().expect("solo se corta una unidad abierta");
        self.boundary = self.boundary.max(point);
        if open.mode != OutputMode::Original && open.words.is_empty() {
            return None;
        }
        let text = open
            .words
            .iter()
            .map(|w| w.word.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        Some(ClosedSegment {
            id: open.id,
            own_start: open.own_start,
            own_end: point,
            mode: open.mode,
            cut,
            text,
            words: open.words,
        })
    }

    fn record_probability(&mut self, start: u64, probability: f32) {
        if let Some(open) = self.open.as_mut() {
            open.probs.push((start, probability));
        }
    }
}

/// Corte de una pausa: en una racha entera, 2 ventanas tras su inicio; en
/// una breve, el centro de la racha.
fn pause_cut(run_start: u64, silence_windows: u32, window_len: u64) -> u64 {
    if silence_windows >= PAUSE_MIN_WINDOWS {
        run_start + (PAUSE_MIN_WINDOWS as u64 * window_len) / 2
    } else {
        run_start + (u64::from(silence_windows) * window_len) / 2
    }
}

/// Clase de una pausa según la puntuación de la última palabra conservada
/// de su pieza.
fn pause_class(word: &str) -> Option<CutKind> {
    if word.ends_with(['.', '?', '!']) {
        Some(CutKind::Sentence)
    } else if word.ends_with([',', ';', ':']) {
        Some(CutKind::Clause)
    } else {
        None
    }
}

/// Motivo de cierre de una unidad en el corte de su pieza, según la clase
/// de la pausa, si es breve o un fin de turno, y el largo de la unidad.
fn close_kind(
    turn: bool,
    brief: bool,
    class: Option<CutKind>,
    length_samples: u64,
    clause_min_samples: u64,
) -> Option<CutKind> {
    if turn {
        return Some(CutKind::Natural);
    }
    if class == Some(CutKind::Sentence) && length_samples >= ms_to_samples(SENTENCE_MIN_MS) {
        return Some(CutKind::Sentence);
    }
    if class == Some(CutKind::Clause) && length_samples >= clause_min_samples {
        return Some(CutKind::Clause);
    }
    if brief && class.is_some() {
        return class;
    }
    if length_samples >= ms_to_samples(SAFETY_PAUSE_MS) {
        return Some(CutKind::Safety);
    }
    None
}

/// Palabras que se conservan de una pieza alineada: por la derecha, solo
/// las que empiezan antes del inicio de la pausa, acotado a entre 200 y
/// 450 ms antes de su fin; en un fin de turno, todas, porque el tramo termina
/// en silencio.
fn piece_words(
    aligned: Vec<WordTimestamp>,
    pause_start: u64,
    pause_end: u64,
    turn: bool,
) -> Vec<WordTimestamp> {
    if turn {
        return aligned;
    }
    let margin = (pause_end - pause_start).clamp(
        ms_to_samples(RIGHT_SPLIT_MIN_MS),
        ms_to_samples(RIGHT_SPLIT_MAX_MS),
    );
    let boundary = (pause_end as f64 - margin as f64) / SAMPLE_RATE as f64;
    aligned
        .into_iter()
        .take_while(|word| word.start_sec < boundary)
        .collect()
}

/// Clave de una palabra para alinear por texto: su texto normalizado (en
/// minúsculas, sin tildes ni puntuación), con los tokens unidos por un
/// espacio.
fn word_key(word: &str) -> String {
    normalize_text(word)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// La misma palabra oída en dos ventanas: claves idénticas, o distancia de
/// edición por letras de a lo sumo un tercio de la más larga cuando esta
/// tiene al menos 4 letras. Absorbe que el reconocedor escriba distinto
/// una misma palabra en dos tramos.
fn same_word(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let longest = a.len().max(b.len());
    if longest < 4 {
        return false;
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            row[j] = (prev[j - 1] + usize::from(a[i - 1] != b[j - 1]))
                .min(prev[j] + 1)
                .min(row[j - 1] + 1);
        }
        prev = row;
    }
    3 * prev[b.len()] <= longest
}

/// Cuántas palabras iniciales de `hyp` corresponden a `context`: el menor
/// prefijo de `hyp` a distancia de edición mínima de `context` completo,
/// con la igualdad de [`same_word`]. Separa por texto las palabras del
/// audio previo, porque en una ventana con la pausa en el medio las
/// marcas de tiempo no son fiables para hacerlo.
fn context_end(context: &[String], hyp: &[String]) -> usize {
    let (n, m) = (context.len(), hyp.len());
    if n == 0 {
        return 0;
    }
    let mut prev: Vec<usize> = (0..=m).collect();
    for i in 1..=n {
        let mut row = vec![i; m + 1];
        for j in 1..=m {
            let sub = prev[j - 1] + usize::from(!same_word(&context[i - 1], &hyp[j - 1]));
            row[j] = sub.min(prev[j] + 1).min(row[j - 1] + 1);
        }
        prev = row;
    }
    (0..=m).min_by_key(|&j| (prev[j], j)).unwrap_or(0)
}

/// Si una palabra empieza con mayúscula, ignorando los signos iniciales
/// «¿ ¡ " «», salvo «I» o una palabra que empieza por «I'» (el pronombre
/// inglés siempre va en mayúscula y no abre oración).
fn starts_with_capital(word: &str) -> bool {
    let initial = word.trim_start_matches(['¿', '¡', '"', '«']).chars().next();
    initial.is_some_and(char::is_uppercase) && !(word == "I" || word.starts_with("I'"))
}

fn end_sample(word: &WordTimestamp) -> u64 {
    (word.end_sec * SAMPLE_RATE as f64) as u64
}

fn start_sample(word: &WordTimestamp) -> u64 {
    (word.start_sec * SAMPLE_RATE as f64) as u64
}

/// Punto y palabras conservadas del corte de seguridad: tras la última
/// palabra en «. ? !», si no tras la última en «, ; :», si no en la ventana
/// de menor probabilidad de voz dentro del hueco entre palabras más largo.
/// Nunca se parte una palabra. Devuelve el punto en muestras y cuántas
/// palabras alineadas quedan antes de él.
fn safety_point(
    words: &[WordTimestamp],
    probs: &[(u64, f32)],
    own_start: u64,
    piece_start: u64,
    last_end: u64,
) -> (u64, usize) {
    let punctuated = |ending: &[char]| words.iter().rposition(|word| word.word.ends_with(ending));
    let (point, kept_count) = if let Some(index) = punctuated(&['.', '?', '!']) {
        (end_sample(&words[index]), index + 1)
    } else if let Some(index) = punctuated(&[',', ';', ':']) {
        (end_sample(&words[index]), index + 1)
    } else if words.len() >= 2 {
        // Hueco más largo entre dos palabras consecutivas; en empate, el
        // primero. El corte cae en la ventana de menor voz del hueco, o en
        // el centro del hueco si ninguna ventana cae dentro.
        let mut best = 0usize;
        let mut best_gap = 0.0f64;
        for i in 0..words.len() - 1 {
            let gap = words[i + 1].start_sec - words[i].end_sec;
            if gap > best_gap {
                best_gap = gap;
                best = i;
            }
        }
        let lo = end_sample(&words[best]);
        let hi = start_sample(&words[best + 1]);
        let point = probs
            .iter()
            .filter(|(start, _)| *start >= lo && *start < hi)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or((lo + hi) / 2, |(start, _)| *start);
        (point, best + 1)
    } else if let Some(word) = words.first() {
        (end_sample(word), 1)
    } else {
        (own_start + ms_to_samples(SAFETY_CAP_MS), 0)
    };
    let lo = (own_start + 1).max(piece_start.min(last_end));
    (point.clamp(lo.min(last_end), last_end), kept_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    const WINDOW: u64 = 512;
    const SPEECH: f32 = 0.9;
    const SILENCE: f32 = 0.1;

    fn word(text: &str, start_sec: f64, end_sec: f64) -> WordTimestamp {
        WordTimestamp {
            word: text.to_string(),
            start_sec,
            end_sec,
        }
    }

    /// Alimenta el segmentador ventana a ventana y responde cada decisión
    /// con el guion, en orden. Recuerda los tramos pedidos y las unidades
    /// cerradas por paso.
    struct Harness {
        segmenter: AudioSegmenter,
        next_start: u64,
        closed: Vec<ClosedSegment>,
        closed_steps: Vec<Vec<ClosedSegment>>,
        decisions: Vec<(u64, u64)>,
        script: VecDeque<Result<Vec<WordTimestamp>, ()>>,
    }

    impl Harness {
        fn new(mode: OutputMode, input: InputLanguage) -> Self {
            Self {
                segmenter: AudioSegmenter::new(WINDOW as usize, mode, input),
                next_start: 0,
                closed: Vec::new(),
                closed_steps: Vec::new(),
                decisions: Vec::new(),
                script: VecDeque::new(),
            }
        }

        fn respond(&mut self, words: Vec<WordTimestamp>) {
            self.script.push_back(Ok(words));
        }

        fn respond_fail(&mut self) {
            self.script.push_back(Err(()));
        }

        fn settle(&mut self, step: Step) -> Step {
            let mut step = step;
            loop {
                match step {
                    Step::Decide { from, to } => {
                        self.decisions.push((from, to));
                        assert!(
                            to - from <= self.segmenter.max_span_samples(),
                            "el tramo {from}..{to} supera el máximo retenido"
                        );
                        step = match self.script.pop_front().unwrap_or_else(|| Ok(Vec::new())) {
                            Ok(words) => self.segmenter.decide(words),
                            Err(()) => self.segmenter.decide_failed(),
                        };
                    }
                    Step::Closed(units) => {
                        self.closed_steps.push(units.clone());
                        self.closed.extend(units);
                        return Step::Closed(Vec::new());
                    }
                    Step::Continue => return Step::Continue,
                }
            }
        }

        fn feed(&mut self, probability: f32, windows: usize) {
            for _ in 0..windows {
                let step = self.segmenter.push_window(probability, self.next_start);
                self.settle(step);
                self.next_start += WINDOW;
            }
        }

        fn feed_with(&mut self, probability: impl Fn(usize) -> f32, windows: usize) {
            for _ in 0..windows {
                let index = (self.next_start / WINDOW) as usize;
                let step = self
                    .segmenter
                    .push_window(probability(index), self.next_start);
                self.settle(step);
                self.next_start += WINDOW;
            }
        }

        fn drain_finish(&mut self) {
            loop {
                let step = self.segmenter.finish();
                let step = self.settle(step);
                if step == Step::Continue {
                    return;
                }
            }
        }
    }

    #[test]
    fn pause_cut_matches_the_numeric_example() {
        // Una racha que empieza en la muestra 32 000 tiene su corte en la
        // 33 024 (dos ventanas después), y una breve de 3 ventanas, en su
        // centro.
        assert_eq!(pause_cut(32_000, 4, WINDOW), 33_024);
        assert_eq!(pause_cut(32_000, 5, WINDOW), 33_024);
        assert_eq!(pause_cut(32_000, 3, WINDOW), 32_000 + 768);
        assert_eq!(pause_cut(32_000, 2, WINDOW), 32_000 + 512);
    }

    #[test]
    fn right_split_keeps_words_before_the_boundary() {
        // Fin de la pausa en 2,08 s en todos los casos. Con una pausa de
        // 128 ms, la última palabra anterior empieza a menos de 450 ms de ese
        // fin y se conserva, con el punto que cierra la oración. Con una de
        // 544 ms, la palabra que empieza 305 ms antes del fin es ya la que
        // vuelve, porque la voz había parado, y pasa a la pieza siguiente. En
        // un fin de turno se conserva todo.
        let pause_end = 33_280;
        let kept_texts = |words: &[WordTimestamp], pause_ms: u64, turn: bool| -> Vec<String> {
            let pause_start = pause_end - ms_to_samples(pause_ms);
            piece_words(words.to_vec(), pause_start, pause_end, turn)
                .into_iter()
                .map(|w| w.word)
                .collect()
        };
        let short = [
            word("los", 1.5, 1.66),
            word("días.", 1.68, 2.4),
            word("Luego", 1.9, 2.5),
        ];
        assert_eq!(kept_texts(&short, 128, false), ["los", "días."]);
        let long = [
            word("buen", 1.1, 1.3),
            word("día.", 1.35, 1.7),
            word("Mi", 1.775, 2.1),
        ];
        assert_eq!(kept_texts(&long, 544, false), ["buen", "día."]);
        assert_eq!(kept_texts(&long, 544, true).len(), 3);
    }

    #[test]
    fn left_alignment_skips_the_prior_audio_by_text() {
        // El contexto ya conservado es «bacille»; la ventana siguiente lo
        // trae escrito «basile» y debe saltarlo igual, sin duplicarlo.
        let context = vec!["bacille".to_string()];
        let hyp = vec!["basile".to_string(), "nueva".to_string()];
        assert_eq!(context_end(&context, &hyp), 1);
        assert!(same_word("bacille", "basile"));
        assert!(!same_word("hola", "mundo"));
        assert!(!same_word("pan", "pez"));
        assert_eq!(context_end(&[], &hyp), 0);
        assert_eq!(context_end(&context, &[]), 0);
        // El tramo puede empezar a mitad de la pieza anterior, en cuyo caso
        // solo trae su cola: se salta hasta la última palabra del contexto
        // y se conserva lo que sigue.
        let context: Vec<String> = [
            "soy",
            "ingeniero",
            "de",
            "software",
            "con",
            "mas",
            "de",
            "cinco",
            "anos",
            "de",
            "experiencia",
            "tanto",
            "en",
            "el",
            "analisis",
        ]
        .iter()
        .map(|w| w.to_string())
        .collect();
        let hyp: Vec<String> = [
            "tanto",
            "en",
            "el",
            "analisis",
            "diseno",
            "e",
            "implementacion",
        ]
        .iter()
        .map(|w| w.to_string())
        .collect();
        assert_eq!(context_end(&context, &hyp), 4);
    }

    #[test]
    fn capital_detection_ignores_opening_signs_and_the_pronoun() {
        assert!(starts_with_capital("Sigue"));
        assert!(starts_with_capital("¿Cómo"));
        assert!(starts_with_capital("«Hola"));
        assert!(starts_with_capital("\"Hola"));
        assert!(starts_with_capital("Importantly"));
        assert!(!starts_with_capital("sigue"));
        assert!(!starts_with_capital("I"));
        assert!(!starts_with_capital("I'm"));
        assert!(!starts_with_capital(""));
    }

    #[test]
    fn pause_class_reads_the_final_punctuation() {
        assert_eq!(pause_class("fin."), Some(CutKind::Sentence));
        assert_eq!(pause_class("fin?"), Some(CutKind::Sentence));
        assert_eq!(pause_class("fin!"), Some(CutKind::Sentence));
        assert_eq!(pause_class("fin,"), Some(CutKind::Clause));
        assert_eq!(pause_class("fin;"), Some(CutKind::Clause));
        assert_eq!(pause_class("fin:"), Some(CutKind::Clause));
        assert_eq!(pause_class("fin"), None);
        assert_eq!(pause_class(""), None);
    }

    #[test]
    fn close_kind_applies_each_threshold() {
        let es_clause = ms_to_samples(CLAUSE_MIN_ES_MS);
        let en_clause = ms_to_samples(CLAUSE_MIN_EN_MS);
        // Fin de turno: siempre, sin clase y sin largo.
        assert_eq!(
            close_kind(true, false, None, 0, es_clause),
            Some(CutKind::Natural)
        );
        // Oración desde 2 s.
        assert_eq!(
            close_kind(
                false,
                false,
                Some(CutKind::Sentence),
                ms_to_samples(1_999),
                es_clause
            ),
            None
        );
        assert_eq!(
            close_kind(
                false,
                false,
                Some(CutKind::Sentence),
                ms_to_samples(2_000),
                es_clause
            ),
            Some(CutKind::Sentence)
        );
        // Cláusula desde 2,5 s con entrada en español y desde 3 s en inglés.
        assert_eq!(
            close_kind(
                false,
                false,
                Some(CutKind::Clause),
                ms_to_samples(2_499),
                es_clause
            ),
            None
        );
        assert_eq!(
            close_kind(
                false,
                false,
                Some(CutKind::Clause),
                ms_to_samples(2_500),
                es_clause
            ),
            Some(CutKind::Clause)
        );
        assert_eq!(
            close_kind(
                false,
                false,
                Some(CutKind::Clause),
                ms_to_samples(2_500),
                en_clause
            ),
            None
        );
        assert_eq!(
            close_kind(
                false,
                false,
                Some(CutKind::Clause),
                ms_to_samples(3_000),
                en_clause
            ),
            Some(CutKind::Clause)
        );
        // Sin clase solo corta la seguridad de los 14 s.
        assert_eq!(
            close_kind(false, false, None, ms_to_samples(13_999), es_clause),
            None
        );
        assert_eq!(
            close_kind(false, false, None, ms_to_samples(14_000), es_clause),
            Some(CutKind::Safety)
        );
        // Una pausa breve con clase y la unidad ya larga cierra por su clase.
        assert_eq!(
            close_kind(
                false,
                true,
                Some(CutKind::Clause),
                ms_to_samples(8_000),
                es_clause
            ),
            Some(CutKind::Clause)
        );
    }

    #[test]
    fn sentence_pause_closes_and_the_next_unit_starts_at_the_cut() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![
            word("Hola", 0.2, 1.0),
            word("mundo.", 1.1, 2.1),
            word("Sigue", 2.35, 2.8),
        ]);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.decisions.len(), 1);
        assert_eq!(harness.closed.len(), 1);
        let segment = harness.closed[0].clone();
        assert_eq!(segment.cut, CutKind::Sentence);
        // Corte a 2 ventanas del inicio de la racha (muestra 35 840).
        assert_eq!(segment.own_end, 35_840 + 1_024);
        assert_eq!(segment.text, "Hola mundo.");
        // La siguiente unidad se abre exactamente en el corte.
        harness.respond(vec![word("Sigue", 2.5, 3.0)]);
        harness.feed(SILENCE, 40);
        assert_eq!(harness.closed.len(), 2);
        let next = &harness.closed[1];
        assert_eq!(next.own_start, segment.own_end);
        assert_eq!(next.cut, CutKind::Natural);
    }

    #[test]
    fn clause_pause_closes_only_past_its_input_language_minimum() {
        // Misma geometría (2,784 s de unidad) en los dos idiomas de entrada:
        // cierra en cláusula con entrada en español y no con entrada en
        // inglés.
        for (input, closes) in [(InputLanguage::Es, true), (InputLanguage::En, false)] {
            let mut harness = Harness::new(OutputMode::Es, input);
            harness.respond(vec![
                word("Hola", 0.2, 1.0),
                word("mundo,", 1.1, 2.6),
                word("sigue", 2.8, 3.2),
            ]);
            harness.feed(SPEECH, 85);
            harness.feed(SILENCE, 5);
            harness.feed(SPEECH, 30);
            assert_eq!(harness.decisions.len(), 1, "entrada {input:?}");
            if closes {
                assert_eq!(harness.closed.len(), 1, "entrada {input:?}");
                assert_eq!(harness.closed[0].cut, CutKind::Clause);
                assert_eq!(harness.closed[0].text, "Hola mundo,");
            } else {
                assert!(harness.closed.is_empty(), "entrada {input:?}");
            }
        }
    }

    #[test]
    fn brief_pause_is_ignored_until_the_unit_reaches_eight_seconds() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        // Pausa breve (3 ventanas) con la unidad en 1,92 s: se ignora, sin
        // decisión y sin pieza.
        harness.feed(SPEECH, 60);
        harness.feed(SILENCE, 3);
        harness.feed(SPEECH, 30);
        assert!(harness.decisions.is_empty());
        assert!(harness.closed.is_empty());

        // Otra vez en reposo: tras 8 s, la misma pausa breve sí se tiene en
        // cuenta y su pieza cierra por oración.
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![
            word("Hola", 0.2, 4.0),
            word("mundo.", 7.5, 8.2),
            word("Sigue", 8.35, 8.8),
        ]);
        harness.feed(SPEECH, 260);
        harness.feed(SILENCE, 3);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.decisions.len(), 1);
        assert_eq!(harness.closed.len(), 1);
        assert_eq!(harness.closed[0].cut, CutKind::Sentence);
        assert_eq!(harness.closed[0].own_end, 260 * WINDOW + 768);
    }

    #[test]
    fn turn_pause_transcribes_at_one_second_without_duplicating_on_return() {
        let mut harness = Harness::new(OutputMode::Es, InputLanguage::Es);
        harness.respond(vec![word("Hola", 0.2, 0.9), word("mundo", 1.0, 1.25)]);
        harness.respond(vec![word("Adiós.", 2.6, 3.0)]);
        harness.feed(SPEECH, 40);
        harness.feed(SILENCE, 40);
        // La decisión llega en la ventana 32 de la racha, sin esperar la voz.
        assert_eq!(harness.decisions.len(), 1);
        assert_eq!(harness.closed.len(), 1);
        let first = harness.closed[0].clone();
        assert_eq!(first.cut, CutKind::Natural);
        assert_eq!(first.own_end, 40 * WINDOW + 1_024);
        assert_eq!(first.text, "Hola mundo");

        // Al volver la voz no se enmienda otra pieza de la misma racha, y la
        // unidad siguiente abre 200 ms antes de la voz, nunca antes del corte.
        harness.feed(SPEECH, 40);
        assert_eq!(harness.decisions.len(), 1);
        harness.feed(SILENCE, 40);
        assert_eq!(harness.decisions.len(), 2);
        assert_eq!(harness.closed.len(), 2);
        let second = &harness.closed[1];
        assert_eq!(second.cut, CutKind::Natural);
        assert_eq!(second.own_start, 80 * WINDOW - ms_to_samples(PRE_ROLL_MS));
        assert!(second.own_start >= first.own_end);
    }

    #[test]
    fn queued_pieces_are_transcribed_in_order_with_prior_voice_audio() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![word("uno", 0.5, 1.5)]);
        harness.respond(vec![word("uno", 0.5, 1.5), word("dos", 1.6, 2.2)]);
        harness.respond(vec![word("dos", 1.6, 2.2), word("tres.", 3.4, 4.6)]);
        // Tres piezas seguidas separadas por pausas de 5 ventanas, con
        // ráfagas cortas entre la primera y la segunda: la segunda pieza se
        // enmenda antes de transcribirse la primera.
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.decisions.len(), 3);
        // La tercera ventana arranca en el primer corte (36864): el corte
        // pasado más reciente que deja al menos 1 s de voz antes de su
        // pieza, empezando en una pausa como supone la alineación.
        assert_eq!(harness.decisions[0].0, 0);
        assert_eq!(harness.decisions[1].0, 0);
        assert_eq!(harness.decisions[2].0, 70 * WINDOW + 1_024);
        assert_eq!(harness.closed.len(), 1);
        assert_eq!(harness.closed[0].text, "uno dos tres.");
        assert_eq!(harness.closed[0].cut, CutKind::Sentence);
    }

    #[test]
    fn window_starts_at_pause_cut_with_prior_voice_and_ends_on_voice_runs() {
        // Tres ráfagas de voz separadas por pausas. La primera pieza llega
        // hasta el inicio de la segunda ráfaga: su fin previsto caía dentro
        // de ella y retrocede a su inicio. La segunda pieza empieza en el
        // corte de la única pausa anterior que deja 1 s de voz antes de
        // ella, y termina igual, al inicio de la tercera ráfaga.
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.feed(SPEECH, 100);
        harness.feed(SILENCE, 10);
        harness.feed(SPEECH, 100);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.decisions.len(), 2);
        assert_eq!(harness.decisions[0], (0, 110 * WINDOW));
        // La segunda pieza empieza tras el fin de la pausa menos 200 ms
        // (53120); el único corte que deja 1 s de audio previo es el 0, y
        // la primera ráfaga aporta 100 ventanas de voz dentro del tramo.
        assert_eq!(harness.decisions[1], (0, 215 * WINDOW));
    }

    #[test]
    fn detected_wording_is_not_duplicated_across_pieces() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![word("Hola", 0.2, 1.0), word("bacille.", 1.1, 2.1)]);
        harness.respond(vec![word("basile", 1.1, 2.0), word("nueva.", 4.5, 4.9)]);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.closed.len(), 1);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.decisions.len(), 2);
        assert_eq!(harness.closed.len(), 2);
        assert_eq!(harness.closed[1].text, "nueva.");
    }

    #[test]
    fn capital_opens_a_sentence_close_and_can_close_twice_in_one_step() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![word("hola", 0.5, 1.5), word("mundo", 1.6, 2.2)]);
        harness.respond(vec![
            word("hola", 0.5, 1.5),
            word("mundo", 1.6, 2.2),
            word("Sigue", 2.3, 2.9),
            word("aquí.", 3.4, 4.2),
        ]);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.closed.len(), 2);
        // Un solo paso entregó las dos unidades, en orden.
        assert!(harness.closed_steps.iter().any(|units| units.len() == 2));
        assert_eq!(harness.closed[0].cut, CutKind::Sentence);
        assert_eq!(harness.closed[0].own_end, 70 * WINDOW + 1_024);
        assert_eq!(harness.closed[0].text, "hola mundo");
        assert_eq!(harness.closed[1].own_start, harness.closed[0].own_end);
        assert_eq!(harness.closed[1].cut, CutKind::Sentence);
        assert_eq!(harness.closed[1].text, "Sigue aquí.");
    }

    /// La pieza siguiente vuelve a oír la última palabra de la unidad con lo
    /// que viene detrás: si ahora lleva signo, la unidad se cierra con él. Sin
    /// ese signo, la traducción daría la oración por abierta.
    #[test]
    fn capital_close_keeps_the_sign_heard_with_the_next_piece() {
        for (heard, expected) in [
            ("mundo.", "hola mundo."),
            ("mundo,", "hola mundo,"),
            ("mundo", "hola mundo"),
        ] {
            let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
            harness.respond(vec![word("hola", 0.5, 1.5), word("mundo", 1.6, 2.2)]);
            harness.respond(vec![
                word("hola", 0.5, 1.5),
                word(heard, 1.6, 2.2),
                word("Sigue", 2.3, 2.9),
                word("aquí.", 3.4, 4.2),
            ]);
            harness.feed(SPEECH, 70);
            harness.feed(SILENCE, 5);
            harness.feed(SPEECH, 70);
            harness.feed(SILENCE, 5);
            harness.feed(SPEECH, 30);
            assert_eq!(harness.closed[0].text, expected);
            assert_eq!(harness.closed[0].words.last().unwrap().word, heard);
            assert_eq!(harness.closed[1].text, "Sigue aquí.");
        }
    }

    /// El signo se recupera también cuando la unidad no se cierra ahí, como
    /// ante «I», que no abre oración. Solo lo recibe la palabra que lo llevaba.
    #[test]
    fn a_later_sign_reaches_only_its_own_word_inside_the_unit() {
        for (second, expected) in [
            (["hola", "mundo.", "I", "went."], "hola mundo. I went."),
            (
                ["hola,", "rotundo", "I", "went."],
                "hola mundo rotundo I went.",
            ),
        ] {
            let mut harness = Harness::new(OutputMode::Es, InputLanguage::En);
            harness.respond(vec![word("hola", 0.5, 1.5), word("mundo", 1.6, 2.2)]);
            harness.respond(
                second
                    .iter()
                    .zip([0.5, 1.6, 2.4, 2.8])
                    .map(|(text, start)| word(text, start, start + 0.3))
                    .collect(),
            );
            harness.feed(SPEECH, 70);
            harness.feed(SILENCE, 5);
            harness.feed(SPEECH, 30);
            harness.drain_finish();
            assert_eq!(harness.closed.len(), 1);
            assert_eq!(harness.closed[0].cut, CutKind::End);
            assert_eq!(harness.closed[0].text, expected);
        }
    }

    #[test]
    fn safety_cap_prefers_the_last_sentence_word() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![
            word("uno", 0.5, 5.0),
            word("fin.", 5.0, 6.0),
            word("sigue", 10.0, 15.0),
            word("mas", 16.0, 19.0),
        ]);
        harness.respond(vec![
            word("uno", 0.5, 5.0),
            word("fin.", 5.0, 6.0),
            word("nuevo.", 20.5, 21.0),
        ]);
        harness.feed(SPEECH, 630);
        assert_eq!(harness.closed.len(), 1);
        let segment = &harness.closed[0];
        assert_eq!(segment.cut, CutKind::Safety);
        assert_eq!(segment.own_end, 6 * SAMPLE_RATE);
        assert_eq!(segment.text, "uno fin.");
        harness.drain_finish();
        assert_eq!(harness.closed.len(), 2);
        assert_eq!(harness.closed[1].own_start, 6 * SAMPLE_RATE);
        assert_eq!(harness.closed[1].text, "nuevo.");
        assert_eq!(harness.closed[1].cut, CutKind::End);
    }

    #[test]
    fn safety_cap_falls_back_to_the_last_clause_word() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![
            word("uno", 0.5, 5.0),
            word("fin,", 5.0, 6.0),
            word("sigue", 10.0, 19.0),
        ]);
        harness.feed(SPEECH, 630);
        assert_eq!(harness.closed.len(), 1);
        assert_eq!(harness.closed[0].cut, CutKind::Safety);
        assert_eq!(harness.closed[0].own_end, 6 * SAMPLE_RATE);
        assert_eq!(harness.closed[0].text, "uno fin,");
    }

    #[test]
    fn safety_cap_uses_the_quietest_window_in_the_widest_gap() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![
            word("uno", 1.0, 2.0),
            word("dos", 5.0, 6.0),
            word("tres", 10.0, 19.0),
        ]);
        // Una sola ventana de no-voz en el hueco mayor (6–10 s), en la
        // muestra 128 000: el corte cae ahí y conserva hasta «dos».
        harness.feed_with(
            |index| {
                if index == 250 {
                    SILENCE
                } else {
                    SPEECH
                }
            },
            630,
        );
        assert_eq!(harness.closed.len(), 1);
        assert_eq!(harness.closed[0].cut, CutKind::Safety);
        assert_eq!(harness.closed[0].own_end, 250 * WINDOW);
        assert_eq!(harness.closed[0].text, "uno dos");
    }

    #[test]
    fn empty_unit_is_not_emitted_when_dubbed_but_is_in_original() {
        let mut dubbed = Harness::new(OutputMode::En, InputLanguage::Es);
        dubbed.respond(Vec::new());
        dubbed.respond(Vec::new());
        dubbed.feed(SPEECH, 40);
        dubbed.feed(SILENCE, 40);
        assert_eq!(dubbed.decisions.len(), 1);
        assert!(dubbed.closed.is_empty());
        dubbed.feed(SPEECH, 40);
        dubbed.feed(SILENCE, 40);
        assert!(dubbed.closed.is_empty());
        // Los identificadores de las unidades vacías quedan sin usar.
        assert_eq!(dubbed.segmenter.next_segment_id(), 2);

        let mut original = Harness::new(OutputMode::Original, InputLanguage::Es);
        original.respond(Vec::new());
        original.feed(SPEECH, 40);
        original.feed(SILENCE, 40);
        assert_eq!(original.closed.len(), 1);
        assert_eq!(original.closed[0].text, "");
        assert_eq!(original.closed[0].cut, CutKind::Natural);
    }

    #[test]
    fn mode_request_applies_from_the_next_unit() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![word("Hola", 0.2, 1.0), word("mundo.", 1.1, 2.1)]);
        harness.respond(vec![word("Adiós.", 2.6, 3.0)]);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 10);
        harness.segmenter.request_mode(OutputMode::Es);
        assert_eq!(harness.segmenter.next_segment_id(), 1);
        harness.feed(SPEECH, 20);
        harness.feed(SILENCE, 40);
        let modes: Vec<OutputMode> = harness.closed.iter().map(|s| s.mode).collect();
        assert_eq!(modes, vec![OutputMode::En, OutputMode::Es]);
    }

    #[test]
    fn finish_drains_queued_pieces_then_closes_at_the_end() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond(vec![word("Hola", 0.2, 1.0), word("mundo.", 1.1, 2.1)]);
        harness.respond(vec![
            word("Hola", 0.2, 1.0),
            word("mundo.", 1.1, 2.1),
            word("sigue.", 2.5, 2.7),
        ]);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 10);
        // La pieza está en cola pero aún no venció: el fin de la entrada la
        // transcribe igual y después pide el tramo que queda.
        assert!(harness.decisions.is_empty());
        harness.drain_finish();
        assert_eq!(harness.decisions.len(), 2);
        assert_eq!(harness.closed.len(), 2);
        assert_eq!(harness.closed[0].cut, CutKind::Sentence);
        assert_eq!(harness.closed[1].cut, CutKind::End);
        assert_eq!(harness.closed[1].own_start, harness.closed[0].own_end);
        assert_eq!(harness.closed[1].text, "sigue.");
    }

    #[test]
    fn failed_piece_adds_no_words_and_the_unit_continues() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.respond_fail();
        harness.respond(vec![word("Hola.", 2.6, 3.0)]);
        harness.feed(SPEECH, 70);
        harness.feed(SILENCE, 5);
        harness.feed(SPEECH, 30);
        assert_eq!(harness.decisions.len(), 1);
        assert!(harness.closed.is_empty());
        harness.feed(SILENCE, 40);
        assert_eq!(harness.decisions.len(), 2);
        assert_eq!(harness.closed.len(), 1);
        assert_eq!(harness.closed[0].cut, CutKind::Natural);
        assert_eq!(harness.closed[0].text, "Hola.");
    }

    #[test]
    fn short_speech_burst_never_opens_a_unit() {
        let mut harness = Harness::new(OutputMode::En, InputLanguage::Es);
        harness.feed(SPEECH, 2);
        harness.feed(SILENCE, 20);
        harness.drain_finish();
        assert!(harness.decisions.is_empty());
        assert!(harness.closed.is_empty());
        assert_eq!(harness.segmenter.next_segment_id(), 0);
    }

    #[test]
    fn max_span_covers_the_longest_possible_transcription() {
        let segmenter = AudioSegmenter::new(WINDOW as usize, OutputMode::En, InputLanguage::Es);
        assert!(segmenter.max_span_samples() >= ms_to_samples(RETAIN_MS));
    }
}
