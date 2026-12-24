# KS-Lang User Guide

Short, example-driven guide to KS-Lang. Every `ks` code example in this guide is extracted and executed by the compiler test suite (`cargo test -p ksc --test doc_examples`).

## Chapters

1. [Getting Started](01-getting-started.md) — `ksc build`, `ksc run`, `ksc test`, `ksc explain`
2. [Values and Types](02-values-and-types.md) — `let`/`var`, primitives, numeric conversions, tuples, arrays
3. [Functions and Parameter Conventions](03-functions-and-conventions.md) — `let`/`inout`/`move`, `&x`, `move`, exclusivity, value semantics vs. Rust
4. [Control Flow and Match](04-control-flow-and-match.md) — `if`/`else`, loops, exhaustive `match`
5. [Types and Enums](05-types-and-enums.md) — `type` structs, `enum` tagged unions, qualified variants
6. [Impl and Methods](06-impl-and-methods.md) — `impl` blocks, `self`/`inout self`/`move self`, constructors
7. [Generics](07-generics.md) — generic functions, structs, enums, and `impl` blocks
8. [Traits and Operator Traits](08-traits-and-operators.md) — `trait`, default methods, associated types, bounds, `+ - * / % == < []`, coherence
9. [Option, Result, and `?`](09-option-result-try.md) — prelude `Option[T]` / `Result[T, E]` and postfix `?`
10. [Modules](10-modules.md) — one file per module, `use`, `pub`, visibility
11. [I/O (`Io` and `BlockingIo`)](11-io.md) — printing, reading stdin (fastest first), numbers from bytes, buffering and `flush`, files
12. [Testing](12-testing.md) — `@test`, `assert`, and `ksc test`
13. [Heap Memory, `Drop`, and `defer`](13-heap-memory.md) — `Drop`, drop flags, `defer`/`errdefer`, `Box`, `List`, `Slice`/`SliceMut`, `String`/`Str`/`Bytes`, `Map`, `Set`, `Copyable`
14. [Closures and Iterators](14-closures-and-iterators.md) — non-escaping closures, captures (`let`/`&`/`move`), `Box[fn(..)]`, `Iter`, `for ... in`, adapters, consumers, container ops
15. [Formatting, `@derive`, and Program Arguments](15-formatting-and-derive.md) — `Show`/`Debug`, compile-time `f"..."` strings, `@derive(Eq, Ord, Hash, Show, Debug, Copyable)`, `env.args()` / `io.args()`
16. [Compile-Time Evaluation (`comptime`)](16-comptime.md) — `comptime let`, `comptime { ... }`, `comptime` generics and parameters, `compile_error`, evaluation limits
17. [`unsafe` and C FFI](17-unsafe-and-ffi.md) — `unsafe` blocks and functions, raw pointers `*T`, `extern "C" fn`, `@c` structs, `@export`, C callbacks, `CString`, `-L`/`-l`/`@link`
18. [Threads and Synchronization](18-threads-and-sync.md) — `thread_spawn`/`JoinHandle`, `thread_scope`/`ThreadScope`, `Sendable`/`Sync` data-race safety, `Mutex`, `RwLock`, `Condvar`, MPMC channels (`channel`, `Sender`, `Receiver`), `Atomic*` with `Ordering`
19. [Data Parallelism (`par for`) and `task_group`](19-parallelism-and-task-groups.md) — shared work-stealing pool, `par_set_threads`/`par_num_threads`, `par for` disjointness & reductions, `task_group` fork-join
20. [Reference Counting (`Rc`, `Arc`, and Weak Pointers)](20-reference-counting.md) — `Rc`/`RcWeak` (non-`Sendable`), `Arc`/`ArcWeak` (atomic), copy-on-write `make_mut`/`get_mut`/`with_ref`
21. [Regions (`region r { ... }`) and Generational Pools (`Pool[T]`)](21-regions-and-pools.md) — lexical bump arena, static escape & `Drop` checking (`E0035`), `Pool[T]`/`Handle[T]` generational slab, `alloc_count`/`dealloc_count`
22. [Proofs and `checked`](22-proofs-and-checked.md) — what has to be proven (`xs[i]`, `a / b`), ways to do it, when `checked` is right
23. [`Simd` and `vector for`](23-simd-and-vector-for.md) — vector loops, loads, stores, masks, reductions, tails, what is rejected, slow spots
24. [Habits That Fail Here](24-habits.md) — from Rust and others, with the KS form; read this first if you know Rust
25. [Reference of `std` and `Io`](25-reference.md) — every public method with its signature, and what allocates

See also: [Error Code Index](../errors/README.md) (`ksc explain <code>`).
