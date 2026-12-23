// Qué hacer cuando la cámara o el micrófono no están disponibles.

import type { Device, DeviceProblem } from "../audio/devices";

type BlockedText = Record<"title" | "intro" | "step", string>;

/** Textos del bloqueo según qué esté bloqueado; `unknown` si no se pudo consultar. */
const BLOCKED: Record<Device | "both" | "unknown", BlockedText> = {
  camera: {
    title: "El navegador tiene bloqueada la cámara",
    intro: "Como elegiste bloquearla, ya no volverá a preguntarte. Para permitirla:",
    step: "Activa «Cámara» o elige «Permitir».",
  },
  microphone: {
    title: "El navegador tiene bloqueado el micrófono",
    intro: "Como elegiste bloquearlo, ya no volverá a preguntarte. Para permitirlo:",
    step: "Activa «Micrófono» o elige «Permitir».",
  },
  both: {
    title: "El navegador tiene bloqueados la cámara y el micrófono",
    intro: "Como elegiste bloquearlos, ya no volverá a preguntarte. Para permitirlos:",
    step: "Activa «Cámara» y «Micrófono», o elige «Permitir» en los dos.",
  },
  unknown: {
    title: "El navegador tiene bloqueada la cámara o el micrófono",
    intro: "Como elegiste bloquearlos, ya no volverá a preguntarte. Para permitirlos:",
    step: "Activa «Cámara» y «Micrófono», o elige «Permitir» en los dos.",
  },
};

const TITLES: Record<Exclude<DeviceProblem, "blocked">, string> = {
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
  /** Los que el navegador tiene bloqueados, si se pudo consultar. */
  blocked: Device[];
  /** Qué ocurrirá por sí solo al conceder el permiso. */
  afterwards: string;
}

export function DeviceHelp({ problem, blocked, afterwards }: DeviceHelpProps) {
  const text = BLOCKED[blocked.length > 1 ? "both" : (blocked[0] ?? "unknown")];
  return (
    <div role="alert" class="notice error stack" data-testid="device-help">
      <strong>{problem === "blocked" ? text.title : TITLES[problem]}</strong>
      {problem !== "blocked" ? (
        <p>{HINTS[problem]}</p>
      ) : (
        <>
          <p>{text.intro}</p>
          <ol class="help-steps">
            <li>
              Arriba en esta ventana, pulsa el primer icono de la barra de direcciones. Suele ser
              una «i».
              <div class="address-bar" aria-hidden="true">
                <svg width="20" height="20" viewBox="0 0 24 24">
                  <path d="M19 12H5M11 6l-6 6 6 6" />
                </svg>
                <svg width="20" height="20" viewBox="0 0 24 24">
                  <path d="M20 12a8 8 0 1 1-2.3-5.6M20 3.5V8h-4.5" />
                </svg>
                <div>
                  <svg width="20" height="20" viewBox="0 0 24 24">
                    <circle cx="12" cy="12" r="9" />
                    <path d="M12 11v5M12 7.6v.01" />
                  </svg>
                  <span>
                    <span class="muted">dominio</span>/app
                  </span>
                </div>
              </div>
            </li>
            <li>{text.step}</li>
            <li>{afterwards}</li>
          </ol>
        </>
      )}
    </div>
  );
}
