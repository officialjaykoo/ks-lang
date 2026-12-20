# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage3.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-19)

- **Syntax decision (2026-12-19):** Owner reversed the Rust-syntax migration (`aa7021c` and `857d05d` reverted). Original KS syntax (newline statements, `[T]` generics, `var`, `.` paths, `inout`/`move`, `Point(x: ...)`) stays final, with 5 polish updates landed (leading-`.` multiline chains, `let x = e in r` removed from SPEC, `sink` → `move` param mode, `try_` rule + `Str.from_utf8` → `Str.try_from_utf8`, `@relaxed` → `@fast_math`, all old forms rejected with clear rename errors); Rust-habit errors with exact rewrites + `ksc fix` are planned for Stage 4.0 (`docs/DECISIONS.md`, `docs/ROADMAP.md`).
- **Stage 3.6 — IN PROGRESS (back on 3.6, 2026-12-19):**
  - **`par-sort` fixed via `ipnsort`:** Ported Rust's `ipnsort` (`core::slice::sort::unstable`, MIT/Apache-2.0) into `std/sort_unstable.ks` (with `std/sort_stable.ks`, `std/sort_radix.ks`, and `std/sort.ks`) and replaced `flat.push(0u64)` with `List[T].filled`, bringing 60M `u64` `par-sort` 1t from `0.5681×` up to `~0.99×` (`sort_unstable` `718–719 ms`).
  - **AVX2 SIMD sort kept off by default (`std/sort_simd_64.ks`, `std/sort_simd_32.ks`):** Added prelude-only compile-time-gated AVX2 builtins (`5f97ea1`), fixed Linux ELF PIE linking with `RelocMode::PIC` (`ccadc45`), and ported Intel `x86-simd-sort` (BSD-3-Clause) 64-/32-bit AVX2 quicksort. Tied `ipnsort` on `i3-1315U` (AVX2 only); deferred default-enabling in `docs/ROADMAP.md` until it beats `ipnsort` by `>= 5%` on a measured CPU (ARM NEON deferred to macOS/ARM).
  - **`graph-bfs` sub-slicing & `extend_from_slice` — DONE:** Added zero-bounds-check `for x in slice` lowering over `Slice[T]`/`SliceMut[T]`, `List.extend_from_slice(Slice[T])` (`memcpy` for plain-data `Copy` `T`), and rewrote `bench/graph-bfs/ks/graph-bfs.ks` to match `Rust-safe` (`slicing_and_extend.rs`).
  - **Guaranteed bounds-check elimination — DONE (`524ad17`):** Added sound flow-sensitive `BoundsEnv` (`crates/ks_codegen/src/lower/bounds.rs`) eliminating proven `Array`, `List` (AoS & `@soa`), `Slice`, and `SliceMut` bounds checks at codegen time (`bounds_check_elim.rs`).
  - **Next in Stage 3.6:** `nbody` (still open below the `0.90×` floor).
- **Stage 3.5 (Region multi-thread) — DONE (2026-12-19):** fair per-node `binary-trees` `1.1338×` 1t clean (`2.023 s` vs `Rust-safe` `2.294 s`, σ `4.1%`), `1.1586×` 6t noisy.
- **Error catalog split into per-code pages (`docs/errors/E0001.md`–`E0037.md`) — DONE.**
- **Stage 3.4a (`@soa`, `particles` `2.0216×` 1t) — DONE.** Stage-3 edge geomean: **`1.8830×`** (**`1.5083×`** without `#17`).
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. See `docs/SETUP.md`.

## Stage plan

- **Stage 3 — Edge proof** (verdict at 1 thread; targets: general problems 1t geomean `>= 0.95×`, edge problems each `>= 1.1×` and geomean `>= 1.2×`, no problem below `0.90×`; problem 8 `matmul` has no special target beyond general targets):
  - **3.1 Aliasing** — DONE (`struct-buffers` 15: `1.5831×` 1t clean, `1.1097×` 6t clean).
  - **3.2 Hidden-copy audit** — DONE (26-pattern IR audit, 8 fixes, `hidden_copy_audit` + M4 borrow-lock hardening).
  - **3.3 Relaxed float + `vector for`** — DONE (`spectral-norm` 2: `1.5961×` 1t clean; `float-reduce` 17: `4.5741×` 1t clean / `0.97×` vs FMA `Rust-best`; `mandelbrot` 7: `1.0132×` 1t clean vs restored BG #4 `F64x8`).
  - **3.4 `@soa`** — DONE (`particles` 16: `2.0216×` 1t clean, `1.13×` faster than manual-SoA `Rust-best`).
  - **3.5 Region multi-thread** — DONE (per-worker regions, `E0033`/`E0035`, direct-address `RegionId[T]`, mask-aligned `bump_alloc` + cold `bump_alloc_slow`, fair per-node `binary-trees` `1.1338×` 1t clean / `1.1586×` 6t noisy).
  - **3.6 Floor fixes + bounds checks** — IN PROGRESS (`par-sort` `~0.99×` via `ipnsort`, `graph-bfs` sub-slicing + `extend_from_slice` done, guaranteed bounds-check elimination implemented; next: `nbody`).
- **Stage 4 — Three real programs + async** (only the stdlib needed for 4.1–4.4; full Rust-level stdlib scope decided after the Stage-3 verdict):
  - **4.0 Explainability + partial moves + `ksc fix` (after the Stage-3 verdict, before 4.1):** performance explanation report (`ksc build --why-slow` or similar), machine-readable JSON diagnostics with fix suggestions, Coming from Rust errors with exact rewrites + `ksc fix` (auto-rewrite of `let mut`, `;`, `::`, `<T>`, `&mut`), and the partial-field-move fix for owned structs.
  - **4.1 JSON parser** (includes SIMD UTF-8 validation).
  - **4.2 Image processing:** CLI filters on image files (not a viewer; direct real-program test of Stage 3 edges `vector for`, `@soa`, `@fast_math`).
  - **Before 4.3:** `Condvar` and channels.
  - **4.3 HTTP server (`BlockingIo` + threads):** judged against idiomatic Rust `std` sync server; all I/O through `io: Io`.
  - **4.4 Async (`IocpIo` first evented backend):** measured on the same 4.3 server (`BlockingIo` vs `IocpIo` + `tokio` Rust async reference). Prerequisites: prove fixed-size stackless task frames through fn pointers & generics, make async recursion a compile error, and resolve the `Mutex` suspend-vs-OS-block contradiction.
- **Stage 5 — Platforms:** Windows x64 and Linux x64 first (`asm { }`; no WASM, no embedded, no `@no_std`). Deferred: ARM NEON SIMD sort (with macOS/ARM, `vqsort` reference) and enabling AVX2/AVX-512 SIMD sort by default once it beats `ipnsort` by `>= 5%` on a measured CPU.
- **Stage 6 — Self-hosting:** starts with the parser only (validated against the Rust parser); the Rust compiler stays as the bootstrap and reference, and whether to self-host the full compiler is decided after that.

## Open questions for J

None currently. (SPEC syntax proposals, MIT license, and `TaskGroup.start` vs `g.spawn` were all decided on 2026-12-18 and recorded in `docs/DECISIONS.md`.)

## Known issues

- `ksc.exe` loads MSYS2 DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so it must run inside the dev env.
- MSYS2's `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` works around it.
- The user PATH contains the Android NDK clang and a WinLibs UCRT gcc. Always use `scripts/devenv.*` so MSYS2 tools win.
- **Small-struct `sret` returns (open item for later):** `ks_codegen` returns all aggregate types (`f.ret_ty.is_aggregate()`) through a hidden `sret` pointer, including small 1-word structs like 8-byte `RegionId[T]`.

## Session log

### 2026-12-19: Original KS syntax polish (leading `.`, `move` param, `@fast_math`, `try_` rule) & cleanup
- **Syntax & sema (`crates/ks_syntax/src/{lexer.rs,parser/{items.rs,exprs.rs}}`, `crates/ks_sema/src/check/{methods.rs,mod.rs,mono.rs,moves.rs}`):** (1) Lexer drops statement-ending newline before a leading `.` so method chains can span lines; (2) removed doc-only `let x = e in r` from `SPEC.md`; (3) renamed `sink` parameter/receiver mode to `move` (old `sink` rejected with `E0002` pointing to `move`); (4) unified `try_` naming rule across `Option`/`Result` and renamed `Str.from_utf8` → `Str.try_from_utf8` (old name rejected pointing to `Str.try_from_utf8`); (5) renamed `@relaxed` → `@fast_math` (old attribute rejected with `E0002` pointing to `@fast_math`).
- **Stdlib, benches, tests & docs:** Updated `crates/ks_sema/src/std/*.ks`, `bench/{float-reduce,mandelbrot,spectral-norm,json}/ks/*.ks`, `crates/ksc/tests/*.rs` (plus new positive/negative polish test in `smoke.rs`), `docs/SPEC.md`, `docs/errors/{E0009,E0011}.md`, `docs/guide/`, and `docs/TESTS.md`. Added `#[allow(dead_code)]` on `struct AlignedW` in `bench/nbody/rust_best/src/main.rs` and removed temporary matmul diagnostic files.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
