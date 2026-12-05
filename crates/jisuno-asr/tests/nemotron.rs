//! Nemotron Speech Streaming end-to-end tests. Ignored by default: they need
//! the int8 model installed (`jisuno models import`, with `JISUNO_MODELS_DIR`
//! when it is not in the default data directory) and the fixture audio.
//!
//! Environment:
//! * `JISUNO_FIXTURES`: directory of 16 kHz mono `*.wav` clips (default
//!   `/tmp/fixtures`).
//! * `JISUNO_NEMOTRON_VALIDATION`: the `validation.json` written by
//!   `scripts/nemotron/validate.py --report` (parity test only).
//!
//! Run with:
//! `cargo test --release -p jisuno-asr --test nemotron -- --ignored --nocapture`
//! The timing test prints a table; `JISUNO_PROFILE=1` adds per-chunk encoder
//! and decoder milliseconds to stderr.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jisuno_asr::setup::Model;
use jisuno_asr::transcribe::{load_session, AsrSession, LoadOptions};

const MODEL: Model = Model::NemotronStreamingEnInt8;
const LATENCIES_MS: [u32; 4] = [80, 160, 560, 1120];
/// One push of the streaming path: 100 ms of audio.
const PUSH_SAMPLES: usize = 1600;

/// Skip (return `None`) when the model or the fixtures are not available.
fn fixtures() -> Option<Vec<(String, Vec<f32>)>> {
    if !MODEL.is_ready() {
        eprintln!("skipping: {} is not installed", MODEL.id());
        return None;
    }
    let dir = std::env::var("JISUNO_FIXTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/fixtures"));
    let mut wavs: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "wav"))
        .collect();
    wavs.sort();
    if wavs.is_empty() {
        eprintln!("skipping: no wav fixtures in {}", dir.display());
        return None;
    }
    wavs.into_iter()
        .map(|wav| {
            let name = wav
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let pcm = jisuno_audio::audio::load_wav_16k_mono(&wav).ok()?;
            Some((name, pcm))
        })
        .collect()
}

fn session(latency_ms: u32) -> Box<dyn AsrSession> {
    let opts = LoadOptions {
        latency_ms: Some(latency_ms),
        ..Default::default()
    };
    load_session(MODEL, &opts).expect("load nemotron session")
}

/// `(latency_ms, file) -> onnx_text` for the int8 rows of validation.json.
fn validation_texts(path: &Path) -> Vec<(u32, String, String)> {
    let text = std::fs::read_to_string(path).expect("read validation.json");
    let rows: serde_json::Value = serde_json::from_str(&text).expect("parse validation.json");
    rows.as_array()
        .expect("validation.json is an array")
        .iter()
        .filter(|r| r["precision"] == "int8")
        .map(|r| {
            (
                r["ms"].as_u64().expect("ms") as u32,
                r["file"].as_str().expect("file").to_string(),
                r["onnx_text"].as_str().expect("onnx_text").to_string(),
            )
        })
        .collect()
}

/// Words for the parity comparison: split on whitespace, trim surrounding
/// punctuation, lowercase.
fn parity_words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Word-level edit distance (insertions, deletions, substitutions).
fn word_distance(a: &[String], b: &[String]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, y) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(x != y))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Full-clip transcripts match the ONNX texts recorded by validate.py, at
/// every latency setting, up to ONNX Runtime numerics.
///
/// The bundled ORT (1.22, the Rust `ort` crate) and the Python ORT that
/// wrote validation.json (1.32) differ in float reductions, so a few greedy
/// decisions flip. Checked with Python ORT 1.22, the Rust output matches
/// exactly, so the difference is the runtime and not the port.
///
/// The accepted differences per fixture are:
///
/// * exact match;
/// * the same words after dropping letter case and punctuation. The tail
///   (no 2 s of silence, see `finish`) moves the final period in about 17 of
///   the 24 rows, which is the same decode with different punctuation;
/// * at most one word added, removed or changed.
///
/// Every difference is printed. Anything else fails.
#[test]
#[ignore]
fn nemotron_int8_matches_validation_json() {
    let Some(clips) = fixtures() else { return };
    let Some(path) = std::env::var_os("JISUNO_NEMOTRON_VALIDATION") else {
        eprintln!("skipping: JISUNO_NEMOTRON_VALIDATION is not set");
        return;
    };
    let want = validation_texts(Path::new(&path));
    let mut failures = Vec::new();
    for ms in LATENCIES_MS {
        let mut s = session(ms);
        for (name, pcm) in &clips {
            let Some((_, _, expected)) =
                want.iter().find(|(m, f, _)| *m == ms && f == name).cloned()
            else {
                continue;
            };
            let got = s
                .transcribe(pcm, &mut |_: &str| {})
                .expect("transcribe")
                .text;
            let (want_w, got_w) = (parity_words(&expected), parity_words(&got));
            let dist = word_distance(&want_w, &got_w);
            let kind = if got == expected {
                "exact"
            } else if want_w == got_w {
                "case/punct"
            } else if dist <= 1 {
                "1 word"
            } else {
                "FAIL"
            };
            eprintln!("{ms:>5} ms {name:<14} {kind}");
            if kind != "exact" {
                eprintln!("  validation: {expected:?}\n  rust:       {got:?}");
            }
            if kind == "FAIL" {
                failures.push(format!(
                    "{ms} ms {name} ({dist} word edits):\n  want {expected:?}\n  got  {got:?}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "mismatches:\n{}", failures.join("\n"));
}

/// Pushing 100 ms pieces (paced at real time) and then `finish` gives the same
/// text as `transcribe`, and the partial text is non-empty before `finish` on
/// the longer clips.
#[test]
#[ignore]
fn nemotron_stream_matches_transcribe() {
    let Some(clips) = fixtures() else { return };
    let mut s = session(560);
    for (name, pcm) in &clips {
        let full = s
            .transcribe(pcm, &mut |_: &str| {})
            .expect("transcribe")
            .text;
        s.begin();
        let mut saw_partial = false;
        for piece in pcm.chunks(PUSH_SAMPLES) {
            // Real-time pacing so the decode thread can emit partials.
            std::thread::sleep(Duration::from_millis(100));
            s.push(piece).expect("push");
            saw_partial |= s.partial().is_some();
        }
        let streamed = s.finish().expect("finish").text;
        assert_eq!(streamed, full, "{name}");
        if pcm.len() > 3 * 16_000 {
            assert!(saw_partial, "{name}: no partial before finish");
        }
    }
}

/// Timing per latency on the first fixture:
/// * first partial: audio seconds at which `partial()` first returns text,
///   with pushes paced at real time;
/// * finish: wall time of `finish()` after free-running pushes (the
///   key-up-to-final metric).
#[test]
#[ignore]
fn nemotron_latency_timing() {
    let Some(clips) = fixtures() else { return };
    let (name, pcm) = &clips[0];
    eprintln!("clip {name}: {:.2} s", pcm.len() as f64 / 16_000.0);
    eprintln!("latency_ms  first_partial_s  push_total_ms  finish_ms  final_chars");
    for ms in LATENCIES_MS {
        let mut s = session(ms);

        // Real-time pacing: the audio clock equals the wall clock.
        s.begin();
        let mut first_partial = None;
        let mut pushed = 0usize;
        for piece in pcm.chunks(PUSH_SAMPLES) {
            std::thread::sleep(Duration::from_millis(100));
            s.push(piece).expect("push");
            pushed += piece.len();
            if first_partial.is_none() && s.partial().is_some() {
                first_partial = Some(pushed as f64 / 16_000.0);
            }
        }
        let _ = s.finish().expect("finish");

        // Free-running pushes, then finish.
        s.begin();
        let t0 = Instant::now();
        for piece in pcm.chunks(PUSH_SAMPLES) {
            s.push(piece).expect("push");
        }
        let push_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = Instant::now();
        let hyp = s.finish().expect("finish");
        let finish_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let first = first_partial.map_or("none".to_string(), |v| format!("{v:.2}"));
        eprintln!(
            "{ms:>10}  {first:>16}  {push_ms:>13.1}  {finish_ms:>9.1}  {:>11}",
            hyp.text.len()
        );
    }
}
