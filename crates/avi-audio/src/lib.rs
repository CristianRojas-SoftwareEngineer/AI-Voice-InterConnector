// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

#![cfg_attr(not(test), deny(clippy::let_underscore_must_use))]

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Nombre de la variable de entorno que fija el techo de la grabación push-to-talk.
const PUSH_TO_TALK_MAX_SECS_VAR: &str = "AVI_PUSH_TO_TALK_MAX_SECS";

/// Techo de seguridad, en segundos, de la grabación push-to-talk: el valor de
/// `AVI_PUSH_TO_TALK_MAX_SECS`, o 300 si la variable no está definida. Una
/// variable definida que no sea un entero sin signo válido es un error.
pub fn push_to_talk_max_secs() -> Result<u64> {
    match std::env::var(PUSH_TO_TALK_MAX_SECS_VAR) {
        Ok(value) => parse_push_to_talk_max_secs(&value),
        Err(std::env::VarError::NotPresent) => Ok(300),
        Err(std::env::VarError::NotUnicode(_)) => Err(anyhow!(
            "{PUSH_TO_TALK_MAX_SECS_VAR} no es texto Unicode; debe ser un entero de segundos"
        )),
    }
}

/// Interpreta el valor de `AVI_PUSH_TO_TALK_MAX_SECS` como entero de segundos.
fn parse_push_to_talk_max_secs(value: &str) -> Result<u64> {
    value.trim().parse().map_err(|_| {
        anyhow!(
            "{PUSH_TO_TALK_MAX_SECS_VAR}='{value}' no es válida; debe ser un entero de segundos \
             sin signo"
        )
    })
}

/// Duración, en segundos, de un WAV leída de su cabecera sin decodificar las
/// muestras; `None` si el archivo no existe o no es un WAV legible.
pub fn wav_duration_secs(path: &Path) -> Option<f64> {
    let reader = hound::WavReader::open(path).ok()?;
    wav_reader_duration_secs(&reader)
}

/// Igual que [`wav_duration_secs`] pero sobre un WAV ya en memoria; `None` si los
/// bytes no son un WAV legible.
pub fn wav_bytes_duration_secs(bytes: &[u8]) -> Option<f64> {
    let reader = hound::WavReader::new(std::io::Cursor::new(bytes)).ok()?;
    wav_reader_duration_secs(&reader)
}

/// Codifica muestras PCM mono int16 en un WAV de la frecuencia indicada.
pub fn encode_pcm_mono_wav(pcm: &[i16], sample_rate: u32) -> Result<Vec<u8>, hound::Error> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec)?;
        for &sample in pcm {
            writer.write_sample(sample)?;
        }
        writer.finalize()?;
    }
    Ok(cursor.into_inner())
}

/// Duración de la cabecera: tramas (muestras por canal) entre la frecuencia.
fn wav_reader_duration_secs<R: std::io::Read>(reader: &hound::WavReader<R>) -> Option<f64> {
    let rate = reader.spec().sample_rate;
    (rate > 0).then(|| reader.duration() as f64 / rate as f64)
}

/// Representación pública de un dispositivo de audio. `name` y `latency_ms` son
/// `None` cuando el backend no los expone: no se inventa ningún valor.
pub struct AudioDevice {
    pub id: usize,
    pub name: Option<String>,
    pub latency_ms: Option<f32>,
}

/// Latencia estimada, en milisegundos, de un buffer de salida: tamaño mínimo del
/// buffer entre la frecuencia de muestreo. `None` si el backend no informa el
/// tamaño del buffer o la frecuencia es 0.
fn estimate_latency_ms(buffer_size: &cpal::SupportedBufferSize, sample_rate: u32) -> Option<f32> {
    match buffer_size {
        cpal::SupportedBufferSize::Range { min, .. } if sample_rate > 0 => {
            Some(*min as f32 / sample_rate as f32 * 1000.0)
        }
        _ => None,
    }
}

/// Indica si el kind invalida el stream y debe terminar la operación.
fn is_fatal(kind: cpal::ErrorKind) -> bool {
    match kind {
        // Un xrun señala una discontinuidad transitoria, no la muerte del stream.
        cpal::ErrorKind::Xrun
        // La promoción de prioridad fue denegada, pero el stream sigue activo.
        | cpal::ErrorKind::RealtimeDenied
        // El backend cambió de dispositivo y mantiene el stream en el nuevo.
        | cpal::ErrorKind::DeviceChanged => false,
        // Los kinds desconocidos también se consideran fatales.
        _ => true,
    }
}

/// Crea el callback de error de un stream: marca `failed` solo si el error es
/// fatal (invalida el stream y termina la operación). No escribe nada: el
/// fallo llega al usuario como error tipado desde [`ensure_stream_alive`].
/// Los errores transitorios (`Xrun`, `RealtimeDenied`, `DeviceChanged`) no
/// marcan el flag; el stream continúa entregando muestras.
fn stream_error_callback(failed: &Arc<AtomicBool>) -> impl FnMut(cpal::Error) + Send + 'static {
    let failed = Arc::clone(failed);
    move |err| {
        if is_fatal(err.kind()) {
            failed.store(true, Ordering::SeqCst);
        }
    }
}

/// Devuelve error si el callback de error fatal del stream marcó un fallo.
fn ensure_stream_alive(failed: &AtomicBool, operation: &str) -> Result<()> {
    if failed.load(Ordering::SeqCst) {
        return Err(anyhow!("El stream de audio falló durante {operation}"));
    }
    Ok(())
}

/// Despacha `$body` con `$t` fijado al tipo Rust del `SampleFormat` dado. Es el
/// único sitio que enumera los formatos de muestra: reproducción y captura lo
/// comparten en lugar de repetir una rama por formato. Los formatos que cpal no
/// sabe convertir a `f32` (los DSD de 1 bit) terminan en error.
macro_rules! with_sample_type {
    ($format:expr, $t:ident => $body:expr) => {
        match $format {
            SampleFormat::I8 => {
                type $t = i8;
                $body
            }
            SampleFormat::I16 => {
                type $t = i16;
                $body
            }
            SampleFormat::I24 => {
                type $t = cpal::I24;
                $body
            }
            SampleFormat::I32 => {
                type $t = i32;
                $body
            }
            SampleFormat::I64 => {
                type $t = i64;
                $body
            }
            SampleFormat::U8 => {
                type $t = u8;
                $body
            }
            SampleFormat::U16 => {
                type $t = u16;
                $body
            }
            SampleFormat::U24 => {
                type $t = cpal::U24;
                $body
            }
            SampleFormat::U32 => {
                type $t = u32;
                $body
            }
            SampleFormat::U64 => {
                type $t = u64;
                $body
            }
            SampleFormat::F32 => {
                type $t = f32;
                $body
            }
            SampleFormat::F64 => {
                type $t = f64;
                $body
            }
            other => Err(anyhow!(
                "Formato de muestra no soportado por el dispositivo: {other:?}"
            )),
        }
    };
}

/// Rellena `data` con las muestras `f32` pendientes convertidas al tipo `T` del
/// dispositivo y avanza `idx`; lo que sobra se rellena con el silencio de `T`
/// (`EQUILIBRIUM`, que no es 0 en los formatos sin signo).
fn fill_converted<T: SizedSample + FromSample<f32>>(
    data: &mut [T],
    samples: &[f32],
    idx: &mut usize,
) {
    for out in data.iter_mut() {
        if *idx < samples.len() {
            *out = T::from_sample(samples[*idx].clamp(-1.0, 1.0));
            *idx += 1;
        } else {
            *out = T::EQUILIBRIUM;
        }
    }
}

/// Construye el stream de salida para el formato de muestra `T` del dispositivo,
/// convirtiendo cada `f32` normalizado con `T::from_sample`.
fn build_playback_stream<T: SizedSample + FromSample<f32> + 'static>(
    device: &cpal::Device,
    config: StreamConfig,
    samples: Vec<f32>,
    sample_idx: Arc<Mutex<usize>>,
    failed: &Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            let mut idx = acquire_lock(&sample_idx, "índice de reproducción");
            fill_converted(data, &samples, &mut idx);
        },
        stream_error_callback(failed),
        None,
    )?)
}

/// Construye el stream de entrada para el formato de muestra `T` del
/// dispositivo, acumulando las muestras normalizadas a `f32`.
fn build_capture_stream<T: SizedSample + 'static>(
    device: &cpal::Device,
    config: StreamConfig,
    recorded: Arc<Mutex<Vec<f32>>>,
    failed: &Arc<AtomicBool>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    Ok(device.build_input_stream(
        config,
        move |data: &[T], _| {
            let mut buffer = acquire_lock(&recorded, "buffer de grabación");
            buffer.extend(data.iter().map(|&s| f32::from_sample(s)));
        },
        stream_error_callback(failed),
        None,
    )?)
}

/// Intervalo con el que las esperas comprueban si el stream falló.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Espera `duration` comprobando cada [`POLL_INTERVAL`] que el stream siga
/// vivo. En cada vuelta llama a `on_poll` con el tiempo transcurrido.
fn wait_checking_stream(
    duration: Duration,
    failed: &AtomicBool,
    operation: &str,
    on_poll: &mut dyn FnMut(Duration),
) -> Result<()> {
    let start = Instant::now();
    let deadline = start + duration;
    loop {
        ensure_stream_alive(failed, operation)?;
        on_poll(start.elapsed());
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(POLL_INTERVAL));
    }
}

/// Observador del progreso de una grabación con micrófono. La biblioteca no
/// escribe en la terminal: quien graba decide cómo mostrar el avance. Los
/// métodos se llaman desde el hilo que graba, de ahí `Send + Sync`.
pub trait CaptureObserver: Send + Sync {
    /// La grabación empezó. `max` es su tope y `until_enter` indica si la
    /// detiene el usuario con Enter.
    fn started(&self, max: Duration, until_enter: bool);
    /// Avance de la grabación: tiempo grabado y nivel, en dBFS, de los últimos
    /// 100 ms. Se llama en cada vuelta del sondeo de 50 ms.
    fn progress(&self, elapsed: Duration, level_dbfs: f32);
    /// La grabación terminó porque venció su tope, no porque la detuviera el
    /// usuario.
    fn limit_reached(&self);
}

/// Suelo, en dBFS, de los niveles que se informan: el silencio digital.
const LEVEL_FLOOR_DBFS: f32 = -90.0;

/// Ventana, en milisegundos, con la que se mide el nivel.
const LEVEL_WINDOW_MS: u32 = 100;

/// Nivel, en dBFS, por debajo del cual la ventana más fuerte de una grabación
/// se considera silencio.
pub const SILENCE_THRESHOLD_DBFS: f32 = -43.0;

/// Convierte la suma de cuadrados de `count` muestras normalizadas en dBFS, con
/// el suelo de [`LEVEL_FLOOR_DBFS`].
fn rms_dbfs(sum_squares: f64, count: usize) -> f32 {
    if count == 0 {
        return LEVEL_FLOOR_DBFS;
    }
    let rms = (sum_squares / count as f64).sqrt();
    if rms <= 0.0 {
        return LEVEL_FLOOR_DBFS;
    }
    ((20.0 * rms.log10()) as f32).max(LEVEL_FLOOR_DBFS)
}

/// Nivel, en dBFS, de los últimos 100 ms del búfer compartido de grabación. El
/// búfer guarda `f32` entrelazados a la frecuencia y los canales del
/// dispositivo, así que 100 ms son `sample_rate × channels / 10` muestras.
fn recent_level_dbfs(recorded: &Mutex<Vec<f32>>, sample_rate: u32, channels: usize) -> f32 {
    let window = (sample_rate as usize * channels * LEVEL_WINDOW_MS as usize / 1000).max(1);
    let buffer = acquire_lock(recorded, "buffer de grabación");
    let tail = &buffer[buffer.len().saturating_sub(window)..];
    let sum: f64 = tail.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    rms_dbfs(sum, tail.len())
}

/// RMS más alto, en dBFS, entre las ventanas consecutivas de 100 ms de `pcm`
/// (mono, a `rate` Hz). Si el audio es más corto que una ventana, se mide
/// entero. Sirve para decidir si una grabación fue silencio comparándola con
/// [`SILENCE_THRESHOLD_DBFS`]; un audio vacío da el suelo de −90.
pub fn loudest_window_dbfs(pcm: &[i16], rate: u32) -> f32 {
    let window = (rate as usize * LEVEL_WINDOW_MS as usize / 1000).max(1);
    let level = |chunk: &[i16]| {
        let sum: f64 = chunk
            .iter()
            .map(|&s| {
                let v = f64::from(s) / 32768.0;
                v * v
            })
            .sum();
        rms_dbfs(sum, chunk.len())
    };
    if pcm.len() < window {
        return level(pcm);
    }
    pcm.chunks_exact(window)
        .map(level)
        .fold(LEVEL_FLOOR_DBFS, f32::max)
}

/// Causa por la que terminó la espera de la grabación push-to-talk.
#[derive(Debug, PartialEq, Eq)]
enum StopReason {
    /// El usuario pulsó Enter.
    Enter,
    /// Venció el techo de duración.
    Limit,
}

/// Espera el fin de una grabación push-to-talk: Enter (mensaje `Ok` del canal),
/// el vencimiento de `max` o un fallo fatal del stream. Es un error que falle la
/// lectura de stdin, que el hilo lector desaparezca sin avisar o que el stream
/// quede invalidado. En cada vuelta llama a `on_poll` con el tiempo grabado.
fn wait_for_stop(
    rx: &std::sync::mpsc::Receiver<std::io::Result<()>>,
    max: Duration,
    failed: &AtomicBool,
    on_poll: &mut dyn FnMut(Duration),
) -> Result<StopReason> {
    use std::sync::mpsc::RecvTimeoutError;
    let start = Instant::now();
    let deadline = start + max;
    loop {
        ensure_stream_alive(failed, "la grabación")?;
        on_poll(start.elapsed());
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(StopReason::Limit);
        }
        match rx.recv_timeout(remaining.min(POLL_INTERVAL)) {
            Ok(Ok(())) => return Ok(StopReason::Enter),
            Ok(Err(err)) => {
                return Err(anyhow!(
                    "No se pudo leer stdin para detener la grabación: {err}"
                ))
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(anyhow!(
                    "El lector de stdin terminó sin señalar la parada de la grabación"
                ))
            }
        }
    }
}

/// Toma el mutex de audio recuperando el veneno en lugar de propagarlo.
///
/// Un hilo que muere con el mutex tomado lo deja envenenado, y el siguiente
/// `lock()` devuelve `Err` con el guard dentro. Un `unwrap()` convertiría ese
/// estado recuperable en un pánico que tumba el proceso desde el hilo de
/// audio, así que el veneno deja traza y la operación continúa sobre el estado
/// recuperado (`PoisonError::into_inner`): lo que envenenó el mutex fue el
/// pánico del hilo anterior, no el dato que guarda.
fn acquire_lock<'a, T>(mutex: &'a Mutex<T>, label: &str) -> std::sync::MutexGuard<'a, T> {
    mutex.lock().unwrap_or_else(|poisoned| {
        avi_term::line::warn(format!(
            "El mutex «{label}» está envenenado; se sigue sobre el estado recuperado"
        ));
        poisoned.into_inner()
    })
}

/// El sistema no tiene la librería del backend de audio, o la tiene sin alguna
/// de las funciones que se usan. En Linux, `cpal` usa ALSA, que se carga en
/// tiempo de ejecución: sin ella el resto de la app funciona y solo fallan las
/// operaciones de audio, con este error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioBackendUnavailable {
    /// Librería del sistema que falta o está incompleta.
    pub library: &'static str,
    /// Función que la librería cargada no define; `None` si la librería falta.
    pub missing: Option<String>,
}

impl std::fmt::Display for AudioBackendUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.missing {
            Some(symbol) => write!(
                f,
                "No hay audio en este sistema: la librería {} (ALSA) no define {symbol}, \
                 así que no se puede reproducir ni grabar audio.",
                self.library
            ),
            None => write!(
                f,
                "No hay audio en este sistema: falta la librería {} (ALSA), \
                 así que no se puede reproducir ni grabar audio.",
                self.library
            ),
        }
    }
}

impl std::error::Error for AudioBackendUnavailable {}

// Fallos del entorno de audio y de la captura tipados para que la CLI los
// clasifique por su tipo con `downcast_ref` y no por el texto del mensaje:
// la falta de entrada o salida predeterminada es un recurso ausente del
// sistema, no un fallo del producto, y el audio vacío es una entrada inválida.

/// El sistema no tiene dispositivo de entrada (micrófono) predeterminado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoInputDevice;

impl std::fmt::Display for NoInputDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No hay un dispositivo de entrada predeterminado.")
    }
}

impl std::error::Error for NoInputDevice {}

/// El sistema no tiene dispositivo de salida predeterminado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoOutputDevice;

impl std::fmt::Display for NoOutputDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No hay un dispositivo de salida predeterminado.")
    }
}

impl std::error::Error for NoOutputDevice {}

/// La captura de micrófono terminó sin ninguna muestra.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmptyAudio;

impl std::fmt::Display for EmptyAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No se capturaron muestras de audio: el micrófono no entregó datos.")
    }
}

impl std::error::Error for EmptyAudio {}

/// Dispositivo predeterminado de una dirección (entrada o salida); `name` es
/// `None` cuando el backend no expone su nombre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultDevice {
    pub name: Option<String>,
}

/// Nombre legible de un dispositivo, o `None` si el backend no lo expone.
fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_owned())
}

/// Host de audio por defecto. En Linux, comprobar antes que ALSA se puede
/// cargar y define todas las funciones que se usan evita que `cpal` aborte al
/// inicializarla o en una llamada posterior.
#[cfg(target_os = "linux")]
fn default_host() -> std::result::Result<cpal::Host, AudioBackendUnavailable> {
    if let Err(reason) = alsa_sys::availability() {
        return Err(AudioBackendUnavailable {
            library: "libasound.so.2",
            missing: match reason {
                alsa_sys::Unavailable::Library => None,
                alsa_sys::Unavailable::Symbol(name) => Some(name.to_string_lossy().into_owned()),
            },
        });
    }
    Ok(cpal::default_host())
}

/// Host de audio por defecto: fuera de Linux el backend es parte del sistema.
#[cfg(not(target_os = "linux"))]
fn default_host() -> std::result::Result<cpal::Host, AudioBackendUnavailable> {
    Ok(cpal::default_host())
}

/// Audio en cola, en milisegundos, que el reproductor incremental espera antes de
/// empezar a sonar. Cubre el hueco entre el primer fragmento del motor (160 ms de
/// audio) y el segundo, que se midió en 0,12–0,19 s: con menos colchón la cola se
/// vaciaría justo tras empezar.
pub const STREAM_PREBUFFER_MS: u64 = 300;

/// Tiempo que se deja correr el dispositivo tras consumir la última muestra de la
/// cola, para que el audio que ya está en su búfer interno no se corte al soltar el
/// flujo.
const STREAM_TAIL_DRAIN: Duration = Duration::from_millis(100);

/// Datos de una reproducción incremental ya terminada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlaybackStats {
    /// Instante en que se entregó al dispositivo la primera muestra; `None` si no
    /// llegó ningún audio.
    pub first_audio_at: Option<Instant>,
    /// Veces que la cola se vació con la entrega en curso y hubo que pausar.
    pub stalls: u32,
}

/// Remuestreador lineal por fragmentos. Conserva entre llamadas la posición de
/// salida y las muestras de entrada que aún hacen falta, de modo que el resultado
/// de pasar el audio en trozos de cualquier tamaño es el mismo que el de
/// [`resample_linear`] sobre el audio completo.
struct StreamResampler {
    /// Muestras de entrada por muestra de salida.
    ratio: f64,
    /// Entrada aún no descartada; su primer elemento es la muestra global `base`.
    pending: Vec<f32>,
    base: u64,
    /// Total de muestras de entrada recibidas.
    total: u64,
    /// Índice de la siguiente muestra de salida.
    next_out: u64,
    identity: bool,
}

impl StreamResampler {
    fn new(from_rate: u32, to_rate: u32) -> Self {
        Self {
            ratio: from_rate as f64 / to_rate as f64,
            pending: Vec::new(),
            base: 0,
            total: 0,
            next_out: 0,
            identity: from_rate == to_rate,
        }
    }

    /// Interpola la muestra de salida `index`, acotando la vecina derecha a la última
    /// muestra recibida (solo lo que hace falta al cerrar la entrega).
    fn interpolate(&self, index: u64) -> f32 {
        let src = index as f64 * self.ratio;
        let floor = src.floor() as u64;
        let ceil = (floor + 1).min(self.total - 1);
        let frac = (src - floor as f64) as f32;
        let at = |i: u64| self.pending[(i - self.base) as usize];
        at(floor) * (1.0 - frac) + at(ceil) * frac
    }

    /// Descarta la entrada que ninguna salida futura volverá a leer.
    fn discard_consumed(&mut self) {
        let keep_from = ((self.next_out as f64 * self.ratio).floor() as u64).min(self.total);
        let drop = (keep_from - self.base) as usize;
        self.pending.drain(..drop);
        self.base = keep_from;
    }

    /// Añade un fragmento y devuelve las muestras de salida que ya se pueden calcular,
    /// es decir, las que tienen disponible su muestra vecina derecha.
    fn push(&mut self, input: &[f32]) -> Vec<f32> {
        if self.identity {
            return input.to_vec();
        }
        self.pending.extend_from_slice(input);
        self.total += input.len() as u64;
        let mut out = Vec::new();
        loop {
            let floor = (self.next_out as f64 * self.ratio).floor() as u64;
            if floor + 1 >= self.total {
                break;
            }
            out.push(self.interpolate(self.next_out));
            self.next_out += 1;
        }
        self.discard_consumed();
        out
    }

    /// Cierra la entrega y devuelve las muestras de salida que quedaban, con la
    /// misma longitud total que daría [`resample_linear`].
    fn finish(&mut self) -> Vec<f32> {
        if self.identity || self.total == 0 {
            return Vec::new();
        }
        let target_len = (self.total as f64 / self.ratio) as u64;
        let mut out = Vec::new();
        while self.next_out < target_len {
            out.push(self.interpolate(self.next_out));
            self.next_out += 1;
        }
        out
    }
}

/// Fase de la cola de reproducción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QueuePhase {
    /// Acumulando audio hasta alcanzar el colchón.
    Buffering,
    /// Entregando muestras al dispositivo.
    Playing,
    /// La entrega terminó y la cola se vació.
    Done,
}

/// Cola de reproducción incremental, sin dependencia del dispositivo. Guarda audio
/// mono ya a la tasa del dispositivo y decide cuándo empezar a sonar, cuándo
/// pausar por falta de audio y cuándo terminó.
struct PlaybackQueue {
    samples: std::collections::VecDeque<f32>,
    /// Muestras mono en cola con las que empieza a sonar.
    prebuffer: usize,
    phase: QueuePhase,
    /// La entrega terminó: no llegará más audio.
    delivery_finished: bool,
    stalls: u32,
    first_audio_at: Option<Instant>,
}

impl PlaybackQueue {
    fn new(prebuffer: usize) -> Self {
        Self {
            samples: std::collections::VecDeque::new(),
            prebuffer,
            phase: QueuePhase::Buffering,
            delivery_finished: false,
            stalls: 0,
            first_audio_at: None,
        }
    }

    fn push(&mut self, samples: &[f32]) {
        self.samples.extend(samples.iter().copied());
    }

    /// Marca que no llegará más audio.
    fn finish_delivery(&mut self) {
        self.delivery_finished = true;
    }

    /// Descarta lo pendiente y da la reproducción por terminada.
    fn clear(&mut self) {
        self.samples.clear();
        self.delivery_finished = true;
        self.phase = QueuePhase::Done;
    }

    fn started(&self) -> bool {
        self.first_audio_at.is_some()
    }

    fn is_done(&self) -> bool {
        self.phase == QueuePhase::Done
    }

    fn stats(&self) -> PlaybackStats {
        PlaybackStats {
            first_audio_at: self.first_audio_at,
            stalls: self.stalls,
        }
    }

    /// Siguiente muestra mono para el dispositivo, o `None` si toca silencio. Aquí
    /// están las transiciones: empieza al alcanzar el colchón (o al terminar la
    /// entrega con algo en cola); si la cola se vacía con la entrega en curso cuenta un
    /// corte y vuelve a esperar el colchón; si se vacía tras terminar, acaba sin
    /// contar corte.
    fn next_sample(&mut self) -> Option<f32> {
        if self.phase == QueuePhase::Buffering {
            let ready = self.samples.len() >= self.prebuffer
                || (self.delivery_finished && !self.samples.is_empty());
            if ready {
                self.phase = QueuePhase::Playing;
            } else if self.delivery_finished {
                self.phase = QueuePhase::Done;
            }
        }
        if self.phase != QueuePhase::Playing {
            return None;
        }
        match self.samples.pop_front() {
            Some(sample) => {
                if self.first_audio_at.is_none() {
                    self.first_audio_at = Some(Instant::now());
                }
                Some(sample)
            }
            None if self.delivery_finished => {
                self.phase = QueuePhase::Done;
                None
            }
            None => {
                self.stalls += 1;
                self.phase = QueuePhase::Buffering;
                None
            }
        }
    }

    /// Rellena un búfer entrelazado del dispositivo: duplica el audio mono en todos
    /// los canales y, donde no hay audio, escribe el silencio de `T` (`EQUILIBRIUM`,
    /// que no es 0 en los formatos sin signo).
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        for frame in data.chunks_mut(channels.max(1)) {
            match self.next_sample() {
                Some(sample) => {
                    let value = T::from_sample(sample.clamp(-1.0, 1.0));
                    frame.fill(value);
                }
                None => frame.fill(T::EQUILIBRIUM),
            }
        }
    }
}

/// Construye el flujo de salida del reproductor incremental para el formato de
/// muestra `T` del dispositivo.
fn build_stream_playback<T: SizedSample + FromSample<f32> + 'static>(
    device: &cpal::Device,
    config: StreamConfig,
    queue: Arc<Mutex<PlaybackQueue>>,
    failed: &Arc<AtomicBool>,
) -> Result<cpal::Stream> {
    let channels = config.channels as usize;
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], _| {
            acquire_lock(&queue, "cola de reproducción").fill(data, channels);
        },
        stream_error_callback(failed),
        None,
    )?)
}

/// Reproductor incremental: recibe audio mono PCM de 16 bits por fragmentos con
/// [`StreamPlayer::push`], lo remuestrea a la tasa del dispositivo y lo reproduce
/// desde una cola. Empieza a sonar al reunir [`STREAM_PREBUFFER_MS`] de audio; si la
/// cola se vacía con la entrega en curso, pausa (y cuenta un corte) hasta recuperar
/// el colchón. Debe usarse desde el hilo que lo creó.
pub struct StreamPlayer {
    queue: Arc<Mutex<PlaybackQueue>>,
    resampler: Mutex<StreamResampler>,
    failed: Arc<AtomicBool>,
    stream: cpal::Stream,
}

impl StreamPlayer {
    /// Añade un fragmento de audio a la cola. Falla si el flujo de audio murió.
    pub fn push(&self, pcm: &[i16]) -> Result<()> {
        ensure_stream_alive(&self.failed, "la reproducción")?;
        let input: Vec<f32> = pcm.iter().map(|&s| f32::from(s) / 32768.0).collect();
        let output = acquire_lock(&self.resampler, "remuestreador").push(&input);
        acquire_lock(&self.queue, "cola de reproducción").push(&output);
        Ok(())
    }

    /// Si ya se entregó alguna muestra al dispositivo.
    pub fn started(&self) -> bool {
        acquire_lock(&self.queue, "cola de reproducción").started()
    }

    /// Estadísticas de la reproducción en vivo: el instante de la primera
    /// muestra entregada al dispositivo (`None` si aún no llegó ninguna) y los
    /// cortes hasta ahora. Se leen bajo el mismo cerrojo que [`Self::started`].
    pub fn live_stats(&self) -> PlaybackStats {
        acquire_lock(&self.queue, "cola de reproducción").stats()
    }

    /// Marca el fin de la entrega, espera a que se reproduzca lo que queda y
    /// devuelve las estadísticas. Falla si el flujo de audio muere antes.
    /// Llama a `on_tick` en cada vuelta de la espera con las estadísticas en
    /// vivo, para que quien llama pueda repintar su indicador y reflejar la
    /// primera muestra y los cortes mientras suena el audio.
    pub fn finish(self, on_tick: &mut dyn FnMut(PlaybackStats)) -> Result<PlaybackStats> {
        let tail = acquire_lock(&self.resampler, "remuestreador").finish();
        {
            let mut queue = acquire_lock(&self.queue, "cola de reproducción");
            queue.push(&tail);
            queue.finish_delivery();
        }
        loop {
            ensure_stream_alive(&self.failed, "la reproducción")?;
            let live = {
                let queue = acquire_lock(&self.queue, "cola de reproducción");
                if queue.is_done() {
                    break;
                }
                queue.stats()
            };
            on_tick(live);
            std::thread::sleep(POLL_INTERVAL);
        }
        std::thread::sleep(STREAM_TAIL_DRAIN);
        let stats = acquire_lock(&self.queue, "cola de reproducción").stats();
        Ok(stats)
    }

    /// Detiene la reproducción de inmediato y descarta lo que había en cola.
    pub fn abort(self) {
        acquire_lock(&self.queue, "cola de reproducción").clear();
        if let Err(err) = self.stream.pause() {
            avi_term::line::warn(format!(
                "No se pudo pausar el flujo de audio al abortar: {err}"
            ));
        }
    }
}

/// Servicio de Audio sobre CPAL (Playback, Capture, Enumeración). Sin backend de
/// audio en el sistema se construye igual y cada operación falla con
/// [`AudioBackendUnavailable`].
pub struct AudioService {
    host: std::result::Result<cpal::Host, AudioBackendUnavailable>,
}

impl Default for AudioService {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioService {
    pub fn new() -> Self {
        Self {
            host: default_host(),
        }
    }

    /// Host de audio, o el error tipado si el sistema no tiene backend.
    fn host(&self) -> Result<&cpal::Host> {
        self.host.as_ref().map_err(|e| e.clone().into())
    }

    /// Dispositivo de entrada predeterminado; la captura y el informe de
    /// `devices` lo resuelven aquí para que no puedan divergir.
    fn default_input_device(&self) -> Result<cpal::Device> {
        self.host()?
            .default_input_device()
            .ok_or_else(|| NoInputDevice.into())
    }

    /// Dispositivo de salida predeterminado; la reproducción y el informe de
    /// `devices` lo resuelven aquí para que no puedan divergir.
    fn default_output_device(&self) -> Result<cpal::Device> {
        self.host()?
            .default_output_device()
            .ok_or_else(|| NoOutputDevice.into())
    }

    /// Entrada predeterminada que usaría la captura: `Ok(None)` si el sistema no
    /// tiene ninguna; solo falla si falta el backend de audio.
    pub fn default_input(&self) -> Result<Option<DefaultDevice>> {
        match self.default_input_device() {
            Ok(device) => Ok(Some(DefaultDevice {
                name: device_name(&device),
            })),
            Err(e) if e.downcast_ref::<NoInputDevice>().is_some() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Salida predeterminada que usaría la reproducción: `Ok(None)` si el sistema
    /// no tiene ninguna; solo falla si falta el backend de audio.
    pub fn default_output(&self) -> Result<Option<DefaultDevice>> {
        match self.default_output_device() {
            Ok(device) => Ok(Some(DefaultDevice {
                name: device_name(&device),
            })),
            Err(e) if e.downcast_ref::<NoOutputDevice>().is_some() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Listar dispositivos de salida de audio con estimación de latencia. Un fallo
    /// del host al enumerar es un error; un nombre o una latencia que el backend
    /// no expone quedan como `None`. Con `cpal` 0.18 enumerar salidas ya no abre
    /// la entrada de audio (micrófono), que en macOS sin sesión de usuario dejaba
    /// la consulta esperando para siempre a `coreaudiod`; la consulta de la
    /// entrada predeterminada (`default_input`) tampoco la abre: solo lee una
    /// propiedad del sistema.
    pub fn list_output_devices(&self) -> Result<Vec<AudioDevice>> {
        let output_devices = self
            .host()?
            .output_devices()
            .context("El host de audio no pudo enumerar los dispositivos de salida")?;
        Ok(output_devices
            .enumerate()
            .map(|(idx, dev)| AudioDevice {
                id: idx,
                name: device_name(&dev),
                latency_ms: dev
                    .default_output_config()
                    .ok()
                    .and_then(|c| estimate_latency_ms(c.buffer_size(), c.sample_rate())),
            })
            .collect())
    }

    /// Reproducir un archivo WAV sobre el dispositivo por defecto usando CPAL.
    /// Llama a `on_tick` en cada vuelta de la espera, para que quien llama
    /// pueda repintar su indicador mientras suena el audio.
    pub fn play_wav<P: AsRef<Path>>(&self, path: P, on_tick: &mut dyn FnMut()) -> Result<()> {
        let reader = hound::WavReader::open(path)?;
        let spec = reader.spec();
        ensure_nonzero_sample_rate(&spec)?;

        let device = self.default_output_device()?;

        // El dispositivo puede no soportar la tasa del WAV (p. ej. 24 kHz del
        // TTS); se remuestrea a la tasa nativa del dispositivo por defecto.
        let dev_config = device.default_output_config()?;
        let device_rate = dev_config.sample_rate();

        let config = StreamConfig {
            channels: spec.channels,
            sample_rate: device_rate,
            buffer_size: cpal::BufferSize::Default,
        };

        let mut samples = read_normalized_samples(reader)
            .context("El archivo WAV está truncado o tiene muestras ilegibles")?;

        if spec.sample_rate != device_rate {
            samples = resample_linear(&samples, spec.sample_rate, device_rate);
        }

        let total_samples = samples.len();
        let sample_idx = Arc::new(Mutex::new(0usize));
        let stream_failed = Arc::new(AtomicBool::new(false));

        let stream = with_sample_type!(dev_config.sample_format(), T => {
            build_playback_stream::<T>(
                &device,
                config,
                samples,
                sample_idx.clone(),
                &stream_failed,
            )
        })?;

        stream.play()?;

        // Esperar a que finalice la reproducción de las muestras; un error fatal
        // que invalide el stream la interrumpe con error.
        while *acquire_lock(&sample_idx, "índice de reproducción") < total_samples {
            ensure_stream_alive(&stream_failed, "la reproducción")?;
            on_tick();
            std::thread::sleep(POLL_INTERVAL);
        }

        Ok(())
    }

    /// Abre el dispositivo de salida predeterminado con su configuración por defecto y
    /// arranca un reproductor incremental para audio mono a `source_rate` Hz. El audio
    /// no suena hasta que [`StreamPlayer::push`] reúne [`STREAM_PREBUFFER_MS`] o la
    /// entrega termina. Falla con los mismos errores tipados que [`Self::play_wav`].
    pub fn stream_player(&self, source_rate: u32) -> Result<StreamPlayer> {
        let device = self.default_output_device()?;
        let dev_config = device.default_output_config()?;
        let device_rate = dev_config.sample_rate();
        let config = StreamConfig {
            channels: dev_config.channels(),
            sample_rate: device_rate,
            buffer_size: cpal::BufferSize::Default,
        };
        let prebuffer = (u64::from(device_rate) * STREAM_PREBUFFER_MS / 1000) as usize;
        let queue = Arc::new(Mutex::new(PlaybackQueue::new(prebuffer)));
        let failed = Arc::new(AtomicBool::new(false));
        let stream = with_sample_type!(dev_config.sample_format(), T => {
            build_stream_playback::<T>(&device, config, queue.clone(), &failed)
        })?;
        stream.play()?;
        Ok(StreamPlayer {
            queue,
            resampler: Mutex::new(StreamResampler::new(source_rate, device_rate)),
            failed,
            stream,
        })
    }

    /// Capturar audio del micrófono por N segundos remuestreado a `target_rate` Hz / mono / int16.
    /// `target_rate` debe ser una de las tasas internas soportadas (16, 24 o 48 kHz).
    /// Informa su avance al `observer`; que dure `duration_secs` es lo
    /// esperado, así que nunca llama a `limit_reached`.
    pub fn capture_mono_pcm(
        &self,
        target_rate: u32,
        duration_secs: u64,
        observer: Arc<dyn CaptureObserver>,
    ) -> Result<Vec<i16>> {
        ensure_supported_capture_rate(target_rate)?;
        let device = self.default_input_device()?;

        let config = device.default_input_config()?;
        let sample_rate = config.sample_rate();
        let channels = config.channels() as usize;

        let recorded_samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let stream_failed = Arc::new(AtomicBool::new(false));

        let stream = with_sample_type!(config.sample_format(), T => {
            build_capture_stream::<T>(
                &device,
                config.config(),
                recorded_samples.clone(),
                &stream_failed,
            )
        })?;

        stream.play()?;
        observer.started(Duration::from_secs(duration_secs), false);
        wait_checking_stream(
            Duration::from_secs(duration_secs),
            &stream_failed,
            "la captura",
            &mut |elapsed| {
                observer.progress(
                    elapsed,
                    recent_level_dbfs(&recorded_samples, sample_rate, channels),
                );
            },
        )?;
        drop(stream);

        let raw_samples = acquire_lock(&recorded_samples, "buffer de grabación").clone();
        let raw_samples = ensure_captured_samples_non_empty(raw_samples)?;
        finish(raw_samples, channels, sample_rate, target_rate)
    }

    /// Capturar audio del micrófono en modo push-to-talk: graba hasta que el
    /// usuario pulse Enter, con un techo de seguridad configurable por
    /// `AVI_PUSH_TO_TALK_MAX_SECS` (default 300 s) que detiene la grabación y
    /// devuelve lo capturado hasta ese punto (no es un error). `max_secs` es un
    /// techo adicional que fija quien llama; rige el menor entre `max_secs` y el
    /// del entorno (`u64::MAX` deja solo el del entorno). Comparte
    /// formato de salida (`target_rate` Hz, mono, int16) con `capture_mono_pcm`.
    /// Devuelve error si la tasa no es 16/24/48 kHz, si la variable de entorno es inválida, si falla la
    /// lectura de stdin o si un error fatal invalida el stream de audio; los
    /// errores transitorios no se registran en stderr y la captura continúa.
    /// Informa su avance al `observer` y le avisa con `limit_reached` si la
    /// detuvo el tope. Rechaza con error cuando la captura no produjo muestras (usuario pulsa
    /// Enter sin hablar o un Xrun descarta todos los frames), con el error
    /// tipado [`EmptyAudio`]; no retorna `Ok(Vec::new())`.
    pub fn capture_mono_pcm_until_enter(
        &self,
        target_rate: u32,
        max_secs: u64,
        observer: Arc<dyn CaptureObserver>,
    ) -> Result<Vec<i16>> {
        ensure_supported_capture_rate(target_rate)?;
        let max_secs = max_secs.min(push_to_talk_max_secs()?);
        let device = self.default_input_device()?;

        let config = device.default_input_config()?;
        let sample_rate = config.sample_rate();
        let channels = config.channels() as usize;

        let recorded_samples = Arc::new(Mutex::new(Vec::<f32>::new()));
        let stream_failed = Arc::new(AtomicBool::new(false));

        let stream = with_sample_type!(config.sample_format(), T => {
            build_capture_stream::<T>(
                &device,
                config.config(),
                recorded_samples.clone(),
                &stream_failed,
            )
        })?;

        stream.play()?;
        observer.started(Duration::from_secs(max_secs), true);

        // Espera de una línea de stdin con límite temporal: se lee en un hilo
        // aparte y se recibe con `recv_timeout` para poder aplicar el deadline
        // de captura sin bloquear indefinidamente en la lectura de stdin. Un fallo
        // de lectura viaja por el canal y termina la operación con error.
        let (tx, rx) = std::sync::mpsc::channel::<std::io::Result<()>>();
        std::thread::spawn(move || {
            let mut line = String::new();
            let read = std::io::stdin().read_line(&mut line).map(|_| ());
            #[expect(
                clippy::let_underscore_must_use,
                reason = "si el receptor ya terminó (límite o fallo), nadie espera el mensaje"
            )]
            let _ = tx.send(read);
        });

        let stop = wait_for_stop(
            &rx,
            Duration::from_secs(max_secs),
            &stream_failed,
            &mut |elapsed| {
                observer.progress(
                    elapsed,
                    recent_level_dbfs(&recorded_samples, sample_rate, channels),
                );
            },
        )?;
        if stop == StopReason::Limit {
            observer.limit_reached();
        }

        drop(stream);

        let raw_samples = acquire_lock(&recorded_samples, "buffer de grabación").clone();
        let raw_samples = ensure_captured_samples_non_empty(raw_samples)?;
        finish(raw_samples, channels, sample_rate, target_rate)
    }
}

/// Valida que la frecuencia destino de captura pertenezca a las tasas internas
/// del flujo (16, 24 o 48 kHz).
fn ensure_supported_capture_rate(target_rate: u32) -> Result<()> {
    if !matches!(target_rate, 16_000 | 24_000 | 48_000) {
        return Err(anyhow!(
            "Tasa de muestreo de captura no soportada: {target_rate} Hz (se requiere 16, 24 o 48 kHz)"
        ));
    }
    Ok(())
}

/// Rechaza una captura de micrófono que no produjo muestras: el usuario pulsó
/// Enter sin hablar o un error transitorio del stream (Xrun) descartó todos los
/// frames. Devuelve el error tipado [`EmptyAudio`], que es lo que las capas
/// superiores reconocen para clasificarlo como entrada inválida, y así no se
/// pasa un tensor vacío a Parakeet STT.
fn ensure_captured_samples_non_empty(raw_samples: Vec<f32>) -> Result<Vec<f32>> {
    if raw_samples.is_empty() {
        return Err(EmptyAudio.into());
    }
    Ok(raw_samples)
}

/// Post-procesado compartido de captura de micrófono: mono → resample antialias
/// a `target_rate` Hz → int16. Usado por `capture_mono_pcm` y
/// `capture_mono_pcm_until_enter` para no duplicar el pipeline.
fn finish(
    recorded: Vec<f32>,
    channels: usize,
    sample_rate: u32,
    target_rate: u32,
) -> Result<Vec<i16>> {
    let mono_samples = to_mono(&recorded, channels);
    let resampled = resample_antialias(&mono_samples, sample_rate, target_rate)
        .map_err(|e| anyhow!(e.to_string()))?;
    Ok(f32_to_i16(&resampled))
}

/// Error tipado de la carga de un WAV, para que quien llama distinga la causa
/// sin inspeccionar mensajes: archivo inexistente, contenido que no es un WAV
/// válido o fallo de lectura del sistema.
#[derive(Debug)]
pub enum WavLoadError {
    /// El archivo no existe.
    NotFound,
    /// El contenido no es un WAV válido o su formato no está soportado.
    Invalid(String),
    /// Fallo de E/S distinto de «no existe».
    Io(std::io::Error),
}

impl std::fmt::Display for WavLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WavLoadError::NotFound => write!(f, "El archivo de audio no existe."),
            WavLoadError::Invalid(_) => write!(f, "El archivo no es un WAV válido."),
            WavLoadError::Io(_) => write!(f, "No se pudo leer el archivo de audio."),
        }
    }
}

impl WavLoadError {
    /// Texto técnico de la causa, en el idioma de la biblioteca de origen: no
    /// forma parte del mensaje y se entrega aparte como detalle del error.
    pub fn detail(&self) -> Option<String> {
        match self {
            WavLoadError::NotFound => None,
            WavLoadError::Invalid(detail) => Some(detail.clone()),
            WavLoadError::Io(err) => Some(err.to_string()),
        }
    }
}

impl std::error::Error for WavLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            WavLoadError::Io(err) => Some(err),
            _ => None,
        }
    }
}

/// Mensaje con el que `hound` reporta una lectura que se queda sin bytes.
const HOUND_SHORT_READ_MESSAGE: &str = "Failed to read enough bytes.";

impl From<hound::Error> for WavLoadError {
    fn from(err: hound::Error) -> Self {
        match err {
            hound::Error::IoError(io) => match io.kind() {
                std::io::ErrorKind::NotFound => WavLoadError::NotFound,
                // Un archivo truncado o vacío es contenido inválido, no un fallo del sistema.
                std::io::ErrorKind::UnexpectedEof => WavLoadError::Invalid(io.to_string()),
                // `hound` señala el fin de archivo prematuro con `ErrorKind::Other` y
                // este texto fijo, no con `UnexpectedEof`; un WAV truncado es inválido.
                std::io::ErrorKind::Other if io.to_string() == HOUND_SHORT_READ_MESSAGE => {
                    WavLoadError::Invalid(io.to_string())
                }
                _ => WavLoadError::Io(io),
            },
            other => WavLoadError::Invalid(other.to_string()),
        }
    }
}

/// Rechaza como WAV inválido el que declara una frecuencia de muestreo nula:
/// `hound` no la valida y el remuestreo dividiría por cero.
fn ensure_nonzero_sample_rate(spec: &hound::WavSpec) -> Result<(), WavLoadError> {
    if spec.sample_rate == 0 {
        return Err(WavLoadError::Invalid(
            "la frecuencia de muestreo es 0".to_string(),
        ));
    }
    Ok(())
}

/// Cargar un WAV arbitrario (`hound`, cualquier tasa/canales/formato) y normalizarlo
/// a PCM `i16` mono a 16 kHz, mismo formato que exige Parakeet y que produce
/// `capture_mono_pcm(16_000, ...)` para el micrófono. Los fallos se devuelven como
/// `WavLoadError`: `NotFound` si el archivo no existe, `Invalid` si no es un WAV
/// válido o soportado (incluido un WAV truncado, cuyas muestras declaradas no están
/// en el archivo) e `Io` para el resto de fallos de lectura.
pub fn load_wav_16k_mono_pcm(path: impl AsRef<Path>) -> Result<Vec<i16>, WavLoadError> {
    load_wav_mono_pcm_at(path, 16_000)
}

/// Lee todas las muestras de un WAV normalizadas a `f32` en [-1, 1]. Las enteras
/// se dividen entre el fondo de escala de su profundidad de bits, calculado en
/// `i64` para que 32 bits no desborde.
fn read_normalized_samples<R: std::io::Read>(
    reader: hound::WavReader<R>,
) -> Result<Vec<f32>, hound::Error> {
    match reader.spec().sample_format {
        hound::SampleFormat::Int => {
            let full_scale = (1i64 << (reader.spec().bits_per_sample - 1)) as f32;
            reader
                .into_samples::<i32>()
                .map(|s| s.map(|s| s as f32 / full_scale))
                .collect()
        }
        hound::SampleFormat::Float => reader.into_samples::<f32>().collect(),
    }
}

/// Carga un WAV arbitrario y lo normaliza a PCM `i16` mono a 24 kHz, el formato
/// que exige el clonado del motor Qwen3-TTS en `--ref-audio`. Simétrica a
/// `load_wav_16k_mono_pcm` (que sirve a Whisper), pero a 24 kHz. Los fallos se
/// devuelven como `WavLoadError` con la misma clasificación: un WAV truncado o que
/// no es un WAV válido es `Invalid`.
pub fn load_wav_24k_mono_pcm(path: impl AsRef<Path>) -> Result<Vec<i16>, WavLoadError> {
    load_wav_mono_pcm_at(path, 24_000)
}

/// Carga un WAV arbitrario y lo normaliza a PCM `i16` mono a 48 kHz, la tasa
/// que exige DPDFNet. Es la entrada del preprocesamiento de referencias de
/// clonado: `avi-tts` vuelve a convertir después el resultado a 24 kHz.
pub fn load_wav_48k_mono_pcm(path: impl AsRef<Path>) -> Result<Vec<i16>, WavLoadError> {
    load_wav_mono_pcm_at(path, 48_000)
}

/// Comprueba que el WAV de `path` se puede decodificar entero, sin convertirlo:
/// no mezcla canales ni remuestrea. La clasificación de errores es la de los
/// loaders públicos: un WAV truncado, con tasa 0 o no soportado es `Invalid`, un
/// fichero ausente es `NotFound` y el resto de fallos de lectura son `Io`.
pub fn validate_wav_samples(path: impl AsRef<Path>) -> Result<(), WavLoadError> {
    let reader = hound::WavReader::open(path)?;
    ensure_nonzero_sample_rate(&reader.spec())?;
    read_normalized_samples(reader)?;
    Ok(())
}

/// Carga un WAV arbitrario y lo normaliza a PCM `i16` mono a `to_rate`.
/// Comparte la clasificación de errores de los loaders públicos: un WAV
/// truncado o no soportado es `Invalid`, un fichero ausente es `NotFound` y el
/// resto de fallos de lectura son `Io`.
fn load_wav_mono_pcm_at(path: impl AsRef<Path>, to_rate: u32) -> Result<Vec<i16>, WavLoadError> {
    let reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    ensure_nonzero_sample_rate(&spec)?;

    let samples = read_normalized_samples(reader)?;

    let mono = to_mono(&samples, spec.channels as usize);
    let resampled = resample_antialias(&mono, spec.sample_rate, to_rate)?;
    Ok(f32_to_i16(&resampled))
}

/// Resamplea `mono` a `to_rate` con `rubato::FftFixedIn` (FFT polyphase con
/// filtro anti-alias). Es la autoridad de conversión PCM interna para 16, 24 y
/// 48 kHz: la interpolación lineal no filtra al decimar (p. ej. 48→16 kHz) y
/// pliega el espectro sobre la banda de voz.
/// No-op cuando ya está en la tasa destino (preserva el paso intacto de una
/// referencia ya normalizada). Procesa en chunks fijos y vacía el remanente con
/// `process_partial`. La salida mide exactamente
/// `round(len * to_rate / from_rate)` muestras: se descarta el retardo propio
/// del filtro (`output_delay`) para que el audio no quede desplazado, y se
/// recorta el relleno de ceros del último bloque.
/// Un fallo del remuestreador (ratio no construible o error de proceso) es un
/// `WavLoadError::Invalid`: no hay degradación a otro método.
pub fn resample_antialias(
    mono: &[f32],
    from_rate: u32,
    to_rate: u32,
) -> Result<Vec<f32>, WavLoadError> {
    if from_rate == to_rate || mono.is_empty() {
        return Ok(mono.to_vec());
    }
    let mut resampler = AntialiasStreamResampler::new(from_rate, to_rate)?;
    let mut out = resampler.push(mono)?;
    out.extend(resampler.finish()?);
    Ok(out)
}

/// Remuestreador antialias por bloques con estado: mismo algoritmo y misma
/// longitud de salida que `resample_antialias`, pero la entrada llega en
/// trozos de cualquier tamaño. Mantiene vivo un `rubato::FftFixedIn`, acumula
/// la entrada hasta completar bloques de 1024 muestras y descarta una sola vez
/// el retardo propio del filtro para que el audio no quede desplazado. Con
/// frecuencias iguales es la identidad y no construye filtro.
pub struct AntialiasStreamResampler {
    from_rate: u32,
    to_rate: u32,
    /// `None` cuando las frecuencias coinciden (paso directo).
    filter: Option<rubato::FftFixedIn<f32>>,
    /// Entrada que aún no completa un bloque.
    pending: Vec<f32>,
    /// Total de muestras de entrada recibidas.
    total_in: usize,
    /// Muestras de retardo del filtro que faltan por descartar.
    delay_left: usize,
    /// Muestras de salida ya entregadas, sin contar el retardo descartado.
    emitted: usize,
    /// Muestras de salida producidas por el filtro, incluido el retardo.
    produced: usize,
}

impl AntialiasStreamResampler {
    const CHUNK: usize = 1024;

    /// Construye el remuestreador; un ratio que el filtro no puede construir es
    /// un `WavLoadError::Invalid`, sin degradar a otro método.
    pub fn new(from_rate: u32, to_rate: u32) -> Result<Self, WavLoadError> {
        let filter = if from_rate == to_rate {
            None
        } else {
            Some(
                rubato::FftFixedIn::<f32>::new(
                    from_rate as usize,
                    to_rate as usize,
                    Self::CHUNK,
                    2,
                    1,
                )
                .map_err(|e| Self::fail(from_rate, to_rate, &e))?,
            )
        };
        let delay_left = filter.as_ref().map_or(0, |f| {
            use rubato::Resampler;
            f.output_delay()
        });
        Ok(Self {
            from_rate,
            to_rate,
            filter,
            pending: Vec::new(),
            total_in: 0,
            delay_left,
            emitted: 0,
            produced: 0,
        })
    }

    /// Retardo del filtro, en muestras de salida, que se descarta del inicio.
    pub fn output_delay(&self) -> usize {
        self.filter.as_ref().map_or(0, |f| {
            use rubato::Resampler;
            f.output_delay()
        })
    }

    fn fail(from_rate: u32, to_rate: u32, e: &dyn std::fmt::Display) -> WavLoadError {
        WavLoadError::Invalid(format!(
            "no se pudo remuestrear de {from_rate} Hz a {to_rate} Hz: {e}"
        ))
    }

    /// Descarta el retardo pendiente y devuelve el resto de la salida del filtro.
    fn take_output(&mut self, raw: &[f32]) -> Vec<f32> {
        self.produced += raw.len();
        let skip = self.delay_left.min(raw.len());
        self.delay_left -= skip;
        let kept = &raw[skip..];
        self.emitted += kept.len();
        kept.to_vec()
    }

    /// Entrega un trozo de entrada y devuelve la salida ya disponible, que
    /// puede estar vacía mientras no se complete un bloque.
    pub fn push(&mut self, samples: &[f32]) -> Result<Vec<f32>, WavLoadError> {
        use rubato::Resampler;
        let (from, to) = (self.from_rate, self.to_rate);
        self.total_in += samples.len();
        if self.filter.is_none() {
            return Ok(samples.to_vec());
        }
        self.pending.extend_from_slice(samples);
        let mut out = Vec::new();
        let mut pos = 0;
        while pos + Self::CHUNK <= self.pending.len() {
            let filter = self.filter.as_mut().expect("filtro presente");
            let w = filter
                .process(&[&self.pending[pos..pos + Self::CHUNK]], None)
                .map_err(|e| Self::fail(from, to, &e))?;
            out.extend(self.take_output(&w[0]));
            pos += Self::CHUNK;
        }
        self.pending.drain(..pos);
        Ok(out)
    }

    /// Procesa la cola, vacía el filtro y devuelve el resto de la salida,
    /// recortada para que el total mida exactamente
    /// `round(entrada * to_rate / from_rate)` muestras.
    pub fn finish(&mut self) -> Result<Vec<f32>, WavLoadError> {
        use rubato::Resampler;
        let (from, to) = (self.from_rate, self.to_rate);
        if self.filter.is_none() || self.total_in == 0 {
            return Ok(Vec::new());
        }
        let expected =
            ((self.total_in as u128 * to as u128 + from as u128 / 2) / from as u128) as usize;
        let tail = std::mem::take(&mut self.pending);
        // Un remanente vacío se entrega como `None`: el filtro rechaza una
        // rebanada vacía.
        let filter = self.filter.as_mut().expect("filtro presente");
        let w = filter
            .process_partial((!tail.is_empty()).then_some(&[&tail[..]][..]), None)
            .map_err(|e| Self::fail(from, to, &e))?;
        let mut out = self.take_output(&w[0]);
        // Si el último bloque no alcanzó, se sigue vaciando el filtro con ceros.
        let filter_delay = self.output_delay();
        while self.produced < filter_delay + expected {
            let filter = self.filter.as_mut().expect("filtro presente");
            let w = filter
                .process_partial(None::<&[&[f32]]>, None)
                .map_err(|e| Self::fail(from, to, &e))?;
            out.extend(self.take_output(&w[0]));
        }
        // Se recorta el relleno de ceros del último bloque.
        let room = expected.saturating_sub(self.emitted - out.len());
        out.truncate(room);
        Ok(out)
    }
}

// ─── Helpers de AudioConverter ───────────────────────────────────────

pub fn to_mono(samples: &[f32], channels: usize) -> Vec<f32> {
    if channels == 1 {
        return samples.to_vec();
    }
    samples
        .chunks(channels)
        .map(|chunk| chunk.iter().sum::<f32>() / channels as f32)
        .collect()
}

pub(crate) fn resample_linear(samples: &[f32], from_rate: u32, to_rate: u32) -> Vec<f32> {
    if from_rate == to_rate || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = from_rate as f64 / to_rate as f64;
    let target_len = (samples.len() as f64 / ratio) as usize;
    let mut output = Vec::with_capacity(target_len);

    for i in 0..target_len {
        let src_idx = i as f64 * ratio;
        let idx_floor = src_idx.floor() as usize;
        let idx_ceil = (idx_floor + 1).min(samples.len() - 1);
        let frac = src_idx - idx_floor as f64;

        let sample = samples[idx_floor] * (1.0 - frac as f32) + samples[idx_ceil] * (frac as f32);
        output.push(sample);
    }
    output
}

pub fn f32_to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| {
            let clamped = s.clamp(-1.0, 1.0);
            (clamped * 32767.0) as i16
        })
        .collect()
}

/// Representación JSON de un dispositivo: `name` y `latency` (en segundos) son
/// `null` cuando el backend no los expone.
fn device_to_json(device: &AudioDevice) -> Value {
    json!({
        "id": device.id,
        "name": device.name,
        "latency": device.latency_ms.map(|ms| ms / 1000.0)
    })
}

/// Representación JSON de un dispositivo predeterminado: `null` si el sistema
/// no tiene ninguno; si lo tiene, un objeto cuyo `name` es `null` cuando el
/// backend no lo expone.
fn default_device_to_json(device: Option<&DefaultDevice>) -> Value {
    match device {
        Some(device) => json!({ "name": device.name }),
        None => Value::Null,
    }
}

/// Informe de audio de `devices`: `devices` lista las salidas, y
/// `default_input` y `default_output` son la entrada y la salida
/// predeterminadas que usarían la captura y la reproducción. Falla solo si el
/// sistema no tiene backend de audio o el host no puede enumerar.
pub fn get_devices_json() -> Result<Value> {
    let service = AudioService::new();
    let devs = service.list_output_devices()?;
    let default_input = service.default_input()?;
    let default_output = service.default_output()?;
    Ok(json!({
        "devices": devs.iter().map(device_to_json).collect::<Vec<_>>(),
        "default_input": default_device_to_json(default_input.as_ref()),
        "default_output": default_device_to_json(default_output.as_ref()),
    }))
}

/// Escribe en `path` un WAV PCM 16-bit mono con `sample_rate` 0 y 100 muestras.
/// Solo es para pruebas: `hound` no permite escribir frecuencia 0, así que la
/// cabecera se arma a mano.
#[cfg(any(test, feature = "test-support"))]
pub fn write_zero_rate_wav(path: &Path) {
    let data_len = 200u32;
    let mut wav = Vec::<u8>::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36u32 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&0u32.to_le_bytes());
    wav.extend_from_slice(&0u32.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(wav.len() + data_len as usize, 1);
    std::fs::write(path, wav).expect("escribir el WAV de frecuencia nula");
}

#[cfg(test)]
mod stream_player_tests {
    use super::*;

    /// Rampa determinista de `n` muestras, para comparar remuestreos.
    fn ramp(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| ((i * 37 % 200) as f32 - 100.0) / 100.0)
            .collect()
    }

    /// Pasa `input` al remuestreador en trozos de los tamaños dados (cíclicos).
    fn resample_in_chunks(input: &[f32], from: u32, to: u32, sizes: &[usize]) -> Vec<f32> {
        let mut resampler = StreamResampler::new(from, to);
        let mut out = Vec::new();
        let mut pos = 0;
        let mut i = 0;
        while pos < input.len() {
            let end = (pos + sizes[i % sizes.len()]).min(input.len());
            out.extend(resampler.push(&input[pos..end]));
            pos = end;
            i += 1;
        }
        out.extend(resampler.finish());
        out
    }

    /// El remuestreador por fragmentos de tamaños dispares da el mismo resultado que
    /// `resample_linear` sobre el audio completo, al subir y al bajar la tasa.
    #[test]
    fn chunked_resampler_matches_resample_linear() {
        let input = ramp(4_800);
        for (from, to) in [
            (24_000, 48_000),
            (24_000, 44_100),
            (24_000, 22_050),
            (24_000, 16_000),
        ] {
            let expected = resample_linear(&input, from, to);
            let got = resample_in_chunks(&input, from, to, &[1, 7, 960, 3, 1_000, 2]);
            assert!(
                got.len().abs_diff(expected.len()) <= 1,
                "{from}->{to}: longitud {} frente a {}",
                got.len(),
                expected.len()
            );
            for (i, (a, b)) in got.iter().zip(&expected).enumerate() {
                assert!(
                    (a - b).abs() < 1e-5,
                    "{from}->{to}: muestra {i}: {a} frente a {b}"
                );
            }
        }
    }

    /// Con la misma tasa de origen y destino el remuestreador es la identidad.
    #[test]
    fn resampler_with_equal_rates_is_identity() {
        let input = ramp(1_000);
        let got = resample_in_chunks(&input, 48_000, 48_000, &[100, 33]);
        assert_eq!(got, input);
    }

    /// Cola con colchón de 10 muestras y `n` muestras dadas.
    fn queue_with(prebuffer: usize, n: usize) -> PlaybackQueue {
        let mut queue = PlaybackQueue::new(prebuffer);
        queue.push(&vec![0.5; n]);
        queue
    }

    /// Consume `n` muestras de la cola y devuelve cuántas fueron audio.
    fn drain(queue: &mut PlaybackQueue, n: usize) -> usize {
        (0..n).filter(|_| queue.next_sample().is_some()).count()
    }

    /// No suena hasta alcanzar el colchón; al alcanzarlo, empieza.
    #[test]
    fn queue_starts_when_prebuffer_is_reached() {
        let mut queue = queue_with(10, 9);
        assert_eq!(
            drain(&mut queue, 5),
            0,
            "con menos del colchón hay silencio"
        );
        assert!(!queue.started());
        queue.push(&[0.5]);
        assert_eq!(drain(&mut queue, 3), 3);
        assert!(queue.started());
        assert!(queue.stats().first_audio_at.is_some());
    }

    /// Si la entrega termina con menos audio que el colchón, suena igualmente.
    #[test]
    fn queue_starts_with_less_audio_when_delivery_finished() {
        let mut queue = queue_with(10, 4);
        assert_eq!(drain(&mut queue, 2), 0);
        queue.finish_delivery();
        assert_eq!(drain(&mut queue, 10), 4);
        assert_eq!(queue.stats().stalls, 0);
        assert!(queue.is_done());
    }

    /// Si la cola se vacía con la entrega en curso, pausa, cuenta un corte y
    /// reanuda al recuperar el colchón.
    #[test]
    fn queue_stalls_and_resumes_after_recovering_the_prebuffer() {
        let mut queue = queue_with(10, 10);
        assert_eq!(drain(&mut queue, 10), 10);
        assert_eq!(drain(&mut queue, 3), 0, "vacía con la entrega en curso");
        assert_eq!(queue.stats().stalls, 1);
        queue.push(&[0.5; 5]);
        assert_eq!(drain(&mut queue, 3), 0, "sigue esperando el colchón");
        queue.push(&[0.5; 5]);
        assert_eq!(drain(&mut queue, 10), 10, "reanuda al recuperar el colchón");
        assert_eq!(drain(&mut queue, 2), 0);
        assert_eq!(queue.stats().stalls, 2);
    }

    /// Vaciar la cola después de terminar la entrega no es un corte.
    #[test]
    fn queue_emptied_after_finish_is_not_a_stall() {
        let mut queue = queue_with(10, 10);
        queue.finish_delivery();
        assert_eq!(drain(&mut queue, 20), 10);
        assert_eq!(queue.stats().stalls, 0);
        assert!(queue.is_done());
    }

    /// El audio mono se duplica a todos los canales y el silencio es el
    /// `EQUILIBRIUM` del formato, que en los sin signo no es 0.
    #[test]
    fn queue_fill_duplicates_channels_and_uses_format_silence() {
        let mut queue = queue_with(2, 2);
        let mut data = [0f32; 8];
        queue.fill(&mut data, 2);
        assert_eq!(data, [0.5, 0.5, 0.5, 0.5, 0.0, 0.0, 0.0, 0.0]);

        let mut queue = PlaybackQueue::new(100);
        let mut data = [0u16; 4];
        queue.fill(&mut data, 2);
        assert_eq!(data, [<u16 as Sample>::EQUILIBRIUM; 4]);
        assert_ne!(data[0], 0);
    }

    /// Abortar descarta lo pendiente y deja la cola terminada.
    #[test]
    fn queue_clear_discards_pending_audio() {
        let mut queue = queue_with(2, 50);
        assert!(queue.next_sample().is_some());
        queue.clear();
        assert!(queue.next_sample().is_none());
        assert!(queue.is_done());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn test_is_fatal_classifies_error_kinds() {
        for kind in [
            cpal::ErrorKind::Xrun,
            cpal::ErrorKind::RealtimeDenied,
            cpal::ErrorKind::DeviceChanged,
        ] {
            assert!(!crate::is_fatal(kind), "{kind:?} debe tolerarse");
        }
        for kind in [
            cpal::ErrorKind::DeviceNotAvailable,
            cpal::ErrorKind::StreamInvalidated,
            cpal::ErrorKind::BackendError,
        ] {
            assert!(crate::is_fatal(kind), "{kind:?} debe ser fatal");
        }
    }

    #[test]
    fn test_stream_error_callback_only_marks_fatal_errors() {
        let failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut callback = crate::stream_error_callback(&failed);

        callback(cpal::Error::new(cpal::ErrorKind::Xrun));
        assert!(!failed.load(std::sync::atomic::Ordering::SeqCst));

        callback(cpal::Error::new(cpal::ErrorKind::DeviceNotAvailable));
        assert!(failed.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn test_ensure_captured_samples_non_empty_rejects_empty_capture() {
        let result = crate::ensure_captured_samples_non_empty(vec![]);
        assert!(
            result.is_err(),
            "una captura con 0 muestras debe retornar error"
        );
        let error = result.unwrap_err();
        assert!(
            error.downcast_ref::<crate::EmptyAudio>().is_some(),
            "el error debe ser EmptyAudio, obtuvo: {error}"
        );
    }

    #[test]
    fn default_device_json_is_null_when_absent_and_keeps_null_name() {
        assert_eq!(crate::default_device_to_json(None), serde_json::Value::Null);
        let unnamed = crate::DefaultDevice { name: None };
        assert_eq!(
            crate::default_device_to_json(Some(&unnamed)),
            serde_json::json!({ "name": null })
        );
    }

    #[test]
    fn test_ensure_captured_samples_non_empty_passes_valid_capture() {
        let result = crate::ensure_captured_samples_non_empty(vec![0.1, -0.2, 0.3]);
        assert!(
            result.is_ok(),
            "una captura con muestras no debe rechazar el audio"
        );
        assert_eq!(result.unwrap().len(), 3);
    }

    #[test]
    fn pcm_wav_round_trip_preserves_format_and_samples() {
        let samples = [0, 1234, -2345, i16::MAX, i16::MIN];
        for (sample_rate, bytes) in [
            (
                16_000,
                crate::encode_pcm_mono_wav(&samples, 16_000).expect("codificar WAV a 16 kHz"),
            ),
            (
                24_000,
                crate::encode_pcm_mono_wav(&samples, 24_000).expect("codificar WAV a 24 kHz"),
            ),
        ] {
            let mut reader = hound::WavReader::new(std::io::Cursor::new(bytes)).expect("leer WAV");
            let spec = reader.spec();
            assert_eq!(spec.sample_rate, sample_rate);
            assert_eq!(spec.channels, 1);
            assert_eq!(spec.bits_per_sample, 16);
            assert_eq!(spec.sample_format, hound::SampleFormat::Int);
            let decoded: Vec<i16> = reader.samples::<i16>().map(Result::unwrap).collect();
            assert_eq!(decoded, samples);
        }
    }

    /// Reserva un `.wav` temporal con dueño: el fichero se borra al soltar la
    /// ruta devuelta, también si la prueba falla.
    fn temp_wav_path(name: &str) -> tempfile::TempPath {
        tempfile::Builder::new()
            .prefix(&format!("avi_audio_test_{name}_"))
            .suffix(".wav")
            .tempfile()
            .unwrap()
            .into_temp_path()
    }

    /// Un mutex de audio envenenado no tumba el proceso: el recover entrega
    /// el estado que el hilo muerto dejó puesto y la operación sigue sobre él.
    #[test]
    fn test_acquire_lock_recovers_poisoned_mutex() {
        let mutex = std::sync::Arc::new(std::sync::Mutex::new(7usize));
        // Un hilo muere con el mutex tomado: eso es lo que lo envenena.
        let dying = std::sync::Arc::clone(&mutex);
        let _ = std::thread::spawn(move || {
            let _guard = dying.lock().expect("el hilo toma el mutex antes de morir");
            panic!("el hilo muere con el mutex tomado");
        })
        .join();
        assert!(mutex.is_poisoned(), "el mutex debe quedar envenenado");

        // Un `unwrap()` habría tumbado el test aquí; el recover no.
        assert_eq!(*crate::acquire_lock(&mutex, "índice de reproducción"), 7);
        // El estado recuperado sigue siendo utilizable.
        *crate::acquire_lock(&mutex, "índice de reproducción") += 1;
        assert_eq!(*mutex.lock().unwrap_or_else(|p| p.into_inner()), 8);
    }

    #[test]
    fn test_audio_resampling_linear() {
        let input = vec![0.0, 0.5, 1.0, 0.5, 0.0];
        let resampled = crate::resample_linear(&input, 44100, 16000);
        // 5 muestras a razón 44100/16000: ⌊5 / 2,75625⌋ = 1.
        assert_eq!(resampled.len(), 1);
        assert_eq!(resampled[0], 0.0);
    }

    #[test]
    fn test_to_mono_downmix_stereo() {
        let input = vec![1.0, 0.0, 0.5, 0.5, 0.0, 1.0];
        let mono = crate::to_mono(&input, 2);
        assert_eq!(mono, vec![0.5, 0.5, 0.5]);

        let direct_mono = vec![0.1, 0.2, 0.3];
        let result = crate::to_mono(&direct_mono, 1);
        assert_eq!(result, direct_mono);
    }

    #[test]
    fn test_f32_to_i16_scale_and_clamp() {
        let input = vec![0.0, 0.5, -0.5, 1.5, -2.0];
        let output = crate::f32_to_i16(&input);
        assert_eq!(output[0], (0.0f32 * 32767.0) as i16);
        assert_eq!(output[1], (0.5f32 * 32767.0) as i16);
        assert_eq!(output[2], (-0.5f32 * 32767.0) as i16);
        assert_eq!(output[3], 32767);
        assert_eq!(output[4], -32767);
    }

    #[test]
    fn test_load_wav_16k_mono_pcm_normalizes_synthetic_wav() {
        // WAV sintético en memoria: 48 kHz estéreo, para verificar que
        // `load_wav_16k_mono_pcm` lo normaliza a 16 kHz mono.
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for i in 0..300 {
                let sample = (((i % 100) as f32 / 100.0) * 2.0 - 1.0) * 32767.0;
                writer.write_sample(sample as i16).unwrap();
            }
            writer.finalize().unwrap();
        }

        let tmp_path = temp_wav_path("load_wav_16k_mono_pcm");
        std::fs::write(&tmp_path, cursor.into_inner()).unwrap();

        let pcm = crate::load_wav_16k_mono_pcm(&tmp_path).expect("debe cargar y normalizar el WAV");

        // 300 muestras estéreo -> 150 muestras mono @48kHz -> 50 muestras @16kHz.
        assert_eq!(pcm.len(), 50);
    }

    #[test]
    fn test_load_wav_16k_mono_pcm_missing_file_is_not_found() {
        // Ruta inexistente: se reserva y se cierra, de modo que no queda fichero.
        let reserved = temp_wav_path("never_exists");
        let path = reserved.to_path_buf();
        reserved.close().unwrap();
        let err = crate::load_wav_16k_mono_pcm(&path).unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::NotFound),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_load_wav_16k_mono_pcm_garbage_bytes_is_invalid() {
        let path = temp_wav_path("garbage");
        std::fs::write(&path, b"esto no es un archivo wav, solo bytes basura").unwrap();
        let result = crate::load_wav_16k_mono_pcm(&path);
        let err = result.unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_load_wav_24k_mono_pcm_oversamples_reference_16k() {
        // WAV sintético en memoria: 16 kHz mono (el caso real de la referencia de
        // clonado), para verificar que `load_wav_24k_mono_pcm` lo sube a 24 kHz.
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for i in 0..160 {
                let sample = (((i % 100) as f32 / 100.0) * 2.0 - 1.0) * 32767.0;
                writer.write_sample(sample as i16).unwrap();
            }
            writer.finalize().unwrap();
        }

        let tmp_path = temp_wav_path("load_wav_24k_mono_pcm");
        std::fs::write(&tmp_path, cursor.into_inner()).unwrap();

        let pcm = crate::load_wav_24k_mono_pcm(&tmp_path).expect("debe cargar y normalizar el WAV");

        // 160 muestras mono @16kHz -> 240 muestras @24kHz (factor 1,5).
        assert_eq!(pcm.len(), 240);
    }

    /// Escribe en un temporal con dueño un WAV válido de 200 muestras al que se le
    /// recortan los últimos bytes, de modo que la cabecera declara más datos de los
    /// que contiene el archivo.
    fn write_truncated_wav(name: &str) -> tempfile::TempPath {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for i in 0..200 {
                writer.write_sample((i * 100) as i16).unwrap();
            }
            writer.finalize().unwrap();
        }
        let mut bytes = cursor.into_inner();
        bytes.truncate(bytes.len() - 100);
        let path = temp_wav_path(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// Escribe el WAV de frecuencia nula en un archivo temporal propio de la prueba.
    fn zero_rate_wav_in_temp(name: &str) -> tempfile::TempPath {
        let path = temp_wav_path(name);
        crate::write_zero_rate_wav(&path);
        path
    }

    #[test]
    fn test_load_wav_16k_mono_pcm_zero_sample_rate_is_invalid() {
        let path = zero_rate_wav_in_temp("rate0_16k");
        let result = crate::load_wav_16k_mono_pcm(&path);
        let err = result.unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_load_wav_24k_mono_pcm_zero_sample_rate_is_invalid() {
        let path = zero_rate_wav_in_temp("rate0_24k");
        let result = crate::load_wav_24k_mono_pcm(&path);
        let err = result.unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_load_wav_16k_mono_pcm_truncated_is_invalid() {
        let path = write_truncated_wav("truncated_16k");
        let result = crate::load_wav_16k_mono_pcm(&path);
        let err = result.unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_load_wav_24k_mono_pcm_truncated_is_invalid() {
        let path = write_truncated_wav("truncated_24k");
        let result = crate::load_wav_24k_mono_pcm(&path);
        let err = result.unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_validate_wav_samples_accepts_any_rate() {
        let path = temp_wav_path("validate_44k");
        let wav = crate::encode_pcm_mono_wav(&[1i16; 441], 44_100).expect("codificar WAV");
        std::fs::write(&path, wav).expect("escribir WAV");
        crate::validate_wav_samples(&path).expect("un WAV íntegro es válido");
    }

    #[test]
    fn test_validate_wav_samples_rejects_truncated_and_zero_rate() {
        for path in [
            write_truncated_wav("validate_trunc"),
            zero_rate_wav_in_temp("validate_rate0"),
        ] {
            let err = crate::validate_wav_samples(&path).unwrap_err();
            assert!(
                matches!(err, crate::WavLoadError::Invalid(_)),
                "obtenido: {err:?}"
            );
        }
    }

    #[test]
    fn test_load_wav_24k_mono_pcm_garbage_bytes_is_invalid() {
        let path = temp_wav_path("garbage_24k");
        std::fs::write(&path, b"esto no es un archivo wav, solo bytes basura").unwrap();
        let result = crate::load_wav_24k_mono_pcm(&path);
        let err = result.unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    #[test]
    fn test_round_trip_conversion_48k_stereo_to_16k_mono_i16() {
        // Onda de rampa determinista intercalada en 2 canales @ 48kHz
        let input: Vec<f32> = (0..300)
            .map(|i| ((i % 100) as f32 / 100.0) * 2.0 - 1.0)
            .collect();

        let mono = crate::to_mono(&input, 2);
        let resampled = crate::resample_antialias(&mono, 48000, 16000).unwrap();
        let pcm = crate::f32_to_i16(&resampled);

        // 300 muestras estéreo -> 150 mono @48kHz -> 50 @16kHz.
        assert_eq!(pcm.len(), 50);
    }

    /// Serializa un WAV de 32 bits enteros con las muestras dadas.
    fn wav_32bit_int_bytes(samples: &[i32]) -> Vec<u8> {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Int,
        };
        let mut cursor = std::io::Cursor::new(Vec::<u8>::new());
        {
            let mut writer = hound::WavWriter::new(&mut cursor, spec).unwrap();
            for &s in samples {
                writer.write_sample(s).unwrap();
            }
            writer.finalize().unwrap();
        }
        cursor.into_inner()
    }

    /// El fondo de escala de 32 bits no desborda: los extremos enteros quedan en
    /// ±1 con su signo, no invertidos.
    #[test]
    fn test_read_normalized_samples_32bit_keeps_sign_and_scale() {
        let bytes = wav_32bit_int_bytes(&[i32::MAX, i32::MIN, 0, 1 << 30]);
        let reader = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
        let samples = crate::read_normalized_samples(reader).unwrap();
        assert_eq!(samples, vec![1.0, -1.0, 0.0, 0.5]);
    }

    /// Una muestra positiva de 32 bits llega positiva al PCM i16 final.
    #[test]
    fn test_load_wav_16k_mono_pcm_32bit_positive_stays_positive() {
        let path = temp_wav_path("pcm32_16k");
        std::fs::write(&path, wav_32bit_int_bytes(&[1 << 30; 8])).unwrap();
        let pcm = crate::load_wav_16k_mono_pcm(&path).unwrap();
        assert_eq!(pcm, vec![16383; 8]);
    }

    /// Una frecuencia de muestreo nula se rechaza antes de tocar el dispositivo,
    /// así que la prueba no depende de que haya audio en la máquina.
    #[test]
    fn test_play_wav_zero_sample_rate_is_error_not_panic() {
        let path = zero_rate_wav_in_temp("rate0_play");
        let err = crate::AudioService::new()
            .play_wav(&path, &mut || {})
            .unwrap_err();
        // El texto de la causa viaja como detalle, no en el mensaje.
        let detail = err
            .downcast_ref::<crate::WavLoadError>()
            .and_then(|e| e.detail())
            .unwrap_or_default();
        assert!(
            detail.contains("frecuencia de muestreo"),
            "obtenido: {err} / {detail}"
        );
    }

    /// Un ratio que el remuestreador no puede construir es `Invalid`, sin
    /// degradar a interpolación lineal.
    #[test]
    fn test_resample_antialias_unbuildable_ratio_is_invalid() {
        let err = crate::resample_antialias(&[0.1; 2048], 0, 16_000).unwrap_err();
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    /// La salida mide exactamente `round(len * to_rate / from_rate)` para las
    /// tasas internas 16/24/48 kHz, también con remanentes y ratios no enteros.
    #[test]
    fn test_resample_antialias_output_length_is_exact() {
        // (origen, destino, muestras de entrada, muestras de salida esperadas)
        let cases: [(u32, u32, usize, usize); 9] = [
            (16_000, 16_000, 100, 100),
            (16_000, 24_000, 100, 150),
            (16_000, 48_000, 1024, 3072),
            (24_000, 16_000, 1000, 667),
            (24_000, 48_000, 2500, 5000),
            (44_100, 48_000, 1024, 1115),
            (48_000, 16_000, 100, 33),
            (48_000, 16_000, 2500, 833),
            (48_000, 24_000, 4800, 2400),
        ];
        for (from, to, len, expected) in cases {
            let out = crate::resample_antialias(&vec![0.1; len], from, to).unwrap();
            assert_eq!(out.len(), expected, "{len} muestras de {from} a {to} Hz");
        }
    }

    /// El retardo del filtro se compensa en todas las conversiones internas:
    /// una senoide remuestreada coincide con la ideal de la tasa destino.
    #[test]
    fn test_resample_antialias_does_not_shift_the_signal() {
        let sine = |rate: u32, n: usize| {
            (2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin()
        };
        for from in [16_000u32, 44_100, 48_000] {
            for to in [16_000u32, 24_000, 48_000] {
                if from == to {
                    continue;
                }
                let input: Vec<f32> = (0..4000).map(|n| sine(from, n)).collect();
                let out = crate::resample_antialias(&input, from, to).unwrap();
                // Se omite el transitorio inicial del filtro FFT, ya sin retardo.
                let mut max_error = 0.0f32;
                for (n, &sample) in out.iter().enumerate().skip(600).take(out.len() - 800) {
                    let ideal = sine(to, n);
                    max_error = max_error.max((sample - ideal).abs());
                }
                // El retardo se compensa de forma entera: queda un residuo
                // submuestra del filtro FFT (< 0,08 de amplitud a 440 Hz).
                assert!(
                    max_error < 0.08,
                    "error máximo {max_error} de {from} a {to} Hz"
                );
            }
        }
    }

    /// Una tasa que ya coincide con la destino no se toca.
    #[test]
    fn test_resample_antialias_same_rate_is_identity() {
        let input = vec![0.25, -0.5, 0.75];
        for rate in [16_000u32, 24_000, 48_000] {
            assert_eq!(
                crate::resample_antialias(&input, rate, rate).unwrap(),
                input,
                "{rate} Hz"
            );
        }
    }

    /// Al decimar, el filtro atenúa un tono por encima de Nyquist que la
    /// interpolación lineal plegaría sobre la banda de voz.
    #[test]
    fn test_resample_antialias_rejects_aliasing() {
        let rms = |samples: &[f32]| {
            (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
        };
        for (from, to, tone) in [
            (48_000u32, 16_000u32, 12_000.0f32),
            (48_000, 24_000, 15_000.0),
        ] {
            let input: Vec<f32> = (0..4800)
                .map(|n| (2.0 * std::f32::consts::PI * tone * n as f32 / from as f32).sin())
                .collect();
            let filtered = crate::resample_antialias(&input, from, to).unwrap();
            let linear = crate::resample_linear(&input, from, to);
            let filtered_rms = rms(&filtered);
            let linear_rms = rms(&linear);
            assert!(
                filtered_rms * 10.0 < linear_rms,
                "el antialias no atenuó {tone} Hz de {from} a {to}: {filtered_rms} vs {linear_rms}"
            );
        }
    }

    /// Remuestrea con el remuestreador por bloques alimentándolo con tamaños de
    /// bloque irregulares que se repiten cíclicamente.
    fn resample_in_blocks(
        input: &[f32],
        from: u32,
        to: u32,
    ) -> Result<Vec<f32>, crate::WavLoadError> {
        const BLOCK_SIZES: [usize; 5] = [1, 313, 1024, 77, 2500];
        let mut resampler = crate::AntialiasStreamResampler::new(from, to)?;
        let mut out = Vec::new();
        let mut pos = 0;
        let mut i = 0;
        while pos < input.len() {
            let end = (pos + BLOCK_SIZES[i % BLOCK_SIZES.len()]).min(input.len());
            out.extend(resampler.push(&input[pos..end])?);
            pos = end;
            i += 1;
        }
        out.extend(resampler.finish()?);
        Ok(out)
    }

    /// Un ratio que el remuestreador por bloques no puede construir es `Invalid`.
    #[test]
    fn test_stream_resampler_unbuildable_ratio_is_invalid() {
        let err = crate::AntialiasStreamResampler::new(0, 16_000)
            .err()
            .expect("debe fallar");
        assert!(
            matches!(err, crate::WavLoadError::Invalid(_)),
            "obtenido: {err:?}"
        );
    }

    /// La salida por bloques mide exactamente `round(len * to_rate / from_rate)`.
    #[test]
    fn test_stream_resampler_output_length_is_exact() {
        let cases: [(u32, u32, usize, usize); 9] = [
            (16_000, 16_000, 100, 100),
            (16_000, 24_000, 100, 150),
            (16_000, 48_000, 1024, 3072),
            (24_000, 16_000, 1000, 667),
            (24_000, 48_000, 2500, 5000),
            (44_100, 48_000, 1024, 1115),
            (48_000, 16_000, 100, 33),
            (48_000, 16_000, 2500, 833),
            (48_000, 24_000, 4800, 2400),
        ];
        for (from, to, len, expected) in cases {
            let out = resample_in_blocks(&vec![0.1; len], from, to).unwrap();
            assert_eq!(out.len(), expected, "{len} muestras de {from} a {to} Hz");
        }
    }

    /// El retardo del filtro se compensa también en modo por bloques.
    #[test]
    fn test_stream_resampler_does_not_shift_the_signal() {
        let sine = |rate: u32, n: usize| {
            (2.0 * std::f32::consts::PI * 440.0 * n as f32 / rate as f32).sin()
        };
        for from in [16_000u32, 44_100, 48_000] {
            for to in [16_000u32, 24_000, 48_000] {
                if from == to {
                    continue;
                }
                let input: Vec<f32> = (0..4000).map(|n| sine(from, n)).collect();
                let out = resample_in_blocks(&input, from, to).unwrap();
                let mut max_error = 0.0f32;
                for (n, &sample) in out.iter().enumerate().skip(600).take(out.len() - 800) {
                    max_error = max_error.max((sample - sine(to, n)).abs());
                }
                assert!(
                    max_error < 0.08,
                    "error máximo {max_error} de {from} a {to} Hz"
                );
            }
        }
    }

    /// Con frecuencias iguales el remuestreador por bloques es la identidad.
    #[test]
    fn test_stream_resampler_same_rate_is_identity() {
        let input = vec![0.25, -0.5, 0.75];
        for rate in [16_000u32, 24_000, 48_000] {
            assert_eq!(
                resample_in_blocks(&input, rate, rate).unwrap(),
                input,
                "{rate} Hz"
            );
        }
    }

    /// Al decimar por bloques el filtro también atenúa el tono por encima de
    /// Nyquist.
    #[test]
    fn test_stream_resampler_rejects_aliasing() {
        let rms = |samples: &[f32]| {
            (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
        };
        for (from, to, tone) in [
            (48_000u32, 16_000u32, 12_000.0f32),
            (48_000, 24_000, 15_000.0),
        ] {
            let input: Vec<f32> = (0..4800)
                .map(|n| (2.0 * std::f32::consts::PI * tone * n as f32 / from as f32).sin())
                .collect();
            let filtered = resample_in_blocks(&input, from, to).unwrap();
            let linear = crate::resample_linear(&input, from, to);
            let filtered_rms = rms(&filtered);
            let linear_rms = rms(&linear);
            assert!(
                filtered_rms * 10.0 < linear_rms,
                "el antialias no atenuó {tone} Hz de {from} a {to}: {filtered_rms} vs {linear_rms}"
            );
        }
    }

    /// El resultado por bloques coincide con el de `resample_antialias`.
    #[test]
    fn test_stream_resampler_matches_resample_antialias() {
        let input: Vec<f32> = (0..7000)
            .map(|n| (2.0 * std::f32::consts::PI * 440.0 * n as f32 / 48_000.0).sin())
            .collect();
        for (from, to) in [(48_000u32, 16_000u32), (44_100, 16_000), (16_000, 24_000)] {
            let whole = crate::resample_antialias(&input, from, to).unwrap();
            let blocks = resample_in_blocks(&input, from, to).unwrap();
            assert_eq!(whole.len(), blocks.len(), "{from} a {to} Hz");
            for (a, b) in whole.iter().zip(&blocks) {
                assert!((a - b).abs() < 1e-5, "{from} a {to} Hz: {a} vs {b}");
            }
        }
    }

    /// La captura de micrófono usa la misma autoridad y conserva la longitud
    /// exacta esperada en la tasa destino.
    #[test]
    fn test_finish_capture_resamples_to_target_rate_exactly() {
        for (target_rate, expected_len) in [(16_000, 1600), (24_000, 2400), (48_000, 4800)] {
            let pcm = crate::finish(vec![0.1; 4800], 1, 48_000, target_rate).unwrap();
            assert_eq!(pcm.len(), expected_len, "tasa {target_rate}");
        }
    }

    #[test]
    fn test_push_to_talk_max_secs_parsing() {
        assert_eq!(crate::parse_push_to_talk_max_secs("45").unwrap(), 45);
        for invalid in ["", "abc", "-3", "1.5", "10s"] {
            let err = crate::parse_push_to_talk_max_secs(invalid).unwrap_err();
            assert!(
                err.to_string().contains("AVI_PUSH_TO_TALK_MAX_SECS"),
                "el error debe nombrar la variable: {err}"
            );
        }
    }

    /// La conversión genérica normaliza y rellena con el silencio de cada
    /// formato, sin dispositivo: el equilibrio de los sin signo no es 0.
    #[test]
    fn test_fill_converted_converts_and_pads_with_equilibrium() {
        let samples = [0.0f32, 1.0, -1.0, 2.0];
        let mut idx = 0usize;
        let mut out = [7i16; 6];
        crate::fill_converted(&mut out, &samples, &mut idx);
        assert_eq!(idx, 4);
        assert_eq!(&out[..2], &[0, i16::MAX]);
        assert_eq!(out[2], i16::MIN);
        assert_eq!(out[3], i16::MAX, "2.0 se recorta a 1.0");
        assert_eq!(&out[4..], &[0, 0]);

        let mut idx = 0usize;
        let mut out = [0u16; 5];
        crate::fill_converted(&mut out, &samples[..1], &mut idx);
        assert_eq!(out[0], 32768);
        assert_eq!(&out[1..], &[32768; 4]);

        let mut idx = 0usize;
        let mut out = [1i32; 3];
        crate::fill_converted(&mut out, &samples[..2], &mut idx);
        assert_eq!(&out, &[0, i32::MAX, 0]);
    }

    #[test]
    fn test_estimate_latency_ms() {
        let range = cpal::SupportedBufferSize::Range {
            min: 480,
            max: 4096,
        };
        assert_eq!(crate::estimate_latency_ms(&range, 48_000), Some(10.0));
        assert_eq!(crate::estimate_latency_ms(&range, 0), None);
        assert_eq!(
            crate::estimate_latency_ms(&cpal::SupportedBufferSize::Unknown, 48_000),
            None
        );
    }

    #[test]
    fn test_device_to_json_uses_null_for_unknown_fields() {
        let unknown = crate::AudioDevice {
            id: 3,
            name: None,
            latency_ms: None,
        };
        assert_eq!(
            crate::device_to_json(&unknown),
            serde_json::json!({ "id": 3, "name": null, "latency": null })
        );
        let known = crate::AudioDevice {
            id: 0,
            name: Some("Altavoces".to_string()),
            latency_ms: Some(10.0),
        };
        assert_eq!(
            crate::device_to_json(&known),
            serde_json::json!({ "id": 0, "name": "Altavoces", "latency": 0.01f32 })
        );
    }

    #[test]
    fn test_wait_for_stop_enter_limit_and_failures() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let alive = AtomicBool::new(false);

        let (tx, rx) = channel();
        tx.send(Ok(())).unwrap();
        let enter = crate::wait_for_stop(&rx, Duration::from_secs(5), &alive, &mut |_| {}).unwrap();
        assert_eq!(enter, crate::StopReason::Enter);

        // El sondeo informa del tiempo grabado en cada vuelta hasta el tope.
        let (_tx, rx) = channel();
        let mut polls = Vec::new();
        let limit = crate::wait_for_stop(&rx, Duration::from_millis(120), &alive, &mut |e| {
            polls.push(e)
        })
        .unwrap();
        assert_eq!(limit, crate::StopReason::Limit);
        assert!(polls.len() >= 2, "obtenido: {polls:?}");
        assert!(polls.windows(2).all(|w| w[0] <= w[1]));

        // Un fallo de lectura de stdin no se confunde con Enter.
        let (tx, rx) = channel();
        tx.send(Err(std::io::Error::other("stdin roto"))).unwrap();
        let err =
            crate::wait_for_stop(&rx, Duration::from_secs(5), &alive, &mut |_| {}).unwrap_err();
        assert!(err.to_string().contains("stdin roto"), "obtenido: {err}");

        // El lector que desaparece sin avisar es un fallo.
        let (tx, rx) = channel::<std::io::Result<()>>();
        drop(tx);
        assert!(crate::wait_for_stop(&rx, Duration::from_secs(5), &alive, &mut |_| {}).is_err());

        // Un fallo del stream interrumpe la espera.
        let (_tx, rx) = channel();
        let failed = AtomicBool::new(false);
        failed.store(true, Ordering::SeqCst);
        let err =
            crate::wait_for_stop(&rx, Duration::from_secs(5), &failed, &mut |_| {}).unwrap_err();
        assert!(
            err.to_string().contains("stream de audio"),
            "obtenido: {err}"
        );
    }

    #[test]
    fn test_wait_checking_stream_fails_when_stream_fails() {
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;
        let alive = AtomicBool::new(false);
        let mut polls = 0usize;
        crate::wait_checking_stream(
            Duration::from_millis(120),
            &alive,
            "la captura",
            &mut |_| polls += 1,
        )
        .unwrap();
        assert!(polls >= 2, "vueltas: {polls}");
        let failed = AtomicBool::new(true);
        assert!(crate::wait_checking_stream(
            Duration::from_secs(5),
            &failed,
            "la captura",
            &mut |_| {}
        )
        .is_err());
    }

    /// Tono senoidal mono de `millis` ms a `rate` Hz y amplitud `amplitude`
    /// (1,0 = fondo de escala).
    fn sine_pcm(rate: u32, millis: u32, amplitude: f32) -> Vec<i16> {
        let n = (rate as usize * millis as usize) / 1000;
        (0..n)
            .map(|i| {
                let t = i as f32 / rate as f32;
                (amplitude * (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 32767.0) as i16
            })
            .collect()
    }

    #[test]
    fn loudest_window_of_silence_is_below_the_threshold() {
        let pcm = vec![0i16; 16_000];
        let level = crate::loudest_window_dbfs(&pcm, 16_000);
        assert!(level < crate::SILENCE_THRESHOLD_DBFS, "obtenido: {level}");
        assert_eq!(crate::loudest_window_dbfs(&[], 16_000), -90.0);
    }

    #[test]
    fn loudest_window_of_a_tone_is_above_the_threshold() {
        let pcm = sine_pcm(16_000, 500, 0.1);
        let level = crate::loudest_window_dbfs(&pcm, 16_000);
        // Un tono de amplitud 0,1 tiene RMS 0,0707, unos −23 dBFS.
        assert!(level > crate::SILENCE_THRESHOLD_DBFS, "obtenido: {level}");
        assert!((level + 23.0).abs() < 1.0, "obtenido: {level}");
    }

    #[test]
    fn loudest_window_reports_the_loudest_not_the_average() {
        // 900 ms de silencio y 100 ms de tono: la media quedaría muy por
        // debajo de la ventana más fuerte, que es el tono.
        let mut pcm = vec![0i16; 14_400];
        pcm.extend(sine_pcm(16_000, 100, 0.5));
        let level = crate::loudest_window_dbfs(&pcm, 16_000);
        assert!((level + 9.0).abs() < 1.0, "obtenido: {level}");
    }

    #[test]
    fn recent_level_uses_only_the_last_100_ms_of_the_interleaved_buffer() {
        // 48 kHz estéreo: 100 ms son 9600 muestras. Antes, silencio; al final,
        // un tramo de amplitud constante 0,1 de exactamente esa longitud.
        let mut samples = vec![0.0f32; 48_000];
        samples.extend(std::iter::repeat_n(0.1f32, 9_600));
        let buffer = std::sync::Mutex::new(samples);
        let level = crate::recent_level_dbfs(&buffer, 48_000, 2);
        assert!((level + 20.0).abs() < 0.1, "obtenido: {level}");
        let empty = std::sync::Mutex::new(Vec::<f32>::new());
        assert_eq!(crate::recent_level_dbfs(&empty, 48_000, 2), -90.0);
    }
}
