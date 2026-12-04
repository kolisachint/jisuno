//! Frame-synchronous greedy RNNT decode with decoder state that persists
//! across chunks (pure logic). The predictor + joint network sits behind
//! [`Joint`], so tests drive the decode with a scripted joint.
//!
//! Matches `greedy_decode` in `scripts/nemotron/validate.py`: per encoder
//! frame at most `max_symbols` steps; a blank ends the frame; a token updates
//! the LSTM state and becomes the next predictor input. The start input is
//! the blank token.

use anyhow::bail;

use super::super::confidence::{fold_word_min, token_ln_prob, LnSum};

/// Subword marker that starts a new word (U+2581).
const WORD_PREFIX: char = '▁';

/// One joint evaluation: logits over every vocabulary entry (blank last),
/// and the LSTM state after consuming the input token.
pub struct JointOut {
    pub logits: Vec<f32>,
    pub h: Vec<f32>,
    pub c: Vec<f32>,
}

/// Predictor + joint for one encoder frame. `h` and `c` hold the state
/// before `token` was consumed.
pub trait Joint {
    fn step(&mut self, frame: &[f32], token: i32, h: &[f32], c: &[f32])
        -> anyhow::Result<JointOut>;
}

/// Encoder output `[dim, t_total]` channel-major, of which the first
/// `t_valid` frames are used.
pub struct Encoded<'a> {
    pub data: &'a [f32],
    pub dim: usize,
    pub t_total: usize,
    pub t_valid: usize,
}

impl Encoded<'_> {
    /// Frame `t` as a `dim`-long vector.
    fn frame(&self, t: usize) -> Vec<f32> {
        (0..self.dim)
            .map(|c| self.data.get(c * self.t_total + t).copied().unwrap_or(0.0))
            .collect()
    }
}

/// Greedy decoder state for one utterance: predictor input and LSTM state,
/// the words decoded so far, and the confidence sum.
#[derive(Debug, Clone)]
pub struct RnntState {
    blank: i32,
    last: i32,
    h: Vec<f32>,
    c: Vec<f32>,
    /// Completed words with their minimum token probability, not yet taken.
    words: Vec<(String, f32)>,
    /// Word in progress, and the min probability over its tokens.
    cur: String,
    cur_min: Option<f32>,
    /// Emitted tokens, for the utterance confidence.
    ln: LnSum,
}

impl RnntState {
    /// Fresh state: blank input, zero LSTM state of `state_len` floats each.
    pub fn new(blank: usize, state_len: usize) -> Self {
        Self {
            blank: blank as i32,
            last: blank as i32,
            h: vec![0.0; state_len],
            c: vec![0.0; state_len],
            words: Vec::new(),
            cur: String::new(),
            cur_min: None,
            ln: LnSum::default(),
        }
    }

    /// Words completed since the last call, with their min probability.
    pub fn take_words(&mut self) -> Vec<(String, f32)> {
        std::mem::take(&mut self.words)
    }

    /// The word in progress, if any.
    pub fn pending(&self) -> Option<(String, f32)> {
        (!self.cur.is_empty()).then(|| (self.cur.clone(), self.cur_min.unwrap_or(1.0)))
    }

    /// Close the word in progress (end of utterance).
    pub fn flush(&mut self) {
        if !self.cur.is_empty() {
            let min = self.cur_min.unwrap_or(1.0);
            self.words.push((std::mem::take(&mut self.cur), min));
        }
        self.cur_min = None;
    }

    /// Utterance confidence over every emitted token so far.
    pub fn ln_sum(&self) -> LnSum {
        self.ln
    }

    /// Append one token's text. A `▁` prefix starts a new word and closes
    /// the previous one, as `emit_token` does for Parakeet.
    fn emit(&mut self, text: &str, p: f32) {
        let (fresh_word, rest) = match text.strip_prefix(WORD_PREFIX) {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let mut flushed = false;
        if fresh_word && !self.cur.is_empty() {
            let min = self.cur_min.unwrap_or(1.0);
            self.words.push((std::mem::take(&mut self.cur), min));
            flushed = true;
        }
        self.cur.push_str(rest);
        self.cur_min = fold_word_min(self.cur_min, p, flushed);
    }
}

/// Decode the valid frames of one chunk, resuming from `st`.
///
/// `vocab` maps token ids to text and must cover the joint's logits, with
/// the blank at `st.blank`. Errors when the joint returns the wrong number
/// of logits.
pub fn decode_chunk(
    joint: &mut dyn Joint,
    vocab: &[String],
    enc: &Encoded<'_>,
    st: &mut RnntState,
    max_symbols: usize,
) -> anyhow::Result<()> {
    for t in 0..enc.t_valid {
        let frame = enc.frame(t);
        for _ in 0..max_symbols {
            let out = joint.step(&frame, st.last, &st.h, &st.c)?;
            if out.logits.len() != vocab.len() {
                bail!(
                    "joint produced {} logits, vocabulary has {}",
                    out.logits.len(),
                    vocab.len()
                );
            }
            let k = argmax(&out.logits);
            if k as i32 == st.blank {
                break;
            }
            let ln_p = token_ln_prob(&out.logits, k);
            st.ln.push(ln_p);
            st.emit(
                vocab.get(k).map(String::as_str).unwrap_or(""),
                ln_p.exp() as f32,
            );
            st.last = k as i32;
            st.h = out.h;
            st.c = out.c;
        }
    }
    Ok(())
}

/// Index of the maximum (first on ties). Empty input gives 0.
fn argmax(values: &[f32]) -> usize {
    let mut best = 0usize;
    let mut best_v = f32::NEG_INFINITY;
    for (i, &v) in values.iter().enumerate() {
        if v > best_v {
            best_v = v;
            best = i;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vocabulary of 4 real tokens plus the blank (id 4).
    fn vocab() -> Vec<String> {
        ["▁ab", "c", "▁de", "f", "<blk>"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    /// Scripted joint: frame `f` (its first value) emits `script[f]` in
    /// order, then blank. `peak` sets the logit of the chosen class (0 gives
    /// a uniform distribution). Records every token it was fed.
    struct FakeJoint {
        script: Vec<Vec<usize>>,
        cursor: Vec<usize>,
        peak: f32,
        fed: Vec<i32>,
        calls: usize,
    }

    impl FakeJoint {
        fn new(script: Vec<Vec<usize>>, peak: f32) -> Self {
            let cursor = vec![0; script.len()];
            Self {
                script,
                cursor,
                peak,
                fed: Vec::new(),
                calls: 0,
            }
        }
    }

    impl Joint for FakeJoint {
        fn step(
            &mut self,
            frame: &[f32],
            token: i32,
            h: &[f32],
            c: &[f32],
        ) -> anyhow::Result<JointOut> {
            self.calls += 1;
            self.fed.push(token);
            let f = frame[0] as usize;
            let choice = match self.script[f].get(self.cursor[f]) {
                Some(&k) => {
                    self.cursor[f] += 1;
                    k
                }
                None => 4, // blank
            };
            let mut logits = vec![0.0f32; 5];
            logits[choice] = self.peak;
            // State advances by one per call, so the test can see it carried.
            let h2 = h.iter().map(|v| v + 1.0).collect();
            Ok(JointOut {
                logits,
                h: h2,
                c: c.to_vec(),
            })
        }
    }

    /// `dim = 1` encoder whose frames carry their index in the single value.
    fn enc(frames: usize) -> (Vec<f32>, usize) {
        ((0..frames).map(|t| t as f32).collect(), frames)
    }

    fn encoded<'a>(data: &'a [f32], t_total: usize, t_valid: usize) -> Encoded<'a> {
        Encoded {
            data,
            dim: 1,
            t_total,
            t_valid,
        }
    }

    fn texts(st: &mut RnntState) -> Vec<String> {
        st.flush();
        st.take_words().into_iter().map(|(w, _)| w).collect()
    }

    #[test]
    fn tokens_form_words_and_blank_ends_the_frame() {
        // Frame 0 emits "▁ab" "c" (= "abc"), frame 1 emits "▁de" (= "de").
        let (data, n) = enc(2);
        let mut joint = FakeJoint::new(vec![vec![0, 1], vec![2]], 10.0);
        let mut st = RnntState::new(4, 2);
        decode_chunk(&mut joint, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        assert_eq!(texts(&mut st), vec!["abc", "de"]);
    }

    #[test]
    fn max_symbols_caps_steps_per_frame() {
        // Twelve non-blank choices on frame 0: only ten are taken, then the
        // decode moves on; frame 1 is silent.
        let (data, n) = enc(2);
        let mut joint = FakeJoint::new(vec![vec![3; 12], vec![]], 10.0);
        let mut st = RnntState::new(4, 2);
        decode_chunk(&mut joint, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        // 10 token steps on frame 0, then one blank step on frame 1.
        assert_eq!(joint.calls, 11);
        assert_eq!(texts(&mut st), vec!["ffffffffff"]);
    }

    #[test]
    fn decoder_state_carries_across_chunks() {
        // Chunk one emits "▁ab"; chunk two must feed that token back in and
        // then emit "c" on its own frame.
        let (data, n) = enc(1);
        let mut joint = FakeJoint::new(vec![vec![0]], 10.0);
        let mut st = RnntState::new(4, 2);
        decode_chunk(&mut joint, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        assert_eq!(st.pending().map(|(w, _)| w), Some("ab".to_string()));
        let mut joint2 = FakeJoint::new(vec![vec![1]], 10.0);
        decode_chunk(&mut joint2, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        // The first call of chunk two saw the last token of chunk one (0).
        assert_eq!(joint2.fed[0], 0);
        assert_eq!(texts(&mut st), vec!["abc"]);
        // The fake advances h by one per call, but the decoder keeps the
        // state only after emitted tokens: two tokens, so h[0] == 2.
        assert_eq!(st.h[0], 2.0);
    }

    #[test]
    fn only_valid_frames_are_decoded() {
        // Three frames in the buffer, two valid: frame 2 is never visited.
        let (data, n) = enc(3);
        let mut joint = FakeJoint::new(vec![vec![], vec![], vec![0]], 10.0);
        let mut st = RnntState::new(4, 2);
        decode_chunk(&mut joint, &vocab(), &encoded(&data, n, 2), &mut st, 10).unwrap();
        assert_eq!(joint.calls, 2, "one blank step per valid frame");
        assert_eq!(texts(&mut st), Vec::<String>::new());
    }

    #[test]
    fn confidence_is_the_geometric_mean_of_token_probabilities() {
        // Near-uniform logits over the five classes (a tiny peak keeps the
        // argmax on the scripted class): every token has p ~ 1/5.
        let (data, n) = enc(1);
        let mut joint = FakeJoint::new(vec![vec![0, 1]], 1e-6);
        let mut st = RnntState::new(4, 2);
        decode_chunk(&mut joint, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        let conf = st.ln_sum().confidence().expect("two tokens");
        assert!((conf - 0.2).abs() < 1e-5, "{conf}");
        // Word confidence is the min over the word's tokens: both ~0.2 here.
        st.flush();
        let words = st.take_words();
        assert_eq!(words.len(), 1);
        assert!((words[0].1 - 0.2).abs() < 1e-5);
    }

    #[test]
    fn word_minimum_resets_on_a_new_word() {
        // Sharp peak on the first token, flat on the second word: the first
        // word keeps its high value, the second its own low one. Use two
        // frames with different peaks via two decodes.
        let (data, n) = enc(1);
        let mut st = RnntState::new(4, 2);
        let mut sharp = FakeJoint::new(vec![vec![0]], 20.0);
        decode_chunk(&mut sharp, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        let mut flat = FakeJoint::new(vec![vec![2]], 1e-6);
        decode_chunk(&mut flat, &vocab(), &encoded(&data, n, n), &mut st, 10).unwrap();
        st.flush();
        let words = st.take_words();
        assert_eq!(words.len(), 2);
        assert!(words[0].1 > 0.99, "{:?}", words[0]);
        assert!((words[1].1 - 0.2).abs() < 1e-5, "{:?}", words[1]);
    }

    #[test]
    fn wrong_logit_count_is_an_error() {
        struct Short;
        impl Joint for Short {
            fn step(
                &mut self,
                _: &[f32],
                _: i32,
                h: &[f32],
                c: &[f32],
            ) -> anyhow::Result<JointOut> {
                Ok(JointOut {
                    logits: vec![0.0; 3],
                    h: h.to_vec(),
                    c: c.to_vec(),
                })
            }
        }
        let (data, n) = enc(1);
        let mut st = RnntState::new(4, 2);
        let err = decode_chunk(&mut Short, &vocab(), &encoded(&data, n, n), &mut st, 10);
        assert!(err.is_err());
    }

    #[test]
    fn argmax_takes_first_on_ties() {
        assert_eq!(argmax(&[0.1, 0.9, 0.3]), 1);
        assert_eq!(argmax(&[2.0, 2.0]), 0);
        assert_eq!(argmax(&[]), 0);
    }
}
