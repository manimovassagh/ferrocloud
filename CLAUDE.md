# Working on ferrocloud

ferrocloud is a local emulator of AWS's APIs, written in Rust: one small
static program (and a container image of it) that the AWS CLI, the SDKs
and Terraform talk to unchanged. It started inside Ferrodock (the native
container manager, written in Rust) and moved here to be its own app.
It runs like any container, in Ferrodock or anywhere else.

Read `DESIGN.md` before larger changes: it says what's built, how, and
why. The skills in `.claude/skills/` hold the step-by-step know-how:

| Skill | When |
| --- | --- |
| `add-service` | Adding an AWS service, or operations to one |
| `console` | Any change to the web console (`console/`) |
| `release` | Versions, the image, and releases on GitHub and GHCR |
| `move-from-ferrodock` | The one-time move out of Ferrodock, until it's done |

The plan lives in the issues, starting from the roadmap issue.

## How we work

- **Plan first.** Each piece of work starts as an issue that says what
  and why. UI work starts as a mockup, agreed before it's built.
- **One pull request per step**, and one rather than several where they
  belong together: every PR runs the whole CI.
- **Every feature updates its docs** in the same PR: `README.md` (what
  works), `DESIGN.md` when the design changes, the docs pages and
  screenshots when the console changes, and `VERSION` when users should
  get it.

## Code layout

Flat and modular, so it reads easily:

- One folder per service (`src/s3/`) and per core (`src/objects/`),
  with flat files by responsibility inside. No folders inside folders.
- Each `mod.rs` (and `lib.rs`, and the console's `main.ts`) starts with a
  short note on what each file does. Keep it true when files change.
- Cores (`objects/`, `queues/`, later tables, secrets…) have no AWS in
  them; a service is a thin AWS-shaped layer over a core.

## Wording

- ferrocloud is "a local emulator of AWS's APIs". It's never AWS, never
  "Amazon Web Services", and never presents itself as an AWS sign-in or
  account page.
- No full stops in headlines or titles.
- Compare with other tools on facts, never on their pricing, and don't
  name other emulator projects in issues, docs or code.
- Plain words, short sentences, active voice.

## Licences and what's ours to use

- Ours: MIT. Dependencies must pass `cargo deny check licenses`.
- Cloudscape (AWS's design system, Apache-2.0): its patterns and design
  tokens may be followed closely, with its notice kept in
  `console/NOTICE`. It's React; we follow it in our own TypeScript.
- AWS's API shapes come from its published Smithy models (Apache-2.0).
- Never: the AWS logo or smile, AWS service or architecture icons, the
  Amazon Ember typeface, or code copied from other emulators.

## Checks before pushing

```bash
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check advisories licenses
cd console && npm ci && npm run check && npm run build   # after .ts changes; commit console.js
```
