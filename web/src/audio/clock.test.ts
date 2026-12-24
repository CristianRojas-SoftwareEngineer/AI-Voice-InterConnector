// Casos del cálculo del reloj con marcas sintéticas: fórmula absoluta,
// corrección de latencia y descarte de la primera marca.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { PlayedClock, type ClockContext, type PlayedRecord } from "./clock";

interface FakeContextState {
  contextTime: number;
  performanceTime: number;
  outputLatency: number;
  sampleRate: number;
  markCalls: number;
}

function fakeContext(overrides: Partial<FakeContextState> = {}) {
  const state: FakeContextState = {
    contextTime: 12,
    performanceTime: 1000,
    outputLatency: 0.042,
    sampleRate: 48000,
    markCalls: 0,
    ...overrides,
  };
  let now = 1000;
  const ctx: ClockContext = {
    currentTime: state.contextTime,
    outputLatency: state.outputLatency,
    sampleRate: state.sampleRate,
    getOutputTimestamp: () => {
      state.markCalls += 1;
      return { contextTime: state.contextTime, performanceTime: state.performanceTime };
    },
  };
  return {
    state,
    ctx,
    performanceNow: () => now,
    setNow(value: number) {
      now = value;
    },
  };
}

describe("PlayedClock", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("emite la muestra absoluta desde el origen del procesador con la corrección de latencia", () => {
    const { ctx, performanceNow } = fakeContext();
    const emitted: Array<[number, number]> = [];
    const clock = new PlayedClock({
      ctx,
      emit: (id, sample) => emitted.push([id, sample]),
      performanceNow,
    });
    clock.discardFirstTimestamp();
    clock.setOrigin(2.0);
    // Inicio programado 10.5 s; ahora corregido = 12 + 0 + 0.042 = 12.042 ≥ 10.5.
    clock.registerStart(7, 10.5);
    expect(emitted).toEqual([[7, Math.round((10.5 - 2.0) * 48000)]]);
    const [record] = (globalThis as unknown as { __aviPlayedLog: PlayedRecord[] }).__aviPlayedLog;
    expect(record.latencyApplied).toBeCloseTo(0.042);
    expect(record.reportedSample).toBe(408000);
    expect(record.correctedNow).toBeCloseTo(12.042);
  });

  it("no emite antes del inicio programado y emite una sola vez por segmento", () => {
    const fake = fakeContext({ contextTime: 5, performanceTime: 1000 });
    const emitted: Array<[number, number]> = [];
    const clock = new PlayedClock({
      ctx: fake.ctx,
      emit: (id, sample) => emitted.push([id, sample]),
      performanceNow: fake.performanceNow,
    });
    clock.setOrigin(0);
    clock.registerStart(1, 20); // ahora corregido 5.042 < 20: aún no
    expect(emitted).toHaveLength(0);
    fake.state.contextTime = 21;
    clock.checkNow();
    clock.checkNow();
    clock.registerStart(1, 20); // repetido tras emitir: se ignora
    expect(emitted).toHaveLength(1);
    expect(emitted[0][0]).toBe(1);
  });

  it("el temporizador de 16 ms drena los pendientes ya alcanzados", () => {
    const fake = fakeContext({ contextTime: 30, performanceTime: 0 });
    const emitted: number[] = [];
    const clock = new PlayedClock({
      ctx: fake.ctx,
      emit: (id) => emitted.push(id),
      performanceNow: () => 0,
    });
    clock.setOrigin(0);
    clock.registerStart(1, 40); // aún no alcanzado (30.042 < 40)
    clock.startTimer();
    fake.state.contextTime = 41;
    vi.advanceTimersByTime(16);
    expect(emitted).toEqual([1]);
    clock.stopTimer();
  });

  it("sin origen declarado no emite aunque el inicio ya se alcanzara", () => {
    const fake = fakeContext();
    const emitted: number[] = [];
    const clock = new PlayedClock({
      ctx: fake.ctx,
      emit: (id) => emitted.push(id),
      performanceNow: fake.performanceNow,
    });
    clock.registerStart(3, 1);
    expect(emitted).toHaveLength(0);
    clock.setOrigin(0);
    clock.checkNow();
    expect(emitted).toEqual([3]);
  });

  it("descarta la primera marca sin emitir nada por sí solo", () => {
    const fake = fakeContext();
    const emitted: number[] = [];
    const clock = new PlayedClock({
      ctx: fake.ctx,
      emit: (id) => emitted.push(id),
      performanceNow: fake.performanceNow,
    });
    clock.discardFirstTimestamp();
    expect(fake.state.markCalls).toBe(1);
    expect(emitted).toHaveLength(0);
  });

  it("suma el audio perdido por una pausa del contexto a las muestras posteriores", () => {
    const fake = fakeContext({ contextTime: 30, performanceTime: 0, outputLatency: 0 });
    const emitted: Array<[number, number]> = [];
    let now = 0;
    const clock = new PlayedClock({
      ctx: fake.ctx,
      emit: (id, sample) => emitted.push([id, sample]),
      performanceNow: () => now,
    });
    const block = (ctxSecs: number, wallSecs: number) => {
      fake.ctx.currentTime = ctxSecs;
      now = wallSecs * 1000;
      return clock.noteCapturedBlock();
    };
    clock.setOrigin(0);
    expect(block(10, 100)).toBe(0);
    // Oscilación normal y página bloqueada 2 s: ambos relojes avanzan igual.
    expect(block(10.02, 100.03)).toBe(0);
    expect(block(12.02, 102.03)).toBe(0);
    // El contexto se detiene 4 s.
    expect(block(12.04, 106.05)).toBe(4 * 48000);
    expect(block(12.06, 106.07)).toBe(4 * 48000);
    // Lo que empezó a sonar antes de la pausa no se desplaza; lo posterior, sí.
    clock.registerStart(1, 11);
    clock.registerStart(2, 13);
    expect(emitted).toEqual([
      [1, 11 * 48000],
      [2, (13 + 4) * 48000],
    ]);
  });

  it("no confunde la deriva lenta entre relojes con una pausa", () => {
    const { ctx } = fakeContext();
    let now = 0;
    const clock = new PlayedClock({ ctx, emit: () => {}, performanceNow: () => now });
    for (let secs = 0; secs <= 3600; secs += 1) {
      ctx.currentTime = secs;
      now = secs * 1.0012 * 1000;
      expect(clock.noteCapturedBlock()).toBe(0);
    }
  });
});
