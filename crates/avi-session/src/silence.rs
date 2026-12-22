// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Acorta los silencios largos de un tramo antes de transcribirlo.
//!
//! El tramo de una pieza incluye voz anterior como contexto y, con ella, el
//! silencio que separa ambas intervenciones. Transcribir ese silencio cuesta
//! tiempo en proporción a su duración y hace que el reconocedor omita frases
//! cortas. Aquí se conserva la voz y se limita el silencio.

use avi_core::engine::{VoiceActivityDetector, SPEECH_THRESHOLD};

use crate::segmenter::SAMPLE_RATE;

/// Silencio máximo que se conserva entre dos voces, en muestras a 16 kHz
/// (1 s). Es la duración con la que el segmentador da por terminado un turno:
/// las pausas de una misma intervención son más cortas y no se tocan.
const MAX_SILENCE_SAMPLES: usize = SAMPLE_RATE as usize;

/// Audio con los silencios interiores acortados y lo necesario para llevar
/// sus tiempos al audio de partida.
#[derive(Debug)]
pub(crate) struct ShortenedAudio {
    pub(crate) pcm: Vec<i16>,
    /// Posición en `pcm` de cada recorte y muestras que se quitaron en él.
    removed: Vec<(usize, usize)>,
}

impl ShortenedAudio {
    /// Lleva un tiempo de `pcm`, en segundos, al audio de partida.
    pub(crate) fn source_secs(&self, secs: f64) -> f64 {
        let position = secs * SAMPLE_RATE as f64;
        let removed: usize = self
            .removed
            .iter()
            .take_while(|(at, _)| *at as f64 <= position)
            .map(|(_, count)| count)
            .sum();
        secs + removed as f64 / SAMPLE_RATE as f64
    }
}

/// Acorta a [`MAX_SILENCE_SAMPLES`] cada silencio entre dos voces que lo
/// supere, quitando su centro para no tocar el final de una voz ni el
/// comienzo de la siguiente. El silencio de los extremos se conserva.
pub(crate) fn shorten_silences(
    pcm: &[i16],
    detector: &mut dyn VoiceActivityDetector,
) -> anyhow::Result<ShortenedAudio> {
    detector.reset();
    let window_len = detector.window_len();
    let mut shortened = ShortenedAudio {
        pcm: Vec::with_capacity(pcm.len()),
        removed: Vec::new(),
    };
    let mut copied = 0;
    let mut voice_end: Option<usize> = None;
    for (index, samples) in pcm.chunks_exact(window_len).enumerate() {
        let window: Vec<f32> = samples.iter().map(|s| f32::from(*s) / 32768.0).collect();
        if detector.speech_probability(&window)? < SPEECH_THRESHOLD {
            continue;
        }
        let start = index * window_len;
        if let Some(end) = voice_end.filter(|end| start - end > MAX_SILENCE_SAMPLES) {
            let cut = end + MAX_SILENCE_SAMPLES / 2;
            let resume = start - MAX_SILENCE_SAMPLES / 2;
            shortened.pcm.extend_from_slice(&pcm[copied..cut]);
            shortened.removed.push((shortened.pcm.len(), resume - cut));
            copied = resume;
        }
        voice_end = Some(start + window_len);
    }
    shortened.pcm.extend_from_slice(&pcm[copied..]);
    Ok(shortened)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: usize = 1_000;

    /// Detector doble: hay voz en las ventanas cuya primera muestra no es 0.
    struct SampleDetector;

    impl VoiceActivityDetector for SampleDetector {
        fn window_len(&self) -> usize {
            WINDOW
        }

        fn speech_probability(&mut self, window: &[f32]) -> anyhow::Result<f32> {
            Ok(if window[0] == 0.0 { 0.0 } else { 1.0 })
        }

        fn reset(&mut self) {}
    }

    /// Audio por tramos de (ventanas, valor de sus muestras).
    fn audio(parts: &[(usize, i16)]) -> Vec<i16> {
        parts
            .iter()
            .flat_map(|(windows, value)| vec![*value; windows * WINDOW])
            .collect()
    }

    #[test]
    fn long_inner_silence_is_shortened_and_times_are_restored() {
        let pcm = audio(&[(2, 7), (48, 0), (2, 9)]);
        let short = shorten_silences(&pcm, &mut SampleDetector).unwrap();
        assert_eq!(short.pcm, audio(&[(2, 7), (16, 0), (2, 9)]));
        // La primera voz no se mueve y la segunda vuelve a su lugar.
        assert_eq!(short.source_secs(0.1), 0.1);
        assert_eq!(short.source_secs(18_000.0 / 16_000.0), 50_000.0 / 16_000.0);
    }

    #[test]
    fn each_long_silence_adds_its_own_shift() {
        let pcm = audio(&[(1, 7), (32, 0), (1, 8), (20, 0), (1, 9)]);
        let short = shorten_silences(&pcm, &mut SampleDetector).unwrap();
        assert_eq!(
            short.pcm,
            audio(&[(1, 7), (16, 0), (1, 8), (16, 0), (1, 9)])
        );
        assert_eq!(short.source_secs(17_000.0 / 16_000.0), 33_000.0 / 16_000.0);
        assert_eq!(short.source_secs(34_000.0 / 16_000.0), 54_000.0 / 16_000.0);
    }

    #[test]
    fn pauses_within_a_turn_and_outer_silence_are_untouched() {
        let mut pcm = audio(&[(40, 0), (2, 7), (16, 0), (2, 9), (40, 0)]);
        // Resto final que no completa una ventana.
        pcm.extend([3; 10]);
        let short = shorten_silences(&pcm, &mut SampleDetector).unwrap();
        assert_eq!(short.pcm, pcm);
        assert_eq!(short.source_secs(5.0), 5.0);
    }

    #[test]
    fn a_detector_failure_is_reported() {
        struct Broken;
        impl VoiceActivityDetector for Broken {
            fn window_len(&self) -> usize {
                WINDOW
            }
            fn speech_probability(&mut self, _: &[f32]) -> anyhow::Result<f32> {
                anyhow::bail!("detector roto")
            }
            fn reset(&mut self) {}
        }
        let error = shorten_silences(&[0; WINDOW], &mut Broken).unwrap_err();
        assert_eq!(error.to_string(), "detector roto");
    }
}
