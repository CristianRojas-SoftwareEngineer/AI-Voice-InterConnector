// Grabación de vídeo de la sesión sobre el flujo combinado ya abierto.
//
// Arranca solo tras recibir `session.ready` —para que exista `session_id`
// que declarar en `video.start`— con trozos de 1000 ms entregados al cliente
// de vídeo. El cierre es único e invocado por la parada de `capture.ts` en
// el instante de detener la cámara: espera el trozo final asíncrono de
// `stop()`, lo encola y llama a `finish()` para que el envío de `video.end`
// llegue tras las confirmaciones y ningún trozo posterior se acepte.

import type { VideoUploader } from "../protocol/videoUploader";

const PREFERRED_MIME = "video/webm;codecs=vp9,opus";
const FALLBACK_MIME = "video/webm";
const TIMESLICE_MS = 1000;

export class VideoRecorder {
  private recorder: MediaRecorder | null = null;
  private enqueueChain: Promise<void> = Promise.resolve();
  private mimeType = FALLBACK_MIME;

  constructor(private readonly uploader: VideoUploader) {}

  static pickMimeType(): string {
    if (
      typeof MediaRecorder !== "undefined" &&
      MediaRecorder.isTypeSupported(PREFERRED_MIME)
    ) {
      return PREFERRED_MIME;
    }
    return FALLBACK_MIME;
  }

  get chosenMimeType(): string {
    return this.mimeType;
  }

  async start(
    stream: MediaStream,
    sessionId: string,
    canReopen: () => boolean,
  ): Promise<void> {
    this.mimeType = VideoRecorder.pickMimeType();
    await this.uploader.start(
      { sessionId, mimeType: this.mimeType },
      canReopen,
    );
    const recorder = new MediaRecorder(stream, { mimeType: this.mimeType });
    this.recorder = recorder;
    recorder.ondataavailable = (event) => {
      if (event.data.size === 0) return;
      const data = event.data;
      this.enqueueChain = this.enqueueChain.then(async () => {
        const bytes = new Uint8Array(await data.arrayBuffer());
        this.uploader.enqueue(bytes);
      });
    };
    recorder.start(TIMESLICE_MS);
  }

  /**
   * Detiene la grabación, espera el trozo final, lo encola tras los
   * anteriores y cierra el canal. Rechaza si el cierre del canal vence su
   * propio tope (lo confirma `VideoUploader.finish`).
   */
  async stop(): Promise<void> {
    const recorder = this.recorder;
    this.recorder = null;
    if (recorder && recorder.state !== "inactive") {
      await new Promise<void>((resolve) => {
        recorder.onstop = () => resolve();
        recorder.stop();
      });
    }
    await this.enqueueChain;
    await this.uploader.finish();
  }
}
