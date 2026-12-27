# Working Rules for KS-Lang Sessions

These rules apply to every coding session (human or agent) in this repository.

## Scope
- Work only in this repository. KS-Lang is unrelated to marmot: do not read, modify, or reuse code from `C:\marmot` or any marmot repository.
- One session per folder. Do not send messages to other running sessions.

## Before you start
1. Read `docs/HANDOFF.md` first. Then read the project docs as needed:
   - `docs/DESIGN.md` — architecture and design rationale
   - `docs/SPEC.md` — language specification
   - `docs/SCOPE.md` — Rust feature parity map, stage scope, and core stdlib API names
   - `docs/BENCH.md` — benchmark suite, measurement rules, and stage gates
   - `docs/DECISIONS.md` — confirmed decision record and reopening rules
   - `docs/ROADMAP.md` — stage plan and harness design
   - `docs/design/ks-compiler.md` — how the KS compiler in `compiler/` is built, and the rules for the stages on top of it
   - `docs/SETUP.md` — Windows/MSYS2/Rust/LLVM toolchain setup
   - `docs/TESTS.md` — feature map of all integration tests in `crates/ksc/tests`
   - `docs/HISTORY.md` — index of per-stage session logs under `docs/history/` (read only when historical context is needed)
2. Set up the shell with `. .\scripts\devenv.ps1` (PowerShell) or `. scripts/devenv.sh` (Git Bash). See `docs/SETUP.md`.
3. Research references yourself before designing a feature: rustc, LLVM, Hylo, Zig, Mojo, ISPC, Futhark, Benchmarks Game. Record what you took in DESIGN §8.

## Decisions
- Decisions recorded in `docs/DESIGN.md` and `docs/SPEC.md` as confirmed are fixed. Decisions in `docs/DECISIONS.md` are reopened only by its own rule (when a benchmark in `docs/BENCH.md` shows it costs speed with same-run numbers, or it makes a feature in `docs/SCOPE.md` impossible to build — and only J changes them).
- Mark anything you invent as *proposal* in the docs and list it in HANDOFF under "Open questions for J". J decides every proposal. Strings, async and closures are decided (SPEC §9–§11); remaining details (SSO, IoRing/RIO, cache-layout defaults, allocator) are decided by benchmark.
- You choose libraries and code layout. Write down what you chose and why (DESIGN or HANDOFF).

## Performance
- The only goal is runtime speed. Every performance claim is a ratio, **x-times Rust** (`rust_safe_time / ks_time`), measured in the same run as Rust (`Rust-safe` for gates, `Rust-best` as reference), following `docs/BENCH.md`.
- **Never report a slowdown silently.** Name every benchmark below 1.0× and every regression.
- If the compiler cannot prove something the language promises (vectorization, disjointness, region escape), it emits a compile error, never a silent fallback.
- Stage gates follow `docs/BENCH.md` and are targets, not blockers: if a gate is missed, record the result and likely cause in `docs/HANDOFF.md` and continue.

## Code
- The compiler is written in Rust, in a Cargo workspace under `crates/`. The binary is `ksc`, and source files use `.ks`.
- Backend: LLVM 23.1 through inkwell (raw llvm-sys where needed). Never add Cranelift.
- Standard-library and user-facing names follow SPEC §5, the naming rules.
- Docs are in English.
- Agents reply to the user in English too.

## Tests and CI
- Run only the related tests: see `docs/TESTS.md`. For the full suite, use `cargo test -p ksc --no-fail-fast -j 1` (parallel linking of test binaries ran `ld` out of memory on the laptop).
- Do not check or wait for CI; J watches CI.

## End of session
- Overwrite `docs/HANDOFF.md`'s Current state, Stage plan, Open questions for J, and Known issues sections, replace its single latest session entry, and add the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `docs/HANDOFF.md` must not grow over time.
- Commit with a clear message and push to `origin main` (https://github.com/officialjaykoo/ks-lang).
- If you cannot run shell commands (`cargo`, `git`), finish the file edits and end your report with the exact PowerShell commands the owner should run in `C:\KS-LANG` (related tests, `git add` with explicit paths, `git commit`, `git push`).
