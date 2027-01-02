# Proofs

Why `xs[i]` or `a / b` does not compile, and how to prove it.

An access that could go wrong needs a proof that it cannot. Without one the program does not compile: nothing is checked behind your back when it runs.

| Needs a proof | Error | Condition |
|---|---|---|
| `xs[i]`, for a list, array, slice, `Bytes` | [E0046](../errors/E0046.md) | `i < xs.len()` |
| `xs[a..b]`, also of a `Str` | E0046 | `a <= b && b <= xs.len()`, or `byte_len()` |
| `Simd` load and store of `N` lanes | E0046 | `N` elements from `i` on |
| `a / b`, `a % b` for integers | [E0048](../errors/E0048.md) | `b != 0` |
| a call of `fn f(...) requires ...` | E0046 | what `requires` says |

`xs.get(i)` needs no proof: it returns an `Option`. Ways to give a proof, from the cheapest on:

1. **No index at all:** `for x in xs`, `for (i, x) in xs.iter().enumerate()`, `for (x, y) in xs.iter().zip(ys.iter())`.
2. **Loop bound:** `for i in 0..xs.len() { xs[i] }`. In `for i in 1..xs.len()`, both `xs[i]` and `xs[i - 1]` are proven. So is a `while i + 8 <= n { ... i += 8 }` that starts at 0.
3. **One `assert` before the loop** ties lengths together: `assert(ys.len() == xs.len())`.
4. **Cut the slice first:** after `let part = xs[checked a..][checked ..n]`, `part[i]` is proven for `i < n`. One check, none in the loop.
5. **Mask or remainder:** `t[k & 15]` and `t[k % 16]` for an unsigned `k` and 16 elements; `t[k % n]` with `n = t.len()` after `n > 0`. A mask works for a signed number too: `t[(x & 15).wrapping_to_usize()]`. A remainder does not, as it may be below zero.
6. **`if i < xs.len() { ... }`** where the index may really be outside.
7. **`requires`:** the caller proves it. For small functions called in loops.

If a proof that looks right is not taken: [not-proven](not-proven.md). To check at run time instead: [checked](checked.md).

```pado
fn dot(xs: Slice[f64], ys: Slice[f64]) -> f64 {
    assert(ys.len() == xs.len())
    var sum = 0.0
    for i in 0..xs.len() {
        sum += xs[i] * ys[i]
    }
    sum
}

fn step(xs: Slice[f64], i: usize) -> f64 requires i > 0 && i < xs.len() {
    xs[i] - xs[i - 1]
}

fn largest_step(xs: Slice[f64]) -> f64 {
    var best = 0.0
    for i in 1..xs.len() {
        let d = step(xs, i)
        if d > best {
            best = d
        }
    }
    best
}

// Rows of a picture: compare the row with `len / width`, not `rows * width` with `len`.
fn brightest_row(pixels: Slice[u8], width: usize) -> usize {
    assert(width > 0)
    var best = 0usize
    var best_sum = 0
    for y in 0..pixels.len() / width {
        let row = pixels[y * width..y * width + width]
        var sum = 0
        for p in row {
            sum += p.to_i64()
        }
        if sum > best_sum {
            best = y
            best_sum = sum
        }
    }
    best
}

@test
fn test_proofs() {
    let a: Array[f64, 4] = [1.0, 2.0, 5.0, 4.0]
    assert(dot(a[..], a[..]) == 46.0)
    assert(largest_step(a[..]) == 3.0)
    let picture: Array[u8, 6] = [1, 2, 9, 9, 3, 3]
    assert(brightest_row(picture[..], 2) == 1)
}
```

<!-- also: proof, index, bounds, requires, division, unproven, E0046, E0048 -->
