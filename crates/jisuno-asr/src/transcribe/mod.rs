//! Speech-to-text behind one trait, so the mic/VAD pipeline, the helper
//! process and the bench do not depend on the ONNX details.
//!
//! [`AsrSession`] is the only entry point: [`load_session`] builds the
//! backend for a [`Model`] (the family decides which one), and the session
//! serves both one-shot decodes and the streaming utterance path.

use anyhow::anyhow;

use crate::setup::Model;

pub mod confidence;
pub mod parakeet;

pub use parakeet::StreamConfig;

/// One recognized hypothesis.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hypothesis {
    pub text: String,
    /// Utterance confidence 0..=1: exp(mean ln p) over emitted tokens, where p is
    /// the softmax probability of the chosen token over the TOKEN logits only
    /// (blank included, TDT duration logits excluded). None when nothing emitted.
    pub confidence: Option<f32>,
    /// Per-word confidence, aligned 1:1 with `text.split_whitespace()`; a word's
    /// confidence is the MIN token p among its tokens. Empty when unknown.
    pub word_confidence: Vec<f32>,
}

/// Model architecture family. Selects the backend in [`load_session`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Parakeet,
    Nemotron,
}

/// How a model streams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Streaming {
    /// Offline encoder; jisuno pause-splits and re-decodes (Parakeet today).
    PauseSplit,
    /// Cache-aware streaming encoder: chunk sizes in ms it supports and the default.
    CacheAware {
        latencies_ms: &'static [u32],
        default_ms: u32,
    },
}

/// License of a model's weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Licence {
    pub name: &'static str,
    pub url: &'static str,
}

/// Static facts about one registry model. Sizes and hashes live in
/// `Model::specs()`, the single source for files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: &'static str,
    /// e.g. "Parakeet TDT 0.6B v3 (int8)"
    pub display_name: &'static str,
    pub family: Family,
    /// ISO 639-1; v3: the 25 EU langs, v2: ["en"].
    pub languages: &'static [&'static str],
    pub licence: Licence,
    pub streaming: Streaming,
}

/// Load-time options. Options a family does not use are ignored.
#[derive(Debug, Clone, Default)]
pub struct LoadOptions {
    /// Cache-aware chunk size; ignored by PauseSplit families. None = model default.
    pub latency_ms: Option<u32>,
    /// Pause-split config (Parakeet). Defaults to [`StreamConfig::default`].
    pub stream: StreamConfig,
}

/// A loaded model plus one streaming utterance at a time. Dropping it unloads.
pub trait AsrSession: Send {
    fn info(&self) -> &'static ModelInfo;
    /// Drop any audio/state for the current utterance and start a new one.
    fn begin(&mut self);
    /// Feed 16 kHz mono f32. Must be cheap for PauseSplit (queue work).
    fn push(&mut self, pcm_16k: &[f32]) -> anyhow::Result<()>;
    /// Current partial hypothesis (no blocking decode), None if nothing yet.
    fn partial(&mut self) -> Option<Hypothesis>;
    /// Process what remains and return the final hypothesis; then the session
    /// is ready for `begin`.
    fn finish(&mut self) -> anyhow::Result<Hypothesis>;
    /// Full-clip one-shot decode; `on_segment` gets words as they decode
    /// (the CLI `transcribe` streams them). Independent of the utterance state.
    fn transcribe(
        &mut self,
        pcm: &[f32],
        on_segment: &mut dyn FnMut(&str),
    ) -> anyhow::Result<Hypothesis>;
}

/// Load the session for `model` from its install directory.
pub fn load_session(model: Model, opts: &LoadOptions) -> anyhow::Result<Box<dyn AsrSession>> {
    let info = model.info();
    match info.family {
        Family::Parakeet => {
            let dir = model.dir()?;
            Ok(Box::new(parakeet::ParakeetSession::load(
                info,
                &dir,
                opts.stream,
            )?))
        }
        Family::Nemotron => Err(anyhow!("{} is not supported by this build", info.id)),
    }
}
