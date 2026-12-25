// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

// Con el daemon local en marcha: node web/diagnostics/playback.mjs
// --synthetic usa cámara y audio simulados; --control comprueba la sonda.
// Solo esta ventana registra la salida. Los WAV quedan fuera del repositorio.
import { chromium } from "playwright";
import { appendFileSync, mkdtempSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";

function installProbe() {
  const frames = [];
  const arrivals = [];
  const starts = [];
  const changes = [];
  const incidents = [];
  let sessionId;
  let monitor;
  let context;
  let ready;
  let tap;
  const writes = new Set();
  function record(event) {
    const write = window.saveEvidence(event);
    writes.add(write);
    write.then(() => writes.delete(write), () => {});
  }
  const processor = `
    class Monitor extends AudioWorkletProcessor {
      constructor() {
        super();
        this.port.onmessage = () => {
          this.flush();
          this.port.postMessage(null);
        };
      }
      flush() {
        if (this.used) {
          this.port.postMessage([this.first, this.data.subarray(0, this.used)], [this.data.buffer]);
          this.used = 0;
        }
      }
      process(inputs, outputs) {
        const size = outputs[0][0].length;
        if (!this.used) {
          this.first = currentFrame;
          this.data = new Float32Array(4096);
          this.used = 0;
        }
        const samples = inputs[0][0];
        if (samples) this.data.set(samples, this.used);
        this.used += size;
        if (this.used === this.data.length) this.flush();
        return true;
      }
    }
    registerProcessor("avi-monitor", Monitor);`;

  // La rama de medición recibe la ganancia de escucha y devuelve ceros.
  // El micrófono y el grafo original conservan sus conexiones.
  window.AudioContext = class extends AudioContext {
    constructor(options) {
      super(options);
      context = this;
      const url = URL.createObjectURL(new Blob([processor], { type: "application/javascript" }));
      ready = this.audioWorklet.addModule(url).then(() => {
        tap = new AudioWorkletNode(this, "avi-monitor", { outputChannelCount: [1] });
        tap.connect(this.destination);
        tap.port.onmessage = ({ data }) => {
          if (!data || (!sessionId && !window.isControl)) return;
          frames.push(data);
          const [offset, samples] = data;
          const bytes = new Uint8Array(samples.buffer, samples.byteOffset, samples.byteLength);
          record({ offset, rate: this.sampleRate, audio: btoa(String.fromCharCode(...bytes)) });
        };
      }).finally(() => URL.revokeObjectURL(url));
    }
  };
  window.WebSocket = class extends WebSocket {
    constructor(...args) {
      super(...args);
      if (!this.url.endsWith("/ws/session")) return;
      this.addEventListener("message", ({ data }) => {
        if (typeof data === "string") {
          const event = JSON.parse(data);
          if (event.type === "session.ready") {
            sessionId = event.session_id;
            record({ sessionId, rate: context.sampleRate });
          }
          if (event.type === "incident") incidents.push(event);
        } else {
          const view = new DataView(data);
          arrivals.push({
            id: view.getUint32(1, true), seq: view.getUint32(5, true),
            arrival: context.currentTime, pcm: new Int16Array(data.slice(9)),
          });
        }
      });
    }
  };
  const originalConnect = AudioBufferSourceNode.prototype.connect;
  AudioBufferSourceNode.prototype.connect = function (target, ...args) {
    if (this.context === context && target instanceof GainNode && target !== monitor) {
      monitor = target;
      if (!tap) throw new Error("La sonda aún no está lista.");
      target.connect(tap);
    }
    return originalConnect.call(this, target, ...args);
  };
  const originalStart = AudioBufferSourceNode.prototype.start;
  AudioBufferSourceNode.prototype.start = function (when, ...args) {
    if (this.context === context) {
      const arrival = arrivals[starts.length];
      if (arrival) {
        starts.push({ when, programmed: context.currentTime, buffer: this.buffer });
        record({ id: arrival.id, seq: arrival.seq, arrival: arrival.arrival,
          when, programmed: context.currentTime, samples: this.buffer.length });
      }
    }
    return originalStart.call(this, when, ...args);
  };
  let closed;
  const close = AudioContext.prototype.close;
  AudioContext.prototype.close = function () {
    if (this !== context || !tap) return close.call(this);
    window.probeClosing = true;
    closed = new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("Falta el final de la medición.")), 2000);
      tap.port.addEventListener("message", ({ data }) => {
        if (data === null) {
          clearTimeout(timer);
          resolve();
        }
      });
      tap.port.postMessage("flush");
    }).finally(() => close.call(this));
    return closed;
  };

  document.addEventListener("change", event => {
    if (event.target.matches('[data-testid="monitor-toggle"]')) {
      changes.push({ time: context.currentTime, enabled: event.target.checked });
      record(changes.at(-1));
    }
  });
  window.control = async () => {
    window.isControl = true;
    const ctx = new AudioContext({ sampleRate: 48000 });
    await ctx.resume();
    await ready;
    const gain = ctx.createGain();
    gain.connect(ctx.destination);
    const base = ctx.currentTime + 0.1;
    // Pérdida de señal deliberada de 40 ms en el primer tono, sin
    // interrupción del calendario de bloques ni acción del usuario.
    gain.gain.setValueAtTime(0, base + 0.03);
    gain.gain.setValueAtTime(1, base + 0.07);
    for (const [seq, delay] of [0, 0.1, 0.2, 0.4].entries()) {
      const source = ctx.createBufferSource();
      source.buffer = ctx.createBuffer(1, 2400, 24000);
      const pcm = new Int16Array(2400);
      // El segundo bloque ya viene en silencio. Antes del cuarto se
      // introduce una interrupción de 100 ms entre dos tonos.
      if (seq !== 1) pcm.forEach((_, i) => { pcm[i] = 8000 * Math.sin(i * Math.PI / 12); });
      source.buffer.getChannelData(0).set(Float32Array.from(pcm, x => x / 32768));
      arrivals.push({ id: 0, seq, arrival: ctx.currentTime, pcm });
      source.connect(gain);
      const end = new Promise(resolve => { source.onended = resolve; });
      source.start(base + delay);
      if (seq === 3) await end;
    }
    await ctx.close();
  };

  window.measure = async () => {
    await closed;
    await Promise.all(writes);
    if (!closed || !frames.length || !starts.length || arrivals.length !== starts.length) {
      throw new Error(`Medición incompleta: ${arrivals.length} bloques, ${starts.length} programados.`);
    }
    const rate = context.sampleRate;
    const first = frames[0][0];
    const length = frames.at(-1)[0] + frames.at(-1)[1].length - first;
    const rendered = new Float32Array(length);
    let expected = first;
    for (const [offset, data] of frames) {
      if (offset !== expected) throw new Error("Discontinuidad en la propia sonda.");
      rendered.set(data, offset - first);
      expected += data.length;
    }
    // Referencia con los mismos bloques ya convertidos, sin depender del
    // ritmo de ejecución del hilo principal.
    const offline = new OfflineAudioContext(1, length, rate);
    const original = new Float32Array(arrivals.reduce((n, a) => n + a.pcm.length, 0));
    let cursor = 0;
    let previousEnd = 0;
    const blocks = starts.map(({ when, programmed, buffer }, i) => {
      const { id, seq, arrival, pcm } = arrivals[i];
      // El bloque convertido sobresale lo mismo por los dos lados del recibido.
      const duration = pcm.length / 24000;
      const overhang = (buffer.duration - duration) / 2;
      if (overhang < 0 || overhang > 0.01 ||
          seq !== (arrivals[i - 1]?.id === id ? arrivals[i - 1].seq + 1 : 0)) {
        throw new Error("Secuencia o tamaño de bloque incorrecto.");
      }
      const offset = Math.round((when + overhang) * rate) - first;
      const end = Math.round((when + overhang + duration) * rate) - first;
      if (offset < 0 || end > length) throw new Error("La sonda no cubrió todo el audio.");
      const source = offline.createBufferSource();
      source.buffer = buffer;
      source.connect(offline.destination);
      source.start(when - first / rate);
      const gap = seq === 0 ? 0 : offset - previousEnd;
      previousEnd = end;
      const inputOffset = cursor;
      for (const value of pcm) original[cursor++] = value / 32768;
      return { id, seq, arrival, programmed, when, offset, end, inputOffset, gap };
    });
    const reference = (await offline.startRendering()).getChannelData(0);
    function rms(samples, start, end) {
      let power = 0;
      for (let i = start; i < end; i++) power += samples[i] ** 2;
      return Math.sqrt(power / (end - start));
    }
    // Una muestra de diferencia es el redondeo de los dos extremos.
    const gaps = blocks.filter(b => b.gap > 1).map(b => ({
      id: b.id, seq: b.seq, ms: b.gap * 1000 / rate,
      renderedRms: rms(rendered, b.offset - b.gap, b.offset),
      beforeRms: rms(original, Math.max(0, b.inputOffset - 240), b.inputOffset),
      afterRms: rms(original, b.inputOffset, Math.min(original.length, b.inputOffset + 240)),
    }));
    const missing = [];
    const muted = [];
    const step = Math.round(rate / 100);
    for (let i = 0; i + step <= length; i += step) {
      if (rms(reference, i, i + step) >= 0.01 && rms(rendered, i, i + step) < 0.001) {
        const from = (first + i) / rate;
        const disabled = changes.findLast(c => c.time <= from)?.enabled === false;
        const transition = changes.some(c => c.time > from && c.time < from + 0.01);
        (disabled || transition ? muted : missing).push(i);
      }
    }
    window.received = original;
    return { sessionId, rate, first, blocks, gaps, missing, muted, changes, incidents,
      played: window.__aviPlayedLog };
  };
}

function saveWave(dir, name, rate, samples) {
  const length = samples.length;
  const wav = Buffer.alloc(44 + 2 * length);
  wav.write("RIFF");
  wav.writeUInt32LE(wav.length - 8, 4);
  wav.write("WAVEfmt ", 8);
  wav.writeUInt32LE(16, 16);
  wav.writeUInt16LE(1, 20);
  wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(rate, 24);
  wav.writeUInt32LE(rate * 2, 28);
  wav.writeUInt16LE(2, 32);
  wav.writeUInt16LE(16, 34);
  wav.write("data", 36);
  wav.writeUInt32LE(length * 2, 40);
  for (let i = 0; i < length; i++) {
    wav.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(samples[i] * 32768))), 44 + i * 2);
  }
  writeFileSync(join(dir, `${name}.wav`), wav);
  return wav.subarray(44);
}

function cpuTimes() {
  return cpus().reduce(([idle, total], { times }) => [
    idle + times.idle, total + Object.values(times).reduce((a, b) => a + b),
  ], [0, 0]);
}

const control = process.argv.includes("--control");
const synthetic = process.argv.includes("--synthetic");
const sample = fileURLToPath(new URL("../../crates/avi-stt/tests/assets/corpus_synthesis_16k.wav", import.meta.url));
const browser = await chromium.launch({
  channel: "chrome", headless: control || synthetic,
  args: synthetic ? ["--use-fake-device-for-media-stream", "--use-fake-ui-for-media-stream",
    `--use-file-for-fake-audio-capture=${sample}`] : ["--autoplay-policy=no-user-gesture-required"],
});
let timer;
const cpu = [];
const dir = mkdtempSync(join(tmpdir(), "avi-playback-"));
const raw = join(dir, "rendered.f32");
const journal = join(dir, "events.jsonl");
console.log("Directorio de medición:", dir);
let rate, first, next;
function persist({ audio, ...event }) {
  if (audio) {
    const bytes = Buffer.from(audio, "base64");
    first ??= event.offset;
    rate ??= event.rate;
    assert.equal(event.rate, rate);
    assert.equal(event.offset, next ?? first);
    appendFileSync(raw, bytes);
    next = event.offset + bytes.length / 4;
    event.count = bytes.length / 4;
  }
  appendFileSync(journal, JSON.stringify(event) + "\n");
}
function renderedWave(name) {
  const bytes = readFileSync(raw);
  saveWave(dir, name, rate, new Float32Array(bytes.buffer, bytes.byteOffset, bytes.length / 4));
}
try {
  const page = await browser.newPage();
  await page.exposeFunction("saveEvidence", persist);
  await page.addInitScript(installProbe);
  const port = Number(process.env.AVI_DAEMON_PORT || 8765);
  await page.goto(`http://127.0.0.1:${port}/app/`, { waitUntil: "networkidle" });
  if (control) {
    await page.evaluate(() => window.control());
  } else {
    await page.evaluate(() => { document.title = "Prueba de audio T3"; });
    if (synthetic) await page.getByTestId("prepare-start").click();
    await page.waitForFunction(() => document.querySelector("video")?.srcObject != null,
      null, { timeout: synthetic ? 15000 : 0 });
    let last = cpuTimes();
    timer = setInterval(() => {
      const now = cpuTimes();
      cpu.push({ time: Date.now(), percent: 100 * (1 - (now[0] - last[0]) / (now[1] - last[1])) });
      persist(cpu.at(-1));
      last = now;
    }, 1000);
    if (synthetic) {
      await page.waitForFunction(() => window.__aviPlayedLog?.length >= 3, null, { timeout: 60000 });
      await page.getByTestId("stop-session").click();
    }
    await page.waitForFunction(() => window.probeClosing, null, { timeout: synthetic ? 50000 : 0 });
    clearInterval(timer);
  }
  const report = await page.evaluate(() => window.measure());
  report.cpu = cpu;
  report.browser = browser.version();
  report.mode = control ? "control" : synthetic ? "synthetic" : "manual";
  assert.equal(first, report.first);
  renderedWave("rendered");
  const receivedBytes = await page.evaluate(() => {
    const bytes = new Uint8Array(Int16Array.from(window.received, x => x * 32768).buffer);
    const parts = [];
    for (let i = 0; i < bytes.length; i += 32768) {
      parts.push(btoa(String.fromCharCode(...bytes.subarray(i, i + 32768))));
    }
    return parts;
  });
  const received = Buffer.concat(receivedBytes.map(part => Buffer.from(part, "base64")));
  saveWave(dir, "received", 24000, Float32Array.from(
    new Int16Array(received.buffer, received.byteOffset, received.length / 2), x => x / 32768));
  const root = process.env.AVI_DATA_DIR ?? (process.platform === "win32"
    ? join(process.env.LOCALAPPDATA, "ai-voice-interconnector", "data") : null);
  if (!control && root && /^[a-z0-9-]+$/.test(report.sessionId ?? "")) {
    const folder = join(root, "sessions", report.sessionId);
    try {
      report.pcmMatch = received.equals(readFileSync(join(folder, "live-output.pcm")));
      const events = readFileSync(join(folder, "events.jsonl"), "utf8").trim().split("\n").map(JSON.parse);
      report.persisted = events.filter(e => e.type === "output.played")
        .map(e => [e.segment_id, e.reported_input_sample]);
    } catch (error) {
      report.storeError = error.message;
    }
  }
  writeFileSync(join(dir, "report.json"), JSON.stringify(report, null, 2));
  console.log(dir, report.sessionId ?? "control", report.blocks.length, "bloques", report.gaps,
    report.missing.length, "ventanas con señal ausente");
  if (control) {
    assert.deepEqual(report.gaps.map(g => [g.seq, g.ms]), [[3, 100]]);
    assert.equal(report.gaps[0].renderedRms, 0);
    assert.ok(report.missing.length >= 3 && report.missing.length <= 4);
    const firstTone = report.blocks[0];
    assert.ok(report.missing.every(i => i >= firstTone.offset && i < firstTone.end));
  } else if (report.pcmMatch !== true || report.storeError || report.missing.length ||
             report.gaps.length || report.incidents.length || !report.played?.length) {
    console.error("Medición incompleta, discrepancia de audio o interrupciones. Revisa report.json.");
    process.exitCode = 1;
  }
  unlinkSync(raw);
} catch (error) {
  if (next) renderedWave("partial");
  console.error("Medición incompleta. Se conserva la evidencia recibida en", dir, error.message);
  process.exitCode = 1;
} finally {
  clearInterval(timer);
  await browser.close();
}
