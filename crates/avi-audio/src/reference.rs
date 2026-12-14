// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Decodificación de audios de referencia de clonado de voz.
//!
//! Acepta los mismos formatos y aplica las mismas reglas que el motor de
//! síntesis: WAV de cualquier frecuencia, canales y profundidad; FLAC; MP3;
//! Ogg Vorbis; y M4A con AAC o ALAC. El formato se reconoce por el contenido,
//! no por la extensión. Se rechaza un contenedor con una pista de vídeo, de
//! subtítulos o sin códec de audio, el Opus, un archivo vacío o corrupto, una
//! frecuencia de muestreo de 0 Hz y un archivo sin muestras. Un WAV truncado
//! se acepta: se decodifican las muestras que contiene. La mezcla a mono
//! promedia los canales, salvo correlación negativa entre dos canales o una
//! diferencia de nivel mayor de 20 dB, en cuyo caso se toma el canal de mayor
//! RMS; es la misma regla que usa el motor al decodificar la referencia.

use std::fmt;
use std::io::Cursor;
use std::path::Path;

use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream as SymphoniaMediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// Audio de referencia ya decodificado y mezclado a mono, sin remuestrear:
/// conserva la frecuencia original del archivo.
pub struct DecodedReference {
    /// Frecuencia de muestreo original, en Hz.
    pub sample_rate: u32,
    /// Número de tramas (muestras por canal) decodificadas.
    pub frames: usize,
    /// Muestras mono mezcladas por promedio de canales.
    pub mono: Vec<f32>,
}

impl DecodedReference {
    /// Duración en segundos: tramas entre frecuencia de muestreo.
    pub fn duration_secs(&self) -> f64 {
        self.frames as f64 / self.sample_rate as f64
    }
}

impl fmt::Debug for DecodedReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DecodedReference")
            .field("sample_rate", &self.sample_rate)
            .field("frames", &self.frames)
            .field("duration_secs", &self.duration_secs())
            .finish_non_exhaustive()
    }
}

/// Error de decodificación de una referencia de clonado.
pub enum ReferenceError {
    /// El contenido no es un audio de referencia aceptable; la cadena nombra
    /// el motivo concreto.
    Invalid(String),
    /// Fallo de lectura del archivo, incluido que no exista.
    Io(std::io::Error),
}

impl fmt::Display for ReferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReferenceError::Invalid(_) => {
                write!(f, "El archivo no es un audio de referencia válido (WAV, FLAC, MP3, Ogg Vorbis o M4A).")
            }
            ReferenceError::Io(_) => write!(f, "No se pudo leer el archivo de audio."),
        }
    }
}

impl fmt::Debug for ReferenceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReferenceError::Invalid(detail) => write!(f, "ReferenceError::Invalid({detail:?})"),
            ReferenceError::Io(error) => write!(f, "ReferenceError::Io({error:?})"),
        }
    }
}

impl std::error::Error for ReferenceError {}

impl From<std::io::Error> for ReferenceError {
    fn from(error: std::io::Error) -> Self {
        ReferenceError::Io(error)
    }
}

fn invalid(detail: impl Into<String>) -> ReferenceError {
    ReferenceError::Invalid(detail.into())
}

/// Decodifica una referencia desde bytes en memoria, reconociendo el formato
/// por el contenido.
pub fn decode_reference(bytes: &[u8]) -> Result<DecodedReference, ReferenceError> {
    if bytes.is_empty() {
        return Err(invalid("el archivo está vacío"));
    }
    let cursor = Cursor::new(bytes);
    let mss = SymphoniaMediaSourceStream::new(Box::new(cursor), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Default::default(),
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| invalid(format!("no se pudo reconocer el formato ({e})")))?;

    // Cualquier pista que no sea de audio rechaza el archivo entero: un
    // contenedor con vídeo o subtítulos no es una referencia válida aunque
    // su pista de audio sí sea decodificable.
    for track in format.tracks() {
        match &track.codec_params {
            Some(CodecParameters::Audio(_)) => {}
            Some(CodecParameters::Video(_)) => {
                return Err(invalid("contiene una pista de vídeo"));
            }
            Some(CodecParameters::Subtitle(_)) => {
                return Err(invalid("contiene una pista de subtítulos"));
            }
            None => {
                return Err(invalid("la pista no declara un códec de audio"));
            }
            _ => {
                return Err(invalid("contiene una pista que no es de audio"));
            }
        }
    }

    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| invalid("no tiene pista de audio"))?;
    let params: &AudioCodecParameters = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| invalid("la pista de audio no declara parámetros"))?;
    if params.codec == symphonia::core::codecs::audio::CODEC_ID_NULL_AUDIO {
        return Err(invalid("la pista de audio no declara un códec"));
    }
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &Default::default())
        .map_err(|e| invalid(format!("códec de audio no admitido ({e})")))?;

    let mut interleaved: Vec<f32> = Vec::new();
    let mut rate: Option<u32> = None;
    let mut channels: Option<usize> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // Un fin de archivo inesperado cierra el audio: así se acepta un
            // WAV truncado, decodificando las muestras que contiene.
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(e) => {
                return Err(invalid(format!("error al leer el contenedor ({e})")));
            }
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = decoder
            .decode(&packet)
            .map_err(|e| invalid(format!("error al decodificar el audio ({e})")))?;
        if rate.is_none() {
            rate = Some(decoded.spec().rate());
            channels = Some(decoded.spec().channels().count());
        }
        let mut buf = vec![0.0f32; decoded.samples_interleaved()];
        decoded.copy_to_slice_interleaved(&mut buf);
        interleaved.extend_from_slice(&buf);
    }
    let _ = decoder.finalize();

    let sample_rate = rate.ok_or_else(|| invalid("no se decodificó ninguna muestra"))?;
    if sample_rate == 0 {
        return Err(invalid("declara una frecuencia de muestreo de 0 Hz"));
    }
    let channels = channels.unwrap_or(0);
    if channels == 0 || interleaved.is_empty() {
        return Err(invalid("no se decodificó ninguna muestra"));
    }
    let mono = mix_to_mono(&interleaved, channels);
    let frames = mono.len();
    Ok(DecodedReference {
        sample_rate,
        frames,
        mono,
    })
}

/// Decodifica una referencia desde un archivo. Un fallo de lectura es
/// `ReferenceError::Io`; el resto de rechazos es `ReferenceError::Invalid`.
pub fn decode_reference_file(path: &Path) -> Result<DecodedReference, ReferenceError> {
    let bytes = std::fs::read(path)?;
    decode_reference(&bytes)
}

/// Mezcla a mono: promedio de canales, salvo correlación negativa entre dos
/// canales o un canal más de 20 dB por debajo del de mayor RMS, en cuyo caso
/// se toma el canal de mayor RMS completo.
fn mix_to_mono(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    let frames = interleaved.len() / channels;
    // RMS por canal.
    let mut sums = vec![0.0f64; channels];
    for frame in interleaved[..frames * channels].chunks_exact(channels) {
        for (c, &s) in frame.iter().enumerate() {
            sums[c] += (s as f64) * (s as f64);
        }
    }
    let rms: Vec<f64> = sums
        .iter()
        .map(|&s| (s / frames.max(1) as f64).sqrt())
        .collect();
    let (loudest, &loudest_rms) = rms
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
        .unwrap();
    // Correlación entre el canal más fuerte y cada uno de los demás.
    let mut negative_correlation = false;
    for other in 0..channels {
        if other == loudest {
            continue;
        }
        let (mut sxy, mut sxx, mut syy) = (0.0f64, 0.0f64, 0.0f64);
        for f in 0..frames {
            let x = interleaved[f * channels + loudest] as f64;
            let y = interleaved[f * channels + other] as f64;
            sxy += x * y;
            sxx += x * x;
            syy += y * y;
        }
        if sxy < 0.0 && sxx > 0.0 && syy > 0.0 {
            negative_correlation = true;
            break;
        }
    }
    let weakest_rms = rms.iter().cloned().fold(f64::INFINITY, f64::min);
    let level_falloff = loudest_rms <= 0.0
        || weakest_rms <= 0.0
        || 20.0 * (loudest_rms / weakest_rms).log10() > 20.0;
    if negative_correlation || level_falloff {
        return (0..frames)
            .map(|f| interleaved[f * channels + loudest])
            .collect();
    }
    (0..frames)
        .map(|f| {
            let sum: f32 = interleaved[f * channels..(f + 1) * channels].iter().sum();
            sum / channels as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_path(name: &str) -> std::path::PathBuf {
        std::path::PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/assets/reference-formats/"
        ))
        .join(name)
    }

    fn assert_accepted(name: &str) {
        let decoded = decode_reference_file(&sample_path(name))
            .unwrap_or_else(|e| panic!("{name} debe aceptarse: {e}"));
        let secs = decoded.duration_secs();
        assert!(
            (0.9..=1.1).contains(&secs),
            "{name} debe durar entre 0,9 y 1,1 s; dura {secs}"
        );
        assert!(decoded.sample_rate > 0, "{name} debe declarar frecuencia");
        assert!(!decoded.mono.is_empty(), "{name} no debe quedar vacío");
        // Verificación por la vía de bytes, sin la extensión del archivo.
        let bytes = std::fs::read(sample_path(name)).expect("leer la muestra");
        let by_content = decode_reference(&bytes)
            .unwrap_or_else(|e| panic!("{name} debe aceptarse por contenido: {e}"));
        assert_eq!(by_content.frames, decoded.frames);
    }

    fn assert_rejected(name: &str) {
        match decode_reference_file(&sample_path(name)) {
            Err(ReferenceError::Invalid(_)) => {}
            Err(other) => panic!("{name} debe rechazarse con Invalid: {other:?}"),
            Ok(decoded) => panic!(
                "{name} debe rechazarse; se decodificaron {} tramas",
                decoded.frames
            ),
        }
    }

    #[test]
    fn accepted_flac() {
        assert_accepted("sample.flac");
    }

    #[test]
    fn accepted_mp3() {
        assert_accepted("sample.mp3");
    }

    #[test]
    fn accepted_ogg_vorbis() {
        assert_accepted("sample.ogg");
    }

    #[test]
    fn accepted_m4a_aac() {
        assert_accepted("sample-aac.m4a");
    }

    #[test]
    fn accepted_m4a_alac() {
        assert_accepted("sample-alac.m4a");
    }

    #[test]
    fn accepted_stereo_wav_48k() {
        assert_accepted("sample-stereo-48k.wav");
    }

    #[test]
    fn rejected_opus() {
        assert_rejected("sample.opus");
    }

    #[test]
    fn rejected_video_container() {
        assert_rejected("sample-video.mp4");
    }

    /// WAV mono de 16 bits y 16 kHz de `secs` segundos, con una rampa.
    fn wav_mono(secs: f64, rate: u32) -> Vec<u8> {
        let frames = (secs * rate as f64) as usize;
        let pcm: Vec<i16> = (0..frames)
            .map(|i| ((i * 37 % 200) as i16 - 100) * 100)
            .collect();
        crate::encode_pcm_mono_wav(&pcm, rate).expect("codificar el WAV de prueba")
    }

    #[test]
    fn truncated_wav_is_accepted_with_fewer_frames() {
        let full = wav_mono(1.0, 16_000);
        // Cabecera de 44 bytes seguida de 100 muestras (200 bytes): el
        // archivo declara 16 000 tramas pero solo contiene 100.
        let truncated = full[..44 + 200].to_vec();
        let decoded = decode_reference(&truncated).expect("el WAV truncado debe aceptarse");
        assert!(
            decoded.frames < 16_000,
            "deben decodificarse menos tramas que las declaradas: {}",
            decoded.frames
        );
        assert!(decoded.frames > 0, "debe quedar alguna trama");
    }

    #[test]
    fn zero_rate_wav_is_invalid() {
        let dir = tempfile::tempdir().expect("crear el temporal");
        let path = dir.path().join("zero.wav");
        crate::write_zero_rate_wav(&path);
        match decode_reference_file(&path) {
            Err(ReferenceError::Invalid(_)) => {}
            other => panic!("un WAV de 0 Hz debe ser Invalid: {other:?}"),
        }
    }

    #[test]
    fn empty_buffer_is_invalid() {
        match decode_reference(&[]) {
            Err(ReferenceError::Invalid(_)) => {}
            other => panic!("un buffer vacío debe ser Invalid: {other:?}"),
        }
    }

    #[test]
    fn arbitrary_bytes_are_invalid() {
        match decode_reference(&[0xABu8; 64]) {
            Err(ReferenceError::Invalid(_)) => {}
            other => panic!("64 bytes arbitrarios deben ser Invalid: {other:?}"),
        }
    }

    #[test]
    fn missing_file_is_io_error() {
        let path = sample_path("no-existe.wav");
        match decode_reference_file(&path) {
            Err(ReferenceError::Io(_)) => {}
            other => panic!("un archivo inexistente debe ser Io: {other:?}"),
        }
    }

    #[test]
    fn known_duration_is_exact() {
        let bytes = wav_mono(2.5, 16_000);
        let decoded = decode_reference(&bytes).expect("decodificar el WAV conocido");
        assert_eq!(decoded.sample_rate, 16_000);
        assert_eq!(decoded.frames, 40_000);
        assert!((decoded.duration_secs() - 2.5).abs() < 1e-9);
        assert_eq!(decoded.mono.len(), decoded.frames);
    }
}
