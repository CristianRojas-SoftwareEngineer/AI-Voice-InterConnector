// Cliente de sesión con socket simulado: validación del primer mensaje,
// salto de secuencia registrado como discontinuidad y cierre sin reconexión.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SessionClient, type SocketFactory, type SocketLike } from "./sessionClient";
import { encodeAudioOut } from "./frames";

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
  }

  open(): void {
    this.readyState = 1;
    this.onopen?.();
  }

  message(data: unknown): void {
    this.onmessage?.({ data });
  }

  closeFromServer(code = 1000, reason = ""): void {
    this.readyState = 3;
    this.onclose?.({ code, reason });
  }
}

function harness() {
  const sockets: FakeSocket[] = [];
  const factory: SocketFactory = () => {
    const socket = new FakeSocket();
    sockets.push(socket);
    return socket;
  };
  const callbacks = {
    onServerMessage: vi.fn(),
    onAudioOut: vi.fn(),
    onFirstAudio: vi.fn(),
    onClientError: vi.fn(),
    onDiscontinuity: vi.fn(),
    onClose: vi.fn(),
  };
  const client = new SessionClient(
    { token: "tok", port: "8765" },
    callbacks,
    { socketFactory: factory },
  );
  return { client, sockets, callbacks };
}

const PARAMS = {
  inputLanguage: "es" as const,
  voice: "default",
  mode: "es" as const,
  sampleRate: 48000,
};

describe("SessionClient", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("envía session.start como primer mensaje al abrir y resuelve con session.ready", async () => {
    const { client, sockets, callbacks } = harness();
    const started = client.start(PARAMS);
    const socket = sockets[0];
    expect(client.estado).toBe("conectando");
    socket.open();
    expect(socket.sent[0]).toBe(
      JSON.stringify({
        type: "session.start",
        v: 1,
        token: "tok",
        input_language: "es",
        voice: "default",
        mode: "es",
        sample_rate: 48000,
      }),
    );
    socket.message(JSON.stringify({ type: "session.ready", session_id: "s-1", v: 1 }));
    await expect(started).resolves.toMatchObject({ session_id: "s-1" });
    expect(client.estado).toBe("lista");
    expect(callbacks.onServerMessage).toHaveBeenCalledWith(
      expect.objectContaining({ type: "session.ready" }),
    );
  });

  it("rechaza el inicio si el servidor no confirma en el plazo y se cierra", async () => {
    const { client, sockets } = harness();
    const started = client.start(PARAMS);
    sockets[0].open();
    const expectation = expect(started).rejects.toThrow(/no confirmó/);
    await vi.advanceTimersByTimeAsync(5000);
    await expectation;
    expect(client.estado).toBe("cerrada");
  });

  it("rechaza el inicio si el socket se cierra antes de session.ready", async () => {
    const { client, sockets } = harness();
    const started = client.start(PARAMS);
    sockets[0].open();
    sockets[0].closeFromServer(1008, "token no válido");
    await expect(started).rejects.toThrow(/cerró la conexión antes/);
    expect(client.estado).toBe("cerrada");
  });

  it("registra el salto de secuencia como discontinuidad y dispara onFirstAudio una sola vez", async () => {
    const { client, sockets, callbacks } = harness();
    const started = client.start(PARAMS);
    const socket = sockets[0];
    socket.open();
    socket.message(JSON.stringify({ type: "session.ready", session_id: "s-1", v: 1 }));
    await started;

    socket.message(encodeAudioOut(3, 0, new Int16Array([1])).buffer);
    socket.message(encodeAudioOut(3, 1, new Int16Array([2])).buffer);
    socket.message(encodeAudioOut(3, 4, new Int16Array([3])).buffer);
    expect(callbacks.onDiscontinuity).toHaveBeenCalledWith(3, 2, 4);
    expect(callbacks.onFirstAudio).toHaveBeenCalledTimes(1);
    expect(callbacks.onAudioOut).toHaveBeenCalledTimes(3);
  });

  it("muestra un mensaje inválido como error del cliente sin cerrar la sesión", async () => {
    const { client, sockets, callbacks } = harness();
    const started = client.start(PARAMS);
    const socket = sockets[0];
    socket.open();
    socket.message(JSON.stringify({ type: "session.ready", session_id: "s-1", v: 1 }));
    await started;

    socket.message('{"type":"nope"}');
    expect(callbacks.onClientError).toHaveBeenCalled();
    expect(client.estado).toBe("lista");
    expect(socket.readyState).toBe(1);
  });

  it("no reconecta en la versión 1 cuando el servidor cierra", async () => {
    const { client, sockets, callbacks } = harness();
    const started = client.start(PARAMS);
    const socket = sockets[0];
    socket.open();
    socket.message(JSON.stringify({ type: "session.ready", session_id: "s-1", v: 1 }));
    await started;

    socket.closeFromServer(1006, "caído");
    await vi.advanceTimersByTimeAsync(1000);
    expect(client.estado).toBe("cerrada");
    expect(callbacks.onClose).toHaveBeenCalled();
    expect(sockets).toHaveLength(1);
  });

  it("emite mode.request, take.mark, output.played y session.stop como JSON", async () => {
    const { client, sockets } = harness();
    const started = client.start(PARAMS);
    const socket = sockets[0];
    socket.open();
    socket.message(JSON.stringify({ type: "session.ready", session_id: "s-1", v: 1 }));
    await started;

    client.requestMode("en");
    client.markTake("start");
    client.reportPlayed(7, 12345);
    client.stop();
    const texts = socket.sent.filter((d) => typeof d === "string") as string[];
    expect(texts).toContain(JSON.stringify({ type: "mode.request", mode: "en" }));
    expect(texts).toContain(JSON.stringify({ type: "take.mark", action: "start" }));
    expect(texts).toContain(
      JSON.stringify({ type: "output.played", segment_id: 7, input_sample: 12345 }),
    );
    expect(texts).toContain(JSON.stringify({ type: "session.stop" }));
  });
});
