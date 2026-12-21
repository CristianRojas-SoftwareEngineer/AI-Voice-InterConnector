// Reproducción programada de `audio.out` en serie por segmento.
//
// Los bloques llegan siempre a 24 kHz sin frecuencia declarada en la trama;
// se crean como `AudioBuffer` a 24000 para que el contexto los remuestree al
// reproducirlos. El `GainNode` de monitorización se silencia con ganancia 0
// sin detener la generación ni el informe de reproducción. Los segmentos de
// modo original no llegan como `audio.out` y no se monitorizan.

import type { AudioOutFrame } from "../protocol/frames";
import { applyFadeIn } from "./pcm";

export interface ProgrammedBlock {
  when: number;
  firstOfSegment: boolean;
}

const SYNTHESIS_RATE = 24000;

/// Colchón al arrancar en frío (cola vacía o ya vencida): programar el
/// primer bloque unos milisegundos por delante absorbe el jitter de llegada
/// del segundo bloque, que si no deja un microhueco audible al inicio. En
/// una sesión con segundos de atraso, 30 ms no se perciben.
const COLD_START_LEAD_SECS = 0.03;
/// Fundido de entrada de los bloques que arrancan en frío: sin él, el
/// primer valor no nulo tras el silencio suena como un clic.
const COLD_START_FADE_SECS = 0.003;

export class PlaybackQueue {
  private readonly monitorGain: GainNode;
  private nextStartCtx = 0;
  private lastEndCtx = 0;
  private hasAny = false;
  private segmentStarts = new Map<number, number>();

  constructor(private readonly ctx: AudioContext) {
    this.monitorGain = ctx.createGain();
    this.monitorGain.gain.value = 1;
    this.monitorGain.connect(ctx.destination);
  }

  /** Silencia o reactiva la escucha sin tocar el informe de reproducción. */
  setMonitored(on: boolean): void {
    this.monitorGain.gain.value = on ? 1 : 0;
  }

  /** Programa un bloque tras el fin del anterior y ancla el inicio del segmento. */
  enqueue(frame: AudioOutFrame): ProgrammedBlock {
    const buffer = this.ctx.createBuffer(1, frame.pcm.length, SYNTHESIS_RATE);
    const data = buffer.getChannelData(0);
    for (let i = 0; i < frame.pcm.length; i++) {
      data[i] = frame.pcm[i] / 32768;
    }
    // Arranque en frío: la cola está vacía o su fin programado ya pasó. El
    // bloque se programa con un pequeño colchón y con fundido de entrada
    // para que el comienzo no suene como un corte; los bloques encadenados
    // sin hueco conservan la continuidad exacta muestra a muestra.
    const coldStart = this.nextStartCtx <= this.ctx.currentTime;
    if (coldStart) {
      applyFadeIn(data, Math.round(COLD_START_FADE_SECS * SYNTHESIS_RATE));
    }
    const source = this.ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(this.monitorGain);

    const firstOfSegment = !this.segmentStarts.has(frame.segmentId);
    const when = coldStart
      ? this.ctx.currentTime + COLD_START_LEAD_SECS
      : this.nextStartCtx;
    source.start(when);
    if (firstOfSegment) {
      this.segmentStarts.set(frame.segmentId, when);
    }
    this.nextStartCtx = when + frame.pcm.length / SYNTHESIS_RATE;
    this.lastEndCtx = this.nextStartCtx;
    this.hasAny = true;
    return { when, firstOfSegment };
  }

  /** Inicio de contexto programado de un segmento, si ya se ancló. */
  scheduledStartOf(segmentId: number): number | undefined {
    return this.segmentStarts.get(segmentId);
  }

  /** Fin programado del último segmento, o 0 si no hay ninguno. */
  endOfLastSegment(): number {
    return this.hasAny ? this.lastEndCtx : 0;
  }

  /** Cola vacía cuando el tiempo corregido alcanza el último fin, o no hay nada. */
  isDrained(correctedNowCtx: number): boolean {
    return !this.hasAny || correctedNowCtx >= this.lastEndCtx;
  }

  get hasAudio(): boolean {
    return this.hasAny;
  }
}
