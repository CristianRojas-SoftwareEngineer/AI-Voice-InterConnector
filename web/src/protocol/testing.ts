// Servidor simulado para las pruebas de los clientes: un socket que se maneja a
// mano y las tramas que solo emite el servidor.

import { SOCKET_OPEN, type SocketFactory, type SocketLike } from "./socket";

const SOCKET_CLOSED = 3;

export class FakeSocket implements SocketLike {
  readyState = 0;
  binaryType = "";
  sent: Array<string | ArrayBuffer | Uint8Array> = [];
  onopen: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onerror: (() => void) | null = null;
  onclose: ((event: { code: number; reason: string }) => void) | null = null;

  send(data: string | ArrayBuffer | Uint8Array): void {
    this.sent.push(data);
  }

  close(): void {
    this.closeFromServer(1000);
  }

  open(): void {
    this.readyState = SOCKET_OPEN;
    this.onopen?.();
  }

  message(data: unknown): void {
    this.onmessage?.({ data });
  }

  closeFromServer(code = 1006, reason = ""): void {
    this.readyState = SOCKET_CLOSED;
    this.onclose?.({ code, reason });
  }

  /** Confirma un trozo de vídeo. */
  ack(seq: number): void {
    this.message(JSON.stringify({ type: "video.ack", seq }));
  }

  /** Mensajes JSON enviados, en orden. */
  sentTexts(): string[] {
    return this.sent.filter((data): data is string => typeof data === "string");
  }

  /** Secuencias de los trozos de vídeo enviados, en orden. */
  sentSeqs(): number[] {
    return this.sent
      .filter((data): data is Uint8Array => data instanceof Uint8Array && data[0] === 3)
      .map((data) => new DataView(data.buffer, data.byteOffset).getUint32(1, true));
  }
}

/** Fábrica de sockets simulados, con los que se han abierto en orden. */
export function fakeSockets(): { sockets: FakeSocket[]; socketFactory: SocketFactory } {
  const sockets: FakeSocket[] = [];
  const socketFactory = () => {
    const socket = new FakeSocket();
    sockets.push(socket);
    return socket;
  };
  return { sockets, socketFactory };
}

/** Trama `audio.out` como la codifica el servidor. */
export function audioOutFrame(segmentId: number, seq: number, samples: number[]): Uint8Array {
  const bytes = new Uint8Array(9 + samples.length * 2);
  const view = new DataView(bytes.buffer);
  view.setUint8(0, 2);
  view.setUint32(1, segmentId, true);
  view.setUint32(5, seq, true);
  samples.forEach((sample, index) => view.setInt16(9 + index * 2, sample, true));
  return bytes;
}
