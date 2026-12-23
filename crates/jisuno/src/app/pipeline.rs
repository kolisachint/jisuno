//! One dictation from key-down to inserted text: the 20 ms driver, the
//! microphone, the stream to the helper, and the insert.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait};
use gpui::App;
use jisuno_audio::mic::{choose_input, Capture, InputChoice};
use jisuno_audio::tones::{self, Tone};
use jisuno_logic::hold::{Effect, Input};
use jisuno_logic::settings::Insert;
use jisuno_platform::{
    frontmost,
    insert::{self, FocusLost, InsertMode},
    permissions, secure_input,
    status_item::MenuAction,
};
use jisuno_ui::hud_model::{HudState, Problem};
use jisuno_ui::popover_model::{RecentItem, RECENT_MAX};
use jisuno_ui::status_model::Need;

use super::model::ModelState;
use super::state::{text_summary, AppState, LastInsert, ListeningUi, PendingTranscribe, Target};
use super::worker::{AudioSource, Hypothesis, ToWorker};

/// How long one list of input devices is reused: asking for it is slow.
const DEVICES_FOR: Duration = Duration::from_secs(5);
/// How often to look for a password field that holds the keys back (macOS),
/// and for model files that came or went.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// The connected input devices, by name.
pub(crate) fn input_devices() -> Vec<String> {
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, names)) = cache.as_ref().filter(|(at, _)| at.elapsed() < DEVICES_FOR) {
        return names.clone();
    }
    let names: Vec<String> = cpal::default_host()
        .input_devices()
        .map(|devices| devices.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    *cache = Some((Instant::now(), names.clone()));
    names
}

/// Open the chosen input, or the system one when it is not connected.
pub(crate) fn open_input(wanted: &str) -> anyhow::Result<Capture> {
    match choose_input(wanted, &input_devices()) {
        InputChoice::Named(name) => jisuno_audio::mic::start_named(name).or_else(|e| {
            eprintln!("jisuno app: {name}: {e:#}; using the system input");
            jisuno_audio::mic::start()
        }),
        InputChoice::System | InputChoice::Missing => jisuno_audio::mic::start(),
    }
}

impl AppState {
    /// One step of the app; true when it is time to quit.
    pub(crate) fn tick(&mut self, cx: &mut App) -> bool {
        if self.quit_requested {
            self.shutdown();
            cx.quit();
            return true;
        }
        self.open_debug_window(cx);
        self.drain_menu(cx);
        self.drain_download();
        self.drain_bench();
        self.drain_panel(cx);
        self.drain_settings(cx);
        self.drain_setup(cx);
        self.drain_fixes(cx);
        self.poll_access(cx);
        self.check_every_second(cx);
        self.drain_tap(cx);
        self.drain_worker(cx);
        self.drain_hook_requests(cx);
        let effects = self.machine().tick(self.now_ms());
        if !effects.is_empty() {
            self.log(&format!("hold tick -> {} effect(s)", effects.len()));
        }
        self.exec_effects(cx, effects);
        self.sync_session_binds();
        self.drain_mic();
        self.poll_partials();
        self.drain_watch(cx);
        self.apply_when_idle(cx);
        self.poll_idle_unload();
        self.poll_mic_test();
        self.refresh_hud(cx);
        self.refresh_bar();
        self.refresh_windows(cx);
        self.poll_log_size();
        self.drive_debug_hold(cx);
        false
    }

    /// `dev` builds: `--debug-open`. Also how a first run opens Setup.
    fn open_debug_window(&mut self, cx: &mut App) {
        match self.debug_open.take() {
            Some(super::DebugOpen::Popover) => self.toggle_panel(cx),
            Some(super::DebugOpen::Settings) => self.open_settings(cx),
            Some(super::DebugOpen::Setup) => self.open_setup(cx),
            None => {}
        }
    }

    /// `dev` builds: `--debug-hold-ms`, one hold of the dictation key.
    fn drive_debug_hold(&mut self, cx: &mut App) {
        let Some(hold) = self.debug_hold.as_mut() else {
            return;
        };
        let now = Instant::now();
        if !hold.down && now >= hold.down_at {
            hold.down = true;
            self.begin_hold(cx);
        } else if hold.down && now >= hold.up_at {
            self.debug_hold = None;
            self.input(cx, Input::HoldUp, "up (debug)");
        }
    }

    fn shutdown(&mut self) {
        self.log("quitting");
        let _ = self.to_worker.send(ToWorker::Unload);
        self.stop_tap();
    }

    fn drain_menu(&mut self, cx: &mut App) {
        while let Ok(action) = self.menu_rx.try_recv() {
            match action {
                MenuAction::TogglePanel => self.toggle_panel(cx),
                MenuAction::OpenPanel => self.open_panel(cx),
                MenuAction::OpenSettings => self.open_settings(cx),
                MenuAction::WarmModel => self.start_load(cx, "menu"),
                MenuAction::UnloadModel => self.unload_model("menu"),
                MenuAction::Quit => self.quit_requested = true,
            }
        }
    }

    // --- Key-down ---

    /// The dictation key went down. A hold that cannot work never reaches the
    /// machine: the overlay says why, with the button that fixes it.
    pub(crate) fn begin_hold(&mut self, cx: &mut App) {
        match self.hold_blocker() {
            None => {
                self.input(cx, Input::HoldDown, "down");
            }
            Some(HudState::Problem(Problem::SecureInput { app }))
                if self.announced_secure.contains(&app) =>
            {
                self.log(&format!("key paused by {app} (already said)"));
            }
            Some(state) => {
                if let HudState::Problem(Problem::SecureInput { app }) = &state {
                    self.announced_secure.push(app.clone());
                }
                self.show_ephemeral(cx, state, "dictation cannot start");
            }
        }
    }

    fn hold_blocker(&mut self) -> Option<HudState> {
        self.check_secure_input();
        if let Some(app) = self.secure_input.clone() {
            return Some(HudState::Problem(Problem::SecureInput { app }));
        }
        if let Some(Need::Microphone { refused }) = self.access.microphone() {
            return Some(HudState::Problem(Problem::MicrophoneOff {
                refused: *refused,
            }));
        }
        if self.debug_wav.is_none() && cpal::default_host().default_input_device().is_none() {
            return Some(HudState::Problem(Problem::NoMicrophone));
        }
        if !self.model_usable() {
            return Some(match &self.download {
                Some(download) if !download.cancelled() => HudState::ModelDownloading {
                    percent: download.percent,
                },
                _ => HudState::Problem(Problem::ModelMissing),
            });
        }
        None
    }

    /// Ask macOS whether a password field holds the keys back. Naming its app
    /// runs `ioreg` and `ps`, so that happens once per field.
    fn check_secure_input(&mut self) {
        if !secure_input::is_secure_input_enabled() {
            self.secure_input = None;
        } else if self.secure_input.is_none() {
            let app = secure_input::secure_input_holder()
                .and_then(|holder| holder.name)
                .unwrap_or_else(|| "Another app".to_string());
            self.log(&format!("secure input on ({app})"));
            self.secure_input = Some(app);
        }
    }

    fn check_every_second(&mut self, cx: &mut App) {
        if self.checked_at.is_some_and(|at| at.elapsed() < CHECK_EVERY) {
            return;
        }
        self.checked_at = Some(Instant::now());
        self.model_present = self.model_usable();
        let before = self.secure_input.is_some();
        self.check_secure_input();
        if !before && self.secure_input.is_some() {
            // The key-up will not arrive any more.
            self.input(cx, Input::Resync, "resync (secure input)");
        }
    }

    // --- Microphone ---

    fn open_mic(&mut self, cx: &mut App) {
        // Decided only here: OpenMic runs exactly when the machine accepted
        // the press, so an ignored press cannot change where the words go.
        self.target = if self.setup_is_in_front(cx) {
            Some(Target::TryBox)
        } else {
            frontmost::frontmost_app().map(Target::App)
        };
        self.log(&format!("target: {:?}", self.target));
        self.mic_test = None;
        self.mic_open = true;
        self.buffer.clear();
        self.heard_speech = false;
        self.level = 0.0;
        self.resampler = None;
        self.debug_pcm = None;
        self.debug_pos = 0;
        self.debug_next_at = None;
        self.resolve_audio_notes();
        let opened = match self.debug_wav.clone() {
            Some(path) => self.open_debug_wav(&path),
            None => self.open_capture(),
        };
        if let Err(e) = opened {
            self.log(&format!("microphone: {e:#}"));
            self.mic_open = false;
            self.input(cx, Input::Resync, "resync (no microphone)");
            self.show_ephemeral(
                cx,
                HudState::Problem(Problem::NoMicrophone),
                "microphone did not open",
            );
            return;
        }
        // Streaming utterance against the helper child: begin now when warm
        // (pushes flow from `drain_mic`); when cold the stream id is
        // reserved and audio only accumulates until the Warm flush.
        // Id 0 is reserved for the worker one-shot path, never begun.
        self.stream_seq = self.stream_seq.wrapping_add(1).max(1);
        let stream = self.stream_seq;
        self.stream = Some(stream);
        self.stream_begun = false;
        self.partial_in_flight = false;
        if self.model_state == ModelState::Warm {
            if self.to_worker.send(ToWorker::Begin { stream }).is_ok() {
                self.stream_begun = true;
                self.last_partial_poll = Instant::now();
                self.log(&format!("stream {stream} begun (warm)"));
            } else {
                // The worker thread is gone: respawn it and reload. The
                // stream stays reserved and starts when the load lands
                // (flush on Warm); a key-up before then decodes from
                // fallback audio instead.
                self.log("model worker gone at mic open — respawning");
                self.recover_worker(cx, "mic open");
            }
        }
    }

    fn open_capture(&mut self) -> anyhow::Result<()> {
        let started = Instant::now();
        let capture = open_input(&self.settings.input_device)?;
        self.mic_rate = capture.input_rate;
        self.capture = Some(capture);
        self.resampler = Some(jisuno_audio::audio::StreamingResampler::new(
            self.mic_rate,
            jisuno_audio::audio::TARGET_RATE,
        ));
        self.log(&format!(
            "mic open ({} Hz, {} ms)",
            self.mic_rate,
            started.elapsed().as_millis()
        ));
        Ok(())
    }

    /// `dev` builds: a WAV file as the microphone. The clip feeds in 100 ms
    /// chunks on the wall clock while the hold is down, so pause-split
    /// segments decode during the hold like with a real microphone.
    fn open_debug_wav(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        self.debug_pcm = Some(jisuno_audio::audio::load_wav_16k_mono(path)?);
        self.debug_next_at = Some(Instant::now());
        self.heard_speech = true;
        self.level = 0.5;
        self.log("mic: debug wav substitutes for the microphone");
        Ok(())
    }

    fn close_mic(&mut self, discard: bool) {
        if discard {
            // A discard while the overlay shows (Esc, another key) gets the
            // cancel cue. A tap has no overlay yet and stays silent.
            if self.listening.is_some() {
                self.play_tone(Tone::Cancel);
            }
            self.cancel_stream();
            self.resampler = None;
            self.debug_pcm = None;
            self.debug_next_at = None;
        }
        self.drain_mic();
        if !discard {
            self.flush_stream_tail();
        }
        if let Some(capture) = self.capture.take() {
            capture.stop();
        }
        self.mic_open = false;
        if discard {
            self.buffer.clear();
            self.heard_speech = false;
            self.log("mic closed (discarded)");
        } else {
            self.log(&format!("mic closed ({} samples kept)", self.buffer.len()));
        }
    }

    /// Drop the helper stream without decoding (silent hold, failed load):
    /// cancel only what was begun — cancelling a never-begun stream would
    /// error the helper child — then clear the local stream state.
    fn cancel_stream(&mut self) {
        let begun = std::mem::replace(&mut self.stream_begun, false);
        if let Some(stream) = self.stream.take() {
            if begun {
                let _ = self.to_worker.send(ToWorker::CancelStream { stream });
            }
        }
        self.partial_in_flight = false;
    }

    /// Push any filter remainder still held by the streaming resampler
    /// (plus any unfed debug-WAV tail) so key-up `finish` sees everything.
    fn flush_stream_tail(&mut self) {
        if self.debug_pcm.is_some() {
            self.push_debug_chunks(true);
        }
        if self.stream_begun {
            if let Some(stream) = self.stream {
                if let Some(resampler) = self.resampler.as_mut() {
                    let tail = resampler.flush();
                    if !tail.is_empty() {
                        let _ = self.to_worker.send(ToWorker::Push { stream, pcm: tail });
                    }
                }
            }
        }
    }

    /// Feed due 100 ms debug-WAV chunks (16 kHz already). With `catch_up`,
    /// push everything remaining (key-up); otherwise only what the wall
    /// clock has reached (real-time simulation mid-hold).
    fn push_debug_chunks(&mut self, catch_up: bool) {
        const CHUNK: usize = 1600;
        while let (Some(pcm), Some(due)) = (&self.debug_pcm, self.debug_next_at) {
            if self.debug_pos >= pcm.len() || !(catch_up || Instant::now() >= due) {
                return;
            }
            let end = (self.debug_pos + CHUNK).min(pcm.len());
            let chunk = pcm[self.debug_pos..end].to_vec();
            self.debug_pos = end;
            self.debug_next_at = Some(due + Duration::from_millis(100));
            self.level = self.level.max(jisuno_logic::vad::rms(&chunk));
            match self.stream.filter(|_| self.stream_begun) {
                Some(stream) => {
                    let _ = self.to_worker.send(ToWorker::Push { stream, pcm: chunk });
                }
                None => self.buffer.extend_from_slice(&chunk),
            }
        }
    }

    /// Microphone (or debug-WAV) audio into the level meter, the buffer and
    /// the helper's stream.
    fn drain_mic(&mut self) {
        self.push_debug_chunks(false);
        let chunks: Vec<Vec<f32>> = self
            .capture
            .as_ref()
            .map(|capture| capture.chunks.try_iter().collect())
            .unwrap_or_default();
        for chunk in chunks {
            let rms = jisuno_logic::vad::rms(&chunk);
            self.level = self.level.max(rms);
            self.heard_speech |= rms > HEARD_SPEECH_RMS;
            // Resample once per chunk into 16 kHz: the buffer stays at the
            // decode rate, so a later Warm flush sends it without a
            // whole-buffer resample on the tick. The streaming resampler
            // keeps filter state across chunks (a per-chunk one-shot would
            // corrupt edges).
            let pcm = match self.resampler.as_mut() {
                Some(resampler) => resampler.push(&chunk),
                None => jisuno_audio::audio::resample_to_16k(&chunk, self.mic_rate),
            };
            self.buffer.extend_from_slice(&pcm);
            if let (true, Some(stream), false) = (self.stream_begun, self.stream, pcm.is_empty()) {
                let _ = self.to_worker.send(ToWorker::Push { stream, pcm });
            }
        }
    }

    /// Ask the worker for live partial text while listening: every
    /// 100 ms for a streaming model, 400 ms otherwise
    /// ([`super::model::partial_poll_ms`]). One request at a time; a slow
    /// decode self-throttles.
    fn poll_partials(&mut self) {
        if !self.settings.partials || self.pending.is_some() {
            return;
        }
        if !self.mic_open || !self.stream_begun || self.partial_in_flight {
            return;
        }
        let Some(stream) = self.stream else {
            return;
        };
        let every = super::model::partial_poll_ms(self.active_model());
        if self.last_partial_poll.elapsed() < Duration::from_millis(every) {
            return;
        }
        if self.to_worker.send(ToWorker::PartialReq { stream }).is_ok() {
            self.partial_in_flight = true;
            self.last_partial_poll = Instant::now();
        }
    }

    /// Start, stop or cancel cue (`settings.json` `sounds`). Non-blocking:
    /// playback runs on its own thread.
    fn play_tone(&self, tone: Tone) {
        if self.settings.sounds {
            self.log(&format!("tone: {}", tone.log_name()));
            tones::play(tone);
        }
    }

    /// Resolve the Bluetooth / missing-device notes for this utterance.
    /// The device opened is the named one when connected, else the system input.
    fn resolve_audio_notes(&mut self) {
        self.bluetooth_device = None;
        self.missing_device_note = None;
        let wanted = self.settings.input_device.clone();
        let names = input_devices();
        let named = match choose_input(&wanted, &names) {
            InputChoice::Named(name) => Some(name.to_string()),
            InputChoice::System => None,
            InputChoice::Missing => {
                self.missing_device_note = Some(wanted);
                None
            }
        };
        let device = named.or_else(default_input_name);
        if let Some(name) = device.filter(|name| is_bluetooth_name(name)) {
            self.bluetooth_device = Some(name);
        }
    }

    /// The Bluetooth note shows on the first dictation on each Bluetooth
    /// input in a session. True when this hold should carry it.
    fn take_bluetooth_note(&mut self) -> bool {
        let Some(device) = self.bluetooth_device.clone() else {
            return false;
        };
        if self.announced_bluetooth.contains(&device) {
            return false;
        }
        self.announced_bluetooth.push(device);
        self.log("bluetooth mic note (once per device per session)");
        true
    }

    // --- Effects ---

    pub(crate) fn exec_effects(&mut self, cx: &mut App, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::OpenMic => self.open_mic(cx),
                Effect::CloseMic { discard } => self.close_mic(discard),
                Effect::StartModelLoad => self.start_load(cx, "hold"),
                Effect::CancelModelLoad => self.cancel_load(),
                Effect::ShowHud => self.show_listening(cx),
                Effect::HideHud => self.hide_hud(cx),
                Effect::Transcribe { id } => self.begin_transcribe(cx, id),
                Effect::Countdown { secs_left } => {
                    if let Some(listening) = &mut self.listening {
                        listening.countdown_ms = Some(secs_left * 1000);
                    }
                }
            }
        }
    }

    fn show_listening(&mut self, cx: &mut App) {
        // The open panel has the keyboard: the words would go into it.
        self.close_panel(cx, "dictation");
        self.play_tone(Tone::Start);
        let bluetooth_note = self.take_bluetooth_note();
        self.level_history.clear();
        self.listening = Some(ListeningUi {
            level: 0.5,
            loading_since: (self.model_state != ModelState::Warm).then(Instant::now),
            countdown_ms: None,
            partial: None,
            bluetooth_note,
            confidence: None,
            word_confidence: Vec::new(),
        });
        self.log("listening");
        self.open_listening_hud(cx);
    }

    // --- Key-up ---

    /// Resolve one utterance: finish the helper stream (warm) or one-shot
    /// the buffered clip behind the in-flight load (cold, or wav-debug).
    fn begin_transcribe(&mut self, cx: &mut App, id: u64) {
        self.play_tone(Tone::Stop);
        self.last_active = Instant::now();
        if !self.heard_speech && self.debug_wav.is_none() {
            self.cancel_stream();
            self.input(cx, Input::Finished { id }, "finished (silence)");
            return;
        }
        if self.model_state == ModelState::Failed {
            self.input(cx, Input::Finished { id }, "finished (load failed)");
            self.show_ephemeral(cx, self.load_problem(), "model load failed");
            return;
        }
        self.pending = Some(PendingTranscribe {
            id,
            key_up: Instant::now(),
            target: self.target.clone(),
        });
        // Warm and streamed: the child already holds the audio, so finish
        // only decodes the tail. Otherwise the worker gets the whole clip and
        // decodes it behind the in-flight load.
        self.flush_stream_tail();
        let (stream, fallback) = if self.stream_begun {
            (self.stream.unwrap_or(0), None)
        } else {
            (self.stream.unwrap_or(0), Some(self.whole_clip()))
        };
        self.show_decoding(cx, self.model_state != ModelState::Warm);
        // The stream ends here either way: the answer arrives as
        // Transcript / PendingFailed / Crashed.
        self.clear_stream();
        let finish = ToWorker::Finish {
            stream,
            reply: id,
            fallback,
        };
        if self.to_worker.send(finish).is_err() {
            // The worker thread is gone: respawn it and decode the whole clip
            // behind the fresh load.
            self.log("model worker gone — respawning, decoding the whole clip");
            let fallback = Some(self.whole_clip());
            self.recover_worker(cx, "worker gone");
            let _ = self.to_worker.send(ToWorker::Finish {
                stream: 0,
                reply: id,
                fallback,
            });
        }
        self.buffer.clear();
    }

    /// Everything recorded since key-down.
    fn whole_clip(&mut self) -> AudioSource {
        match &self.debug_wav {
            Some(path) => AudioSource::Wav { path: path.clone() },
            None => AudioSource::Mic {
                rate: jisuno_audio::audio::TARGET_RATE,
                pcm: std::mem::take(&mut self.buffer),
            },
        }
    }

    pub(crate) fn on_transcript(
        &mut self,
        cx: &mut App,
        id: u64,
        hypothesis: Hypothesis,
        decode_ms: u64,
        child_rss_mb: u64,
    ) {
        let Some(pending) = self.pending.take_if(|pending| pending.id == id) else {
            self.log(&format!("stale transcript {id} — ignored"));
            return;
        };
        let key_up_ms = pending.key_up.elapsed().as_millis() as u64;
        self.child_rss_mb = Some(child_rss_mb);
        self.last_active = Instant::now();
        self.log(&format!(
            "key-up -> text: {key_up_ms} ms (finish {decode_ms} ms, child {child_rss_mb} MB)"
        ));
        let mut item = self.recent_item(&hypothesis);
        // If the transcribe timeout already fired, the machine has moved on:
        // never insert stale text.
        if !self.input(cx, Input::Finished { id }, "finished") {
            item.not_inserted = true;
            self.push_recent(item);
            return;
        }
        if item.text.trim().is_empty() {
            return;
        }
        let words = item.text.split_whitespace().count() as u32;
        let failed = match &pending.target {
            Some(Target::TryBox) => {
                self.show_tried(item.clone());
                None
            }
            Some(Target::App(app)) => {
                self.insert_text(&item.text, app.pid, app.bundle_id.as_deref())
            }
            None => Some(Problem::FocusLost),
        };
        item.not_inserted = failed.is_some();
        self.push_recent(item);
        match failed {
            None => {
                let state = HudState::Inserted {
                    words,
                    latency_ms: self.theme.show_latency.then_some(key_up_ms),
                    confidence: hypothesis
                        .confidence
                        .filter(|_| self.settings.hud_confidence),
                };
                self.show_ephemeral(cx, state, &format!("inserted {words} words"));
            }
            Some(problem) => {
                self.show_ephemeral(cx, HudState::Problem(problem), "insert failed");
            }
        }
    }

    /// The text as it goes in: cleaned up when that is on, with the personal
    /// dictionary applied. The word scores stay while they still line up.
    fn recent_item(&self, hypothesis: &Hypothesis) -> RecentItem {
        let mut text = hypothesis.text.clone();
        if self.settings.dictation_cleanup {
            text = jisuno_logic::text_cleanup::clean(&text);
        }
        if !self.settings.dictionary.is_empty() {
            text = jisuno_logic::dictionary::apply(&text, &self.settings.dictionary);
        }
        let aligned = text.split_whitespace().count() == hypothesis.word_confidence.len();
        RecentItem {
            text,
            word_confidence: if aligned && self.settings.hud_confidence {
                hypothesis.word_confidence.clone()
            } else {
                Vec::new()
            },
            not_inserted: false,
        }
    }

    /// Put `text` into the app `pid`; what went wrong, or `None`.
    fn insert_text(&mut self, text: &str, pid: i32, bundle: Option<&str>) -> Option<Problem> {
        let types = self.settings.insert == Insert::Type
            || bundle.is_some_and(|bundle| {
                self.settings
                    .insert_type_apps
                    .iter()
                    .any(|app| app == bundle)
            });
        let mode = if types {
            InsertMode::Type
        } else {
            InsertMode::Paste
        };
        // Consecutive dictations into one app read as one sentence: a single
        // leading space when the previous insert went to the same pid.
        let spoken = if join_space_needed(self.last_insert, Instant::now(), pid, text) {
            format!(" {text}")
        } else {
            text.to_string()
        };
        // No wait after the paste: the platform restores the clipboard on its
        // own thread.
        match insert::insert_text(&spoken, Some(pid), mode, self.settings.restore_clipboard) {
            Ok(()) => {
                self.last_insert = Some(LastInsert {
                    pid,
                    at: Instant::now(),
                    ends_ws: text.ends_with(char::is_whitespace),
                });
                None
            }
            Err(e) => {
                self.last_insert = None;
                self.log(&format!("insert failed: {e:#}"));
                self.access.check_soon();
                Some(if e.downcast_ref::<FocusLost>().is_some() {
                    Problem::FocusLost
                } else if cfg!(target_os = "macos") {
                    Problem::AccessibilityOff
                } else if permissions::text_tools_present() {
                    Problem::Notice(format!("The text did not go in, it is in Recent · {e}"))
                } else {
                    Problem::TextToolsMissing
                })
            }
        }
    }

    /// Keep the last dictations, in memory only (gone on quit).
    fn push_recent(&mut self, item: RecentItem) {
        self.log(&format!(
            "recent{}: {}",
            if item.not_inserted {
                " (not inserted)"
            } else {
                ""
            },
            text_summary(&item.text)
        ));
        self.recent.push_front(item);
        self.recent.truncate(RECENT_MAX);
        self.share_recent();
    }
}

/// Chunk RMS above which a dictate hold counts as speech (skips the decode
/// when false). Same floor as the decoder's silence gate, so quiet speech
/// the decoder can transcribe is not dropped here first.
const HEARD_SPEECH_RMS: f32 = 0.01;

/// How long a previous insert still counts as the same utterance thread.
const JOIN_WINDOW: Duration = Duration::from_secs(60);

/// True when `text` should get one leading space before it is inserted:
/// the previous insert went to the same `pid` less than 60 s ago, that text
/// did not end in whitespace, and `text` does not start with closing
/// punctuation (`.,;:!?)'"`).
fn join_space_needed(prev: Option<LastInsert>, now: Instant, pid: i32, text: &str) -> bool {
    let Some(prev) = prev else {
        return false;
    };
    if prev.pid != pid || prev.ends_ws {
        return false;
    }
    if now.saturating_duration_since(prev.at) >= JOIN_WINDOW {
        return false;
    }
    match text.chars().next() {
        Some(c) => !matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | '\'' | '"'),
        None => false,
    }
}

pub(crate) fn default_input_name() -> Option<String> {
    cpal::default_host()
        .default_input_device()
        .and_then(|d| d.name().ok())
}

fn is_bluetooth_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("bluetooth") || lower.contains("airpods") || lower.contains("beats")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Insert `ago` before `now`.
    fn prev(now: Instant, pid: i32, ago: Duration, ends_ws: bool) -> Option<LastInsert> {
        Some(LastInsert {
            pid,
            at: now.checked_sub(ago).unwrap_or(now),
            ends_ws,
        })
    }

    #[test]
    fn join_space_for_consecutive_inserts_into_one_app() {
        let now = Instant::now();
        // The reported bug: "...microphone." then "Partial text check".
        assert!(join_space_needed(
            prev(now, 7, Duration::from_secs(3), false),
            now,
            7,
            "Partial text check"
        ));
        // Boundary: 59 s ago joins, 60 s ago does not.
        assert!(join_space_needed(
            prev(now, 7, Duration::from_secs(59), false),
            now,
            7,
            "next"
        ));
        assert!(!join_space_needed(
            prev(now, 7, Duration::from_secs(60), false),
            now,
            7,
            "next"
        ));
    }

    #[test]
    fn no_join_space_when_a_condition_fails() {
        let now = Instant::now();
        let recent = || prev(now, 7, Duration::from_secs(3), false);
        // No previous insert.
        assert!(!join_space_needed(None, now, 7, "next"));
        // Another target.
        assert!(!join_space_needed(recent(), now, 8, "next"));
        // Previous text already ended in whitespace or a newline.
        assert!(!join_space_needed(
            prev(now, 7, Duration::from_secs(3), true),
            now,
            7,
            "next"
        ));
        // New text starts with punctuation.
        for start in [".", ",", ";", ":", "!", "?", ")", "'", "\""] {
            assert!(
                !join_space_needed(recent(), now, 7, &format!("{start}next")),
                "{start} must not get a space"
            );
        }
        // Opening brackets and digits still join.
        assert!(join_space_needed(recent(), now, 7, "(next"));
        assert!(join_space_needed(recent(), now, 7, "2 items"));
        // Empty text never gets a space.
        assert!(!join_space_needed(recent(), now, 7, ""));
    }

    #[test]
    fn bluetooth_inputs_are_known_by_name() {
        for name in ["AirPods Pro", "Beats Fit", "Headset (Bluetooth)"] {
            assert!(is_bluetooth_name(name), "{name}");
        }
        assert!(!is_bluetooth_name("Built-in microphone"));
    }
}
