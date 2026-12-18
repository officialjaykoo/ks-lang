# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of `docs/HISTORY.md`. `HANDOFF.md` must not grow over time.

## Current state (2026-12-19)

- **Stage 3.5 (Region multi-thread) — IN PROGRESS (2026-12-19):**
  - **Done:** per-worker regions in `par for`/`task_group`/`thread_scope`, read-only outer region views, `E0033`/`E0035` static safety, safe per-node `RegionId[T]` (`Region.alloc_id`, `Region.get`, `Region.set` in `crates/ks_sema/src/std/region.ks` and `crates/ks_sema/src/check/methods.rs`), cycle guards across all recursive type-walking passes in `ks_sema` (`traits.rs`, `hir.rs`) and `ks_codegen` (`mod.rs`, `types.rs`, `alloc.rs`, `drop.rs`), and fair per-node `bench/binary-trees/ks/binary-trees.ks` (matching `Rust-safe`'s `bumpalo::Bump::alloc` per node, with no precomputed node count).
  - **Measured (`binary-trees`, same run, pinned 1t, byte-exact):** 1t **`0.6491×`** (KS median `3.530 s` vs `Rust-safe` `2.291 s`), 6t **`0.6006×`** (noisy, σ `7.3%`) — **below the `0.90×` floor**. The old `1.18×`/`1.51×` came from the precomputed single slice and is retired.
  - **Next for 3.5:** find where the time goes by comparing KS and `Rust-safe` IR/asm for `make_tree` and `check` (`check_tree`), before making any fix. `Region.reset()` and a `mimalloc`-style global allocator remain deferred until a Stage 4 workload shows large-chunk contention.
  - **After 3.5:** **Stage 3.6** (`par-sort` and `graph-bfs` above `0.90×` + guaranteed bounds-check elimination); `nbody` also remains open below the `0.90×` floor.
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
  - **3.5 Region multi-thread** — IN PROGRESS (per-worker regions, `E0033`/`E0035`, `RegionId[T]` per-node API + cycle guards done; fair per-node `binary-trees` measures `0.6491×` 1t / `0.6006×` 6t, below `0.90×` floor; next: compare KS vs `Rust-safe` IR/asm for `make_tree` and `check`).
  - **3.6 Floor fixes + bounds checks** — NEXT AFTER 3.5 (bring problems 9 `par-sort` and 11 `graph-bfs` above `0.90×`, plus guaranteed bounds-check elimination where a loop range proves the index in range).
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

### 2026-12-19: Stage 3.5 — per-node `RegionId[T]`, recursive-type cycle guards, and fair `binary-trees` baseline (`0.65×` 1t)
- **Stdlib & sema (`crates/ks_sema/src/std/region.ks`, `crates/ks_sema/src/check/methods.rs`):** Added `Copyable` `RegionId[T] { chunk: u32, off: u32 }` (`invalid`, `is_valid`) and `Region.alloc_id[T]` / `Region.get[T]` / `Region.set[T]` with bounds-checked chunk lookup, automatic `T` inference, and `E0035` rejection of `Drop` types.
- **Cycle guards (`ks_sema/src/{hir.rs,check/traits.rs}`, `ks_codegen/src/lower/{mod.rs,types.rs,alloc.rs,drop.rs}`):** Fixed stack overflow on structs holding `RegionId[Self]` in `ty_is_second_class` and added visited/active-stack cycle guards to all recursive type-walking passes (`ty_is_sendable`/`ty_is_sync`, `ty_can_carry_region_ref`, `HirModule::ty_needs_drop`, `ty_has_interior_mutability`, `ty_can_alias`, `estimate_ty_bytes`/`estimate_ty_words`, `ty_align`, `emit_drop_in_place`). Added `region_id_self_referential_struct_cycle_guard` alongside `region_alloc_id_recursive_tree_and_drop_rejection` in `crates/ksc/tests/stage2_region_pool.rs`; `stage2_region_pool` and `doc_examples` pass.
- **Fair `binary-trees` (`bench/binary-trees/ks/binary-trees.ks`, `bench/results/results.csv`):** Rewrote KS `binary-trees` to allocate one 16-byte `TreeNode` at a time via `r.alloc_id(...)` inside per-worker `region r` blocks (matching `Rust-safe`'s `bumpalo::Bump::alloc` per node). Same-run pinned 1t: **`0.6491×`** (KS median `3.530 s` vs `Rust-safe` `2.291 s`, byte-exact); 6t: **`0.6006×`** (noisy, σ `7.3%`) — below the `0.90×` floor. Retired the old `1.18×`/`1.51×` single-slice numbers. Stage 3.5 remains **in progress**; next step is comparing KS and `Rust-safe` IR/asm for `make_tree` and `check` before any fix.

Older session entries are archived in `docs/HISTORY.md`.
