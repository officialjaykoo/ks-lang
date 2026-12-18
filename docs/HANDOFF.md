# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of `docs/HISTORY.md`. `HANDOFF.md` must not grow over time.

## Current state (2026-12-19)

- **Stage 3.5 (Region multi-thread) — DONE (2026-12-19):**
  - **Fair per-node `binary-trees` (same run, pinned 1t, byte-exact):** 1t **`1.1338×`** (KS median `2.023 s` vs `Rust-safe` `2.294 s`, σ `4.1%`), 6t **`1.1586×`** (noisy, σ `6.3%`/`7.9%`) — up from `0.6491×` 1t (`3.530 s`) after diagnosing and fixing the IR/asm bottlenecks.
  - **Cause & fix:** IR/asm comparison against `Rust-safe` (`bumpalo`) traced the `0.65×` gap to per-read `old_chunks` lookup and bounds checks in `Region.get` (60 vs 25 insns in `check_tree`), alignment modulo (`%`) in `bump_alloc`, and the chunk-growth slow path (`malloc` + `List__grow__RegionChunk`) inlined into recursive `make_tree`. Fixed by storing the node's direct address in `RegionId[T] { ptr: usize }` (`0` = invalid, plain load/store in `get`/`set`, `E0035` escape & `Drop` rejection + `E0033` non-`Sendable` preserved), switching `bump_alloc` to power-of-two mask alignment, and outlining chunk growth into a `cold` + `noinline` `Region.bump_alloc_slow`.
  - **Open item for later (not fixed here):** small-struct returns (such as 8-byte `RegionId[TreeNode]` in `make_tree`) still return through a hidden `sret` pointer because `ks_codegen` uses `sret` for all aggregate returns (`f.ret_ty.is_aggregate()`).
  - **Next:** **Stage 3.6** (`par-sort` and `graph-bfs` above `0.90×` + guaranteed bounds-check elimination); `nbody` also remains open below the `0.90×` floor. `Region.reset()` and a `mimalloc`-style global allocator remain deferred until a Stage 4 workload shows large-chunk contention.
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
  - **3.5 Region multi-thread** — DONE (per-worker regions, `E0033`/`E0035`, direct-address `RegionId[T]`, mask-aligned `bump_alloc` + cold `bump_alloc_slow`, fair per-node `binary-trees` `1.1338×` 1t clean / `1.1586×` 6t noisy; small-struct `sret` return ABI left as an open item for later).
  - **3.6 Floor fixes + bounds checks** — NEXT (bring problems 9 `par-sort` and 11 `graph-bfs` above `0.90×`, plus guaranteed bounds-check elimination where a loop range proves the index in range).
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
- **Small-struct `sret` returns (open item for later):** `ks_codegen` returns all aggregate types (`f.ret_ty.is_aggregate()`) through a hidden `sret` pointer, including small 1-word structs like 8-byte `RegionId[T]`.

## Session log

### 2026-12-19: Stage 3.5 done — direct-address `RegionId[T]`, mask-aligned `bump_alloc` + cold slow path, `binary-trees` `1.1338×` 1t
- **Diagnosis:** Compared optimized KS IR/asm against `Rust-safe` (`bumpalo`) on `make_tree` and `check_tree`. Found three causes for the `0.6491×` 1t baseline: (1) per-read `old_chunks` lookup and bounds checks in `Region.get` (60 vs 25 insns, 7 vs 2 branches in `check_tree`), (2) alignment modulo (`%`) in `bump_alloc`, and (3) the chunk-growth slow path (`malloc` + `List__grow__RegionChunk`) inlined into recursive `make_tree` (147 IR lines vs 57 asm insns). Also noted that 8-byte `RegionId[TreeNode]` still returns via hidden `sret` (`f.ret_ty.is_aggregate()`), recorded as an open item for later.
- **Fix (`crates/ks_sema/src/std/region.ks`, `crates/ks_sema/src/check/traits.rs`, `crates/ks_codegen/src/lower/mod.rs`, `crates/ksc/tests/stage2_region_pool.rs`, `docs/guide/21-regions-and-pools.md`):** Switched `RegionId[T]` to `{ ptr: usize }` (`0` = invalid) so `Region.get`/`set` compile to direct loads/stores with no chunk lookup or bounds check while `E0035` escape/`Drop` rejection and `E0033` non-`Sendable` keep handles inside their region. Replaced `%` in `bump_alloc` with power-of-two bitmask alignment and moved chunk growth into a `cold` + `noinline` `Region.bump_alloc_slow`. Added `E0035` escape test for `RegionId[T]`; `stage2_region_pool` and `doc_examples` pass.
- **Benchmark (`binary-trees`, same run, pinned 1t, byte-exact, `bench/results/results.csv`):** 1t **`1.1338×`** (KS median `2.023 s` vs `Rust-safe` `2.294 s`, σ `4.1%`), 6t **`1.1586×`** (noisy, σ `6.3%`/`7.9%`). Marked Stage 3.5 **DONE**; next is Stage 3.6.

Older session entries are archived in `docs/HISTORY.md`.
