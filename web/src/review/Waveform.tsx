// Línea temporal de la sesión con wavesurfer.js: carga el WAV del original
// con el token en cabecera (nunca una URL directa) y emite los cambios de
// región en muestras de entrada.

import { useEffect, useRef, useState } from "preact/hooks";
import WaveSurfer from "wavesurfer.js";
import RegionsPlugin from "wavesurfer.js/dist/plugins/regions.js";
import TimelinePlugin from "wavesurfer.js/dist/plugins/timeline.js";
import { fetchSessionBinary, type ApiConfig } from "../protocol/api";

interface WaveformProps {
  config: ApiConfig;
  sessionId: string;
  sampleRate: number;
  onRegionChange?: (startSample: number, endSample: number) => void;
}

export function Waveform({ config, sessionId, sampleRate, onRegionChange }: WaveformProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const callbackRef = useRef(onRegionChange);
  callbackRef.current = onRegionChange;
  const [errorMessage, setErrorMessage] = useState("");

  useEffect(() => {
    let destroyed = false;
    let wavesurfer: ReturnType<typeof WaveSurfer.create> | null = null;

    const load = async () => {
      try {
        const blob = await fetchSessionBinary(
          config,
          `/app/api/sessions/${encodeURIComponent(sessionId)}/original`,
        );
        if (destroyed || !containerRef.current) return;
        const regions = RegionsPlugin.create();
        wavesurfer = WaveSurfer.create({
          container: containerRef.current,
          plugins: [regions, TimelinePlugin.create()],
          height: 120,
        });
        const emit = (region: { start: number; end: number }) => {
          callbackRef.current?.(
            Math.round(region.start * sampleRate),
            Math.round(region.end * sampleRate),
          );
        };
        regions.on("region-created", emit);
        regions.on("region-updated", emit);
        regions.enableDragSelection({ color: "rgba(59, 130, 246, 0.25)" });
        await wavesurfer.loadBlob(blob);
      } catch {
        if (!destroyed) {
          setErrorMessage("No se pudo cargar la línea temporal del audio original.");
        }
      }
    };

    void load();
    return () => {
      destroyed = true;
      wavesurfer?.destroy();
    };
  }, [config, sampleRate, sessionId]);

  return (
    <section aria-label="Línea temporal del audio original">
      <div ref={containerRef} data-testid="waveform" />
      {errorMessage && (
        <p role="alert" class="error">
          {errorMessage}
        </p>
      )}
    </section>
  );
}
