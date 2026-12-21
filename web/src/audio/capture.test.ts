// Reducción a mono, conteo de fotogramas y agrupación en bloques de 20 ms.

import { describe, expect, it } from "vitest";
import { applyFadeIn, BlockAssembler, downmixMono, floatToPcm16 } from "./pcm";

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
