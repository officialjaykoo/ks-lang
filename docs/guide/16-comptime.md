# 16. Compile-Time Evaluation (`comptime`)

KS-Lang replaces text/AST macros with `comptime`: pure KS-Lang code evaluated deterministically by the compiler's HIR interpreter before code generation.

## `comptime let` Constants and `comptime { ... }` Blocks

Any pure function (arithmetic, control flow, arrays, structs, enums, tuples, `inout` helpers) can be called at compile time—no separate `const fn` keyword is required.

- `comptime let NAME[: T] = expr` declares a module-level compile-time constant (usable in expressions, `Array[T, NAME]`, and `comptime` arguments).
- An array constant is a lookup table: `TABLE[i]` with a runtime `i` reads it from read-only memory, where `i` needs a proof or `checked`, and with a constant `i` it is the value itself (out of range is a compile error).
- `comptime { ... }` evaluates a block at compile time and replaces it with a constant value (or runs compile-time `assert(...)` / `compile_error("...")` checks).
- I/O and heap allocation are forbidden at comptime (`E0029`), and evaluation is bounded by 1,000,000 steps and 64 nested calls (`E0030`).

```ks
fn factorial(n: i64) -> i64 {
    var acc = 1
    var i = 2
    while i <= n {
        acc *= i
        i += 1
    }
    acc
}

comptime let TABLE_LEN: usize = 5usize
comptime let FACT6: i64 = factorial(6)

comptime {
    assert(FACT6 == 720)
    assert(TABLE_LEN > 0usize)
}

@test
fn test_comptime_constants_and_blocks() {
    assert(FACT6 == 720)
    let sum = comptime {
        var s = 0
        for i in 1..11 {
            s += i
        }
        s
    }
    assert(sum == 55)

    // Array sizes can use comptime constants and expressions
    var buf: Array[i64, TABLE_LEN + 3usize] = Array.filled(1)
    assert(buf[7usize] == 1)
}
```

## `comptime` Parameters and Generics

`comptime` parameters specialize a function or type at monomorphization time—one compiled copy per distinct compile-time value, with the `comptime` parameter folded away completely from the runtime ABI:

- Generic comptime parameters (`[comptime N: usize]`) parameterize types like `Array[T, N]` and are inferred automatically from array arguments.
- Function `comptime` parameters (`fn f(comptime flag: bool, x: i64)`) fold `if flag { ... } else { ... }` at compile time; `compile_error("...")` in an untaken branch is never triggered.

```ks
type Ring[T, comptime N: usize] {
    data: Array[T, N],
}

impl[T, comptime N: usize] Ring[T, N] {
    pub fn capacity(self) -> usize {
        N
    }
}

fn dot[comptime N: usize](a: Array[i64, N], b: Array[i64, N]) -> i64 {
    var s = 0
    for i in 0..N {
        s += a[i] * b[i]
    }
    s
}

fn apply_mode(comptime mul: bool, comptime k: i64, x: i64) -> i64 {
    if k == 0 {
        compile_error("k must not be zero")
    }
    if mul {
        x * k
    } else {
        x + k
    }
}

@test
fn test_comptime_specialization() {
    let r = Ring[i64, 4](data: [1, 2, 3, 4])
    assert(r.capacity() == 4usize)

    let a: Array[i64, 3] = [2, 3, 4]
    let b: Array[i64, 3] = [10, 20, 30]
    assert(dot(a, b) == 200)

    assert(apply_mode(true, 4, 7) == 28)
    assert(apply_mode(false, 4, 7) == 11)
}
```
