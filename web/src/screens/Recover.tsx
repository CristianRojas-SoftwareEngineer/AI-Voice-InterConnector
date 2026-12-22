// Diálogo de recuperación: ofrece recuperar o descartar las sesiones cuyo
// estado quedó recuperable tras un cierre inesperado.

import { useEffect, useState } from "preact/hooks";
import {
  discardSession,
  listSessions,
  recoverSession,
  ReviewApiError,
  type ApiConfig,
  type SessionSummary,
} from "../protocol/api";
import { formatDate, LANGUAGE_LABELS } from "../ui/format";

interface RecoverProps {
  config: ApiConfig;
  onRecovered: (sessionId: string) => void;
  onExit?: () => void;
}

export function Recover({ config, onRecovered, onExit }: RecoverProps) {
  const [sessions, setSessions] = useState<SessionSummary[]>([]);
  const [message, setMessage] = useState("");
  const [forceFor, setForceFor] = useState<string | null>(null);

  const reload = async () => {
    try {
      const all = await listSessions(config);
      setSessions(all.filter((session) => session.status === "recoverable"));
    } catch (error) {
      setMessage(error instanceof Error ? error.message : "No se pudieron listar las sesiones.");
    }
  };

  useEffect(() => {
    void reload();
    // Solo al montar: el diálogo se abre con la lista ya resuelta por main.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const discard = async (sessionId: string, force: boolean) => {
    try {
      await discardSession(config, sessionId, force);
      setForceFor(null);
      await reload();
    } catch (error) {
      if (error instanceof ReviewApiError && error.status === 409) {
        setForceFor(sessionId);
        setMessage(error.message);
      } else {
        setMessage(error instanceof Error ? error.message : "No se pudo descartar la sesión.");
      }
    }
  };

  return (
    <section class="screen" data-screen="recover">
      <div class="screen-head">
        <div>
          <h1>Recupera una sesión interrumpida</h1>
          <p class="muted">
            La aplicación se cerró antes de terminar. Puedes revisar lo que se guardó, aunque puede
            faltar el último instante, o descartarlo.
          </p>
        </div>
        {onExit && (
          <button type="button" onClick={onExit}>
            Decidir después
          </button>
        )}
      </div>
      {message && (
        <p role="alert" class="notice error">
          {message}
        </p>
      )}
      <div class="panel">
        {sessions.length === 0 ? (
          <p>No quedan sesiones por recuperar.</p>
        ) : (
          <ul class="list">
            {sessions.map((session) => (
              <li key={session.id}>
                <div>
                  <strong>{formatDate(session.created_at)}</strong>
                  <p class="muted small">
                    {LANGUAGE_LABELS[session.input_language] ?? session.input_language}
                    {forceFor === session.id ? ", marcada para conservar" : ""}
                  </p>
                </div>
                <div class="row">
                  <button
                    type="button"
                    class="danger compact"
                    onClick={() => void discard(session.id, forceFor === session.id)}
                  >
                    {forceFor === session.id ? "Descartar igualmente" : "Descartar"}
                  </button>
                  <button
                    type="button"
                    class="primary compact"
                    data-testid={`recover-${session.id}`}
                    onClick={() => {
                      recoverSession(config, session.id)
                        .then(() => onRecovered(session.id))
                        .catch((error: unknown) =>
                          setMessage(
                            error instanceof Error
                              ? error.message
                              : "No se pudo recuperar la sesión.",
                          ),
                        );
                    }}
                  >
                    Recuperar
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}
