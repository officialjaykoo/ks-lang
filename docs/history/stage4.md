# Stage 4 Session History (newest first)

For current state, stage plan, open questions, and known issues, see `docs/HANDOFF.md`.

## 2026-12-26: Language freeze, part 2 — canceling tasks
- **Rules (SPEC §9.3, all proposals of this session):** a cancel is a request and stays until the task ends (Trio, Swift; Zig delivers it once, and code that drops that error hangs). A wait with an `Io` returns its result or `Canceled`, never both. `t.wait` and the end of a group wait to the end, since tasks borrow. An error that leaves a group cancels its other tasks; an error that a task returns does nothing by itself. `cancel_shield { }` is a block with a value; a `defer` that uses an `Io` has a shield by itself, as `?` is not allowed there. Threads and the body of a `par for` are not canceled.
- **Changed for programs:** `io.sleep` and `cv.wait_on` return `Result[(), IoError]`; `RecvError` and `SendError` have `Canceled`; `cancel_shield` is a keyword.
- **How (`std/core/cancel.ks`):** a task has flags at 12 of its block (canceled, and how many shields are open), and a place in the list of its group; a group has a place in the list of its task. A cancel goes down these lists and wakes whoever sleeps. The current task is in the storage of the thread. `IocpIo` asks the system to give up an operation (`CancelIoEx`) and still waits until it is done with the buffer. A thread of `BlockingIo` sleeps on a word that the cancel changes.
- **Cost:** `__cancels()` is known when the program is built, and conditions with it are decided before the frames are laid out. Of 36 programs of `bench` and `examples` 28 have the same IR. The parser differs as its source does. The other 7 use tasks that wait, channels or results of tasks: `io.sleep` returns a value now, and the frame of a wait for a channel is 8 to 16 bytes larger. Not measured in time.
- **Found on the way:** a cancel added 1 to the word a thread slept on, which for the result of a task meant "done", so a wait returned an old value once in 15 runs; it adds 256 now. With `BlockingIo` a thread that waited for a task could start another one of the group that ends only when it is canceled after that wait; in programs that cancel it runs only the task it waits for.
- **Tests:** five programs in `tests/waiting` (`cancel_*.ks`), with random schedules, 1, 2 and all threads, and both `Io`s: every wait, races of the cancel with a value, a timer and an answer from the network, buffers after a canceled read, nested groups, an `Io` of the program.
- **`select` and `timeout`** (not built): a timeout is a cancel by a timer for one block; `select` puts one node into several lists and takes it out of the others, which a canceled wait does already.

## 2026-12-26: `Copy` only with `@derive(Copy)`
- **The rule (decided by J):** a `type` or `enum` of a program is `Copy` only with `@derive(Copy)`, which includes `Copyable`. A part that is not `Copy`, or a `Drop`, is an error at the declaration (E0063). A generic type is `Copy` if its arguments are. Numbers, tuples, arrays, `Simd`, closures and the types of std are as before. So a new field of type `String` breaks the declaration of a type and not its users.
- **Two questions instead of one:** `ty_is_copy` was `!ty_needs_drop`, and also chose how values are read. Now `ty_is_copy` (`check/copies.rs`) says what a program may do, and `owns_nothing` how it is done. The IR of all 36 programs of `bench` and `examples` is the same. In between, `aliasing-kernel` had lost the proof for an index, as a loop over a type without the derive lent its elements instead of reading them; loops read whatever owns nothing by value now.
- **Errors:** a use after a move names `@derive(Copy)`, and `ksc fix` adds it to the type and to the types in it, if all of them are in the same file and none has an `impl Copyable`. It converted `bench` and `examples` by itself.
- **Converted:** 2 types in `bench/aliasing-kernel`, 1 in `nbody`, 3 files of the KS parser, `examples/json`, and about 30 programs in the tests. Of 6545 programs and pieces of programs in the repository 32 give another result; all of these were looked at.
- SPEC says too that the text of a derived `Debug` may change, and that a program must not rely on overflow outside of `wrapping_*`.

## 2026-12-26: Language freeze, part 1b — the open questions of part 1
- **Names of arguments:** `P.mk(b: 1, a: 5)` passed `a = 1`. A name in a call of a function or method, also of std, is an error (E0009, `check/arg_names.rs`): only fields have names, as functions never took them. `ksc fix` removes names that are right. The values of a variant have all a name or none, and a field given twice is an error.
- **Generic bodies:** with `T: Q`, `t.go()` is the `go` of `Q`, not one of the type, of a field or of another trait. The check with stand-ins notes the trait of each call; only if a copy called something else is the program checked a second time with these traits (`check/bound_calls.rs`). Two bounds with the same method are ambiguous (E0006).
- **Words:** `async await as const static where yield try mod dyn macro` cannot be declared (E0002), nor `f16 bf16 f128 i256 u256` (E0007). `sink` is an ordinary name again; it was only there to say that it is called `move` now.
- **Passed over before, errors now:** a name declared twice in a file in whatever way (type and function, `use` and own item); `Some`, `None`, `Ok`, `Err` as a name; `impl Q for List[i64]`, which was there for every `List[T]` (E0016); type parameters of a trait and type arguments for one; `pub` on an `impl`, a `use`, a `comptime` block or a method of a trait; parameters and a result of `main`; methods `copy` and `drop` outside their traits; a function named like a variant, a method named like a field with a function; the same method in two `impl` blocks; a type parameter named like an associated type or used like a type of the same name.
- **Errors of std:** a `match` on any enum of std whose name ends with `Error` needs an arm for all others. `Ordering` stays closed.
- **`break` and `continue`** outside of a loop are E0062, with a place. A field moved right before a `break` is accepted if every way out of the loop agrees which fields are moved.
- **Checked:** 2356 programs of the repository, docs and tests give the same result as before, except one that uses `sink` as a name. The IR of the benchmarks is the same; only the parser in KS differs, as its source does. `bench/parser` `compare` finds no difference.

## 2026-12-26: Language freeze, part 1 — what would break programs if it changed later
- **Wrong programs that were accepted:** a value moved in a loop could be used again in a later iteration or after a `break` (E0011 now, `check/moves.rs`); a type could contain itself by value (E0061, `check/sizes.rs`); a value that a `defer` uses could be moved before the scope ends. A move in a `match` arm that returns no longer counts after the `match`. About 80 more wrong programs (moves, views, missing returns, dead code) were tried and are rejected.
- **A function named like one of C** (`sqrt`, `floor`, `pow`) was computed by LLVM as if it were that one: `fn sqrt(a: f64) -> f64 { a }` gave 2 for 4. a KS function with a name that LLVM knows now gets another symbol (`c_names.rs`).
- **Names:** in code of a program its own names come before those of std, also for methods (own methods, own traits, then std); code of std, derived code and loops see only std's. Two `use` lines with one name are an error (E0007). `self`, `Self`, `vector`, `select`, `timeout`, `cancel_shield` and `ensures` cannot be declared.
- **Syntax:** an opening `{` on a later line than its construct is an error, which `ksc fix` corrects; the parser goes on after it, so all are fixed at once. Blocks of their own (`=> {`, `= {`) may start on any line.
- **Fields** are private to their module without `pub`. A `match` on `IoError` outside std needs an arm for all others (`can_grow` in `check/patterns.rs`).
- **Output:** `{x}` of `f64` and `f32` is the shortest text that reads back (Schubfach, in `std/core/text.ks`; 400,000 random numbers compared with Python); it was `%g` with 6 digits. `{x:?}` escapes every control character.
- **Converted:** 4 `{` in `bench` and 1 in the tests; 140 `pub` in `bench/parser`, 13 in `examples`, 7 in the tests, 2 in the guide; 13 repeated `use` lines in 5 programs of the tests; 1 test function named `vector`. Nothing in std. `bench/parser/ks` has the new parser rules; `compare` finds no difference to the Rust parser.

## 2026-12-22: Condvar + MPMC channels (`5215188`) and full `docs/` synchronization
- **`Condvar` & MPMC channels (`5215188`):** Added sequence-counter futex `Condvar` (`new`, `wait[T](inout guard)`, `notify_one`, `notify_all`; Win32 `WaitOnAddress`/`WakeByAddressSingle`/`WakeByAddressAll` and Linux `SYS_futex`) and bounded/unbounded MPMC channels (`channel[T](cap)`, `Sender[T]`, `Receiver[T]`, `SendError`, `RecvError`, `TryRecvError`) in `std/sync.ks`, with interior-mutability `noalias`/`readonly` suppression on `Condvar`, `Sendable`/`Sync` propagation on `Sender`/`Receiver`, and integration test `crates/ksc/tests/condvar_and_channels.rs`.
- **Full `docs/` synchronization:** Audited and updated `docs/DESIGN.md`, `docs/SPEC.md`, `docs/SCOPE.md`, `docs/ROADMAP.md`, `docs/BENCH.md`, `docs/TESTS.md`, `docs/HISTORY.md`, `docs/HANDOFF.md`, `docs/errors.md`, and `docs/guide/{README,01-getting-started,02-values-and-types,11-io,18-threads-and-sync}.md` to remove stale references and contradictions (`--explain-opt` -> `--why-slow`, `Vec[T, N]` -> `Simd[T, N]`, removed obsolete C-baseline / open-question text, synced `Rc`/`Arc` and `Io`/`BlockingIo` APIs, documented float suffixes, SIMD UTF-8, MIR `state_machine` pass, `Condvar`, and MPMC channels, and added the 5 missing integration test entries to `TESTS.md`).

## 2026-12-21: Stage 4.2 — Image processing CLI filters, binary file I/O, float literal suffixes complete
- **Float literal suffixes (`ks_syntax` + `ks_sema`):** Added Rust-style optional `_?(f32|f64)` suffixes on float literals across `lexer.rs`, `ast.rs`, `parser/{exprs,items}.rs`, `check/exprs.rs`, and `check/reference.rs` while preserving contextual inference when omitted.
- **Binary file I/O (`ks_sema/src/std/core.ks`):** Added `BlockingIo.read_file_bytes(path) -> Result[Bytes, IoError]` and `write_file_bytes(path, Slice[u8]) -> Result[(), IoError]`.
- **Image processing library & CLI (`examples/imgproc/imgproc.ks`, `examples/imgproc/main.ks`):** Pure-KS binary PPM (`P6`) decoder/encoder, `@soa type Pixel { r: f32, g: f32, b: f32 }`, `@fast_math` color filters (`grayscale`, `contrast`, `sepia`), and 2D `vector for` + `@fast_math` separable 5-tap Gaussian `blur` and 3×3 `sobel` edge detection.
- **Verification:** Added `crates/ksc/tests/stage4_imgproc.rs` (scalar reference equivalence, `<4 x double>`/`<8 x double>` SIMD IR check, and `ks_imgproc.exe` PPM roundtrip across all 5 filters) and ran `.\scripts\verify.ps1 -Bench` (`0 failed, 0 warnings` across 68 suites + 17-bench `ir-ab.ps1 -Base pre-mir-baseline`).

## 2026-12-21: Stage 4.1 — JSON parser, MIR Direct State-Machine Jumps, SIMD UTF-8 complete
- **MIR Direct State-Machine Jumps (`ks_mir/src/passes/state_machine.rs`):** Added first post-lowering MIR pass (`passes::run_passes`) recognizing pure `SwitchInt` dispatch chains over scalar or unit-`enum` locals and threading constant-state `Goto` transitions (including through empty trampoline blocks) directly to target arm blocks. Verified 0 central-switch back-edges in `crates/ksc/tests/state_machine_jumps.rs` and `stage4_json.rs`.
- **SIMD UTF-8 Validation (`ks_sema/src/std/bytes_string.ks`):** Upgraded `__is_utf8_valid` from 8B SWAR to a 32-byte `Simd[u8, 32]` ASCII fast path + 16-byte Keiser-Lemire `table_lookup_16` (`pshufb`) non-ASCII validator with 3-byte boundary rewind and scalar tail. Verified across all chunk alignments and 9 invalid UTF-8 classes in `crates/ksc/tests/simd_utf8.rs`.
- **RFC 8259 JSON Parser (`examples/json/json.ks`, `examples/json/main.ks`):** Flat-arena Tape (`JsonDoc`) with zero per-node heap allocations, O(1) container subtree-skip pointers, zero-copy raw string slices, 32B SIMD plain-string scanning, UTF-16 surrogate pair unescaping, 512 max nesting depth, and `loop { match state { ... } }` direct-jump state machine. Verified in `crates/ksc/tests/stage4_json.rs` and on 108 MB `bench/json/input_500k.json`.
- **Memory-model checkpoint note (Stage 4 log):** Plain value-only structs like `JsonNode(tag: u8, a: u64, b: u64)` without `Drop` still require explicit `move` when passed to `List.push(move x)` from a tuple field (`nodes.push(move pair.1)`).
- **Verification:** `.\scripts\verify.ps1 -Bench` green (`244 passed, 0 failed, 0 warnings` across 67 suites + 17-bench `ir-ab.ps1 -Base pre-mir-baseline`).

## 2026-12-21: Pre-4.1 Priority 3 — Per-crate architectural refactor complete
- **`ks_codegen` ↔ `ks_mir` boundary & `ks_codegen` cleanup:**
  - Moved `vector for` scalar tail (`vec_end..end`) to `ks_mir/src/lower/expr.rs` (`emit_for_loop`) and replaced remaining `lower_expr`/`lower_place_ptr` calls in `vec_for.rs` with self-contained uniform helpers.
  - Deleted 5 obsolete legacy HIR codegen files (`bounds.rs`, `closures.rs`, `control.rs`, `enums.rs`, `exprs.rs`, ~186 KB), ~1,000 lines of dead HIR wrapper methods across `alloc.rs`/`builtins.rs`/`par.rs`/`simd_val.rs`/`sync.rs`, and 13 dead `Lowerer` fields; simplified `BuiltinArgs` to `&[EvalArg<'ctx>]`.
  - Reorganized `crates/ks_codegen/src/lower/` into `mir/{mod,place,rvalue,call,special}.rs`, `runtime/{mod,alloc,builtins,par,sync}.rs`, and `simd/{mod,intrinsics,values,vec_for,multiversion}.rs`.
- **`ks_mir` reorganization:** Split `lower.rs` (118 KB) into `lower/{mod,stmt,expr,pattern}.rs` and introduced `passes/{mod,bounds}.rs` as the extension point for future CFG/copy/async passes (re-exporting `bounds` from `lib.rs`).
- **`ks_sema` reorganization:** Grouped 10 flat files in `crates/ks_sema/src/check/` into `methods/{mod,handles,ptr,simd,soa,sync,iter_dispatch}.rs` and `par/{mod,analyze,chunks}.rs`.
- **`ksc` driver split:** Split `crates/ksc/src/main.rs` (50 KB) into `{main,diag,driver,fix,link}.rs`. (`ks_syntax` audited and already cleanly structured.)
- **Tooling & verification:** Added `scripts/verify.ps1` (live per-suite progress + `target\verify.log` + optional `-Bench`); verified `241 passed, 0 failed, 0 warnings` across 64 suites + 17-bench `ir-ab.ps1 -Base pre-mir-baseline`.

## 2026-12-21: Pre-4.1 Priority 2 — MIR (`ks_mir`) complete & default codegen cutover
- Built `crates/ks_mir` (CFG IR, verifier, `--emit-mir` pretty-printer, `BoundsEnv` + RyuJIT-style outermost-nest loop cloning) and `crates/ks_codegen/src/lower/mir.rs` across 6 stages:
  - Stage 1 (`mir_stage1.rs`): scalars, control flow, loops, `inout`, short-circuit `&&`/`||`, `@fast_math`, `cold_path()`.
  - Stage 2 (`mir_stage2.rs`): aggregates, `match`, `?`, `try_to_*`, slicing, `BindBorrow`, `sret` vs 16 B register returns.
  - Stage 3 (`mir_stage3.rs`): ownership, moves, partial moves, drop flags, `defer`/`errdefer`, `alloc_count`/`dealloc_count`.
  - Stage 4 (`mir_stage4.rs`): closures, `Box[fn]`, iterators, `List__*` indexing, `Region`/`Pool`, `Rc`/`Arc`, threads, `Mutex`/`RwLock`.
  - Stage 5 (`mir_stage5.rs`): `Simd`/`Mask`, `@soa` (`PlaceElem::SoaField` + whole-element gather/scatter), `vector for`, `par for` + `reduce`, `@multiversion`, MIR bounds-check elimination, and `!alias.scope`/`!noalias`.
  - Stage 6-A..D: connected all remaining prelude/stdlib builtins via shared `BuiltinArgs` (**0 `Unlowered` functions** across the entire compiled module), ported full `BoundsEnv` + loop-nest versioning into `ks_mir/src/bounds.rs`, switched default `ksc`/`ks_codegen` codegen to MIR, fixed all workspace edge cases (drop hoisting for f-string `MoveLocal` blocks, `Tuple` pattern wildcard drops, `__for_item` scrutinee drop-flag clearing, `is_param_ptr` slice-loop `Let` stores, shared `mir.ret` scalarized register returns, `VectorFor` `vf_counter` reset across cloned fast/slow loops).
- Verified `cargo test --workspace -j 1` 100% green and `ir-ab.ps1 -Base pre-mir-baseline` across all 17 benchmarks (0 `vector.memcheck`, all hot-loop SIMD vectorization and `llvm.trap` counts preserved).
- Removed legacy HIR `lower_fn`/`lower_fn_with_name` paths and `--no-mir` fallback; synced `docs/HANDOFF.md`, `docs/TESTS.md`, `docs/DESIGN.md`, and `docs/history/stage4.md`.

## 2026-12-21: Pre-4.1 Priority 1 — Per-feature code review complete (pre-MIR baseline)
- Audited the entire compiler and stdlib across 13 feature chunks plus 2 deep-dives (`@soa` and SIMD/Radix sort) to establish a bug-free safety net before MIR migration:
  - Chunks 1–7: moves/drops/partial moves (`review_moves_drops.rs`), bounds-check elim/`vector for` (`review_bounds_vec_for.rs`), containers/sort (`review_containers_sort.rs`), enums/match/`?` (`review_enums_match_try.rs`), generics/traits/comptime (`review_generics_traits_comptime.rs`), `Region`/`Pool`/`Rc`/`Arc`/`unsafe`/FFI (`review_handles_unsafe.rs`), threads/locks/`par for`/`task_group` (`review_threads_par.rs`).
  - Chunk 8 + Deep-dive 8 (`Simd`, `@multiversion`, `@soa`, `@fast_math`, `review_simd_mv_soa.rs`): fixed `Simd.load` temp `List` leak, x86-64 SSSE3 `table_lookup_16` gate, `Simd.store` `inout` closure mutability, `@soa` whole-element `lower_place_ptr` heap corruption, whole-element `@soa` `inout` rejection (`E0037`), and `sort_by_key` non-`Copy` key UAF.
  - Deep-dive 3 (SIMD/Radix sort): audited `std/sort_radix.ks`, `std/sort_simd_32.ks`, `std/sort_simd_64.ks`, `lower/simd.rs`, `SortKeyEncode`, `std/sort.ks` — clean (0 real bugs).
  - Chunk 9 (`review_parser_diag_fmt.rs`): fixed `i64::MIN` pattern overflow panic & range checks, UTF-8 byte-to-char span conversion for `ariadne`, `write_format`/tuple formatting mutability, and parser syntax error code `E0002`.
  - Chunk 10 (`review_closures_iter.rs`): fixed `Box[fn]` temp aggregate arg leak + `@soa` passing, rejected `inout` params in `Box[fn]` and higher-order/iter callables, validated `take`/`skip`/`zip`/`chain` types, and fixed `ParFor` header free-variable capture.
  - Chunk 11 (`review_modules_derive_ops.rs`): fixed float-to-int `truncated_to_*` UB via `llvm.fptosi.sat`/`llvm.fptoui.sat`, fixed `try_to_*` power-of-two round-up UB with exclusive `OLT` bounds, and fixed `u128` `try_to_u128` above `i128::MAX`.
  - Chunk 12 (`review_debug_ref_remarks.rs`): added integer literal range and suffix validation in `@reference_case` (`eval_ref_scalar`).
  - Chunk 13 (`review_runtime_abi.rs`): fixed external-thread `deques[0]` SPMC data race, `stack_acc` 64-byte alignment, and unsigned range subtraction in `ks_pool.c`; unified `Lowerer::ty_align` with `types::ty_abi_size_align` to fix `Enum` and over-aligned `Closure` alignment.
- Full workspace test suite (`cargo test --workspace -j 1`) verified green. Synced `docs/HANDOFF.md`, `docs/TESTS.md`, and `docs/history/stage4.md` to lock the `pre-mir-baseline`.

## 2026-12-20: Stage 4.0 complete (`bb1394d`)

### Step 9a — `@multiversion(avx2, avx512)` & `--target-cpu` (`bb1394d`)
- Added opt-in `@multiversion(avx2, avx512)` with inline x86-64 `cpuid` + `xgetbv` OS-support detection (`@__ks_cpu_level`), monotonic atomic pointer dispatch, per-clone `target-cpu`/`target-features`, and `KS_MV_DEBUG` one-time tracing inside `@<name>.__mv_resolve`.
- Added `ksc --target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>` (default `native`).
- Self-review fixes: unique alias-scope domains per clone, suffixed trampolines (`__ks_par_*`, `__ks_tg_tramp_*`, `__ks_thread_tramp_*`, `__ks_scope_tramp_*`), `resolve_mv_helper` / `flush_pending_mv_helpers` so outlined `par for` and closure helpers inherit clone `target-features`, and pointer-indirect ABI across the internal dispatch boundary for `Simd`/`Mask` params and returns.
- Test: `crates/ksc/tests/multiversion.rs`. All 17 bench IRs byte-identical vs `611eef4`.
- Step 9b (NEON multiversioning) deferred to Stage 5 (ARM targets).

### Step 8b — `nbody-simd` edge benchmark (`4114878`)
- J decision (option D, 2026-12-20): keep official `nbody` scalar vs `Rust-safe`; add edge problem `bench/nbody/ks/nbody-simd.ks` (Sun scalar + 4 planets SoA `Simd[f64, 4]`, exact `sqrt`, `@fast_math` on `advance`, no `unsafe`).
- Reuses `nbody`'s Rust programs, inputs, and `expected.txt` via the `KsFile` field in `bench/run.ps1`; not part of the closed Stage 3 verdict.
- Run at `4114878`, 1t, Best performance: `nbody` `0.927×` Rust-safe (`0.875×` Rust-best); `nbody-simd` `1.211×` Rust-safe, `1.149×` Rust-best.

### Step 8a — `Simd[T, N]` and `Mask[T, N]` (`ac75aec`)
- Added portable `Simd[T, N]` and `Mask[T, N]` value types (`Copy`, power-of-two lane count `2..=64`, elements `i8`/`i16`/`i32`/`i64`/`u8`/`u16`/`u32`/`u64`/`f32`/`f64`).
- Semantics: `table_lookup_16` operates per 16-byte half (`u8x16`/`u8x32`), shifts masked to bit width, integer arithmetic wraps (no `nsw`/`nuw`), `Mask` stored in memory as `<N x i8>`, disallowed in `extern`/`@export` signatures.
- Handled over-aligned `alloca`/heap/enum payloads, DWARF vector types in `debug.rs`, `bounds.rs` invalidation on `SimdStore`, and `Copy` predicate consistency.
- Test: `crates/ksc/tests/simd_type.rs`. All 17 bench IRs byte-identical vs `611eef4`.

### Step 7 — `@reference` light equivalence testing (`c6a85bf`, `a0b83c5`)
- Added `@reference(plain_fn[, tol = x])` and `@reference_case(...)` executed by `ksc test` over fixed deterministic edge inputs (scalars and slices/arrays of numerics).
- Test: `crates/ksc/tests/light_equivalence.rs`. All 17 bench IRs byte-identical vs `611eef4`.

### Step 6 — Partial field moves out of owned structs (`29e8288`)
- Implemented partial field moves out of owned structs (eliminating implicit `Copyable.copy` fallback).
- Non-`Copy` `let`/`inout` parameters are now treated as borrowed (returning/moving a `let` param is an error); prelude diagnostics report std file and line.
- Test: `crates/ksc/tests/partial_moves.rs`. All 17 bench IRs byte-identical vs `611eef4`.

### Step 5 — JSON diagnostics, Coming-from-Rust errors, `ksc fix`, `ksc check`, VS Code extension (`1abdb1a`, `611eef4`, `992b653`)
- Added `--error-format=json` with structured fix suggestions (`1abdb1a`).
- Added Coming-from-Rust diagnostics (`E0039`), `ksc fix`, `ksc check`, `String.len()` hint + fix, and VS Code extension under `editors/vscode` (`611eef4`, `992b653`).
- Tests: `crates/ksc/tests/diag_json.rs`, `crates/ksc/tests/rust_habits_and_fix.rs`.

### Step 4 — `--why-slow` and `--why-slow-json` (`cdfa393`, `cb816f0`)
- Added LLVM optimization remarks mapped to KS source lines, remaining bounds-check/copy reporting, and JSON output.
- Test: `crates/ksc/tests/why_slow.rs`.

### Step 3 — Debug info `-g` / `-g1` (`60c66e1`)
- Added DWARF (Linux) / CodeView-PDB (Windows) line tables and local variables via LLVM `DIBuilder`.
- Test: `crates/ksc/tests/debug_info.rs`.

### Step 2 — `ksc build --time-report` (`47d95b9`)
- Prints per-phase compile timings (parse, sema, codegen, LLVM passes, link) and largest/slowest functions.
- Test: `crates/ksc/tests/time_report.rs`.

### Step 1 — `@cold` + `cold_path()` (`1b05329`, `2212d5c`)
- Replaced hardcoded cold function name list with `@cold` attribute and `cold_path()` branch-weight hint.
- Test: `crates/ksc/tests/cold_attr.rs`.

### Pre-4.1 plan decision (2026-12-20)
- J decided to run (1) per-feature code review & bug fixes with regression tests, (2) MIR (CFG IR between HIR and LLVM) in chunks checked with the full `ksc` test suite + IR diff (and bench A/B on later chunks), and (3) per-crate refactor of what remains after MIR before starting Stage 4.1.

## 2026-12-20: Stage 3 closed (`183c44b`, verdict `75ca61e`)
- 1t verdict (Balanced power): all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot` (`1.008×`), `aliasing-kernel` (`1.030×`); floor miss: `nbody` only (`0.890×`); 6t geomean **1.16×**.
- Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.
