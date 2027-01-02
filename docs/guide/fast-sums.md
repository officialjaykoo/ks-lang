# Sums of floats

`@fast_math`, or several sums at once: 8x a plain loop over floats.

A sum of floats has to wait for the one before it, because the order changes the last digits. So a plain loop adds one number at a time, and does not use vector instructions. Integers do not have this problem: a plain loop over them is fast.

- **`@fast_math`** on a small function lets the compiler choose the order. Take it if the last digits do not matter.
- **Four vectors** if the result has to be the same in every build and on every CPU. One vector is not enough: it waits for itself.
- **Measured**, a product of two lists of 2,000 `f64`: `dot` **8.3x**, `dot_fixed` **8.2x**, and with one `Simd` instead of four **2.3x**.
- **Not** needed for a few numbers, and `@fast_math` is wrong for sums that correct their own rounding, or where NaN and infinity count.

```pado
@fast_math
fn dot(a: Slice[f64], b: Slice[f64]) -> f64 {
    assert(a.len() == b.len())
    var sum = 0.0
    for i in 0..a.len() {
        sum += a[i] * b[i]
    }
    sum
}

// The same result in every build: 4 sums of 4 lanes each.
fn dot_fixed(a: Slice[f64], b: Slice[f64]) -> f64 {
    let n = a.len()
    assert(b.len() == n)
    let zero = Simd[f64, 4].splat(0.0)
    var (s0, s1, s2, s3) = (zero, zero, zero, zero)
    var i = 0usize
    while i + 16 <= n {
        s0 = Simd[f64, 4].load(a, i).mul_add(Simd[f64, 4].load(b, i), s0)
        s1 = Simd[f64, 4].load(a, i + 4).mul_add(Simd[f64, 4].load(b, i + 4), s1)
        s2 = Simd[f64, 4].load(a, i + 8).mul_add(Simd[f64, 4].load(b, i + 8), s2)
        s3 = Simd[f64, 4].load(a, i + 12).mul_add(Simd[f64, 4].load(b, i + 12), s3)
        i += 16
    }
    var sum = (s0 + s1 + s2 + s3).sum()
    while i < n {
        sum += a[i] * b[i]
        i += 1
    }
    sum
}

@test
fn test_dot() {
    let a = List[f64].filled(35, 2.0)
    let b = List[f64].filled(35, 0.5)
    assert(dot(a[..], b[..]) == 35.0 && dot_fixed(a[..], b[..]) == 35.0)
}
```

On all cores: [par-reduce](par-reduce.md). For the largest or smallest of floats use `max_fast` and `min_fast`: [simd](simd.md).

<!-- also: accumulator, dot-product, kahan, average -->
