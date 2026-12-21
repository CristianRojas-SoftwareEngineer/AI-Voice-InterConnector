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
    <section data-screen="recover">
      <h1>Recuperar sesión</h1>
      <p>
        Una sesión quedó interrumpida. Puedes recuperarla para revisarla o descartar su
        material temporal; el último instante puede estar incompleto.
      </p>
      {message && (
        <p role="alert" class="error">
          {message}
        </p>
      )}
      {sessions.length === 0 ? (
        <p>No hay sesiones recuperables.</p>
      ) : (
        <ul>
          {sessions.map((session) => (
            <li key={session.id}>
              <span>
                {session.id} · {session.created_at}
              </span>{" "}
              <button
                type="button"
                data-testid={`recover-${session.id}`}
                onClick={() => {
                  recoverSession(config, session.id)
                    .then(() => onRecovered(session.id))
                    .catch((error: unknown) =>
                      setMessage(
                        error instanceof Error ? error.message : "No se pudo recuperar la sesión.",
                      ),
                    );
                }}
              >
                Recuperar
              </button>{" "}
              <button type="button" onClick={() => void discard(session.id, false)}>
                Descartar
              </button>
              {forceFor === session.id && (
                <>
                  {" "}
                  <span>Está conservada.</span>{" "}
                  <button type="button" onClick={() => void discard(session.id, true)}>
                    Descartar igualmente
                  </button>
                </>
              )}
            </li>
          ))}
        </ul>
      )}
      {onExit && (
        <button type="button" onClick={onExit}>
          Ir a la preparación
        </button>
      )}
    </section>
  );
}
