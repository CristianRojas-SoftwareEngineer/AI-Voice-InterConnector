// Código del procesador de captura (`avi-capture`) como cadena para
// cargarlo por Blob sin acción en la configuración de Vite.
//
// El procesador reduce a mono promediando canales, cuenta fotogramas como
// único origen de la primera muestra de cada bloque `audio.in`, declara su
// `currentTime` solo en el primer mensaje, pasa la entrada a la salida hacia
// el sumidero silenciado (el micrófono nunca vuelve por los altavoces) y
// envía bloques de 20 ms. No usa `performance.now()`: no existe en ese
// ámbito. La misma lógica vive pura y probada en `pcm.ts`.

export const WORKLET_SOURCE = `
class AviCaptureProcessor extends AudioWorkletProcessor {
  constructor() {
    super();
    this.blockFrames = Math.max(1, Math.round(sampleRate * 0.02));
    this.bufferChunks = [];
    this.buffered = 0;
    this.totalFrames = 0;
    this.originDeclared = false;
    this.port.onmessage = (event) => {
      if (event.data && event.data.type === 'flush') {
        this.emitRest();
      }
    };
  }

  emitRest() {
    if (this.buffered === 0) return;
    const pcm = this.drain(this.buffered);
    this.port.postMessage({
      type: 'block',
      firstSample: this.totalFrames - this.bufferedBeforeDrain,
      samples: pcm,
    }, [pcm.buffer]);
    this.bufferedBeforeDrain = 0;
  }

  drain(count) {
    const out = new Int16Array(count);
    let written = 0;
    while (written < count && this.bufferChunks.length > 0) {
      const chunk = this.bufferChunks[0];
      const take = Math.min(chunk.length, count - written);
      for (let i = 0; i < take; i++) {
        const clamped = Math.max(-1, Math.min(1, chunk[i]));
        out[written + i] = Math.round(clamped * 32767);
      }
      written += take;
      if (take === chunk.length) {
        this.bufferChunks.shift();
      } else {
        this.bufferChunks[0] = chunk.slice(take);
      }
    }
    this.buffered -= count;
    return out;
  }

  process(inputs, outputs) {
    const input = inputs[0];
    const output = outputs[0];
    if (input && output) {
      for (let ch = 0; ch < output.length; ch++) {
        const source = input[ch] || input[0];
        if (source) output[ch].set(source.subarray(0, output[ch].length));
      }
    }
    if (!input || input.length === 0 || !input[0] || input[0].length === 0) {
      return true;
    }
    if (!this.originDeclared) {
      this.originDeclared = true;
      this.port.postMessage({ type: 'origin', currentTime: currentTime });
    }
    const frames = input[0].length;
    this.totalFrames += frames;
    const mono = new Float32Array(frames);
    for (let ch = 0; ch < input.length; ch++) {
      const data = input[ch];
      const gain = 1 / input.length;
      for (let i = 0; i < frames; i++) mono[i] += data[i] * gain;
    }
    let offset = 0;
    while (offset < frames) {
      const room = this.blockFrames - this.buffered;
      const take = Math.min(room, frames - offset);
      this.bufferChunks.push(mono.slice(offset, offset + take));
      if (this.buffered === 0) this.bufferedBeforeDrain = this.totalFrames - frames + offset;
      this.buffered += take;
      offset += take;
      if (this.buffered === this.blockFrames) {
        const firstSample = this.totalFrames - this.blockFrames;
        const pcm = this.drain(this.blockFrames);
        this.port.postMessage({ type: 'block', firstSample, samples: pcm }, [pcm.buffer]);
      }
    }
    return true;
  }
}

registerProcessor('avi-capture', AviCaptureProcessor);
`;
