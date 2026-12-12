//! Model lifecycle: load/cancel/unload, idle unload, worker drain.
//!
//! Split from `app.rs` with no behavior change (step 1).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use gpui::App;
use jisuno_asr::setup::{Model as AsrModel, ModelRef};
use jisuno_asr::transcribe::Streaming;
use jisuno_logic::hold::Input;
use jisuno_logic::settings::{self, Settings};
use jisuno_ui::hud_model::{
    tail_text, tail_word_confidence, HudState as UiHud, PARTIAL_TAIL_CHARS,
};
use jisuno_ui::settings_model::{short_model_label, CardDownload};

use super::state::{text_summary, AppState};
use super::worker::{worker_main, FromWorker, ToWorker};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelState {
    Unloaded,
    Loading { gen: u64 },
    Warm,
    Failed,
}

/// A model download running on its own thread, reporting over `download_tx`.
/// One at a time. The slot is kept after a cancel until the thread has exited,
/// because the thread holds the model's download lock until then.
pub(crate) struct ActiveDownload {
    pub(crate) model_id: String,
    pub(crate) percent: u32,
    pub(crate) cancel: Arc<AtomicBool>,
    /// What the thread reported, once it has. `None` while it runs.
    pub(crate) outcome: Option<Result<(), String>>,
    pub(crate) thread: JoinHandle<()>,
}

impl ActiveDownload {
    /// The user asked to stop this download.
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }
}

/// The Settings line for a failed download (`app-ui.md` §5). The full error
/// goes to the log; this is the short reason the card shows.
pub(crate) fn download_failure_reason(err: &str) -> String {
    if err.contains("status code 404") {
        "No download source yet — use jisuno models import".into()
    } else if err.contains("status code") {
        "the download server returned an error".into()
    } else if err.contains("timed out") {
        "the download server stopped responding".into()
    } else if err.contains("request failed") {
        "could not reach the download server".into()
    } else if err.contains("sha256 mismatch") || err.contains("size mismatch") {
        "the downloaded file failed its check".into()
    } else if err.contains("is busy") {
        "another download of this model is running".into()
    } else {
        "unexpected error".into()
    }
}

/// Progress/completion reports from the download thread.
pub(crate) enum DownloadEvent {
    Progress { model_id: String, percent: u32 },
    Done { model_id: String },
    Failed { model_id: String, err: String },
}

/// The registry model for a `settings.json` model.
pub(crate) fn asr_model(model: settings::Model) -> AsrModel {
    match model {
        settings::Model::ParakeetV3Int8 => AsrModel::ParakeetV3Int8,
        settings::Model::ParakeetV2Int8 => AsrModel::ParakeetV2Int8,
        settings::Model::NemotronStreamingEnInt8 => AsrModel::NemotronStreamingEnInt8,
    }
}

/// The `ModelRef` string the app keeps and the worker loads: `id`, or `id@ms`
/// for a cache-aware model. A cache-aware model always carries its latency:
/// the setting, or the model default when `model_latency_ms` is null. Parakeet
/// takes no suffix, so a latency setting does not restart it.
pub(crate) fn model_ref(settings: &Settings) -> String {
    let model = asr_model(settings.model);
    let latency_ms = match model.info().streaming {
        Streaming::CacheAware { default_ms, .. } => {
            Some(settings.model_latency_ms.unwrap_or(default_ms))
        }
        Streaming::PauseSplit => None,
    };
    ModelRef { model, latency_ms }.to_string()
}

/// The streaming latency of a `ModelRef` string, when it has one.
pub(crate) fn latency_of(name: &str) -> Option<u32> {
    ModelRef::parse(name).ok().and_then(|spec| spec.latency_ms)
}

/// How often (ms) to ask the worker for live text while listening. A
/// cache-aware model (Nemotron) adds words with every chunk it decodes and
/// answers from what it has, so it is asked every 100 ms and new words reach
/// the HUD as soon as a chunk lands. A pause-split model (Parakeet) has new
/// text only after a pause, so 400 ms is enough.
pub(crate) fn partial_poll_ms(name: &str) -> u64 {
    let streaming = ModelRef::parse(name).map(|spec| spec.model.info().streaming);
    match streaming {
        Ok(jisuno_asr::transcribe::Streaming::CacheAware { .. }) => PARTIAL_POLL_STREAMING_MS,
        _ => PARTIAL_POLL_MS,
    }
}

/// Live-text interval for a cache-aware model ([`partial_poll_ms`]).
pub(crate) const PARTIAL_POLL_STREAMING_MS: u64 = 100;
/// Live-text interval for a pause-split model ([`partial_poll_ms`]).
pub(crate) const PARTIAL_POLL_MS: u64 = 400;

/// The registry id of a `ModelRef` string (`id` or `id@ms`).
pub(crate) fn model_id_part(name: &str) -> &str {
    name.split_once('@').map_or(name, |(id, _)| id)
}

/// Whether the model named by a `ModelRef` string is installed.
pub(crate) fn model_ready(name: &str) -> bool {
    ModelRef::parse(name)
        .map(|spec| spec.model.is_ready())
        .unwrap_or(false)
}

/// The model a selection falls back to when it is not downloaded or fails to
/// load: Parakeet v3, the batch model every earlier release shipped as default.
pub(crate) const FALLBACK_MODEL: &str = "parakeet-tdt-0.6b-v3-int8";

/// The fallback for the `selected` ref: [`FALLBACK_MODEL`] when the selection
/// is another model and the fallback is installed, else `None`.
pub(crate) fn fallback_for(selected: &str, fallback_ready: bool) -> Option<&'static str> {
    (model_id_part(selected) != FALLBACK_MODEL && fallback_ready).then_some(FALLBACK_MODEL)
}

// --- Model lifecycle ---

impl AppState {
    // --- Model lifecycle ---

    /// The ref the helper loads: the fallback while one is in use, else the
    /// model chosen in settings.
    pub(crate) fn active_model(&self) -> &str {
        self.fallback_model.as_deref().unwrap_or(&self.model_name)
    }

    /// Switch to [`FALLBACK_MODEL`] for this run when the selected model
    /// cannot be used (`reason`: "is not downloaded", "failed to load").
    /// Returns false when there is no fallback (already on it, or it is not
    /// installed). The HUD says so once; the selection in settings stays.
    fn use_fallback(&mut self, cx: &mut App, reason: &str) -> bool {
        if self.fallback_model.is_some() {
            return false;
        }
        let Some(fallback) = fallback_for(&self.model_name, model_ready(FALLBACK_MODEL)) else {
            return false;
        };
        let selected = short_model_label(&self.model_name);
        self.log(&format!("{selected} {reason} · falling back to {fallback}"));
        self.fallback_model = Some(fallback.to_string());
        self.show_ephemeral(
            cx,
            UiHud::ConfigError {
                location: "model".to_string(),
                message: format!("{selected} {reason} · using Parakeet v3 for now"),
            },
            "model fallback",
        );
        true
    }

    /// Drop the fallback (the selection changed, or its files arrived): the
    /// next load uses the selected model again.
    pub(crate) fn clear_fallback(&mut self, why: &str) {
        if self.fallback_model.take().is_some() {
            self.log(&format!("model fallback cleared ({why})"));
        }
    }

    pub(crate) fn start_load(&mut self, cx: &mut App, why: &str) {
        if self.model_state == ModelState::Warm {
            self.log(&format!("warm ({why}): already warm"));
            return;
        }
        if matches!(self.model_state, ModelState::Loading { gen } if gen == self.model_gen) {
            self.log(&format!("warm ({why}): already loading"));
            return;
        }
        if !model_ready(self.active_model()) && !self.use_fallback(cx, "is not downloaded") {
            self.log(&format!("warm ({why}): model not downloaded"));
            self.show_ephemeral(cx, UiHud::ModelMissing, "model missing");
            return;
        }
        self.model_gen += 1;
        let gen = self.model_gen;
        self.model_state = ModelState::Loading { gen };
        self.machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .handle(Input::LoadStarted, self.now_ms());
        let _ = self.to_worker.send(ToWorker::Load {
            gen,
            name: self.active_model().to_string(),
        });
        self.log(&format!(
            "model load started ({why}): {}",
            self.active_model()
        ));
    }

    pub(crate) fn cancel_load(&mut self) {
        if let ModelState::Loading { gen } = self.model_state {
            // Settle locally first so the in-flight Warm is ignored; the
            // worker unloads whatever the press started.
            self.model_gen += 1;
            self.model_state = ModelState::Unloaded;
            self.machine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_model_warm(false);
            let _ = self.to_worker.send(ToWorker::Cancel { gen });
            self.log("model load cancelled");
        }
    }

    /// Start (or resume) downloading `model_id` on a thread; progress and
    /// completion arrive as [`DownloadEvent`]s. Refused while any download
    /// runs, including one that is cancelling: its thread holds the lock.
    pub(crate) fn start_download(&mut self, model_id: String) {
        self.drain_download();
        if let Some(active) = &self.download {
            let why = if active.model_id == model_id {
                "already running"
            } else {
                "another model is downloading"
            };
            self.log(&format!("download {model_id}: not started ({why})"));
            return;
        }
        self.download_errors.remove(&model_id);
        self.remove_notices.remove(&model_id);
        let cancel = Arc::new(AtomicBool::new(false));
        let tx = self.download_tx.clone();
        let cancel_w = Arc::clone(&cancel);
        let id = model_id.clone();
        self.log(&format!("download {model_id}: started"));
        let thread = std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<()> {
                let model = jisuno_asr::setup::Model::parse(&id)?;
                if model.is_ready() {
                    return Ok(());
                }
                let tls = jisuno_asr::tls::TlsOptions::default();
                jisuno_asr::setup::download_model(
                    &model,
                    &tls,
                    &cancel_w,
                    &mut |p: jisuno_asr::download::Progress| {
                        let percent = p
                            .overall_done
                            .saturating_mul(100)
                            .checked_div(p.overall_total)
                            .map(|q| q.min(100) as u32)
                            .unwrap_or(0);
                        let _ = tx.send(DownloadEvent::Progress {
                            model_id: id.clone(),
                            percent,
                        });
                    },
                )?;
                if cancel_w.load(Ordering::SeqCst) {
                    anyhow::bail!("cancelled");
                }
                model.verify()?;
                Ok(())
            })();
            match result {
                Ok(()) => {
                    let _ = tx.send(DownloadEvent::Done { model_id: id });
                }
                Err(e) => {
                    let _ = tx.send(DownloadEvent::Failed {
                        model_id: id,
                        err: format!("{e:#}"),
                    });
                }
            }
        });
        self.download = Some(ActiveDownload {
            model_id,
            percent: 0,
            cancel,
            outcome: None,
            thread,
        });
    }

    /// Ask the running download of `model_id` to stop. The slot stays until
    /// its thread exits (the card shows `Cancelling…`), so a new start cannot
    /// hit the lock.
    pub(crate) fn cancel_download(&mut self, model_id: &str, why: &str) {
        if let Some(active) = &self.download {
            if active.model_id == model_id && !active.cancelled() {
                active.cancel.store(true, Ordering::SeqCst);
                self.log(&format!("download {model_id} cancel requested ({why})"));
            }
        }
    }

    /// The Settings card state for one model file: its download and the
    /// reason its last download failed.
    pub(crate) fn card_download(&self, file_id: &str) -> (CardDownload, Option<String>) {
        let download = match &self.download {
            Some(active) if active.model_id == file_id && active.cancelled() => {
                CardDownload::Cancelling
            }
            Some(active) if active.model_id == file_id => CardDownload::Running(active.percent),
            Some(_) => CardDownload::Other,
            None => CardDownload::Idle,
        };
        (download, self.download_errors.get(file_id).cloned())
    }

    /// Drain download progress and outcomes into state (the tick calls this).
    /// The slot is freed only once the thread has exited, so the lock it
    /// holds is released before a new download can start.
    pub(crate) fn drain_download(&mut self) {
        // Read before the channel: a finished thread has already sent
        // everything it will send.
        let exited = self
            .download
            .as_ref()
            .is_some_and(|active| active.thread.is_finished());
        while let Ok(event) = self.download_rx.try_recv() {
            let Some(active) = self.download.as_mut() else {
                continue;
            };
            match event {
                DownloadEvent::Progress { model_id, percent } if active.model_id == model_id => {
                    active.percent = percent;
                }
                DownloadEvent::Done { model_id } if active.model_id == model_id => {
                    active.outcome = Some(Ok(()));
                }
                DownloadEvent::Failed { model_id, err } if active.model_id == model_id => {
                    active.outcome = Some(Err(err));
                }
                _ => {}
            }
        }
        if exited {
            self.finish_download();
        }
    }

    /// The download thread has exited: free the slot and keep its outcome.
    /// A user cancel is not an error.
    fn finish_download(&mut self) {
        let Some(active) = self.download.take() else {
            return;
        };
        let cancelled = active.cancelled();
        // The thread has finished, so this returns at once. A panic shows as
        // a missing outcome below.
        let _ = active.thread.join();
        let model_id = active.model_id;
        self.model_present = self.model_files_present();
        match (active.outcome, cancelled) {
            (Some(Ok(())), _) => {
                self.download_errors.remove(&model_id);
                self.log(&format!("download {model_id}: finished"));
                // The selected model arrived while the fallback ran: drop the
                // fallback so the next hold loads the selection.
                if model_id == model_id_part(&self.model_name)
                    && self.fallback_model.is_some()
                    && self.can_unload()
                {
                    self.clear_fallback("selected model downloaded");
                    self.unload_model("selected model downloaded");
                }
            }
            (_, true) => self.log(&format!("download {model_id}: cancelled")),
            (Some(Err(err)), false) => {
                self.log(&format!("download {model_id}: failed: {err}"));
                self.download_errors
                    .insert(model_id, download_failure_reason(&err));
            }
            (None, false) => {
                self.log(&format!("download {model_id}: failed: thread stopped"));
                self.download_errors
                    .insert(model_id, "the download stopped unexpectedly".into());
            }
        }
    }

    /// Unload is only safe with the mic closed and no transcribe pending:
    /// unloading mid-hold drops the utterance being dictated. The socket
    /// handler (socket.rs) maps this to a `busy` reply via the tick-
    /// refreshed snapshot; menu/key/command paths just refuse and log.
    pub(crate) fn can_unload(&self) -> bool {
        !self.mic_open && self.pending.is_none()
    }

    /// The model id changed while idle: drop the old load (a still-running
    /// load is cancelled) and start the new one.
    pub(crate) fn switch_model(&mut self, cx: &mut App, why: &str) {
        if self.model_state == ModelState::Warm {
            self.unload_model(why);
        } else if matches!(self.model_state, ModelState::Loading { .. }) {
            self.cancel_load();
        }
        self.start_load(cx, why);
    }

    pub(crate) fn unload_model(&mut self, why: &str) {
        if !self.can_unload() {
            self.log(&format!(
                "unload ({why}) refused: busy (mic open or transcribe pending)"
            ));
            return;
        }
        if self.model_state == ModelState::Warm {
            let _ = self.to_worker.send(ToWorker::Unload);
            self.model_state = ModelState::Unloaded;
            self.machine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_model_warm(false);
            // The helper child exits; the OS reclaims its whole RSS.
            self.child_rss_mb = None;
            self.set_socket_rss(None);
            self.log(&format!("model unloaded ({why})"));
        } else if matches!(self.model_state, ModelState::Loading { .. }) {
            // Unload during a load stops it instead of letting it finish warm.
            self.cancel_load();
            self.log(&format!("load stopped ({why})"));
        } else if self.model_state == ModelState::Failed {
            // A failed load holds nothing; the next hold tries again.
            self.model_state = ModelState::Unloaded;
            self.log(&format!("unload ({why}): cleared failed load"));
        } else {
            self.log(&format!("unload ({why}): nothing loaded"));
        }
    }

    fn set_socket_rss(&self, rss_mb: Option<u64>) {
        if let Ok(mut snapshot) = self.socket_snapshot.lock() {
            snapshot.rss_mb = rss_mb;
        }
    }

    pub(crate) fn poll_idle_unload(&mut self) {
        let mins = self.settings.unload_after_idle_min;
        if mins == 0 || !self.can_unload() || self.model_state != ModelState::Warm {
            return;
        }
        if self.last_active.elapsed() >= Duration::from_secs(u64::from(mins) * 60) {
            self.unload_model("idle");
        }
    }

    /// A hold that started cold buffered audio while the load ran: begin
    /// the stream now and flush what was captured so far. If key-up already
    /// beat the load (`pending` set), the queued Finish carries the full
    /// clip instead — drop the reserved stream so it never leaks.
    fn flush_cold_stream(&mut self) {
        let Some(stream) = self.stream else {
            return;
        };
        if !self.mic_open || self.stream_begun {
            return;
        }
        if self.pending.is_some() {
            self.clear_stream();
            return;
        }
        if self.to_worker.send(ToWorker::Begin { stream }).is_err() {
            self.stream = None;
            self.log("model worker gone — stream dropped");
            return;
        }
        // The buffer is already 16 kHz (drained incrementally per chunk),
        // debug WAV included: send it as-is instead of resampling the
        // whole clip on the tick. The resampler keeps its state so the
        // following chunks continue with the right filter context.
        let pcm16 = std::mem::take(&mut self.buffer);
        if self
            .to_worker
            .send(ToWorker::Push { stream, pcm: pcm16 })
            .is_err()
        {
            self.stream = None;
            self.log("model worker gone — stream dropped");
            return;
        }
        self.stream_begun = true;
        self.last_partial_poll = Instant::now();
        self.log(&format!("stream {stream} begun (warm flush)"));
    }

    /// Spawn a fresh worker thread on new channels, replacing the dead one.
    pub(crate) fn respawn_worker(&mut self) {
        let (to_worker, worker_rx) = mpsc::channel();
        let (worker_tx, from_worker) = mpsc::channel();
        self.to_worker = to_worker;
        self.from_worker = from_worker;
        std::thread::spawn(move || worker_main(worker_rx, worker_tx));
        self.log("model worker respawned");
    }

    /// The worker thread is gone (a `to_worker` send failed): respawn it,
    /// forget the load, and start it again. The caller re-drives its
    /// utterance from fallback audio, which the cold path decodes behind
    /// the fresh load — dictation survives the restart.
    pub(crate) fn recover_worker(&mut self, cx: &mut App, why: &str) {
        self.respawn_worker();
        self.model_state = ModelState::Unloaded;
        self.machine
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_model_warm(false);
        self.child_rss_mb = None;
        self.start_load(cx, why);
    }

    pub(crate) fn clear_stream(&mut self) {
        self.stream = None;
        self.stream_begun = false;
        self.partial_in_flight = false;
        self.partial_text = None;
    }

    /// The helper child is gone: treat it as unloaded, show the HUD error
    /// once, and let the next hold restart (it spawns a fresh child).
    fn on_worker_crashed(&mut self, cx: &mut App, err: &str) {
        self.clear_stream();
        self.child_rss_mb = None;
        self.set_socket_rss(None);
        if self.model_state != ModelState::Unloaded {
            self.log(&format!("asr worker crashed: {err}"));
            self.model_state = ModelState::Unloaded;
            self.machine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_model_warm(false);
        }
        // Invalidate any Warm still queued behind the crash.
        self.model_gen = self.model_gen.wrapping_add(1);
        if !self.worker_crash_shown {
            self.worker_crash_shown = true;
            self.show_ephemeral(
                cx,
                UiHud::ConfigError {
                    location: "asr-worker".to_string(),
                    message: format!("speech helper exited ({err}) · restarts on next hold"),
                },
                "worker crashed",
            );
        }
        if let Some(pending) = self.pending.take() {
            self.input(
                cx,
                Input::Finished {
                    hud: None,
                    id: pending.id,
                },
                "finished (worker crashed)",
            );
        }
    }

    /// The worker thread is gone (channel disconnect): forget the load and
    /// resolve any pending transcribe as finished-with-error, like a crash.
    /// Quiet once handled — the disconnect recurs every tick until a
    /// respawn replaces the channel.
    pub(crate) fn on_worker_disconnected(&mut self, cx: &mut App) {
        self.clear_stream();
        self.child_rss_mb = None;
        self.set_socket_rss(None);
        if self.model_state != ModelState::Unloaded {
            self.model_state = ModelState::Unloaded;
            self.model_gen = self.model_gen.wrapping_add(1);
            self.machine
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .set_model_warm(false);
            self.log("model worker thread exited");
        }
        if let Some(pending) = self.pending.take() {
            let id = pending.id;
            self.input(
                cx,
                Input::Finished { hud: None, id },
                "finished (worker gone)",
            );
            if !self.worker_crash_shown {
                self.worker_crash_shown = true;
                self.show_ephemeral(
                    cx,
                    UiHud::ConfigError {
                        location: "transcribe".to_string(),
                        message: "model worker exited · restarts on next hold".to_string(),
                    },
                    "worker gone",
                );
            }
        }
    }

    pub(crate) fn drain_worker(&mut self, cx: &mut App) {
        loop {
            match self.from_worker.try_recv() {
                Ok(msg) => self.handle_worker_msg(cx, msg),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.on_worker_disconnected(cx);
                    break;
                }
            }
        }
    }

    pub(crate) fn handle_worker_msg(&mut self, cx: &mut App, msg: FromWorker) {
        match msg {
            FromWorker::Warm {
                gen,
                load_ms,
                child_rss_mb,
            } => {
                if gen != self.model_gen {
                    return;
                }
                self.model_state = ModelState::Warm;
                self.last_active = Instant::now();
                self.machine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .handle(Input::ModelWarm, self.now_ms());
                self.child_rss_mb = Some(child_rss_mb);
                self.set_socket_rss(Some(child_rss_mb));
                self.worker_crash_shown = false;
                self.log(&format!(
                    "model warm (load {load_ms} ms, child {child_rss_mb} MB)"
                ));
                self.flush_cold_stream();
                if !self.mic_open && self.pending.is_none() {
                    self.show_ephemeral(cx, UiHud::ModelReady, "model ready");
                }
            }
            FromWorker::LoadFailed { gen, err } => {
                if gen != self.model_gen {
                    return;
                }
                self.machine
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .handle(Input::LoadFailed, self.now_ms());
                self.log(&format!("model load failed: {err}"));
                // Try Parakeet v3 once before giving up; a hold already
                // running keeps recording and decodes behind the new load.
                self.model_state = ModelState::Unloaded;
                if self.use_fallback(cx, "failed to load") {
                    self.start_load(cx, "fallback");
                    return;
                }
                self.model_state = ModelState::Failed;
                if !self.mic_open && self.pending.is_none() {
                    self.show_ephemeral(
                        cx,
                        UiHud::ConfigError {
                            location: "model".to_string(),
                            message: format!(
                                "{} failed to load · tries again on next hold",
                                short_model_label(self.active_model())
                            ),
                        },
                        "model load failed",
                    );
                }
            }
            FromWorker::Partial {
                stream,
                text,
                confidence,
                word_confidence,
            } => {
                self.partial_in_flight = false;
                if self.settings.partials && self.stream == Some(stream) && self.mic_open {
                    let full = text.trim();
                    let tail = tail_text(full, PARTIAL_TAIL_CHARS).to_string();
                    if !tail.is_empty() {
                        // Keep the scores aligned with the kept words.
                        let word_confidence = tail_word_confidence(full, &tail, &word_confidence);
                        self.partial_text = Some(tail.clone());
                        if let Some(listening) = &mut self.listening {
                            listening.partial = Some(tail.clone());
                            listening.confidence = confidence;
                            listening.word_confidence = word_confidence;
                        }
                        self.log(&format!("partial: {}", text_summary(&tail)));
                        self.refresh_hud_now(cx);
                    }
                }
            }
            FromWorker::PartialFailed { stream } => {
                if self.stream == Some(stream) {
                    self.partial_in_flight = false;
                }
            }
            FromWorker::Transcript {
                id,
                text,
                confidence,
                decode_ms,
                child_rss_mb,
                ..
            } => {
                self.on_transcript(cx, id, text, confidence, decode_ms, child_rss_mb);
                self.set_socket_rss(self.child_rss_mb);
            }
            FromWorker::NotReady { id } => {
                self.log(&format!("worker not ready for {id}"));
                self.clear_stream();
                if self.pending.take().is_some_and(|pending| pending.id == id)
                    && self.input_checked(
                        cx,
                        Input::Finished { hud: None, id },
                        "finished (not ready)",
                    )
                {
                    self.show_ephemeral(cx, UiHud::ModelMissing, "model not ready");
                }
            }
            FromWorker::PendingFailed { id, err } => {
                self.log(&format!("transcribe {id} failed: {err}"));
                self.clear_stream();
                if self.pending.take().is_some_and(|pending| pending.id == id)
                    && self.input_checked(
                        cx,
                        Input::Finished { hud: None, id },
                        "finished (decode failed)",
                    )
                {
                    self.show_ephemeral(cx, UiHud::ModelMissing, "decode failed");
                }
            }
            FromWorker::Crashed { err } => {
                self.on_worker_crashed(cx, &err);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        download_failure_reason, fallback_for, latency_of, model_id_part, model_ref,
        partial_poll_ms, FALLBACK_MODEL, PARTIAL_POLL_MS, PARTIAL_POLL_STREAMING_MS,
    };
    use jisuno_logic::settings::{Model, Settings};

    fn settings(text: &str) -> Settings {
        Settings::parse(text).expect("valid settings")
    }

    #[test]
    fn download_errors_show_a_short_reason() {
        assert_eq!(
            download_failure_reason(
                "all sources failed for m.onnx: mirror failed for m.onnx: request failed: \
                 https://example.test/m.onnx: status code 404"
            ),
            "No download source yet — use jisuno models import"
        );
        assert_eq!(
            download_failure_reason("request failed: https://x: status code 503"),
            "the download server returned an error"
        );
        assert_eq!(
            download_failure_reason("download timed out (no data for 30 s)"),
            "the download server stopped responding"
        );
        assert_eq!(
            download_failure_reason("request failed: https://x: Connection refused"),
            "could not reach the download server"
        );
        assert_eq!(
            download_failure_reason("m.onnx: sha256 mismatch (expected a, got b)"),
            "the downloaded file failed its check"
        );
        assert_eq!(
            download_failure_reason("parakeet is busy (download in progress, pid 7)"),
            "another download of this model is running"
        );
        assert_eq!(download_failure_reason("disk full"), "unexpected error");
    }

    #[test]
    fn parakeet_refs_take_no_latency() {
        // The default is Nemotron streaming at its default latency.
        assert_eq!(
            model_ref(&Settings::default()),
            "nemotron-speech-streaming-en-0.6b-int8@560"
        );
        // A latency setting does not change a Parakeet ref, so it never restarts the model.
        let with_latency =
            settings("{\"model\": \"parakeet-tdt-0.6b-v2-int8\", \"model_latency_ms\": 80}");
        assert_eq!(model_ref(&with_latency), "parakeet-tdt-0.6b-v2-int8");
        assert_eq!(latency_of(&model_ref(&with_latency)), None);
    }

    #[test]
    fn nemotron_ref_carries_the_default_or_the_set_latency() {
        let default = settings("{\"model\": \"nemotron-speech-streaming-en-0.6b-int8\"}");
        assert_eq!(default.model, Model::NemotronStreamingEnInt8);
        assert_eq!(
            model_ref(&default),
            "nemotron-speech-streaming-en-0.6b-int8@560"
        );
        let set = settings(
            "{\"model\": \"nemotron-speech-streaming-en-0.6b-int8\", \"model_latency_ms\": 160}",
        );
        assert_eq!(
            model_ref(&set),
            "nemotron-speech-streaming-en-0.6b-int8@160"
        );
        assert_eq!(latency_of(&model_ref(&set)), Some(160));
        assert_eq!(
            model_id_part(&model_ref(&set)),
            "nemotron-speech-streaming-en-0.6b-int8"
        );
    }

    #[test]
    fn explicit_default_latency_is_the_same_ref() {
        // null and 560 load the same model, so the app does not reload on the change.
        let null = settings("{\"model\": \"nemotron-speech-streaming-en-0.6b-int8\"}");
        let explicit = settings(
            "{\"model\": \"nemotron-speech-streaming-en-0.6b-int8\", \"model_latency_ms\": 560}",
        );
        assert_eq!(model_ref(&null), model_ref(&explicit));
    }

    #[test]
    fn model_refs_parse_back_to_the_worker_spec() {
        for name in [
            "parakeet-tdt-0.6b-v3-int8",
            "nemotron-speech-streaming-en-0.6b-int8@80",
            "nemotron-speech-streaming-en-0.6b-int8@1120",
        ] {
            let spec = jisuno_asr::setup::ModelRef::parse(name).expect(name);
            assert_eq!(spec.to_string(), name);
        }
    }

    #[test]
    fn streaming_models_are_asked_for_live_text_more_often() {
        assert_eq!(
            partial_poll_ms("nemotron-speech-streaming-en-0.6b-int8@560"),
            PARTIAL_POLL_STREAMING_MS
        );
        assert_eq!(
            partial_poll_ms("nemotron-speech-streaming-en-0.6b-int8"),
            PARTIAL_POLL_STREAMING_MS
        );
        assert_eq!(
            partial_poll_ms("parakeet-tdt-0.6b-v3-int8"),
            PARTIAL_POLL_MS
        );
        assert_eq!(partial_poll_ms("not-a-model"), PARTIAL_POLL_MS);
    }

    #[test]
    fn the_fallback_is_parakeet_v3_and_only_for_other_models() {
        let parakeet = settings("{\"model\": \"parakeet-tdt-0.6b-v3-int8\"}");
        assert_eq!(model_ref(&parakeet), FALLBACK_MODEL);
        let nemotron = "nemotron-speech-streaming-en-0.6b-int8@560";
        assert_eq!(fallback_for(nemotron, true), Some(FALLBACK_MODEL));
        // Not installed: nothing to fall back to.
        assert_eq!(fallback_for(nemotron, false), None);
        // Already on the fallback: a failure there is final.
        assert_eq!(fallback_for(FALLBACK_MODEL, true), None);
        assert_eq!(
            fallback_for("parakeet-tdt-0.6b-v2-int8", true),
            Some(FALLBACK_MODEL)
        );
    }
}
