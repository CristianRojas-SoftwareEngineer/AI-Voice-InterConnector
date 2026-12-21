// Catálogo v1 de mensajes JSON del protocolo de sesión y de vídeo.
//
// Espejo exacto de `crates/avi-session/src/events.rs`: discriminante `type` en
// cada mensaje, valores cerrados de los enumerados y muestras como enteros que
// no superan `Number.MAX_SAFE_INTEGER`. Todo mensaje que no decodifica o
// supera ese rango es un error del cliente que se muestra sin cerrar la
// sesión: `decodeServerMessage` lanza `ProtocolDecodeError` y quien llama
// decide cómo avisar.

export type InputLanguage = "es" | "en";
export type OutputMode = "original" | "es" | "en";
export type TakeAction = "start" | "end";
export type OutputStatus = "complete" | "partial" | "omitted";
export type IncidentStage =
  | "segmentation"
  | "transcription"
  | "translation"
  | "synthesis";

// --- Mensajes del navegador al daemon (canal de sesión) ---

export interface SessionStartMessage {
  type: "session.start";
  v: number;
  token: string;
  input_language: InputLanguage;
  voice: string;
  mode: OutputMode;
  sample_rate: number;
}

export interface ModeRequestMessage {
  type: "mode.request";
  mode: OutputMode;
}

export interface TakeMarkMessage {
  type: "take.mark";
  action: TakeAction;
}

export interface OutputPlayedMessage {
  type: "output.played";
  segment_id: number;
  input_sample: number;
}

export interface SessionStopMessage {
  type: "session.stop";
}

export type ClientMessage =
  | SessionStartMessage
  | ModeRequestMessage
  | TakeMarkMessage
  | OutputPlayedMessage
  | SessionStopMessage;

// --- Mensajes del daemon al navegador (canal de sesión) ---

export interface SessionReadyMessage {
  type: "session.ready";
  session_id: string;
  v: number;
}

export interface ModeAppliedMessage {
  type: "mode.applied";
  mode: OutputMode;
  from_segment_id: number;
}

export interface SegmentClosedMessage {
  type: "segment.closed";
  segment_id: number;
  start_sample: number;
  end_sample: number;
  mode: OutputMode;
}

export interface OutputStartedMessage {
  type: "output.started";
  segment_id: number;
  mode: OutputMode;
}

export interface OutputEndedMessage {
  type: "output.ended";
  segment_id: number;
  status: OutputStatus;
}

export interface IncidentMessage {
  type: "incident";
  segment_id: number;
  stage: IncidentStage;
  reason: string;
}

export interface BacklogMessage {
  type: "backlog";
  pending_segments: number;
  oldest_wait_ms: number;
}

export interface SessionDrainingMessage {
  type: "session.draining";
}

export interface SessionEndedMessage {
  type: "session.ended";
  final_input_sample: number;
  emitted: number;
  omitted: number;
}

export interface ErrorMessage {
  type: "error";
  reason: string;
  message: string;
}

export type ServerMessage =
  | SessionReadyMessage
  | ModeAppliedMessage
  | SegmentClosedMessage
  | OutputStartedMessage
  | OutputEndedMessage
  | IncidentMessage
  | BacklogMessage
  | SessionDrainingMessage
  | SessionEndedMessage
  | ErrorMessage;

// --- Mensajes del canal de vídeo ---

export interface VideoStartMessage {
  type: "video.start";
  session_id: string;
  token: string;
  mime_type: string;
}

export interface VideoEndMessage {
  type: "video.end";
  last_seq: number;
}

export type VideoClientMessage = VideoStartMessage | VideoEndMessage;

export interface VideoAckMessage {
  type: "video.ack";
  seq: number;
}

/// Mensaje que no decodifica según el catálogo v1 o supera el rango seguro.
export class ProtocolDecodeError extends Error {
  readonly text: string;

  constructor(text: string, detail: string) {
    super(`Mensaje no válido según el catálogo v1: ${detail}`);
    this.name = "ProtocolDecodeError";
    this.text = text;
  }
}

export function encodeClientMessage(message: ClientMessage): string {
  return JSON.stringify(message);
}

export function encodeVideoClientMessage(message: VideoClientMessage): string {
  return JSON.stringify(message);
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function fail(text: string, detail: string): never {
  throw new ProtocolDecodeError(text, detail);
}

function asString(value: unknown, field: string, text: string): string {
  if (typeof value !== "string") {
    fail(text, `el campo '${field}' no es texto`);
  }
  return value as string;
}

function asSafeInt(value: unknown, field: string, text: string): number {
  if (
    typeof value !== "number" ||
    !Number.isInteger(value) ||
    Math.abs(value) > Number.MAX_SAFE_INTEGER
  ) {
    fail(text, `el campo '${field}' no es un entero dentro del rango seguro`);
  }
  return value as number;
}

function asEnum<T extends string>(
  value: unknown,
  allowed: readonly T[],
  field: string,
  text: string,
): T {
  if (typeof value !== "string" || !allowed.includes(value as T)) {
    fail(text, `el campo '${field}' no es uno de ${allowed.join(", ")}`);
  }
  return value as T;
}

const INPUT_LANGUAGES: readonly InputLanguage[] = ["es", "en"];
const OUTPUT_MODES: readonly OutputMode[] = ["original", "es", "en"];
const TAKE_ACTIONS: readonly TakeAction[] = ["start", "end"];
const OUTPUT_STATUSES: readonly OutputStatus[] = ["complete", "partial", "omitted"];
const INCIDENT_STAGES: readonly IncidentStage[] = [
  "segmentation",
  "transcription",
  "translation",
  "synthesis",
];

/// Interpreta un mensaje del daemon en el canal de sesión. Lanza
/// `ProtocolDecodeError` si no cumple el catálogo; quien llama muestra el
/// error sin cerrar la sesión.
export function decodeServerMessage(text: string): ServerMessage {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    fail(text, "no es JSON válido");
  }
  if (!isRecord(parsed)) {
    fail(text, "el mensaje no es un objeto JSON");
  }
  const record = parsed;
  switch (record.type) {
    case "session.ready":
      return {
        type: "session.ready",
        session_id: asString(record.session_id, "session_id", text),
        v: asSafeInt(record.v, "v", text),
      };
    case "mode.applied":
      return {
        type: "mode.applied",
        mode: asEnum(record.mode, OUTPUT_MODES, "mode", text),
        from_segment_id: asSafeInt(record.from_segment_id, "from_segment_id", text),
      };
    case "segment.closed":
      return {
        type: "segment.closed",
        segment_id: asSafeInt(record.segment_id, "segment_id", text),
        start_sample: asSafeInt(record.start_sample, "start_sample", text),
        end_sample: asSafeInt(record.end_sample, "end_sample", text),
        mode: asEnum(record.mode, OUTPUT_MODES, "mode", text),
      };
    case "output.started":
      return {
        type: "output.started",
        segment_id: asSafeInt(record.segment_id, "segment_id", text),
        mode: asEnum(record.mode, OUTPUT_MODES, "mode", text),
      };
    case "output.ended":
      return {
        type: "output.ended",
        segment_id: asSafeInt(record.segment_id, "segment_id", text),
        status: asEnum(record.status, OUTPUT_STATUSES, "status", text),
      };
    case "incident":
      return {
        type: "incident",
        segment_id: asSafeInt(record.segment_id, "segment_id", text),
        stage: asEnum(record.stage, INCIDENT_STAGES, "stage", text),
        reason: asString(record.reason, "reason", text),
      };
    case "backlog":
      return {
        type: "backlog",
        pending_segments: asSafeInt(record.pending_segments, "pending_segments", text),
        oldest_wait_ms: asSafeInt(record.oldest_wait_ms, "oldest_wait_ms", text),
      };
    case "session.draining":
      return { type: "session.draining" };
    case "session.ended":
      return {
        type: "session.ended",
        final_input_sample: asSafeInt(record.final_input_sample, "final_input_sample", text),
        emitted: asSafeInt(record.emitted, "emitted", text),
        omitted: asSafeInt(record.omitted, "omitted", text),
      };
    case "error":
      return {
        type: "error",
        reason: asString(record.reason, "reason", text),
        message: asString(record.message, "message", text),
      };
    default:
      fail(text, `tipo de mensaje desconocido '${String(record.type)}'`);
  }
}

/// Interpreta un mensaje del daemon en el canal de vídeo (`video.ack`).
export function decodeVideoServerMessage(text: string): VideoAckMessage {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    fail(text, "no es JSON válido");
  }
  if (!isRecord(parsed) || parsed.type !== "video.ack") {
    fail(text, "el mensaje no es un video.ack");
  }
  return {
    type: "video.ack",
    seq: asSafeInt(parsed.seq, "seq", text),
  };
}

// Los catálogos cerrados se reexportan para quien los necesite (pruebas).
export const CATALOG = {
  inputLanguages: INPUT_LANGUAGES,
  outputModes: OUTPUT_MODES,
  takeActions: TAKE_ACTIONS,
  outputStatuses: OUTPUT_STATUSES,
  incidentStages: INCIDENT_STAGES,
} as const;
