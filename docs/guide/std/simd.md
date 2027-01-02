# `Simd` and `Mask`

See [simd](../simd.md).

```text
built in: Simd[T, N]  // a vector of `N` numbers
    splat(v: T) -> Simd[T, N]  // `v` in every lane
    from(v0: T, v1: T, ...) -> Simd[T, N]  // `N` values
    load(xs: Slice[T], i: usize) -> Simd[T, N]  // `xs[i..i + N]`; also from a `List` or an array
    store(self, inout xs: List[T], i: usize)  // to `xs[i..i + N]`; also to an array or a `SliceMut` in a `var`
    load_unchecked(xs: Slice[T], i: usize) -> Simd[T, N]  // `unsafe`, without a proof
    store_unchecked(self, inout xs: List[T], i: usize)  // `unsafe`, without a proof
    get(self, lane: usize) -> T  // one lane; `lane` is a constant
    set(self, lane: usize, v: T) -> Simd[T, N]  // a new vector with one lane changed; `lane` is a constant
    min(self, other: Simd[T, N]) -> Simd[T, N]  // in each lane; a number wins over a NaN, `self` over an equal one
    max(self, other: Simd[T, N]) -> Simd[T, N]  // the same
    min_fast(self, other: Simd[T, N]) -> Simd[T, N]  // floats only; `min`, but a NaN in `self` stays
    max_fast(self, other: Simd[T, N]) -> Simd[T, N]  // the same
    abs(self) -> Simd[T, N]  // in each lane
    sqrt(self) -> Simd[T, N]  // floats only
    approx_recip_sqrt(self) -> Simd[f64, N]  // `f64` only; `1 / sqrt(x)` to about 10 digits (relative error under 2e-10), for `x` from 1.2e-38 to 3.4e38 (the range of `f32`; outside it the result is meaningless, and NaN for 0); the last digits may differ between CPUs
    approx_recip(self) -> Simd[f64, N]  // `f64` only; `1 / x` to about 10 digits (relative error under 1e-10), for `x` and `-x` from 1.2e-38 to 8.5e37 (the range of `f32`; outside it the result is meaningless, 0 for a larger `x` and NaN for 0); faster than a division; the last digits may differ between CPUs
    floor(self) -> Simd[T, N]  // floats only
    ceil(self) -> Simd[T, N]  // floats only
    round(self) -> Simd[T, N]  // floats only; halves away from zero
    mul_add(self, b: Simd[T, N], c: Simd[T, N]) -> Simd[T, N]  // floats only; `self * b + c`, rounded once
    sum(self) -> T  // of all lanes; integers wrap
    product(self) -> T  // of all lanes
    reduce_min(self) -> T  // the smallest lane
    reduce_max(self) -> T  // the largest lane
    shuffle(self, i0: usize, i1: usize, ...) -> Simd[T, N]  // lane `k` is the old lane `ik`; `N` constants
    table_lookup_16(self, idx: Simd[u8, N]) -> Simd[u8, N]  // `u8` with 16 or 32 lanes; looks up in each 16 bytes, 0 for 16 and above
    table_lookup_16_fast(self, idx: Simd[u8, N]) -> Simd[u8, N]  // the same for 0 to 15 and for 128 and above, but 16 to 127 count as their lowest 4 bits; one instruction on x86. Take it if no index is from 16 to 127, and else `table_lookup_16`
    bitcast[U](self) -> Simd[U, M]  // same bits reinterpreted as lanes of `U`, where `size(T) * N == size(U) * M` and `2 <= M <= 64`
    mul_high(self, other: Simd[T, N]) -> Simd[T, N]  // `i16` or `u16`; high 16 bits of each 32-bit lane product
    mul_add_pairs(self, other: Simd[i16, N]) -> Simd[i32, N / 2]  // `i16` with `N >= 4`; widens and multiplies lanes, then adds adjacent pairs
    saturating_mul_add_pairs(self, other: Simd[i8, N]) -> Simd[i16, N / 2]  // `u8` × `i8` with `N >= 4`; multiplies lanes, adds adjacent pairs, and clamps to `i16`
    saturating_add(self, other: Simd[T, N]) -> Simd[T, N]  // integers only; lane-wise add clamped to the lane bounds
    saturating_sub(self, other: Simd[T, N]) -> Simd[T, N]  // integers only; lane-wise subtract clamped to the lane bounds
built in: Mask[T, N]  // a `bool` for each lane of a `Simd`
    any(self) -> bool  // at least one lane is true
    all(self) -> bool  // all are
    to_bitmask(self) -> u64  // bit `k` is lane `k`; `.count_ones()` of it is how many lanes are true, `.trailing_zeros()` the first
    select(self, a: Simd[T, N], b: Simd[T, N]) -> Simd[T, N]  // `a` where true, else `b`
```

```pado
@test
fn test_simd() {
    var xs: Array[f64, 4] = Array.filled(1.5)
    assert(xs.len() == 4 && !xs.is_empty())
    let a = Simd[f64, 4].load(xs, 0)
    let b = Simd[f64, 4].from(1.0, -2.0, 3.0, -4.0)
    b.abs().sqrt().floor().ceil().round().store(&xs, 0)
    assert(xs[0] == 1.0 && xs[3] == 2.0)
    let one = Simd[f64, 4].splat(1.0)
    assert(a.mul_add(one, one).get(2) == 2.5 && one.set(1, 5.0).product() == 5.0)
    assert(a.min(b).reduce_min() == -4.0 && a.max(b).reduce_max() == 3.0 && b.sum() == -2.0)
    assert(a.min_fast(b).get(1) == -2.0 && a.max_fast(b).get(1) == 1.5)
    assert(b.shuffle(3, 2, 1, 0).get(0) == -4.0)
    let half = Simd[f64, 4].splat(4.0).approx_recip_sqrt()
    assert((half - Simd[f64, 4].splat(0.5)).abs().reduce_max() < 1e-10)
    let fifth = Simd[f64, 4].splat(-5.0).approx_recip()
    assert((fifth + Simd[f64, 4].splat(0.2)).abs().reduce_max() < 1e-10)
    let up = b > one
    assert(up.any() && !up.all() && up.to_bitmask() == 4u64 && up.select(b, one).sum() == 6.0)
    unsafe {
        Simd[f64, 4].load_unchecked(xs, 0).store_unchecked(&xs, 0)
    }
    let table = Simd[u8, 16].splat(7u8)
    assert(table.table_lookup_16(Simd[u8, 16].splat(16u8)).reduce_max() == 0u8)
    assert(table.table_lookup_16_fast(Simd[u8, 16].splat(16u8)).reduce_min() == 7u8)
    assert(table.table_lookup_16_fast(Simd[u8, 16].splat(128u8)).reduce_max() == 0u8)
    assert(Simd[u32, 4].splat(0x0403_0201u32).bitcast[u8]().get(0) == 1u8)
    assert(Simd[u16, 8].splat(0x8000u16).mul_high(Simd[u16, 8].splat(2u16)).get(0) == 1u16)
    assert(Simd[i16, 8].splat(3i16).mul_add_pairs(Simd[i16, 8].splat(4i16)).get(0) == 24i32)
    assert(Simd[u8, 16].splat(255u8).saturating_mul_add_pairs(Simd[i8, 16].splat(127i8)).get(0) == 32767i16)
    assert(Simd[u8, 16].splat(250u8).saturating_add(Simd[u8, 16].splat(20u8)).get(0) == 255u8)
    assert(Simd[u8, 16].splat(5u8).saturating_sub(Simd[u8, 16].splat(20u8)).get(0) == 0u8)
}
```
