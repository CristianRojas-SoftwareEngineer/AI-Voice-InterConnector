// Utilidades PCM puras, sin DOM.

/** Convierte muestras en coma flotante a PCM16 con redondeo y saturación. */
export function floatToPcm16(samples: Float32Array): Int16Array {
  const out = new Int16Array(samples.length);
  for (let i = 0; i < samples.length; i++) {
    const clamped = Math.max(-1, Math.min(1, samples[i]));
    out[i] = Math.round(clamped * 32767);
  }
  return out;
}

/** Codifica muestras en coma flotante a WAV PCM16 mono. */
export function encodeWavPcm16Mono(samples: Float32Array, sampleRate: number): ArrayBuffer {
  const buffer = new ArrayBuffer(44 + samples.length * 2);
  const view = new DataView(buffer);
  const writeText = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
  };
  writeText(0, "RIFF");
  view.setUint32(4, 36 + samples.length * 2, true);
  writeText(8, "WAVE");
  writeText(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeText(36, "data");
  view.setUint32(40, samples.length * 2, true);
  floatToPcm16(samples).forEach((sample, i) => view.setInt16(44 + i * 2, sample, true));
  return buffer;
}

/**
 * Fundido de entrada lineal sobre las primeras muestras: sin él, un bloque
 * que arranca tras silencio con el primer valor no nulo produce un clic
 * audible. Muta in situ; con `fadeSamples` mayor que la longitud solo
 * alcanza a atenuar lo que hay.
 */
export function applyFadeIn(samples: Float32Array, fadeSamples: number): void {
  const count = Math.min(fadeSamples, samples.length);
  for (let i = 0; i < count; i++) {
    samples[i] *= i / fadeSamples;
  }
}
