// Línea temporal de la sesión con wavesurfer.js: carga el WAV del original
// con el token en cabecera (nunca una URL directa). Solo dibuja: un clic pide
// mover la reproducción y un arrastre marca una región; el cursor sigue la
// posición que recibe.

import { useEffect, useRef, useState } from "preact/hooks";
import WaveSurfer from "wavesurfer.js";
import RegionsPlugin from "wavesurfer.js/dist/plugins/regions.js";
import TimelinePlugin from "wavesurfer.js/dist/plugins/timeline.js";
import { fetchSessionBinary, type ApiConfig } from "../protocol/api";
import { formatClock } from "../ui/format";

interface WaveformProps {
  config: ApiConfig;
  sessionId: string;
  /** Posición del cursor, en segundos. */
  position: number;
  /** Hay una región marcada; al quitarla se borra de la onda. */
  marked: boolean;
  onSeek: (secs: number) => void;
  onRegion: (startSecs: number, endSecs: number) => void;
}

export function Waveform({
  config,
  sessionId,
  position,
  marked,
  onSeek,
  onRegion,
}: WaveformProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const callbacks = useRef({ onSeek, onRegion });
  callbacks.current = { onSeek, onRegion };
  const surferRef = useRef<WaveSurfer | null>(null);
  const regionsRef = useRef<ReturnType<typeof RegionsPlugin.create> | null>(null);
  const [errorMessage, setErrorMessage] = useState("");
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let destroyed = false;
    let wavesurfer: WaveSurfer | null = null;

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
          plugins: [
            regions,
            TimelinePlugin.create({
              style: { color: "#afbdd2", fontSize: "12px" },
              secondaryLabelOpacity: 1,
              formatTimeCallback: formatClock,
            }),
          ],
          height: 88,
          waveColor: "#a98247",
          progressColor: "#f0b45e",
          cursorColor: "#ebf0f8",
          cursorWidth: 2,
        });
        wavesurfer.on("interaction", (secs) => callbacks.current.onSeek(secs));
        regions.on("region-created", (created) => {
          // Una sola región a la vez: la nueva sustituye a la anterior.
          for (const region of regions.getRegions()) {
            if (region !== created) region.remove();
          }
          callbacks.current.onRegion(created.start, created.end);
        });
        regions.on("region-updated", (region) =>
          callbacks.current.onRegion(region.start, region.end),
        );
        regions.enableDragSelection({ color: "rgba(130, 205, 236, 0.3)" });
        await wavesurfer.loadBlob(blob);
        if (destroyed) return;
        surferRef.current = wavesurfer;
        regionsRef.current = regions;
        setLoading(false);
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
      surferRef.current = null;
      regionsRef.current = null;
      wavesurfer?.destroy();
    };
  }, [config, sessionId]);

  useEffect(() => {
    surferRef.current?.setTime(position);
  }, [position, loading]);

  useEffect(() => {
    if (!marked) regionsRef.current?.clearRegions();
  }, [marked]);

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
