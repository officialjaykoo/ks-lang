# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-21, MIR default codegen complete)

- **Stage 3 — CLOSED at `183c44b` (`bench/results/results.csv`, `75ca61e`):** Verdict 1t (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**); 6t geomean **1.16×**. Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
- **Stage 4.0 — DONE (`bb1394d`):** `@cold`/`cold_path()`, `--time-report`, `-g`/`-g1`, `--why-slow`/`--why-slow-json`, `--error-format=json`/`E0039`/`ksc fix`/`ksc check`/VS Code ext, partial field moves, `@reference`/`@reference_case`, `Simd[T, N]`/`Mask[T, N]` + `nbody-simd` edge bench (`1.211×` Rust-safe, `1.149×` Rust-best), `@multiversion(avx2, avx512)` + `--target-cpu`.
- **Pre-4.1 Priority 1 (per-feature code review) — DONE (`d2edd1e`, tagged `pre-mir-baseline`):** Completed all 13 feature chunks + 2 deep-dives (`@soa` and SIMD/Radix sort); locked every fix with 13 `review_*.rs` regression suites.
- **Pre-4.1 Priority 2 (MIR — `ks_mir`) — DONE (2026-12-21):** Implemented `ks_mir` (CFG middle IR, verifier, pretty-printer `--emit-mir`, full flow-sensitive `BoundsEnv` + RyuJIT loop-nest versioning, drop elaboration, closures/`Box[fn]`/iterators/regions/pools/`Rc`/`Arc`/threads/locks/`Simd`/`@soa`/`vector for`/`par for`/`@multiversion`, and all prelude/stdlib builtins with **0 `Unlowered` functions**). Switched `ksc` and `ks_codegen` to MIR exclusively, removed legacy HIR `lower_fn` / `lower_fn_with_name` paths, verified `cargo test --workspace -j 1` 100% green, and verified all 17 benchmarks via `ir-ab.ps1 -Base pre-mir-baseline` with zero hot-loop regressions (`vector.memcheck` 0, all SIMD vectorization and `llvm.trap` counts preserved).
- **Next up — Pre-4.1 Priority 3 (per-crate refactor):** Clean up remaining HIR-only lowering code in `ks_codegen` (including migrating `vec_for.rs`'s scalar tail off legacy HIR lowering) and simplify per-crate internals before Stage 4.1 (JSON parser).
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. Run full test suite with `cargo test --workspace -j 1` or `cargo test -p ksc --no-fail-fast -j 1` (parallel linking ran `ld` out of memory on the laptop).

## Stage plan

- **Stage 3 — Edge proof** — **CLOSED at `183c44b`** (verdict in `bench/results/results.csv`, `75ca61e`).
- **Stage 4 — Three real programs + async:**
  - **4.0 Explainability, tooling, SIMD & dispatch** — **DONE (`bb1394d`).**
  - **Pre-4.1 engineering (J decision 2026-12-20):**
    1. Per-feature code review & bug fixes with regression tests — **DONE (`d2edd1e`, `pre-mir-baseline`).**
    2. **MIR (CFG IR between HIR and LLVM)** — **DONE (2026-12-21, Stages 1–6D complete; MIR is the sole codegen path, 0 `Unlowered` fns, 17-bench IR A/B verified).**
    3. **Per-crate refactor of what remains after MIR** — **NEXT.**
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
- Parallel linking of `ksc` integration tests ran `ld` out of memory on the laptop; use `cargo test --workspace -j 1` or `cargo test -p ksc --no-fail-fast -j 1`.

## Session log

### 2026-12-21: Pre-4.1 Priority 2 (MIR — `ks_mir`) complete — sole codegen path
- Completed MIR Stages 1 through 6-D (`ks_mir` CFG IR, verifier, pretty-printer `--emit-mir`, full flow-sensitive `BoundsEnv` + RyuJIT loop-nest versioning, drop elaboration, closures/iterators/concurrency/`Simd`/`@soa`/`vector for`/`par for`/`@multiversion`, and all prelude/stdlib builtins with 0 `Unlowered` functions).
- Switched default codegen to MIR, verified `cargo test --workspace -j 1` 100% green and `ir-ab.ps1 -Base pre-mir-baseline` across all 17 benchmarks with zero hot-loop regressions, removed legacy HIR `lower_fn`/`lower_fn_with_name` paths, and synced `HANDOFF.md`, `TESTS.md`, `DESIGN.md`, and `docs/history/stage4.md`. Full log in `docs/history/stage4.md`.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
