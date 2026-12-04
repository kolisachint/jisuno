# Mirrored model files

Two GitHub releases republish model files for `jisuno`. Both are fallbacks for
networks that cannot reach huggingface.co. `jisuno setup` tries the upstream
source first and only falls back to the release on failure.

- `models-v1`: unmodified copies of the Parakeet TDT files (see below). Populated
  by `.github/workflows/mirror-models.yml` (manual run, `workflow_dispatch`).
- `models-nemotron-v1`: int8 ONNX export of the Nemotron streaming model, plus the
  NVIDIA licence text. Populated by `.github/workflows/export-nemotron.yml`
  (manual run). See the Nemotron section.

Neither release is kept continuously in sync with upstream. Re-run the workflow
manually when upstream files change.

## Sources and licenses

- **parakeet-tdt-0.6b-v3-int8**: [PalatineVision/parakeet-tdt-0.6b-v3-onnx](https://huggingface.co/PalatineVision/parakeet-tdt-0.6b-v3-onnx),
  an ONNX export of NVIDIA's Parakeet-TDT weights. License: CC-BY-4.0.
- **parakeet-tdt-0.6b-v2-int8**: [istupakov/parakeet-tdt-0.6b-v2-onnx](https://huggingface.co/istupakov/parakeet-tdt-0.6b-v2-onnx),
  an ONNX export of NVIDIA's Parakeet-TDT weights. License: CC-BY-4.0.

Parakeet files are redistributed unmodified, with attribution to the original
repositories above, per each license's terms.

## Nemotron speech streaming (`models-nemotron-v1`)

- **Source**: [nvidia/nemotron-speech-streaming-en-0.6b](https://huggingface.co/nvidia/nemotron-speech-streaming-en-0.6b),
  a cache-aware FastConformer RNNT model.
- **Conversion**: exported to ONNX by `scripts/nemotron/export.py` (NeMo 3.0.0,
  ONNX Runtime quantisation). One encoder graph per latency (80, 160, 560, 1120 ms)
  and one decoder/joint graph. The int8 files apply dynamic QInt8 weight
  quantisation to MatMul and Gemm ops (per-channel scales). Apart from the ONNX
  conversion, that quantisation is the only change to the weights.
- **Licence**: [NVIDIA Open Model License](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/).
  Required notice:

  > Licensed by NVIDIA Corporation under the NVIDIA Open Model License

  A copy of the Agreement must accompany redistributed copies. The release
  attaches it as `NVIDIA-Open-Model-License.txt`.
  **Owner must add the verbatim Agreement text before running the workflow**:
  commit it as `scripts/nemotron/NVIDIA-Open-Model-License.txt`. The export
  workflow stops early if the file is missing.
- **Assets**: `nemotron-en-0.6b-<file>` for each int8 file, `vocab.txt`,
  `preprocessor.json`, `streaming.json`. Hashes are listed in
  `scripts/nemotron/expected-int8.sha256`.

Users who do not want to use the mirror can run the export themselves
(`scripts/nemotron/README.md`) and install the output with
`jisuno models import <id> <dir>`.

## Parakeet mirror workflow

`.github/workflows/mirror-models.yml` downloads the Parakeet files from
huggingface.co and publishes them to `models-v1`. Run it once from the Actions
tab (Mirror models, Run workflow). Afterwards the release should hold 8 assets
(4 files each for parakeet-tdt-0.6b-v3-int8 and parakeet-tdt-0.6b-v2-int8).
