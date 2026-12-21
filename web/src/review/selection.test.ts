// Modelo de selección: tomas incluidas, fragmentos libres separados de las
// tomas y mezcla de versiones por elemento.

import { describe, expect, it } from "vitest";
import type { SessionDetail } from "../protocol/api";
import {
  addFragment,
  buildElements,
  selectedElements,
  toggleVariant,
} from "./selection";

const DETAIL: SessionDetail = {
  id: "sesion-1",
  status: "finalized",
  voice: "default",
  input_language: "es",
  sample_rate: 48_000,
  video_mime: "video/webm",
  created_at: "2026-01-01T00:00:00Z",
  keep: false,
  final_sample: 480_000,
  segments: [],
  takes: [
    { index: 1, start_sample: 48_000, end_sample: 96_000 },
    { index: 2, start_sample: 144_000, end_sample: 192_000 },
  ],
  versions: [],
};

describe("buildElements", () => {
  it("incluye la sesión completa y cada toma sin variantes", () => {
    const elements = buildElements(DETAIL);
    expect(elements.map((e) => e.id)).toEqual(["session", "take-1", "take-2"]);
    expect(elements[0].endSample).toBe(480_000);
    expect(elements.every((e) => e.variants.length === 0)).toBe(true);
  });
});

describe("addFragment", () => {
  it("añade un fragmento libre sin tocar las tomas", () => {
    const withFragment = addFragment(buildElements(DETAIL), 10_000, 20_000);
    expect(withFragment.map((e) => e.id)).toEqual([
      "session",
      "take-1",
      "take-2",
      "fragment-10000-20000",
    ]);
    expect(withFragment.find((e) => e.id === "take-1")?.startSample).toBe(48_000);
  });

  it("rechaza un fragmento vacío o invertido", () => {
    expect(() => addFragment(buildElements(DETAIL), 20_000, 20_000)).toThrow(RangeError);
    expect(() => addFragment(buildElements(DETAIL), 30_000, 20_000)).toThrow(RangeError);
  });
});

describe("toggleVariant", () => {
  it("mezcla versiones por elemento sin afectar a los demás", () => {
    let elements = buildElements(DETAIL);
    elements = toggleVariant(elements, "take-1", "es");
    elements = toggleVariant(elements, "take-1", "original");
    elements = toggleVariant(elements, "session", "en");
    expect(elements.find((e) => e.id === "take-1")?.variants).toEqual(["es", "original"]);
    expect(elements.find((e) => e.id === "session")?.variants).toEqual(["en"]);
    expect(elements.find((e) => e.id === "take-2")?.variants).toEqual([]);

    elements = toggleVariant(elements, "take-1", "es");
    expect(elements.find((e) => e.id === "take-1")?.variants).toEqual(["original"]);
  });

  it("selectedElements conserva el orden y omite los vacíos", () => {
    let elements = buildElements(DETAIL);
    elements = toggleVariant(elements, "take-2", "live");
    elements = toggleVariant(elements, "session", "es");
    expect(selectedElements(elements).map((e) => e.id)).toEqual(["session", "take-2"]);
  });
});
