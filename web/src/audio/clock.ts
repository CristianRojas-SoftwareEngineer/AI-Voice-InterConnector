// Cálculo y emisión de `output.played`, con titular único del reloj en el
// hilo principal.
//
// El origen es el `currentTime` que el procesador declara en su primer
// mensaje, registrado tal cual en `originCtx`, sin mezclar tiempos de
// recepción del hilo principal. Un temporizador de 16 ms (activo desde el
// primer `audio.out` programado) y una comprobación adicional al programar
// cada bloque miran si el inicio programado del segmento pendiente más
// antiguo ya se alcanzó en el ahora de contexto corregido
// (`ts.contextTime + (performance.now() - ts.performanceTime)/1000 +
// ctx.outputLatency`); al alcanzarlo se emite exactamente un aviso con la
// muestra absoluta `round((inicioProgramado - originCtx) *
// frecuenciaNegociada)`, la misma semántica que el emulador de la puerta
// sintética. Aunque lleguen bloques repetidos solo se emite uno por
// segmento.
//
// El reloj del contexto puede detenerse unos segundos sin aviso, y entonces
// el micrófono pierde audio mientras el tiempo real sigue. Al llegar cada
// bloque se compara el reloj del equipo con el del contexto: un salto entre
// ambos es audio perdido y se suma a toda muestra posterior, para que la
// cuenta de la sesión siga al tiempo real.

export interface OutputTimestamp {
  contextTime?: number;
  performanceTime?: number;
}

export interface ClockContext {
  currentTime: number;
  outputLatency: number;
  sampleRate: number;
  getOutputTimestamp?: () => OutputTimestamp;
}

export interface PlayedRecord {
  segmentId: number;
  scheduledStart: number;
  originCtx: number;
  correctedNow: number;
  latencyApplied: number;
  reportedSample: number;
}

const TIMER_MS = 16;
/// Salto mínimo entre los dos relojes que se trata como audio perdido. La
/// oscilación normal entre bloques es de unos 8 ms y la deriva, mucho menor.
const MIN_GAP_SECS = 0.25;

export class PlayedClock {
  private originCtx: number | null = null;
  private clockOffset: number | null = null;
  private gaps: Array<{ atCtx: number; samples: number }> = [];
  private pending: Array<{ segmentId: number; scheduledStart: number }> = [];
  private emitted = new Set<number>();
  private log: PlayedRecord[] = [];
  private timer: ReturnType<typeof setInterval> | null = null;

  constructor(
    private readonly deps: {
      ctx: ClockContext;
      emit: (segmentId: number, inputSample: number) => void;
      performanceNow?: () => number;
    },
  ) {}

  private nowMs(): number {
    return this.deps.performanceNow?.() ?? performance.now();
  }

  /** Fija el origen del reloj con el `currentTime` declarado por el procesador. */
  setOrigin(currentTime: number): void {
    if (this.originCtx === null) {
      this.originCtx = currentTime;
    }
  }

  /**
   * Comprueba al llegar un bloque capturado si el reloj del contexto se
   * detuvo desde el anterior. Devuelve las muestras perdidas hasta ahora.
   */
  noteCapturedBlock(): number {
    const { currentTime, sampleRate } = this.deps.ctx;
    const offset = this.nowMs() / 1000 - currentTime;
    if (this.clockOffset !== null && offset - this.clockOffset >= MIN_GAP_SECS) {
      const samples = Math.round((offset - this.clockOffset) * sampleRate);
      this.gaps.push({ atCtx: currentTime, samples });
    }
    this.clockOffset = offset;
    return this.lostSamplesAt(currentTime);
  }

  private lostSamplesAt(ctxTime: number): number {
    return this.gaps.reduce((sum, gap) => (gap.atCtx <= ctxTime ? sum + gap.samples : sum), 0);
  }

  /**
   * Lee una marca del contexto y la descarta: la primera tras crear el
   * contexto es un atípico hasta que la salida se establece. El aviso del
   * primer segmento no se suprime: su estado se lleva por segmento.
   */
  discardFirstTimestamp(): void {
    try {
      this.deps.ctx.getOutputTimestamp?.();
    } catch {
      // Sin marcas disponibles se sigue sin descartar nada.
    }
  }

  /** Ahora de contexto corregido con la latencia de salida aplicada. */
  correctedNow(): number {
    const ctx = this.deps.ctx;
    const timestamp = ctx.getOutputTimestamp?.();
    const base =
      timestamp && timestamp.contextTime !== undefined && timestamp.performanceTime !== undefined
        ? timestamp.contextTime + (this.nowMs() - timestamp.performanceTime) / 1000
        : ctx.currentTime;
    return base + (ctx.outputLatency || 0);
  }

  /** Registra el inicio programado de un segmento y comprueba si ya sonó. */
  registerStart(segmentId: number, scheduledStartCtx: number): void {
    if (this.emitted.has(segmentId)) return;
    if (this.pending.some((entry) => entry.segmentId === segmentId)) return;
    this.pending.push({ segmentId, scheduledStart: scheduledStartCtx });
    this.checkNow();
  }

  /** Activa el temporizador de comprobación (16 ms), una sola vez. */
  startTimer(): void {
    if (this.timer !== null) return;
    this.timer = setInterval(() => this.checkNow(), TIMER_MS);
  }

  stopTimer(): void {
    if (this.timer !== null) {
      clearInterval(this.timer);
      this.timer = null;
    }
  }

  /** Registro local de evidencia de las emisiones de `output.played`. */
  playedLog(): PlayedRecord[] {
    return [...this.log];
  }

  /** Emite como mucho un aviso: el del segmento pendiente más antiguo ya alcanzado. */
  checkNow(): void {
    if (this.originCtx === null) return;
    const head = this.pending[0];
    if (!head) return;
    const correctedNow = this.correctedNow();
    if (head.scheduledStart > correctedNow) return;
    this.pending.shift();
    this.emitted.add(head.segmentId);
    const reportedSample =
      Math.round((head.scheduledStart - this.originCtx) * this.deps.ctx.sampleRate) +
      this.lostSamplesAt(head.scheduledStart);
    const record: PlayedRecord = {
      segmentId: head.segmentId,
      scheduledStart: head.scheduledStart,
      originCtx: this.originCtx,
      correctedNow,
      latencyApplied: this.deps.ctx.outputLatency || 0,
      reportedSample,
    };
    this.log.push(record);
    this.publishLog();
    this.deps.emit(head.segmentId, reportedSample);
  }

  private publishLog(): void {
    const global = globalThis as { __aviPlayedLog?: PlayedRecord[] };
    if ("window" in globalThis) {
      global.__aviPlayedLog = [...this.log];
    }
  }
}
