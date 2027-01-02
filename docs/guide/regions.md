# Regions

`region r { ... }`: many small values, freed at once.

All that is allocated in `r` is freed at the end of the block.

- `r.alloc(x)` gives a `RegionBox`.
- `r.alloc_id(x)` gives a `RegionId`, a small handle that other values in the region can hold, as in a tree. Read it with `r.get(id)`.
- `r.alloc_slice(len, fill)` gives a `SliceMut`.

```pado
@test
fn region_bump_example() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    let total = region r {
        var sum = 0i64
        for i in 0..500 {
            var b = r.alloc(i)
            b.with_mut(fn(inout x) { x = x * 2 })
            sum = sum + b.with_ref(fn(x) { x })
        }
        var buf = r.alloc_slice(64usize, 1i64)
        buf[checked 0] = 10
        assert(r.chunk_count() >= 1usize && r.chunk_count() <= 6usize)
        assert(alloc_count() - a0 <= r.chunk_count() + 2usize)
        sum + buf[0]
    }

    assert(dealloc_count() - d0 == alloc_count() - a0)
    assert(total == 249510)
}
```

A whole tree, and what it saves: [trees](trees.md).

Errors with E0035:

1. Nothing in the region can leave it: not returned, not put in a variable from outside.
2. Values with a `Drop`, such as `String` or `List`, cannot be in a region. Use a pool: [pools](pools.md).

Other threads cannot use the region (E0033), but `par for` can read a `Slice` from it:

```pado
fn main() {
    let sum = region r {
        var buf = r.alloc_slice(100usize, 0i64)
        for i in 0usize..100usize {
            buf[checked i] = i.wrapping_to_i64() + 1
        }
        let ro = buf.as_slice()
        par for i in 0usize..ro.len() reduce(+: 0i64) {
            ro[i]
        }
    }
    assert(sum == 5050)
}
```

<!-- also: region, arena, bump -->
