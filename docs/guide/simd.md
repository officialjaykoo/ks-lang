# `Simd`

`Simd[T, N]`: loads, masks, reductions, and the loop around them.

`N` numbers in one value: `T` is `i8` to `i64`, `u8` to `u64`, `f32` or `f64`; `N` is a power of two from 2 to 64. It is `Copy`. If `N` is more than one register, several are used. All methods: [`Simd`](std/simd.md), [`Mask`](std/simd.md).

- **Operators** work lane by lane, between two vectors of the same type: `+ - *`, `/` for floats, `& | ^ << >> !` for integers. Integers wrap. There is no `v * 2.0`: write `v * Simd[f64, 4].splat(2.0)`. There is no `v += w`: write `v = v + w`.
- **Compare** with `== != < <= > >=`. The result is a `Mask[T, N]`, not a `bool`. Join masks with `& | ^ !`.
- `m.select(a, b)` computes both `a` and `b`. `m.to_bitmask().trailing_zeros()` is the first true lane.
- `v.store(&xs, i)` needs a `var` or `inout` list, array or `SliceMut`.
- Use `sum()` and the other reductions once after the loop, not in it.
- A sum that waits for the one before it is slow: use two to four accumulators and add them at the end.
- `best = best.min(v)` of floats takes 2.4x the time of `best = best.min_fast(v)`, as it looks for a NaN in `best`. Both give the same if `best` starts with a number.

The usual loop has a vector part and a tail:

```pado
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

    var out = ys.clone()
    negate_odd(ys[..], &out)
    assert(out[checked 0] == -3 && out[checked 13] == -4 && out[checked 19] == -3)
}
```

<!-- also: avx, sse, intrinsics, mask, lanes -->
