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
  const [loading, setLoading] = useState(true);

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
          plugins: [regions, TimelinePlugin.create({ style: { color: "#afbdd2", fontSize: "12px" } })],
          height: 88,
          waveColor: "#a98247",
          progressColor: "#f0b45e",
          cursorColor: "#ebf0f8",
        });
        const emit = (region: { start: number; end: number }) => {
          callbackRef.current?.(
            Math.round(region.start * sampleRate),
            Math.round(region.end * sampleRate),
          );
        };
        regions.on("region-created", (created) => {
          // Una sola región a la vez: la nueva sustituye a la anterior.
          for (const region of regions.getRegions()) {
            if (region !== created) region.remove();
          }
          emit(created);
        });
        regions.on("region-updated", emit);
        regions.enableDragSelection({ color: "rgba(235, 240, 248, 0.2)" });
        await wavesurfer.loadBlob(blob);
        if (!destroyed) setLoading(false);
      } catch {
        if (!destroyed) {
          setLoading(false);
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
    <section class="stack-tight" aria-label="Línea temporal del audio original">
      <div ref={containerRef} class="waveform" data-testid="waveform" />
      {loading && <p class="busy muted small">Cargando el audio…</p>}
      {errorMessage && (
        <p role="alert" class="notice error">
          {errorMessage}
        </p>
      )}
    </section>
  );
}
