//! Closures: boxed, shared, copied, and what they capture.

use super::check_cases;

/// A boxed closure may keep a `Str` that borrows from nothing.
#[test]
fn a_boxed_closure_may_hold_a_literal() {
    check_cases(
        r##"
=== boxlit | hi bob,4
type P { a: Str, n: i64 }
fn mk() -> Box[fn(Str) -> i64] {
    let s = "hi "
    Box.new(fn[move s](x: Str) -> i64 {
        let io2 = 3
        s.byte_len().wrapping_to_i64() + x.byte_len().wrapping_to_i64() - io2 + 1 })
}
fn main() {
    let io = BlockingIo.new()
    let f = mk()
    io.println("hi bob")
    let q = f("bob")
    io.println(f"{q}")
    let p = P(a: "q", n: 3)
    let h: Box[fn() -> i64] = Box.new(fn[move p]() -> i64 => p.n)
    assert(h() == 3)
}
=== box_local | E0026
fn main() {
    var s = "x".to_string()
    let v = s.as_str()
    let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
}
=== box_param | E0026
fn mk(v: Str) -> Box[fn() -> i64] {
    Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
}
fn main() { let f = mk("a") }
=== box_param_struct | E0026
type P { a: Str }
fn mk(p: P) -> Box[fn() -> i64] {
    let v = p.a
    Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
}
fn main() { let f = mk(P(a: "a")) }
=== box_param_list | E0026
fn mk(p: List[Str]) -> Box[fn() -> i64] {
    let v = p[0]
    Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
}
fn main() {
    var l = List[Str].new()
    l.push("a")
    let f = mk(l) }
=== box_inout | E0026
fn mk(inout p: Str) -> Box[fn() -> i64] {
    let v = p
    Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
}
fn main() {
    var s = "a"
    let f = mk(&s) }
=== box_branch | E0026
fn main() {
    var s = "x".to_string()
    let v = if s.byte_len() > 0usize { s.as_str() } else { "lit" }
    let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
}
=== box_store | E0026
fn main() {
    var last = "x"
    let f: Box[fn(Str) -> i64] = Box.new(fn[move last](s: Str) -> i64 {
        let n = last.byte_len().wrapping_to_i64()
        last = s
        n })
}
=== box_closure_param | E0026
fn main() {
    let g = fn(v: Str) -> i64 {
        let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v.byte_len().wrapping_to_i64())
        f()
    }
    var s = "x".to_string()
    let n = g(s.as_str())
}
=== box_mutex | E0033
use std.sync.Arc
use std.sync.Mutex
fn main() {
    let m = Arc.new(Mutex.new("x"))
    let f: Box[fn() -> i64] = Box.new(fn[move m]() -> i64 => 1)
}
=== box_slice | E0026
fn main() {
    let a = [1, 2]
    let v = a[0..2]
    let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v[0])
}
=== spawn_str | E0033
use std.thread.thread_spawn
fn main() {
    let o = "x".to_string()
    let v = o.as_str()
    let h = thread_spawn(fn[move v]() -> i64 => 1)
}
"##,
    );
}

/// A view of a value that a closure owns dies with the closure, also when the closure is boxed or given away.
#[test]
fn closures_do_not_leak_views_of_their_captures() {
    check_cases(
        r##"
=== own_view1 | E0026
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    var f = Box.new(fn[move xs](i: usize) => xs.get(i))
    let o = f(0usize)
    let g = f
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== own_view3 | E0026
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let o = { let f = Box.new(fn[move xs]() => xs[0].as_str())
        f() }
    io.println(o)
}
=== own_view5 | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let o = { let f = fn[move xs](i: usize) => xs.get(i)
        f(0usize) }
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== own_view6 | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let ys = mk()
    let o = xs.iter().map(fn[move ys](x) => ys[0].as_str()).find(fn(x) => true)
    match o { Some(x) => io.println(x), None => {} }
}
=== own_view7 | E0026
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let ys = mk()
    let b = Box.new(fn[move ys](x: String) => ys[0].as_str())
    let o = xs.iter().map(b).find(fn(x) => true)
    match o { Some(x) => io.println(x), None => {} }
}
=== own_view8 | hi,a
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    var fs = List[Box[fn() -> Str]].new()
    fs.push(Box.new(fn() -> Str => "hi"))
    let s = fs[0usize]()
    io.println(s)
    let xs = mk()
    let g = fn[move xs](i: usize) => xs.get(i)
    match g(0usize) { Some(x) => io.println(x.as_str()), None => {} }
}
=== own_view9 | E0026
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    var fs = List[Box[fn() -> Str]].new()
    fs.push(Box.new(fn[move xs]() -> Str => xs[0].as_str()))
    let s = fs[0usize]()
    fs.clear()
    io.println(s)
}
=== own_view10 | a,2,bb
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let ys = mk()
    match xs.iter().filter(fn[move ys](x) => ys.len() > 1usize).find(fn(x) => true) { Some(x) => io.println(x.as_str()), None => {} }
    let zs = mk()
    let f = Box.new(fn[move zs](i: usize) -> usize => zs.get(i).unwrap().byte_len())
    io.println(f"{f(1usize)}")
    let g = Box.new(fn[move xs]() -> String => xs[checked 1].clone())
    io.println(g().as_str())
}
"##,
    );
}

/// `Box[fn(..) + Sendable + Sync]`: the box keeps what its type promises.
#[test]
fn boxed_functions_can_be_shared_between_threads() {
    check_cases(
        r##"
=== bs_ok | 4000,7,9,a,5
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
use std.thread.thread_spawn
type R { fs: List[Box[fn(i64) -> i64 + Sync]] }
fn add(k: i64) -> Box[fn(i64) -> i64 + Sendable + Sync] { Box.new(fn[move k](x: i64) -> i64 => x + k) }
fn main() {
    let io = BlockingIo.new()
    var m = Map[String, Box[fn(i64) -> i64 + Sync]].new()
    let names = ["one".to_string()]
    let _ = m.insert("a".to_string(), Box.new(fn[move names](x: i64) -> i64 => x + names[..].len().wrapping_to_i64()))
    let n = AtomicI64.new(0)
    thread_scope(fn(s: ThreadScope) {
        for _ in 0..4 {
            s.spawn(fn() {
                let key = "a".to_string()
                for i in 0..1000 {
                    match m.get(key) {
                        Some(f) => { let _ = n.fetch_add(f(i) - i, Ordering.Relaxed) },
                        None => {},
                    }
                }
            })
        }
    })
    io.println(f"{n.load(Ordering.SeqCst)}")
    let f = add(3)
    let h = thread_spawn(fn[move f]() -> i64 => f(4))
    io.println(f"{h.join()}")
    var r = R(fs: List[Box[fn(i64) -> i64 + Sync]].new())
    let hits = AtomicI64.new(0)
    r.fs.push(Box.new(fn[move hits](x: i64) -> i64 => x + hits.fetch_add(1, Ordering.Relaxed)))
    assert(r.fs[0usize](1) == 1)
    let t = Box[fn(i64) -> i64 + Sync].new(fn(x: i64) -> i64 => x)
    io.println(f"{r.fs[0usize](8) + t(0)}")
    let plain = fn(x: i64) -> i64 => x
    let boxed: Box[fn(i64) -> i64 + Sync] = Box.new(plain)
    assert(boxed(1) == 1)
    let list = ["a".to_string()]
    for s in list[..] { io.println(s.as_str()) }
    var own = 4
    let g: Box[fn() -> i64 + Sendable] = Box.new(fn[move own]() -> i64 { own += 1
        own })
    io.println(f"{g()}")
}
=== bs_unmarked | E0033
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let f: Box[fn() -> i64] = Box.new(fn() -> i64 => 1)
    thread_scope(fn(s: ThreadScope) { s.spawn(fn() { let _ = f() }) })
}
=== bs_send_is_not_sync | E0033
use std.thread.ThreadScope
use std.thread.thread_scope
fn main() {
    let f: Box[fn() -> i64 + Sendable] = Box.new(fn() -> i64 => 1)
    thread_scope(fn(s: ThreadScope) { s.spawn(fn() { let _ = f() }) })
}
=== bs_sync_is_not_send | E0033
use std.thread.thread_spawn
fn main() {
    let f: Box[fn() -> i64 + Sync] = Box.new(fn() -> i64 => 1)
    let h = thread_spawn(fn[move f]() -> i64 => f())
}
=== bs_writes | E0033
fn main() {
    var n = 0
    let f: Box[fn() -> i64 + Sync] = Box.new(fn[move n]() -> i64 { n += 1
        n })
}
=== bs_writes_list | E0033
fn main() {
    var xs = List[i64].new()
    let f: Box[fn() + Sync] = Box.new(fn[move xs]() { xs.push(1) })
}
=== bs_writes_inner | E0033
fn main() {
    var n = 0
    let f: Box[fn() + Sync] = Box.new(fn[move n]() { let g = fn[&n]() { n += 1 }
        g() })
}
=== bs_writes_before | E0033
fn main() {
    var n = 0
    let c = fn[move n]() -> i64 { n += 1
        n }
    let f: Box[fn() -> i64 + Sync] = Box.new(c)
}
=== bs_rc | E0033
use std.rc.Rc
fn main() {
    let r = Rc.new(1)
    let f: Box[fn() + Sync] = Box.new(fn[move r]() { let _ = r.clone() })
}
=== bs_rc_send | E0033
use std.rc.Rc
fn main() {
    let r = Rc.new(1)
    let f: Box[fn() + Sendable] = Box.new(fn[move r]() { let _ = r.clone() })
}
=== bs_inner_box | E0033
fn main() {
    let g: Box[fn() -> i64] = Box.new(fn() -> i64 => 1)
    let f: Box[fn() -> i64 + Sync] = Box.new(fn[move g]() -> i64 => g())
}
=== bs_other_mark | E0002
fn f(g: Box[fn() + Eq]) { }
fn main() { }
=== bs_not_a_box | E0033
fn f(g: List[fn() + Sync]) { }
fn main() { }
=== bs_lent | 3,5
fn main() {
    let io = BlockingIo.new()
    var fs = List[Box[fn(i64) -> i64]].new()
    fs.push(Box.new(fn(x: i64) -> i64 => x + 1))
    match fs.get(0usize) { Some(f) => io.println(f"{f(2)}"), None => {} }
    for f in fs.iter() { io.println(f"{f(4)}") }
}
"##,
    );
}

/// A box that promises more goes where less is asked for, but not behind an `inout`.
#[test]
fn boxed_functions_may_promise_more() {
    check_cases(
        r##"
=== bm_ok | 2,3,4,5,6,7,8,1
type W { f: Box[fn(i64) -> i64] }
fn mk() -> Box[fn(i64) -> i64 + Sendable + Sync] { Box.new(fn(x: i64) -> i64 => x + 1) }
fn lose() -> Box[fn(i64) -> i64] { mk() }
fn call(f: Box[fn(i64) -> i64], x: i64) -> i64 { f(x) }
fn take(move f: Box[fn(i64) -> i64 + Sync], x: i64) -> i64 { f(x) }
fn main() {
    let io = BlockingIo.new()
    let s = mk()
    io.println(f"{call(s, 1)}")
    io.println(f"{call(s, 2)}")
    io.println(f"{take(mk(), 3)}")
    let p: Box[fn(i64) -> i64] = s
    io.println(f"{p(4)}")
    var fs = List[Box[fn(i64) -> i64]].new()
    fs.push(mk())
    io.println(f"{fs[0usize](5)}")
    let w = W(f: mk())
    io.println(f"{w.f(6)}")
    var g = lose()
    g = mk()
    io.println(f"{g(7)}")
    let n = "text".to_string()
    let h: Box[fn() -> usize + Sync] = Box.new(fn[move n]() -> usize => n.byte_len())
    let q: Box[fn() -> usize] = if g(1) == 2 { h } else { Box.new(fn() -> usize => 0usize) }
    assert(q() == 4usize)
    io.println("1")
}
=== bm_moved | E0011
fn main() {
    let s: Box[fn() -> i64 + Sync] = Box.new(fn() -> i64 => 1)
    let p: Box[fn() -> i64] = s
    let n = s()
}
=== bm_more | E0006
fn main() {
    let s: Box[fn() -> i64] = Box.new(fn() -> i64 => 1)
    let p: Box[fn() -> i64 + Sync] = s
}
=== bm_other | E0006
fn main() {
    let s: Box[fn() -> i64 + Sync] = Box.new(fn() -> i64 => 1)
    let p: Box[fn() -> i64 + Sendable] = s
}
=== bm_inout | E0006
fn set(inout f: Box[fn() -> i64]) { f = Box.new(fn() -> i64 => 2) }
fn main() {
    var s: Box[fn() -> i64 + Sync] = Box.new(fn() -> i64 => 1)
    set(&s)
}
"##,
    );
}

/// A closure that captured a place by pointer may rely on what it found there, so only the closure may
/// change the place while it can still be called.
#[test]
fn a_captured_place_changes_only_in_its_closure() {
    check_cases(
        r##"
=== cleared | E0041
fn main() {
    var xs = List[i64].filled(100usize, 7)
    let n = xs.len()
    let g = fn(q: usize) -> i64 { if q < n { xs[q] } else { 0 } }
    let a = g(99usize)
    xs.clear()
    xs.push(1)
    let b = g(99usize)
    BlockingIo.new().println(f"{a} {b}")
}
=== a captured number and list | E0041
type S { xs: List[i64], n: usize }
fn main() {
    var s = S(xs: List[i64].filled(100usize, 7), n: 50usize)
    let g = fn(q: usize) -> i64 { if q < s.n && s.n <= s.xs.len() { s.xs[q] } else { -1 } }
    let h = fn() -> i64 { s.xs[s.n] }
    let a = g(49usize) + h()
    s.n = 1000000000usize
    let b = h()
    BlockingIo.new().println(f"{a} {b}")
}
=== assigned | E0041
fn main() {
    var xs = List[i64].filled(1000usize, 7)
    let g = fn() -> i64 { xs[999usize] }
    let a = g()
    xs = List[i64].filled(1usize, 3)
    let b = g()
    BlockingIo.new().println(f"{a} {b}")
}
=== popped in a loop | E0041
fn call(f: fn(usize) -> i64, q: usize) -> i64 { f(q) }
fn main() {
    var xs = List[i64].filled(8usize, 7)
    var t = 0
    let g = fn(q: usize) -> i64 { if q < 8usize { xs[q] } else { 0 } }
    while xs.len() > 0usize {
        t += call(g, 7usize)
        let _ = xs.pop()
    }
    BlockingIo.new().println(f"{t}")
}
=== an inout list | E0041
fn f(inout xs: List[i64]) -> i64 {
    if xs.len() < 100usize { return 0 }
    let g = fn() -> i64 { xs[99usize] }
    xs.truncate(1usize)
    g()
}
fn main() {
    var a = List[i64].filled(100usize, 7)
    BlockingIo.new().println(f"{f(&a)}")
}
=== a nested closure | E0041
fn f(inout xs: List[i64], ys: List[i64]) -> i64 {
    if xs.len() < 64usize { return 0 }
    let g = fn(i: usize) -> i64 {
        let h = fn(k: usize) -> i64 { if k < 64usize { xs[k] } else { 0 } }
        h(i)
    }
    let a = g(63usize)
    xs = ys.clone()
    a + g(63usize)
}
fn main() {
    var xs = List[i64].filled(64usize, 7)
    BlockingIo.new().println(f"{f(&xs, List[i64].filled(2usize, 1))}")
}
=== a struct assigned | E0041
type G { cells: List[i64], w: usize }
fn main() {
    var g = G(cells: List[i64].filled(100000usize, 1), w: 100000usize)
    let get = fn(i: usize) -> i64 { if i < g.w { g.cells[i] } else { -1 } }
    let a = get(99999usize)
    g = G(cells: List[i64].filled(1usize, 1), w: 100000usize)
    BlockingIo.new().println(f"{a} {get(99999usize)}")
}
=== a callee cuts it | E0041
type S { xs: List[i64], n: usize }
fn cut(inout s: S) { s.xs.truncate(1usize) }
fn main() {
    var s = S(xs: List[i64].filled(50000usize, 7), n: 0usize)
    let g = fn(q: usize) -> i64 { if q < 50000usize { s.xs[q] } else { 0 } }
    let a = g(49999usize)
    cut(&s)
    BlockingIo.new().println(f"{a} {g(49999usize)}")
}
=== an atomic written | E0041
use std.sync.AtomicI64
use std.sync.Ordering
fn main() {
    var xs = List[AtomicI64].new()
    for i in 0..4 { xs.push(AtomicI64.new(i)) }
    if xs.len() < 4usize { return }
    let put = fn(v: i64) { xs[3usize].store(v, Ordering.SeqCst) }
    put(10)
    xs.truncate(1usize)
    put(4242)
    BlockingIo.new().println(f"len {xs.len()}, went on after a write to element 3")
}
=== two closures in one call | E0040
fn two(b: fn() -> i64, g: fn() -> ()) -> i64 { let r = b()
 g()
 r * 100 + b() }
fn main() { var xs = List[i64].filled(4usize, 7)
 BlockingIo.new().println(f"{two(fn() -> i64 => if xs.len() > 3usize { xs[3usize] } else { 0 }, fn[&xs]() { xs.truncate(1usize) })}") }
=== a closure calls the other | E0040
fn main() { var xs = List[i64].filled(4usize, 7)
 let g = fn[&xs]() { xs.truncate(1usize) }
 let b = fn[&xs]() -> i64 { if xs.len() > 3usize { g()
   return xs[3usize] }
  0 }
 BlockingIo.new().println(f"{b()} {xs.len()}") }
=== a closure that changes itself, called outside | E0041
type H { f: Array[i64, 3] }
fn nxt(inout n: usize) -> i64 { n += 1usize
 1 }
fn run(f: fn(i64) -> i64, inout n: usize) -> i64 { let g = fn(k: i64) -> i64 => f(k) + f(k)
 let a = f(nxt(&n))
 let t = (f, 1)
 let h = t.0
 let b = h(1)
 let c = g(1)
 a * 10000 + b * 100 + c + f(1) }
fn main() { var x = [1, 2, 3]
 let f = fn[move x](k: i64) -> i64 { x[1] = x[1] + k
  x[1] + x[0] }
 var n = 0usize
 BlockingIo.new().println(f"{run(f, &n)} {run(f, &n)} {x[1usize]}") }
=== changed inside, read outside | 3 1,2 2
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(3usize, 7)
    let cut = fn[&xs]() -> i64 { let _ = xs.pop()
        xs.len().wrapping_to_i64() }
    let a = xs.len()
    let _ = cut()
    let b = cut()
    io.println(f"{a} {b}")
    xs.push(1)
    io.println(f"{xs.len()} {xs.len()}")
}
=== made again after the change | 7 0,7
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(4usize, 7)
    let g = fn(q: usize) -> i64 { if q < xs.len() { xs[q] } else { 0 } }
    let a = g(3usize)
    xs.truncate(1usize)
    let h = fn(q: usize) -> i64 { if q < xs.len() { xs[q] } else { 0 } }
    io.println(f"{a} {h(3usize)}")
    xs.push(1)
    var n = 7
    let k = fn[move n]() -> i64 { n }
    n = 8
    io.println(f"{k()}")
}
=== a closure that calls a reader | 3 2 3 2 3
fn main() {
    var n = 1
    let f = fn() -> i64 { n + 1 }
    let g = fn() -> i64 { f() + 1 }
    BlockingIo.new().println(f"{g()} {f()} {g()} {f()} {g()}")
}
"##);
}

/// A closure that changes its own copy of a value may be passed twice, so its two parameters are one
/// place.
#[test]
fn one_closure_passed_twice() {
    check_cases(
        r##"
=== in turns | 1234,5678
fn two(f: fn(i64) -> i64, g: fn(i64) -> i64) -> i64 { let a = f(1)
 let b = g(1)
 let c = f(1)
 let d = g(1)
 a * 1000 + b * 100 + c * 10 + d }
fn main() { var x = [0, 0, 0]
 let f = fn[move x](k: i64) -> i64 { x[1] = x[1] + k
  x[1] }
 BlockingIo.new().println(f"{two(f, f)}")
 BlockingIo.new().println(f"{two(f, fn(k: i64) => f(k))}") }
=== in a loop | 33591071560 1767274722
fn quad(a: fn() -> i64, b: fn() -> i64, n: i64) -> i64 { var s = 0
 for i in 0..n { s = s + a() * 2 + b() }
 s }
fn main() { let seed = [1, 0, 0]
 let next = fn[move seed]() -> i64 { seed[0] = (seed[0] * 1103515245 + 12345) % 2147483648
  seed[0] }
 BlockingIo.new().println(f"{quad(next, next, 10)} {next()}") }
=== copied first | 123 44
fn two(f: fn(i64) -> i64, g: fn(i64) -> i64) -> i64 {
    let a = f(1)
    let b = g(1)
    let c = f(1)
    a * 100 + b * 10 + c
}
fn copied(f: fn(i64) -> i64, g: fn(i64) -> i64) -> i64 {
    let t = g
    let a = f(1)
    a * 10 + t(1)
}
fn main() {
    var x = [0, 0, 0]
    let f = fn[move x](k: i64) -> i64 { x[1] = x[1] + k
        x[1] }
    BlockingIo.new().println(f"{two(f, f)} {copied(f, f)}")
}
"##);
}
