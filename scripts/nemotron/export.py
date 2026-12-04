#!/usr/bin/env python3
"""Export nvidia/nemotron-speech-streaming-en-0.6b to ONNX with cache-aware streaming.

The checkpoint is a NeMo cache-aware FastConformer-RNNT (24 layers, d_model 1024,
8x dw-striding subsampling, 128 mel bins, 1024 SentencePiece tokens + blank).

Output layout under --out:

  fp32/encoder_<ms>ms.onnx      cache-aware encoder, one graph per latency setting
  fp32/decoder_joint.onnx       RNNT prediction net (LSTM) + joint, shared by all settings
  int8/<same names>             dynamic-quantized (QInt8 weights) copies of the above
  preprocessor.json             log-mel front end: every constant the runtime needs
  vocab.txt                     one token per line, index order, blank (<blk>) last
  streaming.json                per-setting chunking geometry and cache shapes
  manifest.json                 file sizes, sha256 and ONNX I/O specs

Why one encoder graph per setting: NeMo bakes the attention context into the traced
graph (att_context_size builds the masks, streaming_cfg.valid_out_len and
drop_extra_pre_encoded are Python ints that become constants). The decoder graph
does not depend on the setting, so it is exported once.

Usage (from the venv described in README.md):

    python -I scripts/nemotron/export.py --out DIR [--settings 13 6 1 0] [--skip-int8]
"""

import argparse
import hashlib
import json
import platform
import shutil
import time
from pathlib import Path

import numpy as np
import onnx
import onnxruntime
import torch
from onnxruntime.quantization import QuantType, quantize_dynamic
from omegaconf import OmegaConf

import nemo
from nemo.collections.asr.models import ASRModel
from nemo.collections.asr.modules.rnnt import RNNTDecoderJoint

MODEL_ID = "nvidia/nemotron-speech-streaming-en-0.6b"
LEFT_CONTEXT = 70  # att_context_size[0], in encoder frames (80 ms each)
ALL_RIGHT_CONTEXTS = [13, 6, 1, 0]  # att_context_size[1]; chunk = (right + 1) * 80 ms
ONNX_OPSET = 17  # NeMo's Exportable default
BLANK_TOKEN = "<blk>"


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def onnx_io_specs(path: Path) -> dict:
    """Read input/output names, dtypes and shapes without loading external weights."""
    m = onnx.load(str(path), load_external_data=False)

    def spec(v):
        tt = v.type.tensor_type
        dims = []
        for d in tt.shape.dim:
            dims.append("dynamic" if d.dim_param else int(d.dim_value))
        return {"name": v.name, "dtype": onnx.TensorProto.DataType.Name(tt.elem_type), "shape": dims}

    return {"inputs": [spec(v) for v in m.graph.input], "outputs": [spec(v) for v in m.graph.output]}


def write_preprocessor(model, out: Path) -> None:
    """Dump the NeMo preprocessor config plus the exact mel filterbank matrix."""
    cfg = OmegaConf.to_container(model.cfg.preprocessor, resolve=True)
    feat = model.preprocessor.featurizer
    fb = feat.fb[0].detach().cpu().numpy().astype(np.float64)  # (n_mels, n_fft//2+1)
    data = {
        "source": f"{MODEL_ID} model_config.yaml preprocessor (NeMo {nemo.__version__})",
        "sample_rate": int(cfg["sample_rate"]),
        "n_mels": int(cfg["features"]),
        "n_fft": int(feat.n_fft),
        "win_length": int(feat.win_length),
        "hop_length": int(feat.hop_length),
        "window": {"type": "hann", "periodic": False, "length": int(feat.win_length),
                   "note": "torch.hann_window(win_length, periodic=False), zero-padded to n_fft centred"},
        "stft": {"center": True, "pad_mode": "constant", "pad_samples": int(feat.n_fft) // 2},
        "preemph": float(feat.preemph),
        "mag_power": float(feat.mag_power),
        "power_spectrum": "re^2 + im^2 of rfft(frame)",
        "mel": {"scale": "slaney", "lowfreq": 0.0, "highfreq": float(feat.sample_rate) / 2,
                "norm": "slaney", "note": "librosa.filters.mel(sr, n_fft, n_mels, fmin, fmax, norm='slaney')"},
        "log": True,
        "log_zero_guard": {"type": "add", "value": float(feat.log_zero_guard_value)},
        "normalize": "none (config value NA)",
        "dither_at_inference": 0.0,
        "pad_to": 0,
        "frame_splicing": 1,
        "frame_count": "n_frames = 1 + n_samples // hop_length",
        "last_frame_zeroed": "frame index n_samples // hop_length is set to 0 (NeMo seq_len mask)",
        "mel_filterbank": fb.tolist(),
        "mel_filterbank_shape": list(fb.shape),
    }
    (out / "preprocessor.json").write_text(json.dumps(data, indent=1) + "\n")


def write_vocab(model, out: Path) -> int:
    vocab_size = int(model.tokenizer.vocab_size)
    tokens = list(model.tokenizer.ids_to_tokens(list(range(vocab_size))))
    assert len(tokens) == vocab_size, (len(tokens), vocab_size)
    blank_id = int(model.decoder.blank_idx)
    assert blank_id == vocab_size, "blank must be the last index (NeMo blank_as_pad)"
    tokens.append(BLANK_TOKEN)
    assert all("\n" not in t for t in tokens)
    (out / "vocab.txt").write_text("\n".join(tokens) + "\n", encoding="utf-8")
    return blank_id


def consolidate(src: Path, dst: Path, external: bool) -> None:
    """Re-save an ONNX graph so that all large tensors live in one '<dst>.data' file.

    The TorchScript exporter writes one file per weight tensor. Several settings
    export into the same directory, so those per-tensor names would collide.
    Packing everything into one sidecar file per graph avoids that.
    """
    model = onnx.load(str(src), load_external_data=True)
    for p in (dst, dst.with_name(dst.name + ".data")):
        if p.exists():
            p.unlink()
    onnx.save_model(
        model,
        str(dst),
        save_as_external_data=external,
        all_tensors_to_one_file=True,
        location=dst.name + ".data" if external else None,
        size_threshold=1024,
    )


def export_to_file(export_fn, dst: Path, external: bool) -> None:
    """Run export_fn(tmp_graph) in a private temp dir, then consolidate into dst."""
    tmp = dst.parent / f".tmp-{dst.stem}"
    if tmp.exists():
        shutil.rmtree(tmp)
    tmp.mkdir(parents=True)
    try:
        export_fn(tmp / "model.onnx")
        consolidate(tmp / "model.onnx", dst, external=external)
    finally:
        shutil.rmtree(tmp)


def export_encoder(model, right: int, path: Path) -> dict:
    """Export the cache-aware encoder for one att_context_size and return its geometry."""
    enc = model.encoder
    enc.set_default_att_context_size([LEFT_CONTEXT, right])  # also rebuilds streaming_cfg
    sc = enc.streaming_cfg
    chunk = sc.chunk_size
    shift = sc.shift_size
    pre_cache = sc.pre_encode_cache_size
    assert isinstance(chunk, list) and isinstance(pre_cache, list), "expected dw_striding causal pre-encode"
    # NeMo streaming with pad_and_drop_preencoded: the first chunk is padded with
    # pre_cache[1] zero frames and every chunk uses the [1] entries. This is the only
    # convention the baked graph supports (drop_extra_pre_encoded is always applied).
    chunk_frames, shift_frames, pre_frames = chunk[1], shift[1], pre_cache[1]
    assert shift_frames == chunk_frames, "non-overlapping chunks expected"

    t0 = time.time()
    export_to_file(
        lambda tmp_graph: enc.export(str(tmp_graph), onnx_opset_version=ONNX_OPSET,
                                     do_constant_folding=True, check_trace=False),
        path,
        external=True,
    )
    print(f"  encoder r={right}: exported in {time.time() - t0:.0f}s -> {path.name}", flush=True)

    return {
        "att_context_size": [LEFT_CONTEXT, right],
        "chunk_ms": (right + 1) * 80,
        "chunk_frames": int(chunk_frames),
        "shift_frames": int(shift_frames),
        "pre_encode_cache_frames": int(pre_frames),
        "window_frames": int(chunk_frames + pre_frames),
        "first_chunk_zero_pad_frames": int(pre_frames),
        "subsampling_factor": int(enc.subsampling_factor),
        "drop_extra_pre_encoded": int(sc.drop_extra_pre_encoded),
        "valid_out_frames": int(sc.valid_out_len),
        "cache_drop_size": int(sc.cache_drop_size),
        "last_channel_cache_size": int(sc.last_channel_cache_size),
        "last_time_cache_size": int(enc.conv_context_size[0]),
        "n_layers": int(enc.n_layers),
        "d_model": int(enc.d_model),
    }


def export_decoder(model, path: Path) -> None:
    dj = RNNTDecoderJoint(model.decoder, model.joint)
    t0 = time.time()
    export_to_file(
        lambda tmp_graph: dj.export(str(tmp_graph), onnx_opset_version=ONNX_OPSET,
                                    do_constant_folding=True, check_trace=False),
        path,
        external=False,  # ~35 MB, keep it a single file
    )
    print(f"  decoder_joint: exported in {time.time() - t0:.0f}s -> {path.name}", flush=True)


def quantize(src: Path, dst: Path, per_channel: bool) -> None:
    t0 = time.time()
    export_to_file(
        lambda tmp_graph: quantize_dynamic(
            model_input=str(src),
            model_output=str(tmp_graph),
            weight_type=QuantType.QInt8,
            op_types_to_quantize=["MatMul", "Gemm"],
            per_channel=per_channel,
            use_external_data_format=True,
        ),
        dst,
        external=dst.name.startswith("encoder"),
    )
    print(f"  quantized {src.name} -> int8 in {time.time() - t0:.0f}s", flush=True)


def artifact_entry(path: Path) -> dict:
    files = [path] + ([path.with_name(path.name + ".data")] if path.with_name(path.name + ".data").exists() else [])
    total = sum(f.stat().st_size for f in files)
    return {
        "file": path.name,
        "bytes_total": total,
        "sha256": sha256_file(path) if not any(f.name.endswith(".data") for f in files) else None,
        "external_data": [f.name for f in files[1:]],
        "external_data_sha256": {f.name: sha256_file(f) for f in files[1:]},
        "io": onnx_io_specs(path),
    }


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, help="output directory (created)")
    ap.add_argument("--settings", type=int, nargs="+", default=ALL_RIGHT_CONTEXTS,
                    help="right-context values to export (default: 13 6 1 0)")
    ap.add_argument("--skip-int8", action="store_true", help="do not write int8/ variants")
    ap.add_argument("--per-tensor", action="store_true",
                    help="int8 with per-tensor weight scales instead of per-channel")
    args = ap.parse_args()

    for r in args.settings:
        if r not in ALL_RIGHT_CONTEXTS:
            raise SystemExit(f"--settings: {r} is not one of {ALL_RIGHT_CONTEXTS}")

    out = Path(args.out).resolve()
    fp32_dir = out / "fp32"
    int8_dir = out / "int8"
    fp32_dir.mkdir(parents=True, exist_ok=True)
    if not args.skip_int8:
        int8_dir.mkdir(parents=True, exist_ok=True)

    print(f"nemo {nemo.__version__} torch {torch.__version__} onnx {onnx.__version__} "
          f"onnxruntime {onnxruntime.__version__} python {platform.python_version()}", flush=True)
    torch.set_num_threads(4)

    t0 = time.time()
    model = ASRModel.from_pretrained(model_name=MODEL_ID, map_location="cpu")
    model.eval()
    model.to("cpu")
    model.set_export_config({"cache_support": "True"})
    print(f"loaded {MODEL_ID} in {time.time() - t0:.0f}s ({type(model).__name__})", flush=True)

    write_preprocessor(model, out)
    blank_id = write_vocab(model, out)

    geometry = {}
    for r in args.settings:
        ms = (r + 1) * 80
        path = fp32_dir / f"encoder_{ms}ms.onnx"
        geometry[r] = export_encoder(model, r, path)
        geometry[r]["encoder_file"] = f"encoder_{ms}ms.onnx"

    decoder_path = fp32_dir / "decoder_joint.onnx"
    export_decoder(model, decoder_path)

    artifacts = {"fp32": {}, "int8": {}}
    fp32_files = [fp32_dir / g["encoder_file"] for g in geometry.values()] + [decoder_path]
    if not args.skip_int8:
        for src in fp32_files:
            dst = int8_dir / src.name
            quantize(src, dst, per_channel=not args.per_tensor)
    for src in fp32_files:
        artifacts["fp32"][src.name] = artifact_entry(src)
        print(f"  sha256 fp32/{src.name} {artifacts['fp32'][src.name]['sha256']}", flush=True)
    if not args.skip_int8:
        for src in fp32_files:
            dst = int8_dir / src.name
            artifacts["int8"][dst.name] = artifact_entry(dst)
            print(f"  sha256 int8/{dst.name} {artifacts['int8'][dst.name]['sha256']}", flush=True)

    streaming = {
        "model": MODEL_ID,
        "nemo_version": nemo.__version__,
        "frame_ms": 10,
        "encoder_frame_ms": 80,
        "input_layout": "audio_signal is [B, n_mels, T] float32 (log-mel, see preprocessor.json)",
        "first_chunk": "prepend pre_encode_cache_frames zero mel frames, then chunk_frames mel frames",
        "chunk_window": "for chunk k: mel[k*shift - pre_cache : k*shift + chunk] (out-of-range = 0)",
        "length_rule": "length_k = clamp(n_mel_frames - k*shift + pre_encode_cache_frames, 0, window_frames)",
        "tail": "feed trailing silence so that the final frames are emitted; the last chunk may be partial",
        "encoder_outputs": "outputs [B, d_model, valid_out_frames] truncated to encoded_lengths",
        "cache_shapes": {
            "cache_last_channel": "[B, n_layers, last_channel_cache_size, d_model] (zeros initially)",
            "cache_last_time": "[B, n_layers, d_model, last_time_cache_size] (zeros initially)",
            "cache_last_channel_len": "[B] int64 (zeros initially)",
        },
        "decoder": {
            "file": "decoder_joint.onnx",
            "blank_id": blank_id,
            "vocab_size_without_blank": blank_id,
            "start_token": blank_id,
            "state_shape": "[2, B, 640] for input_states_1 (h) and input_states_2 (c)",
            "max_symbols_per_step": 10,
            "algorithm": "frame-synchronous greedy: for each encoder frame, emit up to max_symbols tokens; "
                         "a non-blank token updates the decoder via decoder_joint(targets=[token]); "
                         "blank advances to the next frame and keeps the decoder state",
        },
        "settings": {f"{g['chunk_ms']}ms": g for _, g in sorted(geometry.items(), key=lambda kv: -kv[0])},
    }
    (out / "streaming.json").write_text(json.dumps(streaming, indent=2) + "\n")

    manifest = {"nemo": nemo.__version__, "torch": torch.__version__, "onnx": onnx.__version__,
                "onnxruntime": onnxruntime.__version__, "artifacts": artifacts,
                "quantization": "onnxruntime quantize_dynamic, QInt8 weights, MatMul+Gemm, "
                                 + ("per-tensor" if args.per_tensor else "per-channel")}
    (out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(f"done in {time.time() - t0:.0f}s -> {out}", flush=True)


if __name__ == "__main__":
    main()
