# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Build & Test Commands

```sh
cargo build                                          # Default host build (tokio + rustls)
cargo build --bin bambino-cli --features cli         # Build the CLI binary
cargo test                                           # Run all tests
cargo test --lib                                     # Library tests only
cargo test test_name                                 # Single test by name
cargo check --no-default-features --features alloc --lib  # no_std compatibility check (must pass)
cargo check --no-default-features --features embassy --lib  # embassy target check (must pass)
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps       # intra-doc link check (must pass)
```

`make check-commit` is the fast pre-commit subset (`cargo fmt --check`, the two `scripts/*.sh` checks, `cargo clippy`, `cargo test --lib`) — not a substitute for the full gate, just the part cheap enough to pay on every commit. `make check-fast` runs all of the above (build, test, both feature-gate checks, clippy) plus `cargo fmt --check` in one command; fix a formatting failure with `cargo fmt`, never a bare `rustfmt <file>` — rustfmt recurses through `mod` declarations, so a pass rooted at a leaf module misses the rest of the crate while one rooted at `src/lib.rs` rewrites all of it (and neither reaches the CLI binary or `tests/`); `make check-esp-idf [CHIP=esp32c6]` wraps `scripts/check-esp-idf.sh`; `make check-docs` is the intra-doc link gate (`-D warnings`, so a broken `[...]` link fails rather than warns) and is not inside `check-fast`: `pre-push` runs it after `check-fast` (including when the stamp skips `check-fast`) and CI runs it as its own step — see the `check-docs` comment in the Makefile for why it uses default features rather than `make docs`' `--features embassy`; `make check-all` runs all three. `.github/workflows/ci.yml` and `.github/workflows/esp-idf.yml` mirror the same commands and run on pushes to `main` (`origin` → `github.com/vena/bambino`).

Run `make install-hooks` once after cloning, and again after changing `scripts/hooks/` (hooks are copied, not linked). `pre-commit` runs `make check-commit` (~10s); `pre-push` runs `make check-fast` (~30-90s) and then `make check-docs`, skipping `check-fast` when the pushed tree is the one it last passed on, or differs from it only in inert paths (`scripts/check-fast-stamp.sh`), so a docs regen committed after the gate doesn't rerun it. Before moving a step between the two gates, read the timings in the `Makefile`'s `check-commit` comment (#296). Bypass either hook with `--no-verify` on a WIP branch, never on `main`.

**Docs-only commits and pushes skip the cargo gate** — both hooks match every changed path against the shared allowlist of known-inert paths in `scripts/check-inert-paths.sh` (`*.md`, `.claude/`, `docs/`, `reference/`, `.github/`, `LICENSE`, `.gitignore`) and run the gate the moment one path falls outside it. The allowlist is shared precisely so the two gates can't drift. It's an allowlist, not a denylist, so an unrecognized new file type fails safe (runs the gate) rather than slipping through unchecked; `pre-push` additionally fails safe to running the gate whenever it can't resolve the pushed range (new branch, stale fetch). Note `scripts/` is itself *not* inert — it holds the gate scripts. `scripts/check-doc-latex.sh` is the one check that runs *before* that skip — it rejects LaTeX `\text` math macros in tracked `*.md`/`*.rs`, which GitHub's KaTeX renderer breaks on, and a `reference/*.md` edit is exactly the docs-only commit the skip would otherwise wave through. Write protocol formulas as code spans or fenced blocks, not math. (Note the phrasing here avoids the literal trigger string — the check has no ignore mechanism, so a scanned file cannot spell out the pattern it bans.) `tests/mocks/*.json`/`.ndjson` and `MODEL_MATRIX.csv` are deliberately *not* inert — tests read them (`model_matrix_test.rs` compares the CSV with the quirks rows), so an edit can fail the suite. `.git/hooks/` isn't tracked by git, so `install-hooks` is what makes both gates survive a fresh clone before a first push; CI is the backstop after that.

The `esp-idf` target needs `scripts/check-esp-idf.sh [chip]` instead of plain `cargo check` — see `.claude/rules/io-esp-idf.md` for the toolchain/Docker details.

## Verification Gate

Every change must compile under both the default `tokio` feature set and the `alloc`, `embassy`, and `no_std` library targets. Run `cargo clippy --all-targets --features cli` as part of the verification gate (what `make check-fast` runs); plain `cargo clippy`, which `check-commit` runs for speed, lints neither test code nor the CLI. The `--lib` flag scopes the no_std check to library code only — the CLI is host-only. Use `#[cfg(not(feature = "std"))]` imports from `alloc` (String, Vec, format!) for no_std paths.

The `embassy` feature is not implied by `alloc` alone — `io/embassy.rs` and `#[cfg(feature = "embassy")]` code aren't exercised by the plain no_std/alloc check, so both commands above are required.

**`embassy` + `std` is a fourth gated configuration, and not a shipping target.** Cargo's feature unification can give a consumer `std` + `tokio` plus an embedded backend, so `make check-fast` runs `cargo check --features embassy --lib` alongside the `--no-default-features` check. Don't collapse the two; they cover different things.

That same configuration is what makes embassy code *executable* on the host: `EmbassyTlsConnector` needs only `mbedtls-rs` and an `AsyncIo` stream, not embassy-net's executor or an ESP32. `make test-embassy-host` (in `check-fast`) uses it for `tests/embassy_tls_version_test.rs`, for `tests/embassy_socket_teardown_test.rs` (two real embassy-net stacks over an in-memory link), **and for `--lib`** — the crate's whole unit-test surface now compiles and runs without the `tokio` feature, so `pub(crate)` no_std code is unit-testable. Keeping it that way is a real constraint on new tests: see `.claude/rules/no-std-test-surface.md`. Host execution is not hardware verification: hardware questions go to `embassy-hw-probe/` (see `src/io/CLAUDE.md`).

**Mock tests cannot verify wire-level write/read framing changes — see `.claude/rules/wire-framing-hardware-verification.md`.**

Run cargo, gate and `git commit` commands through `ctx_shell`. `make check-fast`, `make check-all` and `git push` (its hook runs `check-fast`) can outlast `ctx_shell`'s ~90s foreground cap: run them as `ctx_shell` background jobs from the main session. A subagent uses Bash `run_in_background` instead, because a `ctx_shell` job's completion notice goes to the main session.

## Architecture

**bambino** is a multi-platform async Rust crate for controlling Bambu Lab 3D printers over LAN. It compiles to three targets from one codebase: host (tokio/rustls), ESP-IDF (std), and bare-metal (embassy/no_std).

**Scope: printer control, not slicing.** bambino should be able to do anything the printer's own screen does, and anything BambuStudio's device side does (the device tab and the send dialog: `slic3r/GUI/DeviceCore/`, `SelectMachine.cpp`). It works from three sources: telemetry, the printer's own data, and what the sliced file records. It must not change or regenerate what the slice contains.

- **In scope:**
  - Printer-screen operations: starting a file from storage, loading and unloading filament, setting a tray's material, colour and K-profile, calibrations, motion, temperatures, drying.
  - The printer's own filament catalogue. Filament definitions the printer itself uses are printer-side data, not slicer presets.
  - Reading what the `.3mf` records (`slice_info.config`, `filament_sequence.json`), and arithmetic on it.
  - Dispatch-time decisions:
    - mapping sliced filaments to loaded trays (`derive_ams_mapping`)
    - mapping the slice's logical nozzle groups to physical hotends, whether the caller chooses (`with_nozzle_rack`, `with_nozzle_mapping`) or the firmware does (`get_auto_nozzle_mapping`)
- **Out of scope:**
  - Changing or regenerating the slice: G-code, toolpaths, the logical assignment of filaments to extruders or nozzle groups (`filament_maps`, the `<nozzle>` groups), and temperatures or flushes baked into the G-code. Editing the `.3mf` falls here too.
  - Synthesising slice data the file doesn't record from slicer presets. When the file has no value, return `None`, as `PlateFilament::nozzle_diameter` does, rather than reconstruct the slicer's state.

**Grey area.** A flush-waste estimate, like BambuStudio's dialog shows, is arithmetic on the flush matrix the file records. That is in scope, but low value.

**A dispatch policy that BambuStudio pre-fills for the user to confirm stays an explicit, inspectable call** that the caller chooses to apply, such as auto-mapping. It is never applied implicitly inside `start_print`.

### Key Invariants

1. **No direct platform I/O in library code.** All network I/O goes through abstract traits in `src/io/` (`AsyncIo`, `TlsConnector`, `RawStreamFactory`, `AsyncUdpSocket`, `TimerProvider`). Never use `tokio::` or `std::net::` outside `src/io/`. `TlsConnector` wraps an existing raw stream in TLS; `RawStreamFactory` dials a fresh pre-TLS stream to host:port (used for both MQTT's lazy connect and FTPS's data channel). `TimerProvider::now_millis()` provides monotonic clock for platform-agnostic timeouts.

2. **All model-specific behavior goes through the quirks engine.** Access via `model.quirks()` — never match on `BambuModel` variants for behavioral dispatch. Each model is one `const ModelQuirks` row in `src/quirks/models/`, built from `ModelQuirks::new` (safety limits have no defaults) and referenced from its `MODELS` row in `src/models.rs`.

3. **MQTT commands follow the Payload+Request pattern** (`src/mqtt/commands/` — split into `mod.rs` plus per-category files (`ams.rs`, `control.rs`, `gcode.rs`, `hardware.rs`, `print_job.rs`, `status.rs`) — and `src/diagnostics/kprofile.rs`):
   - A `#[derive(Serialize)]` payload struct with typed fields
   - A type alias over the generic envelope (`pub type XRequest = Print<XPayload>;`, or `System`/`Pushing`/`Info`/`Xcam`)
   - An `impl XRequest` block with a `pub const COMMAND` (the wire name, which `ACK_CORRELATED_COMMANDS` references) and its constructor(s) — usually `new`, sometimes named (`load`/`unload`). A type that carries several wire names has no `COMMAND`: `StandardControlRequest` takes its name from `StandardCommand` (whose `as_wire()` is what `ACK_CORRELATED_COMMANDS` lists), and `HmsActionRequest` from its `ignore`/`resume`/`stop` constructors

### Where Other Invariants Live

Non-obvious type decisions and behavioral invariants live close to the code they govern, not here — these aren't Key Invariants themselves, this is a routing note for where to find them:

- Cross-cutting invariants (span multiple non-adjacent `src/` paths) → `.claude/rules/*.md`, each scoped with a `paths:` frontmatter glob.
- Single-directory invariants → a nested `CLAUDE.md` in that directory (currently: `src/types/telemetry/`, `src/camera/`, `src/file_tunnel/`, `src/ftps/`, `src/io/`, plus the two hardware probes).
- Only truly global content (Key Invariants above, build/test commands, verification gate, architecture overview) stays here.

**With `ctx_*` tools, a hook loads these.** Claude Code loads nested `CLAUDE.md` files and `.claude/rules/` on a native `Read`, not on `ctx_read`. The global hook `~/.claude/hooks/ctx-instructions.py` injects them before `ctx_read`/`ctx_patch` calls, once per session and in subagents too, as a `PreToolUse` hook notice beside the tool result. Like native `Grep`, `ctx_search` loads nothing. It is per-machine and not in this repo. If a `ctx_*` call in a directory with a nested `CLAUDE.md` shows no such notice, load them yourself:

1. `ctx_read` the `CLAUDE.md` in the file's directory and in each parent directory below the repo root, where one exists. A file over ~4k tokens truncates: read the rest with `mode="lines:N-M"`.
2. `ctx_search` the `.claude/rules/` directory for the pattern `^(paths:|  - ")` with `max_results` 500. That lists every rule's `paths:` globs, whether written as a list or inline. `ctx_read` each rule whose globs match a file you will edit.

## Key Conventions

- `serde_json` is used with `default-features = false` — always use `serde_json::to_vec` (not `to_string`) for payloads.
- Library code uses the `log` crate facade (`log::debug!`, `log::trace!`, `log::warn!`) — never `println!`.
- `Error` and the `io` error types (`SocketError`, `CertificateFailure`, `TimerError`, `StdIoError`) each have one `core::fmt::Display` and one `core::error::Error` impl, for every target; the library doesn't use `thiserror` (only the CLI does, behind `cli`). `Error::Network`/`TimerFailure` return the wrapped I/O error from `source()`, and `Error::UploadIncomplete` its cause. `ProtocolViolation` uses `Cow<'static, str>`.
- Magic numbers are extracted into named `pub(crate) const` blocks in each module. Use existing constants rather than introducing new literals.
- Protocol specs live in `reference/` as numbered markdown files. Always verify field names and types against reference docs when adding or modifying commands — use `ctx_compose` for this cross-file check (reference doc + command file together) rather than reading each in full. When external sources (pybambu, Bambuddy, Bambu Studio, wire captures) contradict a reference doc, update the reference doc with the correction and note the verification source.
- Cite third-party code (BambuStudio, bambuddy, ha-bambulab, ESP-IDF, crates) by file and symbol — the function, struct, constant or field — never by line number. Upstream line numbers drift with every commit, and a drifted one silently points at unrelated code. A line number is acceptable only when the citation pins an exact version (`embedded-io-async-0.7.0/src/lib.rs:143`). The current `file:line` the `backlog` skill asks for is bambino's own code in a dated issue, which is a different case.
- Use MODEL_MATRIX.csv to track physical characteristics of printer models. When new information is **confirmed** about a printer model, update MODEL_MATRIX.csv
- CLI-only dependencies live behind the `cli` feature, not `tokio`. `crossterm`, `env_logger`, `clap`, and any future CLI-exclusive dep must be gated by `cli = ["dep:...", "tokio"]`, never added to the `tokio` feature directly — see the feature comments in `Cargo.toml` for why. `[[bin]] required-features = ["cli"]` in Cargo.toml enforces this at the target level — every file under `src/bin/bambino-cli/` starts with `#![cfg(feature = "cli")]`.
- Never write an access code or serial number into a file in this repository (docs, tests, scratch files, commit messages) — treat them the same as any other credential.
- When adding public types, modules, traits, or changing conventions: decide the routing *at the time you add the invariant*, don't defer it. A new invariant spanning multiple non-adjacent `src/` paths goes to `.claude/rules/<topic>.md` with a `paths:` glob; one confined to a single directory is a candidate for that directory's nested `CLAUDE.md`; only genuinely global content (applies regardless of which files a session touches) goes in this file. Keep whichever file it lands in concise — document constraints and gotchas, not API summaries.
- Write real commit bodies for anything that would otherwise become a narrative bullet — the "why," not just the "what" — and delete a completed `*_PLAN.md` file in its own commit with a body describing what shipped and where the resulting invariant lives.
- Moving, renaming, or splitting a file changes what its `.claude/rules/*.md` globs match — `ctx_search` (not raw grep) `.claude/rules/` for the old path in the same commit and update every glob that references it. A glob that stops matching doesn't error, it just silently stops loading — worse than never moving the invariant out of root `CLAUDE.md` at all, since root always loads. Same check applies to a nested `<dir>/CLAUDE.md`: if the split moves an invariant's code out of that directory, move the bullet too.
- Full-crate review sweeps use the `deep-review` skill; `triage-review` files its findings as issues.
- Bugs and findings live in GitHub Issues; the `backlog` skill has the format and labels.
- Each phase of a `*_PLAN.md` must be implementable by a clean session with no prior conversation: state the problem, the constraints and trade-offs, ordering dependencies, and which items are independent. Settle each hard design decision or mark it "decide first".
- A prior commit/fix/doc comment being landed doesn't make it permanently correct — re-verify against new evidence (a newly-consulted source, new hardware access, a newer upstream commit) before citing old work as settled precedent, especially in a plan doc.
