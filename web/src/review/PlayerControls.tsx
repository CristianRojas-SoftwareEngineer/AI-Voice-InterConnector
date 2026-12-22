// Controles del vídeo de la revisión. Son propios porque la posición se
// comparte con la onda; en pantalla completa se amplía el conjunto, de modo
// que siguen a la vista.

import type { RefObject } from "preact";
import { useEffect, useState } from "preact/hooks";
import { formatClock } from "../ui/format";
import type { Playback } from "./playback";

interface PlayerControlsProps {
  videoRef: RefObject<HTMLVideoElement | null>;
  playerRef: RefObject<HTMLDivElement | null>;
  playback: Playback;
  durationSecs: number;
  ready: boolean;
}

export function PlayerControls({
  videoRef,
  playerRef,
  playback,
  durationSecs,
  ready,
}: PlayerControlsProps) {
  const [volume, setVolume] = useState(1);
  const [muted, setMuted] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const silent = muted || volume === 0;

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    video.volume = volume;
    video.muted = muted;
  }, [muted, ready, videoRef, volume]);

  useEffect(() => {
    // También se sale con Escape: el estado sigue al navegador.
    const update = () => setFullscreen(document.fullscreenElement === playerRef.current);
    document.addEventListener("fullscreenchange", update);
    return () => document.removeEventListener("fullscreenchange", update);
  }, [playerRef]);

  const toggleMuted = () => {
    if (volume === 0) {
      setVolume(1);
      setMuted(false);
    } else {
      setMuted(!muted);
    }
  };

  const toggleFullscreen = () => {
    const change = fullscreen
      ? document.exitFullscreen()
      : playerRef.current?.requestFullscreen();
    // Si el navegador lo rechaza, la vista normal sigue siendo válida.
    change?.catch(() => setFullscreen(false));
  };

  const muteLabel = silent ? "Activar el sonido" : "Silenciar";
  const fullscreenLabel = fullscreen ? "Salir de pantalla completa" : "Pantalla completa";

  return (
    <div class="row transport" role="group" aria-label="Controles del vídeo">
      <button type="button" class="play" disabled={!ready} onClick={playback.toggle}>
        {playback.playing ? "Pausar" : "Reproducir"}
      </button>
      <button
        type="button"
        class="quiet"
        disabled={!ready}
        aria-label="Atrás 5 segundos"
        onClick={() => playback.seek(playback.position - 5)}
      >
        −5 s
      </button>
      <button
        type="button"
        class="quiet"
        disabled={!ready}
        aria-label="Adelante 5 segundos"
        onClick={() => playback.seek(playback.position + 5)}
      >
        +5 s
      </button>
      <span class="numeric" data-testid="playback-position">
        {formatClock(playback.position)} de {formatClock(durationSecs)}
      </span>
      <button
        type="button"
        class="quiet icon"
        disabled={!ready}
        aria-label={muteLabel}
        title={muteLabel}
        onClick={toggleMuted}
      >
        <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
          <path d="M3 9v6h4l5 4V5L7 9z" fill="currentColor" />
          <path
            d={silent ? "M16 9l6 6M22 9l-6 6" : "M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"}
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
          />
        </svg>
      </button>
      <input
        type="range"
        min={0}
        max={1}
        step={0.05}
        value={muted ? 0 : volume}
        disabled={!ready}
        aria-label="Volumen"
        onInput={(event) => {
          setVolume(Number((event.target as HTMLInputElement).value));
          setMuted(false);
        }}
      />
      <button
        type="button"
        class="quiet icon"
        disabled={!ready}
        aria-label={fullscreenLabel}
        title={fullscreenLabel}
        onClick={toggleFullscreen}
      >
        <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
          <path
            d={
              fullscreen
                ? "M9 4v5H4M15 4v5h5M9 20v-5H4M15 20v-5h5"
                : "M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"
            }
            fill="none"
            stroke="currentColor"
            stroke-width="2"
          />
        </svg>
      </button>
    </div>
  );
}
