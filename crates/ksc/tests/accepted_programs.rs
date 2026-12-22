//! Correct programs that were once rejected, each group with the unsafe programs next to them.
//!
//! A case is `=== name | expected`: lines of output joined by `,`, an error code, or `trap`.

use std::process::Command;

fn check_cases(cases: &str) {
    let mut bad = String::new();
    for case in cases.split("=== ").skip(1) {
        let (head, src) = case.split_once('\n').unwrap();
        let (name, want) = head.split_once(" | ").unwrap();
        let dir = std::env::temp_dir().join(format!("ks_accepted_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.ks"), src).unwrap();
        let rejected = want.starts_with("E00");
        let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
            .current_dir(&dir)
            .args([if rejected { "check" } else { "run" }, "--error-format=json", "t.ks"])
            .output()
            .expect("run ksc");
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let ok = if rejected {
            !out.status.success() && (stdout.contains(want) || stderr.contains(want))
        } else if want == "trap" {
            !out.status.success() && !stdout.contains("\"code\"") && !stderr.contains("\"code\"")
        } else {
            out.status.success() && stdout.lines().collect::<Vec<_>>().join(",") == want
        };
        if !ok {
            bad += &format!("`{name}` wants {want}:\n{stdout}{stderr}\n");
        }
    }
    assert!(bad.is_empty(), "{bad}");
}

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
    for x in w.xs { w.n += x.byte_len().to_i64() }
    io.println(f"{w.n}")
    w.n = 0
    for x in w.xs.iter() { w.n += x.byte_len().to_i64() }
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
    io.println(f"{w.xs[1]}")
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
        E.A(s) => { w.n += s.byte_len().to_i64() }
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
fn main() {
    var a = Rc.new(3)
    a.make_mut(fn[&a](inout x) { a = Rc.new(4) })
}
=== map_loop | E0041
fn main() {
    var m = Map[i64, i64].new()
    m.insert(1, 2)
    for (k, v) in m.iter() { m.insert(k + 1, v) }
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
fn tail(xs: Slice[i64]) -> Slice[i64] { xs[1..3] }
fn arr() -> Array[i64, 3] { [7, 8, 9] }
fn mk() -> H { H(xs: [1, 2]) }
fn lst() -> List[i64] {
    var l = List[i64].new()
    l.push(9)
    l
}
fn strs(xs: Slice[String]) -> Slice[String] { xs[1..2] }
fn main() {
    let io = BlockingIo.new()
    var a = [1, 2, 3, 4]
    io.println(f"{tail(a[0..4])[0]}")
    io.println(f"{a[0..4][1]}")
    a[2] = 30
    io.println(f"{a[2]}")
    io.println(f"{mk().xs[0]}")
    io.println(f"{arr()[0]}")
    io.println(f"{lst()[0]}")
    let g = fn(i: usize) => a[0..4][i]
    io.println(f"{g(1)}")
    var s = List[String].new()
    s.push("a".to_string())
    s.push("b".to_string())
    io.println(strs(s.as_slice())[0].as_str())
}
=== temp_nested | 4,40,45
fn main() {
    let io = BlockingIo.new()
    var m = List[List[i64]].new()
    var r = List[i64].new()
    r.push(3)
    r.push(4)
    m.push(move r)
    io.println(f"{m[0][0..2][1]}")
    m[0].as_slice_mut()[1] = 40
    io.println(f"{m[0][1]}")
    m[0].as_slice_mut()[1] += 5
    io.println(f"{m[0][1]}")
}
=== temp_oob | trap
fn main() {
    var a = [1, 2, 3, 4]
    assert(a[0..2][3] == 0)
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
        s.byte_len().to_i64() + x.byte_len().to_i64() - io2 + 1 })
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
    let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
}
=== box_param | E0026
fn mk(v: Str) -> Box[fn() -> i64] {
    Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
}
fn main() { let f = mk("a") }
=== box_param_struct | E0026
type P { a: Str }
fn mk(p: P) -> Box[fn() -> i64] {
    let v = p.a
    Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
}
fn main() { let f = mk(P(a: "a")) }
=== box_param_list | E0026
fn mk(p: List[Str]) -> Box[fn() -> i64] {
    let v = p[0]
    Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
}
fn main() {
    var l = List[Str].new()
    l.push("a")
    let f = mk(l) }
=== box_inout | E0026
fn mk(inout p: Str) -> Box[fn() -> i64] {
    let v = p
    Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
}
fn main() {
    var s = "a"
    let f = mk(&s) }
=== box_branch | E0026
fn main() {
    var s = "x".to_string()
    let v = if s.byte_len() > 0usize { s.as_str() } else { "lit" }
    let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
}
=== box_store | E0026
fn main() {
    var last = "x"
    let f: Box[fn(Str) -> i64] = Box.new(fn[move last](s: Str) -> i64 {
        let n = last.byte_len().to_i64()
        last = s
        n })
}
=== box_closure_param | E0026
fn main() {
    let g = fn(v: Str) -> i64 {
        let f: Box[fn() -> i64] = Box.new(fn[move v]() -> i64 => v.byte_len().to_i64())
        f()
    }
    var s = "x".to_string()
    let n = g(s.as_str())
}
=== box_mutex | E0033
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
fn main() {
    let v = "x"
    let h = thread_spawn(fn[move v]() -> i64 => 1)
}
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
    let g = fn(k: usize) -> i64 => fs[k](4)
    io.println(f"{g(1usize)}")
    var w = W(fs: move fs)
    io.println(f"{w.fs[i](2)}")
    let ps = (1usize, 2)
    var ws = List[W].new()
    ws.push(move w)
    assert(ws[0].fs[ps.0](5) == 10)
    let t = [inc, inc]
    io.println(f"{t[i](4)}")
}
=== callidx_oob | trap
fn inc(x: i64) -> i64 { x + 1 }
fn main() {
    let t = [inc, inc]
    let i = 5usize
    let n = t[i](4)
}
=== callidx_bad | E0006
fn main() {
    let t = [1, 2]
    let n = t[0](4)
}
=== call_result | E0006
fn mk() -> Box[fn(i64) -> i64] { Box.new(fn(x: i64) -> i64 => x) }
fn main() { let n = mk()(4) }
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
    fn gen[T](self, io: Io, x: T) -> T { x }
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
fn main() {
    var x = 1
    let a = ptr_of(&x).addr()
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== addr_scope | E0033
fn main() {
    var x = 1
    let a = ptr_of(&x).addr() + 8usize
    thread_scope(fn(s) { s.spawn(fn() { let b = a }) })
}
=== addr_struct | E0033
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

/// Hexadecimal and binary digits of negative integers.
#[test]
fn negative_numbers_print_at_their_own_width() {
    check_cases(
        r##"
=== hex | ffffffff,ff,fffe,ffffffffffffffff,ffffffffffffffffffffffffffffffff,11111111,FFFFFFFF,ff,7b
fn main() {
    let io = BlockingIo.new()
    let a = 0i32 - 1i32
    let b = 0i8 - 1i8
    let c = 0i16 - 2i16
    let d = 0i64 - 1i64
    let e = 0i128 - 1i128
    io.println(f"{a:x}")
    io.println(f"{b:x}")
    io.println(f"{c:x}")
    io.println(f"{d:x}")
    io.println(f"{e:x}")
    io.println(f"{b:b}")
    io.println(f"{a:X}".to_string().as_str())
    io.println(f"{b:x}".to_string().as_str())
    io.println(f"{123i32:x}")
}
"##,
    );
}
