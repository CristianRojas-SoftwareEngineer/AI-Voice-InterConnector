// Textos legibles para tiempos, fechas y nombres que el daemon entrega como
// muestras, marcas ISO e identificadores, y para los errores.

import type { OutputMode } from "../protocol/messages";

export const LANGUAGE_LABELS: Record<string, string> = { es: "Español", en: "Inglés" };

export const MODE_LABELS: Record<OutputMode, string> = {
  original: "Original",
  es: "Español",
  en: "Inglés",
};

/** Mensaje de un error; `fallback` si lo lanzado no es un `Error`. */
export function errorText(error: unknown, fallback = "La operación no pudo completarse."): string {
  return error instanceof Error ? error.message : fallback;
}

/** Segundos como `m:ss`. */
export function formatClock(totalSeconds: number): string {
  const seconds = Math.max(0, Math.floor(totalSeconds));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

/** Tiempo restante aproximado, sin precisión que no se tiene. */
export function formatRemaining(seconds: number): string {
  if (seconds < 10) return "unos segundos";
  if (seconds <= 50) return `unos ${Math.ceil(seconds / 10) * 10} s`;
  const minutes = Math.max(1, Math.round(seconds / 60));
  return minutes === 1 ? "cerca de 1 min" : `unos ${minutes} min`;
}

/** Intervalo de muestras como tiempos `m:ss,d`. */
export function formatRange(startSample: number, endSample: number, sampleRate: number): string {
  const point = (sample: number) => {
    const tenths = Math.round((sample / sampleRate) * 10);
    return `${formatClock(tenths / 10)},${tenths % 10}`;
  };
  return `${point(startSample)} a ${point(endSample)}`;
}

/** Fecha y hora locales; una marca ilegible se muestra tal como llegó. */
export function formatDate(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  return new Intl.DateTimeFormat("es", { dateStyle: "medium", timeStyle: "short" }).format(date);
}

/** Nombre de una selección a partir de su identificador. */
export function selectionLabel(selection: string, sampleRate: number): string {
  if (selection === "session") return "Sesión completa";
  const take = /^take-(\d+)$/.exec(selection);
  if (take) return `Toma ${take[1]}`;
  const fragment = /^fragment-(\d+)-(\d+)$/.exec(selection);
  if (fragment) {
    return `Fragmento ${formatRange(Number(fragment[1]), Number(fragment[2]), sampleRate)}`;
  }
  return selection;
}
