// Modelo de selección de la revisión, sin DOM: sesión completa, tomas y
// fragmentos libres, cada uno con sus versiones elegidas.

import type { GenerationVariant, SessionDetail } from "../protocol/api";

export type ElementKind = "session" | "take" | "fragment";

export interface ReviewElement {
  /** `session`, `take-<n>` o `fragment-<inicio>-<fin>` en el momento de crearla. */
  id: string;
  kind: ElementKind;
  startSample: number;
  endSample: number;
  variants: GenerationVariant[];
}

export const ALL_VARIANTS: GenerationVariant[] = ["original", "live", "es", "en"];

/** Elementos iniciales: la sesión completa y cada toma, sin variantes aún. */
export function buildElements(detail: SessionDetail): ReviewElement[] {
  const elements: ReviewElement[] = [
    {
      id: "session",
      kind: "session",
      startSample: 0,
      endSample: detail.final_sample,
      variants: [],
    },
  ];
  for (const take of detail.takes) {
    elements.push({
      id: `take-${take.index}`,
      kind: "take",
      startSample: take.start_sample,
      endSample: take.end_sample,
      variants: [],
    });
  }
  return elements;
}

/** Alterna una variante en un elemento; devuelve una lista nueva. */
export function toggleVariant(
  elements: ReviewElement[],
  elementId: string,
  variant: GenerationVariant,
): ReviewElement[] {
  return elements.map((element) => {
    if (element.id !== elementId) return element;
    const has = element.variants.includes(variant);
    return {
      ...element,
      variants: has
        ? element.variants.filter((value) => value !== variant)
        : [...element.variants, variant],
    };
  });
}

/**
 * Añade un fragmento libre. Los fragmentos son elementos propios: no se
 * fusionan con las tomas ni heredan sus variantes.
 */
export function addFragment(
  elements: ReviewElement[],
  startSample: number,
  endSample: number,
): ReviewElement[] {
  if (!Number.isInteger(startSample) || !Number.isInteger(endSample) || startSample >= endSample) {
    throw new RangeError("El fragmento necesita inicio menor que fin.");
  }
  return [
    ...elements,
    {
      id: `fragment-${startSample}-${endSample}`,
      kind: "fragment",
      startSample,
      endSample,
      variants: [],
    },
  ];
}

/** Elementos con al menos una variante elegida, en el orden de la lista. */
export function selectedElements(elements: ReviewElement[]): ReviewElement[] {
  return elements.filter((element) => element.variants.length > 0);
}
