---
name: release
description: How ferrocloud is versioned, built and released - VERSION, the static musl builds, the scratch image, the release files with their checksums, and GHCR. Use when bumping a version, or changing the Dockerfile or the release workflow.
---

# Releases

## Versions

- `VERSION` holds the next version to release (semver, `0.x` for now).
- A PR whose change users should get bumps it. CI warns when a PR's
  version is already released: the change would be built but never
  published.
- A released version never changes. A fix is a new version.

## What a release is

On a push to main, CI:

1. Runs the tests and the console check.
2. Builds `ferrocloud` for `x86_64-unknown-linux-musl` and
   `aarch64-unknown-linux-musl` (musl-tools installed: SQLite is C and
   compiled in), with the pinned Rust toolchain.
3. Builds the image from `Dockerfile`: `FROM scratch`, the one program,
   `FERROCLOUD_DATA=/var/lib/ferrocloud` as a volume, port 4566, a
   health check through `ferrocloud --check`, tagged
   `ferrocloud:<version>`.
4. Runs the image and `tests/aws-cli.sh` against it, and checks a
   `docker stop` takes under 5 seconds.
5. Saves it as `ferrocloud-<arch>.tar.gz` (`docker save | gzip -9`,
   which Docker loads as it is) with `ferrocloud-<arch>.tar.gz.sha256`.
6. If `v<version>` isn't released yet: creates the GitHub release with
   those four files. Otherwise stops: published files never change.

7. Pushes the image to GHCR as `ghcr.io/manimovassagh/ferrocloud:<version>`
   and `latest` (multi-arch), so `docker run` and compose use it
   directly. GHCR is free for public images.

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
