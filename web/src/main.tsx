// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

import { render } from "preact";
import { useState } from "preact/hooks";
import { Prepare, type PrepareParams } from "./screens/Prepare";
import { Capture } from "./screens/Capture";
import type { ApiConfig } from "./protocol/api";

/// Token y puerto que el daemon inyecta en los `meta` de `index.html` antes de
/// servir la página. Sin ese reemplazo, la pantalla no puede autenticarse.
const configFromPage = (): ApiConfig => {
  const content = (name: string): string =>
    document.querySelector(`meta[name="${name}"]`)?.getAttribute("content") ?? "";
  return { token: content("avi-token"), port: content("avi-port") };
};

type Screen = "prepare" | "capture" | "review" | "recover";

const SCREEN_TITLES: Record<Screen, string> = {
  prepare: "Preparación",
  capture: "Captura",
  review: "Revisión",
  recover: "Recuperación",
};

function Placeholder({ screen }: { screen: Screen }) {
  return (
    <section data-screen={screen}>
      <h1>{SCREEN_TITLES[screen]}</h1>
      <p>Esta pantalla llega con la siguiente tarea de la Fase 3.</p>
    </section>
  );
}

function App({ config }: { config: ApiConfig }) {
  const [screen, setScreen] = useState<Screen>("prepare");
  const [prepareParams, setPrepareParams] = useState<PrepareParams | null>(null);
  const [videoWarning, setVideoWarning] = useState<string | null>(null);

  const handleStart = (params: PrepareParams) => {
    setPrepareParams(params);
    setScreen("capture");
  };

  if (screen === "prepare") {
    return (
      <main data-screen="prepare">
        <Prepare config={config} onStart={handleStart} />
      </main>
    );
  }
  if (screen === "capture" && prepareParams) {
    return (
      <main data-screen="capture">
        <Capture
          config={config}
          params={prepareParams}
          onFinished={(info) => {
            setVideoWarning(info.videoWarning);
            setScreen("review");
          }}
          onBackToPrepare={() => setScreen("prepare")}
        />
      </main>
    );
  }
  return (
    <main data-screen={screen}>
      {screen === "review" && videoWarning && (
        <p role="status" class="aviso" data-testid="video-warning">
          {videoWarning}
        </p>
      )}
      <Placeholder screen={screen} />
    </main>
  );
}

const root = document.getElementById("app");
if (root) {
  render(<App config={configFromPage()} />, root);
}
