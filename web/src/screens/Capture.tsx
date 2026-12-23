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
import { useDevicePermission } from "../audio/devices";
import type { ApiConfig } from "../protocol/api";
import type { OutputMode } from "../protocol/messages";
import { DeviceHelp } from "../ui/DeviceHelp";
import { formatClock, LANGUAGE_LABELS } from "../ui/format";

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
  const [requestedMode, setRequestedMode] = useState<OutputMode | null>(null);
  const [elapsedSecs, setElapsedSecs] = useState(0);
  const meterRef = useRef<HTMLElement | null>(null);
  const permission = useDevicePermission();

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
        snapshot.backlogPending > 0
          ? snapshot.backlogOldestWaitMs + Math.max(0, performance.now() - snapshot.backlogAtPerf)
          : 0;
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

  const capturing = snapshot?.phase === "capturando";

  // Tiempo de grabación y nivel del micrófono, solo mientras se captura.
  useEffect(() => {
    if (!capturing) return;
    const startedAt = performance.now();
    const clock = setInterval(() => setElapsedSecs((performance.now() - startedAt) / 1000), 250);
    let frame = 0;
    let shown = 0;
    const paint = () => {
      // Raíz cuadrada para que la voz normal ocupe buena parte del medidor.
      const level = Math.sqrt(controllerRef.current?.inputLevel ?? 0);
      shown = Math.max(level, shown * 0.92);
      if (meterRef.current) meterRef.current.style.transform = `scaleX(${shown.toFixed(3)})`;
      frame = requestAnimationFrame(paint);
    };
    paint();
    return () => {
      clearInterval(clock);
      cancelAnimationFrame(frame);
      if (meterRef.current) meterRef.current.style.transform = "scaleX(0)";
    };
  }, [capturing]);

  const retry = () => {
    setRequestedMode(null);
    setElapsedSecs(0);
    void controllerRef.current?.retry();
  };

  // Al desbloquear los dispositivos desde el navegador, la sesión continúa sola.
  // Si alguno queda por preguntar, abrirlos hace que el navegador pregunte.
  const waitingPermission = snapshot?.phase === "error" && snapshot.deviceProblem === "blocked";
  const seenBlocked = useRef(false);
  useEffect(() => {
    if (!waitingPermission) seenBlocked.current = false;
    else if (permission?.state === "denied") seenBlocked.current = true;
    else if (permission?.state === "granted" || seenBlocked.current) retry();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [permission, waitingPermission]);

  const appliedMode = snapshot?.appliedMode;
  useEffect(() => {
    if (requestedMode !== null && requestedMode === appliedMode) setRequestedMode(null);
  }, [appliedMode, requestedMode]);

  if (!snapshot) {
    return (
      <section class="screen" data-screen="capture">
        <h1>Sesión en vivo</h1>
        <p class="busy">Abriendo la cámara y el micrófono…</p>
      </section>
    );
  }

  const controller = controllerRef.current;
  const controlsEnabled = capturing && !snapshot.draining;
  const busy = snapshot.phase === "vaciando" || snapshot.phase === "esperandoCamara";

  if (snapshot.phase === "error") {
    return (
      <section class="screen" data-screen="capture">
        <h1>
          {snapshot.deviceProblem ? "La sesión aún no puede empezar" : "La sesión no pudo continuar"}
        </h1>
        <div data-testid="capture-error">
          {snapshot.deviceProblem ? (
            <DeviceHelp
              problem={snapshot.deviceProblem}
              blocked={permission?.blocked ?? []}
              afterwards="Vuelve aquí: la sesión empezará sola. Si el navegador recarga la página, pulsa otra vez «Empezar la sesión»."
            />
          ) : (
            <p role="alert" class="notice error">
              {snapshot.errorMessage ?? "La captura no pudo continuar."}
            </p>
          )}
        </div>
        <div class="row">
          <button
            type="button"
            class="primary"
            data-testid="capture-retry"
            onClick={retry}
          >
            Reintentar
          </button>
          <button type="button" onClick={onBackToPrepare}>
            Volver a preparar
          </button>
        </div>
      </section>
    );
  }

  const stateText = snapshot.phase === "iniciando" ? "Abriendo la cámara y el micrófono…" : snapshot.phaseText;

  return (
    <section class="screen" data-screen="capture">
      <div class="screen-head">
        <h1>Sesión en vivo</h1>
        {capturing && (
          <p class="recording numeric" aria-label="Tiempo de grabación">
            Grabando {formatClock(elapsedSecs)}
          </p>
        )}
      </div>

      <div class="columns columns-capture">
        <div class="stack">
          <div class="stage">
            <video ref={videoRef} muted playsInline autoPlay aria-label="Vista previa de la cámara" />
            {!capturing && (
              <div class="cover">
                <p role="status" class="busy" data-testid={busy ? "stopping-phase" : undefined}>
                  {stateText}
                </p>
              </div>
            )}
          </div>

          <div class="lanes">
            <div class="lane lane-own">
              <div>
                <span class="muted small">Hablas en</span>
                <strong>{LANGUAGE_LABELS[params.inputLanguage]}</strong>
              </div>
              <div class="meter" role="img" aria-label="Nivel del micrófono">
                <i ref={meterRef} />
              </div>
              <span class="small numeric">
                <span data-testid="segment-count">{snapshot.closedCount}</span>{" "}
                {snapshot.closedCount === 1 ? "frase" : "frases"}
              </span>
            </div>
            <div class="lane lane-dub">
              <div>
                <span class="muted small">Se oye en</span>
                <strong data-testid="sounding-mode">
                  {snapshot.soundingMode === null
                    ? "Aún nada"
                    : snapshot.soundingMode === "original"
                      ? "Original"
                      : modeLabel(snapshot.soundingMode)}
                </strong>
              </div>
              <span class="small">
                {!snapshot.monitorOn
                  ? "Silenciado para ti; se sigue grabando."
                  : snapshot.soundingMode === "original"
                    ? "Tu voz original se graba, pero no suena en los audífonos."
                    : snapshot.backlogPending > 0
                      ? "Preparando el doblaje…"
                      : snapshot.closedCount === 0
                        ? "Habla y haz una pausa: el doblaje empieza al cerrar la frase."
                        : "Al día"}
              </span>
              <span class="small numeric">
                {snapshot.backlogPending > 0 ? `${snapshot.backlogPending} en espera` : ""}
              </span>
            </div>
          </div>
        </div>

        <div class="panel divided">
          <div class="stack-tight">
            <h2 id="mode-title">Quiero oír</h2>
            <div class="segmented" role="group" aria-labelledby="mode-title">
              {MODE_ON_CAPTURE.map((value) => (
                <button
                  key={value}
                  type="button"
                  data-testid={`mode-${value}`}
                  disabled={!controlsEnabled}
                  aria-pressed={snapshot.appliedMode === value}
                  onClick={() => {
                    setRequestedMode(value);
                    controller?.requestMode(value);
                  }}
                >
                  {MODE_BUTTON_LABELS[value]}
                </button>
              ))}
            </div>
            <p class="small muted" role="status">
              {requestedMode !== null && requestedMode !== snapshot.appliedMode ? (
                <>Cambiando a {modeLabel(requestedMode)}…</>
              ) : (
                <>
                  Tus próximas frases saldrán en{" "}
                  <strong data-testid="applied-mode">{modeLabel(snapshot.appliedMode)}</strong>.
                </>
              )}
            </p>
            <label class="check">
              <input
                type="checkbox"
                data-testid="monitor-toggle"
                checked={snapshot.monitorOn}
                onChange={() => controller?.toggleMonitor()}
              />
              Escuchar el doblaje
            </label>
          </div>

          <div class="stack-tight">
            <h2>Toma</h2>
            <p class="small muted" role="status" data-testid="take-state">
              {snapshot.takeOpen
                ? "Toma en curso. Termínala cuando acabes la parte que quieres guardar."
                : "Sin toma. Marca una parte para encontrarla después en la revisión."}
            </p>
            <button
              type="button"
              class="wide"
              data-testid="take-toggle"
              disabled={!controlsEnabled}
              onClick={() => controller?.markTake()}
            >
              {snapshot.takeOpen ? "Terminar toma" : "Marcar toma"}
            </button>
          </div>

          <div class="stack-tight">
            <button
              type="button"
              class="stop wide"
              data-testid="stop-session"
              disabled={!capturing}
              onClick={() => void controller?.stop()}
            >
              Detener la sesión
            </button>
            <p class="small muted">Lo que falte por doblar se termina antes de cerrar.</p>
          </div>
        </div>
      </div>

      {snapshot.serverError && (
        <p role="alert" class="notice error">
          {snapshot.serverError}
        </p>
      )}
      {(amber || pauseHint) && (
        <div role="status" class="notice warning">
          <p data-testid="backlog-warning">
            El doblaje se está atrasando: {snapshot.backlogPending}{" "}
            {snapshot.backlogPending === 1 ? "frase" : "frases"} en espera.
          </p>
          {pauseHint && (
            <p data-testid="pause-hint">Haz una pausa breve para que te alcance.</p>
          )}
        </div>
      )}
      {snapshot.incidents.length > 0 && (
        <div role="alert" class="notice error">
          <p>
            <strong>Algunas frases no se doblaron por completo.</strong> Tu voz original sí se
            grabó.
          </p>
          <ul>
            {snapshot.incidents.map((incident, index) => (
              <li key={`${incident.segment_id}-${index}`}>
                Frase {incident.segment_id + 1}: {REASON_LABELS[incident.reason] ?? incident.reason}
                {snapshot.endedBySegment[incident.segment_id] === "omitted" ? ", omitida" : ""}
              </li>
            ))}
          </ul>
        </div>
      )}
    </section>
  );
}
