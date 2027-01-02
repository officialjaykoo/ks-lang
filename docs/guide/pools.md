# Pools

`Pool[T]` and `Handle[T]`: nodes that point to each other.

`insert` returns a small handle, which can be copied and stored. The slot of a removed value is used again without an allocation. An old handle to it is noticed: `get` returns `None`. The results of `set`, `remove` and `with_mut` say so too and must be used (`E0049`), or ignored with `let _ =`. All methods: [`Pool`](std/owners.md).

```pado
use std.mem.Handle
use std.mem.Pool
type Node {
    value: i64,
    next: Option[Handle[Node]],
}

fn main() {
    var pool = Pool[Node].with_capacity(64usize)
    let a = pool.insert(Node(value: 10, next: None))
    let b = pool.insert(Node(value: 20, next: Some(a)))

    let _ = pool.with_mut(b, fn(inout n) {
        n.value = 25
    })
    let v = pool.with_ref(b, fn(n) -> i64 { n.value }).unwrap()
    assert(v == 25)

    // Remove `a` and reuse its slot; stale `a` is detected safely.
    let _ = pool.remove(a)
    assert(!pool.is_alive(a))
    assert(pool.with_ref(a, fn(n) -> i64 { n.value }).is_none())

    let c = pool.insert(Node(value: 99, next: None))
    assert(pool.is_alive(c))
    assert(!pool.is_alive(a))
}
```

<!-- also: pool, handle, graph, tree, slab, node, linked-list -->
