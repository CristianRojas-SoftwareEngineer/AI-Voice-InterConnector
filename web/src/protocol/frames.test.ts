// Casos de ida y vuelta de las tres tramas con los vectores byte a byte del
// catálogo del servidor (`crates/avi-session/src/events.rs`).

import { describe, expect, it } from "vitest";
import {
  decodeAudioIn,
  decodeAudioOut,
  decodeVideoChunk,
  encodeAudioIn,
  encodeAudioOut,
  encodeVideoChunk,
  FrameDecodeError,
} from "./frames";

describe("audio.in", () => {
  it("codifica la cabecera little-endian como el servidor", () => {
    const bytes = encodeAudioIn(
      0x0102_0304,
      0x0807_0605_0403_0201n,
      new Int16Array([-2, 0x0102]),
    );
    expect(Array.from(bytes)).toEqual([
      1, 0x04, 0x03, 0x02, 0x01, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0xfe, 0xff,
      0x02, 0x01,
    ]);
  });

  it("decodifica de vuelta con la primera muestra dentro del rango seguro", () => {
    const bytes = encodeAudioIn(7, 123_456n, new Int16Array([1, -1, 300]));
    const frame = decodeAudioIn(bytes);
    expect(frame.seq).toBe(7);
    expect(frame.firstSample).toBe(123_456);
    expect(Array.from(frame.pcm)).toEqual([1, -1, 300]);
  });

  it("rechaza una primera muestra que supera el entero máximo seguro", () => {
    const bytes = encodeAudioIn(0, 0x0807_0605_0403_0201n, new Int16Array([]));
    expect(() => decodeAudioIn(bytes)).toThrow(FrameDecodeError);
  });

  it("admite la carga vacía y rechaza los recortes y el PCM impar", () => {
    const empty = encodeAudioIn(0, 0n, new Int16Array([]));
    expect(decodeAudioIn(empty).pcm.length).toBe(0);
    expect(() => decodeAudioIn(new Uint8Array([]))).toThrow(FrameDecodeError);
    expect(() => decodeAudioIn(new Uint8Array([1, 0, 0]))).toThrow(FrameDecodeError);
    const odd = new Uint8Array([...encodeAudioIn(0, 0n, new Int16Array([1])), 0]);
    expect(() => decodeAudioIn(odd)).toThrow(FrameDecodeError);
  });

  it("rechaza un tipo de trama ajeno a este canal", () => {
    const wrong = encodeAudioOut(1, 1, new Int16Array([0]));
    expect(() => decodeAudioIn(wrong)).toThrow(FrameDecodeError);
    const unknown = new Uint8Array([9, 0, 0, 0, 0]);
    expect(() => decodeAudioIn(unknown)).toThrow(FrameDecodeError);
  });
});

describe("audio.out", () => {
  it("codifica tipo, segmento y secuencia y decodifica de vuelta", () => {
    const bytes = encodeAudioOut(9, 2, new Int16Array([-32768, 0, 32767]));
    expect(bytes[0]).toBe(2);
    expect(bytes.length).toBe(9 + 6);
    const frame = decodeAudioOut(bytes);
    expect(frame.segmentId).toBe(9);
    expect(frame.seq).toBe(2);
    expect(Array.from(frame.pcm)).toEqual([-32768, 0, 32767]);
  });

  it("rechaza recortes por debajo de la cabecera", () => {
    expect(() => decodeAudioOut(new Uint8Array([2, 0, 0, 0]))).toThrow(FrameDecodeError);
  });
});

describe("video.chunk", () => {
  it("codifica tipo y secuencia y decodifica de vuelta", () => {
    const bytes = encodeVideoChunk(5, new Uint8Array([1, 2, 3]));
    expect(Array.from(bytes)).toEqual([3, 5, 0, 0, 0, 1, 2, 3]);
    const frame = decodeVideoChunk(bytes);
    expect(frame.seq).toBe(5);
    expect(Array.from(frame.bytes)).toEqual([1, 2, 3]);
  });

  it("rechaza recortes por debajo de la cabecera", () => {
    expect(() => decodeVideoChunk(new Uint8Array([3, 0]))).toThrow(FrameDecodeError);
  });
});
