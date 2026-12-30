# KS-Lang Scope and Core API Names

Status: synced 2026-12-26. Companion to `docs/SPEC.md`. Where they disagree, SPEC.md wins; fix this file.

Goal: feature parity with Rust for writing real programs, with KS-Lang's own rules (mutable value semantics, second-class references, cost-in-name naming). Each stage targets its benchmark gate in `docs/BENCH.md` (gates are targets, not blockers).

## 1. Feature map against Rust

| Rust feature | KS-Lang | Stage |
| --- | --- | --- |
| Primitive types, tuples, arrays | Same set; `Array[T, N]` instead of `[T; N]` | 1 |
| `let` / `let mut` | `let` / `var` | 1 |
| Functions, expressions, blocks | Same; last expression is the value | 1 |
| `if`, `match`, `loop`, `while`, `for` | Same; `match` must be exhaustive | 1 |
| Structs, enums with data | `type`, `enum` | 1 |
| `impl` blocks, methods | `impl`; receivers `self`, `inout self`, `move self` | 1 |
| Ownership and moves | Move by default, `.copy()` for deep copy | 1 |
| References and lifetimes | Parameter conventions `let`/`inout`/`move`, second-class refs, **no lifetimes** | 1 |
| Borrow checker | One check of accesses and loans over each function: views are shared or exclusive and tracked without lifetimes (SPEC §6) | 1 / 4.3 |
| Index and division checks | A proof, or `checked` in the source; `requires` on functions (SPEC §7.1). A built-in prover, no Z3 | 4 |
| `Option`, `Result`, `?` | Same | 1 |
| Generics with trait bounds | `fn f[T: Ord](x: T)`, monomorphized | 1 |
| Traits, default methods | Same; no inheritance | 1 |
| Associated types and consts | `trait Iter { type Item; fn next(inout self) -> Option[Item] }` | 1 |
| Operator overloading | Prelude operator traits (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not`, `Eq`, `Ord`, `Index`) | 1 |
| Modules, `pub`, `use` | One file = one module, dotted paths | 1 |
| `Box`, `Vec`, `VecDeque`, `String`, `HashMap` | `Box[T]`, `List[T]`, `Deque[T]`, `String`/`Str`, `Map[K, V]` | 2 / 4.3 |
| `Drop` | `Drop` trait plus `defer` / `errdefer` | 2 |
| Slices `&[T]` | `Slice[T]`, `SliceMut[T]` (second-class) | 2 |
| `Rc`, `Arc`, `RefCell` | `Rc[T]`, `Arc[T]` with copy-on-write; no `RefCell` (use `Mutex`/`Atomic` or `Pool`) | 2 |
| Arena crates | `region r { }` built in | 2 |
| `unsafe`, raw pointers | `unsafe { }`, `*T` | 2 |
| FFI `extern "C"` | `extern "C" fn`, `@export("name")`, `@c` layout | 2 |
| Closures, `Fn` traits | `fn(x) => e`, non-escaping by default, `Box[fn(..)]` to escape | 2 |
| Iterators and adapters | `Iter` trait, adapters below (automatic pipeline fusion deferred) | 2 |
| Threads, `Send`/`Sync`, `Condvar`, channels | `thread_spawn`/`thread_scope`, `Mutex`/`RwLock`/`Atomic*` (Stage 2), `Condvar` + bounded/unbounded MPMC `channel[T](cap)` (`Sender`/`Receiver`, Stage 4); `Sendable`/`Sync` inferred | 2 / 4 |
| `rayon` | `par for`, `task_group` built in; `par_` methods planned | 2 |
| async/await, tokio | `io: Io` (suspend marker, no `async` keyword), `task_group`, `Task[T]`, canceling, `EventedIo` on Windows (see SPEC §9); planned: `select`, `timeout`, other platforms | 4.5 |
| `std::net` | `TcpListener`, `TcpStream`, `SocketAddr` through `Io`, on Windows so far; planned: UDP | 4.4 |
| `const fn`, const generics | `comptime` | 2 |
| Macros (`macro_rules!`, proc macros) | **Not included.** `comptime` and `@` attributes cover the use cases | - |
| `#[derive]` | `@derive(Copy, Copyable, Eq, Ord, Hash, Show, Debug)` expanded before type checking; a type is `Copy` only with the derive | 2 / 4 |
| Formatting `format!`, `Display`, `Debug` | `f"..."`, `Show` trait (`{x}`), `Debug` trait (`{x:?}`) | 2 |
| `#[test]`, `cargo test` | `@test fn`, `ksc test` | 1 |
| Doc comments | `///` | 1 |
| SIMD (`std::simd`) | `vector for` (Stage 3), portable `Simd[T, N]` & `Mask[T, N]`, `@multiversion(avx2, avx512)` (Stage 4.0) | 3 / 4.0 |
| `#[repr]`, alignment | `@c`, `@align(n)`, `@soa`, `@cold`, `@fast_math` | 3 / 4.0 |
| Inline assembly | `asm { }` inside `unsafe` | 5 |
| Cargo, crates.io, rustdoc | `ksc build/run/test/check/fix/doc/explain`; planned: `ksc add` and `ks.toml`, GitHub repos with version tags (no central registry) | 4 / after the freeze |
| Profile-guided optimization | `ksc build --pgo=train`, `--pgo=use`, only on request | 4 |
| `serde_json` | A package, not std; `examples/json` has a parser | - |
| `no_std`, WASM, embedded | **Not included.** Windows x64 and Linux x64 only (macOS/ARM later if needed) | - |

Left out on purpose: lifetimes, macros, inheritance, exceptions, null, GC, implicit conversions, `RefCell`-style runtime borrow checks, WASM, embedded, `@no_std`, central package registry.

## 2. Stage scope

Each stage lists what is built (**In**) and what must not be started yet (**Out**).

### Stage 0: benchmark harness
- In: harness that runs KS-Lang (later), Rust-best, and Rust-safe versions in the same run, interleaved, reports x-times Rust; first problems chosen where Rust can't use noalias (see Tree Borrows in SPEC references).
- Out: any language features.

### Stage 1: minimal language + LLVM
- In: lexer, parser, type checker, LLVM codegen for: primitives, tuples, `Array[T, N]`, `let`/`var`, functions, `if`/`match`/loops, `type`, `enum`, `impl`, traits with associated types, generics (monomorphized), `Option`/`Result`/`?`, modules, parameter conventions + call-site `&x`/`move z`, move checking, exclusivity checking, `@test`, `ksc build/run/test`, `print`. `Io` trait with `BlockingIo` only.
- Out: heap containers, closures, regions, unsafe, FFI, async backends.

### Stage 2: memory and FFI
- In: `Box`, `List`, `Map`, `Set`, `String`/`Str`/`Bytes`, `Slice`, `Drop`, `defer`/`errdefer`, `Rc`/`Arc`, `region`, `Pool`, `unsafe`, `*T`, `extern "C"`, `@export`, closures, `Iter` + adapters, `comptime`, `@derive`, `f"..."`/`Show`/`Debug`, threads, `Mutex`/`RwLock`/`Atomic`, `par for`, `task_group`. `noalias` only where exclusivity is proven; shared (`Rc`/`Arc`), slice, and FFI pointers get their own rule and tests.
- Out: SIMD types, layout attributes beyond `@c`, packages, async I/O backends beyond `BlockingIo`.

### Stage 3: edge proof
- In: 3.1 aliasing (proven-exclusive scoped `!alias.scope`/`!noalias` on owned `List` params and struct-field `List`s, problem 15), 3.2 hidden-copy audit, 3.3 `@fast_math` + guaranteed `vector for` (problems 1, 2, 7, and new 17), 3.4 `@soa` (new problem 16), 3.5 region multi-thread, 3.6 bring problems 9 (`par-sort`) and 11 (`graph-bfs`) above `0.90×` plus guaranteed bounds-check elimination where a loop range proves the index in range.
- Verdict at 1 thread (6t reference only): general problems 1t geomean `>= 0.95×` Rust-safe, edge problems each `>= 1.1×` and geomean `>= 1.2×`, none below `0.90×`. If no edge problem reaches `1.1×`, the design is reviewed before Stage 4.
- Out: new syntax not needed for speed, automatic pipeline fusion (deferred).

### Stage 4: three real programs + async (4.0–4.5 done)
- **4.0 (DONE):** `@cold`/`cold_path()`, `--time-report`, `-g`/`-g1`, `--why-slow`/`--why-slow-json`, `--error-format=json`/`E0039`/`ksc fix`/`ksc check`/VS Code ext, partial field moves out of owned structs, `@reference`/`@reference_case`, `Simd[T, N]`/`Mask[T, N]`, and `@multiversion(avx2, avx512)` + `--target-cpu`. Followed by Pre-4.1 code review, `ks_mir` CFG IR migration, and 5-crate refactor (all **DONE**).
- **In, in the order it was built (all DONE):** **4.1** JSON parser + SIMD UTF-8 + MIR direct state-machine jumps; **4.2** image processing CLI filters + float literal suffixes + binary file I/O; `Condvar` and MPMC channels; **4.3** design of the memory rules and usability; **4.4** HTTP server on `BlockingIo` + threads, all I/O through `io: Io`; **4.5** async: `EventedIo`, `Task[T]`, one scheduler in KS, the same server with a task for each connection. Between them: a MIR with all that codegen needs, the prover (`requires`, `checked`), audits, faster benchmarks, split builds, PGO, modules of std.
- **Language freeze:** only what would break programs if it came later; parts 1, 1b, `Copy` and 2 (canceling) are **DONE**. The full test suite ends it.
- **After the freeze:** the ordered list in `docs/ROADMAP.md`. JSON becomes a package. `ks.toml`, `ksc add`, `ksc fmt` and a language server have no date.
- Out: central package registry.

### Stage 5: platforms
- In: Windows x64 and Linux x64 first, `asm { }` (macOS and ARM later if needed; no WASM, no embedded, no `@no_std`).

### Stage 6: self-hosting
- In: a KS-written parser validated against the Rust parser; the Rust compiler stays as the bootstrap and reference. A full self-hosted compiler is decided after that.

## 3. Core type names

All names follow SPEC naming rules: noun = O(1) and no allocation, verb = changes `self` in place, past participle = returns a new value, `as_` view, `to_` copy, `into_` takes ownership, `try_` may fail (`Option` or `Result`), `is_`/`has_` returns `bool`, `_unchecked` only in `unsafe`, `par_` multicore.

**The reference is `docs/guide/std/`** (`ksc doc <name>`): every public name with its signature, compared with std by the test `guide_reference`. The tables here give the scope: what each type has, and which names are planned but not built.

| Type | Has | Planned, not built |
| --- | --- | --- |
| `Option`, `Result` | `is_some`, `is_none`, `is_ok`, `is_err`, `unwrap`, `unwrap_or`, `ok`, `err`, `take`, `replace` | `unwrap_or_else`, `expect`, `map`, `map_err`, `and_then`, `or_else`, `ok_or` |
| `List[T]` | `new`, `with_capacity`, `filled`, `len`, `is_empty`, `capacity`, `push`, `pop`, `get`, `first`, `last`, `set`, `swap`, `insert`, `remove`, `swap_remove`, `extend_from_slice`, `retain`, `truncate`, `clear`, `reserve`, `shrink`, `reverse`, `sort`, `sort_unstable`, `sort_by`, `sort_unstable_by`, `sort_by_key`, `binary_search`, `joined`, `iter`, `iter_mut`, `into_iter`, `as_slice`, `as_slice_mut`, `prefetch`, `copy`; `xs[i]` and `xs[a..b]` need a proof or `checked` | `new_in(r)`, `extend(other)`, `append(&other)`, `dedup`, `sorted`, `reversed`, `deduped`, `par_sort`, `contains`, `index_of` |
| `Slice[T]`, `SliceMut[T]` | both: `len`, `is_empty`, `iter`, `prefetch`, `as_ptr`, ranges; `Slice`: `find_byte`; `SliceMut`: `iter_mut`, `as_slice`, `copy_from_slice`, `copy_within`, `fill`, `swap`, `split_at_mut`, `reverse`, `map_bytes`, `reverse_map_bytes`, all sorts of `List`; in `par for`: `chunks_mut`, `split_at_offsets_mut` | |
| `Deque[T]` | `new`, `with_capacity`, `len`, `is_empty`, `capacity`, `push_back`, `push_front`, `pop_back`, `pop_front`, `front`, `back`, `get`, `value`, `value_mut`, `clear`, `reserve`, `iter`, `copy` | |
| `Map[K, V]` | `new`, `with_capacity`, `len`, `is_empty`, `capacity`, `get`, `has_key`, `insert`, `update`, `remove`, `clear`, `reserve`, `iter`, `iter_mut`, `keys`, `values`, `into_iter`; a `Str` finds a `String` key; `TrustedKey[K]` for integer keys without the seed | `entry(k).or_insert(v)`, `values_mut`, `retain` |
| `Set[T]` | `new`, `with_capacity`, `len`, `is_empty`, `capacity`, `contains`, `insert`, `remove`, `clear`, `reserve`, `union`, `intersection`, `difference` (iterators), `iter`, `into_iter` | |
| `String`, `Str` | `byte_len`, `count_chars`, `is_empty`, `as_bytes`, `as_str`, `to_string`, `into_bytes`, `push`, `push_str`, `write_format`, `clear`, `truncate`, `trim`, `trim_start`, `trim_end`, `starts_with`, `ends_with`, `find`, `contains`, `replaced`, `repeated`, `uppercase`, `lowercase`, `uppercased`, `lowercased` (ASCII), `chars`, `bytes`, `lines`, `split`, `try_parse_i64`, `try_parse_usize`, `try_parse_f64`, `String.try_from_utf8`, `Str.try_from_utf8`, `Str.from_utf8_unchecked` | `insert(i, c)`, `split_whitespace`, `slice_unchecked`, a generic `try_parse[T]` |
| `Bytes` | `new`, `with_capacity`, `filled`, `from_slice`, `len`, `is_empty`, `capacity`, `push`, `push_slice`, `pop`, `get`, `set`, `reverse`, `map_bytes`, `reverse_map_bytes`, `clear`, `as_slice`, `as_slice_mut`, `iter`, `iter_mut`, `into_iter` | |
| Iterators (`Iter`) | lazy: `map`, `filter`, `enumerate`, `zip`, `chain`, `take`, `skip`, `rev`; they do the work: `collect`, `fold`, `sum`, `count`, `any`, `all`, `find` | `filter_map`, `take_while`, `skip_while`, `step_by`, `flat_map`, `windows(n)`, `chunks(n)`, `peekable`, `product`, `min`, `max`, `min_by_key`, `max_by_key`, `reduce`, `position`, `for_each`, `last`, `par_iter` |
| `Box[T]` | `new`, `value`, `value_mut`, `get`, `set`, `into_inner` | |
| `Rc[T]`, `Arc[T]`, `RcWeak[T]`, `ArcWeak[T]` | `new`, `clone`/`copy`, `get`, `downgrade`, `upgrade`, `strong_count`, `weak_count`, `ptr_eq`, `with_ref`, `get_mut`, `make_mut` | |
| `Pool[T]`, `Handle[T]` | `new`, `with_capacity`, `insert`, `get`, `set`, `remove`, `is_alive`, `with_ref`, `with_mut`, `len`, `is_empty`, `capacity` | |
| `Region` | `alloc`, `alloc_id`, `alloc_slice`, `get`, `set`, with `RegionBox[T]` and `RegionId[T]` | |

Hash function: per-process seeded foldhash-style 128-bit folded multiply (`__hash_seed()` + `__folded_mul_u64`), with explicit `hash_unseeded_u64(x)` for unseeded hashing.

### Concurrency and Synchronization
| Name | Meaning |
| --- | --- |
| `thread_spawn(f) -> JoinHandle[T]`, `handle.join() -> T`, `handle.join_on(io) -> T` | unscoped OS thread (`move`-only `Sendable` captures) |
| `thread_scope(fn(s: ThreadScope) { s.spawn(f) })` | scoped OS threads (may borrow `Sync` outer values) |
| `task_group g { g.start(f) }`, `g.cancel_all()`, `cancel_shield { }` | structured fork-join and tasks that wait, on one scheduler, and canceling (SPEC §9.3) |
| `Task[T]` (`wait(io)`, `is_done`, `cancel`) | a task whose closure returns a value; `Task[()]` for the others is a possible later addition |
| `Mutex[T]` (`new`, `lock`, `try_lock`, `into_inner`) | mutual exclusion, blocks the thread; `MutexGuard[T]` (`value`, `value_mut`, `swap`) |
| `RwLock[T]` (`new`, `read`, `write`, `into_inner`) | reader-writer lock; `RwLockReadGuard[T]` (`value`) / `RwLockWriteGuard[T]` (same methods as `MutexGuard[T]`) |
| `Condvar` (`new`, `wait[T](&guard)`, `wait_on[T](io, &guard)`, `notify_one`, `notify_all`) | sequence-counter futex condition variable |
| `channel[T](cap) -> (Sender[T], Receiver[T])` | lock-free MPMC channel (`cap == 0` unbounded, `cap > 0` bounded) |
| `Sender[T]` (`clone`, `send(move v)`, `send_on(io, move v)`, `close`) | MPMC channel sender end |
| `Receiver[T]` (`clone`, `recv()`, `recv_on(io)`, `try_recv()`) | MPMC channel receiver end |
| `AtomicI64`, `AtomicU64`, `AtomicUsize`, `AtomicBool`, `AtomicPtr[T]` | inline atomics (`load`, `store`, `swap`, `compare_exchange`, and `fetch_add`, `fetch_sub` for numbers) with `Ordering` |
| `UnsafeCell[T]` | the only type that may change behind a shared reference |
| `par_set_threads(n)`, `par_num_threads()` | threads of the scheduler |

### Traits in std
`Copy`, `Copyable`, `Drop`, `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Iter`, `Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not`, `Index`, `Sendable`, `Sync`, `SimdElem`, `Io`.
`Clone` does not exist: deep copy is `.copy()` from the `Copyable` trait. (`Copy` = implicit bit copy, for a type of a program only with `@derive(Copy)`; `Copyable` = explicit `.copy()`.)

### Io
See SPEC §9. The trait `Io` has output (`print`, `println`, `eprint`, `eprintln`, `write_bytes`, `flush`), stdin (`read_all`, `read_all_bytes`, `read_line`, `read_line_into`, `read_line_bytes_into`, `read_lines_into`, `read`), files (`read_file`, `read_file_bytes`, `write_file`, `write_file_bytes`), time (`sleep`, `now`), TCP (`tcp_listen`, `tcp_accept`, `tcp_connect`, `tcp_read`, `tcp_write`, `tcp_write_all`, `tcp_close`, ...), `args` and `check_canceled`. `BlockingIo` and `EventedIo` implement it. Planned: `File`, `Dir`, `UdpSocket`, `default_io()`.

### Process and environment
`env.args()` and `io.args()` return `List[String]`.

## 4. Decided / remaining implementation choices
- **Hash function for `Map`:** decided — per-process seeded foldhash-style 128-bit folded multiply (`DECISIONS.md`, 2026-12-18).
- **Sort algorithm:** decided — `ipnsort` (`sort_unstable`) and adaptive natural-run merge sort (`sort`), with IEEE `totalOrder` for floats.
- **`Show` and `Debug`:** decided — kept separate, both writing into `inout String` (`DECISIONS.md`, 2026-12-17).
- **Sorts of numbers:** decided — with AVX2, `sort` and `sort_unstable` of 32- and 64-bit numbers use a vectorized quicksort (`645281d`, `e0bf9ba`).
- **`ks.toml` fields:** open (to be decided when packaging lands).
