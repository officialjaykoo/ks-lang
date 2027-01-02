//! Values used in place: borrows, temporaries and copies.

use std::process::Command;

use super::check_cases;

/// A loop or match over a field leaves the other fields free, and nothing may change what it reads.
#[test]
fn a_loop_or_match_holds_only_what_it_reads() {
    check_cases(
        r##"
=== fld_for | 3,3
type W { xs: List[String], n: i64 }
fn main() {
    let io = BlockingIo.new()
    var w = W(xs: List[String].new(), n: 0)
    w.xs.push("a".to_string())
    w.xs.push("bb".to_string())
    for x in w.xs { w.n += x.byte_len().wrapping_to_i64() }
    io.println(f"{w.n}")
    w.n = 0
    for x in w.xs.iter() { w.n += x.byte_len().wrapping_to_i64() }
    io.println(f"{w.n}")
}
=== fld_slice | 12
type W { xs: List[i64], n: i64 }
fn main() {
    let io = BlockingIo.new()
    var w = W(xs: List[i64].new(), n: 0)
    w.xs.push(1)
    w.xs.push(2)
    for x in w.xs { w.n += x }
    for x in w.xs.iter() { w.n += x }
    for x in w.xs[0..2] { w.n += x }
    for x in w.xs.as_slice() { w.n += x }
    io.println(f"{w.n}")
}
=== fld_itermut | 2,3
type W { xs: List[i64], n: i64 }
fn main() {
    let io = BlockingIo.new()
    var w = W(xs: List[i64].new(), n: 0)
    w.xs.push(1)
    w.xs.push(2)
    for m in w.xs.iter_mut() { m.with_mut(fn[&w](inout v) { v += 1 }) }
    for m in w.xs.iter_mut() { w.n += 1 }
    io.println(f"{w.n}")
    io.println(f"{w.xs[checked 1]}")
}
=== soa_ok | 2,30
@soa type P { a: i64, b: i64 }
type W { ps: List[P], n: i64 }
fn main() {
    let io = BlockingIo.new()
    var w = W(ps: List[P].new(), n: 0)
    w.ps.push(P(a: 1, b: 2))
    w.ps.push(P(a: 3, b: 4))
    for p in w.ps { w.n += 1 }
    io.println(f"{w.n}")
    for m in w.ps.iter_mut() {
        w.n += 1
        m.with_mut(fn(inout p) { p.a = p.a * 10 })
    }
    io.println(f"{w.ps[1].a}")
}
=== soa_write_elem | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    for p in ps { ps[0].a = 5 }
}
=== soa_push | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    for p in ps { ps.push(P(a: 1, b: 2)) }
}
=== soa_iter_write | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    for p in ps.iter() { ps[0].a = 5 }
}
=== soa_itermut_write | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    for m in ps.iter_mut() { ps[0].a = 5 }
}
=== soa_itermut_clear | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    for m in ps.iter_mut() { ps.clear() }
}
=== soa_nested_mut | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    for m in ps.iter_mut() { for k in ps.iter_mut() { k.with_mut(fn(inout p) { p.a = 1 }) } }
}
=== soa_closure | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    var f = fn[&ps]() { ps[0].a = 5 }
    for p in ps { f() }
}
=== soa_sortkey | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: 1, b: 2))
    ps.sort_by_key(fn(x) { ps[0].a = 1
        x.a })
}
=== aos_push | E0041
fn main() {
    var xs = List[String].new()
    xs.push("a".to_string())
    for x in xs { xs.push("b".to_string()) }
}
=== aos_replace | E0041
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    for x in xs { xs = List[i64].new() }
}
=== aos_iter_push | E0041
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    for x in xs.iter() { xs.push(2) }
}
=== aos_slice_push | E0041
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    for x in xs[0..1] { xs.push(2) }
}
=== aos_move | E0041
fn eat(move x: List[String]) {}
fn main() {
    var xs = List[String].new()
    xs.push("a".to_string())
    for x in xs { eat(move xs)
        break }
}
=== elem_use | E0041
fn main() {
    var xs = List[String].new()
    xs.push("a".to_string())
    for x in xs { xs[0] = "b".to_string()
        assert(x.byte_len() == 1usize) }
}
=== bytes_loop | E0041
fn main() {
    var s = "abc".to_string()
    for b in s.as_bytes() { s = "x".to_string() }
}
=== itermut_use | E0041
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    for m in xs.iter_mut() { xs[0] = 4
        m.with_mut(fn(inout v) { v = 1 }) }
}
=== match_write | E0041
enum E { A(s: String), B }
fn main() {
    var e = E.A("x".to_string())
    match e {
        E.A(s) => { e = E.B
            assert(s.byte_len() == 1usize) }
        E.B => {}
    }
}
=== match_ok | 5
enum E { A(s: String), B }
type W { e: E, n: i64 }
fn main() {
    let io = BlockingIo.new()
    var w = W(e: E.A("x".to_string()), n: 4)
    match w.e {
        E.A(s) => { w.n += s.byte_len().wrapping_to_i64() }
        E.B => {}
    }
    io.println(f"{w.n}")
}
=== match_move | E0041
enum E { A(s: String), B }
fn eat(move e: E) {}
fn main() {
    var e = E.A("x".to_string())
    match e {
        E.A(s) => { eat(move e)
            assert(s.byte_len() == 1usize) }
        E.B => {}
    }
}
=== withmut_field | 7
use std.rc.Rc
use std.sync.Mutex
type W { m: Mutex[i64], n: i64 }
type P { a: Rc[i64], n: i64 }
fn main() {
    let io = BlockingIo.new()
    var p = P(a: Rc.new(3), n: 4)
    let n = p.a.with_ref(fn[&p](x) { p.n += x
        p.n })
    io.println(f"{n}")
}
=== rc_makemut | E0040
use std.rc.Rc
fn main() {
    var a = Rc.new(3)
    a.make_mut(fn[&a](inout x) { a = Rc.new(4) })
}
=== map_loop | E0041
fn main() {
    var m = Map[i64, i64].new()
    let _ = m.insert(1, 2)
    for (k, v) in m.iter() { let _ = m.insert(k + 1, v) }
}
=== chunk_iter | E0041
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    for (i, x) in xs.iter().enumerate() { xs.push(2) }
}
"##,
    );
}

/// Indexing and reading fields of a value that has no name.
#[test]
fn temporaries_can_be_indexed() {
    check_cases(
        r##"
=== temps | 2,2,30,1,7,9,2,b
type H { xs: Array[i64, 2] }
fn tail(xs: Slice[i64]) -> Slice[i64] { xs[checked 1..3] }
fn arr() -> Array[i64, 3] { [7, 8, 9] }
fn mk() -> H { H(xs: [1, 2]) }
fn lst() -> List[i64] {
    var l = List[i64].new()
    l.push(9)
    l
}
fn strs(xs: Slice[String]) -> Slice[String] { xs[checked 1..2] }
fn main() {
    let io = BlockingIo.new()
    var a = [1, 2, 3, 4]
    io.println(f"{tail(a[0..4])[checked 0]}")
    io.println(f"{a[0..4][1]}")
    a[2] = 30
    io.println(f"{a[2]}")
    io.println(f"{mk().xs[0]}")
    io.println(f"{arr()[0]}")
    io.println(f"{lst()[checked 0]}")
    let g = fn(i: usize) => a[0..4][checked i]
    io.println(f"{g(1)}")
    var s = List[String].new()
    s.push("a".to_string())
    s.push("b".to_string())
    io.println(strs(s.as_slice())[checked 0].as_str())
}
=== temp_nested | 4,40,45
fn main() {
    let io = BlockingIo.new()
    var m = List[List[i64]].new()
    var r = List[i64].new()
    r.push(3)
    r.push(4)
    m.push(move r)
    io.println(f"{m[0][checked 0..2][1]}")
    m[0].as_slice_mut()[checked 1] = 40
    io.println(f"{m[0][checked 1]}")
    m[0].as_slice_mut()[checked 1] += 5
    io.println(f"{m[0][checked 1]}")
}
=== temp_oob | trap
fn main() {
    var a = [1, 2, 3, 4]
    assert(a[0..2][checked 3] == 0)
}
=== temp_ro | E0006
fn arr() -> Array[i64, 3] { [7, 8, 9] }
fn main() { arr()[0] = 3 }
=== temp_ro2 | E0006
fn tail(xs: Slice[i64]) -> Slice[i64] { xs[1..3] }
fn main() {
    var a = [1, 2, 3, 4]
    tail(a[0..4])[0] = 3 }
=== temp_stale | E0041
fn tail(xs: Slice[Str]) -> Slice[Str] { xs[1..3] }
fn main() {
    var a = List[Str].new()
    var s = "x".to_string()
    a.push("a")
    a.push(s.as_str())
    a.push("c")
    let q = tail(a[0..3])[0]
    s = "zz".to_string()
    assert(q == "x")
}
=== field_temp | 4,5
type P { a: i64, b: Str }
type D { a: i64, b: String }
fn mk() -> P { P(a: 4, b: "hello") }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{mk().a}")
    io.println(f"{mk().b.byte_len()}")
}
=== field_temp_drop | E0006
type D { a: i64, b: String }
fn mk() -> D { D(a: 4, b: "hello".to_string()) }
fn main() { let n = mk().a }
"##,
    );
}

/// `fs[i](x)`, and values that `[move x]` copies.
#[test]
fn elements_are_called_and_copies_stay_usable() {
    check_cases(
        r##"
=== callidx | 3,4,6,8,3,5
type W { fs: List[Box[fn(i64) -> i64]] }
fn inc(x: i64) -> i64 { x + 1 }
fn main() {
    let io = BlockingIo.new()
    var fs = List[Box[fn(i64) -> i64]].new()
    fs.push(Box.new(fn(x: i64) -> i64 => x + 1))
    fs.push(Box.new(fn(x: i64) -> i64 => x * 2))
    let i = 0usize
    io.println(f"{fs[i](2)}")
    io.println(f"{fs[1](2)}")
    io.println(f"{fs[i + 1](3)}")
    let g = fn(k: usize) -> i64 => fs[checked k](4)
    io.println(f"{g(1usize)}")
    var w = W(fs: move fs)
    io.println(f"{w.fs[i](2)}")
    let ps = (1usize, 2)
    var ws = List[W].new()
    ws.push(move w)
    assert(ws[0].fs[checked ps.0](5) == 10)
    let t = [inc, inc]
    io.println(f"{t[i](4)}")
}
=== callidx_oob | trap
fn inc(x: i64) -> i64 { x + 1 }
fn main() {
    let t = [inc, inc]
    let i = 5usize
    let n = t[checked i](4)
}
=== callidx_bad | E0006
fn main() {
    let t = [1, 2]
    let n = t[0](4)
}
=== movecopy | 5,6,7,5
fn main() {
    let io = BlockingIo.new()
    let a = 5
    let f = fn[move a]() -> i64 => a
    io.println(f"{a}")
    var b = 6
    var g = fn[move b]() -> i64 { b += 1
        b }
    io.println(f"{b}")
    io.println(f"{g()}")
    io.println(f"{f()}")
}
=== move_str | E0011
fn main() {
    let a = "x".to_string()
    let f = fn[move a]() -> usize => a.byte_len()
    assert(a.byte_len() == 1usize)
}
=== excl2 | E0011
fn main() {
    var a = List[i64].new()
    a.push(1)
    let s = a.as_slice_mut()
    let f = fn[move s]() { s[0] = 4 }
    s[0] = 3
}
"##,
    );
}

/// An element of a temporary list moves out; every other non-`Copy` element is rejected.
#[test]
fn indexing_a_temporary_never_copies() {
    check_cases(
        r##"
=== t_move | b,drop a,drop c,1,drop b
type D { n: String }
impl Drop for D { fn drop(inout self) { show("drop ")
 show(self.n.as_str())
 show("\n") } }
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
fn mk() -> List[String] { var xs = List[String].new()
 xs.push("a".to_string())
 xs.push("b".to_string())
 xs }
fn ds() -> List[D] { var xs = List[D].new()
 xs.push(D(n: "a".to_string()))
 xs.push(D(n: "b".to_string()))
 xs.push(D(n: "c".to_string()))
 xs }
fn main() { let io = BlockingIo.new()
 let s = mk()[checked 1]
 io.println(s.as_str())
 let d = ds()[checked 1]
 io.println(f"{mk()[checked 0].byte_len()}")
}
=== t_oob | trap
fn mk() -> List[String] { List[String].new() }
fn main() { let s = mk()[checked 0] }
=== t_copy | 5,x
fn mk() -> List[i64] { var l = List[i64].new()
 l.push(5)
 l }
fn ms() -> List[Str] { var l = List[Str].new()
 l.push("x")
 l }
fn main() { let io = BlockingIo.new()
 io.println(f"{mk()[checked 0]}")
 io.println(ms()[checked 0]) }
=== t_nocopy | 7
type N { b: Box[i64] }
fn mk() -> List[N] { var l = List[N].new()
 l.push(N(b: Box.new(7)))
 l }
fn main() { let x = mk()[checked 0]
 BlockingIo.new().println(f"{x.b.value()}") }
=== t_nested | bb,a
fn mk() -> List[List[String]] { var l = List[List[String]].new()
 var r = List[String].new()
 r.push("a".to_string())
 r.push("bb".to_string())
 l.push(move r)
 l }
fn ix() -> List[usize] { var l = List[usize].new()
 l.push(1usize)
 l }
fn main() { let io = BlockingIo.new()
 let s = mk()[checked 0][checked ix()[checked 0]]
 io.println(s.as_str())
 match Some(mk()[checked 0][checked 0]) { Some(q) => io.println(q.as_str()), None => {} } }
=== t_view | E0011
fn t(xs: Slice[String]) -> Slice[String] { xs }
fn main() { var xs = List[String].new()
 xs.push("a".to_string())
 let s = t(xs.as_slice())[0] }
=== t_view2 | E0011
fn eat(move s: String) {}
fn main() { var xs = List[String].new()
 xs.push("a".to_string())
 eat(xs[0..1][0]) }
=== t_view_ok | 1,a
fn t(xs: Slice[String]) -> Slice[String] { xs }
fn main() { let io = BlockingIo.new()
 var xs = List[String].new()
 xs.push("a".to_string())
 io.println(f"{t(xs.as_slice())[checked 0].byte_len()}")
 let s = t(xs.as_slice())[checked 0].clone()
 io.println(s.as_str()) }
=== t_deque | E0011
use std.collections.Deque
fn mk() -> Deque[String] { var xs = Deque[String].new()
 xs.push_back("a".to_string())
 xs }
fn main() { let s = mk()[0] }
=== t_arr | E0006
fn mk() -> Array[String, 1] { ["a".to_string()] }
fn main() { let s = mk()[0] }
=== t_soa | E0011
@soa type P { n: i64, s: String }
fn mk() -> List[P] { var l = List[P].new()
 l.push(P(n: 1, s: "x".to_string()))
 l.push(P(n: 2, s: "y".to_string()))
 l }
fn main() { let io = BlockingIo.new()
 let p = mk()[1]
 io.println(p.s.as_str())
 io.println(f"{p.n}") }
=== t_order | 1,2
fn mk(io: Io) -> List[String] { io.println("1")
 var l = List[String].new()
 l.push("a".to_string())
 l }
fn i(io: Io) -> usize { io.println("2")
 0usize }
fn main() { let io = BlockingIo.new()
 let s = mk(io)[checked i(io)] }
=== t_field | E0006
type W { xs: List[String] }
fn mk() -> W { W(xs: List[String].new()) }
fn main() { let s = mk().xs[0] }
=== t_strview | E0041
fn mk() -> List[String] { var l = List[String].new()
 l.push("a".to_string())
 l }
fn main() { let s = mk()[0].as_str()
 assert(s == "a") }
=== t_index | k
type W { s: String }
impl Index for W { type Idx = usize
 type Output = String
 fn index(self, i: usize) -> String { self.s.clone() } }
fn mk() -> W { W(s: "k".to_string()) }
fn main() { let s = mk()[0]
 BlockingIo.new().println(s.as_str()) }
"##,
    );
    let src = "fn mk() -> List[String] {\n var xs = List[String].new()\n xs.push(\"a\".to_string())\n xs }\nfn main() {\n let a = alloc_count()\n let l = mk()\n let b = alloc_count()\n let s = mk()[checked 0]\n assert(alloc_count() - b == b - a) }\n";
    let file = std::env::temp_dir().join(format!("pado_accepted_no_copy_{}.pa", std::process::id()));
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["run", "--count-allocs"]).arg(&file).output().expect("run pado");
    let _ = std::fs::remove_file(&file);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// Part of another value is used in place. Owning it takes a written `.clone()`.
#[test]
fn a_part_of_a_value_is_never_copied_silently() {
    check_cases(
        r##"
=== copy_list | E0011
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    let s = xs[0]
    io.println(s)
}
=== copy_use | 1,a,true,a!
fn main() {
    let io = BlockingIo.new()
    var xs: List[String] = List[String].new()
    xs.push("a".to_string())
    io.println(f"{xs[0].byte_len()}")
    io.println(f"{xs[0]}")
    io.println(f"{xs[0] == xs[0]}")
    let s = xs[0].clone()
    io.println(f"{s}!")
}
=== copy_deque_use | a,1,0
use std.collections.Deque
fn main() {
    let io = BlockingIo.new()
    var q = Deque[String].new()
    q.push_back("a".to_string())
    let n = alloc_count()
    io.println(q[0].as_str())
    io.println(f"{q[0].byte_len()}")
    io.println(f"{alloc_count() - n}")
}
=== copy_deque | E0011
use std.collections.Deque
fn main() {
    var q = Deque[String].new()
    q.push_back("a".to_string())
    let s = q[0]
}
=== copy_deque_set | E0008
use std.collections.Deque
fn main() {
    var q = Deque[String].new()
    q.push_back("a".to_string())
    q[0] = "b".to_string()
}
=== copy_deque_part | b,1
use std.collections.Deque
fn main() {
    let io = BlockingIo.new()
    var q = Deque[(String, i64)].new()
    q.push_back(("b".to_string(), 1))
    io.println(q[0].0.as_str())
    for x in q.iter() { io.println(f"{x.1}") }
}
=== copy_array | E0011
fn f(a: Array[String, 1]) -> String { a[0] }
fn main() { }
=== copy_field | E0011
type P { name: String }
impl P { fn n(self) -> String { self.name } }
fn main() {
    let io = BlockingIo.new()
        io.println(P(name: "a".to_string()).n()) }
=== copy_match | x,2
type E { }
enum T { A(String), B }
fn main() {
    let io = BlockingIo.new()
    var ts = List[T].new()
    ts.push(T.A("x".to_string()))
    match ts[0] { T.A(s) => io.println(s.as_str()), T.B => {} }
    ts.push(T.B)
    io.println(f"{ts.iter().filter(fn(t) => match t { T.A(s) => s.byte_len() == 1usize, T.B => true }).count()}")
}
=== copy_captured | 2,3,0
fn main() {
    let io = BlockingIo.new()
    var m = List[List[i64]].new()
    var r = List[i64].new()
    r.push(5)
    r.push(6)
    m.push(move r)
    m.push(List[i64].new())
    let n = alloc_count()
    let len = fn(i: usize) -> usize => m[checked i].len()
    let a = len(0usize)
    let d = alloc_count() - n
    let add = fn[&m](x: i64) { m[checked 0usize].push(x) }
    add(7)
    io.println(f"{a}")
    io.println(f"{m[checked 0].len()}")
    io.println(f"{d}")
}
=== copy_captured_elem | E0011
fn main() {
    var m = List[String].new()
    let get = fn(i: usize) -> String => m[i]
}
=== copy_captured_ref | E0011
fn main() {
    var m = "a".to_string()
    let get = fn[&m]() -> String => m
}
=== copy_match_part | a,1
use std.collections.Deque
fn main() {
    let io = BlockingIo.new()
    var q = Deque[String].new()
    q.push_back("a".to_string())
    let show = fn() { io.println(q[0].as_str()) }
    show()
    let o: Option[(String, i64)] = Some(("x".to_string(), 1))
    let n = alloc_count()
    let s = match o { Some(p) => p.0, None => String.new() }
    io.println(f"{s.byte_len().wrapping_to_i64() + (alloc_count() - n).wrapping_to_i64()}")
}
=== copy_match_moved | E0011
fn main() {
    let o: Option[(String, i64)] = Some(("x".to_string(), 1))
    let s = match o { Some(p) => p.0, None => String.new() }
    let t = match o { Some(p) => p.1, None => 0 }
}
=== copy_soa | E0011
@derive(Clone)
@soa type P { a: String, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: "x".to_string(), b: 1))
    let p = ps[0]
}
=== copy_soa_loop | E0011
@derive(Clone)
@soa type P { a: String, b: i64 }
fn main() {
    var ps = List[P].new()
    for p in ps.iter() { let q = p }
}
"##,
    );
}

/// The temporaries of a `for` header live until the loop ends, and are dropped then.
#[test]
fn loops_run_over_views_of_temporaries() {
    check_cases(
        r##"
=== tmp_ok | 1,2,a,b,0a,1b,2,3,5,8,x,y,3,a
use std.sync.Mutex
fn names() -> List[String] { var l = List[String].new()
    l.push("a".to_string())
    l.push("b".to_string())
    l }
fn first() -> String { for x in names()[..] { return x.clone() }
    "none".to_string() }
fn main() {
    let io = BlockingIo.new()
    for x in [1, 2][..] { io.println(f"{x}") }
    for x in names()[..] { io.println(x.as_str()) }
    for (i, x) in names().iter().enumerate() { io.println(f"{i}{x}") }
    for x in [1, 2][..].iter().map(fn(x: i64) => x + 1) { io.println(f"{x}") }
    for x in [5, 6, 7, 8][..] { if x == 6 { continue }
        if x == 7 { continue }
        io.println(f"{x}") }
    for w in "x y z".to_string().as_str().split(" ") { if w == "z" { break }
        io.println(w) }
    let m = Mutex.new(names())
    var n = 0usize
    for x in m.lock().value().iter() { n += x.byte_len() }
    for x in m.lock().value()[checked 1..] { n += x.byte_len() }
    io.println(f"{n}")
    io.println(first().as_str())
}
=== tmp_drop | 1 0,2 0,after 1,1 1,end 2
use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
type Noisy { drops: Arc[AtomicI64], l: List[i64] }
impl Drop for Noisy { fn drop(inout self) { let _ = self.drops.get().fetch_add(1, Ordering.SeqCst) } }
impl Noisy { fn all(self) -> Slice[i64] { self.l[..] } }
fn make(drops: Arc[AtomicI64]) -> Noisy { var l = List[i64].new()
    l.push(1)
    l.push(2)
    Noisy(drops: drops.clone(), l: move l) }
fn main() {
    let io = BlockingIo.new()
    let drops = Arc.new(AtomicI64.new(0))
    for x in make(drops).all() { io.println(f"{x} {drops.get().load(Ordering.SeqCst)}") }
    io.println(f"after {drops.get().load(Ordering.SeqCst)}")
    for x in make(drops).all() { io.println(f"{x} {drops.get().load(Ordering.SeqCst)}")
        break }
    io.println(f"end {drops.get().load(Ordering.SeqCst)}")
}
=== tmp_once | a,b,1
use std.sync.AtomicI64
use std.sync.Ordering
type Names { l: List[String], calls: AtomicI64 }
impl Names { fn get(self) -> let List[String] { let _ = self.calls.fetch_add(1, Ordering.SeqCst)
    self.l } }
fn main() {
    let io = BlockingIo.new()
    var l = List[String].new()
    l.push("a".to_string())
    l.push("b".to_string())
    let names = Names(l: move l, calls: AtomicI64.new(0))
    for x in names.get().iter() { io.println(x.as_str()) }
    io.println(f"{names.calls.load(Ordering.SeqCst)}")
}
=== tmp_changed | E0041
fn main() {
    let io = BlockingIo.new()
    var xs = [1, 2]
    for x in xs[..] { xs[0] = 3
        io.println(f"{x}") }
}
=== tmp_grown | E0041
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(2usize, 1)
    for x in xs.iter().map(fn(x: i64) => x + 1) { xs.push(x) }
}
=== tmp_kept | E0041
fn main() {
    let io = BlockingIo.new()
    var last = "none"
    for w in "x y".to_string().as_str().split(" ") { last = w }
    io.println(last)
}
"##,
    );
}

/// A new value can be the receiver of a method that changes it. It dies when the statement ends.
#[test]
fn methods_that_change_a_new_value() {
    check_cases(
        r##"
=== recv_guards | 10,6,abc,2
use std.sync.Mutex
use std.sync.RwLock
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    l.write().value_mut() = 4
    l.write().value_mut() += 6
    let m = Mutex.new(List[i64].new())
    for i in 1..4 { m.lock().value_mut().push(i) }
    let s = Mutex.new("a".to_string())
    s.lock().value_mut().push_str("bc")
    var n = 0
    while m.lock().value().len() > 1usize {
        match m.lock().value_mut().pop() { Some(x) => { n += x }, None => {} }
    }
    m.lock().value_mut()[checked 0usize] += 1
    let ten = l.read().value()
    let text = s.lock().value().clone()
    io.println(f"{ten}")
    io.println(f"{n + 1}")
    io.println(text.as_str())
    let last = m.lock().value()[checked 0usize]
    io.println(f"{last}")
}
=== recv_drops | 1 1,2 12,1 12,none 1215
use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
type D { n: i64, log: Arc[AtomicI64] }
impl Drop for D { fn drop(inout self) { let old = self.log.get().load(Ordering.SeqCst)
    self.log.get().store(old * 10 + self.n, Ordering.SeqCst) } }
impl D {
    fn bump(inout self) -> i64 { self.n += 1
        self.n }
    fn add(inout self, by: i64) { self.n += by }
}
fn mk(n: i64, log: Arc[AtomicI64]) -> D { D(n: n, log: log.clone()) }
fn none() -> Option[i64] { None }
fn early(log: Arc[AtomicI64]) -> Option[i64] {
    mk(5, log).add(none()?)
    Some(1)
}
fn main() {
    let io = BlockingIo.new()
    let log = Arc.new(AtomicI64.new(0))
    for i in 0..2 {
        let n = mk(i, log).bump()
        io.println(f"{n} {log.get().load(Ordering.SeqCst)}")
    }
    if mk(0, log).bump() == 1 { io.println(f"1 {log.get().load(Ordering.SeqCst)}") }
    if early(log).is_none() { io.println(f"none {log.get().load(Ordering.SeqCst)}") }
}
=== recv_view | E0041
type B { xs: List[i64] }
impl B { fn list(inout self) -> inout List[i64] { self.xs } }
fn mk() -> B {
    var b = B(xs: List[i64].new())
    b.xs.push(1)
    b
}
fn main() {
    let v = mk().list().as_slice_mut()
    v[0usize] = 3
}
=== recv_tail | E00
type B { xs: List[i64] }
impl B { fn list(inout self) -> inout List[i64] { self.xs } }
fn mk() -> B {
    var b = B(xs: List[i64].new())
    b.xs.push(1)
    b
}
fn main() {
    let v = { mk().list().as_slice_mut() }
    v[0usize] = 3
}
=== recv_iter | E0041
fn main() {
    let io = BlockingIo.new()
    var xs = List[String].new()
    xs.push("a".to_string())
    let x = xs.iter().next()
    xs.push("b".to_string())
    match x { Some(s) => io.println(s.as_str()), None => {} }
}
=== recv_arg | E0041 & use of a temporary value after `o` changed
type W { s: Str }
impl Drop for W { fn drop(inout self) { assert(self.s.byte_len() > 0usize) } }
impl W { fn touch(inout self, n: i64) -> i64 { n } }
fn mk(s: Str) -> W { W(s: s) }
fn change(inout s: String) -> i64 {
    s.push_str("z")
    1
}
fn main() {
    var o = "abc".to_string()
    let n = mk(o.as_str()).touch(change(&o))
}
=== recv_io | E0043
use std.sync.Mutex
fn put(inout xs: List[i64], io: BlockingIo) { io.println("x") }
type L { xs: List[i64] }
impl L { fn put(inout self, io: BlockingIo) { io.println("x") } }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(L(xs: List[i64].new()))
    m.lock().value_mut().put(io)
}
=== recv_read_guard | E0004
use std.sync.RwLock
fn main() {
    let l = RwLock.new(1)
    l.read().value_mut() = 4
}
"##,
    );
}

/// `make()(x)`, a nested `[move x]`, a literal in a thread, and the length of a fixed array.
#[test]
fn small_programs_that_were_rejected() {
    check_cases(
        r##"
=== call_result | 5,3,made,9,2
type D { io: BlockingIo }
fn mk(n: i64) -> Box[fn(i64) -> i64] { Box.new(fn[move n](x: i64) -> i64 => x + n) }
fn mk2(n: i64) -> Box[fn(i64) -> Box[fn(i64) -> i64]] {
    Box.new(fn[move n](a: i64) -> Box[fn(i64) -> i64] => mk(a + n))
}
fn log(io: BlockingIo) -> Box[fn(i64) -> i64] {
    io.println("made")
    mk(0)
}
fn main() {
    let io = BlockingIo.new()
    let a = mk(2)(3)
    io.println(f"{a}")
    let b = mk2(1)(1)(1)
    io.println(f"{b}")
    let c = log(io)(9)
    io.println(f"{c}")
    let d = mk(mk(0)(1))(1)
    io.println(f"{d}")
}
=== call_result_no_fn | E00
fn mk() -> i64 { 1 }
fn main() { let x = mk()(2) }
=== nested_move | 11,12,11,1
fn main() {
    let io = BlockingIo.new()
    var x = 1
    let f = fn[move x]() -> i64 {
        let g = fn[move x]() -> i64 { x += 10
            x }
        let a = g()
        x += a
        x
    }
    let h = fn[move x]() -> Box[fn() -> i64] { Box.new(fn[move x]() -> i64 { x += 10
        x }) }
    let b = h()
    let first = b()
    io.println(f"{first}")
    let second = f()
    io.println(f"{second}")
    let third = h()()
    io.println(f"{third}")
    io.println(f"{x}")
}
=== nested_move_plain | E0026
fn main() {
    let x = 1
    let f = fn[move x]() -> i64 { let g = fn() -> i64 { x += 1
        x }
        g() }
    let a = f()
}
=== thread_literal | 3,2
use std.thread.thread_spawn
fn main() {
    let io = BlockingIo.new()
    let s = "abc"
    let t = thread_spawn(fn[move s]() -> usize => s.byte_len())
    let n = t.join()
    io.println(f"{n}")
    let f: Box[fn() -> usize + Sendable + Sync] = Box.new(fn[move s]() -> usize => s.byte_len() - 1usize)
    let u = thread_spawn(fn[move f]() -> usize => f())
    let k = u.join()
    io.println(f"{k}")
}
=== thread_borrowed | E0033
use std.thread.thread_spawn
fn main() {
    let o = "abc".to_string()
    let s = o.as_str()
    let t = thread_spawn(fn[move s]() -> usize => s.byte_len())
    let n = t.join()
}
=== thread_param | E0033
use std.thread.thread_spawn
fn go(s: Str) { let t = thread_spawn(fn[move s]() -> usize => s.byte_len())
    let n = t.join() }
fn main() { go("a") }
=== box_borrowed | E0026
fn main() {
    let o = "abc".to_string()
    let s = o.as_str()
    let f: Box[fn() -> usize + Sendable] = Box.new(fn[move s]() -> usize => s.byte_len())
}
=== array_len | 3,6,2,2,false,made,2
type A { v: Array[i64, 2] }
fn mk(io: BlockingIo) -> Array[i64, 2] {
    io.println("made")
    [1, 2]
}
fn main() {
    let io = BlockingIo.new()
    let a = [1, 2, 3]
    io.println(f"{a.len()}")
    var n = 0
    for i in 0usize..a.len() { n += a[i] }
    io.println(f"{n}")
    let w = A(v: [1, 2])
    io.println(f"{w.v.len()}")
    let rows = [[1, 2], [3, 4], [5, 6]]
    io.println(f"{rows[1usize].len()}")
    io.println(f"{a.is_empty()}")
    let m = mk(io).len()
    io.println(f"{m}")
}
=== array_len_bounds | trap
fn main() {
    let rows = [[1, 2], [3, 4]]
    var i = 1usize
    i += 1usize
    let n = rows[checked i].len()
}
=== part_of_lent_pair | E0041
fn main() {
    var m = Map[i64, String].new()
    let _ = m.insert(1, "one".to_string())
    let first = m.iter().next().unwrap()
    m.clear()
    assert(first.1.byte_len() == 3)
}
=== part_of_lent_pair_in_time | 3
fn main() {
    let io = BlockingIo.new()
    var m = Map[i64, String].new()
    let _ = m.insert(1, "one".to_string())
    let first = m.iter().next().unwrap()
    io.println(f"{first.1.byte_len()}")
    m.clear()
}
=== array_len_moved | E0011
fn main() {
    let a = ["x".to_string()]
    let b = a
    let n = a.len()
}
"##,
    );
}
