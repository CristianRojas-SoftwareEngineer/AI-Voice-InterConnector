// Pantalla de revisión: sesión completa, tomas y fragmentos con sus
// versiones, diálogo único de límites, cola de generación y conservación.

import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import {
  abandonGeneration,
  checkSelection,
  createGenerations,
  discardSession,
  fetchSessionBinary,
  getSessionDetail,
  keepSession,
  listGenerations,
  retryGeneration,
  ReviewApiError,
  type ApiConfig,
  type BoundaryDecision,
  type GenerationVariant,
  type GenerationVersion,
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
import { Waveform } from "./Waveform";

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

const VARIANT_LABELS: Record<GenerationVariant, string> = {
  original: "Original",
  live: "En vivo",
  es: "Español",
  en: "Inglés",
};

const STATUS_LABELS: Record<string, string> = {
  queued: "En cola",
  running: "Generando",
  done: "Guardada",
  failed: "Falló",
  abandoned: "Abandonada",
};

function elementLabel(element: ReviewElement): string {
  if (element.kind === "session") return "Sesión completa";
  if (element.kind === "take") return `Toma ${element.id.slice("take-".length)}`;
  return `Fragmento ${element.startSample}–${element.endSample}`;
}

function errorText(error: unknown): string {
  if (error instanceof ReviewApiError) return error.message;
  if (error instanceof Error) return error.message;
  return "La operación no pudo completarse.";
}

export function Review({ config, sessionId, videoWarning, onDiscarded, onExit }: ReviewProps) {
  const [detail, setDetail] = useState<SessionDetail | null>(null);
  const [elements, setElements] = useState<ReviewElement[]>([]);
  const [versions, setVersions] = useState<GenerationVersion[]>([]);
  const [requestedGids, setRequestedGids] = useState<string[]>([]);
  const [videoUrl, setVideoUrl] = useState<string | null>(null);
  const [draft, setDraft] = useState<{ start: number; end: number } | null>(null);
  const [dialog, setDialog] = useState<{ items: DialogItem[] } | null>(null);
  const [elementErrors, setElementErrors] = useState<Record<string, string>>({});
  const [message, setMessage] = useState("");
  const [discardAtEnd, setDiscardAtEnd] = useState(false);
  const [discardConfirm, setDiscardConfirm] = useState(false);
  const [forcePrompt, setForcePrompt] = useState(false);
  const autoDiscardDone = useRef(false);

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

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const loaded = await getSessionDetail(config, sessionId);
        if (cancelled) return;
        setDetail(loaded);
        setElements(buildElements(loaded));
        setVersions(await listGenerations(config));
      } catch (error) {
        if (!cancelled) setMessage(errorText(error));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [config, sessionId]);

  useEffect(() => {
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
        setVideoUrl(null);
      }
    })();
    return () => {
      cancelled = true;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
      setVideoUrl(null);
    };
  }, [config, sessionId]);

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
      try {
        await discardSession(config, sessionId, force);
        setDiscardConfirm(false);
        setForcePrompt(false);
        onDiscarded?.();
      } catch (error) {
        if (error instanceof ReviewApiError && error.status === 409) {
          setForcePrompt(true);
          setMessage(error.message);
        } else if (error instanceof ReviewApiError && error.status === 503) {
          setMessage(error.message);
          void refreshDetail();
          void refreshGenerations();
        } else {
          setMessage(errorText(error));
        }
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
      setMessage("Elige al menos una versión para algún elemento.");
      return;
    }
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
    }
  };

  const confirmGeneration = async () => {
    if (!dialog) return;
    const items = dialog.items;
    setDialog(null);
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

  if (!detail) {
    return (
      <section data-screen="review">
        <h1>Revisión</h1>
        <p>{message || "Cargando la sesión…"}</p>
      </section>
    );
  }

  return (
    <section data-screen="review">
      <h1>Revisión</h1>
      {videoWarning && (
        <p role="status" class="aviso" data-testid="video-warning">
          {videoWarning}
        </p>
      )}
      {message && (
        <p role="alert" class="error">
          {message}
        </p>
      )}
      {forcePrompt && (
        <div role="dialog" aria-label="Confirmar descarte igualmente">
          <p>La sesión está conservada. ¿Descartarla igualmente?</p>
          <button type="button" onClick={() => void discardNow(true)}>
            Descartar igualmente
          </button>
          <button type="button" onClick={() => setForcePrompt(false)}>
            Cancelar
          </button>
        </div>
      )}

      {videoUrl && (
        <video controls data-testid="review-video" src={videoUrl} aria-label="Vídeo de la sesión" />
      )}

      <Waveform
        config={config}
        sessionId={sessionId}
        sampleRate={detail.sample_rate}
        onRegionChange={(start, end) => setDraft({ start, end })}
      />
      {draft && (
        <p>
          Región marcada: {draft.start}–{draft.end} muestras{" "}
          <button type="button" onClick={addDraftFragment}>
            Añadir como fragmento
          </button>
        </p>
      )}

      {elements.map((element) => (
        <fieldset key={element.id}>
          <legend>
            {elementLabel(element)} ({element.startSample}–{element.endSample})
          </legend>
          <div role="group" aria-label={`Versiones de ${elementLabel(element)}`}>
            {ALL_VARIANTS.map((variant) => (
              <label key={variant}>
                <input
                  type="checkbox"
                  checked={element.variants.includes(variant)}
                  onChange={() =>
                    setElements((prev) => toggleVariant(prev, element.id, variant))
                  }
                />{" "}
                {VARIANT_LABELS[variant]}
              </label>
            ))}
          </div>
          {elementErrors[element.id] && (
            <p role="alert" class="error">
              {elementErrors[element.id]}
            </p>
          )}
        </fieldset>
      ))}

      <button type="button" data-testid="generate-versions" onClick={() => void prepareGeneration()}>
        Generar versiones elegidas
      </button>

      <label>
        <input
          type="checkbox"
          checked={discardAtEnd}
          onChange={(event) => {
            autoDiscardDone.current = false;
            setDiscardAtEnd((event.target as HTMLInputElement).checked);
          }}
        />{" "}
        Descartar al terminar
      </label>

      <h2>Versiones</h2>
      {ownVersions.length === 0 ? (
        <p>Todavía no hay versiones para esta sesión.</p>
      ) : (
        <ul>
          {ownVersions.map((version) => (
            <li key={version.gid}>
              <span>
                {version.gid} · {version.variant} · {version.selection}:{" "}
                {STATUS_LABELS[version.status] ?? version.status}
                {version.reason ? ` (${version.reason})` : ""}
                {version.path ? ` — ${version.path}` : ""}
              </span>{" "}
              {(version.status === "queued" || version.status === "running") && (
                <button type="button" onClick={() => void actOnVersion(version, "abandon")}>
                  Abandonar
                </button>
              )}
              {version.status === "failed" && (
                <>
                  <button type="button" onClick={() => void actOnVersion(version, "retry")}>
                    Reintentar
                  </button>{" "}
                  <button type="button" onClick={() => void actOnVersion(version, "abandon")}>
                    Abandonar
                  </button>
                </>
              )}
              {version.status === "abandoned" && (
                <button type="button" onClick={() => void actOnVersion(version, "retry")}>
                  Reintentar
                </button>
              )}
            </li>
          ))}
        </ul>
      )}

      <div>
        <button
          type="button"
          onClick={() => {
            void keepSession(config, sessionId)
              .then(() => refreshDetail())
              .catch((error: unknown) => setMessage(errorText(error)));
          }}
        >
          Conservar
        </button>{" "}
        <button
          type="button"
          data-testid="discard-session"
          disabled={liveOwn}
          onClick={() => setDiscardConfirm(true)}
        >
          Descartar
        </button>
        {liveOwn && <span> Hay una generación en curso; espera a que termine.</span>}
        {onExit && (
          <button type="button" onClick={onExit}>
            Salir de la revisión
          </button>
        )}
      </div>

      {discardConfirm && (
        <div role="dialog" aria-label="Confirmar descarte">
          <p>Se descartará la sesión y su material temporal. Los vídeos ya guardados no se tocan.</p>
          <button type="button" onClick={() => void discardNow(false)}>
            Confirmar descarte
          </button>{" "}
          <button type="button" onClick={() => setDiscardConfirm(false)}>
            Cancelar
          </button>
        </div>
      )}

      {dialog && (
        <div role="dialog" aria-label="Avisos de límites" data-testid="boundary-dialog">
          <h2>Revisa los límites</h2>
          {dialog.items.map((item) => (
            <fieldset key={item.element.id}>
              <legend>{elementLabel(item.element)}</legend>
              {item.element.kind !== "fragment" && item.check.crossing.length > 0 && (
                <p>
                  {item.element.kind === "take"
                    ? "Si un límite cruza un segmento, su versión en vivo no se generará; crea un fragmento ajustado."
                    : "Hay límites que cruzan segmentos."}
                </p>
              )}
              {item.element.kind === "session" &&
                item.check.phrase_warnings.map((warning, index) => (
                  <p key={index}>
                    Posible corte de frase en el límite de {warning.boundary === "start" ? "inicio" : "fin"}; la sesión completa se conserva entera.
                  </p>
                ))}
              {item.element.kind === "fragment" &&
                (["start", "end"] as const).map((boundary) => {
                  const crossing = item.check.crossing.find((c) => c.boundary === boundary);
                  const warning = item.check.phrase_warnings.find(
                    (w) => w.boundary === boundary,
                  );
                  if (!crossing && !warning) return null;
                  return (
                    <label key={boundary}>
                      Límite de {boundary === "start" ? "inicio" : "fin"}{" "}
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
                        <option value="keep_original">Mantener el original</option>
                        {crossing && (
                          <option value="move_to_segment_edge">
                            Mover al borde del segmento ({crossing.edge_sample})
                          </option>
                        )}
                        {warning && (
                          <option value="move_to_silence_midpoint">
                            Mover al punto medio del silencio ({warning.proposal_sample})
                          </option>
                        )}
                      </select>
                    </label>
                  );
                })}
            </fieldset>
          ))}
          <button type="button" data-testid="generate-cancel" onClick={() => setDialog(null)}>
            Cancelar
          </button>{" "}
          <button type="button" data-testid="generate-confirm" onClick={() => void confirmGeneration()}>
            Confirmar generación
          </button>
        </div>
      )}
    </section>
  );
}
