// Cliente HTTP de la interfaz gráfica (`/app/api/`). Toda petición lleva la
// cabecera `x-avi-token` que exige el router, y todo error llega como JSON con
// `reason` y `message`.

import { serverHost } from "./socket";

/** Credencial y puerto del servidor local, para HTTP y para los WebSocket. */
export interface ApiConfig {
  token: string;
  port: string;
}

/** Error de la API local, con el código HTTP y el `reason` del contrato. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly reason: string,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

/** Texto propio del listado y el clonado de voces para los motivos conocidos. */
const VOICE_MESSAGES: Record<string, string> = {
  engines_reserved:
    "Los motores están ocupados por otra operación; espera a que termine e inténtalo de nuevo.",
  model_missing: "Falta un modelo necesario en este equipo; aprovisiona los modelos y reintenta.",
  voice_exists: "Ya existe una voz con ese nombre; confirma si quieres reemplazarla.",
  invalid_voice_name: "El nombre de la voz no es válido; revisa los caracteres permitidos.",
  cannot_clone_default: "La voz `default` es de fábrica y no se puede clonar encima.",
  invalid_audio: "El archivo de audio no se pudo leer como WAV, FLAC, MP3, Ogg Vorbis o M4A.",
  audio_too_long: "La muestra de voz dura demasiado; graba o sube una muestra más corta.",
  voice_list_failed: "No se pudo leer la lista de voces del servidor local.",
  voice_clone_failed: "El clonado de la voz falló; inténtalo de nuevo.",
};

function baseUrl(config: ApiConfig): string {
  return `http://${serverHost()}:${config.port}`;
}

function headers(config: ApiConfig): Record<string, string> {
  return { "x-avi-token": config.token };
}

/**
 * Error de una respuesta. `messages` sustituye el texto del servidor para los
 * motivos que la pantalla explica a su manera.
 */
async function responseError(
  response: Response,
  messages: Record<string, string> = {},
): Promise<ApiError> {
  let reason = "io_error";
  let message = `El servidor local respondió ${response.status}.`;
  try {
    const body = (await response.json()) as { reason?: unknown; message?: unknown };
    if (typeof body.reason === "string") reason = body.reason;
    if (typeof body.message === "string") message = body.message;
  } catch {
    // Sin JSON legible se conserva el mensaje genérico con el código HTTP.
  }
  return new ApiError(response.status, reason, messages[reason] ?? message);
}

/** Nombres de las voces disponibles. */
export async function listVoices(config: ApiConfig): Promise<string[]> {
  const response = await fetch(`${baseUrl(config)}/app/api/voices`, {
    headers: headers(config),
  });
  if (!response.ok) {
    throw await responseError(response, VOICE_MESSAGES);
  }
  return ((await response.json()) as { voices: string[] }).voices;
}

export interface CloneVoiceParams {
  name: string;
  audio: ArrayBuffer;
  force: boolean;
}

/**
 * Clona una voz desde el audio dado. La respuesta es un flujo NDJSON de etapas
 * cuyo último evento, `result` o `error`, decide el desenlace.
 */
export async function cloneVoice(config: ApiConfig, params: CloneVoiceParams): Promise<void> {
  const query = new URLSearchParams({ name: params.name, force: String(params.force) });
  const response = await fetch(`${baseUrl(config)}/app/api/voices?${query}`, {
    method: "POST",
    headers: headers(config),
    body: params.audio,
  });
  if (!response.ok) {
    throw await responseError(response, VOICE_MESSAGES);
  }
  const outcome = lastCloneEvent(await response.text());
  if (outcome.event === "result") return;
  const reason = outcome.reason ?? "voice_clone_failed";
  const message = VOICE_MESSAGES[reason] ?? outcome.message ?? VOICE_MESSAGES.voice_clone_failed;
  throw new ApiError(response.status, reason, message);
}

/** Último evento del flujo de clonado; vacío si se cortó a mitad de una línea. */
function lastCloneEvent(stream: string): { event?: string; reason?: string; message?: string } {
  try {
    return JSON.parse(stream.trimEnd().split("\n").at(-1) ?? "");
  } catch {
    return {};
  }
}

// ─── Revisión y generaciones ─────────────────────────────────────────────

export type GenerationVariant = "original" | "live" | "es" | "en";
export type GenerationStatus = "queued" | "running" | "done" | "failed" | "abandoned";

/** Avance de una versión en cola o en curso. */
export interface GenerationProgress {
  /** De 0 a 1. */
  fraction: number;
  /** Segundos previstos hasta que termine, incluida su espera en la cola. */
  remaining_secs: number;
}

export interface GenerationVersion {
  gid: string;
  session_id: string;
  variant: GenerationVariant;
  selection: string;
  status: GenerationStatus;
  reason: string;
  path: string;
  start_sample: number;
  end_sample: number;
  /** Solo en el listado de generaciones; `null` si la versión no está viva. */
  progress?: GenerationProgress | null;
}

export interface SessionSummary {
  id: string;
  status: string;
  voice: string;
  input_language: string;
  created_at: string;
  keep: boolean;
  versions: GenerationVersion[];
}

export interface SessionSegment {
  segment_id: number;
  start_sample: number;
  end_sample: number;
  mode: string;
}

export interface SessionTake {
  index: number;
  start_sample: number;
  end_sample: number;
}

export interface SessionDetail {
  id: string;
  status: string;
  voice: string;
  input_language: string;
  sample_rate: number;
  video_mime: string;
  created_at: string;
  keep: boolean;
  final_sample: number;
  segments: SessionSegment[];
  takes: SessionTake[];
  versions: GenerationVersion[];
}

export interface SelectionCrossing {
  segment_id: number;
  boundary: "start" | "end";
  edge_sample: number;
}

export interface PhraseWarning {
  boundary: "start" | "end";
  proposal_sample: number;
}

export interface SelectionCheck {
  included: number[];
  crossing: SelectionCrossing[];
  phrase_warnings: PhraseWarning[];
  model_missing: boolean;
}

export type BoundaryDecision =
  | "keep_original"
  | "move_to_segment_edge"
  | "move_to_silence_midpoint";

async function reviewJson<T>(
  config: ApiConfig,
  path: string,
  init: RequestInit = {},
): Promise<T> {
  const response = await fetch(`${baseUrl(config)}${path}`, {
    ...init,
    headers: { ...headers(config), ...(init.headers ?? {}) },
  });
  if (!response.ok) {
    throw await responseError(response);
  }
  return (await response.json()) as T;
}

function jsonInit(body: unknown): RequestInit {
  return {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  };
}

export async function listSessions(config: ApiConfig): Promise<SessionSummary[]> {
  const body = await reviewJson<{ sessions: SessionSummary[] }>(config, "/app/api/sessions");
  return body.sessions;
}

export async function getSessionDetail(
  config: ApiConfig,
  sessionId: string,
): Promise<SessionDetail> {
  return reviewJson<SessionDetail>(
    config,
    `/app/api/sessions/${encodeURIComponent(sessionId)}`,
  );
}

/** `original = vídeo × (1 + deriva) + desfase`, en segundos. */
export interface SessionAlignment {
  offset_secs: number;
  drift_ppm: number;
}

export async function getSessionAlignment(
  config: ApiConfig,
  sessionId: string,
): Promise<SessionAlignment> {
  return reviewJson<SessionAlignment>(
    config,
    `/app/api/sessions/${encodeURIComponent(sessionId)}/alignment`,
  );
}

export async function fetchSessionBinary(
  config: ApiConfig,
  path: string,
): Promise<Blob> {
  const response = await fetch(`${baseUrl(config)}${path}`, { headers: headers(config) });
  if (!response.ok) {
    throw await responseError(response);
  }
  return response.blob();
}

export async function checkSelection(
  config: ApiConfig,
  sessionId: string,
  startSample: number,
  endSample: number,
): Promise<SelectionCheck> {
  return reviewJson<SelectionCheck>(
    config,
    `/app/api/sessions/${encodeURIComponent(sessionId)}/check-selection`,
    jsonInit({ start_sample: startSample, end_sample: endSample }),
  );
}

export interface CreateGenerationsParams {
  sessionId: string;
  selection: string;
  variants: GenerationVariant[];
  boundaryDecisions: { start: BoundaryDecision; end: BoundaryDecision };
}

export async function createGenerations(
  config: ApiConfig,
  params: CreateGenerationsParams,
): Promise<GenerationVersion[]> {
  const body = await reviewJson<{ jobs: GenerationVersion[] }>(config, "/app/api/generations", {
    ...jsonInit({
      session_id: params.sessionId,
      selection: params.selection,
      variants: params.variants,
      boundary_decisions: params.boundaryDecisions,
    }),
  });
  return body.jobs;
}

export async function listGenerations(config: ApiConfig): Promise<GenerationVersion[]> {
  const body = await reviewJson<{ versions: GenerationVersion[] }>(
    config,
    "/app/api/generations",
  );
  return body.versions;
}

export async function abandonGeneration(
  config: ApiConfig,
  gid: string,
): Promise<GenerationVersion> {
  return reviewJson<GenerationVersion>(
    config,
    `/app/api/generations/${encodeURIComponent(gid)}/abandon`,
    { method: "POST" },
  );
}

export async function retryGeneration(
  config: ApiConfig,
  gid: string,
): Promise<GenerationVersion> {
  return reviewJson<GenerationVersion>(
    config,
    `/app/api/generations/${encodeURIComponent(gid)}/retry`,
    { method: "POST" },
  );
}

export async function keepSession(config: ApiConfig, sessionId: string): Promise<void> {
  await reviewJson(
    config,
    `/app/api/sessions/${encodeURIComponent(sessionId)}/keep`,
    { method: "POST" },
  );
}

export async function discardSession(
  config: ApiConfig,
  sessionId: string,
  force: boolean,
): Promise<void> {
  await reviewJson(
    config,
    `/app/api/sessions/${encodeURIComponent(sessionId)}/discard`,
    jsonInit({ force }),
  );
}

export async function recoverSession(
  config: ApiConfig,
  sessionId: string,
): Promise<SessionDetail> {
  return reviewJson<SessionDetail>(
    config,
    `/app/api/sessions/${encodeURIComponent(sessionId)}/recover`,
    { method: "POST" },
  );
}
