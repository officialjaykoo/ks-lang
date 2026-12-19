# KS-Lang Syntax Migration Table (Old KS -> Rust-Aligned v2)

Owner decision (`docs/DECISIONS.md`, 2026-12-19): KS-Lang syntax follows Rust wherever syntax does not affect performance ("Rust without lifetimes, plus performance keywords"). Old KS syntax is removed, not kept as an alias.

This table is the authoritative checklist for the implementation steps (Steps 1a, 1b, 2–6) following Step 0 (`docs/SPEC.md` + `docs/MIGRATION.md`).

---

## Step 1a — Semicolons, `let mut`, and Block Comments

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| Statement termination | Newline-terminated (Go-style) | Required `;`; Rust tail-expression rule | Block-bodied statements (`if`, `match`, `for`, `vector for`, `par for`, `while`, `loop`, `region`, `task_group`, `unsafe`, `comptime`, `defer { }`, `errdefer { }`) need no trailing `;` |
| Block comments | None (`//` and `///` only) | `//`, `///`, and nested `/* ... */` | Matches Rust lexer |
| Immutable binding | `let x = 1` | `let x = 1;` | Unchanged keyword, adds `;` |
| Mutable binding | `var y = 2` | `let mut y = 2;` | `var` removed (compile error pointing to `let mut`); `mut` added |
| `comptime let` | `comptime let N = 4` | `comptime let N = 4;` | Adds `;` |
| `defer` single statement | `defer cleanup()` | `defer cleanup();` | `defer { ... }` needs no trailing `;` |
| Trait method signature & assoc type | `type Item` / `fn hash(self) -> u64` | `type Item;` / `fn hash(self) -> u64;` | Trailing `;` in Step 1a (`&self` in Step 3); impl `type Item = T;` also gets `;` |
| `use` / `extern` declaration | `use std.io` / `extern "C" fn puts(s: *u8) -> i32` | `use std.io;` / `extern "C" fn puts(s: *u8) -> i32;` | Trailing `;` in Step 1a (`::` in Step 2; `extern "C" { ... }` block in Step 5) |

---

## Step 1b — `struct`, Struct Literals, and Enum Variants

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| Struct declaration | `type Point { x: f32, y: f32 }` | `struct Point { x: f32, y: f32 }` | `type` keyword replaced by `struct` (`type Item` kept for trait associated types) |
| Struct literal | `Point(x: 1.0, y: 2.0)` | `Point { x: 1.0, y: 2.0 }` | Supports field shorthand `Point { x, y }`; disallowed directly in `if`/`while`/`match`/`for` scrutinees without `(...)` (Rust rule) |
| Enum variant declarations | `enum Shape { Circle(r: f32), Rect(w: f32, h: f32), Empty }` | `enum Shape { Circle(f32), Rect { w: f32, h: f32 }, Empty }` | Tuple variants use positional types in `(...)`; named-field variants use `{ ... }` |
| Enum variant construction & patterns | `Shape.Circle(r: 5.0)`, `Shape.Rect(w, h)` | `Shape.Circle(5.0)`, `Shape.Rect { w, h }` | `::` separator lands in Step 2 |

---

## Step 2 — Paths (`::`)

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| Module import path | `use std.io;` / `use foo.Item;` | `use std::io;` / `use foo::Item;` | `::` for all module paths |
| Qualified function / type path | `math.sqrt(x)` | `math::sqrt(x)` | `.` reserved strictly for fields, tuple indices, and methods |
| Enum variant path | `Shape.Circle(5.0)`, `Ordering.Relaxed` | `Shape::Circle(5.0)`, `Ordering::Relaxed` | User enum variants stay qualified; prelude `Some`/`None`/`Ok`/`Err` may stay unqualified |
| Associated constructor / function | `List.new()`, `Box.new(x)`, `AtomicI64.new(0)` | `Vec::new()`, `Box::new(x)`, `AtomicI64::new(0)` | Type-associated functions use `::` (container renames in Step 4) |

---

## Step 3 — Parameters, Call Sites & Method Receivers (`&` / `&mut` / by value)

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| `Copy` read-only parameter | `fn f(n: i64, p: Point)` | `fn f(n: i64, p: Point)` | `Copy` types (numbers, `bool`, `char`, small `Copy` structs) stay by value |
| Non-`Copy` read-only parameter | `fn f(a: Vec<u32>)` | `fn f(a: &Vec<u32>)` | Only non-`Copy` read-only parameters become `&T`; second-class reference (no lifetimes, cannot be stored or returned) |
| Exclusive mutable parameter | `fn f(inout b: T)` | `fn f(b: &mut T)` | `inout` removed; exclusivity & LLVM `noalias` preserved |
| By-value / owning parameter | `fn f(sink c: T)` | `fn f(c: T)` | `sink` removed; moves non-`Copy`, copies `Copy` |
| Call-site shared borrow | `f(x)` | `f(&x)` | Explicit `&x` when parameter is `&T` (`Copy` args stay `f(n)`) |
| Call-site mutable borrow | `f(&y)` | `f(&mut y)` | Replaces single-`&` mutation mark |
| Call-site move / by-value | `f(move z)` | `f(z)` | Call-site `move` keyword removed (`move` stays only for `move \|...\|` closures) |
| Read-only method receiver | `fn len(self) -> usize` | `fn len(&self) -> usize` | Auto-ref on receiver (`xs.len()`) |
| Mutating method receiver | `fn push(inout self, sink x: T)` | `fn push(&mut self, x: T)` | Auto-mut-ref on receiver (`xs.push(x)`); receiver must be `let mut` or `&mut` |
| Consuming method receiver | `fn into_bytes(sink self) -> Bytes` | `fn into_bytes(self) -> Bytes` | Moves `self` by value |

---

## Step 4 — Types, Generics, Arrays, Slices, `&str` & Container Names

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| Generic parameters | `fn max[T: Ord](a: T, b: T) -> T` | `fn max<T: Ord>(a: T, b: T) -> T` | Angle brackets `<...>` on `fn`, `struct`, `enum`, `trait`, `impl` |
| Generic type arguments | `Result[(), Error]`, `Option[i64]` | `Result<(), Error>`, `Option<i64>` | Angle brackets `<...>` in type position |
| Expression-position type args | `max[i32](a, b)`, `List[u32].new()`, `p.cast[u8]()` | `max::<i32>(a, b)`, `Vec::<u32>::new()`, `p.cast::<u8>()` | Rust turbofish `::<T>` removes `<` vs comparison ambiguity |
| Const generic parameter | `[comptime N: usize]` | `<const N: usize>` | Rust const generics (`comptime { }` blocks & `comptime let` stay) |
| Growable array | `List[T]` | `Vec<T>` | `Vec::new()`, `Vec::with_capacity(n)`, `v.extend_from_slice(&[T])` |
| Hash map & hash set | `Map[K, V]`, `Set[T]` | `HashMap<K, V>`, `HashSet<T>` | `m.contains_key(&k)` replaces `m.has_key(k)` |
| Fixed-size array type | `Array[T, N]` | `[T; N]` | `Copy` if `T: Copy` |
| Fixed-size array fill | `Array.filled(0.0)` | `[0.0; N]` | Replaces `Array.filled(x)` |
| Immutable slice type | `Slice[T]` | `&[T]` | Second-class view (cannot be stored or returned) |
| Mutable slice type | `SliceMut[T]` | `&mut [T]` | Second-class mutable view |
| Sub-slicing (immutable / mutable) | `xs[a..b]`, `xs.as_slice_mut()[a..b]` | `&xs[a..b]`, `&mut xs[a..b]` | Single `a <= b <= len` trap check; zero-bounds-check `for x in &xs[a..b]` |
| String slice type | `Str` | `&str` | Second-class UTF-8 view; literals `"..."` are `&str` |
| Raw pointer types | `*T` | `*const T`, `*mut T` | Deref/offset still gated by `unsafe` (`E0031`) |
| Non-escaping closure parameter | `f: fn(i32) -> i32` | `F: Fn(i32) -> i32` / `impl Fn(i32) -> i32` / `fn(i32) -> i32` | `FnMut` / `FnOnce` accepted too; all monomorphize statically |
| Escaping closure type | `Box[fn(i32) -> i32]` | `Box<dyn Fn(i32) -> i32>` | Also `Box<dyn FnMut(...)>` / `Box<dyn FnOnce(...)>` |
| Portable SIMD vector type | `Vec[f32, 8]` (draft) | `Simd<f32, 8>` | Renamed because `Vec<T>` is now the growable array |

---

## Step 5 — Expressions (`as`, Closures, Attributes, `extern` Blocks)

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| Lossless / truncating / float numeric cast | `x.to_usize()`, `x.wrapping_to_u32()`, `x.truncated_to_i64()` | `x as usize`, `x as u32`, `x as i64` | Exact Rust `as` semantics |
| Checked fallible numeric cast | `x.try_to_u32()` | `u32::try_from(x)` | Returns `Result<u32, TryFromIntError>` |
| Single-expression closure | `fn(x) => x * 2` | `\|x\| x * 2` | Automatic borrow inference (`&` / `&mut`) |
| Block / typed closure | `fn(x: i32) { x + 1 }` | `\|x: i32\| { x + 1 }` | Optional `-> R` return type |
| Mutating capture closure | `fn[&count](x) { count += x }` | `\|x\| { count += x; }` | Per-variable capture list removed; `&mut` capture inferred |
| By-value capture closure | `fn[move buf]() { ... }` | `move \|\| { ... }` | Moves all captured non-`Copy` bindings; required for escaping `Box<dyn Fn(...)>` and `thread_spawn` |
| Optimization / layout attributes | `@inline`, `@soa`, `@relaxed`, `@c`, `@cold`, `@align(N)` | `#[inline]`, `#[soa]`, `#[relaxed]`, `#[repr(C)]`, `#[cold]`, `#[repr(align(N))]` | `#[relaxed]` works on both functions and blocks (`#[relaxed] { ... }`) |
| Test / derive attributes | `@test`, `@derive(...)` | `#[test]`, `#[derive(...)]` | Replaces `@test` and `@derive` |
| FFI export / link / extern blocks | `@export("s")`, `@link("l")`, `extern "C" fn f(...);` | `#[no_mangle]` / `#[export_name = "s"]`, `#[link(name = "l")]`, `extern "C" { fn f(...); }` | Matches Rust FFI syntax |

---

## Step 6 — Library Names & Compiler Builtins

| Feature | Old KS syntax | New v2 syntax | Notes |
|---|---|---|---|
| Deep copy trait & method | `Copyable`, `x.copy()` | `Clone`, `x.clone()` | `#[derive(Clone)]` replaces `@derive(Copyable)` |
| String byte length | `s.byte_len()` | `s.len()` | O(1) bytes, matching Rust; O(n) scalar count is `s.chars().count()` |
| UTF-8 validation | `String.try_from_utf8(b)`, `Str.from_utf8(s)` | `String::from_utf8(b)`, `str::from_utf8(s)` | Keeps SIMD UTF-8 validation |
| String parsing | `s.try_parse_i64()`, `s.try_parse_usize()` | `s.parse::<i64>()`, `s.parse::<usize>()` | Generic `parse::<T>()` |
| Formatting trait | `Show` | `Display` | `{}` uses `Display`, `{:?}` uses `Debug` |
| Format string / stdout / stderr | `f"x = {x}".to_string()`, `io.println(...)`, `io.print(...)` | `format!("x = {}", x)`, `println!("x = {}", x)`, `print!(...)` | Compiler builtins (no macro system); `f"..."` and `Format` removed |
| Zero-alloc buffer formatting | `buf.write_format(f"x = {x}")` | `write!(&mut buf, "x = {}", x)` | Compiler builtin writing directly into `&mut String` |
| Assertions & panic | `assert(cond)`, `__abort()` | `assert!(cond)`, `panic!(...)` | Compiler builtins (`panic = abort`) |
| Compile-time error | `compile_error("msg")` | `compile_error!("msg")` | Compiler builtin |

---

## Unchanged KS-Only Constructs

These constructs keep their semantics across all steps (updating only surrounding `;`, `::`, `&`/`&mut`, `<T>`, and `#[...]` syntax):

- `vector for` (guaranteed SIMD vectorization, `E0036`)
- `par for` (guaranteed disjoint thread-pool parallelism + deterministic `reduce(op: init)`, `E0034`)
- `region r { ... }` (`Region`, `RegionBox<T>`, `RegionId<T>`, `E0035`)
- `task_group g { ... }`, `select { ... }`, `cancel_shield { ... }`, `timeout(d) { ... }`
- `comptime` (`comptime { ... }`, `comptime let`, `comptime k: T`)
- `defer` / `errdefer`
- `Io` parameter suspend-marker rule (no `async fn`)
- `Pool<T>` generational slab with `Handle<T>`
- `#[soa]` and `#[relaxed]`
