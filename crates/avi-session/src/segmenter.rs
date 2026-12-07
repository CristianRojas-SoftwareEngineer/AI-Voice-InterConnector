// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Segmentador de audio por ventanas de actividad vocal.
//!
//! Recibe la probabilidad de voz de ventanas consecutivas y entrega segmentos
//! acotados. Todas las posiciones son índices de muestra a 16 kHz desde el inicio
//! de la sesión y todos los contadores avanzan según las muestras de cada
//! ventana, no según el número ni el ritmo de las llamadas. El segmentador no
//! guarda audio: solo decide intervalos, y el audio se conserva íntegro en la
//! grabación original aunque el detector lo clasifique como no habla.
//!
//! Cada segmento distingue su intervalo propio, `[own_start, own_end)`, que no se
//! solapa con el de ningún otro segmento, del audio adicional que se envía al
//! reconocedor como contexto, desde `context_start`.

use crate::events::OutputMode;

/// Frecuencia de muestreo del audio que recibe el segmentador.
pub const SAMPLE_RATE: u64 = 16_000;

/// Probabilidad mínima, inclusive, con que una ventana se clasifica como habla.
pub const SPEECH_THRESHOLD: f32 = 0.5;
/// Habla consecutiva que confirma el inicio de un segmento.
pub const START_CONFIRM_MS: u64 = 100;
/// Audio previo al inicio del habla que se incluye en el segmento.
pub const PRE_ROLL_MS: u64 = 200;
/// Silencio consecutivo que cierra un segmento. Medido sobre habla continua, la
/// pausa mediana ronda los 336 ms en voz sintetizada y los 352 ms en voz real, y
/// solo un 38 % de las pausas llega a 400 ms: con ese umbral el segmentador
/// atravesaba la mayoría de las pausas y acababa cortando por agotamiento. Con
/// 300 ms los cortes forzados de cinco minutos y medio bajan de 60 a 43, y con
/// el máximo de abajo, a 7.
pub const CLOSE_SILENCE_MS: u64 = 300;
/// Duración máxima de un segmento antes de un corte forzado. Un máximo corto
/// obliga a partir palabras, y la palabra partida es lo que se pierde al rehacer
/// la costura: con 5 s caían 7 cortes dentro de habla y se perdían 46 palabras de
/// 968 en cinco minutos y medio; con 12 s no cae ninguno dentro de habla.
pub const MAX_SEGMENT_MS: u64 = 12_000;
/// Audio compartido como contexto con el segmento siguiente a un corte forzado.
pub const FORCED_CUT_OVERLAP_MS: u64 = 1_000;

fn ms_to_samples(ms: u64) -> u64 {
    ms * SAMPLE_RATE / 1_000
}

/// Parámetros del segmentador, en muestras a 16 kHz salvo el umbral.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SegmenterParams {
    pub threshold: f32,
    pub start_confirm_samples: u64,
    pub pre_roll_samples: u64,
    pub close_silence_samples: u64,
    pub max_segment_samples: u64,
    pub overlap_samples: u64,
}

impl Default for SegmenterParams {
    fn default() -> Self {
        Self {
            threshold: SPEECH_THRESHOLD,
            start_confirm_samples: ms_to_samples(START_CONFIRM_MS),
            pre_roll_samples: ms_to_samples(PRE_ROLL_MS),
            close_silence_samples: ms_to_samples(CLOSE_SILENCE_MS),
            max_segment_samples: ms_to_samples(MAX_SEGMENT_MS),
            overlap_samples: ms_to_samples(FORCED_CUT_OVERLAP_MS),
        }
    }
}

/// Segmento cerrado, listo para el procesamiento. Se entrega una sola vez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClosedSegment {
    /// Identificador creciente, desde 0, asignado al abrir el segmento.
    pub id: u32,
    /// Inicio del intervalo propio.
    pub own_start: u64,
    /// Fin exclusivo del intervalo propio.
    pub own_end: u64,
    /// Inicio del audio que se envía al reconocedor: igual a `own_start`, salvo
    /// tras un corte forzado, donde incluye el solape con el segmento anterior.
    pub context_start: u64,
    /// Modo de salida vigente cuando se abrió el segmento.
    pub mode: OutputMode,
    /// El segmento terminó por alcanzar el máximo, no por un silencio ni por el
    /// fin de la entrada.
    pub forced_cut: bool,
}

/// Segmento abierto y los contadores de su silencio y de su habla reciente.
struct OpenSegment {
    id: u32,
    own_start: u64,
    context_start: u64,
    mode: OutputMode,
    /// Inicio del silencio consecutivo en curso.
    silence_start: Option<u64>,
    /// Último silencio observado, en curso o ya terminado: candidato de corte.
    last_silence: Option<(u64, u64)>,
    /// Inicio del habla consecutiva en curso.
    speech_start: Option<u64>,
}

enum State {
    /// Sin segmento abierto; `run_start` es el inicio del habla consecutiva aún
    /// sin confirmar.
    Idle {
        run_start: Option<u64>,
    },
    Open(OpenSegment),
}

/// Segmentador de audio. Distinto de `avi_core::engine::Segmenter`, que divide
/// texto.
pub struct AudioSegmenter {
    params: SegmenterParams,
    window_len: u64,
    state: State,
    next_id: u32,
    /// Modo asignado al próximo segmento que se abra.
    mode: OutputMode,
    /// Fin del intervalo propio del último segmento: ningún inicio queda antes.
    boundary: u64,
    /// Inicio del intervalo propio del último segmento.
    last_own_start: u64,
    /// El último segmento terminó en corte forzado y el siguiente lleva contexto.
    after_forced_cut: bool,
    /// Fin de la última ventana recibida.
    last_end: u64,
}

impl AudioSegmenter {
    /// Crea un segmentador para ventanas de `window_len` muestras a 16 kHz y
    /// con el modo de salida inicial indicado.
    pub fn new(params: SegmenterParams, window_len: usize, initial_mode: OutputMode) -> Self {
        Self {
            params,
            window_len: window_len as u64,
            state: State::Idle { run_start: None },
            next_id: 0,
            mode: initial_mode,
            boundary: 0,
            last_own_start: 0,
            after_forced_cut: false,
            last_end: 0,
        }
    }

    /// Solicita un modo de salida. Se aplica al siguiente segmento que se abra,
    /// no al que esté abierto, y si hay varias solicitudes antes de ese límite
    /// gana la última.
    pub fn request_mode(&mut self, mode: OutputMode) {
        self.mode = mode;
    }

    /// Identificador que recibirá el próximo segmento que se abra, y por tanto
    /// el primero al que se aplica un modo solicitado ahora.
    pub fn next_segment_id(&self) -> u32 {
        self.next_id
    }

    /// Muestras que puede abarcar un segmento, desde su contexto hasta el fin de
    /// la ventana que lo cierra. Un segmento dura como mucho el máximo; su
    /// contexto retrocede el solape cuando viene de un corte forzado; y la
    /// ventana que dispara el cierre puede empezar antes del máximo y terminar
    /// después. Quien conserve audio para extraer segmentos ha de retener al
    /// menos esta suma.
    pub fn max_span_samples(&self) -> u64 {
        self.params.max_segment_samples + self.params.overlap_samples + self.window_len
    }

    /// Procesa la siguiente ventana, que empieza en `start_sample_16k`, y
    /// devuelve el segmento que esa ventana cierra, si lo hay.
    pub fn push_window(
        &mut self,
        probability: f32,
        start_sample_16k: u64,
    ) -> Option<ClosedSegment> {
        let end = start_sample_16k + self.window_len;
        self.last_end = end;
        let is_speech = probability >= self.params.threshold;

        if let State::Idle { run_start } = &mut self.state {
            if is_speech {
                run_start.get_or_insert(start_sample_16k);
            } else {
                *run_start = None;
            }
            self.try_open(end);
            return None;
        }

        let State::Open(open) = &mut self.state else {
            return None;
        };
        if is_speech {
            open.silence_start = None;
            open.speech_start.get_or_insert(start_sample_16k);
        } else {
            let silence_start = *open.silence_start.get_or_insert(start_sample_16k);
            open.last_silence = Some((silence_start, end));
            open.speech_start = None;
            // El silencio alcanza el criterio de cierre: se corta en su mitad.
            if end - silence_start >= self.params.close_silence_samples {
                let cut = silence_start + (end - silence_start) / 2;
                return Some(self.close_open(cut, false));
            }
        }

        if end - open.own_start >= self.params.max_segment_samples {
            return Some(self.forced_cut(end));
        }
        None
    }

    /// Termina la entrada. Cierra el segmento abierto con las muestras
    /// disponibles; una candidata de inicio aún sin confirmar se descarta y no
    /// genera segmento.
    pub fn finish(mut self) -> Option<ClosedSegment> {
        match self.state {
            State::Open(_) => Some(self.close_open(self.last_end, false)),
            State::Idle { .. } => None,
        }
    }

    /// Abre un segmento si el habla consecutiva en espera ya alcanzó la
    /// duración de confirmación.
    fn try_open(&mut self, end: u64) {
        let State::Idle {
            run_start: Some(run_start),
        } = self.state
        else {
            return;
        };
        if end - run_start < self.params.start_confirm_samples {
            return;
        }
        let own_start = run_start
            .saturating_sub(self.params.pre_roll_samples)
            .max(self.boundary);
        let context_start = if self.after_forced_cut {
            own_start
                .saturating_sub(self.params.overlap_samples)
                .max(self.last_own_start)
        } else {
            own_start
        };
        self.after_forced_cut = false;
        let id = self.next_id;
        self.next_id += 1;
        self.state = State::Open(OpenSegment {
            id,
            own_start,
            context_start,
            mode: self.mode,
            silence_start: None,
            last_silence: None,
            speech_start: Some(run_start),
        });
    }

    /// Cierra el segmento abierto en `own_end` y vuelve a la espera.
    fn close_open(&mut self, own_end: u64, forced_cut: bool) -> ClosedSegment {
        let State::Open(open) = std::mem::replace(&mut self.state, State::Idle { run_start: None })
        else {
            unreachable!("solo se cierra un segmento abierto");
        };
        self.boundary = own_end;
        self.last_own_start = open.own_start;
        self.after_forced_cut = forced_cut;
        ClosedSegment {
            id: open.id,
            own_start: open.own_start,
            own_end,
            context_start: open.context_start,
            mode: open.mode,
            forced_cut,
        }
    }

    /// Corte forzado por alcanzar el máximo: en el silencio candidato más
    /// reciente si existe, y si no en el máximo exacto. El audio posterior al
    /// corte pasa al segmento siguiente, que se abre ya si el habla posterior lo
    /// confirma.
    fn forced_cut(&mut self, end: u64) -> ClosedSegment {
        let State::Open(open) = &self.state else {
            unreachable!("solo se corta un segmento abierto");
        };
        let max_cut = open.own_start + self.params.max_segment_samples;
        let candidate = open
            .last_silence
            .map(|(start, silence_end)| start + (silence_end - start) / 2)
            .filter(|cut| *cut > open.own_start);
        let speech_start = open.speech_start;
        let cut = candidate.unwrap_or(max_cut);

        let closed = self.close_open(cut, true);
        // Con silencio candidato, el habla posterior es la que ya seguía en
        // curso; sin él, todo el audio del segmento era habla y continúa.
        let run_start = match candidate {
            Some(_) => speech_start,
            None => Some(cut),
        };
        self.state = State::Idle { run_start };
        self.try_open(end);
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 512;
    const SPEECH: f32 = 0.9;
    const SILENCE: f32 = 0.1;

    /// Alimenta ventanas consecutivas y acumula los segmentos cerrados.
    struct Harness {
        segmenter: Option<AudioSegmenter>,
        next_start: u64,
        closed: Vec<ClosedSegment>,
    }

    impl Harness {
        fn new() -> Self {
            Self::with_mode(OutputMode::Original)
        }

        fn with_mode(mode: OutputMode) -> Self {
            Self {
                segmenter: Some(AudioSegmenter::new(
                    SegmenterParams::default(),
                    WINDOW,
                    mode,
                )),
                next_start: 0,
                closed: Vec::new(),
            }
        }

        fn feed(&mut self, probability: f32, windows: usize) {
            for _ in 0..windows {
                let segmenter = self.segmenter.as_mut().unwrap();
                if let Some(segment) = segmenter.push_window(probability, self.next_start) {
                    self.closed.push(segment);
                }
                self.next_start += WINDOW as u64;
            }
        }

        fn request(&mut self, mode: OutputMode) {
            self.segmenter.as_mut().unwrap().request_mode(mode);
        }

        fn finish(&mut self) -> Option<ClosedSegment> {
            self.segmenter.take().unwrap().finish()
        }
    }

    fn window_end(index: u64) -> u64 {
        index * WINDOW as u64
    }

    #[test]
    fn default_params_match_the_initial_values() {
        let params = SegmenterParams::default();
        assert_eq!(params.threshold, 0.5);
        assert_eq!(params.start_confirm_samples, 1_600);
        assert_eq!(params.pre_roll_samples, 3_200);
        assert_eq!(params.close_silence_samples, 4_800);
        assert_eq!(params.max_segment_samples, 192_000);
        assert_eq!(params.overlap_samples, 16_000);
    }

    /// Habla menor que el mínimo de inicio seguida de no habla: no hay segmento.
    #[test]
    fn short_speech_burst_never_opens_a_segment() {
        let mut h = Harness::new();
        h.feed(SILENCE, 5);
        h.feed(SPEECH, 2);
        h.feed(SILENCE, 30);
        assert!(h.closed.is_empty());
        assert_eq!(h.finish(), None);
    }

    /// Habla confirmada, pausa menor que el cierre y habla de nuevo: una unidad.
    #[test]
    fn short_pause_keeps_the_segment_open() {
        let mut h = Harness::new();
        h.feed(SPEECH, 10);
        h.feed(SILENCE, 6);
        h.feed(SPEECH, 10);
        assert!(h.closed.is_empty());
        h.feed(SILENCE, 14);
        // El silencio empieza en la ventana 26 y alcanza 4 800 muestras con la
        // ventana 35 (10 ventanas); se corta en la mitad de ese silencio.
        let silence_start = window_end(26);
        let silence_end = window_end(36);
        assert_eq!(
            h.closed,
            vec![ClosedSegment {
                id: 0,
                own_start: 0,
                own_end: silence_start + (silence_end - silence_start) / 2,
                context_start: 0,
                mode: OutputMode::Original,
                forced_cut: false,
            }]
        );
        assert_eq!(h.finish(), None);
    }

    /// Habla confirmada y silencio que alcanza el cierre: una unidad, una vez.
    #[test]
    fn silence_closes_the_segment_exactly_once() {
        let mut h = Harness::new();
        h.feed(SILENCE, 10);
        h.feed(SPEECH, 20);
        h.feed(SILENCE, 9);
        // Nueve ventanas son 4 608 muestras, menos que el cierre de 4 800.
        assert!(h.closed.is_empty());
        h.feed(SILENCE, 1);
        assert_eq!(h.closed.len(), 1);
        let segment = h.closed[0];
        // El habla empieza en la ventana 10 y el margen previo son 3 200 muestras.
        assert_eq!(segment.own_start, window_end(10) - 3_200);
        assert_eq!(segment.context_start, segment.own_start);
        assert!(!segment.forced_cut);
        let silence_start = window_end(30);
        assert_eq!(segment.own_end, silence_start + window_end(10) / 2);
        h.feed(SILENCE, 50);
        assert_eq!(h.closed.len(), 1);
        assert_eq!(h.finish(), None);
    }

    /// Habla continua hasta el máximo sin silencio: corta en el máximo y el
    /// segmento siguiente nace en el corte con 1 s de contexto.
    #[test]
    fn forced_cut_at_maximum_keeps_one_second_of_context() {
        let mut h = Harness::new();
        h.feed(SPEECH, 800);
        assert_eq!(h.closed.len(), 2);
        let first = h.closed[0];
        let second = h.closed[1];
        assert_eq!(first.own_start, 0);
        assert_eq!(first.own_end, 192_000);
        assert!(first.forced_cut);
        assert_eq!(second.id, 1);
        assert_eq!(second.own_start, 192_000);
        assert_eq!(second.context_start, 176_000);
        assert_eq!(second.own_end, 384_000);
        assert!(second.forced_cut);
        let last = h.finish().unwrap();
        assert_eq!(last.id, 2);
        assert_eq!(last.own_start, 384_000);
        assert_eq!(last.context_start, 368_000);
        assert_eq!(last.own_end, window_end(800));
        assert!(!last.forced_cut);
    }

    /// Con un silencio breve reciente, el corte forzado cae en ese silencio.
    #[test]
    fn forced_cut_prefers_the_recent_silence_candidate() {
        let mut h = Harness::new();
        h.feed(SPEECH, 100);
        h.feed(SILENCE, 5);
        h.feed(SPEECH, 300);
        assert_eq!(h.closed.len(), 1);
        let first = h.closed[0];
        let silence_start = window_end(100);
        let silence_end = window_end(105);
        let cut = silence_start + (silence_end - silence_start) / 2;
        assert_eq!(first.own_end, cut);
        assert!(first.forced_cut);
        // El habla posterior ya estaba confirmada: el segmento siguiente se abre
        // en el corte, con el margen previo acotado por él y 1 s de contexto.
        let last = h.finish().unwrap();
        assert_eq!(last.own_start, cut);
        assert_eq!(last.context_start, cut - 16_000);
        assert_eq!(last.own_end, window_end(405));
    }

    /// Un corte forzado con silencio en curso deja la espera sin segmento hasta
    /// que haya habla confirmada.
    #[test]
    fn forced_cut_during_silence_waits_for_new_speech() {
        let mut h = Harness::new();
        h.feed(SPEECH, 370);
        h.feed(SILENCE, 10);
        assert_eq!(h.closed.len(), 1);
        assert!(h.closed[0].forced_cut);
        assert_eq!(h.finish(), None);
    }

    /// Fin de entrada con una unidad abierta: se cierra con las muestras
    /// disponibles y los segmentos salen en orden.
    #[test]
    fn finish_closes_the_open_segment_after_earlier_ones() {
        let mut h = Harness::new();
        h.feed(SPEECH, 10);
        h.feed(SILENCE, 13);
        h.feed(SPEECH, 10);
        assert_eq!(h.closed.len(), 1);
        let last = h.finish().unwrap();
        assert_eq!(last.id, 1);
        assert!(last.own_start >= h.closed[0].own_end);
        assert_eq!(last.own_end, window_end(33));
        assert!(!last.forced_cut);
    }

    /// Una candidata de inicio sin confirmar al terminar no genera segmento.
    #[test]
    fn finish_discards_an_unconfirmed_start_candidate() {
        let mut h = Harness::new();
        h.feed(SILENCE, 4);
        h.feed(SPEECH, 2);
        assert_eq!(h.finish(), None);
    }

    /// Una solicitud de modo durante un silencio se aplica al segmento siguiente
    /// y no cambia los ya cerrados.
    #[test]
    fn mode_request_during_silence_applies_to_the_next_segment() {
        let mut h = Harness::new();
        h.feed(SPEECH, 10);
        h.feed(SILENCE, 13);
        h.request(OutputMode::Es);
        h.feed(SILENCE, 5);
        h.feed(SPEECH, 10);
        let last = h.finish().unwrap();
        assert_eq!(h.closed[0].mode, OutputMode::Original);
        assert_eq!(last.mode, OutputMode::Es);
    }

    /// Con varias solicitudes antes del límite gana la última, y el segmento
    /// abierto conserva el modo con que se abrió.
    #[test]
    fn last_mode_request_before_the_boundary_wins() {
        let mut h = Harness::with_mode(OutputMode::En);
        h.feed(SPEECH, 10);
        h.request(OutputMode::Es);
        h.feed(SPEECH, 5);
        h.request(OutputMode::Original);
        h.request(OutputMode::Es);
        h.request(OutputMode::En);
        h.request(OutputMode::Es);
        h.feed(SILENCE, 13);
        h.feed(SPEECH, 10);
        let last = h.finish().unwrap();
        assert_eq!(h.closed[0].mode, OutputMode::En);
        assert_eq!(last.mode, OutputMode::Es);
    }

    /// Un cambio de modo pedido durante un corte forzado aplica desde el corte.
    #[test]
    fn mode_request_applies_at_a_forced_cut_boundary() {
        let mut h = Harness::new();
        h.feed(SPEECH, 200);
        h.request(OutputMode::En);
        h.feed(SPEECH, 200);
        assert_eq!(h.closed[0].mode, OutputMode::Original);
        assert!(h.closed[0].forced_cut);
        assert_eq!(h.finish().unwrap().mode, OutputMode::En);
    }

    /// El tiempo se cuenta por muestras: ventanas de otro tamaño dan los mismos
    /// segundos de silencio de cierre.
    #[test]
    fn time_is_counted_in_samples_not_calls() {
        let mut segmenter =
            AudioSegmenter::new(SegmenterParams::default(), 256, OutputMode::Original);
        let mut start = 0;
        let mut closed = None;
        for _ in 0..8 {
            assert!(segmenter.push_window(SPEECH, start).is_none());
            start += 256;
        }
        // 4 800 muestras de silencio son 19 ventanas de 256, no 10.
        for call in 1..=19 {
            let result = segmenter.push_window(SILENCE, start);
            start += 256;
            if call < 19 {
                assert!(result.is_none(), "cerró en la llamada {call}");
            } else {
                closed = result;
            }
        }
        assert!(closed.is_some());
    }

    /// El historial de audio de la sesión se dimensiona con `max_span_samples`,
    /// así que esa suma ha de cubrir de verdad el segmento que más abarca: el
    /// corte forzado más largo posible, con el solape de contexto descontado.
    #[test]
    fn max_span_covers_every_closed_segment() {
        let mut harness = Harness::new();
        harness.feed(SPEECH, 800);
        harness.feed(SILENCE, 40);
        harness.feed(SPEECH, 800);
        let span = harness
            .segmenter
            .as_ref()
            .expect("el segmentador sigue abierto")
            .max_span_samples();
        if let Some(closed) = harness.finish() {
            harness.closed.push(closed);
        }
        assert!(harness.closed.len() >= 2, "hacen falta varios segmentos");
        for closed in &harness.closed {
            let covered = closed.own_end - closed.context_start;
            assert!(
                covered <= span,
                "el segmento {} abarca {covered} muestras y el tope es {span}",
                closed.id
            );
        }
    }
}
