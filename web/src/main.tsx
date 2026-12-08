// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

import { render } from "preact";
import { useState } from "preact/hooks";

/// Token y puerto que el daemon inyecta en los `meta` de `index.html` antes de
/// servir la página. Sin ese reemplazo, la pantalla no puede autenticarse.
interface AppConfig {
  token: string;
  port: string;
}

type Screen = "prepare" | "capture" | "review" | "recover";

const SCREEN_LABELS: Record<Screen, string> = {
  prepare: "Preparación",
  capture: "Captura",
  review: "Revisión",
  recover: "Recuperación",
};

function readConfig(): AppConfig {
  const content = (name: string): string =>
    document.querySelector(`meta[name="${name}"]`)?.getAttribute("content") ?? "";
  return { token: content("avi-token"), port: content("avi-port") };
}

function App({ config }: { config: AppConfig }) {
  const [screen, setScreen] = useState<Screen>("prepare");
  return (
    <main>
      <nav>
        {(Object.keys(SCREEN_LABELS) as Screen[]).map((name) => (
          <button
            type="button"
            key={name}
            disabled={name === screen}
            onClick={() => setScreen(name)}
          >
            {SCREEN_LABELS[name]}
          </button>
        ))}
      </nav>
      <section data-screen={screen}>
        <h1>{SCREEN_LABELS[screen]}</h1>
        <p>Puerto del servicio: {config.port}</p>
      </section>
    </main>
  );
}

const root = document.getElementById("app");
if (root) {
  render(<App config={readConfig()} />, root);
}