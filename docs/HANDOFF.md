# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of `docs/HISTORY.md`. `HANDOFF.md` must not grow over time.

## Current state (2026-12-19)

- **Stage 3.4b part 1 (`for`-loop `nuw`/`nsw` & `@relaxed` `sqrt` FMF):**
  - Added `nuw`/`nsw` to `for`-loop induction increments (`crates/ks_codegen/src/lower/control.rs`) and propagated `@relaxed` fast-math flags (`reassoc contract`) to `Builtin::Sqrt` (`crates/ks_codegen/src/lower/exprs.rs`), with IR/runtime tests in `stage1_bench.rs` and `stage3_relaxed_float.rs`.
  - Tried and rejected `@relaxed` on `bench/nbody/ks/nbody.ks` `advance`: it triggered VF=4 LoopVectorizer on the short `for j in (i+1)..5` inner loop, doubling FP stack memory ops (`31 -> 60`) and running ~12% slower (`2.38–2.57 s` vs `2.13–2.15 s` without `@relaxed`). `nbody.ks` is unchanged. Next: Stage 3.4b part 2 (full unroll of small nested constant-trip loops without `phi <20 x double>` spills).
- **Error catalog split into per-code pages (`docs/errors/E0001.md`–`E0037.md`, `docs/errors/README.md`, `crates/ks_syntax/src/diag.rs`, `crates/ksc/tests/error_pages.rs`) — DONE.**
- **Stage 3.4a (`vector for` safety fix, `@soa`, Problem 16 `particles` bench, `SCOPE.md` spelling fix) is DONE (2026-12-18).**
  - **Updated Stage-3 edge geomean (5 clean 1t verdicts: #15 `1.5831×`, #2 `1.5961×`, #7 `1.0132×`, #16 `2.0216×`, #17 `4.5741×`):** **`1.8830×`** (**`1.5083×` without `#17`**).
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. See `docs/SETUP.md`.

## Stage plan

- **Stage 3 — Edge proof** (verdict at 1 thread; targets: general problems 1t geomean `>= 0.95×`, edge problems each `>= 1.1×` and geomean `>= 1.2×`, no problem below `0.90×`; problem 8 `matmul` has no special target beyond general targets):
  - **3.1 Aliasing** — DONE (`struct-buffers` 15: `1.5831×` 1t clean, `1.1097×` 6t clean).
  - **3.2 Hidden-copy audit** — DONE (26-pattern IR audit, 8 fixes, `stage3_hidden_copy_audit` + M4 borrow-lock hardening).
  - **3.3 Relaxed float + `vector for`** — DONE (`spectral-norm` 2: `1.5961×` 1t clean; `float-reduce` 17: `4.5741×` 1t clean / `0.97×` vs FMA `Rust-best`; `mandelbrot` 7: `1.0132×` 1t clean vs restored BG #4 `F64x8`).
  - **3.4 `@soa`** — DONE (`particles` 16: `2.0216×` 1t clean, `1.13×` faster than manual-SoA `Rust-best`).
  - **3.5 Region multi-thread** — NEXT.
  - **3.6 Floor fixes + bounds checks:** bring problems 9 (`par-sort`) and 11 (`graph-bfs`) above `0.90×`, plus guaranteed bounds-check elimination where a loop range proves the index in range.
- **Stage 4 — Three real programs + async** (only the stdlib needed for 4.1–4.4; full Rust-level stdlib scope decided after the Stage-3 verdict):
  - **4.0 Explainability + partial moves (after the Stage-3 verdict, before 4.1):** performance explanation report (`ksc build --why-slow` or similar), machine-readable JSON diagnostics with fix suggestions, and the partial-field-move fix for owned structs.
  - **4.1 JSON parser** (includes SIMD UTF-8 validation).
  - **4.2 Image processing:** CLI filters on image files (not a viewer; direct real-program test of Stage 3 edges `vector for`, `@soa`, `@relaxed`).
  - **Before 4.3:** `Condvar` and channels.
  - **4.3 HTTP server (`BlockingIo` + threads):** judged against idiomatic Rust `std` sync server; all I/O through `io: Io`.
  - **4.4 Async (`IocpIo` first evented backend):** measured on the same 4.3 server (`BlockingIo` vs `IocpIo` + `tokio` Rust async reference). Prerequisites: prove fixed-size stackless task frames through fn pointers & generics, make async recursion a compile error, and resolve the `Mutex` suspend-vs-OS-block contradiction.
- **Stage 5 — Platforms:** Windows x64 and Linux x64 first (`asm { }`; no WASM, no embedded, no `@no_std`).
- **Stage 6 — Self-hosting:** starts with the parser only (validated against the Rust parser); the Rust compiler stays as the bootstrap and reference, and whether to self-host the full compiler is decided after that.

## Open questions for J

None currently. (SPEC syntax proposals, MIT license, and `TaskGroup.start` vs `g.spawn` were all decided on 2026-12-18 and recorded in `docs/DECISIONS.md`.)

## Known issues

- `ksc.exe` loads MSYS2 DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so it must run inside the dev env.
- MSYS2's `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` works around it.
- The user PATH contains the Android NDK clang and a WinLibs UCRT gcc. Always use `scripts/devenv.*` so MSYS2 tools win.

## Session log

### 2026-12-19: Stage 3.4b part 1 — `for`-loop `nuw`/`nsw` and `@relaxed` `sqrt` FMF (`@relaxed` on `nbody` rejected)
- **Codegen (`crates/ks_codegen/src/lower/{control,exprs}.rs`):** Emitted `build_int_nuw_add` / `build_int_nsw_add` on `for`-loop induction increments (proven non-wrapping by `cur < end`) for better LLVM SCEV trip-count analysis, and propagated `@relaxed` (`reassoc contract`) fast-math flags to `Builtin::Sqrt` (`llvm.sqrt.f64`).
- **`nbody` diagnosis:** Adding `@relaxed` to `advance` in `bench/nbody/ks/nbody.ks` was tried and rejected: LLVM's LoopVectorizer vectorized the short `for j in (i+1)..5` inner loop at VF=4 (falling back to scalar epilogue on 60% of pairs), doubling FP stack memory ops (`31 -> 60`) and running ~12% slower (`2.38–2.57 s` vs `2.13–2.15 s` without `@relaxed`). Reverted `nbody.ks`; next is Stage 3.4b part 2 (full unroll of small nested constant-trip loops).
- **Tests (`crates/ksc/tests/{stage1_bench,stage3_relaxed_float}.rs`):** Kept `nuw`/`nsw` and byte-exact `nbody 1000` checks in `stage1_bench.rs`; moved the `@relaxed` `llvm.sqrt` `reassoc contract` IR check to `stage3_relaxed_float.rs`.

Older session entries are archived in `docs/HISTORY.md`.
