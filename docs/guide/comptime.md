# Constants and `comptime`

`comptime let`, tables, and code that runs in the compiler.

- `comptime let NAME: T = expr` is a constant of the module. It can be the length of an array. The order does not matter, but constants cannot need each other in a circle (E0029).
- An array constant is a table in read-only memory: `TABLE[i]` needs a proof or `checked`.
- `comptime { ... }` runs when the program is compiled. A failed `assert` in it is a compile error.
- Any function without I/O and heap memory can be called (E0029), up to 1,000,000 steps and 64 nested calls (E0030).

```pado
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

<!-- also: const, constant, static, macro, global -->
