# KS-Lang Design

Status: draft v0, 2026-12-17. Source: the owner's design and roadmap doc (Korean). The decisions below were confirmed by J on 2026-12-17 unless marked *proposal*.

## 1. Goal

KS-Lang is a native, statically typed language. Its only goal is **runtime speed**, and it aims to beat Rust. In the end it should cover what Rust covers. The difference is that its language rules guarantee optimizations that Rust cannot guarantee.

Success is a number, measured on the same machine in the same run (see §2):

| Target (verdict at 1 thread; 6t reference only) | Threshold |
|---|---|
| General problems, 1t geometric mean | ≥ 0.95× Rust-safe |
| Edge problems, each | ≥ 1.10× Rust-safe |
| Edge problems, 1t geometric mean | ≥ 1.20× Rust-safe |
| Any single benchmark | never below 0.90× Rust-safe |

The first milestone is not a feature count. It is a small language that **ties Rust on numeric kernels** (stage 1 gate).

## 2. What "beat Rust" means

- **Metric.** For each benchmark, `speedup = t_rust / t_ks`, where `t` is the median wall time. 1.20× means KS-Lang takes 1/1.2 of Rust's time. Suite numbers are geometric means of per-benchmark speedups.
- **Same run.** Rust, C (clang) and KS-Lang binaries are built and timed in one harness invocation on one machine, interleaved, with the same input. Outputs are compared by hash. Numbers from different runs or machines are never compared.
- **Two Rust baselines.** Every benchmark has (a) idiomatic safe Rust and (b) the fastest known Rust (unsafe, intrinsics, any crate). Both ratios are always reported. Which one the gates use is an open question for J. The *proposal* is to gate on (a) and always show (b); see HANDOFF.
- **C alongside.** clang `-O3 -march=native` runs in the same harness as a sanity floor. If C is much faster than both Rust and KS-Lang, the benchmark or the baseline is suspect.
- **Rust gets its best settings.** stable, `opt-level=3`, `target-cpu=native`, `codegen-units=1`, `lto="fat"`, `panic="abort"`.
- **Never report a slowdown silently.** Every report lists every benchmark with its ratio. A ratio below 1.0 is called out by name, with the reason if known. Regressions between commits are flagged by the harness.

## 3. Why the same backend can win

Rust, C (clang) and KS-Lang all end in LLVM. On equal IR they produce equal code, so the floor is the same. The ceiling differs only by **what the front end can prove and tell LLVM**, or what it can transform before LLVM sees the code. Every KS-Lang advantage must trace back to a language rule that makes a fact provable.

| Opportunity | Rust today | KS-Lang rule | How it reaches LLVM |
|---|---|---|---|
| No aliasing | `noalias` on `&mut T` and freeze `&T` params only. Memory reached *through* them (a `Vec`'s heap buffer, pointers stored in structs) carries no aliasing facts. Raw pointers and `UnsafeCell` disable it. | Mutable value semantics: references are second-class and `inout` is exclusive. Two distinct values never share storage. | `noalias` on every pointer param, plus `!alias.scope`/`!noalias` metadata for every buffer access, including heap buffers of distinct containers. |
| Bounds checks | Checked by default. LLVM removes them when its own analysis succeeds; a failure is silent. | Index facts proven by the front end (range types, loop induction over `0..xs.len()`, length equalities). Checks that remain are listed by `--explain-opt`. | Proven accesses emit no check. Others emit a check that is cold and `abort`s. |
| Data layout | Field reordering only. SoA is rewritten by hand. | `@soa` on a type stores a `List` of it as per-field arrays. The source code does not change. | Front-end layout transform. Field loads become unit-stride and vectorizable. |
| Vectorization | Best effort; failure is silent. | `vector for` is a compile error if it does not vectorize. | Loop metadata plus checking LLVM's vectorizer remarks. Later, ISPC-style front-end SPMD lowering where needed. |
| Floating point | Strict IEEE only, no stable scoped opt-in. FP reductions do not vectorize. | `@fast_math` (function or block) allows reassociation and contraction. | Per-instruction fast-math flags `reassoc contract`. `nnan`/`ninf` are never implied. |
| Iterator pipelines | Fused only if everything inlines. | `map`/`filter`/`reduce`/`scan` pipelines are fused by language rule (Futhark-style). | Lowered to one loop in KS IR before LLVM. |
| Allocation | Global allocator; arenas through crates. | `region r { }` with bulk free; no per-object drop inside regions. | Bump allocation, no destructor calls, a single free. |
| Panics | Unwind by default. | `panic=abort` only; errors are `Result`. | `nounwind` everywhere, no landing pads. *Parity* with our tuned Rust baseline, not a win. |
| Whole program | `codegen-units=1` and fat LTO are opt-in. | One LLVM module per program by default. | *Parity* with our tuned Rust baseline. |
| Multicore | Through libraries (rayon). | `par for` with proven disjoint writes; `Atomic`/`Mutex[T]` only for shared mutation. | Front-end work splitting on a built-in pool. Bodies get `noalias` per chunk. |
| SIMD dispatch | Manual `is_x86_feature_detected!` plus `#[target_feature]`. | Portable SIMD types and per-function multiversioning (AVX2, AVX-512, NEON) chosen by the compiler. | Function clones with `target-features`. Dispatch through a CPUID-resolved pointer (COFF has no `ifunc`). |

Rows marked *parity* are listed so that we never lose them, not because they beat the tuned baseline.

**Realistic limits.** Branch-heavy general code, hash maps and string handling top out at a tie with Rust. Idiomatic safe Rust also already gets `noalias` in simple kernels (flat `&[T]` / `&mut [T]` slices), so KS-Lang's aliasing edge is where Rust needs manual splitting — several owned buffers in one struct, nested containers, or disjoint elements. Problem 15 (`struct-buffers`, 9 owned `List[f64]` fields in `&mut self`) shows `1.58×` vs plain `&mut self` (`Rust-safe`), and roughly parity (`1.04×`) with the hand-split 9-slice safe Rust version (`Rust-best`). KS-Lang's clearest wins come from numeric, layout (`@soa`), relaxed-float (`@fast_math` + `vector for`), and multi-buffer aliasing kernels, which is why the edge-problem targets are higher.

## 4. Core decisions

| Area | Decision | Reason |
|---|---|---|
| Compiler implementation language | Rust | Reuses marmot experience. Self-hosting is reviewed in stage 5. |
| Backend | LLVM only. No Cranelift. | Same speed ceiling as Rust. Cranelift capped peak speed in marmot. |
| LLVM version and binding | LLVM 23.1 through `inkwell` 0.11 (`llvm23-1`), linked statically. Raw `llvm-sys` 231 where inkwell lacks an API. | rustc 1.99 uses LLVM 23.1, so the comparison is like for like. See §6. |
| Syntax | Own design, follows no language. No semicolons, braces, expression-based, LL(1). See SPEC. | No compatibility constraints; easy to read and parse. |
| Types | Static, local inference, monomorphized generics, traits with bounds | Zero runtime cost |
| Memory | Mutable value semantics (Hylo family) plus regions. No lifetime annotations. Confirmed 2026-12-17. | Aliasing is structurally impossible, so `noalias` applies globally. |
| Heap sharing | Explicit `Rc[T]` / `Arc[T]` with copy-on-write | Reference counting costs only where it is used. |
| Low level | `unsafe { }` with raw pointers `*T` | Systems programming and FFI |
| Errors | `Result[T, E]` with postfix `?`. Panic aborts. | No unwind cost |
| Compile time | `comptime` parameters and blocks (Zig-style). Macros only where comptime is not enough. | Specialization and table generation |
| Parallelism | Structured: `par for`, scoped tasks | Value semantics rules out data races at the type level. |
| Async | No function coloring: only functions taking `io: Io` (directly or through a generic `Io` parameter) may suspend; the compiler uses that parameter as the suspend marker (no `async` keyword). Tasks are fixed-size state-machine frames inside `task_group` (structured, never detached). Backends: `BlockingIo` (stage 1), `IocpIo` (stage 4.4, Windows first); later backends (`UringIo`, `EpollIo`, `KqueueIo`) have no stage yet (`WasiIo` dropped). See SPEC §9. | No function coloring, no per-task heap, no `Pin`, tasks may borrow |
| SIMD | Portable vector types plus per-function multiversioning | One binary runs at its best on each CPU. |
| FFI | C ABI in both directions (stage 2) | |
| Optimization policy | A provable problem is a compile error. No silent slowdowns. `--explain-opt` reports which optimizations did not happen and why. | |
| CLI and files | Compiler binary `ksc`, source extension `.ks` | |

**Risk.** Mutable value semantics is still a research direction (Hylo) with few large-scale users. The fallback would be a reduced Rust-style borrow checker. J chose value semantics on 2026-12-17. Stage 2 (safety tests and the containers gate) is where this risk is tested.

## 5. Compiler architecture (*proposal*)

```
.ks source
  → lexer (newline-aware) → parser (hand-written recursive descent, LL(1)) → AST
  → name resolution → type check + inference → monomorphization
  → ownership / exclusivity / region-escape checker
  → KS IR: value-semantic, SSA-like, carries proof facts (index ranges, alias classes, layout)
  → KS optimizations: bounds-proof, pipeline fusion, SoA layout, vector/par lowering
  → LLVM IR (noalias + scoped alias metadata, fast-math flags per @fast_math, loop metadata)
  → LLVM `default<O3>` for the target CPU → object file → link
```

- One LLVM module per program, the equivalent of `codegen-units=1` plus fat LTO.
- KS IR exists because the wins in §3 need facts that the AST does not have and LLVM IR has already lost. This matches rustc's MIR layer.
- `--explain-opt` reads KS IR decisions together with LLVM optimization remarks (`-pass-remarks-missed`).
- Linking: currently through the C compiler driver (`clang`, overridable with `KS_CC`). Embedding lld comes later.

**Crate layout.** The workspace contains:
- `crates/ksc` — CLI driver (`main`, `diag`, `driver`, `fix`, `link`)
- `crates/ks_syntax` — lexer, recursive-descent `parser/`, AST, error catalog
- `crates/ks_sema` — module loader, type checker (`check/`, with `methods/` and `par/` submodules), comptime, derives, monomorphization, HIR, and `std/` prelude
- `crates/ks_mir` — CFG middle IR (`ir`, `verify`, `pretty`), HIR→MIR `lower/{mod,stmt,expr,pattern}`, and `passes/{mod,bounds}` (flow-sensitive bounds & loop-versioning, extension point for future CFG/async passes)
- `crates/ks_codegen` — LLVM 23 backend (`lower/mir/{mod,place,rvalue,call,special}`, `lower/runtime/{alloc,builtins,par,sync}`, `lower/simd/{intrinsics,values,vec_for,multiversion}`, `types`, `drop`, `debug`, `harness`, `reference`)

The `bench/` harness lives beside them.

### 5.1 MIR architecture (implemented, Stage 4 pre-4.1)

`ks_mir` sits between `ks_sema` (`HirModule`) and `ks_codegen` (LLVM IR) with zero LLVM dependency and is the sole codegen path for all KS-Lang functions:

```
HirModule (ks_sema) ──► MirModule (ks_mir: CFG + verify + bounds/loop-versioning) ──► LLVM IR (ks_codegen)
```

- **Representation:** CFG of `BasicBlockData` (`label: Option<&'static str>`, `statements: Vec<Statement>`, `terminator: Terminator`). Local `_0` is always the return place; `_1..=_P` are parameters; `_P+1..` are user locals and temporaries. Expressions are flattened to `Place` (`local` + `PlaceElem` projections including `IndexUnchecked` and `SoaField`), `Operand` (`Copy`/`Move`/`Const`), and `Rvalue` (including `CheckedU64Op`, `ContainerLen`, `SimdOp`, `SimdLoad`, `BoxClosure`), with short-circuit `&&`/`||`, `if`, `match`, `for`/`while`/`loop`, `break`/`continue`/`return`, `defer`/`errdefer`, and drop flags lowered into explicit CFG edges.
- **Preserved performance metadata:** MIR explicitly preserves every fact `ks_codegen` needs so 17-bench IR parity is maintained:
  - `@fast_math` (`relaxed: bool` per function and arithmetic `Rvalue`) → LLVM `reassoc contract`
  - `cold_path()` branch weights (`cold_targets` on `SwitchInt`) → LLVM `!prof`
  - `List` / `Struct` field / `@soa` alias roots → LLVM `!alias.scope` / `!noalias`
  - Flow-sensitive `BoundsEnv` + RyuJIT-style outermost-nest loop cloning (`for.fast`/`for.slow`), `vector for`, `par for`, `@multiversion`, `sret` vs 16 B register returns (shared `mir.ret` scalarized return), and source `Span`s (`-g`, `--why-slow`)
- **Why before Stage 4.1:** Direct state-machine jumps (4.1 JSON parser), stackless fixed-size `async` frames (4.4), unified drop elaboration / partial moves, and KS-level copy/bounds optimizations all require an explicit CFG.
- **Migration status:** Completed across Stages 1–6D (0 `Unlowered` functions across user and stdlib/prelude code, 100% workspace test pass, 17-bench `ir-ab.ps1 -Base pre-mir-baseline` hot-loop parity verified, legacy HIR `lower_fn` removed). `--emit-mir` remains available in `ksc check` for inspecting verified MIR.

## 6. Toolchain choices (stage 0)

- **LLVM 23.1.x.** It is the newest stable release, and rustc 1.99.1 is built on LLVM 23.1.1, so the backend is the same version for both languages. The Windows dev copy is MSYS2 `mingw-w64-x86_64-llvm` 23.1.8.
- **inkwell 0.11 over raw llvm-sys.** inkwell gives typed, lifetime-checked builders, which means fewer use-after-free bugs in codegen. It supports LLVM 23 through the `llvm23-1` feature and uses llvm-sys 231 underneath. For APIs it does not wrap (some metadata kinds and attributes), we call `llvm-sys` directly.
- **Static LLVM** (`llvm23-1-force-static`), so `ksc` does not depend on `libLLVM-23.dll`.
- **Windows host = `x86_64-pc-windows-gnu`, using MSYS2 MINGW64.** No admin rights or MSVC Build Tools are needed. Rust's GNU target links msvcrt, and MINGW64 is also msvcrt plus libstdc++, so the C runtime is consistent. KS-Lang, Rust and C benchmark binaries all link the same MinGW CRT, which keeps the comparison fair. An MSVC host is possible later with the official LLVM Windows tarball and Build Tools.
- **Timing:** hyperfine for ad-hoc measurement. The stage 0 harness adds interleaved runs (see ROADMAP).

## 7. Carried over from marmot

1. Cranelift attached quickly but capped peak speed, so KS-Lang uses LLVM from day one.
2. Performance is always measured A/B in the same run and reported as x-times the target language, which is now Rust.
3. Perceus-style reference counting is not on the default path. Value semantics and moves let most code run with no counts at all.
4. A provable problem is a compile error, and there are no silent slowdowns.

KS-Lang shares no code with marmot.

## 8. References and what we take from each

| Reference | Taken |
|---|---|
| rustc | MIR-style middle IR before LLVM; demand-driven monomorphization collector (`rustc_monomorphize::collector`: worklist + memoized `(def, concrete_args)` instantiation from concrete roots); drop elaboration and stack drop flags for conditionally moved locals; `Vec` doubling growth policy (initial capacity 4, `cap * 2`); unnameable per-closure environment structs and zero-cost `Iterator` adapters (`Map`, `Filter`, `Enumerate`, `Zip`, `Take`, `Skip`, `Chain`); `sret` aggregate return lowering so `SROA` splits `Option` returns into scalar PHIs for loop vectorization; trait coherence and package-level orphan rule (RFC 2451); private-by-default module visibility (`pub`); niche layout optimization for `Option` / enums (stage 3 layout item); how `noalias` is emitted and where it stops (raw pointers, `UnsafeCell`, memory reached through refs) |
| Swift | Non-escaping closures by default (SE-0103), with explicit `Box[fn(..)]` for escaping closures |
| hashbrown / SwissTable | 1-byte control metadata per slot (`0x00` empty, `0x7F` tombstone, `0x80 \| h2` full with top-7-bit hash tag) and 7/8 max load factor for `Map[K, V]` and `Set[T]` |
| LLVM | `noalias`, scoped alias metadata, `!range`, `llvm.assume`; fast-math flags; `llvm.loop.vectorize.*` metadata and optimization remarks to detect vectorization failure; function multiversioning via `target-features` |
| Hylo (Val) | Mutable value semantics; parameter conventions `let` / `inout` / `move`; the law of exclusivity; projections (statement-scoped subscripts) instead of storable references; static trait conformances without inheritance or default vtables |
| Zig | `comptime` parameters and blocks replacing most macros; no hidden allocation or control flow; explicit allocator choice |
| Mojo | First-class SIMD types parameterized by element type and width; argument conventions in a systems language; compile-time parameters in brackets |
| ISPC | Guaranteed vectorization via SPMD lowering, with a uniform/varying distinction; the model for `vector for` when LLVM's loop vectorizer is not enough |
| Futhark | Guaranteed producer-consumer fusion of `map`/`reduce`/`scan`; the model for pipeline fusion |
| Benchmarks Game | Workloads and rules for n-body, spectral-norm, mandelbrot, fannkuch-redux, binary-trees, k-nucleotide, regex-redux |
| Rust `core::fmt`, `format_args!`, `serde`/`#[derive]` | Buffer-writing `Show`/`Debug` traits, compile-time format-string lowering, and AST-level `@derive` impl expansion before type/coherence checking |
| Zig `std.fmt` | Compile-time format-specifier parsing (`width`, `precision`, `align`, `fill`, `x`/`X`/`b`, `?`) with zero runtime format parser |
| Swift `CustomStringConvertible` / `CustomDebugStringConvertible` | Clean split between user-facing `Show` and developer-facing `Debug` |
| Zig `comptime` / `@compileError`, Rust CTFE / const generics, C++ `constexpr` limits | HIR-level `comptime` interpreter, `comptime` parameters/generics feeding monomorphization, `compile_error("...")`, and deterministic step/recursion limits (`E0029`/`E0030`) |
| Abseil SwissTable / `hashbrown`, `rustc-hash` `FxHash`, Rust `core::str::from_utf8` SWAR fast path, Rust `Vec` cold growth | 16-byte SIMD group probing (`__simd_match_u8x16` + `__ctz_u32`), single-probe `Map.update`, 1-multiply integer hash, 8-byte SWAR ASCII fast path in `Str.try_from_utf8`, `cold`+`noinline` growth paths, and raw `Io.write_bytes` |
| `foldhash` (`hashbrown` default), `ahash`, Rust `RandomState` | Per-process seeded 128-bit folded-multiply default `Hash` (`__hash_seed()` initialized from `time`/`clock`/ASLR addresses + `__folded_mul_u64`), 8-byte chunked `__hash_bytes`, plus explicit `hash_unseeded_u64` |
| Rustonomicon (FFI & `unsafe`), Zig `extern`, LLVM LangRef `noalias`, Rust/Swift mutable-`noalias` history | Safe raw-pointer creation (`*T`) with `unsafe`-gated `.read()`/`.write()`/`.offset()` and `extern "C" fn` calls (`E0031`), `@c` C-layout structs (by `*S` across FFI), `@export("sym")`, non-capturing `extern "C" fn(...)` callbacks, `CString` + `.as_ptr()`/`.len()` boundary (`E0032`), and conservative `ty_can_alias`-guarded LLVM `noalias` |
| Rust `std::thread::scope`, `Send`/`Sync`, Rustonomicon concurrency, `parking_lot`, C++/LLVM atomics, Swift `Sendable`, Zig `std.Thread` | Structural `Sendable`/`Sync` checking (`E0033`), `thread_spawn`/`JoinHandle[T]`, second-class `thread_scope`/`ThreadScope`, `Mutex[T]`/`RwLock[T]` with `Drop` guards (Win32 `SRWLOCK` / POSIX `pthread`), inline non-`Copy` `Atomic*` lowered to LLVM atomics with `Ordering` and `ty_has_interior_mutability` `noalias`/`readonly` suppression |
| `rayon`, Chase-Lev deque (`crossbeam-deque`), Tzannes et al. Lazy Binary Splitting, Cilk / Intel TBB `task_group`, OpenMP `parallel for` & reductions, Swift `TaskGroup` | Lazily-started Chase-Lev work-stealing pool (`ks_pool.c`) shared by `par for` and `task_group`, adaptive lazy binary splitting (on-demand splitting when workers are idle, respecting explicit `grain`), `PAUSE`-spin + Dekker-ordered fast wakeup, static disjointness & reduction checker (`E0034`), zero-copy disjoint mutable chunks (`chunks_mut` / `split_at_offsets_mut`), and `noalias`-preserving per-chunk kernel outlining |
| Orson Peters `pdqsort`, Rust `core::slice::sort_unstable` (`ipnsort`) & `core::slice::sort` (`driftsort`) | Dual `SliceMut`/`List` sort API: zero-heap-allocation iterative `pdqsort` with branchless 64-element BlockQuicksort + Tukey's ninther + heapsort fallback (`sort_unstable`/`sort_unstable_by`), and adaptive natural-run merge sort (`sort`/`sort_by`), with zero inner-loop bounds checks via prelude memory intrinsics |
| Rust `alloc::rc::Rc` / `alloc::sync::Arc` | 16-byte header (`{ strong, weak }`) + inline `T` at `max(16, align_of(T))` (supporting `@align(N)` over-aligned types); `Rc`/`RcWeak` non-`Sendable`/`Sync` (`E0033`); `Arc`/`ArcWeak` atomic ordering (`Relaxed` inc, `Release` dec, `Acquire` fence before drop, abort on overflow > `isize::MAX`); copy-on-write `make_mut`, unique `get_mut`, shared `with_ref` with `noalias`/`readonly` suppression unless uniqueness is proven |
| Rust `bumpalo` / `typed-arena`, Zig `ArenaAllocator`, Cyclone / Verona regions | `region r { ... }` lexical bump arena with 64 KB doubling 64-byte-aligned chunks through `__ks_alloc`, bulk free at block exit with zero per-object `free` and static rejection of `Drop` types (`E0035`); depth-based lexical region taint & escape checker (`E0035`) catching block return, `return`, outer `var` assignment, and outer `thread_scope`/`task_group` capture; `Region`/`RegionBox` non-`Sendable`/`Sync` (`E0033`) while allowing read-only `Slice[T]` inside nested fork-join |
| Rust `slab`, `generational-arena`, `thunderdome` | `Pool[T]` typed generational slab with SoA metadata (`{ gen: u32, occupied: u8, next_free: u32 }`) + data (`T`) slabs via `__ks_alloc` (64-slot initial slab, doubling), $O(1)$ intrusive free-list slot reuse, 32-bit generation counters on `Copyable` `Handle[T]` (skipping `0`) for stale-handle detection, exact-once `Drop` for removed and remaining live elements, and LLVM `noalias` preserved on exclusive `Pool` `inout` / `with_mut` accesses |
| LLVM Fast-Math Flags, Julia `@fastmath`/`@simd`, ISPC reductions, Rust `fadd_fast` | Scoped `@fast_math { ... }` blocks and `@fast_math fn`/methods emitting per-instruction LLVM `reassoc contract` only (never `nnan`/`ninf`/`nsz`/`arcp`/`afn`), preserving NaN/Infinity semantics while enabling LLVM LoopVectorize multi-accumulator `<4 x double>` reductions and hardware FMA contraction |
| ISPC `foreach`, Mojo `vectorize`, Zig `@Vector`, LLVM loop vectorize metadata | Front-end SPMD `vector for [(width: W)] i in start..end { ... }` with static `E0036` rejection of unvectorizable loops (never silent scalar fallback), direct `<W x T>` LLVM vector IR with element-aligned loads/stores, lane-masked `if`/`else` and divergent `while` early-exit (`bitcast <W x i1> to iW`), trap-free latch-hoisted `select` fast path with per-lane masked load/div fallback, and exact scalar tail |
| Zig `std.MultiArrayList`, ISPC `soa<N>`, Jai `SOA`, Rust `soa_derive`, arXiv 2512.05516 (AoS-SoA annotations) | `@soa` struct attribute (`E0037` on `@c`/empty structs or `.as_slice()`/`.as_ptr()`) transforming `List[T]` into one heap array per field with zero source changes at use sites: direct field-array projection on `ps[i].f`, gather/scatter on whole-element `ps[i]` reads/writes (preserving mutable value semantics), virtual SoA element projection in `for p in ps` / `ps.iter()` / `ps.iter_mut().with_mut`, and per-field `!alias.scope`/`!noalias` metadata |
