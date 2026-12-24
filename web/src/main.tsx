// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

import { render, type ComponentChildren } from "preact";
import { useEffect, useState } from "preact/hooks";
import type { CaptureParams } from "./audio/capture";
import { Prepare } from "./screens/Prepare";
import { Capture } from "./screens/Capture";
import { Recover } from "./screens/Recover";
import { Review } from "./review/Review";
import { listSessions, type ApiConfig } from "./protocol/api";
import "./style.css";

/// Token y puerto que el daemon inyecta en los `meta` de `index.html` antes de
/// servir la página. Sin ese reemplazo, la pantalla no puede autenticarse.
const configFromPage = (): ApiConfig => {
  const content = (name: string): string =>
    document.querySelector(`meta[name="${name}"]`)?.getAttribute("content") ?? "";
  return { token: content("avi-token"), port: content("avi-port") };
};

type Screen =
  | { kind: "prepare" }
  | { kind: "recover" }
  | { kind: "capture"; params: CaptureParams }
  | { kind: "review"; sessionId: string; videoWarning: string | null };

const STEPS: Array<{ screen: Screen["kind"]; label: string }> = [
  { screen: "prepare", label: "Preparar" },
  { screen: "capture", label: "Capturar" },
  { screen: "review", label: "Revisar" },
];

/** Marco común: nombre de la aplicación y paso actual del recorrido. */
function Shell({ screen, children }: { screen: Screen["kind"]; children: ComponentChildren }) {
  return (
    <>
      <header class="app-header">
        <div class="brand">
          <svg width="28" height="20" viewBox="0 0 28 20" aria-hidden="true">
            <path d="M0 5h18" stroke="var(--own)" stroke-width="5" />
            <path d="M10 15h18" stroke="var(--dub)" stroke-width="5" />
          </svg>
          AI Voice-InterConnector
        </div>
        <nav aria-label="Pasos de la sesión">
          <ol class="steps">
            {STEPS.map((step) => (
              <li key={step.screen} aria-current={step.screen === screen ? "step" : undefined}>
                {step.label}
              </li>
            ))}
          </ol>
        </nav>
      </header>
      <main data-screen={screen}>{children}</main>
    </>
  );
}

function App({ config }: { config: ApiConfig }) {
  const [screen, setScreen] = useState<Screen>({ kind: "prepare" });
  const prepare = () => setScreen({ kind: "prepare" });
  const openReview = (sessionId: string) =>
    setScreen({ kind: "review", sessionId, videoWarning: null });

  useEffect(() => {
    let cancelled = false;
    listSessions(config)
      .then((sessions) => {
        if (!cancelled && sessions.some((s) => s.status === "recoverable")) {
          setScreen((current) => current.kind === "prepare" ? { kind: "recover" } : current);
        }
      })
      .catch(() => {
        // Sin lista legible se entra en preparación.
      });
    return () => {
      cancelled = true;
    };
  }, [config]);

  if (screen.kind === "recover") {
    return (
      <Shell screen="recover">
        <Recover config={config} onRecovered={openReview} onExit={prepare} />
      </Shell>
    );
  }

  if (screen.kind === "prepare") {
    return (
      <Shell screen="prepare">
        <Prepare
          config={config}
          onStart={(params) => setScreen({ kind: "capture", params })}
          onOpenSession={openReview}
        />
      </Shell>
    );
  }

  if (screen.kind === "capture") {
    return (
      <Shell screen="capture">
        <Capture
          config={config}
          params={screen.params}
          onFinished={({ sessionId, videoWarning }) => {
            if (sessionId) setScreen({ kind: "review", sessionId, videoWarning });
            else prepare();
          }}
          onBackToPrepare={prepare}
        />
      </Shell>
    );
  }

  return (
    <Shell screen="review">
      <Review
        config={config}
        sessionId={screen.sessionId}
        videoWarning={screen.videoWarning}
        onDiscarded={prepare}
        onExit={prepare}
      />
    </Shell>
  );
}

const root = document.getElementById("app");
if (root) {
  render(<App config={configFromPage()} />, root);
}
