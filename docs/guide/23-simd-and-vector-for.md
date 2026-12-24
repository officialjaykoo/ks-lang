# 23. `Simd` and `vector for`

Three ways to use vector instructions, from the simplest on:

1. **A plain `for` with proven indices.** The compiler vectorizes it when it can, at the widest useful width, but does not promise it. Sums of floats stay scalar, because their order counts; `@fast_math` on the function allows another order.
2. **`vector for`** is vectorized or does not compile. For loops that write one element per step.
3. **`Simd[T, N]`** for the rest: reductions, stepping by `N`, shuffles, early exits.

## `vector for`

`vector for(width: 8) i in 0..n { ... }` runs 8 steps at once. The width is 2, 4, 8 or 16; without one it is 4. A width that fills a register is best: 4 for 64-bit and 8 for 32-bit numbers with AVX2. The steps left over at the end run one by one, so `n` can be any number.

```ks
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
    var out = xs.copy()
    clamp_all(xs[..], &out, 2.5)
    assert(out.iter().all(fn(x) => x == 2.5))

    let ys: Array[f64, 5] = [1.0, 2.0, 5.0, 100.0, 0.0]
    var steps = List[i64].filled(5, 0)
    halvings(ys[..], &steps)
    assert(steps[..].iter().sum() == 0 + 1 + 3 + 7 + 0)
}
```

Indices need a proof as everywhere ([chapter 22](22-proofs-and-checked.md)). Allowed are `i64`, `i32`, `u64`, `u32`, `u8`, `usize`, `isize`, `f64`, `f32` and `bool`; `let`, `var`, `if`, `while`; an inner `for` whose bounds are the same in all lanes; `sqrt`; and number conversions.

Rejected with [E0036](../errors/E0036.md):

| Rejected | Instead |
|---|---|
| changing a variable from outside, as in `sum += xs[i]` | `Simd` (below), or `par for ... reduce` |
| `xs[2 * i]`, `xs[n - 1 - i]`, `xs[idx[i]]` | only `xs[i]`, `xs[i + k]`, `xs[k]` and, to read, `xs[i - k]`, with `k` the same in all lanes; for `xs[i - k]` start the range at `k` or later |
| reading `xs[i]` while writing `xs[i + 1]`, or `xs[i - 1]` while writing `xs[i]` | write to another list |
| `xs[i] = v` inside `if` or `while` | set a local there, store after it |
| calls of functions, methods and closures | write the code into the loop |
| `ps[i].x` | one list for each field |
| `i8`, `i16`, `u16` elements | `Simd` |
| `break`, `continue`, `return`, `loop`, `defer`, `for x in xs` | `while` with a condition for each lane |
| `vector for` or `par for` inside | `par for` outside and `vector for` inside is fine |

## `Simd[T, N]`

`N` numbers in one value: `T` is `i8` to `i64`, `u8` to `u64`, `f32` or `f64`; `N` is a power of two from 2 to 64. It is `Copy`. If `N` is more than one register, several are used.

- **Make:** `Simd[f64, 4].splat(x)`, `.from(a, b, c, d)`, `.load(xs, i)`.
- **Store:** `v.store(&xs, i)`. The target is a `var` or `inout` list, array or `SliceMut`.
- **Operators** work lane by lane, between two vectors of the same type: `+ - *`, `/` for floats, `& | ^ << >> !` for integers. Integers wrap. There is no `v * 2.0`: write `v * Simd[f64, 4].splat(2.0)`. There is no `v += w`: write `v = v + w`.
- **Compare** with `== != < <= > >=`. The result is a `Mask[T, N]`, not a `bool`.
- **Masks:** `m.select(a, b)` takes `a` where true and `b` elsewhere; both are computed. `m.any()`, `m.all()`; `m.to_bitmask().trailing_zeros()` is the first true lane. Join masks with `& | ^ !`.
- **Smaller or larger:** `a.min(b)`, `a.max(b)`. For floats, a number wins over a NaN, and `a` wins if both are equal, also `0.0` and `-0.0`; `reduce_min()` and `reduce_max()` follow the same rule from the first lane to the last. `a.min_fast(b)`, `a.max_fast(b)` are for floats: a NaN in `a` stays, all else is the same.
- **Reductions:** `v.sum()`, `product()`, `reduce_min()`, `reduce_max()`. Use them once after the loop, not in it.
- **Lanes:** `v.get(0)`, `v.set(0, x)`, `v.shuffle(3, 2, 1, 0)`. Lane numbers are constants. `set` returns a new vector.

[Chapter 25](25-reference.md) lists all methods. The usual loop has a vector part and a tail:

```ks
// The sum of squares.
fn energy(xs: Slice[f32]) -> f32 {
    let n = xs.len()
    var acc = Simd[f32, 8].splat(0.0)
    var i = 0usize
    while i + 8 <= n {
        let v = Simd[f32, 8].load(xs, i)
        acc = acc + v * v
        i += 8
    }
    var sum = acc.sum()
    while i < n {
        sum += xs[i] * xs[i]
        i += 1
    }
    sum
}

// The first negative number: an early exit.
fn first_negative(xs: Slice[i32]) -> Option[usize] {
    let n = xs.len()
    let zero = Simd[i32, 8].splat(0)
    var i = 0usize
    while i + 8 <= n {
        let below = Simd[i32, 8].load(xs, i) < zero
        if below.any() {
            return Some(i + below.to_bitmask().trailing_zeros().to_usize())
        }
        i += 8
    }
    while i < n {
        if xs[i] < 0 {
            return Some(i)
        }
        i += 1
    }
    None
}

fn negate_odd(xs: Slice[i32], inout out: List[i32]) {
    let n = xs.len()
    assert(out.len() == n)
    let one = Simd[i32, 8].splat(1)
    var i = 0usize
    while i + 8 <= n {
        let v = Simd[i32, 8].load(xs, i)
        ((v & one) == one).select(-v, v).store(&out, i)
        i += 8
    }
    while i < n {
        out[i] = if xs[i] & 1 == 1 { -xs[i] } else { xs[i] }
        i += 1
    }
}

@test
fn test_simd_loops() {
    let xs = List[f32].filled(19, 2.0)
    assert(energy(xs[..]) == 76.0)

    var ys = List[i32].filled(20, 3)
    assert(first_negative(ys[..]).is_none())
    ys[checked 13] = -4
    assert(first_negative(ys[..]).unwrap() == 13)

    var out = ys.copy()
    negate_odd(ys[..], &out)
    assert(out[checked 0] == -3 && out[checked 13] == -4 && out[checked 19] == -3)
}
```

A sum that waits for the one before it is slow: use two to four accumulators and add them at the end.

## Known slow spots

| Slow | Measured | Instead |
|---|---|---|
| `best = best.min(v)` of floats in a loop, which looks for a NaN in `best` | 2.4x the time | `best = best.min_fast(v)`: the same if `best` starts with a number |

`ksc` compiles for the machine it runs on; for others, use `--target-cpu=x86-64-v3` (AVX2) or lower. `ksc build --why-slow` lists what is left of checks and loops that were not vectorized.
