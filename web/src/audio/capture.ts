// Apertura de dispositivos, arranque y parada de la sesión en vivo, con una
// sola máquina de estados y titular único de la parada.
//
// Arranque en orden estricto: `getUserMedia`, contexto y procesador,
// WebSocket de sesión con `session.start`, espera de `session.ready`,
// conexión del grafo de micrófono al procesador, envío de bloques y
// arranque del grabador de vídeo y de su canal. Son errores fatales antes
// de `session.ready` los del catálogo de la tarea 2; después, todo mensaje
// `error` es un aviso visible salvo `daemon_error`, que ejecuta la parada.
//
// La parada va en dos fases: se deja de enviar micrófono tras vaciar el
// bloque parcial y se espera a que la reproducción local de lo ya recibido
// se vacíe con la cola en cero según el último `backlog` —o 5 s de silencio
// de servidor si nunca llegó audio ni `backlog`— y solo entonces se envía
// `session.stop`, porque el servidor deja de leer el socket al recibirlo.
// Tras el `stop` se sigue reproduciendo lo vaciado hasta `session.ended` y
// la cámara para 1 s después del más tardío entre `ended` y el vaciado
// local final, con el tope duro de 30 s desde el cierre del micrófono
// mandando sobre todo. Si al detener la cámara el canal de vídeo venció su
// tope de 10 s sin confirmaciones, la parada devuelve el aviso fijado.

import { SessionClient, type SocketFactory } from "../protocol/sessionClient";
import { VideoUploader } from "../protocol/videoUploader";
import { encodeAudioIn } from "../protocol/frames";
import type { ApiConfig } from "../protocol/api";
import type {
  IncidentMessage,
  InputLanguage,
  OutputMode,
  OutputStatus,
  ServerMessage,
} from "../protocol/messages";
import { WORKLET_SOURCE } from "./captureWorklet";
import { PlayedClock } from "./clock";
import { deviceProblem, type DeviceProblem } from "./devices";
import { PlaybackQueue } from "./playback";
import { VideoRecorder } from "./videoRecorder";

export type CapturePhase =
  | "iniciando"
  | "capturando"
  | "vaciando"
  | "esperandoCamara"
  | "fin"
  | "error";

export interface CaptureParams {
  voice: string;
  inputLanguage: InputLanguage;
  mode: OutputMode;
}

export interface CaptureSnapshot {
  phase: CapturePhase;
  phaseText: string;
  errorMessage: string | null;
  /** Motivo si el fallo fue al abrir la cámara y el micrófono. */
  deviceProblem: DeviceProblem | null;
  appliedMode: OutputMode;
  soundingMode: OutputMode | null;
  closedCount: number;
  backlogPending: number;
  backlogOldestWaitMs: number;
  backlogAtPerf: number;
  incidents: IncidentMessage[];
  endedBySegment: Readonly<Record<number, OutputStatus>>;
  takeOpen: boolean;
  draining: boolean;
  monitorOn: boolean;
  serverError: string | null;
  videoWarning: string | null;
}

export interface CaptureFinishedInfo {
  sessionId: string | null;
  videoWarning: string | null;
}

export interface CaptureCallbacks {
  onSnapshot: (snapshot: CaptureSnapshot) => void;
  onFinished?: (info: CaptureFinishedInfo) => void;
  onPreviewStream?: (stream: MediaStream) => void;
}

export const VIDEO_WARNING_TEXT =
  "El último trozo del vídeo no se confirmó: puede que falte el final de la grabación";

const STOP_HARD_CAP_MS = 30_000;
const SILENCE_FALLBACK_MS = 5_000;
const POLL_MS = 200;
const READY_TIMEOUT_MS = 10_000;

interface StopState {
  micClosedAtPerf: number;
  sentStop: boolean;
  endedAtPerf: number;
  drainedAtPerf: number;
  cameraStopped: boolean;
}

export class CaptureController {
  private readonly config: ApiConfig;
  private readonly callbacks: CaptureCallbacks;
  private readonly socketFactory?: SocketFactory;

  private params: CaptureParams | null = null;
  private phase: CapturePhase = "iniciando";
  private stream: MediaStream | null = null;
  private ctx: AudioContext | null = null;
  private micSource: MediaStreamAudioSourceNode | null = null;
  private sinkGain: GainNode | null = null;
  private workletNode: AudioWorkletNode | null = null;
  private sessionClient: SessionClient | null = null;
  private uploader: VideoUploader | null = null;
  private recorder: VideoRecorder | null = null;
  private playback: PlaybackQueue | null = null;
  private clock: PlayedClock | null = null;

  /** Pico del último bloque capturado, de 0 a 1, para el medidor. */
  inputLevel = 0;

  private audioSeq = 0;
  private queuedBlocks: Uint8Array[] = [];
  private recorderStarted = false;
  private readySeen = false;
  private readySessionId: string | null = null;
  private sessionEndedReceived = false;
  private algunaVezAudio = false;
  private algunaVezBacklog = false;

  private appliedMode: OutputMode = "original";
  private soundingMode: OutputMode | null = null;
  private closedCount = 0;
  private backlogPending = 0;
  private backlogOldestWaitMs = 0;
  private backlogAtPerf = 0;
  private incidents: IncidentMessage[] = [];
  private endedBySegment: Record<number, OutputStatus> = {};
  private takeOpen = false;
  private draining = false;
  private monitorOn = true;
  private serverError: string | null = null;
  private videoWarning: string | null = null;
  private errorMessage: string | null = null;
  private deviceProblem: DeviceProblem | null = null;

  private stopState: StopState | null = null;
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private stopPromise: Promise<void> | null = null;

  constructor(
    config: ApiConfig,
    callbacks: CaptureCallbacks,
    deps: { socketFactory?: SocketFactory } = {},
  ) {
    this.config = config;
    this.callbacks = callbacks;
    this.socketFactory = deps.socketFactory;
  }

  get snapshot(): CaptureSnapshot {
    return {
      phase: this.phase,
      phaseText:
        this.phase === "vaciando"
          ? "Vaciando la salida pendiente…"
          : this.phase === "esperandoCamara"
            ? "Esperando el último segundo de cámara…"
            : "",
      errorMessage: this.errorMessage,
      deviceProblem: this.deviceProblem,
      appliedMode: this.appliedMode,
      soundingMode: this.soundingMode,
      closedCount: this.closedCount,
      backlogPending: this.backlogPending,
      backlogOldestWaitMs: this.backlogOldestWaitMs,
      backlogAtPerf: this.backlogAtPerf,
      incidents: [...this.incidents],
      endedBySegment: { ...this.endedBySegment },
      takeOpen: this.takeOpen,
      draining: this.draining,
      monitorOn: this.monitorOn,
      serverError: this.serverError,
      videoWarning: this.videoWarning,
    };
  }

  async start(params: CaptureParams): Promise<void> {
    this.params = params;
    this.appliedMode = params.mode;
    await this.boot();
  }

  /** Repite la secuencia completa de arranque con los parámetros elegidos. */
  async retry(): Promise<void> {
    if (!this.params) return;
    this.cleanupDevices();
    this.resetCounters();
    await this.boot();
  }

  requestMode(mode: OutputMode): void {
    if (this.draining || this.phase !== "capturando") return;
    this.sessionClient?.requestMode(mode);
  }

  markTake(): void {
    if (this.draining || this.phase !== "capturando") return;
    const action = this.takeOpen ? "end" : "start";
    this.sessionClient?.markTake(action);
    this.takeOpen = !this.takeOpen;
    this.emit();
  }

  toggleMonitor(): boolean {
    this.monitorOn = !this.monitorOn;
    this.playback?.setMonitored(this.monitorOn);
    this.emit();
    return this.monitorOn;
  }

  /**
   * Parada en dos fases. Resuelve cuando la cámara se detuvo y se entró en
   * revisión, también si el tope de 30 s venció antes de `session.ended`.
   */
  stop(): Promise<void> {
    if (!this.stopState) {
      if (this.phase !== "capturando") return Promise.resolve();
      this.workletNode?.port.postMessage({ type: "flush" });
      const now = performance.now();
      this.stopState = {
        micClosedAtPerf: now,
        sentStop: false,
        endedAtPerf: 0,
        drainedAtPerf: 0,
        cameraStopped: false,
      };
      this.phase = "vaciando";
      this.emit();
      this.pollTimer = setInterval(() => this.pollStop(), POLL_MS);
    }
    this.stopPromise ??= this.awaitStopEnd();
    return this.stopPromise;
  }

  dispose(): void {
    this.stopPoll();
    this.cleanupDevices();
  }

  // --- Arranque ---

  private async boot(): Promise<void> {
    const params = this.params;
    if (!params) return;
    this.phase = "iniciando";
    this.errorMessage = null;
    this.deviceProblem = null;
    this.serverError = null;
    this.emit();

    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({
        video: {
          width: { ideal: 1280 },
          height: { ideal: 720 },
          frameRate: { ideal: 30 },
        },
        audio: {
          echoCancellation: false,
          noiseSuppression: false,
          autoGainControl: false,
        },
      });
    } catch (error) {
      this.deviceProblem = await deviceProblem(error);
      this.fatal("No se pudieron abrir la cámara y el micrófono.");
      return;
    }
    this.stream = stream;
    this.callbacks.onPreviewStream?.(stream);

    const declaredRate = stream.getAudioTracks()[0]?.getSettings().sampleRate;
    let ctx: AudioContext;
    try {
      ctx = declaredRate
        ? new AudioContext({ sampleRate: declaredRate })
        : new AudioContext();
    } catch {
      try {
        ctx = new AudioContext();
      } catch {
        this.fatal("No se pudo crear el contexto de audio en este navegador.");
        return;
      }
    }
    this.ctx = ctx;
    try {
      await ctx.resume();
    } catch {
      // Se comprueba el estado justo debajo.
    }
    if (ctx.state !== "running") {
      this.fatal(
        "El contexto de audio no pudo arrancar; revisa los permisos de sonido y vuelve a intentarlo.",
      );
      return;
    }

    this.playback = new PlaybackQueue(ctx, (id, when) => this.clock?.registerStart(id, when));
    this.playback.setMonitored(this.monitorOn);
    this.clock = new PlayedClock({
      ctx,
      emit: (segmentId, sample) => this.sessionClient?.reportPlayed(segmentId, sample),
    });
    this.clock.discardFirstTimestamp();

    try {
      const blob = new Blob([WORKLET_SOURCE], { type: "application/javascript" });
      await ctx.audioWorklet.addModule(URL.createObjectURL(blob));
    } catch {
      this.fatal("No se pudo cargar el procesador de captura de audio.");
      return;
    }
    const node = new AudioWorkletNode(ctx, "avi-capture");
    this.workletNode = node;
    node.port.onmessage = (event) => this.handleWorkletMessage(event.data);

    const client = new SessionClient(
      this.config,
      {
        onServerMessage: (message) => this.handleServerMessage(message),
        onAudioOut: (frame) => this.handleAudioOut(frame),
        onFirstAudio: () => this.clock?.startTimer(),
        onClientError: (message) => {
          this.serverError = message;
          this.emit();
        },
        onDiscontinuity: (segmentId, expected, got) => {
          this.serverError = `Hueco en el audio del segmento ${segmentId}: se esperaba el bloque ${expected} y llegó el ${got}.`;
          this.emit();
        },
        onClose: () => this.handleSocketClose(),
      },
      { socketFactory: this.socketFactory, readyTimeoutMs: READY_TIMEOUT_MS },
    );
    this.sessionClient = client;

    let readySessionId: string;
    try {
      const ready = await client.start({
        inputLanguage: params.inputLanguage,
        voice: params.voice,
        mode: params.mode,
        sampleRate: ctx.sampleRate,
      });
      readySessionId = ready.session_id;
      this.readySessionId = readySessionId;
    } catch {
      if ((this.phase as CapturePhase) !== "error") {
        this.fatal(
          "No se pudo iniciar la sesión con el servidor local (motores ocupados, modelo ausente o voz no encontrada); inténtalo de nuevo.",
        );
      }
      return;
    }
    this.readySeen = true;

    try {
      const mic = ctx.createMediaStreamSource(stream);
      const sink = ctx.createGain();
      sink.gain.value = 0;
      mic.connect(node);
      node.connect(sink);
      sink.connect(ctx.destination);
      this.micSource = mic;
      this.sinkGain = sink;
    } catch {
      this.fatal("No se pudo conectar el micrófono al procesador de audio.");
      return;
    }

    try {
      this.uploader = new VideoUploader(this.config, {
        onError: (message) => {
          this.serverError = message;
          this.emit();
        },
      }, { socketFactory: this.socketFactory });
      this.recorder = new VideoRecorder(this.uploader);
      await this.recorder.start(stream, readySessionId, () => this.canReopenVideo());
      this.recorderStarted = true;
    } catch {
      this.fatal("No se pudo arrancar la grabación de vídeo; inténtalo de nuevo.");
      return;
    }

    this.phase = "capturando";
    this.flushQueuedBlocks();
    this.emit();
  }

  /** El canal de vídeo puede reabrir hasta `session.ended` o el tope de camera. */
  private canReopenVideo(): boolean {
    if (!this.recorderStarted || this.sessionEndedReceived) return false;
    if (this.stopState?.cameraStopped) return false;
    if (
      this.stopState &&
      performance.now() >= this.stopState.micClosedAtPerf + STOP_HARD_CAP_MS
    ) {
      return false;
    }
    return true;
  }

  // --- Mensajes entrantes ---

  private handleWorkletMessage(data: unknown): void {
    if (!data || typeof data !== "object") return;
    const message = data as {
      type?: string;
      currentTime?: number;
      firstSample?: number;
      samples?: ArrayBuffer;
    };
    if (message.type === "origin" && typeof message.currentTime === "number") {
      this.clock?.setOrigin(message.currentTime);
      return;
    }
    if (message.type === "block" && message.samples && message.firstSample !== undefined) {
      const pcm = new Int16Array(message.samples);
      this.inputLevel = pcm.reduce((peak, value) => Math.max(peak, Math.abs(value)), 0) / 32768;
      const lost = this.clock?.noteCapturedBlock() ?? 0;
      const frame = encodeAudioIn(this.audioSeq, BigInt(message.firstSample + lost), pcm);
      this.audioSeq += 1;
      this.sendCapturedBlock(frame);
    }
  }

  private sendCapturedBlock(frame: Uint8Array): void {
    if (this.stopState?.sentStop && this.stopState.micClosedAtPerf > 0) {
      // Tras enviar session.stop el servidor ya no lee el socket: el resto
      // se descarta en silencio (el flush del micrófono ya se absorbió).
      return;
    }
    if (this.sessionClient?.estado === "lista") {
      this.sessionClient.sendAudio(frame);
    } else if (!this.stopState) {
      this.queuedBlocks.push(frame);
    }
  }

  private flushQueuedBlocks(): void {
    const queued = this.queuedBlocks;
    this.queuedBlocks = [];
    for (const frame of queued) {
      this.sessionClient?.sendAudio(frame);
    }
  }

  private handleAudioOut(frame: { segmentId: number; seq: number; pcm: Int16Array }): void {
    this.algunaVezAudio = true;
    const playback = this.playback;
    if (!playback) return;
    playback.enqueue(frame);
    if (this.stopState) this.stopState.drainedAtPerf = 0;
  }

  private handleServerMessage(message: ServerMessage): void {
    switch (message.type) {
      case "session.ready":
        this.readySeen = true;
        return;
      case "mode.applied":
        this.appliedMode = message.mode;
        break;
      case "segment.closed":
        this.closedCount += 1;
        break;
      case "output.started":
        this.soundingMode = message.mode;
        break;
      case "output.ended":
        this.playback?.finishSegment(message.segment_id);
        this.endedBySegment = { ...this.endedBySegment, [message.segment_id]: message.status };
        break;
      case "incident":
        this.incidents = [...this.incidents, message];
        break;
      case "backlog":
        this.algunaVezBacklog = true;
        this.backlogPending = message.pending_segments;
        this.backlogOldestWaitMs = message.oldest_wait_ms;
        this.backlogAtPerf = performance.now();
        break;
      case "session.draining":
        this.draining = true;
        break;
      case "session.ended":
        this.sessionEndedReceived = true;
        if (this.stopState && this.stopState.endedAtPerf === 0) {
          this.stopState.endedAtPerf = performance.now();
        }
        if (this.phase === "capturando") {
          void this.stop();
        }
        break;
      case "error":
        this.handleServerError(message.reason, message.message);
        break;
    }
    this.emit();
  }

  private handleServerError(reason: string, message: string): void {
    if (!this.readySeen) {
      // Antes de session.ready todo error es fatal con su propio texto.
      this.fatal(message || "El servidor rechazó el inicio de la sesión.");
      return;
    }
    if (reason === "daemon_error") {
      this.serverError = message;
      void this.stop();
      return;
    }
    this.serverError = message;
  }

  private handleSocketClose(): void {
    if (this.sessionEndedReceived || this.stopState) {
      // Fin normal ya en curso: el poll de parada manda.
      return;
    }
    if (this.phase === "capturando" || this.phase === "iniciando") {
      this.fatal(
        "La conexión con el servidor local se cortó; la grabación conservada hasta ese momento queda disponible para revisar.",
      );
    }
  }

  // --- Parada ---

  private pollStop(): void {
    const state = this.stopState;
    if (!state || state.cameraStopped) return;
    const now = performance.now();
    const hardDeadline = state.micClosedAtPerf + STOP_HARD_CAP_MS;
    const clockNow = this.clock?.correctedNow() ?? this.ctx?.currentTime ?? 0;

    if (!state.sentStop) {
      const localDrained = this.playback?.isDrained(clockNow) ?? true;
      const queueZero = this.algunaVezBacklog ? this.backlogPending === 0 : true;
      const silenceElapsed =
        !this.algunaVezAudio &&
        !this.algunaVezBacklog &&
        now - state.micClosedAtPerf >= SILENCE_FALLBACK_MS;
      if ((localDrained && queueZero) || silenceElapsed || now >= hardDeadline) {
        state.sentStop = true;
        this.sessionClient?.stop();
        this.phase = "esperandoCamara";
        this.emit();
      }
      return;
    }

    // Tras el stop: la cámara para 1 s tras el más tardío entre ended y el
    // vaciado local final, mandando el tope duro de 30 s.
    if (state.drainedAtPerf === 0 && (this.playback?.isDrained(clockNow) ?? true)) {
      state.drainedAtPerf = now;
    }
    const endedAt = state.endedAtPerf;
    const drainedAt = state.drainedAtPerf;
    if (endedAt > 0 && drainedAt > 0 && now >= Math.max(endedAt, drainedAt) + 1000) {
      void this.stopCameraAndFinish();
      return;
    }
    if (now >= hardDeadline) {
      void this.stopCameraAndFinish();
    }
  }

  private awaitStopEnd(): Promise<void> {
    // La parada termina en stopCameraAndFinish; aquí se espera a la fase fin.
    return new Promise((resolve) => {
      const check = () => {
        if (this.phase === "fin" || this.phase === "error") {
          resolve();
          return;
        }
        setTimeout(check, 100);
      };
      check();
    });
  }

  private async stopCameraAndFinish(): Promise<void> {
    const state = this.stopState;
    if (!state || state.cameraStopped) return;
    state.cameraStopped = true;

    let warning: string | null = null;
    if (this.recorder) {
      try {
        await this.recorder.stop();
      } catch {
        warning = VIDEO_WARNING_TEXT;
      }
    } else {
      this.uploader?.close();
    }
    this.recorder = null;
    this.recorderStarted = false;
    this.stopPoll();
    this.cleanupDevices();
    this.videoWarning = warning;
    this.phase = "fin";
    this.emit();
    this.callbacks.onFinished?.({ sessionId: this.readySessionId, videoWarning: warning });
  }

  private stopPoll(): void {
    if (this.pollTimer !== null) {
      clearInterval(this.pollTimer);
      this.pollTimer = null;
    }
  }

  // --- Limpieza y errores fatales ---

  private fatal(message: string): void {
    this.errorMessage = message;
    this.phase = "error";
    this.stopPoll();
    this.cleanupDevices();
    this.emit();
  }

  private cleanupDevices(): void {
    this.clock?.stopTimer();
    try {
      this.micSource?.disconnect();
    } catch {
      // Nodo ya soltado.
    }
    try {
      this.sinkGain?.disconnect();
    } catch {
      // Nodo ya soltado.
    }
    try {
      this.workletNode?.disconnect();
    } catch {
      // Nodo ya soltado.
    }
    this.micSource = null;
    this.sinkGain = null;
    this.workletNode = null;
    this.stream?.getTracks().forEach((track) => track.stop());
    this.stream = null;
    this.recorderStarted = false;
    if (this.ctx && this.ctx.state !== "closed") {
      void this.ctx.close().catch(() => undefined);
    }
    this.ctx = null;
    this.playback = null;
    this.clock = null;
    this.sessionClient?.close();
    this.sessionClient = null;
    this.uploader?.close();
    this.uploader = null;
    this.recorder = null;
  }

  private resetCounters(): void {
    this.audioSeq = 0;
    this.queuedBlocks = [];
    this.readySeen = false;
    this.readySessionId = null;
    this.sessionEndedReceived = false;
    this.algunaVezAudio = false;
    this.algunaVezBacklog = false;
    this.soundingMode = null;
    this.closedCount = 0;
    this.backlogPending = 0;
    this.backlogOldestWaitMs = 0;
    this.backlogAtPerf = 0;
    this.incidents = [];
    this.endedBySegment = {};
    this.takeOpen = false;
    this.draining = false;
    this.serverError = null;
    this.videoWarning = null;
    this.errorMessage = null;
    this.stopState = null;
    this.stopPromise = null;
  }

  private emit(): void {
    this.callbacks.onSnapshot(this.snapshot);
  }
}
