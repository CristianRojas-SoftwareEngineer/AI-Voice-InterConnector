// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Claridad de las muestras de voz que suenan apagadas.
//!
//! El motor de voz copia cómo suena la grabación, no solo el timbre: si el
//! micrófono pierde la zona de 1,6 a 5 kHz, donde está la claridad del habla, la
//! voz creada sale velada y áspera en cada frase. Aquí se compara el espectro de
//! la muestra con el del habla media y, solo si a esa zona le falta más de lo que
//! varía entre personas, se lleva al del habla media. Una muestra que ya suena
//! clara sale intacta.

use avi_core::ENGINE_SAMPLE_RATE;
use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;
use std::f32::consts::PI;

/// Espectro medio del habla de hombres y mujeres, en dB por tercio de octava
/// (Byrne y otros, 1994).
const AVERAGE_SPEECH: [(f32, f32); 21] = [
    (100.0, 54.4),
    (125.0, 57.7),
    (160.0, 56.8),
    (200.0, 60.2),
    (250.0, 60.3),
    (315.0, 59.0),
    (400.0, 62.1),
    (500.0, 62.1),
    (630.0, 60.5),
    (800.0, 56.8),
    (1000.0, 53.7),
    (1250.0, 53.0),
    (1600.0, 52.0),
    (2000.0, 48.7),
    (2500.0, 48.1),
    (3150.0, 46.8),
    (4000.0, 45.6),
    (5000.0, 44.5),
    (6300.0, 44.3),
    (8000.0, 43.7),
    (10000.0, 43.4),
];
const BANDS: usize = AVERAGE_SPEECH.len();

/// Bandas que fijan el nivel con el que se comparan las demás.
const LEVEL: (f32, f32) = (315.0, 1000.0);
/// Bandas donde se mide la falta de claridad.
const PRESENCE: (f32, f32) = (1600.0, 5000.0);
/// Por debajo manda el tono de la voz, no la grabación.
const LOWEST_CORRECTED: f32 = 315.0;
/// Falta media, en dB, con la que se empieza a corregir y con la que se corrige
/// del todo. Entre personas bien grabadas no pasa de 5.
const LACK: (f32, f32) = (4.0, 7.0);
/// Corrección máxima de una banda, en dB.
const MAX_GAIN: f32 = 20.0;
/// Distancia, en dB, a la que una banda deja de estar apagada y pasa a estar
/// vacía, como los agudos de una grabación a 16 kHz. Entre las dos, la corrección
/// decae hasta cero.
const EMPTY: (f32, f32) = (30.0, 40.0);

const FRAME: usize = 1024;
const HOP: usize = 256;
/// Una trama es habla si no baja más de esto, en dB, del nivel alto.
const SPEECH_RANGE: f32 = 25.0;

/// Devuelve la muestra, a la frecuencia del motor de voz, con la claridad del
/// habla media si le falta; si no, tal cual. Conserva la duración y el volumen.
pub fn restore(samples: Vec<f32>) -> Vec<f32> {
    let Some(gains) = band_levels(&samples).and_then(|levels| correction(&levels)) else {
        return samples;
    };
    equalize(&samples, &gains)
}

/// Límites de un tercio de octava.
fn edges(center: f32) -> (f32, f32) {
    let half = 2f32.powf(1.0 / 6.0);
    (center / half, center * half)
}

/// Nivel de cada banda en las tramas con habla, en dB respecto a la suma de las
/// bandas de [`LEVEL`]. `None` si la muestra no llega a una trama o es silencio.
fn band_levels(samples: &[f32]) -> Option<[f32; BANDS]> {
    let fft = FftPlanner::new().plan_fft_forward(FRAME);
    let hann = |i: usize| 0.5 - 0.5 * (2.0 * PI * i as f32 / (FRAME - 1) as f32).cos();
    let bin_width = ENGINE_SAMPLE_RATE as f32 / FRAME as f32;
    let first_bin = (80.0 / bin_width) as usize + 1;
    let frames: Vec<(f32, Vec<f32>)> = samples
        .windows(FRAME)
        .step_by(HOP)
        .map(|frame| {
            let mut spectrum: Vec<Complex32> = frame
                .iter()
                .enumerate()
                .map(|(i, s)| Complex32::new(s * hann(i), 0.0))
                .collect();
            fft.process(&mut spectrum);
            let power: Vec<f32> = spectrum[..=FRAME / 2]
                .iter()
                .map(|c| c.norm_sqr())
                .collect();
            (power[first_bin..].iter().sum(), power)
        })
        .collect();
    let mut energies: Vec<f32> = frames.iter().map(|(energy, _)| *energy).collect();
    energies.sort_by(f32::total_cmp);
    let loud = *energies.get(energies.len() * 95 / 100)?;
    if loud <= 0.0 {
        return None;
    }
    let floor = loud * 10f32.powf(-SPEECH_RANGE / 10.0);
    let mut total = [0f32; BANDS];
    for (_, power) in frames.iter().filter(|(energy, _)| *energy > floor) {
        for (sum, (center, _)) in total.iter_mut().zip(AVERAGE_SPEECH) {
            let (low, high) = edges(center);
            let bins = (low / bin_width).ceil() as usize..(high / bin_width).ceil() as usize;
            *sum += power[bins].iter().sum::<f32>();
        }
    }
    Some(relative_levels(&total))
}

fn relative_levels(power: &[f32; BANDS]) -> [f32; BANDS] {
    let level: f32 = band_range(LEVEL).map(|i| power[i]).sum();
    power.map(|p| 10.0 * (p.max(f32::MIN_POSITIVE) / level).log10())
}

/// Índices de las bandas con el centro en el intervalo, extremos incluidos.
fn band_range((low, high): (f32, f32)) -> impl ExactSizeIterator<Item = usize> {
    let start = AVERAGE_SPEECH.partition_point(|(center, _)| *center < low);
    start..AVERAGE_SPEECH.partition_point(|(center, _)| *center <= high)
}

/// Ganancia de cada banda, en dB, o `None` si a la muestra no le falta claridad.
fn correction(levels: &[f32; BANDS]) -> Option<[f32; BANDS]> {
    let average = relative_levels(&AVERAGE_SPEECH.map(|(_, level)| 10f32.powf(level / 10.0)));
    let mut missing = [0f32; BANDS];
    for (i, (center, _)) in AVERAGE_SPEECH.iter().enumerate() {
        if *center >= LOWEST_CORRECTED {
            let distance = average[i] - levels[i];
            let content = ((EMPTY.1 - distance) / (EMPTY.1 - EMPTY.0)).clamp(0.0, 1.0);
            missing[i] = distance.clamp(-MAX_GAIN, MAX_GAIN) * content;
        }
    }
    let smooth: [f32; BANDS] = std::array::from_fn(|i| {
        0.25 * missing[i.saturating_sub(1)]
            + 0.5 * missing[i]
            + 0.25 * missing[(i + 1).min(BANDS - 1)]
    });
    let presence = band_range(PRESENCE);
    let count = presence.len() as f32;
    let lack = presence.map(|i| smooth[i].max(0.0)).sum::<f32>() / count;
    let progress = ((lack - LACK.0) / (LACK.1 - LACK.0)).clamp(0.0, 1.0);
    let strength = progress * progress * (3.0 - 2.0 * progress);
    (strength > 0.0).then(|| smooth.map(|gain| gain * strength))
}

/// Ganancia a una frecuencia, en dB: recta entre los centros de las bandas sobre
/// el logaritmo de la frecuencia, y constante fuera de ellos.
fn gain_at(frequency: f32, gains: &[f32; BANDS]) -> f32 {
    let next = AVERAGE_SPEECH.partition_point(|(center, _)| *center <= frequency);
    if next == 0 || next == BANDS {
        return gains[next.min(BANDS - 1)];
    }
    let (low, high) = (AVERAGE_SPEECH[next - 1].0, AVERAGE_SPEECH[next].0);
    let position = (frequency / low).ln() / (high / low).ln();
    gains[next - 1] + position * (gains[next] - gains[next - 1])
}

/// Aplica las ganancias a toda la muestra a la vez, sin desplazarla.
fn equalize(samples: &[f32], gains: &[f32; BANDS]) -> Vec<f32> {
    // El margen evita que el final del filtro caiga sobre el principio.
    let size = (samples.len() + FRAME).next_power_of_two();
    let mut planner = FftPlanner::new();
    let mut spectrum: Vec<Complex32> = samples.iter().map(|s| Complex32::new(*s, 0.0)).collect();
    spectrum.resize(size, Complex32::default());
    planner.plan_fft_forward(size).process(&mut spectrum);
    let bin_width = ENGINE_SAMPLE_RATE as f32 / size as f32;
    for (i, bin) in spectrum.iter_mut().enumerate() {
        let frequency = i.min(size - i) as f32 * bin_width;
        *bin *= 10f32.powf(gain_at(frequency, gains) / 20.0);
    }
    planner.plan_fft_inverse(size).process(&mut spectrum);
    let corrected = || spectrum[..samples.len()].iter().map(|c| c.re);

    let energy: f32 = samples.iter().map(|s| s * s).sum();
    let peak = corrected().fold(0f32, |peak, s| peak.max(s.abs()));
    let same_volume = (energy / corrected().map(|s| s * s).sum::<f32>()).sqrt();
    let scale = same_volume.min(0.99 / peak);
    corrected().map(|s| s * scale).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ruido determinista de cuatro segundos con el espectro del habla media,
    /// cambiado en cada banda por `shape`, en dB.
    fn speech_like(shape: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut state = 0x1234_5678u32;
        let noise: Vec<f32> = (0..4 * ENGINE_SAMPLE_RATE)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state as f32 / u32::MAX as f32 - 0.5) * 0.1
            })
            .collect();
        // El ruido blanco crece un tercio de octava por banda: 1 dB.
        let gains = std::array::from_fn(|i| {
            let (center, level) = AVERAGE_SPEECH[i];
            level - 60.0 - 10.0 * (center / 1000.0).log10() + shape(center)
        });
        equalize(&noise, &gains)
    }

    fn presence(samples: &[f32]) -> f32 {
        let levels = band_levels(samples).unwrap();
        let bands = band_range(PRESENCE);
        let count = bands.len() as f32;
        bands.map(|i| levels[i]).sum::<f32>() / count
    }

    fn dull(depth: f32) -> impl Fn(f32) -> f32 {
        move |center| {
            if (1600.0..=5000.0).contains(&center) {
                -depth
            } else {
                0.0
            }
        }
    }

    #[test]
    fn a_clear_sample_is_returned_untouched() {
        for sample in [speech_like(|_| 0.0), speech_like(dull(3.0))] {
            assert_eq!(restore(sample.clone()), sample);
        }
    }

    #[test]
    fn a_dull_sample_recovers_the_presence_of_average_speech() {
        let (clear, sample) = (speech_like(|_| 0.0), speech_like(dull(12.0)));
        let restored = restore(sample.clone());
        assert_eq!(restored.len(), sample.len());
        let (target, before, after) = (presence(&clear), presence(&sample), presence(&restored));
        assert!(before < target - 9.0, "{before} frente a {target}");
        assert!((after - target).abs() < 2.0, "{after} frente a {target}");
        let volume = |x: &[f32]| x.iter().map(|s| s * s).sum::<f32>();
        assert!((volume(&restored) / volume(&sample) - 1.0).abs() < 0.01);
    }

    #[test]
    fn an_empty_band_is_not_raised() {
        let gains = correction(&{
            let average =
                relative_levels(&AVERAGE_SPEECH.map(|(_, level)| 10f32.powf(level / 10.0)));
            std::array::from_fn(|i| match AVERAGE_SPEECH[i].0 {
                center if center > 9000.0 => average[i] - 50.0,
                center if center >= 1600.0 => average[i] - 10.0,
                _ => average[i],
            })
        })
        .expect("falta claridad");
        assert!(gains[BANDS - 1] < 3.0, "{gains:?}");
        assert!((gains[band_range((2500.0, 2500.0)).next().unwrap()] - 10.0).abs() < 0.01);
    }

    #[test]
    fn silence_and_tiny_samples_are_returned_untouched() {
        for sample in [Vec::new(), vec![0.1; 100], vec![0.0; 48_000]] {
            assert_eq!(restore(sample.clone()), sample);
        }
    }
}
