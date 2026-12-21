// Reducción a mono, conteo de fotogramas y agrupación en bloques de 20 ms.

import { describe, expect, it } from "vitest";
import { applyFadeIn, BlockAssembler, downmixMono, floatToPcm16 } from "./pcm";
import { PlaybackQueue } from "./playback";

function playbackHarness() {
  const starts: number[] = [];
  const reports: number[][] = [];
  const ctx = {
    currentTime: 0,
    createGain: () => ({ gain: {}, connect() {} }),
    createBuffer: (_: number, size: number) => ({ getChannelData: () => new Float32Array(size) }),
    createBufferSource: () => ({ connect() {}, start: (when: number) => starts.push(when) }),
  };
  const queue = new PlaybackQueue(ctx as unknown as AudioContext, (id, when) => reports.push([id, when]));
  const send = (seq: number, ms: number, arrivalMs: number) => {
    ctx.currentTime = arrivalMs / 1000;
    queue.enqueue({ segmentId: 2, seq, pcm: new Int16Array(ms * 24) });
  };
  return { queue, send, starts, reports };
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
      expect(reports).toEqual([[2, starts[0]]]);
      expect(starts[0]).toBeCloseTo(0.69);
    },
  );

  it("libera una frase corta al terminar y avisa una sola vez", () => {
    const { queue, starts, send, reports } = playbackHarness();
    send(0, 80, 0);
    expect(starts).toHaveLength(0);
    queue.finishSegment(2);
    queue.finishSegment(2);
    expect(starts).toEqual([0.03]);
    expect(reports).toEqual([[2, 0.03]]);
    expect(queue.isDrained(0.12)).toBe(true);
  });

  it("reanuda inmediatamente si se agota la reserva dentro de la frase", () => {
    const { send, starts, reports } = playbackHarness();
    send(0, 400, 0);
    send(1, 110, 450);
    expect(starts).toEqual([0.03, 0.45]);
    expect(reports).toEqual([[2, 0.03]]);
  });
});

describe("downmixMono", () => {
  it("promedia dos canales muestra a muestra", () => {
    const left = new Float32Array([1, -1, 0.5]);
    const right = new Float32Array([-1, 1, 0.25]);
    const mono = downmixMono([left, right]);
    expect(Array.from(mono)).toEqual([0, 0, 0.375]);
  });

  it("con un solo canal devuelve sus muestras", () => {
    expect(Array.from(downmixMono([new Float32Array([0.25])]))).toEqual([0.25]);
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

describe("BlockAssembler", () => {
  it("agrupa en bloques de 20 ms llevando el conteo de fotogramas", () => {
    const assembler = new BlockAssembler(960); // 20 ms a 48 kHz
    const first = assembler.push(new Float32Array(960).fill(0.5));
    expect(first).toHaveLength(1);
    expect(first[0].firstSample).toBe(0);
    expect(first[0].pcm.length).toBe(960);

    const second = assembler.push(new Float32Array(480).fill(0.25));
    expect(second).toHaveLength(0);
    const third = assembler.push(new Float32Array(480).fill(0.25));
    expect(third).toHaveLength(1);
    expect(third[0].firstSample).toBe(960);
    expect(assembler.totalSamples).toBe(1920);
  });

  it("emite bloques intermedios cuando un empuje cruza varios límites", () => {
    const assembler = new BlockAssembler(100);
    const blocks = assembler.push(new Float32Array(350));
    expect(blocks.map((b) => b.firstSample)).toEqual([0, 100, 200]);
    expect(assembler.totalSamples).toBe(350);
  });

  it("flush entrega el resto parcial con su primera muestra y luego nada", () => {
    const assembler = new BlockAssembler(100);
    assembler.push(new Float32Array(130));
    const rest = assembler.flush();
    expect(rest?.firstSample).toBe(100);
    expect(rest?.pcm.length).toBe(30);
    expect(assembler.flush()).toBeNull();
  });
});
