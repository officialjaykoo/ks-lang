# Test Suite Map (`crates/ksc/tests`)

Run only the tests related to your change: `cargo test -p ksc --test <name>`.
Run the full suite sequentially to avoid `ld` running out of memory during parallel linking on the 8 GB-class laptop: `cargo test -p ksc --no-fail-fast -j 1`.

- `bench_and_bounds.rs` — `Array.filled`, contextual `for` index inference, `spectral-norm` / `fannkuch-redux` parity, OOB array abort, and `nbody` proven bounds / `nuw`/`nsw` / unroll IR.
- `bitwise_ops.rs` — Rust-style `& | ^ << >>`, unary `!` on integers and `bool`, compound `%= &= |= ^= <<= >>=`, Rust precedence, masked shift-by-width, `&` call-mark vs binary `&`, and user-type operator traits (`BitXor`, `Add`, ...).
- `bounds_check_elim.rs` — Guaranteed bounds-check elimination IR assertions (zero `llvm.trap` for `0..xs.len()`, `a..xs.len()`, guarded `b <= xs.len()`, early-exit `b > xs.len()`, dominating `if i < xs.len()`, `while i < xs.len()`, `let n = xs.len()`, `Array[T, N]` comptime `N`, `@soa List`), negative IR assertions where checks must stay (resized in loop, `inout` call, unknown bound, mutated `while` index), and runtime OOB panics.
- `closures_and_iter.rs` — Closures (`let`/`&`/`move` captures), `Box[fn(..)]`, `Iter` adapters/consumers, container iterators, escape rejections (`E0024`/`E0026`), and LLVM IR inlining.
- `cold_attr.rs` — `@cold` attribute and `cold_path()` branch-weight lowering and IR checks.
- `comptime.rs` — `comptime` HIR interpreter, `comptime let`/`comptime { ... }`, `[comptime N: usize]` generics, parameter specialization IR, and purity/limit rejections (`E0029`/`E0030`).
- `debug_info.rs` — `-g` / `-g1` DWARF/CodeView debug info metadata, line tables, and local variable declarations (including `Simd`/`Mask` vector types).
- `diag_json.rs` — `--error-format=json` machine-readable diagnostics and structured fix suggestions.
- `doc_examples.rs` — Extracts and compiles/runs every `ks` code block across all 21 chapters in `docs/guide/`.
- `enums_methods_moves.rs` — `enum`/`match` exhaustiveness (including qualified variants and tuples), `impl`/methods (`self`/`inout self`/`move self`), move checking, and `ksc test`.
- `error_pages.rs` — Verifies `docs/errors/E0001.md`–`E0039.md` and `docs/errors/README.md` match `diag.rs` and that every page's `bad`/`good` examples fail/pass with the exact code.
- `fmt_and_derive.rs` — `Show`/`Debug` traits, compile-time `f"..."` format strings (`E0027`), `@derive(...)` (`E0028`), and `env.args()` / `io.args()`.
- `generics_option_result.rs` — Monomorphized generics (`type`, `enum`, `fn`, `impl`), `Option[T]`/`Result[T, E]`, postfix `?`, and tuples.
- `heap_and_alias.rs` — `Drop`/drop flags/`defer`/`errdefer`, `Box`/`List`/`Bytes`/`String`/`Map`/`Set`/`Slice`, short-circuit `&&`/`||`, zero-copy nested `List` indexing, pointer provenance, and scoped `!alias.scope`/`!noalias` IR.
- `hidden_copy_audit.rs` — 26-pattern IR audit for zero-copy `iter()`/`with_mut`/`match`/`swap` and exact-once copies, plus `borrow_locked` and `PlacePath` exclusivity safety tests.
- `light_equivalence.rs` — `@reference(plain_fn[, tol = x])` and `@reference_case(...)` deterministic equivalence testing in `ksc test`.
- `modules.rs` — Multi-file `use` loading, `pub` visibility, and missing/private module/item diagnostics (`E0020`/`E0021`).
- `multiversion.rs` — `@multiversion(avx2, avx512)` CPUID+XGETBV runtime dispatch, `--target-cpu`, `KS_MV_DEBUG`, outlined helper feature propagation, vector/sret/inout ABI forwarding, and recursion.
- `par_and_sort.rs` — `par for` (ranges, slices, reductions, `chunks_mut`, `split_at_offsets_mut`), `task_group`, `E0034` race rejections, and `sort`/`sort_unstable` correctness and randomized hardening.
- `partial_moves.rs` — Partial field moves out of owned structs, borrowed non-`Copy` `let`/`inout` parameter checks, and prelude diagnostic spans.
- `primitives_io_diag.rs` — All integer/float/`char` primitives and `to_T`/`try_to_T`/`wrapping_to_T`/`truncated_to_T` casts, `Index`, `Io`/`BlockingIo`, error codes, and `ksc explain`.
- `rc_and_arc.rs` — `Rc`/`RcWeak` and `Arc`/`ArcWeak` refcounting, copy-on-write `make_mut`, `@align(N)`, `E0033` `Sendable`/`Sync` checks, and `noalias` suppression.
- `region_and_pool.rs` — `region r` bump arena, `RegionBox`/`RegionId`, `E0035` escape/`Drop` rejections, recursive type-walk cycle guards, `Pool[T]` generational slab, and opt-in alloc counters.
- `relaxed_float.rs` — `@fast_math` blocks and functions, LLVM `reassoc contract` fast-math flags (including `sqrt`), strict-mode NaN/Inf preservation, and SIMD accumulator reduction IR.
- `rust_habits_and_fix.rs` — Coming-from-Rust diagnostics (`E0039`), `String.len()` hint + fix, `ksc fix` auto-rewrites, and `ksc check`.
- `simd_sort.rs` — Prelude-only AVX2 SIMD builtins, compile-time `+avx2` gate IR (`emit_ir_with_avx2_override`), and `__avx2_sort_*` parity with `ipnsort` across `u64`/`i64`/`u32`/`i32`.
- `simd_type.rs` — `Simd[T, N]` and `Mask[T, N]` ops, `table_lookup_16`, masked shifts, wrapping int ops, memory/container/closure/generic alignment, `extern`/`@export` rejection, and IR shape.
- `slicing_and_extend.rs` — Sub-slicing (`list[a..b]`, `slice[a..b]`, `slice_mut[a..b]`, empty/nested/OOB traps), zero-bounds-check `for x in slice` IR, and `List.extend_from_slice` (`memcpy` for `Copy`, deep copy for `Drop`).
- `smoke.rs` — Toolchain smoke test (`ksc smoke` builds, links, and runs a native executable via LLVM 23) plus syntax polish checks (leading `.` chains, `move` params, `@fast_math`, `Str.try_from_utf8`, and old-form diagnostics).
- `soa.rs` — `@soa` `List[T]` struct-of-arrays layout, per-field `!alias.scope`/`!noalias` IR, gather/scatter and virtual iterator projections, and `E0037` rejections.
- `threads_and_sync.rs` — `thread_spawn`, `thread_scope`, `Sendable`/`Sync` (`E0033`), `Mutex`/`RwLock` (including `with_mut`), and `Atomic*` operations.
- `time_report.rs` — `ksc build --time-report` phase timings and slowest/largest function listing.
- `traits.rs` — `trait` declarations, default methods, associated types, generic bounds, operator traits (`Add`..`Ord`), coherence (`E0017`), and orphan rule (`E0018`).
- `unsafe_ffi.rs` — `unsafe` blocks/fns (`E0031`), raw `*T`, `extern "C" fn`, `@c`, `@export`, C callbacks (`E0032`), conflicting `extern` declarations (`E0038`), `CString`, and `noalias` suppression at FFI boundaries.
- `value_semantics_nbody.rs` — Immutable `let`, call-site `&` `inout` mark, exclusivity checks, basic struct/loop execution, and `nbody` reference parity.
- `vector_for.rs` — `vector for` SPMD `<W x T>` IR (default and explicit widths), lane-masked `if`/`while` trap safety, unaligned/odd slices, and `E0036` rejections.
- `why_slow.rs` — `--why-slow` and `--why-slow-json` LLVM optimization remarks mapped to KS source lines and remaining bounds-check/copy reporting.
