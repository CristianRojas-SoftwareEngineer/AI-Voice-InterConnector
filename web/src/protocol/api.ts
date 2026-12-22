// Cliente HTTP de `/app/api/voices`: lista de voces y clonación por POST con
// el cuerpo de audio en binario, `name` en la consulta y la cabecera
// `x-avi-token` que exige el router gráfico. El clonado responde un flujo
// NDJSON de etapas hasta su evento terminal (`result` o `error`); los
// errores previos al flujo llegan como JSON con `reason`.

export interface ApiConfig {
  token: string;
  port: string;
}

/// Error tipado con el `reason` del contrato, ya traducido a mensaje en
/// español cuando existe una traducción conocida.
export class VoiceApiError extends Error {
  readonly reason: string;

  constructor(reason: string, message: string) {
    super(message);
    this.name = "VoiceApiError";
    this.reason = reason;
  }
}

const REASON_MESSAGES: Record<string, string> = {
  engines_reserved:
    "Los motores están ocupados por otra operación; espera a que termine e inténtalo de nuevo.",
  model_missing: "Falta un modelo necesario en este equipo; aprovisiona los modelos y reintenta.",
  voice_not_found: "La voz seleccionada ya no existe.",
  voice_exists: "Ya existe una voz con ese nombre; confirma si quieres reemplazarla.",
  invalid_voice_name: "El nombre de la voz no es válido; revisa los caracteres permitidos.",
  cannot_clone_default: "La voz `default` es de fábrica y no se puede clonar encima.",
  invalid_audio: "El archivo de audio no se pudo leer como WAV, FLAC, MP3, Ogg Vorbis o M4A.",
  audio_too_long: "La muestra de voz dura demasiado; graba o sube una muestra más corta.",
  voice_list_failed: "No se pudo leer la lista de voces del servidor local.",
  voice_clone_failed: "El clonado de la voz falló; inténtalo de nuevo.",
};

/// Mensaje en español para un motivo del contrato; para los desconocidos
/// conserva el mensaje que trajo el servidor.
export function voiceErrorMessage(reason: string, fallback: string): string {
  return REASON_MESSAGES[reason] ?? fallback;
}

function baseUrl(config: ApiConfig): string {
  const host = typeof location !== "undefined" ? location.hostname : "127.0.0.1";
  return `http://${host}:${config.port}`;
}

function headers(config: ApiConfig): Record<string, string> {
  return { "x-avi-token": config.token };
}

async function errorFromResponse(response: Response): Promise<VoiceApiError> {
  let reason = "io_error";
  let message = `El servidor local respondió ${response.status}.`;
  try {
    const body = (await response.json()) as { reason?: unknown; message?: unknown };
    if (typeof body.reason === "string") reason = body.reason;
    if (typeof body.message === "string") message = body.message;
  } catch {
    // Sin JSON legible se conserva el mensaje genérico con el código HTTP.
  }
  return new VoiceApiError(reason, voiceErrorMessage(reason, message));
}

/// Lista los nombres de las voces disponibles, incluida `default` cuando el
/// almacén la declara.
export async function listVoices(
  config: ApiConfig,
  fetchFn: typeof fetch = fetch,
): Promise<string[]> {
  const response = await fetchFn(`${baseUrl(config)}/app/api/voices`, {
    headers: headers(config),
  });
  if (!response.ok) {
    throw await errorFromResponse(response);
  }
  const body = (await response.json()) as { voices?: unknown };
  if (!Array.isArray(body.voices)) {
    throw new VoiceApiError(
      "voice_list_failed",
      voiceErrorMessage("voice_list_failed", "La respuesta de la lista de voces no fue válida."),
    );
  }
  return body.voices.filter((name): name is string => typeof name === "string");
}

export interface CloneVoiceParams {
  name: string;
  audio: Uint8Array | ArrayBuffer;
  force?: boolean;
  onStage?: (stage: string) => void;
}

export interface CloneVoiceResult {
  name: string;
  speech: string;
}

/// Clona una voz desde el audio dado. Consume el flujo NDJSON avisando cada
/// etapa con `onStage`; resuelve con el evento `result` y rechaza con
/// `VoiceApiError` ante el evento `error` del flujo o ante un error previo.
export async function cloneVoice(
  config: ApiConfig,
  params: CloneVoiceParams,
  fetchFn: typeof fetch = fetch,
): Promise<CloneVoiceResult> {
  const query = new URLSearchParams({ name: params.name });
  if (params.force) {
    query.set("force", "true");
  }
  const body =
    params.audio instanceof Uint8Array
      ? new Uint8Array(params.audio)
      : new Uint8Array(params.audio);
  const response = await fetchFn(`${baseUrl(config)}/app/api/voices?${query.toString()}`, {
    method: "POST",
    headers: headers(config),
    body,
  });
  if (!response.ok || !response.body) {
    throw await errorFromResponse(response);
  }

  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let buffer = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true });
    let newline = buffer.indexOf("\n");
    while (newline >= 0) {
      const line = buffer.slice(0, newline);
      buffer = buffer.slice(newline + 1);
      const outcome = handleCloneLine(line, params.onStage);
      if (outcome) return outcome;
      newline = buffer.indexOf("\n");
    }
  }
  const tail = buffer.trim();
  if (tail) {
    const outcome = handleCloneLine(tail, params.onStage);
    if (outcome) return outcome;
  }
  throw new VoiceApiError(
    "voice_clone_failed",
    voiceErrorMessage("voice_clone_failed", "El flujo de clonado terminó sin resultado."),
  );
}

function handleCloneLine(
  line: string,
  onStage?: (stage: string) => void,
): CloneVoiceResult | null {
  const trimmed = line.trim();
  if (!trimmed) return null;
  let event: Record<string, unknown>;
  try {
    event = JSON.parse(trimmed) as Record<string, unknown>;
  } catch {
    return null;
  }
  if (event.event === "progress" || event.event === "heartbeat") {
    if (typeof event.stage === "string") {
      onStage?.(event.stage);
    }
    return null;
  }
  if (event.event === "result") {
    return {
      name: typeof event.name === "string" ? event.name : "",
      speech: typeof event.speech === "string" ? event.speech : "",
    };
  }
  if (event.event === "error") {
    const reason = typeof event.reason === "string" ? event.reason : "voice_clone_failed";
    const message =
      typeof event.message === "string"
        ? event.message
        : "El clonado de la voz falló; inténtalo de nuevo.";
    throw new VoiceApiError(reason, voiceErrorMessage(reason, message));
  }
  return null;
}

// ─── Revisión y generaciones ─────────────────────────────────────────────

/// Error de las rutas de revisión, con el código HTTP y el `reason` recibidos.
export class ReviewApiError extends Error {
  readonly status: number;
  readonly reason: string;

  constructor(status: number, reason: string, message: string) {
    super(message);
    this.name = "ReviewApiError";
    this.status = status;
    this.reason = reason;
  }
}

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
  variant: GenerationVariant | string;
  selection: string;
  status: GenerationStatus | string;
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

async function reviewError(response: Response): Promise<ReviewApiError> {
  let reason = "io_error";
  let message = `El servidor local respondió ${response.status}.`;
  try {
    const body = (await response.json()) as { reason?: unknown; message?: unknown };
    if (typeof body.reason === "string") reason = body.reason;
    if (typeof body.message === "string") message = body.message;
  } catch {
    // Sin JSON legible se conserva el mensaje genérico con el código HTTP.
  }
  return new ReviewApiError(response.status, reason, message);
}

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
    throw await reviewError(response);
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
  return body.sessions ?? [];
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
    throw await reviewError(response);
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
  return body.jobs ?? [];
}

export async function listGenerations(config: ApiConfig): Promise<GenerationVersion[]> {
  const body = await reviewJson<{ versions: GenerationVersion[] }>(
    config,
    "/app/api/generations",
  );
  return body.versions ?? [];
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
