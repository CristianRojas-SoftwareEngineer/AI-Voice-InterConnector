// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

// Arnés de la E2E: recompila siempre la interfaz y el binario, aprovisiona
// los bundles fijados junto al binario, arranca un daemon aislado en un
// puerto efímero y publica su dirección para los specs. Ningún paso degrada
// en silencio: si falta un recurso, el arreglo es `cargo xtask resource-gate`.

import type { FullConfig } from "@playwright/test";
import { execFile } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);
const webDir = dirname(fileURLToPath(import.meta.url));
const root = resolve(webDir, "../..");
const isWindows = process.platform === "win32";
const exeSuffix = isWindows ? ".exe" : "";

interface RunResult {
  stdout: string;
  stderr: string;
  status: number;
}

async function run(
  command: string,
  args: string[],
  env: NodeJS.ProcessEnv,
): Promise<RunResult> {
  try {
    const { stdout, stderr } = await execFileAsync(command, args, {
      cwd: root,
      env,
      maxBuffer: 64 * 1024 * 1024,
    });
    return { stdout: String(stdout), stderr: String(stderr), status: 0 };
  } catch (error) {
    const failed = error as { stdout?: string; stderr?: string; code?: number };
    return {
      stdout: String(failed.stdout ?? ""),
      stderr: String(failed.stderr ?? ""),
      status: typeof failed.code === "number" ? failed.code : 1,
    };
  }
}

async function runOrThrow(
  command: string,
  args: string[],
  env: NodeJS.ProcessEnv,
  label: string,
): Promise<string> {
  const result = await run(command, args, env);
  if (result.status !== 0) {
    throw new Error(
      `${label} falló (${result.status}):\n${result.stdout}\n${result.stderr}`,
    );
  }
  return result.stdout;
}

function bundledFile(dir: string, prefix: string): string | null {
  if (!existsSync(dir)) return null;
  const found = readdirSync(dir).find((name: string) => name.startsWith(prefix));
  return found ? join(dir, found) : null;
}

async function ffmpegFromPath(env: NodeJS.ProcessEnv): Promise<string | null> {
  const result = await run("ffmpeg", ["-version"], env);
  if (result.status !== 0) return null;
  const match = /ffmpeg version (\d+)/.exec(result.stdout);
  if (!match || Number(match[1]) < 6) return null;
  return "ffmpeg";
}

export default async function globalSetup(config: FullConfig) {
  const env: NodeJS.ProcessEnv = { ...process.env };

  await runOrThrow("cargo", ["xtask", "ui"], env, "cargo xtask ui");

  const metadataOut = await runOrThrow(
    "cargo",
    ["metadata", "--format-version", "1", "--no-deps", "--locked"],
    env,
    "cargo metadata",
  );
  const metadata = JSON.parse(metadataOut) as { target_directory: string };
  const releaseDir = join(metadata.target_directory, "release");
  const binary = join(releaseDir, `ai-voice-interconnector${exeSuffix}`);

  await runOrThrow(
    "cargo",
    ["build", "--release", "--locked", "--features", "full"],
    env,
    "cargo build --release --features full",
  );
  if (!existsSync(binary)) {
    throw new Error(`No se encontró el binario compilado: ${binary}`);
  }

  const ort = bundledFile(join(root, "ort-bundle"), "onnxruntime.");
  const engineName = `qwen_tts${exeSuffix}`;
  const enginePath = join(root, "engine-bundle", engineName);
  const engine = existsSync(enginePath) ? enginePath : null;
  const bundledFfmpeg =
    bundledFile(join(root, "ffmpeg-bundle"), "ffmpeg") ??
    (await ffmpegFromPath(env));
  if (!ort || !engine || !bundledFfmpeg) {
    throw new Error(
      "Falta un recurso fijado (ONNX Runtime, motor TTS o FFmpeg ≥ 6): aprovisiónalo con `cargo xtask resource-gate` y reintenta.",
    );
  }
  let ffmpegAbsolute = bundledFfmpeg.startsWith("/")
    || /^[A-Za-z]:/.test(bundledFfmpeg)
    ? bundledFfmpeg
    : resolve(root, bundledFfmpeg);
  if (bundledFfmpeg === "ffmpeg") {
    const locator = isWindows ? "where.exe" : "which";
    const located = await run(locator, ["ffmpeg"], env);
    const first = located.stdout.split(/\r?\n/).map((line) => line.trim()).find(Boolean);
    ffmpegAbsolute = first ?? "ffmpeg";
  }
  const ffmpegBeside = join(releaseDir, `ffmpeg${exeSuffix}`);
  if (!existsSync(ffmpegBeside) && existsSync(ffmpegAbsolute)) {
    copyFileSync(ffmpegAbsolute, ffmpegBeside);
  }
  process.env.AVI_E2E_FFMPEG = ffmpegAbsolute;

  const dataDir = mkdtempSync(join(tmpdir(), "avi-e2e-data-"));
  const videosDir = mkdtempSync(join(tmpdir(), "avi-e2e-videos-"));
  process.env.AVI_E2E_VIDEOS_DIR = videosDir;
  const daemonEnv: NodeJS.ProcessEnv = {
    ...env,
    AVI_DATA_DIR: dataDir,
    AVI_VIDEOS_DIR: videosDir,
    ORT_DYLIB_PATH: ort,
    QWEN3_TTS_BIN: engine,
    AVI_DAEMON_PORT: "0",
  };

  await runOrThrow(binary, ["daemon", "start"], daemonEnv, "daemon start");

  const pidPath = join(dataDir, "daemon.pid");
  const deadline = Date.now() + 30_000;
  let addr: string | null = null;
  while (Date.now() < deadline) {
    try {
      const parsed = JSON.parse(readFileSync(pidPath, "utf8")) as { addr?: unknown };
      if (typeof parsed.addr === "string" && parsed.addr.length > 0) {
        addr = parsed.addr;
        break;
      }
    } catch {
      // El pidfile aún no está publicado.
    }
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 250));
  }
  if (!addr) {
    throw new Error("El daemon de prueba no publicó su dirección en daemon.pid.");
  }
  const baseURL = `http://${addr}`;
  const healthDeadline = Date.now() + 30_000;
  let healthy = false;
  while (Date.now() < healthDeadline) {
    try {
      const response = await fetch(`${baseURL}/health`);
      if (response.ok) {
        healthy = true;
        break;
      }
    } catch {
      // Todavía enlazando.
    }
    await new Promise((resolveSleep) => setTimeout(resolveSleep, 250));
  }
  if (!healthy) {
    throw new Error(`El daemon de prueba no respondió en ${baseURL}/health.`);
  }
  void config;
  process.env.AVI_E2E_BASE_URL = baseURL;

  return async () => {
    try {
      await run(binary, ["daemon", "stop"], daemonEnv);
    } catch {
      // El daemon pudo haber terminado ya; los temporales se borran igual.
    }
    rmSync(dataDir, { recursive: true, force: true });
    rmSync(videosDir, { recursive: true, force: true });
  };
}
