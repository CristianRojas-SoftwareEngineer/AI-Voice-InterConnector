// Cola del canal de vídeo con confirmaciones simuladas: reenvío desde el
// último ack (inclusivo, el servidor deduplica), duplicados descartados por
// el servidor, orden por secuencia y cierre con `video.end`.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VideoUploader, type VideoSessionRef } from "./videoUploader";
import type { SocketFactory, SocketLike } from "./sessionClient";

class FakeSocket implements SocketLike {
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
    this.readyState = 3;
    this.onclose?.({ code: 1000, reason: "" });
  }

  open(): void {
    this.readyState = 1;
    this.onopen?.();
  }

  message(data: unknown): void {
    this.onmessage?.({ data });
  }

  ack(seq: number): void {
    this.message(JSON.stringify({ type: "video.ack", seq }));
  }

  closeFromServer(code = 1006, reason = ""): void {
    this.readyState = 3;
    this.onclose?.({ code, reason });
  }

  sentSeqs(): number[] {
    const seqs: number[] = [];
    for (const data of this.sent) {
      if (data instanceof Uint8Array && data[0] === 3) {
        seqs.push(new DataView(data.buffer, data.byteOffset).getUint32(1, true));
      }
    }
    return seqs;
  }

  sentTexts(): string[] {
    return this.sent.filter((d) => typeof d === "string") as string[];
  }
}

const SESSION: VideoSessionRef = { sessionId: "s-1", mimeType: "video/webm;codecs=vp9,opus" };

function harness(canReopen: () => boolean = () => true) {
  const sockets: FakeSocket[] = [];
  const factory: SocketFactory = () => {
    const socket = new FakeSocket();
    sockets.push(socket);
    return socket;
  };
  const onError = vi.fn();
  const uploader = new VideoUploader(
    { token: "tok", port: "8765" },
    { onError },
    { socketFactory: factory, finishAckTimeoutMs: 2000 },
  );
  return { uploader, sockets, onError, canReopen };
}

async function openEstablished(
  uploader: VideoUploader,
  sockets: FakeSocket[],
  canReopen: () => boolean,
): Promise<FakeSocket> {
  const starting = uploader.start(SESSION, canReopen);
  const socket = sockets[sockets.length - 1];
  socket.open();
  await vi.advanceTimersByTimeAsync(300);
  await starting;
  return socket;
}

describe("VideoUploader", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("envía video.start como primer mensaje y asigna secuencias en orden", async () => {
    const { uploader, sockets, canReopen } = harness();
    const socket = await openEstablished(uploader, sockets, canReopen);
    expect(socket.sentTexts()[0]).toBe(
      JSON.stringify({
        type: "video.start",
        session_id: "s-1",
        token: "tok",
        mime_type: "video/webm;codecs=vp9,opus",
      }),
    );
    expect(uploader.enqueue(new Uint8Array([1]))).toBe(0);
    expect(uploader.enqueue(new Uint8Array([2]))).toBe(1);
    expect(uploader.enqueue(new Uint8Array([3]))).toBe(2);
    expect(socket.sentSeqs()).toEqual([0, 1, 2]);
  });

  it("tras una caída reenvía inclusivamente desde el último confirmado", async () => {
    const { uploader, sockets, canReopen } = harness();
    const first = await openEstablished(uploader, sockets, canReopen);
    uploader.enqueue(new Uint8Array([10]));
    uploader.enqueue(new Uint8Array([11]));
    uploader.enqueue(new Uint8Array([12]));
    first.ack(1);

    first.closeFromServer();
    await vi.advanceTimersByTimeAsync(250);
    const second = sockets[1];
    second.open();
    await vi.advanceTimersByTimeAsync(300);
    // El servidor deduplica el 1; el 0 ya quedó purgado y no se reenvía.
    expect(second.sentSeqs()).toEqual([1, 2]);
    expect(second.sentTexts()[0]).toContain("video.start");
  });

  it("finish sin trozos encolados cierra sin video.end", async () => {
    const { uploader, sockets, canReopen } = harness();
    const socket = await openEstablished(uploader, sockets, canReopen);
    await uploader.finish();
    expect(socket.sentTexts().some((t) => t.includes("video.end"))).toBe(false);
    expect(socket.readyState).toBe(3);
  });

  it("finish espera los ack, envía video.end con la última secuencia y espera el cierre", async () => {
    const { uploader, sockets, canReopen } = harness();
    const socket = await openEstablished(uploader, sockets, canReopen);
    uploader.enqueue(new Uint8Array([1]));
    uploader.enqueue(new Uint8Array([2]));
    const finishing = uploader.finish();
    socket.ack(0);
    socket.ack(0); // duplicado: no retrocede ni completa
    expect(socket.sentTexts().some((t) => t.includes("video.end"))).toBe(false);
    socket.ack(1);
    // Deja correr la continuación de finish() hasta que envíe video.end.
    await Promise.resolve();
    await Promise.resolve();
    expect(socket.sentTexts().some((t) => t.includes('"last_seq":1'))).toBe(true);
    socket.closeFromServer(1000, "");
    await finishing;
  });

  it("finish rechaza si los ack no llegan en el plazo y conserva solo lo confirmado", async () => {
    const { uploader, sockets, canReopen } = harness();
    const socket = await openEstablished(uploader, sockets, canReopen);
    uploader.enqueue(new Uint8Array([1]));
    uploader.enqueue(new Uint8Array([2]));
    const finishing = uploader.finish();
    const expectation = expect(finishing).rejects.toThrow(/no se confirmó/);
    socket.ack(0);
    await vi.advanceTimersByTimeAsync(2000);
    await expectation;
    expect(socket.readyState).toBe(3);
  });

  it("reintenta el arranque cuando el servidor rechaza por ocupación", async () => {
    const { uploader, sockets, canReopen } = harness();
    const starting = uploader.start(SESSION, canReopen);
    sockets[0].open();
    sockets[0].closeFromServer(1008, "ocupado");
    await vi.advanceTimersByTimeAsync(250);
    expect(sockets).toHaveLength(2);
    sockets[1].open();
    await vi.advanceTimersByTimeAsync(300);
    await starting;
    expect(sockets[1].sentTexts()[0]).toContain("video.start");
  });

  it("agota tres reaperturas y entrega el rechazo como incidencia visible", async () => {
    const { uploader, sockets, onError, canReopen } = harness();
    const starting = uploader.start(SESSION, canReopen);
    const expectation = expect(starting).rejects.toThrow(/aún no liberó/);
    for (let i = 0; i < 4; i++) {
      const socket = sockets[sockets.length - 1];
      socket.open();
      socket.closeFromServer(1008, "ocupado");
      await vi.advanceTimersByTimeAsync(250);
    }
    await expectation;
    expect(onError).toHaveBeenCalled();
    expect(sockets).toHaveLength(4);
  });

  it("no reabre cuando canReopen deja de ser verdadero", async () => {
    let reopen = true;
    const { uploader, sockets } = harness(() => reopen);
    const first = await openEstablished(uploader, sockets, () => reopen);
    uploader.enqueue(new Uint8Array([1]));
    reopen = false;
    first.closeFromServer();
    await vi.advanceTimersByTimeAsync(1000);
    expect(sockets).toHaveLength(1);
  });
});
