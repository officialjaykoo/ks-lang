# Regions (`region r { ... }`) and Generational Pools (`Pool[T]`)

When a program allocates many temporary objects (AST nodes, scratch buffers, per-frame data) or many same-size graph/tree nodes with cyclic references, per-object `malloc`/`free` is slow. KS-Lang provides two safe, zero-overhead alternatives:

- **`region r { ... }`** — a lexical bump-allocation arena that frees all chunks in bulk when the block exits.
- **`Pool[T]`** — a typed generational slab allocator with $O(1)$ `insert`/`remove`/lookup, slot reuse, and safe stale-handle detection via `Handle[T]`.

Both go through `__ks_alloc` in doubling chunks (512 B initial chunk for `Region`; 64-slot initial slab for `Pool`). In `ksc test` or with `--count-allocs`, you can observe global allocation counts with `alloc_count()` and `dealloc_count()` (in normal builds they are zero-cost and return `0`).

## Bump Allocation with `region r { ... }`

A `region r { ... }` block binds a local `var r: Region`. Call `r.alloc(val)` to bump-allocate a single value (`RegionBox[T]`), `r.alloc_id(val)` to allocate a `Copyable` direct-address handle (`RegionId[T]`, `0` = invalid, read/written via `r.get(id)` / `r.set(id, val)` with no chunk lookup or bounds check — ideal for recursive trees/graphs), or `r.alloc_slice(len, fill)` to allocate a contiguous `SliceMut[T]`. Plain values (like `i64` or structs with no views) can be returned from the region block; all chunk memory is freed in bulk on exit.

```ks
@test
fn region_bump_example() {
    let a0 = alloc_count();
    let d0 = dealloc_count();

    let total = region r {
        let mut sum = 0i64;
        for i in 0..500 {
            let mut b = r.alloc(i);
            b.with_mut(fn(inout x) { x = x * 2; });
            sum = sum + b.with_ref(fn(x) { x });
        }
        let mut buf = r.alloc_slice(64usize, 1i64);
        buf[0] = 10;
        assert(r.chunk_count() >= 1usize && r.chunk_count() <= 6usize);
        assert(alloc_count() - a0 <= r.chunk_count() + 2usize);
        sum + buf[0]
    };

    assert(dealloc_count() - d0 == alloc_count() - a0);
    assert(total == 249510)
}
```

### Static Safety Rules (`E0035`)

1. **No escape**: Any `RegionBox[T]`, `RegionId[T]`, `Slice[T]`, `SliceMut[T]`, or raw pointer derived from `r` cannot be returned from the `region` block, assigned to an outer `var`, returned via `return`, or captured by a `thread_scope`/`task_group` declared outside `r` (`E0035`).
2. **No per-object `Drop`**: Regions bulk-free memory without running per-object destructors. Allocating a type with non-trivial `Drop` (such as `String` or `List[T]`) in a region is rejected at compile time with `E0035`. Use `Pool[T]` when elements need `Drop`.
3. **Parallel reads**: `Region`, `RegionBox[T]`, and `RegionId[T]` are non-`Sendable`/`Sync` (`E0033`), so they cannot be sent to another thread. However, a read-only `Slice[T]` produced via `buf.as_slice()` can be read safely inside a `par for` or `thread_scope` nested inside `region r { ... }`, because fork-join finishes before `r` exits:

```ks
fn main() {
    let sum = region r {
        let mut buf = r.alloc_slice(100usize, 0i64);
        for i in 0usize..100usize {
            buf[i] = i.to_i64() + 1;
        }
        let ro = buf.as_slice();
        par for i in 0usize..ro.len() reduce(+: 0i64) {
            ro[i]
        }
    };
    assert(sum == 5050)
}
```

## Typed Generational Slabs with `Pool[T]`

`Pool[T]` stores values of type `T` in flat, doubling slabs (Structure-of-Arrays: a metadata slab of `{gen, occupied, next_free}` plus a data slab of `T`). `insert` returns a small `Copyable` `Handle[T]` (`idx: u32, gen: u32`).

- `remove(h)` drops the element (or returns `Some(val)`), pushes the slot onto an $O(1)$ intrusive free-list, and increments the slot's generation counter (skipping `0`).
- Reusing a freed slot costs zero heap allocations, and any old handle pointing to that slot is safely rejected (`is_alive` returns `false`; `get`/`remove`/`with_ref`/`with_mut` return `None`).
- When a `Pool[T]` is dropped, every live element's `Drop.drop` runs exactly once.

```ks
type Node {
    value: i64,
    next: Option[Handle[Node]],
}

fn main() {
    let mut pool = Pool[Node].with_capacity(64usize);
    let a = pool.insert(Node(value: 10, next: None));
    let b = pool.insert(Node(value: 20, next: Some(a)));

    let _ = pool.with_mut(b, fn(inout n) {
        n.value = 25;
    });
    let v = pool.with_ref(b, fn(n) -> i64 { n.value }).unwrap();
    assert(v == 25);

    // Remove `a` and reuse its slot; stale `a` is detected safely.
    let _ = pool.remove(a);
    assert(!pool.is_alive(a));
    assert(pool.with_ref(a, fn(n) -> i64 { n.value }).is_none());

    let c = pool.insert(Node(value: 99, next: None));
    assert(pool.is_alive(c));
    assert(!pool.is_alive(a))
}
```
