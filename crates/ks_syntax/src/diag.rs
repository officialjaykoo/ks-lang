//! Canonical diagnostic error code catalog for KS-Lang (`ksc explain <code>`).

pub struct ErrorInfo {
    pub code: &'static str,
    pub title: &'static str,
    pub explanation: &'static str,
}

pub const ERROR_CATALOG: &[ErrorInfo] = &[
    ErrorInfo {
        code: "E0001",
        title: "Lexical error",
        explanation: "\
The lexer encountered an invalid token, character, or malformed literal.

Example:
    let c = 'ab'   // error: char literal must contain a single Unicode scalar
    let c = 'a'    // ok",
    },
    ErrorInfo {
        code: "E0002",
        title: "Syntax error",
        explanation: "\
The parser found an unexpected token that does not match the KS-Lang grammar.

Remember that KS-Lang has no semicolons and requires opening `{` on the same
line as `fn`, `if`, `match`, `for`, `type`, `enum`, `trait`, or `impl`.

Example:
    fn add(a: i64, b: i64) -> i64 {
        a + b
    }",
    },
    ErrorInfo {
        code: "E0003",
        title: "Undefined variable",
        explanation: "\
An identifier was used that is not bound in any enclosing scope.

Example:
    let x = 10
    assert(x == 10)   // ok; `y` would trigger E0003",
    },
    ErrorInfo {
        code: "E0004",
        title: "Undefined function or method",
        explanation: "\
A function or method name could not be resolved in the current scope or on the
receiver type. Check the spelling, module imports (`use`), and `impl` blocks.

Example:
    use math
    let s = math.add(1, 2)",
    },
    ErrorInfo {
        code: "E0005",
        title: "Unknown type or trait",
        explanation: "\
A type or trait name could not be found in the current module, its `use`
imports, or the built-in prelude.

Example:
    use geo.Point
    let p: Point = Point(x: 1, y: 2)",
    },
    ErrorInfo {
        code: "E0006",
        title: "Type mismatch",
        explanation: "\
An expression's type does not match the expected type. KS-Lang has no implicit
numeric conversions; convert explicitly with `.to_T()`, `.try_to_T()`,
`.wrapping_to_T()`, or `.truncated_to_T()`.

Example:
    let x: i32 = 10
    let y: i64 = x.to_i64()",
    },
    ErrorInfo {
        code: "E0007",
        title: "Duplicate definition",
        explanation: "\
Two items, methods, or fields in the same scope share the same name. Rename one
of the conflicting definitions.",
    },
    ErrorInfo {
        code: "E0008",
        title: "Cannot mutate immutable binding",
        explanation: "\
Bindings declared with `let` are immutable. To assign to a variable, pass it as
`inout` (`&x`), or call an `inout self` method on it, declare it with `var`.

Example:
    var count = 0
    count += 1",
    },
    ErrorInfo {
        code: "E0009",
        title: "Parameter convention mismatch",
        explanation: "\
Call sites must make mutation and ownership transfer visible:
- `inout` parameters require `&x` at the call site.
- `sink` parameters require `move x` when passing a local variable.
- `let` (default) parameters must not use `&`.

Example:
    fn inc(inout n: i64) { n += 1 }
    var x = 0
    inc(&x)",
    },
    ErrorInfo {
        code: "E0010",
        title: "Exclusivity violation",
        explanation: "\
Under KS-Lang's mutable value semantics, an `inout` argument may not alias any
other argument in the same call. This guarantees `noalias` without a lifetime
system.

Example:
    // bad:  swap(&a, &a)
    // good: swap(&a, &b)",
    },
    ErrorInfo {
        code: "E0011",
        title: "Use of moved value",
        explanation: "\
A value was consumed by `move` or a `sink` parameter and then used again.
Either pass `x.copy()` before moving, or (if `x` is a `var`) re-initialize it
by direct assignment `x = ...` before reading it again.

Example:
    var b = Boxed(v: 1)
    let _ = consume(b.copy())
    assert(b.v == 1)",
    },
    ErrorInfo {
        code: "E0012",
        title: "Non-exhaustive match",
        explanation: "\
Every `match` expression must cover all possible values of the scrutinee. Add
arms for the missing variants or a catch-all `_ => ...` arm.

Example:
    match s {
        Shape.Circle(r) => r,
        Shape.Empty => 0,
    }",
    },
    ErrorInfo {
        code: "E0013",
        title: "Unqualified enum variant",
        explanation: "\
User-defined enum variants must always be qualified with their enum name
(`Shape.Circle(r: 5)`, `Shape.Empty`) in both expressions and patterns. Only
the prelude variants `Some`, `None`, `Ok`, and `Err` may be written unqualified.

Example:
    let s = Shape.Circle(r: 5)",
    },
    ErrorInfo {
        code: "E0014",
        title: "Generic argument or inference error",
        explanation: "\
A generic function, type, or enum received the wrong number of type arguments,
or a type parameter could not be inferred from context. Specify the type
arguments explicitly in brackets.

Example:
    let x = id[i64](42)
    let n = Option[i64].None",
    },
    ErrorInfo {
        code: "E0015",
        title: "Unsatisfied trait bound",
        explanation: "\
A concrete type passed to a generic parameter does not implement a trait
required by its bound. Implement the trait with `impl Trait for Type { ... }`.

Example:
    impl Ord for Meter {
        fn lt(self, rhs: Self) -> bool { self.v < rhs.v }
    }",
    },
    ErrorInfo {
        code: "E0016",
        title: "Invalid trait implementation",
        explanation: "\
An `impl Trait for Type` block is missing a required method or associated type,
defines an item not in the trait, or has a mismatched parameter convention.

Example:
    impl Iter for Counter {
        type Item = i64
        fn next(inout self) -> Option[i64] { ... }
    }",
    },
    ErrorInfo {
        code: "E0017",
        title: "Trait coherence violation",
        explanation: "\
At most one `impl Trait for Type` may exist for a given `(Trait, Type)` pair
across the program. Remove the duplicate implementation.",
    },
    ErrorInfo {
        code: "E0018",
        title: "Orphan rule violation",
        explanation: "\
An `impl Trait for Type` is only allowed when either `Trait` or `Type` is
defined in the current package. Implementing a prelude/foreign trait (such as
`Add`) for a primitive or foreign type (such as `i64`) is forbidden.

Workaround: wrap the type in a local newtype struct `type MyInt { v: i64 }`.",
    },
    ErrorInfo {
        code: "E0019",
        title: "Invalid `?` operator usage",
        explanation: "\
The postfix `?` operator can only be used on `Option[T]` inside a function
returning `Option[_]`, or on `Result[T, E]` inside a function returning
`Result[_, E]` with the same error type `E`.

Example:
    fn f(x: Option[i64]) -> Option[i64] {
        let v = x?
        Some(v + 1)
    }",
    },
    ErrorInfo {
        code: "E0020",
        title: "Module or item not found",
        explanation: "\
A `use` declaration or qualified path references a module file or item that
does not exist. One `.ks` file is one module resolved relative to the root
file's directory (`use math` -> `math.ks` or `math/mod.ks`).",
    },
    ErrorInfo {
        code: "E0021",
        title: "Private item access",
        explanation: "\
Items and inherent methods are private to their defining module by default.
Mark an item with `pub` to export it to other modules.

Example:
    pub fn add(a: i64, b: i64) -> i64 { a + b }",
    },
    ErrorInfo {
        code: "E0022",
        title: "Invalid operator or numeric conversion",
        explanation: "\
An operator or numeric conversion method is not valid for the given type.
Use `.to_T()` for lossless conversions, `.try_to_T()` for checked conversions
returning `Option[T]`, `.wrapping_to_T()` for bit truncation, and
`.truncated_to_T()` for saturating float-to-int conversions.",
    },
    ErrorInfo {
        code: "E0023",
        title: "Invalid defer or errdefer usage",
        explanation: "\
`return`, `?`, `break`, and `continue` are not allowed inside `defer` or
`errdefer` blocks because cleanup code must run to completion when exiting
the enclosing scope. `errdefer` may only be used in a function returning
`Result[T, E]`.",
    },
    ErrorInfo {
        code: "E0024",
        title: "Second-class view escape",
        explanation: "\
`Slice[T]`, `SliceMut[T]`, and `Str` are second-class borrowed views: they may
be passed as function parameters or used in local expressions, but cannot be
stored in struct fields or returned from functions (use owned `List[T]` or
`String` instead).",
    },
    ErrorInfo {
        code: "E0025",
        title: "Invalid Drop or internal intrinsic usage",
        explanation: "\
`Drop.drop` is invoked automatically at scope exit in reverse declaration order
and cannot be called directly. A `Drop` type cannot be `Copy`, and compiler
memory intrinsics (`__mem_*`) are restricted to the standard library prelude.",
    },
    ErrorInfo {
        code: "E0026",
        title: "Invalid closure capture or escape",
        explanation: "\
Closures are non-escaping by default and borrow outer variables read-only.
To escape (return, store in a struct, or wrap in `Box[fn(..)]`), every captured
variable must be owned (`move`) rather than borrowed (`let` or `&`).",
    },
    ErrorInfo {
        code: "E0027",
        title: "Invalid format string or placeholder",
        explanation: "\
An `f\"...\"` format string had malformed braces, an unsupported format
specifier, or a placeholder expression whose type does not satisfy the required
formatting trait (`Show`, `Debug`, integer for `x`/`X`/`b`, or float for `.N`).

Example:
    let s = f\"x = {x}, hex = {n:x}, dbg = {p:?}\".to_string()",
    },
    ErrorInfo {
        code: "E0028",
        title: "Invalid @derive attribute",
        explanation: "\
`@derive(...)` is only supported on `type` structs and `enum`s for the built-in
traits `Eq`, `Ord`, `Hash`, `Show`, `Debug`, and `Copyable`.

Example:
    @derive(Eq, Hash, Show, Debug, Copyable)
    type Point { x: i64, y: i64 }",
    },
    ErrorInfo {
        code: "E0029",
        title: "Compile-time evaluation error",
        explanation: "\
A `comptime` block, `comptime let` constant, or `comptime` parameter argument
failed to evaluate at compile time. Common causes include a failed `assert(...)`,
a `compile_error(\"...\")` call, division by zero, out-of-bounds indexing,
passing a runtime variable to a `comptime` parameter, or attempting I/O or heap
allocation during compile-time evaluation.",
    },
    ErrorInfo {
        code: "E0030",
        title: "Compile-time evaluation limit exceeded",
        explanation: "\
Compile-time evaluation exceeded the maximum step budget (1,000,000 steps) or
recursion depth (64 calls). Check for infinite loops or unbounded recursion
inside `comptime` code.",
    },
    ErrorInfo {
        code: "E0031",
        title: "Unsafe operation outside `unsafe`",
        explanation: "\
Calling an `unsafe fn`, calling an `extern \"C\" fn`, or dereferencing/offsetting
a raw pointer `*T` (`.read()`, `.write()`, `.offset()`) can violate memory safety
and is only permitted inside an `unsafe { ... }` block or an `unsafe fn`.",
    },
    ErrorInfo {
        code: "E0032",
        title: "Invalid FFI, `@c`, `@export`, or `@link` usage",
        explanation: "\
C FFI declarations (`extern \"C\" fn`), `@export(\"name\")` functions, `@c` structs,
and C callbacks (`extern \"C\" fn(...) -> ...`) may only use C-ABI-compatible types
(primitives, `*T`, `@c` structs by pointer `*S`, C function pointers, or `()`).
Pass `Str`, `Bytes`, `Slice[T]`, or `SliceMut[T]` across the C boundary as an
explicit pointer + length pair (`.as_ptr()` and `.len()`), and pass only
non-capturing top-level functions as C callbacks.",
    },
    ErrorInfo {
        code: "E0033",
        title: "Data-race safety violation (not Sendable or Sync)",
        explanation: "\
A value that is not thread-safe (`Sendable` / `Sync`) was moved to or shared with
another thread, or a scoped thread attempted a mutable `&` capture of an outer
variable. Raw pointers (`*T`), lock guards (`MutexGuard`, `RwLock*Guard`), and
borrowed views cannot cross threads in safe code. Wrap shared mutable state in
`Mutex[T]`, `RwLock[T]`, or an `Atomic*` type, and use `move` captures for
unscoped `thread_spawn`.",
    },
    ErrorInfo {
        code: "E0034",
        title: "Parallel loop (`par for`) disjointness or safety violation",
        explanation: "\
A `par for` loop could not be proven data-race-free at compile time. Each
iteration may only write to its own disjoint element or chunk of an outer
`SliceMut[T]`, `Array[T, N]`, or `List[T]` (indexed by `i` or `i * stride + j`
for a bounded inner loop `j in 0..stride`), read `Sync` outer values, or mutate
through `Atomic*`/`Mutex[T]`/`RwLock[T]`. Use `reduce(+: init)` / `reduce(min: init)` /
`reduce(max: init)` / `reduce(fn(a, b) => ...: init)` for parallel reductions, and
avoid `break`, `return`, or `?` inside `par for`.",
    },
    ErrorInfo {
        code: "E0035",
        title: "Region escape or invalid region allocation",
        explanation: "\
A `region r { ... }` bump arena frees all of its chunks in bulk when the block
ends, without running per-object destructors. Values or views (`RegionBox[T]`,
`SliceMut[T]`, `Slice[T]`) allocated in `r` cannot escape the region block via
block return, function `return`, assignment to an outer variable, or escaping
closures/threads. Types with non-trivial `Drop` cannot be allocated in a region;
use heap containers (`Box`, `List`, `Pool`) for values needing per-object drops.",
    },
];

pub fn lookup_error(code: &str) -> Option<&'static ErrorInfo> {
    let normalized = code.trim().to_ascii_uppercase();
    ERROR_CATALOG.iter().find(|e| e.code == normalized)
}
