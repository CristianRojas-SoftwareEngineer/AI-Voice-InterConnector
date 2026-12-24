// Pantalla de preparación: elegir o crear la voz, fijar el idioma de entrada
// y el modo inicial, y comprobar el navegador antes de la sesión.
//
// La voz propia se crea grabando una muestra por micrófono (decodificada,
// reducida a mono de 48 kHz y recodificada a WAV PCM16) o subiendo un archivo
// de audio tal cual; en los dos casos el servicio le quita el ruido. Abajo se
// listan las sesiones guardadas para reabrirlas en revisión, recuperándolas
// antes si quedaron interrumpidas; el botón de inicio entrega la elección a la
// pantalla de captura sin abrir dispositivos todavía.

import { useEffect, useRef, useState } from "preact/hooks";
import type { CaptureParams } from "../audio/capture";
import { UNPROCESSED_AUDIO, useDevicePermission } from "../audio/devices";
import { encodeWavPcm16Mono } from "../audio/pcm";
import {
  ApiError,
  cloneVoice,
  listSessions,
  listVoices,
  recoverSession,
  type ApiConfig,
  type SessionSummary,
} from "../protocol/api";
import { checkBrowserSupport } from "../protocol/browser";
import type { InputLanguage, OutputMode } from "../protocol/messages";
import { DeviceHelp } from "../ui/DeviceHelp";
import { Dialog } from "../ui/Dialog";
import { errorText, formatDate, LANGUAGE_LABELS, MODE_LABELS } from "../ui/format";

interface PrepareProps {
  config: ApiConfig;
  onStart: (params: CaptureParams) => void;
  onOpenSession?: (sessionId: string) => void;
}

const RECORD_MAX_MS = 30_000;
/** La frecuencia a la que el servicio limpia la muestra. */
const SAMPLE_RATE = 48_000;
const ACCEPTED_AUDIO = ".wav,.flac,.mp3,.ogg,.m4a,audio/*";

/** Sesiones que se pueden abrir: las que aún se preparan se esperan en revisión. */
const LISTED_STATUS: Record<string, string> = {
  finalized: "",
  draining: ", preparándose",
  recoverable: ", interrumpida",
};

const MODE_HINTS: Record<OutputMode, string> = {
  original: "Tu voz, sin doblar",
  es: "Con la voz elegida",
  en: "Con la voz elegida",
};

/** Muestra grabada como WAV mono de 48 kHz; el navegador promedia los canales. */
async function sampleToWav(recorded: Blob): Promise<ArrayBuffer> {
  // Un contexto sin salida decodifica ya a la frecuencia pedida.
  const decoder = new OfflineAudioContext(1, 1, SAMPLE_RATE);
  const decoded = await decoder.decodeAudioData(await recorded.arrayBuffer());
  const offline = new OfflineAudioContext(1, decoded.length, SAMPLE_RATE);
  const source = offline.createBufferSource();
  source.buffer = decoded;
  source.connect(offline.destination);
  source.start();
  const rendered = await offline.startRendering();
  return encodeWavPcm16Mono(rendered.getChannelData(0), SAMPLE_RATE);
}

/** Voces del desplegable: la de fábrica, siempre la primera. */
async function loadVoices(config: ApiConfig): Promise<string[]> {
  const names = await listVoices(config);
  return ["default", ...names.filter((name) => name !== "default")];
}

function browserEnvironment() {
  const nav = navigator as Navigator & {
    userAgentData?: { brands?: Array<{ brand: string; version: string }> };
  };
  return {
    userAgentDataBrands: nav.userAgentData?.brands ?? null,
    userAgent: nav.userAgent,
    hasMediaRecorder: "MediaRecorder" in window,
    hasAudioWorklet: "AudioWorklet" in window,
    hasGetOutputTimestamp:
      typeof AudioContext !== "undefined" &&
      "getOutputTimestamp" in AudioContext.prototype,
  };
}

type Phase = "idle" | "recording" | "processing" | "cloning";

export function Prepare({ config, onStart, onOpenSession }: PrepareProps) {
  const [savedSessions, setSavedSessions] = useState<SessionSummary[] | null>(null);
  const [sessionsFailed, setSessionsFailed] = useState(false);
  const [recovering, setRecovering] = useState<string | null>(null);
  const [recoverError, setRecoverError] = useState<{ id: string; message: string } | null>(null);
  const [createdVoice, setCreatedVoice] = useState("");
  const [voices, setVoices] = useState<string[]>(["default"]);
  const [selectedVoice, setSelectedVoice] = useState("default");
  const [newName, setNewName] = useState("");
  const [inputLanguage, setInputLanguage] = useState<InputLanguage>("es");
  const [mode, setMode] = useState<OutputMode>("es");
  const [modeTouched, setModeTouched] = useState(false);
  const [browserOk, setBrowserOk] = useState(true);
  const [browserMessage, setBrowserMessage] = useState("");
  const [phase, setPhase] = useState<Phase>("idle");
  const [errorMessage, setErrorMessage] = useState("");
  const [forcePrompt, setForcePrompt] = useState<{
    name: string;
    audio: ArrayBuffer;
  } | null>(null);

  const permission = useDevicePermission();

  const recorderRef = useRef<MediaRecorder | null>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const chunksRef = useRef<Blob[]>([]);
  const stopTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    const check = checkBrowserSupport(browserEnvironment());
    setBrowserOk(check.ok);
    setBrowserMessage(check.message);
    loadVoices(config).then(setVoices, () => {
      // Sin lista legible se conserva `default`; la preparación no se bloquea.
    });
    listSessions(config)
      .then((sessions) =>
        setSavedSessions(
          sessions
            .filter((session) => session.status in LISTED_STATUS)
            .sort((a, b) => b.created_at.localeCompare(a.created_at)),
        ),
      )
      .catch(() => {
        // No bloquea el inicio de una sesión nueva: solo se informa en la lista.
        setSessionsFailed(true);
      });
  }, [config]);

  const changeLanguage = (language: InputLanguage) => {
    setInputLanguage(language);
    if (!modeTouched) {
      setMode(language);
    }
  };

  const changeMode = (next: OutputMode) => {
    setModeTouched(true);
    setMode(next);
  };

  const releaseRecording = () => {
    if (stopTimerRef.current !== null) {
      clearTimeout(stopTimerRef.current);
      stopTimerRef.current = null;
    }
    streamRef.current?.getTracks().forEach((track) => track.stop());
    streamRef.current = null;
    recorderRef.current = null;
    chunksRef.current = [];
  };

  const runClone = async (name: string, audio: ArrayBuffer, force: boolean) => {
    setPhase("cloning");
    setErrorMessage("");
    setCreatedVoice("");
    try {
      await cloneVoice(config, { name, audio, force });
      setForcePrompt(null);
      setPhase("idle");
      setSelectedVoice(name);
      setCreatedVoice(name);
      setNewName("");
      loadVoices(config).then(setVoices, () => {
        // La voz quedó creada; la lista se refresca en el próximo montaje.
      });
    } catch (error) {
      setPhase("idle");
      if (error instanceof ApiError && error.reason === "voice_exists" && !force) {
        setForcePrompt({ name, audio });
        return;
      }
      setErrorMessage(errorText(error));
    }
  };

  const submitByMicrophone = async () => {
    const name = newName.trim();
    if (!name) {
      setErrorMessage("Escribe un nombre para la voz nueva antes de grabar la muestra.");
      return;
    }
    let stream: MediaStream;
    try {
      stream = await navigator.mediaDevices.getUserMedia({ audio: UNPROCESSED_AUDIO });
    } catch {
      setErrorMessage(
        "No se pudo abrir el micrófono; concede el permiso de micrófono y vuelve a intentarlo.",
      );
      setPhase("idle");
      return;
    }
    setErrorMessage("");
    chunksRef.current = [];
    streamRef.current = stream;
    const recorder = new MediaRecorder(stream);
    recorderRef.current = recorder;
    recorder.ondataavailable = (event) => {
      if (event.data.size > 0) chunksRef.current.push(event.data);
    };
    recorder.onstop = () => {
      void finishMicrophoneRecording(name);
    };
    recorder.start();
    setPhase("recording");
    stopTimerRef.current = setTimeout(() => {
      if (recorderRef.current?.state === "recording") {
        recorderRef.current.stop();
      }
    }, RECORD_MAX_MS);
  };

  const finishMicrophoneRecording = async (name: string) => {
    const chunks = chunksRef.current;
    releaseRecording();
    setPhase("processing");
    try {
      await runClone(name, await sampleToWav(new Blob(chunks)), false);
    } catch {
      setPhase("idle");
      setErrorMessage("No se pudo procesar la grabación de la muestra; inténtalo de nuevo.");
    }
  };

  const stopMicrophone = () => {
    if (recorderRef.current?.state === "recording") {
      recorderRef.current.stop();
    } else {
      releaseRecording();
      setPhase("idle");
    }
  };

  const submitByUpload = async (file: File | null) => {
    if (!file) return;
    const name = newName.trim();
    if (!name) {
      setErrorMessage("Escribe un nombre para la voz nueva antes de subir la muestra.");
      return;
    }
    const audio = await file.arrayBuffer();
    await runClone(name, audio, false);
  };

  // Una sesión interrumpida no tiene aún su vídeo: se recupera antes de abrirla.
  const openSession = async (session: SessionSummary) => {
    if (session.status === "recoverable") {
      setRecoverError(null);
      setRecovering(session.id);
      try {
        await recoverSession(config, session.id);
      } catch (error) {
        setRecoverError({ id: session.id, message: errorText(error) });
        return;
      } finally {
        setRecovering(null);
      }
    }
    onOpenSession?.(session.id);
  };

  const startSession = () => {
    onStart({ voice: selectedVoice, inputLanguage, mode });
  };

  const cloning = phase === "processing" || phase === "cloning";

  return (
    <section class="screen" data-screen="prepare">
      <div class="screen-head">
        <div>
          <h1>Prepara tu sesión</h1>
          <p class="muted">
            Usa audífonos: si la voz doblada sale por los altavoces, el micrófono la volverá a captar.
          </p>
        </div>
      </div>

      {!browserOk && (
        <p role="alert" class="notice error">
          {browserMessage}
        </p>
      )}

      {browserOk && permission?.state === "denied" && (
        <DeviceHelp
          problem="blocked"
          blocked={permission.blocked}
          afterwards="Vuelve aquí: este aviso desaparecerá."
        />
      )}

      <div class="columns columns-prepare">
        <div class="panel divided">
          <div>
          <fieldset>
            <legend>
              <h2>¿En qué idioma vas a hablar?</h2>
            </legend>
            <div class="choices">
              {(["es", "en"] as InputLanguage[]).map((value) => (
                <label key={value} class="choice">
                  <input
                    type="radio"
                    name="input-language"
                    checked={inputLanguage === value}
                    onChange={() => changeLanguage(value)}
                  />
                  <strong>{LANGUAGE_LABELS[value]}</strong>
                </label>
              ))}
            </div>
          </fieldset>
          </div>

          <div>
          <fieldset>
            <legend>
              <h2>¿Qué quieres oír?</h2>
            </legend>
            <p class="muted small">Puedes cambiarlo durante la sesión.</p>
            <div class="choices">
              {(["es", "en", "original"] as OutputMode[]).map((value) => (
                <label key={value} class="choice">
                  <input
                    type="radio"
                    name="output-mode"
                    checked={mode === value}
                    onChange={() => changeMode(value)}
                  />
                  <span>
                    <strong>{MODE_LABELS[value]}</strong>
                    <span class="muted small">{MODE_HINTS[value]}</span>
                  </span>
                </label>
              ))}
            </div>
          </fieldset>
          </div>

          <div class="stack">
            <label class="field">
              <h2>Voz del doblaje</h2>
              <select
                value={selectedVoice}
                onChange={(event) => setSelectedVoice((event.target as HTMLSelectElement).value)}
              >
                {voices.map((name) => (
                  <option key={name} value={name}>
                    {name === "default" ? "Predeterminada" : name}
                  </option>
                ))}
              </select>
            </label>
            {createdVoice && (
              <p role="status" class="notice success">
                La voz «{createdVoice}» está lista y seleccionada.
              </p>
            )}

            <details>
              <summary>Crear una voz propia</summary>
              <div class="stack">
                <label class="field">
                  Nombre de la voz
                  <input
                    type="text"
                    value={newName}
                    placeholder="mi_voz"
                    disabled={phase !== "idle"}
                    onInput={(event) => setNewName((event.target as HTMLInputElement).value)}
                  />
                </label>
                <p class="muted small">
                  Graba hasta 30 segundos hablando con naturalidad, o sube un archivo WAV, FLAC,
                  MP3, Ogg o M4A.
                </p>
                <div class="row">
                  {phase === "recording" ? (
                    <button type="button" class="stop" onClick={stopMicrophone}>
                      Terminar y crear la voz
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={phase !== "idle"}
                      onClick={() => void submitByMicrophone()}
                    >
                      Grabar muestra
                    </button>
                  )}
                  <label class="file-button">
                    <input
                      type="file"
                      accept={ACCEPTED_AUDIO}
                      disabled={phase !== "idle"}
                      onChange={(event) => {
                        const input = event.target as HTMLInputElement;
                        void submitByUpload(input.files?.[0] ?? null).finally(() => {
                          input.value = "";
                        });
                      }}
                    />
                    <span>Subir archivo</span>
                  </label>
                </div>
                {phase === "recording" && <p role="status">Grabando la muestra…</p>}
                {cloning && (
                  <p role="status" class="busy">
                    {phase === "processing"
                      ? "Procesando la grabación…"
                      : "Creando la voz. Puede tardar unos minutos."}
                  </p>
                )}
                {errorMessage && (
                  <p role="alert" class="notice error">
                    {errorMessage}
                  </p>
                )}
              </div>
            </details>
          </div>

          <div class="stack-tight">
            <button
              type="button"
              class="primary wide"
              data-testid="prepare-start"
              disabled={!browserOk || phase !== "idle"}
              onClick={startSession}
            >
              Empezar la sesión
            </button>
            <p class="muted small">
              {permission?.state === "granted"
                ? "Todo queda en este equipo."
                : "El navegador te pedirá usar la cámara y el micrófono: elige «Permitir». Todo queda en este equipo."}
            </p>
          </div>
        </div>

        <section class="stack-tight" data-testid="saved-sessions" aria-labelledby="saved-title">
          <h2 id="saved-title">Sesiones guardadas</h2>
          {sessionsFailed ? (
            <p class="notice error">
              No se pudieron leer las sesiones. Recarga la página para reintentarlo.
            </p>
          ) : savedSessions === null ? (
            <p class="busy muted">Cargando las sesiones…</p>
          ) : savedSessions.length === 0 ? (
            <p class="muted">
              Aquí aparecerán las sesiones que grabes, para volver a revisarlas y exportarlas.
            </p>
          ) : (
            <ul class="list">
              {savedSessions.map((session) => (
                <li key={session.id}>
                  <div>
                    <strong>{formatDate(session.created_at)}</strong>
                    <p class="muted small">
                      {LANGUAGE_LABELS[session.input_language] ?? session.input_language}
                      {session.keep ? ", conservada" : ""}
                      {LISTED_STATUS[session.status]}
                    </p>
                    {recoverError?.id === session.id && (
                      <p role="alert" class="notice error">
                        {recoverError.message}
                      </p>
                    )}
                  </div>
                  <button
                    type="button"
                    class="compact"
                    data-testid={`open-session-${session.id}`}
                    aria-label={`Revisar la sesión del ${formatDate(session.created_at)}`}
                    disabled={recovering !== null}
                    onClick={() => void openSession(session)}
                  >
                    {recovering === session.id ? "Recuperando…" : "Revisar"}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>

      {forcePrompt && (
        <Dialog title="Sustituir la voz" onCancel={() => setForcePrompt(null)}>
          <p>Ya existe una voz llamada «{forcePrompt.name}». La muestra nueva la reemplazará.</p>
          <div class="dialog-actions">
            <button type="button" onClick={() => setForcePrompt(null)}>
              Cancelar
            </button>
            <button
              type="button"
              class="primary"
              data-testid="clone-force-confirm"
              onClick={() => {
                const prompt = forcePrompt;
                setForcePrompt(null);
                void runClone(prompt.name, prompt.audio, true);
              }}
            >
              Sustituir
            </button>
          </div>
        </Dialog>
      )}
    </section>
  );
}
