//! Confidence math for decoded hypotheses. Pure functions over logits and
//! probabilities: no model, audio or threading dependencies.

/// Running sum of token log-probabilities for one hypothesis (or several
/// joined segments). Utterance confidence is `exp(mean ln p)`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LnSum {
    sum: f64,
    count: usize,
}

impl LnSum {
    /// Add one emitted token's `ln p`.
    pub fn push(&mut self, ln_p: f64) {
        self.sum += ln_p;
        self.count += 1;
    }

    /// Fold another span's tokens into this one.
    pub fn merge(&mut self, other: LnSum) {
        self.sum += other.sum;
        self.count += other.count;
    }

    /// `exp(mean ln p)` over the tokens seen, or `None` when none were emitted.
    pub fn confidence(&self) -> Option<f32> {
        if self.count == 0 {
            return None;
        }
        Some((self.sum / self.count as f64).exp() as f32)
    }
}

/// `ln` of the softmax probability of `logits[index]`, normalized over
/// `logits` only. Callers pass the token classes (blank included) and leave
/// out the TDT duration logits. An out-of-range index gives `-inf`.
pub fn token_ln_prob(logits: &[f32], index: usize) -> f64 {
    let Some(&chosen) = logits.get(index) else {
        return f64::NEG_INFINITY;
    };
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let denom: f64 = logits.iter().map(|&l| f64::from(l - max).exp()).sum();
    f64::from(chosen - max) - denom.ln()
}

/// Min-probability bookkeeping for the word in progress. `fresh` is true
/// when the token starts a new word, so the tokens of the previous word
/// drop out of the minimum.
pub fn fold_word_min(current: Option<f32>, p: f32, fresh: bool) -> Option<f32> {
    let base = if fresh { None } else { current };
    Some(base.map_or(p, |m| m.min(p)))
}

/// Per-word confidence aligned with `text.split_whitespace()`, where `text`
/// is the space-joined words. Each entry is that word's value (already the
/// min over its tokens). A word holding internal whitespace yields one entry
/// per piece, so the lengths always agree.
pub fn word_confidence(words: &[(String, f32)]) -> Vec<f32> {
    words
        .iter()
        .flat_map(|(word, p)| word.split_whitespace().map(move |_| *p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_prob_is_softmax_over_given_logits() {
        // Uniform logits: every class has p = 1/3.
        let lp = token_ln_prob(&[0.0, 0.0, 0.0], 1);
        assert!((lp.exp() - 1.0 / 3.0).abs() < 1e-9, "{lp}");
        // Dominant logit: p close to 1; the value is shift-invariant.
        let a = token_ln_prob(&[10.0, 0.0], 0);
        let b = token_ln_prob(&[110.0, 100.0], 0);
        assert!((a - b).abs() < 1e-6);
        assert!(a.exp() > 0.99);
        // Out of range is a zero probability, not a panic.
        assert_eq!(token_ln_prob(&[1.0], 3), f64::NEG_INFINITY);
    }

    #[test]
    fn utterance_confidence_is_geometric_mean() {
        let mut acc = LnSum::default();
        assert_eq!(acc.confidence(), None);
        acc.push(0.5f64.ln());
        acc.push(0.125f64.ln());
        // exp((ln 0.5 + ln 0.125) / 2) = sqrt(0.0625) = 0.25
        let c = acc.confidence().expect("two tokens");
        assert!((c - 0.25).abs() < 1e-6, "{c}");
    }

    #[test]
    fn merge_matches_pushing_everything_once() {
        let mut a = LnSum::default();
        a.push(-0.1);
        let mut b = LnSum::default();
        b.push(-0.3);
        b.push(-0.5);
        let mut merged = a;
        merged.merge(b);
        let mut direct = LnSum::default();
        for x in [-0.1, -0.3, -0.5] {
            direct.push(x);
        }
        assert_eq!(merged, direct);
        assert_eq!(merged.confidence(), direct.confidence());
    }

    #[test]
    fn word_min_resets_on_fresh_word() {
        // Continuation tokens keep the minimum.
        let mut m = fold_word_min(None, 0.9, true);
        m = fold_word_min(m, 0.4, false);
        m = fold_word_min(m, 0.8, false);
        assert_eq!(m, Some(0.4));
        // A fresh token starts over, even when it is higher.
        m = fold_word_min(m, 0.7, true);
        assert_eq!(m, Some(0.7));
    }

    #[test]
    fn word_confidence_aligns_with_split_whitespace() {
        let words = vec![
            ("Hello".to_string(), 0.9),
            ("".to_string(), 0.5),
            ("a b".to_string(), 0.3),
            ("world".to_string(), 0.6),
        ];
        let text = words
            .iter()
            .map(|(w, _)| w.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let conf = word_confidence(&words);
        assert_eq!(conf, vec![0.9, 0.3, 0.3, 0.6]);
        assert_eq!(conf.len(), text.split_whitespace().count());
    }
}
