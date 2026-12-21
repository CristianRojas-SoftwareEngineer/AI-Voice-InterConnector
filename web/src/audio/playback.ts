// Reproducción programada de `audio.out` en serie por segmento.
//
// Los bloques llegan siempre a 24 kHz sin frecuencia declarada en la trama;
// se crean como `AudioBuffer` a 24000 para que el contexto los remuestree al
// reproducirlos. El `GainNode` de monitorización se silencia con ganancia 0
// sin detener la generación ni el informe de reproducción. Los segmentos de
// modo original no llegan como `audio.out` y no se monitorizan.
//
// El inicio espera audio disponible o el final de la frase. Una espera
// fija puede vencer cuando todavía quedan muy pocas muestras para sonar.

import type { AudioOutFrame } from "../protocol/frames";
import { applyFadeIn } from "./pcm";

const SYNTHESIS_RATE = 24000;

const START_BUFFER_SECS = 0.4;
const START_LEAD_SECS = 0.03;
/// Fundido de entrada de los bloques que arrancan en frío: sin él, el
/// primer valor no nulo tras el silencio suena como un clic.
const COLD_START_FADE_SECS = 0.003;

export class PlaybackQueue {
  private readonly monitorGain: GainNode;
  private nextStartCtx = 0;
  private lastEndCtx = 0;
  private hasAny = false;
  private segmentStarts = new Map<number, number>();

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
    if (this.segmentStarts.has(frame.segmentId)) {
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
    const buffer = this.ctx.createBuffer(1, frame.pcm.length, SYNTHESIS_RATE);
    const data = buffer.getChannelData(0);
    for (let i = 0; i < frame.pcm.length; i++) {
      data[i] = frame.pcm[i] / 32768;
    }
    const firstOfSegment = !this.segmentStarts.has(frame.segmentId);
    const now = this.ctx.currentTime;
    const coldStart = this.nextStartCtx <= now;
    if (coldStart && firstOfSegment) {
      applyFadeIn(data, Math.round(COLD_START_FADE_SECS * SYNTHESIS_RATE));
    }
    const source = this.ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(this.monitorGain);

    const when = coldStart && firstOfSegment
      ? now + START_LEAD_SECS
      : Math.max(now, this.nextStartCtx);
    source.start(when);
    if (firstOfSegment) {
      this.segmentStarts.set(frame.segmentId, when);
      this.onStart(frame.segmentId, when);
    }
    this.nextStartCtx = when + frame.pcm.length / SYNTHESIS_RATE;
    this.lastEndCtx = this.nextStartCtx;
    this.hasAny = true;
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
    return this.pending.length === 0 && (!this.hasAny || correctedNowCtx >= this.lastEndCtx);
  }

  get hasAudio(): boolean {
    return this.hasAny || this.pending.length > 0;
  }
}
