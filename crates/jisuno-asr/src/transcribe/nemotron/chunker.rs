//! Chunk windowing for the cache-aware encoder (pure, no ONNX). Mirrors
//! `chunk_windows` in `scripts/nemotron/validate.py` and the rules in
//! `streaming.json`: chunk k covers new mel frames `[k * shift, k * shift +
//! chunk)`, preceded by `pre` cache frames (zeros before the utterance start).

use anyhow::bail;

use super::config::Setting;

/// Shortest tail of new mel frames the encoder runs on. A shorter remainder
/// ends the stream (validate.py `SAMPLING_FRAMES`).
pub const MIN_TAIL_FRAMES: usize = 8;

/// Frame geometry of one latency setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Geometry {
    /// New mel frames per chunk.
    pub chunk: usize,
    /// Advance per chunk (equal to `chunk` in every shipped setting).
    pub shift: usize,
    /// Mel frames of left context prepended to each chunk.
    pub pre: usize,
}

impl Geometry {
    /// Validate a `streaming.json` block and take its chunk geometry.
    pub fn from_setting(s: &Setting) -> anyhow::Result<Self> {
        if s.chunk_frames == 0 || s.shift_frames == 0 {
            bail!(
                "streaming.json {}ms: chunk and shift must be > 0",
                s.chunk_ms
            );
        }
        if s.window_frames != s.pre_encode_cache_frames + s.chunk_frames {
            bail!(
                "streaming.json {}ms: window_frames {} != pre {} + chunk {}",
                s.chunk_ms,
                s.window_frames,
                s.pre_encode_cache_frames,
                s.chunk_frames
            );
        }
        Ok(Self {
            chunk: s.chunk_frames,
            shift: s.shift_frames,
            pre: s.pre_encode_cache_frames,
        })
    }
}

/// One encoder call: the new frames `[start, end)` and their cache prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChunkSpec {
    /// Chunk index k.
    pub index: usize,
    /// First new mel frame (`k * shift`).
    pub start: usize,
    /// One past the last new mel frame (`min(start + chunk, n_frames)`).
    pub end: usize,
}

impl ChunkSpec {
    /// Encoder input width: the cache prefix plus the new frames.
    pub fn width(&self, geo: Geometry) -> usize {
        geo.pre + self.end - self.start
    }

    /// Encoder `length` input: `clamp(n_frames - start + pre, 0, width)`.
    pub fn length(&self, geo: Geometry, n_frames: usize) -> i64 {
        let raw = n_frames as i64 - self.start as i64 + geo.pre as i64;
        raw.clamp(0, self.width(geo) as i64)
    }
}

/// Walks the chunks of one utterance in order. Streaming asks for each chunk
/// as soon as its frames are complete ([`Planner::ready`]); the final tail
/// is handed out once the stream is finished ([`Planner::last`]).
#[derive(Debug, Clone)]
pub struct Planner {
    geo: Geometry,
    index: usize,
    start: usize,
}

impl Planner {
    pub fn new(geo: Geometry) -> Self {
        Self {
            geo,
            index: 0,
            start: 0,
        }
    }

    /// Back to chunk 0 (new utterance).
    pub fn reset(&mut self) {
        self.index = 0;
        self.start = 0;
    }

    /// The next full chunk, when `available` complete mel frames cover it.
    /// Complete frames never change, so such a chunk is final before the
    /// stream ends.
    pub fn ready(&mut self, available: usize) -> Option<ChunkSpec> {
        if self.start + self.geo.chunk > available {
            return None;
        }
        Some(self.take(self.start + self.geo.chunk))
    }

    /// After `finish`: the next chunk of a stream with `n_frames` final mel
    /// frames. The last one may be short; a remainder under
    /// [`MIN_TAIL_FRAMES`] is dropped (validate.py behaviour).
    pub fn last(&mut self, n_frames: usize) -> Option<ChunkSpec> {
        if self.start >= n_frames {
            return None;
        }
        let end = (self.start + self.geo.chunk).min(n_frames);
        if end - self.start < MIN_TAIL_FRAMES {
            return None;
        }
        Some(self.take(end))
    }

    fn take(&mut self, end: usize) -> ChunkSpec {
        let spec = ChunkSpec {
            index: self.index,
            start: self.start,
            end,
        };
        self.index += 1;
        self.start += self.geo.shift;
        spec
    }
}

/// Encoder input for one chunk: `[n_mels, width]` channel-major, the
/// `audio_signal` layout. `frames` is the mel stream, frame-major (`n_mels`
/// values per frame). Columns before frame 0 are zeros.
pub fn window_channel_major(
    frames: &[f32],
    n_mels: usize,
    geo: Geometry,
    spec: ChunkSpec,
) -> Vec<f32> {
    let width = spec.width(geo);
    let mut out = vec![0.0f32; n_mels * width];
    for col in 0..width {
        // Column `col` holds mel frame `start - pre + col`.
        let Some(frame) = (spec.start + col).checked_sub(geo.pre) else {
            continue;
        };
        for c in 0..n_mels {
            let v = frames.get(frame * n_mels + c).copied().unwrap_or(0.0);
            out[c * width + col] = v;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEO_80: Geometry = Geometry {
        chunk: 8,
        shift: 8,
        pre: 9,
    };
    const GEO_560: Geometry = Geometry {
        chunk: 56,
        shift: 56,
        pre: 9,
    };
    const GEO_1120: Geometry = Geometry {
        chunk: 112,
        shift: 112,
        pre: 9,
    };

    fn spec(index: usize, start: usize, end: usize) -> ChunkSpec {
        ChunkSpec { index, start, end }
    }

    #[test]
    fn full_chunks_follow_shift_and_need_complete_frames() {
        let mut p = Planner::new(GEO_560);
        assert_eq!(p.ready(55), None, "chunk 0 needs 56 complete frames");
        assert_eq!(p.ready(56), Some(spec(0, 0, 56)));
        assert_eq!(p.ready(100), None, "chunk 1 needs frames up to 112");
        assert_eq!(p.ready(112), Some(spec(1, 56, 112)));
        assert_eq!(p.ready(112), None);
    }

    #[test]
    fn first_window_has_zero_cache_and_full_width() {
        // 560 ms: width 65 = 9 cache + 56 new; length is the full width.
        let s = spec(0, 0, 56);
        assert_eq!(s.width(GEO_560), 65);
        assert_eq!(s.length(GEO_560, 300), 65);
        let frames: Vec<f32> = (0..300 * 2).map(|i| i as f32).collect();
        let w = window_channel_major(&frames, 2, GEO_560, s);
        assert_eq!(w.len(), 2 * 65);
        // Channel 0: nine zero cache columns, then frame 0, 1, ... of channel 0.
        assert!(w[..9].iter().all(|&v| v == 0.0));
        assert_eq!(w[9], 0.0); // frame 0, channel 0
        assert_eq!(w[10], 2.0); // frame 1, channel 0
                                // Channel 1 starts at column offset 65.
        assert_eq!(w[65 + 9], 1.0); // frame 0, channel 1
    }

    #[test]
    fn middle_window_takes_cache_from_previous_frames() {
        // 560 ms chunk 2 starts at frame 112: cache is frames 103..112.
        let s = spec(2, 112, 168);
        let frames: Vec<f32> = (0..200).map(|i| i as f32).collect(); // 1 channel
        let w = window_channel_major(&frames, 1, GEO_560, s);
        assert_eq!(s.width(GEO_560), 65);
        assert_eq!(w[0], 103.0);
        assert_eq!(w[8], 111.0);
        assert_eq!(w[9], 112.0);
        assert_eq!(w[64], 167.0);
    }

    #[test]
    fn last_chunk_is_partial_and_short_tails_are_dropped() {
        // 300 frames at 560 ms: chunks start 0, 56, 112, 168, 224, 280.
        let mut p = Planner::new(GEO_560);
        let mut all = Vec::new();
        while let Some(s) = p.last(300) {
            all.push(s);
        }
        assert_eq!(all.len(), 6);
        assert_eq!(all[5], spec(5, 280, 300));
        assert_eq!(all[5].width(GEO_560), 29);
        assert_eq!(all[5].length(GEO_560, 300), 29);

        // 285 frames: the 280 chunk has 5 new frames, under the 8-frame floor.
        let mut p = Planner::new(GEO_560);
        let mut count = 0;
        while p.last(285).is_some() {
            count += 1;
        }
        assert_eq!(count, 5);
    }

    #[test]
    fn tail_chunk_of_eight_frames_is_kept() {
        let mut p = Planner::new(GEO_80);
        let mut last = None;
        while let Some(s) = p.last(24) {
            last = Some(s);
        }
        // Chunks at 0, 8, 16; the one at 16 has 8 frames and is kept.
        assert_eq!(last, Some(spec(2, 16, 24)));
        assert_eq!(spec(2, 16, 24).width(GEO_80), 17);
    }

    #[test]
    fn settings_match_streaming_json_widths() {
        // window_frames in streaming.json: 17, 25, 65, 121.
        assert_eq!(spec(0, 0, 8).width(GEO_80), 17);
        assert_eq!(spec(0, 0, 56).width(GEO_560), 65);
        assert_eq!(spec(0, 0, 112).width(GEO_1120), 121);
    }

    #[test]
    fn geometry_rejects_inconsistent_setting() {
        let bad = Setting {
            chunk_ms: 560,
            chunk_frames: 56,
            shift_frames: 56,
            pre_encode_cache_frames: 9,
            window_frames: 60,
            n_layers: 24,
            d_model: 1024,
            last_channel_cache_size: 70,
            last_time_cache_size: 8,
        };
        assert!(Geometry::from_setting(&bad).is_err());
    }
}
