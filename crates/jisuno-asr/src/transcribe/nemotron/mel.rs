//! Streaming log-mel front end (pure, no ONNX). Reproduces
//! `log_mel_reference` in `scripts/nemotron/validate.py`, which copies
//! NeMo's `FilterbankFeatures` in eval mode with the constants from
//! `preprocessor.json`:
//!
//! 1. pre-emphasis `y[n] = x[n] - 0.97 x[n-1]` (f32, first sample unchanged),
//! 2. centre padding of 256 zeros on both sides,
//! 3. frame `t` = padded samples `[160 t, 160 t + 512)`,
//! 4. Hann(400) window, zero-padded to 512 at offset 56 (computed in f64,
//!    rounded to f32 as the reference does),
//! 5. power spectrum `|rfft|^2` in f64,
//! 6. slaney mel filterbank, `ln(x + 2^-24)`, no normalisation.
//!
//! Frame `t` only needs samples up to `160 t + 255`, so frames are emitted
//! as soon as their window is complete. [`MelStream::finish`] zero-extends
//! the signal and applies NeMo's length mask: the frame at `n_samples / 160`
//! is zeroed. A complete frame can never be that frame, so streamed frames
//! equal the one-shot result. `finish` can also compute silent frames past
//! the end (the right context of the last encoder call).

use std::sync::Arc;

use anyhow::{bail, ensure};
use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};

use super::config::PreprocessorConfig;

pub const N_FFT: usize = 512;
pub const HOP: usize = 160;
const WIN_LENGTH: usize = 400;
/// Centre padding on each side (`N_FFT / 2`).
const PAD: usize = N_FFT / 2;
/// Non-negative frequency bins of a real 512-point FFT.
const BINS: usize = N_FFT / 2 + 1;
/// Sample rate the front end is defined for.
pub const SAMPLE_RATE: u32 = 16_000;

/// Constants and tables of the front end, built once per model.
pub struct MelFrontend {
    n_mels: usize,
    /// `n_mels x BINS`, row-major.
    filterbank: Vec<f64>,
    /// `N_FFT` window taps, Hann(400) centred in 512.
    window: Vec<f64>,
    guard: f64,
    preemph: f32,
    fft: Arc<dyn Fft<f64>>,
}

impl MelFrontend {
    /// Build from `preprocessor.json`, rejecting any constant this code does
    /// not implement.
    pub fn new(cfg: &PreprocessorConfig) -> anyhow::Result<Self> {
        ensure!(
            cfg.sample_rate == SAMPLE_RATE,
            "preprocessor sample_rate {} != {SAMPLE_RATE}",
            cfg.sample_rate
        );
        ensure!(
            cfg.n_fft == N_FFT && cfg.win_length == WIN_LENGTH && cfg.hop_length == HOP,
            "preprocessor n_fft/win_length/hop_length must be {N_FFT}/{WIN_LENGTH}/{HOP}"
        );
        ensure!(
            cfg.mel_filterbank.len() == cfg.n_mels,
            "mel_filterbank has {} rows, expected {}",
            cfg.mel_filterbank.len(),
            cfg.n_mels
        );
        let mut filterbank = Vec::with_capacity(cfg.n_mels * BINS);
        for row in &cfg.mel_filterbank {
            if row.len() != BINS {
                bail!("mel_filterbank row has {} bins, expected {BINS}", row.len());
            }
            filterbank.extend_from_slice(row);
        }
        let mut window = vec![0.0f64; N_FFT];
        let offset = (N_FFT - WIN_LENGTH) / 2;
        for (i, tap) in hann_periodic_false(WIN_LENGTH).into_iter().enumerate() {
            window[offset + i] = f64::from(tap);
        }
        let fft = FftPlanner::<f64>::new().plan_fft_forward(N_FFT);
        Ok(Self {
            n_mels: cfg.n_mels,
            filterbank,
            window,
            guard: cfg.log_zero_guard.value,
            preemph: cfg.preemph,
            fft,
        })
    }

    pub fn n_mels(&self) -> usize {
        self.n_mels
    }
}

/// `torch.hann_window(n, periodic=False)`: `0.5 - 0.5 cos(2 pi i / (n - 1))`,
/// computed in f64 and rounded to f32 (as `validate.py` does).
fn hann_periodic_false(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            let x = 2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64;
            (0.5 - 0.5 * x.cos()) as f32
        })
        .collect()
}

/// One utterance's mel stream: push audio, read the frames computed so far.
pub struct MelStream {
    front: MelFrontend,
    /// Pre-emphasized samples with `PAD` zeros in front (the centre padding).
    ypad: Vec<f32>,
    last_x: Option<f32>,
    n_samples: usize,
    /// Computed frames, frame-major: `n_mels` values per frame.
    frames: Vec<f32>,
    /// FFT input, reused across frames.
    buf: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
}

impl MelStream {
    pub fn new(front: MelFrontend) -> Self {
        let scratch = vec![Complex::new(0.0, 0.0); front.fft.get_inplace_scratch_len()];
        let mut stream = Self {
            front,
            ypad: Vec::new(),
            last_x: None,
            n_samples: 0,
            frames: Vec::new(),
            buf: vec![Complex::new(0.0, 0.0); N_FFT],
            scratch,
        };
        stream.reset();
        stream
    }

    /// Drop all audio and frames: the next push starts a new utterance.
    pub fn reset(&mut self) {
        self.ypad.clear();
        self.ypad.resize(PAD, 0.0);
        self.last_x = None;
        self.n_samples = 0;
        self.frames.clear();
    }

    /// Frames computed so far, frame-major.
    pub fn frames(&self) -> &[f32] {
        &self.frames
    }

    /// Number of computed frames.
    pub fn frame_count(&self) -> usize {
        self.frames.len() / self.front.n_mels
    }

    /// Append 16 kHz mono samples and compute every frame they complete.
    pub fn push(&mut self, pcm: &[f32]) {
        let preemph = self.front.preemph;
        for &x in pcm {
            let y = match self.last_x {
                Some(prev) => x - preemph * prev,
                None => x,
            };
            self.ypad.push(y);
            self.last_x = Some(x);
            self.n_samples += 1;
        }
        while self.ypad.len() >= HOP * self.frame_count() + N_FFT {
            self.compute_frame(self.frame_count());
        }
    }

    /// Frames of the utterance so far: `1 + n_samples / HOP`, the count the
    /// reference produces for the samples pushed (before any silent tail).
    pub fn real_frames(&self) -> usize {
        1 + self.n_samples / HOP
    }

    /// End of the utterance. Computes the reference's frames for the pushed
    /// samples (zero-extended, as `np.pad` does), applies the length mask to
    /// the last one, and computes silent frames up to `pad_to` frames (zero
    /// audio, so `ln(guard)` in every bin). Returns [`Self::real_frames`].
    pub fn finish(&mut self, pad_to: usize) -> usize {
        let n_frames = self.real_frames();
        let last = n_frames - 1;
        let total = pad_to.max(n_frames);
        let need = HOP * (total - 1) + N_FFT;
        if self.ypad.len() < need {
            self.ypad.resize(need, 0.0);
        }
        while self.frame_count() < total {
            self.compute_frame(self.frame_count());
        }
        let m = self.front.n_mels;
        for v in &mut self.frames[last * m..(last + 1) * m] {
            *v = 0.0;
        }
        n_frames
    }

    fn compute_frame(&mut self, t: usize) {
        let start = HOP * t;
        for (k, slot) in self.buf.iter_mut().enumerate() {
            let x = f64::from(self.ypad[start + k]) * self.front.window[k];
            *slot = Complex::new(x, 0.0);
        }
        self.front
            .fft
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        let power: Vec<f64> = self.buf[..BINS]
            .iter()
            .map(|c| c.re * c.re + c.im * c.im)
            .collect();
        for row in self.front.filterbank.as_chunks::<BINS>().0 {
            let mel: f64 = row.iter().zip(&power).map(|(w, p)| w * p).sum();
            self.frames.push((mel + self.front.guard).ln() as f32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::config::LogGuard;
    use super::*;

    /// Four triangular bands over the 257 bins (test-only filterbank; the
    /// real one comes from preprocessor.json).
    fn test_front() -> MelFrontend {
        let n_mels = 4;
        let mut fb = vec![vec![0.0f64; BINS]; n_mels];
        for (m, row) in fb.iter_mut().enumerate() {
            let centre = 40 + 50 * m;
            for (k, w) in row.iter_mut().enumerate() {
                let d = (k as f64 - centre as f64).abs();
                *w = (1.0 - d / 60.0).max(0.0) * 0.02;
            }
        }
        let cfg = PreprocessorConfig {
            sample_rate: SAMPLE_RATE,
            n_mels,
            n_fft: N_FFT,
            win_length: WIN_LENGTH,
            hop_length: HOP,
            preemph: 0.97,
            log_zero_guard: LogGuard {
                value: 5.960_464_477_539_063e-8,
            },
            mel_filterbank: fb,
        };
        MelFrontend::new(&cfg).expect("test front end")
    }

    /// 1000 Hz tone at 16 kHz, 2000 samples, amplitude 0.5.
    fn tone(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let t = i as f64 / 16_000.0;
                (0.5 * (2.0 * std::f64::consts::PI * 1000.0 * t).sin()) as f32
            })
            .collect()
    }

    fn assert_close(got: &[f32], want: &[f32], tol: f32) {
        assert_eq!(got.len(), want.len());
        for (i, (g, w)) in got.iter().zip(want).enumerate() {
            assert!((g - w).abs() < tol, "value {i}: got {g}, want {w}");
        }
    }

    #[test]
    fn tone_matches_numpy_reference() {
        // Expected: validate.py log_mel_reference on the same tone and test
        // filterbank (scratchpad refgen/mel_ref.py); frames 0, 1, 5 and the
        // masked frame 12.
        let mut s = MelStream::new(test_front());
        s.push(&tone(2000));
        let n = s.finish(0);
        assert_eq!(n, 1 + 2000 / HOP);
        let m = 4;
        let f = s.frames();
        let frame = |t: usize| &f[t * m..(t + 1) * m];
        assert_close(
            frame(0),
            &[1.797_820_9, -1.082_168_8, -3.739_700_6, -4.238_300_3],
            1e-4,
        );
        assert_close(
            frame(1),
            &[2.511_498_2, -0.744_027_9, -8.380_985, -8.878_728],
            1e-4,
        );
        assert_close(
            frame(5),
            &[2.512_070_2, -0.745_814_3, -16.630_8, -16.635_311],
            1e-4,
        );
        // Length mask: frame 2000 // 160 = 12 is zeroed.
        assert_eq!(frame(12), &[0.0; 4]);
    }

    #[test]
    fn silence_is_the_log_guard() {
        // Digital silence gives ln(guard) in every bin, the same value the
        // reference produces (its FFT of zeros is exactly zero).
        let mut s = MelStream::new(test_front());
        s.push(&vec![0.0; 800]);
        s.finish(0);
        let want = (5.960_464_477_539_063e-8f64).ln() as f32;
        assert_close(&s.frames()[..4], &[want; 4], 1e-5);
    }

    #[test]
    fn streamed_frames_equal_one_shot() {
        let audio = tone(3200);
        let mut one = MelStream::new(test_front());
        one.push(&audio);
        let n1 = one.finish(0);

        // 100 ms pushes (the streaming path's size) and an odd split.
        let mut hundred_ms = MelStream::new(test_front());
        for piece in audio.chunks(1600) {
            hundred_ms.push(piece);
        }
        let mut odd = MelStream::new(test_front());
        for piece in audio.chunks(333) {
            odd.push(piece);
        }
        assert_eq!(hundred_ms.finish(0), n1);
        assert_eq!(odd.finish(0), n1);
        assert_eq!(hundred_ms.frames(), one.frames());
        assert_eq!(odd.frames(), one.frames());
    }

    #[test]
    fn frames_appear_when_their_window_is_complete() {
        let mut s = MelStream::new(test_front());
        // Frame 0 needs samples up to index 255.
        s.push(&tone(255));
        assert_eq!(s.frame_count(), 0);
        s.push(&tone(1));
        assert_eq!(s.frame_count(), 1);
    }

    #[test]
    fn reset_starts_a_new_utterance() {
        let mut s = MelStream::new(test_front());
        s.push(&tone(2000));
        s.finish(0);
        s.reset();
        assert_eq!(s.frame_count(), 0);
        s.push(&tone(2000));
        s.finish(0);
        let mut fresh = MelStream::new(test_front());
        fresh.push(&tone(2000));
        fresh.finish(0);
        assert_eq!(s.frames(), fresh.frames());
    }

    #[test]
    fn rejects_wrong_constants() {
        let mut cfg = PreprocessorConfig {
            sample_rate: 8000,
            n_mels: 1,
            n_fft: N_FFT,
            win_length: WIN_LENGTH,
            hop_length: HOP,
            preemph: 0.97,
            log_zero_guard: LogGuard { value: 1e-8 },
            mel_filterbank: vec![vec![0.0; BINS]],
        };
        assert!(MelFrontend::new(&cfg).is_err());
        cfg.sample_rate = SAMPLE_RATE;
        cfg.mel_filterbank = vec![vec![0.0; 10]];
        assert!(MelFrontend::new(&cfg).is_err());
    }
}
