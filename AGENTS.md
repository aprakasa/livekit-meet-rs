# Working on this repository

A native LiveKit Meet in Rust and GPUI. See [README.md](README.md) for what it is and how to run it.

## Commands

Run all of these before every commit:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
```

CI also checks licences and known vulnerabilities with `cargo deny check`, and runs the meetings in
`crates/meet-rtc/tests/meeting.rs` against a real server.

## Releases

1. Set `version` in the root `Cargo.toml`, run `cargo check` to update `Cargo.lock`, and commit both.
2. Tag that commit `v<version>` and push the tag. `release.yml` runs all checks, builds the packages
   for six platforms and drafts a release.
3. Try the packages, then publish the draft on GitHub.

`scripts/package.sh` builds the packages of one platform. A new dependency may need its licence in
`deny.toml`, or its text in `packaging/licenses`.

## Architecture

- This is only the client. Tokens come from a LiveKit Meet server, by default `meet.livekit.io`, whose
  API the app has to match. The LiveKit API secret and token signing never belong in here.
- `meet-core`: links, room ids, wire types. No UI and no LiveKit dependency.
- `meet-rtc`: an actor owns the room. The UI sends `Command`s and receives `MeetingEvent`s. No UI
  dependency, so that another frontend can reuse it.
- `meet-ui`: GPUI pieces that know `meet-rtc`'s types but not the app's screens.
- `meet-app`: the screens. LiveKit and HTTP run on tokio; GPUI has its own executor, so hand work
  over through `Services::runtime` instead of awaiting tokio I/O in a GPUI task.

## Commits

- [Conventional Commits](https://www.conventionalcommits.org), scoped by crate without its prefix:
  `feat(rtc): share a screen or window`.
- One logical change per commit, and every commit builds and passes its tests.

## Rust style

Based on Apollo's
[Rust best practices](https://github.com/apollographql/skills/tree/main/skills/rust-best-practices).
Read the relevant chapter there when in doubt.

### Ownership

- Borrow by default: `&str` over `String`, `&[T]` over `Vec<T>` in parameters. Clone only when
  ownership is needed, and as late as possible.
- Pass small `Copy` types by value.

### Errors

- No `unwrap` or `expect` outside tests; the lints deny them.
- `thiserror` in libraries, `anyhow` only in the binaries.
- Propagate with `?`. Use `let … else` for early exits, and `ok_or_else` and friends when the
  fallback allocates.

### Structure

- Imports in groups, separated by a blank line: std, external, workspace, `super`, `crate`. Stable
  rustfmt cannot do this, so keep it up by hand.
- Prefer iterators for transforming and `for` loops for side effects or early exits. No needless
  `collect`.
- Extract a function when its name adds meaning or on the third repetition, not to save lines.

### Lints

- Fix warnings instead of silencing them. Where a lint is wrong, use
  `#[expect(clippy::…, reason = "…")]` on the smallest scope, never `#[allow]`.

### Comments and docs

- `//` says why, never what. No `TODO` without an issue number.
- Libraries `deny(missing_docs)`. Document `# Errors` on public functions that return a `Result`,
  and add a tested `# Examples` where usage is not obvious.
- Keep tokens and passphrases out of `Debug` output and logs.

### Tests

- Unit tests sit next to the code, tests of the public API in `tests/`.
- Name them as a sentence, `parse_should_reject_…`, with one behaviour and ideally one assertion
  each. Use `rstest` cases for tables.
- Cover errors and edge cases, not only the happy path.

## Pitfalls

- `gpui-component` pins an exact `gpui` version; bump them together.
- `RenderImage` expects BGRA although its buffer is typed as RGBA, and stays in GPU memory until
  `Window::drop_image`.
- `.cargo/config.toml` defines a constant that Windows SDKs before 10.0.26100 lack. Without it,
  `webrtc-sys` does not compile.
- LiveKit's prebuilt WebRTC needs a recent MSVC: 14.44 (Visual Studio 2022 17.14) works, 14.37 fails
  with unresolved `__std_*` symbols.
- On Linux, WebRTC's headers need clang 21. `.github/install-linux-deps.sh` installs it and all
  libraries for Ubuntu 24.04.
- On macOS, only a bundle may use the camera and the microphone, unless a terminal with access starts
  the app. `crates/meet-app/macos/bundle.sh` builds one.
- WebRTC is downloaded into `target` under an absolute path. After moving the repository, run
  `cargo clean`.
- Keep `single_peer_connection` off. It multiplies ICE candidates by media sections, and LiveKit's
  server silently drops offers with more than 256.

## Agent skills

### Issue tracker

Issues and specs live in this repository's GitHub Issues, through the `gh` CLI. See
`docs/agents/issue-tracker.md`.

### Triage labels

The five default labels: `needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human` and
`wontfix`. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: one `GLOSSARY.md` and `docs/adr/` at the root. See `docs/agents/domain.md`.
