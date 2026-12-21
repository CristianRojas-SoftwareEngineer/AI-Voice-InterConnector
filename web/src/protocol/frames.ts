// Tramas binarias del protocolo v1: enteros little-endian sobre DataView y
// PCM de 16 bits con signo, también little-endian. Espejo de
// `crates/avi-session/src/events.rs`:
// - audio.in  (tipo 1): seq u32, primera muestra u64, PCM16.
// - audio.out (tipo 2): segmento u32, seq u32, PCM16.
// - video.chunk (tipo 3): seq u32, bytes.

export const FRAME_AUDIO_IN = 1;
export const FRAME_AUDIO_OUT = 2;
export const FRAME_VIDEO_CHUNK = 3;

export const AUDIO_IN_HEADER_LEN = 1 + 4 + 8;
export const AUDIO_OUT_HEADER_LEN = 1 + 4 + 4;
export const VIDEO_CHUNK_HEADER_LEN = 1 + 4;

/// Trama que no cumple el protocolo (equivalente a `invalid_frame`).
export class FrameDecodeError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "FrameDecodeError";
  }
}

/** Bloque de audio capturado ya decodificado. */
export interface AudioInFrame {
  seq: number;
  firstSample: number;
  pcm: Int16Array;
}

/** Bloque de audio sintetizado ya decodificado. */
export interface AudioOutFrame {
  segmentId: number;
  seq: number;
  pcm: Int16Array;
}

/** Trozo de vídeo ya decodificado. */
export interface VideoChunkFrame {
  seq: number;
  bytes: Uint8Array;
}

function bufferOf(bytes: Uint8Array): DataView {
  return new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
}

function requireKind(bytes: Uint8Array, expected: number, headerLen: number): DataView {
  if (bytes.length === 0) {
    throw new FrameDecodeError(
      `La trama está vacía y su cabecera exige al menos ${headerLen} bytes.`,
    );
  }
  const kind = bytes[0];
  if (kind !== FRAME_AUDIO_IN && kind !== FRAME_AUDIO_OUT && kind !== FRAME_VIDEO_CHUNK) {
    throw new FrameDecodeError(`El tipo de trama ${kind} no existe en el protocolo.`);
  }
  if (kind !== expected) {
    throw new FrameDecodeError(
      `La trama es de tipo ${kind} y este canal espera el tipo ${expected}.`,
    );
  }
  if (bytes.length < headerLen) {
    throw new FrameDecodeError(
      `La trama tiene ${bytes.length} bytes y su cabecera exige al menos ${headerLen}.`,
    );
  }
  return bufferOf(bytes);
}

function decodePcm(view: DataView, offset: number, length: number): Int16Array {
  if (length % 2 !== 0) {
    throw new FrameDecodeError("El audio PCM de 16 bits tiene una cantidad impar de bytes.");
  }
  const out = new Int16Array(length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = view.getInt16(offset + i * 2, true);
  }
  return out;
}

function encodePcm(view: DataView, offset: number, pcm: Int16Array): void {
  for (let i = 0; i < pcm.length; i++) {
    view.setInt16(offset + i * 2, pcm[i], true);
  }
}

/// Codifica un bloque `audio.in`. La primera muestra viaja como u64: el
/// emisor la conserva como `bigint` para no perder precisión antes de codificar.
export function encodeAudioIn(seq: number, firstSample: bigint, pcm: Int16Array): Uint8Array {
  const bytes = new Uint8Array(AUDIO_IN_HEADER_LEN + pcm.length * 2);
  const view = bufferOf(bytes);
  view.setUint8(0, FRAME_AUDIO_IN);
  view.setUint32(1, seq, true);
  view.setBigUint64(5, firstSample, true);
  encodePcm(view, AUDIO_IN_HEADER_LEN, pcm);
  return bytes;
}

/// Decodifica un bloque `audio.in` comprobando que la primera muestra cabe
/// en un `number` seguro antes de convertirla.
export function decodeAudioIn(bytes: Uint8Array): AudioInFrame {
  const view = requireKind(bytes, FRAME_AUDIO_IN, AUDIO_IN_HEADER_LEN);
  const seq = view.getUint32(1, true);
  const first = view.getBigUint64(5, true);
  if (first > BigInt(Number.MAX_SAFE_INTEGER)) {
    throw new FrameDecodeError(
      "La primera muestra del bloque supera el entero máximo seguro de JavaScript.",
    );
  }
  return {
    seq,
    firstSample: Number(first),
    pcm: decodePcm(view, AUDIO_IN_HEADER_LEN, bytes.length - AUDIO_IN_HEADER_LEN),
  };
}

/// Codifica un bloque `audio.out`.
export function encodeAudioOut(segmentId: number, seq: number, pcm: Int16Array): Uint8Array {
  const bytes = new Uint8Array(AUDIO_OUT_HEADER_LEN + pcm.length * 2);
  const view = bufferOf(bytes);
  view.setUint8(0, FRAME_AUDIO_OUT);
  view.setUint32(1, segmentId, true);
  view.setUint32(5, seq, true);
  encodePcm(view, AUDIO_OUT_HEADER_LEN, pcm);
  return bytes;
}

/// Decodifica un bloque `audio.out`.
export function decodeAudioOut(bytes: Uint8Array): AudioOutFrame {
  const view = requireKind(bytes, FRAME_AUDIO_OUT, AUDIO_OUT_HEADER_LEN);
  return {
    segmentId: view.getUint32(1, true),
    seq: view.getUint32(5, true),
    pcm: decodePcm(view, AUDIO_OUT_HEADER_LEN, bytes.length - AUDIO_OUT_HEADER_LEN),
  };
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

/// Decodifica un trozo `video.chunk`.
export function decodeVideoChunk(bytes: Uint8Array): VideoChunkFrame {
  const view = requireKind(bytes, FRAME_VIDEO_CHUNK, VIDEO_CHUNK_HEADER_LEN);
  return {
    seq: view.getUint32(1, true),
    bytes: bytes.slice(VIDEO_CHUNK_HEADER_LEN),
  };
}
