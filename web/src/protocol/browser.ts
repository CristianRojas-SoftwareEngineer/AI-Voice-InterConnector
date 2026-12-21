// Comprobación de navegador soportado (RF-28) y de capacidades para la demo.
//
// Sin crear contexto de audio todavía. Algoritmo fijado por el plan:
// 1. Si `navigator.userAgentData.brands` trae marcas: buscar primero
//    `Microsoft Edge` y después `Google Chrome` (Edge declara también
//    Chrome); se toma la versión mayor entera del campo `version` de la
//    marca elegida y se exige 159 o superior.
// 2. Si `brands` está vacío, ausente o sin ninguna de las dos marcas: cadena
//    de agente, buscando primero `Edg/<n>` y después `Chrome/<n>` con la
//    misma exigencia. La ausencia de ambos tokens (Firefox, Safari) rechaza.
// 3. Además deben existir `MediaRecorder`, `AudioWorklet` y
//    `AudioContext.prototype.getOutputTimestamp`.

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

export const MINIMUM_CHROMIUM_MAJOR = 159;

const EDGE_BRAND = "Microsoft Edge";
const CHROME_BRAND = "Google Chrome";

function looksLikeBlockedMessage(detail: string): string {
  return `Este navegador no es compatible con la demo: ${detail}. Usa Chrome o Edge actualizado (versión ${MINIMUM_CHROMIUM_MAJOR} o superior).`;
}

function majorVersion(version: string): number | null {
  const parsed = Number.parseInt(version, 10);
  return Number.isFinite(parsed) ? parsed : null;
}

function brandMajor(
  brands: ReadonlyArray<{ brand: string; version: string }>,
  wanted: string,
): number | null {
  for (const entry of brands) {
    if (entry.brand === wanted) {
      return majorVersion(entry.version);
    }
  }
  return null;
}

function userAgentMajor(userAgent: string): { token: string; major: number } | null {
  const edge = /Edg\/(\d+)/.exec(userAgent);
  if (edge) return { token: "Edge", major: Number.parseInt(edge[1], 10) };
  const chrome = /Chrome\/(\d+)/.exec(userAgent);
  if (chrome) return { token: "Chrome", major: Number.parseInt(chrome[1], 10) };
  return null;
}

/// Resultado de la comprobación. `ok` es falso si el navegador no es Chrome
/// ni Edge, si su versión mayor es menor que la mínima, o si falta alguna de
/// las tres capacidades exigidas.
export function checkBrowserSupport(env: BrowserEnvironment): BrowserCheck {
  const brands = env.userAgentDataBrands ?? [];
  let major: number | null = null;

  const edge = brandMajor(brands, EDGE_BRAND);
  const chrome = brandMajor(brands, CHROME_BRAND);
  if (edge !== null || chrome !== null) {
    // Hay marcas conocidas: Edge tiene precedencia porque Edge también
    // declara Chrome. Con marcas presentes no se cae a la cadena de agente.
    major = edge ?? chrome;
  } else if (brands.length === 0 || (edge === null && chrome === null)) {
    const fromUa = userAgentMajor(env.userAgent);
    major = fromUa?.major ?? null;
  }

  if (major === null) {
    return {
      ok: false,
      message: looksLikeBlockedMessage(
        "no se detecta Chrome ni Edge, y la demo solo funciona en navegadores Chromium",
      ),
    };
  }
  if (major < MINIMUM_CHROMIUM_MAJOR) {
    return {
      ok: false,
      message: looksLikeBlockedMessage(
        `la versión ${major} es menor que la mínima ${MINIMUM_CHROMIUM_MAJOR}`,
      ),
    };
  }
  if (!env.hasMediaRecorder) {
    return {
      ok: false,
      message: looksLikeBlockedMessage("falta MediaRecorder, necesario para grabar el vídeo"),
    };
  }
  if (!env.hasAudioWorklet) {
    return {
      ok: false,
      message: looksLikeBlockedMessage("falta AudioWorklet, necesario para capturar el audio"),
    };
  }
  if (!env.hasGetOutputTimestamp) {
    return {
      ok: false,
      message: looksLikeBlockedMessage(
        "falta getOutputTimestamp, necesario para sincronizar la salida",
      ),
    };
  }
  return { ok: true, message: "" };
}
