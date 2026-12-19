# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage3.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-19)

- **Syntax migration Step 1a — IN PROGRESS (awaiting owner IR-equivalence check, test & push):** Updated `docs/SPEC.md` and `docs/MIGRATION.md` with Rust-parity fixes, implemented required `;` + Rust tail-expression rule, `let mut` (replacing `var`), and nested `/* ... */` block comments in `ks_syntax`, and added workspace tool `scripts/ks-migrate --step 1a` to convert `.ks` files, `docs/**/*.md` fenced blocks, and `crates/ksc/tests/*.rs` embedded snippets.
- **Rust-style bitwise operators — DONE (2026-12-19):** Added `& | ^ << >>`, compound `&= |= ^= <<= >>=`, `%=`, unary `!` on integers (bitwise not) + `bool`, Rust precedence, masked shift amounts (`amt & (bit_width - 1)`), mixed-type shift RHS, arithmetic/logical `>>`, and prelude traits `BitAnd`/`BitOr`/`BitXor`/`Shl`/`Shr`/`Not` (`crates/ksc/tests/bitwise_ops.rs`, `docs/SPEC.md`, `docs/guide/08-traits-and-operators.md`).
- **Stage 3.6 (`par-sort` + `ipnsort` + AVX2 SIMD sort) — IN PROGRESS (2026-12-19):**
  - **`par-sort` fixed via `ipnsort`:** Ported Rust's `ipnsort` (`core::slice::sort::unstable`, MIT/Apache-2.0) into `std/sort.ks` and replaced `flat.push(0u64)` with `List[T].filled`, bringing 60M `u64` `par-sort` 1t from `0.5681×` up to `~0.99×` (`sort_unstable` `718–719 ms`).
  - **AVX2 SIMD sort kept off by default (`std/sort_simd.ks`):** Added prelude-only compile-time-gated AVX2 builtins (`5f97ea1`), fixed Linux ELF PIE linking with `RelocMode::PIC` (`ccadc45`), and ported Intel `x86-simd-sort` (BSD-3-Clause) 64-/32-bit AVX2 quicksort (4×-unrolled partition, `vmovmskpd`/`vmovmskps`, zero `memcpy`, in-register bitonic networks up to 64/128). On `i3-1315U` (AVX2 only, no AVX-512), AVX2 sort tied `ipnsort` (`704–719 ms` vs `718–719 ms`). Moved the AVX2 sort to `std/sort_simd.ks` reachable only through internal `__avx2_sort_*` entrypoints verified by `simd_sort`, kept default `sort_unstable` on `ipnsort`, and deferred default-enabling AVX2/AVX-512 sort in `docs/ROADMAP.md` until it beats `ipnsort` by `>= 5%` on a measured CPU (ARM NEON also deferred to macOS/ARM).
  - **`graph-bfs` sub-slicing & `extend_from_slice` (awaiting owner benchmark/push):** Added zero-bounds-check `for x in slice` lowering over `Slice[T]`/`SliceMut[T]` (reusing existing single-check `list[a..b]`/`slice[a..b]`/`slice_mut[a..b]` lowering), `List.extend_from_slice(Slice[T])` (`memcpy` for plain-data `Copy` `T`, `.copy()` loop for `Drop` `Copyable` `T`), and rewrote `bench/graph-bfs/ks/graph-bfs.ks` to match `Rust-safe` (`slicing_and_extend.rs`, `docs/SPEC.md`, `docs/guide/13-heap-memory.md`).
  - **Next in Stage 3.6:** Verify `graph-bfs` above `0.90×`, then guaranteed bounds-check elimination where a loop range proves the index in range; `nbody` also remains open below the `0.90×` floor.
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
  - **3.6 Floor fixes + bounds checks** — IN PROGRESS (`par-sort` `~0.99×` via `ipnsort`, AVX2 sort ported to `std/sort_simd.ks` off by default; next: `graph-bfs` above `0.90×` + guaranteed bounds-check elimination).
- **Stage 4 — Three real programs + async** (only the stdlib needed for 4.1–4.4; full Rust-level stdlib scope decided after the Stage-3 verdict):
  - **4.0 Explainability + partial moves (after the Stage-3 verdict, before 4.1):** performance explanation report (`ksc build --why-slow` or similar), machine-readable JSON diagnostics with fix suggestions, and the partial-field-move fix for owned structs.
  - **4.1 JSON parser** (includes SIMD UTF-8 validation).
  - **4.2 Image processing:** CLI filters on image files (not a viewer; direct real-program test of Stage 3 edges `vector for`, `@soa`, `@relaxed`).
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

### 2026-12-19: Syntax migration Step 1a — semicolons, `let mut`, nested `/* */` comments, and `ks-migrate`
- **Step 1a (`docs/{SPEC.md,MIGRATION.md,errors/E0002.md}`, `crates/ks_syntax/src/`, `scripts/ks-migrate/`, `crates/ksc/tests/smoke.rs`):** Applied Rust-parity doc fixes (`<const N: usize>`, `Fn`/`impl Fn`/`Box<dyn Fn>`, `#[repr(align(N))]`, `#[no_mangle]`/`#[export_name]`/`#[link]`, `extern "C" { ... }`, Step 3 `Copy`-by-value rule, Step 4 container renames), implemented required `;` + tail-expression rule, `let mut` (replacing `var`), and nested `/* ... */` comments in `ks_syntax`, and added `scripts/ks-migrate --step 1a` to convert the repo with zero behavior change (verified by byte-identical LLVM IR across all 17 benchmarks).

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
