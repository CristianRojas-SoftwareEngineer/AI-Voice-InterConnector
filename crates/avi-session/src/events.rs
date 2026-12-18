// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Mensajes de la versión 1 del protocolo de la sesión.
//!
//! Los mensajes de control son JSON con el campo `type` como etiqueta; los
//! bloques de audio y de video son tramas binarias con una cabecera mínima. Todas
//! las posiciones de entrada son índices de muestra de 64 bits desde el inicio de
//! la sesión. Los enteros de las cabeceras van en little-endian y el audio es PCM
//! de 16 bits con signo, también en little-endian.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Versión del protocolo que implementa este crate.
pub const PROTOCOL_VERSION: u32 = 1;

/// Tipo de trama binaria del audio capturado (navegador a daemon).
pub const FRAME_AUDIO_IN: u8 = 1;
/// Tipo de trama binaria del audio sintetizado (daemon a navegador).
pub const FRAME_AUDIO_OUT: u8 = 2;
/// Tipo de trama binaria de un trozo de video (navegador a daemon).
pub const FRAME_VIDEO_CHUNK: u8 = 3;

/// Tamaño de la cabecera de `audio.in`: tipo, `seq` y primera muestra.
pub const AUDIO_IN_HEADER_LEN: usize = 1 + 4 + 8;
/// Tamaño de la cabecera de `audio.out`: tipo, identificador de segmento y `seq`.
pub const AUDIO_OUT_HEADER_LEN: usize = 1 + 4 + 4;
/// Tamaño de la cabecera de `video.chunk`: tipo y `seq`.
pub const VIDEO_CHUNK_HEADER_LEN: usize = 1 + 4;

/// Modo de salida de un segmento: el audio original o la voz doblada a un idioma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutputMode {
    #[serde(rename = "original")]
    Original,
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "en")]
    En,
}

/// Idioma que habla el usuario en la entrada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputLanguage {
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "en")]
    En,
}

/// Acción de una marca de toma.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TakeAction {
    Start,
    End,
}

/// Resultado de la salida de un segmento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputStatus {
    Complete,
    Partial,
    Omitted,
}

/// Etapa del recorrido de un segmento en la que ocurrió una incidencia.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IncidentStage {
    Segmentation,
    Transcription,
    Translation,
    Synthesis,
}

/// Trama o mensaje que no cumple el protocolo. Todos los casos se traducen al
/// motivo `invalid_frame`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    #[error("La trama tiene {got} bytes y su cabecera exige al menos {needed}.")]
    TooShort { needed: usize, got: usize },
    #[error("El tipo de trama {0} no existe en el protocolo.")]
    UnknownType(u8),
    #[error("La trama es de tipo {got} y este canal espera el tipo {expected}.")]
    UnexpectedType { expected: u8, got: u8 },
    #[error("El audio PCM de 16 bits tiene una cantidad impar de bytes.")]
    OddPcmLength,
    #[error("El mensaje JSON no es válido para el protocolo: {0}")]
    InvalidJson(String),
}

impl FrameError {
    /// Motivo del contrato de la CLI al que se traduce el error.
    pub fn reason(&self) -> &'static str {
        "invalid_frame"
    }
}

/// El cliente declara una versión del protocolo que este crate no implementa.
/// Se traduce al motivo `unsupported_version`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("La versión {received} del protocolo no está soportada; se espera la {PROTOCOL_VERSION}.")]
pub struct UnsupportedVersion {
    pub received: u32,
}

impl UnsupportedVersion {
    /// Motivo del contrato de la CLI al que se traduce el error.
    pub fn reason(&self) -> &'static str {
        "unsupported_version"
    }
}

/// Comprueba que la versión declarada por el cliente es la que implementa el
/// crate.
pub fn check_version(version: u32) -> Result<(), UnsupportedVersion> {
    if version == PROTOCOL_VERSION {
        Ok(())
    } else {
        Err(UnsupportedVersion { received: version })
    }
}

/// Mensaje JSON con codificación y decodificación a texto.
pub trait JsonMessage: Serialize + DeserializeOwned {
    /// Serializa el mensaje a JSON.
    fn encode(&self) -> String {
        serde_json::to_string(self).expect("un mensaje del protocolo siempre se serializa")
    }

    /// Interpreta un mensaje JSON; un texto inválido o de tipo desconocido es
    /// una trama inválida.
    fn decode(text: &str) -> Result<Self, FrameError> {
        serde_json::from_str(text).map_err(|e| FrameError::InvalidJson(e.to_string()))
    }
}

/// Mensajes JSON del navegador al daemon en el canal de audio y control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ClientMessage {
    #[serde(rename = "session.start")]
    SessionStart {
        v: u32,
        token: String,
        input_language: InputLanguage,
        voice: String,
        mode: OutputMode,
        sample_rate: u32,
    },
    #[serde(rename = "mode.request")]
    ModeRequest { mode: OutputMode },
    #[serde(rename = "take.mark")]
    TakeMark { action: TakeAction },
    /// Muestra de entrada en que empezó a sonar una salida.
    #[serde(rename = "output.played")]
    OutputPlayed { segment_id: u32, input_sample: u64 },
    #[serde(rename = "session.stop")]
    SessionStop {},
}

impl JsonMessage for ClientMessage {}

/// Mensajes JSON del daemon al navegador en el canal de audio y control.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    #[serde(rename = "session.ready")]
    SessionReady { session_id: String, v: u32 },
    /// Modo asignado a la entrada a partir de un segmento.
    #[serde(rename = "mode.applied")]
    ModeApplied {
        mode: OutputMode,
        from_segment_id: u32,
    },
    #[serde(rename = "segment.closed")]
    SegmentClosed {
        segment_id: u32,
        start_sample: u64,
        end_sample: u64,
        mode: OutputMode,
    },
    /// Modo que está sonando.
    #[serde(rename = "output.started")]
    OutputStarted { segment_id: u32, mode: OutputMode },
    #[serde(rename = "output.ended")]
    OutputEnded {
        segment_id: u32,
        status: OutputStatus,
    },
    #[serde(rename = "incident")]
    Incident {
        segment_id: u32,
        stage: IncidentStage,
        reason: String,
    },
    #[serde(rename = "backlog")]
    Backlog {
        pending_segments: u32,
        oldest_wait_ms: u64,
    },
    #[serde(rename = "session.draining")]
    SessionDraining {},
    #[serde(rename = "session.ended")]
    SessionEnded {
        final_input_sample: u64,
        emitted: u32,
        omitted: u32,
    },
    #[serde(rename = "error")]
    Error { reason: String, message: String },
}

impl JsonMessage for ServerMessage {}

/// Mensajes JSON del navegador al daemon en el canal de video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum VideoClientMessage {
    #[serde(rename = "video.start")]
    VideoStart {
        session_id: String,
        token: String,
        mime_type: String,
    },
    #[serde(rename = "video.end")]
    VideoEnd { last_seq: u32 },
}

impl JsonMessage for VideoClientMessage {}

/// Mensajes JSON del daemon al navegador en el canal de video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum VideoServerMessage {
    #[serde(rename = "video.ack")]
    VideoAck { seq: u32 },
}

impl JsonMessage for VideoServerMessage {}

/// Bloque de audio capturado: `[tipo=1][seq u32][primera_muestra u64]` seguido
/// de PCM de 16 bits mono a la frecuencia nativa del dispositivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioIn {
    pub seq: u32,
    pub first_sample: u64,
    pub pcm: Vec<i16>,
}

/// Bloque de audio sintetizado: `[tipo=2][segment_id u32][seq u32]` seguido de
/// PCM de 16 bits mono a 24 kHz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOut {
    pub segment_id: u32,
    pub seq: u32,
    pub pcm: Vec<i16>,
}

/// Trozo de video: `[tipo=3][seq u32]` seguido de los bytes del trozo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoChunk {
    pub seq: u32,
    pub bytes: Vec<u8>,
}

/// Comprueba el largo mínimo y el tipo de una trama y devuelve el resto tras
/// el byte de tipo. Un tipo que no existe en el protocolo se distingue de uno
/// válido en otro canal.
fn check_header(frame: &[u8], expected: u8, header_len: usize) -> Result<&[u8], FrameError> {
    let Some((&kind, rest)) = frame.split_first() else {
        return Err(FrameError::TooShort {
            needed: header_len,
            got: 0,
        });
    };
    if !matches!(kind, FRAME_AUDIO_IN | FRAME_AUDIO_OUT | FRAME_VIDEO_CHUNK) {
        return Err(FrameError::UnknownType(kind));
    }
    if kind != expected {
        return Err(FrameError::UnexpectedType {
            expected,
            got: kind,
        });
    }
    if frame.len() < header_len {
        return Err(FrameError::TooShort {
            needed: header_len,
            got: frame.len(),
        });
    }
    Ok(rest)
}

fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn read_u64(bytes: &[u8]) -> u64 {
    let mut raw = [0u8; 8];
    raw.copy_from_slice(&bytes[..8]);
    u64::from_le_bytes(raw)
}

fn decode_pcm(bytes: &[u8]) -> Result<Vec<i16>, FrameError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(FrameError::OddPcmLength);
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
        .collect())
}

fn push_pcm(frame: &mut Vec<u8>, pcm: &[i16]) {
    for sample in pcm {
        frame.extend_from_slice(&sample.to_le_bytes());
    }
}

impl AudioIn {
    pub fn encode(&self) -> Vec<u8> {
        let mut frame = Vec::with_capacity(AUDIO_IN_HEADER_LEN + self.pcm.len() * 2);
        frame.push(FRAME_AUDIO_IN);
        frame.extend_from_slice(&self.seq.to_le_bytes());
        frame.extend_from_slice(&self.first_sample.to_le_bytes());
        push_pcm(&mut frame, &self.pcm);
        frame
    }

    pub fn decode(frame: &[u8]) -> Result<Self, FrameError> {
        let rest = check_header(frame, FRAME_AUDIO_IN, AUDIO_IN_HEADER_LEN)?;
        Ok(Self {
            seq: read_u32(rest),
            first_sample: read_u64(&rest[4..]),
            pcm: decode_pcm(&rest[12..])?,
        })
    }
}

impl AudioOut {
    pub fn encode(&self) -> Vec<u8> {
        let mut frame = Vec::with_capacity(AUDIO_OUT_HEADER_LEN + self.pcm.len() * 2);
        frame.push(FRAME_AUDIO_OUT);
        frame.extend_from_slice(&self.segment_id.to_le_bytes());
        frame.extend_from_slice(&self.seq.to_le_bytes());
        push_pcm(&mut frame, &self.pcm);
        frame
    }

    pub fn decode(frame: &[u8]) -> Result<Self, FrameError> {
        let rest = check_header(frame, FRAME_AUDIO_OUT, AUDIO_OUT_HEADER_LEN)?;
        Ok(Self {
            segment_id: read_u32(rest),
            seq: read_u32(&rest[4..]),
            pcm: decode_pcm(&rest[8..])?,
        })
    }
}

impl VideoChunk {
    pub fn encode(&self) -> Vec<u8> {
        let mut frame = Vec::with_capacity(VIDEO_CHUNK_HEADER_LEN + self.bytes.len());
        frame.push(FRAME_VIDEO_CHUNK);
        frame.extend_from_slice(&self.seq.to_le_bytes());
        frame.extend_from_slice(&self.bytes);
        frame
    }

    pub fn decode(frame: &[u8]) -> Result<Self, FrameError> {
        let rest = check_header(frame, FRAME_VIDEO_CHUNK, VIDEO_CHUNK_HEADER_LEN)?;
        Ok(Self {
            seq: read_u32(rest),
            bytes: rest[4..].to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn round_trip<T: JsonMessage + PartialEq + std::fmt::Debug>(message: T) {
        let text = message.encode();
        assert_eq!(T::decode(&text).unwrap(), message, "{text}");
    }

    #[test]
    fn client_messages_round_trip_with_the_catalog_fields() {
        let start = ClientMessage::SessionStart {
            v: 1,
            token: "t0k3n".to_string(),
            input_language: InputLanguage::Es,
            voice: "default".to_string(),
            mode: OutputMode::Original,
            sample_rate: 48_000,
        };
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&start.encode()).unwrap(),
            json!({
                "type": "session.start", "v": 1, "token": "t0k3n",
                "input_language": "es", "voice": "default",
                "mode": "original", "sample_rate": 48000
            })
        );
        round_trip(start);
        round_trip(ClientMessage::ModeRequest {
            mode: OutputMode::En,
        });
        round_trip(ClientMessage::TakeMark {
            action: TakeAction::End,
        });
        round_trip(ClientMessage::OutputPlayed {
            segment_id: 7,
            input_sample: 1 << 40,
        });
        round_trip(ClientMessage::SessionStop {});
        assert_eq!(
            ClientMessage::SessionStop {}.encode(),
            r#"{"type":"session.stop"}"#
        );
    }

    #[test]
    fn server_messages_round_trip_with_the_catalog_fields() {
        round_trip(ServerMessage::SessionReady {
            session_id: "s-1".to_string(),
            v: 1,
        });
        round_trip(ServerMessage::ModeApplied {
            mode: OutputMode::Es,
            from_segment_id: 3,
        });
        round_trip(ServerMessage::SegmentClosed {
            segment_id: 3,
            start_sample: 10,
            end_sample: 20,
            mode: OutputMode::En,
        });
        round_trip(ServerMessage::OutputStarted {
            segment_id: 3,
            mode: OutputMode::Original,
        });
        round_trip(ServerMessage::OutputEnded {
            segment_id: 3,
            status: OutputStatus::Partial,
        });
        round_trip(ServerMessage::Incident {
            segment_id: 3,
            stage: IncidentStage::Translation,
            reason: "translation_failed".to_string(),
        });
        round_trip(ServerMessage::Incident {
            segment_id: 4,
            stage: IncidentStage::Segmentation,
            reason: "transcription_failed".to_string(),
        });
        round_trip(ServerMessage::Backlog {
            pending_segments: 2,
            oldest_wait_ms: 1500,
        });
        round_trip(ServerMessage::SessionDraining {});
        round_trip(ServerMessage::SessionEnded {
            final_input_sample: 99,
            emitted: 4,
            omitted: 1,
        });
        round_trip(ServerMessage::Error {
            reason: "unauthorized".to_string(),
            message: "Token no válido.".to_string(),
        });
        assert_eq!(
            ServerMessage::OutputEnded {
                segment_id: 1,
                status: OutputStatus::Omitted
            }
            .encode(),
            r#"{"type":"output.ended","segment_id":1,"status":"omitted"}"#
        );
    }

    #[test]
    fn video_messages_round_trip() {
        round_trip(VideoClientMessage::VideoStart {
            session_id: "s-1".to_string(),
            token: "t".to_string(),
            mime_type: "video/webm;codecs=vp9,opus".to_string(),
        });
        round_trip(VideoClientMessage::VideoEnd { last_seq: 12 });
        round_trip(VideoServerMessage::VideoAck { seq: 12 });
    }

    #[test]
    fn unknown_message_type_or_malformed_json_is_an_invalid_frame() {
        for text in [r#"{"type":"nope"}"#, "no es json", r#"{"mode":"es"}"#] {
            let error = ClientMessage::decode(text).unwrap_err();
            assert_eq!(error.reason(), "invalid_frame");
        }
    }

    #[test]
    fn audio_in_header_is_little_endian_and_round_trips() {
        let frame = AudioIn {
            seq: 0x0102_0304,
            first_sample: 0x0807_0605_0403_0201,
            pcm: vec![-2, 0x0102],
        };
        let bytes = frame.encode();
        assert_eq!(
            bytes,
            [
                1, 0x04, 0x03, 0x02, 0x01, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0xFE,
                0xFF, 0x02, 0x01
            ]
        );
        assert_eq!(AudioIn::decode(&bytes).unwrap(), frame);
    }

    #[test]
    fn audio_out_and_video_chunk_round_trip() {
        let out = AudioOut {
            segment_id: 9,
            seq: 2,
            pcm: vec![i16::MIN, 0, i16::MAX],
        };
        let bytes = out.encode();
        assert_eq!(bytes[0], 2);
        assert_eq!(bytes.len(), AUDIO_OUT_HEADER_LEN + 6);
        assert_eq!(AudioOut::decode(&bytes).unwrap(), out);

        let chunk = VideoChunk {
            seq: 5,
            bytes: vec![1, 2, 3],
        };
        let bytes = chunk.encode();
        assert_eq!(bytes, [3, 5, 0, 0, 0, 1, 2, 3]);
        assert_eq!(VideoChunk::decode(&bytes).unwrap(), chunk);
    }

    #[test]
    fn empty_payloads_are_valid_frames() {
        let frame = AudioIn {
            seq: 0,
            first_sample: 0,
            pcm: Vec::new(),
        };
        assert_eq!(AudioIn::decode(&frame.encode()).unwrap(), frame);
    }

    #[test]
    fn short_frames_are_rejected_as_invalid_frame() {
        assert_eq!(
            AudioIn::decode(&[]).unwrap_err(),
            FrameError::TooShort { needed: 13, got: 0 }
        );
        assert_eq!(
            AudioIn::decode(&[1, 0, 0, 0, 0]).unwrap_err(),
            FrameError::TooShort { needed: 13, got: 5 }
        );
        assert_eq!(
            AudioOut::decode(&[2, 0, 0, 0, 0]).unwrap_err(),
            FrameError::TooShort { needed: 9, got: 5 }
        );
        assert_eq!(
            VideoChunk::decode(&[3, 0]).unwrap_err(),
            FrameError::TooShort { needed: 5, got: 2 }
        );
        assert_eq!(AudioIn::decode(&[]).unwrap_err().reason(), "invalid_frame");
    }

    #[test]
    fn unknown_or_misplaced_type_is_rejected_as_invalid_frame() {
        let mut frame = AudioIn {
            seq: 1,
            first_sample: 0,
            pcm: vec![1],
        }
        .encode();
        frame[0] = 9;
        let error = AudioIn::decode(&frame).unwrap_err();
        assert_eq!(error, FrameError::UnknownType(9));
        assert_eq!(error.reason(), "invalid_frame");
        frame[0] = FRAME_VIDEO_CHUNK;
        assert_eq!(
            AudioIn::decode(&frame).unwrap_err(),
            FrameError::UnexpectedType {
                expected: 1,
                got: 3
            }
        );
    }

    #[test]
    fn odd_pcm_length_is_rejected() {
        let mut frame = AudioIn {
            seq: 1,
            first_sample: 0,
            pcm: vec![1],
        }
        .encode();
        frame.push(0);
        assert_eq!(
            AudioIn::decode(&frame).unwrap_err(),
            FrameError::OddPcmLength
        );
    }

    #[test]
    fn only_version_one_is_supported() {
        assert_eq!(check_version(1), Ok(()));
        let error = check_version(2).unwrap_err();
        assert_eq!(error.received, 2);
        assert_eq!(error.reason(), "unsupported_version");
    }
}
