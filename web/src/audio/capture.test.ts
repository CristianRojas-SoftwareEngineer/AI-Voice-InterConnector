// Reproducción programada, utilidades PCM y procesador de captura.

import { describe, expect, it } from "vitest";
import { WORKLET_SOURCE } from "./captureWorklet";
import { applyFadeIn, encodeWavPcm16Mono, floatToPcm16 } from "./pcm";
import { PlaybackQueue } from "./playback";

function playbackHarness(sampleRate = 48000) {
  const starts: number[] = [];
  const reports: number[][] = [];
  const mixed = new Float32Array(sampleRate);
  const ctx = {
    currentTime: 0,
    sampleRate,
    createGain: () => ({ gain: {}, connect() {} }),
    createBuffer: (_: number, size: number, rate: number) => {
      expect(rate).toBe(sampleRate);
      const data = new Float32Array(size);
      return { getChannelData: () => data };
    },
    createBufferSource: () => ({
      buffer: { getChannelData: () => new Float32Array() },
      connect() {},
      start(when: number) {
        starts.push(when);
        const first = Math.round(when * sampleRate);
        expect(when * sampleRate).toBeCloseTo(first, 6);
        this.buffer.getChannelData().forEach((value, i) => { mixed[first + i] += value; });
      },
    }),
  };
  const queue = new PlaybackQueue(ctx as unknown as AudioContext, (id, when) => reports.push([id, when]));
  const send = (seq: number, ms: number, arrivalMs: number, pcm = new Int16Array(ms * 24)) => {
    ctx.currentTime = arrivalMs / 1000;
    queue.enqueue({ segmentId: 2, seq, pcm });
  };
  return { queue, send, starts, reports, mixed };
}

describe("Reproducción por bloques", () => {
  it.each([[80, 110, 50, 400], [100, 90, 130, 130]])(
    "mantiene el inicio continuo con un primer bloque de %i ms",
    (a, b, c, d) => {
      const { queue, starts, send, reports } = playbackHarness();
      send(0, a, 0);
      send(1, b, 180);
      expect(queue.isDrained(1)).toBe(false);
      send(2, c, 450.667);
      send(3, d, 660);
      expect(starts).toHaveLength(4);
      [a, b, c].forEach((ms, i) => expect(starts[i + 1] - starts[i]).toBeCloseTo(ms / 1000, 8));
      expect(reports).toHaveLength(1);
      expect(reports[0][1]).toBeCloseTo(0.69, 8);
    },
  );

  it.each([
    [48000, 1000], [48000, 5000], [48000, 8000], [48000, 10500],
    [44100, 1000], [44100, 8000], [44100, 10500],
    [16000, 1000], [16000, 6500],
  ])("a %i Hz reproduce un tono de %i Hz sin alterarlo, tampoco entre bloques", (rate, tone) => {
    const { mixed, reports, send } = playbackHarness(rate);
    const wave = (secs: number) => 0.5 * Math.sin(2 * Math.PI * tone * secs);
    let sent = 0;
    [80, 110, 50, 400].forEach((ms, seq) => {
      send(seq, ms, 0, Int16Array.from({ length: ms * 24 }, () => 32768 * wave(sent++ / 24000)));
    });
    const start = reports[0][1];
    // Los extremos llevan el fundido de entrada y el corte de la frase.
    const errors = mixed
      .slice(Math.ceil((start + 0.02) * rate), Math.floor((start + 0.62) * rate))
      .map((value, i) => value - wave((Math.ceil((start + 0.02) * rate) + i) / rate - start));
    expect(Math.max(...errors.map(Math.abs))).toBeLessThan(0.0005);
  });

  it("libera una frase corta al terminar y avisa una sola vez", () => {
    const { queue, starts, send, reports } = playbackHarness();
    send(0, 80, 0);
    expect(starts).toHaveLength(0);
    queue.finishSegment(2);
    queue.finishSegment(2);
    expect(starts).toHaveLength(1);
    expect(reports).toEqual([[2, 0.03]]);
    expect(queue.isDrained(0.12)).toBe(true);
  });

  it("reanuda inmediatamente si se agota la reserva dentro de la frase", () => {
    const { send, starts, reports } = playbackHarness();
    send(0, 400, 0);
    send(1, 110, 450);
    expect(starts[1]).toBeGreaterThanOrEqual(0.45);
    expect(starts[1]).toBeCloseTo(0.45, 4);
    expect(reports).toEqual([[2, 0.03]]);
  });
});

describe("floatToPcm16", () => {
  it("redondea y satura al rango de 16 bits", () => {
    const pcm = floatToPcm16(new Float32Array([0, 0.5, -0.5, 2, -2]));
    expect(Array.from(pcm)).toEqual([0, 16384, -16383, 32767, -32767]);
  });
});

describe("applyFadeIn", () => {
  it("atenúa el arranque con una rampa lineal hasta el fundido completo", () => {
    const samples = new Float32Array([1, 1, 1, 1, 1]);
    applyFadeIn(samples, 4);
    expect(Array.from(samples)).toEqual([0, 0.25, 0.5, 0.75, 1]);
  });

  it("con un fundido mayor que el bloque solo alcanza a atenuar lo que hay", () => {
    const samples = new Float32Array([1, 1]);
    applyFadeIn(samples, 8);
    expect(Array.from(samples)).toEqual([0, 0.125]);
  });
});

describe("encodeWavPcm16Mono", () => {
  it("escribe la cabecera RIFF y las muestras", () => {
    const wav = encodeWavPcm16Mono(new Float32Array([1, -1]), 16000);
    const view = new DataView(wav);
    const text = (at: number) => String.fromCharCode(...new Uint8Array(wav, at, 4));
    expect([text(0), text(8), text(12), text(36)]).toEqual(["RIFF", "WAVE", "fmt ", "data"]);
    expect(wav.byteLength).toBe(48);
    expect(view.getUint32(24, true)).toBe(16000);
    expect(view.getUint32(40, true)).toBe(4);
    expect([view.getInt16(44, true), view.getInt16(46, true)]).toEqual([32767, -32767]);
  });
});

interface WorkletMessage {
  type: string;
  currentTime?: number;
  firstSample?: number;
  samples?: Int16Array;
}

/** Ejecuta el procesador real con un ámbito de audio simulado a 5 kHz (bloques de 100). */
function captureProcessor() {
  const messages: WorkletMessage[] = [];
  const port = {
    onmessage: (_: { data: unknown }) => {},
    postMessage: (message: WorkletMessage) => messages.push(message),
  };
  type Processor = { process(inputs: Float32Array[][], outputs: Float32Array[][]): boolean };
  let create = (): Processor => {
    throw new Error("el procesador no se registró");
  };
  const register = (_: string, type: new () => Processor) => {
    create = () => new type();
  };
  new Function(
    "AudioWorkletProcessor",
    "registerProcessor",
    "sampleRate",
    "currentTime",
    WORKLET_SOURCE,
  )(class { port = port; }, register, 5000, 1.5);
  const processor = create();
  const push = (...channels: Float32Array[]) => {
    const output = channels.map((channel) => new Float32Array(channel.length));
    processor.process([channels], [output]);
    return output;
  };
  const blocks = () =>
    messages
      .filter((message) => message.type === "block")
      .map((message) => [message.firstSample, message.samples?.length]);
  return { messages, blocks, push, flush: () => port.onmessage({ data: { type: "flush" } }) };
}

describe("Procesador de captura", () => {
  it("declara su origen una sola vez, antes del primer bloque", () => {
    const { messages, push } = captureProcessor();
    push(new Float32Array(100));
    push(new Float32Array(100));
    expect(messages.map((message) => message.type)).toEqual(["origin", "block", "block"]);
    expect(messages[0].currentTime).toBe(1.5);
  });

  it("agrupa en bloques de 20 ms y cuenta los fotogramas", () => {
    const { blocks, push } = captureProcessor();
    push(new Float32Array(60));
    expect(blocks()).toEqual([]);
    push(new Float32Array(290));
    expect(blocks()).toEqual([[0, 100], [100, 100], [200, 100]]);
  });

  it("al detener entrega el resto parcial y luego nada", () => {
    const { blocks, push, flush } = captureProcessor();
    push(new Float32Array(130));
    flush();
    flush();
    expect(blocks()).toEqual([[0, 100], [100, 30]]);
  });

  it("promedia los canales, satura a 16 bits y pasa la entrada a la salida", () => {
    const { messages, push, flush } = captureProcessor();
    const left = new Float32Array([1, -1, 0.5, 2]);
    const right = new Float32Array([-1, 1, 0.25, 2]);
    expect(push(left, right)).toEqual([left, right]);
    flush();
    expect(Array.from(messages[1].samples ?? [])).toEqual([0, 0, 12288, 32767]);
  });
});
