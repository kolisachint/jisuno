//! Serde types for the two JSON files the Nemotron export ships next to the
//! graphs: `streaming.json` (chunk geometry per latency) and
//! `preprocessor.json` (log-mel front end constants). Unknown keys are
//! ignored, so newer exports that only add fields still load.

use std::collections::BTreeMap;

use serde::Deserialize;

/// `streaming.json`: decoder facts and one geometry block per latency,
/// keyed `"80ms"`, `"160ms"`, `"560ms"`, `"1120ms"`.
#[derive(Debug, Deserialize)]
pub struct StreamingConfig {
    pub decoder: DecoderConfig,
    pub settings: BTreeMap<String, Setting>,
}

#[derive(Debug, Deserialize)]
pub struct DecoderConfig {
    pub blank_id: usize,
    pub max_symbols_per_step: usize,
}

/// Chunk geometry and cache shapes for one latency setting, in encoder-input
/// (10 ms mel) frames unless the name says otherwise.
#[derive(Debug, Clone, Deserialize)]
pub struct Setting {
    pub chunk_ms: u32,
    pub chunk_frames: usize,
    pub shift_frames: usize,
    pub pre_encode_cache_frames: usize,
    pub window_frames: usize,
    pub n_layers: usize,
    pub d_model: usize,
    pub last_channel_cache_size: usize,
    pub last_time_cache_size: usize,
}

/// `preprocessor.json`: every constant of the log-mel front end.
#[derive(Debug, Deserialize)]
pub struct PreprocessorConfig {
    pub sample_rate: u32,
    pub n_mels: usize,
    pub n_fft: usize,
    pub win_length: usize,
    pub hop_length: usize,
    pub preemph: f32,
    pub log_zero_guard: LogGuard,
    /// `[n_mels][n_fft / 2 + 1]`, slaney-normalized (NeMo's own matrix).
    pub mel_filterbank: Vec<Vec<f64>>,
}

#[derive(Debug, Deserialize)]
pub struct LogGuard {
    pub value: f64,
}

impl StreamingConfig {
    /// The geometry block for `latency_ms`, or an error naming the valid ones.
    pub fn setting(&self, latency_ms: u32) -> anyhow::Result<&Setting> {
        self.settings
            .get(&format!("{latency_ms}ms"))
            .ok_or_else(|| anyhow::anyhow!("streaming.json has no {latency_ms}ms setting"))
    }
}
