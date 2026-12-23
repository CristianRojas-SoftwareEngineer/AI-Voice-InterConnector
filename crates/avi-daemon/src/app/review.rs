// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Rutas HTTP de revisión y generación de versiones.
//!
//! El `GenerationService` posee la reserva de motores de la cola: la toma
//! antes de encolar trabajo nuevo y la suelta solo cuando no queda trabajo
//! vivo, revalidando al soltarla. Su cerrojo serializa la conservación, el
//! descarte y la secuencia consulta+reserva+encolado.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use axum::body::{Body, Bytes};
use axum::extract::{Path as AxumPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

use avi_core::engine::VoiceActivityDetector;
use avi_core::VoiceSelection;
use avi_session::events::{InputLanguage, OutputMode};
use avi_session::export::{
    calibrate, check_selection, phrase_cut_warnings, plan_artificial_track, plan_live_track,
    plan_original, render_mp4, resample_to_16k, segments_from_events, PhraseWarning,
    SelectionBoundary, TrackPlan,
};
use avi_session::generation::{
    GenerationExecutor, GenerationJob, GenerationQueue, GenerationStage, GenerationVersion,
};
use avi_store::{SessionId, SessionMeta, SessionStatus};

use crate::reservation::GenerationLease;
use crate::{engines_reserved_response, with_sv, DaemonState};

pub(super) fn router() -> Router<Arc<DaemonState>> {
    Router::new()
        .route("/sessions", get(list_sessions))
        .route("/sessions/:id", get(session_detail))
        .route("/sessions/:id/original", get(session_original))
        .route("/sessions/:id/video", get(session_video))
        .route("/sessions/:id/alignment", get(session_alignment))
        .route("/sessions/:id/check-selection", post(check_selection_route))
        .route("/sessions/:id/keep", post(keep_session))
        .route("/sessions/:id/discard", post(discard_session))
        .route("/sessions/:id/recover", post(recover_session))
        .route(
            "/generations",
            get(list_generations).post(create_generations),
        )
        .route("/generations/:gid/abandon", post(abandon_generation))
        .route("/generations/:gid/retry", post(retry_generation))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug)]
pub(crate) enum GenerationServiceError {
    Reserved,
    InvalidIdentifier,
    Usage,
    Io,
}

/// Solicitud de encolado ya validada por la ruta.
#[derive(Debug, Clone)]
pub(crate) struct GenerationRequest {
    variant: String,
    selection: String,
    start: u64,
    end: u64,
}

/// Servicio de generación del daemon: cola, reserva y cerrojo común.
pub struct GenerationService {
    queue: GenerationQueue,
    lease: Arc<Mutex<Option<GenerationLease>>>,
    gate: Arc<Mutex<()>>,
    state_link: Arc<Mutex<Option<Weak<DaemonState>>>>,
}

impl GenerationService {
    pub fn new(store: avi_store::SessionStore) -> Result<Self, String> {
        let state_link: Arc<Mutex<Option<Weak<DaemonState>>>> = Arc::new(Mutex::new(None));
        let link = state_link.clone();
        let executor: GenerationExecutor =
            Arc::new(move |job, cancel, report| execute_generation(&link, job, cancel, report));
        let queue = GenerationQueue::with_executor(store, executor)?;
        let lease: Arc<Mutex<Option<GenerationLease>>> = Arc::new(Mutex::new(None));
        let gate: Arc<Mutex<()>> = Arc::new(Mutex::new(()));
        {
            let callback_queue = queue.clone();
            let callback_lease = lease.clone();
            let callback_gate = gate.clone();
            queue.set_empty_callback(move || {
                let _gate = lock(&callback_gate);
                if !callback_queue.has_live_work() {
                    *lock(&callback_lease) = None;
                }
            });
        }
        Ok(Self {
            queue,
            lease,
            gate,
            state_link,
        })
    }

    /// Enlaza el estado del daemon; lo invoca el router gráfico, único
    /// momento en que ya existe su `Arc`.
    pub fn link_state(&self, state: &Arc<DaemonState>) {
        *lock(&self.state_link) = Some(Arc::downgrade(state));
    }

    pub(crate) fn queue(&self) -> &GenerationQueue {
        &self.queue
    }

    /// Cerrojo que serializa conservación, descarte y encolado.
    pub(crate) fn lock_gate(&self) -> MutexGuard<'_, ()> {
        lock(&self.gate)
    }

    pub(crate) fn has_live_for(&self, session_id: &SessionId) -> bool {
        self.queue.versions().iter().any(|version| {
            version.session_id == session_id.as_str()
                && matches!(version.status.as_str(), "queued" | "running")
        })
    }

    fn ensure_lease(&self, state: &Arc<DaemonState>) -> Result<(), GenerationServiceError> {
        let mut lease = lock(&self.lease);
        if lease.is_none() {
            *lease = Some(
                state
                    .generation_lease()
                    .map_err(|_| GenerationServiceError::Reserved)?,
            );
        }
        Ok(())
    }

    fn release_if_idle(&self) {
        if !self.queue.has_live_work() {
            *lock(&self.lease) = None;
        }
    }

    pub(crate) fn enqueue_batch(
        &self,
        state: &Arc<DaemonState>,
        session_id: &SessionId,
        requests: &[GenerationRequest],
    ) -> Result<Vec<GenerationVersion>, GenerationServiceError> {
        let _gate = lock(&self.gate);
        let existing = self.queue.versions();
        let needs_lease = requests.iter().any(|request| {
            match existing.iter().find(|version| {
                version.session_id == session_id.as_str()
                    && version.variant == request.variant
                    && version.selection == request.selection
            }) {
                None => true,
                Some(version) => {
                    matches!(version.status.as_str(), "failed" | "abandoned")
                        && version.reason != "selection_crosses_segment"
                }
            }
        });
        if needs_lease {
            self.ensure_lease(state)?;
        }
        let mut versions = Vec::new();
        for request in requests {
            let version = self
                .queue
                .enqueue(
                    session_id,
                    &request.variant,
                    &request.selection,
                    request.start,
                    request.end,
                )
                .map_err(|reason| match reason.as_str() {
                    "invalid_identifier" => GenerationServiceError::InvalidIdentifier,
                    "usage_error" => GenerationServiceError::Usage,
                    _ => GenerationServiceError::Io,
                })?;
            versions.push(version);
        }
        self.release_if_idle();
        Ok(versions)
    }

    pub(crate) fn retry(
        &self,
        state: &Arc<DaemonState>,
        gid: &str,
    ) -> Result<GenerationVersion, GenerationServiceError> {
        let _gate = lock(&self.gate);
        let current = self
            .queue
            .version_by_gid(gid)
            .map_err(|_| GenerationServiceError::InvalidIdentifier)?;
        if current.reason == "selection_crosses_segment"
            && matches!(current.status.as_str(), "failed" | "abandoned")
        {
            return Err(GenerationServiceError::Usage);
        }
        if !matches!(current.status.as_str(), "failed" | "abandoned") {
            return Err(GenerationServiceError::Usage);
        }
        self.ensure_lease(state)?;
        let version = self
            .queue
            .retry(gid)
            .map_err(|_| GenerationServiceError::Io)?;
        self.release_if_idle();
        Ok(version)
    }
}

fn execute_generation(
    link: &Arc<Mutex<Option<Weak<DaemonState>>>>,
    job: &GenerationJob,
    cancel: &AtomicBool,
    report: &dyn Fn(GenerationStage),
) -> Result<PathBuf, String> {
    let weak = lock(link).clone().ok_or_else(|| "io_error".to_string())?;
    let state = weak.upgrade().ok_or_else(|| "io_error".to_string())?;
    let session_id = SessionId::parse(&job.session_id).map_err(|_| "io_error".to_string())?;
    let meta = state
        .session_store
        .load(&session_id)
        .map_err(|_| "io_error".to_string())?;
    let artificial = matches!(job.variant.as_str(), "es" | "en");
    if artificial {
        let current = state
            .voice_store
            .voice_fingerprint(&meta.voice)
            .map_err(|_| "io_error".to_string())?;
        if current.is_empty() || meta.voice_sha256.is_empty() || current != meta.voice_sha256 {
            return Err("voice_not_found".to_string());
        }
    }
    let video_path = state
        .session_store
        .video_path(&session_id)
        .map_err(|_| "io_error".to_string())?;
    let (engines, ffmpeg_path) = match &state.generation_doubles {
        Some(doubles) => (Some(doubles.engines.clone()), doubles.ffmpeg.clone()),
        None => {
            #[cfg(feature = "native-stt")]
            let native_engines = Some(state.session_engines());
            #[cfg(not(feature = "native-stt"))]
            let native_engines = None;
            (native_engines, bundled_ffmpeg()?)
        }
    };

    let original_native = read_pcm(&state.session_store.original_path(&session_id))?;
    let native_rate = meta.sample_rate;
    let calibration = align_video(
        &ffmpeg_path,
        &video_path,
        &original_native,
        native_rate,
        cancel,
    )?;
    report(GenerationStage::Prepared);
    let events = state
        .session_store
        .event_lines(&session_id)
        .map_err(|_| "io_error".to_string())?;
    let segments = segments_from_events(&events);
    let track: TrackPlan = match job.variant.as_str() {
        "original" => plan_original(
            &original_native,
            native_rate,
            job.start_sample,
            job.end_sample,
        )
        .map_err(|error| error.reason().to_string())?,
        "live" => {
            let live_output = read_pcm(&state.session_store.live_output_path(&session_id))?;
            plan_live_track(
                &original_native,
                &live_output,
                native_rate,
                &segments,
                &events,
                job.start_sample,
                job.end_sample,
            )
            .map_err(|error| error.reason().to_string())?
        }
        "es" | "en" => {
            let engines = engines.ok_or_else(|| "model_missing".to_string())?;
            let target = if job.variant == "es" {
                OutputMode::Es
            } else {
                OutputMode::En
            };
            let input_language =
                parse_input_language(&meta.input_language).ok_or_else(|| "io_error".to_string())?;
            plan_artificial_track(
                &segments,
                &events,
                &original_native,
                native_rate,
                job.start_sample,
                job.end_sample,
                target,
                engines,
                VoiceSelection {
                    name: meta.voice.clone(),
                    reference: None,
                },
                input_language,
                cancel,
                &|part| report(GenerationStage::Synthesis(part)),
            )
            .map_err(|error| error.reason().to_string())?
        }
        _ => return Err("io_error".to_string()),
    };
    if cancel.load(Ordering::SeqCst) {
        return Err("interrupted".to_string());
    }
    let dest_dir = avi_shared::paths::videos_dir()
        .map_err(|_| "io_error".to_string())?
        .join(session_id.as_str());
    render_mp4(
        &ffmpeg_path,
        &video_path,
        &track,
        &dest_dir,
        &job.selection,
        &job.variant,
        &job.gid,
        calibration,
        job.start_sample as f64 / f64::from(native_rate),
        cancel,
        &|part| report(GenerationStage::Render(part)),
    )
    .map_err(|error| error.reason().to_string())
}

/// FFmpeg instalado junto al programa.
fn bundled_ffmpeg() -> Result<PathBuf, String> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    avi_shared::paths::program_dir()
        .map(|dir| dir.join(name))
        .map_err(|_| "io_error".to_string())
}

/// Desfase en segundos y deriva en ppm entre el audio original y el vídeo.
fn align_video(
    ffmpeg: &Path,
    video: &Path,
    original_native: &[i16],
    native_rate: u32,
    cancel: &AtomicBool,
) -> Result<(f64, f64), String> {
    if native_rate == 0 {
        return Err("io_error".to_string());
    }
    let video_audio = decode_video_audio(ffmpeg, video, cancel)?;
    let original_16k = resample_to_16k(original_native, native_rate)
        .map_err(|error| error.reason().to_string())?;
    calibrate(&original_16k, &video_audio).map_err(|error| error.reason().to_string())
}

fn parse_input_language(value: &str) -> Option<InputLanguage> {
    match value {
        "es" => Some(InputLanguage::Es),
        "en" => Some(InputLanguage::En),
        _ => None,
    }
}

fn read_pcm(path: &Path) -> Result<Vec<i16>, String> {
    let bytes = std::fs::read(path).map_err(|_| "io_error".to_string())?;
    Ok(bytes
        .chunks_exact(2)
        .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
        .collect())
}

fn decode_video_audio(
    ffmpeg: &Path,
    video: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<i16>, String> {
    let mut child = std::process::Command::new(ffmpeg)
        .args([
            "-v",
            "error",
            "-i",
            &video.to_string_lossy(),
            "-f",
            "s16le",
            "-ac",
            "1",
            "-ar",
            "16000",
            "-acodec",
            "pcm_s16le",
            "-",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "ffmpeg_failed".to_string())?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ffmpeg_failed".to_string())?;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        if cancel.load(Ordering::SeqCst) {
            if let Err(error) = child.kill() {
                eprintln!("No se pudo detener FFmpeg: {error}");
            }
            if let Err(error) = child.wait() {
                eprintln!("No se pudo esperar a FFmpeg: {error}");
            }
            return Err("interrupted".to_string());
        }
        match stdout.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => bytes.extend_from_slice(&buffer[..count]),
            Err(_) => {
                if let Err(error) = child.kill() {
                    eprintln!("No se pudo detener FFmpeg: {error}");
                }
                if let Err(error) = child.wait() {
                    eprintln!("No se pudo esperar a FFmpeg: {error}");
                }
                return Err("ffmpeg_failed".to_string());
            }
        }
    }
    let status = child.wait().map_err(|_| "ffmpeg_failed".to_string())?;
    if !status.success() {
        return Err("ffmpeg_failed".to_string());
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
        .collect())
}

fn ok_json(value: Value) -> Response {
    Json(with_sv(value)).into_response()
}

fn error_json(status: StatusCode, reason: &str, message: &str) -> Response {
    (
        status,
        Json(with_sv(json!({
            "status": "error",
            "reason": reason,
            "message": message,
        }))),
    )
        .into_response()
}

fn invalid_id() -> Response {
    error_json(
        StatusCode::NOT_FOUND,
        "invalid_identifier",
        "La sesión, la toma o la versión indicada no existe.",
    )
}

fn usage_response(message: &str) -> Response {
    error_json(StatusCode::BAD_REQUEST, "usage_error", message)
}

fn conflict_response(message: &str) -> Response {
    error_json(StatusCode::CONFLICT, "usage_error", message)
}

fn io_response() -> Response {
    error_json(
        StatusCode::INTERNAL_SERVER_ERROR,
        "io_error",
        "No se pudo leer el material de la sesión.",
    )
}

fn service_error_response(error: &GenerationServiceError) -> Response {
    match error {
        GenerationServiceError::Reserved => engines_reserved_response(),
        GenerationServiceError::InvalidIdentifier => invalid_id(),
        GenerationServiceError::Usage => {
            conflict_response("La operación no admite el estado actual de la versión.")
        }
        GenerationServiceError::Io => io_response(),
    }
}

fn parse_session_id(raw: &str) -> Result<SessionId, Box<Response>> {
    SessionId::parse(raw).map_err(|_| Box::new(invalid_id()))
}

fn load_meta(state: &DaemonState, id: &SessionId) -> Result<SessionMeta, Box<Response>> {
    match state.session_store.load(id) {
        Ok(meta) => Ok(meta),
        Err(_) if !state.session_store.session_dir(id).is_dir() => Err(Box::new(invalid_id())),
        Err(_) => Err(Box::new(io_response())),
    }
}

fn status_label(status: SessionStatus) -> &'static str {
    match status {
        SessionStatus::Recording => "recording",
        SessionStatus::Draining => "draining",
        SessionStatus::Finalized => "finalized",
        SessionStatus::Recoverable => "recoverable",
    }
}

fn version_json(version: &GenerationVersion) -> Value {
    json!({
        "gid": version.gid,
        "session_id": version.session_id,
        "variant": version.variant,
        "selection": version.selection,
        "status": version.status,
        "reason": version.reason,
        "path": version.path.to_string_lossy(),
        "start_sample": version.start_sample,
        "end_sample": version.end_sample,
    })
}

fn persisted_version_json(meta: &SessionMeta, version: &avi_store::SessionVersion) -> Value {
    version_json(&GenerationVersion {
        gid: version.gid.clone(),
        session_id: meta.id.as_str().to_string(),
        variant: version.variant.clone(),
        selection: version.selection.clone(),
        status: version.status.clone(),
        reason: version.reason.clone(),
        path: version.path.clone(),
        start_sample: version.start_sample,
        end_sample: version.end_sample,
    })
}

fn final_sample(
    state: &DaemonState,
    meta: &SessionMeta,
    events: &[Value],
) -> Result<u64, Box<Response>> {
    if let Some(value) = events
        .iter()
        .rev()
        .find(|event| event.get("type").and_then(Value::as_str) == Some("session.ended"))
        .and_then(|event| event.get("final_input_sample"))
        .and_then(Value::as_u64)
    {
        return Ok(value);
    }
    let path = state.session_store.original_path(&meta.id);
    std::fs::metadata(&path)
        .map(|metadata| metadata.len() / 2)
        .map_err(|_| Box::new(io_response()))
}

fn takes_from_events(events: &[Value], final_sample: u64) -> Vec<(u64, u64)> {
    let mut takes = Vec::new();
    let mut open: Option<u64> = None;
    for event in events {
        if event.get("type").and_then(Value::as_str) != Some("take.mark") {
            continue;
        }
        let Some(position) = event.get("input_sample").and_then(Value::as_u64) else {
            continue;
        };
        match event.get("action").and_then(Value::as_str) {
            Some("start") if open.is_none() => open = Some(position),
            Some("end") => {
                if let Some(start) = open.take() {
                    takes.push((start, position));
                }
            }
            _ => {}
        }
    }
    if let Some(start) = open {
        takes.push((start, final_sample));
    }
    takes
}

fn detail_json(state: &DaemonState, meta: &SessionMeta) -> Result<Value, Box<Response>> {
    let events = state
        .session_store
        .event_lines(&meta.id)
        .map_err(|_| Box::new(io_response()))?;
    let final_sample = final_sample(state, meta, &events)?;
    let segments = segments_from_events(&events);
    let takes = takes_from_events(&events, final_sample);
    Ok(json!({
        "id": meta.id.as_str(),
        "status": status_label(meta.status),
        "voice": meta.voice,
        "input_language": meta.input_language,
        "sample_rate": meta.sample_rate,
        "video_mime": meta.video_mime,
        "created_at": meta.created_at,
        "keep": meta.keep,
        "final_sample": final_sample,
        "segments": segments.iter().map(|segment| json!({
            "segment_id": segment.segment_id,
            "start_sample": segment.start_sample,
            "end_sample": segment.end_sample,
            "mode": match segment.mode {
                OutputMode::Original => "original",
                OutputMode::Es => "es",
                OutputMode::En => "en",
            },
        })).collect::<Vec<_>>(),
        "takes": takes.iter().enumerate().map(|(index, (start, end))| json!({
            "index": index + 1,
            "start_sample": start,
            "end_sample": end,
        })).collect::<Vec<_>>(),
        "versions": meta.versions.iter().map(|v| persisted_version_json(meta, v)).collect::<Vec<_>>(),
    }))
}

async fn list_sessions(State(state): State<Arc<DaemonState>>) -> Response {
    let sessions: Vec<Value> = state
        .session_store
        .list_tolerant()
        .iter()
        .map(|meta| {
            json!({
                "id": meta.id.as_str(),
                "status": status_label(meta.status),
                "voice": meta.voice,
                "input_language": meta.input_language,
                "created_at": meta.created_at,
                "keep": meta.keep,
                "versions": meta.versions.iter().map(|v| persisted_version_json(meta, v)).collect::<Vec<_>>(),
            })
        })
        .collect();
    ok_json(json!({ "sessions": sessions }))
}

async fn session_detail(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    match detail_json(&state, &meta) {
        Ok(detail) => ok_json(detail),
        Err(response) => *response,
    }
}

fn wav_bytes(samples: &[i16], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

async fn session_original(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    let samples = match read_pcm(&state.session_store.original_path(&session_id)) {
        Ok(samples) => samples,
        Err(_) => return io_response(),
    };
    let mut response = wav_bytes(&samples, meta.sample_rate).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, "audio/wav".parse().unwrap());
    response
}

/// Correspondencia entre el vídeo y el audio original, para que la revisión
/// reproduzca justo lo que se marca: `original = vídeo × (1 + deriva) + desfase`.
async fn session_alignment(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    let aligned = tokio::task::spawn_blocking(move || {
        let ffmpeg = match &state.generation_doubles {
            Some(doubles) => doubles.ffmpeg.clone(),
            None => bundled_ffmpeg()?,
        };
        let video = state
            .session_store
            .video_path(&session_id)
            .map_err(|_| "io_error".to_string())?;
        let original = read_pcm(&state.session_store.original_path(&session_id))?;
        align_video(
            &ffmpeg,
            &video,
            &original,
            meta.sample_rate,
            &AtomicBool::new(false),
        )
    })
    .await;
    match aligned {
        Ok(Ok((offset_secs, drift_ppm))) => ok_json(json!({
            "offset_secs": offset_secs,
            "drift_ppm": drift_ppm,
        })),
        Ok(Err(reason)) => error_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            &reason,
            "No se pudo alinear el vídeo con el audio original.",
        ),
        Err(_) => io_response(),
    }
}

fn parse_range(value: &str, len: u64) -> Result<(u64, u64), ()> {
    let range = value.strip_prefix("bytes=").ok_or(())?;
    if range.contains(',') {
        return Err(());
    }
    let (start_text, end_text) = range.split_once('-').ok_or(())?;
    if start_text.is_empty() {
        let suffix: u64 = end_text.parse().map_err(|_| ())?;
        if suffix == 0 || len == 0 {
            return Err(());
        }
        let start = len.saturating_sub(suffix);
        return Ok((start, len));
    }
    let start: u64 = start_text.parse().map_err(|_| ())?;
    if start >= len {
        return Err(());
    }
    let end_exclusive = if end_text.is_empty() {
        len
    } else {
        let end: u64 = end_text.parse().map_err(|_| ())?;
        if end < start {
            return Err(());
        }
        (end + 1).min(len)
    };
    Ok((start, end_exclusive.max(start)))
}

async fn session_video(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    let path = match state.session_store.video_path(&session_id) {
        Ok(path) => path,
        Err(_) => return io_response(),
    };
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(_) => return io_response(),
    };
    let len = match file.metadata().await {
        Ok(metadata) => metadata.len(),
        Err(_) => return io_response(),
    };
    let range_header = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let (start, end, partial) = match &range_header {
        None => (0, len, false),
        Some(value) => match parse_range(value, len) {
            Ok((start, end)) => (start, end, true),
            Err(()) => {
                let mut response = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
                response.headers_mut().insert(
                    header::CONTENT_RANGE,
                    format!("bytes */{len}").parse().unwrap(),
                );
                return response;
            }
        },
    };
    if start > 0 && file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return io_response();
    }
    let count = end.saturating_sub(start);
    let mut bytes = Vec::with_capacity(count.min(1 << 20) as usize);
    if tokio::io::AsyncReadExt::take(&mut file, count)
        .read_to_end(&mut bytes)
        .await
        .is_err()
    {
        return io_response();
    }
    let mut response = Body::from(bytes).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        meta.video_mime
            .split(';')
            .next()
            .unwrap_or("application/octet-stream")
            .trim()
            .parse()
            .unwrap_or_else(|_| "application/octet-stream".parse().unwrap()),
    );
    response
        .headers_mut()
        .insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, count.to_string().parse().unwrap());
    if partial {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        response.headers_mut().insert(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/ {len}")
                .replace("/ ", "/")
                .parse()
                .unwrap(),
        );
    }
    response
}

fn detector_for_check(state: &DaemonState) -> Option<Box<dyn VoiceActivityDetector>> {
    if let Some(doubles) = &state.generation_doubles {
        return doubles.vad.detector().ok();
    }
    #[cfg(feature = "native-stt")]
    {
        use avi_core::VadModel as _;
        let dir = state
            .model_store
            .model_snapshot_path(avi_shared::paths::SILERO_VAD_MODEL)?;
        let model =
            avi_stt::SileroVadModel::new(dir.join(avi_shared::paths::SILERO_VAD_MODEL_FILE))
                .ok()?;
        model.detector().ok()
    }
    #[cfg(not(feature = "native-stt"))]
    None
}

fn phrase_warnings_for(
    state: &DaemonState,
    meta: &SessionMeta,
    start: u64,
    end: u64,
) -> Result<(Vec<PhraseWarning>, bool), Box<Response>> {
    let Some(mut detector) = detector_for_check(state) else {
        return Ok((Vec::new(), true));
    };
    let original = read_pcm(&state.session_store.original_path(&meta.id))
        .map_err(|_| Box::new(io_response()))?;
    let original_16k =
        resample_to_16k(&original, meta.sample_rate).map_err(|_| Box::new(io_response()))?;
    Ok((
        phrase_cut_warnings(
            &original_16k,
            meta.sample_rate,
            &[start, end],
            detector.as_mut(),
        ),
        false,
    ))
}

fn parse_u64_field(body: &Value, field: &str) -> Option<u64> {
    body.get(field).and_then(Value::as_u64)
}

fn parse_json_body(body: &Bytes) -> Result<Value, Box<Response>> {
    if body.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(body)
        .map_err(|_| Box::new(usage_response("El cuerpo debe ser JSON válido.")))
}

async fn check_selection_route(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    let body = match parse_json_body(&body) {
        Ok(body) => body,
        Err(response) => return *response,
    };
    let (Some(start), Some(end)) = (
        parse_u64_field(&body, "start_sample"),
        parse_u64_field(&body, "end_sample"),
    ) else {
        return usage_response("La selección necesita start_sample y end_sample enteros.");
    };
    if start >= end {
        return usage_response("La selección necesita inicio menor que fin.");
    }
    let events = match state.session_store.event_lines(&session_id) {
        Ok(events) => events,
        Err(_) => return io_response(),
    };
    let final_sample = match final_sample(&state, &meta, &events) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    if end > final_sample {
        return usage_response("La selección sale de la sesión.");
    }
    let segments = segments_from_events(&events);
    let check = check_selection(&segments, start, end);
    let (warnings, model_missing) = match phrase_warnings_for(&state, &meta, start, end) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    ok_json(json!({
        "included": check.included,
        "crossing": check.crossing.iter().map(|cross| json!({
            "segment_id": cross.segment_id,
            "boundary": cross.boundary.as_str(),
            "edge_sample": cross.edge_sample,
        })).collect::<Vec<_>>(),
        "phrase_warnings": warnings.iter().map(|warning| json!({
            "boundary": warning.boundary.as_str(),
            "proposal_sample": warning.proposal_sample,
        })).collect::<Vec<_>>(),
        "model_missing": model_missing,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundaryDecision {
    KeepOriginal,
    MoveToSegmentEdge,
    MoveToSilenceMidpoint,
}

fn parse_decision(value: Option<&Value>) -> Result<BoundaryDecision, Box<Response>> {
    match value.and_then(Value::as_str) {
        None | Some("keep_original") => Ok(BoundaryDecision::KeepOriginal),
        Some("move_to_segment_edge") => Ok(BoundaryDecision::MoveToSegmentEdge),
        Some("move_to_silence_midpoint") => Ok(BoundaryDecision::MoveToSilenceMidpoint),
        Some(_) => Err(Box::new(usage_response(
            "La decisión de borde indicada no existe.",
        ))),
    }
}

fn resolve_selection(
    state: &DaemonState,
    meta: &SessionMeta,
    events: &[Value],
    selection: &str,
    decisions: (BoundaryDecision, BoundaryDecision),
) -> Result<(String, u64, u64), Box<Response>> {
    let final_sample = final_sample(state, meta, events)?;
    if selection == "session" {
        if decisions
            != (
                BoundaryDecision::KeepOriginal,
                BoundaryDecision::KeepOriginal,
            )
        {
            return Err(Box::new(usage_response(
                "La sesión completa solo admite conservar los límites originales.",
            )));
        }
        return Ok((selection.to_string(), 0, final_sample));
    }
    if let Some(index_text) = selection.strip_prefix("take-") {
        if decisions
            != (
                BoundaryDecision::KeepOriginal,
                BoundaryDecision::KeepOriginal,
            )
        {
            return Err(Box::new(usage_response(
                "Una toma solo admite conservar los límites originales; ajusta creando un fragmento.",
            )));
        }
        let Ok(index) = index_text.parse::<usize>() else {
            return Err(Box::new(usage_response(
                "La selección indicada no es válida.",
            )));
        };
        if index == 0 {
            return Err(Box::new(usage_response(
                "La selección indicada no es válida.",
            )));
        }
        let takes = takes_from_events(events, final_sample);
        let Some((start, end)) = takes.get(index - 1).copied() else {
            return Err(Box::new(invalid_id()));
        };
        return Ok((selection.to_string(), start, end));
    }
    let Some(rest) = selection.strip_prefix("fragment-") else {
        return Err(Box::new(usage_response(
            "La selección indicada no es válida.",
        )));
    };
    let parts: Vec<&str> = rest.split('-').collect();
    if parts.len() != 2 {
        return Err(Box::new(usage_response(
            "La selección indicada no es válida.",
        )));
    }
    let (Ok(start), Ok(end)) = (parts[0].parse::<u64>(), parts[1].parse::<u64>()) else {
        return Err(Box::new(usage_response(
            "La selección indicada no es válida.",
        )));
    };
    if start >= end || end > final_sample {
        return Err(Box::new(usage_response("La selección sale de la sesión.")));
    }
    if decisions
        == (
            BoundaryDecision::KeepOriginal,
            BoundaryDecision::KeepOriginal,
        )
    {
        return Ok((format!("fragment-{start}-{end}"), start, end));
    }
    let segments = segments_from_events(events);
    let check = check_selection(&segments, start, end);
    let (warnings, _model_missing) = phrase_warnings_for(state, meta, start, end)?;
    let apply = |decision: BoundaryDecision,
                 boundary: SelectionBoundary,
                 proposed: u64|
     -> Result<u64, Box<Response>> {
        match decision {
            BoundaryDecision::KeepOriginal => Ok(proposed),
            BoundaryDecision::MoveToSegmentEdge => Ok(check
                .crossing
                .iter()
                .find(|cross| cross.boundary == boundary)
                .map_or(proposed, |cross| cross.edge_sample)),
            BoundaryDecision::MoveToSilenceMidpoint => warnings
                .iter()
                .find(|warning| warning.boundary == boundary)
                .map(|warning| warning.proposal_sample)
                .ok_or_else(|| {
                    Box::new(usage_response(
                        "No hay una propuesta de silencio para ese límite.",
                    ))
                }),
        }
    };
    let final_start = apply(decisions.0, SelectionBoundary::Start, start)?;
    let final_end = apply(decisions.1, SelectionBoundary::End, end)?;
    if final_start >= final_end || final_end > final_sample {
        return Err(Box::new(usage_response(
            "La selección ajustada sale de la sesión.",
        )));
    }
    Ok((
        format!("fragment-{final_start}-{final_end}"),
        final_start,
        final_end,
    ))
}

async fn create_generations(State(state): State<Arc<DaemonState>>, body: Bytes) -> Response {
    let body = match parse_json_body(&body) {
        Ok(body) => body,
        Err(response) => return *response,
    };
    let Some(session_text) = body.get("session_id").and_then(Value::as_str) else {
        return usage_response("Falta session_id.");
    };
    let session_id = match parse_session_id(session_text) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    if !matches!(
        meta.status,
        SessionStatus::Finalized | SessionStatus::Recoverable
    ) {
        return conflict_response(
            "La sesión aún se está grabando; termina la grabación para generar versiones.",
        );
    }
    let Some(selection) = body.get("selection").and_then(Value::as_str) else {
        return usage_response("Falta selection.");
    };
    let Some(variants_value) = body.get("variants").and_then(Value::as_array) else {
        return usage_response("Falta la lista variants.");
    };
    if variants_value.is_empty() {
        return usage_response("La lista variants está vacía.");
    }
    let mut variants = Vec::with_capacity(variants_value.len());
    for variant in variants_value {
        let Some(variant) = variant.as_str() else {
            return usage_response("Cada variante debe ser texto.");
        };
        if !matches!(variant, "original" | "live" | "es" | "en") {
            return usage_response("Una variante indicada no existe.");
        }
        variants.push(variant.to_string());
    }
    let decisions_value = body.get("boundary_decisions");
    let decision_start = match parse_decision(decisions_value.and_then(|v| v.get("start"))) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let decision_end = match parse_decision(decisions_value.and_then(|v| v.get("end"))) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let events = match state.session_store.event_lines(&session_id) {
        Ok(events) => events,
        Err(_) => return io_response(),
    };
    let (identity, start, end) = match resolve_selection(
        &state,
        &meta,
        &events,
        selection,
        (decision_start, decision_end),
    ) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let requests: Vec<GenerationRequest> = variants
        .into_iter()
        .map(|variant| GenerationRequest {
            variant,
            selection: identity.clone(),
            start,
            end,
        })
        .collect();
    match state
        .generation
        .enqueue_batch(&state, &session_id, &requests)
    {
        Ok(versions) => ok_json(json!({
            "jobs": versions.iter().map(version_json).collect::<Vec<_>>()
        })),
        Err(error) => service_error_response(&error),
    }
}

async fn list_generations(State(state): State<Arc<DaemonState>>) -> Response {
    let queue = state.generation.queue();
    let progress = queue.progress();
    let versions: Vec<Value> = queue
        .versions()
        .iter()
        .map(|version| {
            let mut value = version_json(version);
            // Solo los trabajos vivos tienen avance.
            value["progress"] = json!(progress.get(&version.gid).map(|live| json!({
                "fraction": live.fraction,
                "remaining_secs": live.remaining_secs,
            })));
            value
        })
        .collect();
    ok_json(json!({ "versions": versions }))
}

async fn abandon_generation(
    State(state): State<Arc<DaemonState>>,
    AxumPath(gid): AxumPath<String>,
) -> Response {
    match state.generation.queue().abandon(&gid) {
        Ok(version) => ok_json(version_json(&version)),
        Err(reason) if reason == "invalid_identifier" => invalid_id(),
        Err(reason) if reason == "usage_error" => {
            conflict_response("La versión no admite abandonarse en su estado actual.")
        }
        Err(_) => io_response(),
    }
}

async fn retry_generation(
    State(state): State<Arc<DaemonState>>,
    AxumPath(gid): AxumPath<String>,
) -> Response {
    match state.generation.retry(&state, &gid) {
        Ok(version) => ok_json(version_json(&version)),
        Err(error) => service_error_response(&error),
    }
}

async fn keep_session(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let _gate = state.generation.lock_gate();
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    if matches!(
        meta.status,
        SessionStatus::Recording | SessionStatus::Draining
    ) {
        return conflict_response(
            "La sesión aún se está grabando; podrás conservarla al terminar.",
        );
    }
    if state
        .session_store
        .update_meta(&session_id, |meta| meta.keep = true)
        .is_err()
    {
        return io_response();
    }
    ok_json(json!({ "id": session_id.as_str(), "keep": true }))
}

async fn discard_session(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
    body: Bytes,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let body = match parse_json_body(&body) {
        Ok(body) => body,
        Err(response) => return *response,
    };
    let force = match body.get("force") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return usage_response("El campo force debe ser verdadero o falso."),
    };
    let _gate = state.generation.lock_gate();
    let meta = match load_meta(&state, &session_id) {
        Ok(meta) => meta,
        Err(response) => return *response,
    };
    if matches!(
        meta.status,
        SessionStatus::Recording | SessionStatus::Draining
    ) || state.generation.has_live_for(&session_id)
    {
        return engines_reserved_response();
    }
    if meta.keep && !force {
        return conflict_response(
            "La sesión está conservada; confirma el descarte para borrarla igualmente.",
        );
    }
    match state.session_store.remove(&session_id) {
        Ok(()) => ok_json(json!({ "id": session_id.as_str(), "discarded": true })),
        Err(_) if !state.session_store.session_dir(&session_id).is_dir() => invalid_id(),
        Err(_) => io_response(),
    }
}

async fn recover_session(
    State(state): State<Arc<DaemonState>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let session_id = match parse_session_id(&id) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    if state.session_phase().label() != "idle" || state.reserved_session_id().is_some() {
        return engines_reserved_response();
    }
    if load_meta(&state, &session_id).is_err() {
        return invalid_id();
    }
    if state.session_store.recover_unfinished().is_err() {
        return io_response();
    }
    // Recuperar resuelve la interrupción: la sesión queda guardada como las
    // demás y la aplicación deja de preguntar por ella al abrirse.
    let Ok(meta) = state.session_store.update_meta(&session_id, |meta| {
        meta.status = SessionStatus::Finalized;
    }) else {
        return io_response();
    };
    match detail_json(&state, &meta) {
        Ok(detail) => ok_json(detail),
        Err(response) => *response,
    }
}
