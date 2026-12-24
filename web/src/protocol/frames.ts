// Tramas binarias del protocolo v1: enteros little-endian sobre DataView y
// PCM de 16 bits con signo, también little-endian. El navegador codifica las
// que envía y decodifica la que recibe, con el formato de
// `crates/avi-session/src/events.rs`:
// - audio.in  (tipo 1, se envía): seq u32, primera muestra u64, PCM16.
// - audio.out (tipo 2, se recibe): segmento u32, seq u32, PCM16.
// - video.chunk (tipo 3, se envía): seq u32, bytes.

const FRAME_AUDIO_IN = 1;
const FRAME_AUDIO_OUT = 2;
const FRAME_VIDEO_CHUNK = 3;

const AUDIO_IN_HEADER_LEN = 1 + 4 + 8;
const AUDIO_OUT_HEADER_LEN = 1 + 4 + 4;
const VIDEO_CHUNK_HEADER_LEN = 1 + 4;

/// Trama que no cumple el protocolo (equivalente a `invalid_frame`).
export class FrameDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "FrameDecodeError";
  }
}

/** Bloque de audio sintetizado ya decodificado. */
export interface AudioOutFrame {
  segmentId: number;
  seq: number;
  pcm: Int16Array;
}

function bufferOf(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

/// Codifica un bloque `audio.in`. La primera muestra viaja como u64: el
/// emisor la conserva como `bigint` para no perder precisión antes de codificar.
export function encodeAudioIn(seq: number, firstSample: bigint, pcm: Int16Array): Uint8Array {
  const bytes = new Uint8Array(AUDIO_IN_HEADER_LEN + pcm.length * 2);
  const view = bufferOf(bytes);
  view.setUint8(0, FRAME_AUDIO_IN);
  view.setUint32(1, seq, true);
  view.setBigUint64(5, firstSample, true);
  for (let i = 0; i < pcm.length; i++) {
    view.setInt16(AUDIO_IN_HEADER_LEN + i * 2, pcm[i], true);
  }
  return bytes;
}

/// Decodifica un bloque `audio.out`, lo único que el servidor envía en binario.
export function decodeAudioOut(bytes: Uint8Array): AudioOutFrame {
  if (bytes.length < AUDIO_OUT_HEADER_LEN) {
    throw new FrameDecodeError(
      `La trama tiene ${bytes.length} bytes y su cabecera exige al menos ${AUDIO_OUT_HEADER_LEN}.`,
    );
  }
  const view = bufferOf(bytes);
  const kind = view.getUint8(0);
  if (kind !== FRAME_AUDIO_OUT) {
    throw new FrameDecodeError(
      `La trama es de tipo ${kind} y este canal espera el tipo ${FRAME_AUDIO_OUT}.`,
    );
  }
  const pcmBytes = bytes.length - AUDIO_OUT_HEADER_LEN;
  if (pcmBytes % 2 !== 0) {
    throw new FrameDecodeError("El audio PCM de 16 bits tiene una cantidad impar de bytes.");
  }
  const pcm = new Int16Array(pcmBytes / 2);
  for (let i = 0; i < pcm.length; i++) {
    pcm[i] = view.getInt16(AUDIO_OUT_HEADER_LEN + i * 2, true);
  }
  return { segmentId: view.getUint32(1, true), seq: view.getUint32(5, true), pcm };
}

/// Codifica un trozo `video.chunk`.
export function encodeVideoChunk(seq: number, payload: Uint8Array): Uint8Array {
  const bytes = new Uint8Array(VIDEO_CHUNK_HEADER_LEN + payload.length);
  const view = bufferOf(bytes);
  view.setUint8(0, FRAME_VIDEO_CHUNK);
  view.setUint32(1, seq, true);
  bytes.set(payload, VIDEO_CHUNK_HEADER_LEN);
  return bytes;
}
