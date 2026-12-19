# KS-Lang Specification

Status: v2 (Rust-aligned syntax), 2026-12-19 (per `docs/DECISIONS.md`: "Rust without lifetimes, plus performance keywords"; old KS syntax is removed, not kept as an alias).

## 1. Principles

KS-Lang uses Rust's syntax wherever syntax does not affect performance ("Rust without lifetimes, plus performance keywords"), paired with KS-Lang's second-class reference model and explicit performance constructs. Every rule is held to four tests:

- **Cost is visible.** Allocation, copying, and mutation show in the syntax or in the name. There is no hidden allocation.
- **No aliasing.** References (`&T`, `&mut T`, `&[T]`, `&mut [T]`, `&str`) cannot be stored or returned, and `&mut` mutation is exclusive, so the compiler proves `noalias` without lifetime annotations.
- **Familiar to read and write.** Standard syntax follows Rust (Rust Reference / `rustc_parse` / `syn`) so programmers and agents do not fight gratuitous syntax differences; KS-only keywords exist only for performance and structured-concurrency guarantees Rust lacks.
- **No silent degradation.** If the compiler cannot perform an optimization it promised (`vector for`, `par for`, `#[soa]`, `#[inline]`), it reports a compile error or warning.

## 2. Lexical structure

- Source files are UTF-8 with the extension `.ks`. One file is one module.
- **Comments:** `//` to end of line, `///` doc comments, and `/* ... */` nested block comments (matching Rust).
- **Semicolons and blocks:** Statements end with `;`, following Rust's tail-expression rule: the final expression of a block without a trailing `;` is the block's value. Block-bodied expressions (`if`, `match`, `while`, `loop`, `for`, `vector for`, `par for`, `region`, `task_group`, `unsafe`, `comptime`, `cancel_shield`, `timeout`, `select`, `defer { ... }`, `errdefer { ... }`) do not require a trailing `;` when used as statements.
- **Keywords:**
  - Rust-aligned: `fn let mut struct enum trait impl for in while loop break continue return if else match use pub move as const extern unsafe self Self true false`.
  - KS-only (performance, regions, comptime, structured concurrency, cleanup): `vector par region comptime task_group select cancel_shield timeout defer errdefer`.
- **Literals:** integers `42`, `0xFF`, `0b1010`, `1_000_000`, with an optional type suffix (`42u8`, `0usize`) — integer literals take their type from context (as in Rust, e.g. `0..5` used as an array index is `usize`), defaulting to `i64` when unconstrained; floats `1.0`, `2.5e-3` (default `f64`); `char` literals `'a'` (one Unicode scalar, 4 bytes); `true`/`false`. A string literal `"..."` is a static `&str` and does not allocate.

## 3. Syntax

Statements use `;`, blocks use `{ ... }` with Rust's tail-expression rule, generics use `<T>` (with turbofish `::<T>` in expressions), paths use `::`, and attributes use `#[...]`.

| Element | Syntax | Notes |
|---|---|---|
| Variables | `let x = 1;` / `let mut y = 2;` | `let` is immutable, `let mut` is mutable |
| Functions | `fn add(a: i32, b: i32) -> i32 { a + b }` | Tail expression without `;` is the return value |
| Parameters | `fn f(a: &T, b: &mut T, c: T)` | Shared borrow / exclusive mutate / by value (move for non-`Copy`). Replaces `let`/`inout`/`sink` |
| Call sites | `f(&x, &mut y, z)` | `&x` borrows, `&mut y` mutates exclusively, `z` passes by value (moves non-`Copy`). Replaces `&y` / `move z` |
| Methods | `fn len(&self) -> usize`, `fn push(&mut self, x: T)`, `fn into_bytes(self)` | Auto-ref on receiver: `v.push(x)` requires `v` to be `let mut` or `&mut` |
| Struct | `struct Point { x: f32, y: f32 }` | The compiler reorders fields; `#[repr(C)]` fixes C order |
| Struct literal | `Point { x: 1.0, y: 2.0 }` | Disallowed directly in `if`/`while`/`match`/`for` headers without `(...)` (Rust rule) |
| Enum | `enum Shape { Circle(f32), Rect { w: f32, h: f32 }, Empty }` | Tagged union; user variants are qualified (`Shape::Circle(5.0)`, `Shape::Empty`); prelude `Some`, `None`, `Ok`, `Err` may be unqualified |
| Match | `match s { Shape::Circle(r) => ..., Shape::Rect { w, h } => ..., Shape::Empty => ... }` | Non-exhaustive match is a compile error |
| Trait | `trait Hash { fn hash(&self) -> u64; }` / `impl Hash for Point { ... }` | No inheritance; Rust RFC 2451 coherence & orphan rule |
| Generics | `fn max<T: Ord>(a: T, b: T) -> T` / `max::<i32>(a, b)` | Monomorphized, zero runtime cost; turbofish `::<T>` in expressions |
| Loops | `for i in 0..n { }`, `while c { }`, `loop { }` | `0..n` is half-open |
| Performance loops | `vector for i in 0..n { }`, `par for i in 0..n { }` | Compile error if not vectorized / parallelized |
| Errors | `Result<T, E>`, postfix `?` | No exceptions; panic aborts |
| Absence | `Option<T>` | No null |
| Compile time | `<const N: usize>`, `comptime let`, `comptime { ... }`, `comptime k: usize` | Rust const generics + KS `comptime` blocks/bindings |
| Regions | `region r { let p = r.alloc(val); }` | Freed in bulk at block end |
| Low level | `unsafe { ... }`, `*const T`, `*mut T`, `extern "C" { fn ...; }` | Raw deref/offset and FFI calls only inside `unsafe` |
| Attributes | `#[inline]`, `#[soa]`, `#[relaxed]`, `#[repr(C)]`, `#[repr(align(N))]`, `#[cold]`, `#[test]`, `#[derive(...)]`, `#[no_mangle]`, `#[export_name = "s"]`, `#[link(name = "l")]` | Rust-style `#[...]` attributes |
| Modules | file = module, `use std::io;`, `pub` | Paths use `::` |
| Compiler builtins | `println!(...)`, `print!(...)`, `format!(...)`, `write!(&mut buf, ...)`, `assert!(...)`, `panic!(...)`, `compile_error!(...)` | Rust `!` call syntax; compiler builtins only (no macro system) |

**Operators & precedence** (highest to lowest, matching Rust):

| Precedence | Operators | Notes |
|---|---|---|
| Cast | `as` | Explicit numeric/pointer cast with Rust semantics (see Rules below) |
| Unary | `-`, `!`, `&`, `&mut` | `!` is logical not on `bool` and bitwise not on integers (`Neg`, `Not`); `&` / `&mut` form second-class references |
| Multiplicative | `*`, `/`, `%` | Left-associative (`Mul`, `Div`, `Rem`) |
| Additive | `+`, `-` | Left-associative (`Add`, `Sub`) |
| Shift | `<<`, `>>` | Right operand may be any integer type; shift amount is masked by `bit_width - 1` (never LLVM poison); `>>` is arithmetic on signed integers and logical on unsigned (`Shl`, `Shr`) |
| Bitwise AND | `&` | Integers and `bool` (`BitAnd`) |
| Bitwise XOR | `^` | Integers and `bool` (`BitXor`) |
| Bitwise OR | `|` | Integers and `bool` (`BitOr`) |
| Comparison | `==`, `!=`, `<`, `<=`, `>`, `>=` | `Eq`, `Ord` |
| Logical AND | `&&` | Short-circuiting on `bool` |
| Logical OR | `||` | Short-circuiting on `bool` |
| Assignment | `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=` | Statement-level only (not expressions); on user types, `a op= b` desugars to `a = a op b` via the matching operator trait |

**Rules**

- Integer arithmetic wraps on overflow in release builds and traps in debug builds. Division by zero always traps (abort). Bitwise shifts mask the shift amount by `bit_width - 1` (matching Rust release semantics; zero extra instructions on 32/64-bit x86-64/ARM64 and never LLVM poison).
- There are no implicit conversions. Explicit numeric casts use `x as T` with Rust semantics (lossless widening, integer bit truncation/sign reinterpretation, int-to-float rounding to nearest, float-to-int saturating truncation toward zero). Fallible checked conversions use `T::try_from(x)`.
- Operator overloading exists only through the prelude operator traits (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not`, `Eq`, `Ord`, `Index`).
- **Construction:** struct values use Rust brace syntax `Point { x: 1.0, y: 2.0 }` (with field shorthand `Point { x, y }`). Following Rust's grammar, struct literals are disallowed directly in `if`, `while`, `match`, and `for` scrutinees/headers without parentheses (`if x == (Point { x: 0.0, y: 0.0 }) { ... }`). Enum variants use `Enum::Variant(...)` (tuple variants), `Enum::Variant { ... }` (struct variants), or `Enum::Variant` (unit variants); user enum variants are always qualified, while prelude `Some`, `None`, `Ok`, `Err` may be written unqualified.
- **Generics and turbofish:** Generic parameter lists use `<T>` in declarations and type positions (`Vec<i32>`, `HashMap<String, i64>`). In expression position, explicit type arguments use turbofish `::<T>` (`max::<i32>(a, b)`, `s.parse::<usize>()`) so `<` always parses as less-than in expressions, matching Rust.
- **Method receivers:** `&self` reads, `&mut self` mutates exclusively, and `self` consumes the receiver by value. Calling a `&mut self` method (`v.push(x)`) auto-borrows `v` mutably with no `&mut` prefix at the call site; `v` must be a `let mut` binding or `&mut` parameter.

**Grammar sketch** (EBNF, following Rust's grammar plus KS-only constructs):

```
file        = { item } ;
item        = { attr } [ "pub" ] ( fn_def | struct_def | enum_def | trait_def | impl_def | use_decl ) ;
attr        = "#" "[" ident [ "(" args ")" ] "]" ;
use_decl    = "use" path ";" ;
path        = ident { "::" ident } ;
fn_def      = [ "unsafe" ] "fn" ident [ generics ] "(" [ params ] ")" [ "->" type ] block ;
generics    = "<" generic { "," generic } [ "," ] ">" ;
generic     = "const" ident ":" type | ident [ ":" bounds ] ;
params      = param { "," param } [ "," ] ;
param       = [ "comptime" ] ident ":" type | [ "&" [ "mut" ] ] "self" ;
struct_def  = "struct" ident [ generics ] "{" [ field { "," field } [ "," ] ] "}" ;
enum_def    = "enum" ident [ generics ] "{" variant { "," variant } [ "," ] "}" ;
variant     = ident [ "(" type { "," type } [ "," ] ")" | "{" field { "," field } [ "," ] "}" ] ;
trait_def   = "trait" ident [ generics ] "{" { fn_sig ";" } "}" ;
impl_def    = "impl" [ generics ] path [ "for" type ] "{" { fn_def } "}" ;
block       = "{" { stmt } [ expr ] "}" ;
stmt        = "let" [ "mut" ] pattern [ ":" type ] "=" expr ";"
            | "comptime" "let" ident [ ":" type ] "=" expr ";"
            | ( [ "vector" | "par" ] "for" ) pattern "in" expr_no_struct block
            | "while" expr_no_struct block | "region" ident block | "task_group" ident block
            | "defer" ( block | stmt ) | "errdefer" block
            | expr_with_block
            | expr ";" ;
expr        = "if" expr_no_struct block [ "else" ( block | expr ) ]
            | "match" expr_no_struct "{" { arm } "}" | "loop" block | "unsafe" block | "comptime" block
            | "#" "[" "relaxed" "]" block
            | "cancel_shield" block | "timeout" "(" expr ")" block | "select" "{" { arm } "}"
            | closure | "return" [ expr ] | "break" [ expr ] | "continue" | binary ;
closure     = [ "move" ] "|" [ cparam { "," cparam } ] "|" [ "->" type ] ( block | expr ) ;
cparam      = ident [ ":" type ] ;
postfix     = primary { "." ident [ "::" "<" types ">" ] [ "(" [ args ] ")" ]
                      | "::" "<" types ">"
                      | "(" [ args ] ")"
                      | "[" expr_or_range "]"
                      | "?" } ;
builtin     = ident "!" "(" [ args ] ")" ;
```

### Example

```ks
use std::math;

struct Body {
    pos: Vec3,
    vel: Vec3,
    mass: f64,
}

fn advance(bodies: &mut Vec<Body>, dt: f64) {
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let d = bodies[i].pos - bodies[j].pos;
            let mag = dt / (d.dot(d) * math::sqrt(d.dot(d)));
            bodies[i].vel -= d * bodies[j].mass * mag;
            bodies[j].vel += d * bodies[i].mass * mag;
        }
    }
    vector for b in &mut bodies[..] {
        b.pos += b.vel * dt;
    }
}

fn main() -> Result<(), Error> {
    let mut bodies = load_bodies("input.txt")?;
    for _ in 0..1000 {
        advance(&mut bodies, 0.01);
    }
    println!("{}", compute_energy(&bodies));
    Ok(())
}
```

## 4. Types

- **Primitive types** (lowercase — the only exception to PascalCase, and all `Copy`):
  - Integers: `i8 i16 i32 i64 i128`, `u8 u16 u32 u64 u128`, `isize usize` (indexes and lengths are `usize`). Integer literals take their type from context (as in Rust: `0..5` used as an array index is `usize`), defaulting to `i64` when unconstrained.
  - Floats: `f32 f64` (default `f64` for float literals; fast math is enabled only via `#[relaxed]`).
  - Other primitives: `bool`, `char` (one Unicode scalar, 4 bytes), and the unit type `()`.
- **Compound value types:** `[T; N]` fixed-size arrays (`const N: usize`; `Copy` if `T` is `Copy`; literal syntax `[a, b, c]`, fill syntax `[x; n]`) and tuples `(A, B)` (`Copy` if all elements are `Copy`).
- **`Copy`, `Clone`, and `Drop`:** `Copy` is the implicit bit-copy marker for small types (primitives, `[T; N]` of `Copy` elements, tuples of `Copy` elements, and small structs with no heap ownership). Everything else moves. Explicit deep copy uses `.clone()` from the `Clone` trait. A `Drop` type cannot be `Copy`.
- **Standard containers:** `Vec<T>` (including `extend_from_slice(&[T])` for `T: Clone`, which reserves once and bulk-copies via `memcpy` for plain-data `Copy` `T`), `HashMap<K, V>`, `HashSet<T>`, `Box<T>`, `Rc<T>`, `Arc<T>`, `Pool<T>`, `Option<T>`, `Result<T, E>`.
- **Second-class references and views:** `&T`, `&mut T`, `&[T]` (read-only slice), `&mut [T]` (mutable slice), and `&str` (UTF-8 string slice). Slices are obtained via `v.as_slice()`, `v.as_mut_slice()`, or Rust-style sub-slicing (`&v[a..b]`, `&mut v[a..b]`, `&s[a..b]`, `&v[..b]`, `&v[a..]`, `&v[..]`, with a single `a <= b <= len` check that traps on out-of-range). `for x in &v[a..b]` / `for x in slice` iterates directly over `&[T]` / `&mut [T]` as a plain pointer loop with zero per-element bounds checks (`Copy` elements by value, non-`Copy` elements by read-only borrow). Second-class references and views can be passed as parameters, but cannot be stored in structs/enums/containers or returned from user functions; struct fields use owned types such as `String` or `Vec<T>`.
- **Raw pointers:** `*const T` and `*mut T` (safe to construct/inspect/cast; dereference and pointer arithmetic require `unsafe`).
- **SIMD vector types:** portable vector type `Simd<T, N>` (e.g. `Simd<f32, 8>`), parameterized by element type and lane count.
- **Strings:** `String` (owned), `&str` (second-class view), `Bytes` (unvalidated byte buffer); see §10.
- **Function & closure types:** `fn(i32) -> i32`, `F: Fn(i32) -> i32`, `impl Fn(i32) -> i32` (`FnMut`/`FnOnce` accepted too; all monomorphize statically); escaping closures are `Box<dyn Fn(i32) -> i32>` (also `FnMut`/`FnOnce`); see §11.
- **Async:** `Io` (trait), `Task<T>`, `Duration`, `Instant`, `Channel<T>`, `IoError`; see §9.

## 5. Naming rules

Names show cost while aligning standard library names with Rust. Types and traits use PascalCase (with primitive types in §4 as the only lowercase exception), everything else uses `snake_case`.

| Item | Case | Example |
|---|---|---|
| Types, traits, enum variants | PascalCase | `HashMap`, `Ord`, `Some` |
| Functions, variables, fields, modules | snake_case | `read_file`, `max_len` |
| Constants | SCREAMING_SNAKE | `MAX_THREADS` |
| Type parameters | One capital letter | `T`, `K`, `V` |

The words at the front or back of a function name fix its cost and behaviour:

| Pattern | Meaning | Example |
|---|---|---|
| noun | O(1), no allocation | `len()`, `capacity()` |
| verb | mutates `self` in place (`&mut self`) | `sort()`, `push(x)`, `clear()` |
| past participle | returns a new value (may allocate) | `sorted()`, `reversed()` |
| `as_` | zero-copy view, cannot be stored | `as_bytes()`, `as_str()` |
| `to_` | converts by copying | `to_string()` |
| `into_` | consumes `self` by value and converts | `into_bytes()` |
| `from_` | constructs from another value | `from_utf8(b)` |
| `new`, `with_` | constructors | `new()`, `with_capacity(n)` |
| `is_`, `contains_` | returns `bool` | `is_empty()`, `contains_key(&k)` |
| `try_` | returns `Result` | `try_from(x)` |
| `_unchecked` | skips checks; only inside `unsafe` | `get_unchecked(i)` |
| `par_` | runs on multiple cores | `par_sort()` |
| `_in` | allocates in the given region | `new_in(&mut r)` |

Rules:

- A function that allocates or is O(n) may not have a noun name. (`s.len()` on `String`/`&str` is O(1) bytes, matching Rust.)
- Only these abbreviations are allowed: `len`, `min`, `max`, `str`, `buf`, `ptr`, `idx`, `io`, `fmt`, `mut`, `vec`. Every other word is spelled out.
- One feature has one name. There are no alias functions.
- SIMD versions get no separate names; the compiler chooses them.

## 6. Memory model

The default is value semantics. There is no GC and no default reference counting. Memory is freed at the moment a scope ends, in a defined order.

1. **Values.** Every variable holds a value. Assignment and passing by value move non-`Copy` types, and using a variable after it has been moved is a compile error. A moved `let mut` binding may be re-initialized by direct assignment (`x = ...;`), after which it is live again. Only small types with the `Copy` trait copy implicitly: numbers, `[T; N]` of `Copy`, tuples of `Copy`, and small structs with no heap ownership.
2. **Deep copies are explicit.** A value that owns heap memory is copied only with `x.clone()` (from the `Clone` trait). There is no implicit deep copy.
3. **Three parameter modes (replacing `let` / `inout` / `sink`).** `&T` (shared read-only borrow), `&mut T` (exclusive mutable borrow), and `T` by value (takes ownership / moves non-`Copy`). Call sites write `&x`, `&mut y`, and `z` respectively. The compiler chooses whether a value is passed in registers or by pointer.
4. **References are second-class (no lifetimes).** `&T`, `&mut T`, `&[T]`, `&mut [T]`, and `&str` cannot be stored in a struct/enum/container or returned from a user function, so **no lifetime annotations (`'a`) are needed**. Views obtained via `&v[a..b]`, `&mut v[a..b]`, `v.as_slice()`, `s.as_str()`, or subscripting can be passed as parameters or used in place without copying, but cannot escape. Struct fields use owned types such as `String` or `Vec<T>`.
5. **Exclusivity and `noalias`.** In one call, a `&mut` argument may not overlap any other argument. The compiler proves this at compile time; if it cannot, that is a compile error. Because references cannot escape and exclusivity is proven, LLVM `noalias` is emitted on internal (non-FFI) exclusive parameters whose type cannot transitively alias (unchanged from KS's original `noalias` rule). Two elements of the same slice/vec are handled by methods such as `swap(i, j)` or `split_at_mut`.
6. **Heap containers and destructors.** `Box<T>`, `Vec<T>`, `HashMap<K, V>`, and `HashSet<T>` each have a single owner and are freed at the end of their scope, in reverse order of declaration. Custom destructors implement the `Drop` trait:
   ```ks
   impl Drop for File {
       fn drop(&mut self) { ... }
   }
   ```
   `drop` is called automatically at scope exit in reverse declaration order and is never called directly. A `Drop` type cannot be `Copy`.
7. **Sharing is explicit.** Use `Rc<T>` (one thread) or `Arc<T>` (many threads) only when several places must hold the same value. Mutating through one writes in place if it is the only holder and copies otherwise (copy-on-write via `make_mut`).
8. **Regions.** A `region r { ... }` block binds a lexical bump-allocation arena (`let mut r: Region`, backed by 64 KB doubling chunks via `__ks_alloc`). `r.alloc(val)` returns a second-class `RegionBox<T>`, `r.alloc_id(val)` returns a `Copy` `RegionId<T>` (`r.get(id)` / `r.set(id, val)`), and `r.alloc_slice(len, fill)` returns `&mut [T]` (convertible to `&[T]` via `.as_slice()`). All chunks are freed in bulk when the block exits, with no per-object `free` and no per-object `Drop`. Allocating a type with non-trivial `Drop` in a region, or letting any `RegionBox<T>`, `RegionId<T>`, `&[T]`/`&mut [T]`, or raw pointer from `r` escape `r` (via block return, `return`, outer `let mut` assignment, or an outer `thread_scope`/`task_group`), is a compile error (`E0035`). `Region`, `RegionBox<T>`, and `RegionId<T>` are non-`Sendable` and non-`Sync` (`E0033`); read-only `&[T]` views from `r` may be read inside nested `par for` / `thread_scope` / `task_group` blocks.
9. **Graphs and cycles.** Use indices instead of pointers. The standard library provides `Pool<T>`, a typed generational slab allocator (SoA metadata + data slabs via `__ks_alloc`, starting at 64 slots and doubling) with $O(1)$ `insert`/`remove`/`get`/`set`/`with_ref`/`with_mut`, $O(1)$ intrusive free-list slot reuse, exact-once `Drop` on removal and pool drop, and 32-bit generation counters on `Copy` `Handle<T>` (`idx: u32, gen: u32`) so stale handles are safely detected (`is_alive` returns `false`, lookups return `None`). Global `__ks_alloc` / `__ks_dealloc` call counts are exposed via `alloc_count()` and `dealloc_count()`.
10. **No hidden allocation.** Language features never allocate on their own. Closures live on the stack by default and are inlined; an escaping closure is written explicitly as `Box<dyn Fn(...)>` (also `FnMut`/`FnOnce`).
11. **Threads and shared ownership.** Values cross to another thread only by value (move). A `par for` reads shared `Sync` values, and the compiler splits any buffer it writes into disjoint pieces. Shared mutation uses only `Atomic*` and `Mutex<T>` / `RwLock<T>`. `Rc<T>`/`RcWeak<T>` provide single-threaded reference counting (non-`Sendable`, non-`Sync`); `Arc<T>`/`ArcWeak<T>` provide atomic thread-safe reference counting (`Sendable + Sync` iff `T: Sendable + Sync`). Both support `with_ref` (shared, no `noalias`/`readonly`), `get_mut` (unique only), and copy-on-write `make_mut`. Strong cycles leak.
12. **Structured concurrency.** A task lives only inside the scope that created it. A `task_group g { ... }` block waits for all of its tasks when it ends, and no task outlives its scope: there are no detached background tasks. Because of this, a task may safely borrow outer variables, and tasks need no heap allocation or reference counting. Async code follows the same rule.
13. **Regions and parallelism.** `par for` and `task_group` only read the outer region, and each task has its own region. The scope rule above guarantees the outer region is not freed before the tasks finish. These rules follow Elsman and Henriksen's work on regions with fork-join parallelism (PLDI 2023), without region inference.
14. **Layout.** The compiler reorders struct fields. With `#[soa]`, a `Vec<T>` of that type is stored as one array per field, and user code does not change.
15. **Cache layout (stage 3).** `#[cold]` splits rarely used fields/paths from hot ones, `#[repr(align(64))]` aligns to a cache line, and per-task padding prevents false sharing.
16. **Allocator.** The global allocator is swappable via `__ks_alloc`/`__ks_realloc`/`__ks_dealloc`; out of memory aborts.
17. **unsafe and FFI.** Raw pointer dereference/offset, manual allocation and freeing, and calling `extern "C"` functions are allowed only inside `unsafe` (`E0031`). External C functions are declared in `extern "C" { fn puts(s: *const u8) -> i32; }` blocks; `#[no_mangle]` / `#[export_name = "name"]` expose a KS-Lang function to C; `#[link(name = "lib")]` links a C library. Safe code has no memory errors under the rules above, without any `unsafe`.

## 7. Performance constructs

| Construct | Guarantee | Failure mode |
|---|---|---|
| `vector for` | The loop body is vectorized for the target's vector width. | Compile error naming the blocking statement (`E0036`) |
| `par for` | Iterations run on the thread pool; writes are proven disjoint (or disjoint by construction via `xs.chunks_mut(n)` / `xs.split_at_offsets_mut(&offsets)`). | Compile error (`E0034`: unprovable disjointness, shared mutation, aliasing chunked source) |
| `#[soa]` | Struct-of-arrays storage for `Vec<T>` | Compile error (`E0037`) if `T` cannot be split (e.g. `#[repr(C)]`) |
| `#[relaxed]` | Allows FP reassociation and contraction on a function or block (`#[relaxed] { ... }`) | None; it only widens what is allowed |
| `#[inline]` | The function is always inlined | Compile error if recursive |
| `#[repr(C)]` | C field order and C ABI layout | None |
| `#[cold]`, `#[repr(align(N))]` | Cold path/field hint; power-of-two struct alignment (`1..=4096`, respected by `Rc`/`Arc`/`Region`/`__ks_alloc`) | Compile error if `N` is not a power of two in `1..=4096` |
| `region` | Bulk free, no per-object drop | Compile error on escape or `Drop` type (`E0035`) |
| bounds checks | Removed where proven | Remaining checks listed by `--explain-opt` |

## 8. Errors, panics, and cleanup

- Recoverable errors use `Result<T, E>` and `?`. There are no exceptions.
- Panics abort (`panic!(...)`, `assert!(cond)`). There is no unwinding and there are no destructors on panic paths. `#[test]` functions take no parameters and return `()` and are executed by `ksc test`.
- Out-of-memory aborts.
- **`defer`:** `defer { ... }` or `defer stmt;` runs in reverse order when the enclosing block exits — on normal exit, `?`, `return`, `break`, and task cancellation (§9). It does not run on panic (`panic = abort`). `?` and `return` are not allowed inside `defer`.
- **`errdefer`:** `errdefer { ... }` runs only when the enclosing block exits with `Err` (Zig-style).

## 9. Async

I/O is passed in as a parameter, and tasks compile to fixed-size state machines. This avoids function coloring without heap allocation.

1. **No function coloring (suspend-marker rule).** There is no `async fn` or `async` keyword. Only functions that take `io: &Io` (directly or through a generic `Io` parameter) may suspend; the compiler uses that parameter as the suspend marker. The same code runs synchronously (`BlockingIo`) or on an event loop (`IocpIo`, and later `UringIo`/`EpollIo`/`KqueueIo`).
2. **Starting tasks.** Inside a `task_group g { ... }`, `g.start(f, args)` means "may run concurrently" and `g.start_concurrent(f, args)` means "must run concurrently". All tasks are awaited at block end.
3. **State machines.** Each task becomes a frame whose size is fixed at compile time. The frame is placed inside the `task_group`'s scope and never moves, so there is no heap allocation per task and no need for Rust's `Pin`.
4. **Borrowing.** Tasks cannot leave their scope, so they borrow outer variables directly (`&x`). Unlike Rust, there is no `'static` requirement and so no forced `Arc`. Exclusivity still holds: two tasks cannot mutate the same value at the same time.
5. **Cancellation.** A task is canceled only at an await point. When it is canceled, `defer` blocks and destructors always run, and I/O is allowed during cleanup.
6. **Recursion.** A recursive async call is a compile error, because its frame size cannot be fixed. Use an explicit `Box` if needed.
7. **Rejected approaches.** Go-style per-task stacks (hidden allocation), and effect handlers (stack-switching cost, still research). References: [Zig's new async plan (LWN)](https://lwn.net/Articles/1046084/), [Rust 2026 async roadmap](https://goals.rust-lang.org/2026/roadmap-just-add-async.html).

### 9.1 Io names

| Category | Names | Meaning |
|---|---|---|
| Interface | `Io` | Trait responsible for I/O and running tasks. Functions that do I/O take `io: &Io` (or generic `I: Io`). |
| Task group | `task_group g { }` | Waits for all tasks at block end |
| Starting | `g.start(f, args)`, `g.start_concurrent(f, args)` | May run concurrently / must run concurrently. Both return `Task<T>`. |
| Task | `Task<T>`: `t.wait()`, `t.cancel()`, `t.is_done()` | Wait for the result, request cancellation, check whether done (O(1)) |
| Group operations | `g.wait_next()`, `g.wait_all()`, `g.cancel_all()` | First task to finish, wait for all, cancel all |
| Cancellation | `io.check_canceled()`, error `IoError::Canceled`, `cancel_shield { }` | Check for cancellation, the cancellation error, protect cleanup code from cancellation |
| Time | `io.sleep(d)`, `io.now()`, `timeout(d) { }`, types `Duration`, `Instant`, error `IoError::TimedOut` | `now` is a system call, allowed as a noun exception because it is short |
| Files | `File`, `Dir`: `f.read(&mut buf)`, `f.read_at(&mut buf, pos)`, `f.write(bytes)`, `f.write_all(bytes)`, `f.write_at(bytes, pos)`, `f.stat()` | Size is `f.stat().size`, not `f.size()`, so a system call never hides behind a noun |
| Network | `TcpListener`, `TcpStream`, `UdpSocket`, `SocketAddr`: `l.accept()`, `s.connect(addr)`, `s.read(&mut buf)`, `s.write(bytes)` | The same verbs as files |
| Communication | `Channel<T>`: `c.send(v)`, `c.receive()`, `c.close()` / `select { }` | Passing values (moved) between tasks; whichever of several waits is ready first |
| Synchronization | `Mutex<T>`, `RwLock<T>`, `Semaphore`, `Event`, `Atomic*` | Waiting suspends the task, not the thread |
| Errors | `IoError` enum | `IoError::NotFound`, `IoError::PermissionDenied`, `IoError::WouldBlock`, `IoError::Canceled`, `IoError::TimedOut`, ... |

### 9.2 Backends

Each platform has its own `Io` implementation, and `default_io()` picks the fastest one on that platform. Programmers can pass any implementation directly, and implementing the `Io` trait makes a custom backend.

| Type | Platform | Mechanism | Stage |
|---|---|---|---|
| `BlockingIo` | all | Plain blocking calls. `start` runs inline, `start_concurrent` uses a thread pool. Benchmark baseline. | 1 |
| `IocpIo` | Windows | Completion notification, for files and sockets (first evented backend). Metadata operations go to a thread pool. | 4.4 |
| `UringIo` | Linux | `io_uring`. Batches system calls. | TBD |
| `EpollIo` | Linux | Fallback where `io_uring` is disabled | TBD |
| `KqueueIo` | macOS, BSD | `kqueue` | TBD |

## 10. Strings

Strings are always UTF-8 bytes. Length and slicing are in bytes, and character-level work happens through explicit iterators.

1. **Two types.** `String` is an owned UTF-8 value and moves by default. `&str` is a second-class borrowed view, obtained with `s.as_str()` or `&s[a..b]`. It can be a parameter, but cannot be stored or returned; struct fields use `String`. String literals `"..."` are static `&str`, with no allocation.
2. **Length.** `s.len()` is O(1) **bytes** (matching Rust). Character count is `s.chars().count()`, which is O(n).
3. **Character access.** `s.chars()` yields Unicode scalars (`char`) in order. There is no operation that indexes the n-th character. Grapheme clusters are handled by a Unicode package outside the standard library.
4. **Slicing.** `&s[a..b]` is a byte range and aborts (`panic = abort`) if a bound is out of range or not on a UTF-8 character boundary. The unchecked `s.slice_unchecked(a..b)` is allowed only inside `unsafe`.
5. **Validation.** `String::from_utf8(bytes)` / `str::from_utf8(&bytes)` use SIMD validation (`simdutf8`, Lemire's method). Unvalidated data stays `Bytes`.
6. **Parsing.** `s.parse::<T>()` returns `Result<T, ParseError>` (replaces `try_parse_*`).
7. **Formatting.** Compiler builtins `format!("x = {}", x)`, `println!("x = {}", x)`, `print!(...)`, and `write!(&mut buf, "x = {}", x)` check format strings and types (`Display` for `{}`, `Debug` for `{:?}`) at compile time and lower directly to buffer writes with zero runtime format parsing. `write!(&mut buf, ...)` writes into an existing `String` without allocating a temporary; `format!(...)` allocates one pre-sized `String`. There is no `f"..."` literal and no macro system.
8. **Small strings.** SSO is a benchmark-gated candidate (added only if it wins a benchmark).

## 11. Closures

Closures are non-escaping by default. They live on the stack, are inlined, and do no hidden allocation. Only a closure that must escape uses `Box`.

1. **Syntax.** Rust closure syntax: `|x| x * 2` for a single expression, `|x: i32| -> i32 { ... }` for annotated or multi-statement closures, and `move |x| { ... }` to move captured variables by value. Parameter types are inferred when omitted.
2. **Types.** Non-escaping closure parameters accept Rust spellings `F: Fn(i32) -> i32`, `impl Fn(i32) -> i32`, and `fn(i32) -> i32` (`FnMut` and `FnOnce` are accepted too). Each closure has its own unique anonymous environment type, and all non-escaping closure parameters monomorphize statically (zero indirect call overhead).
3. **Default capture.** Outer variables are captured by shared borrow (`&`) or exclusive mutable borrow (`&mut`) as inferred from the closure body, obeying KS exclusivity rules. Because references are second-class, a borrowing closure cannot be stored in a struct or returned.
4. **By-value capture.** `move |...| ...` moves all captured non-`Copy` variables into the closure environment (and copies `Copy` variables).
5. **Escaping.** A closure that is stored, returned, or passed to `thread_spawn` is boxed explicitly as `Box<dyn Fn(i32) -> i32>` (also `Box<dyn FnMut(...)>` / `Box<dyn FnOnce(...)>`). All of its captures must be `move`; borrowing captures in an escaping closure are a compile error (`E0024` / `E0026`).
6. **Parallelism and async.** Closures passed to `par for` or `g.start(|| ...)` are non-escaping. They finish within their scope, so they may borrow outer variables directly.

## 12. KS-Lang vs. Rust Syntax Differences

Everything not listed below matches Rust syntax directly:

- **No lifetimes (`'a`):** `&T`, `&mut T`, `&[T]`, `&mut [T]`, and `&str` are second-class (cannot be stored in structs/enums/containers or returned from user functions). Exclusivity is proven at compile time, preserving LLVM `noalias`.
- **No macro system:** `println!`, `print!`, `format!`, `write!`, `assert!`, `panic!`, and `compile_error!` use Rust's `!` call syntax as compiler builtins; user-defined macros (`macro_rules!`, proc macros) do not exist.
- **Enum qualification:** User enum variants are always qualified (`Shape::Circle(r)`); only prelude `Some`, `None`, `Ok`, `Err` may be written unqualified.
- **Compile-time execution:** Const generics use Rust `<const N: usize>`; compile-time blocks, bindings, and parameters keep KS's `comptime { ... }`, `comptime let`, and `comptime k: i64`.
- **KS-only constructs:** `vector for`, `par for` (with `reduce(op: init)`), `region r { ... }`, `task_group g { ... }`, `select { ... }`, `cancel_shield { ... }`, `timeout(d) { ... }`, `defer` / `errdefer`, `#[soa]`, `#[relaxed]` (on functions and blocks), and the `io: &Io` suspend-marker rule (no `async fn`).

## 13. Research references

| Work | Used for | Taken |
|---|---|---|
| [Hylo, mutable value semantics](https://hylo-lang.org/introduction/) | The whole memory model | Value semantics, second-class references, exclusivity |
| [Tree Borrows (PLDI 2025)](https://iris-project.org/pdfs/2025-pldi-treeborrows.pdf) | Stage 0 benchmarks | Criterion for choosing benchmark problems where Rust cannot apply `noalias` optimizations |
| [Parallelism in a Region Inference Context (PLDI 2023)](https://pldi23.sigplan.org/details/pldi-2023-pldi/37/Parallelism-in-a-Region-Inference-Context) | Regions and parallelism | Safety rules for combining regions with fork-join parallelism; region inference excluded |
| [DisLog (POPL 2024)](https://popl24.sigplan.org/details/POPL-2024-popl-research-papers/13/DisLog-A-Separation-Logic-for-Disentanglement), [TypeDis (2025)](https://arxiv.org/abs/2511.23358) | Regions and parallelism | Disentanglement: tasks cannot see each other's allocations, so each task has its own heap |
| [AoS-SoA compiler annotations (2025)](https://arxiv.org/abs/2512.05516) | Stage 3 layout | Switching layout with a single annotation; input to the `#[soa]` design |
| [MEA2 (OOPSLA 2024)](https://2024.splashcon.org/details/splash-2024-oopsla/102/) | Stage 3 candidate | Escape analysis that moves small heap allocations to the stack |
