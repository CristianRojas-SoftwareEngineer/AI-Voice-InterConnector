// Conexión con el servidor local que comparten los clientes de sesión y de
// vídeo.

/** Superficie mínima de un WebSocket; permite falsificarlo en las pruebas sin DOM. */
export interface SocketLike {
  send(data: string | ArrayBuffer | Uint8Array): void;
  close(): void;
  readonly readyState: number;
  binaryType: string;
  onopen: (() => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onerror: (() => void) | null;
  onclose: ((event: { code: number; reason: string }) => void) | null;
}

export type SocketFactory = (url: string) => SocketLike;

export const SOCKET_OPEN = 1;

export function openSocket(url: string): SocketLike {
  return new WebSocket(url) as unknown as SocketLike;
}

/** Servidor que entregó la página; en las pruebas sin DOM, el equipo local. */
export function serverHost(): string {
  return typeof location !== "undefined" ? location.hostname : "127.0.0.1";
}
