//! `par for`, `task_group` and `vector for`.

use super::{build_and_run, check_cases};

#[test]
fn a_deferred_vector_loop_runs_at_every_exit() {
    check_cases(
        r##"
=== defer | 1 0 1 0,2 100 2 100
fn work(inout a: List[f64], inout b: List[f64], early: bool) -> i64 {
    let n = a.len()
    defer {
        vector for i in 0usize..n {
            a[i] = a[i] + 1.0
        }
    }
    if early {
        return 1
    }
    assert(n <= b.len())
    vector for i in 0usize..n {
        b[i] = b[i] + 100.0
    }
    2
}
fn main() {
    let io = BlockingIo.new()
    var a = List[f64].new()
    var b = List[f64].new()
    for i in 0..9 {
        a.push(0.0)
        b.push(0.0)
    }
    let x = work(&a, &b, true)
    assert(a.len() >= 9)
    io.println(f"{a[0]} {b[checked 0]} {a[8]} {b[checked 8]}")
    let y = work(&a, &b, false)
    io.println(f"{a[0]} {b[0]} {a[8]} {b[8]}")
}
"##,
    );
}

#[test]
fn a_vector_loop_computes_what_the_plain_loop_does() {
    check_cases(
        r##"
=== read_in_next_round | 2 2 3 4 5 6 7 8
fn main() {
    var out = List[f64].filled(8usize, 0.0)
    vector for i in 0usize..8usize {
        let lim = i.to_f64()
        var x = 0.0
        for _ in 0..2 {
            x += 1.0
            while x < lim { x += 1.0 }
        }
        out[i] = x
    }
    BlockingIo.new().println(f"{out[0]} {out[1]} {out[2]} {out[3]} {out[4]} {out[5]} {out[6]} {out[7]}")
}
=== read_after_block | 0 1 2 3
fn main() {
    var out = List[f64].filled(4usize, 0.0)
    vector for i in 0usize..4usize {
        let lim = i.to_f64()
        var x = 0.0
        @fast_math {
            while x < lim { x += 1.0 }
        }
        out[i] = x
    }
    BlockingIo.new().println(f"{out[0]} {out[1]} {out[2]} {out[3]}")
}
=== nested_while | 0 1 3 6
fn main() {
    var out = List[i64].filled(4usize, 0)
    vector for i in 0usize..4usize {
        var n = i.wrapping_to_i64()
        var s = 0
        while n > 0 {
            var k = n
            while k != 0 {
                k -= 1
                s += 1
            }
            n -= 1
        }
        out[i] = s
    }
    BlockingIo.new().println(f"{out[0]} {out[1]} {out[2]} {out[3]}")
}
=== write_in_condition | 1 2 3 4
fn main() {
    let lim = [1, 2, 3, 4]
    var out = List[i64].filled(4usize, 0)
    vector for i in 0usize..4usize {
        var n = 0
        while (if n < 100 {
            n += 1
            n < lim[i]
        } else { false }) { }
        out[i] = n
    }
    BlockingIo.new().println(f"{out[0]} {out[1]} {out[2]} {out[3]}")
}
=== index_by_inner_loop | 6 6 6
fn main() {
    let t = [1.0, 2.0, 3.0]
    var out = List[f64].filled(5usize, 0.0)
    vector for i in 0usize..5usize {
        var x = 0.0
        for k in 0usize..3usize { x += t[k] }
        out[i] = x
    }
    BlockingIo.new().println(f"{out[0]} {out[3]} {out[4]}")
}
=== index_by_inner_loop_out_of_bounds | trap
fn main() {
    let t = [1.0, 2.0, 3.0]
    var out = List[f64].filled(5usize, 0.0)
    vector for i in 0usize..5usize {
        var x = 0.0
        for k in 0usize..t.len() + 1usize { x += t[checked k] }
        out[i] = x
    }
    BlockingIo.new().println(f"{out[0]}")
}
=== index_by_variable_lane | E0036
fn main() {
    let t = [1.0, 2.0, 3.0]
    var out = List[f64].filled(3usize, 0.0)
    vector for i in 0usize..3usize {
        let k = 2usize - i
        out[i] = t[k]
    }
}
=== saturating_cast | 255 0 255 7 255
fn main() {
    let f = [300.0, -5.0, 1e30, 7.9, 300.0]
    var out = List[u8].filled(5usize, 0u8)
    vector for i in 0usize..5usize {
        out[i] = f[i].truncated_to_u8()
    }
    BlockingIo.new().println(f"{out[0]} {out[1]} {out[2]} {out[3]} {out[4]}")
}
"##,
    );
}

#[test]
fn kernels_know_constant_captures() {
    check_cases(r##"
=== only what never changes is a constant | 2016,496,6
fn main() {
    let io = BlockingIo.new()
    let n: i64 = 64
    var m: i64 = 8
    m = 32
    let a = par for i in 0..n reduce(+: 0) { if n == 64 { i } else { 1000 } }
    let b = par for i in 0..m reduce(+: 0) { if m == 32 { i } else { 1000 } }
    let c = par for(grain: 2) i in 0..4 reduce(+: 0) { i }
    io.println(f"{a}")
    io.println(f"{b}")
    io.println(f"{c}")
}
"##);
}

/// `init` counts once, for any number of threads, and only values without memory are reduced.
#[test]
fn reduce_counts_init_once() {
    check_cases(
        r##"
=== a string | E0034
fn main() {
    let s = par for i in 0..10 reduce(fn(a: String, b: String) -> String { String.from_str("x") }: String.from_str("a long initial string, on the heap for sure ....")) { String.from_str("b") }
    BlockingIo.new().println(f"{s}")
}
=== ones on 1 threads | 1010
fn main() {
    par_set_threads(1usize)
    let a = par for(grain: 1) i in 0..1000 reduce(+: 10) { 1 }
    BlockingIo.new().println(f"{a}")
}
=== ones on 2 threads | 1010
fn main() {
    par_set_threads(2usize)
    let a = par for(grain: 1) i in 0..1000 reduce(+: 10) { 1 }
    BlockingIo.new().println(f"{a}")
}
=== ones on 6 threads | 1010
fn main() {
    par_set_threads(6usize)
    let a = par for(grain: 1) i in 0..1000 reduce(+: 10) { 1 }
    BlockingIo.new().println(f"{a}")
}
=== ones on 8 threads | 1010
fn main() {
    par_set_threads(8usize)
    let a = par for(grain: 1) i in 0..1000 reduce(+: 10) { 1 }
    BlockingIo.new().println(f"{a}")
}
=== each operator on 1 threads | 145750 250500 499,250010 10 7 7.5 7257600 100.5 203 203 4955 101 0
@soa
type Q { name: String, n: i64 }
type P { name: String, n: i64 }
fn neg(a: f64, b: f64) -> f64 { a + b }
fn weigh(a: (i64, f32), b: (i64, f32)) -> (i64, f32) { (a.0 + b.0, a.1 + b.1) }
fn main() {
    par_set_threads(1usize)
    let io = BlockingIo.new()
    var qs = List[Q].new()
    var ps = List[P].new()
    for i in 0..500 { qs.push(Q(name: String.from_str("a long string, on the heap for sure ...."), n: i))
        ps.push(P(name: String.from_str("a long string, on the heap for sure ...."), n: i)) }
    let a = par for q in qs reduce(+: 1000) { q.n + q.name.byte_len().wrapping_to_i64() }
    let b = par for (i, p) in ps reduce(+: 1000) { p.n + ps[i].n }
    let v = ps.as_slice()
    let c = par for (i, p) in v reduce(max: -5) { if i == 7usize { continue }
        p.n }
    io.println(f"{a} {b} {c}")
    let d = par for i in 0..1000 reduce(fn(a: i64, b: i64) -> i64 { a + b }: 10) { if i % 2 == 0 { continue }
        i }
    let e = par for i in 0..1000 reduce(fn(a: i64, b: i64) -> i64 { a + b }: 10) { if i >= 0 { continue }
        i }
    let f = par for i in 5..5 reduce(+: 7) { i }
    let two = 2
    let g = par for i in 5..two reduce(neg: 7.5) { 1.0 }
    let h = par for i in 1..11 reduce(*: 2) { i }
    let k = par for i in 0..100 reduce(+: 0.5f32) { 1.0f32 }
    let m = par for i in 0..100 reduce(+: 3u8) { 2u8 }
    let n = par for i in 0..100 reduce(+: 3i32) { 2i32 }
    let o = par for i in 0..100 reduce(weigh: (5, 1.0f32)) { (i, 1.0f32) }
    let r = par for i in 0usize..100usize reduce(min: 3usize) { i }
    io.println(f"{d} {e} {f} {g} {h} {k} {m} {n} {o.0} {o.1} {r}")
    par for p in ps { assert(p.name.byte_len() == 40usize) }
}
=== each operator on 6 threads | 145750 250500 499,250010 10 7 7.5 7257600 100.5 203 203 4955 101 0
@soa
type Q { name: String, n: i64 }
type P { name: String, n: i64 }
fn neg(a: f64, b: f64) -> f64 { a + b }
fn weigh(a: (i64, f32), b: (i64, f32)) -> (i64, f32) { (a.0 + b.0, a.1 + b.1) }
fn main() {
    par_set_threads(6usize)
    let io = BlockingIo.new()
    var qs = List[Q].new()
    var ps = List[P].new()
    for i in 0..500 { qs.push(Q(name: String.from_str("a long string, on the heap for sure ...."), n: i))
        ps.push(P(name: String.from_str("a long string, on the heap for sure ...."), n: i)) }
    let a = par for q in qs reduce(+: 1000) { q.n + q.name.byte_len().wrapping_to_i64() }
    let b = par for (i, p) in ps reduce(+: 1000) { p.n + ps[i].n }
    let v = ps.as_slice()
    let c = par for (i, p) in v reduce(max: -5) { if i == 7usize { continue }
        p.n }
    io.println(f"{a} {b} {c}")
    let d = par for i in 0..1000 reduce(fn(a: i64, b: i64) -> i64 { a + b }: 10) { if i % 2 == 0 { continue }
        i }
    let e = par for i in 0..1000 reduce(fn(a: i64, b: i64) -> i64 { a + b }: 10) { if i >= 0 { continue }
        i }
    let f = par for i in 5..5 reduce(+: 7) { i }
    let two = 2
    let g = par for i in 5..two reduce(neg: 7.5) { 1.0 }
    let h = par for i in 1..11 reduce(*: 2) { i }
    let k = par for i in 0..100 reduce(+: 0.5f32) { 1.0f32 }
    let m = par for i in 0..100 reduce(+: 3u8) { 2u8 }
    let n = par for i in 0..100 reduce(+: 3i32) { 2i32 }
    let o = par for i in 0..100 reduce(weigh: (5, 1.0f32)) { (i, 1.0f32) }
    let r = par for i in 0usize..100usize reduce(min: 3usize) { i }
    io.println(f"{d} {e} {f} {g} {h} {k} {m} {n} {o.0} {o.1} {r}")
    par for p in ps { assert(p.name.byte_len() == 40usize) }
}
"##);
}

/// Loops and groups on several threads at once, and in one another, some with a lock around them.
#[test]
fn nested_parallel_work_finishes() {
    check_cases(
        r##"
=== threads outside the pool | 0 0 0
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.thread_spawn
fn burn(n: i64) -> i64 { par for(grain: 1) i in 0..n reduce(+: 0) { 1 } }
fn other(r: i64) -> i64 {
    var bad = 0
    for k in 0..r { let n = 20 + k % 100
      if burn(n) != n { bad += 1 } }
    bad
}
fn main() {
    par_set_threads(8usize)
    let h = thread_spawn(fn() -> i64 { other(10000) })
    let h2 = thread_spawn(fn() -> i64 { other(10000) })
    let bad = AtomicI64.new(0)
    for r in 0..700 {
        task_group g {
            for i in 0..8 { g.start(fn() { if burn(60) != 60 { let _ = bad.fetch_add(1, Ordering.Relaxed) } }) }
        }
    }
    let a = h.join()
    let b = h2.join()
    BlockingIo.new().println(f"{a} {b} {bad.load(Ordering.Relaxed)}")
}
=== those one after the other | 0 0 0
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.thread_spawn
fn burn(n: i64) -> i64 { par for(grain: 1) i in 0..n reduce(+: 0) { 1 } }
fn other(r: i64) -> i64 {
    var bad = 0
    for k in 0..r { let n = 20 + k % 100
      if burn(n) != n { bad += 1 } }
    bad
}
fn main() {
    par_set_threads(8usize)
    let h = thread_spawn(fn() -> i64 { other(10000) })
    let h2 = thread_spawn(fn() -> i64 { other(10000) })
    let bad = AtomicI64.new(0)
    let a = h.join()
    let b = h2.join()
    for r in 0..700 {
        task_group g {
            for i in 0..8 { g.start(fn() { if burn(60) != 60 { let _ = bad.fetch_add(1, Ordering.Relaxed) } }) }
        }
    }
    BlockingIo.new().println(f"{a} {b} {bad.load(Ordering.Relaxed)}")
}
=== a lock around a loop | 30000
use std.sync.Mutex
fn main() {
    par_set_threads(8usize)
    let m = Mutex.new(0)
    for r in 0..3000 {
      par for(grain: 1) i in 0..10 {
        var g = m.lock()
        g.value_mut() = g.value() + 1
        let s = par for(grain: 1) j in 0..16 reduce(+: 0) { var z = 0
          for q in 0..300 { z = z ^ (q * j) }
          z }
        g.value_mut() = g.value() + (s - s)
      }
    }
    let v = m.lock().value()
    BlockingIo.new().println(f"{v}")
}
=== groups and loops in groups | ok
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.thread_spawn
fn inner(c: AtomicI64) {
    par for(grain: 1) j in 0..20 { let _ = c.fetch_add(1, Ordering.Relaxed) }
    task_group k { for q in 0..3 { k.start(fn() { let _ = c.fetch_add(1, Ordering.Relaxed) }) } }
}
fn sum() -> i64 { par for(grain: 1) i in 0..3000 reduce(+: 0) { i } }
fn main() {
    par_set_threads(8usize)
  for r in 0..20 {
    let c = AtomicI64.new(0)
    let h = thread_spawn(fn() -> i64 { sum() })
    let h2 = thread_spawn(fn() -> i64 { sum() })
    task_group g {
        for i in 0..6000 { g.start(fn() { let _ = c.fetch_add(1, Ordering.Relaxed)
               inner(c) }) }
        let z = par for(grain: 1) j in 0..20000 reduce(+: 0) { 1 }
        let _ = c.fetch_add(z, Ordering.Relaxed)
    }
    let a = h.join()
    let b = h2.join()
    assert(c.load(Ordering.Relaxed) == 6000 * 24 + 20000)
    assert(a == 4498500 && b == 4498500)
  }
  BlockingIo.new().println("ok")
}
=== a lock around a group, and another loop that needs it | 3000 24000
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
use std.thread.thread_scope
fn other(m: Mutex[i64], n: AtomicI64) {
    for r in 0..300 {
        par for(grain: 1) i in 0..20 {
            let g = m.lock()
            let _ = n.fetch_add(g.value() - g.value() + 1, Ordering.Relaxed)
        }
    }
}
fn locked(m: Mutex[i64], n: AtomicI64) {
    for r in 0..300 {
        par for(grain: 1) i in 0..10 {
            var g = m.lock()
            task_group t { for k in 0..6 { t.start(fn() { let _ = n.fetch_add(1, Ordering.Relaxed) }) } }
            g.value_mut() = g.value() + 1
        }
    }
}
fn main() {
    par_set_threads(8usize)
    let m = Mutex.new(0)
    let n = AtomicI64.new(0)
    thread_scope(fn(s) {
        let _ = s.spawn(fn() { other(m, n) })
        locked(m, n)
    })
    let v = m.lock().value()
    BlockingIo.new().println(f"{v} {n.load(Ordering.Relaxed)}")
}
"##);
}

/// The pool keeps values of any size and alignment.
#[test]
fn large_values_are_reduced() {
    check_cases(
        r##"
=== vectors | 80000 80000
@derive(Copy)
type W { a: Simd[f64, 4], b: Simd[f64, 4], c: Simd[f64, 4] }
fn add(x: W, y: W) -> W { W(a: x.a + y.a, b: x.b + y.b, c: x.c + y.c) }
fn main() {
    par_set_threads(8usize)
    let z = Simd[f64, 4].splat(0.0)
    let one = Simd[f64, 4].splat(1.0)
    let r = par for(grain: 1) i in 0..20000 reduce(add: W(a: z, b: z, c: z)) { W(a: one, b: one, c: one) }
    BlockingIo.new().println(f"{r.a.sum()} {r.c.sum()}")
}
=== aligned to 128 | 20000 199990000
@align(128)
@derive(Copy)
type W { a: i64, b: i64 }
fn add(x: W, y: W) -> W { W(a: x.a + y.a, b: x.b + y.b) }
fn main() {
    par_set_threads(8usize)
    let r = par for(grain: 1) i in 0..20000 reduce(add: W(a: 0, b: 0)) { W(a: 1, b: i) }
    BlockingIo.new().println(f"{r.a} {r.b}")
}
"##);
}

/// A `par for` in a closure uses what the closure captured, under the same rules as elsewhere.
#[test]
fn par_for_uses_what_its_closure_captured() {
    check_cases(r##"
=== moved | 49500
fn main() { let io = BlockingIo.new()
    var n = 10
    let f = fn[move n]() -> i64 { par for(grain: 1) i in 0..100 reduce(+: 0) { i * n } }
    io.println(f"{f()}") }
=== by reference | 49500
fn main() { let io = BlockingIo.new()
    var n = 10
    let f = fn[&n]() -> i64 { par for(grain: 1) i in 0..100 reduce(+: 0) { i * n } }
    io.println(f"{f()}") }
=== implicit | 49500
fn main() { let io = BlockingIo.new()
    var n = 10
    let f = fn() -> i64 { par for(grain: 1) i in 0..100 reduce(+: 0) { i * n } }
    io.println(f"{f()}") }
=== lists, arrays, structs | 1600,800,99,100,9 9,5050,38
type P { a: i64, b: List[i64] }
fn main() { let io = BlockingIo.new()
    var xs = List[i64].filled(100usize, 2)
    let arr = [1, 2, 3, 4]
    let p = P(a: 5, b: List[i64].filled(10usize, 7))
    let r = fn[&xs]() -> i64 { par for(grain: 1) i in 0..100 reduce(+: 0) { xs[checked i.wrapping_to_usize()] + arr[1] + p.a + p.b[checked 3usize] } }
    io.println(f"{r()}")
    let each = fn() -> i64 { par for(grain: 1) x in xs reduce(+: 0) { x * arr[3] } }
    io.println(f"{each()}")
    var write = fn[&xs]() { par for(grain: 1) i in 0usize..xs.len() { xs[i] = i.wrapping_to_i64() } }
    write()
    io.println(f"{xs[checked 99usize]}")
    var chunks = fn[&xs]() { par for(grain: 1) part in xs.chunks_mut(7usize) { for k in 0usize..part.len() { part[k] += 1 } } }
    chunks()
    io.println(f"{xs[checked 99usize]}")
    let (stride, rows) = (io.args().len() + 2usize, 50usize)
    var ys = List[i64].filled(200usize, 0)
    var strides = fn[&ys]() { par for(grain: 1) i in 0usize..rows { for j in 0usize..stride { ys[checked i * stride + j] = 9 } } }
    strides()
    io.println(f"{ys[checked 0usize]} {ys[checked 99usize]}")
    let sum = fn[move xs]() -> i64 { par for(grain: 1) i in 0usize..100usize reduce(+: 0) { xs[checked i] } }
    io.println(f"{sum()}")
    let nested = fn() -> i64 { par for(grain: 1) i in 0..4 reduce(+: 0) { let q = fn() -> i64 { par for(grain: 1) j in 0..3 reduce(+: 0) { i * j + 1 } }
        q() + p.a - 3 } }
    io.println(f"{nested()}") }
=== nested parallel work | 140000 4498500 4498500
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.thread_spawn
fn slow() { var z = 0.0
 for i in 0..3000000 { z = z + i.wrapping_to_f64() * 0.5 }
 assert(z > 1.0) }
fn main() {
    let c = AtomicI64.new(0)
    let h = thread_spawn(fn() -> i64 { par for(grain: 1) i in 0..3000 reduce(+: 0) { i } })
    let h2 = thread_spawn(fn() -> i64 { par for(grain: 1) i in 0..3000 reduce(+: 0) { i } })
    task_group g {
        for i in 0..5000 {
            g.start(fn() { let _ = c.fetch_add(1, Ordering.Relaxed)
               par for(grain: 1) j in 0..20 { let _ = c.fetch_add(1, Ordering.Relaxed) }
               task_group k { for q in 0..3 { k.start(fn() { let _ = c.fetch_add(1, Ordering.Relaxed) }) } } })
        }
        let z = par for(grain: 1) j in 0..20000 reduce(+: 0) { 1 }
        let _ = c.fetch_add(z, Ordering.Relaxed)
    }
    let a = h.join()
    let b = h2.join()
    BlockingIo.new().println(f"{c.load(Ordering.Relaxed)} {a} {b}")
}
=== race | E0034
fn main() { var n = 0
    var f = fn[&n]() { par for(grain: 1) i in 0..100 { n += i } }
    f() }
=== implicit captures are read only | E0008
fn main() { var xs = List[i64].filled(100usize, 0)
    let f = fn() { par for(grain: 1) i in 0usize..100usize { xs[checked i] = 1 } }
    f() }
=== chunks of an implicit capture | E0034
fn main() { var xs = List[i64].filled(9usize, 0)
    let f = fn() { par for(grain: 1) p in xs.chunks_mut(2usize) { p[checked 0usize] = 1 } }
    f() }
=== one element from all iterations | E0034
fn main() { var xs = List[i64].filled(4usize, 0)
    var f = fn[&xs]() { par for(grain: 1) i in 0..100 { xs[checked 1usize] = i } }
    f() }
=== iterated and written | E0034
fn main() { var xs = List[i64].filled(9usize, 0)
    var f = fn[&xs]() { par for(grain: 1) x in xs { xs[checked 0usize] = x } }
    f() }
=== list and its chunks | E0034
fn main() { var xs = List[i64].filled(9usize, 0)
    var f = fn[&xs]() { par for(grain: 1) p in xs.chunks_mut(2usize) { p[checked 0usize] = xs[checked 1usize] } }
    f() }
=== not Sync | E0034
use std.rc.Rc
fn main() { let r = Rc.new(1)
    let f = fn() -> i64 { par for(grain: 1) i in 0..100 reduce(+: 0) { i * r.get() } }
    let z = f() }
=== moved out | E0034
fn eat(move x: List[i64]) {}
fn main() { let xs = List[i64].new()
    var f = fn[move xs]() { par for(grain: 1) i in 0..100 { eat(move xs) } }
    f() }
=== changed while it is lent | E0041
fn main() { var n = 1
    let f = fn[&n]() -> i64 { par for(grain: 1) i in 0..100 reduce(+: 0) { i * n } }
    n = 2
    let z = f() }
"##);
}

/// The body of a group holds a lock that its tasks take: they wait for the body, with one thread
/// and with more of them than a deque holds too.
#[test]
fn a_group_body_may_hold_a_lock_that_its_tasks_take() {
    let src = r##"use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
use std.thread.thread_spawn
fn work(n: i64) -> i64 {
    let m = Mutex.new(0)
    let done = AtomicI64.new(0)
    task_group g {
        let l = m.lock()
        for i in 0..n {
            g.start(fn() {
                {
                    var k = m.lock()
                    k.value_mut() += 1
                }
                task_group h {
                    h.start(fn() { let _ = done.fetch_add(1, Ordering.Relaxed) })
                    h.start(fn() { let _ = done.fetch_add(1, Ordering.Relaxed) })
                }
            })
        }
        let y = l.value()
        assert(y == 0)
    }
    let l = m.lock()
    l.value() + done.load(Ordering.Relaxed)
}
fn main() {
    let io = BlockingIo.new()
    let h = thread_spawn(fn() -> i64 { work(10000) })
    io.println(f"{work(1)} {work(10000)} {h.join()}")
    let log = Mutex.new(List[i64].new())
    task_group g {
        for i in 0..4 { g.start(fn[move i]() { var l = log.lock()
            l.value_mut().push(i) }) }
    }
    let order = log.lock().value().clone()
    if par_num_threads() == 1usize {
        io.println(f"{order[checked 0usize]} {order[checked 1usize]} {order[checked 2usize]} {order[checked 3usize]}")
    }
}
"##;
    let out = build_and_run("group_lock", src, &[(b"", "1"), (b"", "2"), (b"", "8")]);
    assert_eq!(out, ["3 30000 30000\n0 1 2 3\n", "3 30000 30000\n", "3 30000 30000\n"]);
}
