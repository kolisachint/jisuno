//! Nemotron Speech Streaming EN 0.6B (cache-aware FastConformer RNNT) via
//! ONNX Runtime.
//!
//! Per utterance, `push` turns audio into streaming log-mel frames
//! ([`mel`]), cuts them into encoder windows ([`chunker`]) and queues each
//! window to the decode thread. The thread runs the cache-aware encoder
//! (its caches carry from chunk to chunk) and the greedy RNNT decoder
//! ([`rnnt`]) with carried predictor state. Everything emitted is final, so
//! `partial()` text only grows, apart from the last word, which may still
//! extend.
//!
//! Only the graph for the chosen latency is loaded. The graphs share one
//! external weights file, which ORT resolves by the name stored in each
//! graph, so its local name must stay `encoder.int8.onnx.data`.
//!
//! ## Model I/O names
//!
//! The names below match the `scripts/nemotron/export.py` output. If another
//! export renames them, inspect the graphs and adjust these consts; the
//! decode logic does not depend on the export.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

use anyhow::{anyhow, bail, ensure, Context};
use ndarray::{ArrayD, ArrayViewD, IxDyn};
use ort::execution_providers::CPUExecutionProvider;
use ort::session::builder::GraphOptimizationLevel;
use ort::session::Session;
use ort::value::{Tensor, TensorRef};
use serde::de::DeserializeOwned;

use super::confidence::{word_confidence, LnSum};
use super::{AsrSession, Hypothesis, LoadOptions, ModelInfo, Streaming};

mod chunker;
mod config;
mod mel;
mod rnnt;

use chunker::{tail_end, ChunkSpec, Geometry, Planner};
use config::{PreprocessorConfig, Setting, StreamingConfig};
use mel::{MelFrontend, MelStream};
use rnnt::{decode_chunk, Encoded, Joint, JointOut, RnntState};

// --- Encoder (encoder_<ms>ms.int8.onnx) I/O ---
const ENC_SIGNAL_IN: &str = "audio_signal";
const ENC_LEN_IN: &str = "length";
const ENC_CACHE_CHANNEL_IN: &str = "cache_last_channel";
const ENC_CACHE_TIME_IN: &str = "cache_last_time";
const ENC_CACHE_LEN_IN: &str = "cache_last_channel_len";
const ENC_OUT: &str = "outputs";
const ENC_OUT_LEN: &str = "encoded_lengths";
const ENC_CACHE_CHANNEL_OUT: &str = "cache_last_channel_next";
const ENC_CACHE_TIME_OUT: &str = "cache_last_time_next";
const ENC_CACHE_LEN_OUT: &str = "cache_last_channel_next_len";

// --- Decoder + joint (decoder_joint.int8.onnx) I/O ---
const DJ_ENC_IN: &str = "encoder_outputs";
const DJ_TARGETS_IN: &str = "targets";
const DJ_TARGET_LEN_IN: &str = "target_length";
const DJ_STATE1_IN: &str = "input_states_1";
const DJ_STATE2_IN: &str = "input_states_2";
const DJ_LOGITS_OUT: &str = "outputs";
const DJ_STATE1_OUT: &str = "output_states_1";
const DJ_STATE2_OUT: &str = "output_states_2";

// --- Local file names (the registry in setup.rs pins these) ---
/// External weights shared by every encoder graph.
pub const ENCODER_DATA_FILE: &str = "encoder.int8.onnx.data";
pub const DECODER_FILE: &str = "decoder_joint.int8.onnx";
pub const VOCAB_FILE: &str = "vocab.txt";
pub const PREPROCESSOR_FILE: &str = "preprocessor.json";
pub const STREAMING_FILE: &str = "streaming.json";

/// Encoder graph for one latency, e.g. `encoder_560ms.int8.onnx`.
pub fn encoder_file(latency_ms: u32) -> String {
    format!("encoder_{latency_ms}ms.int8.onnx")
}

/// Predictor LSTM: 2 layers of 640, batch 1, so `[2, 1, 640]` per tensor.
const LSTM_LAYERS: usize = 2;
const LSTM_HIDDEN: usize = 640;
const LSTM_STATE_SHAPE: [usize; 3] = [LSTM_LAYERS, 1, LSTM_HIDDEN];
const LSTM_STATE_LEN: usize = LSTM_LAYERS * LSTM_HIDDEN;

/// Encoder output channels (`d_model`) the joint expects.
const ENCODER_DIM: usize = 1024;

/// Number of log-mel bins the encoder takes (`audio_signal` channels).
const N_MELS: usize = 128;

/// Silent mel frames counted as valid right context after the last real
/// frame at finish. 0: no word was lost without them (tail experiment,
/// PERF.md). Extra frames fixed only some final punctuation and cost an
/// encoder call per chunk they cross.
const TAIL_RIGHT_FRAMES: usize = 0;

/// Encoder caches carried between chunks of one utterance.
struct EncCache {
    channel: ArrayD<f32>,
    time: ArrayD<f32>,
    len: i64,
}

impl EncCache {
    fn zeros(s: &Setting) -> Self {
        Self {
            channel: ArrayD::zeros(IxDyn(&[
                1,
                s.n_layers,
                s.last_channel_cache_size,
                s.d_model,
            ])),
            time: ArrayD::zeros(IxDyn(&[1, s.n_layers, s.d_model, s.last_time_cache_size])),
            len: 0,
        }
    }
}

/// Sessions, vocabulary and geometry. Owned by the decode thread.
struct Runtime {
    encoder: Session,
    decoder: Session,
    vocab: Vec<String>,
    blank: usize,
    max_symbols: usize,
    setting: Setting,
}

/// Predictor + joint over the ONNX decoder session.
struct DecoderJoint<'a> {
    session: &'a mut Session,
}

impl Joint for DecoderJoint<'_> {
    fn step(
        &mut self,
        frame: &[f32],
        token: i32,
        h: &[f32],
        c: &[f32],
    ) -> anyhow::Result<JointOut> {
        let enc = ArrayViewD::from_shape(IxDyn(&[1, frame.len(), 1]), frame)
            .context("shaping encoder frame")?;
        let h_in = ArrayViewD::from_shape(IxDyn(&LSTM_STATE_SHAPE), h).context("shaping h")?;
        let c_in = ArrayViewD::from_shape(IxDyn(&LSTM_STATE_SHAPE), c).context("shaping c")?;
        let inputs = ort::inputs![
            DJ_ENC_IN => TensorRef::from_array_view(enc)?,
            DJ_TARGETS_IN => Tensor::from_array(([1, 1], vec![token].into_boxed_slice()))?,
            DJ_TARGET_LEN_IN => Tensor::from_array(([1], vec![1i32].into_boxed_slice()))?,
            DJ_STATE1_IN => TensorRef::from_array_view(h_in)?,
            DJ_STATE2_IN => TensorRef::from_array_view(c_in)?,
        ];
        let outputs = self.session.run(inputs)?;
        let logits: Vec<f32> = outputs
            .get(DJ_LOGITS_OUT)
            .ok_or_else(|| missing(DJ_LOGITS_OUT, "decoder_joint"))?
            .try_extract_array::<f32>()?
            .iter()
            .copied()
            .collect();
        let h_out: Vec<f32> = outputs
            .get(DJ_STATE1_OUT)
            .ok_or_else(|| missing(DJ_STATE1_OUT, "decoder_joint"))?
            .try_extract_array::<f32>()?
            .iter()
            .copied()
            .collect();
        let c_out: Vec<f32> = outputs
            .get(DJ_STATE2_OUT)
            .ok_or_else(|| missing(DJ_STATE2_OUT, "decoder_joint"))?
            .try_extract_array::<f32>()?
            .iter()
            .copied()
            .collect();
        Ok(JointOut {
            logits,
            h: h_out,
            c: c_out,
        })
    }
}

/// Run the encoder on one window. Returns the valid output frames as
/// channel-major `[ENCODER_DIM, t_total]`, the frame counts, and the next
/// caches.
fn encode(
    rt: &mut Runtime,
    cache: &EncCache,
    window: &[f32],
    width: usize,
    length: i64,
) -> anyhow::Result<(Vec<f32>, usize, usize, EncCache)> {
    let audio = ArrayViewD::from_shape(IxDyn(&[1, N_MELS, width]), window)
        .context("shaping encoder window")?;
    let inputs = ort::inputs![
        ENC_SIGNAL_IN => TensorRef::from_array_view(audio)?,
        ENC_LEN_IN => Tensor::from_array(([1], vec![length].into_boxed_slice()))?,
        ENC_CACHE_CHANNEL_IN => TensorRef::from_array_view(cache.channel.view())?,
        ENC_CACHE_TIME_IN => TensorRef::from_array_view(cache.time.view())?,
        ENC_CACHE_LEN_IN => Tensor::from_array(([1], vec![cache.len].into_boxed_slice()))?,
    ];
    let outputs = rt.encoder.run(inputs)?;
    let enc: ArrayViewD<f32> = outputs
        .get(ENC_OUT)
        .ok_or_else(|| missing(ENC_OUT, "encoder"))?
        .try_extract_array()?;
    let enc_len: ArrayViewD<i64> = outputs
        .get(ENC_OUT_LEN)
        .ok_or_else(|| missing(ENC_OUT_LEN, "encoder"))?
        .try_extract_array()?;
    let next = EncCache {
        channel: outputs
            .get(ENC_CACHE_CHANNEL_OUT)
            .ok_or_else(|| missing(ENC_CACHE_CHANNEL_OUT, "encoder"))?
            .try_extract_array::<f32>()?
            .to_owned(),
        time: outputs
            .get(ENC_CACHE_TIME_OUT)
            .ok_or_else(|| missing(ENC_CACHE_TIME_OUT, "encoder"))?
            .try_extract_array::<f32>()?
            .to_owned(),
        len: outputs
            .get(ENC_CACHE_LEN_OUT)
            .ok_or_else(|| missing(ENC_CACHE_LEN_OUT, "encoder"))?
            .try_extract_array::<i64>()?
            .iter()
            .copied()
            .next()
            .unwrap_or(0),
    };
    let shape = enc.shape().to_vec();
    ensure!(
        shape.len() == 3 && shape[1] == ENCODER_DIM,
        "encoder output shape {shape:?}, expected [1, {ENCODER_DIM}, T]"
    );
    let t_total = shape[2];
    let t_valid = enc_len
        .iter()
        .copied()
        .next()
        .unwrap_or(0)
        .clamp(0, t_total as i64) as usize;
    let data: Vec<f32> = enc.iter().copied().collect();
    Ok((data, t_total, t_valid, next))
}

/// Run one chunk through the encoder and the decoder, updating the state.
fn run_chunk(
    rt: &mut Runtime,
    cache: &mut EncCache,
    st: &mut RnntState,
    window: &[f32],
    width: usize,
    length: i64,
) -> anyhow::Result<(f64, f64)> {
    let t0 = Instant::now();
    let (data, t_total, t_valid, next) = encode(rt, cache, window, width, length)?;
    *cache = next;
    let t1 = Instant::now();
    let enc = Encoded {
        data: &data,
        dim: ENCODER_DIM,
        t_total,
        t_valid,
    };
    let mut joint = DecoderJoint {
        session: &mut rt.decoder,
    };
    decode_chunk(&mut joint, &rt.vocab, &enc, st, rt.max_symbols)?;
    Ok((
        t1.duration_since(t0).as_secs_f64() * 1000.0,
        t1.elapsed().as_secs_f64() * 1000.0,
    ))
}

/// Requests from the session to the decode thread.
enum Req {
    /// Start a new utterance: reset caches and decoder state.
    Reset {
        gen: u64,
    },
    /// One encoder window, `[n_mels, width]` channel-major.
    Chunk {
        gen: u64,
        window: Vec<f32>,
        width: usize,
        length: i64,
    },
    /// Close the word in progress, then acknowledge with `Finished`.
    Finish {
        gen: u64,
    },
    Stop,
}

/// Replies from the decode thread. Progress is cumulative for `pending` and
/// `ln` and incremental for `words`.
enum Msg {
    Progress {
        gen: u64,
        words: Vec<(String, f32)>,
        pending: Option<(String, f32)>,
        ln: LnSum,
    },
    Finished {
        gen: u64,
    },
    Failed {
        gen: u64,
        error: String,
    },
}

fn progress(gen: u64, st: &mut RnntState) -> Msg {
    Msg::Progress {
        gen,
        words: st.take_words(),
        pending: st.pending(),
        ln: st.ln_sum(),
    }
}

/// Decode loop owning the sessions and the utterance state. Requests of a
/// stale generation are dropped.
fn decode_thread(mut rt: Runtime, req_rx: Receiver<Req>, msg_tx: Sender<Msg>, profile: bool) {
    let mut gen = 0u64;
    let mut cache = EncCache::zeros(&rt.setting);
    let mut st = RnntState::new(rt.blank, LSTM_STATE_LEN);
    let mut chunk_no = 0usize;
    for req in req_rx {
        match req {
            Req::Reset { gen: g } => {
                gen = g;
                cache = EncCache::zeros(&rt.setting);
                st = RnntState::new(rt.blank, LSTM_STATE_LEN);
                chunk_no = 0;
            }
            Req::Chunk {
                gen: g,
                window,
                width,
                length,
            } => {
                if g != gen {
                    continue;
                }
                let msg = match run_chunk(&mut rt, &mut cache, &mut st, &window, width, length) {
                    Ok((enc_ms, dec_ms)) => {
                        if profile {
                            eprintln!(
                                "[nemotron-profile] chunk={chunk_no} width={width} \
                                 encoder_ms={enc_ms:.1} decoder_ms={dec_ms:.1}"
                            );
                        }
                        chunk_no += 1;
                        progress(gen, &mut st)
                    }
                    Err(e) => Msg::Failed {
                        gen,
                        error: format!("{e:#}"),
                    },
                };
                if msg_tx.send(msg).is_err() {
                    break;
                }
            }
            Req::Finish { gen: g } => {
                st.flush();
                if msg_tx.send(progress(g, &mut st)).is_err()
                    || msg_tx.send(Msg::Finished { gen: g }).is_err()
                {
                    break;
                }
            }
            Req::Stop => break,
        }
    }
}

/// Nemotron streaming session. Dropping it stops the decode thread and
/// unloads the sessions.
pub struct NemotronSession {
    info: &'static ModelInfo,
    setting: Setting,
    geo: Geometry,
    mel: MelStream,
    planner: Planner,
    req_tx: Option<Sender<Req>>,
    msg_rx: Receiver<Msg>,
    worker: Option<JoinHandle<()>>,
    /// Utterance generation; replies from other generations are dropped.
    gen: u64,
    /// Completed words of this utterance, with their min probability.
    words: Vec<(String, f32)>,
    /// Word in progress.
    pending: Option<(String, f32)>,
    ln: LnSum,
    /// Whether any audio was pushed since `begin`.
    has_audio: bool,
    /// `finish` ran: no more audio until `begin`.
    finalized: bool,
    /// First decode failure of this utterance, reported by `finish`.
    error: Option<String>,
}

impl NemotronSession {
    /// Load the model from `dir` at `latency_ms` (the model default when
    /// `None`), and start the decode thread.
    pub fn load(
        info: &'static ModelInfo,
        dir: &Path,
        latency_ms: Option<u32>,
    ) -> anyhow::Result<Self> {
        let latency = resolve_latency(info, latency_ms)?;
        let streaming: StreamingConfig = read_json(&dir.join(STREAMING_FILE))?;
        let setting = streaming.setting(latency)?.clone();
        let geo = Geometry::from_setting(&setting)?;
        let prep: PreprocessorConfig = read_json(&dir.join(PREPROCESSOR_FILE))?;
        let front = MelFrontend::new(&prep)?;
        ensure!(
            front.n_mels() == N_MELS,
            "preprocessor n_mels {} != {N_MELS}",
            front.n_mels()
        );
        let vocab = load_vocab(&dir.join(VOCAB_FILE))?;
        let blank = streaming.decoder.blank_id;
        ensure!(
            vocab.len() == blank + 1,
            "vocab has {} entries, blank_id {blank} needs {}",
            vocab.len(),
            blank + 1
        );
        let encoder = build_session(&dir.join(encoder_file(latency)))?;
        let decoder = build_session(&dir.join(DECODER_FILE))?;
        let rt = Runtime {
            encoder,
            decoder,
            vocab,
            blank,
            max_symbols: streaming.decoder.max_symbols_per_step,
            setting: setting.clone(),
        };
        let (req_tx, req_rx) = std::sync::mpsc::channel::<Req>();
        let (msg_tx, msg_rx) = std::sync::mpsc::channel::<Msg>();
        let profile = profiling();
        let worker = std::thread::Builder::new()
            .name("jisuno-nemotron-decode".to_string())
            .spawn(move || decode_thread(rt, req_rx, msg_tx, profile))
            .context("spawning nemotron decode thread")?;
        Ok(Self {
            info,
            setting,
            geo,
            mel: MelStream::new(front),
            planner: Planner::new(geo),
            req_tx: Some(req_tx),
            msg_rx,
            worker: Some(worker),
            gen: 0,
            words: Vec::new(),
            pending: None,
            ln: LnSum::default(),
            has_audio: false,
            finalized: false,
            error: None,
        })
    }

    /// Chunk latency in ms this session runs at.
    pub fn latency_ms(&self) -> u32 {
        self.setting.chunk_ms
    }

    fn send(&self, req: Req) -> anyhow::Result<()> {
        match &self.req_tx {
            Some(tx) => tx
                .send(req)
                .map_err(|_| anyhow!("nemotron decode thread gone")),
            None => Err(anyhow!("nemotron session closed")),
        }
    }

    /// Queue one window of the current stream. `available` is the number of
    /// mel frames the encoder may use (the complete frames while streaming,
    /// the valid frames at the tail).
    fn send_chunk(&self, spec: ChunkSpec, available: usize) -> anyhow::Result<()> {
        let window = chunker::window_channel_major(self.mel.frames(), N_MELS, self.geo, spec);
        self.send(Req::Chunk {
            gen: self.gen,
            window,
            width: spec.width(self.geo),
            length: spec.length(self.geo, available),
        })
    }

    /// Apply the replies that have arrived, passing new words to `on_word`.
    fn drain(&mut self, on_word: &mut dyn FnMut(&str)) {
        while let Ok(msg) = self.msg_rx.try_recv() {
            self.apply(msg, on_word);
        }
    }

    fn apply(&mut self, msg: Msg, on_word: &mut dyn FnMut(&str)) {
        match msg {
            Msg::Progress {
                gen,
                words,
                pending,
                ln,
            } if gen == self.gen => {
                for (word, _) in &words {
                    on_word(word);
                }
                self.words.extend(words);
                self.pending = pending;
                self.ln = ln;
            }
            Msg::Failed { gen, error } if gen == self.gen => {
                self.error.get_or_insert(error);
            }
            // Stale generation, or a `Finished` outside `finish`.
            _ => {}
        }
    }

    fn push_with(&mut self, pcm: &[f32], on_word: &mut dyn FnMut(&str)) -> anyhow::Result<()> {
        ensure!(
            !self.finalized,
            "nemotron push after finish: call begin first"
        );
        if pcm.is_empty() {
            return Ok(());
        }
        self.has_audio = true;
        self.mel.push(pcm);
        let available = self.mel.frame_count();
        while let Some(spec) = self.planner.ready(available) {
            self.send_chunk(spec, available)?;
        }
        self.drain(on_word);
        Ok(())
    }

    fn finish_with(&mut self, on_word: &mut dyn FnMut(&str)) -> anyhow::Result<Hypothesis> {
        if self.finalized || !self.has_audio {
            self.finalized = true;
            return Ok(self.hypothesis());
        }
        self.drain(on_word);
        // Only the chunks that hold the last real frames still run. Their
        // windows end at a chunk boundary, with `right` frames of silent
        // right context counted as valid.
        let n_real = self.mel.real_frames();
        let right = TAIL_RIGHT_FRAMES;
        let valid = n_real + right;
        self.mel.finish(tail_end(self.geo, n_real, right));
        self.finalized = true;
        while let Some(spec) = self.planner.last(valid) {
            self.send_chunk(spec, valid)?;
        }
        self.send(Req::Finish { gen: self.gen })?;
        loop {
            let msg = self
                .msg_rx
                .recv()
                .map_err(|_| anyhow!("nemotron decode thread gone"))?;
            match msg {
                Msg::Finished { gen } if gen == self.gen => break,
                other => self.apply(other, on_word),
            }
        }
        if let Some(error) = self.error.take() {
            bail!("nemotron decode failed: {error}");
        }
        Ok(self.hypothesis())
    }

    /// The utterance so far: completed words plus the word in progress.
    fn hypothesis(&self) -> Hypothesis {
        let mut all: Vec<(String, f32)> = self.words.clone();
        all.extend(self.pending.iter().cloned());
        let text = all
            .iter()
            .map(|(w, _)| w.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Hypothesis {
            text,
            confidence: self.ln.confidence(),
            word_confidence: word_confidence(&all),
        }
    }
}

impl Drop for NemotronSession {
    fn drop(&mut self) {
        if let Some(tx) = self.req_tx.take() {
            let _ = tx.send(Req::Stop);
        }
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl AsrSession for NemotronSession {
    fn info(&self) -> &'static ModelInfo {
        self.info
    }

    fn begin(&mut self) {
        self.gen += 1;
        let _ = self.send(Req::Reset { gen: self.gen });
        self.mel.reset();
        self.planner.reset();
        self.words.clear();
        self.pending = None;
        self.ln = LnSum::default();
        self.has_audio = false;
        self.finalized = false;
        self.error = None;
        while self.msg_rx.try_recv().is_ok() {}
    }

    fn push(&mut self, pcm_16k: &[f32]) -> anyhow::Result<()> {
        self.push_with(pcm_16k, &mut |_: &str| {})
    }

    fn partial(&mut self) -> Option<Hypothesis> {
        self.drain(&mut |_: &str| {});
        let hyp = self.hypothesis();
        (!hyp.text.is_empty()).then_some(hyp)
    }

    fn finish(&mut self) -> anyhow::Result<Hypothesis> {
        self.finish_with(&mut |_: &str| {})
    }

    /// Full-clip decode. Unlike the Parakeet backend this resets the
    /// utterance state (the encoder caches live in the decode thread), so
    /// call it between utterances.
    fn transcribe(
        &mut self,
        pcm: &[f32],
        on_segment: &mut dyn FnMut(&str),
    ) -> anyhow::Result<Hypothesis> {
        self.begin();
        self.push_with(pcm, &mut *on_segment)?;
        self.finish_with(&mut *on_segment)
    }
}

/// The latency to run at: the requested one (checked against the model's
/// list), or the model default.
fn resolve_latency(info: &ModelInfo, latency_ms: Option<u32>) -> anyhow::Result<u32> {
    match info.streaming {
        Streaming::CacheAware {
            latencies_ms,
            default_ms,
        } => {
            let ms = latency_ms.unwrap_or(default_ms);
            ensure!(
                latencies_ms.contains(&ms),
                "{} has no {ms} ms latency (valid: {latencies_ms:?})",
                info.id
            );
            Ok(ms)
        }
        Streaming::PauseSplit => bail!("{} is not a cache-aware model", info.id),
    }
}

/// `load_session` entry point for the Nemotron family.
pub fn load(
    info: &'static ModelInfo,
    dir: &Path,
    opts: &LoadOptions,
) -> anyhow::Result<Box<dyn AsrSession>> {
    Ok(Box::new(NemotronSession::load(info, dir, opts.latency_ms)?))
}

/// True when `JISUNO_PROFILE` is set: per-chunk encoder and decoder ms go to
/// stderr. Debug-only instrumentation, as in the Parakeet backend.
fn profiling() -> bool {
    std::env::var_os("JISUNO_PROFILE").is_some()
}

fn read_json<T: DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

/// Build a CPU ONNX session with the same threading and allocator settings
/// as the Parakeet backend (see `crates/jisuno-asr/PERF.md`).
fn build_session(path: &Path) -> anyhow::Result<Session> {
    Session::builder()
        .context("creating ort session builder")?
        .with_optimization_level(GraphOptimizationLevel::Level3)?
        .with_intra_threads(2)?
        .with_deterministic_compute(true)?
        .with_execution_providers([CPUExecutionProvider::default()
            .with_arena_allocator(false)
            .build()])?
        .commit_from_file(path)
        .with_context(|| format!("loading model {}", path.display()))
}

/// Load `vocab.txt`: one token per line, index order, blank last.
fn load_vocab(path: &Path) -> anyhow::Result<Vec<String>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading vocab {}", path.display()))?;
    let vocab: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().next().unwrap_or("").to_string())
        .collect();
    if vocab.is_empty() {
        bail!("vocab {} is empty", path.display());
    }
    Ok(vocab)
}

fn missing(name: &str, model: &str) -> anyhow::Error {
    anyhow!("{model} output '{name}' not found — does this ONNX export use different tensor names?")
}
