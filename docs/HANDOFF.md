# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-22, Condvar + MPMC channels & docs sync complete)

- **Stage 3 — CLOSED at `183c44b` (`bench/results/results.csv`, `75ca61e`):** Verdict 1t (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**); 6t geomean **1.16×**. Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
- **Stage 4.0 — DONE (`bb1394d`):** `@cold`/`cold_path()`, `--time-report`, `-g`/`-g1`, `--why-slow`/`--why-slow-json`, `--error-format=json`/`E0039`/`ksc fix`/`ksc check`/VS Code ext, partial field moves, `@reference`/`@reference_case`, `Simd[T, N]`/`Mask[T, N]` + `nbody-simd` edge bench (`1.211×` Rust-safe, `1.149×` Rust-best), `@multiversion(avx2, avx512)` + `--target-cpu`.
- **Pre-4.1 Priorities 1–3 — DONE (2026-12-21):** Per-feature review (`pre-mir-baseline`), full `ks_mir` CFG IR as sole codegen path, and 5-crate architectural refactor (`ks_codegen`, `ks_mir`, `ks_sema`, `ksc`).
- **Stage 4.1 (JSON parser + Direct State-Machine Jumps + SIMD UTF-8) — DONE (`6692aaa`, 2026-12-21):** `ks_mir/src/passes/state_machine.rs`, 32B ASCII + 16B Keiser-Lemire SIMD UTF-8 in `std/bytes_string.ks`, RFC 8259 flat-arena Tape JSON parser in `examples/json/{json,main}.ks` (verified on 108 MB `bench/json/input_500k.json`).
- **Stage 4.2 (Image processing + binary file I/O + float literal suffixes) — DONE (`201d394`, 2026-12-21):**
  - Added Rust-style `f32`/`f64` float literal suffixes (`0.0f32`, `0.1_f32`, `1.0e-4f64`) across `ks_syntax` and `ks_sema`.
  - Added `BlockingIo.read_file_bytes` / `write_file_bytes` in `std/core.ks` for binary PPM (`P6`) and Stage 4.3 HTTP binary I/O.
  - Implemented pure-KS image processing library & CLI in `examples/imgproc/{imgproc,main}.ks` (`@soa` `Pixel`, `@fast_math` color filters: `grayscale`/`contrast`/`sepia`, 2D `vector for` separable 5-tap Gaussian `blur` and 3×3 `sobel`).
- **Before 4.3 (`Condvar` + MPMC channels) — DONE (`5215188`, 2026-12-22):**
  - Added sequence-counter futex `Condvar` (`new`, `wait[T](inout guard)`, `notify_one`, `notify_all`; Win32 `WaitOnAddress`/`WakeByAddressSingle`/`WakeByAddressAll` and Linux `SYS_futex`), with `Condvar` marked interior-mutable in `ks_codegen` to suppress `noalias`/`readonly`.
  - Added bounded (`cap > 0`) and unbounded (`cap == 0`) MPMC channels in `std/sync.ks`: `channel[T](cap) -> (Sender[T], Receiver[T])`, `Sender[T]` (`clone`, `send`, `close`), `Receiver[T]` (`clone`, `recv`, `try_recv`), and `SendError`/`RecvError`/`TryRecvError`, with `Sendable`/`Sync` propagation and `crates/ksc/tests/condvar_and_channels.rs`.
- **Docs sync — DONE (2026-12-22):** Synchronized all documents under `docs/` (`DESIGN`, `SPEC`, `SCOPE`, `ROADMAP`, `BENCH`, `TESTS`, `HISTORY`, `HANDOFF`, `errors.md`, and `docs/guide/*`) with the latest codebase and removed cross-document contradictions.
- **Next up:** Stage 4.3 HTTP server (`BlockingIo` + threads, all I/O through `io: Io`).
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. Run full verification with `.\scripts\verify.ps1` (or `.\scripts\verify.ps1 -Bench`); uses `-j 1` because parallel linking ran `ld` out of memory on the laptop.

## Stage plan

- **Stage 3 — Edge proof** — **CLOSED at `183c44b`** (verdict in `bench/results/results.csv`, `75ca61e`).
- **Stage 4 — Three real programs + async:**
  - **4.0 Explainability, tooling, SIMD & dispatch** — **DONE (`bb1394d`).**
  - **Pre-4.1 engineering (J decision 2026-12-20):**
    1. Per-feature code review & bug fixes with regression tests — **DONE (`d2edd1e`, `pre-mir-baseline`).**
    2. **MIR (CFG IR between HIR and LLVM)** — **DONE (2026-12-21, Stages 1–6D complete; MIR is the sole codegen path, 0 `Unlowered` fns, 17-bench IR A/B verified).**
    3. **Per-crate refactor of what remains after MIR** — **DONE (2026-12-21, `ks_codegen`, `ks_mir`, `ks_sema`, `ksc` reorganized; 0 warnings, 17-bench IR A/B green).**
  - **4.1 JSON parser** (with SIMD UTF-8 validation and direct state-machine jumps) — **DONE (`6692aaa`, 2026-12-21).**
  - **4.2 Image processing** (CLI filters testing `vector for`, `@soa`, `@fast_math`) — **DONE (`201d394`, 2026-12-21).**
  - **Before 4.3:** `Condvar` and bounded/unbounded MPMC channels — **DONE (`5215188`, 2026-12-22).**
  - **4.3 HTTP server (`BlockingIo` + threads)** via `io: Io` — **NEXT.**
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

### 2026-12-22: Condvar + MPMC channels (`5215188`) and full `docs/` synchronization
- Synced all active documents under `docs/` (`DESIGN.md`, `SPEC.md`, `SCOPE.md`, `ROADMAP.md`, `BENCH.md`, `TESTS.md`, `HISTORY.md`, `HANDOFF.md`, `errors.md`, and `docs/guide/{README,01,02,11,18}.md`) to the latest codebase including Stage 4.1–4.2 and `Condvar` + MPMC channels, removing cross-doc contradictions (`--explain-opt` -> `--why-slow`, `Vec[T, N]` -> `Simd[T, N]`, C baseline & open-question leftovers, `Rc`/`Arc` method names, missing test entries, and Stage 4 progress). Full log in `docs/history/stage4.md`.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
