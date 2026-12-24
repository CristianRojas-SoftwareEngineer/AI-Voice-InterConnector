// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Motores del daemon vistos como los contratos de `avi-core` que consume el
//! recorrido de segmentos de `avi-session`.
//!
//! Hay dos capas:
//!
//! - Los adaptadores simples (`DaemonState::session_engines`) delegan en los
//!   motores residentes del estado compartido. No toman `synthesis_lock`: quien
//!   sintetiza con ellos serializa la síntesis por su cuenta.
//! - Los motores con fases de `/dub` envuelven a los simples y anuncian cada
//!   fase al cliente con latidos NDJSON, igual que el resto del daemon. El
//!   recorrido corre en hilos propios, así que cada fase se ejecuta sobre el
//!   runtime de tokio con `Handle::block_on`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::Context;
use avi_core::engine::{
    InputLanguage, SpeechSynthesizer, SttEngine, SynthesisRequest, SynthesisStep,
    TranslationEngine, VoiceSelection,
};
use avi_core::exit_codes::{CliError, ExitCode};
use avi_session::events::OutputStatus;
use avi_session::pipeline::{PipelineEvent, PipelineSink, SessionEngines};
use avi_store::VoiceName;
use serde_json::{json, Value};

use crate::{DaemonState, StepSignal};

impl DaemonState {
    /// Motores de la sesión sobre los residentes del daemon: un traductor por
    /// par de idiomas, el reconocedor y el sintetizador. Un estado sin motores
    /// de inferencia falla en cada uso con un error explícito.
    pub fn session_engines(self: &Arc<Self>) -> SessionEngines {
        #[cfg(feature = "native-stt")]
        let vad = self
            .inference_engines
            .as_ref()
            .and_then(|engines| engines.vad_model.clone());
        #[cfg(not(feature = "native-stt"))]
        let vad = None;
        SessionEngines {
            stt: Arc::new(DaemonStt(self.clone())),
            vad,
            es_to_en: Arc::new(DaemonTranslator {
                state: self.clone(),
                pair: "es-en",
            }),
            en_to_es: Arc::new(DaemonTranslator {
                state: self.clone(),
                pair: "en-es",
            }),
            synthesizer: Arc::new(DaemonSynthesizer(self.clone())),
        }
    }
}

struct DaemonStt(Arc<DaemonState>);

impl SttEngine for DaemonStt {
    fn transcribe(
        &self,
        audio_pcm: &[i16],
        language: InputLanguage,
    ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
        let engines = self
            .0
            .inference_engines
            .as_ref()
            .context("El estado de contrato no puede transcribir.")?;
        engines.stt_engine.transcribe(audio_pcm, language)
    }
}

// Sin `native-translation` no hay motor que consultar y los campos no se leen.
#[cfg_attr(not(feature = "native-translation"), allow(dead_code))]
struct DaemonTranslator {
    state: Arc<DaemonState>,
    /// Par de traducción (`es-en` o `en-es`).
    pair: &'static str,
}

impl TranslationEngine for DaemonTranslator {
    #[cfg(feature = "native-translation")]
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        crate::translate_resident(&self.state, self.pair, text)
            .map_err(|e| CliError::new(ExitCode::from_reason(e.reason), e.reason, e.message).into())
    }

    #[cfg(feature = "native-translation")]
    fn translate_continuation(
        &self,
        previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String> {
        crate::translate_resident_continuation(&self.state, self.pair, previous, current)
            .map_err(|e| CliError::new(ExitCode::from_reason(e.reason), e.reason, e.message).into())
    }

    #[cfg(not(feature = "native-translation"))]
    fn translate(&self, _text: &str) -> anyhow::Result<String> {
        Err(CliError::new(
            ExitCode::from_reason("translation_unsupported"),
            "translation_unsupported",
            "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
        )
        .into())
    }

    #[cfg(not(feature = "native-translation"))]
    fn translate_continuation(
        &self,
        _previous: &[(String, String)],
        _current: &str,
    ) -> anyhow::Result<String> {
        Err(CliError::new(
            ExitCode::from_reason("translation_unsupported"),
            "translation_unsupported",
            "Este binario se compiló sin soporte de traducción (feature 'native-translation').",
        )
        .into())
    }
}

struct DaemonSynthesizer(Arc<DaemonState>);

impl SpeechSynthesizer for DaemonSynthesizer {
    fn synthesize_streaming(
        &self,
        request: &SynthesisRequest,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()> {
        // El motor necesita la referencia de la voz, que la sesión solo conoce
        // por su nombre: se resuelve aquí, igual que hace `/dub`.
        let mut request = request.clone();
        if request.voice.reference.is_none() {
            let name = VoiceName::parse(&request.voice.name).map_err(|e| {
                CliError::new(
                    ExitCode::from_reason("invalid_voice_name"),
                    "invalid_voice_name",
                    e.to_string(),
                )
            })?;
            let reference = self.0.voice_store.resolve(&name).map_err(|e| {
                CliError::new(
                    ExitCode::from_reason("io_error"),
                    "io_error",
                    format!("Error resolviendo la voz '{name}': {e}"),
                )
            })?;
            request.voice.reference = reference.map(|r| (r.path, r.fingerprint));
        }
        SpeechSynthesizer::synthesize_streaming(&self.0.tts_engine, &request, cancel, sink, on_step)
            .map_err(crate::typed_synthesis_error)
    }

    fn sample_rate(&self) -> u32 {
        SpeechSynthesizer::sample_rate(&self.0.tts_engine)
    }
}

/// Contexto de un `/dub` para anunciar sus fases y entregar su salida.
pub(crate) struct DubPhases {
    pub state: Arc<DaemonState>,
    pub tx: tokio::sync::mpsc::Sender<String>,
    /// Runtime sobre el que corren las fases desde los hilos del recorrido.
    pub runtime: tokio::runtime::Handle,
    pub voice: VoiceName,
    pub temperature: Option<f32>,
    /// Milisegundos de trabajo de la síntesis, que escribe el sintetizador y
    /// lee el resultado.
    pub work_ms: Arc<AtomicU64>,
}

/// Envuelve los motores simples con las fases de `/dub`.
pub(crate) fn dub_engines(plain: SessionEngines, phases: DubPhases) -> SessionEngines {
    let phases = Arc::new(phases);
    let stt = Arc::new(PhasedStt {
        inner: plain.stt,
        phases: phases.clone(),
    });
    let es_to_en = Arc::new(PhasedTranslator {
        inner: plain.es_to_en,
        phases: phases.clone(),
    });
    let en_to_es = Arc::new(PhasedTranslator {
        inner: plain.en_to_es,
        phases: phases.clone(),
    });
    let synthesizer = Arc::new(PhasedSynthesizer {
        inner: plain.synthesizer,
        phases,
    });
    SessionEngines {
        stt,
        vad: plain.vad.clone(),
        es_to_en,
        en_to_es,
        synthesizer,
    }
}

struct PhasedStt {
    inner: Arc<dyn SttEngine>,
    phases: Arc<DubPhases>,
}

impl SttEngine for PhasedStt {
    fn transcribe(
        &self,
        audio_pcm: &[i16],
        language: InputLanguage,
    ) -> anyhow::Result<avi_core::engine::TranscriptWithWords> {
        let inner = self.inner.clone();
        let pcm = audio_pcm.to_vec();
        let work = self
            .phases
            .runtime
            .spawn_blocking(move || inner.transcribe(&pcm, language));
        let joined = self.phases.runtime.block_on(crate::with_heartbeats(
            &self.phases.tx,
            "transcribe",
            work,
        ));
        match joined {
            None => anyhow::bail!("El cliente se desconectó; se cancela la transcripción."),
            Some(Ok(result)) => {
                // El detalle es texto de biblioteca: va al registro del daemon
                // y nunca al evento.
                if let Err(e) = &result {
                    eprintln!("[daemon] transcription_failed: {e:#}");
                }
                result
            }
            Some(Err(join_err)) => {
                anyhow::bail!("El hilo de transcripción falló: {join_err}")
            }
        }
    }
}

struct PhasedTranslator {
    inner: Arc<dyn TranslationEngine>,
    phases: Arc<DubPhases>,
}

impl TranslationEngine for PhasedTranslator {
    fn translate(&self, text: &str) -> anyhow::Result<String> {
        let inner = self.inner.clone();
        let text = text.to_string();
        let work = self
            .phases
            .runtime
            .spawn_blocking(move || inner.translate(&text));
        let joined = self.phases.runtime.block_on(crate::with_heartbeats(
            &self.phases.tx,
            "translate",
            work,
        ));
        match joined {
            None => anyhow::bail!("El cliente se desconectó; se cancela la traducción."),
            Some(Ok(result)) => result,
            Some(Err(join_err)) => anyhow::bail!("El hilo de traducción falló: {join_err}"),
        }
    }

    fn translate_continuation(
        &self,
        previous: &[(String, String)],
        current: &str,
    ) -> anyhow::Result<String> {
        let inner = self.inner.clone();
        let previous = previous.to_vec();
        let current = current.to_string();
        let work = self
            .phases
            .runtime
            .spawn_blocking(move || inner.translate_continuation(&previous, &current));
        let joined = self.phases.runtime.block_on(crate::with_heartbeats(
            &self.phases.tx,
            "translate",
            work,
        ));
        match joined {
            None => anyhow::bail!("El cliente se desconectó; se cancela la traducción."),
            Some(Ok(result)) => result,
            Some(Err(join_err)) => anyhow::bail!("El hilo de traducción falló: {join_err}"),
        }
    }
}

struct PhasedSynthesizer {
    inner: Arc<dyn SpeechSynthesizer>,
    phases: Arc<DubPhases>,
}

/// Intervalo con el que el sintetizador comprueba la cancelación del recorrido
/// mientras espera audio.
const CANCEL_POLL: Duration = Duration::from_millis(50);

impl SpeechSynthesizer for PhasedSynthesizer {
    /// Sintetiza dentro de `run_synthesis_phase`, que anuncia la etapa real
    /// (`synthesis`, `queued` o `warming`), toma `synthesis_lock`, acota el
    /// trabajo al presupuesto del texto y lo cancela al desconectarse el
    /// cliente. Los fragmentos pasan del hilo del trabajo a este hilo por un
    /// canal acotado, que entrega `sink` en orden y con contrapresión.
    fn synthesize_streaming(
        &self,
        request: &SynthesisRequest,
        cancel: &AtomicBool,
        sink: &mut dyn FnMut(&[i16]) -> anyhow::Result<()>,
        _on_step: &mut dyn FnMut(SynthesisStep),
    ) -> anyhow::Result<()> {
        let phases = &self.phases;
        let reference = phases
            .state
            .voice_store
            .resolve(&phases.voice)
            .map_err(|e| {
                CliError::new(
                    ExitCode::from_reason("io_error"),
                    "io_error",
                    format!("Error resolviendo la voz '{}': {}", phases.voice, e),
                )
            })?;
        let mut request = request.clone();
        request.temperature = phases.temperature;
        request.voice = VoiceSelection {
            name: phases.voice.to_string(),
            reference: reference.map(|r| (r.path, r.fingerprint)),
        };
        let budget = avi_core::synthesis_budget(request.text.chars().count());

        let (chunks_tx, chunks_rx) = sync_channel::<Vec<i16>>(8);
        let inner = self.inner.clone();
        let job = move |job_cancel: Arc<AtomicBool>, signal: Arc<StepSignal>| {
            let work_t0 = Instant::now();
            inner.synthesize_streaming(
                &request,
                &job_cancel,
                &mut |pcm| {
                    chunks_tx
                        .send(pcm.to_vec())
                        .map_err(|_| anyhow::anyhow!("El recorrido dejó de recibir audio."))
                },
                &mut |step| {
                    signal
                        .loading_voice
                        .store(step == SynthesisStep::LoadingVoice, Ordering::SeqCst);
                    signal.changed.notify_one();
                },
            )?;
            Ok(work_t0.elapsed())
        };
        let state = phases.state.clone();
        let tx = phases.tx.clone();
        let phase = phases
            .runtime
            .spawn(async move { crate::run_synthesis_phase(&tx, &state, budget, job).await });

        loop {
            match chunks_rx.recv_timeout(CANCEL_POLL) {
                Ok(pcm) => {
                    if let Err(e) = sink(&pcm) {
                        phase.abort();
                        return Err(e);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if cancel.load(Ordering::SeqCst) {
                        phase.abort();
                        return Err(avi_tts::SynthesisCancelled.into());
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        match phases.runtime.block_on(phase) {
            Ok(Some(Ok(elapsed))) => {
                phases
                    .work_ms
                    .store(elapsed.as_millis() as u64, Ordering::SeqCst);
                Ok(())
            }
            Ok(Some(Err(e))) => Err(e),
            // La fase ya no tiene nada que entregar: el cliente se fue o venció
            // el presupuesto (y su evento de error ya salió). El recorrido se
            // cancela para que no emita nada más.
            Ok(None) => {
                cancel.store(true, Ordering::SeqCst);
                Err(avi_tts::SynthesisCancelled.into())
            }
            Err(join_err) => anyhow::bail!("El hilo de síntesis falló: {join_err}"),
        }
    }

    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
}

/// Textos del doblaje que el resultado final repite.
#[derive(Default)]
struct DubTexts {
    transcript: String,
    translated: Option<String>,
}

/// Convierte los eventos del recorrido en los eventos NDJSON de `/dub`.
pub(crate) struct DubSink {
    tx: tokio::sync::mpsc::Sender<String>,
    voice: String,
    work_ms: Arc<AtomicU64>,
    texts: Mutex<DubTexts>,
}

impl DubSink {
    pub(crate) fn new(
        tx: tokio::sync::mpsc::Sender<String>,
        voice: String,
        work_ms: Arc<AtomicU64>,
    ) -> Self {
        Self {
            tx,
            voice,
            work_ms,
            texts: Mutex::new(DubTexts::default()),
        }
    }

    /// Entrega una línea al cliente. Si el canal está cerrado, el cliente se
    /// fue y no hay a quién entregar.
    fn send(&self, line: String) {
        self.tx.blocking_send(line).ok();
    }

    fn send_event(&self, event: Value) {
        let line = serde_json::to_string(&crate::with_sv(event))
            .expect("un `Value` siempre se serializa: sus claves son cadenas");
        self.send(line);
    }
}

impl PipelineSink for DubSink {
    fn emit(&self, event: PipelineEvent) {
        let mut texts = self.texts.lock().unwrap_or_else(PoisonError::into_inner);
        match event {
            PipelineEvent::Transcribed { text, .. } => {
                self.send_event(json!({"event": "transcript", "text": text.as_str()}));
                texts.transcript = text;
            }
            PipelineEvent::Translated { text, .. } => {
                self.send_event(json!({"event": "translation", "text": text.as_str()}));
                texts.translated = Some(text);
            }
            // La velocidad elegida es un dato de diagnóstico de la sesión;
            // `/dub` no la publica.
            PipelineEvent::Planned { .. } => {}
            PipelineEvent::AudioChunk { pcm, .. } => self.send(crate::audio_event_line(&pcm)),
            PipelineEvent::Incident {
                reason, message, ..
            } => self.send_event(json!({
                "event": "error",
                "reason": reason,
                "message": message,
            })),
            PipelineEvent::Completed { status, .. } => {
                // Con una incidencia ya salió el evento `error`: solo un
                // segmento completo cierra con el resultado.
                if status == OutputStatus::Complete {
                    let translated = texts.translated.as_ref().unwrap_or(&texts.transcript);
                    self.send_event(json!({
                        "event": "result",
                        "status": "dubbed",
                        "text": texts.transcript,
                        "translated": translated,
                        "voice": self.voice,
                        // Ms de la fase de síntesis tras el lock, como señal
                        // de rendimiento independiente.
                        "work_ms": self.work_ms.load(Ordering::SeqCst),
                    }));
                }
            }
        }
    }
}
