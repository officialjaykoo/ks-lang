# KS-Lang Decision Record

Each line is a decision J made or accepted, with its date and reason. Newest at the bottom.

## Rule for reopening

A decision here is not reopened because an implementation is hard or another design looks nicer. It is reopened only when:
- a benchmark in `docs/BENCH.md` shows it costs speed (with numbers from the same run), or
- it makes a feature in `docs/SCOPE.md` impossible to build.

To reopen: write the evidence in HANDOFF.md and ask J. Only J changes this file's decisions. When J agrees, add a new line that says what replaced what and why; never edit or delete an old line.

## Decisions

| Date | Decision | Reason |
| --- | --- | --- |
| 2026-12-17 | Goal: runtime speed only; beat Rust, measured as x-times Rust in the same run | The one goal the project is judged by |
| 2026-12-17 | Own syntax, not TypeScript or any other language's | Borrowed syntax carried its semantics and limits (lesson from marmot) |
| 2026-12-17 | LLVM backend; compiler written in Rust; CLI `ksc`; file extension `.ks` | Same optimizer as Rust, so wins come from language rules, not backend quality |
| 2026-12-17 | Mutable value semantics (Hylo style): move by default, `.copy()` explicit, `let`/`inout`/`sink` | Removes aliasing so every pointer is `noalias`; no lifetimes needed |
| 2026-12-17 | References are second-class: never stored or returned | Same reason; also removes the borrow checker's hardest parts |
| 2026-12-17 | No GC, no implicit reference counting; `Rc`/`Arc` explicit with copy-on-write | Predictable cost |
| 2026-12-17 | `region r { }` and `Pool[T]` built in | Fast allocation for trees and graphs without pointers |
| 2026-12-17 | panic = abort; no exceptions; `Result` and `?` | No unwinding cost |
| 2026-12-17 | Naming: cost in the name (noun O(1), verb in place, past participle new value, `as_`/`to_`/`into_`/`try_`/`_unchecked`/`par_`) | Cost readable from code; regular for AI to write |
| 2026-12-17 | Structured concurrency only: `task_group`, no detached tasks | Tasks can borrow; no `'static`/`Arc` forcing |
| 2026-12-17 | Async: no `async fn`; I/O functions take `io: Io`; fixed-size task frames, no `Pin` | No function coloring, no per-task heap |
| 2026-12-17 | Io backends: BlockingIo (1), IocpIo and UringIo (2), EpollIo and KqueueIo (3), WasiIo (5) | Windows first: dev PC is Windows |
| 2026-12-17 | Strings: always UTF-8; `String`/`Str`; `byte_len()`, no `len()`; byte slicing | No hidden O(n) |
| 2026-12-17 | Closures non-escaping by default; `Box[fn(..)]` to escape | No hidden allocation |
| 2026-12-17 | Feature parity with Rust, minus lifetimes, macros, inheritance, exceptions, null, GC (`docs/SCOPE.md`) | J: "as much as Rust" |
| 2026-12-17 | Benchmark suite and gates in `docs/BENCH.md` | The suite is the use case (marmot folded for lack of one) |
| 2026-12-17 | Development moves from Claude Code to Gemini CLI; `AGENTS.md` is the shared rules file | Claude weekly limit used up |
| 2026-12-17 | Benchmarks compare against Rust only; no C baseline | J: "just compare against Rust" |
| 2026-12-17 | Bench gates are targets, not blockers | J: benchmarks are tests; finish the language either way |
| 2026-12-17 | Gates compare safe KS-Lang against Rust-safe; Rust-best is reference only | J: safe against safe |
| 2026-12-17 | Array literal is `[a, b, c]`; fill is `Array.filled(x)` (`N` from type); no `[x; n]` | No semicolons in KS-Lang syntax |
| 2026-12-17 | `arg_i64` and `print_f64` are stage 1 temporary builtins, removed in stage 2 | Replaced by `env.args()` and `f"..."` in stage 2 |
| 2026-12-17 | Integer literals take their type from context (Rust-style); `i64` only when unconstrained | Avoids redundant suffixes on `0..5` array index loops |
| 2026-12-17 | Numeric conversions: `to_T()` (lossless, int->float allowed), `try_to_T()` (`Option`), `wrapping_to_T()` (bit truncation), `truncated_to_T()` (float->int saturating); `print_str` and `print_i64_inline` accepted as stage 1 temporary builtins | Cost and failure mode visible in the name; minimal stage 1 output builtins until stage 2 `f"..."` |
| 2026-12-17 | Enum variants are always qualified (`Shape.Circle(r: 5)`, `Shape.Empty`) in expressions and patterns; only prelude variants `Some`, `None`, `Ok`, `Err` may be written unqualified | Avoids namespace pollution and ambiguity across enums while keeping `Option`/`Result` ergonomic |
| 2026-12-17 | A moved `var` binding may be re-initialized by direct assignment (`x = ...`), after which it is live again | Matches Hylo mutable value semantics |
| 2026-12-17 | `@test` functions take no parameters and return `()`; `assert(cond: bool)` aborts (`panic=abort`) on `false` | Minimal built-in test runner (`ksc test`) consistent with `panic=abort` |
| 2026-12-17 | Trait coherence & orphan rule: at most one `impl Trait for Type` per `(Trait, Type)` globally; an impl is allowed only if either `Trait` or `Type` is defined in the current package (cannot impl a prelude/foreign trait for a primitive/prelude/foreign type) | Follows Rust RFC 2451 coherence so adding a dependency or module can never create ambiguous dispatch |
| 2026-12-17 | Operator traits (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `Eq`, `Ord`): user types dispatch statically via monomorphized trait impls (`Ord` requires `lt`, deriving `<=`/`>`/`>=`; `Eq` requires `eq`, deriving `!=`), while primitives keep direct LLVM lowering | Zero runtime cost, minimal boilerplate for user types, identical IR for primitives |
| 2026-12-17 | Multi-file modules: one `.ks` file = one module resolved relative to the root file's directory (`use foo` -> `foo.ks` or `foo/mod.ks`, `use foo.Item` imports a `pub` item); items and inherent methods are private by default and exported with `pub` | Simple file-based module graph with explicit visibility boundaries |
| 2026-12-17 | Io keeps only `BlockingIo`; `IocpIo`, `UringIo`, `EpollIo`, `KqueueIo`, `WasiIo` are dropped (replaces earlier multi-backend Io decision) | The `io: Io` parameter lets a fast backend be added later without changing user code |
| 2026-12-17 | No WASM, no embedded, no `@no_std` | Focuses compiler and runtime effort on desktop/server targets |
| 2026-12-17 | Packages: GitHub repos with version tags fetched by `ksc add`; no central registry | Zero registry infrastructure to operate while keeping reproducible versioned deps |
| 2026-12-17 | Automatic pipeline fusion deferred; not planned for any stage yet | Avoids premature IR complexity until real workloads show LLVM inlining is insufficient |
| 2026-12-17 | Platforms: Windows x64 and Linux x64 only; macOS and ARM later if needed | Matches available dev/CI machines |
| 2026-12-17 | `noalias` only where exclusivity is proven; shared (`Rc`/`Arc`), slice, and FFI pointers get their own rule and tests in stage 2 | Guarantees soundness when shared and FFI pointers arrive in stage 2 |
| 2026-12-17 | Prelude-only raw memory intrinsics (`__mem_*`, `__str_*`, `__slice_*`, `__bit_*`) restricted to `PRELUDE_MOD`, backed by swappable `__ks_alloc`/`__ks_realloc`/`__ks_dealloc` LLVM hooks | Lets `Box`, `List`, `Bytes`, `String`, `Map`, `Set` live in pure monomorphized KS-Lang before user `unsafe` (step 3) and lets Stage 3 swap in mimalloc in one place |
| 2026-12-17 | `Drop` elaboration uses per-local `i1` stack drop flags (cleared on move, checked on overwrite/scope exit) plus reverse-order interleaved `Drop`/`defer`/`errdefer` cleanup stacks | Matches rustc drop elaboration and Zig `defer`/`errdefer`; LLVM SROA folds constant flags to zero overhead |
| 2026-12-17 | `List[T]` uses Rust `Vec` doubling growth (initial cap 4, `cap * 2`); `Map[K, V]`/`Set[T]` use a SwissTable-inspired 1-byte control-tag array (`0x00` empty, `0x7F` tombstone, `0x80\|h2` full, 7/8 max load) with FNV-1a + SplitMix64 hashing | Fast cache-friendly lookup and amortized O(1) growth; hash function remains swappable for Stage 2 benchmarks |
| 2026-12-17 | `Str`, `Slice[T]`, and `SliceMut[T]` are 16-byte fat pointers `{ ptr, i64 }` passed by value (no `noalias` on slice struct); `Slice`/`SliceMut` are rejected in struct/enum fields, tuples, arrays, and user return types, and `Str` is rejected in user struct fields | Enables O(1) `byte_len()`, non-NUL-terminated sub-slicing with UTF-8 boundary checks, and second-class soundness without lifetimes |
| 2026-12-17 | Closures compile to unique anonymous env structs + monomorphized call functions; `fn(A) -> R` parameters implicitly monomorphize per concrete callable (no indirect calls); `Box[fn(A) -> R]` is a 3-pointer heap-erased callable `{ call_fn, drop_fn, env_ptr }` requiring `move`-only captures | Matches SPEC §11 and Swift non-escaping closures with zero-cost static dispatch by default and explicit heap boxing only when escaping |
| 2026-12-17 | Borrowing iterators (`SliceIter`, `SliceMutIter`, `MutElem`, `Chars`, `Lines`, `Split`, `MapIter`, `SetIter`, set ops, and any adapter wrapping them) are second-class; `iter_mut()` yields second-class `MutElem[T]` (`get()`/`set()`) instead of storable `&mut T` | Keeps mutable iteration safe and lifetime-free under Hylo value semantics while preventing iterator escape |
| 2026-12-17 | Aggregate returns (`Struct`, `Enum`, `Tuple`, `Array`, `Closure`) use `sret` pointer lowering with direct field-by-field `lower_expr_into` stores and flat `{ i32, i64 }` 1-word enum layout | Eliminates aggregate `phi %Option__i64` in LLVM IR so `SROA` + `JumpThreading` remove the `Option` tag completely and `LoopVectorize` auto-vectorizes `for x in xs.iter()` to `<4 x i64>` |
| 2026-12-17 | `Show` (`fn show(self, inout buf: String)`) and `Debug` (`fn debug(self, inout buf: String)`) write directly into a caller-supplied `inout String` buffer; tuples implement `Show`/`Debug` structurally in `ks_sema` | Avoids intermediate `String` allocations per field/element (modeled on Rust `core::fmt::Write` and Swift `CustomStringConvertible` / `CustomDebugStringConvertible`) |
| 2026-12-17 | `f"..."` format strings are parsed in `ks_syntax` and lowered at compile time in `ks_sema` directly into buffer writes (`buf.write_format(f"...")` for zero allocation, `f"...".to_string()` for one pre-sized `String`); standalone `f"..."` is rejected (`E0027`) | Zero runtime format-string parsing (like Zig `std.fmt` and Rust `format_args!`), compile-time type checking with hints (`E0027`), and no implicit hidden heap allocation |
| 2026-12-17 | `@derive(Eq, Ord, Hash, Show, Debug, Copyable)` expands at the AST level into `ImplDef` items before semantic analysis, paired with read-only borrowed `match` bindings (`borrowed: Vec<bool>`, `needs_drop = false`, moves rejected with `E0011`) | Derived `impl`s automatically get coherence, orphan-rule checking, generic bounds (`[T: Eq]`, `[T: Show]`, etc.), move checking, and monomorphization for free; borrowed `match` bindings allow derived impls on enums containing heap types (`String`/`List`/`Box`) without double drops |
| 2026-12-17 | Program arguments are exposed as `List[String]` via both `io.args()` on `trait Io` / `BlockingIo` and `env.args()`, backed by `__io_argc` / `__io_argv_at` intrinsics initialized in both normal `main` and `ksc test` harnesses | Consistent with the `Io`/`BlockingIo` capability model while supporting ergonomic `env.args()` scripts and tests |
| 2026-12-17 | `comptime` uses a deterministic HIR tree-walking interpreter (`ks_sema/src/comptime.rs`) rather than an AST interpreter or LLVM JIT; any pure function is callable at comptime without a separate `const fn` keyword | Reuses full type checking, trait dispatch, and monomorphization with zero platform-specific JIT complexity, deterministic sandboxing (no I/O or heap allocation, `E0029`), exact user source spans (remapping prelude spans to user call sites), and bounded execution (`1,000,000` steps / `64` call depth, `E0030`) |
| 2026-12-17 | `comptime` generic parameters (`[comptime N: usize]`) and `comptime` function parameters (`comptime k: i64`) feed `MonoContext` specialization via `Ty::Comptime(ComptimeVal)` in monomorphization keys, stripping `comptime` params from runtime LLVM signatures and folding constant `if` branches at sema time | Produces one specialized copy per distinct comptime value with zero runtime overhead, enables automatic `N` inference from `Array[T, N]`, and ensures `compile_error(...)` in untaken branches never triggers |
| 2026-12-18 | Owner-approved `docs/BENCH.md` update: renumbered problems in measurement order (1–3, 4 k-nucleotide, 5 fasta+revcomp, 6 JSON, 7 mandelbrot, 8 matmul, 9 par-sort, 10 binary-trees, 11 graph-BFS, 12 aliasing-kernel [1.1× target], data-parallel = 2/7/8/9); added problems 13 (thread contention) and 14 (`Arc` clone/drop contention), measurement schedule, iterator-chain parity rule, and per-run release compile-time + stripped binary-size reporting (>2× Rust-safe = warning in `HANDOFF.md`, never blocks) | Aligns benchmark numbering with Stage 2/3 measurement order and adds multi-threading/refcount contention, compile-time, and binary-size visibility |
