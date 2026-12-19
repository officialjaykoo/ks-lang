# Chapter 20: Reference Counting (`Rc`, `Arc`, and Weak Pointers)

When a value needs multiple owners and cannot be structured as a single-owner tree, KS-Lang provides two reference-counted smart pointers with copy-on-write mutation:

- `Rc[T]` / `RcWeak[T]`: single-threaded shared ownership (non-atomic counts; **not** `Sendable` or `Sync`, rejected across threads and `par for` with `E0033`/`E0034`).
- `Arc[T]` / `ArcWeak[T]`: thread-safe shared ownership (atomic counts using `Relaxed` increment, `Release` decrement, `Acquire` fence before drop, and abort on count overflow; `Sendable + Sync` iff `T` is `Sendable + Sync`).

**Note on cycles:** Strong reference cycles (`Rc` or `Arc` pointing to each other) leak memory because their strong counts never reach zero. Break cycles with `RcWeak[T]` / `ArcWeak[T]`.

## `Rc[T]`, `RcWeak[T]`, and Copy-on-Write (`get_mut` / `make_mut`)

Cloning an `Rc[T]` (`r.clone()` or `r.copy()`) bumps the strong count in $O(1)$. Use `.with_ref(fn(x) -> R)` for zero-copy shared read access, `.get_mut(fn(inout x) -> R) -> Option[R]` for in-place mutation only when unique (`strong == 1 && weak == 0`), and `.make_mut(fn(inout x) -> R) -> R` for copy-on-write mutation (in place when unique, cloning `T` only when shared).

```ks
fn main() {
    let mut a = Rc.new(List[i64].new());
    assert(a.strong_count() == 1usize);

    // Unique: `get_mut` succeeds and mutates in place.
    let ok = a.get_mut(fn(inout xs) {
        xs.push(10);
        xs.push(20)
    });
    assert(ok.is_some());

    // Shared: `get_mut` returns None; `make_mut` clones on write and detaches.
    let mut b = a.clone();
    assert(a.ptr_eq(b));
    assert(b.get_mut(fn(inout xs) { xs.push(99) }).is_none());

    b.make_mut(fn(inout xs) {
        xs.push(30)
    });
    assert(!a.ptr_eq(b));
    assert(a.with_ref(fn(xs) => xs.len()) == 2usize);
    assert(b.with_ref(fn(xs) => xs.len()) == 3usize);

    // Weak pointers do not keep the value alive.
    let mut w = RcWeak[i64].new();
    {
        let tmp = Rc.new(42);
        w = tmp.downgrade();
        assert(w.upgrade().unwrap().get() == 42)
    }
    assert(w.strong_count() == 0usize);
    assert(w.upgrade().is_none())
}
```

## Thread-Safe Sharing with `Arc[T]` and `Mutex[T]`

`Arc[T]` can be cloned and moved into `thread_spawn` workers whenever `T` is `Sendable + Sync`. Combine `Arc[Mutex[T]]` or `Arc[Atomic*]` for shared mutable state across threads:

```ks
fn main() {
    let counter = Arc.new(Mutex.new(0i64));
    let w = counter.downgrade();

    let a1 = counter.clone();
    let a2 = counter.clone();
    let h1 = thread_spawn(fn[move a1]() {
        for _ in 0..500 {
            a1.with_ref(fn(mu) {
                let mut g = mu.lock();
                g.with_mut(fn(inout v) { v += 1; })
            })
        }
    });
    let h2 = thread_spawn(fn[move a2]() {
        for _ in 0..500 {
            a2.with_ref(fn(mu) {
                let mut g = mu.lock();
                g.with_mut(fn(inout v) { v += 1; })
            })
        }
    });

    h1.join();
    h2.join();
    assert(w.upgrade().is_some());
    assert(counter.with_ref(fn(mu) => mu.lock().get()) == 1000)
}
```
