// Reproducción de la revisión: el vídeo lleva el audio y la línea temporal lo
// sigue. Las posiciones se expresan en segundos del audio original, que es
// donde se marcan tomas y fragmentos; el vídeo arrancó unas décimas después,
// así que cada posición se traduce con la alineación medida por el daemon.

import type { RefObject } from "preact";
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import type { SessionAlignment } from "../protocol/api";

/** Segundo del audio original que corresponde a uno del vídeo. */
export function toOriginalSecs(videoSecs: number, alignment: SessionAlignment): number {
  return videoSecs * (1 + alignment.drift_ppm / 1e6) + alignment.offset_secs;
}

/** Segundo del vídeo que corresponde a uno del audio original. */
export function toVideoSecs(originalSecs: number, alignment: SessionAlignment): number {
  return Math.max(0, (originalSecs - alignment.offset_secs) / (1 + alignment.drift_ppm / 1e6));
}

export interface Playback {
  /** Posición actual en segundos del audio original. */
  position: number;
  playing: boolean;
  seek: (secs: number) => void;
  /** Reproduce o pausa desde la posición actual, hasta el final. */
  toggle: () => void;
  /** Reproduce solo un intervalo y vuelve a su inicio al terminar. */
  playRange: (startSecs: number, endSecs: number) => void;
}

export function usePlayback(
  videoRef: RefObject<HTMLVideoElement | null>,
  alignment: SessionAlignment,
  durationSecs: number,
): Playback {
  const [position, setPosition] = useState(0);
  const [playing, setPlaying] = useState(false);
  const range = useRef<{ start: number; end: number } | null>(null);

  const seek = useCallback(
    (secs: number) => {
      const target = Math.min(Math.max(0, secs), durationSecs);
      range.current = null;
      setPosition(target);
      if (videoRef.current) videoRef.current.currentTime = toVideoSecs(target, alignment);
    },
    [alignment, durationSecs, videoRef],
  );

  const play = useCallback(() => {
    // Una pausa antes de que arranque rechaza la promesa: no es un fallo.
    videoRef.current?.play().then(
      () => setPlaying(true),
      () => setPlaying(false),
    );
  }, [videoRef]);

  const toggle = useCallback(() => {
    if (playing) {
      videoRef.current?.pause();
      setPlaying(false);
      return;
    }
    if (position >= durationSecs - 0.05) seek(0);
    range.current = null;
    play();
  }, [durationSecs, play, playing, position, seek, videoRef]);

  const playRange = useCallback(
    (start: number, end: number) => {
      seek(start);
      range.current = { start, end };
      play();
    },
    [play, seek],
  );

  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    const follow = () => {
      const video = videoRef.current;
      if (!video) return;
      const now = Math.min(toOriginalSecs(video.currentTime, alignment), durationSecs);
      const limit = range.current?.end ?? durationSecs;
      if (now >= limit || video.ended) {
        video.pause();
        setPlaying(false);
        if (range.current) seek(range.current.start);
        else setPosition(limit);
        return;
      }
      setPosition(Math.max(0, now));
      frame = requestAnimationFrame(follow);
    };
    frame = requestAnimationFrame(follow);
    return () => cancelAnimationFrame(frame);
  }, [alignment, durationSecs, playing, seek, videoRef]);

  return { position, playing, seek, toggle, playRange };
}
