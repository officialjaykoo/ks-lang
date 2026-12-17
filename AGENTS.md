# Working Rules for KS-Lang Sessions

These rules apply to every coding session (human or agent) in this repository.

## Scope
- Work only in this repository. KS-Lang is unrelated to marmot: do not read, modify, or reuse code from `C:\marmot` or any marmot repository.
- One session per folder. Do not send messages to other running sessions.

## Before you start
1. Read `docs/HANDOFF.md` first. Then read DESIGN, SPEC and ROADMAP as needed.
2. Set up the shell with `. .\scripts\devenv.ps1` (PowerShell) or `. scripts/devenv.sh` (Git Bash). See `docs/SETUP.md`.
3. Research references yourself before designing a feature: rustc, LLVM, Hylo, Zig, Mojo, ISPC, Futhark, Benchmarks Game. Record what you took in DESIGN §8.

## Decisions
- Decisions recorded in DESIGN and SPEC as confirmed are fixed. Do not reopen them without J.
- Mark anything you invent as *proposal* in the docs and list it in HANDOFF under "Open questions for J". J decides every proposal. Strings, async and closures are decided (SPEC §9–§11); remaining details (SSO, IoRing/RIO, cache-layout defaults, allocator) are decided by benchmark.
- You choose libraries and code layout. Write down what you chose and why (DESIGN or HANDOFF).

## Performance
- The only goal is runtime speed. Every performance claim is a ratio, **x-times Rust**, measured in the same run as Rust (both baselines) and C (clang), following ROADMAP "Measurement rules".
- **Never report a slowdown silently.** Name every benchmark below 1.0× and every regression.
- If the compiler cannot prove something the language promises (vectorization, disjointness, region escape), it emits a compile error, never a silent fallback.
- A stage is done only when its benchmark gate passes.

## Code
- The compiler is written in Rust, in a Cargo workspace under `crates/`. The binary is `ksc`, and source files use `.ks`.
- Backend: LLVM 23.1 through inkwell (raw llvm-sys where needed). Never add Cranelift.
- Standard-library and user-facing names follow SPEC §5, the naming rules.
- Docs are in English.

## Tests and CI
- Run only the tests related to your change. Today the only test is the smoke test: `cargo test -p ksc --test smoke`.
- Do not check or wait for CI; J watches CI.

## End of session
- Update `docs/HANDOFF.md`: date, what changed, decisions with reasons, benchmark numbers (if any), known issues, next steps, and open questions.
- Commit with a clear message and push to `origin main` (https://github.com/officialjaykoo/ks-lang).
