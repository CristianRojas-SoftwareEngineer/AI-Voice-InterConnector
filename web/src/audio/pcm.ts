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

/// Muestras vecinas que pesan a cada lado al cambiar de frecuencia.
const FILTER_REACH = 48;
/// Corte del filtro respecto a la mitad de la frecuencia menor: conserva los
/// agudos hasta 11 kHz de una voz a 24 kHz y anula lo que pasa de 12.
const FILTER_CUTOFF = 0.96;

/** Peso de una muestra a `distance` muestras: un seno cardinal con ventana de Blackman. */
function filterWeight(distance: number): number {
  const phase = (Math.PI * distance) / FILTER_REACH;
  const blackman = 0.42 + 0.5 * Math.cos(phase) + 0.08 * Math.cos(2 * phase);
  const angle = Math.PI * FILTER_CUTOFF * distance;
  return FILTER_CUTOFF * blackman * (angle === 0 ? 1 : Math.sin(angle) / angle);
}

const greatestCommonDivisor = (a: number, b: number): number =>
  b === 0 ? a : greatestCommonDivisor(b, a % b);

/** Segundos que la conversión sobresale a cada lado del trozo convertido. */
export function resampleOverhang(fromRate: number, toRate: number): number {
  return FILTER_REACH / Math.min(fromRate, toRate);
}

/**
 * Cambia la frecuencia de un trozo que empieza en `start`, una posición de la
 * salida que puede caer entre dos muestras. El resultado empieza en la muestra
 * entera `first` y sobresale por los dos lados: al sumar los de varios trozos
 * seguidos donde se solapan queda lo mismo que al convertirlos juntos.
 */
export function resampleAt(
  samples: Float32Array,
  fromRate: number,
  toRate: number,
  start: number,
): { first: number; samples: Float32Array<ArrayBuffer> } {
  const ratio = toRate / fromRate;
  // Al bajar de frecuencia, el filtro se ensancha para cortar antes.
  const scale = Math.min(1, ratio);
  const reach = FILTER_REACH / scale;
  const first = Math.ceil(start - reach * ratio);
  const last = Math.floor(start + (samples.length - 1 + reach) * ratio);
  const out = new Float32Array(last - first + 1);
  // Cada `cycle` muestras de salida se avanzan `advance` de entrada y los pesos
  // se repiten: 2 y 1 al pasar de 24 a 48 kHz.
  const divisor = greatestCommonDivisor(fromRate, toRate);
  const cycle = toRate / divisor;
  const advance = fromRate / divisor;
  for (let phase = 0; phase < Math.min(cycle, out.length); phase++) {
    const center = (first + phase - start) / ratio;
    const from = Math.ceil(center - reach);
    const weights = Float64Array.from(
      { length: Math.floor(center + reach) - from + 1 },
      (_, k) => scale * filterWeight((from + k - center) * scale),
    );
    for (let i = phase, base = from; i < out.length; i += cycle, base += advance) {
      const end = Math.min(weights.length, samples.length - base);
      let sum = 0;
      for (let k = Math.max(0, -base); k < end; k++) sum += samples[base + k] * weights[k];
      out[i] = sum;
    }
  }
  return { first, samples: out };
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
