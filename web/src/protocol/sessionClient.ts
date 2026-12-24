// Cliente del WebSocket de sesión (`/app/ws/session`).
//
// Único titular del estado de la conexión, sin reconexión: una sesión cortada
// se recupera desde la revisión. Las fases de captura las posee `capture.ts`.
// Al abrir envía `session.start` como primer mensaje y espera `session.ready`
// con un plazo. Un mensaje que no decodifica se entrega como error del
// cliente visible sin cerrar la sesión. El primer bloque `audio.out`
// dispara `onFirstAudio` una sola vez por sesión.

import type { ApiConfig } from "./api";
import { decodeAudioOut, type AudioOutFrame } from "./frames";
import {
  decodeServerMessage,
  encodeClientMessage,
  ProtocolDecodeError,
  type InputLanguage,
  type OutputMode,
  type ServerMessage,
  type SessionReadyMessage,
  type TakeAction,
} from "./messages";
import { openSocket, serverHost, SOCKET_OPEN, type SocketFactory, type SocketLike } from "./socket";

export type SessionConnectionState = "connecting" | "ready" | "closed";

export interface SessionStartParams {
  inputLanguage: InputLanguage;
  voice: string;
  mode: OutputMode;
  sampleRate: number;
}

export interface SessionClientCallbacks {
  onServerMessage?: (message: ServerMessage) => void;
  onAudioOut?: (frame: AudioOutFrame) => void;
  onFirstAudio?: () => void;
  onClientError?: (message: string) => void;
  onDiscontinuity?: (segmentId: number, expected: number, got: number) => void;
  onClose?: (info: { code: number; reason: string }) => void;
}

/** Plazo para que el servidor confirme la sesión con `session.ready`. */
export const READY_TIMEOUT_MS = 10_000;

export class SessionClient {
  private readonly config: ApiConfig;
  private readonly callbacks: SessionClientCallbacks;
  private readonly factory: SocketFactory;

  private socket: SocketLike | null = null;
  private currentState: SessionConnectionState = "closed";
  private readyTimer: ReturnType<typeof setTimeout> | null = null;
  private readyResolve: ((message: SessionReadyMessage) => void) | null = null;
  private readyReject: ((error: Error) => void) | null = null;
  private firstAudioFired = false;
  private lastSeqBySegment = new Map<number, number>();

  constructor(
    config: ApiConfig,
    callbacks: SessionClientCallbacks = {},
    deps: { socketFactory?: SocketFactory } = {},
  ) {
    this.config = config;
    this.callbacks = callbacks;
    this.factory = deps.socketFactory ?? openSocket;
  }

  get state(): SessionConnectionState {
    return this.currentState;
  }

  /// Abre la conexión y envía `session.start`; resuelve con `session.ready`
  /// o rechaza si el plazo vence o el socket se cierra antes.
  start(params: SessionStartParams): Promise<SessionReadyMessage> {
    if (this.socket !== null && this.currentState !== "closed") {
      return Promise.reject(new Error("El cliente de sesión ya está en uso."));
    }
    this.currentState = "connecting";
    this.firstAudioFired = false;
    this.lastSeqBySegment.clear();
    const url = `ws://${serverHost()}:${this.config.port}/app/ws/session`;
    const socket = this.factory(url);
    socket.binaryType = "arraybuffer";
    this.socket = socket;

    const promise = new Promise<SessionReadyMessage>((resolve, reject) => {
      this.readyResolve = resolve;
      this.readyReject = reject;
    });

    socket.onopen = () => {
      socket.send(
        encodeClientMessage({
          type: "session.start",
          v: 1,
          token: this.config.token,
          input_language: params.inputLanguage,
          voice: params.voice,
          mode: params.mode,
          sample_rate: params.sampleRate,
        }),
      );
      this.readyTimer = setTimeout(() => {
        this.shutDown("El servidor no confirmó el inicio de la sesión en el plazo esperado.");
      }, READY_TIMEOUT_MS);
    };

    socket.onmessage = (event) => {
      this.handleMessage(event.data);
    };

    socket.onerror = () => {
      this.callbacks.onClientError?.("Error de conexión con el servidor local.");
    };

    socket.onclose = (event) => {
      this.currentState = "closed";
      this.rejectReady("El servidor cerró la conexión antes de confirmar el inicio de la sesión.");
      this.callbacks.onClose?.({ code: event.code, reason: event.reason });
    };

    return promise;
  }

  /// Envía un bloque `audio.in` ya codificado. Si el socket no está abierto,
  /// el bloque se descarta: `capture.ts` solo emite tras `session.ready`.
  sendAudio(frame: Uint8Array): void {
    if (this.socket && this.socket.readyState === SOCKET_OPEN) {
      this.socket.send(frame);
    }
  }

  requestMode(mode: OutputMode): void {
    this.sendJson({ type: "mode.request", mode });
  }

  markTake(action: TakeAction): void {
    this.sendJson({ type: "take.mark", action });
  }

  reportPlayed(segmentId: number, inputSample: number): void {
    this.sendJson({ type: "output.played", segment_id: segmentId, input_sample: inputSample });
  }

  stop(): void {
    this.sendJson({ type: "session.stop" });
  }

  close(): void {
    this.shutDown("El cliente de sesión se cerró antes de estar listo.");
  }

  private sendJson(message: Parameters<typeof encodeClientMessage>[0]): void {
    if (this.socket && this.socket.readyState === SOCKET_OPEN) {
      this.socket.send(encodeClientMessage(message));
    }
  }

  private clearReadyTimer(): void {
    if (this.readyTimer !== null) {
      clearTimeout(this.readyTimer);
      this.readyTimer = null;
    }
  }

  /// Rechaza el inicio con `message`, si aún se esperaba `session.ready`.
  private rejectReady(message: string): void {
    this.clearReadyTimer();
    const reject = this.readyReject;
    this.readyResolve = null;
    this.readyReject = null;
    reject?.(new Error(message));
  }

  /// Cierra la conexión y rechaza con `message` un inicio pendiente.
  private shutDown(message: string): void {
    this.rejectReady(message);
    this.currentState = "closed";
    const socket = this.socket;
    this.socket = null;
    socket?.close();
  }

  private handleMessage(data: unknown): void {
    if (typeof data === "string") {
      this.handleText(data);
      return;
    }
    if (data instanceof ArrayBuffer) {
      this.handleAudio(new Uint8Array(data));
      return;
    }
    this.callbacks.onClientError?.("Mensaje del servidor con un formato inesperado.");
  }

  private handleText(text: string): void {
    let message: ServerMessage;
    try {
      message = decodeServerMessage(text);
    } catch (error) {
      if (error instanceof ProtocolDecodeError) {
        this.callbacks.onClientError?.(
          `Mensaje del servidor no válido (${error.message}); la sesión continúa.`,
        );
        return;
      }
      throw error;
    }
    if (message.type === "session.ready") {
      this.currentState = "ready";
      this.clearReadyTimer();
      const resolve = this.readyResolve;
      this.readyResolve = null;
      this.readyReject = null;
      resolve?.(message);
    }
    this.callbacks.onServerMessage?.(message);
  }

  private handleAudio(bytes: Uint8Array): void {
    let frame: AudioOutFrame;
    try {
      frame = decodeAudioOut(bytes);
    } catch (error) {
      this.callbacks.onClientError?.(
        `Bloque de audio no válido (${error instanceof Error ? error.message : String(error)}); la sesión continúa.`,
      );
      return;
    }
    const previous = this.lastSeqBySegment.get(frame.segmentId);
    if (previous !== undefined && frame.seq !== previous + 1) {
      this.callbacks.onDiscontinuity?.(frame.segmentId, previous + 1, frame.seq);
    }
    this.lastSeqBySegment.set(frame.segmentId, frame.seq);
    this.callbacks.onAudioOut?.(frame);
    if (!this.firstAudioFired) {
      this.firstAudioFired = true;
      this.callbacks.onFirstAudio?.();
    }
  }
}
