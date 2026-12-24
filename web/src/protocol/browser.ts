// Comprobación del navegador: la interfaz funciona en Chrome y Edge, con una
// versión mínima y tres capacidades de audio y vídeo.
//
// La versión sale de `navigator.userAgentData.brands` y, si no trae ninguna de
// las dos marcas, de la cadena de agente. Edge se busca primero porque también
// se declara Chrome. No se crea ningún contexto de audio para comprobarlo.

export interface BrowserEnvironment {
  userAgentDataBrands?: ReadonlyArray<{ brand: string; version: string }> | null;
  userAgent: string;
  hasMediaRecorder: boolean;
  hasAudioWorklet: boolean;
  hasGetOutputTimestamp: boolean;
}

export interface BrowserCheck {
  ok: boolean;
  message: string;
}

const MINIMUM_CHROMIUM_MAJOR = 159;

function unsupported(detail: string): BrowserCheck {
  return {
    ok: false,
    message: `Este navegador no es compatible: ${detail}. Usa Chrome o Edge actualizado (versión ${MINIMUM_CHROMIUM_MAJOR} o superior).`,
  };
}

/** Versión mayor de Edge o Chrome, o `null` si el navegador es otro. */
function chromiumMajor(env: BrowserEnvironment): number | null {
  const brands = env.userAgentDataBrands ?? [];
  const version =
    brands.find((entry) => entry.brand === "Microsoft Edge")?.version ??
    brands.find((entry) => entry.brand === "Google Chrome")?.version ??
    /Edg\/(\d+)/.exec(env.userAgent)?.[1] ??
    /Chrome\/(\d+)/.exec(env.userAgent)?.[1];
  const major = Number.parseInt(version ?? "", 10);
  return Number.isNaN(major) ? null : major;
}

/** Resultado de la comprobación, con el motivo si el navegador no sirve. */
export function checkBrowserSupport(env: BrowserEnvironment): BrowserCheck {
  const major = chromiumMajor(env);
  if (major === null) return unsupported("no es Chrome ni Edge");
  if (major < MINIMUM_CHROMIUM_MAJOR) {
    return unsupported(`la versión ${major} es menor que la mínima ${MINIMUM_CHROMIUM_MAJOR}`);
  }
  if (!env.hasMediaRecorder) {
    return unsupported("falta MediaRecorder, necesario para grabar el vídeo");
  }
  if (!env.hasAudioWorklet) {
    return unsupported("falta AudioWorklet, necesario para capturar el audio");
  }
  if (!env.hasGetOutputTimestamp) {
    return unsupported("falta getOutputTimestamp, necesario para sincronizar la salida");
  }
  return { ok: true, message: "" };
}
