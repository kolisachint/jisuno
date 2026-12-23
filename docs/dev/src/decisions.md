# Decisions

The design record is in [`docs/design/`](../../design/README.md). The decisions log is `jisuno.md`
[§10](../../design/jisuno.md#10-decisions-log), and a later round wins over an earlier one.

**The one to know first is round 11 (2026-12-23): Jisuno is a dictation tool.** Voice commands, the command key,
`jisuno control`, hands-free mode and pause are gone. Read every earlier round with that in mind. The other rules
that still shape the code:

| Decision | Round |
|---|---|
| Files are the settings; Settings is a view of them. | 1, 3 |
| The model runs in a helper process, so unloading frees its memory. Warm memory target < 1.2 GB. | 9 |
| Parakeet splits at pauses; Nemotron streams. Nemotron is the app's default. | 9, 2026-12-12 |
| Logs hold no speech text unless `JISUNO_LOG_TEXT=1`. Debug hooks only in `dev` builds. | 9 |
| Linux means Hyprland on Wayland. Its binds run `jisuno ctl`; the app reads no global keys. | 7 |
| macOS system fonts, nothing bundled. | 6 |
| Nothing is asked at launch. macOS needs Microphone and Accessibility only. | 11 |

## Known differences between design and code

These are open. Fix the code, or record a decision in the design record. Do not change the design silently.

| # | Design says | Code does | Where |
|---|---|---|---|
| 1 | Settings → Advanced reports WER on LibriSpeech test-clean and an owner set (`jisuno.md` §6.1) | The app runs `jisuno-bench` with no fixtures. The base audio is synthetic and WER is `n/a`. LibriSpeech is not in the repo. | `app/bench.rs`, `jisuno-bench` |
| 2 | Bench reports idle CPU (`jisuno.md` §6.1) | Not measured. | `jisuno-bench/src/lib.rs` |
| 3 | ASR fixture job on ubuntu in CI (`jisuno.md` §3) | Not in `ci.yml`. `ci/README.md` lists it as a follow-up. | `.github/workflows/ci.yml` |
| 4 | Memory is a §6.1 target | Reported by the bench but not checked; `--gate` covers only decode and key-up. | `jisuno-bench/src/lib.rs` |

Add a round to `jisuno.md` §10 when a decision changes.
