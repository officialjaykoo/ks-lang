# Pado Specification

The language as it is, 2026-12-31. It is frozen since 2026-12-26; decisions and their reasons are in `docs/DECISIONS.md`. What is not built says *planned*. Names of std are in `docs/guide/std/`.

## 1. Principles

Pado is written mainly by AI. Strict, regular rules and facts that the compiler checks come before ease of reading for people. The syntax follows no existing language. It is held to four tests:

- **Cost is visible.** Allocation, copying and mutation show in the syntax or in the name. There is no hidden allocation.
- **No aliasing.** The compiler tracks what every view borrows from, and mutation is exclusive, so the compiler may treat every pointer as `noalias`.
- **Strict and regular.** Each thing is written in one way, keywords have one meaning each, and no notation has two readings. The grammar is LL(1): one token of lookahead decides every parse. What is most likely a mistake is an error that says what to write (§7.2).
- **Proven, or an error.** What the compiler promises, it does or reports: a loop that is not vectorized, an index that is not proven (§7.1), a wait that would block. There is no silent fallback.

## 2. Lexical structure

- Source files are UTF-8 with the extension `.pa`. One file is one module.
- **Comments:** `//` to end of line; `///` is a doc comment. There are no block comments, which keeps the lexer trivially LL(1).
- **No semicolons.** A newline ends a statement when the last token on the line can end an expression: an identifier, a literal, `)`, `]`, `}`, `?`, or one of `return`, `break`, `continue`. Newlines are ignored inside `( )` and `[ ]`, but not in a `{ }` inside of them: in a block they always count, and behind its `}` they are ignored again. A line starting with `.` continues the previous line (so method chains can be split across lines). A line cannot continue the previous expression by starting with a binary operator; put the operator at the end of the line instead (Go-style).
- An opening `{` must be on the same line as the construct it belongs to (`fn`, `if`, `for`, `match`, `type`, ...); on a later line it is an error (`E0002`), which `pado fix` corrects. A `{` that starts a block of its own, as after `=>`, `=` or at the start of a statement, opens nothing else and may be on any line.
- **Keywords** (minimal set): `fn let var type enum trait impl for in while loop break continue return if else match use pub move inout unsafe comptime par extern task_group cancel_shield defer errdefer ensures self Self true false`. No declaration can have one of these names (`E0002`). `ensures` has no use yet. Nor do `async await as const static where yield try mod dyn macro`, which are kept for later and cannot be declared either. `region`, `vector`, `select` and `timeout` are names like any other: `region` starts a block only in front of a name and a `{`, and `vector` a loop only in front of `for`. The block constructs `task_group` and `cancel_shield`, and the planned `select` and `timeout`, come from §9; `defer` and `errdefer` are specified in §8.
- **Reserved type names.** A program cannot declare a type, enum, trait, associated type, function, comptime constant or type parameter with the name of a built-in type (`i64`, `Str`, `Slice`, `Array`, `Simd`, `Ptr`, ...) or `Self` (`E0007`), nor with `f16`, `bf16`, `f128`, `i256` or `u256`, which are kept for later. `Some`, `None`, `Ok` and `Err` always mean the variants of std: no item, parameter or variable can have these names, only a variant of an enum. Std types that are not built in, such as `List`, can be shadowed.
- **Words with a meaning in one place** are ordinary names everywhere else: `requires` before the body of a function, `checked` before an index, an argument or a divisor (§7.1), `reduce`, `grain` and `width` in the head of a loop.
- **Names of the program come first.** In code of a program, a name means the program's own declaration if there is one, and only then the one of std. This holds for types, traits and functions, and for methods: first the program's own methods of the type, then the methods of the program's own traits, then std's (with several packages, see below). Code of std sees only std's names. So std can get new items, methods and default methods, and no program changes or breaks. `.clone()` and `.drop()` belong to the language and mean `Clone` and `Drop`; no other method with `self` can have these names (`E0007`). Two traits of the program with the same method on one type are still ambiguous.
- **In a generic body the bounds decide.** With `T: Q`, `t.go()` is the `go` of `Q`, also if the type in use has a method, a field or another trait with a `go` of its own. Two bounds with the same method are ambiguous (`E0006`).
- **One declaration for a name.** A file declares a name once, whatever it is: a type, a trait, a function, a constant or what a `use` line brings in (`E0007`). Nothing that is declared is passed over: a method that no call could reach is an error too, as is one that two `impl` blocks of a type have.
- **Packages.** A folder with `pado.toml` and its modules in `src` is a package (`docs/design/pado-packages.md`). The first name of a `use` line can be a dependency from the `pado.toml` of the package: `use json` is its `src/lib.pa`, and `use json.value.Json` is the item `Json` of its `src/value.pa`. A dependency with the name of a file or folder in `src` is an error, and only the package's own dependencies have a name in it. Modules in a folder `internal` can be used only by their own package (`E0021`).
- **A package cannot break another.** A call sees the methods of its own package first, then those of its direct dependencies, then std's; in each of the three, a type's own methods come before those of traits. It sees no methods of other packages, except the public ones that a type has from the package that declares it. A method that a package gives to a foreign type, as with `impl String`, exists only in that package. Two direct dependencies with a trait method of one name for a type are ambiguous only where it is called. An `impl Trait for Type` stands in the package of the trait or in that of the type (`E0018`). Two packages may declare one function of C with other pointer types, if C sees the same types; in one package they are equal (`E0038`). A name in `@export` is there once in a program (`E0007`).
- **Std is private like any module.** Only its `pub` items and methods can be named, and all fields of std types are private: user code cannot read, write or construct them (`E0021`). Private std names stay free for user code.
- **Modules of std** follow the rule of a program's own modules: `use std.time` gives `time.Duration`, and `use std.time.Duration` gives `Duration`; no `use` brings in all names of a module. The basics need no `use` (numbers, text, `List`, `Map`, `Set`, `Box`, `Option`, `Result`, iterators, `Io`, `BlockingIo`). The others are in `std.cell`, `std.collections`, `std.ffi`, `std.io`, `std.matmul`, `std.mem`, `std.net`, `std.random`, `std.rc`, `std.sync`, `std.task`, `std.thread` and `std.time`. The error of a missing `use` names the line, and `pado fix` adds it.
- **Fields are private to their module.** Another module can read, write, match or give a field only if it is marked `pub`, as in `type P { pub x: i64, y: i64 }` (`E0021`). So a type with a private field can only be created in its own module. The payload of a variant is as public as its enum.
- **Literals:** integers `42`, `0xFF`, `0b1010`, `1_000_000`, with an optional type suffix (`42u8`) — integer literals take their type from context (as in Rust, e.g. `0..5` used as an array index is `usize`, and in `12 + f(x)` it is the type of the call), defaulting to `i64` only when nothing constrains the literal; floats `1.0`, `2.5e-3`, with an optional `f32`/`f64` suffix (`0.0f32`, `0.1_f32`, `1.0e-4f64`) — unsuffixed float literals infer from context and default to `f64`; `char` literals `'a'` (one Unicode scalar, 4 bytes); `true`/`false`. A string literal `"..."` is a static `Str` and does not allocate. A format literal `f"x = {x}"` is a non-allocating `Format` value (§10).

## 3. Syntax

There are no semicolons. Blocks use braces, and nearly everything is an expression whose value is the block's last expression. Generics use square brackets, `List[T]`, so they never collide with the comparison operator `<`.

| Element | Syntax | Notes |
|---|---|---|
| Variables | `let x = 1` / `var y = 2` | `let` is immutable, `var` is mutable |
| Functions | `fn add(a: i32, b: i32) -> i32 { a + b }` | The last expression is the return value |
| Parameter conventions | `fn f(a: T, inout b: T, move c: T)` | read (default) / exclusive mutate / take ownership |
| Call-site marks | `f(x, &y, move z)` | A mutated argument shows `&`; a moved argument shows `move`. A `Copy` value is copied for a `move` parameter, so it needs none |
| Struct | `type Point { x: f32, y: f32 }` | The compiler reorders fields; `@c` fixes C order |
| Enum | `enum Shape { Circle(r: f32), Rect(w: f32, h: f32) }` | Tagged union carrying data; variants are always qualified (`Shape.Circle(r: 5)`, `Shape.Empty`) except prelude `Some`, `None`, `Ok`, `Err` |
| Match | `match s { Shape.Circle(r) => ..., Shape.Rect(w, h) => ... }` | A non-exhaustive match is a compile error; a match on an error enum of std (`IoError`, `Utf8Error`, `TryRecvError`, ...) also needs an arm for all others (`_`), as std may add kinds; `Ordering`, `Option` and `Result` stay as they are; user enum variants must be qualified. Patterns nest: `Some((1, Shape.Circle(r)))`. A struct pattern names its fields, `Point(x: 0, y)` (`y` alone binds the field to its own name), and lists all of them or ends with `..`. A pattern that owns the matched value cannot bind parts of a type that implements `Drop` |
| Trait | `trait Hash { fn hash(self) -> u64 }` / `impl Hash for Point { ... }` | No inheritance. A trait has associated types, no type parameters. An `impl` is for every type argument, `impl[T] Q for List[T]`; one for `List[i64]` only is an error (`E0016`). A method in an `impl` has the signature of the trait, with the types of the `impl` for `Self` and the associated types: the same parameter types, result, and own type parameters in the same order with the same bounds; only names may differ (`E0016`). The types in a trait are checked also if nothing uses it |
| Generics | `fn max[T: Ord](a: T, b: T) -> T` | Monomorphized, zero runtime cost. A function that needs itself with larger types each time, as `f[List[T]]` in `f[T]`, is an error (`E0064`) |
| Loops | `for i in 0..n`, `for (a, b) in pairs`, `while c { }`, `loop { }` | `0..n` is half-open |
| Performance loops | `vector for i in 0..n`, `par for i in 0..n` | Compile error if not vectorized / parallelized |
| Errors | `Result[T, E]`, postfix `?` | No exceptions; panic aborts |
| Absence | `Option[T]` | No null |
| Compile time | `comptime n: usize`, `comptime let N = 4`, `comptime { ... }` | Replaces most macros. Constants can use each other in any order, also those of other modules, but not in a circle (`E0029`) |
| Regions | `region r { let t = r.alloc(Tree.new()) }` | Freed in bulk at block end |
| Low level | `unsafe { ... }`, `unsafe impl`, `*T`, `extern "C" fn` | Raw pointers and FFI only inside `unsafe` |
| Attributes | `@derive(..)`, `@soa`, `@align(n)`, `@fast_math`, `@cold`, `@multiversion(..)`, `@c`, `@export("name")`, `@link("lib")`, `@test`, `@reference(..)`, `@reference_case(..)`; on a field or variant `@name("x")` | All directives start with `@`; one that is not known is an error (`E0002`) |
| Conditions | `fn f(xs: Slice[T], i: usize) requires i < xs.len()` | Proven at every call (§7.1) |
| Modules | file = module, `use std.io`, `pub` | Paths use `.` |

**Operators & precedence** (highest to lowest, matching Rust):

| Precedence | Operators | Notes |
|---|---|---|
| Unary | `-`, `!` | `!` is logical not on `bool` and bitwise not on integers (`Neg`, `Not`) |
| Multiplicative | `*`, `/`, `%` | Left-associative (`Mul`, `Div`, `Rem`) |
| Additive | `+`, `-` | Left-associative (`Add`, `Sub`) |
| Shift | `<<`, `>>` | Right operand may be any integer type; shift amount is masked by `bit_width - 1` (never LLVM poison); `>>` is arithmetic on signed integers and logical on unsigned (`Shl`, `Shr`) |
| Bitwise AND | `&` | Integers and `bool`; infix only, so call-site `&x` remains LL(1) (`BitAnd`) |
| Bitwise XOR | `^` | Integers and `bool` (`BitXor`) |
| Bitwise OR | `|` | Integers and `bool` (`BitOr`) |
| Comparison | `==`, `!=`, `<`, `<=`, `>`, `>=` | `Eq`, `Ord` |
| Logical AND | `&&` | Short-circuiting on `bool` |
| Logical OR | `||` | Short-circuiting on `bool` |
| Assignment | `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=` | Statement-level only (not expressions); on user types, `a op= b` desugars to `a = a op b` via the matching operator trait |

**Rules**

- Integer arithmetic wraps on overflow. With `--check-overflow`, which `pado test` has on (`--check-overflow=off` turns it off), `+ - *` and negation stop the program instead, outside `vector for` lanes and `Simd` operations; `wrapping_add`, `wrapping_sub`, `wrapping_mul` and `wrapping_neg` always wrap. A program must not rely on `+ - *` and negation to wrap: write `wrapping_*` where that is meant. An integer division needs a proof that the divisor is not zero, or `checked` (`E0048`, §7.1). Bitwise shifts mask the shift amount by `bit_width - 1` (matching Rust release semantics; zero extra instructions on 32/64-bit x86-64/ARM64 and never LLVM poison).
- There are no implicit conversions. Numeric conversions are explicit method calls following the naming rules: `x.to_T()` when lossless (int to float is allowed and rounds to nearest), `x.try_to_T()` returning `Option` when it can fail, `x.wrapping_to_T()` for bit truncation of integers, and `x.truncated_to_T()` for float to int (toward zero, saturating).
- Operator overloading exists only through the prelude operator traits (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `Shl`, `Shr`, `Not`, `Eq`, `Ord`, `Index`).
- **Construction:** struct values are built with call syntax and named fields, `Point(x: 1.0, y: 2.0)`, the same shape as qualified enum variants such as `Shape.Circle(r: 1.0)`, whose values have all a name or none. Only fields have names in a call: the arguments of functions and methods have none (`E0009`), so a parameter can be renamed. Enum variants are always qualified (`Shape.Circle(r: 5)`, `Shape.Empty`) in both expressions and patterns; only the prelude variants `Some`, `None`, `Ok`, `Err` may be written unqualified. This avoids the `if x == S { ... }` ambiguity of brace literals and keeps the grammar LL(1).
- **Bracket after an expression:** `name[...]` parses as a postfix bracket. Name resolution decides whether it is a type-argument list (`max[i32](a, b)`) or an index (`xs[i]`). Inside the brackets, types and expressions share one grammar (`TypeOrExpr`).
- **Method receivers** follow the parameter conventions: `fn len(self) -> usize` reads, `fn push(inout self, move x: T)` mutates, and `fn into_bytes(move self)` consumes `self`. A mutating method call is written `list.push(x)` with no `&` marker: the verb name already shows the mutation (§5), and `list` must be a `var` or an `inout` parameter.

**Grammar sketch** (EBNF; `NL` is a statement-ending newline):

```
file        = { item NL } ;
item        = [ "pub" ] ( fn_def | type_def | enum_def | trait_def ) | impl_def | use_decl | comptime_def | attr item ;
attr        = "@" ident [ "(" args ")" ] ;
use_decl    = "use" path ;
comptime_def = "comptime" ( "let" ident [ ":" type ] "=" expr | block ) ;
fn_def      = [ "unsafe" ] "fn" ident [ generics ] "(" [ params ] ")" [ "->" [ "let" | "inout" ] type ]
              [ "requires" expr ] block ;
generics    = "[" generic { "," generic } "]" ;
generic     = [ "comptime" ] ident [ ":" bounds ] | ident "." ident ( ":" bounds | "=" type ) ;
params      = param { "," param } ;
param       = [ "inout" | "move" | "comptime" ] ident ":" type ;
type_def    = "type" ident [ generics ] "{" [ type_field { "," type_field } ] "}" ;
type_field  = [ "@" "name" "(" string ")" ] [ "pub" ] field ;
enum_def    = "enum" ident [ generics ] "{" variant { "," variant } "}" ;
variant     = ident [ "(" field { "," field } ")" ] ;
trait_def   = "trait" ident "{" { fn_sig NL } "}" ;
impl_def    = [ "unsafe" ] "impl" [ generics ] path [ "for" type ] "{" { fn_def NL } "}" ;
block       = "{" { stmt NL } [ expr ] "}" ;
stmt        = ( "let" | "var" ) pattern [ ":" type ] "=" expr
            | "for" pattern "in" expr block
            | "vector" "for" [ "(" "width" ":" int ")" ] ident "in" expr ".." expr block
            | "par" "for" [ "(" "grain" ":" expr ")" ] pattern "in" expr [ "reduce" "(" op ":" expr ")" ] block
            | "while" expr block | "region" ident block | "task_group" ident block
            | "defer" ( block | stmt ) | "errdefer" block | expr ;
expr        = "if" expr block [ "else" ( block | expr ) ]
            | "match" expr "{" { mpattern "=>" expr "," } "}" | "loop" block | "unsafe" block | "comptime" block
            | "cancel_shield" block
            | closure | "return" [ expr ] | "break" [ expr ] | "continue" | binary ;
mpattern    = "_" | ident | [ "-" ] int | char | "true" | "false" | "(" mpattern { "," mpattern } ")"
            | path [ "(" [ fpattern { "," fpattern } ] [ ".." ] ")" ] ;
fpattern    = [ ident ":" ] mpattern ;
closure     = "fn" [ "[" capture { "," capture } "]" ] "(" [ cparam { "," cparam } ] ")"
              ( "=>" expr | block ) ;
capture     = ( "&" | "move" ) ident ;
cparam      = [ "inout" ] ident [ ":" type ] ;
postfix     = primary { "." ident | "(" [ args ] ")" | "[" [ "checked" ] type_or_expr { "," type_or_expr } "]" | "?" } ;
arg         = [ "&" | "move" | "checked" ] expr | ident ":" expr ;
```

### Example

```
@derive(Copy)
type Vec3 { x: f64, y: f64, z: f64 }

impl Vec3 {
    fn dot(self, other: Vec3) -> f64 { self.x * other.x + self.y * other.y + self.z * other.z }
}

impl Add for Vec3 {
    fn add(self, rhs: Vec3) -> Vec3 { Vec3(x: self.x + rhs.x, y: self.y + rhs.y, z: self.z + rhs.z) }
}

impl Mul for Vec3 {
    fn mul(self, rhs: Vec3) -> Vec3 { Vec3(x: self.x * rhs.x, y: self.y * rhs.y, z: self.z * rhs.z) }
}

type Body { pos: Vec3, vel: Vec3, mass: f64 }

fn drift(inout bodies: List[Body], dt: f64) {
    let step = Vec3(x: dt, y: dt, z: dt)
    for i in 0..bodies.len() {
        bodies[i].pos += bodies[i].vel * step
    }
}

fn kinetic_energy(bodies: List[Body]) -> f64 {
    var e = 0.0
    for b in bodies {
        e += 0.5 * b.mass * b.vel.dot(b.vel)
    }
    e
}

// The caller proves the condition. Nothing is checked when the program runs.
fn mass_of(bodies: List[Body], i: usize) -> f64 requires i < bodies.len() {
    bodies[i].mass
}

fn main() {
    let io = BlockingIo.new()
    var bodies = List[Body].new()
    bodies.push(Body(pos: Vec3(x: 0.0, y: 0.0, z: 0.0), vel: Vec3(x: 1.0, y: 2.0, z: 2.0), mass: 2.0))
    for _ in 0..1000 { drift(&bodies, 0.01) }
    io.println(f"{kinetic_energy(bodies)} {mass_of(bodies, checked 0)}")
}
```

## 4. Types

- **Primitive types** (lowercase — the only exception to PascalCase, and all `Copy`):
  - Integers: `i8 i16 i32 i64 i128`, `u8 u16 u32 u64 u128`, `isize usize` (indexes and lengths are `usize`). Integer literals take their type from context (as in Rust: `0..5` used as an array index is `usize`), defaulting to `i64` only when nothing constrains the literal.
  - Floats: `f32 f64` (optional `_?(f32|f64)` literal suffixes; unsuffixed literals infer from context and default to `f64`; fast math is enabled only via `@fast_math`; `sort` / `sort_unstable` use IEEE `totalOrder` matching Rust's `f64::total_cmp`: `-0.0` before `+0.0`, `NaN` ordered by sign and payload).
  - Other primitives: `bool`, `char` (one Unicode scalar, 4 bytes), and the unit type `()`.
  - `Never` is only the return type of a function that never returns: the compiler rejects one whose end can be reached, and one with a `return`. A call to it fits where any type is expected, and so does `assert(false)`: `match o { Some(x) => x, None => assert(false) }`. No value, field, parameter or type argument has type `Never`, and such a function is no function value.
- **Compound value types:** `Array[T, N]` (fixed array with `comptime N`, using generic notation to avoid semicolons; `Copy` if `T` is `Copy`; literal syntax `[a, b, c]`, fill syntax `Array.filled(x)` with `N` taken from the type, no `[x; n]` syntax) and tuples `(A, B)` (`Copy` if all elements are `Copy`).
- **`Encode` and `Decode`** (`std.data`) take a value to any format and back. A format is a type of a package that implements `Sink` or `Source`; `@derive(Encode, Decode)` makes typed code for each format that is used, if each part of the type has the trait too (`E0028`).
  - A field or an `enum` variant is written with its name, or with that of `@name("userName")` in front of it, which needs one of the two derives. It is not empty, has no `"`, `\` or control character, and is not the name of another field or variant (`E0028`).
  - `Decode` takes the fields in any order. One that is missing is an error unless its type is `Option`, then it is `None`. One with another name is passed over, and one that is there twice is an error.
  - A variant is its name and its values: none, one as it is, or several as a list. Values that have names are one value with fields.
- **`Copy`, `Clone`, and `Drop`:** a use of a `Copy` value copies its bits. Primitives are `Copy`, as are arrays, tuples and std types whose parts are. A `type` or `enum` is `Copy` only with `@derive(Copy)`, so that a new field cannot break the code that uses it. The derive includes `Clone`. All fields have to be `Copy` (`E0063`); a generic type is `Copy` if its type arguments are. Everything else moves. The derive changes what a program may write, not how fast a value is passed or read. `@derive` also makes `Eq`, `Ord`, `Hash`, `Show`, `Debug` and `Clone`. Explicit deep copy uses `.clone()` from the `Clone` trait. For `Rc`, `Arc`, their weak pointers, `Sender` and `Receiver`, `.clone()` gives one more owner or end. A `Drop` type cannot be `Copy`. The text that a derived `Debug` writes is for people and can change in a later version. Arrays, and tuples of up to 12 parts, have `Eq`, `Ord`, `Hash`, `Show`, `Debug` and `Clone` if all their parts do; the first part that differs decides the order.
- **Standard containers:** `Deque[T]` (ring buffer, Rust's `VecDeque`), `Table[I: Id, T]` (a list whose index is an id: `t[id]`, `t[id] = x`, `&t[id]` and `t[a..b]` are those of the list at the number in the id, with the same proofs; another type of index is an error, `E0006`. A `type` with one field, a `u8`, `u16`, `u32`, `u64` or `usize`, is an `Id` with `@derive(Id)`, and there is no `impl Id`. The largest number of the field is never given out), `List[T]` (including `extend_from_slice(Slice[T])` for `Clone` `T`, which reserves once and bulk-copies via `memcpy` for plain-data `Copy` `T`, and `sort`/`sort_unstable`/`sort_by`/`sort_by_key`, where `sort_by_key` sorts small `Copy` types `<= 16` B directly and caches the key once per element for wider/non-`Copy` types and `@soa List[T]`), `Map[K, V]`, `Box[T]`, `Rc[T]`, `Arc[T]`, `Pool[T]`, `Option[T]`, `Result[T, E]`.
- **Second-class views:** `Slice[T]` (read) and `SliceMut[T]` (mutate), obtained via `list.as_slice()`, `list.as_slice_mut()`, or Rust-style sub-slicing (`list[a..b]`, `slice[a..b]`, `slice_mut[a..b]`, `xs[..b]`, `xs[a..]`, `xs[..]`, where `a <= b <= len` needs a proof or `checked`, §7.1). `for x in slice` iterates directly over `Slice[T]` / `SliceMut[T]` as a plain pointer loop with no per-element bounds checks (`Copy` elements by value, non-`Copy` elements by read-only borrow). `slice_mut.split_at_mut(mid)` returns the two halves as a tuple of views that can be written at the same time. Views can be passed as parameters and kept in locals and tuples. A function may return a `Slice[T]` or `Str` that borrows from a `let` or `inout` parameter, and a `Str` may be stored in structs and containers; struct fields cannot hold a `Slice[T]` or `SliceMut[T]`. See §6 for what a view may borrow from and how long it stays usable.
- **SIMD vector types:** portable `Simd[T, N]` and `Mask[T, N]` value types (see §14).
- **Strings:** `String` (owned), `Str` (second-class view), `Bytes` (unvalidated data; `b[i]` is a byte that can be read and assigned), `Format` (non-allocating format value); see §10.
- **Function types:** `fn(i32) -> i32`; escaping closures are `Box[fn(i32) -> i32]`; see §11.
- **Concurrency & Async:** OS-thread sync (`JoinHandle[T]`, `ThreadScope`, `TaskGroup`, `Mutex[T]`, `RwLock[T]`, `Condvar`, `Atomic*`, `Ordering`, and MPMC `Sender[T]` / `Receiver[T]` via `channel[T](cap)`); `Io` (trait), `BlockingIo`, `EventedIo`, `IoError`, `Task[T]`, `Duration`, `Instant`; see §9 and §15.

## 5. Naming rules

Names show cost. The names in the examples of this section show the patterns; not all of them are in std. The casing is the form models have seen most: types in PascalCase (with primitive types in §4 as the only lowercase exception), everything else in snake_case.

| Item | Case | Example |
|---|---|---|
| Types, traits, enum variants | PascalCase | `HashMap`, `Ord`, `Some` |
| Functions, variables, fields, modules | snake_case | `read_file`, `max_len` |
| Constants, `comptime` parameters in `[..]` | SCREAMING_SNAKE | `MAX_THREADS`, `[comptime N: usize]` |
| Type parameters | PascalCase; std has one capital letter | `T`, `Key` |

Another casing is an error (`E0065`). The details:

- A value parameter `comptime n: i64` is a parameter like any other, in snake_case.
- In PascalCase several capital letters in a row are right (`HTTPServer`), and a `_` may only stand between two digits (`X86_64`). A `_` may stand in front of each name and at its end.
- A module has the name of its file. The first file, which `pado` gets, may have any name, unless a `use` line names it: for `my-app.pa`, `pado check` only has a hint with a name that a module can have.
- Not checked, as the program does not choose them: `extern "C"` functions with their parameters, `@export` functions, `@c` types with their fields, and methods in an `impl` of a trait, where the trait has the error.

The words at the front or back of a function name fix its cost and behaviour:

| Pattern | Meaning | Example |
|---|---|---|
| noun | O(1), no allocation | `len()`, `capacity()` |
| verb | mutates `self` in place (`inout`) | `sort()`, `push(x)`, `clear()` |
| past participle | returns a new value (may allocate) | `sorted()`, `reversed()` |
| `as_` | zero-copy view (§6) | `as_bytes()` |
| `to_` | converts by copying | `to_string()` |
| `into_` | consumes `self` (`move`) and converts | `into_bytes()` |
| `from_` | constructs from another value | `from_bytes(b)` |
| `new`, `with_` | constructors | `new()`, `with_capacity(n)` |
| `is_` | returns `bool` | `is_empty()` |
| `try_` | may fail; returns `Option` or `Result` | `try_parse(s)`, `try_from_utf8(b)` |
| `_unchecked` | skips checks; only inside `unsafe` | `get_unchecked(i)` |
| `par_` | runs on multiple cores | `par_sort()` |
| `_in` | allocates in the given region | `new_in(r)` |

Prohibitions:

- A function that allocates or is O(n) may not have a noun name. `io.args()`, which makes a new `List[String]`, is an exception.
- Only these abbreviations are allowed. Every other word is spelled out.
  - General: `len`, `min`, `max`, `str`, `buf`, `ptr`, `idx`, `io`, `fmt`, `addr`, `alloc`, `args`, `char`, `cstr`, `dealloc`, `deque`, `dir`, `elem`, `env`, `err`, `id`, `iter`, `mut`, `ord`, `recv`, `ref`, `rev`, `stat`, `val`, `ws` (white space).
  - Numbers: `abs`, `add`, `approx`, `ceil`, `cos`, `div`, `exp`, `log`, `matmul`, `mul`, `neg`, `pow`, `recip`, `rem`, `shl`, `shr`, `sin`, `sqrt`, `sub`; `eq`, `le`, `lt`, `ne`, `cmp`; `secs`, `millis`, `micros`, `nanos`.
  - Names from elsewhere: `Arc`, `Rc`, `Condvar`, `Mutex`, `RwLock`, `ascii`, `hexdigit`, `simd`, `soa`, `tcp`, `udp`, `utc`, `utf8`.
- One feature has one name. There are no alias functions.
- SIMD versions get no separate names; the compiler chooses them.

### Evaluation order

Evaluation is strictly left to right, and a value is read when its operand is evaluated, not when the operation runs. In `c.v + c.bump()` the first operand is the value before the call. The order is the same at compile time.

- **Operands, arguments, literals.** Operands, call arguments (the receiver first), tuple and array elements, slice bounds, range bounds and f-string placeholders run in the order they are written. So do the fields of a struct or enum literal, also when that is not their declaration order.
- **Early exits.** If an operand leaves the expression (`?`, `return`, `break`, `continue`), the operands before it that were already moved are dropped, last one first.
- **Places.** The indices of a place run left to right, then the place is located. For an `inout` element, its address is computed and its bounds are checked before the next argument runs. A `let` argument passed by pointer is not copied: changing it in a later argument is a compile error (`E0041`).
- **Assignment.** `a = b` and `a += b` on built-in types evaluate `b` first, then the place `a`. `a += b` on a type with an operator trait is the call `a.add(b)`: `a` is evaluated first, and once.
- **Blocks.** The value of a block is read before its locals are dropped and its `defer`s run.
- **`&&`, `||`** evaluate the right side only if the left side does not decide the result.

## 6. Memory model

The default is value semantics. There is no GC and no default reference counting. Memory is freed at the moment a scope ends, in a defined order.

1. **Values.** Every variable holds a value. Assignment moves, and using a variable after it has been moved is a compile error. A moved `var` binding may be re-initialized by direct assignment (`x = ...`), after which it is live again. Only `Copy` values are copied instead: numbers, and types with `@derive(Copy)`.
2. **Deep copies are explicit.** A value that owns heap memory is copied only with `x.clone()` (from the `Clone` trait). There is no implicit deep copy.
   - **Parts of a value.** `xs[i]`, `q[i]` and a field of a borrowed value are places. Methods, operators, `let` arguments, `match` and f-strings use them without a copy. Where an owned value is needed (`let s = xs[i]`, a `return`, a `move` argument, a field of a new value), a part that is not `Copy` is a compile error (`E0011`): write `xs[i].clone()`, or take the element out with `swap_remove`, `remove` or `pop`. A field of an owned local still moves out.
   - **Elements of an iterator.** The iterators that borrow a container (`iter()`, `keys()`, `values()`, `union()` and the like) yield a `Copy` element as a value and lend any other element. The name bound to a lent element means the element itself. It can be used like a `let` parameter, and keeps the container borrowed. `collect()` needs elements it can own: `xs.iter().map(fn(x) => x.clone()).collect()`, or `into_iter()`.
3. **Three parameter conventions.** `let` (the default, read-only), `inout` (exclusive mutation) and `move` (takes ownership). The compiler chooses whether a value is passed in registers or by pointer.
4. **References are second-class.** A view (`Slice[T]`, `SliceMut[T]`, `Str`, an iterator, a guard, or a value that holds one) borrows from the value it was made from. There are no lifetime annotations: the compiler tracks what each view borrows from.
   - **Ends.** After the source changes, moves or is dropped, using the view is a compile error (`E0041`). Changing the source is always allowed if the view is not used again. Running the `drop` of a value that holds a view is a use of it.
   - **Paths.** Different fields are different sources, so changing `v.n` does not end a view of `v.items`. The elements of a container are not told apart.
   - **Loops and matches.** `for x in v.items` reads the elements of `v.items` until the loop ends, and `match e` reads what its patterns bound for as long as they are used. Other fields and variables may change. A loop over an `@soa` list reads all its elements, so none of them may be written in the loop except through `iter_mut`.
   - **Values without a name.** `f(a)[0]`, `a[0..4][1]` and `f().n` read from the result of a call or slice. They can be written only through a mutable view (`xs.as_slice_mut()[1] = 4`; `E0006` otherwise). A part of a value that needs `drop` cannot be taken this way (`E0006`): put the value in a variable first. `f()[i]` on a type with the `Index` trait calls `index`.
   - **Elements of a temporary.** `f()[i]` never copies an element that is not `Copy`. From a new `List` the element moves out, because nobody else can use the list, and the rest is dropped. A new `@soa` list or `Deque` and an element of a view (`xs[0..2][1]`) are compile errors (`E0011`).
   - **Generic bodies.** The body of a generic function, method or default trait method may use only what the bounds of its type parameters promise, whatever types it is used with, also if it is never used. The error is the one a type without the method, operator or trait gets. Some needs have no bound; they are checked for the types in use: moving instead of copying, the associated types of a bound (`I.Item`), the element types of `Simd`, and what the bodies of std functions need.
   - **Storing.** Views can be kept in locals and tuples, and `Str` also in structs, enums and containers. The value that holds a view counts as that view. Struct fields and enum payloads cannot be a `Slice[T]` or `SliceMut[T]`.
   - **Returning.** A function may return `Str`, `Slice[T]`, a tuple of them, or a value that holds a `Str`, if everything it borrows from is a `let` or `inout` parameter (`E0024` otherwise). The same holds for a view stored through an `inout` or `SliceMut[T]` parameter. For the caller, the result borrows from every argument whose type can supply such a view. Functions cannot return `SliceMut[T]`, iterators, guards or closures.
   - **Returning a place.** `-> let T` and `-> inout T` return a place instead of a value: read-only, or one the caller may change.
     - The body ends in a variable, field, element or other place result inside a parameter: `let` or `inout` for `-> let T`, `inout` or `SliceMut[T]` for `-> inout T`. Locals, `move` parameters and values passed in registers are rejected (`E0024`), and so is a whole element of an `@soa` list (`E0037`).
     - The call is used like a variable: read it, assign to it, call methods on it, take a field or element of it, pass it with `&`. The function runs once each time the call is evaluated, also for `f() += x`.
     - The result borrows from the arguments like a view, shared or exclusive. `-> inout T` borrows only from the arguments the function may change.
     - It lasts for the expression it appears in and cannot be stored. `let x = g.value()` copies a `Copy` value; anything else needs `.clone()` (`E0011`). Views made from it follow the rules above.
     - In std, `MutexGuard[T]`, `RwLockWriteGuard[T]`, `Box[T]` and `RegionBox[T]` have `value()` and `value_mut()`; `RwLockReadGuard[T]` has only `value()`.
     - Closures, trait methods, `extern` and `@export` functions cannot return a place, and a function that does cannot be used as a function value, at compile time or inside `vector for`.
5. **Exclusivity.** What one argument of a call can change (an `inout` argument, a `SliceMut[T]`, or a `&` capture of a closure) may not be reached through any other argument of that call (`E0010`, `E0040`). `SliceMut[T]` and other mutable views are exclusive: reading or viewing the source ends the view, and `let b = m` lends `m` to `b` until `b` is last used. While a closure passed to `with_mut`, `with_ref` or a similar method runs, it may not reach the container another way. The compiler proves all of this at compile time; if it cannot, that is a compile error. Two elements of the same array are handled by methods such as `swap(i, j)`, and two parts of it by `split_at_mut(mid)`.
6. **Heap containers and destructors.** `Box[T]`, `List[T]` and `Map[K, V]` each have a single owner and are freed at the end of their scope, in reverse order of declaration. Custom destructors implement the `Drop` trait:
   ```
   impl Drop for File {
       fn drop(inout self) { ... }
   }
   ```
   `drop` is called automatically at scope exit in reverse declaration order and is never called directly. A `Drop` type cannot be `Copy`.
7. **Sharing is explicit.** Use `Rc[T]` (one thread) or `Arc[T]` (many threads) only when several places must hold the same value. Mutating through one writes in place if it is the only holder and copies otherwise (copy-on-write).
8. **Regions.** A `region r { ... }` block binds a lexical bump-allocation arena (`var r: Region`, backed by 64 KB doubling chunks). `r.alloc(val)` returns a second-class `RegionBox[T]` and `r.alloc_slice(len, fill)` returns a `SliceMut[T]` (convertible to read-only `Slice[T]` via `.as_slice()`). All chunks are freed in bulk when the block exits, with no per-object `free` and no per-object `Drop`; a region in a loop keeps its memory from round to round. Allocating a type with non-trivial `Drop` in a region, or letting any `RegionBox[T]`, `Slice[T]`/`SliceMut[T]`, or raw pointer from `r` escape `r` (via block return, `return`, outer `var` assignment, or an outer `thread_scope`/`task_group`), is a compile error (`E0035`). `Region` and `RegionBox[T]` are non-`Sendable` and non-`Sync` (`E0033`); read-only `Slice[T]` views from `r` may be read inside nested `par for` / `thread_scope` / `task_group` blocks.
9. **Graphs and cycles.** Use indices instead of pointers. The standard library provides `Pool[T]`, a typed generational slab allocator (SoA metadata + data slabs, starting at 64 slots and doubling) with $O(1)$ `insert`/`remove`/`get`/`set`/`with_ref`/`with_mut`, $O(1)$ intrusive free-list slot reuse, exact-once `Drop` on removal and pool drop, and 32-bit generation counters on `Clone` `Handle[T]` (`idx: u32, gen: u32`) so stale handles are safely detected (`is_alive` returns `false`, lookups return `None`). `alloc_count()` and `dealloc_count()` say how often memory was asked for and given back, in `pado test` and with `--count-allocs`.
10. **No hidden allocation.** Language features never allocate on their own. Closures live on the stack by default and are inlined; an escaping closure is written explicitly as `Box[fn]`. One exception: the scheduler takes a block of memory for each task and each group (§9), unless one that is done has left a free one of that size. It keeps these blocks until the program ends, and `alloc_count` does not count them.
11. **Threads and shared ownership.** Values cross to another thread only by `move`. A `Mutex` or `RwLock` blocks the thread, and its guard may not be alive during a call that gets an `Io` (`E0043`). A `par for` reads shared values, and the compiler splits any array it writes into disjoint pieces. Shared mutation uses `Atomic*`, `Mutex[T]`, `RwLock[T]`, `Condvar`, and MPMC channels (`channel[T](cap)` returning `(Sender[T], Receiver[T])`, both `Sendable + Sync` iff `T: Sendable`). `Rc[T]`/`RcWeak[T]` provide single-threaded reference counting (non-`Sendable`, non-`Sync`); `Arc[T]`/`ArcWeak[T]` provide atomic thread-safe reference counting (`Sendable + Sync` iff `T` is `Sendable + Sync`). Both support `with_ref` (shared, no `noalias`/`readonly`), `get_mut` (unique only), and copy-on-write `make_mut`. Strong cycles leak.
    - **Marker traits.** `Sendable` (may move to another thread) and `Sync` (may be shared by several threads) are traits without methods, usable as bounds. A type has them if all its fields do. `*T`, views, closures and references into a region have neither. Neither has an integer that a function computed from `p.addr()` with `+`, `-`, `&`, `|`, `^` or shifts, or a value it built from one; the difference of two addresses, `%` and comparisons are plain numbers. This is followed inside one function only. `unsafe impl[T: Sendable] Sendable for X[T] {}` replaces that answer for `X`; it must name all of the type's parameters in order, and its bounds are checked at each use. A plain `impl` of a marker trait is `E0031`; `unsafe impl` of any other trait is `E0016`.
    - **Interior mutability.** `UnsafeCell[T]` is the only type whose contents may change behind a shared reference. `c.get()` returns a `*T`; reading or writing through it is `unsafe`. It is move-only and never `Sync`. A type with an `UnsafeCell` inside, not behind a pointer, gets no `noalias` or `readonly`.
12. **Structured concurrency.** A task lives only inside the scope that created it. A `task_group { ... }` block waits for all of its tasks when it ends, and no task outlives its scope: there are no detached background tasks. Because of this, a task may safely borrow outer variables, and tasks need no reference counting. The memory of a task is a block of the scheduler, which is used again (§9). Async code follows the same rule.
13. **Regions and parallelism.** `par for` and `task_group` only read the outer region, and each task has its own region. The scope rule above guarantees the outer region is not freed before the tasks finish. These rules follow Elsman and Henriksen's work on regions with fork-join parallelism (PLDI 2023), but region inference is not adopted.
14. **Layout.** The compiler reorders struct fields. With `@soa`, a `List` of that type is stored as one array per field, and the code does not change.
15. **Cache layout.** `@align(N)` (power of two in `1..=4096`, e.g. `@align(64)` on `Mutex[T]` and `Condvar`) aligns structs to cache lines to prevent false sharing, and `@cold` marks cold functions `cold noinline` (see §14.1).
16. **Allocator.** All memory comes from `malloc` of the system, through one file of std (`core/alloc.pa`); mimalloc remains a benchmark-gated candidate. Element buffers of 4096 bytes and more start at a cache line. Out of memory aborts.
17. **unsafe and FFI.** Raw pointers, manual allocation and freeing, and FFI are allowed only inside `unsafe`. External C functions are declared with `extern "C" fn puts(s: *u8) -> i32` and are callable only inside `unsafe`; `@export("name")` exposes a Pado function to C. Safe code has no memory errors under the rules above, without any `unsafe`.

## 7. Performance constructs

| Construct | Guarantee | Failure mode |
|---|---|---|
| `vector for` | The loop body is vectorized for the target's vector width. | Compile error naming the blocking statement |
| `par for` | Iterations run on the thread pool; writes are proven disjoint (or disjoint by construction via `xs.chunks_mut(n)` / `xs.split_at_offsets_mut(offsets)`). | Compile error (unprovable disjointness, shared mutation, aliasing chunked source) |
| `@soa` | Struct-of-arrays storage for `List[T]` | Compile error if `T` cannot be split (e.g. `@c`) |
| `@fast_math` | Allows FP reassociation and contraction in its scope | none; it only widens what is allowed |
| `@inline` | Planned: the function is always inlined | Not implemented: rejected as an unknown attribute (`E0002`) |
| `@c` | C field order and C ABI layout | none |
| `@cold`, `cold_path()`, `@align(N)` | Marks cold functions/paths (`cold noinline` / branch weights); power-of-two struct alignment (`1..=4096`, respected by `Rc`, `Arc`, `Region` and all containers) | Compile error if `N` is not a power of two in `1..=4096` |
| `@multiversion(avx2, avx512)` | Emits baseline + per-ISA clones with CPUID+XGETBV runtime dispatch (x86-64) | Compile error on unknown/empty/duplicate targets, generic/`comptime`-param fn, or `@export` |
| `region` | Bulk free, no per-object drop | Compile error on escape or `Drop` type (`E0035`) |
| indices, ranges, divisors | No check at run time | Compile error if not proven and not marked `checked` (§7.1); `pado check --unproven` lists them |
| `pado build --pgo=train`, `--pgo=use` | Optimizes with a profile of the program; only on request | An old profile gives a warning and never changes results |

### 7.1 Proofs

1. **What needs a proof.** An index (`i < xs.len()`), a range (`a <= b <= len`), the lanes of a `Simd` load or store (all `E0046`), the divisor of an integer division (not zero, `E0048`), and the `requires` of a function that is called (`E0046`). Without a proof the program does not compile. `get(i)` needs none and returns an `Option`.
2. **`checked`** in front of the index, bound, argument or divisor keeps the check when the program runs, and the program stops if it fails: `xs[checked i]`, `a / checked b`, `f(xs, checked i)`. Anywhere else the word is an error (`E0047`).
3. **`requires`** after the signature asks the callers for a condition: comparisons joined by `&&`, of `usize` parameters, their `usize` fields, `len()`, `byte_len()` of a `Str` or `String`, and numbers, with `+`, `-` and `*` by a number. They are compared as numbers without overflow. For a divisor, `requires n != 0` works for every integer type of up to 64 bits. The body starts with the condition as a fact, and nothing is checked when it runs. All callers have to be known, so `main`, tests, exported functions, functions used as values and methods of std's traits other than `Index` have none (`E0047`).
4. **What counts as a fact:** conditions of `if` and loops, ranges, `assert`, `requires`, and arithmetic that cannot wrap, followed through each function by itself. What is always proven is written down in `compiler/prove/prover.pa`, locked by `tests/proven_set.rs`, and is only added to. Whether anything beyond that set is proven can depend on the code around it.
5. The prover is part of the compiler and has a fixed work limit. Each proof is checked again by another part of the compiler, in every build.

### 7.2 Mistakes that are errors

What compiles in other languages and is most often a mistake: a value that nobody uses, above all a `Result` (`E0049`; `let _ =` discards on purpose and drops at once; below is where that is not needed), two things on one line (`E0050`), code or a `match` arm that never runs (`E0051`), a variable that nobody reads and that hides another one or is assigned later (`E0052`), a number that does not fit its type (`E0053`), a value assigned to or compared with itself (`E0054`), a constant shift by the width or more (`E0055`), a lock guard that is dropped at once (`E0056`), and `{name}` in a plain string that is printed (`E0057`).

The value of a call may be ignored without `let _ =` if the call can change something that its caller still sees: it has an argument for an `inout` parameter, `inout self` too, or it is `swap`, `fetch_add` or `fetch_sub` of an atomic. So `m.insert(k, v)`, `xs.pop()` and `n.fetch_add(1, order)` can stand alone, also as the last line of a function, block or `match` arm that gives `()`. The head of the function decides, not its body. A `Result` in the type, a view, a place and a lock guard are never ignored, nor is what a `Pool` returns for a `Handle` (`set`, `remove`, `with_mut`): only that says whether the value was still there.

## 8. Errors, panics, and cleanup

- Recoverable errors use `Result[T, E]` and `?`. There are no exceptions.
- Panics abort. There is no unwinding and there are no destructors on panic paths. A program that stops says where and why on stderr (`file:line:col: stopped: reason`). `assert(cond: bool)` aborts on `false`. `@test` functions take no parameters and return `()` and are executed by `pado test`.
- Out-of-memory aborts.
- **`defer`:** `defer { ... }` or `defer stmt` runs in reverse order when the enclosing block exits — on normal exit, `?`, `return` and `break`. Canceling a task is no exit of its own: a wait returns an error (§9). A `defer` or `errdefer` that uses an `Io` runs in a `cancel_shield`, so its waits work in a canceled task too. It does not run on panic (`panic = abort`). `?` and `return` are not allowed inside `defer`.
- **`errdefer`:** `errdefer { ... }` runs only when the enclosing block exits with `Err` (Zig-style).

## 9. Async

I/O is passed in as a parameter, and tasks compile to fixed-size state machines. This avoids function coloring.

1. **No function coloring (suspend-marker rule).** There is no `async fn` or `async` keyword. Only functions that take `io: Io` (directly or through a generic `Io` parameter) may suspend; the compiler uses that parameter as the suspend marker. The same code runs synchronously (`BlockingIo`) or on an event loop (`EventedIo`). This is the approach Zig adopted in 2025.
2. **Starting tasks.** Inside a `task_group`, `g.start(f)` means that `f` may run at the same time as the rest. All tasks are awaited at block end. With `BlockingIo` a program may only rely on what also works if each task runs where it is waited for, or at the end of its group.
3. **State machines.** Each task becomes a frame whose size is fixed at compile time. The frame lies in a block of the scheduler and never moves, so there is no need for Rust's `Pin`. The scheduler takes a block from `malloc` only if no free one of that size is left; it uses the blocks of tasks that are done again and never gives them back. `alloc_count` does not count them.
4. **Borrowing.** Tasks cannot leave their scope, so they borrow outer variables directly. Unlike Rust, there is no `'static` requirement and so no forced `Arc`. Exclusivity still holds: two tasks cannot mutate the same value at the same time.
5. **Cancellation.** To cancel a task is to ask it to stop; nothing ends it from outside. Its waits return the error `Canceled`, and `?` carries that out like any other error, so `defer` blocks and destructors run as always. See §9.3.
6. **Recursion.** With an `Io` whose waits give up the thread, a function that waits cannot call itself, because its frame size cannot be fixed (`E0058`). Use a loop, or start the inner call as a task, which has a frame of its own.
7. **Rejected approaches.** Go-style per-task stacks (hidden allocation), and effect handlers (stack-switching cost, still research). References: [Zig's new async plan (LWN)](https://lwn.net/Articles/1046084/), [Rust 2026 async roadmap](https://goals.rust-lang.org/2026/roadmap-just-add-async.html).
8. **Where a wait may be.** A lock may not be held during a call that gets an `Io` (`E0043`). `drop` gets no `Io` (`E0044`), and a closure in a `Box[fn]` keeps none (`E0045`), so no wait is hidden. With an `Io` whose waits give up the thread, the body of a `par for`, a `Box[fn]`, a C callback and the like cannot wait (`E0059`), and a function that waits cannot call what blocks the thread, as `recv()` or `join()` without an `io` (`E0060`).
9. **One scheduler,** written in Pado (`std/core/tasks.pa`, `jobs.pa`), runs `par for`, the tasks of a `task_group` and tasks that wait. A thread that waits for a task, a loop or a group works for the scheduler until then.

### 9.1 Io names

These follow the naming rules (§5): a noun is O(1), and a verb does work. Everything that makes a system call is a verb. The names were chosen after Zig 0.16 `std.Io`, Swift `TaskGroup` and Trio's cancel scopes.

| Category | Names | Meaning |
|---|---|---|
| Interface | `Io` | Trait responsible for I/O and running tasks. Functions that do I/O take `io: Io`, which is short for `[I: Io](io: I)`; `Io` is the only trait that can be written as a parameter type. `BlockingIo.new()` and `EventedIo.new()` are allowed only in `main` and `@test` functions, and closures in them (`E0042`). |
| Task group | `task_group g { }` | Waits for all tasks at block end |
| Starting | `g.start(f)` | May run concurrently. Returns a `Task[T]`, or `()` if `f` returns nothing. |
| Task | `Task[T]`: `t.wait(io)`, `t.cancel()`, `t.is_done()` | Wait for the result, ask it to stop, check whether it is done |
| Group operations | `g.cancel_all()`; planned: `g.wait_next(io)`, `g.wait_all(io)` | Ask all to stop; the first task that finishes, wait for all |
| Cancellation | `io.check_canceled()`, error `Canceled`, `cancel_shield { }` | Error if the task is canceled, the error of the waits, a block whose waits go on (§9.3) |
| Time | `io.sleep(d)`, `io.now()`, planned: `timeout(d) { }`, types `Duration`, `Instant`, error `TimedOut` | `now` is a system call, but it is short, so it is allowed as a noun (exception) |
| Files | `io.read_file(path)`, `io.write_file(path, s)` and the same with `_bytes`; `File`, from `io.open_file(path)`: `f.read(buf)`, `f.read_at(buf, pos)`, `f.write(bytes)`, `f.write_all(bytes)`, `f.write_at(bytes, pos)`, `f.stat()`; planned: `Dir` | Size is `f.stat()?.size`, not `f.size()`, so a system call never hides behind a noun |
| Network | `TcpListener`, `TcpStream`, `SocketAddr`: `io.tcp_listen(addr, backlog)`, `io.tcp_accept(l)`, `io.tcp_connect(addr)`, `io.tcp_read(s, buf)`, `io.tcp_write(s, data)`, `io.tcp_close(move s)`; `UdpSocket`: `io.udp_bind(addr)`, `io.udp_send(s, data, to)`, `io.udp_receive(s, buf)` | |
| Communication | `channel[T](cap) -> (Sender[T], Receiver[T])`: `send(move v)`, `recv()`, `send_on(io, move v)`, `recv_on(io)`, `try_recv()`, `close()`, `clone()`; planned: `select { }` | Bounded (`cap > 0`) / unbounded (`cap == 0`) MPMC channels passing moved values |
| Synchronization | `Mutex[T]`, `RwLock[T]`, `Condvar`, `Atomic*` (`Ordering`) | Locks block the thread; `cv.wait_on(io, &guard)` waits with an `Io` |
| Errors | `IoError` enum | `NotFound`, `PermissionDenied`, `Failed`, `AddrInUse`, `ConnectionRefused`, `ConnectionReset`, `TimedOut`, `Unsupported`, `InvalidUtf8`, `Canceled`, `AlreadyExists`. A later std can have more |

### 9.2 Backends

There are two implementations of `Io`, with the same names on each platform. A `default_io()` that picks the fastest one is planned. Programmers can pass any implementation directly, and implementing the `Io` trait makes a custom backend.

| Type | How it waits |
|---|---|
| `BlockingIo` | Plain blocking calls. Tasks run on the threads of `par for`, or where they are waited for. |
| `EventedIo` | A wait gives up the thread: sockets, timers, channels, condvars, threads and tasks. Files, stdin and stdout still block the thread; an evented form for files is planned. |

| Platform | What is behind `EventedIo` |
|---|---|
| Windows x86-64 | IOCP: the system says when an operation is done |
| Linux x86-64 | `epoll`: the system says when a socket is ready. `io_uring` was looked at and not taken: containers often block it (Docker's default profile does), and its fastest mode wants one thread to submit |
| macOS | planned, with `kqueue` |

Windows IoRing and RIO are added only if a benchmark shows that they beat IOCP. `WasiIo` and an `Io` for embedded systems were dropped with these platforms (`docs/DECISIONS.md`).

### 9.3 Canceling

1. **What is asked.** `t.cancel()` cancels one task, `g.cancel_all()` all tasks of a group and those that start in it later. Both also reach every task below, take no `Io`, and wait for nothing: the end of the group still waits. `cancel_all` does not cancel the body of the group, which is no task of it. A task may cancel its own group or one around that, which also asks the task itself to stop; for this alone the closure of a task can name a group from outside, and `start` or anything else with it is E0033. A task that is done, or canceled already, does not change.
2. **What a wait does.** In a canceled task a wait with an `Io` that has not begun does nothing and returns `Canceled`. One that has begun ends early with `Canceled`, or with its result if that is there by then: never both, and nothing is lost. This holds for every wait until the task ends, so an ignored `Canceled` comes back at the next wait.
3. **Which waits.** `io.sleep` and the network calls return `Err(IoError.Canceled)`, `cv.wait_on` too, and then the lock is held again. `recv_on` returns `RecvError.Canceled` and takes no value. `send_on` returns `SendError.Canceled` and drops the value, as it does if the channel is closed. A stream whose read or write was canceled can only be closed safely, as after a timeout. Whatever takes no `Io` (`recv`, `send`, `wait`, `join`, locks) is not canceled, nor are threads and the body of a `par for`, nor is what does not wait: `now`, output, files, `tcp_listen`, `tcp_close`, a `send_on` without a limit.
4. **Waiting for a task** cannot be canceled, because the task borrows from the function that waits: `t.wait(io)` and the end of a group always wait to the end, and `t.wait` returns what the task returned. A canceled task that waits for another cancels that one, so this is short. `join_on` waits for a thread, which cannot be canceled.
5. **Failures.** What a task returns is a value, also an error, and stops nothing by itself. But if an error leaves the block of a group (`?`, or `return Err(..)`: exactly when an `errdefer` in the block would run), the other tasks are canceled before the group waits for them. Every other way out only waits, also if the value of the block is an `Err`.
6. **Cleanup.** The waits in `cancel_shield { }` behave as if the task were not canceled, also in the tasks that start inside. It is an expression with the value of its block, and ends on every way out. A `defer` or `errdefer` that uses an `Io` is in a shield by itself, as `?` is not allowed there and a wait that fails would go unnoticed.
7. **Long work** without a wait looks for itself: `io.check_canceled()?`.
8. **An `Io` of a program.** A method that waits starts with `self.check_canceled()?`. It may end early with `Canceled`, but only when nothing uses its arguments any more, and returns the result if it has it. A method that hands its wait to another `Io` needs nothing.
9. **`BlockingIo`** cannot interrupt a network call that has begun; the cancel counts at the next wait. It ends sleeps and waits for channels, condvars and tasks early.
10. **Cost.** A program without `cancel`, `cancel_all` and a group that an error can leave has no code for any of this: that is known when it is built.

`timeout(d) { }` and `select { }` need no change to these rules: a timeout is a cancel by a timer for one block, at whose end `Canceled` becomes `TimedOut`, and `select` waits in several places and takes itself out of the others, as a canceled wait does.

Both words are names today, and stay names when the blocks come: `select` starts a block only if a `{` follows on its line, and `timeout` only if a `{` follows its `( )`. After a name or a call that is an error everywhere but in the head of an `if`, `while`, `match` or `for`, where the `{` belongs to the head, as after `S` in `if x == S { }`. There the word is the name, and such a block needs parentheses.

## 10. Strings

Strings are always UTF-8 bytes. Length and slicing are in bytes, and character-level work happens only through functions whose names show the cost.

1. **Two types.** `String` is an owned UTF-8 value and moves by default. `Str` is a second-class borrowed view, obtained with `s.as_str()`. It can be a parameter, be stored in structs and containers, and be returned if it borrows from a `let` or `inout` parameter (§6). String literals are static `Str`, with no allocation.
2. **Length.** `s.byte_len()` is O(1). There is no ambiguous `len()`. The character count is `s.count_chars()`, which is O(n).
3. **Character access.** `s.chars()` yields Unicode scalars in order. There is no operation that indexes the n-th character. Grapheme clusters are handled by a Unicode package outside the standard library.
4. **Slicing.** `s[a..b]` is a byte range. The range needs a proof or `checked` (§7.1), and the program stops if a bound is not on a character boundary. An unchecked `s.slice_unchecked(a..b)`, only inside `unsafe`, is planned.
5. **Validation.** `String.try_from_utf8(bytes)` uses SIMD validation (simdutf8, Lemire's method). Unvalidated data stays `Bytes`.
6. **Small strings.** Storing short strings inside the value without a heap allocation (SSO) remains a benchmark-gated candidate (added only if a benchmark proves a win; for comparison: compact_str 24 bytes, Swift 15 bytes).
7. **Formatting.** `f"x = {x}"` is a non-allocating `Format` value. Allocation happens only when `.to_string()` is called. To write into an existing buffer, use `buf.write_format(f"…")`. `io.print(f"…")`, `io.println(f"…")` and the same with `eprint` and `eprintln` print without allocating: the text is collected on the stack and written at once, or in parts of at most 1024 bytes and whole strings if it is longer. Placeholders there are numbers, `bool`, `char`, `Str`, `String` and tuples of these; any other type is a compile error (`E0027`), because its `show` writes into a `String`. `{x}` of a float is the shortest text that reads back as the same number: `0.1`, `3`, `0.30000000000000004`, with an exponent below 1e-5 and from 1e16 on (`1.5e-6`, `1e16`), and `nan`, `inf`, `-inf`. `{x:?}` of text is quoted, with `\n`, `\t`, `\r`, `\0`, `\\`, the quote as `\"` or `\'`, and every other control character as `\u{1b}`.
8. **Conversion names.** A function that returns a new value is a past participle (`s.uppercased()`), and one that changes the string in place is a verb (`s.uppercase()`), the same as the naming rules.

## 11. Closures

Closures are non-escaping by default. They live on the stack, are inlined, and do no hidden allocation. Only a closure that must escape uses `Box`.

1. **Syntax.** A single-expression closure is `fn(x) => x * 2`, and a multi-line one is `fn(x) { … }`. Parameter types are inferred; written out, it is `fn(x: i32) => x * 2`.
2. **Types.** A function type is written `fn(i32) -> i32`. Each closure has its own unique type, and functions that take closures are monomorphized. A call costs the same as an ordinary function call and is usually inlined. Passing an owning closure or `Box[fn]` to a borrowing `fn` parameter borrows it without moving; a `move` parameter takes ownership. When a closure's expected return type is `()`, a non-`()` body expression is dropped if it could stand alone as a statement (`E0049` otherwise).
   A closure may run more than once, so its body may not move a captured value out (`E0011`). Only the body given directly to `thread_spawn`, `s.spawn` or `g.start` may, because it runs once.
3. **Default capture.** Outer variables are borrowed read-only along the field paths the closure accesses (or the whole variable if it is used whole or a method is called on it). While a closure that borrowed a path may still be called, only the closure itself may change that path (`E0040`, `E0041`). References are second-class, so such a closure also cannot be stored as a value or returned.
4. **Capture list.** Mutation and moves are written with the same marks as call sites: `fn[&count](x) { count += x }` mutates, and `fn[move buf]() { … }` moves ownership. `[move x]` copies a `Copy` value, so `x` stays usable; an exclusive view such as `SliceMut[T]` moves. Exclusivity applies as usual.
5. **Escaping.** A closure that is stored, returned or passed to another task is built as `Box[fn(i32) -> i32]`. All of its captures must then be `move`; borrowing is a compile error. A captured `Str` may only borrow from literals (`E0026`): not from a variable, and not from a parameter, whose source is unknown.
   A function value in a container or a field is called in place: `fs[i](x)`, `w.fs[i](x)`, `w.f(x)`. So is one in a new value, which lives to the end of the statement: `make(3).f(x)`.
6. **Parallelism and async.** Closures passed to a `par for` body or to `g.start(fn() => …)` are non-escaping. They finish within the `task_group` scope, so they may borrow outer variables.
7. **Reference.** Swift makes closures non-escaping by default and marks escaping ones with `@escaping` ([SE-0103](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0103-make-noescape-default.md)). Pado shows the cost through `Box` instead of a marker.

Closure examples use `i32`, since `Int` is not a type in §4.

## 12. Research references

Research consulted for the memory rules and performance work. Only the methods are borrowed; performance is confirmed by our own benchmarks.

| Work | Used for | Taken |
|---|---|---|
| [Hylo, mutable value semantics](https://hylo-lang.org/introduction/) | The whole memory model | Value semantics, second-class references, exclusivity |
| [Tree Borrows (PLDI 2025)](https://iris-project.org/pdfs/2025-pldi-treeborrows.pdf) | Choice of benchmarks | Criterion for choosing benchmark problems where Rust cannot apply `noalias` optimizations |
| [Parallelism in a Region Inference Context (PLDI 2023)](https://pldi23.sigplan.org/details/pldi-2023-pldi/37/Parallelism-in-a-Region-Inference-Context) | Regions and parallelism | Safety rules for combining regions with fork-join parallelism; region inference excluded |
| [DisLog (POPL 2024)](https://popl24.sigplan.org/details/POPL-2024-popl-research-papers/13/DisLog-A-Separation-Logic-for-Disentanglement), [TypeDis (2025)](https://arxiv.org/abs/2511.23358) | Regions and parallelism | Disentanglement: tasks cannot see each other's allocations, so each task has its own heap |
| [AoS-SoA compiler annotations (2025)](https://arxiv.org/abs/2512.05516) | Layout | Switching layout with a single annotation; input to the `@soa` design |
| [MEA2 (OOPSLA 2024)](https://2024.splashcon.org/details/splash-2024-oopsla/102/) | Candidate | Escape analysis that moves small heap allocations to the stack |

## 13. Remaining decisions

The three items originally left open are all decided. Only benchmark-gated candidates remain:

- **Strings:** decided in §10. SSO remains a benchmark-gated candidate.
- **Async:** decided in §9. Windows IoRing and RIO remain benchmark-gated candidates.
- **Closures:** decided in §11. Nothing left.
- **Allocator:** the one of the system; mimalloc remains a benchmark-gated candidate.
- **`sqrt(x)`** is a temporary builtin until there is a `std.math`.

## 14. Attributes and SIMD

### 14.1 `@cold` and `cold_path()`
- `@cold` on a function marks it `cold` and `noinline` in LLVM IR so hot callers keep instruction cache locality.
- `cold_path()` inside a branch marks that branch unlikely via LLVM `!prof` branch weights.

### 14.2 Partial field moves and borrowed parameters
- Moving an owned field out of any owned local (`let` or `var`) struct or tuple tracks field-level move state so remaining fields stay live and only unmoved `Drop` fields run their destructors (no implicit `Clone.clone` fallback).
- Non-`Copy` `let` and `inout` parameters are treated as borrowed: returning or moving out of a `let` parameter is a compile error.

### 14.3 `@reference` and `@reference_case`
- `@reference(plain_fn)` or `@reference(plain_fn, tol = 1e-10)` on a fast function registers a light equivalence test run by `pado test` against `plain_fn`.
- `@reference_case(...)` adds explicit author-supplied inputs alongside the fixed deterministic edge-case suite (numeric scalars, arrays, and slices only).

### 14.4 `Simd[T, N]` and `Mask[T, N]`
- Portable `Copy` value types with element `T` in `{i8, i16, i32, i64, u8, u16, u32, u64, f32, f64}` and compile-time power-of-two lane count `N` in `2..=64`.
- **Memory & ABI:** Over-aligned in structs, containers, enums, closures, and generics; `Mask[T, N]` is stored in memory as `<N x i8>`. Neither `Simd` nor `Mask` is allowed in `extern "C" fn` or `@export` signatures.
- **Operators:** Float `+`, `-`, `*`, `/`; integer `+`, `-`, `*` (wrapping, no `nsw`/`nuw`), `&`, `|`, `^`, `<<`, `>>` (shift RHS scalar or vector, masked to `bit_width - 1` per lane); unary `-` (float, signed int) and `!` (int); comparisons `==`, `!=`, `<`, `<=`, `>`, `>=` returning `Mask[T, N]` (for floats, `==`, `<`, `<=`, `>`, `>=` are ordered and `!=` is unordered — true when either side is NaN).
- **Semantics:** `table_lookup_16` (`Simd[u8, 16]` / `Simd[u8, 32]`) shuffles within each 16-byte half with indices `>= 16` returning `0`. `table_lookup_16_fast` takes one instruction on x86, but an index from 16 to 127 counts as its lowest 4 bits. Float `min`/`max` take a number before a NaN and the first of two that are equal, also of `0.0` and `-0.0`; `min_fast`/`max_fast` are one instruction, and a NaN in `self` stays. Float `sum`/`product` are ordered unless `@fast_math`.
- **Constructors & memory:** `Simd[T, N].splat(v)`, `Simd[T, N].from(v0, ...)`, `Simd[T, N].load(src, idx)`, `v.store(&dst, idx)`, whose lanes need a proof or `checked` (§7.1), plus `unsafe` `load_unchecked`/`store_unchecked`. Sources/destinations may be `List[T]`, `Slice[T]`, `SliceMut[T]` (stores require `SliceMut`/`List`/`Array`), or `Array[T, M]`.
- **Operations:** `get(const_idx)`, `set(const_idx, val)`, `min`, `max`, `min_fast`, `max_fast`, `abs`, float `sqrt`/`floor`/`ceil`/`round`/`mul_add(b, c)`, `f64` `approx_recip`/`approx_recip_sqrt` (about 10 digits), reductions `sum`/`product`/`reduce_min`/`reduce_max`, `shuffle(i0, ...)`, `table_lookup_16(idx_vec)`, `table_lookup_16_fast(idx_vec)`, `bitcast[U]()` (same total bits as another `SimdElem` lane type, 2..=64 lanes), `mul_high(other)` (`i16`/`u16` high half of product), `mul_add_pairs(other)` (`i16` × `i16` -> `i32` adjacent pair sums), `saturating_mul_add_pairs(other)` (`u8` × `i8` -> `i16` adjacent pair sums clamped to `i16`), and integer `saturating_add(other)`/`saturating_sub(other)`. In generic code the bound for `T` is `SimdElem`.
- **`Mask[T, N]` methods:** `any() -> bool`, `all() -> bool`, `to_bitmask() -> u64`, `select(a, b) -> Simd[T, N]`, plus `&`, `|`, `^`, `!`, `==`, `!=`.

### 14.5 `@multiversion` and `--target-cpu`
- `@multiversion(avx2, avx512)` on a top-level non-generic, non-`comptime`-parameterized, non-`@export` function emits a baseline clone plus clones for the requested feature sets (`avx2` = x86-64-v3, `avx512` = x86-64-v4).
- First call runs a cold resolver that checks x86-64 `CPUID` and `XGETBV` (OS YMM/ZMM save support), atomically caches the chosen function pointer, and dispatches via a single indirect call afterward.
- Outlined helpers (`par for` / `par reduce` kernels, trampolines, closures) created inside a clone inherit that clone's `target-cpu`/`target-features`.
- `PADO_MV_DEBUG=1` prints one `[pado-mv] <fn> -> <target>` line inside the one-time cold resolver (zero cost on subsequent calls).
- CLI flag: `pado --target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4|armv8-a>` (default `native`). With `native`, no runtime dispatch clones are emitted. `armv8-a` is every 64-bit ARM CPU, with NEON; it needs Linux. A name of the other kind of CPU makes a program for that kind, if `PADO_CC` can link it. On ARM `@multiversion` has the baseline alone, without an error.

## 15. State machines, text, files and channels

### 15.1 MIR Direct State-Machine Jumps
- A `loop { match state { ... } }` whose state variable is an integer or unit `enum` and whose arms assign a constant next state compiles into direct jumps to the target arm block rather than branching back through the central dispatch switch. No new syntax is required.

### 15.2 SIMD UTF-8 Validation
- `Str.try_from_utf8(Slice[u8])` and `String.try_from_utf8(Bytes)` validate UTF-8 using a 32-byte `Simd[u8, 32]` ASCII fast path and a 16-byte Keiser-Lemire `table_lookup_16` (`pshufb`) non-ASCII validator with 3-byte chunk-boundary rewind and a scalar tail.

### 15.3 Float Literal Suffixes & Binary File I/O
- Float literals accept optional `_?(f32|f64)` suffixes (`0.0f32`, `0.1_f32`, `1.0e-4f64`) while preserving contextual type inference (defaulting to `f64`) when omitted.
- `Io` provides binary file I/O: `read_file_bytes(path: Str) -> Result[Bytes, IoError]` and `write_file_bytes(path: Str, data: Slice[u8]) -> Result[(), IoError]`.
- On Linux, `io.run` and `Output.code` give 128 and the number of the signal for a program that a signal has ended, as a shell does. `DirEntry.is_dir` is false there for a link, so that nothing goes round in circles or deletes what a link leads to.

### 15.4 `Condvar` and MPMC Channels
- **`Condvar`:** `@align(64)` sequence-counter futex condition variable (Win32 `WaitOnAddress` / `WakeByAddressSingle` / `WakeByAddressAll` on Windows x64; `SYS_futex` on Linux x64), marked interior-mutable to suppress `noalias`/`readonly`:
  - `Condvar.new() -> Condvar`
  - `cv.wait[T](inout guard: MutexGuard[T])` (atomically releases `guard`, sleeps on `seq`, and re-acquires `guard`; always call inside a predicate `while` loop)
  - `cv.wait_on(io, &guard) -> Result[(), IoError]` waits with an `Io` and can be canceled (§9)
  - `cv.notify_one()`, `cv.notify_all()`
- **MPMC Channels:** `channel[T](cap: usize) -> (Sender[T], Receiver[T])`. `cap > 0` creates a bounded channel with backpressure: a lock-free ring of stamped slots, where a thread that finds it full or empty retries briefly and then sleeps on a futex. `cap == 0` creates an unbounded channel: a lock-free list of blocks of 31 values, whose `send` never waits for a receiver.
  - `Sender[T]` (`Sendable + Sync` iff `T: Sendable`): `clone() -> Sender[T]`, `send(move val: T) -> Result[(), SendError]`, `close(inout self)`. Dropping the last active `Sender` automatically closes the channel and wakes waiting receivers.
  - `Receiver[T]` (`Sendable + Sync` iff `T: Sendable`): `clone() -> Receiver[T]`, `recv() -> Result[T, RecvError]`, `try_recv() -> Result[T, TryRecvError]`. Dropping the last active `Receiver` closes the channel and wakes blocked senders.
  - `send_on(io, move val)` and `recv_on(io)` wait with an `Io`, and only these can be canceled (§9).
  - Error enums: `SendError.Disconnected`, `SendError.Canceled`, `RecvError.Disconnected`, `RecvError.Canceled`, `TryRecvError.Empty`, `TryRecvError.Disconnected`.

## 16. C Interoperability

- **Variadic functions:** `extern "C" fn name(a: T, ...) -> R` accepts trailing `...`. Extra arguments undergo C default argument promotions (`f32 -> f64`; `i8`/`i16`/`u8`/`u16`/`bool -> i32`).
- **`@c` structs and unions by value:** `@c` structs and `@c @union` types may be passed and returned by value in `extern "C" fn`, C function pointer callbacks, and `@export` functions, following the exact Win64, SysV x86-64, and AAPCS64 ABIs.
- **`@union`:** `@c @union type U { ... }` lays all fields out at offset 0 (size = max field size, alignment = max field alignment). Constructing a union initializes one field (zero-filling the rest); writing a field is safe; reading a field requires `unsafe` (E0031). `@union` without `@c` is E0032.
- **C global variables:** `extern "C" let name: T` declares an external C global. Reading, writing (including fields and array elements), and taking `ptr_of(&name)` all require `unsafe` (E0031).
- **Calling C function pointers:** a value of type `extern "C" fn(A) -> R` can be called directly inside `unsafe`.
- **Nullable pointers (`Option[*T]`, `Option[extern "C" fn(..)]`):** represented as an 8-byte pointer with null as `None`. Valid in C signatures and `@c` structs. Constructing `Some(p)` with a null pointer stops the program (`null pointer in Option.Some`); a null returned from C becomes `None`.
- **Platform C types:** `std.ffi` provides `@c` wrapper types `CLong` (`i32` on Windows, `i64` on Linux), `CULong` (`u32` on Windows, `u64` on Linux), and `CChar` (`i8` on x86-64, `u8` on Linux ARM64).
- **Building C sources (`[c]` in `pado.toml`):** packages and dependencies may declare `[c]` with `sources`, `include`, `defines`, and a restricted whitelist of `flags` (paths must stay inside the package). `pado` compiles them via embedded Clang to LLVM IR (cached by content hash including headers), links small C IR into the Pado module for inlining, and verifies every Pado `extern "C" fn` against C definitions in the package.
- **Header bindings (`pado bind`):** `pado bind FILE.h [-o out.pa] [-I dir] [-D def]` generates Pado bindings from C headers (excluding system headers), checks `@c` struct/union sizes and field offsets with the compiler's layout engine, and lists untranslatable items in comments and on stderr.


