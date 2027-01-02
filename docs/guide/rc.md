# Several owners

`Rc` and `Arc`, weak pointers, copy on write.

`Rc[T]` is for one thread, `Arc[T]` for several. `clone()` only counts. All methods: [`Rc`](std/owners.md), [`Arc`](std/owners.md).

- To change the value: `get_mut` works for a single owner without weak pointers, `make_mut` makes a copy if there are others.
- Owners that point to each other are never freed: use a weak pointer in one direction. For graphs, a pool is simpler: [pools](pools.md).

```pado
use std.rc.Rc
use std.rc.RcWeak
fn main() {
    var a = Rc.new(List[i64].new())
    assert(a.strong_count() == 1usize)

    // Unique: `get_mut` succeeds and mutates in place.
    let ok = a.get_mut(fn(inout xs) {
        xs.push(10)
        xs.push(20)
    })
    assert(ok.is_some())

    // Shared: `get_mut` returns None; `make_mut` clones on write and detaches.
    var b = a.clone()
    assert(a.ptr_eq(b))
    assert(b.get_mut(fn(inout xs) { xs.push(99) }).is_none())

    b.make_mut(fn(inout xs) {
        xs.push(30)
    })
    assert(!a.ptr_eq(b))
    assert(a.with_ref(fn(xs) => xs.len()) == 2usize)
    assert(b.with_ref(fn(xs) => xs.len()) == 3usize)

    // Weak pointers do not keep the value alive.
    var w = RcWeak[i64].new()
    {
        let tmp = Rc.new(42)
        w = tmp.downgrade()
        assert(w.upgrade().unwrap().get() == 42)
    }
    assert(w.strong_count() == 0usize)
    assert(w.upgrade().is_none())
}
```

Shared by threads, with a lock to change it:

```pado
use std.sync.Arc
use std.sync.Mutex
use std.thread.thread_spawn
fn main() {
    let counter = Arc.new(Mutex.new(0i64))
    let w = counter.downgrade()

    let a1 = counter.clone()
    let a2 = counter.clone()
    let h1 = thread_spawn(fn[move a1]() {
        for _ in 0..500 {
            a1.with_ref(fn(mu) {
                var g = mu.lock()
                g.value_mut() += 1
            })
        }
    })
    let h2 = thread_spawn(fn[move a2]() {
        for _ in 0..500 {
            a2.with_ref(fn(mu) {
                var g = mu.lock()
                g.value_mut() += 1
            })
        }
    })

    h1.join()
    h2.join()
    assert(w.upgrade().is_some())
    assert(counter.with_ref(fn(mu) => mu.lock().value()) == 1000)
}
```

<!-- also: shared, refcount, weak, reference-counting -->
