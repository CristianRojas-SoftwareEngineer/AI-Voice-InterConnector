// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

import { render, type ComponentChildren } from "preact";
import { useEffect, useState } from "preact/hooks";
import { Prepare, type PrepareParams } from "./screens/Prepare";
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

type Screen = "prepare" | "capture" | "review" | "recover";

const STEPS: Array<{ screen: Screen; label: string }> = [
  { screen: "prepare", label: "Preparar" },
  { screen: "capture", label: "Capturar" },
  { screen: "review", label: "Revisar" },
];

/** Marco común: nombre de la aplicación y paso actual del recorrido. */
function Shell({ screen, children }: { screen: Screen; children: ComponentChildren }) {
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
  const [screen, setScreen] = useState<Screen>("prepare");
  const [prepareParams, setPrepareParams] = useState<PrepareParams | null>(null);
  const [reviewSessionId, setReviewSessionId] = useState<string | null>(null);
  const [videoWarning, setVideoWarning] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    listSessions(config)
      .then((sessions) => {
        if (!cancelled && sessions.some((s) => s.status === "recoverable")) {
          setScreen("recover");
        }
      })
      .catch(() => {
        // Sin lista legible se entra en preparación, como siempre.
      });
    return () => {
      cancelled = true;
    };
  }, [config]);

  const openReview = (sessionId: string) => {
    setReviewSessionId(sessionId);
    setScreen("review");
  };

  const handleStart = (params: PrepareParams) => {
    setPrepareParams(params);
    setScreen("capture");
  };

  if (screen === "recover") {
    return (
      <Shell screen="recover">
        <Recover
          config={config}
          onRecovered={openReview}
          onExit={() => setScreen("prepare")}
        />
      </Shell>
    );
  }

  if (screen === "prepare") {
    return (
      <Shell screen="prepare">
        <Prepare config={config} onStart={handleStart} onOpenSession={openReview} />
      </Shell>
    );
  }

  if (screen === "capture" && prepareParams) {
    return (
      <Shell screen="capture">
        <Capture
          config={config}
          params={prepareParams}
          onFinished={(info) => {
            setVideoWarning(info.videoWarning);
            if (info.sessionId) {
              openReview(info.sessionId);
            } else {
              setScreen("prepare");
            }
          }}
          onBackToPrepare={() => setScreen("prepare")}
        />
      </Shell>
    );
  }

  if (screen === "review" && reviewSessionId) {
    return (
      <Shell screen="review">
        <Review
          config={config}
          sessionId={reviewSessionId}
          videoWarning={videoWarning}
          onDiscarded={() => {
            setReviewSessionId(null);
            setVideoWarning(null);
            setScreen("prepare");
          }}
          onExit={() => setScreen("prepare")}
        />
      </Shell>
    );
  }

  return (
    <Shell screen={screen}>
      <section class="screen" data-screen={screen}>
        <p>Esta pantalla no está disponible.</p>
        <button type="button" onClick={() => setScreen("prepare")}>
          Ir a la preparación
        </button>
      </section>
    </Shell>
  );
}

const root = document.getElementById("app");
if (root) {
  render(<App config={configFromPage()} />, root);
}
