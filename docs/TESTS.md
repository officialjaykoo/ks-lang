# Tests

**The suite** is in `crates/ksc/tests`. It starts `target/debug/ksc`, so it can test either compiler. Run only what your change touches.

```bash
cargo test -p ksc --test tcp                                   # one file, with the Rust compiler
cargo test -p ksc --no-fail-fast -j 1                          # all; -j 1: linking in parallel ran out of memory
```

**With the KS compiler,** after `python bench/code/run.py build`:

```bash
cargo test -p ksc --no-run -j 1                                # builds the tests and the Rust ksc
cat bench/code/build/ksc-ks > target/debug/ksc                 # ksc-ks.exe and ksc.exe on Windows
cargo test -p ksc --test tcp
cmp bench/code/build/ksc-ks target/debug/ksc                   # was it the KS one until the end?
```

Write into the same file, as `cat` does: if it is another file, cargo puts its own back. For the same reason cargo then takes the KS one for its own: to get the Rust one back, `touch crates/ksc/src/main.rs` and build. `smoke_builds_links_and_runs` is about a command of the Rust compiler only: `-- --skip smoke_builds_links_and_runs`. CI runs the suite with both on Linux.

**Other checks**

| Command | What it checks |
| --- | --- |
| `python bench/code/run.py itself` | The KS compiler builds itself to the same bytes |
| `python bench/code/run.py programs` | Small programs (`bench/mir/programs`) do the same, built by both compilers |
| `python bench/mir/run.py prove`, then `edits`, `threads`, `alter` | MIR and proofs of the KS compiler: what has to be proven, the same after an edit and with threads, and damaged proofs are found |
| `ksc test compiler/NAME_test.ks` | Tests of parts of the KS compiler, in KS. `programs_test.ks` has programs that only it gets right |
| `python bench/parser/run.py file-compare`, `python bench/sema/run.py compare` | Parser and type checker of both say the same |
| `python scripts/check_proofs.py gen KSC N` | Generated programs that check proofs when they run, with the Rust compiler (`KSC_CHECK_PROOFS`) |
| `cargo test -p ks_syntax -p ks_sema -p ks_mir -p ks_codegen` | Unit tests of the Rust crates |

## What each file covers

Paths in the text are those of the Rust compiler; the rules are the same in both.

- `bench_and_bounds.rs` — `Array.filled`, contextual `for` index inference, `spectral-norm` / `fannkuch-redux` parity, OOB array abort, and `nbody` proven bounds / `nuw`/`nsw` / unroll IR.
- `bitwise_ops.rs` — Rust-style `& | ^ << >>`, unary `!` on integers and `bool`, compound `%= &= |= ^= <<= >>=`, Rust precedence, masked shift-by-width, `&` call-mark vs binary `&`, and user-type operator traits (`BitXor`, `Add`, ...).
- `bounds_check_elim.rs` — Guaranteed bounds-check elimination IR assertions (zero `llvm.trap` for `0..xs.len()`, `a..xs.len()`, guarded `b <= xs.len()`, early-exit `b > xs.len()`, dominating `if i < xs.len()`, `while i < xs.len()`, `let n = xs.len()`, `Array[T, N]` comptime `N`, `@soa List`), negative IR assertions where checks must stay (resized in loop, `inout` call, unknown bound, mutated `while` index), `checked` accesses that stop the program when they are out of range, and ranges of `Str` and `String` that are proven, that are not, and that stop inside a character.
- `buffer_alignment.rs` — buffers of 4096 bytes and more start at a cache line, also after they grew or shrank; buffers of zeros.
- `bytes_simd.rs` — `reverse`, `map_bytes`, `reverse_map_bytes` and `find_byte` against a loop, for all short lengths and unaligned starts.
- `closure_kept_views.rs` — a closure that is passed to a function may not keep a view of its parameters (E0026).
- `closures_and_iter.rs` — Closures (`let`/`&`/`move` captures), `Box[fn(..)]`, `Iter` adapters/consumers, container iterators, escape rejections (`E0024`/`E0026`), and LLVM IR inlining.
- `comparisons.rs` — `==` of text and of enums for each length and variant, no read outside of the text, and that simple ones are no calls.
- `cold_attr.rs` — `@cold` attribute and `cold_path()` branch-weight lowering and IR checks.
- `comptime.rs` — `comptime` HIR interpreter, `comptime let`/`comptime { ... }`, `[comptime N: usize]` generics, parameter specialization IR, and purity/limit rejections (`E0029`/`E0030`).
- `condvar_and_channels.rs` — `Condvar` (`notify_one`/`notify_all`/`wait`) and bounded/unbounded MPMC channels (`channel[T](cap)`, `Sender[T]`, `Receiver[T]`, `send`/`recv`/`try_recv`/`close`, owned `String` transfer across threads).
- `debug_info.rs` — `-g` / `-g1` DWARF/CodeView debug info metadata, line tables, and local variable declarations (including `Simd`/`Mask` vector types).
- `diag_json.rs` — `--error-format=json` machine-readable diagnostics and structured fix suggestions.
- `doc_examples.rs` — Extracts and compiles/runs every `ks` code block across all files in `docs/guide/` and `docs/guide/std/`. With the Rust compiler it fails: the guide shows iterator methods that only the KS compiler has.
- `guide_reference.rs` — `docs/guide/std/` against the sources of std, `ksc doc` (every public name is found, lookups, suggestions, the start page, the topics that errors name), and the links of the guide.
- `enums_methods_moves.rs` — `enum`/`match` exhaustiveness (including qualified variants and tuples), `impl`/methods (`self`/`inout self`/`move self`), move checking, and `ksc test`.
- `error_pages.rs` — Verifies all pages of `docs/errors` and `docs/errors/README.md` match `diag.rs` and that every page's `bad`/`good` examples fail/pass with the exact code.
- `fmt_and_derive.rs` — `Show`/`Debug` traits, compile-time `f"..."` format strings (`E0027`), `@derive(...)` (`E0028`), `io.args()`, and the traits of tuples and arrays.
- `generics_option_result.rs` — Monomorphized generics (`type`, `enum`, `fn`, `impl`), `Option[T]`/`Result[T, E]`, postfix `?`, and tuples.
- `heap_and_alias.rs` — `Drop`/drop flags/`defer`/`errdefer`, `Box`/`List`/`Bytes`/`String`/`Map`/`Set`/`Slice`, short-circuit `&&`/`||`, zero-copy nested `List` indexing, pointer provenance, and scoped `!alias.scope`/`!noalias` IR.
- `hidden_copy_audit.rs` — 26-pattern IR audit for zero-copy `iter()`/`with_mut`/`match`/`swap` and exact-once copies, plus loan and `PlacePath` exclusivity safety tests.
- `light_equivalence.rs` — `@reference(plain_fn[, tol = x])` and `@reference_case(...)` deterministic equivalence testing in `ksc test`.
- `matmul.rs` — `matmul_add` against the plain loop, around the block sizes and with strides.
- `mir_stage1.rs` — `ks_mir` Stage 1 (`--emit-mir`, scalars, loops, `inout`, short-circuit `&&`/`||`, `@fast_math`, `cold_path()`).
- `mir_stage2.rs` — `ks_mir` Stage 2 (aggregates, `match`, `?`, `try_to_*`, slicing, `BindBorrow`, `sret` vs 16 B register returns).
- `mir_stage3.rs` — `ks_mir` Stage 3 (ownership, moves, partial moves, drop elaboration, `defer`/`errdefer`, alloc counters).
- `mir_stage4.rs` — `ks_mir` Stage 4 (closures, `Box[fn]`, iterators, `Region`/`Pool`, `Rc`/`Arc`, threads, `Mutex`/`RwLock`).
- `mir_stage5.rs` — `ks_mir` Stage 5 & 6 (`Simd`/`Mask`, `@soa`, `vector for`, `par for`, `@multiversion`, bounds-check elimination, and 0 `Unlowered` functions across the entire module).
- `mir_ir_shape.rs` — optimized-IR shape of MIR lowering: block-level `@fast_math` flags on `vector for`/`sqrt`/SIMD reductions, `defer`/`errdefer` keeping the float mode of their own scope, no switch for small constant matches, and `&&`/`||` still skipping a trapping right side.
- `modules.rs` — Multi-file `use` loading, `pub` visibility, and missing/private module/item diagnostics (`E0020`/`E0021`).
- `multiversion.rs` — `@multiversion(avx2, avx512)` CPUID+XGETBV runtime dispatch, `--target-cpu`, `KS_MV_DEBUG`, outlined helper feature propagation, vector/sret/inout ABI forwarding, and recursion.
- `par_and_sort.rs` — `par for` (ranges, slices, reductions, `chunks_mut`, `split_at_offsets_mut`), `task_group`, `E0034` race rejections (each with an accepted twin: reads of the written list, strides, changes outside an iteration's own elements), accepted loops compared with a serial run, the stride overflow check, and `sort`/`sort_unstable` correctness and randomized hardening.
- `partial_moves.rs` — Partial field moves out of owned structs, borrowed non-`Copy` `let`/`inout` parameter checks, and prelude diagnostic spans.
- `pgo.rs` — `--pgo=train` and `--pgo=use`: same results, the profile in the key of a part, old, missing and broken profiles.
- `primitives_io_diag.rs` — All integer/float/`char` primitives and `to_T`/`try_to_T`/`wrapping_to_T`/`truncated_to_T` casts, `Index`, `Io`/`BlockingIo`, error codes, and `ksc explain`.
- `proven_set.rs` — the accesses that the prover always proves, also next to unrelated code. Only add cases.
- `rc_and_arc.rs` — `Rc`/`RcWeak` and `Arc`/`ArcWeak` refcounting, copy-on-write `make_mut`, `@align(N)`, `E0033` `Sendable`/`Sync` checks, and `noalias` suppression.
- `region_and_pool.rs` — `region r` bump arena, `RegionBox`/`RegionId`, `E0035` escape/`Drop` rejections, recursive type-walk cycle guards, `Pool[T]` generational slab, and opt-in alloc counters.
- `region_reuse.rs` — a `region` in a loop keeps its memory from round to round, and every way out frees it.
- `relaxed_float.rs` — `@fast_math` blocks and functions, LLVM `reassoc contract` fast-math flags (including `sqrt`), strict-mode NaN/Inf preservation, and SIMD accumulator reduction IR.
- `review_bounds_vec_for.rs` — Pre-MIR review regressions for bounds-check elimination and `vector for` lowering/validation.
- `review_closures_iter.rs` — Pre-MIR review regressions for `Box[fn]` temp-arg drops, `inout` callable rejections, `Iter` adapter type checks, and `par for` header captures.
- `lang_items.rs` — Known types are matched by language item id, not by name: user types named like std types compile to the same IR, no crate after sema compares a type name (source scan), and unknown, misplaced, std-only and duplicate attributes are rejected (E0002) with a suggestion.
- `settled_rules.rs` — Rules that cannot change later without breaking programs: values moved in loops, types that contain themselves (E0061), arguments for a type or a call without parameters (`i64[Str]`, `x.copy[Str]()`), the types in a trait and methods of an `impl` with another signature (E0016), names of a program before those of std, one declaration for a name, reserved words, associated types that stand for themselves (E0016), bounds like `I.Item = i64` of types, a type in place of a comptime value (E0029), names of arguments, methods of bounds, `Copy` only with `@derive(Copy)` (E0063) and wrong parts of such a type, declarations that nothing could reach, `break` outside of a loop (E0062), the place of a `{`, `pub` fields, `match` on the errors of std, and the text of floats and of `Debug`.
- `std_privacy.rs` — User code cannot construct, read or write std fields or call private std methods and functions (E0021, E0004, E0005); private std names stay free for user code; `Set.into_iter()` and `String.into_iter()` run and free everything.
- `enum_layout.rs` — values of enums keep what is in them wherever their variant is stored: in a tag, or in values that a field never has.
- `early_exit_drops.rs` — Operands already moved into an unfinished call, literal or assignment are dropped once when a later operand exits with `?`, `return`, `break` or `continue`; a moved lock guard unlocks; the dropped operand may not use an ended view (E0041).
- `evaluation_order.rs` — Left-to-right evaluation: operands, arguments, tuple/array/struct literals, `inout` elements, indices, slice and range bounds, f-strings, block values read before drops and `defer`, assignments, operator assignment evaluating its index once, moves; the same result at compile time; bounds checks before later arguments.
- `captured_moves.rs` — Moving captured values out of thread and task bodies (each value dropped once), rejection in any other closure, and functions that end in an endless `loop`.
- `guard_places.rs` — `value`/`value_mut` on `RwLock` guards, `Box` and `RegionBox`: nested places, replaced values dropped once, rejected misuse; MPMC channels (unbounded, 1 and 3 slots) deliver or drop each value once; threads asleep on a full or empty channel wake for a value, a free slot and a close; unbounded channels across block borders and with a racing close.
- `nested_patterns.rs` — patterns inside variants, tuples and structs (also `@soa` elements and comptime): binding, exhaustiveness with the missing pattern, each part dropped once, rejected misuse.
- `accepted_programs/` — Correct programs that were once rejected, next to unsafe ones: loops and matches over fields, indexed temporaries, literal `Str` in `Box[fn]`, `fs[i](x)`, copies after `[move x]`, `io: Io` and E0042, addresses across threads (E0033/E0034), hex of negative integers. Also elements taken out of temporaries without a copy, and generic bodies checked against their bounds. Parts of a value are never copied silently, and borrowing iterators lend their elements (allocation counts).
- `usability.rs` — runtime index into `comptime let` tables, type arguments of methods inferred, fields moved out of tuples, `Option.take`/`replace`, `Deque[T]`, lines ending in an operator, `println(f"...")` without allocations.
- `never_type.rs` — `Never` functions and `assert(false)` where a value is expected; functions whose end can be reached and other uses of `Never` are rejected.
- `place_results.rs` — Functions that return a place (`-> let T`, `-> inout T`): reading, assigning, `&`, nested and generic calls, single evaluation, drops, closures, loops and `par for`; every rejected body and use; writes through a read-only `Slice[T]` in a field or `&` argument; IR check that `g.value()` is loaded again after `Condvar.wait`.
- `in_place.rs` — large values are made where they end up, and what a program does stays the same: drops, `defer`, and which values are apart.
- `interior_and_markers.rs` — `UnsafeCell`, `Sendable`/`Sync` as traits and `unsafe impl`: a user-written lock and cell run on several threads, a type with a raw pointer needs an impl (E0033), impl bounds are checked, misplaced impls (E0016, E0031), and declarations that reuse a built-in type name (E0007).
- `access_model.rs` — The access and loan model: call arguments, views that outlive their source, views stored in containers, closures, returned views, drops that use a view, owned file contents, exclusive (`SliceMut`) views, in-place accesses that reach their container (E0040), one lock per captured value, `clear`, moves inside one call, and values used by running tasks (E0033). Each rejected program has an accepted twin.
- `review_stale_views.rs` — Views used after their source changed (E0041) across branches, loops, `defer`, and closures; `get_mut`/`with_mut`/`with_ref` closures that can change their container (E0040).
- `review_containers_sort.rs` — Pre-MIR review regressions for `List`/`Map`/`Set`/`String`/`Bytes` and sorting edge cases.
- `review_debug_ref_remarks.rs` — Pre-MIR review regressions for `@reference_case` integer literal range and suffix validation.
- `review_enums_match_try.rs` — Pre-MIR review regressions for `enum`, `match` patterns/exhaustiveness, and postfix `?`.
- `review_generics_traits_comptime.rs` — Pre-MIR review regressions for generics, traits, and `comptime` evaluation.
- `review_handles_unsafe.rs` — Pre-MIR review regressions for `Region`/`Pool`, `Rc`/`Arc`, `unsafe`, and FFI boundaries.
- `review_modules_derive_ops.rs` — Pre-MIR review regressions for `truncated_to_*` saturation, `try_to_*` float-to-int bounds, and `u128` conversion above `i128::MAX`.
- `review_moves_drops.rs` — Pre-MIR review regressions for move checking, partial moves, and drop-flag soundness.
- `review_parser_diag_fmt.rs` — Pre-MIR review regressions for `i64::MIN` pattern parsing, UTF-8 diagnostic spans, `write_format`/tuple formatting, and parser error codes.
- `review_runtime_abi.rs` — Pre-MIR review regressions for `Enum`/over-aligned closure `ty_align` ABI parity and `par for reduce` from several threads at once.
- `review_simd_mv_soa.rs` — Pre-MIR review regressions for `Simd.load`/`store`, x86-64 SSSE3 `table_lookup_16`, `@soa` whole-element reads/`inout` rejection, and `sort_by_key` non-`Copy` key safety.
- `review_threads_par.rs` — Pre-MIR review regressions for `thread_scope`, `task_group`, `Mutex`/`RwLock` guards, and `par for` capture alignment.
- `casing.rs` — The casing of names (E0065), only of the KS compiler: every kind of name, names that the program does not choose, and where `ksc fix` renames, also in other modules. The names of std are checked by `ksc test compiler/casing_test.ks`.
- `right_programs.rs` — Right programs that only the KS compiler takes, each with the nearest wrong ones: a field moved before a `break`, a loop in a `defer`, a method of `Q` for `T: SimdElem + Q`, and the length of a `String`. With the Rust one these tests do nothing.
- `rust_habits_and_fix.rs` — Coming-from-Rust diagnostics (`E0039`), `String.len()` hint + fix, `ksc fix` auto-rewrites, and `ksc check`.
- `simd_sort.rs` — SIMD built-ins that only std may use, and the vectorized sorts of numbers against `ipnsort`, with and without AVX2.
- `simd_type.rs` — `Simd[T, N]` and `Mask[T, N]` ops, `table_lookup_16`, masked shifts, wrapping int ops, memory/container/closure/generic alignment, `extern`/`@export` rejection, and IR shape.
- `simd_utf8.rs` — 32-byte `Simd[u8, 32]` ASCII fast path + 16-byte Keiser-Lemire `table_lookup_16` UTF-8 validation across chunk alignments and 9 invalid UTF-8 classes.
- `slicing_and_extend.rs` — Sub-slicing (`list[a..b]`, `slice[a..b]`, `slice_mut[a..b]`, empty/nested/OOB traps), returned views and `split_at_mut`, zero-bounds-check `for x in slice` IR, and `List.extend_from_slice` (`memcpy` for `Copy`, deep copy for `Drop`).
- `smoke.rs` — Toolchain smoke test (`ksc smoke` builds, links, and runs a native executable via LLVM 23) plus syntax polish checks (leading `.` chains, `move` params, `@fast_math`, `Str.try_from_utf8`, and old-form diagnostics).
- `soa.rs` — `@soa` `List[T]` struct-of-arrays layout, per-field `!alias.scope`/`!noalias` IR, gather/scatter and virtual iterator projections, and `E0037` rejections.
- `split_build.rs` — large programs in parts (`KSC_SPLIT`), and kept objects of parts that did not change (`KSC_CACHE`).
- `stage4_http.rs` — the HTTP/1.1 request parser of `examples/http`: split at every byte, malformed requests, no allocation, and over a socket.
- `stage4_http_server.rs` — `examples/http` and `bench/http/rust_safe` answer with the same bytes, with threads and with tasks, and allocate nothing per request.
- `stage4_imgproc.rs` — Stage 4.2 PPM (`P6`) image processing CLI (`examples/imgproc`), float literal suffixes (`f32`/`f64`), `BlockingIo.read_file_bytes`/`write_file_bytes`, `@soa` `Pixel`, `@fast_math` color filters, and 2D `vector for` `blur`/`sobel` SIMD IR.
- `stage4_json.rs` — Stage 4.1 RFC 8259 flat-arena Tape JSON parser (`examples/json`), zero-copy string slices, UTF-16 surrogate unescaping, nesting depth limits, and direct state-machine jump IR.
- `state_machine_jumps.rs` — MIR `state_machine` pass threading constant-state `loop { match state { ... } }` transitions directly to target arm blocks (zero central-switch back-edges).
- `std_library.rs` — What std has for programs without a package, each part at its limits: math and `try_add` for numbers, `min` and `max` as proofs, `Option`, `Result`, `List`, `Map`, iterators, the sorted collections against a sorted list, dates, random numbers; on Windows also files, folders, other programs, UDP and host names.
- `std_modules.rs` — `use std.x`: which names a file has, missing and wrong lines, `ksc fix`, private names of std.
- `tasks_that_wait.rs` — `EventedIo` and tasks that wait: frames, timers, results, channels, sockets, canceling (SPEC §9.3; `cancel_*` also with `BlockingIo`), and the errors E0043 and E0058 to E0060. The programs are in `tests/waiting`, and run with random schedules and several numbers of threads. `busy_tasks.ks`: tasks that compute for long do not keep others from the network.
- `add.rs` — `ksc add`, `ks.lock` and the cache, with git repositories in a temporary folder: versions, moved tags, changed files, ends of lines, hooks. Needs `git`, no network. Only the KS compiler has them.
- `packages.rs` — Several packages in one program: `use`, `internal`, which methods a call sees, the orphan rule, functions of C, circles, `ksc fix`. Only the KS compiler has them, as with `projects.rs`.
- `projects.rs` — `ks.toml`, `ksc new`, and commands without a file. Only the KS compiler has them: with the Rust one these tests do nothing. The reader of `ks.toml`: `compiler/projects_test.ks`.
- `tcp.rs` — `SocketAddr`, and TCP through `Io` on the loopback address: echo, errors, drops, timeouts, shutdown.
- `text.rs` — numbers to and from text, and comparing, searching and replacing text, against Rust.
- `threads_and_sync.rs` — `thread_spawn`, `thread_scope`, `Sendable`/`Sync` (`E0033`), `Mutex`/`RwLock` (changed in place with `value_mut`), and `Atomic*` operations.
- `time_report.rs` — `ksc build --time-report` phase timings and slowest/largest function listing.
- `traits.rs` — `trait` declarations, default methods, associated types, generic bounds, operator traits (`Add`..`Ord`), coherence (`E0017`), and orphan rule (`E0018`).
- `unsafe_ffi.rs` — `unsafe` blocks/fns (`E0031`), raw `*T`, `extern "C" fn`, `@c`, `@export`, C callbacks (`E0032`), conflicting `extern` declarations (`E0038`), `CString`, and `noalias` suppression at FFI boundaries.
- `value_semantics_nbody.rs` — Immutable `let`, call-site `&` `inout` mark, exclusivity checks, basic struct/loop execution, and `nbody` reference parity.
- `vector_for.rs` — `vector for` SPMD `<W x T>` IR (default and explicit widths), lane-masked `if`/`while` trap safety, unaligned/odd slices, and `E0036` rejections.
- `why_slow.rs` — `--why-slow` and `--why-slow-json` LLVM optimization remarks mapped to KS source lines and remaining bounds-check/copy reporting.
