// Textos legibles de tiempos, fechas y selecciones.

import { describe, expect, it } from "vitest";
import { formatClock, formatDate, formatRange, formatRemaining, selectionLabel } from "./format";

describe("Textos de la interfaz", () => {
  it("muestra los segundos como minutos y segundos", () => {
    expect(formatClock(0)).toBe("0:00");
    expect(formatClock(65.9)).toBe("1:05");
    expect(formatClock(-1)).toBe("0:00");
  });

  it("convierte un intervalo de muestras en tiempos", () => {
    expect(formatRange(0, 48000 * 61.5, 48000)).toBe("0:00,0 a 1:01,5");
    // El redondeo a décimas pasa al segundo siguiente sin mostrar «,10».
    expect(formatRange(0, 48000 * 59.96, 48000)).toBe("0:00,0 a 1:00,0");
  });

  it("redondea el tiempo restante", () => {
    expect(formatRemaining(3)).toBe("unos segundos");
    expect(formatRemaining(41)).toBe("unos 50 s");
    expect(formatRemaining(51)).toBe("cerca de 1 min");
    expect(formatRemaining(200)).toBe("unos 3 min");
  });

  it("nombra cada tipo de selección", () => {
    expect(selectionLabel("session", 48000)).toBe("Sesión completa");
    expect(selectionLabel("take-2", 48000)).toBe("Toma 2");
    expect(selectionLabel("fragment-48000-96000", 48000)).toBe("Fragmento 0:01,0 a 0:02,0");
    expect(selectionLabel("otra", 48000)).toBe("otra");
  });

  it("conserva una fecha ilegible", () => {
    expect(formatDate("sin fecha")).toBe("sin fecha");
    expect(formatDate("2026-12-22T12:00:00Z")).toContain("2026");
  });
});
