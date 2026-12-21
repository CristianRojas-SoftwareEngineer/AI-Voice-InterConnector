// Pantalla de captura: vista previa, modos, escucha, tomas, avisos de
// retraso e incidencias, con la parada delegada por completo en
// `capture.ts` (la pantalla no lleva temporizadores ni cálculos de cierre
// propios, salvo la extrapolación visual del aviso de retraso).

import { useEffect, useRef, useState } from "preact/hooks";
import {
  CaptureController,
  type CaptureFinishedInfo,
  type CaptureParams,
  type CaptureSnapshot,
} from "../audio/capture";
import type { ApiConfig } from "../protocol/api";
import type { OutputMode } from "../protocol/messages";

interface CaptureProps {
  config: ApiConfig;
  params: CaptureParams;
  onFinished: (info: CaptureFinishedInfo) => void;
  onBackToPrepare: () => void;
}

const AMBER_ON_MS = 2000;
const AMBER_OFF_MS = 1500;
const PAUSE_ON_MS = 3000;
const PAUSE_OFF_MS = 2500;

const REASON_LABELS: Record<string, string> = {
  transcription_failed: "Fallo de transcripción",
  translation_failed: "Fallo de traducción",
  synthesis_failed: "Fallo de síntesis",
  segmentation_failed: "Fallo de segmentación",
};

const MODE_ON_CAPTURE: OutputMode[] = ["original", "es", "en"];
const MODE_BUTTON_LABELS: Record<OutputMode, string> = {
  original: "Original",
  es: "Español",
  en: "Inglés",
};

function modeLabel(mode: OutputMode): string {
  return MODE_BUTTON_LABELS[mode];
}

export function Capture({ config, params, onFinished, onBackToPrepare }: CaptureProps) {
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const controllerRef = useRef<CaptureController | null>(null);
  const [snapshot, setSnapshot] = useState<CaptureSnapshot | null>(null);
  const [amber, setAmber] = useState(false);
  const [pauseHint, setPauseHint] = useState(false);

  useEffect(() => {
    const controller = new CaptureController(config, {
      onSnapshot: (next) => setSnapshot(next),
      onFinished,
      onPreviewStream: (stream) => {
        if (videoRef.current) {
          videoRef.current.srcObject = stream;
          void videoRef.current.play().catch(() => undefined);
        }
      },
    });
    controllerRef.current = controller;
    void controller.start(params);
    return () => {
      controller.dispose();
      controllerRef.current = null;
    };
    // La sesión se abre una sola vez con los parámetros de la preparación.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Extrapolación visual de la espera entre mensajes backlog, con histéresis
  // propia para cada aviso.
  useEffect(() => {
    if (!snapshot) return;
    const evaluate = () => {
      const extrapolated =
        snapshot.backlogAtPerf > 0
          ? snapshot.backlogOldestWaitMs + Math.max(0, performance.now() - snapshot.backlogAtPerf)
          : snapshot.backlogOldestWaitMs;
      setAmber((prev) =>
        prev
          ? !(extrapolated < AMBER_OFF_MS && snapshot.backlogPending < 2)
          : extrapolated >= AMBER_ON_MS || snapshot.backlogPending >= 2,
      );
      setPauseHint((prev) =>
        prev ? extrapolated >= PAUSE_OFF_MS : extrapolated >= PAUSE_ON_MS,
      );
    };
    evaluate();
    const timer = setInterval(evaluate, 250);
    return () => clearInterval(timer);
  }, [snapshot]);

  if (!snapshot) {
    return (
      <section data-screen="capture">
        <h1>Captura</h1>
        <p>Abriendo la cámara y el micrófono…</p>
      </section>
    );
  }

  const controller = controllerRef.current;
  const capturing = snapshot.phase === "capturando";
  const controlsEnabled = capturing && !snapshot.draining;
  const busy = snapshot.phase === "vaciando" || snapshot.phase === "esperandoCamara";

  return (
    <section data-screen="capture">
      <h1>Captura</h1>

      {snapshot.phase === "error" && (
        <div role="alert" data-testid="capture-error" class="error-fatal">
          <p>{snapshot.errorMessage ?? "La captura no pudo continuar."}</p>
          <button
            type="button"
            data-testid="capture-retry"
            onClick={() => void controller?.retry()}
          >
            Reintentar
          </button>
          <button type="button" onClick={onBackToPrepare}>
            Volver a la preparación
          </button>
        </div>
      )}

      {snapshot.serverError && snapshot.phase !== "error" && (
        <p role="alert" class="aviso">
          {snapshot.serverError}
        </p>
      )}

      <video ref={videoRef} muted playsInline autoPlay aria-label="Vista previa de la cámara" />

      <div role="group" aria-label="Modo de salida">
        {MODE_ON_CAPTURE.map((value) => (
          <button
            key={value}
            type="button"
            data-testid={`mode-${value}`}
            disabled={!controlsEnabled}
            aria-pressed={snapshot.appliedMode === value}
            onClick={() => controller?.requestMode(value)}
          >
            {MODE_BUTTON_LABELS[value]}
          </button>
        ))}
      </div>

      <p>
        Modo aplicado a la entrada:{" "}
        <strong data-testid="applied-mode">{modeLabel(snapshot.appliedMode)}</strong>
      </p>
      <p>
        Modo que está sonando:{" "}
        <strong data-testid="sounding-mode">
          {snapshot.soundingMode === "original"
            ? "Original (sin monitorizar)"
            : snapshot.soundingMode
              ? modeLabel(snapshot.soundingMode)
              : "—"}
        </strong>
      </p>

      <label>
        <input
          type="checkbox"
          data-testid="monitor-toggle"
          checked={snapshot.monitorOn}
          onChange={() => controller?.toggleMonitor()}
        />{" "}
        Escuchar salida
      </label>

      <p>
        Segmentos cerrados:{" "}
        <span data-testid="segment-count">{snapshot.closedCount}</span>
      </p>

      <p>
        Toma: <span data-testid="take-state">{snapshot.takeOpen ? "Toma en curso" : "Sin toma"}</span>
      </p>
      <button
        type="button"
        data-testid="take-toggle"
        disabled={!controlsEnabled}
        onClick={() => controller?.markTake()}
      >
        {snapshot.takeOpen ? "Terminar toma" : "Marcar toma"}
      </button>

      {amber && (
        <p role="status" class="aviso-ambar" data-testid="backlog-warning">
          La salida se está atrasando ({snapshot.backlogPending} segmentos pendientes).
        </p>
      )}
      {pauseHint && (
        <p role="status" class="aviso-pausa" data-testid="pause-hint">
          Haz una pausa breve para que la voz artificial alcance tu habla.
        </p>
      )}

      {snapshot.incidents.length > 0 && (
        <ul aria-label="Incidencias de la sesión">
          {snapshot.incidents.map((incident, index) => {
            const label =
              REASON_LABELS[incident.reason] ??
              `${incident.reason} (sin traducción)`;
            const omitted = snapshot.endedBySegment[incident.segment_id] === "omitted";
            return (
              <li key={`${incident.segment_id}-${index}`}>
                Segmento {incident.segment_id}: {label}
                {omitted ? " — contenido omitido" : ""}
              </li>
            );
          })}
        </ul>
      )}

      {busy && (
        <p aria-live="polite" data-testid="stopping-phase">
          {snapshot.phaseText}
        </p>
      )}

      <button
        type="button"
        data-testid="stop-session"
        disabled={!capturing}
        onClick={() => void controller?.stop()}
      >
        Detener la sesión
      </button>
    </section>
  );
}
