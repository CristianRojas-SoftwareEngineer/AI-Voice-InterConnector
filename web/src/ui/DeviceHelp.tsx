// Qué hacer cuando la cámara o el micrófono no están disponibles.

import type { DeviceProblem } from "../audio/devices";

const TITLES: Record<DeviceProblem, string> = {
  blocked: "El navegador tiene bloqueada la cámara o el micrófono",
  dismissed: "Falta tu permiso para usar la cámara y el micrófono",
  system: "Windows no deja que el navegador use la cámara o el micrófono",
  missing: "No se encontró una cámara o un micrófono",
  busy: "Otro programa está usando la cámara o el micrófono",
  unknown: "No se pudieron abrir la cámara y el micrófono",
};

const HINTS: Record<Exclude<DeviceProblem, "blocked">, string> = {
  dismissed: "Pulsa «Reintentar» y elige «Permitir» cuando el navegador te pregunte.",
  system:
    "Abre Configuración de Windows, entra en «Privacidad y seguridad» y activa el acceso a la cámara y al micrófono para las aplicaciones de escritorio. Después pulsa «Reintentar».",
  missing: "Conéctalos, comprueba que Windows los reconoce y pulsa «Reintentar».",
  busy: "Cierra las videollamadas o programas de grabación que tengas abiertos y pulsa «Reintentar».",
  unknown: "Desconecta y vuelve a conectar los dispositivos, y pulsa «Reintentar».",
};

interface DeviceHelpProps {
  problem: DeviceProblem;
  /** Qué ocurrirá por sí solo al conceder el permiso. */
  afterwards: string;
}

export function DeviceHelp({ problem, afterwards }: DeviceHelpProps) {
  return (
    <div role="alert" class="notice error stack" data-testid="device-help">
      <strong>{TITLES[problem]}</strong>
      {problem !== "blocked" ? (
        <p>{HINTS[problem]}</p>
      ) : (
        <>
          <p>Como elegiste bloquearlos, ya no volverá a preguntarte. Para permitirlos:</p>
          <ol class="help-steps">
            <li>
              Pulsa el icono que está justo a la izquierda de la dirección, arriba en la ventana.
              <div class="address-bar" aria-hidden="true">
                <svg width="20" height="20" viewBox="0 0 24 24">
                  <path
                    d="M3 8h8M17 8h4M3 16h4M13 16h8"
                    stroke="currentColor"
                    stroke-width="2"
                    stroke-linecap="round"
                  />
                  <circle cx="14" cy="8" r="3" fill="none" stroke="currentColor" stroke-width="2" />
                  <circle cx="10" cy="16" r="3" fill="none" stroke="currentColor" stroke-width="2" />
                </svg>
                <span>{location.host}/app</span>
              </div>
              <span class="muted small">Según el navegador, puede verse como una «i» o un candado.</span>
            </li>
            <li>Activa «Cámara» y «Micrófono», o elige «Permitir» en los dos.</li>
            <li>{afterwards}</li>
          </ol>
        </>
      )}
    </div>
  );
}
