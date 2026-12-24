// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

import { defineConfig, devices } from "@playwright/test";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const webDir = dirname(fileURLToPath(import.meta.url));
const cleanAudio = resolve(
  webDir,
  "../crates/avi-stt/tests/assets/corpus_synthesis_16k.wav",
);
if (!existsSync(cleanAudio)) {
  throw new Error(`Falta el audio sintético de la E2E: ${cleanAudio}`);
}

/**
 * Micrófono con un soplido de fondo suave (RMS 173, unos −45 dBFS): permite
 * comprobar que la sesión guardada no lo conserva. El ruido es siempre el mismo.
 */
function noisyMicrophone(source: string): string {
  const wav = readFileSync(source);
  let state = 0x12345678;
  for (let at = wav.indexOf("data") + 8; at + 1 < wav.length; at += 2) {
    state = (Math.imul(state, 1_664_525) + 1_013_904_223) >>> 0;
    const noise = Math.round((state / 2 ** 32 - 0.5) * 600);
    wav.writeInt16LE(Math.max(-32768, Math.min(32767, wav.readInt16LE(at) + noise)), at);
  }
  const noisy = join(tmpdir(), "avi-e2e-microfono.wav");
  writeFileSync(noisy, wav);
  return noisy;
}

const fakeAudio = noisyMicrophone(cleanAudio);

const launchArgs = [
  "--use-fake-device-for-media-stream",
  "--use-fake-ui-for-media-stream",
  `--use-file-for-fake-audio-capture=${fakeAudio}`,
];

export default defineConfig({
  testDir: "./e2e",
  workers: 1,
  fullyParallel: false,
  timeout: 900_000,
  globalTimeout: 1_800_000,
  globalSetup: "./e2e/global-setup.ts",
  use: {
    trace: "retain-on-failure",
  },
  projects: [
    {
      name: "chrome",
      use: {
        ...devices["Desktop Chrome"],
        channel: "chrome",
        launchOptions: { args: launchArgs },
      },
    },
    {
      name: "msedge",
      use: {
        ...devices["Desktop Chrome"],
        channel: "msedge",
        launchOptions: { args: launchArgs },
      },
    },
  ],
});
