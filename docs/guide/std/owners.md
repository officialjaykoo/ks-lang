# Owners and memory

See [rc](../rc.md), [regions](../regions.md), [pools](../pools.md).

```text
Box[T]  // one value on the heap
    new(move val: T) -> Box[T]  // [A] one value on the heap
    value(self) -> let T  // the value in place, to read
    value_mut(inout self) -> inout T  // the value in place: `b.value_mut() += 1`
    get(self) -> lent T  // the value
    set(inout self, move val: T)  // replaces it
    into_inner(move self) -> T  // takes it out
    is Copyable, Show, Debug
Rc[T]  // several owners in one thread
    new(move val: T) -> Rc[T]  // [A] a value with several owners in one thread
    clone(self) -> Rc[T]  // one more owner; `copy()` is the same
    downgrade(self) -> RcWeak[T]  // a pointer that does not keep it alive
    ptr_eq(self, other: Rc[T]) -> bool  // the same allocation
Arc[T]  // several owners in several threads
    new(move val: T) -> Arc[T]  // [A] a value with several owners in several threads
    clone(self) -> Arc[T]  // one more owner; `copy()` is the same
    downgrade(self) -> ArcWeak[T]  // a pointer that does not keep it alive
    ptr_eq(self, other: Arc[T]) -> bool  // the same allocation
Rc[T], Arc[T]
    get(self) -> lent T  // the value, to read
    strong_count(self) -> usize  // owners
    weak_count(self) -> usize  // weak pointers
    is Copyable
RcWeak[T]  // a pointer that does not keep an `Rc` alive
    new() -> RcWeak[T]  // points to nothing
    clone(self) -> RcWeak[T]  // one more
    upgrade(self) -> Option[Rc[T]]  // `None` if the value is gone
ArcWeak[T]  // the same for `Arc`
    new() -> ArcWeak[T]  // points to nothing
    clone(self) -> ArcWeak[T]  // one more
    upgrade(self) -> Option[Arc[T]]  // `None` if the value is gone
RcWeak[T], ArcWeak[T]
    strong_count(self) -> usize  // owners
    weak_count(self) -> usize  // weak pointers
    is Copyable
built in: Rc[T], Arc[T]
    with_ref(self, f: fn(T) -> R) -> R  // reads the value in place
    get_mut(inout self, f: fn(inout T) -> R) -> Option[R]  // changes it if there is no other owner
    make_mut(inout self, f: fn(inout T) -> R) -> R  // changes it, or [A] a copy if there is another owner
Region  // memory that is freed at once
    alloc[T](inout self, move val: T) -> RegionBox[T]  // [G] in the region
    alloc_id[T](inout self, move val: T) -> RegionId[T]  // [G] the same, with a handle that values in the region can hold
    alloc_slice[T: Copyable](inout self, len: usize, fill: T) -> SliceMut[T]  // [G] `len` elements
    get[T: Copyable](self, id: RegionId[T]) -> T  // a copy
    set[T](inout self, id: RegionId[T], move val: T)  // replaces it
    chunk_count(self) -> usize  // allocations it has made
    bytes_used(self) -> usize  // bytes given out
RegionBox[T]  // a value in a region
    value(self) -> let T  // the value in place, to read
    value_mut(inout self) -> inout T  // the value in place
    get(self) -> lent T  // the value
    set(inout self, move val: T)  // replaces it
    as_ptr(self) -> *T  // for `unsafe` code
RegionId[T]  // a small handle of a value in a region
    invalid() -> RegionId[T]  // points to nothing
    is_valid(self) -> bool  // not `invalid()`
    is Copyable, Eq
Pool[T]  // values with handles
    new() -> Pool[T]  // empty
    with_capacity(cap: usize) -> Pool[T]  // [A] room for that many
    len(self) -> usize  // the values in it
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // slots
    insert(inout self, move val: T) -> Handle[T]  // [G] adds a value; uses free slots again
    get(self, h: Handle[T]) -> Option[lent T]  // `None` if it was removed
    set(inout self, h: Handle[T], move val: T) -> bool  // `false` if it was removed
    is_alive(self, h: Handle[T]) -> bool  // it was not removed
    remove(inout self, h: Handle[T]) -> Option[T]  // takes it out
built in: Pool[T]
    with_mut(inout self, h: Handle[T], f: fn(inout T) -> R) -> Option[R]  // changes a value in place; `with_ref` reads it
Handle[T]  // a value in a pool
    invalid() -> Handle[T]  // points to nothing
    index(self) -> u32  // its slot
    generation(self) -> u32  // tells it from older handles of the same slot
    is Copyable, Eq, Hash
```

```ks
use std.mem.Pool
use std.rc.Rc
@test
fn test_owners() {
    var a = Rc.new(1)
    assert(a.get_mut(fn(inout x) { x += 1 }).is_some())
    a.make_mut(fn(inout x) { x += 1 })
    assert(a.with_ref(fn(x) => x) == 3)
    var pool = Pool[i64].new()
    let h = pool.insert(4)
    let _ = pool.with_mut(h, fn(inout x) { x += 1 })
    assert(pool.get(h).unwrap() == 5)
}
```
