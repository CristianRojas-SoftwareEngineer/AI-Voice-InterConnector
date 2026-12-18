// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Línea de tiempo de la reproducción de salida y atraso proyectado.
//!
//! La salida doblada se reproduce en serie: una frase empieza cuando llega
//! su primer audio o cuando termina la anterior, lo que ocurra después. El
//! control de tempo cierra su lazo sobre ese atraso real a través de
//! [`LagSource`]: la sesión en vivo provee [`OutputTimeline`], que sigue la
//! cadena de reproducción con lo emitido, lo entregado y lo que el navegador
//! informa con `output.played`; un segmento suelto (`/dub`, CLI) no tiene
//! nada por delante y provee [`NoQueue`]. Así el recorrido no se bifurca.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// Latencia estimada entre el momento de planificar y la llegada del primer
/// bloque de audio, en segundos: la mediana medida desde el fin de la
/// síntesis del texto hasta el primer bloque está entre 0,81 y 0,93 s
/// (p10–p90 ≈ 0,77–1,06 s). No incluye la traducción, porque la
/// planificación ocurre después de traducir.
pub const FIRST_AUDIO_LATENCY_SECS: f64 = 0.9;

/// Fuente del atraso proyectado de la reproducción que consulta el control
/// de tempo al planificar un segmento.
pub trait LagSource: Send + Sync {
    /// Atraso proyectado, en segundos, del segmento cuyo audio original
    /// terminó en `own_end_secs` del reloj de sesión.
    fn projected_lag_secs(&self, own_end_secs: f64) -> f64;
}

/// Sin cola: un segmento suelto no tiene nada por delante en la reproducción,
/// así que su atraso proyectado es siempre cero.
pub struct NoQueue;

impl LagSource for NoQueue {
    fn projected_lag_secs(&self, _own_end_secs: f64) -> f64 {
        0.0
    }
}

/// Lo registrado de un segmento de la cadena de reproducción.
#[derive(Debug, Default)]
struct SegmentRecord {
    /// Instante, en el reloj de sesión, en que llegó su primer bloque.
    emission_secs: Option<f64>,
    /// Duración realmente entregada, registrada al completar el segmento.
    delivered_secs: Option<f64>,
    /// Inicio informado por el navegador (`output.played`), ya convertido
    /// al reloj de sesión.
    reported_start_secs: Option<f64>,
}

/// Línea de tiempo de salida de la sesión en vivo.
///
/// Recorre la cadena en cada consulta, sin cachear un escalar entre
/// consultas: un `output.played` tardío corrige la cadena antes de la
/// siguiente planificación. La cadena se detiene en el último segmento con
/// duración registrada; sus predecesores sin duración aportan duración 0
/// con inicio en su emisión o en su inicio informado. El segmento en curso,
/// que aún no tiene duración, no entra en la cadena. Los segmentos en modo
/// original no se registran: su salida no ocupa la línea del doblaje.
pub struct OutputTimeline {
    /// Origen común del reloj de sesión (el mismo de `session_ms`).
    origin: Instant,
    records: Mutex<BTreeMap<u32, SegmentRecord>>,
}

impl OutputTimeline {
    /// Línea nueva sobre el origen del reloj de sesión.
    pub fn new(origin: Instant) -> Self {
        Self {
            origin,
            records: Mutex::new(BTreeMap::new()),
        }
    }

    /// Segundos transcurridos desde el origen de la sesión.
    pub fn now_secs(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<u32, SegmentRecord>> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Anota la emisión del primer bloque de un segmento.
    pub fn note_first_audio(&self, segment_id: u32) {
        let now = self.origin.elapsed().as_secs_f64();
        self.lock().entry(segment_id).or_default().emission_secs = Some(now);
    }

    /// Anota la duración entregada de un segmento al completarse. Un
    /// segmento que falló sin audio nunca llega aquí y no entra en la
    /// cadena; el siguiente se proyecta desde su propia emisión.
    pub fn note_delivered(&self, segment_id: u32, delivered_secs: f64) {
        let mut records = self.lock();
        if let Some(record) = records.get_mut(&segment_id) {
            record.delivered_secs = Some(delivered_secs);
        }
    }

    /// Anota el inicio informado por el navegador, ya convertido al reloj
    /// de sesión. Un aviso sin emisión registrada previa se ignora: solo
    /// puede sonar lo que ya llegó.
    pub fn note_played(&self, segment_id: u32, start_secs: f64) {
        let mut records = self.lock();
        if let Some(record) = records.get_mut(&segment_id) {
            record.reported_start_secs = Some(start_secs);
        }
    }
}

impl LagSource for OutputTimeline {
    fn projected_lag_secs(&self, own_end_secs: f64) -> f64 {
        let records = self.lock();
        let last_with_duration = records
            .iter()
            .rev()
            .find(|(_, record)| record.delivered_secs.is_some())
            .map(|(id, _)| *id);
        let mut free: Option<f64> = None;
        if let Some(last) = last_with_duration {
            for record in records.range(..=last).map(|(_, record)| record) {
                let start = match record.reported_start_secs {
                    Some(reported) => reported,
                    None => match (record.emission_secs, free) {
                        (Some(emission), Some(free_at)) => emission.max(free_at),
                        (Some(emission), None) => emission,
                        (None, _) => free.unwrap_or(0.0),
                    },
                };
                free = Some(start + record.delivered_secs.unwrap_or(0.0));
            }
        }
        let release_at = free.unwrap_or(0.0);
        let now = self.origin.elapsed().as_secs_f64();
        (now + FIRST_AUDIO_LATENCY_SECS).max(release_at) - own_end_secs
    }
}

/// Convierte el inicio que informa `output.played` al reloj de sesión.
///
/// El navegador cuenta muestras nativas desde su origen; si esa cuenta
/// difiere de la llegada en más de 0,5 s en cualquier sentido (entrada
/// terminada, aviso tardío o desfase de orígenes), manda la llegada. En
/// cualquier otro caso manda la cuenta por muestra.
pub fn converted_start(input_sample: u64, native_rate: u32, arrival_secs: f64) -> f64 {
    let by_sample = input_sample as f64 / f64::from(native_rate);
    if (by_sample - arrival_secs).abs() > 0.5 {
        arrival_secs
    } else {
        by_sample
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `own_end` en 0: el atraso proyectado es el fin de la cadena, salvo
    /// cuando domina `ahora + FIRST_AUDIO_LATENCY_SECS` (≈0,9 s en pruebas).
    fn chain_end(timeline: &OutputTimeline) -> f64 {
        timeline.projected_lag_secs(0.0)
    }

    #[test]
    fn no_queue_always_projects_zero() {
        assert_eq!(NoQueue.projected_lag_secs(5.0), 0.0);
        assert_eq!(NoQueue.projected_lag_secs(0.0), 0.0);
    }

    /// Con solape, el segundo segmento espera a que termine el primero:
    /// seg0 emite en 1 y entrega 4 (libre en 5); seg1 emite en 3 y entrega
    /// 2: empieza en 5 y la cadena queda libre en 7.
    #[test]
    fn chain_waits_when_segments_overlap() {
        let timeline = OutputTimeline::new(Instant::now());
        timeline.lock().insert(
            0,
            SegmentRecord {
                emission_secs: Some(1.0),
                delivered_secs: Some(4.0),
                reported_start_secs: None,
            },
        );
        timeline.lock().insert(
            1,
            SegmentRecord {
                emission_secs: Some(3.0),
                delivered_secs: Some(2.0),
                reported_start_secs: None,
            },
        );
        assert!((chain_end(&timeline) - 7.0).abs() < 1e-9);
    }

    /// Con hueco, el segundo segmento empieza en su propia emisión:
    /// seg0 ocupa [1, 3); seg1 emite en 10 y entrega 2: libre en 12.
    #[test]
    fn chain_follows_the_emission_when_there_is_a_gap() {
        let timeline = OutputTimeline::new(Instant::now());
        timeline.lock().insert(
            0,
            SegmentRecord {
                emission_secs: Some(1.0),
                delivered_secs: Some(2.0),
                reported_start_secs: None,
            },
        );
        timeline.lock().insert(
            1,
            SegmentRecord {
                emission_secs: Some(10.0),
                delivered_secs: Some(2.0),
                reported_start_secs: None,
            },
        );
        assert!((chain_end(&timeline) - 12.0).abs() < 1e-9);
    }

    /// Un `output.played` tardío corrige la cadena antes de la siguiente
    /// planificación: seg0 emitió en 0 y entregó 5 (libre en 5); seg1 emitió
    /// en 6 y entregó 1 (libre en 7). Al informar que seg0 sonó en 8, la
    /// cadena se recalcula: seg0 libera en 13 y seg1 empieza ahí y libera
    /// en 14.
    #[test]
    fn late_played_report_corrects_the_chain() {
        let timeline = OutputTimeline::new(Instant::now());
        timeline.lock().insert(
            0,
            SegmentRecord {
                emission_secs: Some(0.0),
                delivered_secs: Some(5.0),
                reported_start_secs: None,
            },
        );
        timeline.lock().insert(
            1,
            SegmentRecord {
                emission_secs: Some(6.0),
                delivered_secs: Some(1.0),
                reported_start_secs: None,
            },
        );
        assert!((chain_end(&timeline) - 7.0).abs() < 1e-9);
        timeline.note_played(0, 8.0);
        assert!((chain_end(&timeline) - 14.0).abs() < 1e-9);
    }

    /// Un segmento sin duración registrada antes del último con duración
    /// aporta duración 0 desde su emisión: seg0 emite en 8 sin entregar;
    /// seg1 emite en 3 y entrega 2: empieza en 8 y libera en 10. El
    /// segmento en curso (con emisión y sin duración, tras el último con
    /// duración) no entra en la cadena.
    #[test]
    fn undelivered_predecessor_contributes_zero_and_current_is_excluded() {
        let timeline = OutputTimeline::new(Instant::now());
        timeline.lock().insert(
            0,
            SegmentRecord {
                emission_secs: Some(8.0),
                delivered_secs: None,
                reported_start_secs: None,
            },
        );
        timeline.lock().insert(
            1,
            SegmentRecord {
                emission_secs: Some(3.0),
                delivered_secs: Some(2.0),
                reported_start_secs: None,
            },
        );
        timeline.lock().insert(
            2,
            SegmentRecord {
                emission_secs: Some(20.0),
                delivered_secs: None,
                reported_start_secs: None,
            },
        );
        assert!((chain_end(&timeline) - 10.0).abs() < 1e-9);
    }

    /// Sin nada entregado, la proyección es la latencia del primer audio
    /// menos el fin propio.
    #[test]
    fn empty_chain_projects_first_audio_latency() {
        let timeline = OutputTimeline::new(Instant::now());
        let projected = timeline.projected_lag_secs(2.0);
        assert!(
            (projected - (FIRST_AUDIO_LATENCY_SECS - 2.0)).abs() < 0.05,
            "proyectado {projected}"
        );
    }

    #[test]
    fn converted_start_prefers_the_sample_count_within_half_a_second() {
        // 48 480 muestras a 48 kHz son 1,01 s; llegada 1,2 s: manda la cuenta.
        let start = converted_start(48_480, 48_000, 1.2);
        assert!((start - 1.01).abs() < 1e-9, "inicio {start}");
    }

    #[test]
    fn converted_start_prefers_the_arrival_when_the_count_disagrees() {
        // La cuenta dice 1,0 s pero el aviso llegó a los 30 s (entrada
        // terminada): manda la llegada.
        let start = converted_start(48_000, 48_000, 30.0);
        assert!((start - 30.0).abs() < 1e-9, "inicio {start}");
        // Y al revés: la cuenta se adelantó al reloj de sesión.
        let start = converted_start(48_000 * 10, 48_000, 1.0);
        assert!((start - 1.0).abs() < 1e-9, "inicio {start}");
    }
}
