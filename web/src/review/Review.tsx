// Pantalla de revisión: sesión completa, tomas y fragmentos con sus
// versiones, diálogo único de límites, cola de generación y conservación.

import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import {
  abandonGeneration,
  ApiError,
  checkSelection,
  createGenerations,
  discardSession,
  fetchSessionBinary,
  getSessionAlignment,
  getSessionDetail,
  keepSession,
  listGenerations,
  recoverSession,
  retryGeneration,
  type ApiConfig,
  type BoundaryDecision,
  type GenerationStatus,
  type GenerationVariant,
  type GenerationVersion,
  type SessionAlignment,
  type SelectionCheck,
  type SessionDetail,
} from "../protocol/api";
import {
  ALL_VARIANTS,
  addFragment,
  buildElements,
  selectedElements,
  toggleVariant,
  type ReviewElement,
} from "./selection";
import { usePlayback } from "./playback";
import { PlayerControls } from "./PlayerControls";
import { Waveform } from "./Waveform";
import { Dialog } from "../ui/Dialog";
import {
  errorText,
  formatDate,
  formatRange,
  formatRemaining,
  LANGUAGE_LABELS,
  MODE_LABELS,
  selectionLabel,
} from "../ui/format";

interface ReviewProps {
  config: ApiConfig;
  sessionId: string;
  videoWarning?: string | null;
  onDiscarded?: () => void;
  onExit?: () => void;
}

interface DialogItem {
  element: ReviewElement;
  check: SelectionCheck;
  decisions: { start: BoundaryDecision; end: BoundaryDecision };
}

const VARIANT_LABELS: Record<GenerationVariant, string> = { ...MODE_LABELS, live: "En vivo" };

const STATUS_LABELS: Record<GenerationStatus, string> = {
  queued: "En cola",
  running: "Generando",
  done: "Guardado",
  failed: "Falló",
  abandoned: "Abandonado",
};

const UNALIGNED: SessionAlignment = { offset_secs: 0, drift_ppm: 0 };

/** Cada cuánto se pregunta si la sesión ya está lista. */
const PREPARING_POLL_MS = 500;

const REASON_LABELS: Record<string, string> = {
  interrupted: "se interrumpió al cerrarse la aplicación",
  selection_crosses_segment: "el corte parte una frase; crea un fragmento ajustado",
  transcription_failed: "falló la transcripción",
  translation_failed: "falló la traducción",
  synthesis_failed: "falló la voz artificial",
  voice_not_found: "la voz de la sesión ya no existe",
  calibration_failed: "no se pudo sincronizar el audio con el vídeo",
  ffmpeg_failed: "no se pudo crear el archivo de vídeo",
};

export function Review({ config, sessionId, videoWarning, onDiscarded, onExit }: ReviewProps) {
  const [detail, setDetail] = useState<SessionDetail | null>(null);
  const [waiting, setWaiting] = useState<"preparing" | "interrupted" | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [elements, setElements] = useState<ReviewElement[]>([]);
  const [versions, setVersions] = useState<GenerationVersion[]>([]);
  const [requestedGids, setRequestedGids] = useState<string[]>([]);
  const [videoUrl, setVideoUrl] = useState<string | null>(null);
  const [draft, setDraft] = useState<{ start: number; end: number } | null>(null);
  const [dialog, setDialog] = useState<{ items: DialogItem[] } | null>(null);
  const [elementErrors, setElementErrors] = useState<Record<string, string>>({});
  const [message, setMessage] = useState("");
  const [videoFailed, setVideoFailed] = useState(false);
  const [busy, setBusy] = useState<"check" | "create" | "keep" | "discard" | null>(null);
  const [discardAtEnd, setDiscardAtEnd] = useState(false);
  const [discardConfirm, setDiscardConfirm] = useState(false);
  const [forcePrompt, setForcePrompt] = useState(false);
  const autoDiscardDone = useRef(false);
  const [alignment, setAlignment] = useState<SessionAlignment>(UNALIGNED);
  const [alignmentFailed, setAlignmentFailed] = useState(false);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const playerRef = useRef<HTMLDivElement | null>(null);
  const durationSecs = detail ? detail.final_sample / detail.sample_rate : 0;
  const playback = usePlayback(videoRef, alignment, durationSecs);

  const refreshGenerations = useCallback(async () => {
    try {
      setVersions(await listGenerations(config));
    } catch {
      // El siguiente sondeo o la acción de la persona lo reintentará.
    }
  }, [config]);

  const refreshDetail = useCallback(async () => {
    try {
      setDetail(await getSessionDetail(config, sessionId));
    } catch (error) {
      setMessage(errorText(error));
    }
  }, [config, sessionId]);

  // Al terminar la captura, el servicio aún prepara el vídeo con la voz limpia:
  // se pregunta hasta que la sesión esté lista o quede interrumpida.
  useEffect(() => {
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const load = async () => {
      try {
        const loaded = await getSessionDetail(config, sessionId);
        if (cancelled) return;
        if (loaded.status === "recording" || loaded.status === "draining") {
          setWaiting("preparing");
          timer = setTimeout(() => void load(), PREPARING_POLL_MS);
          return;
        }
        if (loaded.status === "recoverable") {
          setWaiting("interrupted");
          return;
        }
        setDetail(loaded);
        setElements(buildElements(loaded));
        setVersions(await listGenerations(config));
      } catch (error) {
        if (!cancelled) setMessage(errorText(error));
      }
    };
    void load();
    return () => {
      cancelled = true;
      if (timer !== null) clearTimeout(timer);
    };
  }, [config, sessionId, attempt]);

  const recover = async () => {
    setMessage("");
    setWaiting("preparing");
    try {
      await recoverSession(config, sessionId);
      setAttempt((prev) => prev + 1);
    } catch (error) {
      setWaiting("interrupted");
      setMessage(errorText(error));
    }
  };

  const ready = detail !== null;

  useEffect(() => {
    if (!ready) return;
    let objectUrl: string | null = null;
    let cancelled = false;
    void (async () => {
      try {
        const blob = await fetchSessionBinary(
          config,
          `/app/api/sessions/${encodeURIComponent(sessionId)}/video`,
        );
        if (cancelled) return;
        objectUrl = URL.createObjectURL(blob);
        setVideoUrl(objectUrl);
      } catch {
        if (!cancelled) setVideoFailed(true);
      }
    })();
    return () => {
      cancelled = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
      setVideoUrl(null);
      setVideoFailed(false);
    };
  }, [config, sessionId, ready]);

  useEffect(() => {
    if (!ready) return;
    let cancelled = false;
    getSessionAlignment(config, sessionId)
      .then((found) => {
        if (!cancelled) setAlignment(found);
      })
      .catch(() => {
        if (!cancelled) setAlignmentFailed(true);
      });
    return () => {
      cancelled = true;
      setAlignment(UNALIGNED);
      setAlignmentFailed(false);
    };
  }, [config, sessionId, ready]);

  const ownVersions = versions.filter((version) => version.session_id === sessionId);
  const liveOwn = ownVersions.some(
    (version) => version.status === "queued" || version.status === "running",
  );

  useEffect(() => {
    if (!liveOwn) return;
    const timer = setInterval(() => {
      void refreshGenerations();
    }, 1000);
    return () => clearInterval(timer);
  }, [liveOwn, refreshGenerations]);

  const discardNow = useCallback(
    async (force: boolean) => {
      setBusy("discard");
      try {
        await discardSession(config, sessionId, force);
        setDiscardConfirm(false);
        setForcePrompt(false);
        onDiscarded?.();
      } catch (error) {
        const status = error instanceof ApiError ? error.status : null;
        if (status === 409) setForcePrompt(true);
        else setMessage(errorText(error));
        if (status === 503) {
          void refreshDetail();
          void refreshGenerations();
        }
        setDiscardConfirm(false);
      } finally {
        setBusy(null);
      }
    },
    [config, onDiscarded, refreshDetail, refreshGenerations, sessionId],
  );

  useEffect(() => {
    if (!discardAtEnd || autoDiscardDone.current || requestedGids.length === 0) return;
    const relevant = ownVersions.filter((version) => requestedGids.includes(version.gid));
    if (relevant.length !== requestedGids.length) return;
    if (relevant.some((version) => version.status === "failed")) return;
    if (!relevant.every((version) => version.status === "done" || version.status === "abandoned")) {
      return;
    }
    autoDiscardDone.current = true;
    void discardNow(false);
  }, [discardAtEnd, discardNow, ownVersions, requestedGids]);

  const prepareGeneration = async () => {
    setMessage("");
    setElementErrors({});
    const selected = selectedElements(elements);
    if (selected.length === 0) {
      setMessage("Marca al menos una versión para generar.");
      return;
    }
    setBusy("check");
    try {
      const items: DialogItem[] = [];
      for (const element of selected) {
        const check = await checkSelection(
          config,
          sessionId,
          element.startSample,
          element.endSample,
        );
        items.push({
          element,
          check,
          decisions: { start: "keep_original", end: "keep_original" },
        });
      }
      setDialog({ items });
    } catch (error) {
      setMessage(errorText(error));
    } finally {
      setBusy(null);
    }
  };

  const confirmGeneration = async () => {
    if (!dialog) return;
    const items = dialog.items;
    setDialog(null);
    setBusy("create");
    setElementErrors({});
    const created: string[] = [];
    const errors: Record<string, string> = {};
    for (const item of items) {
      try {
        const jobs = await createGenerations(config, {
          sessionId,
          selection: item.element.id,
          variants: item.element.variants,
          boundaryDecisions: item.decisions,
        });
        created.push(...jobs.map((job) => job.gid));
        const failedLive = jobs.find(
          (job) => job.status === "failed" && job.reason === "selection_crosses_segment",
        );
        if (failedLive) {
          errors[item.element.id] =
            "La versión en vivo no se generó porque un límite cruza un segmento; crea un fragmento ajustado.";
        }
      } catch (error) {
        errors[item.element.id] = errorText(error);
      }
    }
    if (created.length > 0) {
      setRequestedGids((prev) => [...new Set([...prev, ...created])]);
    }
    setElementErrors(errors);
    await refreshGenerations();
    setBusy(null);
  };

  const updateDecision = (elementId: string, boundary: "start" | "end", value: BoundaryDecision) => {
    setDialog((prev) => {
      if (!prev) return prev;
      return {
        items: prev.items.map((item) =>
          item.element.id === elementId
            ? { ...item, decisions: { ...item.decisions, [boundary]: value } }
            : item,
        ),
      };
    });
  };

  const actOnVersion = async (version: GenerationVersion, action: "abandon" | "retry") => {
    try {
      if (action === "abandon") {
        await abandonGeneration(config, version.gid);
      } else {
        await retryGeneration(config, version.gid);
        setRequestedGids((prev) =>
          prev.includes(version.gid) ? prev : [...prev, version.gid],
        );
      }
    } catch (error) {
      setMessage(errorText(error));
    }
    await refreshGenerations();
  };

  const addDraftFragment = () => {
    if (!draft) return;
    try {
      setElements((prev) => addFragment(prev, draft.start, draft.end));
      setDraft(null);
    } catch (error) {
      setMessage(errorText(error));
    }
  };

  const keep = async () => {
    setBusy("keep");
    try {
      await keepSession(config, sessionId);
      await refreshDetail();
    } catch (error) {
      setMessage(errorText(error));
    } finally {
      setBusy(null);
    }
  };

  if (!detail) {
    const interrupted = waiting === "interrupted";
    return (
      <section class="screen" data-screen="review">
        <h1>Revisa tu sesión</h1>
        {message && (
          <p role="alert" class="notice error">
            {message}
          </p>
        )}
        {interrupted && !message && (
          <p role="alert" class="notice error">
            La sesión no terminó de prepararse. Lo que grabaste está guardado: recupérala para
            revisarla.
          </p>
        )}
        {!interrupted && !message && (
          <p role="status" class="busy" data-testid="session-preparing">
            {waiting === "preparing" ? "Preparando la sesión…" : "Cargando la sesión…"}
          </p>
        )}
        {(interrupted || message) && (
          <div class="row">
            {onExit && (
              <button type="button" onClick={onExit}>
                Volver al inicio
              </button>
            )}
            {interrupted && (
              <button type="button" class="primary" onClick={() => void recover()}>
                Recuperar la sesión
              </button>
            )}
          </div>
        )}
      </section>
    );
  }

  const rate = detail.sample_rate;
  const liveVersions = ownVersions.filter(
    (version) => version.status === "queued" || version.status === "running",
  );
  // La última de la cola espera a todas las demás: su tiempo es el del conjunto.
  const batchRemaining = Math.max(
    0,
    ...liveVersions.map((version) => version.progress?.remaining_secs ?? 0),
  );
  const playSamples = (start: number, end: number) =>
    playback.playRange(start / rate, end / rate);
  const chosenCount = elements.reduce((count, element) => count + element.variants.length, 0);

  return (
    <section class="screen" data-screen="review">
      <div class="screen-head">
        <div>
          <h1>Revisa tu sesión</h1>
          <p class="muted">
            {formatDate(detail.created_at)}, hablada en{" "}
            {(LANGUAGE_LABELS[detail.input_language] ?? detail.input_language).toLowerCase()}
          </p>
        </div>
        <div class="row">
          {onExit && (
            <button type="button" class="quiet" onClick={onExit}>
              Volver al inicio
            </button>
          )}
          <button
            type="button"
            class="danger"
            data-testid="discard-session"
            disabled={liveOwn || busy !== null}
            title={liveOwn ? "Espera a que terminen los vídeos en curso" : undefined}
            onClick={() => setDiscardConfirm(true)}
          >
            Descartar
          </button>
          <button type="button" disabled={detail.keep || busy !== null} onClick={() => void keep()}>
            {detail.keep ? "Conservada" : busy === "keep" ? "Conservando…" : "Conservar"}
          </button>
        </div>
      </div>

      {videoWarning && (
        <p role="status" class="notice warning" data-testid="video-warning">
          {videoWarning}
        </p>
      )}
      {message && (
        <p role="alert" class="notice error">
          {message}
        </p>
      )}

      <div class="columns columns-review">
        <div class="stack">
          <div class="player" ref={playerRef}>
            {videoUrl ? (
              <video
                ref={videoRef}
                class="review-video"
                data-testid="review-video"
                src={videoUrl}
                aria-label="Vídeo de la sesión"
                onClick={playback.toggle}
              />
            ) : (
              <div class="stage">
                <div class="cover">
                  {videoFailed ? (
                    <p>No se pudo cargar el vídeo. El audio sigue disponible.</p>
                  ) : (
                    <p class="busy">Cargando el vídeo…</p>
                  )}
                </div>
              </div>
            )}
            <PlayerControls
              videoRef={videoRef}
              playerRef={playerRef}
              playback={playback}
              durationSecs={durationSecs}
              ready={videoUrl !== null}
            />
          </div>

          <div class="stack-tight">
            <Waveform
              config={config}
              sessionId={sessionId}
              position={playback.position}
              marked={draft !== null}
              onSeek={(secs) => {
                playback.seek(secs);
                setDraft(null);
              }}
              onRegion={(start, end) => {
                playback.seek(start);
                setDraft({ start: Math.round(start * rate), end: Math.round(end * rate) });
              }}
            />
            <div class="row selection">
              {draft ? (
                <>
                  <p class="numeric">
                    Región marcada: {formatRange(draft.start, draft.end, rate)}
                  </p>
                  <button
                    type="button"
                    class="compact"
                    disabled={!videoUrl}
                    onClick={() => playSamples(draft.start, draft.end)}
                  >
                    Escuchar la selección
                  </button>
                  <button type="button" class="compact" onClick={addDraftFragment}>
                    Añadir como fragmento
                  </button>
                  <button type="button" class="quiet compact" onClick={() => setDraft(null)}>
                    Quitar
                  </button>
                </>
              ) : (
                <p class="muted small">
                  Haz clic en la onda para ir a ese momento, o arrastra para marcar un fragmento.
                </p>
              )}
            </div>
            {alignmentFailed && !videoFailed && (
              <p class="muted small">
                No se pudo sincronizar esta sesión: la onda puede ir unas décimas por delante del
                vídeo.
              </p>
            )}
          </div>
        </div>

        <div class="panel divided">
          <div class="stack-tight">
            <h2>¿Qué vídeos quieres?</h2>
            <p class="muted small">
              «En vivo» es lo que sonó durante la sesión. Español e Inglés se doblan de nuevo, sin
              prisa.
            </p>
          </div>
          {elements.map((element) => (
            <div key={element.id}>
              <fieldset class="stack-tight">
                <legend>
                  <h3>{selectionLabel(element.id, rate)}</h3>
                </legend>
                <div class="row element-range">
                  {element.kind !== "fragment" && (
                    <span class="muted small numeric">
                      {formatRange(element.startSample, element.endSample, rate)}
                    </span>
                  )}
                  <button
                    type="button"
                    class="quiet compact"
                    disabled={!videoUrl}
                    aria-label={`Escuchar ${selectionLabel(element.id, rate)}`}
                    onClick={() => playSamples(element.startSample, element.endSample)}
                  >
                    Escuchar
                  </button>
                </div>
                <div
                  class="variants"
                  role="group"
                  aria-label={`Versiones de ${selectionLabel(element.id, rate)}`}
                >
                  {ALL_VARIANTS.map((variant) => (
                    <label key={variant}>
                      <input
                        type="checkbox"
                        checked={element.variants.includes(variant)}
                        onChange={() =>
                          setElements((prev) => toggleVariant(prev, element.id, variant))
                        }
                      />
                      {VARIANT_LABELS[variant]}
                    </label>
                  ))}
                </div>
                {elementErrors[element.id] && (
                  <p role="alert" class="notice error">
                    {elementErrors[element.id]}
                  </p>
                )}
              </fieldset>
            </div>
          ))}
          <div class="stack-tight">
            <button
              type="button"
              class="primary wide"
              data-testid="generate-versions"
              disabled={chosenCount === 0 || busy !== null}
              onClick={() => void prepareGeneration()}
            >
              {busy === "check" || busy === "create"
                ? "Preparando…"
                : chosenCount === 0
                  ? "Marca una versión"
                  : `Generar ${chosenCount} ${chosenCount === 1 ? "vídeo" : "vídeos"}`}
            </button>
            <label class="check small">
              <input
                type="checkbox"
                checked={discardAtEnd}
                onChange={(event) => {
                  autoDiscardDone.current = false;
                  setDiscardAtEnd((event.target as HTMLInputElement).checked);
                }}
              />
              Descartar la sesión cuando los vídeos estén listos
            </label>
          </div>
        </div>
      </div>

      <section class="stack-tight" aria-labelledby="versions-title">
        <h2 id="versions-title">Vídeos generados</h2>
        {liveVersions.length > 0 && (
          <p role="status" class="busy" data-testid="batch-progress">
            {liveVersions.length === 1
              ? "Queda 1 vídeo"
              : `Quedan ${liveVersions.length} vídeos`}
            {batchRemaining > 0 ? `. Tiempo restante: ${formatRemaining(batchRemaining)}.` : "."} Puedes
            seguir revisando mientras tanto.
          </p>
        )}
        {ownVersions.length === 0 ? (
          <p class="muted">Aquí verás el avance de cada vídeo y dónde quedó guardado.</p>
        ) : (
          <ul class="list">
            {ownVersions.map((version) => (
              <li key={version.gid}>
                <div>
                  <strong class="numeric">
                    {selectionLabel(version.selection, rate)},{" "}
                    {VARIANT_LABELS[version.variant]}
                  </strong>
                  <p class={`small numeric status status-${version.status}`}>
                    {STATUS_LABELS[version.status]}
                    {version.status === "running" &&
                      version.progress &&
                      ` ${Math.floor(version.progress.fraction * 100)} %, tiempo restante: ${formatRemaining(version.progress.remaining_secs)}`}
                    {version.status === "queued" &&
                      version.progress &&
                      `, listo en ${formatRemaining(version.progress.remaining_secs)}`}
                    {version.reason
                      ? `: ${REASON_LABELS[version.reason] ?? version.reason}`
                      : ""}
                  </p>
                  {version.status === "running" && (
                    <progress
                      max={1}
                      value={version.progress?.fraction ?? 0}
                      aria-label={`Avance de ${selectionLabel(version.selection, rate)}, ${VARIANT_LABELS[version.variant]}`}
                    />
                  )}
                  {version.path && <p class="muted small path">{version.path}</p>}
                </div>
                <div class="row">
                  {(version.status === "failed" || version.status === "abandoned") && (
                    <button
                      type="button"
                      class="compact"
                      onClick={() => void actOnVersion(version, "retry")}
                    >
                      Reintentar
                    </button>
                  )}
                  {["queued", "running", "failed"].includes(version.status) && (
                    <button
                      type="button"
                      class="quiet compact"
                      onClick={() => void actOnVersion(version, "abandon")}
                    >
                      Abandonar
                    </button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
      </section>

      {(discardConfirm || forcePrompt) && (
        <Dialog
          title={forcePrompt ? "La sesión está conservada" : "Descartar la sesión"}
          onCancel={() => {
            setDiscardConfirm(false);
            setForcePrompt(false);
          }}
        >
          <p>
            {forcePrompt ? "Pediste conservarla. Si la descartas, se" : "Se"} borrarán su grabación
            y sus tomas, y no se podrán recuperar. Los vídeos ya generados no se tocan.
          </p>
          <div class="dialog-actions">
            <button
              type="button"
              onClick={() => {
                setDiscardConfirm(false);
                setForcePrompt(false);
              }}
            >
              Cancelar
            </button>
            <button
              type="button"
              class="stop"
              disabled={busy !== null}
              onClick={() => void discardNow(forcePrompt)}
            >
              {forcePrompt ? "Descartar igualmente" : "Descartar la sesión"}
            </button>
          </div>
        </Dialog>
      )}

      {dialog && (
        <Dialog
          title="Antes de generar"
          testId="boundary-dialog"
          onCancel={() => setDialog(null)}
        >
          {dialog.items.map((item) => (
            <div key={item.element.id} class="stack-tight">
              <h3>
                {selectionLabel(item.element.id, rate)}:{" "}
                {item.element.variants.map((variant) => VARIANT_LABELS[variant]).join(", ")}
              </h3>
              {item.element.kind === "take" && item.check.crossing.length > 0 && (
                <p class="small">
                  Un extremo de la toma corta una frase, así que su versión en vivo no se podrá
                  generar. Para tenerla, crea un fragmento.
                </p>
              )}
              {item.element.kind === "session" &&
                item.check.crossing.length + item.check.phrase_warnings.length > 0 && (
                  <p class="small">
                    Puede haber una frase cortada en un extremo; la sesión se exporta entera.
                  </p>
                )}
              {item.element.kind === "fragment" &&
                (["start", "end"] as const).map((boundary) => {
                  const crossing = item.check.crossing.find((c) => c.boundary === boundary);
                  const warning = item.check.phrase_warnings.find((w) => w.boundary === boundary);
                  if (!crossing && !warning) return null;
                  const original =
                    boundary === "start" ? item.element.startSample : item.element.endSample;
                  const shift = (sample: number) => {
                    const seconds = (sample - original) / rate;
                    return `${Math.abs(seconds).toLocaleString("es", { maximumFractionDigits: 1 })} s ${
                      seconds < 0 ? "antes" : "después"
                    }`;
                  };
                  return (
                    <label key={boundary} class="field small">
                      El {boundary === "start" ? "inicio" : "final"} puede cortar una frase
                      <select
                        value={item.decisions[boundary]}
                        onChange={(event) =>
                          updateDecision(
                            item.element.id,
                            boundary,
                            (event.target as HTMLSelectElement).value as BoundaryDecision,
                          )
                        }
                      >
                        <option value="keep_original">Dejarlo donde lo marqué</option>
                        {crossing && (
                          <option value="move_to_segment_edge">
                            Moverlo al borde de la frase ({shift(crossing.edge_sample)})
                          </option>
                        )}
                        {warning && (
                          <option value="move_to_silence_midpoint">
                            Moverlo a la pausa más cercana ({shift(warning.proposal_sample)})
                          </option>
                        )}
                      </select>
                    </label>
                  );
                })}
            </div>
          ))}
          <p class="muted small">
            Los vídeos se generan uno tras otro. Mientras tanto no podrás empezar otra sesión.
          </p>
          <div class="dialog-actions">
            <button type="button" data-testid="generate-cancel" onClick={() => setDialog(null)}>
              Cancelar
            </button>
            <button
              type="button"
              class="primary"
              data-testid="generate-confirm"
              onClick={() => void confirmGeneration()}
            >
              Generar
            </button>
          </div>
        </Dialog>
      )}
    </section>
  );
}
