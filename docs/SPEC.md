# KS-Lang Specification

Status: draft v0, 2026-12-17. Source: the owner's spec draft (syntax, naming, memory). Items marked *proposal* were filled in by the stage 0 session and need J's confirmation. Items marked *open* are undecided.

## 1. Principles

The syntax follows no existing language. It is held to four tests:

- **Cost is visible.** Allocation, copying and mutation show in the syntax or in the name. There is no hidden allocation.
- **No aliasing.** References cannot be stored, and mutation is exclusive, so the compiler may treat every pointer as `noalias`.
- **Fast to read.** Keywords are short and have one meaning each. The grammar is LL(1): one token of lookahead decides every parse. No notation has two readings.
- **No silent degradation.** If the compiler cannot perform an optimization it promised, it reports an error or a warning.

## 2. Lexical structure

- Source files are UTF-8 with the extension `.ks`. One file is one module.
- **Comments** (*proposal*): `//` to end of line; `///` is a doc comment. There are no block comments, which keeps the lexer trivially LL(1).
- **No semicolons.** A newline ends a statement when the last token on the line can end an expression: an identifier, a literal, `)`, `]`, `}`, `?`, or one of `return`, `break`, `continue`. Newlines are ignored inside `( )` and `[ ]`. A line cannot continue the previous expression by starting with a binary operator. Put the operator at the end of the line instead (*proposal*, Go-style).
- An opening `{` must be on the same line as the construct it belongs to (`fn`, `if`, `for`, `match`, `type`, ...).
- **Keywords** (*proposal*, minimal set): `fn let var type enum trait impl for in while loop break continue return if else match use pub move inout sink region unsafe comptime vector par self Self true false`.
- **Literals:** integers `42`, `0xFF`, `0b1010`, `1_000_000`, with an optional type suffix (`42u8`, *proposal*); floats `1.0`, `2.5e-3`; `true`/`false`. String and char literals depend on the string API, which is *open*.

## 3. Syntax

There are no semicolons. Blocks use braces, and nearly everything is an expression whose value is the block's last expression. Generics use square brackets, `List[T]`, so they never collide with the comparison operator `<`.

| Element | Syntax | Notes |
|---|---|---|
| Variables | `let x = 1` / `var y = 2` | `let` is immutable, `var` is mutable |
| Functions | `fn add(a: i32, b: i32) -> i32 { a + b }` | The last expression is the return value |
| Parameter conventions | `fn f(a: T, inout b: T, sink c: T)` | read (default) / exclusive mutate / take ownership |
| Call-site marks | `f(x, &y, move z)` | A mutated argument shows `&`; a moved argument shows `move` |
| Struct | `type Point { x: f32, y: f32 }` | The compiler reorders fields; `@c` fixes C order |
| Enum | `enum Shape { Circle(r: f32), Rect(w: f32, h: f32) }` | Tagged union carrying data |
| Match | `match s { Circle(r) => ..., Rect(w, h) => ... }` | A non-exhaustive match is a compile error |
| Trait | `trait Hash { fn hash(self) -> u64 }` / `impl Hash for Point { ... }` | No inheritance |
| Generics | `fn max[T: Ord](a: T, b: T) -> T` | Monomorphized, zero runtime cost |
| Loops | `for i in 0..n`, `while c { }`, `loop { }` | `0..n` is half-open |
| Performance loops | `vector for i in 0..n`, `par for i in 0..n` | Compile error if not vectorized / parallelized |
| Errors | `Result[T, E]`, postfix `?` | No exceptions; panic aborts |
| Absence | `Option[T]` | No null |
| Compile time | `comptime n: usize`, `comptime { ... }` | Replaces most macros |
| Regions | `region r { let t = Tree.new_in(r) }` | Everything allocated in `r` is freed in bulk at block end |
| Low level | `unsafe { ... }`, `*T` | Raw pointers only inside `unsafe` |
| Attributes | `@inline`, `@soa`, `@relaxed`, `@c` | All optimization directives start with `@` |
| Modules | file = module, `use std.io`, `pub` | Paths use `.` |

**Rules**

- Integer arithmetic wraps on overflow in release builds and traps in debug builds. Division by zero always traps (abort).
- There are no implicit conversions. Numeric conversions are explicit method calls following the naming rules, for example `x.to_f64()` and `try_to_i32()` (*proposal*; the exact set is decided in stage 1).
- Operator overloading exists only through the numeric traits (`Add`, `Sub`, `Mul`, `Div`, `Neg`, ...).
- **Construction** (*proposal*): struct values are built with call syntax and named fields, `Point(x: 1.0, y: 2.0)`, the same shape as enum variants such as `Circle(r: 1.0)`. This avoids the `if x == S { ... }` ambiguity of brace literals and keeps the grammar LL(1).
- **Bracket after an expression** (*proposal*): `name[...]` parses as a postfix bracket. Name resolution decides whether it is a type-argument list (`max[i32](a, b)`) or an index (`xs[i]`). Inside the brackets, types and expressions share one grammar (`TypeOrExpr`).
- **Method receivers** follow the parameter conventions: `fn len(self) -> usize` reads, and `fn push(inout self, sink x: T)` mutates. A mutating method call is written `xs.push(x)` with no `&` (*proposal*): the verb name already shows the mutation (§5), and `xs` must be a `var` or an `inout` parameter.

**Grammar sketch** (*proposal*, EBNF; `NL` is a statement-ending newline):

```
file        = { item NL } ;
item        = [ "pub" ] ( fn_def | type_def | enum_def | trait_def | impl_def | use_decl ) | attr item ;
attr        = "@" ident [ "(" args ")" ] ;
use_decl    = "use" path ;
fn_def      = "fn" ident [ generics ] "(" [ params ] ")" [ "->" type ] block ;
generics    = "[" generic { "," generic } "]" ;
generic     = [ "comptime" ] ident [ ":" bounds ] ;
params      = param { "," param } ;
param       = [ "inout" | "sink" | "comptime" ] ident ":" type ;
type_def    = "type" ident [ generics ] "{" [ field { "," field } ] "}" ;
enum_def    = "enum" ident [ generics ] "{" variant { "," variant } "}" ;
variant     = ident [ "(" field { "," field } ")" ] ;
trait_def   = "trait" ident [ generics ] "{" { fn_sig NL } "}" ;
impl_def    = "impl" [ generics ] path [ "for" type ] "{" { fn_def NL } "}" ;
block       = "{" { stmt NL } [ expr ] "}" ;
stmt        = ( "let" | "var" ) pattern [ ":" type ] "=" expr
            | ( [ "vector" | "par" ] "for" ) pattern "in" expr block
            | "while" expr block | "region" ident block | expr ;
expr        = "if" expr block [ "else" ( block | expr ) ]
            | "match" expr "{" { arm } "}" | "loop" block | "unsafe" block | "comptime" block
            | "return" [ expr ] | "break" [ expr ] | "continue" | binary ;
postfix     = primary { "." ident | "(" [ args ] ")" | "[" type_or_expr { "," type_or_expr } "]" | "?" } ;
arg         = [ "&" | "move" ] expr | ident ":" expr ;
```

### Example

```
use std.math

type Body { pos: Vec3, vel: Vec3, mass: f64 }

fn advance(inout bodies: List[Body], dt: f64) {
    for i in 0..bodies.len() {
        for j in (i + 1)..bodies.len() {
            let d = bodies[i].pos - bodies[j].pos
            let mag = dt / (d.dot(d) * math.sqrt(d.dot(d)))
            bodies[i].vel -= d * bodies[j].mass * mag
            bodies[j].vel += d * bodies[i].mass * mag
        }
    }
    vector for b in &bodies {
        b.pos += b.vel * dt
    }
}

fn main() -> Result[(), Error] {
    var bodies = load_bodies("input.txt")?
    for _ in 0..1000 { advance(&bodies, 0.01) }
    print(compute_energy(bodies))
    Ok(())
}
```

## 4. Types (*proposal* for the stage 1 set)

- Integers `i8 i16 i32 i64 i128`, `u8 u16 u32 u64 u128`, `isize usize`; floats `f32 f64`; `bool`; the unit type `()`.
- `Copy` types (numbers, `bool`, small structs with no heap ownership) copy implicitly. Everything else moves.
- Fixed arrays `[T; N]` with `comptime N` (*proposal*); `List[T]`, `Map[K, V]`, `Box[T]`, `Rc[T]`, `Arc[T]`, `Pool[T]`, `Option[T]`, `Result[T, E]`.
- SIMD vector types are portable, parameterized by element type and lane count. The exact spelling is decided in stage 3; the owner's draft writes `vec<f32, 8>`, which in KS-Lang bracket syntax would be `Vec[f32, 8]`.
- Strings: *open* (see §9).

## 5. Naming rules

Names show cost. The casing is the form models have seen most: types in PascalCase, everything else in snake_case.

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
| verb | mutates `self` in place (`inout`) | `sort()`, `push(x)`, `clear()` |
| past participle | returns a new value (may allocate) | `sorted()`, `reversed()` |
| `as_` | zero-copy view, cannot be stored | `as_bytes()` |
| `to_` | converts by copying | `to_string()` |
| `into_` | consumes `self` (`sink`) and converts | `into_bytes()` |
| `from_` | constructs from another value | `from_bytes(b)` |
| `new`, `with_` | constructors | `new()`, `with_capacity(n)` |
| `is_`, `has_` | returns `bool` | `is_empty()`, `has_key(k)` |
| `try_` | returns `Result` | `try_parse(s)` |
| `_unchecked` | skips checks; only inside `unsafe` | `get_unchecked(i)` |
| `par_` | runs on multiple cores | `par_sort()` |
| `_in` | allocates in the given region | `new_in(r)` |

Prohibitions:

- A function that allocates or is O(n) may not have a noun name.
- Only these abbreviations are allowed: `len`, `min`, `max`, `str`, `buf`, `ptr`, `idx`, `io`, `fmt`. Every other word is spelled out.
- One feature has one name. There are no alias functions.
- SIMD versions get no separate names; the compiler chooses them.

## 6. Memory model

The default is value semantics. There is no GC and no default reference counting. Memory is freed at the moment a scope ends, in a defined order.

1. **Values.** Every variable holds a value. Assignment moves, and using a variable after it has been moved is a compile error. Only small types with the `Copy` trait copy implicitly: numbers and small structs with no pointers.
2. **Deep copies are explicit.** A value that owns heap memory is copied only with `x.copy()`. There is no implicit deep copy.
3. **Three parameter conventions.** `let` (the default, read-only), `inout` (exclusive mutation) and `sink` (takes ownership). The compiler chooses whether a value is passed in registers or by pointer.
4. **References are second-class.** A reference cannot be stored in a struct or returned, so no lifetime annotations are needed. The exceptions are the subscript `list[i]` and `as_` views. They read or mutate in place without copying, but only within the statement where they appear.
5. **Exclusivity.** In one call, an `inout` argument may not overlap any other argument. The compiler proves this at compile time; if it cannot, that is a compile error. Two elements of the same array are handled by methods such as `swap(i, j)`.
6. **Heap containers.** `Box[T]`, `List[T]` and `Map[K, V]` each have a single owner and are freed at the end of their scope, in reverse order of declaration.
7. **Sharing is explicit.** Use `Rc[T]` (one thread) or `Arc[T]` (many threads) only when several places must hold the same value. Mutating through one writes in place if it is the only holder and copies otherwise (copy-on-write).
8. **Regions.** Values created `in r` inside `region r { ... }` are all freed at the end of the block. A value escaping the region is a compile error. Use regions for trees, ASTs and temporary computation.
9. **Graphs and cycles.** Use indices instead of pointers. The standard library provides `Pool[T]`, which hands out generational handles.
10. **No hidden allocation.** Language features never allocate on their own. Closures live on the stack by default and are inlined; an escaping closure is written explicitly as `Box[fn]`.
11. **Threads.** Values cross to another thread only by `sink`. A `par for` reads shared values, and the compiler splits any array it writes into disjoint pieces. Shared mutation uses only `Atomic` and `Mutex[T]`.
12. **Layout.** The compiler reorders struct fields. With `@soa`, a `List` of that type is stored as one array per field, and the code does not change.
13. **Allocator.** The global allocator is chosen by stage 0 benchmarks; mimalloc is a candidate. Containers can take a different allocator. Out of memory aborts.
14. **unsafe.** Raw pointers, manual allocation and freeing, and FFI are allowed only inside `unsafe`. Safe code has no memory errors under the rules above, without any `unsafe`.

## 7. Performance constructs

| Construct | Guarantee | Failure mode |
|---|---|---|
| `vector for` | The loop body is vectorized for the target's vector width. | Compile error naming the blocking statement |
| `par for` | Iterations run on the thread pool; writes are proven disjoint. | Compile error (unprovable disjointness, shared mutation) |
| `@soa` | Struct-of-arrays storage for `List[T]` | Compile error if `T` cannot be split (e.g. `@c`) |
| `@relaxed` | Allows FP reassociation and contraction in its scope | none; it only widens what is allowed |
| `@inline` | The function is always inlined | Compile error if recursive |
| `@c` | C field order and C ABI layout | none |
| `region` | Bulk free, no per-object drop | Compile error on escape |
| bounds checks | Removed where proven | Remaining checks listed by `--explain-opt` |

## 8. Errors and panics

- Recoverable errors use `Result[T, E]` and `?`. There are no exceptions.
- Panics abort. There is no unwinding and there are no destructors on panic paths.
- Out-of-memory aborts.

## 9. Open questions (later sessions propose, J decides)

- **Strings.** Keep strings as UTF-8 bytes. How should character-level access look?
- **Async syntax.** Stackless coroutines are decided; the syntax is not (`async fn` or another notation).
- **Closure syntax.**
- Also raised by this draft: comment syntax, the newline rule, construction syntax, the receiver call-site mark, and the numeric conversion names (the *proposals* above).
