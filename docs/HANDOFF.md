# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-20, at `bb1394d`)

- **Stage 3 — CLOSED at `183c44b` (`bench/results/results.csv`, `75ca61e`):** Verdict 1t (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**); 6t geomean **1.16×**. Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
- **Stage 4.0 — DONE (`bb1394d`):**
  1. `@cold` + `cold_path()` (`1b05329`, `2212d5c`).
  2. `ksc build --time-report` (`47d95b9`).
  3. Debug info `-g` / `-g1` (`60c66e1`).
  4. `--why-slow` and `--why-slow-json` (`cdfa393`, `cb816f0`).
  5. `--error-format=json` with structured fixes (`1abdb1a`), Coming-from-Rust errors (`E0039`) + `ksc fix` + `ksc check` + `editors/vscode` (`611eef4`, `992b653`).
  6. Partial field moves out of owned structs (`29e8288`; non-`Copy` `let`/`inout` params treated as borrowed; prelude diagnostics show std file/line).
  7. `@reference(plain_fn[, tol = x])` + `@reference_case(...)` light equivalence in `ksc test` (`c6a85bf`, `a0b83c5`).
  8. `Simd[T, N]` / `Mask[T, N]` (`ac75aec`; `table_lookup_16` per 16-byte half, masked shifts, wrapping int ops, `Mask` stored as `<N x i8>`, disallowed in `extern`/`@export`) and `nbody-simd` edge benchmark (`4114878`).
  9. `@multiversion(avx2, avx512)` with CPUID+XGETBV dispatch and `--target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>`, default `native` (`bb1394d`). 9b NEON deferred to Stage 5.
  Steps 6–9a kept all 17 bench IRs byte-identical vs `611eef4`.
- **`nbody-simd` (J decision 2026-12-20, option D):** Official `nbody` stays scalar vs `Rust-safe`. New edge problem `bench/nbody/ks/nbody-simd.ks` uses safe `Simd[f64, 4]`, exact `sqrt`, `@fast_math` on `advance`; reuses `nbody` Rust/inputs/`expected.txt` via `run.ps1` `KsFile`. Run at `4114878`, 1t, Best performance: `nbody` `0.927×` Rust-safe (`0.875×` Rust-best); `nbody-simd` `1.211×` Rust-safe, `1.149×` Rust-best.
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. Run full test suite with `cargo test -p ksc --no-fail-fast -j 1` (parallel linking ran `ld` out of memory on the laptop).

## Stage plan

- **Stage 3 — Edge proof** — **CLOSED at `183c44b`** (verdict in `bench/results/results.csv`, `75ca61e`).
- **Stage 4 — Three real programs + async:**
  - **4.0 Explainability, tooling, SIMD & dispatch** — **DONE (`bb1394d`).**
  - **Pre-4.1 engineering (J decision 2026-12-20):** (1) per-feature code review & bug fixes with regression tests; (2) MIR (CFG IR between HIR and LLVM) in chunks, each checked with full `ksc` suite + IR diff (later chunks with bench A/B); (3) per-crate refactor after MIR.
  - **4.1 JSON parser** (with SIMD UTF-8 validation and direct state-machine jumps).
  - **4.2 Image processing** (CLI filters testing `vector for`, `@soa`, `@fast_math`).
  - **Before 4.3:** `Condvar` and channels.
  - **4.3 HTTP server (`BlockingIo` + threads)** via `io: Io`.
  - **4.4 Async (`IocpIo` first evented backend)** on the 4.3 server.
- **Stage 5 — Platforms:** Windows x64 and Linux x64 first; includes 9b NEON multiversioning and NEON SIMD sort on ARM.
- **Stage 6 — Self-hosting:** starts with the parser only (validated against the Rust parser).

## Open questions for J

None.

## Known issues

- `ksc.exe` loads MSYS2 DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so run inside `scripts/devenv.*`.
- MSYS2 `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` adds it.
- User PATH has Android NDK clang and WinLibs UCRT gcc; always use `scripts/devenv.*`.
- Parallel linking of `ksc` integration tests ran `ld` out of memory on the laptop; use `cargo test -p ksc --no-fail-fast -j 1`.

## Session log

### 2026-12-20: Stage 4.0 closed at `bb1394d` (docs sync)
- Closed Stage 3 (`183c44b`, verdict `75ca61e`) and recorded all Stage 4.0 steps (`1b05329`..`bb1394d`), `nbody-simd` option D (`4114878`), and the pre-4.1 review → MIR → refactor plan. Full log in `docs/history/stage4.md`.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
