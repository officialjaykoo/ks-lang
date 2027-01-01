# KS-Lang Design

Goals, what "beat Rust" means, the main decisions, and what was taken from where. Status: 2026-12-30. Decisions with their dates are in `docs/DECISIONS.md`, where the project stands in `docs/HANDOFF.md`.

## 1. Goal

KS-Lang is a native, statically typed language. Its only goal is **runtime speed**, and it aims to beat Rust. In the end it should cover what Rust covers. The difference is that its language rules guarantee optimizations that Rust cannot guarantee.

KS-Lang is written mainly by AI. So strict, regular rules and facts that the compiler checks come before ease of reading for people: one way to write each thing, an error where something cannot be proven, and messages that say what to write.

Success is a number, measured on the same machine in the same run (see §2):

| Target (verdict at 1 thread; 6t reference only) | Threshold |
|---|---|
| General problems, 1t geometric mean | ≥ 0.95× Rust-safe |
| Edge problems, each | ≥ 1.10× Rust-safe |
| Edge problems, 1t geometric mean | ≥ 1.20× Rust-safe |
| Any single benchmark | never below 0.90× Rust-safe |

## 2. What "beat Rust" means

- **Metric.** For each benchmark, `speedup = t_rust / t_ks`, where `t` is the median wall time. 1.20× means KS-Lang takes 1/1.2 of Rust's time. Suite numbers are geometric means of per-benchmark speedups.
- **Same run.** Rust and KS-Lang binaries are built and timed in one harness invocation on one machine, interleaved, with the same input. Outputs are compared byte for byte. Numbers from different runs or machines are never compared.
- **Two Rust baselines.** Every benchmark has (a) idiomatic safe Rust (`Rust-safe`, no `unsafe` and no intrinsics) and (b) the fastest known Rust (`Rust-best`, reference column only). Both ratios are always reported; stage gates compare safe KS-Lang against `Rust-safe` (confirmed in `docs/DECISIONS.md`, no C baseline).
- **Rust gets its best settings.** stable, `opt-level=3`, `target-cpu=native`, `codegen-units=1`, `lto="fat"`, `panic="abort"`.
- **Never report a slowdown silently.** Every report lists every benchmark with its ratio. A ratio below 1.0 is called out by name, with the reason if known. Regressions between commits are flagged by the harness.

## 3. Why the same backend can win

Rust, C (clang) and KS-Lang all end in LLVM. On equal IR they produce equal code, so the floor is the same. The ceiling differs only by **what the front end can prove and tell LLVM**, or what it can transform before LLVM sees the code. Every KS-Lang advantage must trace back to a language rule that makes a fact provable.

| Opportunity | Rust today | KS-Lang rule | How it reaches LLVM |
|---|---|---|---|
| No aliasing | `noalias` on `&mut T` and freeze `&T` params only. Memory reached *through* them (a `Vec`'s heap buffer, pointers stored in structs) carries no aliasing facts. Raw pointers and `UnsafeCell` disable it. | Mutable value semantics: references are second-class and `inout` is exclusive. Two distinct values never share storage. | `noalias` on every pointer param, plus `!alias.scope`/`!noalias` metadata for every buffer access, including heap buffers of distinct containers. |
| Bounds checks | Checked by default. LLVM removes them when its own analysis succeeds; a failure is silent. | An index, a range or a divisor needs a proof (E0046, E0048), from facts that the MIR prover follows and from `requires`; or the source says `checked`. | Proven accesses emit no check. `checked` ones emit a check that is cold and `abort`s; loops are copied behind one check of the whole range where that is possible. |
| Data layout | Field reordering only. SoA is rewritten by hand. | `@soa` on a type stores a `List` of it as per-field arrays. The source code does not change. | Front-end layout transform. Field loads become unit-stride and vectorizable. |
| Vectorization | Best effort; failure is silent. | `vector for` is a compile error (`E0036`) if it cannot be vectorized. | Front-end ISPC-style SPMD lowering to `<W x T>` LLVM vectors with lane-masked control flow. |
| Floating point | Strict IEEE only, no stable scoped opt-in. FP reductions do not vectorize. | `@fast_math` (function or block) allows reassociation and contraction. | Per-instruction fast-math flags `reassoc contract`. `nnan`/`ninf` are never implied. |
| Iterator pipelines | Fused only if everything inlines. | The same: adapters of `Iter` that LLVM inlines. Fusion by the compiler is deferred (`docs/DECISIONS.md`). | Monomorphized state structs + `sret`/scalarized `Option` returns so SROA and LoopVectorize fuse into one loop. |
| Allocation | Global allocator; arenas through crates. | `region r { }` with bulk free; no per-object drop inside regions. | Bump allocation, no destructor calls, a single free. |
| Panics | Unwind by default. | `panic=abort` only; errors are `Result`. | `nounwind` everywhere, no landing pads. *Parity* with our tuned Rust baseline, not a win. |
| Whole program | `codegen-units=1` and fat LTO are opt-in. | One LLVM module per program up to 70,000 LLVM instructions, then parts with copies of the small functions they call. | *Parity* with our tuned Rust baseline. |
| Multicore | Through libraries (rayon). | `par for` with proven disjoint writes; `Atomic`/`Mutex[T]` only for shared mutation. | Front-end work splitting on the scheduler of std. Bodies get `noalias` per chunk. |
| SIMD dispatch | Manual `is_x86_feature_detected!` plus `#[target_feature]`. | Portable SIMD types and versions of a function for AVX2 and AVX-512 (`@multiversion`). | Function clones with `target-features`. The first call asks `cpuid` (COFF has no `ifunc`). |

Rows marked *parity* are listed so that we never lose them, not because they beat the tuned baseline.

**Realistic limits.** Branch-heavy general code, hash maps and string handling top out at a tie with Rust. Idiomatic safe Rust also already gets `noalias` in simple kernels (flat `&[T]` / `&mut [T]` slices), so KS-Lang's aliasing edge is where Rust needs manual splitting — several owned buffers in one struct, nested containers, or disjoint elements. Problem 15 (`struct-buffers`, 9 owned `List[f64]` fields in `&mut self`) shows `1.39×` vs plain `&mut self` (`Rust-safe`) at one thread, and parity (`1.02×`) with the hand-split 9-slice safe Rust version (`Rust-best`). KS-Lang's clearest wins come from numeric, layout (`@soa`), relaxed-float (`@fast_math` + `vector for`), and multi-buffer aliasing kernels, which is why the edge-problem targets are higher.

## 4. Core decisions

| Area | Decision | Reason |
|---|---|---|
| Language of the compiler | KS (`compiler/`). A released one makes the first `ksc` on a new machine. The first compiler, in Rust, was deleted on 2026-12-31. | Decided 2026-12-27. The KS one is also faster (`docs/BENCH.md` §6). |
| Backend | LLVM only. No Cranelift. | Same speed ceiling as Rust. Cranelift capped peak speed in marmot. |
| LLVM | 23.1. The KS compiler writes IR as text and calls a dozen functions of the C API; the Rust one uses `inkwell` 0.11. | rustc 1.99 uses LLVM 23.1, so the comparison is like for like. See §6. |
| Syntax | Own design, follows no language. No semicolons, braces, expression-based, LL(1). See SPEC. | No compatibility constraints; regular to write and to check. |
| Types | Static, local inference, monomorphized generics, traits with bounds | Zero runtime cost |
| Memory | Mutable value semantics (Hylo family) plus regions. No lifetime annotations. Confirmed 2026-12-17. | Aliasing is structurally impossible, so `noalias` applies globally where exclusivity is proven. |
| Heap sharing | Explicit `Rc[T]` / `Arc[T]` with copy-on-write | Reference counting costs only where it is used. |
| Low level | `unsafe { }` with raw pointers `*T` | Systems programming and FFI |
| Errors | `Result[T, E]` with postfix `?`. Panic aborts. | No unwind cost |
| Compile time | `comptime` parameters and blocks (Zig-style) plus `@` attributes. No macros. | Specialization and table generation without macro complexity |
| Parallelism | Structured: `par for`, `task_group`, `thread_scope`, plus `Mutex`/`RwLock`/`Condvar`/MPMC channels/`Atomic*` | Value semantics rules out data races at the type level (`E0033`/`E0034`). |
| Async | No function coloring: only functions taking `io: Io` (directly or through a generic `Io` parameter) may suspend; the compiler uses that parameter as the suspend marker (no `async` keyword). Tasks are fixed-size state-machine frames inside `task_group` (structured, never detached). A cancel is a request that the waits of a task return as an error. `BlockingIo` blocks the thread; `EventedIo` gives it up, with IOCP on Windows and `epoll` on Linux. See SPEC §9. | No function coloring, no per-task heap, no `Pin`, tasks may borrow |
| SIMD | Portable `Simd[T, N]` / `Mask[T, N]` plus `@multiversion(avx2, avx512)` | One binary runs at its best on each CPU. |
| FFI | C ABI in both directions | |
| Proofs | A built-in prover for linear facts with a fixed work limit, `requires` and `checked`; its proofs are checked again. No Z3 (2026-12-25). | What the prover cannot show, the source marks, so nothing is checked silently. |
| Optimization policy | A provable problem is a compile error. No silent slowdowns. PGO only on request (`--pgo`). `--why-slow` / `--why-slow-json` reports LLVM remarks, remaining bounds checks, and copies. | |
| CLI and files | Compiler binary `ksc`, source extension `.ks` | |

## 5. Compiler architecture

There are two compilers with the same stages. New work goes into the one in KS.

```
.ks files and std
  → parse/   tokens and a tree without boxes, each file once
  → check/   declarations, types, moves, loans, regions, compile-time code → typed code (HIR), one body for each function
  → mir/     blocks of instructions, drops, summaries of functions
  → prove/   a proof for each index, range and divisor, and another pass that checks the proofs
  → finish/  checks taken away, copies of loops without checks, regions, functions that wait
  → code/    LLVM IR as text → LLVM `default<O3>` → object files
  → driver/  the commands, kept objects, linking
```

- **Whole program.** A program up to 70,000 instructions is one LLVM module, like `codegen-units=1` with fat LTO. A larger one is split into modules that are built on all cores, and a module that did not change keeps its object (`KSC_CACHE`).
- **Why a MIR.** The wins of §3 need facts about the flow of a program (proofs, state machines, frames of functions that wait) that a tree does not have and LLVM IR has lost.
- **Always verified.** The form of each unit of MIR and each proof are checked again in every build. A mistake found there is an error of the compiler (E0006, "the MIR of `f` is wrong"), never a wrong program. It costs about 1.5% of `ksc check` on one thread and less than 0.1% of a build.
- **What a program looks like to LLVM** is what §3 lists: `noalias` and alias scopes from `mir/alias.ks` and `code/emit_scopes.ks`, flags of `@fast_math`, lanes of `vector for`, no compare for a proven index.
- **Linking** is done by a C compiler (`clang` or `gcc`, or `KS_CC`). A released `ksc` for Windows has `lld` inside and the C library next to it.
- **Std** is KS code: allocator, locks, printing, scheduler and network too. What depends on a system is in files with the ending `_windows`, `_posix`, `_linux`, `_linux_x86` or `_linux_arm`.

| Where | What it says |
|---|---|
| `docs/design/ks-compiler.md` | The folders, the tree, how to build and test |
| `docs/design/ks-sema.md` | Types, bodies, moves and loans |
| `docs/design/ks-mir.md` | MIR, prover, what comes behind them |
| `docs/design/ks-codegen.md` | LLVM IR, modules, driver, systems |

**The first compiler**, in Rust, is history: `git show e409c32:crates` is the last commit with it.

## 6. Toolchain choices

- **LLVM 23.1.x.** rustc 1.99.1 is built on LLVM 23.1.1, so the backend is the same version for both languages.
- **Windows: `x86_64-pc-windows-gnu` with MSYS2 MINGW64.** No admin rights or MSVC Build Tools are needed. Rust's GNU target links msvcrt, and so does MINGW64, so the C runtime is the same. KS and Rust benchmarks link the same one, which keeps the comparison fair.
- **Linux: LLVM of apt.llvm.org and glibc.**
- **The network on Linux: `epoll`, not `io_uring`.** The default seccomp profile of Docker blocks `io_uring`, and its fastest mode (`IORING_SETUP_SINGLE_ISSUER`) wants one thread to submit, while here any worker does. Sockets are registered edge-triggered, as in Tokio's `mio`, so an event wakes one of the threads that wait in the same `epoll`.

## 7. Carried over from marmot

1. Cranelift attached quickly but capped peak speed, so KS-Lang uses LLVM from day one.
2. Performance is always measured A/B in the same run and reported as x-times the target language, which is now Rust.
3. Perceus-style reference counting is not on the default path. Value semantics and moves let most code run with no counts at all.
4. A provable problem is a compile error, and there are no silent slowdowns.

KS-Lang shares no code with marmot.

## 8. References and what we take from each

| Reference | Taken |
|---|---|
| rustc | MIR-style middle IR before LLVM; demand-driven monomorphization collector (`rustc_monomorphize::collector`: worklist + memoized `(def, concrete_args)` instantiation from concrete roots); drop elaboration and stack drop flags for conditionally moved locals; `Vec` doubling growth policy (initial capacity 4, `cap * 2`); unnameable per-closure environment structs and zero-cost `Iterator` adapters (`Map`, `Filter`, `Enumerate`, `Zip`, `Take`, `Skip`, `Chain`); `sret` aggregate return lowering so `SROA` splits `Option` returns into scalar PHIs for loop vectorization; trait coherence and package-level orphan rule (RFC 2451); private-by-default module visibility (`pub`); niche layout optimization for `Option` / enums ; how `noalias` is emitted and where it stops (raw pointers, `UnsafeCell`, memory reached through refs) |
| rustc `IndexVec`, Cranelift `PrimaryMap` | `Table[I, T]`: a list that hands out its ids and takes only them. The compiler knows it as it knows `Bytes`, so an access is one of the list in it for the prover and the code |
| Swift | Non-escaping closures by default (SE-0103), with explicit `Box[fn(..)]` for escaping closures |
| hashbrown / SwissTable | 1-byte control metadata per slot (`0x00` empty, `0x7F` tombstone, `0x80 \| h2` full with top-7-bit hash tag) and 7/8 max load factor for `Map[K, V]` and `Set[T]` |
| Rust `BTreeMap`, `BinaryHeap` | `SortedMap`, `SortedSet`: a B-tree with up to 11 keys in a node, values in all nodes, links to the parent, the same rules to split, borrow and merge. `PriorityQueue`: the gap goes to the end first and the value up from there; with four children instead of two |
| Rust `rand` (`SmallRng`), Lemire, Hinnant | `Random`: xoshiro256++, its seed made by splitmix64; numbers below `n` by one wide multiplication, which divides only in rare cases. `DateTime`: the days since 1970 from a date and back without a loop or a table |
| Rust `Command`, BatBadBut (CVE-2024-24576) | On Windows the quotes of arguments, a list of the handles that a program inherits, a second thread for its errors, and no search in the current folder. `.bat` and `.cmd` are refused, as `cmd` reads arguments in its own way |
| LLVM | `noalias`, scoped alias metadata, `!range`, `llvm.assume`; fast-math flags; `llvm.loop.vectorize.*` metadata and optimization remarks to detect vectorization failure; function multiversioning via `target-features` |
| Hylo (Val) | Mutable value semantics; parameter conventions `let` / `inout` / `move`; the law of exclusivity; projections (statement-scoped subscripts) instead of storable references; static trait conformances without inheritance or default vtables |
| Zig | `comptime` parameters and blocks replacing most macros; no hidden allocation or control flow; explicit allocator choice |
| Mojo | First-class SIMD types parameterized by element type and width; argument conventions in a systems language; compile-time parameters in brackets |
| ISPC | Guaranteed vectorization via SPMD lowering, with a uniform/varying distinction; the model for `vector for` when LLVM's loop vectorizer is not enough |
| Futhark | Guaranteed fusion of `map`/`reduce`/`scan`: the model if fusion is ever built |
| Benchmarks Game | Workloads and rules for n-body, spectral-norm, mandelbrot, fannkuch-redux, binary-trees, k-nucleotide, regex-redux |
| Rust `serde` | `Encode`/`Decode` for values, `Sink`/`Source` for formats, code for each pair of type and format, and its form of an `enum`. Not taken: visitors, so a type reads its fields by itself, straight into variables, and a format is asked first for the field that is next in the order of the type |
| Rust `core::fmt`, `format_args!`, `#[derive]` | Buffer-writing `Show`/`Debug` traits, compile-time format-string lowering, and AST-level `@derive` impl expansion before type/coherence checking |
| Canceling: Trio and AnyIO ([reference](https://trio.readthedocs.io/en/latest/reference-core.html), [cancellation](https://anyio.readthedocs.io/en/stable/cancellation.html)), Swift ([shields](https://forums.swift.org/t/pitch-task-cancellation-shields/83379)), Zig `std.Io` ([swallowed errors](https://ziggit.dev/t/making-it-harder-to-swallow-error-canceled/16556), [groups](https://ziggit.dev/t/am-i-canceling-my-std-io-group-incorrectly/13836)) | From Zig: `Canceled` is an ordinary value in the error type of a wait, and an `Io` of a program can do it too. From Trio: a cancel stays until the task ends (Zig delivers it once, and code that drops the error then hangs), an error that leaves the group cancels the rest, shields are blocks. From Swift: a cancel is a request, goes down to all tasks below, and does not wait. Different from Swift: tasks started in a shield are shielded, as the shield waits for them. Not taken: exceptions that unwind (Trio), a cancel for the body of the group |
| Zig `std.fmt` | Compile-time format-specifier parsing (`width`, `precision`, `align`, `fill`, `x`/`X`/`b`, `?`) with zero runtime format parser |
| Swift `CustomStringConvertible` / `CustomDebugStringConvertible` | Clean split between user-facing `Show` and developer-facing `Debug` |
| Zig `comptime` / `@compileError`, Rust CTFE / const generics, C++ `constexpr` limits | HIR-level `comptime` interpreter, `comptime` parameters/generics feeding monomorphization, `compile_error("...")`, and deterministic step/recursion limits (`E0029`/`E0030`) |
| Abseil SwissTable / `hashbrown`, `rustc-hash` `FxHash`, Keiser-Lemire `simdutf8`, Rust `Vec` cold growth | 16-byte SIMD group probing (`__simd_match_u8x16` + `__ctz_u32`), single-probe `Map.update`, 32-byte `Simd[u8, 32]` ASCII fast path + 16-byte Keiser-Lemire `table_lookup_16` UTF-8 validation in `Str.try_from_utf8`, `cold`+`noinline` growth paths, and raw `Io.write_bytes` |
| `foldhash` (`hashbrown` default), `ahash`, Rust `RandomState` | Per-process seeded 128-bit folded-multiply default `Hash` (`__hash_seed()` initialized from `time`/`clock`/ASLR addresses + `__folded_mul_u64`), 8-byte chunked `__hash_bytes`, plus explicit `hash_unseeded_u64` |
| Rustonomicon (FFI & `unsafe`), Zig `extern`, LLVM LangRef `noalias`, Rust/Swift mutable-`noalias` history | Safe raw-pointer creation (`*T`) with `unsafe`-gated `.read()`/`.write()`/`.offset()` and `extern "C" fn` calls (`E0031`), `@c` C-layout structs (by `*S` across FFI), `@export("sym")`, non-capturing `extern "C" fn(...)` callbacks, `CString` + `.as_ptr()`/`.len()` boundary (`E0032`), and conservative `ty_can_alias`-guarded LLVM `noalias` |
| Rust `std::thread::scope`, `Send`/`Sync`, `std::sync::Condvar`, `crossbeam-channel`, `parking_lot`, C++/LLVM atomics, Swift `Sendable`, Zig `std.Thread` | Structural `Sendable`/`Sync` checking (`E0033`), `thread_spawn`/`JoinHandle[T]`, second-class `thread_scope`/`ThreadScope`, `Mutex[T]`/`RwLock[T]` with `Drop` guards, sequence-counter futex `Condvar` (Win32 `WaitOnAddress`/`WakeByAddress*`, Linux `SYS_futex`), bounded/unbounded MPMC channels (`channel[T](cap)`, `Sender[T]`, `Receiver[T]`; the bounded one is `crossbeam-channel`'s array queue: slot stamps, laps, a closed bit in `tail`; the unbounded one its list queue: linked blocks, freed by their last reader), inline non-`Copy` `Atomic*` lowered to LLVM atomics with `Ordering`, and `ty_has_interior_mutability` `noalias`/`readonly` suppression (including `Condvar`) |
| `rayon`, Chase-Lev deque (`crossbeam-deque`), Tzannes et al. Lazy Binary Splitting, Cilk / Intel TBB `task_group`, OpenMP `parallel for` & reductions, Swift `TaskGroup` | Lazily-started Chase-Lev work-stealing scheduler (first in C, since `b6d3409` in KS: `std/core/{tasks,jobs}.ks`) shared by `par for`, `task_group` and tasks that wait, adaptive lazy binary splitting (on-demand splitting when workers are idle, respecting explicit `grain`), `PAUSE`-spin + Dekker-ordered fast wakeup, static disjointness & reduction checker (`E0034`), zero-copy disjoint mutable chunks (`chunks_mut` / `split_at_offsets_mut`), and `noalias`-preserving per-chunk kernel outlining |
| `vqsort` (Google Highway) | Vectorized quicksort with sorting networks for numbers of 32 and 64 bits (`std/core/sort_vq.ks`), with AVX2 |
| BLIS | Packed matrix product with a small kernel for the CPU (`matmul_add` in `std/matmul.ks`) |
| Tokio, Go | A queue for each worker that others steal from, one queue for tasks from outside, few workers that look for work at a time (`std/core/tasks.ks`) |
| Orson Peters `pdqsort`, Rust `core::slice::sort_unstable` (`ipnsort`) & `core::slice::sort` (`driftsort`) | Dual `SliceMut`/`List` sort API: zero-heap-allocation iterative `pdqsort` with branchless 64-element BlockQuicksort + Tukey's ninther + heapsort fallback (`sort_unstable`/`sort_unstable_by`), and adaptive natural-run merge sort (`sort`/`sort_by`), with zero inner-loop bounds checks via prelude memory intrinsics |
| Rust `alloc::rc::Rc` / `alloc::sync::Arc` | 16-byte header (`{ strong, weak }`) + inline `T` at `max(16, align_of(T))` (supporting `@align(N)` over-aligned types); `Rc`/`RcWeak` non-`Sendable`/`Sync` (`E0033`); `Arc`/`ArcWeak` atomic ordering (`Relaxed` inc, `Release` dec, `Acquire` fence before drop, abort on overflow > `isize::MAX`); copy-on-write `make_mut`, unique `get_mut`, shared `with_ref` with `noalias`/`readonly` suppression unless uniqueness is proven |
| Rust `bumpalo` / `typed-arena`, Zig `ArenaAllocator`, Cyclone / Verona regions | `region r { ... }` lexical bump arena with 64 KB doubling 64-byte-aligned chunks, bulk free at block exit with zero per-object `free` and static rejection of `Drop` types (`E0035`); depth-based lexical region taint & escape checker (`E0035`) catching block return, `return`, outer `var` assignment, and outer `thread_scope`/`task_group` capture; `Region`/`RegionBox` non-`Sendable`/`Sync` (`E0033`) while allowing read-only `Slice[T]` inside nested fork-join |
| Rust `slab`, `generational-arena`, `thunderdome` | `Pool[T]` typed generational slab with SoA metadata (`{ gen: u32, occupied: u8, next_free: u32 }`) + data (`T`) slabs (64-slot initial slab, doubling), $O(1)$ intrusive free-list slot reuse, 32-bit generation counters on `Clone` `Handle[T]` (skipping `0`) for stale-handle detection, exact-once `Drop` for removed and remaining live elements, and LLVM `noalias` preserved on exclusive `Pool` `inout` / `with_mut` accesses |
| LLVM Fast-Math Flags, Julia `@fastmath`/`@simd`, ISPC reductions, Rust `fadd_fast` | Scoped `@fast_math { ... }` blocks and `@fast_math fn`/methods emitting per-instruction LLVM `reassoc contract` only (never `nnan`/`ninf`/`nsz`/`arcp`/`afn`), preserving NaN/Infinity semantics while enabling LLVM LoopVectorize multi-accumulator `<4 x double>` reductions and hardware FMA contraction |
| ISPC `foreach`, Mojo `vectorize`, Zig `@Vector`, LLVM loop vectorize metadata | Front-end SPMD `vector for [(width: W)] i in start..end { ... }` with static `E0036` rejection of unvectorizable loops (never silent scalar fallback), direct `<W x T>` LLVM vector IR with element-aligned loads/stores, lane-masked `if`/`else` and divergent `while` early-exit (`bitcast <W x i1> to iW`), trap-free latch-hoisted `select` fast path with per-lane masked load/div fallback, and exact scalar tail |
| Zig `std.MultiArrayList`, ISPC `soa<N>`, Jai `SOA`, Rust `soa_derive`, arXiv 2512.05516 (AoS-SoA annotations) | `@soa` struct attribute (`E0037` on `@c`/empty structs or `.as_slice()`/`.as_ptr()`) transforming `List[T]` into one heap array per field with zero source changes at use sites: direct field-array projection on `ps[i].f`, gather/scatter on whole-element `ps[i]` reads/writes (preserving mutable value semantics), virtual SoA element projection in `for p in ps` / `ps.iter()` / `ps.iter_mut().with_mut`, and per-field `!alias.scope`/`!noalias` metadata |
