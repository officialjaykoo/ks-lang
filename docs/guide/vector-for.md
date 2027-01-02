# `vector for`

A loop that is vectorized or does not compile.

`vector for(width: 8) i in 0..n { ... }` runs 8 steps at once. The width is 2, 4, 8 or 16; without one it is 4. A width that fills a register is best: 4 for 64-bit and 8 for 32-bit numbers with AVX2. The steps left over at the end run one by one, so `n` can be any number.

```pado
fn clamp_all(xs: Slice[f32], inout out: List[f32], top: f32) {
    let n = xs.len()
    assert(out.len() == n)
    vector for(width: 8) i in 0..n {
        let x = xs[i]
        var r = x * 0.5
        if r > top {
            r = top
        }
        out[i] = r
    }
}

// A `while` runs until every lane is done. Lanes that are done keep their values.
fn halvings(xs: Slice[f64], inout out: List[i64]) {
    let n = xs.len()
    assert(out.len() == n)
    vector for i in 0..n {
        var x = xs[i]
        var steps = 0
        while x > 1.0 {
            x = x * 0.5
            steps += 1
        }
        out[i] = steps
    }
}

@test
fn test_vector_for() {
    let xs = List[f32].filled(11, 6.0)
    var out = xs.clone()
    clamp_all(xs[..], &out, 2.5)
    assert(out.iter().all(fn(x) => x == 2.5))

    let ys: Array[f64, 5] = [1.0, 2.0, 5.0, 100.0, 0.0]
    var steps = List[i64].filled(5, 0)
    halvings(ys[..], &steps)
    assert(steps[..].iter().sum() == 0 + 1 + 3 + 7 + 0)
}
```

Indices need a proof as everywhere. Allowed are `i64`, `i32`, `u64`, `u32`, `u8`, `usize`, `isize`, `f64`, `f32` and `bool`; `let`, `var`, `if`, `while`; an inner `for` whose bounds are the same in all lanes; `sqrt`; and number conversions.

Rejected with [E0036](../errors/E0036.md):

| Rejected | Instead |
|---|---|
| changing a variable from outside, as in `sum += xs[i]` | `Simd`, or `par for ... reduce` |
| `xs[2 * i]`, `xs[n - 1 - i]`, `xs[idx[i]]` | only `xs[i]`, `xs[i + k]`, `xs[k]` and, to read, `xs[i - k]`, with `k` the same in all lanes; for `xs[i - k]` start the range at `k` or later |
| reading `xs[i]` while writing `xs[i + 1]`, or `xs[i - 1]` while writing `xs[i]` | write to another list |
| `xs[i] = v` inside `if` or `while` | set a local there, store after it |
| calls of functions, methods and closures | write the code into the loop |
| `ps[i].x` | one list for each field |
| `i8`, `i16`, `u16` elements | `Simd` |
| `break`, `continue`, `return`, `loop`, `defer`, `for x in xs` | `while` with a condition for each lane |
| `vector for` or `par for` inside | `par for` outside and `vector for` inside is fine |

<!-- also: vector, E0036 -->
