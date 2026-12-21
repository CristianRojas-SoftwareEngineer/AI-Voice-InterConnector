// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

import { render } from "preact";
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
      <main data-screen="recover">
        <Recover
          config={config}
          onRecovered={openReview}
          onExit={() => setScreen("prepare")}
        />
      </main>
    );
  }

  if (screen === "prepare") {
    return (
      <main data-screen="prepare">
        <Prepare config={config} onStart={handleStart} onOpenSession={openReview} />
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
            if (info.sessionId) {
              openReview(info.sessionId);
            } else {
              setScreen("prepare");
            }
          }}
          onBackToPrepare={() => setScreen("prepare")}
        />
      </main>
    );
  }

  if (screen === "review" && reviewSessionId) {
    return (
      <main data-screen="review">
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
      </main>
    );
  }

  return (
    <main data-screen={screen}>
      <section data-screen={screen}>
        <p>Esta pantalla no está disponible.</p>
        <button type="button" onClick={() => setScreen("prepare")}>
          Ir a la preparación
        </button>
      </section>
    </main>
  );
}

const root = document.getElementById("app");
if (root) {
  render(<App config={configFromPage()} />, root);
}
