#!/usr/bin/env python3
"""Validate the exported Nemotron streaming ONNX files against NeMo.

For every latency setting (att_context_size [70, r]) and WAV fixture:

  1. NeMo reference: CacheAwareStreamingAudioBuffer + model.conformer_stream_step,
     the streaming path of NeMo's examples/asr/asr_cache_aware_streaming script.
     pad_and_drop_preencoded=True is used so that every chunk, including the first,
     has the geometry baked into the exported graph. The encoder input and output of
     every chunk are recorded (by wrapping encoder.cache_aware_stream_step).

  2. ONNX path, numpy + onnxruntime only:
       audio -> numpy log-mel (log_mel_reference, the reference the Rust port copies)
             -> chunk windows with a 9-frame pre-encode cache (chunk_windows)
             -> cache-aware encoder session, caches carried across calls
             -> frame-synchronous greedy RNNT decode with persistent decoder state
                (greedy_decode).

Checks: mel features per chunk, encoder outputs per chunk (NeMo inputs fed to ONNX),
final transcripts (exact match and WER against the .txt reference when present).

The numpy code is the spec for the Rust port: keep it simple and commented.

Usage (after export.py):
    python -I scripts/nemotron/validate.py --onnx DIR --fixtures DIR [--settings 13 6 1 0]
"""

import argparse
import json
import re
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
import soundfile as sf
import torch

MODEL_ID = "nvidia/nemotron-speech-streaming-en-0.6b"
LEFT_CONTEXT = 70
SAMPLE_RATE = 16000
PREEMPH = 0.97
N_FFT = 512
WIN_LENGTH = 400
HOP = 160
LOG_GUARD = 2.0 ** -24
SAMPLING_FRAMES = 8  # dw_striding stride (get_sampling_frames()[1]); a chunk shorter than this ends the stream
MAX_SYMBOLS = 10
TAIL_SECONDS = 2.0  # trailing silence so the last real frames are emitted (same for both paths)


# ---------------------------------------------------------------------------
# Reference front end. This is what the Rust port must implement.
# ---------------------------------------------------------------------------

def hann_periodic_false(n: int) -> np.ndarray:
    """torch.hann_window(n, periodic=False): 0.5 - 0.5 cos(2 pi i / (n - 1))."""
    i = np.arange(n, dtype=np.float64)
    return (0.5 - 0.5 * np.cos(2.0 * np.pi * i / (n - 1))).astype(np.float32)


def hz_to_mel_slaney(f: np.ndarray) -> np.ndarray:
    """Slaney mel scale: linear below 1 kHz (3 mel per 200/3 Hz), log above."""
    f = np.asarray(f, dtype=np.float64)
    f_sp = 200.0 / 3.0
    min_log_hz = 1000.0
    min_log_mel = min_log_hz / f_sp  # 15.0
    logstep = np.log(6.4) / 27.0
    lin = f / f_sp
    log = min_log_mel + np.log(np.maximum(f, 1e-30) / min_log_hz) / logstep
    return np.where(f >= min_log_hz, log, lin)


def mel_to_hz_slaney(m: np.ndarray) -> np.ndarray:
    m = np.asarray(m, dtype=np.float64)
    f_sp = 200.0 / 3.0
    min_log_hz = 1000.0
    min_log_mel = min_log_hz / f_sp
    logstep = np.log(6.4) / 27.0
    lin = f_sp * m
    log = min_log_hz * np.exp(logstep * (m - min_log_mel))
    return np.where(m >= min_log_mel, log, lin)


def slaney_filterbank(sr: int, n_fft: int, n_mels: int, fmin: float, fmax: float) -> np.ndarray:
    """Same matrix as librosa.filters.mel(sr, n_fft, n_mels, fmin, fmax, htk=False, norm='slaney').

    Returns (n_mels, n_fft // 2 + 1). Triangular filters on the Slaney mel scale, each scaled so that
    its area is 1 (weights * 2 / (upper_edge_hz - lower_edge_hz)).
    """
    fft_freqs = np.linspace(0.0, sr / 2.0, n_fft // 2 + 1)
    mel_pts = np.linspace(hz_to_mel_slaney(fmin), hz_to_mel_slaney(fmax), n_mels + 2)
    mel_f = mel_to_hz_slaney(mel_pts)  # n_mels + 2 edge frequencies in Hz
    fdiff = np.diff(mel_f)
    ramps = mel_f[:, None] - fft_freqs[None, :]
    lower = -ramps[:-2] / fdiff[:-1, None]
    upper = ramps[2:] / fdiff[1:, None]
    weights = np.maximum(0.0, np.minimum(lower, upper))
    enorm = 2.0 / (mel_f[2:n_mels + 2] - mel_f[:n_mels])
    return weights * enorm[:, None]


def log_mel_reference(audio: np.ndarray, fb: np.ndarray, window: np.ndarray) -> np.ndarray:
    """Full-utterance log-mel, equal to NeMo's FilterbankFeatures in eval mode.

    Steps (all constants come from preprocessor.json):
      1. preemphasis          y[0] = x[0];  y[n] = x[n] - 0.97 * x[n-1]
      2. centre padding       zeros, N_FFT // 2 = 256 samples on both sides
      3. framing              frame t = samples [160 t, 160 t + 512) of the padded signal
                              n_frames = 1 + n_samples // 160
      4. window               Hann(400), zero-padded to 512 with offset (512 - 400) // 2 = 56
      5. power spectrum       |rfft(frame)|^2
      6. mel                  fb (128 x 257) @ power
      7. log                  log(x + 2^-24)
      8. length mask          frame index n_samples // 160 (the first one past the last
                              valid frame) is set to 0, as NeMo does with seq_len
    Returns float32 (n_mels, n_frames).
    """
    x = audio.astype(np.float32)
    n = x.shape[0]
    y = np.empty_like(x)
    y[0] = x[0]
    y[1:] = x[1:] - np.float32(PREEMPH) * x[:-1]
    y = np.pad(y, N_FFT // 2)
    n_frames = 1 + n // HOP
    win = np.zeros(N_FFT, dtype=np.float64)
    off = (N_FFT - WIN_LENGTH) // 2
    win[off:off + WIN_LENGTH] = window
    idx = np.arange(n_frames)[:, None] * HOP + np.arange(N_FFT)[None, :]
    spec = np.fft.rfft(y[idx].astype(np.float64) * win[None, :], n=N_FFT, axis=1)
    power = spec.real ** 2 + spec.imag ** 2  # (frames, 257)
    mel = power @ fb.T  # (frames, 128)
    logmel = np.log(mel + LOG_GUARD)
    logmel[n // HOP:] = 0.0
    return logmel.T.astype(np.float32)


def chunk_windows(mel: np.ndarray, geo: dict):
    """Yield (window, length) per encoder call, as CacheAwareStreamingAudioBuffer does.

    For chunk k, buffer_idx = k * shift. The encoder input is the 9 mel frames before
    buffer_idx (zeros before the start of the utterance) followed by the next chunk
    frames. length = clamp(n_frames - buffer_idx + 9, 0, window).
    The stream ends when fewer than SAMPLING_FRAMES new frames remain.
    """
    n = mel.shape[1]
    chunk = geo["chunk_frames"]
    shift = geo["shift_frames"]
    pre = geo["pre_encode_cache_frames"]
    buffer_idx = 0
    while buffer_idx < n:
        cur = mel[:, buffer_idx:buffer_idx + chunk]
        if cur.shape[1] < SAMPLING_FRAMES:
            break
        cache = np.zeros((mel.shape[0], pre), dtype=np.float32)
        lo = max(0, buffer_idx - pre)
        cache[:, pre - (buffer_idx - lo):] = mel[:, lo:buffer_idx]
        window = np.concatenate([cache, cur], axis=1)
        length = int(np.clip(n - buffer_idx + pre, 0, window.shape[1]))
        yield window, length
        buffer_idx += shift


# ---------------------------------------------------------------------------
# ONNX encoder and decoder wrappers
# ---------------------------------------------------------------------------

class Encoder:
    """Cache-aware encoder. Caches are batch-first: [B, 24, 70, 1024] and [B, 24, 1024, 8]."""

    def __init__(self, path: Path, n_layers: int, d_model: int, last_channel: int, last_time: int):
        self.sess = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"])
        self.shapes = (n_layers, d_model, last_channel, last_time)

    def initial_cache(self):
        n_layers, d_model, last_channel, last_time = self.shapes
        return (
            np.zeros((1, n_layers, last_channel, d_model), np.float32),
            np.zeros((1, n_layers, d_model, last_time), np.float32),
            np.zeros((1,), np.int64),
        )

    def run(self, window: np.ndarray, length: int, cache):
        ch, tm, ln = cache
        feed = {
            "audio_signal": window[None].astype(np.float32),
            "length": np.array([length], np.int64),
            "cache_last_channel": ch,
            "cache_last_time": tm,
            "cache_last_channel_len": ln,
        }
        outs, enc_len, ch2, tm2, ln2 = self.sess.run(None, feed)
        return outs, enc_len, (ch2, tm2, ln2)


class Decoder:
    """decoder_joint: RNNT prediction net (2-layer LSTM, 640) + joint. Export mode: no SOS is prepended."""

    def __init__(self, path: Path):
        self.sess = ort.InferenceSession(str(path), providers=["CPUExecutionProvider"])

    def step(self, enc_frame: np.ndarray, token: int, h: np.ndarray, c: np.ndarray):
        """enc_frame (1024,) -> logits (1025,), and the LSTM state after consuming `token`."""
        feed = {
            "encoder_outputs": enc_frame.reshape(1, -1, 1).astype(np.float32),
            "targets": np.array([[token]], np.int32),
            "target_length": np.array([1], np.int32),
            "input_states_1": h,
            "input_states_2": c,
        }
        out, _, h2, c2 = self.sess.run(None, feed)
        return out[0, 0, 0], h2, c2


class GreedyState:
    """Decoder state that persists across chunks (one per utterance)."""

    def __init__(self, blank: int, n_layers: int = 2, hidden: int = 640):
        self.blank = blank
        self.last = blank  # start-of-sequence is the blank token (zero embedding)
        self.h = np.zeros((n_layers, 1, hidden), np.float32)  # state before consuming `last`
        self.c = np.zeros((n_layers, 1, hidden), np.float32)
        self.tokens = []


def greedy_decode(dec: Decoder, frames: np.ndarray, st: GreedyState) -> None:
    """Frame-synchronous greedy RNNT. frames: (1024, T) encoder outputs for one chunk.

    Invariant: (st.last, st.h, st.c) describe the current prefix. st.h/st.c is the LSTM
    state after the prefix minus its last token, so one call decoder(targets=[last], states)
    yields the joint logits for the current prefix and the state after `last`.
    A blank advances to the next frame and keeps the prefix. A token is appended and
    becomes the new `last`. At most MAX_SYMBOLS tokens per frame.
    """
    for t in range(frames.shape[1]):
        for _ in range(MAX_SYMBOLS):
            logits, h2, c2 = dec.step(frames[:, t], st.last, st.h, st.c)
            k = int(np.argmax(logits))
            if k == st.blank:
                break
            st.tokens.append(k)
            st.last = k
            st.h, st.c = h2, c2


def detokenize(ids, vocab) -> str:
    """SentencePiece pieces -> text ('▁' is a word boundary)."""
    pieces = [vocab[i] for i in ids]
    return " ".join("".join(pieces).replace("▁", " ").split())


# ---------------------------------------------------------------------------
# NeMo reference
# ---------------------------------------------------------------------------

def nemo_reference(model, audio: np.ndarray, geo: dict, right: int):
    """Run NeMo's cache-aware streaming path and record every encoder call."""
    from nemo.collections.asr.parts.utils.streaming_utils import CacheAwareStreamingAudioBuffer

    enc = model.encoder
    enc.set_default_att_context_size([LEFT_CONTEXT, right])
    buf = CacheAwareStreamingAudioBuffer(model, online_normalization=False, pad_and_drop_preencoded=True)
    buf.append_audio(audio)
    nemo_feats = buf.buffer[0].detach().cpu().numpy()  # (128, n_frames), whole-utterance features

    records = []
    original = enc.cache_aware_stream_step

    def recorder(**kw):
        # Caches are not kept (about 7 MB per chunk); encoder_check rebuilds its own cache chain.
        out = original(**kw)
        records.append({
            "in": kw["processed_signal"].detach().cpu().numpy(),
            "in_len": int(kw["processed_signal_length"].reshape(-1)[0]),
            "enc": out[0].detach().cpu().numpy(),
            "enc_len": int(out[1].reshape(-1)[0]),
        })
        return out

    ch, tm, ln = enc.get_initial_cache_state(batch_size=1)
    prev = None
    hyps = None
    enc.cache_aware_stream_step = recorder
    try:
        with torch.no_grad():
            for chunk, lens in buf:
                keep_all = buf.is_buffer_empty()
                res = model.conformer_stream_step(
                    processed_signal=chunk,
                    processed_signal_length=lens,
                    cache_last_channel=ch,
                    cache_last_time=tm,
                    cache_last_channel_len=ln,
                    keep_all_outputs=keep_all,
                    previous_hypotheses=prev,
                    previous_pred_out=None,
                    drop_extra_pre_encoded=geo["drop_extra_pre_encoded"],
                    return_transcription=True,
                )
                prev = res[5]
                ch, tm, ln = res[2], res[3], res[4]
                hyps = res[5]
    finally:
        enc.__dict__.pop("cache_aware_stream_step", None)

    ids = hyps[0].y_sequence
    ids = ids.tolist() if hasattr(ids, "tolist") else list(ids)
    text = model.tokenizer.ids_to_text(ids)
    return {"text": " ".join(text.split()), "ids": ids, "feats": nemo_feats, "records": records}


# ---------------------------------------------------------------------------
# ONNX run and comparison
# ---------------------------------------------------------------------------

def onnx_run(enc: Encoder, dec: Decoder, mel: np.ndarray, geo: dict, vocab: list, blank: int):
    st = GreedyState(blank)
    cache = enc.initial_cache()
    windows = []
    enc_ms = []
    dec_ms = []
    enc_outputs = []
    for window, length in chunk_windows(mel, geo):
        windows.append(window)
        t0 = time.perf_counter()
        outs, enc_len, cache = enc.run(window, length, cache)
        t1 = time.perf_counter()
        n_valid = min(int(enc_len[0]), outs.shape[2])
        frames = outs[0, :, :n_valid]
        enc_outputs.append(frames)
        greedy_decode(dec, frames, st)
        t2 = time.perf_counter()
        enc_ms.append((t1 - t0) * 1e3)
        dec_ms.append((t2 - t1) * 1e3)
    return {
        "text": detokenize(st.tokens, vocab),
        "ids": st.tokens,
        "windows": windows,
        "enc_outputs": enc_outputs,
        "enc_ms": enc_ms,
        "dec_ms": dec_ms,
    }


def encoder_check(enc: Encoder, records: list):
    """Feed NeMo's exact per-chunk inputs to ONNX, carrying ONNX's own caches, and compare outputs.

    Both chains start from zero caches and see identical inputs, so their caches stay equal
    if the export is correct. Any cache bug shows up as a growing output difference.
    """
    cache = enc.initial_cache()
    max_abs = 0.0
    max_rel = 0.0
    max_len_mismatch = 0
    for rec in records:
        outs, enc_len, cache = enc.run(rec["in"][0], rec["in_len"], cache)
        n = min(int(enc_len[0]), outs.shape[2], rec["enc"].shape[2])
        max_len_mismatch += int(int(enc_len[0]) != rec["enc_len"])
        if n:
            ref = rec["enc"][0, :, :n]
            diff = float(np.abs(outs[0, :, :n] - ref).max())
            max_abs = max(max_abs, diff)
            max_rel = max(max_rel, diff / max(float(np.abs(ref).max()), 1e-6))
    return max_abs, max_rel, max_len_mismatch


def wer(ref: str, hyp: str) -> float:
    def norm(s):
        s = s.lower().replace("’", "'")
        s = re.sub(r"[^a-z' ]+", " ", s)
        return s.split()

    r, h = norm(ref), norm(hyp)
    if not r:
        return float("nan")
    d = list(range(len(h) + 1))
    for i in range(1, len(r) + 1):
        prev, d[0] = d[0], i
        for j in range(1, len(h) + 1):
            cur = d[j]
            d[j] = min(d[j] + 1, d[j - 1] + 1, prev + (r[i - 1] != h[j - 1]))
            prev = cur
    return d[len(h)] / len(r)


def load_audio(path: Path) -> np.ndarray:
    audio, sr = sf.read(str(path), dtype="float32", always_2d=False)
    if audio.ndim > 1:
        audio = audio.mean(axis=1)
    if sr != SAMPLE_RATE:
        raise SystemExit(f"{path}: expected {SAMPLE_RATE} Hz, got {sr}")
    return audio


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--onnx", required=True, help="export directory from export.py")
    ap.add_argument("--fixtures", required=True, help="directory with *.wav (16 kHz) and optional *.txt refs")
    ap.add_argument("--settings", type=int, nargs="+", default=[13, 6, 1, 0])
    ap.add_argument("--precisions", nargs="+", default=["fp32", "int8"])
    ap.add_argument("--max-files", type=int, default=0)
    ap.add_argument("--report", default=None, help="write full results as JSON here")
    args = ap.parse_args()

    root = Path(args.onnx).resolve()
    streaming = json.loads((root / "streaming.json").read_text())
    prep = json.loads((root / "preprocessor.json").read_text())
    vocab = (root / "vocab.txt").read_text(encoding="utf-8").split("\n")[:-1]
    blank = streaming["decoder"]["blank_id"]
    assert len(vocab) == blank + 1 and vocab[blank] == "<blk>"

    fb = np.asarray(prep["mel_filterbank"], dtype=np.float64)
    window = hann_periodic_false(WIN_LENGTH)
    fb_check = slaney_filterbank(SAMPLE_RATE, N_FFT, prep["n_mels"], 0.0, SAMPLE_RATE / 2)
    fb_err = float(np.abs(fb_check - fb).max())
    print(f"filterbank: numpy slaney vs NeMo matrix max abs diff {fb_err:.2e}", flush=True)
    assert fb_err < 1e-6

    wavs = sorted(Path(args.fixtures).glob("*.wav"))
    if args.max_files:
        wavs = wavs[: args.max_files]
    if not wavs:
        raise SystemExit(f"no .wav files in {args.fixtures}")
    audios = {}
    for w in wavs:
        a = load_audio(w)
        audios[w] = np.concatenate([a, np.zeros(int(TAIL_SECONDS * SAMPLE_RATE), np.float32)])
    refs = {w: (w.with_suffix(".txt").read_text().strip() if w.with_suffix(".txt").exists() else None) for w in wavs}

    from nemo.collections.asr.models import ASRModel

    torch.set_num_threads(4)
    model = ASRModel.from_pretrained(model_name=MODEL_ID, map_location="cpu")
    model.eval()
    results = []

    for right in args.settings:
        geo = None
        for s in streaming["settings"].values():
            if s["att_context_size"] == [LEFT_CONTEXT, right]:
                geo = s
        assert geo is not None, f"no setting for right context {right}"
        ms = geo["chunk_ms"]
        print(f"\n=== {ms} ms (att_context_size [{LEFT_CONTEXT}, {right}]) ===", flush=True)

        nemo_out = {}
        for w in wavs:
            t0 = time.perf_counter()
            nemo_out[w] = nemo_reference(model, audios[w], geo, right)
            dt = time.perf_counter() - t0
            print(f"  nemo {w.name}: {dt:.1f}s  {nemo_out[w]['text'][:90]!r}", flush=True)

        for prec in args.precisions:
            d = root / prec
            enc = Encoder(d / geo["encoder_file"], geo["n_layers"], geo["d_model"],
                          geo["last_channel_cache_size"], geo["last_time_cache_size"])
            dec = Decoder(d / streaming["decoder"]["file"])
            for w in wavs:
                ref = nemo_out[w]
                mel = log_mel_reference(audios[w], fb, window)
                feat_err = max_abs_diff_windows(ref["records"], chunk_windows_list(mel, geo))
                full_feat_err = float(np.abs(mel - ref["feats"]).max()) if mel.shape == ref["feats"].shape else float("nan")
                enc_err, enc_rel, len_mismatch = encoder_check(enc, ref["records"])
                out = onnx_run(enc, dec, mel, geo, vocab, blank)
                # Keep the chunk count honest: NeMo and ONNX should see the same number of calls.
                n_calls_match = len(out["windows"]) == len(ref["records"])
                enc_ms = np.array(out["enc_ms"])
                rec = {
                    "ms": ms, "right": right, "precision": prec, "file": w.name,
                    "audio_s": round(len(audios[w]) / SAMPLE_RATE - TAIL_SECONDS, 2),
                    "nemo_text": ref["text"], "onnx_text": out["text"],
                    "text_match": ref["text"] == out["text"],
                    "ids_match": ref["ids"] == out["ids"],
                    "n_chunks_nemo": len(ref["records"]), "n_chunks_onnx": len(out["windows"]),
                    "chunk_count_match": n_calls_match,
                    "mel_max_abs_diff_full": full_feat_err,
                    "window_max_abs_diff": feat_err,
                    "encoder_max_abs_diff_vs_nemo": enc_err,
                    "encoder_max_rel_diff_vs_nemo": enc_rel,
                    "encoder_length_mismatch_chunks": len_mismatch,
                    "encoder_ms_mean": float(enc_ms.mean()) if enc_ms.size else None,
                    "encoder_ms_p50": float(np.median(enc_ms)) if enc_ms.size else None,
                    "encoder_ms_max": float(enc_ms.max()) if enc_ms.size else None,
                    "decoder_ms_mean": float(np.mean(out["dec_ms"])) if out["dec_ms"] else None,
                    "wer_nemo": wer(refs[w], ref["text"]) if refs[w] else None,
                    "wer_onnx": wer(refs[w], out["text"]) if refs[w] else None,
                    "has_upper": bool(re.search(r"[A-Z]", ref["text"])),
                    "has_punct": bool(re.search(r"[.,?!]", ref["text"])),
                }
                results.append(rec)
                print(f"  [{prec}] {w.name}: match={rec['text_match']} enc_diff={enc_err:.2e} "
                      f"len_mismatch={len_mismatch} win_diff={feat_err:.2e} "
                      f"enc_ms/chunk={rec['encoder_ms_mean']:.0f} "
                      f"wer nemo={rec['wer_nemo']} onnx={rec['wer_onnx']}", flush=True)
                if not rec["text_match"]:
                    print(f"    nemo: {ref['text']}\n    onnx: {out['text']}", flush=True)
            del enc, dec

    print("\n=== summary ===")
    print(f"{'ms':>5} {'prec':>5} {'file':<28} {'match':>5} {'enc_diff':>9} {'win_diff':>9} "
          f"{'chunks':>6} {'wer_nemo':>8} {'wer_onnx':>8} {'enc_ms':>7}")
    for r in results:
        wn = "-" if r["wer_nemo"] is None else f"{r['wer_nemo']:.3f}"
        wo = "-" if r["wer_onnx"] is None else f"{r['wer_onnx']:.3f}"
        print(f"{r['ms']:>5} {r['precision']:>5} {r['file']:<28} {str(r['text_match']):>5} "
              f"{r['encoder_max_abs_diff_vs_nemo']:>9.2e} {r['window_max_abs_diff']:>9.2e} "
              f"{r['n_chunks_onnx']:>6} {wn:>8} {wo:>8} {r['encoder_ms_mean']:>7.0f}")
    if args.report:
        Path(args.report).write_text(json.dumps(results, indent=1, default=str) + "\n")

    # Gate (used by export-nemotron.yml): every setting, precision and fixture must give the
    # same transcript as NeMo, with the same number of encoder calls, and NeMo's transcript
    # must not be empty (two empty transcripts would otherwise pass).
    bad = [r for r in results if not (r["text_match"] and r["chunk_count_match"] and r["nemo_text"])]
    for r in bad:
        print(f"FAIL {r['ms']} ms [{r['precision']}] {r['file']}: text_match={r['text_match']} "
              f"chunks nemo={r['n_chunks_nemo']} onnx={r['n_chunks_onnx']}", flush=True)
    if not results or bad:
        raise SystemExit(1)
    print(f"PASS: {len(results)} transcripts identical to NeMo", flush=True)


def chunk_windows_list(mel, geo):
    return [w for w, _ in chunk_windows(mel, geo)]


def max_abs_diff_windows(records: list, windows: list) -> float:
    """Largest feature difference between NeMo's chunk inputs and ours; inf on a shape mismatch."""
    if len(records) != len(windows):
        return float("inf")
    worst = 0.0
    for rec, wnd in zip(records, windows):
        a = rec["in"][0]
        if a.shape != wnd.shape:
            return float("inf")
        worst = max(worst, float(np.abs(a - wnd).max()))
    return worst


if __name__ == "__main__":
    main()
