//! What may not go everywhere: `Io`, locks, addresses, regions and `unsafe`.

use super::check_cases;

/// `io: Io` parameters, and E0042.
#[test]
fn only_main_and_tests_make_an_io() {
    check_cases(
        r##"
=== io1 | hi,3,x,5,yo,m,d
trait Shape { fn draw(self, io: Io) }
type Sq { n: i64 }
impl Shape for Sq { fn draw(self, io: Io) { io.println(f"{self.n}") } }
impl Sq {
    fn say(self, io: Io, s: Str) { io.println(s) }
    fn make(io: Io) -> Sq { io.println("m")
        Sq(n: 1) }
    fn gen[T: Copy](self, io: Io, x: T) -> T { x }
}
fn hi(io: Io) { io.println("hi") }
fn two[T: Show](io: Io, x: T, io2: Io) { io2.println(f"{x}") }
fn old[I: Io](io: I) { io.println("yo") }
fn deep(io: Io) { io.println("d") }
fn pass(io: Io) { deep(io) }
fn main() {
    let io = BlockingIo.new()
    hi(io)
    let s = Sq(n: 3)
    s.draw(io)
    s.say(io, "x")
    two[i64](io, 5, io)
    old(io)
    let q = Sq.make(io)
    assert(q.gen[i64](io, 4) == 4)
    assert(q.gen(io, 4) == 4)
    pass(io)
}
=== io_cnt | E0006
fn hi(io: Io) { io.println("hi") }
fn main() { hi() }
=== io_bad | E0015
fn hi(io: Io) { io.println("hi") }
fn main() { hi(3) }
=== io_helper | E0042
fn hi() { let io = BlockingIo.new()
    io.println("hi") }
fn main() { hi() }
=== io_method | E0042
type A { n: i64 }
impl A { fn main(self) { let io = BlockingIo.new() } }
fn main() { let a = A(n: 1)
    a.main() }
=== io_closure | c
fn main() { let f = fn() { let io = BlockingIo.new()
        io.println("c") }
    f() }
=== io_const | E0042
comptime let X = BlockingIo.new()
fn main() { let a = X }
=== io_own | 3
trait Io { fn n(self) -> i64 }
type A { n: i64 }
impl Io for A { fn n(self) -> i64 { self.n } }
fn f[I: Io](x: I) -> i64 { x.n() }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{f(A(n: 3))}") }
=== io_struct | E0021
fn hi() { let io = BlockingIo(_tag: 0u8)
    io.println("hi") }
fn main() { hi() }
"##,
    );
}

/// An integer that holds an address may not go to another thread.
#[test]
fn an_address_does_not_cross_threads() {
    check_cases(
        r##"
=== addr_spawn | E0033
use std.thread.thread_spawn
fn main() {
    var x = 1
    let a = ptr_of(&x).addr()
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== addr_scope | E0033
use std.thread.thread_scope
fn main() {
    var x = 1
    let a = ptr_of(&x).addr() + 8usize
    thread_scope(fn(s) { s.spawn(fn() { let b = a }) })
}
=== addr_struct | E0033
use std.thread.thread_scope
type W { a: usize, n: i64 }
fn main() {
    var x = 1
    let w = W(a: ptr_of(&x).addr(), n: 1)
    thread_scope(fn(s) { s.spawn(fn() { let b = w.a }) })
}
=== addr_par | E0034
fn main() {
    var x = 1
    var a = 0usize
    a = ptr_of(&x).addr()
    par for i in 0..10 { let b = a }
}
=== addr_group | E0033
fn main() {
    var x = 1
    let a = ptr_of(&x).addr()
    task_group g { g.start(fn() { let b = a }) }
}
=== addr_ok | 1
use std.thread.thread_spawn
type W { a: usize }
unsafe impl Sendable for W {}
unsafe impl Sync for W {}
fn main() {
    let io = BlockingIo.new()
    var x = 1
    var y = 2
    let w = W(a: ptr_of(&x).addr())
    let off = ptr_of(&x).addr() % 64usize
    let d = ptr_of(&x).addr() - ptr_of(&y).addr()
    let eq = ptr_of(&x).addr() == ptr_of(&y).addr()
    let h = thread_spawn(fn[move w, move off, move d, move eq]() -> usize => w.a * 0usize + off * 0usize + 1usize)
    io.println(f"{h.join()}")
}
"##,
    );
}

/// An `unsafe fn` method needs `unsafe` like any other `unsafe fn`.
#[test]
fn unsafe_methods_need_unsafe() {
    check_cases(
        r##"
=== um_ok | 1,2,3,ok
type P { n: i64 }
impl P {
    unsafe fn make(n: i64) -> P { P(n: n) }
    unsafe fn get(self) -> i64 { self.n }
    unsafe fn twice(self) -> i64 { self.get() * 2 }
    fn safe(self) -> i64 { unsafe { self.get() } }
}
type G[T] { v: T }
impl[T: Copyable] G[T] { unsafe fn get(self) -> T { self.v.copy() } }
fn main() {
    let io = BlockingIo.new()
    let p = unsafe { P.make(1) }
    io.println(f"{p.safe()}")
    io.println(f"{unsafe { p.twice() }}")
    let g = G(v: 3)
    io.println(f"{unsafe { g.get() }}")
    io.println(unsafe { Str.from_utf8_unchecked("ok".as_bytes()) })
}
=== um_static | E0031
type P { n: i64 }
impl P { unsafe fn make(n: i64) -> P { P(n: n) } }
fn main() { let p = P.make(1) }
=== um_instance | E0031
type P { n: i64 }
impl P { unsafe fn get(self) -> i64 { self.n } }
fn main() { let n = P(n: 1).get() }
=== um_generic | E0031
type G[T] { v: T }
impl[T: Copyable] G[T] { unsafe fn get(self) -> T { self.v.copy() } }
fn main() { let n = G(v: 3).get() }
=== um_std | E0031
fn main() { let s = Str.from_utf8_unchecked("ok".as_bytes()) }
=== um_closure | E0031
type P { n: i64 }
impl P { unsafe fn get(self) -> i64 { self.n } }
fn main() { let p = P(n: 1)
    let f = fn() => p.get()
    f() }
=== um_trait | E0031
trait T { fn get(self) -> i64 }
type P { n: i64 }
impl T for P { unsafe fn get(self) -> i64 { self.n } }
fn main() { let n = P(n: 1).get() }
"##,
    );
}

/// No `Mutex` or `RwLock` stays locked during a call that gets an `Io` (E0043).
#[test]
fn no_lock_is_held_during_an_io_call() {
    check_cases(
        r##"
=== mx_ok | 2,3,4,free,5,w,6,7
use std.sync.Mutex
type Log[I: Io] { io: I }
fn say(io: Io, n: i64) { io.println(f"{n}") }
fn add(m: Mutex[i64], n: i64) -> i64 { let g = m.lock()
    g.value() + n }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let n = {
        var g = m.lock()
        g.value_mut() += 1
        g.value()
    }
    say(io, n)
    let a = m.lock().value() + 1
    io.println(f"{a}")
    io.println(f"{add(m, 2)}")
    match m.try_lock() {
        Some(_) => {},
        None => io.println("busy"),
    }
    io.println("free")
    let five = {
        let g = m.lock()
        g.value() + 3
    }
    io.println(f"{five}")
    while m.lock().value() == 2 {
        io.println("w")
        var w = m.lock()
        w.value_mut() = 3
    }
    let f = {
        let h = m.lock()
        fn[move io]() => io.println("6")
    }
    f()
    let log = Log(io: io)
    log.io.println("7")
}
=== mx_named | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let g = m.lock()
    io.println("x")
    let n = g.value()
}
=== mx_unused | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let g = m.lock()
    io.println("x")
}
=== mx_temp | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    io.println(f"{m.lock().value()}")
}
=== mx_helper | E0043
use std.sync.Mutex
fn say(io: Io, n: i64) { io.println(f"{n}") }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let g = m.lock()
    say(io, g.value())
}
=== mx_field | E0043
use std.sync.Mutex
type Log[I: Io] { io: I }
impl[I: Io] Log[I] { fn say(self) { self.io.println("x") } }
fn main() {
    let log = Log(io: BlockingIo.new())
    let m = Mutex.new(1)
    let g = m.lock()
    log.say()
}
=== mx_try | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    match m.try_lock() {
        Some(g) => io.println("x"),
        None => {},
    }
}
=== mx_if | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    if m.lock().value() == 1 { io.println("x") }
}
=== mx_closure | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let f = fn() { let g = m.lock()
        io.println("x") }
    f()
}
=== mx_called | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let f = fn() => io.println("x")
    let g = m.lock()
    f()
}
=== mx_param | E0043
use std.sync.Mutex
use std.sync.MutexGuard
fn say(io: Io, g: MutexGuard[i64]) { io.println("x") }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    say(io, m.lock())
}
=== mx_tuple | E0043
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let t = (m.lock(), 1)
    io.println("x")
}
=== rw_ok | 1,2,3,4
use std.sync.RwLock
fn get(l: RwLock[i64]) -> i64 { let g = l.read()
    g.value() }
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    io.println(f"{get(l)}")
    let n = {
        var g = l.write()
        g.value_mut() += 1
        g.value()
    }
    io.println(f"{n}")
    let m = l.read().value() + 1
    io.println(f"{m}")
    {
        var g = l.write()
        g.value_mut() = 4
    }
    io.println(f"{get(l)}")
}
=== rw_read | E0043
use std.sync.RwLock
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    let g = l.read()
    io.println("x")
}
=== rw_write | E0043
use std.sync.RwLock
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    var g = l.write()
    io.println("x")
}
=== rw_temp | E0043
use std.sync.RwLock
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    io.println(f"{l.read().value()}")
}
=== rw_tuple | E0043
use std.sync.RwLock
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    let t = (l.read(), 1)
    io.println("x")
}
=== rw_for | E0043
use std.sync.RwLock
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new([1, 2])
    for x in l.read().value()[..] { io.println(f"{x}") }
}
=== rw_param | E0043
use std.sync.RwLock
use std.sync.RwLockWriteGuard
fn say(io: Io, g: RwLockWriteGuard[i64]) { io.println("x") }
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    say(io, l.write())
}
"##,
    );
}

/// Nothing that may point into a `region` leaves it: not through closures, containers, calls or cells.
#[test]
fn region_values_do_not_escape() {
    check_cases(
        r##"
=== rg_box_fn | E0035
fn main() {
    let f: Box[fn() -> i64] = region r {
        let p = r.alloc(42i64).as_ptr()
        Box.new(fn[move p]() -> i64 { unsafe { p.read() } })
    }
    BlockingIo.new().println(f"{f()}")
}
=== rg_push_ptr | E0035
fn main() {
    var ps = List[*i64].new()
    region r {
        let b = r.alloc(42i64)
        ps.push(b.as_ptr())
    }
}
=== rg_push_id | E0035
use std.mem.RegionId
fn main() {
    var ids = List[RegionId[i64]].new()
    region r {
        ids.push(r.alloc_id(42i64))
    }
    region q {
        BlockingIo.new().println(f"{q.get(ids[0])}")
    }
}
=== rg_inout_fn | E0035
fn store(inout out: *i64, v: *i64) { out = v }
fn main() {
    var x = 0i64
    var p = ptr_of(&x)
    region r {
        let b = r.alloc(1i64)
        store(&p, b.as_ptr())
    }
}
=== rg_closure_param | E0035
fn main() {
    var x = 0i64
    var p = ptr_of(&x)
    region r {
        let b = r.alloc(1i64)
        let put = fn(inout q: *i64) { q = b.as_ptr() }
        put(&p)
    }
}
=== rg_closure_env | E0035
fn main() {
    var x = 0i64
    let p = ptr_of(&x)
    var save = fn[move p](q: *i64) { p = q }
    region r {
        let b = r.alloc(1i64)
        save(b.as_ptr())
    }
}
=== rg_pattern | E0035
fn main() {
    var x = 0i64
    var p = ptr_of(&x)
    region r {
        let b = r.alloc(1i64)
        match Some(b.as_ptr()) {
            Some(q) => { p = q },
            None => {},
        }
    }
}
=== rg_loop_order | E0035
fn main() {
    var x = 0i64
    var p = ptr_of(&x)
    region r {
        let b = r.alloc(1i64)
        var q = p
        for i in 0..2 {
            p = q
            q = b.as_ptr()
        }
    }
}
=== rg_slice_mut2 | E0035
fn main() {
    var x = 0i64
    var ps = List[*i64].new()
    ps.push(ptr_of(&x))
    region r {
        let b = r.alloc(1i64)
        var s = ps.as_slice_mut()
        s[0] = b.as_ptr()
    }
}
=== rg_atomic | E0035
use std.sync.AtomicPtr
use std.sync.Ordering
fn main() {
    let a = AtomicPtr[i64].new(Ptr[i64].null())
    region r {
        let b = r.alloc(1i64)
        a.store(b.as_ptr(), Ordering.SeqCst)
    }
}
=== rg_str | E0035
fn main() {
    let s = region r {
        let b = r.alloc_slice(4usize, 97u8)
        Str.try_from_utf8(b.as_slice()).unwrap()
    }
    BlockingIo.new().println(s)
}
=== rg_try_op | E0035
fn f() -> Option[i64] {
    var x = 0i64
    var p = ptr_of(&x)
    region r {
        let b = r.alloc(1i64)
        p = Some(b.as_ptr())?
    }
    Some(1)
}
fn main() { let r = f() }
=== rg_inner_to_outer | E0035
use std.mem.RegionId
type Node { next: RegionId[i64] }
fn main() {
    region a {
        region b {
            let id = b.alloc_id(1i64)
            let n = a.alloc(Node(next: id))
        }
    }
}
=== rg_ok_tree | 26
use std.mem.Region
use std.mem.RegionId
@derive(Copy)
type Node { l: RegionId[Node], r: RegionId[Node], v: i64 }
fn mk(inout r: Region, d: i64) -> RegionId[Node] {
    if d == 0 { return RegionId[Node].invalid() }
    let a = mk(&r, d - 1)
    let b = mk(&r, d - 1)
    r.alloc_id(Node(l: a, r: b, v: d))
}
fn sum(r: Region, id: RegionId[Node]) -> i64 {
    if id.is_valid() == false { return 0 }
    let n = r.get(id)
    n.v + sum(r, n.l) + sum(r, n.r)
}
fn main() {
    let s = region r { let t = mk(&r, 4)
        sum(r, t) }
    BlockingIo.new().println(f"{s}")
}
=== rg_ok_copy | 6
use std.mem.RegionId
fn main() {
    let io = BlockingIo.new()
    var out = List[i64].new()
    region r {
        var s = r.alloc_slice(4usize, 7i64)
        s[checked 1] = 9
        var ids = List[RegionId[i64]].new()
        ids.push(r.alloc_id(5i64))
        ids.push(r.alloc_id(6i64))
        for id in ids { out.push(r.get(id)) }
        out.extend_from_slice(s.as_slice())
    }
    io.println(f"{out.len()}")
}
"##,
    );
}

/// `drop` runs without a call in the source, so it may not wait: it gets no `Io` and uses none (E0044).
#[test]
fn drop_uses_no_io() {
    check_cases(
        r##"
=== dr_drop_param | E0044
type Log { lines: i64 }
impl Drop for Log { fn drop(inout self, io: Io) { io.println("x") } }
fn main() { let l = Log(lines: 1) }
=== dr_drop_field | E0044
type Log[I: Io] { io: I, lines: i64 }
impl[I: Io] Drop for Log[I] { fn drop(inout self) { self.io.println(f"{self.lines}") } }
fn main() { let l = Log(io: BlockingIo.new(), lines: 1) }
=== dr_drop_method | E0044
type Log[I: Io] { io: I, lines: i64 }
impl[I: Io] Log[I] { fn flush(inout self) { self.io.println(f"{self.lines}") } }
impl[I: Io] Drop for Log[I] { fn drop(inout self) { self.flush() } }
fn main() { let l = Log(io: BlockingIo.new(), lines: 1) }
=== dr_drop_closure | E0044
type Log[I: Io] { io: I, lines: i64 }
impl[I: Io] Drop for Log[I] { fn drop(inout self) { let f = fn() { self.io.println("x") }
 f() } }
fn main() { let l = Log(io: BlockingIo.new(), lines: 1) }
=== dr_drop_list | E0044
type Log[I: Io] { io: List[I], lines: i64 }
fn use_it[I: Io](xs: List[I]) { for x in xs { x.println("x") } }
impl[I: Io] Drop for Log[I] { fn drop(inout self) { use_it(self.io) } }
fn main() {
    var xs = List[BlockingIo].new()
    let l = Log(io: move xs, lines: 1) }
=== dr_ok_drop | 1
use std.sync.Mutex
type Log[I: Io] { io: I, lines: i64, gone: Mutex[i64] }
impl[I: Io] Log[I] { fn close(move self) { self.io.println(f"{self.lines}") } }
impl[I: Io] Drop for Log[I] { fn drop(inout self) {
 var g = self.gone.lock()
 g.value_mut() += self.lines } }
fn main() { let l = Log(io: BlockingIo.new(), lines: 1, gone: Mutex.new(0))
 l.close() }
"##,
    );
}

/// An address is followed through calls: into results and into `inout` arguments.
#[test]
fn an_address_does_not_cross_threads_through_calls() {
    check_cases(
        r##"
=== ad_call_result | E0033
use std.thread.thread_spawn
fn base(p: *i64) -> usize { p.addr() }
fn main() {
    var x = 1
    let a = base(ptr_of(&x))
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_call_through | E0033
use std.thread.thread_spawn
fn shift(a: usize) -> usize { a + 8usize }
fn main() {
    var x = 1
    let a = shift(ptr_of(&x).addr())
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_list_push | E0033
use std.thread.thread_scope
fn main() {
    var x = 1
    var xs = List[usize].new()
    xs.push(ptr_of(&x).addr())
    thread_scope(fn(s) { s.spawn(fn() { let b = xs[0] }) })
}
=== ad_inout_out | E0033
use std.thread.thread_spawn
fn save(inout to: usize, p: *i64) { to = p.addr() }
fn main() {
    var x = 1
    var a = 0usize
    save(&a, ptr_of(&x))
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_option_try | E0033
use std.thread.thread_spawn
fn some(p: *i64) -> Option[usize] { Some(p.addr()) }
fn go() -> Option[usize] {
    var x = 1
    let a = some(ptr_of(&x))?
    let h = thread_spawn(fn[move a]() -> usize => a)
    None
}
fn main() { let r = go() }
=== ad_list_par | E0034
fn main() {
    var x = 1
    var xs = List[usize].new()
    xs.push(ptr_of(&x).addr())
    par for i in 0..10 { let b = xs[0] }
}
=== ad_closure_store | E0033
use std.thread.thread_spawn
fn main() {
    var x = 1
    var a = 0usize
    let p = ptr_of(&x)
    let f = fn[&a]() { a = p.addr() }
    f()
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_ok_len | 2
use std.thread.thread_spawn
fn twice(n: usize) -> usize { n * 2usize }
fn low(a: usize) -> bool { a % 8usize == 0usize }
fn main() {
    let io = BlockingIo.new()
    var x = 1
    var xs = List[usize].new()
    xs.push(ptr_of(&x).addr())
    let n = twice(xs.len())
    let ok = low(ptr_of(&x).addr())
    let h = thread_spawn(fn[move n, move ok]() -> usize { if ok { n } else { 0usize } })
    io.println(f"{h.join()}")
}
"##,
    );
}

/// A box hides its closure, so the closure keeps no `Io` (E0045), and nothing calls `main`.
#[test]
fn a_boxed_closure_keeps_no_io() {
    check_cases(
        r##"
=== b_io | E0045
fn main() { let io = BlockingIo.new()
 let f: Box[fn()] = Box.new(fn[move io]() { io.println("x") })
 f() }
=== b_new | E0045
fn main() { let f: Box[fn()] = Box.new(fn() { BlockingIo.new().println("x") })
 f() }
=== b_nested | E0045
type W { io: BlockingIo }
fn main() { let w = W(io: BlockingIo.new())
 let f: Box[fn()] = Box.new(fn[move w]() { w.io.println("x") })
 f() }
=== b_gen | E0045
fn mk[I: Io](move io: I) -> Box[fn()] { Box.new(fn[move io]() { io.println("x") }) }
fn main() { }
=== b_infer | E0045
fn main() { let io = BlockingIo.new()
 let f = Box.new(fn[move io]() { io.println("x") }) }
=== b_drop | E0044
type L { f: Box[fn(BlockingIo)], io: BlockingIo }
impl Drop for L { fn drop(inout self) { let f = 1
 self.f(self.io) } }
fn main() { let l = L(io: BlockingIo.new(), f: Box.new(fn(io: BlockingIo) { io.println("x") })) }
=== b_lock | E0043
use std.sync.Mutex
fn main() { let io = BlockingIo.new()
 let f: Box[fn(BlockingIo)] = Box.new(fn(io: BlockingIo) { io.println("x") })
 let m = Mutex.new(1)
 let g = m.lock()
 f(io) }
=== b_map | E0043
use std.sync.Mutex
fn main() { let io = BlockingIo.new()
 let m = Mutex.new(1)
 let g = m.lock()
 let s = [1, 2][..].iter().map(fn(x: i64) -> i64 { io.println("x")
  x }).sum() }
=== b_ok | x
fn main() { let io = BlockingIo.new()
 let f: Box[fn(BlockingIo)] = Box.new(fn(io: BlockingIo) { io.println("x") })
 f(io) }
=== b_main | E0042
type L { a: i64 }
impl Drop for L { fn drop(inout self) { main() } }
fn main() { let l = L(a: 1) }
"##,
    );
}

/// Whatever an f-string is written to, or takes its parts from, is found once.
#[test]
fn the_places_of_a_format_are_evaluated_once() {
    let src = r##"type C { n: usize }
impl C {
    fn next(inout self) -> usize {
        self.n += 1usize
        self.n - 1usize
    }
}
type Lines { all: List[String], n: usize }
impl Lines {
    fn at(inout self) -> inout String {
        self.n += 1usize
        self.all[checked self.n - 1usize]
    }
}
@derive(Copy)
type P { t: (i64, i64) }
type Out { io: BlockingIo }
fn made(inout n: i64) -> P {
    n += 1
    P(t: (n, n * 10))
}
fn main() {
    let io = BlockingIo.new()
    var c = C(n: 0usize)
    var all = List[String].new()
    for i in 0..5 { all.push(String.new()) }
    all[checked c.next()].write_format(f"a{1}b{2}c")
    var i = 1usize
    all[checked i].write_format(f"x{if true { i += 1usize
        i } else { i }}y{i:>3}")
    var lines = Lines(all: move all, n: 2usize)
    lines.at().write_format(f"d{3}e{4}")
    for line in lines.all { io.print(f"[{line}]") }
    io.println(f" {c.n} {lines.n}")
    let pairs = [(1, 2), (3, 4), (5, 6)]
    io.println(f"{pairs[checked c.next()]} {c.n}")
    let text = f"{pairs[checked c.next()]:?} {c.n}".to_string()
    io.println(f"{text}")
    var n = 0
    io.println(f"{made(&n).t} {n}")
    let outs = [Out(io: io), Out(io: io), Out(io: io), Out(io: io)]
    outs[checked c.next()].io.println(f"{c.n} {c.n}")
    c.n = 0usize
    let long = [(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13)]
    var buf = [String.new(), String.new()]
    long[checked c.next()].show(&buf[checked c.next()])
    io.println(f"{buf[0]}{buf[1]} {c.n}")
}
"##;
    let want = "[a1b2c][x2y  2][d3e4][][] 1 3\n(3, 4) 2\n(5, 6) 3\n(1, 10) 1\n4 4\n(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13) 2\n";
    assert_eq!(super::build_and_run("format_places", src, &[(b"", "1")]), [want]);
}
