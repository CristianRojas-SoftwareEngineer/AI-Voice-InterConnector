// Tramas binarias contra los vectores byte a byte del catálogo del servidor
// (`crates/avi-session/src/events.rs`).

import { describe, expect, it } from "vitest";
import { decodeAudioOut, encodeAudioIn, encodeVideoChunk, FrameDecodeError } from "./frames";
import { audioOutFrame } from "./testing";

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
});

describe("audio.out", () => {
  it("decodifica segmento, secuencia y muestras", () => {
    const frame = decodeAudioOut(
      new Uint8Array([2, 0x04, 0x03, 0x02, 0x01, 0x05, 0, 0, 0, 0x00, 0x80, 0xff, 0x7f]),
    );
    expect(frame.segmentId).toBe(0x0102_0304);
    expect(frame.seq).toBe(5);
    expect(Array.from(frame.pcm)).toEqual([-32768, 32767]);
  });

  it("admite la carga vacía y rechaza recortes, PCM impar y otros tipos de trama", () => {
    const empty = audioOutFrame(0, 0, []);
    expect(decodeAudioOut(empty).pcm.length).toBe(0);
    expect(() => decodeAudioOut(empty.slice(0, 8))).toThrow(FrameDecodeError);
    expect(() => decodeAudioOut(new Uint8Array([...empty, 0]))).toThrow(FrameDecodeError);
    expect(() => decodeAudioOut(new Uint8Array([1, ...empty.slice(1)]))).toThrow(FrameDecodeError);
  });
});

describe("video.chunk", () => {
  it("codifica tipo, secuencia y carga", () => {
    expect(Array.from(encodeVideoChunk(5, new Uint8Array([1, 2, 3])))).toEqual([
      3, 5, 0, 0, 0, 1, 2, 3,
    ]);
  });
});
