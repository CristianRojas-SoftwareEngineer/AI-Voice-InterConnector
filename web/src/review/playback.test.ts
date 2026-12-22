// Traducción entre el tiempo del vídeo y el del audio original.

import { describe, expect, it } from "vitest";
import { toOriginalSecs, toVideoSecs } from "./playback";

describe("Alineación de la revisión", () => {
  const alignment = { offset_secs: 0.314, drift_ppm: -1167 };

  it("sitúa en el vídeo lo que se marca en el audio", () => {
    expect(toVideoSecs(10, { offset_secs: 0.314, drift_ppm: 0 })).toBeCloseTo(9.686);
    expect(toOriginalSecs(9.686, { offset_secs: 0.314, drift_ppm: 0 })).toBeCloseTo(10);
  });

  it("es reversible con deriva", () => {
    for (const secs of [1, 60, 600]) {
      expect(toOriginalSecs(toVideoSecs(secs, alignment), alignment)).toBeCloseTo(secs);
    }
  });

  it("no pide tiempos anteriores al vídeo", () => {
    expect(toVideoSecs(0.1, alignment)).toBe(0);
  });
});
