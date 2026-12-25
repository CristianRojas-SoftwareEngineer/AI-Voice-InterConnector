// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Módulo `df::stft` — STFT e iSTFT con estado, para audio que llega por bloques.
//!
//! El modelo espera el espectro crudo de una ventana Vorbis de 960 muestras cada
//! 480, sin normalizar, y una inversa con escala `1/N`. Con ese solape la ventana
//! suma exactamente 1, así que la síntesis no necesita dividir por ella.

use crate::df::net::BLOCK;
use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use std::f32::consts::PI;
use std::sync::Arc;

/// Frecuencia de muestreo del modelo.
pub const SR: usize = avi_core::CLEANER_SAMPLE_RATE as usize;
pub const FFT_SIZE: usize = 960;
pub const HOP_SIZE: usize = 480;
/// Frecuencias de cada espectro: `FFT_SIZE / 2 + 1`.
pub const NB_BINS: usize = 481;

/// Muestras reflejadas que preceden al audio, para que su primera trama quede
/// centrada en la primera muestra.
const LEADING_PAD: usize = FFT_SIZE / 2;

/// Retraso con que el modelo entrega cada trama respecto de la que recibe.
const MODEL_DELAY: usize = 2 * FFT_SIZE;

/// Silencio que se añade al cerrar para que salga todo lo que el modelo y el
/// solape retienen, aunque la última trama quede a medias.
const CLOSING_SILENCE: usize = MODEL_DELAY + FFT_SIZE;

/// Ventana Vorbis de `n` muestras: `sin(π/2 · sin²(π · (i + 0.5) / n))`.
fn vorbis_window(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let inner = (PI * (i as f32 + 0.5) / n as f32).sin();
            (PI * 0.5 * inner * inner).sin()
        })
        .collect()
}

/// Análisis y síntesis de una secuencia de audio que llega por bloques.
///
/// La salida está alineada muestra a muestra con la entrada y suma las mismas
/// muestras, sea cual sea el tamaño de los bloques. Va como mucho 100 ms por
/// detrás de la última trama completa: 40 del modelo, 10 del solape y hasta 50
/// mientras se juntan las seis tramas que el modelo trata a la vez.
pub struct StreamingStft {
    window: Vec<f32>,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    /// Muestras que aún no se han analizado por completo.
    input: Vec<f32>,
    /// Síntesis a medio sumar de las tramas que aún se solapan.
    overlap: Vec<f32>,
    /// Muestras del principio de la síntesis que faltan por descartar.
    to_skip: usize,
    /// Ya se antepusieron las muestras reflejadas.
    padded: bool,
    received: usize,
    emitted: usize,
}

impl Default for StreamingStft {
    fn default() -> Self {
        let mut planner = FftPlanner::new();
        Self {
            window: vorbis_window(FFT_SIZE),
            forward: planner.plan_fft_forward(FFT_SIZE),
            inverse: planner.plan_fft_inverse(FFT_SIZE),
            input: Vec::new(),
            overlap: vec![0.0; FFT_SIZE],
            to_skip: LEADING_PAD + MODEL_DELAY,
            padded: false,
            received: 0,
            emitted: 0,
        }
    }
}

impl StreamingStft {
    /// Analiza el bloque y devuelve las muestras que ya están completas.
    /// `process` transforma en el sitio los espectros de [`BLOCK`] tramas
    /// seguidas.
    pub fn push(&mut self, block: &[f32], process: &mut impl FnMut(&mut [Complex32])) -> Vec<f32> {
        self.received += block.len();
        self.input.extend_from_slice(block);
        self.drain(BLOCK, process)
    }

    /// Cierra la secuencia y devuelve las muestras que faltaban. Las últimas
    /// tramas llegan a `process` aunque no completen un bloque.
    pub fn finish(mut self, process: &mut impl FnMut(&mut [Complex32])) -> Vec<f32> {
        let missing = self.received - self.emitted;
        self.input.resize(self.input.len() + CLOSING_SILENCE, 0.0);
        let mut output = self.drain(1, process);
        output.truncate(missing);
        output
    }

    /// Trata las tramas completas, de [`BLOCK`] en [`BLOCK`], hasta que quedan
    /// menos de `least`.
    fn drain(&mut self, least: usize, process: &mut impl FnMut(&mut [Complex32])) -> Vec<f32> {
        if !self.padded {
            if self.input.len() <= LEADING_PAD {
                return Vec::new();
            }
            // Reflexión sin repetir la primera muestra.
            let reflected: Vec<f32> = self.input[1..=LEADING_PAD].iter().rev().copied().collect();
            self.input.splice(0..0, reflected);
            self.padded = true;
        }
        let mut output = Vec::new();
        let mut start = 0;
        let mut frame = vec![Complex32::default(); FFT_SIZE];
        let mut spectra = Vec::with_capacity(BLOCK * NB_BINS);
        loop {
            let frames = (self.input.len() - start + HOP_SIZE).saturating_sub(FFT_SIZE) / HOP_SIZE;
            if frames < least {
                break;
            }
            spectra.clear();
            for _ in 0..frames.min(BLOCK) {
                let samples = &self.input[start..start + FFT_SIZE];
                for ((bin, sample), window) in frame.iter_mut().zip(samples).zip(&self.window) {
                    *bin = Complex32::new(sample * window, 0.0);
                }
                self.forward.process(&mut frame);
                spectra.extend_from_slice(&frame[..NB_BINS]);
                start += HOP_SIZE;
            }
            process(&mut spectra);
            for spectrum in spectra.chunks_exact(NB_BINS) {
                // La señal es real: la otra mitad del espectro es la conjugada.
                frame[..NB_BINS].copy_from_slice(spectrum);
                frame[0].im = 0.0;
                frame[NB_BINS - 1].im = 0.0;
                for bin in 1..NB_BINS - 1 {
                    frame[FFT_SIZE - bin] = frame[bin].conj();
                }
                self.inverse.process(&mut frame);
                for ((sum, bin), window) in self.overlap.iter_mut().zip(&frame).zip(&self.window) {
                    *sum += bin.re * window / FFT_SIZE as f32;
                }
                let skipped = self.to_skip.min(HOP_SIZE);
                self.to_skip -= skipped;
                output.extend_from_slice(&self.overlap[skipped..HOP_SIZE]);
                self.overlap.copy_within(HOP_SIZE.., 0);
                self.overlap[FFT_SIZE - HOP_SIZE..].fill(0.0);
            }
        }
        self.input.drain(..start);
        self.emitted += output.len();
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Modelo simulado: devuelve cada trama con el retraso del modelo real, sin
    /// cambiar el espectro.
    fn delayed_identity() -> impl FnMut(&mut [Complex32]) {
        let mut held = std::collections::VecDeque::from(vec![
            vec![Complex32::default(); NB_BINS];
            MODEL_DELAY / HOP_SIZE
        ]);
        move |spectra| {
            assert!(spectra.len() <= BLOCK * NB_BINS);
            for spectrum in spectra.chunks_exact_mut(NB_BINS) {
                held.push_back(spectrum.to_vec());
                spectrum.copy_from_slice(&held.pop_front().unwrap());
            }
        }
    }

    fn signal(samples: usize) -> Vec<f32> {
        (0..samples)
            .map(|i| {
                let t = i as f32 / SR as f32;
                (2.0 * PI * 330.0 * t).sin() * 0.4 + (2.0 * PI * 880.0 * t).cos() * 0.2
            })
            .collect()
    }

    fn run(input: &[f32], block: usize) -> Vec<f32> {
        let mut stft = StreamingStft::default();
        let mut process = delayed_identity();
        let mut output = Vec::new();
        for block in input.chunks(block) {
            output.extend(stft.push(block, &mut process));
        }
        output.extend(stft.finish(&mut process));
        output
    }

    /// La salida es la entrada, alineada y con su final, sea cual sea la
    /// duración: también más corta que una trama.
    #[test]
    fn output_matches_the_input_sample_by_sample() {
        for samples in [1, 100, 480, 481, 960, 5_000, 48_000, 48_123] {
            let input = signal(samples);
            let output = run(&input, 480);
            assert_eq!(output.len(), samples);
            for (index, (got, want)) in output.iter().zip(&input).enumerate() {
                assert!(
                    (got - want).abs() < 1e-4,
                    "{samples} muestras, {index}: {got} en vez de {want}"
                );
            }
        }
    }

    #[test]
    fn block_size_does_not_change_the_output() {
        let input = signal(20_000);
        let whole = run(&input, input.len());
        for block in [1, 127, 480, 1_234] {
            assert_eq!(run(&input, block), whole, "bloques de {block}");
        }
    }

    /// Con bloques de una trama, la demora llega a 100 ms y no los supera.
    #[test]
    fn output_lags_at_most_the_declared_delay() {
        let mut stft = StreamingStft::default();
        let mut process = delayed_identity();
        let (mut received, mut emitted, mut lag) = (0, 0, 0);
        for block in signal(48_000).chunks(480) {
            received += block.len();
            emitted += stft.push(block, &mut process).len();
            lag = lag.max(received - emitted);
        }
        assert_eq!(lag, SR / 10);
    }

    #[test]
    fn no_input_gives_no_output() {
        assert!(run(&[], 480).is_empty());
    }
}
