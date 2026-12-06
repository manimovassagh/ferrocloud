---
name: release
description: How ferrocloud is versioned, built and released - VERSION, the programs for macOS, Linux and Windows, the scratch image, the release files with their checksums, GHCR, and install.sh. Use when bumping a version, or changing the Dockerfile or the release workflow.
---

# Releases

## Versions

- `VERSION` holds the next version to release (semver, `0.x` for now),
  and `Cargo.toml`'s `version` is the same: CI checks.
- A PR whose change users should get bumps it. CI warns when a PR's
  version is already released: the change would be built but never
  published.
- A released version never changes. A fix is a new version.

## What a release is

`.github/workflows/ci.yml`, on every change:

1. Rust: fmt, clippy, tests, `cargo deny`, and that `Cargo.toml`'s
   version is `VERSION`'s.
2. The console: types, and that the committed bundle matches.
3. The program for `aarch64-apple-darwin`, `x86_64-apple-darwin` (both
   on macos-15), `x86_64-pc-windows-msvc`, and the static
   `x86_64-unknown-linux-musl` and `aarch64-unknown-linux-musl`
   (musl-tools installed: SQLite is C and compiled in), with the pinned
   Rust toolchain. `.github/scripts/pack.sh` packs each as
   `ferrocloud-<version>-<target>.tar.gz` (`.zip` on Windows) with
   README and LICENSE, and a `.sha256`.
4. The image from `Dockerfile`: `FROM scratch`, the one program,
   `FERROCLOUD_DATA=/var/lib/ferrocloud` as a volume, port 4566, a
   health check through `ferrocloud --check`. It's run, asked things
   with `tests/aws-cli.sh`, and a `docker stop` must take under 5
   seconds. Saved as `ferrocloud-image-<arch>.tar.gz` (`docker save |
   gzip -9`, which `docker load` takes as it is) with a `.sha256`.
5. The Linux program on its own, as people run it: `ferrocloud start`,
   then `tests/aws-cli.sh` and `ferrocloud reset` against it.

On main, if `v<version>` isn't released yet, the publish job:

6. Pushes the image to GHCR, `ghcr.io/manimovassagh/ferrocloud:<version>`
   and `latest`, for amd64 and arm64 (`docker buildx`, from the musl
   programs). GHCR is free for public images.
7. Creates the GitHub release `v<version>` with every file above.
   Published files never change: a fix is a new version.

`install.sh` (macOS, Linux) takes the latest release, or
`FERROCLOUD_VERSION`, for the computer it runs on, checks the SHA-256
and installs to `~/.local/bin` (or `FERROCLOUD_INSTALL_DIR`). Keep its
file names in step with `pack.sh`.

## Anyone pinning ferrocloud

Tools that pin a version by checksum (as Ferrodock did, before
manimovassagh/Ferrodock#421) take the `.sha256` files of a release.
They must merge the new pin before their own release, or they ship the
previous emulator.

## Before changing the release workflow

- Actions pinned to full commit SHAs, with the version in a comment.
- `permissions: contents: read` at the top; `contents: write` only on
  the publishing job.
- Try the image build and `tests/aws-cli.sh` locally or on a PR first.
