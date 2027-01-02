# One list for each field

`@soa`: a loop over many structs that reads few of their fields.

With `@soa` in front of a `type`, a `List` of it keeps each field in memory of its own. The code stays the same: `ps[i].x`, `for p in ps`, `ps.push(...)`. A loop then loads only the fields that it uses, and vector instructions can take several elements at once.

- **Use it** for thousands of elements and loops from start to end: particles, columns of a table, records of which one field is summed.
- **Not** if you read whole elements at places that are data: each field is a cache miss of its own.
- **Measured**, 1,000,000 elements with 8 fields, against the same code without `@soa`: `advance` **2.1x**, `total_mass` **6.3x**; reading 7 fields of a random element **0.2x**.

```pado
@soa
type Particle { x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, mass: f64, kind: u32 }

fn advance(inout ps: List[Particle], dt: f64) {
    for i in 0..ps.len() {
        ps[i].x += ps[i].vx * dt
        ps[i].y += ps[i].vy * dt
        ps[i].z += ps[i].vz * dt
    }
}

fn total_mass(ps: List[Particle]) -> f64 {
    var sum = 0.0
    for p in ps {
        sum += p.mass
    }
    sum
}

@test
fn test_particles() {
    var ps = List[Particle].with_capacity(10)
    for i in 0..10 {
        ps.push(Particle(x: i.to_f64(), y: 0.0, z: 1.0, vx: 2.0, vy: 0.5, vz: 0.0, mass: 1.5, kind: 0))
    }
    advance(&ps, 0.5)
    assert(ps[checked 3].x == 4.0 && ps[checked 3].y == 0.25)
    assert(total_mass(ps) == 15.0)
}
```

There is no `Slice` of such a list, so `as_slice()`, `ps[..]` and `chunks_mut` are out ([E0037](../errors/E0037.md)): pass `ps: List[Particle]` or `inout ps: List[Particle]`. For your own vector code (`pado doc simd`), write one `List[f64]` for each field instead.

<!-- also: struct-of-arrays, aos, data-oriented, columns, cache -->
