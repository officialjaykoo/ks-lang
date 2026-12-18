# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of `docs/HISTORY.md`. `HANDOFF.md` must not grow over time.

## Current state (2026-12-19)

- **Error catalog split into per-code pages (`docs/errors/E0001.md`–`E0037.md`, `docs/errors/README.md`, `crates/ks_syntax/src/diag.rs`, `crates/ksc/tests/error_pages.rs`):**
  - All 37 codes (`E0001`–`E0037`, including `E0036` `vector for` and `E0037` `@soa`) now have individual pages included via `include_str!` in `diag.rs`; `ksc explain <code>` prints the page and `ksc explain --list` stays intact.
  - Checked `bad`/`good` examples added for `E0001`–`E0018`; `E0019`–`E0037` have Cause/Fix and await examples in part 2.
  - Replaced old `docs/errors.md` sync test in `doc_examples.rs` with `crates/ksc/tests/error_pages.rs`; `docs/errors.md` now points to `docs/errors/README.md`.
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

### 2026-12-19: Split error catalog into per-code pages (`E0001`–`E0037`) with checked `E0001`–`E0018` examples
- **Per-code error pages (`docs/errors/E0001.md`–`E0037.md`, `docs/errors/README.md`, `docs/errors.md`, `docs/guide/README.md`):** Split the error catalog into 37 individual pages (adding `E0036` and `E0037` to the catalog) with Cause/Fix prose, checked ````bad`/````good` examples for `E0001`–`E0018`, a README index table, and a pointer in `docs/errors.md`.
- **Compiler & tests (`crates/ks_syntax/src/diag.rs`, `crates/ksc/src/main.rs`, `crates/ksc/tests/error_pages.rs`, `crates/ksc/tests/doc_examples.rs`):** Switched `diag.rs` to code + title + `include_str!` from `docs/errors/E*.md`, updated `ksc explain` to print the page directly while keeping `--list` and `--list --markdown`, removed the old `errors.md` sync test from `doc_examples.rs`, and added `crates/ksc/tests/error_pages.rs`.

Older session entries are archived in `docs/HISTORY.md`.
