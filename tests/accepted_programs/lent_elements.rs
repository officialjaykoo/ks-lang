//! Containers that lend their elements: iterators, accessors and callbacks.

use super::check_cases;

/// Iterators over a container lend elements that are not `Copy`.
#[test]
fn borrowing_iterators_lend_their_elements() {
    check_cases(
        r##"
=== lent_map | 6,0
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs.push("ccc".to_string())
    let n = alloc_count()
    let t = xs.iter().map(fn(x) => x.byte_len()).sum()
    let m = alloc_count()
    io.println(f"{t}")
    io.println(f"{m - n}")
}
=== lent_consumers | 2,5,true,1,0
fn long(s: String) -> bool { s.byte_len() > 1usize }
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs.push("ccc".to_string())
    let n = alloc_count()
    let a = xs.iter().filter(long).count()
    let b = xs.iter().filter(fn(x: String) => x.byte_len() > 1usize).fold(0usize, fn(acc, x) => acc + x.byte_len())
    let c = xs.iter().any(fn(x) => x.starts_with("c"))
    let d = match xs.iter().find(fn(x) => x.starts_with("b")) { Some(x) => x.byte_len() - 1usize, None => 9usize }
    let m = alloc_count()
    io.println(f"{a}")
    io.println(f"{b}")
    io.println(f"{c}")
    io.println(f"{d}")
    io.println(f"{m - n}")
}
=== lent_adapters | 0a,1bb,a-bb,bb-ccc,3
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs.push("ccc".to_string())
    for (i, x) in xs.iter().enumerate().take(2usize) { io.println(f"{i}{x}") }
    for (a, b) in xs.iter().zip(xs.iter().skip(1usize)) { io.println(f"{a}-{b}") }
    let ys: List[String] = xs.iter().map(fn(x) => x.clone()).collect()
    io.println(f"{ys.len()}")
}
=== lent_collect | E0011
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    let ys: List[String] = xs.iter().collect()
}
=== lent_map_out | E0011
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    let ys: List[String] = xs.iter().map(fn(x) => x).collect()
}
=== lent_tables | k=v,k,v,k,1
fn main() {
    let io = BlockingIo.new()
    var m = Map[String, String].new()
    let _ = m.insert("k".to_string(), "v".to_string())
    for (k, v) in m.iter() { io.println(f"{k}={v}") }
    for k in m.keys() { io.println(k.as_str()) }
    for v in m.values() { io.println(v.as_str()) }
    var s = Set[String].new()
    let _ = s.insert("k".to_string())
    for k in s.iter() { io.println(k.as_str()) }
    io.println(f"{m.iter().filter(fn(p) => p.0 == p.0 && p.1.byte_len() == 1usize).count()}")
}
=== lent_stale | E0041
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    let o = xs.iter().find(fn(x) => true)
    xs.push("b".to_string())
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== lent_option | a,1,true
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    let o = xs.iter().find(fn(x) => true)
    io.println(o.unwrap().as_str())
    let r = xs.iter().rev().find(fn(x) => true)
    io.println(f"{r.unwrap().byte_len()}")
    io.println(f"{xs.iter().find(fn(x) => true).is_some()}")
}
=== lent_no_iter | E0015
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    let n = xs.map(fn(x) => x.byte_len()).sum()
}
=== lent_capture | a,b
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    xs.push("b".to_string())
    for x in xs.iter().filter(fn(x) => true) {
        let f = fn() => io.println(x.as_str())
        f()
    }
}
=== lent_chain | 4,a.b.,3,0
type W { name: String, n: i64 }
fn total[I: Iter](move it: I) -> usize { it.count() }
fn main() {
    let io = BlockingIo.new()
    var ws = List[W].new()
    ws.push(W(name: "a".to_string(), n: 1))
    ws.push(W(name: "b".to_string(), n: 3))
    io.println(f"{ws.iter().map(fn(w) => w.n).sum()}")
    var out = String.new()
    let _ = ws.iter().chain(ws.iter()).take(2usize).fold(0, fn[&out](a, w) { out.push_str(w.name.as_str())
        out.push('.')
        a + w.n })
    io.println(out.as_str())
    let n = alloc_count()
    let t = total(ws.iter().skip(1usize)) + total(ws[0..2].iter())
    let m = alloc_count()
    io.println(f"{t}")
    io.println(f"{m - n}")
}
=== lent_bound | E0015
type Foo[T] { v: T }
impl[T: Hash] Iter for Foo[T] { type Item = i64
  fn next(inout self) -> Option[i64] { None } }
type N { x: i64 }
fn main() {
    let f = Foo[N](v: N(x: 1))
    let n = f.map(fn(x) => x).sum()
}
=== lent_assign | E0006
fn main() {
    let xs = List[String].new()
    var o = xs.iter().find(fn(x) => true)
    let s = "a".to_string()
    o = Some(s)
}
"##,
    );
}

/// `get`, `first`, `last`, `front`, `back` and `index` lend elements that are not `Copy`: no allocation, and
/// the container stays borrowed.
#[test]
fn accessors_lend_their_elements() {
    check_cases(
        r##"
=== get_free | a,bb,2,0
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    var m = Map[i64, String].new()
    let _ = m.insert(1, "bb".to_string())
    let n = alloc_count()
    match xs.get(0usize) { Some(x) => io.println(x.as_str()), None => {} }
    match m.get(1) { Some(x) => io.println(x.as_str()), None => {} }
    let t = xs.last().unwrap().byte_len()
    let u = xs.first().is_some()
    let v = xs.get(9usize).is_none()
    let k = alloc_count() - n
    io.println(f"{t}")
    io.println(f"{k}")
}
=== get_deque | a,bb,a,bb,0
use std.collections.Deque
fn main() {
    let io = BlockingIo.new()
    var q = Deque[String].new()
    q.push_back("bb".to_string())
    q.push_front("a".to_string())
    let n = alloc_count()
    io.println(q.get(0usize).unwrap().as_str())
    io.println(q.get(1usize).unwrap().as_str())
    io.println(f"{q.front().unwrap()}")
    io.println(f"{q.back().unwrap()}")
    io.println(f"{alloc_count() - n}")
}
=== get_mutelem | 3,x,0
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    var xs = mk()
    let n = alloc_count()
    var t = 0usize
    for e in xs.iter_mut() { t += e.get().byte_len() }
    io.println(f"{t}")
    let k = alloc_count() - n
    for e in xs.iter_mut() { e.set("x".to_string()) }
    io.println(xs[checked 0].as_str())
    io.println(f"{k}")
}
=== get_handles | 12345,0
use std.mem.Pool
use std.rc.Rc
use std.sync.Arc
fn main() {
    let io = BlockingIo.new()
    let b = Box.new("1".to_string())
    let r = Rc.new("2".to_string())
    let a = Arc.new("3".to_string())
    var p = Pool[String].new()
    let h = p.insert("4".to_string())
    region g {
        let rb = g.alloc(5)
        let n = alloc_count()
        io.print(b.value().as_str())
        io.print(r.get().as_str())
        io.print(a.get().as_str())
        io.print(p.get(h).unwrap().as_str())
        io.println(f"{rb.value()}")
        io.println(f"{alloc_count() - n}")
    }
}
=== get_bind | bb
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let o = xs.get(1usize)
    match o { Some(s) => io.println(s.as_str()), None => {} }
}
=== get_own | E0011
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let s = xs.get(1usize).unwrap()
}
=== get_own2 | E0011
fn main() {
    var m = Map[i64, String].new()
    let s = match m.get(1) { Some(x) => x, None => String.new() }
}
=== get_own3 | E0011
fn main() {
    let b = Box.new("1".to_string())
    let s = b.value()
}
=== get_own4 | E0011
fn f(xs: List[String]) -> String { xs.first().unwrap() }
fn main() { }
=== get_or | E0006
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let s = xs.get(1usize).unwrap_or(String.new())
}
=== get_anno | E0006
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let s: Option[String] = xs.get(1usize)
}
=== get_ret | E0006
fn f(xs: List[String]) -> Option[String] { xs.get(0usize) }
fn main() { }
=== get_copy | bb,1
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let n = alloc_count()
    let s = xs.get(1usize).unwrap().clone()
    let k = alloc_count() - n
    io.println(s.as_str())
    io.println(f"{k}")
}
=== get_stale | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    var xs = mk()
    let o = xs.get(0usize)
    xs.push("b".to_string())
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== get_stale_map | E0041
fn main() {
    let io = BlockingIo.new()
    var m = Map[i64, String].new()
    let o = m.get(1)
    let _ = m.insert(2, "b".to_string())
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== get_stale_drop | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    var xs = mk()
    let o = xs.get(0usize)
    let ys = xs
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== get_stale_mutelem | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    var xs = mk()
    for e in xs.iter_mut() {
        let s = e.get().as_str()
        e.set("x".to_string())
        io.println(s)
    }
}
=== get_stale_rc | E0041
use std.rc.Rc
fn main() {
    let io = BlockingIo.new()
    var r = Rc.new("2".to_string())
    let s = r.get().as_str()
    r = Rc.new("3".to_string())
    io.println(s)
}
=== get_stale_pool | E0041
use std.mem.Pool
fn main() {
    let io = BlockingIo.new()
    var p = Pool[String].new()
    let h = p.insert("4".to_string())
    let o = p.get(h)
    let _ = p.remove(h)
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== get_stale_region | E0041
type Q { a: Array[i64, 4], k: i64 }
fn main() {
    let io = BlockingIo.new()
    region g {
        var b = g.alloc(Q(a: [1, 2, 3, 4], k: 1))
        var c = b
        let s = b.value().a[0..2]
        c.set(Q(a: [5, 2, 3, 4], k: 1))
        io.println(f"{s[0]}")
    }
}
=== get_region_two | 1
@derive(Clone)
type Q { a: Array[i64, 4], k: i64 }
fn main() {
    let io = BlockingIo.new()
    region g {
        region h {
            let id = h.alloc_id(Q(a: [1, 2, 3, 4], k: 1))
            let q = g.get(id)
            let s = q.a[0..2]
            h.set(id, Q(a: [5, 2, 3, 4], k: 1))
            io.println(f"{s[0]}")
        }
    }
}
=== get_stale_temp | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let s = mk().get(0usize)
    match s { Some(x) => io.println(x.as_str()), None => {} }
}
=== get_temp | 1
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    io.println(f"{mk().get(0usize).unwrap().byte_len()}")
}
=== get_try | 1,true
type W { name: String, n: i64 }
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn f(xs: List[String]) -> Option[usize] { Some(xs.get(0usize)?.byte_len()) }
fn g(xs: List[W]) -> Option[i64] { Some(xs.get(0usize)?.n) }
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    io.println(f"{f(xs).unwrap()}")
    io.println(f"{g(List[W].new()).is_none()}")
}
=== get_try_own | E0011
fn f(xs: List[String]) -> Option[usize] {
    let s = xs.get(0usize)?
    Some(s.byte_len())
}
fn main() { }
=== get_dbg | Some("a"),Some(a),None
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    io.println(f"{xs.get(0usize):?}".to_string().as_str())
    io.println(f"{xs.get(0usize)}".to_string().as_str())
    io.println(f"{xs.get(5usize)}".to_string().as_str())
}
=== get_field | a,3
type W { name: String, n: i64 }
fn main() {
    let io = BlockingIo.new()
    var ws = List[W].new()
    ws.push(W(name: "a".to_string(), n: 3))
    io.println(ws.get(0usize).unwrap().name.as_str())
    io.println(f"{ws.first().unwrap().n}")
}
=== get_gen | a
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn first_of[T: Show](xs: List[T]) -> String { f"{xs.get(0usize).unwrap()}".to_string() }
fn main() {
    let io = BlockingIo.new()
    io.println(first_of(mk()).as_str())
}
=== get_gen_own | E0011
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn first_of[T: Clone](xs: List[T]) -> T { xs.get(0usize).unwrap() }
fn main() { let s = first_of(mk()) }
=== get_nested | 7
fn main() {
    let io = BlockingIo.new()
    var m = Map[i64, List[i64]].new()
    var l = List[i64].new()
    l.push(7)
    let _ = m.insert(1, move l)
    io.println(f"{m.get(1).unwrap()[checked 0]}")
}
=== key_view | v,v
fn main() {
    let io = BlockingIo.new()
    var m = Map[Str, String].new()
    let _ = m.insert("k", "v".to_string())
    var o = m.get("k")
    { let t = "k".to_string()
      o = m.get(t.as_str()) }
    match o { Some(x) => io.println(x.as_str()), None => {} }
    let e = "z".to_string()
    let f = "q".to_string()
    var m2 = Map[String, String].new()
    let _ = m2.insert("k".to_string(), "v".to_string())
    io.println(m2.get("k".to_string()).unwrap().as_str())
}
=== or_lent | a
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    match xs.first() { Some(d) => io.println(xs.get(9usize).unwrap_or(d).as_str()), None => {} }
}
=== or_lent_stale | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    var ys = mk()
    let d = ys.first()
    let e = match d { Some(x) => Some(xs.get(9usize).unwrap_or(x).as_str()), None => None }
    ys.clear()
    io.println(e.unwrap())
}
=== idx_deque_temp | a,0
use std.collections.Deque
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn q() -> Deque[String] {
    var q = Deque[String].new()
    q.push_back("a".to_string())
    q
}
fn main() {
    let io = BlockingIo.new()
    io.println(q()[checked 0].as_str())
    let r = q()
    let xs = mk()
    let n = alloc_count()
    let t = xs.index(checked 0usize).byte_len() + r.index(checked 0usize).byte_len()
    io.println(f"{alloc_count() - n}")
}
=== idx_own | E0011
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() { let xs = mk()
    let s = xs.index(0usize) }
=== idx_deque_own | E0011
use std.collections.Deque
fn q() -> Deque[String] { Deque[String].new() }
fn main() { let s = q()[0] }
=== soa_get2 | 4,1,true
@derive(Copy)
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    ps.push(P(a: 3, b: 4))
    let io = BlockingIo.new()
    io.println(f"{ps.get(1usize).unwrap().b}")
    io.println(f"{ps.first().unwrap().a}")
    io.println(f"{ps.get(9usize).is_none()}")
}
"##,
    );
}

/// A closure over a tuple with a lent element may name the type of the tuple; a wrong type is an error at
/// the closure.
#[test]
fn closure_parameters_over_lent_elements_can_be_annotated() {
    check_cases(
        r##"
=== cl_tuple | 1,1,0,2
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let n = alloc_count()
    let a = xs.iter().enumerate().filter(fn(p: (usize, String)) => p.0 == 1usize && p.1.byte_len() == 2usize).count()
    let b = xs.iter().enumerate().map(fn(p: (usize, String)) -> usize => p.0 * p.1.byte_len()).any(fn(x: usize) => x == 2usize)
    let k = alloc_count() - n
    io.println(f"{a}")
    io.println(f"{if b { 1 } else { 0 }}")
    io.println(f"{k}")
    let c = xs.iter().zip(xs.iter()).fold(0, fn(acc: i64, p: (String, String)) => { if p.0 == p.1 { acc + 1 } else { acc } })
    io.println(f"{c}")
}
=== cl_wrong | E0006
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let a = xs.iter().enumerate().filter(fn(p: (i64, String)) => true).count()
}
=== cl_wrong2 | E0006
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let a = xs.iter().filter(fn(p: i64) => true).count()
}
=== cl_wrong3 | E0006
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let a = xs.iter().filter(fn(p) -> i64 => 1).count()
}
=== cl_wrong4 | E00
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let a = xs.iter().filter(fn(p: String, q: i64) => true).count()
}
=== cl_fn | E0006
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn long(p: (usize, String)) -> bool { true }
fn main() {
    let xs = mk()
    let a = xs.iter().enumerate().filter(long).count()
}
=== cl_own | E0011
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let xs = mk()
    let a = xs.iter().enumerate().map(fn(p: (usize, String)) -> String => p.1).count()
}
"##,
    );
}

/// A tuple with a lent element prints whole, without allocating.
#[test]
fn tuples_with_lent_elements_print() {
    check_cases(
        r##"
=== pr_tuple | (0, a),(1, bb),(0, "a"),(1, "bb"),0
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let n = alloc_count()
    for p in xs.iter().enumerate() { io.println(f"{p}") }
    for p in xs.iter().enumerate() { io.println(f"{p:?}") }
    io.println(f"{alloc_count() - n}")
}
=== pr_nested | (a, (0, a)),(a: 1),(0, a)      |
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    for p in xs.iter().zip(xs.iter().enumerate()).take(1usize) { io.println(f"{p}") }
    var m = Map[String, i64].new()
    let _ = m.insert("a".to_string(), 1)
    for (k, v) in m.iter() { io.println(f"({k}: {v})") }
    for p in xs.iter().enumerate().take(1usize) { io.println(f"{p:<12}|".to_string().as_str()) }
}
=== pr_string | (0, a),(0, a)
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    for p in xs.iter().enumerate().take(1usize) {
        io.println(f"{p}".to_string().as_str())
        var b = String.new()
        p.show(&b)
        io.println(b.as_str())
    }
}
=== pr_struct | E00
type W { name: String, n: i64 }
fn main() {
    let io = BlockingIo.new()
    let ws = List[W].new()
    for p in ws.iter().enumerate() { io.println(f"{p}") }
}
=== pr_find | (1, bb)
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    io.println(f"{xs.iter().enumerate().find(fn(p) => p.0 == 1usize).unwrap()}")
}
"##,
    );
}

/// Lent elements in closures, threads and calls that change the container.
#[test]
fn lent_elements_follow_the_borrow_rules() {
    check_cases(
        r##"
=== acc_stale | E0041
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    var xs = mk()
    let f = fn(i: usize) => xs.get(i)
    let o = f(0usize)
    xs.clear()
    match o { Some(x) => io.println(x.as_str()), None => {} }
}
=== acc_ok | a
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let f = fn(i: usize) => xs.get(i)
    match f(0usize) { Some(x) => io.println(x.as_str()), None => {} }
}
=== acc_mapmut | kv,0
fn main() {
    let io = BlockingIo.new()
    var m = Map[String, String].new()
    let _ = m.insert("k".to_string(), "v".to_string())
    let n = alloc_count()
    for (k, v) in m.iter_mut() { io.println(f"{k}{v.get()}") }
    io.println(f"{alloc_count() - n}")
}
=== acc_twice | a,1
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let o = xs.get(0usize)
    match o { Some(x) => io.println(x.as_str()), None => {} }
    match o { Some(x) => io.println(f"{x.byte_len()}"), None => {} }
}
=== acc_mutarg | E0010
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn app(inout xs: List[String], s: String) { xs.push(s.clone()) }
fn main() {
    var xs = mk()
    app(&xs, xs.get(0usize).unwrap())
}
=== acc_mutate | E0008
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    var xs = mk()
    xs.get(0usize).unwrap().push('c')
}
=== acc_scope | 1
use std.thread.thread_scope
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    thread_scope(fn(s) {
        s.spawn(fn() { io.println(f"{xs.get(0usize).unwrap().byte_len()}") })
    })
}
=== acc_print | a,a,0
use std.rc.Rc
fn mk() -> List[String] {
    var xs = List[String].new()
    xs.push("a".to_string())
    xs.push("bb".to_string())
    xs
}
fn main() {
    let io = BlockingIo.new()
    let xs = mk()
    let b = Rc.new("a".to_string())
    let n = alloc_count()
    io.println(f"{b.get()}")
    match xs.get(0usize) { Some(x) => { let p = fn() { io.println(f"{x}") }
        p() }
            None => {} }
    io.println(f"{alloc_count() - n}")
}
"##,
    );
}

/// `iter`, `get`, `first` and `last` of an `@soa` list put `Copy` elements together from their columns. Other
/// elements cannot be lent, which is an error at the call.
#[test]
fn soa_lists_have_iterators() {
    check_cases(
        r##"
=== soa_iter_map | 6,(1, 4),4,5,3.1.,1,true,4,3,0
@derive(Copy)
@soa type P { a: i64, b: i64 }
fn total(ps: List[P]) -> i64 { ps.iter().map(fn(p: P) => p.b).sum() }
fn main() {
    let io = BlockingIo.new()
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    ps.push(P(a: 3, b: 4))
    let n = alloc_count()
    io.println(f"{total(ps)}")
    for (i, p) in ps.iter().enumerate().skip(1usize) { io.println(f"({i}, {p.b})") }
    io.println(f"{ps.iter().filter(fn(p) => p.a > 1).map(fn(p) => p.b).sum()}")
    io.println(f"{ps.iter().zip(ps.iter()).fold(3, fn(acc, q) => acc + q.0.b * q.1.a - q.0.a * q.1.a + 1 - 1 - q.0.b + q.0.a)}")
    for p in ps.iter().rev() { io.print(f"{p.a}.") }
    io.println("")
    io.println(f"{ps.first().unwrap().a}")
    io.println(f"{ps.get(2usize).is_none()}")
    io.println(f"{ps.last().unwrap().b}")
    match ps.iter().find(fn(p) => p.a == 3) { Some(p) => io.println(f"{p.a}"), None => {} }
    io.println(f"{alloc_count() - n}")
}
=== soa_iter_stale | E0041
@derive(Copy)
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    let it = ps.iter()
    ps.push(P(a: 1, b: 2))
    let n = it.count()
}
=== soa_iter_moved | E0041
@derive(Copy)
@soa type P { a: i64, b: i64 }
fn main() {
    let ps = List[P].new()
    let it = ps.iter()
    let qs = ps
    let n = it.count()
}
=== soa_iter_temp | 3
@derive(Copy)
@soa type P { a: i64, b: i64 }
fn mk() -> List[P] {
    var ps = List[P].new()
    ps.push(P(a: 3, b: 4))
    ps
}
fn main() { BlockingIo.new().println(f"{mk().iter().map(fn(p) => p.a).sum()}") }
=== soa_iter_temp_stale | E0041
@derive(Copy)
@soa type P { a: i64, b: i64 }
fn mk() -> List[P] { List[P].new() }
fn main() {
    let it = mk().iter()
    let n = it.count()
}
=== soa_iter_str | E0041
@derive(Copy)
@soa type P { a: Str, b: i64 }
fn main() {
    let io = BlockingIo.new()
    var ps = List[P].new()
    let o = { let s = "x".to_string()
        ps.push(P(a: s.as_str(), b: 1))
        ps.iter().find(fn(p) => true) }
    match o { Some(p) => io.println(p.a), None => {} }
}
=== soa_iter_capture | 7
@derive(Copy)
@soa type P { a: i64, b: i64 }
type W { ps: List[P] }
fn main() {
    let io = BlockingIo.new()
    var w = W(ps: List[P].new())
    w.ps.push(P(a: 3, b: 4))
    let f = fn() => w.ps.iter().map(fn(p) => p.a + p.b).sum()
    io.println(f"{f()}")
}
=== soa_iter_owned | E0037
@soa type P { a: String, b: i64 }
fn main() {
    let ps = List[P].new()
    let n = ps.iter().map(fn(p) => p.b).sum()
}
=== soa_iter_owned_loop | 5
@soa type P { a: String, b: i64 }
fn main() {
    let io = BlockingIo.new()
    var ps = List[P].new()
    ps.push(P(a: "x".to_string(), b: 5))
    var n = 0
    for p in ps.iter() { n += p.b }
    io.println(f"{n}")
}
=== soa_get_owned | E0037
@soa type P { a: String, b: i64 }
fn main() {
    let ps = List[P].new()
    let n = ps.get(0usize).is_none()
}
=== soa_remove | E0037
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    let p = ps.remove(0usize)
}
"##,
    );
}

/// A `Map` or `Set` with `String` keys is searched by `Str`, without an allocation.
#[test]
fn string_keys_are_found_by_str() {
    check_cases(
        r##"
=== pado_ok | 0,ok
fn main() {
    let io = BlockingIo.new()
    var m = Map[String, i64].new()
    var set = Set[String].new()
    assert(m.get("a").is_none() && !m.contains_key("a") && m.remove("a").is_none())
    for i in 0..500 {
        let _ = m.insert(f"key {i}".to_string(), i)
        let _ = set.insert(f"key {i}".to_string())
    }
    let line = "GET key 77 key 499 key 500".to_string()
    let owned = "key 5".to_string()
    let n = alloc_count()
    assert(m.get(line.as_str()[checked 4..10]).unwrap() == 77)
    assert(m.contains_key(line.as_str()[checked 11..18]) && !m.contains_key(line.as_str()[checked 19..26]))
    assert(m.get(owned).unwrap() == 5 && m.contains_key(owned) && m.get("").is_none())
    assert(set.contains("key 1") && !set.contains("key"))
    for i in 0..200 {
        let s = line.as_str()[checked 4..10]
        assert(m.contains_key(s) == (i == 0))
        assert(m.remove(s).is_some() == (i == 0))
        assert(set.remove(s) == (i == 0))
    }
    io.println(f"{alloc_count() - n}")
    assert(m.len() == 499usize && set.len() == 499usize)
    for i in 0..500 {
        let k = f"key {i}".to_string()
        assert(m.contains_key(k.as_str()) == (i != 77))
        assert(m.remove(k.as_str()).is_some() == (i != 77))
    }
    assert(m.is_empty())
    let _ = m.insert("key 77".to_string(), 1)
    var b = Map[String, String].new()
    let _ = b.insert("k".to_string(), "ok".to_string())
    var u = Map[String, u8].new()
    let _ = u.insert("k".to_string(), 1u8)
    assert(u.get("k").unwrap() == 1u8 && m.get("key 77").unwrap() == 1)
    match b.get("k") { Some(v) => io.println(v.as_str()), None => {} }
}
=== pado_remove_view | E0010
fn main() {
    var m = Map[String, i64].new()
    let _ = m.insert("a".to_string(), 1)
    for k in m.keys() { let _ = m.remove(k.as_str()) }
}
=== pado_held | E0041
fn main() {
    var m = Map[String, String].new()
    let v = m.get("a")
    let _ = m.remove("a")
    assert(v.is_none())
}
=== pado_other_key | E0006
fn main() {
    var m = Map[i64, i64].new()
    let v = m.get("a")
}
=== pado_private | E0021
fn main() {
    var m = Map[i64, i64].new()
    let v = m.get_str("a")
}
"##,
    );
}

/// `for x in w.get()`, where `get` lends the list.
#[test]
fn a_loop_over_a_list_that_a_call_lends() {
    check_cases(
        r##"
=== lent_for | get,a,bb,get,3,7,4
type P { x: i64, y: i64 }
type W { l: List[String], n: List[i64], ps: List[P] }
impl W {
    fn get(self, io: BlockingIo) -> let List[String] { io.println("get")
        self.l }
    fn nums(self) -> let List[i64] { self.n }
    fn all(self) -> let W { self }
}
fn main() {
    let io = BlockingIo.new()
    var w = W(l: List[String].new(), n: List[i64].new(), ps: List[P].new())
    w.l.push("a".to_string())
    w.l.push("bb".to_string())
    w.n.push(3)
    w.n.push(4)
    w.ps.push(P(x: 4, y: 5))
    for x in w.get(io) { io.println(x.as_str()) }
    var b = 0usize
    for x in w.get(io) { b += x.byte_len() }
    io.println(f"{b}")
    var n = 0
    for x in w.nums() { n += x }
    io.println(f"{n}")
    for p in w.all().ps { io.println(f"{p.x}") }
}
=== lent_for_lock | 6
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(List[i64].new())
    m.lock().value_mut().push(2)
    m.lock().value_mut().push(4)
    var n = 0
    for x in m.lock().value() { n += x }
    io.println(f"{n}")
}
=== lent_for_change | E0041
type W { l: List[String] }
impl W { fn get(self) -> let List[String] { self.l } }
fn main() {
    var w = W(l: List[String].new())
    for x in w.get() { w.l.push(x.clone()) }
}
=== lent_for_move | E0011
type W { l: List[String] }
impl W { fn get(self) -> let List[String] { self.l } }
fn main() {
    var w = W(l: List[String].new())
    var o = List[String].new()
    for x in w.get() { o.push(move x) }
}
"##,
    );
}

/// `par for x in xs` lends its elements like a plain `for`.
#[test]
fn par_for_lends_its_elements() {
    check_cases(
        r##"
=== fields | 1225
type P { name: String, n: i64 }
fn main() {
    var ps = List[P].new()
    for i in 0..50 { ps.push(P(name: String.from_str("a long string"), n: i)) }
    let n = par for(grain: 1) p in ps reduce(+: 0) { p.n }
    BlockingIo.new().println(f"{n}")
}
=== options | 50,50
fn main() {
    var ps = List[Option[String]].new()
    for i in 0..50 { ps.push(Option.Some(String.from_str("a long string that must live on the heap, yes"))) }
    BlockingIo.new().println(f"{ps.len()}")
    let n = par for(grain: 1) p in ps reduce(+: 0) { match p { Option.Some(s) => 1
        Option.None => 0 } }
    BlockingIo.new().println(f"{n}")
}
=== moved out | E0011
fn main() {
    var ps = List[String].new()
    for i in 0..50 { ps.push(String.from_str("a long string that must live on the heap, yes")) }
    let v = ps.as_slice()
    par for p in v { let t = p }
    BlockingIo.new().println("done")
}
=== moved out in a reduce | E0011
fn main() {
    var xs = List[String].new()
    for i in 0..100 { xs.push(String.from_str("a long string that must live on the heap, yes")) }
    let n = par for(grain: 1) s in xs reduce(+: 0) { let t = s
      t.byte_len().wrapping_to_i64() }
    BlockingIo.new().println(f"{n}")
}
=== a field moved out | E0011
type P { name: String, n: i64 }
fn main() {
    var ps = List[P].new()
    par for p in ps { let t = p.name }
}
=== changed | E0008
fn main() {
    var ps = List[String].new()
    ps.push("abc".to_string())
    par for p in ps { p.push_str("x") }
}
=== the list changed under it | E0041
fn main() {
    var ps = List[String].new()
    par for (i, p) in ps { ps[i] = String.new()
        assert(p.is_empty()) }
}
=== atomics | 64
use std.sync.AtomicI64
use std.sync.Ordering
fn main() {
    var ps = List[AtomicI64].new()
    for i in 0..64 { ps.push(AtomicI64.new(0)) }
    let v = ps.as_slice()
    par for(grain: 1) a in v { let _ = a.fetch_add(1, Ordering.Relaxed) }
    var s = 0
    for a in ps { s += a.load(Ordering.Relaxed) }
    BlockingIo.new().println(f"{s}")
}
=== mutexes | 3
use std.sync.Mutex
fn main() {
    let ps = [Mutex.new(0), Mutex.new(0), Mutex.new(0)]
    par for(grain: 1) m in ps { var g = m.lock()
       g.value_mut() = g.value() + 1 }
    var s = 0
    for i in 0usize..3usize { let g = ps[i].lock()
      s += g.value() }
    BlockingIo.new().println(f"{s}")
}
"##);
}

/// `retain`, the sorts and the lookups lend their elements: a change through a `Mutex` or an atomic
/// is there afterwards, and nothing is freed twice.
#[test]
fn callbacks_get_the_elements_themselves() {
    check_cases(
        r##"
=== retain Mutex | 51
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    var xs = List[Mutex[String]].new()
    for i in 0..50 { xs.push(Mutex.new(String.from_str("a long string that must live on the heap, yes"))) }
    xs.retain(fn(m: Mutex[String]) -> bool {
        var g = m.lock()
        g.value_mut() = String.from_str("another long string that lives on the heap, yes yes")
        true })
    var n = 0usize
    { let g = xs[checked 3usize].lock()
      n = g.value().byte_len() }
    io.println(f"{n}")
}
=== sort_by Mutex | 51
use std.sync.Mutex
fn main() {
    let io = BlockingIo.new()
    var xs = List[Mutex[String]].new()
    for i in 0..50 { xs.push(Mutex.new(String.from_str("a long string that must live on the heap, yes"))) }
    xs.sort_by(fn(m: Mutex[String], k: Mutex[String]) -> bool {
        var g = m.lock()
        g.value_mut() = String.from_str("another long string that lives on the heap, yes yes")
        false })
    var n = 0usize
    { let g = xs[checked 3usize].lock()
      n = g.value().byte_len() }
    io.println(f"{n}")
}
=== retain atomic | 10
use std.sync.AtomicI64
use std.sync.Ordering
fn main() {
    let io = BlockingIo.new()
    var xs = List[AtomicI64].new()
    for i in 0..10 { xs.push(AtomicI64.new(0)) }
    xs.retain(fn(a: AtomicI64) -> bool { let _ = a.fetch_add(1, Ordering.Relaxed)
        true })
    var s = 0
    for a in xs { s += a.load(Ordering.Relaxed) }
    io.println(f"{s}")
}
=== retain drops the others | 5 9
fn main() {
    var xs = List[String].new()
    for i in 0..10 { xs.push(f"{i} is a string on the heap, with some more text".to_string()) }
    var i = 0
    xs.retain(fn[&i](s: String) -> bool {
        i += 1
        i % 2 == 0 })
    BlockingIo.new().println(f"{xs.len()} {xs[checked 4usize].as_str()[checked 0usize..1usize]}")
}
=== all sorts | true 1,true 1,true 1,true 1
use std.sync.AtomicI64
use std.sync.Ordering
type K { hits: AtomicI64, id: i64 }
impl Eq for K { fn eq(self, o: K) -> bool { self.id == o.id } }
impl Ord for K {
    fn lt(self, o: K) -> bool {
        let _ = self.hits.fetch_add(1, Ordering.Relaxed)
        let _ = o.hits.fetch_add(1, Ordering.Relaxed)
        self.id < o.id }
}
fn keys() -> List[K] {
    var xs = List[K].new()
    for i in 0..100 { xs.push(K(hits: AtomicI64.new(0), id: (i * 37) % 100)) }
    xs
}
fn show(io: Io, xs: List[K]) {
    var ok = true
    var least = 1000
    for i in 0usize..xs.len() {
        ok = ok && xs[i].id == i.wrapping_to_i64()
        let n = xs[i].hits.load(Ordering.Relaxed)
        if n < least { least = n }
    }
    let low = if least > 0 { 1 } else { 0 }
    io.println(f"{ok} {low}")
}
fn main() {
    let io = BlockingIo.new()
    var a = keys()
    a.sort()
    show(io, a)
    var b = keys()
    b.sort_unstable()
    show(io, b)
    var c = keys()
    c.sort_unstable_by(fn(x: K, y: K) => x < y)
    show(io, c)
    var d = keys()
    d.sort_by_key(fn(x: K) -> i64 {
        let _ = x.hits.fetch_add(1, Ordering.Relaxed)
        x.id })
    show(io, d)
}
"##);
}
