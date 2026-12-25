# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-26, language freeze parts 1, 1b, `Copy` and 2 done)

- **Language freeze, parts 1 and 1b — DONE (2026-12-26):** what could not change later without breaking programs is settled (SPEC §2, §3, §10): moves in loops, types that contain themselves (E0061), names of the program before those of std, one declaration for a name, reserved words, no names for arguments, the bounds decide in generic bodies, an `impl` is for every type argument, nothing declared is passed over, the place of a `{`, `pub` fields, an arm for other kinds of the errors of std, the shortest text of floats, escapes of `Debug`. A type of a program is `Copy` only with `@derive(Copy)` (SPEC §4, E0063); the text of a derived `Debug` may change, and no program may rely on overflow outside of `wrapping_*`. Tests: `settled_rules.rs`. The full suite has not run since; it runs at the end of the freeze.
- **Language freeze, part 2: canceling tasks — DONE (2026-12-26):** SPEC §9.3 has the rules, `std/core/cancel.ks` the code: `t.cancel()`, `g.cancel_all()`, `cancel_shield { }`, `io.check_canceled()`, `Canceled` in `IoError`, `RecvError` and `SendError`. `io.sleep` and `cv.wait_on` return a `Result`. Built for `BlockingIo` and `IocpIo`; `select` and `timeout` can come later without a change to the rules. Tests: `tasks_that_wait.rs`.
- **Stage 3 — CLOSED at `183c44b` (`bench/results/results.csv`, `75ca61e`):** Verdict 1t (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**); 6t geomean **1.16×**. Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
- **Stage 4.0 — DONE (`bb1394d`):** `@cold`/`cold_path()`, `--time-report`, `-g`/`-g1`, `--why-slow`/`--why-slow-json`, `--error-format=json`/`E0039`/`ksc fix`/`ksc check`/VS Code ext, partial field moves, `@reference`/`@reference_case`, `Simd[T, N]`/`Mask[T, N]` + `nbody-simd` edge bench (`1.211×` Rust-safe, `1.149×` Rust-best), `@multiversion(avx2, avx512)` + `--target-cpu`.
- **Pre-4.1 Priorities 1–3 — DONE (2026-12-21):** Per-feature review (`pre-mir-baseline`), full `ks_mir` CFG IR as sole codegen path, and 5-crate architectural refactor (`ks_codegen`, `ks_mir`, `ks_sema`, `ksc`).
- **Stage 4.1 (JSON parser + Direct State-Machine Jumps + SIMD UTF-8) — DONE (`6692aaa`, 2026-12-21):** `ks_mir/src/passes/state_machine.rs`, 32B ASCII + 16B Keiser-Lemire SIMD UTF-8 in `std/bytes_string.ks`, RFC 8259 flat-arena Tape JSON parser in `examples/json/{json,main}.ks` (verified on 108 MB `bench/json/input_500k.json`).
- **Stage 4.2 (image processing) — DONE (`201d394`, 2026-12-21)** and **`Condvar` + MPMC channels — DONE (`5215188`, 2026-12-22):** see `docs/history/stage4.md`.
- **Next up:** J's answers to the questions below, then the full suite, which ends the language freeze.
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
  - **4.3 HTTP server** and **4.4 async (`IocpIo`)** — in `examples/http`, one task for each connection (`1e9419e`).
  - **Language freeze** — parts 1, 1b and 2 **DONE (2026-12-26).**
- **Stage 5 — Platforms:** Windows x64 and Linux x64 first; includes 9b NEON multiversioning and NEON SIMD sort on ARM.
- **Stage 6 — Self-hosting:** starts with the parser only (validated against the Rust parser).

## Open questions for J

All are *proposals*, built as described; each would break programs if it changed after the freeze.

1. An error that leaves a group (`?`, `return Err(..)`) cancels its other tasks, as in Trio and Swift. The other choice is an explicit `g.cancel_all()`.
2. A `defer` or `errdefer` that uses an `Io` is shielded by itself. The other choice is a `cancel_shield` that the program must write.
3. `g.start` of a closure without a result returns `()`, so such a task cannot be canceled or waited for alone. A `Task[()]` for `let t = g.start(..)` could come later.

## Known issues

- `ksc.exe` loads MSYS2 DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so run inside `scripts/devenv.*`.
- MSYS2 `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` adds it.
- User PATH has Android NDK clang and WinLibs UCRT gcc; always use `scripts/devenv.*`.
- Parallel linking of `ksc` integration tests ran `ld` out of memory on the laptop; use `cargo test --workspace -j 1` or `cargo test -p ksc --no-fail-fast -j 1`.

- With `T: SimdElem + Q`, a call of a method of `Q` is ambiguous (E0006) if another trait of the program has the same method for that number type.
- A field moved before a `break` in a `for` or `while` is still rejected (E0011) if the field is not moved on every way out; in a `loop` it is accepted.
- A `break` of a loop inside of a `defer` is rejected (E0023), although it is safe.
- `BlockingIo` cannot interrupt a network call that has begun: a canceled task goes on until the other side answers.
- In a program that cancels, a thread that waits for a task with `BlockingIo` does not help with other tasks of the group. That can be slower than without a cancel; not measured.
- Nobody can cancel a group from inside one of its tasks, and a body that waits for its tasks one after the other sees an error only when it gets to that task. `g.wait_next(io)` is planned for that.

## Session log

### 2026-12-26: Language freeze, part 2 — canceling tasks
- A cancel is a request that stays; the waits of the task return `Canceled`, and `?` carries it. An error that leaves a group cancels the rest. A program that cancels nothing has no code for it. Full log in `docs/history/stage4.md`.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
