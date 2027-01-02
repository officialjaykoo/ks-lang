# Writing your own lock

`UnsafeCell` and `unsafe impl Sync`.

A type is `Sendable` or `Sync` if all its fields are. Pointers and `UnsafeCell[T]`, the only type that may change behind a shared reference, are not. A type that takes care of this itself says so with `unsafe impl`. The compiler checks the bounds (`T: Sendable` here), but not the claim.

```pado
use std.cell.UnsafeCell
use std.sync.AtomicBool
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
type SpinLock[T] {
    held: AtomicBool,
    data: UnsafeCell[T],
}

unsafe impl[T: Sendable] Sync for SpinLock[T] {}

impl[T] SpinLock[T] {
    fn new(move val: T) -> SpinLock[T] {
        SpinLock[T](held: AtomicBool.new(false), data: UnsafeCell[T].new(move val))
    }

    fn update(self, f: fn(T) -> T) {
        while self.held.swap(true, Ordering.Acquire) {}
        unsafe {
            let p = self.data.get()
            p.write(f(p.read()))
        }
        self.held.store(false, Ordering.Release)
    }
}

fn main() {
    let l = SpinLock[i64].new(0)
    thread_scope(fn(s: ThreadScope) {
        for _ in 0..4 {
            s.spawn(fn() {
                for _ in 0..1000 { l.update(fn(x) => x + 1) }
            })
        }
    })
    l.update(fn(x) {
        assert(x == 4000)
        x
    })
}
```

<!-- also: spinlock, lock-free, unsafecell -->
