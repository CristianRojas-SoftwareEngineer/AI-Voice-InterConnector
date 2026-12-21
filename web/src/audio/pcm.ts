// Utilidades PCM puras para la captura: reducción a mono promediando
// canales, conteo de fotogramas y agrupación en bloques de 20 ms, sin DOM.
// El procesador de AudioWorklet replica esta misma lógica en su propio
// ámbito (`captureWorklet.ts`), porque su código viaja como cadena y no
// puede importar módulos.

/** Promedia los canales a mono. Con un solo canal devuelve una copia. */
export function downmixMono(channels: Float32Array[]): Float32Array {
  if (channels.length === 0) return new Float32Array(0);
  const frames = channels[0].length;
  const out = new Float32Array(frames);
  for (const channel of channels) {
    const n = Math.min(frames, channel.length);
    for (let i = 0; i < n; i++) {
      out[i] += channel[i];
    }
  }
  const gain = 1 / channels.length;
  for (let i = 0; i < frames; i++) {
    out[i] *= gain;
  }
  return out;
}

/** Convierte muestras en coma flotante a PCM16 con redondeo y saturación. */
export function floatToPcm16(samples: Float32Array): Int16Array {
  const out = new Int16Array(samples.length);
  for (let i = 0; i < samples.length; i++) {
    const clamped = Math.max(-1, Math.min(1, samples[i]));
    out[i] = Math.round(clamped * 32767);
  }
  return out;
}

/** Un bloque de audio capturado ya convertido, con su primera muestra. */
export interface AudioBlock {
  firstSample: number;
  pcm: Int16Array;
}

/**
 * Acumula muestras mono contando fotogramas y emite bloques del tamaño
 * fijado (20 ms a la frecuencia negociada). La primera muestra de cada
 * bloque es el conteo de fotogramas mono antes del bloque: el único origen
 * del índice de sesión, sin marcas de reloj de pared.
 */
export class BlockAssembler {
  private buffer: Float32Array[] = [];
  private buffered = 0;
  private total = 0;
  private emitted = 0;

  constructor(private readonly blockSamples: number) {}

  /** Muestras mono recibidas hasta ahora. */
  get totalSamples(): number {
    return this.total;
  }

  push(samples: Float32Array): AudioBlock[] {
    const blocks: AudioBlock[] = [];
    let offset = 0;
    this.total += samples.length;
    while (offset < samples.length) {
      const room = this.blockSamples - this.buffered;
      const take = Math.min(room, samples.length - offset);
      this.buffer.push(samples.slice(offset, offset + take));
      this.buffered += take;
      offset += take;
      if (this.buffered === this.blockSamples) {
        const firstSample = this.emitted;
        const pcm = floatToPcm16(this.drain(this.blockSamples));
        this.emitted += this.blockSamples;
        blocks.push({ firstSample, pcm });
      }
    }
    return blocks;
  }

  /** Emite el resto parcial al detener, o null si no queda nada. */
  flush(): AudioBlock | null {
    if (this.buffered === 0) return null;
    const count = this.buffered;
    const block: AudioBlock = {
      firstSample: this.emitted,
      pcm: floatToPcm16(this.drain(count)),
    };
    this.emitted += count;
    return block;
  }

  private drain(count: number): Float32Array {
    const out = new Float32Array(count);
    let written = 0;
    while (written < count && this.buffer.length > 0) {
      const chunk = this.buffer[0];
      const take = Math.min(chunk.length, count - written);
      out.set(chunk.subarray(0, take), written);
      written += take;
      if (take === chunk.length) {
        this.buffer.shift();
      } else {
        this.buffer[0] = chunk.slice(take);
      }
    }
    this.buffered -= count;
    return out;
  }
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

/** Muestras en un bloque de 20 ms a la frecuencia dada. */
export function blockSamplesFor(sampleRate: number): number {
  return Math.max(1, Math.round(sampleRate * 0.02));
}
