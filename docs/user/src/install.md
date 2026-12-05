# Install

The menu bar app runs on macOS 13 or later, on Apple silicon and Intel. On Linux, Jisuno runs as an app
started from Hyprland (Omarchy). See [Linux](linux.md). The `jisuno` command-line tool also builds on Linux.

## GitHub release

1. Open the releases page: <https://github.com/kolisachint/jisuno/releases>.
2. Download the Jisuno zip from the latest release. It is universal (Apple silicon and Intel).
3. Unzip it and move `Jisuno.app` to `/Applications`.
4. Open Jisuno. Release builds are signed and notarized when the release has its signing keys. An unsigned
   build is blocked by Gatekeeper. If macOS blocks a build, open **System Settings → Privacy & Security**
   and choose **Open Anyway**.

## Homebrew

There is no Homebrew tap yet. Signed releases attach the cask file (`jisuno.rb`), but install from the release zip above.

## Command-line tool only

The `jisuno` CLI is on crates.io. It does not include the menu bar app. Prebuilt CLI tarballs
(`jisuno-<version>-<target>.tar.gz`, macOS and Linux, Apple silicon and x86_64) are on the
[Releases](https://github.com/kolisachint/jisuno/releases) page.

```sh
cargo install jisuno
```

This gives you the `jisuno` command for [Models](models.md), [Agents](agents.md) and
[Use from a TUI](tui.md). You need a Rust toolchain installed. Without the menu bar app, running
`jisuno` with no arguments transcribes from the mic, the same as `jisuno transcribe`.

## Build the app from source

Clone the repository, then bundle the app. `--version` is required and takes `X.Y.Z`:

```sh
packaging/bundle.sh --version 0.1.0 --arch arm64 --out target/packaging   # Jisuno.app, unsigned
```

`bundle.sh` builds `jisuno` with the `app` feature and `jisuno-bench` for each target, and puts both binaries
in `Jisuno.app/Contents/MacOS/`. Its default is `--arch universal`, which needs both Rust Apple targets
(`rustup target add aarch64-apple-darwin x86_64-apple-darwin`). `--arch arm64` builds for Apple silicon only.
Signing and notarization are in `packaging/sign-notarize.sh`. Build and debug details are in the
[developer guide](../../dev/src/building.md). See also
[`packaging/README.md`](https://github.com/kolisachint/jisuno/blob/main/packaging/README.md).

## Updates

Jisuno does not check for updates. To update, download the new zip from Releases.

## First run

When you first open Jisuno, the Welcome window opens. It:

1. Checks each permission and links to the right System Settings pane. See
   [Permissions](permissions.md).
2. Writes the four config files in full, with every key set to its default, plus a copy of the
   JSON Schemas in `~/.config/jisuno/schemas/`. This needs no network. See
   [Config files](config-files.md).
3. Offers the model download, about 650 MB. See [Models](models.md).
