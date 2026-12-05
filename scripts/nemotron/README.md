# Nemotron streaming ASR: ONNX export and validation

Spike scripts for `nvidia/nemotron-speech-streaming-en-0.6b` (cache-aware FastConformer
encoder + RNNT decoder, from NeMo). They export the model to ONNX with encoder cache
tensors and check the exported files against NeMo's own streaming path. Nothing here is
part of the Rust build.

- `export.py`: NeMo checkpoint -> ONNX (fp32 and int8), `preprocessor.json`, `vocab.txt`,
  `streaming.json`, `manifest.json`.
- `validate.py`: NeMo streaming reference vs a numpy + onnxruntime streaming loop, per
  latency setting and WAV fixture. The numpy code is the reference for the Rust port.
- `requirements.txt`: exact pins.

## Setup

Linux x86_64, Python 3.11 (NeMo 3.0.0 supports 3.10+; 3.11 was used). CPU only.
Roughly 3 GB of disk for the HF checkpoint, about 8 GB for the fp32 export, 4 GB for int8,
and at least 12 GB RAM while exporting.

```bash
python3.11 -m venv .venv-nemotron
. .venv-nemotron/bin/activate
pip install --upgrade pip
pip install torch==2.9.1+cpu --index-url https://download.pytorch.org/whl/cpu
pip install -r scripts/nemotron/requirements.txt
```

## Export

```bash
python -I scripts/nemotron/export.py --out DIR
```

Options: `--settings 13 6 1 0` (default; right-context values, chunk = (r+1) x 80 ms),
`--skip-int8`, `--per-tensor` (int8 with per-tensor weight scales instead of per-channel).

Output (`DIR`):

```
fp32/encoder_{1120,560,160,80}ms.onnx   4 small graphs (~42 MB each)
fp32/encoder.onnx.data                  weights shared by all four graphs (2.4 GB)
fp32/decoder_joint.onnx                 RNNT prediction net + joint, 36 MB
int8/encoder_{...}ms.onnx              QInt8 MatMul/Gemm weights, ~44 MB graphs
int8/encoder.int8.onnx.data            shared int8 weights (0.84 GB)
int8/decoder_joint.onnx                QInt8 MatMul/Gemm (31 MB)
preprocessor.json  vocab.txt  streaming.json  manifest.json
```

The four encoder graphs of a precision share one external-data file. `export.py` checks
that the weights are byte-identical across settings and that onnxruntime returns
bit-identical outputs for the shared-file graphs. The `.onnx.data` path is relative to
the graph's directory, so keep each graph next to its data file.

The encoder is exported once per latency setting because NeMo bakes the attention context
into the graph. Run `validate.py` after export.

## Validate

```bash
python -I scripts/nemotron/validate.py --onnx DIR --fixtures FIXTURE_DIR \
    [--settings 13 6 1 0] [--precisions fp32 int8] [--report out.json]
```

`FIXTURE_DIR` holds 16 kHz mono `*.wav` files and optional `*.txt` references. The script
prints, per setting and file: whether the ONNX transcript equals NeMo's, encoder output
difference, log-mel window difference, WER against the reference, and per-chunk encoder time.

Pass criterion (exit 0): for every setting, precision and fixture, the ONNX transcript equals
NeMo's exactly, both sides make the same number of encoder calls, and NeMo's transcript is
non-empty. Anything else prints `FAIL` lines and exits 1. WER is informational and does not gate.

## Release workflow

`.github/workflows/export-nemotron.yml` (manual run) repeats the export on a GitHub
runner (CPU torch, Python 3.11, pins from `requirements.txt`), compares the int8
artifacts plus `vocab.txt`, `preprocessor.json` and `streaming.json` with
`expected-int8.sha256`, and only then publishes them to the `models-nemotron-v1`
release as `nemotron-<file>`. A mismatch stops the job with a diff and nothing is
uploaded. After the hash check the job synthesises two clips with espeak-ng and runs
`validate.py --precisions int8` on all four settings; a transcript that differs from NeMo's
also stops the job before anything is staged or uploaded. The job also needs `scripts/nemotron/NVIDIA-Open-Model-License.txt` (the
verbatim licence text, see `MODELS_NOTICE.md`).

If the export is changed on purpose, regenerate `expected-int8.sha256` from the new
output (`cd OUT && sha256sum int8/* vocab.txt preprocessor.json streaming.json`, keeping
only the 9 listed files) and commit it with the change.

The four int8 encoder hashes were re-pinned on 2026-12-05 to the export made by CI. Three
runs of the workflow (47521230465 unseeded; 47525591021 and 47525597869 seeded) gave identical graphs, so the export is reproducible on the runner. The
earlier pins came from a local environment that was not recorded and could not be
reproduced. The graph sizes did not change (44,532,672 bytes each).

## Notes

- The first run downloads the checkpoint into the HF cache (`from_pretrained`).
- `export.py` and `validate.py` run NeMo and onnxruntime on the checkpoint. Run them with
  `python -I` as above, and do not run them from inside an untrusted directory.
- The TorchScript exporter writes one file per weight tensor. `export.py` stages each
  setting in `OUT/.stage` (one data file each), then repacks them into one shared file per
  precision and deletes the staging directory.
