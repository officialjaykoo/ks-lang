# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-21, pre-MIR baseline)

- **Stage 3 — CLOSED at `183c44b` (`bench/results/results.csv`, `75ca61e`):** Verdict 1t (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**); 6t geomean **1.16×**. Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
- **Stage 4.0 — DONE (`bb1394d`):** `@cold`/`cold_path()`, `--time-report`, `-g`/`-g1`, `--why-slow`/`--why-slow-json`, `--error-format=json`/`E0039`/`ksc fix`/`ksc check`/VS Code ext, partial field moves, `@reference`/`@reference_case`, `Simd[T, N]`/`Mask[T, N]` + `nbody-simd` edge bench (`1.211×` Rust-safe, `1.149×` Rust-best), `@multiversion(avx2, avx512)` + `--target-cpu`.
- **Pre-4.1 Priority 1 (per-feature code review) — DONE (2026-12-21):** Completed all 13 feature chunks + 2 deep-dives (`@soa` and SIMD/Radix sort). Fixed soundness, UB, leak, ABI/alignment, concurrency, and diagnostic bugs across `ks_syntax`, `ks_sema`, `ks_codegen`, `ks_pool.c`, and `ksc`; locked every fix with 13 `review_*.rs` regression suites. Full `cargo test --workspace -j 1` green.
- **Next up — Pre-4.1 Priority 2 (MIR):** Ready to tag `pre-mir-baseline`, verify 17-bench IR baseline with `ir-ab.ps1`, and design/implement `ks_mir` in incremental chunks under an opt-in `--mir` path before switching default codegen.
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. Run full test suite with `cargo test --workspace -j 1` or `cargo test -p ksc --no-fail-fast -j 1` (parallel linking ran `ld` out of memory on the laptop).

## Stage plan

- **Stage 3 — Edge proof** — **CLOSED at `183c44b`** (verdict in `bench/results/results.csv`, `75ca61e`).
- **Stage 4 — Three real programs + async:**
  - **4.0 Explainability, tooling, SIMD & dispatch** — **DONE (`bb1394d`).**
  - **Pre-4.1 engineering (J decision 2026-12-20):**
    1. Per-feature code review & bug fixes with regression tests — **DONE (2026-12-21, 13 chunks + 2 deep-dives).**
    2. **MIR (CFG IR between HIR and LLVM)** — **NEXT.** Implement in incremental chunks under `--mir`, each checked with full test suite + `ir-ab.ps1` 17-bench IR diff (and bench A/B on later chunks).
    3. Per-crate refactor of what remains after MIR.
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

### 2026-12-21: Pre-4.1 Priority 1 (per-feature code review) complete — pre-MIR baseline
- Completed all 13 feature chunks + 2 deep-dives (`@soa`, SIMD/Radix sort), added 13 `review_*.rs` regression suites, verified `cargo test --workspace -j 1` green, and synced `HANDOFF.md`, `TESTS.md`, and `docs/history/stage4.md` ahead of MIR (Priority 2). Full log in `docs/history/stage4.md`.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
