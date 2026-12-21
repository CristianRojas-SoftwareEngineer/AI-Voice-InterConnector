// This Source Code Form is subject to the terms of the Mozilla Public License, v. 2.0.
// If a copy of the MPL was not distributed with this file, You can obtain one at https://mozilla.org/MPL/2.0/.
//
// Copyright (c) 2026 Cristián Rojas Arredondo.
// SPDX-License-Identifier: MPL-2.0

//! Cola secuencial de generación de versiones, sin propiedad de motores.
//!
//! La fuente única de identidad y estado es el almacén de sesiones: cada
//! transición se persiste en la ficha de su sesión en el momento en que
//! ocurre. El único trabajador nace perezosamente en el primer trabajo vivo
//! y ejecuta los trabajos en el orden en que se encolaron.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use avi_store::{SessionId, SessionStore, SessionVersion};

use crate::export::segments_from_events;

/// Trabajo que recibe la ejecutora inyectada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationJob {
    pub gid: String,
    pub session_id: String,
    pub variant: String,
    pub selection: String,
    pub start_sample: u64,
    pub end_sample: u64,
}

/// Versión persistida tal como la lee la revisión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GenerationVersion {
    pub gid: String,
    pub session_id: String,
    pub variant: String,
    pub selection: String,
    pub status: String,
    pub reason: String,
    pub path: PathBuf,
    pub start_sample: u64,
    pub end_sample: u64,
}

/// Ejecutora de un trabajo: devuelve la ruta del MP4 o el motivo del fallo.
pub type GenerationExecutor =
    Arc<dyn Fn(&GenerationJob, &AtomicBool) -> Result<PathBuf, String> + Send + Sync>;

struct Inner {
    queue: VecDeque<String>,
    running: Option<String>,
    cancels: HashMap<String, Arc<AtomicBool>>,
    next_gid: u64,
    started: bool,
}

struct QueueState {
    inner: Mutex<Inner>,
    ready: Condvar,
    executor: Mutex<GenerationExecutor>,
    empty_callback: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    entry_lock: Mutex<()>,
}

/// Cola de generación sobre el almacén de sesiones.
#[derive(Clone)]
pub struct GenerationQueue {
    store: SessionStore,
    state: Arc<QueueState>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn gid_number(gid: &str) -> u64 {
    gid.strip_prefix("gen-")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

fn to_version(session_id: &SessionId, version: &SessionVersion) -> GenerationVersion {
    GenerationVersion {
        gid: version.gid.clone(),
        session_id: session_id.as_str().to_string(),
        variant: version.variant.clone(),
        selection: version.selection.clone(),
        status: version.status.clone(),
        reason: version.reason.clone(),
        path: version.path.clone(),
        start_sample: version.start_sample,
        end_sample: version.end_sample,
    }
}

impl GenerationQueue {
    /// Abre la cola sobre el almacén: reconcilia lo `queued`/`running`
    /// heredado como `failed`/`interrupted` y siembra el contador de `gid`
    /// desde el mayor sufijo persistido.
    pub fn open(store: SessionStore) -> Result<Self, String> {
        let mut next_gid = 1u64;
        for meta in store.list_tolerant() {
            for version in &meta.versions {
                next_gid = next_gid.max(gid_number(&version.gid) + 1);
            }
            if meta
                .versions
                .iter()
                .any(|v| v.status == "queued" || v.status == "running")
            {
                store
                    .update_meta(&meta.id, |meta| {
                        for version in &mut meta.versions {
                            if version.status == "queued" || version.status == "running" {
                                version.status = "failed".to_string();
                                version.reason = "interrupted".to_string();
                                version.path = PathBuf::new();
                            }
                        }
                    })
                    .map_err(|e| e.to_string())?;
            }
        }
        let fallback: GenerationExecutor = Arc::new(|_, _| Err("io_error".to_string()));
        Ok(Self {
            store,
            state: Arc::new(QueueState {
                inner: Mutex::new(Inner {
                    queue: VecDeque::new(),
                    running: None,
                    cancels: HashMap::new(),
                    next_gid,
                    started: false,
                }),
                ready: Condvar::new(),
                executor: Mutex::new(fallback),
                empty_callback: Mutex::new(None),
                entry_lock: Mutex::new(()),
            }),
        })
    }

    /// Abre la cola con la ejecutora ya inyectada.
    pub fn with_executor(
        store: SessionStore,
        executor: GenerationExecutor,
    ) -> Result<Self, String> {
        let queue = Self::open(store)?;
        queue.set_executor(executor);
        Ok(queue)
    }

    /// Fija la ejecutora de los trabajos venideros.
    pub fn set_executor(&self, executor: GenerationExecutor) {
        *lock(&self.state.executor) = executor;
    }

    /// Registra el aviso de cola vacía: se invoca una vez por transición a
    /// vacío, siempre fuera del cerrojo interno.
    pub fn set_empty_callback(&self, callback: impl Fn() + Send + Sync + 'static) {
        *lock(&self.state.empty_callback) = Some(Arc::new(callback));
    }

    /// Hay algún trabajo `queued` o `running` en esta cola.
    pub fn has_live_work(&self) -> bool {
        let inner = lock(&self.state.inner);
        !inner.queue.is_empty() || inner.running.is_some()
    }

    fn find(&self, gid: &str) -> Option<GenerationVersion> {
        self.store.list_tolerant().iter().find_map(|meta| {
            meta.versions
                .iter()
                .find(|v| v.gid == gid)
                .map(|v| to_version(&meta.id, v))
        })
    }

    /// Versión persistida por su `gid`, o el motivo `invalid_identifier`.
    pub fn version_by_gid(&self, gid: &str) -> Result<GenerationVersion, String> {
        self.find(gid)
            .ok_or_else(|| "invalid_identifier".to_string())
    }

    /// Todas las versiones persistidas, ordenadas por `gid` ascendente.
    pub fn versions(&self) -> Vec<GenerationVersion> {
        let mut versions: Vec<GenerationVersion> = self
            .store
            .list_tolerant()
            .iter()
            .flat_map(|meta| meta.versions.iter().map(move |v| to_version(&meta.id, v)))
            .collect();
        versions.sort_by(|a, b| {
            gid_number(&a.gid)
                .cmp(&gid_number(&b.gid))
                .then_with(|| a.gid.cmp(&b.gid))
        });
        versions
    }

    fn update_best_effort(&self, gid: &str, edit: impl FnOnce(&mut SessionVersion)) {
        if let Err(error) = self.update_version(gid, edit) {
            eprintln!("No se pudo persistir la transición de {gid}: {error}");
        }
    }

    fn update_version(
        &self,
        gid: &str,
        edit: impl FnOnce(&mut SessionVersion),
    ) -> Result<GenerationVersion, String> {
        let found = self.version_by_gid(gid)?;
        let session_id =
            SessionId::parse(&found.session_id).map_err(|_| "invalid_identifier".to_string())?;
        self.store
            .update_meta(&session_id, |meta| {
                if let Some(version) = meta.versions.iter_mut().find(|v| v.gid == gid) {
                    edit(version);
                }
            })
            .map_err(|_| "io_error".to_string())?;
        self.version_by_gid(gid)
    }

    fn selection_crosses(&self, session_id: &SessionId, start: u64, end: u64) -> bool {
        let Ok(events) = self.store.event_lines(session_id) else {
            return false;
        };
        segments_from_events(&events).iter().any(|segment| {
            segment.start_sample < end
                && segment.end_sample > start
                && !(segment.start_sample >= start && segment.end_sample <= end)
        })
    }

    fn session_final_sample(&self, session_id: &SessionId) -> Result<u64, String> {
        let path = self.store.original_path(session_id);
        let len = std::fs::metadata(&path)
            .map_err(|_| "io_error".to_string())?
            .len();
        Ok(len / 2)
    }

    /// Encola una versión o devuelve la existente para la misma selección y
    /// variante. Una `live` con cruce final nace `failed` sin trabajador.
    pub fn enqueue(
        &self,
        session_id: &SessionId,
        variant: &str,
        selection: &str,
        start: u64,
        end: u64,
    ) -> Result<GenerationVersion, String> {
        let _entry = lock(&self.state.entry_lock);
        if start >= end {
            return Err("usage_error".to_string());
        }
        let meta = self
            .store
            .load(session_id)
            .map_err(|_| "invalid_identifier".to_string())?;
        if end > self.session_final_sample(session_id)? {
            return Err("usage_error".to_string());
        }
        let crosses = variant == "live" && self.selection_crosses(session_id, start, end);
        if let Some(existing) = meta
            .versions
            .iter()
            .find(|v| v.variant == variant && v.selection == selection)
        {
            let existing = to_version(&meta.id, existing);
            return match existing.status.as_str() {
                "queued" | "running" | "done" => Ok(existing),
                "failed" | "abandoned" => {
                    if existing.reason == "selection_crosses_segment" || crosses {
                        Ok(existing)
                    } else {
                        self.update_version(&existing.gid, |version| {
                            version.status = "queued".to_string();
                            version.reason = String::new();
                            version.path = PathBuf::new();
                            version.start_sample = start;
                            version.end_sample = end;
                        })?;
                        self.push_queued(&existing.gid);
                        self.version_by_gid(&existing.gid)
                    }
                }
                _ => Ok(existing),
            };
        }

        let gid = {
            let mut inner = lock(&self.state.inner);
            let gid = format!("gen-{}", inner.next_gid);
            inner.next_gid += 1;
            gid
        };
        let (status, reason) = if crosses {
            ("failed", "selection_crosses_segment")
        } else {
            ("queued", "")
        };
        self.store
            .update_meta(session_id, |meta| {
                meta.versions.push(SessionVersion {
                    gid: gid.clone(),
                    variant: variant.to_string(),
                    selection: selection.to_string(),
                    status: status.to_string(),
                    reason: reason.to_string(),
                    path: PathBuf::new(),
                    start_sample: start,
                    end_sample: end,
                });
            })
            .map_err(|_| "io_error".to_string())?;
        if !crosses {
            self.push_queued(&gid);
        }
        self.version_by_gid(&gid)
    }

    /// Reencola una versión `failed` o `abandoned` con su mismo `gid`.
    pub fn retry(&self, gid: &str) -> Result<GenerationVersion, String> {
        let _entry = lock(&self.state.entry_lock);
        let current = self.version_by_gid(gid)?;
        if current.reason == "selection_crosses_segment"
            && matches!(current.status.as_str(), "failed" | "abandoned")
        {
            return Err("usage_error".to_string());
        }
        if !matches!(current.status.as_str(), "failed" | "abandoned") {
            return Err("usage_error".to_string());
        }
        self.update_version(gid, |version| {
            version.status = "queued".to_string();
            version.reason = String::new();
            version.path = PathBuf::new();
        })?;
        self.push_queued(gid);
        self.version_by_gid(gid)
    }

    /// Abandona una versión `queued`, `running` o `failed`.
    pub fn abandon(&self, gid: &str) -> Result<GenerationVersion, String> {
        let current = self.version_by_gid(gid)?;
        match current.status.as_str() {
            "queued" => {
                {
                    let mut inner = lock(&self.state.inner);
                    inner.queue.retain(|queued| queued != gid);
                }
                self.state.ready.notify_all();
                let version = self.update_version(gid, |version| {
                    version.status = "abandoned".to_string();
                })?;
                self.notify_if_empty();
                Ok(version)
            }
            "running" => {
                {
                    let inner = lock(&self.state.inner);
                    if let Some(flag) = inner.cancels.get(gid) {
                        flag.store(true, Ordering::SeqCst);
                    }
                }
                self.state.ready.notify_all();
                self.version_by_gid(gid)
            }
            "failed" => self.update_version(gid, |version| {
                version.status = "abandoned".to_string();
            }),
            _ => Err("usage_error".to_string()),
        }
    }

    fn push_queued(&self, gid: &str) {
        {
            let mut inner = lock(&self.state.inner);
            if !inner.queue.iter().any(|queued| queued == gid)
                && inner.running.as_deref() != Some(gid)
            {
                inner.queue.push_back(gid.to_string());
            }
        }
        self.state.ready.notify_all();
        self.ensure_worker();
    }

    fn ensure_worker(&self) {
        {
            let mut inner = lock(&self.state.inner);
            if inner.started {
                return;
            }
            inner.started = true;
        }
        let queue = self.clone();
        std::thread::Builder::new()
            .name("avi-generation".to_string())
            .spawn(move || queue.worker_loop())
            .expect("no se pudo arrancar el trabajador de generación");
    }

    fn worker_loop(&self) {
        loop {
            let (gid, cancel) = {
                let mut inner = lock(&self.state.inner);
                loop {
                    if let Some(gid) = inner.queue.pop_front() {
                        let flag = Arc::new(AtomicBool::new(false));
                        inner.cancels.insert(gid.clone(), flag.clone());
                        inner.running = Some(gid.clone());
                        break (gid, flag);
                    }
                    inner = self
                        .state
                        .ready
                        .wait(inner)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            };
            let Some(found) = self.find(&gid) else {
                self.clear_running(&gid);
                continue;
            };
            let job = GenerationJob {
                gid: gid.clone(),
                session_id: found.session_id.clone(),
                variant: found.variant.clone(),
                selection: found.selection.clone(),
                start_sample: found.start_sample,
                end_sample: found.end_sample,
            };
            self.update_best_effort(&gid, |version| {
                version.status = "running".to_string();
                version.reason = String::new();
                version.path = PathBuf::new();
            });
            let executor = lock(&self.state.executor).clone();
            let outcome = executor(&job, &cancel);
            self.clear_running(&gid);
            if cancel.load(Ordering::SeqCst) {
                self.update_best_effort(&gid, |version| {
                    version.status = "abandoned".to_string();
                    version.path = PathBuf::new();
                });
            } else {
                match outcome {
                    Ok(path) => {
                        self.update_best_effort(&gid, |version| {
                            version.status = "done".to_string();
                            version.reason = String::new();
                            version.path = path;
                        });
                    }
                    Err(reason) => {
                        let reason = if reason.is_empty() {
                            "io_error".to_string()
                        } else {
                            reason
                        };
                        self.update_best_effort(&gid, |version| {
                            version.status = "failed".to_string();
                            version.reason = reason;
                            version.path = PathBuf::new();
                        });
                    }
                }
            }
            self.notify_if_empty();
        }
    }

    fn clear_running(&self, gid: &str) {
        let mut inner = lock(&self.state.inner);
        if inner.running.as_deref() == Some(gid) {
            inner.running = None;
        }
        inner.cancels.remove(gid);
    }

    fn notify_if_empty(&self) {
        let callback = {
            let inner = lock(&self.state.inner);
            if !inner.queue.is_empty() || inner.running.is_some() {
                return;
            }
            lock(&self.state.empty_callback).clone()
        };
        if let Some(callback) = callback {
            callback();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use avi_store::{SessionMeta, SessionStatus};
    use std::fs;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    fn wait_status(queue: &GenerationQueue, gid: &str, wanted: &str) -> GenerationVersion {
        for _ in 0..400 {
            if let Ok(version) = queue.version_by_gid(gid) {
                if version.status == wanted {
                    return version;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "la versión {gid} no llegó a {wanted}: {:?}",
            queue.version_by_gid(gid)
        );
    }

    fn fixture() -> (tempfile::TempDir, SessionStore, SessionId) {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::at(dir.path().join("sessions"));
        let id = SessionId::parse("sesion-1").unwrap();
        let writer = store
            .create(SessionMeta {
                id: id.clone(),
                input_language: "es".to_string(),
                voice: "default".to_string(),
                voice_sha256: String::new(),
                status: SessionStatus::Recording,
                sample_rate: 48_000,
                video_mime: "video/webm".to_string(),
                created_at: "2026-01-01T00:00:00Z".to_string(),
                keep: false,
                versions: Vec::new(),
            })
            .unwrap();
        let mut writer = writer;
        writer.append_original(&vec![0i16; 144_000]).unwrap();
        writer.finalize(SessionStatus::Finalized).unwrap();
        (dir, store, id)
    }

    fn ok_executor(calls: Arc<AtomicUsize>) -> GenerationExecutor {
        Arc::new(move |job, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(PathBuf::from(format!("{}.mp4", job.gid)))
        })
    }

    #[test]
    fn orders_dedupes_and_keeps_gid_on_retry() {
        let (_dir, store, id) = fixture();
        let calls = Arc::new(AtomicUsize::new(0));
        let fail = Arc::new(AtomicBool::new(true));
        let executor: GenerationExecutor = {
            let calls = calls.clone();
            let fail = fail.clone();
            Arc::new(move |job, _| {
                calls.fetch_add(1, Ordering::SeqCst);
                if fail.load(Ordering::SeqCst) {
                    Err("synthesis_failed".to_string())
                } else {
                    Ok(PathBuf::from(format!("{}.mp4", job.gid)))
                }
            })
        };
        let queue = GenerationQueue::with_executor(store, executor).unwrap();
        let first = queue.enqueue(&id, "es", "session", 0, 144_000).unwrap();
        let duplicate = queue.enqueue(&id, "es", "session", 0, 144_000).unwrap();
        assert_eq!(duplicate.gid, first.gid);
        let failed = wait_status(&queue, &first.gid, "failed");
        assert_eq!(failed.reason, "synthesis_failed");
        fail.store(false, Ordering::SeqCst);
        let retried = queue.retry(&first.gid).unwrap();
        assert_eq!(retried.gid, first.gid);
        let done = wait_status(&queue, &first.gid, "done");
        assert_eq!(done.path, PathBuf::from(format!("{}.mp4", first.gid)));
        let again = queue.enqueue(&id, "es", "session", 0, 144_000).unwrap();
        assert_eq!(again.gid, first.gid);
        assert_eq!(again.status, "done");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!(queue.abandon(&first.gid).is_err());
    }

    #[test]
    fn abandon_queued_running_and_failed() {
        let (_dir, store, id) = fixture();
        let release = Arc::new(AtomicBool::new(false));
        let executor: GenerationExecutor = {
            let release = release.clone();
            Arc::new(move |_job, cancel| {
                while !release.load(Ordering::SeqCst) && !cancel.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                if cancel.load(Ordering::SeqCst) {
                    Err("interrupted".to_string())
                } else {
                    Ok(PathBuf::from("running.mp4"))
                }
            })
        };
        let queue = GenerationQueue::with_executor(store, executor).unwrap();
        let running = queue
            .enqueue(&id, "original", "session", 0, 144_000)
            .unwrap();
        let queued = queue
            .enqueue(&id, "live", "fragment-0-48000", 0, 48_000)
            .unwrap();
        wait_status(&queue, &running.gid, "running");
        let abandoned_queued = queue.abandon(&queued.gid).unwrap();
        assert_eq!(abandoned_queued.status, "abandoned");
        queue.abandon(&running.gid).unwrap();
        let abandoned_running = wait_status(&queue, &running.gid, "abandoned");
        assert!(abandoned_running.path.as_os_str().is_empty());
        release.store(true, Ordering::SeqCst);

        let (_dir2, store2, id2) = fixture();
        let failing: GenerationExecutor = Arc::new(|_, _| Err("translation_failed".to_string()));
        let queue2 = GenerationQueue::with_executor(store2, failing).unwrap();
        let failed = queue2.enqueue(&id2, "en", "session", 0, 144_000).unwrap();
        wait_status(&queue2, &failed.gid, "failed");
        let abandoned = queue2.abandon(&failed.gid).unwrap();
        assert_eq!(abandoned.status, "abandoned");
        assert_eq!(abandoned.reason, "translation_failed");
    }

    #[test]
    fn open_reconciles_and_never_reuses_gid() {
        let (_dir, store, id) = fixture();
        store
            .update_meta(&id, |meta| {
                meta.versions.push(SessionVersion {
                    gid: "gen-2".to_string(),
                    variant: "es".to_string(),
                    selection: "session".to_string(),
                    status: "queued".to_string(),
                    reason: String::new(),
                    path: PathBuf::new(),
                    start_sample: 0,
                    end_sample: 144_000,
                });
                meta.versions.push(SessionVersion {
                    gid: "gen-7".to_string(),
                    variant: "en".to_string(),
                    selection: "session".to_string(),
                    status: "running".to_string(),
                    reason: String::new(),
                    path: PathBuf::new(),
                    start_sample: 0,
                    end_sample: 144_000,
                });
            })
            .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let queue = GenerationQueue::with_executor(store.clone(), ok_executor(calls)).unwrap();
        for gid in ["gen-2", "gen-7"] {
            let version = queue.version_by_gid(gid).unwrap();
            assert_eq!(version.status, "failed");
            assert_eq!(version.reason, "interrupted");
        }
        let next = queue
            .enqueue(&id, "original", "session", 0, 144_000)
            .unwrap();
        assert_eq!(next.gid, "gen-8");
    }

    #[test]
    fn live_crossing_is_born_failed_and_cannot_retry() {
        let (_dir, store, id) = fixture();
        let events = r#"{"type":"segment.closed","segment_id":0,"start_sample":0,"end_sample":96000,"mode":"es","session_ms":0,"live_output_bytes":0}
"#;
        fs::write(store.events_path(&id), events).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let queue = GenerationQueue::with_executor(store, ok_executor(calls.clone())).unwrap();
        let version = queue
            .enqueue(&id, "live", "fragment-48000-144000", 48_000, 144_000)
            .unwrap();
        assert_eq!(version.status, "failed");
        assert_eq!(version.reason, "selection_crosses_segment");
        assert!(!queue.has_live_work());
        assert!(queue.retry(&version.gid).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }
}
