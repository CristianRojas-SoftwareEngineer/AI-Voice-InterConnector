// Reproducción programada de `audio.out` en serie por segmento.
//
// Los bloques llegan siempre a 24 kHz sin frecuencia declarada en la trama y
// se convierten aquí a la del contexto. Si lo hiciera el navegador, uniría las
// muestras con rectas: la voz pierde agudos y gana otros que no tenía, como
// una estática. Cada bloque convertido empieza un poco antes y termina un poco
// después que el original, y se suma con sus vecinos. El `GainNode` de
// monitorización se silencia con ganancia 0 sin detener la generación ni el
// informe de reproducción. Los segmentos de modo original no llegan como
// `audio.out` y no se monitorizan.
//
// El inicio espera audio disponible o el final de la frase. Una espera
// fija puede vencer cuando todavía quedan muy pocas muestras para sonar.

import type { AudioOutFrame } from "../protocol/frames";
import { applyFadeIn, resampleAt, resampleOverhang } from "./pcm";

const SYNTHESIS_RATE = 24000;

const START_BUFFER_SECS = 0.4;
const START_LEAD_SECS = 0.03;
/// Fundido de entrada de los bloques que arrancan en frío: sin él, el
/// primer valor no nulo tras el silencio suena como un clic.
const COLD_START_FADE_SECS = 0.003;

export class PlaybackQueue {
  private readonly monitorGain: GainNode;
  /** Fin programado de lo ya puesto en cola; 0 si no hay nada. */
  private nextStartCtx = 0;
  private startedSegments = new Set<number>();

  private pending: AudioOutFrame[] = [];
  private pendingSamples = 0;

  constructor(
    private readonly ctx: AudioContext,
    private readonly onStart: (id: number, when: number) => void,
  ) {
    this.monitorGain = ctx.createGain();
    this.monitorGain.gain.value = 1;
    this.monitorGain.connect(ctx.destination);
  }

  /** Silencia o reactiva la escucha sin tocar el informe de reproducción. */
  setMonitored(on: boolean): void {
    this.monitorGain.gain.value = on ? 1 : 0;
  }

  enqueue(frame: AudioOutFrame): void {
    if (this.startedSegments.has(frame.segmentId)) {
      this.program(frame);
      return;
    }
    this.pending.push(frame);
    this.pendingSamples += frame.pcm.length;
    // Lo que aún suena del segmento anterior también cubre tiempo de espera.
    const remaining = Math.max(0, this.nextStartCtx - this.ctx.currentTime);
    if (remaining + this.pendingSamples / SYNTHESIS_RATE >= START_BUFFER_SECS) {
      this.finishSegment(frame.segmentId);
    }
  }

  /** Libera también la cola corta cuando el servidor termina de emitir. */
  finishSegment(id: number): void {
    if (this.pending[0]?.segmentId !== id) return;
    for (const frame of this.pending) this.program(frame);
    this.pending = [];
    this.pendingSamples = 0;
  }

  private program(frame: AudioOutFrame): void {
    const rate = this.ctx.sampleRate;
    const pcm = Float32Array.from(frame.pcm, (sample) => sample / 32768);
    const firstOfSegment = !this.startedSegments.has(frame.segmentId);
    const now = this.ctx.currentTime;
    const coldStart = this.nextStartCtx <= now;
    if (coldStart && firstOfSegment) {
      applyFadeIn(pcm, Math.round(COLD_START_FADE_SECS * SYNTHESIS_RATE));
    }
    const when = coldStart && firstOfSegment
      ? now + START_LEAD_SECS
      : Math.max(now + resampleOverhang(SYNTHESIS_RATE, rate), this.nextStartCtx);
    const { first, samples } = resampleAt(pcm, SYNTHESIS_RATE, rate, when * rate);
    const buffer = this.ctx.createBuffer(1, samples.length, rate);
    buffer.getChannelData(0).set(samples);
    const source = this.ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(this.monitorGain);
    source.start(first / rate);
    if (firstOfSegment) {
      this.startedSegments.add(frame.segmentId);
      this.onStart(frame.segmentId, when);
    }
    this.nextStartCtx = when + frame.pcm.length / SYNTHESIS_RATE;
  }

  /** Cola vacía cuando el tiempo corregido alcanza el último fin, o no hay nada. */
  isDrained(correctedNowCtx: number): boolean {
    return this.pending.length === 0 && correctedNowCtx >= this.nextStartCtx;
  }
}
