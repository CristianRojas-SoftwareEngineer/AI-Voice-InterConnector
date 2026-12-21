// Algoritmo de comprobación de navegador: precedencia de Edge en marcas y
// en cadena de agente, caída a la cadena cuando faltan las marcas, versión
// mínima y capacidades exigidas.

import { describe, expect, it } from "vitest";
import { checkBrowserSupport, type BrowserEnvironment } from "./browser";

const FULL: BrowserEnvironment = {
  userAgentDataBrands: null,
  userAgent: "",
  hasMediaRecorder: true,
  hasAudioWorklet: true,
  hasGetOutputTimestamp: true,
};

const CHROME_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";
const EDGE_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36 Edg/159.0.0.0";
const FIREFOX_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
const OLD_CHROME_UA =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36";

describe("checkBrowserSupport", () => {
  it("admite Chrome 159 por la cadena de agente cuando no hay marcas", () => {
    const result = checkBrowserSupport({ ...FULL, userAgentDataBrands: [], userAgent: CHROME_UA });
    expect(result.ok).toBe(true);
  });

  it("admite Edge 159 por la cadena de agente aunque también declara Chrome", () => {
    const result = checkBrowserSupport({ ...FULL, userAgentDataBrands: null, userAgent: EDGE_UA });
    expect(result.ok).toBe(true);
  });

  it("rechaza Firefox por no traer token Chromium", () => {
    const result = checkBrowserSupport({ ...FULL, userAgentDataBrands: [], userAgent: FIREFOX_UA });
    expect(result.ok).toBe(false);
    expect(result.message).toContain("no es compatible");
  });

  it("rechaza una versión por debajo de la mínima", () => {
    const result = checkBrowserSupport({ ...FULL, userAgentDataBrands: null, userAgent: OLD_CHROME_UA });
    expect(result.ok).toBe(false);
    expect(result.message).toContain("158");
  });

  it("da precedencia a Edge en las marcas sobre Chrome", () => {
    const result = checkBrowserSupport({
      ...FULL,
      userAgentDataBrands: [
        { brand: "Chromium", version: "159" },
        { brand: "Google Chrome", version: "140" },
        { brand: "Microsoft Edge", version: "159" },
      ],
      userAgent: OLD_CHROME_UA,
    });
    expect(result.ok).toBe(true);
  });

  it("con marcas conocidas no cae a la cadena de agente", () => {
    const result = checkBrowserSupport({
      ...FULL,
      userAgentDataBrands: [{ brand: "Google Chrome", version: "120" }],
      userAgent: CHROME_UA,
    });
    expect(result.ok).toBe(false);
  });

  it("con marcas sin Chrome ni Edge cae a la cadena de agente", () => {
    const result = checkBrowserSupport({
      ...FULL,
      userAgentDataBrands: [{ brand: "Opera", version: "100" }],
      userAgent: CHROME_UA,
    });
    expect(result.ok).toBe(true);
  });

  it("exige las tres capacidades además del navegador", () => {
    expect(checkBrowserSupport({ ...FULL, userAgent: CHROME_UA, hasMediaRecorder: false }).ok).toBe(false);
    expect(checkBrowserSupport({ ...FULL, userAgent: CHROME_UA, hasAudioWorklet: false }).ok).toBe(false);
    expect(
      checkBrowserSupport({ ...FULL, userAgent: CHROME_UA, hasGetOutputTimestamp: false }).ok,
    ).toBe(false);
  });
});
