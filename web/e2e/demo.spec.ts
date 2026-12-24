// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

// Recorrido de la interfaz sobre el binario de distribución: preparar,
// capturar con audio sintético y ruidoso, cambiar de modo, marcar una toma,
// detener, esperar a que la sesión esté lista y sin ruido, crear un fragmento
// en la línea temporal y generar las cuatro versiones.

import { expect, test } from "@playwright/test";
import { spawnSync } from "node:child_process";
import { readdirSync } from "node:fs";
import { join } from "node:path";

/** RMS de los tramos de 20 ms más silenciosos del sonido de un vídeo. */
function backgroundLevel(ffmpeg: string, video: string): number {
  const decoded = spawnSync(
    ffmpeg,
    ["-v", "error", "-i", video, "-f", "s16le", "-ac", "1", "-ar", "16000", "-"],
    { maxBuffer: 256 * 1024 * 1024 },
  );
  expect(decoded.status, "el vídeo revisado se decodifica").toBe(0);
  const levels: number[] = [];
  const frame = 320;
  for (let at = 0; at + frame * 2 <= decoded.stdout.length; at += frame * 2) {
    let power = 0;
    for (let i = 0; i < frame; i++) power += decoded.stdout.readInt16LE(at + i * 2) ** 2;
    levels.push(Math.sqrt(power / frame));
  }
  levels.sort((a, b) => a - b);
  return levels[Math.floor(levels.length * 0.05)] ?? Infinity;
}

test("recorrido de la interfaz hasta los cuatro MP4", async ({ page }) => {
  const base = process.env.AVI_E2E_BASE_URL ?? page.url();
  await page.goto(`${base.replace(/\/$/, "")}/app/`);

  await expect(page.getByTestId("prepare-start")).toBeEnabled();
  await page.getByTestId("prepare-start").click();

  await expect(page.getByTestId("segment-count")).toBeVisible();
  await expect
    .poll(
      async () => {
        const text = await page.getByTestId("segment-count").textContent();
        return Number(text ?? "0");
      },
      { timeout: 180_000, message: "no se cerró ningún segmento con el audio sintético" },
    )
    .toBeGreaterThan(0);

  await page.getByTestId("mode-en").click();
  await expect
    .poll(async () => page.getByTestId("applied-mode").textContent(), {
      timeout: 60_000,
    })
    .toContain("Inglés");

  await page.getByTestId("take-toggle").click();
  await expect(page.getByTestId("take-state")).toContainText("Toma en curso");
  await page.getByTestId("take-toggle").click();
  await expect(page.getByTestId("take-state")).toContainText("Sin toma");

  await page.getByTestId("stop-session").click();
  await expect(page.locator('main[data-screen="review"]')).toBeVisible({
    timeout: 120_000,
  });
  // La revisión se abre sola cuando la sesión está lista.
  await expect(page.getByTestId("waveform")).toBeVisible({ timeout: 60_000 });
  const video = page.getByTestId("review-video");
  await expect(video).toBeVisible({ timeout: 60_000 });
  await expect
    .poll(() => video.evaluate((element) => (element as HTMLVideoElement).videoWidth))
    .toBeGreaterThan(0);

  // El vídeo revisado lleva la voz limpia y no queda ningún archivo con el sonido
  // del micrófono, cuyo ruido tiene un RMS de 173.
  const ffmpeg = process.env.AVI_E2E_FFMPEG;
  expect(ffmpeg, "globalSetup debe publicar AVI_E2E_FFMPEG").toBeTruthy();
  const sessions = join(process.env.AVI_E2E_DATA_DIR!, "sessions");
  const session = join(sessions, readdirSync(sessions).sort().at(-1)!);
  expect(readdirSync(session).sort()).toEqual([
    "events.jsonl",
    "live-output.pcm",
    "original.pcm",
    "session.json",
    "video.webm",
  ]);
  expect(backgroundLevel(ffmpeg!, join(session, "video.webm"))).toBeLessThan(50);

  const box = await page.getByTestId("waveform").boundingBox();
  expect(box, "la línea temporal debe tener tamaño").not.toBeNull();
  const x1 = box!.x + box!.width * 0.05;
  const x2 = box!.x + box!.width * 0.95;
  const y = box!.y + box!.height / 2;
  await page.mouse.move(x1, y);
  await page.mouse.down();
  await page.mouse.move(x2, y, { steps: 12 });
  await page.mouse.up();
  await expect(page.getByText("Región marcada")).toBeVisible({ timeout: 15_000 });
  await page.getByRole("button", { name: "Añadir como fragmento" }).click();

  const fragment = page
    .locator("fieldset", { hasText: "Fragmento" })
    .last();
  await expect(fragment).toBeVisible();
  for (const label of ["Original", "En vivo", "Español", "Inglés"]) {
    await fragment.getByLabel(label, { exact: true }).check();
  }

  await page.getByTestId("generate-versions").click();
  const dialog = page.getByTestId("boundary-dialog");
  await expect(dialog).toBeVisible();
  const selects = dialog.locator("select");
  for (let i = 0; i < (await selects.count()); i++) {
    const values = await selects
      .nth(i)
      .locator("option")
      .evaluateAll((options) => options.map((option) => (option as HTMLOptionElement).value));
    if (values.includes("move_to_segment_edge")) {
      await selects.nth(i).selectOption("move_to_segment_edge");
    }
  }
  await page.getByTestId("generate-confirm").click();

  await expect
    .poll(
      async () => {
        const text = await page.locator("body").innerText();
        const paths = new Set(text.match(/[A-Za-z]:\\[^\r\n]*?\.mp4/g) ?? []);
        return paths.size;
      },
      { timeout: 600_000, message: "no aparecieron los cuatro MP4 generados" },
    )
    .toBeGreaterThanOrEqual(4);

  const bodyText = await page.locator("body").innerText();
  const paths = [...new Set(bodyText.match(/[A-Za-z]:\\[^\r\n]*?\.mp4/g) ?? [])];
  expect(paths).toHaveLength(4);
  const videosDir = process.env.AVI_E2E_VIDEOS_DIR;
  for (const mp4 of paths) {
    if (videosDir) {
      expect(mp4.toLowerCase()).toContain(videosDir.toLowerCase());
    }
    const info = spawnSync(ffmpeg!, ["-hide_banner", "-i", mp4], {
      encoding: "utf8",
    });
    const text = `${info.stderr ?? ""}${info.stdout ?? ""}`;
    expect(text, mp4).toContain("Video: h264");
    expect(text, mp4).toContain("Audio: aac");
    expect(text, mp4).toMatch(/Duration: 00:\d{2}:\d{2}/);
    expect(text, mp4).not.toContain("Duration: 00:00:00");
  }
});
