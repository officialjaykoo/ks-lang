# Find the first one

Search with vectors and stop early: 8x to 11x a loop with an `if`.

The compiler does not vectorize a loop that can stop at any element. Compare 32 elements, ask once with `any()`, and look for the place only then.

- **First look in std:** `text.find("x")` and `bytes.find_byte(10)` do this already.
- **Use it** if the place is usually more than about 32 elements away.
- **Not** for short lists: with 16 elements it is slower than the plain loop, **0.8x**.
- **Measured** over 100 and 10,000 elements: `common` **9.5x** and **11x**, `first_above` **8.3x** and **10x**.

```ks
// Where two texts differ first, or the length of the shorter one.
fn common(a: Slice[u8], b: Slice[u8]) -> usize {
    let n = if a.len() < b.len() { a.len() } else { b.len() }
    var i = 0usize
    while i + 32 <= n {
        let other = Simd[u8, 32].load(a, i) != Simd[u8, 32].load(b, i)
        if other.any() {
            return i + other.to_bitmask().trailing_zeros().to_usize()
        }
        i += 32
    }
    while i < n && a[i] == b[i] {
        i += 1
    }
    i
}

// The first number above `top`. Four vectors for each branch.
fn first_above(xs: Slice[i32], top: i32) -> Option[usize] {
    let n = xs.len()
    let limit = Simd[i32, 8].splat(top)
    var i = 0usize
    while i + 32 <= n {
        let m0 = Simd[i32, 8].load(xs, i) > limit
        let m1 = Simd[i32, 8].load(xs, i + 8) > limit
        let m2 = Simd[i32, 8].load(xs, i + 16) > limit
        let m3 = Simd[i32, 8].load(xs, i + 24) > limit
        if (m0 | m1 | m2 | m3).any() {
            break
        }
        i += 32
    }
    while i < n {
        if xs[i] > top {
            return Some(i)
        }
        i += 1
    }
    None
}

@test
fn test_first() {
    let a = List[u8].filled(100, 7u8)
    var b = a.copy()
    assert(common(a[..], b[..]) == 100)
    b[checked 40] = 8u8
    assert(common(a[..], b[..]) == 40 && common(a[..], b[checked ..39]) == 39)
    var xs = List[i32].filled(90, 3)
    assert(first_above(xs[..], 3).is_none())
    xs[checked 50] = 4
    assert(first_above(xs[..], 3).unwrap() == 50)
}
```

`to_bitmask()` has the first lane in its lowest bit, so `trailing_zeros()` is the first that is true. All of them, one after the other: `while bits != 0 { ...; bits = bits & (bits - 1) }`.

<!-- also: search, position, memchr, mismatch, early-exit -->
