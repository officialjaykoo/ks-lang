# KS-Lang against Rust, and what is planned

What Rust has and what KS has for it, then what is planned but not built. `docs/SPEC.md` says how the language works; where the two disagree, SPEC is right. Every type and method that std has is in `docs/guide/std/` (`ksc doc <name>`), which a test compares with the sources.

Goal: what Rust can do for real programs, with KS's own rules.

## Features

| Rust | KS |
| --- | --- |
| Primitive types, tuples, arrays | The same; `Array[T, N]` for `[T; N]` |
| `let`, `let mut` | `let`, `var` |
| `if`, `match`, `loop`, `while`, `for` | The same; `match` must be exhaustive, patterns nest |
| Structs, enums with data | `type`, `enum` |
| Methods | `impl`; receivers `self`, `inout self`, `move self` |
| Ownership and moves | Move by default, `.clone()` for a deep copy |
| References and lifetimes | Parameters `let`, `inout`, `move`; views that are tracked, no lifetimes |
| Borrow checker | One check of accesses and loans in each function (SPEC §6) |
| Index and division checks | A proof, or `checked` in the source; `requires` on functions (SPEC §7.1) |
| `Option`, `Result`, `?` | The same |
| Generics, trait bounds, associated types | `fn f[T: Ord](x: T)`, a copy for each type |
| Operator overloading | Operator traits of std |
| `Box`, `Vec`, `VecDeque`, `String`, `HashMap`, `HashSet` | `Box`, `List`, `Deque`, `String` and `Str`, `Map`, `Set` |
| `IndexVec` (the crate `index_vec`; rustc has its own) | `Table[I, T]`, whose index is a type with `@derive(Id)` |
| `BTreeMap`, `BTreeSet`, `BinaryHeap` | `SortedMap`, `SortedSet`, `PriorityQueue`, which gives the smallest first |
| `Drop` | `Drop`, and `defer`, `errdefer` |
| `&[T]`, `&mut [T]` | `Slice[T]`, `SliceMut[T]` |
| `Rc`, `Arc`, `RefCell` | `Rc`, `Arc` with copy-on-write; no `RefCell`: use `Pool`, `Mutex` or atomics |
| Arena crates | `region r { }`, `Pool[T]` |
| `unsafe`, raw pointers, FFI | `unsafe { }`, `*T`, `extern "C" fn`, `@export`, `@c` |
| Closures | `fn(x) => e`, on the stack; `Box[fn(..)]` to keep one |
| Iterators and adapters | `Iter` and its adapters, inlined by LLVM; no fusion of its own |
| Threads, `Send`, `Sync`, locks, channels | `thread_spawn`, `thread_scope`, `Sendable`, `Sync`, `Mutex`, `RwLock`, `Condvar`, `Atomic*`, `channel` |
| `rayon` | `par for`, `task_group` |
| `async`, Tokio | `io: Io`, `task_group`, `Task[T]`, canceling, `EventedIo` (SPEC §9) |
| `std::net` | `TcpListener`, `TcpStream`, `UdpSocket`, `SocketAddr` through `Io`, IPv4 only |
| `std::fs`, `Path`, `Command`, `env` | `File`, `Path` for plain text, `Command`, and methods of `Io` |
| `SystemTime`, crates `chrono` and `rand` | `DateTime` in UTC, `Random` |
| `const fn`, const generics | `comptime` |
| `#[derive]` | `@derive(Copy, Clone, Eq, Ord, Hash, Show, Debug, Id)` |
| `serde`: `Serialize`, `Deserialize`, `rename` | `@derive(Encode, Decode)`, `@name("x")` on a field; formats are packages |
| `format!`, `Display`, `Debug` | `f"..."`, `Show`, `Debug` |
| `#[test]`, doc comments | `@test`, `///` |
| `std::simd`, `is_x86_feature_detected!` | `vector for`, `Simd[T, N]`, `Mask[T, N]`, `@multiversion(avx2, avx512)` |
| `#[repr]`, alignment | `@c`, `@align(n)`, `@soa` |
| Cargo, clippy, rustdoc | `ksc new`, `add`, `build`, `run`, `test`, `check` (with hints for faster code), `fix`, `doc`, `explain` |
| Profile-guided optimization | `ksc build --pgo=train`, `--pgo=use` |

**Left out on purpose:** lifetimes, macros, inheritance, exceptions, null, GC, implicit conversions, borrow checks at run time, WASM, embedded, `no_std`, a central registry of packages.

## Planned, not built

None of this has a date. The names are plans too.

| Area | Planned |
| --- | --- |
| Language | `ensures`, `select { }`, `timeout(d) { }`, `asm { }` in `unsafe`, `@inline`. The word `ensures` is reserved; for `select` and `timeout` see SPEC §9.3 |
| Tools | `ksc fmt`, a language server, `ksc doc --json` |
| `Option`, `Result` | `expect`, `and_then`, `or_else` |
| `List` | `new_in(r)`, `sorted`, `reversed`, `deduped`, `par_sort` |
| `Map` | `values_mut` |
| `String`, `Str` | `insert(i, c)`, `slice_unchecked`, a generic `try_parse[T]` |
| Iterators | `skip_while`, `flat_map`, `peekable`, `product`, `min_by_key`, `max_by_key`, `reduce`, `for_each`, `last`, `par_iter` |
| Tasks | `g.wait_next(io)`, `g.wait_all(io)`, `Task[()]` |
| `Io` | `default_io()`, files without blocking the thread, IPv6 |
