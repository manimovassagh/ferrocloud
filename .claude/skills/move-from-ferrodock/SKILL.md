---
name: move-from-ferrodock
description: The one-time move of ferrocloud out of Ferrodock (manimovassagh/Ferrodock, crates/cloud) into this repository - what comes over, how history is kept, what changes in Ferrodock, and the order that keeps the image available throughout. Use while working on the move issues; delete this skill when the move is done.
---

# Moving out of Ferrodock

ferrocloud lived in Ferrodock's `crates/cloud/` (issue
manimovassagh/Ferrodock#421). It moves here as its own app, and
Ferrodock goes back to being a container manager: it drops the emulator
entirely. People run ferrocloud like any container, in Ferrodock or
elsewhere.

## Order

Nothing may be unavailable in between:

1. **This repository standalone**, with the code and its history.
2. **Releases from here**: `v<version>` on GitHub and the image on GHCR,
   under the same image name `ferrocloud:<version>`, so existing
   `docker run` commands keep working.
3. **Ferrodock without the emulator**. Released Ferrodock versions keep
   working: they download from Ferrodock's old `cloud-v*` releases,
   which stay.

## 1. The code, with its history

- `git subtree split --prefix=crates/cloud origin/main` in Ferrodock (a
  clone with history back to 2026-11-12) gives every commit that
  touched it, with `crates/cloud/` as the root. Push that as `main` here
  (or merge it into `main` with `--allow-unrelated-histories` if `main`
  already has commits). Commit messages keep their `(#NNN)`: those are
  Ferrodock's PR numbers.
- Then one commit makes it standalone:
  - `Cargo.toml` without the workspace: `version` from `VERSION`'s
    line, `edition = "2024"`, `rust-version = "1.95"`, `license = "MIT"`,
    `repository` and `homepage` here, and the inherited dependencies
    written out (`bytes = "1.12.1"`, `serde = { version = "1.0.229",
    features = ["derive"] }`, `serde_json = { version = "1.0.154",
    features = ["preserve_order"] }`, `tokio = { version = "1.53.3",
    features = ["rt-multi-thread", "macros", "time", "fs", "process",
    "io-util", "net", "sync", "signal"] }`). `publish = false` stays.
  - `Cargo.lock` generated (`cargo generate-lockfile`, then compare
    versions with Ferrodock's lock so nothing moves by surprise).
  - `rust-toolchain.toml` (Ferrodock's channel, 1.99.1 at the move),
    `deny.toml` (Ferrodock's licences and advisories, without the
    ignores that are about its desktop crates), `.gitignore`
    (`/target`, `/console/node_modules`).
  - Paths that said `crates/cloud/` (README, the console's README notes,
    `tests/aws-cli.sh`, the Dockerfile's comment) say the root now.
  - The README speaks of ferrocloud on its own: the program, the image
    on GHCR, compose and CI.
- CI here, from Ferrodock's `.github/workflows/cloud.yml`: the console
  job, the image job (tests, musl builds, the image, the AWS CLI
  checks), and publishing; plus fmt, clippy and `cargo deny`, a PR title
  check, and Dependabot (cargo, npm in `console/`, github-actions) as
  one weekly group.

## 2. Waiting work to bring along

- Console step 2 (tables, Actions menus, 0.8.0) is finished on
  Ferrodock's branch `claude/console-step2` (commit "feat(cloud):
  console tables with sorting, pages, columns and Actions"). Bring it
  over as the first PR here: `git format-patch` from Ferrodock with
  `--relative=crates/cloud`, then `git am` here. Its docs part
  (Ferrodock's website page and screenshots) goes to this repository's
  docs instead.
- Ferrodock's console docs (`website/docs/using/cloud.md`, the
  "web console" section) become this repository's docs page.

## 3. In Ferrodock, at the end

As planned in manimovassagh/Ferrodock#421, remove:

- `crates/cloud`, its workspace entry and its packages in Cargo.lock;
- the Cloud emulator page and its parts (`src/app/pages/cloud/`,
  `src/app/store/cloud.rs`, `src/worker/cloud.rs`, their entries in
  `page.rs`, `pages/mod.rs`, `store/mod.rs`, `worker/mod.rs`,
  `settings.rs`, and the screenshots in `screenshots.rs`);
- `crates/core/src/cloud/` and `fdock cloud`
  (`crates/cli/src/commands/cloud.rs`, `args.rs`);
- `.github/workflows/cloud.yml`, the Release order check
  (`release-order.yml`, `.github/scripts/release-order.sh`), and the
  console's Dependabot entry;
- the emulator in the README, `website/docs/` and the landing page.

Whether Ferrodock's README keeps a one-line link here is the user's
call (#421).

## Done when

- `docker run -p 4566:4566 ghcr.io/manimovassagh/ferrocloud` works, and
  the release files load with `docker load`.
- Ferrodock builds and passes CI without `crates/cloud`.
- This skill is deleted.
