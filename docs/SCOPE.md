# KS-Lang Scope and Core API Names

Status: synced 2026-12-22. Companion to `docs/SPEC.md`. Where they disagree, SPEC.md wins; fix this file.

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
| Borrow checker | Exclusivity check on call arguments (simpler: refs can't be stored) | 1 |
| `Option`, `Result`, `?` | Same | 1 |
| Generics with trait bounds | `fn f[T: Ord](x: T)`, monomorphized | 1 |
| Traits, default methods | Same; no inheritance | 1 |
| Associated types and consts | `trait Iter { type Item; fn next(inout self) -> Option[Item] }` | 1 |
| Operator overloading | Prelude operator traits (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not`, `Eq`, `Ord`, `Index`) | 1 |
| Modules, `pub`, `use` | One file = one module, dotted paths | 1 |
| `Box`, `Vec`, `String`, `HashMap` | `Box[T]`, `List[T]`, `String`/`Str`, `Map[K, V]` | 2 |
| `Drop` | `Drop` trait plus `defer` / `errdefer` | 2 |
| Slices `&[T]` | `Slice[T]`, `SliceMut[T]` (second-class) | 2 |
| `Rc`, `Arc`, `RefCell` | `Rc[T]`, `Arc[T]` with copy-on-write; no `RefCell` (use `Mutex`/`Atomic` or `Pool`) | 2 |
| Arena crates | `region r { }` built in | 2 |
| `unsafe`, raw pointers | `unsafe { }`, `*T` | 2 |
| FFI `extern "C"` | `extern "C" fn`, `@export("name")`, `@c` layout | 2 |
| Closures, `Fn` traits | `fn(x) => e`, non-escaping by default, `Box[fn(..)]` to escape | 2 |
| Iterators and adapters | `Iter` trait, adapters below (automatic pipeline fusion deferred) | 2 |
| Threads, `Send`/`Sync`, `Condvar`, channels | `thread_spawn`/`thread_scope`, `Mutex`/`RwLock`/`Atomic*` (Stage 2), `Condvar` + bounded/unbounded MPMC `channel[T](cap)` (`Sender`/`Receiver`, Stage 4); `Sendable`/`Sync` inferred | 2 / 4 |
| `rayon` | `par for`, `par_` methods built in | 2 |
| async/await, tokio | `io: Io` (suspend marker, no `async` keyword), `task_group`, evented `Io` backend (see SPEC §9) | 4.4 |
| `const fn`, const generics | `comptime` | 2 |
| Macros (`macro_rules!`, proc macros) | **Not included.** `comptime` and `@` attributes cover the use cases | - |
| `#[derive]` | `@derive(Eq, Ord, Hash, Show, Debug, Copyable)` expanded before type checking | 2 |
| Formatting `format!`, `Display`, `Debug` | `f"..."`, `Show` trait (`{x}`), `Debug` trait (`{x:?}`) | 2 |
| `#[test]`, `cargo test` | `@test fn`, `ksc test` | 1 |
| Doc comments | `///` | 1 |
| SIMD (`std::simd`) | `vector for` (Stage 3), portable `Simd[T, N]` & `Mask[T, N]`, `@multiversion(avx2, avx512)` (Stage 4.0) | 3 / 4.0 |
| `#[repr]`, alignment | `@c`, `@align(n)`, `@soa`, `@cold`, `@fast_math` | 3 / 4.0 |
| Inline assembly | `asm { }` inside `unsafe` | 5 |
| Cargo, crates.io | `ksc build/run/test/bench/add`, `ks.toml`, GitHub repos with version tags (no central registry) | 4 |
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

### Stage 4: three real programs + async
- **4.0 (DONE):** `@cold`/`cold_path()`, `--time-report`, `-g`/`-g1`, `--why-slow`/`--why-slow-json`, `--error-format=json`/`E0039`/`ksc fix`/`ksc check`/VS Code ext, partial field moves out of owned structs, `@reference`/`@reference_case`, `Simd[T, N]`/`Mask[T, N]`, and `@multiversion(avx2, avx512)` + `--target-cpu`. Followed by Pre-4.1 code review, `ks_mir` CFG IR migration, and 5-crate refactor (all **DONE**).
- **In (ordered):** **4.1** JSON parser + SIMD UTF-8 + MIR direct state-machine jumps (**DONE**), **4.2** image processing CLI filters + float literal suffixes + binary file I/O (**DONE**), `Condvar` and bounded/unbounded MPMC channels (**DONE**), **4.3** HTTP server on `BlockingIo` + threads (**NEXT**; all I/O through `io: Io`, judged against idiomatic Rust `std` sync server), and **4.4** async (first evented `Io` backend `IocpIo` on the same 4.3 server + `tokio` Rust async reference; prerequisites: stackless frames through fn pointers/generics, async recursion compile error, resolve `Mutex` suspend-vs-OS-block contradiction). Full Rust-level stdlib scope, `ks.toml`, GitHub repo dependencies with version tags via `ksc add`, `ksc fmt`, `ksc doc`, and language server basics are decided after Stage 4.
- Out: central package registry.

### Stage 5: platforms
- In: Windows x64 and Linux x64 first, `asm { }` (macOS and ARM later if needed; no WASM, no embedded, no `@no_std`).

### Stage 6: self-hosting
- In: a KS-written parser validated against the Rust parser; the Rust compiler stays as the bootstrap and reference. A full self-hosted compiler is decided after that.

## 3. Core type names

All names follow SPEC naming rules: noun = O(1) and no allocation, verb = changes `self` in place, past participle = returns a new value, `as_` view, `to_` copy, `into_` takes ownership, `try_` may fail (`Option` or `Result`), `is_`/`has_` returns `bool`, `_unchecked` only in `unsafe`, `par_` multicore.

### Option[T] and Result[T, E]
| Name | Meaning |
| --- | --- |
| `Some(x)`, `None`, `Ok(x)`, `Err(e)` | variants |
| `is_some()`, `is_none()`, `is_ok()`, `is_err()` | checks |
| `unwrap()` | value or abort |
| `unwrap_or(d)`, `unwrap_or_else(f)` | value or default |
| `expect(msg)` | value or abort with message |
| `map(f)`, `map_err(f)`, `and_then(f)`, `or_else(f)` | transform |
| `ok()`, `err()` | Result to Option |
| `ok_or(e)` | Option to Result |
| `take()` (verb, inout) | moves the value out, leaves `None` |
| `replace(x)` (verb, inout) | puts `x` in, returns what was there |

### List[T]
| Name | Meaning | Cost |
| --- | --- | --- |
| `List.new()`, `List.with_capacity(n)`, `List.new_in(r)` | create | - |
| `len()`, `capacity()`, `is_empty()` | size | O(1) |
| `first()`, `last()`, `get(i)` | `Option` view, statement-only | O(1) |
| `list[i]` | element, aborts out of range | O(1) |
| `as_slice()`, `list[a..b]` | `Slice[T]` / `SliceMut[T]` | O(1) |
| `push(x)`, `pop()`, `insert(i, x)`, `remove(i)`, `swap_remove(i)` | change in place | amortized O(1) / O(n) |
| `swap(i, j)`, `clear()`, `truncate(n)`, `reserve(n)`, `shrink()` | change in place | - |
| `extend(other)`, `append(&other)` | add many | O(n) |
| `sort()`, `sort_by(f)`, `sort_by_key(f)`, `reverse()`, `dedup()`, `retain(f)` | change in place | O(n log n) / O(n) |
| `sorted()`, `reversed()`, `deduped()` | new list | O(n log n) / O(n) |
| `par_sort()` | multicore sort in place | - |
| `contains(x)`, `index_of(x)`, `binary_search(x)` | search | O(n) / O(log n) |
| `iter()`, `iter_mut()`, `into_iter()` | iterate read / change / consume | O(1) |
| `copy()` | deep copy | O(n) |

### Deque[T]
| Name | Meaning | Cost |
| --- | --- | --- |
| `Deque.new()`, `Deque.with_capacity(n)` | create | - |
| `len()`, `capacity()`, `is_empty()` | size | O(1) |
| `push_back(x)`, `push_front(x)`, `pop_back()`, `pop_front()` | change at an end | amortized O(1) |
| `front()`, `back()`, `get(i)` | `Option` copy | O(1) |
| `deque[i]`, `value(i)`, `value_mut(i)` | element: copy, read in place, change in place; aborts out of range | O(1) |
| `reserve(n)`, `clear()`, `iter()`, `copy()` | as `List` | - |

### Map[K, V] and Set[T]
| Name | Meaning |
| --- | --- |
| `Map.new()`, `Map.with_capacity(n)` | create |
| `len()`, `is_empty()`, `capacity()` | size, O(1) |
| `get(k)` | `Option` view |
| `has_key(k)` | `bool` |
| `insert(k, v)` | returns old value as `Option` |
| `remove(k)` | returns removed value as `Option` |
| `entry(k).or_insert(v)` | insert if missing, then view |
| `keys()`, `values()`, `values_mut()`, `iter()`, `into_iter()` | iterate |
| `clear()`, `reserve(n)`, `retain(f)` | change in place |
| `Set`: `insert(x)`, `remove(x)`, `contains(x)`, `union(&o)`, `intersection(&o)`, `difference(&o)` | set ops; the last three return iterators |

Hash function: per-process seeded foldhash-style 128-bit folded multiply (`__hash_seed()` + `__folded_mul_u64`), with explicit `hash_unseeded_u64(x)` for unseeded hashing.

### String, Str, Bytes
See SPEC "Strings". Methods:
| Name | Meaning |
| --- | --- |
| `byte_len()`, `is_empty()` | O(1) |
| `count_chars()` | O(n) |
| `chars()`, `bytes()`, `lines()`, `split(sep)`, `split_whitespace()` | iterators |
| `push(c)`, `push_str(s)`, `insert(i, c)`, `clear()`, `truncate(n)` | change in place |
| `trim()`, `trim_start()`, `trim_end()` | `Str` view, no allocation |
| `starts_with(s)`, `ends_with(s)`, `contains(s)`, `find(s)` | search |
| `replaced(a, b)`, `uppercased()`, `lowercased()`, `repeated(n)` | new `String` |
| `uppercase()`, `lowercase()` | change in place (ASCII-only fast path) |
| `as_str()`, `as_bytes()` | views |
| `to_string()` | copy into a new `String` |
| `into_bytes()` | take ownership as `Bytes` |
| `String.try_from_utf8(b)`, `String.from_utf8_unchecked(b)` | build |
| `try_parse[T]()` | parse into `T`, returns `Result` |

### Iter (trait) and adapters
Core: `next()`. Adapters return lazy iterators and compile into plain loops:
`map`, `filter`, `filter_map`, `enumerate`, `zip`, `chain`, `take`, `skip`, `take_while`, `skip_while`, `step_by`, `rev`, `flat_map`, `windows(n)`, `chunks(n)`, `peekable`.
Consumers do the work (verbs): `collect[C]()`, `count()`, `sum()`, `product()`, `min()`, `max()`, `min_by_key(f)`, `max_by_key(f)`, `fold(init, f)`, `reduce(f)`, `any(f)`, `all(f)`, `find(f)`, `position(f)`, `for_each(f)`, `last()`.
Consumers walk the whole iterator, so they are O(n) even when the name is short (`count`, `last`).
Parallel: `par_iter()` on `List`/`Slice` gives the same adapters, split across cores.

### Box, Rc, Arc, Pool
| Name | Meaning |
| --- | --- |
| `Box.new(x)` | heap value, single owner |
| `Rc.new(x)`, `Arc.new(x)` | shared, copy-on-write (`RcWeak[T]` / `ArcWeak[T]` via `downgrade()` / `upgrade()`) |
| `clone()` / `copy()` | new handle, strong refcount +1 |
| `strong_count()`, `weak_count()`, `ptr_eq(other)` | refcounts and pointer identity |
| `with_ref(f)`, `get_mut(f)`, `make_mut(f)` | shared read, unique in-place mutation, and copy-on-write mutation |
| `Pool.new()`, `pool.insert(x) -> Handle[T]`, `pool.get(h)`, `pool.remove(h)`, `pool.is_alive(h)` | generational handles (`with_ref`, `with_mut`, `set`) |

### Concurrency and Synchronization
| Name | Meaning |
| --- | --- |
| `thread_spawn(f) -> JoinHandle[T]`, `handle.join() -> T` | unscoped OS thread (`move`-only `Sendable` captures) |
| `thread_scope(fn(s: ThreadScope) { s.spawn(f) })` | scoped OS threads (may borrow `Sync` outer values) |
| `task_group g { g.start(f) }`, `g.cancel_all()`, `t.cancel()`, `cancel_shield { }` | structured fork-join on the shared work-stealing pool, and canceling (SPEC §9.3) |
| `Mutex[T]` (`new`, `lock`, `try_lock`, `into_inner`) | mutual exclusion; `MutexGuard[T]` (`value`, `value_mut`, `swap`) |
| `RwLock[T]` (`new`, `read`, `write`, `into_inner`) | reader-writer lock; `RwLockReadGuard[T]` (`value`) / `RwLockWriteGuard[T]` (same methods as `MutexGuard[T]`) |
| `Condvar` (`new`, `wait[T](&guard)`, `notify_one`, `notify_all`) | sequence-counter futex condition variable |
| `channel[T](cap) -> (Sender[T], Receiver[T])` | MPMC channel (`cap == 0` unbounded, `cap > 0` bounded) |
| `Sender[T]` (`clone`, `send(move v) -> Result[(), SendError]`, `close`) | MPMC channel sender end |
| `Receiver[T]` (`clone`, `recv() -> Result[T, RecvError]`, `try_recv() -> Result[T, TryRecvError]`) | MPMC channel receiver end |
| `AtomicI64`, `AtomicU64`, `AtomicUsize`, `AtomicBool`, `AtomicPtr[T]` | inline atomics (`load`, `store`, `swap`, `fetch_add`, `fetch_sub`, `compare_exchange`) with `Ordering` |

### Traits in std
`Copy`, `Copyable`, `Drop`, `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Iter`, `IntoIter`, `Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not`, `Index`, `Sendable`, `Sync`, `Io`.
`Clone` does not exist: deep copy is `.copy()` from the `Copyable` trait. (`Copy` = implicit bit copy for small types, `Copyable` = explicit `.copy()`.)

### Io
See SPEC §9 (`Io` trait: `print`, `println`, `eprint`, `eprintln`, `write_bytes`, `write_file`, `write_file_bytes`, `read_file`, `read_file_bytes`, `read_line`, `args`; `BlockingIo` implements it).

### Process and environment
`env.args()` / `io.args()` return `List[String]`; `Io` provides `print`, `println`, `eprint`, `eprintln`, `write_bytes`, `read_line`, `read_file`/`write_file`, and `read_file_bytes`/`write_file_bytes`.

## 4. Decided / remaining implementation choices
- **Hash function for `Map`:** decided — per-process seeded foldhash-style 128-bit folded multiply (`DECISIONS.md`, 2026-12-18).
- **Sort algorithm:** decided — `ipnsort` (`sort_unstable`) and adaptive natural-run merge sort (`sort`), with IEEE `totalOrder` for floats.
- **`Show` and `Debug`:** decided — kept separate, both writing into `inout String` (`DECISIONS.md`, 2026-12-17).
- **`ks.toml` fields:** open (to be decided when packaging lands).
