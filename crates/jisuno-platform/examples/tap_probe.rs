//! Live event-tap probe: prints permission states, then every [`KeyEvent`]
//! with the hold machine's answer.
//!
//! Needs Accessibility for the tap to install; without it `KeyTap::start`
//! fails fast and the probe reports it. Hold Right ⌥, press ⌃⌥W or Esc, watch
//! the decisions.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jisuno_logic::hold::{HoldMachine, Input};
use jisuno_logic::keybindings::{defaults, Key, Keybindings};
use jisuno_platform::keys::{Captured, KeyEvent, KeyTap, RightKey, ShouldCapture, TapConfig};
use jisuno_platform::{frontmost, permissions, secure_input};

fn main() -> anyhow::Result<()> {
    println!("microphone:       {:?}", permissions::microphone());
    println!("accessibility:    {:?}", permissions::accessibility());
    println!(
        "secure input:     {}",
        secure_input::is_secure_input_enabled()
    );
    if let Some(holder) = secure_input::secure_input_holder() {
        println!("secure holder:    {holder:?}");
    }
    if let Some(app) = frontmost::frontmost_app() {
        println!("frontmost:        {app:?}");
    }

    let bindings: Keybindings = defaults();
    let holds: Vec<RightKey> = bindings
        .bindings
        .iter()
        .filter(|b| b.hold)
        .filter_map(|b| match b.key {
            Key::Hold(side) => Some(RightKey::from(side)),
            Key::Chord { .. } => None,
        })
        .collect();
    let chords: Vec<Key> = bindings
        .bindings
        .iter()
        .filter(|b| !b.hold && b.when.is_none())
        .filter_map(|b| match &b.key {
            Key::Chord { .. } => Some(b.key.clone()),
            Key::Hold(_) => None,
        })
        .collect();
    println!("holds: {holds:?}");
    println!(
        "chords: {:?}",
        chords.iter().map(Key::to_file_string).collect::<Vec<_>>()
    );

    let machine = Arc::new(Mutex::new(HoldMachine::default()));
    let machine_w = Arc::clone(&machine);
    let should_capture: ShouldCapture = Arc::new(move |captured: Captured| {
        let machine = machine_w.lock().unwrap_or_else(|e| e.into_inner());
        match captured {
            Captured::Escape => machine.captures_escape(),
            Captured::Chord(_) => true,
        }
    });

    let start = Instant::now();
    let now_ms = || start.elapsed().as_millis() as u64;
    let (tap, rx) = KeyTap::start(TapConfig { holds, chords }, should_capture)?;
    println!("tap running; Ctrl-C to quit");

    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(event) => {
                let mut machine = machine.lock().unwrap_or_else(|e| e.into_inner());
                println!("[{:6}ms] {event:?}", now_ms());
                let input = match &event {
                    KeyEvent::HoldDown(_) => {
                        if let Some(app) = frontmost::frontmost_app() {
                            println!("  frontmost on hold: {app:?}");
                        }
                        Some(Input::HoldDown)
                    }
                    KeyEvent::HoldUp(_) => Some(Input::HoldUp),
                    KeyEvent::OtherKeyDown => Some(Input::OtherKeyDown),
                    KeyEvent::Chord(key) => {
                        if let Some(command) = bindings.lookup(key, None) {
                            println!("  chord for {command:?} (no machine input)");
                        }
                        None
                    }
                    KeyEvent::Escape => Some(Input::Cancel),
                    KeyEvent::TapReenabled => {
                        println!("  tap re-enabled: keys may have been missed");
                        None
                    }
                };
                if let Some(input) = input {
                    for effect in machine.handle(input, now_ms()) {
                        println!("  -> {effect:?}");
                    }
                }
                for effect in machine.tick(now_ms()) {
                    println!("  -> {effect:?} (tick)");
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let mut machine = machine.lock().unwrap_or_else(|e| e.into_inner());
                for effect in machine.tick(now_ms()) {
                    println!("  -> {effect:?} (tick)");
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    tap.shutdown()
}
