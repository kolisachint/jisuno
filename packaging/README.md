# packaging

macOS app bundle, signing, notarization and the Homebrew cask for Jisuno.

## Files

| File | What it is |
|--|--|
| `Info.plist` | Bundle metadata. `__VERSION__` is filled by `bundle.sh`. `LSUIElement` true (no Dock icon). Microphone usage string. |
| `jisuno.entitlements` | Hardened-runtime entitlements (audio input only). Each omitted entitlement is explained in the file. |
| `bundle.sh` | `cargo build --release -p jisuno --features app` and `-p jisuno-bench` per target, `lipo` for universal, assembles `Jisuno.app` (`MacOS/jisuno` and `MacOS/jisuno-bench`), bundles `libonnxruntime*.dylib` if present. |
| `sign-notarize.sh` | Developer ID signing (`jisuno-bench` and the dylibs first, then the app), verify, notarize, staple, zip. `--dry-run` prints the commands only. |
| `homebrew/jisuno.rb` | Cask template. `__VERSION__` and `__SHA256__` are filled per release. |
| `AppIcon.icns` | The app icon, drawn by `packaging/icon/make_icon.py`. Copied into the bundle if present. |

## Secrets and environment

Names only; values never go in the repo. The CI secrets are listed in `ci/README.md`.

- `DEVELOPER_ID_APPLICATION`: signing identity name, e.g. `Developer ID Application: Name (TEAMID)`. The certificate must be in the keychain.
- Notarization, one of:
  - `NOTARY_KEYCHAIN_PROFILE`: profile from `xcrun notarytool store-credentials` (preferred locally; the password stays out of the process list).
  - `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`: app-specific password (what CI uses).
- CI only: `MACOS_CERT_P12_BASE64` and `MACOS_CERT_PASSWORD` (the Developer ID `.p12`, base64 and password). `release.yml` imports them into a temporary keychain.

## Release flow (CI)

`.github/workflows/release.yml` runs after a `cargo:<bump>` PR is merged into `main`. Its `macos-app` job runs the steps below, then the `cask` job renders the cask. Nothing is done by hand. Version rules, re-runs and secrets: `ci/README.md`.

1. `packaging/bundle.sh --version X.Y.Z --arch universal --out dist`: builds both targets and assembles `dist/Jisuno.app`, unsigned.
2. If the signing secrets are set: `packaging/sign-notarize.sh --app dist/Jisuno.app --zip dist/Jisuno-X.Y.Z-universal.zip`: signs, notarizes, staples and zips. If not, the job zips the app unsigned and warns.
3. Uploads `Jisuno-X.Y.Z-universal.zip` and its `.sha256` to the GitHub release `vX.Y.Z`. The version comes from the bump step (highest `v*` tag plus the label; the manifest version on the first release). Do not bump `Cargo.toml` by hand.
4. `cask` job: sha256 of the uploaded zip, rendered into `homebrew/jisuno.rb` (`__VERSION__`, `__SHA256__`). The rendered file is uploaded to the release as `jisuno.rb` only when the app was signed and notarized. For an unsigned build the job warns and skips the upload; add the secrets and re-run the workflow to publish it. The template is not edited in place.
5. Copy `jisuno.rb` to the Homebrew tap. This is manual and out of scope for CI. Copy only the cask of a signed release. Then check the cask: `brew audit --cask --strict` on the file, and install from the zip, launch, and confirm the four permissions.

Local run (same steps, on a Mac with the Rust targets): run the two scripts above by hand with `--out target/packaging` (the script default).

## Permissions

TCC grants (Microphone, Accessibility, Input Monitoring) are tied to the app's signing identity (its designated requirement) and bundle id. A dev build signed ad hoc, or with a different identity, gets a new identity, so macOS will re-prompt after each rebuild. Test permission flows with a build signed by the same Developer ID as the release.
