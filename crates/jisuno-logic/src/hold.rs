//! Hold-key / utterance state machine.
//!
//! Pure and platform-independent: the macOS event tap (or, on Linux, the
//! control socket) feeds key events and timestamps in via
//! [`HoldMachine::handle`], calls [`HoldMachine::tick`] periodically for
//! timeouts, and executes the returned [`Effect`]s.
//!
//! Time is passed in as `u64` milliseconds; there are no clocks here, so the
//! machine is fully deterministic. The rules are in
//! `docs/design/keybindings.md` §4: hold the key alone, 150 ms minimum, a time
//! limit with a countdown, and Esc to cancel.

/// Input event fed by the event tap / host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// The hold key went down.
    HoldDown,
    /// The hold key went up.
    HoldUp,
    /// Any other key (or chord involving one) went down while a hold is active.
    /// A hold counts only if no other key is pressed during it.
    OtherKeyDown,
    /// Esc while listening.
    Cancel,
    /// The host is done with this utterance: the text is ready, there was
    /// nothing to transcribe, or transcription failed. Ignored unless the
    /// machine is transcribing with this `id`.
    Finished { id: u64 },
    /// The host started a model load on its own (the warm key, the menu).
    /// Recorded as an unowned load: later taps never cancel it.
    LoadStarted,
    /// A model load failed. Drops back to unloaded; a live session keeps
    /// recording and the host reports the failure at Transcribe time.
    LoadFailed,
    /// The model finished loading and is warm.
    ModelWarm,
    /// The event tap was re-enabled or Secure Input state changed. A live hold
    /// is discarded. An utterance already handed to the host is left alone.
    Resync,
}

/// Effect for the host to execute, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    OpenMic,
    CloseMic {
        discard: bool,
    },
    StartModelLoad,
    CancelModelLoad,
    /// The hold passed the minimum: show the listening HUD.
    ShowHud,
    HideHud,
    /// Hand audio to the host for transcription. `id` pairs this handoff
    /// with the host's reply; replies are [`Input`]s carrying the same `id`.
    Transcribe {
        id: u64,
    },
    Countdown {
        secs_left: u64,
    },
}

/// Tunable thresholds. Defaults are the signed design values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Release before this is a tap: discard, no HUD, nothing transcribed.
    pub min_hold_ms: u64,
    /// Dictation cap; at the cap Jisuno stops and transcribes.
    pub dictation_limit_s: u64,
    /// Countdown effects start this far before the cap, one per whole second.
    pub countdown_lead_s: u64,
    /// Safety net base: if the host never answers a `Transcribe` (crash, lost
    /// reply), `tick` recovers to Idle after this plus the clip duration, so a
    /// lost reply cannot wedge the machine.
    pub transcribe_timeout_ms: u64,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            min_hold_ms: 150,
            dictation_limit_s: 120,
            countdown_lead_s: 15,
            transcribe_timeout_ms: 10_000,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    /// Key down, under the minimum hold. Mic open, no HUD yet.
    Pending {
        since: u64,
    },
    /// Hold passed the minimum. HUD visible.
    Listening {
        since: u64,
    },
    /// Audio handed to the host for transcription, awaiting its reply.
    /// `since` is when the handoff happened; `clip_ms` is the captured audio
    /// length (mic open to close). The transcribe timeout runs from the
    /// handoff for `transcribe_timeout_ms + clip_ms`; `id` pairs the handoff
    /// with the host's reply so a stale reply cannot disturb a later
    /// utterance.
    Transcribing {
        since: u64,
        id: u64,
        clip_ms: u64,
    },
}

/// Model load tracking. `Loading` carries the press that started it, if any:
/// only that press may cancel it. A host-started load (warm key) has no owner
/// and is never cancelled by a tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadState {
    Unloaded,
    Loading { owner: Option<u64> },
    Warm,
}

/// Pure hold-key state machine. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HoldMachine {
    timing: Timing,
    state: State,
    load: LoadState,
    /// Next utterance id handed out by `Transcribe`.
    next_utterance_id: u64,
    /// Next press id handed out to a mic session.
    next_press_id: u64,
    /// The press currently holding the mic, if any.
    active_press: Option<u64>,
    /// Last `secs_left` emitted for the current session, to emit each whole
    /// second exactly once.
    last_countdown: Option<u64>,
}

impl HoldMachine {
    pub fn new(timing: Timing) -> Self {
        Self {
            timing,
            state: State::Idle,
            load: LoadState::Unloaded,
            next_utterance_id: 0,
            next_press_id: 0,
            active_press: None,
            last_countdown: None,
        }
    }

    /// Explicit setter for the warm state, alongside the [`Input::ModelWarm`]
    /// event (e.g. the host pre-warmed the model under us).
    pub fn set_model_warm(&mut self, warm: bool) {
        self.load = if warm {
            LoadState::Warm
        } else {
            LoadState::Unloaded
        };
    }

    pub fn is_model_warm(&self) -> bool {
        self.load == LoadState::Warm
    }

    /// Whether a hold or utterance is in progress (any state but idle). The
    /// host logs other keys only then.
    pub fn in_session(&self) -> bool {
        self.state != State::Idle
    }

    /// Whether the tap must capture Esc right now (`keybindings.md` §5): only
    /// while listening. Everywhere else Esc reaches the app untouched.
    pub fn captures_escape(&self) -> bool {
        matches!(self.state, State::Listening { .. })
    }

    pub fn handle(&mut self, ev: Input, now_ms: u64) -> Vec<Effect> {
        match ev {
            Input::HoldDown => self.on_hold_down(now_ms),
            Input::HoldUp => self.on_hold_up(now_ms),
            Input::OtherKeyDown | Input::Resync => self.abandon_hold(),
            Input::Cancel => match self.state {
                State::Listening { .. } => self.abandon_hold(),
                // Elsewhere (including Pending) Esc is not captured: ignore.
                _ => Vec::new(),
            },
            Input::Finished { id } => self.on_finished(id),
            Input::LoadStarted => {
                if self.load == LoadState::Unloaded {
                    self.load = LoadState::Loading { owner: None };
                }
                Vec::new()
            }
            Input::LoadFailed => {
                self.load = LoadState::Unloaded;
                Vec::new()
            }
            Input::ModelWarm => {
                self.set_model_warm(true);
                Vec::new()
            }
        }
    }

    /// Periodic timeout driver: minimum-hold promotion, countdown, cap, and
    /// transcribe recovery. Idempotent; call as often as convenient.
    pub fn tick(&mut self, now_ms: u64) -> Vec<Effect> {
        match self.state {
            State::Pending { since } => {
                if elapsed(now_ms, since) >= self.timing.min_hold_ms {
                    self.state = State::Listening { since };
                    let mut fx = vec![Effect::ShowHud];
                    fx.extend(self.check_cap(now_ms, since));
                    fx
                } else {
                    Vec::new()
                }
            }
            State::Listening { since } => self.check_cap(now_ms, since),
            State::Transcribing { since, clip_ms, .. } => {
                let budget = self.timing.transcribe_timeout_ms.saturating_add(clip_ms);
                if elapsed(now_ms, since) >= budget {
                    self.state = State::Idle;
                    vec![Effect::HideHud]
                } else {
                    Vec::new()
                }
            }
            State::Idle => Vec::new(),
        }
    }

    /// Cancel the in-flight load iff the active press started it.
    fn cancel_owned_load(&mut self) -> Option<Effect> {
        match (self.load, self.active_press) {
            (LoadState::Loading { owner: Some(owner) }, Some(press)) if owner == press => {
                self.load = LoadState::Unloaded;
                Some(Effect::CancelModelLoad)
            }
            _ => None,
        }
    }

    /// Stop recording and hand the clip over: move to [`State::Transcribing`]
    /// with the next utterance id. A still-running load is left for the
    /// transcription.
    fn finish_hold(&mut self, now_ms: u64, clip_ms: u64) -> [Effect; 2] {
        let id = self.next_utterance_id;
        self.next_utterance_id = self.next_utterance_id.saturating_add(1);
        self.state = State::Transcribing {
            since: now_ms,
            id,
            clip_ms,
        };
        self.active_press = None;
        [
            Effect::CloseMic { discard: false },
            Effect::Transcribe { id },
        ]
    }

    fn idle(&mut self) {
        self.state = State::Idle;
        self.active_press = None;
        self.last_countdown = None;
    }

    /// Open the mic for a new press. Starts a model load only from
    /// [`LoadState::Unloaded`]; a host-started (warm key) or already-running
    /// load is left alone and can never be cancelled by this press.
    fn on_hold_down(&mut self, now_ms: u64) -> Vec<Effect> {
        if self.state != State::Idle {
            return Vec::new();
        }
        self.state = State::Pending { since: now_ms };
        let press = self.next_press_id;
        self.next_press_id = self.next_press_id.saturating_add(1);
        self.active_press = Some(press);
        self.last_countdown = None;
        let mut fx = vec![Effect::OpenMic];
        if self.load == LoadState::Unloaded {
            self.load = LoadState::Loading { owner: Some(press) };
            fx.push(Effect::StartModelLoad);
        }
        fx
    }

    fn on_hold_up(&mut self, now_ms: u64) -> Vec<Effect> {
        let (pending, since) = match self.state {
            State::Pending { since } => (true, since),
            State::Listening { since } => (false, since),
            _ => return Vec::new(),
        };
        let held_ms = elapsed(now_ms, since);
        let mut fx = Vec::new();
        if held_ms < self.timing.min_hold_ms {
            // Tap: discard silently; a load this press started is cancelled.
            // A load that already finished (Warm) or that the host started
            // (warm key, unowned) is left alone. Ownership is checked before
            // going idle, which clears the active press.
            fx.push(Effect::CloseMic { discard: true });
            fx.extend(self.cancel_owned_load());
            self.idle();
        } else {
            // Release at or past the minimum: stop and transcribe. If no tick
            // promoted Pending to Listening yet, show the HUD first so it
            // appears for every real utterance.
            if pending {
                fx.push(Effect::ShowHud);
            }
            fx.extend(self.finish_hold(now_ms, held_ms));
        }
        fx
    }

    /// Discard a live hold: another key made it a chord (which reaches the app
    /// untouched), Esc cancelled it, or the tap resynced. An utterance already
    /// handed to the host keeps its reply path.
    fn abandon_hold(&mut self) -> Vec<Effect> {
        match self.state {
            State::Pending { .. } | State::Listening { .. } => {
                let mut fx = vec![Effect::CloseMic { discard: true }, Effect::HideHud];
                fx.extend(self.cancel_owned_load());
                self.idle();
                fx
            }
            State::Transcribing { .. } | State::Idle => Vec::new(),
        }
    }

    fn on_finished(&mut self, id: u64) -> Vec<Effect> {
        match self.state {
            State::Transcribing { id: current, .. } if id == current => {
                self.idle();
                vec![Effect::HideHud]
            }
            _ => Vec::new(),
        }
    }

    /// Countdown seconds, then the cap stop, for a hold that began at `since`.
    fn check_cap(&mut self, now_ms: u64, since: u64) -> Vec<Effect> {
        let active_ms = elapsed(now_ms, since);
        let limit_ms = self.timing.dictation_limit_s.saturating_mul(1000);
        // With a short cap the countdown window shrinks with the limit, so no
        // value above the true remaining seconds is ever emitted.
        let window = self
            .timing
            .countdown_lead_s
            .min(self.timing.dictation_limit_s);
        let window_ms = window.saturating_mul(1000);
        let remaining = limit_ms.saturating_sub(active_ms);
        if remaining == 0 {
            return self.finish_hold(now_ms, active_ms).to_vec();
        }
        if remaining > window_ms {
            return Vec::new();
        }
        // Whole seconds left, rounded down: the HUD never shows more than the
        // true remaining whole seconds.
        let secs = remaining / 1000;
        let prev = self.last_countdown.unwrap_or(window + 1);
        // Emit every whole second crossed since the last tick, newest last, so
        // coarse ticks still produce each second exactly once.
        let fx = (secs..prev)
            .rev()
            .filter(|s| (1..=window).contains(s))
            .map(|secs_left| Effect::Countdown { secs_left })
            .collect();
        if secs < prev {
            self.last_countdown = Some(secs);
        }
        fx
    }
}

impl Default for HoldMachine {
    fn default() -> Self {
        Self::new(Timing::default())
    }
}

fn elapsed(now_ms: u64, since: u64) -> u64 {
    now_ms.saturating_sub(since)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warm() -> HoldMachine {
        let mut m = HoldMachine::default();
        m.set_model_warm(true);
        m
    }

    #[test]
    fn key_down_opens_mic_and_starts_cold_load() {
        // Rule 1: mic opens immediately; load starts iff the model is cold.
        let mut cold = HoldMachine::default();
        assert_eq!(
            cold.handle(Input::HoldDown, 0),
            vec![Effect::OpenMic, Effect::StartModelLoad]
        );

        let mut m = warm();
        assert_eq!(m.handle(Input::HoldDown, 0), vec![Effect::OpenMic]);
    }

    #[test]
    fn tap_at_149_discards_but_hold_at_150_transcribes() {
        // Rule 2 vs rule 6: the boundary is exact. The 150 ms release never
        // saw a promotion tick, so the HUD is shown first (every real
        // utterance shows it).
        let mut m = warm();
        m.handle(Input::HoldDown, 1000);
        assert_eq!(
            m.handle(Input::HoldUp, 1000 + 149),
            vec![Effect::CloseMic { discard: true }]
        );

        let mut m = warm();
        m.handle(Input::HoldDown, 1000);
        assert_eq!(
            m.handle(Input::HoldUp, 1000 + 150),
            vec![
                Effect::ShowHud,
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
    }

    #[test]
    fn release_without_promotion_tick_still_shows_hud() {
        // A fast release past the minimum but before any tick promoted
        // Pending -> Listening still shows the HUD, so it appears for every
        // real utterance.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        assert_eq!(
            m.handle(Input::HoldUp, 200),
            vec![
                Effect::ShowHud,
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );

        // After a promotion tick the HUD is already up: no duplicate.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        assert_eq!(m.tick(200), vec![Effect::ShowHud]);
        assert_eq!(
            m.handle(Input::HoldUp, 300),
            vec![
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
    }

    #[test]
    fn hud_appears_only_past_the_minimum() {
        // Rule 3: no HUD under 150 ms; ShowHud on the tick that passes it.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        assert!(m.tick(149).is_empty());
        assert_eq!(m.tick(150), vec![Effect::ShowHud]);
        // And only once: the next tick is quiet.
        assert!(m.tick(200).is_empty());
    }

    #[test]
    fn in_session_only_during_a_hold() {
        // The host logs other keys only while a session is live.
        let mut m = warm();
        assert!(!m.in_session());
        m.handle(Input::HoldDown, 0);
        assert!(m.in_session());
        m.handle(Input::OtherKeyDown, 50);
        assert!(!m.in_session());
    }

    #[test]
    fn cold_tap_cancels_load_but_cold_hold_does_not() {
        // Rule 1+2: tap cancels a load this press started.
        let mut m = HoldMachine::default();
        assert_eq!(
            m.handle(Input::HoldDown, 0),
            vec![Effect::OpenMic, Effect::StartModelLoad]
        );
        assert_eq!(
            m.handle(Input::HoldUp, 100),
            vec![Effect::CloseMic { discard: true }, Effect::CancelModelLoad,]
        );

        // A hold release leaves a still-running load alone.
        let mut m = HoldMachine::default();
        m.handle(Input::HoldDown, 0);
        assert_eq!(
            m.handle(Input::HoldUp, 500),
            vec![
                Effect::ShowHud,
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
        // And a load that already finished is never "cancelled" by a tap.
        let mut m = HoldMachine::default();
        m.handle(Input::HoldDown, 0);
        m.handle(Input::ModelWarm, 50);
        assert_eq!(
            m.handle(Input::HoldUp, 100),
            vec![Effect::CloseMic { discard: true }]
        );
    }

    #[test]
    fn warm_key_load_survives_tap() {
        // A load the host started (warm key ⌃⌥W) is unowned: a hold starts no
        // second load and a tap cancels nothing.
        let mut m = HoldMachine::default();
        assert!(m.handle(Input::LoadStarted, 0).is_empty());
        assert_eq!(m.handle(Input::HoldDown, 5), vec![Effect::OpenMic]);
        assert_eq!(
            m.handle(Input::HoldUp, 50),
            vec![Effect::CloseMic { discard: true }]
        );
        // Still loading, not unloaded: the next hold starts no load either.
        assert_eq!(m.handle(Input::HoldDown, 100), vec![Effect::OpenMic]);
        // The load finishing warms the machine as usual.
        m.handle(Input::ModelWarm, 150);
        assert!(m.is_model_warm());
    }

    #[test]
    fn load_failed_unloads_but_keeps_listening() {
        // The session keeps recording; the host reports the failure when the
        // Transcribe runs.
        let mut m = HoldMachine::default();
        m.handle(Input::HoldDown, 0);
        assert_eq!(m.tick(200), vec![Effect::ShowHud]);
        assert!(m.handle(Input::LoadFailed, 250).is_empty());
        assert!(!m.is_model_warm());
        assert_eq!(
            m.handle(Input::HoldUp, 300),
            vec![
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );

        // After a failure there is no owned load left for a tap to cancel.
        let mut m = HoldMachine::default();
        m.handle(Input::HoldDown, 0);
        m.handle(Input::LoadFailed, 50);
        assert_eq!(
            m.handle(Input::HoldUp, 100),
            vec![Effect::CloseMic { discard: true }]
        );
    }

    #[test]
    fn cap_stops_and_transcribes_with_countdown_15_to_1() {
        // Rule 8: 120 s cap, countdown from limit-15 s each whole second.
        let mut m = HoldMachine::new(Timing {
            dictation_limit_s: 120,
            ..Timing::default()
        });
        m.set_model_warm(true);
        m.handle(Input::HoldDown, 0);
        let mut fx = Vec::new();
        for s in 0..15 {
            fx.extend(m.tick((105 + s) * 1000));
        }
        let expected: Vec<Effect> = (1..=15)
            .rev()
            .map(|s| Effect::Countdown { secs_left: s })
            .collect();
        assert_eq!(fx[0], Effect::ShowHud);
        assert_eq!(&fx[1..], &expected[..]);
        // At exactly the cap: stop and transcribe as if released.
        assert_eq!(
            m.tick(120 * 1000),
            vec![
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
    }

    #[test]
    fn countdown_with_short_cap_never_exceeds_remaining() {
        // Window is min(lead, limit): with a 10 s cap no value above 10 is
        // ever emitted, and every whole second 10..1 appears exactly once.
        let mut m = HoldMachine::new(Timing {
            dictation_limit_s: 10,
            ..Timing::default()
        });
        m.set_model_warm(true);
        m.handle(Input::HoldDown, 0);
        let mut seen = Vec::new();
        let mut saw_hud = false;
        let mut t = 100;
        while t < 10 * 1000 {
            for e in m.tick(t) {
                match e {
                    Effect::ShowHud => saw_hud = true,
                    Effect::Countdown { secs_left } => seen.push(secs_left),
                    other => panic!("unexpected effect before cap: {other:?}"),
                }
            }
            t += 100;
        }
        assert!(saw_hud, "HUD shows for the capped utterance");
        assert!(
            seen.iter().all(|&s| (1..=10).contains(&s)),
            "no countdown above the true remaining seconds: {seen:?}"
        );
        let mut sorted = seen.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted, (1..=10).collect::<Vec<_>>());
        assert_eq!(
            m.tick(10 * 1000),
            vec![
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
    }

    #[test]
    fn cancel_only_meaningful_while_live() {
        // Rule 9: Esc cancels a live hold; elsewhere it is ignored.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        assert_eq!(m.tick(200), vec![Effect::ShowHud]);
        assert_eq!(
            m.handle(Input::Cancel, 250),
            vec![Effect::CloseMic { discard: true }, Effect::HideHud]
        );

        // Idle, pending (< 150 ms), transcribing: ignored.
        let mut m = warm();
        assert!(m.handle(Input::Cancel, 0).is_empty());
        m.handle(Input::HoldDown, 0);
        assert!(m.handle(Input::Cancel, 100).is_empty());
    }

    #[test]
    fn dictate_error_finishes_and_new_hold_works() {
        // Transcription/model error on the dictate path: hide, Idle, live.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        m.tick(200);
        m.handle(Input::HoldUp, 300);
        assert_eq!(
            m.handle(Input::Finished { id: 0 }, 1200),
            vec![Effect::HideHud]
        );
        assert_eq!(m.handle(Input::HoldDown, 1300), vec![Effect::OpenMic]);
    }

    #[test]
    fn transcribe_timeout_recovers_to_idle() {
        // Safety net: a lost host reply cannot wedge the machine. The budget
        // is the base timeout plus the 500 ms clip, counted from the key-up
        // handoff.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        m.handle(Input::HoldUp, 500);
        assert!(m.tick(500 + 10_000 + 500 - 1).is_empty());
        assert_eq!(m.tick(500 + 10_000 + 500), vec![Effect::HideHud]);
        assert!(!m.captures_escape());
        assert_eq!(m.handle(Input::HoldDown, 11_000), vec![Effect::OpenMic]);
    }

    #[test]
    fn transcribe_timeout_includes_long_clip() {
        // A 120 s capped dictation gets 120 s of clip on top of the base
        // timeout before the machine recovers.
        let mut m = HoldMachine::new(Timing {
            dictation_limit_s: 120,
            ..Timing::default()
        });
        m.set_model_warm(true);
        m.handle(Input::HoldDown, 0);
        m.tick(150);
        assert_eq!(
            m.tick(120 * 1000),
            vec![
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
        let handoff = 120 * 1000;
        assert!(m.tick(handoff + 10_000 + 120_000 - 1).is_empty());
        assert_eq!(m.tick(handoff + 10_000 + 120_000), vec![Effect::HideHud]);
        assert_eq!(
            m.handle(Input::HoldDown, handoff + 130_001),
            vec![Effect::OpenMic]
        );
    }

    #[test]
    fn resync_closes_pending_and_listening() {
        // Cold pending hold: mic closes, HUD hides, the owned load cancels,
        // and the next hold starts a fresh load.
        let mut m = HoldMachine::default();
        m.handle(Input::HoldDown, 0);
        assert_eq!(
            m.handle(Input::Resync, 50),
            vec![
                Effect::CloseMic { discard: true },
                Effect::HideHud,
                Effect::CancelModelLoad,
            ]
        );
        assert_eq!(
            m.handle(Input::HoldDown, 100),
            vec![Effect::OpenMic, Effect::StartModelLoad]
        );

        // Listening with a warm model: no load to cancel.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        m.tick(200);
        assert_eq!(
            m.handle(Input::Resync, 250),
            vec![Effect::CloseMic { discard: true }, Effect::HideHud]
        );
        assert_eq!(m.handle(Input::HoldDown, 300), vec![Effect::OpenMic]);
    }

    #[test]
    fn chord_mid_hold_abandons() {
        // Rule 4: Right ⌥+C types a character in the app; Jisuno does nothing.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        assert_eq!(m.tick(200), vec![Effect::ShowHud]);
        assert_eq!(
            m.handle(Input::OtherKeyDown, 250),
            vec![Effect::CloseMic { discard: true }, Effect::HideHud]
        );
        // Abandoned: a late release is ignored, machine is idle.
        assert!(m.handle(Input::HoldUp, 300).is_empty());
    }

    #[test]
    fn second_key_down_does_not_start_again() {
        let mut m = HoldMachine::default();
        assert_eq!(
            m.handle(Input::HoldDown, 0),
            vec![Effect::OpenMic, Effect::StartModelLoad]
        );
        assert!(m.handle(Input::HoldDown, 20).is_empty());
        assert_eq!(
            m.handle(Input::HoldUp, 300),
            vec![
                Effect::ShowHud,
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 0 },
            ]
        );
    }

    #[test]
    fn escape_is_captured_only_while_listening() {
        // Rule 9 (`keybindings.md` §5): Esc is free everywhere else.
        let mut m = warm();
        assert!(!m.captures_escape());
        m.handle(Input::HoldDown, 0);
        assert!(!m.captures_escape(), "pending is not listening");
        m.tick(200);
        assert!(m.captures_escape());
        m.handle(Input::HoldUp, 300);
        assert!(!m.captures_escape(), "transcribing captures nothing");
    }

    #[test]
    fn stale_reply_after_timeout_does_not_disturb_new_utterance() {
        // Timeout recovers to Idle; a new hold transcribes as id 1; the late
        // reply for id 0 is ignored and the new utterance completes normally.
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        m.tick(200);
        m.handle(Input::HoldUp, 300);
        m.tick(300 + 10_000 + 300); // budget spent: Idle.
        assert!(m.handle(Input::Finished { id: 0 }, 10_900).is_empty());

        m.handle(Input::HoldDown, 11_000);
        m.tick(11_200);
        assert_eq!(
            m.handle(Input::HoldUp, 11_300),
            vec![
                Effect::CloseMic { discard: false },
                Effect::Transcribe { id: 1 },
            ]
        );
        assert!(m.handle(Input::Finished { id: 0 }, 11_400).is_empty());
        assert_eq!(
            m.handle(Input::Finished { id: 1 }, 11_500),
            vec![Effect::HideHud]
        );
        assert_eq!(m.handle(Input::HoldDown, 11_600), vec![Effect::OpenMic]);
    }

    #[test]
    fn resync_leaves_a_handed_off_utterance_alone() {
        let mut m = warm();
        m.handle(Input::HoldDown, 0);
        m.tick(200);
        m.handle(Input::HoldUp, 300);
        assert!(m.handle(Input::Resync, 400).is_empty());
        assert_eq!(
            m.handle(Input::Finished { id: 0 }, 500),
            vec![Effect::HideHud]
        );
    }
}
