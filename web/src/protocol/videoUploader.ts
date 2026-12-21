// Cliente del WebSocket de vídeo (`/app/ws/video`).
//
// Primer mensaje `video.start`; cada trozo recibe `video.ack` y se conserva
// en memoria el último confirmado y todos los pendientes posteriores. Al
// reabrir (mientras `canReopen()` siga verdadero) reenvía inclusivamente
// desde el último confirmado para que el servidor deduplique, con hasta tres
// reaperturas separadas 250 ms cuando el `video.start` es rechazado por
// reclamación aún ocupada —el servidor libera la suya al morir la tarea del
// socket anterior, sin expiración alguna—. `finish()` espera los ack de
// todos los trozos encolados con un tope de 10 s y solo entonces envía
// `video.end`; sin trozos encolados cierra sin `video.end`.

import { decodeVideoServerMessage, encodeVideoClientMessage, ProtocolDecodeError } from "./messages";
import { encodeVideoChunk } from "./frames";
import type { SocketFactory, SocketLike } from "./sessionClient";

export interface VideoSessionRef {
  sessionId: string;
  mimeType: string;
}

export interface VideoUploaderConfig {
  token: string;
  port: string;
}

export interface VideoUploaderCallbacks {
  onError?: (message: string) => void;
}

const SOCKET_OPEN = 1;
const MAX_REOPENS = 3;
const REOPEN_DELAY_MS = 250;
const FINISH_ACK_TIMEOUT_MS = 10_000;
const ESTABLISH_WINDOW_MS = 300;

function defaultFactory(url: string): SocketLike {
  return new WebSocket(url) as unknown as SocketLike;
}

function defaultHost(): string {
  return typeof location !== "undefined" ? location.hostname : "127.0.0.1";
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

export class VideoUploader {
  private readonly config: VideoUploaderConfig;
  private readonly callbacks: VideoUploaderCallbacks;
  private readonly factory: SocketFactory;
  private readonly finishAckTimeoutMs: number;

  private socket: SocketLike | null = null;
  private sessionRef: VideoSessionRef | null = null;
  private canReopen: (() => boolean) | null = null;
  private established = false;
  private finishing = false;
  private finished = false;
  private closed = false;

  private nextSeq = 0;
  private pending = new Map<number, Uint8Array>();
  private lastAcked = -1;
  private lastAckedBytes: Uint8Array | null = null;
  private ackWaiters: Array<() => void> = [];
  private reopenTimer: ReturnType<typeof setTimeout> | null = null;
  private reopenAttempts = 0;

  constructor(
    config: VideoUploaderConfig,
    callbacks: VideoUploaderCallbacks = {},
    deps: { socketFactory?: SocketFactory; finishAckTimeoutMs?: number } = {},
  ) {
    this.config = config;
    this.callbacks = callbacks;
    this.factory = deps.socketFactory ?? defaultFactory;
    this.finishAckTimeoutMs = deps.finishAckTimeoutMs ?? FINISH_ACK_TIMEOUT_MS;
  }

  /// Abre el canal, envía `video.start` y reintenta hasta tres veces con
  /// 250 ms si el servidor rechaza aún ocupado. Resuelve cuando el canal
  /// queda establecido; agota los intentos entregando el rechazo como
  /// incidencia visible.
  async start(session: VideoSessionRef, canReopen: () => boolean): Promise<void> {
    this.sessionRef = session;
    this.canReopen = canReopen;
    const url = this.url();
    let reopens = 0;
    for (;;) {
      const outcome = await this.connectAttempt(url);
      if (outcome === "establecido") {
        this.established = true;
        this.resendPending();
        return;
      }
      if (reopens >= MAX_REOPENS || !(this.canReopen?.() ?? false)) {
        const message =
          "El canal de vídeo fue rechazado porque la sesión anterior aún no liberó el canal; no se pudo abrir el envío de vídeo.";
        this.callbacks.onError?.(message);
        throw new Error(message);
      }
      reopens += 1;
      await delay(REOPEN_DELAY_MS);
    }
  }

  /// Encola un trozo con la siguiente secuencia. Si el canal está abierto lo
  /// envía; en caso contrario queda retenido para el próximo envío.
  enqueue(payload: Uint8Array): number {
    if (this.finishing || this.finished) {
      throw new Error("El canal de vídeo ya está en cierre y no acepta trozos nuevos.");
    }
    const seq = this.nextSeq;
    this.nextSeq += 1;
    const copy = new Uint8Array(payload);
    this.pending.set(seq, copy);
    if (this.socket && this.socket.readyState === SOCKET_OPEN) {
      this.socket.send(encodeVideoChunk(seq, copy));
    }
    return seq;
  }

  /// Espera los ack de todos los trozos encolados (tope de 10 s), envía
  /// `video.end` con la última secuencia y espera el cierre del servidor sin
  /// ack posterior. Sin trozos encolados, cierra sin `video.end`. Si el tope
  /// vence, cierra el socket y rechaza conservando solo lo confirmado.
  async finish(): Promise<void> {
    this.finishing = true;
    this.clearReopenTimer();
    if (this.nextSeq === 0) {
      this.finished = true;
      this.socket?.close();
      this.socket = null;
      return;
    }
    const target = this.nextSeq - 1;
    const acked = await this.waitForAck(target, this.finishAckTimeoutMs);
    if (!acked) {
      this.socket?.close();
      this.socket = null;
      this.finished = true;
      throw new Error(
        "El último trozo del vídeo no se confirmó en el plazo esperado; el servidor conserva solo los trozos ya confirmados.",
      );
    }
    const socket = this.socket;
    if (socket && socket.readyState === SOCKET_OPEN) {
      socket.send(encodeVideoClientMessage({ type: "video.end", last_seq: target }));
      await this.waitForClose(socket, this.finishAckTimeoutMs);
    }
    this.finished = true;
    if (this.socket === socket) {
      this.socket = null;
    }
  }

  /// Cierra el canal sin protocolo de cierre, descartando lo pendiente.
  close(): void {
    this.closed = true;
    this.clearReopenTimer();
    this.socket?.close();
    this.socket = null;
  }

  private url(): string {
    return `ws://${defaultHost()}:${this.config.port}/app/ws/video`;
  }

  private clearReopenTimer(): void {
    if (this.reopenTimer !== null) {
      clearTimeout(this.reopenTimer);
      this.reopenTimer = null;
    }
  }

  /// Un intento de conexión: abre, envía `video.start` y se considera
  /// establecido al llegar el primer ack o al pasar la ventana breve sin
  /// cierre; un cierre antes de eso cuenta como rechazo.
  private connectAttempt(url: string): Promise<"establecido" | "rechazado"> {
    return new Promise((resolve) => {
      const socket = this.factory(url);
      socket.binaryType = "arraybuffer";
      this.socket = socket;
      let settled = false;
      let establishTimer: ReturnType<typeof setTimeout> | null = null;

      const settle = (outcome: "establecido" | "rechazado") => {
        if (settled) return;
        settled = true;
        if (establishTimer !== null) {
          clearTimeout(establishTimer);
          establishTimer = null;
        }
        resolve(outcome);
      };

      socket.onopen = () => {
        if (!this.sessionRef) {
          settle("rechazado");
          return;
        }
        socket.send(
          encodeVideoClientMessage({
            type: "video.start",
            session_id: this.sessionRef.sessionId,
            token: this.config.token,
            mime_type: this.sessionRef.mimeType,
          }),
        );
        establishTimer = setTimeout(() => settle("establecido"), ESTABLISH_WINDOW_MS);
      };

      socket.onmessage = (event) => {
        if (typeof event.data === "string") {
          settle("establecido");
          this.handleAckText(event.data);
        }
      };

      socket.onclose = () => {
        if (this.socket === socket) {
          this.socket = null;
        }
        const wasEstablished = this.established;
        this.established = false;
        settle("rechazado");
        if (wasEstablished) {
          this.scheduleReopenAfterClose();
        }
      };

      socket.onerror = () => {
        this.callbacks.onError?.("Error de conexión del canal de vídeo.");
      };
    });
  }

  /// Tras el cierre de un canal ya establecido, reabre mientras
  /// `canReopen()` siga verdadero, con hasta tres reaperturas; al agotarlas
  /// entrega el fallo como incidencia visible.
  private scheduleReopenAfterClose(): void {
    if (this.finishing || this.finished || this.closed) {
      return;
    }
    if (!(this.canReopen?.() ?? false)) {
      return;
    }
    if (this.reopenAttempts >= MAX_REOPENS) {
      this.callbacks.onError?.(
        "El canal de vídeo se cerró y no pudo reabrirse; los trozos pendientes quedan sin enviar.",
      );
      return;
    }
    this.reopenAttempts += 1;
    this.clearReopenTimer();
    this.reopenTimer = setTimeout(() => {
      void this.reopenOnce();
    }, REOPEN_DELAY_MS);
  }

  private async reopenOnce(): Promise<void> {
    if (this.finishing || this.finished || this.closed) return;
    if (!(this.canReopen?.() ?? false)) return;
    const outcome = await this.connectAttempt(this.url());
    if (outcome === "establecido") {
      this.established = true;
      this.reopenAttempts = 0;
      this.resendPending();
      return;
    }
    // Rechazado de nuevo: programa la siguiente reapertura si quedan.
    this.scheduleReopenAfterClose();
  }

  private handleAckText(text: string): void {
    let seq: number;
    try {
      seq = decodeVideoServerMessage(text).seq;
    } catch (error) {
      if (error instanceof ProtocolDecodeError) {
        this.callbacks.onError?.(
          `Confirmación de vídeo no válida (${error.message}); se ignora.`,
        );
        return;
      }
      throw error;
    }
    if (seq > this.lastAcked) {
      const bytes = this.pending.get(seq) ?? null;
      if (bytes) this.lastAckedBytes = bytes;
      this.lastAcked = seq;
      for (const pendingSeq of [...this.pending.keys()]) {
        if (pendingSeq < seq) this.pending.delete(pendingSeq);
      }
    }
    const waiters = this.ackWaiters;
    this.ackWaiters = [];
    for (const waiter of waiters) waiter();
  }

  private resendPending(): void {
    const socket = this.socket;
    if (!socket || socket.readyState !== SOCKET_OPEN) return;
    // Reenvío inclusivo desde el último confirmado: el servidor deduplica.
    if (this.lastAcked >= 0 && this.lastAckedBytes) {
      socket.send(encodeVideoChunk(this.lastAcked, this.lastAckedBytes));
    }
    const seqs = [...this.pending.keys()]
      .filter((seq) => seq > this.lastAcked)
      .sort((a, b) => a - b);
    for (const seq of seqs) {
      const bytes = this.pending.get(seq);
      if (bytes) socket.send(encodeVideoChunk(seq, bytes));
    }
  }

  private waitForAck(target: number, timeoutMs: number): Promise<boolean> {
    if (this.lastAcked >= target) return Promise.resolve(true);
    return new Promise((resolve) => {
      const timer = setTimeout(() => resolve(false), timeoutMs);
      const check = () => {
        if (this.lastAcked >= target) {
          clearTimeout(timer);
          resolve(true);
        } else {
          this.ackWaiters.push(check);
        }
      };
      this.ackWaiters.push(check);
    });
  }

  private waitForClose(socket: SocketLike, timeoutMs: number): Promise<void> {
    return new Promise((resolve) => {
      if (socket.readyState !== SOCKET_OPEN) {
        resolve();
        return;
      }
      const previous = socket.onclose;
      const timer = setTimeout(() => {
        socket.close();
        resolve();
      }, timeoutMs);
      socket.onclose = (event) => {
        clearTimeout(timer);
        previous?.(event);
        resolve();
      };
    });
  }
}
