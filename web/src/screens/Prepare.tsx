// Pantalla de preparación: elegir o crear la voz, fijar el idioma de entrada
// y el modo inicial, y comprobar el navegador antes de la sesión.
//
// La voz propia se crea grabando una muestra por micrófono (decodificada,
// reducida a mono de 16 kHz y recodificada a WAV PCM16) o subiendo un archivo
// de audio tal cual. Abajo se listan las sesiones guardadas para reabrirlas
// en revisión; el botón de inicio entrega la elección a la pantalla de
// captura sin abrir dispositivos todavía.

import { useEffect, useRef, useState } from "preact/hooks";
import {
  cloneVoice,
  listSessions,
  listVoices,
  VoiceApiError,
  type ApiConfig,
  type SessionSummary,
} from "../protocol/api";
import { checkBrowserSupport } from "../protocol/browser";
import type { InputLanguage, OutputMode } from "../protocol/messages";

export interface PrepareParams {
  voice: string;
  inputLanguage: InputLanguage;
  mode: OutputMode;
}

interface PrepareProps {
  config: ApiConfig;
  onStart: (params: PrepareParams) => void;
  onOpenSession?: (sessionId: string) => void;
}

const RECORD_MAX_MS = 30_000;
const ACCEPTED_AUDIO = ".wav,.flac,.mp3,.ogg,.m4a,audio/*";

const MODE_LABELS: Record<OutputMode, string> = {
  original: "Original",
  es: "Español",
  en: "Inglés",
};

/** Codifica muestras en coma flotante a WAV PCM16 mono. */
export function encodeWavPcm16Mono(samples: Float32Array, sampleRate: number): ArrayBuffer {
  const buffer = new ArrayBuffer(44 + samples.length * 2);
  const view = new DataView(buffer);
  const writeText = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
  };
  writeText(0, "RIFF");
  view.setUint32(4, 36 + samples.length * 2, true);
  writeText(8, "WAVE");
  writeText(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true);
  view.setUint16(22, 1, true);
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeText(36, "data");
  view.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) {
    const clamped = Math.max(-1, Math.min(1, samples[i]));
    view.setInt16(44 + i * 2, Math.round(clamped * 32767), true);
  }
  return buffer;
}

/** Reduce el audio decodificado a mono de 16 kHz promediando los canales. */
async function downmixToMono16k(decoded: AudioBuffer): Promise<Float32Array> {
  const channels = decoded.numberOfChannels;
  const mono = new Float32Array(decoded.length);
  for (let channel = 0; channel < channels; channel++) {
    const data = decoded.getChannelData(channel);
    for (let i = 0; i < decoded.length; i++) {
      mono[i] += data[i] / channels;
    }
  }
  const targetLength = Math.max(
    1,
    Math.ceil((decoded.length * 16000) / decoded.sampleRate),
  );
  const offline = new OfflineAudioContext(1, targetLength, 16000);
  const buffer = offline.createBuffer(1, mono.length, decoded.sampleRate);
  buffer.copyToChannel(mono, 0);
  const source = offline.createBufferSource();
  source.buffer = buffer;
  source.connect(offline.destination);
  source.start();
  const rendered = await offline.startRendering();
  return rendered.getChannelData(0).slice();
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

type Phase = "reposo" | "grabando" | "procesando" | "clonando";

export function Prepare({ config, onStart, onOpenSession }: PrepareProps) {
  const [savedSessions, setSavedSessions] = useState<SessionSummary[]>([]);
  const [voices, setVoices] = useState<string[]>(["default"]);
  const [selectedVoice, setSelectedVoice] = useState("default");
  const [newName, setNewName] = useState("");
  const [inputLanguage, setInputLanguage] = useState<InputLanguage>("es");
  const [mode, setMode] = useState<OutputMode>("es");
  const [modeTouched, setModeTouched] = useState(false);
  const [browserOk, setBrowserOk] = useState(true);
  const [browserMessage, setBrowserMessage] = useState("");
  const [phase, setPhase] = useState<Phase>("reposo");
  const [stages, setStages] = useState<string[]>([]);
  const [errorMessage, setErrorMessage] = useState("");
  const [forcePrompt, setForcePrompt] = useState<{
    name: string;
    audio: ArrayBuffer;
  } | null>(null);

  const recorderRef = useRef<MediaRecorder | null>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const chunksRef = useRef<Blob[]>([]);
  const stopTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    const check = checkBrowserSupport(browserEnvironment());
    setBrowserOk(check.ok);
    setBrowserMessage(check.message);
    listVoices(config)
      .then((names) => {
        const merged = ["default", ...names.filter((n) => n !== "default")];
        setVoices(merged);
      })
      .catch(() => {
        // Sin lista legible se conserva `default`; la preparación no se bloquea.
      });
    listSessions(config)
      .then((sessions) =>
        setSavedSessions(
          sessions.filter(
            (session) => session.status === "finalized" || session.status === "recoverable",
          ),
        ),
      )
      .catch(() => {
        // Sin sesiones legibles la sección queda vacía; no bloquea el inicio.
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
    setPhase("clonando");
    setErrorMessage("");
    setStages([]);
    try {
      await cloneVoice(config, {
        name,
        audio,
        force,
        onStage: (stage) => {
          setStages((prev) => (prev[prev.length - 1] === stage ? prev : [...prev, stage]));
        },
      });
      setForcePrompt(null);
      setPhase("reposo");
      setSelectedVoice(name);
      try {
        const names = await listVoices(config);
        setVoices(["default", ...names.filter((n) => n !== "default")]);
      } catch {
        // La voz quedó creada; la lista se refresca en el próximo montaje.
      }
    } catch (error) {
      setPhase("reposo");
      if (error instanceof VoiceApiError && error.reason === "voice_exists" && !force) {
        setForcePrompt({ name, audio });
        return;
      }
      setErrorMessage(
        error instanceof Error ? error.message : "El clonado de la voz falló.",
      );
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
      stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    } catch {
      setErrorMessage(
        "No se pudo abrir el micrófono; concede el permiso de micrófono y vuelve a intentarlo.",
      );
      setPhase("reposo");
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
    setPhase("grabando");
    stopTimerRef.current = setTimeout(() => {
      if (recorderRef.current?.state === "recording") {
        recorderRef.current.stop();
      }
    }, RECORD_MAX_MS);
  };

  const finishMicrophoneRecording = async (name: string) => {
    const chunks = chunksRef.current;
    releaseRecording();
    setPhase("procesando");
    try {
      const blob = new Blob(chunks);
      const audioData = await blob.arrayBuffer();
      const decoded = await new AudioContext().decodeAudioData(audioData.slice(0));
      const mono = await downmixToMono16k(decoded);
      const wav = encodeWavPcm16Mono(mono, 16000);
      await runClone(name, wav, false);
    } catch {
      setPhase("reposo");
      setErrorMessage("No se pudo procesar la grabación de la muestra; inténtalo de nuevo.");
    }
  };

  const stopMicrophone = () => {
    if (recorderRef.current?.state === "recording") {
      recorderRef.current.stop();
    } else {
      releaseRecording();
      setPhase("reposo");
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

  const startSession = () => {
    onStart({ voice: selectedVoice, inputLanguage, mode });
  };

  return (
    <section>
      <h1>Preparación</h1>

      {!browserOk && (
        <p role="alert" class="aviso-bloqueo">
          {browserMessage}
        </p>
      )}

      <label>
        Voz para la sesión
        <select
          value={selectedVoice}
          onChange={(event) => setSelectedVoice((event.target as HTMLSelectElement).value)}
        >
          {voices.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
      </label>

      <fieldset>
        <legend>Crear una voz propia</legend>
        <label>
          Nombre de la voz
          <input
            type="text"
            value={newName}
            placeholder="Mi voz"
            onInput={(event) => setNewName((event.target as HTMLInputElement).value)}
          />
        </label>
        {phase === "grabando" ? (
          <button type="button" onClick={stopMicrophone}>
            Parar grabación y clonar
          </button>
        ) : (
          <button
            type="button"
            disabled={phase !== "reposo"}
            onClick={() => void submitByMicrophone()}
          >
            Grabar muestra por micrófono
          </button>
        )}
        <label>
          o subir un archivo de audio
          <input
            type="file"
            accept={ACCEPTED_AUDIO}
            disabled={phase !== "reposo"}
            onChange={(event) => {
              const input = event.target as HTMLInputElement;
              void submitByUpload(input.files?.[0] ?? null);
            }}
          />
        </label>
        {(phase === "procesando" || phase === "clonando") && (
          <p aria-live="polite">
            {phase === "procesando"
              ? "Procesando la grabación…"
              : "Clonando la voz…"}
          </p>
        )}
        {stages.length > 0 && (
          <ul aria-label="Etapas del clonado">
            {stages.map((stage, index) => (
              <li key={`${stage}-${index}`}>{stage}</li>
            ))}
          </ul>
        )}
      </fieldset>

      {forcePrompt && (
        <div role="dialog" aria-label="Confirmar sustitución de la voz">
          <p>
            Ya existe una voz llamada «{forcePrompt.name}». ¿Quieres sustituirla por la
            nueva muestra?
          </p>
          <button
            type="button"
            data-testid="clone-force-confirm"
            onClick={() => {
              const prompt = forcePrompt;
              setForcePrompt(null);
              void runClone(prompt.name, prompt.audio, true);
            }}
          >
            Aceptar
          </button>
          <button type="button" onClick={() => setForcePrompt(null)}>
            Cancelar
          </button>
        </div>
      )}

      <label>
        Idioma en que vas a hablar
        <select
          value={inputLanguage}
          onChange={(event) =>
            changeLanguage((event.target as HTMLSelectElement).value as InputLanguage)
          }
        >
          <option value="es">Español</option>
          <option value="en">Inglés</option>
        </select>
      </label>

      <label>
        Modo inicial de escucha
        <select
          value={mode}
          onChange={(event) =>
            changeMode((event.target as HTMLSelectElement).value as OutputMode)
          }
        >
          {(Object.keys(MODE_LABELS) as OutputMode[]).map((value) => (
            <option key={value} value={value}>
              {MODE_LABELS[value]}
            </option>
          ))}
        </select>
      </label>

      {errorMessage && (
        <p role="alert" class="error">
          {errorMessage}
        </p>
      )}

      <button
        type="button"
        data-testid="prepare-start"
        disabled={!browserOk}
        onClick={startSession}
      >
        Empezar la sesión
      </button>

      <section data-testid="saved-sessions" aria-label="Sesiones guardadas">
        <h2>Sesiones guardadas</h2>
        {savedSessions.length === 0 ? (
          <p>Todavía no hay sesiones guardadas.</p>
        ) : (
          <ul>
            {savedSessions.map((session) => (
              <li key={session.id}>
                <span>
                  {session.id} · {session.created_at}
                </span>{" "}
                <button
                  type="button"
                  data-testid={`open-session-${session.id}`}
                  onClick={() => onOpenSession?.(session.id)}
                >
                  Abrir en revisión
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>
    </section>
  );
}
