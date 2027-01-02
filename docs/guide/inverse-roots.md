# Divide by a root

`approx_recip_sqrt` and `approx_recip`: 2.7x if 10 digits are enough.

Division and square root are the slowest instructions for floats. Where 10 correct digits are enough, an estimate and one correction are faster.

- **Use it** in the inner loop of distances, forces, and vectors of length 1.
- **Not** for money, for results that have to match other programs to the last digit, or for numbers that can be 0 or outside of the range of `f32` (1.2e-38 to 3.4e38): the result means nothing then. Add a small number, as `soft` does.
- **Measured**, 1,000 bodies: **2.7x** the same loop with `sqrt()` and `/`. `@fast_math` alone gives nothing here: the time is in the root.

```pado
// The pull of all bodies on one at (x, y, z), without its direction: the sum of mass / distance.
fn potential(xs: Slice[f64], ys: Slice[f64], zs: Slice[f64], mass: Slice[f64], x: f64, y: f64, z: f64) -> f64 {
    let n = xs.len()
    assert(ys.len() == n && zs.len() == n && mass.len() == n)
    let (px, py, pz) = (Simd[f64, 4].splat(x), Simd[f64, 4].splat(y), Simd[f64, 4].splat(z))
    // Never 0, so that `approx_recip_sqrt` has a number that it can take.
    let soft = Simd[f64, 4].splat(1e-6)
    var acc = Simd[f64, 4].splat(0.0)
    var i = 0usize
    while i + 4 <= n {
        let dx = Simd[f64, 4].load(xs, i) - px
        let dy = Simd[f64, 4].load(ys, i) - py
        let dz = Simd[f64, 4].load(zs, i) - pz
        let d2 = dx.mul_add(dx, dy.mul_add(dy, dz.mul_add(dz, soft)))
        acc = Simd[f64, 4].load(mass, i).mul_add(d2.approx_recip_sqrt(), acc)
        i += 4
    }
    var sum = acc.sum()
    while i < n {
        let (dx, dy, dz) = (xs[i] - x, ys[i] - y, zs[i] - z)
        sum += mass[i] / sqrt(dx * dx + dy * dy + dz * dz + 1e-6)
        i += 1
    }
    sum
}

@test
fn test_potential() {
    let xs = List[f64].filled(9, 3.0)
    let ys = List[f64].filled(9, 4.0)
    let zs = List[f64].filled(9, 0.0)
    let mass = List[f64].filled(9, 5.0)
    let p = potential(xs[..], ys[..], zs[..], mass[..], 0.0, 0.0, 0.0)
    assert(p > 8.99999 && p < 9.00001)
}
```

`approx_recip()` is `1 / x` in the same way. To divide many numbers by the same one, `let inv = 1.0 / d` once and `x * inv` is enough.

<!-- also: rsqrt, reciprocal, nbody, normalize, gravity, distance -->
