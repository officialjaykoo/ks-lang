//! Correct programs that were once rejected, each group with the wrong programs next to them.
//!
//! A case is `=== name | expected`: lines of output joined by `,`, an error code, `trap`, or
//! `trap after` those lines. A program that crashes in another way does not write them out.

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
            .args(if rejected { &["check"][..] } else { &["run", "--count-allocs"] })
            .args(["--error-format=json", "t.ks"])
            .output()
            .expect("run ksc");
        let _ = std::fs::remove_dir_all(&dir);
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let ok = if rejected {
            !out.status.success() && want.split(" & ").all(|w| stdout.contains(w) || stderr.contains(w))
        } else if want == "trap" {
            !out.status.success() && !stdout.contains("\"code\"") && !stderr.contains("\"code\"")
        } else if let Some(lines) = want.strip_prefix("trap after ") {
            !out.status.success() && stdout.lines().collect::<Vec<_>>().join(",") == lines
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
    let o = "x".to_string()
    let v = o.as_str()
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
 BlockingIo.new().println(f"{x.b.get()}") }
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
 let s = t(xs.as_slice())[checked 0].copy()
 io.println(s.as_str()) }
=== t_deque | E0011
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
 fn index(self, i: usize) -> String { self.s.copy() } }
fn mk() -> W { W(s: "k".to_string()) }
fn main() { let s = mk()[0]
 BlockingIo.new().println(s.as_str()) }
"##,
    );
    let src = "fn mk() -> List[String] {\n var xs = List[String].new()\n xs.push(\"a\".to_string())\n xs }\nfn main() {\n let a = alloc_count()\n let l = mk()\n let b = alloc_count()\n let s = mk()[checked 0]\n assert(alloc_count() - b == b - a) }\n";
    let file = std::env::temp_dir().join(format!("ks_accepted_no_copy_{}.ks", std::process::id()));
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["run", "--count-allocs"]).arg(&file).output().expect("run ksc");
    let _ = std::fs::remove_file(&file);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// A generic body may use only what its bounds promise, whatever types it is used with.
#[test]
fn generic_bodies_are_checked_against_their_bounds() {
    check_cases(
        r##"
=== g_io_lacks | E0004
trait Extra { fn more(self) -> i64 }
impl Extra for BlockingIo { fn more(self) -> i64 { 1 } }
fn f(io: Io) -> i64 { io.more() }
fn main() { let n = f(BlockingIo.new()) }
=== g_io_all | out,3,bytes true
fn f(io: Io, p: Str) -> Result[i64, IoError] {
    io.println("out")
    io.eprint("e")
    io.eprintln("rr")
    io.eprint(f"a {1}")
    io.eprintln(f"b {2}")
    io.write_file_bytes(p, "abc".as_bytes())?
    let b = io.read_file_bytes(p)?
    io.println(f"{b.len()}")
    io.println(f"bytes {b[checked 0] == 97u8}")
    Ok(1)
}
fn main() { let r = f(BlockingIo.new(), "ks_probe_tmp.bin")
 assert(r.is_ok()) }
=== g_unused | E0004
fn f[T](x: T) -> i64 { x.foo() }
fn main() { }
=== g_op | E0022
fn add[T](a: T, b: T) -> T { a + b }
fn main() { let n = add(1, 2) }
=== g_op_ok | 3,true,7
fn add[T: Add](a: T, b: T) -> T { a + b }
fn max_val[T: Ord + Copy](a: T, b: T) -> T { if a < b { b } else { a } }
fn same[T: Eq + Copyable](a: T, b: T) -> bool { let c = a.copy()
 c == b && a != b == false }
fn main() { let io = BlockingIo.new()
 io.println(f"{add(1, 2)}")
 io.println(f"{same(2, 2)}")
 io.println(f"{max_val(7, 2)}") }
=== g_ord | E0022
fn m[T: Eq](a: T, b: T) -> bool { a < b }
fn main() { let n = m(1, 2) }
=== g_copy | E0015
fn dup[T](x: T) -> T { x.copy() }
fn main() { let n = dup(1) }
=== g_listcopy | E0015
fn dup[T](x: List[T]) -> List[T] { x.copy() }
fn main() { let n = dup(List[i64].new()) }
=== g_pass | E0015
fn need[T: Show](x: T) -> i64 { 1 }
fn f[T](x: T) -> i64 { need(x) }
fn main() { let n = f(1) }
=== g_int | E0006
fn f[T: Copy](x: T) -> i64 { x }
fn main() { let n = f(1) }
=== g_conv | E0022
fn f[T](x: T) -> i64 { x.to_i64() }
fn main() { let n = f(1i32) }
=== g_show | 5,true
fn p[T: Show](io: Io, x: T) { io.println(f"{x}") }
fn d[T: Debug](io: Io, x: T) { io.println(f"{x:?}".to_string().as_str()) }
fn main() { let io = BlockingIo.new()
 p(io, 5)
 d(io, true) }
=== g_show_bad | E0015
fn p[T](io: Io, x: T) { io.println(f"{x}") }
fn main() { p(BlockingIo.new(), 5) }
=== g_field | E0004
type S[I: Io] { io: I, n: i64 }
impl[I: Io] S[I] { fn go(self) -> i64 { self.io.more() } }
trait Extra { fn more(self) -> i64 }
impl Extra for BlockingIo { fn more(self) -> i64 { 1 } }
fn main() { let s = S(io: BlockingIo.new(), n: 1)
 let k = s.go() }
=== g_field_ok | hi,4
type S[I: Io] { io: I, n: i64 }
impl[I: Io] S[I] { fn go(self) { self.io.println("hi") }
 fn put[T: Show](self, x: T) { self.io.println(f"{x}") } }
fn main() { let s = S(io: BlockingIo.new(), n: 1)
 s.go()
 s.put(4) }
=== g_default | E0004
trait A { fn n(self) -> i64
 fn twice(self) -> i64 { self.m() * 2 } }
type T1 { k: i64 }
impl A for T1 { fn n(self) -> i64 { 1 } }
impl T1 { fn m(self) -> i64 { 3 } }
fn main() { let t = T1(k: 1).twice() }
=== g_default_ok | 2
trait A { fn n(self) -> i64
 fn twice(self) -> i64 { self.n() * 2 } }
type T1 { k: i64 }
impl A for T1 { fn n(self) -> i64 { 1 } }
fn main() { BlockingIo.new().println(f"{T1(k: 1).twice()}") }
=== g_fnparam | 9
fn ap[T, R](x: T, f: fn(T) -> R) -> R { f(x) }
fn each[T: Copyable](xs: List[T], f: fn(T) -> i64) -> i64 { var s = 0
 for x in xs { s += f(x) }
 xs.iter().map(fn(x: T) -> i64 => f(x)).sum() + s }
fn main() { let io = BlockingIo.new()
 var l = List[i64].new()
 l.push(2)
 l.push(1)
 io.println(f"{each(l, fn(x) => x) + ap(2, fn(x) => x + 1)}") }
=== g_fnparam_bad | E0022
fn each[T](xs: List[T], f: fn(T) -> i64) -> f64 { xs[0].to_f64() }
fn main() { let io = BlockingIo.new()
 var l = List[i64].new()
 l.push(2)
 let k = each(l, fn(x) => x) }
=== g_spawn | E0033
fn s[T](move x: T) { let h = thread_spawn(fn[move x]() -> i64 => 1) }
fn main() { s(1) }
=== g_spawn_ok | 1
fn s[T: Sendable](move x: T) -> i64 { let h = thread_spawn(fn[move x]() -> i64 => 1)
 h.join() }
fn main() { BlockingIo.new().println(f"{s(1)}") }
=== g_iter | 6,3
fn total[I: Iter](inout it: I) -> i64 { var n = 0
 loop { match it.next() { Some(_) => { n += 1 }, None => { break } } }
 n }
fn sum2[I: Iter, I.Item = i64](inout it: I) -> i64 { var n = 0
 loop { match it.next() { Some(x) => { n += x }, None => { break } } }
 n }
fn main() { let io = BlockingIo.new()
 var l = List[i64].new()
 l.push(1)
 l.push(2)
 l.push(3)
 var a = l.iter()
 var b = l.iter()
 io.println(f"{sum2(&a)}")
 io.println(f"{total(&b)}") }
=== g_comptime | 3
fn f[T, comptime N: usize](a: Array[T, N]) -> usize { N }
fn dbl[T: SimdElem, comptime N: usize](v: Simd[T, N]) -> Simd[T, N] { v + v }
fn main() { let q = dbl(Simd[i64, 4].splat(2))
 BlockingIo.new().println(f"{f([1, 2, 3])}") }
=== g_comptime_bad | E0022
fn f[T, comptime N: usize](a: Array[T, N]) -> f64 { a[0].to_f64() }
fn main() { let n = f([1, 2, 3]) }
=== g_cont | 2,b
fn put[K: Hash + Eq, V](inout m: Map[K, V], move k: K, move v: V) { let _ = m.insert(move k, move v) }
type St[T] { xs: List[T] }
impl[T] St[T] { fn push(inout self, move x: T) { self.xs.push(move x) }
 fn pop(inout self) -> Option[T] { self.xs.pop() }
 fn len(self) -> usize { self.xs.len() } }
impl[T] Drop for St[T] { fn drop(inout self) { self.xs.clear() } }
fn main() { let io = BlockingIo.new()
 var m = Map[i64, String].new()
 put(&m, 1, "a".to_string())
 put(&m, 2, "b".to_string())
 io.println(f"{m.len()}")
 var s = St[String](xs: List[String].new())
 s.push("b".to_string())
 io.println(f"{s.pop().unwrap()}") }
=== g_key | E0015
fn put[K, V](inout m: Map[K, V], k: K, move v: V) { let _ = m.insert(k, move v) }
fn main() { var m = Map[i64, i64].new()
 put(&m, 1, 2) }
=== g_derive | true,P(a: 1)
@derive(Show, Debug, Eq, Ord, Hash, Copyable)
type P[T] { a: T }
@derive(Show, Eq, Copyable)
enum E[T] { A(x: T), B }
fn main() { let io = BlockingIo.new()
 let p = P(a: 1)
 io.println(f"{p == p.copy()}")
 io.println(f"{p}".to_string().as_str()) }
"##,
    );
}

/// Part of another value is used in place. Owning it takes a written `.copy()`.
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
    let s = xs[0].copy()
    io.println(f"{s}!")
}
=== copy_deque_use | a,1,0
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
fn main() {
    var q = Deque[String].new()
    q.push_back("a".to_string())
    let s = q[0]
}
=== copy_deque_set | E0008
fn main() {
    var q = Deque[String].new()
    q.push_back("a".to_string())
    q[0] = "b".to_string()
}
=== copy_deque_part | b,1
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
    let io = BlockingIo.new() io.println(P(name: "a".to_string()).n()) }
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
@derive(Copyable)
@soa type P { a: String, b: i64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(a: "x".to_string(), b: 1))
    let p = ps[0]
}
=== copy_soa_loop | E0011
@derive(Copyable)
@soa type P { a: String, b: i64 }
fn main() {
    var ps = List[P].new()
    for p in ps.iter() { let q = p }
}
"##,
    );
}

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
    let ys: List[String] = xs.iter().map(fn(x) => x.copy()).collect()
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
    m.insert("k".to_string(), "v".to_string())
    for (k, v) in m.iter() { io.println(f"{k}={v}") }
    for k in m.keys() { io.println(k.as_str()) }
    for v in m.values() { io.println(v.as_str()) }
    var s = Set[String].new()
    s.insert("k".to_string())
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
    ws.iter().chain(ws.iter()).take(2usize).fold(0, fn[&out](a, w) { out.push_str(w.name.as_str())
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
    m.insert(1, "bb".to_string())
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
        io.print(b.get().as_str())
        io.print(r.get().as_str())
        io.print(a.get().as_str())
        io.print(p.get(h).unwrap().as_str())
        io.println(f"{rb.get()}")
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
    let s = b.get()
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
    let s = xs.get(1usize).unwrap().copy()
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
    m.insert(2, "b".to_string())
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
fn main() {
    let io = BlockingIo.new()
    var r = Rc.new("2".to_string())
    let s = r.get().as_str()
    r = Rc.new("3".to_string())
    io.println(s)
}
=== get_stale_pool | E0041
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
        let s = b.get().a[0..2]
        c.set(Q(a: [5, 2, 3, 4], k: 1))
        io.println(f"{s[0]}")
    }
}
=== get_region_two | 1
@derive(Copyable)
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
fn first_of[T: Copyable](xs: List[T]) -> T { xs.get(0usize).unwrap() }
fn main() { let s = first_of(mk()) }
=== get_nested | 7
fn main() {
    let io = BlockingIo.new()
    var m = Map[i64, List[i64]].new()
    var l = List[i64].new()
    l.push(7)
    m.insert(1, move l)
    io.println(f"{m.get(1).unwrap()[checked 0]}")
}
=== key_view | v,v
fn main() {
    let io = BlockingIo.new()
    var m = Map[Str, String].new()
    m.insert("k", "v".to_string())
    var o = m.get("k")
    { let t = "k".to_string()
      o = m.get(t.as_str()) }
    match o { Some(x) => io.println(x.as_str()), None => {} }
    let e = "z".to_string()
    let f = "q".to_string()
    var m2 = Map[String, String].new()
    m2.insert("k".to_string(), "v".to_string())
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
fn q() -> Deque[String] { Deque[String].new() }
fn main() { let s = q()[0] }
=== soa_get2 | 4,1,true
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
    m.insert("a".to_string(), 1)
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
    m.insert("k".to_string(), "v".to_string())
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
fn app(inout xs: List[String], s: String) { xs.push(s.copy()) }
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
        p() } None => {} }
    io.println(f"{alloc_count() - n}")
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
    let g = Box.new(fn[move xs]() -> String => xs[checked 1].copy())
    io.println(g().as_str())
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
@soa type P { a: i64, b: i64 }
fn main() {
    var ps = List[P].new()
    let it = ps.iter()
    ps.push(P(a: 1, b: 2))
    let n = it.count()
}
=== soa_iter_moved | E0041
@soa type P { a: i64, b: i64 }
fn main() {
    let ps = List[P].new()
    let it = ps.iter()
    let qs = ps
    let n = it.count()
}
=== soa_iter_temp | 3
@soa type P { a: i64, b: i64 }
fn mk() -> List[P] {
    var ps = List[P].new()
    ps.push(P(a: 3, b: 4))
    ps
}
fn main() { BlockingIo.new().println(f"{mk().iter().map(fn(p) => p.a).sum()}") }
=== soa_iter_temp_stale | E0041
@soa type P { a: i64, b: i64 }
fn mk() -> List[P] { List[P].new() }
fn main() {
    let it = mk().iter()
    let n = it.count()
}
=== soa_iter_str | E0041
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
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let g = m.lock()
    io.println("x")
    let n = g.value()
}
=== mx_unused | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let g = m.lock()
    io.println("x")
}
=== mx_temp | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    io.println(f"{m.lock().value()}")
}
=== mx_helper | E0043
fn say(io: Io, n: i64) { io.println(f"{n}") }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let g = m.lock()
    say(io, g.value())
}
=== mx_field | E0043
type Log[I: Io] { io: I }
impl[I: Io] Log[I] { fn say(self) { self.io.println("x") } }
fn main() {
    let log = Log(io: BlockingIo.new())
    let m = Mutex.new(1)
    let g = m.lock()
    log.say()
}
=== mx_try | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    match m.try_lock() {
        Some(g) => io.println("x"),
        None => {},
    }
}
=== mx_if | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    if m.lock().value() == 1 { io.println("x") }
}
=== mx_closure | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let f = fn() { let g = m.lock()
        io.println("x") }
    f()
}
=== mx_called | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let f = fn() => io.println("x")
    let g = m.lock()
    f()
}
=== mx_param | E0043
fn say(io: Io, g: MutexGuard[i64]) { io.println("x") }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    say(io, m.lock())
}
=== mx_tuple | E0043
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(1)
    let t = (m.lock(), 1)
    io.println("x")
}
=== rw_ok | 1,2,3,4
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
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    let g = l.read()
    io.println("x")
}
=== rw_write | E0043
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    var g = l.write()
    io.println("x")
}
=== rw_temp | E0043
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    io.println(f"{l.read().value()}")
}
=== rw_tuple | E0043
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    let t = (l.read(), 1)
    io.println("x")
}
=== rw_for | E0043
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new([1, 2])
    for x in l.read().value()[..] { io.println(f"{x}") }
}
=== rw_param | E0043
fn say(io: Io, g: RwLockWriteGuard[i64]) { io.println("x") }
fn main() {
    let io = BlockingIo.new()
    let l = RwLock.new(1)
    say(io, l.write())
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
fn names() -> List[String] { var l = List[String].new()
    l.push("a".to_string())
    l.push("b".to_string())
    l }
fn first() -> String { for x in names()[..] { return x.copy() }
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

/// A number at the start of a range takes the type of the end.
#[test]
fn range_bounds_agree_on_a_type() {
    check_cases(
        r##"
=== rng_ok | 6,3,9,3,4
fn len() -> usize { 3usize }
fn small() -> u8 { 3u8 }
fn total(s: Slice[i64]) -> i64 { var t = 0
    for x in s { t += x }
    t }
fn main() {
    let io = BlockingIo.new()
    let xs = [1, 2, 3]
    var a = 0usize
    for k in 0..xs[..].len() { a += k + 1usize }
    io.println(f"{a}")
    var b = 0
    for k in 0..len() + 1usize { b += total(xs[checked ..k]) - total(xs[..k]) }
    for k in 0..small() { b += 1
        let t: u8 = k }
    io.println(f"{b}")
    let c = par for k in 0..len() + 0usize reduce(+: 0usize) { k * 3usize }
    io.println(f"{c}")
    var d = List[f64].filled(3usize, 0.0)
    vector for k in 0..d.len() { d[k] = 1.0 }
    io.println(f"{d[0] + d[1] + d[2]}")
    var e = 0
    for k in 0..4 { e += 1 }
    io.println(f"{e}")
}
=== rng_mixed | E0006
fn main() { let n = 3
    for k in 0usize..n { } }
=== rng_float | E0006
fn end() -> f64 { 3.0 }
fn main() { for k in 0..end() { } }
"##,
    );
}

#[test]
fn trailing_zeros_counts_up_to_64() {
    check_cases(
        r##"
=== tz | 0,3,31,32,63,64
fn main() {
    let io = BlockingIo.new()
    let xs = [1u64, 8u64, 1u64 << 31u64, 1u64 << 32u64, 1u64 << 63u64, 0u64]
    for x in xs[..] { io.println(f"{x.trailing_zeros()}") }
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
fn main() {
    let f: Box[fn() -> i64] = Box.new(fn() -> i64 => 1)
    thread_scope(fn(s: ThreadScope) { s.spawn(fn() { let _ = f() }) })
}
=== bs_send_is_not_sync | E0033
fn main() {
    let f: Box[fn() -> i64 + Sendable] = Box.new(fn() -> i64 => 1)
    thread_scope(fn(s: ThreadScope) { s.spawn(fn() { let _ = f() }) })
}
=== bs_sync_is_not_send | E0033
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
fn main() {
    let r = Rc.new(1)
    let f: Box[fn() + Sync] = Box.new(fn[move r]() { let _ = r.clone() })
}
=== bs_rc_send | E0033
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

/// A `Map` or `Set` with `String` keys is searched by `Str`, without an allocation.
#[test]
fn string_keys_are_found_by_str() {
    check_cases(
        r##"
=== ks_ok | 0,ok
fn main() {
    let io = BlockingIo.new()
    var m = Map[String, i64].new()
    var set = Set[String].new()
    assert(m.get("a").is_none() && !m.has_key("a") && m.remove("a").is_none())
    for i in 0..500 {
        let _ = m.insert(f"key {i}".to_string(), i)
        let _ = set.insert(f"key {i}".to_string())
    }
    let line = "GET key 77 key 499 key 500".to_string()
    let owned = "key 5".to_string()
    let n = alloc_count()
    assert(m.get(line.as_str()[checked 4..10]).unwrap() == 77)
    assert(m.has_key(line.as_str()[checked 11..18]) && !m.has_key(line.as_str()[checked 19..26]))
    assert(m.get(owned).unwrap() == 5 && m.has_key(owned) && m.get("").is_none())
    assert(set.contains("key 1") && !set.contains("key"))
    for i in 0..200 {
        let s = line.as_str()[checked 4..10]
        assert(m.has_key(s) == (i == 0))
        assert(m.remove(s).is_some() == (i == 0))
        assert(set.remove(s) == (i == 0))
    }
    io.println(f"{alloc_count() - n}")
    assert(m.len() == 499usize && set.len() == 499usize)
    for i in 0..500 {
        let k = f"key {i}".to_string()
        assert(m.has_key(k.as_str()) == (i != 77))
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
=== ks_remove_view | E0010
fn main() {
    var m = Map[String, i64].new()
    let _ = m.insert("a".to_string(), 1)
    for k in m.keys() { let _ = m.remove(k.as_str()) }
}
=== ks_held | E0041
fn main() {
    var m = Map[String, String].new()
    let v = m.get("a")
    let _ = m.remove("a")
    assert(v.is_none())
}
=== ks_other_key | E0006
fn main() {
    var m = Map[i64, i64].new()
    let v = m.get("a")
}
=== ks_private | E0021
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
    fn get(self, io: BlockingIo) -> let List[String] { io.println("get") self.l }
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
    for x in w.get() { w.l.push(x.copy()) }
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

/// A new value can be the receiver of a method that changes it. It dies when the statement ends.
#[test]
fn methods_that_change_a_new_value() {
    check_cases(
        r##"
=== recv_guards | 10,6,abc,2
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
    let text = s.lock().value().copy()
    io.println(f"{ten}")
    io.println(f"{n + 1}")
    io.println(text.as_str())
    let last = m.lock().value()[checked 0usize]
    io.println(f"{last}")
}
=== recv_drops | 1 1,2 12,1 12,none 1215
type D { n: i64, log: Arc[AtomicI64] }
impl Drop for D { fn drop(inout self) { let old = self.log.get().load(Ordering.SeqCst)
    self.log.get().store(old * 10 + self.n, Ordering.SeqCst) } }
impl D {
    fn bump(inout self) -> i64 { self.n += 1  self.n }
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
fn put(inout xs: List[i64], io: BlockingIo) { io.println("x") }
type L { xs: List[i64] }
impl L { fn put(inout self, io: BlockingIo) { io.println("x") } }
fn main() {
    let io = BlockingIo.new()
    let m = Mutex.new(L(xs: List[i64].new()))
    m.lock().value_mut().put(io)
}
=== recv_read_guard | E0004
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
        let g = fn[move x]() -> i64 { x += 10  x }
        let a = g()
        x += a
        x
    }
    let h = fn[move x]() -> Box[fn() -> i64] { Box.new(fn[move x]() -> i64 { x += 10  x }) }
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
    let f = fn[move x]() -> i64 { let g = fn() -> i64 { x += 1  x }  g() }
    let a = f()
}
=== thread_literal | 3,2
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
fn main() {
    let o = "abc".to_string()
    let s = o.as_str()
    let t = thread_spawn(fn[move s]() -> usize => s.byte_len())
    let n = t.join()
}
=== thread_param | E0033
fn go(s: Str) { let t = thread_spawn(fn[move s]() -> usize => s.byte_len())  let n = t.join() }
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
=== array_len_moved | E0011
fn main() {
    let a = ["x".to_string()]
    let b = a
    let n = a.len()
}
"##,
    );
}

/// Messages show types as they are written, and point at the code of the user.
#[test]
fn messages_show_types_as_written() {
    check_cases(
        r##"
=== shown_option | E0006 & found `Option[let String]` & copy it
fn main() {
    let l = List[String].new()
    let x: i64 = l.get(0usize)
}
=== shown_nested | E0006 & found `Map[String, List[Option[i64]]]`
fn main() { let x: i64 = Map[String, List[Option[i64]]].new() }
=== shown_guard | E0024 & a guard borrows its lock & `RwLockReadGuard[i64]`
type H { g: RwLockReadGuard[i64] }
fn main() {}
=== shown_soa | E0037 & `@soa` `List[P]` & ps[i].field & "file":"t.ks"
@soa
type P { x: i64, y: i64 }
fn main() {
    let ps = List[P].new()
    let p = ps.index(0usize)
}
=== soa_in_place | 3
@soa
type P { x: i64, y: i64 }
fn main() {
    let io = BlockingIo.new()
    var ps = List[P].new()
    ps.push(P(x: 3, y: 4))
    io.println(f"{ps[0usize].x}")
}
"##,
    );
}

/// `ksc test` names the test that failed and the line, also for a failure in another function.
#[test]
fn ksc_test_shows_the_failing_line() {
    let dir = std::env::temp_dir().join(format!("ks_test_line_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = |src: &str| {
        std::fs::write(dir.join("t.ks"), src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["test", "t.ks"]).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let good = "@test\nfn good() { assert(true) }\n";
    let (ok, out) = run(good);
    assert!(ok && out.contains("test good ... ok") && !out.contains("FAILED"), "{out}");

    let cases = [
        ("@test\nfn bad() {\n    let x = 1\n    assert(x == 2)\n}\n", "test bad ... FAILED at t.ks:6:5"),
        (
            "fn get(xs: List[i64], i: usize) -> i64 {\n    xs[checked i]\n}\n@test\nfn bad() { let n = get(List[i64].new(), 3usize) }\n",
            "test bad ... FAILED at t.ks:4:5",
        ),
        (
            "@test\nfn bad() {\n    let t = thread_spawn(fn() {\n        assert(false)\n    })\n    t.join()\n}\n",
            "test bad ... FAILED at t.ks:6:9",
        ),
        (
            "@test\nfn bad() {\n    let o: Option[i64] = None\n    let n = o.unwrap()\n}\n",
            "test bad ... FAILED at t.ks:6:13: `unwrap` of a `None`",
        ),
    ];
    for (src, want) in cases {
        let (ok, out) = run(&format!("{good}{src}"));
        assert!(!ok && out.contains("test good ... ok") && out.contains(want), "wants {want}:\n{out}");
    }
    let _ = std::fs::remove_dir_all(&dir);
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
fn base(p: *i64) -> usize { p.addr() }
fn main() {
    var x = 1
    let a = base(ptr_of(&x))
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_call_through | E0033
fn shift(a: usize) -> usize { a + 8usize }
fn main() {
    var x = 1
    let a = shift(ptr_of(&x).addr())
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_list_push | E0033
fn main() {
    var x = 1
    var xs = List[usize].new()
    xs.push(ptr_of(&x).addr())
    thread_scope(fn(s) { s.spawn(fn() { let b = xs[0] }) })
}
=== ad_inout_out | E0033
fn save(inout to: usize, p: *i64) { to = p.addr() }
fn main() {
    var x = 1
    var a = 0usize
    save(&a, ptr_of(&x))
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_option_try | E0033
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
fn main() {
    var x = 1
    var a = 0usize
    let p = ptr_of(&x)
    let f = fn[&a]() { a = p.addr() }
    f()
    let h = thread_spawn(fn[move a]() -> usize => a)
}
=== ad_ok_len | 2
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

/// A type parameter is moved, not copied, unless its bounds say `Copy`.
#[test]
fn generic_bodies_copy_only_with_a_copy_bound() {
    check_cases(
        r##"
=== c_dup | E0011
fn two[T](x: T) -> (T, T) { (x, x) }
fn main() { let p = two(1) }
=== c_id | E0011
fn id[T](x: T) -> T { x }
fn main() { let p = id(1) }
=== c_twice | E0011
fn two[T](move x: T) -> (T, T) { (x, x) }
fn main() { let p = two(1) }
=== c_ok | 1,2,a
fn two[T: Copy](x: T) -> (T, T) { (x, x) }
fn own[T](move x: T) -> T { x }
fn main() { let io = BlockingIo.new()
 let p = two(1)
 io.println(f"{p.0}")
 io.println(f"{own(2)}")
 let s = own("a".to_string())
 io.println(s.as_str()) }
=== c_string | E0015
fn two[T: Copy](x: T) -> (T, T) { (x, x) }
fn main() { let p = two("a".to_string()) }
=== c_mutview | E0015
fn two[T: Copy](x: T) -> i64 { 1 }
fn main() { var a = [1, 2]
 var xs = List[i64].new()
 let p = two(xs.as_slice_mut()) }
=== c_impl | E0016
type P { a: String }
impl Copy for P {}
fn main() { }
=== c_struct | 3
type P { a: i64, b: i64 }
fn two[T: Copy](x: T) -> (T, T) { (x, x) }
fn push2[T: Copy](inout xs: List[T], x: T) { xs.push(move x) }
fn main() { let q = two(P(a: 1, b: 2))
 var xs = List[P].new()
 push2(&xs, q.1)
 var ys = List[i64].new()
 push2(&ys, 1)
 BlockingIo.new().println(f"{q.0.a + q.1.b}") }
=== std_region | E0035
fn f[T](inout r: Region, move x: T) { let b = r.alloc(move x) }
fn main() { }
=== std_region_ok | 5
fn f[T: Copy](inout r: Region, x: T) -> T { let b = r.alloc(move x)
 b.with_ref(fn(v) => v) }
fn main() { region r { let k = f(&r, 5)
 BlockingIo.new().println(f"{k}") } }
=== std_mutex | E0033
fn f[T](move x: T) { let m = Mutex.new(move x) }
fn main() { }
"##,
    );
}

/// Bounds on associated types: `I.Item: Show` and `I.Item = i64`.
#[test]
fn associated_types_have_bounds() {
    check_cases(
        r##"
=== a_plus | E0006
fn sum2[I: Iter](inout it: I) -> i64 { var n = 0
 loop { match it.next() { Some(x) => { n += x }, None => { break } } }
 n }
fn main() { var l = List[i64].new()
 var a = l.iter()
 let b = sum2(&a) }
=== a_eq | 6
fn sum2[I: Iter, I.Item = i64](inout it: I) -> i64 { var n = 0
 loop { match it.next() { Some(x) => { n += x }, None => { break } } }
 n }
fn main() { var l = List[i64].new()
 l.push(2)
 l.push(4)
 var a = l.iter()
 BlockingIo.new().println(f"{sum2(&a)}") }
=== a_eq_bad | E0015
fn sum2[I: Iter, I.Item = i64](inout it: I) -> i64 { 1 }
fn main() { var l = List[i32].new()
 var a = l.iter()
 let b = sum2(&a) }
=== a_show | 2,4,x
fn all[I: Iter, I.Item: Show](io: Io, inout it: I) {
 loop { match it.next() { Some(x) => { io.println(f"{x}") }, None => { break } } } }
fn main() { let io = BlockingIo.new()
 var l = List[i64].new()
 l.push(2)
 l.push(4)
 var a = l.iter()
 all(io, &a)
 var s = List[String].new()
 s.push("x".to_string())
 var b = s.iter()
 all(io, &b) }
=== a_show_no | E0015
fn all[I: Iter](io: Io, inout it: I) {
 loop { match it.next() { Some(x) => { io.println(f"{x}") }, None => { break } } } }
fn main() { }
=== a_show_bad | E0015
type P { a: i64 }
fn all[I: Iter, I.Item: Show](inout it: I) { }
fn main() { var l = List[P].new()
 var a = l.iter()
 all(&a) }
=== a_name | E0015
fn all[I: Iter, I.Itm: Show](inout it: I) { }
fn main() { }
=== a_order | E0002
fn all[I.Item: Show, I: Iter](inout it: I) { }
fn main() { }
=== a_param | 3
fn count[T: Eq + Copy, I: Iter, I.Item = T](inout it: I, want: T) -> i64 { var n = 0
 loop { match it.next() { Some(x) => { if x == want { n += 1 } }, None => { break } } }
 n }
fn main() { var l = List[i64].new()
 l.push(2)
 l.push(2)
 l.push(2)
 var a = l.iter()
 BlockingIo.new().println(f"{count(&a, 2)}") }
=== a_impl | E0016
trait Z { fn z(self) -> i64 }
type W[I: Iter] { it: I }
impl[I: Iter, I.Item: Show] Z for W[I] { fn z(self) -> i64 { 1 } }
fn main() { }
=== t_default | E0006
trait A { type Out
 fn get(self) -> Self.Out
 fn dbl(self) -> i64 { self.get() } }
fn main() { }
"##,
    );
}

/// A `Simd` of a type parameter needs `SimdElem`, and the body has to be right for each of the ten types.
#[test]
fn simd_elements_have_a_bound() {
    check_cases(
        r##"
=== s_none | E0006
fn dbl[T, comptime N: usize](v: Simd[T, N]) -> Simd[T, N] { v + v }
fn main() { let q = dbl(Simd[i64, 4].splat(2)) }
=== s_ok | 16
fn dbl[T: SimdElem, comptime N: usize](v: Simd[T, N]) -> Simd[T, N] { v + v }
fn main() { let q = dbl(Simd[i64, 4].splat(2))
 BlockingIo.new().println(f"{q.sum()}") }
=== s_int_only | E0006
fn sh[T: SimdElem, comptime N: usize](v: Simd[T, N]) -> Simd[T, N] { v & v }
fn main() { let q = sh(Simd[i64, 4].splat(2)) }
=== s_str | E0015
fn f[T: SimdElem](x: T) -> i64 { 1 }
fn main() { let a = f(true) }
"##,
    );
}

/// Functions with comptime parameters are checked without a use.
#[test]
fn comptime_functions_are_checked_without_a_use() {
    check_cases(
        r##"
=== m_never | E0006
fn f(comptime n: i64) -> i64 { "a" }
fn main() { }
=== m_never_gen | E0006
fn f[comptime N: usize](a: Array[i64, N]) -> i64 { "a" }
fn main() { }
=== m_never_method | E0006
type R[comptime N: usize] { a: Array[i64, N] }
impl[comptime N: usize] R[N] { fn f(self) -> i64 { "a" } }
fn main() { }
=== m_never_simd | ok
fn f[comptime N: usize](a: Simd[f32, N]) -> Simd[f32, N] { a * a }
fn g(comptime b: bool, comptime k: usize, x: i64) -> i64 { if b { x } else { x + k.wrapping_to_i64() } }
fn main() { BlockingIo.new().println("ok") }
=== m_both | E0009
fn f(comptime n: i64, g: fn(i64) -> i64) -> i64 { g(n) }
fn main() { }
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
fn main() { let io = BlockingIo.new()
 let f: Box[fn(BlockingIo)] = Box.new(fn(io: BlockingIo) { io.println("x") })
 let m = Mutex.new(1)
 let g = m.lock()
 f(io) }
=== b_map | E0043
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

#[test]
fn a_method_takes_comptime_parameters() {
    check_cases(
        r##"
=== good | 4 5 5 3,21 2.5 9,8 6
type P { a: i64 }
impl P {
    fn f(self, comptime n: i64) -> i64 { self.a + n }
    fn arr(self, k: i64, comptime n: usize) -> Array[i64, n] { Array.filled(self.a + k) }
    fn make(comptime n: i64, x: i64) -> P { P(a: n * x) }
    fn scale(self, comptime by: f64) -> f64 { self.a.to_f64() * by }
    fn gen[T: Copy](self, x: T, comptime n: i64) -> (T, i64) { (x, n) }
}
type W[T] { v: T }
impl[T: Copy] W[T] {
    fn pair(self, comptime n: usize) -> Array[T, n] { Array.filled(self.v) }
    fn of(v: T, comptime n: i64) -> (W[T], i64) { (W(v: v), n) }
}
fn main() {
    let io = BlockingIo.new()
    let p = P(a: 1)
    io.println(f"{p.f(3)} {p.f(4)} {p.arr(2, 5usize).len()} {p.arr(2, 2usize)[1]}")
    io.println(f"{P.make(3, 7).a} {p.scale(2.5)} {p.gen(true, 9).1}")
    let w = W(v: 8)
    io.println(f"{w.pair(3usize)[2]} {W.of(1.5, 6).1}")
}
=== runtime_value | E0029
type P { a: i64 }
impl P { fn f(self, comptime n: i64) -> i64 { self.a + n } }
fn main() { let p = P(a: 1)
 var k = 3
 k += 1
 let _ = p.f(k) }
=== wrong_type | E0029
type P { a: i64 }
impl P { fn f(self, comptime n: i64) -> i64 { self.a + n } }
fn main() { let p = P(a: 1)
 let _ = p.f(true) }
=== wrong_count | E0006
type P { a: i64 }
impl P { fn f(self, comptime n: i64) -> i64 { self.a + n } }
fn main() { let p = P(a: 1)
 let _ = p.f() }
=== bad_body_without_a_use | E0006
type P { a: i64 }
impl P { fn f(self, comptime n: f64) -> i64 { self.b } }
fn main() { }
=== with_fn_parameter | E0009
type P { a: i64 }
impl P { fn f(self, comptime n: i64, g: fn(i64) -> i64) -> i64 { g(self.a + n) } }
fn main() { }
"##,
    );
}

/// The `alias.scope` facts of two lists must not outlive the point where their buffers trade places.
#[test]
fn list_buffers_that_trade_places_are_read_right() {
    check_cases(
        r##"
=== trade | 10,20,30,40,50,60
type Two { cur: List[i64], next: List[i64] }
fn exch(inout a: List[i64], inout b: List[i64]) -> i64 {
    swap(&a, &b)
    1
}
fn viaclosure(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 10
    let f = fn[&a, &b]() { swap(&a, &b) }
    f()
    b[checked 0]
}
fn viatuple(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 20
    let t = (exch(&a, &b), 2)
    b[checked 0] + t.0 - 1
}
fn viaarray(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 30
    let t = [exch(&a, &b), 2]
    b[checked 0] + t[0] - 1
}
fn flip(inout s: Two) { swap(&s.cur, &s.next) }
fn viastruct(inout s: Two) -> i64 {
    s.cur[checked 0] = 40
    flip(&s)
    s.next[checked 0]
}
fn set(inout a: List[i64], move c: List[i64]) { a = move c }
fn viamove(inout a: List[i64], move c: List[i64]) -> i64 {
    c[checked 0] = 50
    set(&a, move c)
    a[checked 0]
}
fn take(inout a: List[i64]) -> List[i64] {
    var e = mk(0)
    swap(&a, &e)
    move e
}
fn viatake(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 60
    let t = take(&a)
    set(&b, move t)
    b[checked 0]
}
fn mk(v: i64) -> List[i64] {
    var l = List[i64].new()
    l.push(v)
    l.push(v)
    l
}
fn main() {
    let io = BlockingIo.new()
    var a = mk(1)
    var b = mk(2)
    io.println(f"{viaclosure(&a, &b)}")
    io.println(f"{viatuple(&a, &b)}")
    io.println(f"{viaarray(&a, &b)}")
    var s = Two(cur: mk(3), next: mk(4))
    io.println(f"{viastruct(&s)}")
    io.println(f"{viamove(&a, mk(9))}")
    io.println(f"{viatake(&a, &b)}")
}
=== lists_in_lists | 7008,2003
fn mk(v: i64) -> List[i64] {
    var l = List[i64].new()
    l.push(v)
    l.push(v)
    l
}
fn nested(inout xs: List[List[i64]], inout ys: List[i64], move n: List[i64]) -> i64 {
    let before = xs[checked 0][checked 0]
    xs[0] = move n
    let r = xs[0][checked 0]
    ys[checked 0] = r
    before * 1000 + r
}
fn lens(inout xs: List[List[i64]], inout ys: List[i64], move n: List[i64]) -> usize {
    let before = xs[checked 0].len()
    xs[0] = move n
    ys[checked 0] = 4
    before * 1000usize + xs[0].len()
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[List[i64]].new()
    xs.push(mk(7))
    var ys = mk(1)
    io.println(f"{nested(&xs, &ys, mk(8))}")
    var z = mk(8)
    z.push(3)
    io.println(f"{lens(&xs, &ys, move z)}")
}
"##,
    );
}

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
fn conversions_that_can_lose_the_value_are_named() {
    check_cases(r##"
=== lossless | 200,-7,97,3000000000,3.0,x
fn main() {
    let io = BlockingIo.new()
    let a: i64 = 200u8.to_i64()
    let b: i128 = (-7i64).to_i128()
    let c: i32 = 'a'.to_i32()
    let d: usize = 3000000000u32.to_usize()
    let e: f64 = 3i64.to_f64()
    let f: char = 120u8.to_char()
    io.println(f"{a}")
    io.println(f"{b}")
    io.println(f"{c}")
    io.println(f"{d}")
    io.println(f"{e:.1}")
    io.println(f"{f}")
}
=== lossy by name | 255,44,true,true
fn main() {
    let io = BlockingIo.new()
    let x = 300.7
    let n: i64 = 300
    io.println(f"{x.truncated_to_u8()}")
    io.println(f"{n.wrapping_to_u8()}")
    io.println(f"{n.try_to_u8().is_none()}")
    io.println(f"{65u32.try_to_char().is_some()}")
}
=== float to integer | E0006
fn main() { let x = 300.7
    let y: u8 = x.to_u8() }
=== float element to integer | E0006
fn main() { let f: Array[f64, 2] = [1.5, 2.5]
    let y: i64 = f[1].to_i64() }
=== wide to narrow | E0006
fn main() { let n: i64 = 300
    let y: u8 = n.to_u8() }
=== signed to unsigned | E0006
fn main() { let n: i32 = -1
    let y: u64 = n.to_u64() }
=== unsigned to signed of the same width | E0006
fn main() { let n: usize = 1
    let y: i64 = n.to_i64() }
=== number that may be no char | E0006
fn main() { let n: u32 = 55296
    let y: char = n.to_char() }
=== char to a type below its range | E0006
fn main() { let y: u16 = 'a'.to_u16() }
"##);
}

#[test]
fn enum_payloads_are_aligned_to_their_type() {
    check_cases(r##"
=== borrowed vector in a payload that owns something | 120
type P { v: Simd[f64, 4], s: String }
@cold
fn sq(p: P) -> f64 { (p.v * p.v).sum() }
fn main() {
    let io = BlockingIo.new()
    var xs: List[Option[P]] = List[Option[P]].new()
    for i in 0..5 { xs.push(Some(P(v: Simd[f64, 4].splat(i.to_f64()), s: "a".to_string()))) }
    var t = 0.0
    for x in xs {
        match x {
            Some(p) => { t += sq(p) }
            None => {}
        }
    }
    io.println(f"{t}")
}
=== array of vectors after a small field | 44
enum E { A(u8, Array[Simd[f64, 4], 2], String), B }
@cold
fn at(vs: Array[Simd[f64, 4], 2], i: usize) -> f64 requires i < 2 { vs[i].sum() }
fn main() {
    let io = BlockingIo.new()
    var xs: List[E] = List[E].new()
    for i in 0..3 { xs.push(E.A(1u8, [Simd[f64, 4].splat(i.to_f64()), Simd[f64, 4].splat(2.0)], "a".to_string())) }
    xs.push(E.B)
    var t = 0.0
    for x in xs {
        match x {
            E.A(k, vs, s) => { t += at(vs, 0usize) + at(vs, 1usize) + k.to_f64() + s.byte_len().to_f64() }
            E.B => { t += 2.0 }
        }
    }
    io.println(f"{t}")
}
=== wide integer in an option | 85070591730234615865843651857942052864
fn main() {
    let io = BlockingIo.new()
    var xs: List[Option[i128]] = List[Option[i128]].new()
    xs.push(None)
    xs.push(Some(85070591730234615865843651857942052864i128))
    for x in xs {
        match x {
            Some(n) => io.println(f"{n}"),
            None => {}
        }
    }
}
"##);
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

#[test]
fn bounds_checks_stay_where_facts_end() {
    check_cases(r##"
=== facts that hold drop checks and keep results | 10,7,3,45,60
fn sum(xs: List[i64]) -> i64 {
    var s: i64 = 0
    var i = 0usize
    while i < xs.len() {
        let at = i
        i += 1usize
        s += xs[at]
    }
    s
}
fn pick(xs: Slice[i64], i: usize) -> i64 {
    let ok = i < xs.len()
    if !ok { return 7 }
    xs[i]
}
fn grid(a: List[i64], n: usize, m: usize) -> i64 {
    var s: i64 = 0
    for i in 0usize..n {
        let row = i * m
        for j in 0usize..m {
            let at = row + j
            if a[checked at] > 100 { return a[at] }
            s += a[at]
        }
    }
    s
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for k in 1..5 { xs.push(k) }
    io.println(f"{sum(xs)}")
    io.println(f"{pick(xs.as_slice(), 4usize)}")
    io.println(f"{pick(xs.as_slice(), 2usize)}")
    var g = List[i64].new()
    for k in 0..10 { g.push(k) }
    io.println(f"{grid(g, 2usize, 5usize)}")
    var t: i64 = 0
    for i in 0usize..3usize { for _ in 0usize..2usize { t += xs[checked i] * 5 } }
    io.println(f"{t}")
}
=== a list that got shorter inside the loop | trap
fn main() {
    var xs = List[i64].new()
    for k in 0..4 { xs.push(k) }
    let n = xs.len()
    var s: i64 = 0
    for i in 0usize..n {
        s += xs[checked i]
        let _ = xs.pop()
    }
    BlockingIo.new().println(f"{s}")
}
=== an index that moved on after its test | trap
fn at(xs: List[i64], from: usize) -> i64 {
    var i = from
    if i < xs.len() {
        i += 1usize
        return xs[checked i]
    }
    0
}
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    BlockingIo.new().println(f"{at(xs, 0usize)}")
}
=== a nest whose last row is not there | trap
fn grid(a: List[i64], n: usize, m: usize) -> i64 {
    var s: i64 = 0
    for i in 0usize..n { for j in 0usize..m { s += a[checked i * m + j] } }
    s
}
fn main() {
    var g = List[i64].new()
    for k in 0..9 { g.push(k) }
    BlockingIo.new().println(f"{grid(g, 2usize, 5usize)}")
}
=== sums, fields and passed indices drop checks and keep results | 12,6,30,2,0
type Ring { buf: List[i64], at: usize }
fn next(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { r.at = 0 }
    r.at += 1
    r.buf[checked r.at - 1]
}
fn backwards(xs: List[i64]) -> i64 {
    var i = xs.len()
    var s: i64 = 0
    while i > 0 {
        i -= 1
        s = s * 2 + xs[i]
    }
    s
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for k in 1..4 { xs.push(k * 2) }
    io.println(f"{xs[checked 1] + xs[checked 1 + 1] + xs[0]}")
    var r = Ring(buf: xs.copy(), at: 2)
    io.println(f"{next(&r)}")
    io.println(f"{backwards(xs) - 4}")
    io.println(f"{next(&r)}")
    io.println(f"{xs[7 % xs.len()] - 4}")
}
=== a sum that wraps past its test | trap
fn at(xs: List[i64], i: usize) -> i64 {
    if i + 1 < xs.len() { xs[checked i] } else { 0 }
}
fn main() {
    var xs = List[i64].new()
    for k in 0..4 { xs.push(k) }
    BlockingIo.new().println(f"{at(xs, xs.len() - 5)}")
}
=== a difference below zero | trap
fn at(xs: List[i64], i: usize) -> i64 {
    if i <= xs.len() { xs[checked i - 1] } else { 0 }
}
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    BlockingIo.new().println(f"{at(xs, 0)}")
}
=== a field that a call changed | trap
type Ring { buf: List[i64], at: usize }
fn bump(inout r: Ring) { r.at += 9 }
fn at(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { return 0 }
    bump(&r)
    r.buf[checked r.at]
}
fn main() {
    var r = Ring(buf: List[i64].new(), at: 0)
    r.buf.push(1)
    BlockingIo.new().println(f"{at(&r)}")
}
=== a list that lost the element that was read | trap
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let i = xs.len() - 1
    var s = xs[i]
    let _ = xs.pop()
    s += xs[checked i]
    BlockingIo.new().println(f"{s}")
}
=== a vector loop from anywhere to anywhere | 0 1 8 15 16 0
fn add(xs: SliceMut[i64], from: usize, to: usize) {
    vector for(width: 4) i in from..to { xs[checked i] += 1 }
}
fn count(from: usize, to: usize) -> i64 {
    var xs = List[i64].filled(16, 0)
    add(xs.as_slice_mut(), from, to)
    var s: i64 = 0
    for i in 0..xs.len() { if i >= from && i < to { s += xs[i] } else { s -= xs[i] } }
    s
}
fn main() {
    let io = BlockingIo.new()
    io.println(f"{count(9, 3)} {count(4, 5)} {count(1, 9)} {count(1, 16)} {count(0, 16)} {count(17, 17)}")
}
=== a vector loop past the end | trap
fn add(xs: SliceMut[i64], to: usize) requires to <= xs.len() {
    vector for(width: 4) i in 0..to { xs[i] += 1 }
}
fn main() {
    var xs = List[i64].filled(7, 0)
    add(xs.as_slice_mut(), checked 8)
    BlockingIo.new().println(f"{xs[0]}")
}
=== a number that has no opposite | trap
fn at(xs: List[i64], t: i64) -> i64 {
    if t >= 0 { return 0 }
    let n = -t
    if n < 1 { xs[checked n.wrapping_to_usize()] } else { 0 }
}
fn main() {
    BlockingIo.new().println(f"{at(List[i64].filled(3, 1), -9223372036854775807 - 1)}")
}
=== a bound that only one way tested | trap
fn at(xs: List[i64], i: usize, c: bool) -> i64 {
    if c { if i >= xs.len() { return 0 } }
    xs[checked i]
}
fn main() {
    let xs = List[i64].new()
    BlockingIo.new().println(f"{at(xs, 0usize, false)}")
}
"##);
}

/// `requires` is a fact in the function and a goal at each call; `checked` marks an index.
#[test]
fn calls_prove_what_functions_require() {
    check_cases(r##"
=== facts in the body, goals at the calls | 3 1,1 1 2,0,3,5
type Grid { w: usize, h: usize, cells: List[i64] }
impl Grid {
    fn at(self, x: usize, y: usize) -> i64
        requires x < self.w && y < self.h && self.cells.len() >= 1
    {
        self.cells[checked y * self.w + x]
    }
}
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn two(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { at(xs, i) + at(xs, i + 1) }
fn first[T: Copyable](xs: List[T]) -> T requires xs.len() != 0 { xs[0].copy() }
fn main() {
    let io = BlockingIo.new()
    let requires = 5
    let checked: usize = 1
    var xs = List[i64].new()
    for i in 0..5 { xs.push(i) }
    if xs.len() > 2 {
        io.println(f"{two(xs, 1)} {xs[checked]}")
        io.println(f"{xs[checked checked]} {xs[checked..][checked 0]} {xs[checked ..2].len()}")
    }
    if xs.len() > 0 { io.println(f"{first(xs)}") }
    let g = Grid(w: 2, h: 2, cells: move xs)
    if g.w > 1 && g.h > 1 && g.cells.len() > 0 { io.println(f"{g.at(1, 1)}") }
    io.println(f"{requires}")
}
=== in a loop, a closure and a parallel loop | 3,1
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(3, 1)
    var s: i64 = 0
    for i in 0..xs.len() { s += at(xs, i) }
    io.println(f"{s}")
    let get = fn(ys: List[i64], i: usize) { if i < ys.len() { at(ys, i) } else { 0 } }
    par for i in 0..xs.len() { let _ = at(xs, i) }
    io.println(f"{get(xs, 2)}")
}
=== parallel loops know lengths and conditions around them | 12,36,0
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn first(xs: SliceMut[i64]) -> i64 requires xs.len() > 0 { xs[0] }
fn dot(xs: List[i64], ys: List[i64]) -> i64 {
    if ys.len() < xs.len() { return 0 }
    par for i in 0..xs.len() reduce(+: 0) { at(xs, i) * at(ys, i) }
}
fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 1)
    let ys = List[i64].filled(6, 2)
    io.println(f"{dot(xs, ys)}")
    var s: i64 = 0
    for _ in 0..3 { s += dot(xs, ys) }
    io.println(f"{s}")
    io.println(f"{dot(xs, List[i64].new())}")
    var cells = List[i64].filled(5, 7)
    par for (_, slot) in cells.chunks_mut(1) { let _ = first(slot) }
}
=== a parallel loop goes past the end of a list | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(3, 1)
    par for i in 0..xs.len() + 1 { let _ = at(xs, i) }
}
=== a parallel loop starts from one place that knows less | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn all(xs: List[i64], n: usize) {
    if n <= xs.len() { par for i in 0..n { let _ = at(xs, i) } }
    par for i in 0..n { let _ = at(xs, i) }
}
fn main() { all(List[i64].filled(3, 1), 3) }
=== a parallel loop may start below zero | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(3, 1)
    par for i in -2..3 { let _ = at(xs, i.wrapping_to_usize()) }
}
=== a call that may be out of range | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn get(xs: List[i64], i: usize) -> i64 { if i <= xs.len() { at(xs, i) } else { 0 } }
fn main() { let _ = get(List[i64].filled(3, 1), 1) }
=== the list changed before the call | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn get(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let _ = xs.pop()
    at(xs, i)
}
fn main() {
    var xs = List[i64].filled(3, 1)
    let _ = get(&xs, 1)
}
=== the sum in a condition does not wrap, the one in a call may | E0046
fn less(a: usize, b: usize) requires a + 1 <= b {}
fn test(a: usize, b: usize) { if a + 1 <= b { less(a, b) } }
fn main() { test(1, 2) }
=== the caller has to require it too | E0046
fn half(n: usize) -> usize requires n >= 2 { n / 2 }
fn quarter(n: usize) -> usize requires n >= 3 { half(half(n)) }
fn main() { let _ = quarter(8) }
=== signed numbers | E0047
fn f(i: i64) requires i > 0 {}
fn main() { f(1) }
=== a product of variables | E0047
fn f(i: usize, j: usize) requires i * j > 0 {}
fn main() { f(1, 1) }
=== one of two conditions | E0047
fn f(i: usize) requires i > 3 || i == 0 {}
fn main() { f(0) }
=== not a condition | E0006
fn f(i: usize) requires i {}
fn main() { f(1) }
=== no one calls `main` | E0047
fn main() requires 1 < 2 {}
=== methods of a trait, also through a type parameter | 3 5 1 9
trait Get { fn get(self, i: usize) -> i64 }
type A { cells: List[i64] }
impl Get for A { fn get(self, i: usize) -> i64 requires i < self.cells.len() { self.cells[i] } }
impl Index for A {
    type Idx = usize
    type Output = i64
    fn index(self, i: usize) -> i64 requires i < self.cells.len() { self.cells[i] }
}
fn first[T: Get](x: T) -> i64 { x.get(checked 0) }
fn list(a: i64, b: i64, c: i64) -> List[i64] { var xs = List[i64].new() xs.push(a) xs.push(b) xs.push(c) xs }
fn main() {
    let a = A(cells: list(3, 4, 5))
    let s = if a.cells.len() > 2 { a[2] } else { 0 }
    var q = Deque[i64].new()
    q.push_back(1)
    let one = q[checked 0]
    q.value_mut(checked 0) = 9
    BlockingIo.new().println(f"{first(a)} {s} {one} {if q.len() > 0 { q[0] } else { 0 }}")
}
=== a method of a trait that nothing proves | E0046
type A { cells: List[i64] }
impl Index for A {
    type Idx = usize
    type Output = i64
    fn index(self, i: usize) -> i64 requires i < self.cells.len() { self.cells[i] }
}
fn at(a: A, i: usize) -> i64 { a[i] }
fn main() { let _ = at(A(cells: List[i64].filled(3, 1)), 1) }
=== std would call it too | E0047
type A { n: i64 }
impl Eq for A { fn eq(self, rhs: A) -> bool requires 1 < 2 { true } }
fn main() {}
=== `checked` on an argument | 7 2,7 1 5,8 2 9,1
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn checked(n: i64) -> i64 { n + 1 }
fn list(a: i64, b: i64, c: i64) -> List[i64] { var xs = List[i64].new() xs.push(a) xs.push(b) xs.push(c) xs }
fn change(inout xs: List[i64], i: usize) {
    xs.set(checked i, 7)
    xs.swap(i, checked i + 1)
    xs.insert(checked i, 8)
    let _ = xs.remove(checked i + 2)
}
fn main() {
    let io = BlockingIo.new()
    var xs = list(2, 2, 5)
    xs.set(checked 0, 7)
    io.println(f"{at(xs, checked 0)} {at(xs, checked 1)}")
    xs = list(1, 7, 5)
    io.println(f"{xs[checked 1]} {xs[checked 0]} {at(xs, checked 2)}")
    xs = list(8, 1, 2)
    change(&xs, 1)
    io.println(f"{xs[checked 1]} {xs[checked 2]} {checked(8)}")
    io.println(f"{xs.swap_remove(checked 2) - 1}")
}
=== `checked` before a call keeps the check | trap
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(1, 1)
    BlockingIo.new().println(f"{at(xs, checked env.args().len() + 1)}")
}
=== std checks what it requires, here a removal | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    let _ = xs.remove(checked env.args().len() + 1)
}
=== an insertion past the end | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    xs.insert(checked env.args().len() + 2, 1)
}
=== a swap whose second index is too large | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    xs.swap(0, checked env.args().len() + 1)
}
=== an element of `Bytes` | trap
fn main() {
    let b = Bytes.new()
    BlockingIo.new().println(f"{b[checked env.args().len()]}")
}
=== an element of a `@soa` list | trap
@soa type P { x: f64, y: f64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(x: 1.0, y: 1.0))
    ps.set(checked env.args().len() + 1, P(x: 1.0, y: 1.0))
}
=== a loop over a part of a `@soa` list that is too long | trap
@soa type P { x: f64, y: f64 }
fn sum(ps: List[P], n: usize) -> f64 {
    var s = 0.0
    for i in 0..n { s += ps[checked i].x }
    s
}
fn main() {
    var ps = List[P].new()
    ps.push(P(x: 1.0, y: 1.0))
    BlockingIo.new().println(f"{sum(ps, env.args().len() + 200)}")
}
=== two parts of a slice | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    let (a, b) = xs.as_slice_mut().split_at_mut(checked env.args().len() + 2)
}
=== `checked` on an argument that nothing is required of | E0047
fn main() {
    let xs = List[i64].filled(3, 1)
    let _ = xs.get(checked 1)
}
=== `checked` on a condition with arithmetic | 3 5
fn next(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i + 1] }
fn part(xs: List[i64], a: usize, n: usize) -> i64 requires a + 2 * n <= xs.len() && n > 0 { xs[a + n] + n.wrapping_to_i64() }
fn main() {
    var xs = List[i64].filled(3, 3)
    let n = env.args().len()
    BlockingIo.new().println(f"{next(xs, checked n)} {part(xs, checked n, checked n) + 1}")
}
=== `checked` on a condition with arithmetic that is wrong by one | trap
fn next(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i + 1] }
fn main() { BlockingIo.new().println(f"{next(List[i64].filled(2, 1), checked env.args().len())}") }
=== `checked` on a condition whose sum does not fit in 64 bits | trap
fn next(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i] }
fn main() { BlockingIo.new().println(f"{next(List[i64].filled(2, 1), checked 0usize - env.args().len())}") }
=== a function value hides it | E0047
fn f(i: usize) requires i > 0 {}
fn main() { let g = f }
=== `checked` on a map | E0022
fn main() {
    var m = Map[usize, i64].new()
    m.insert(1, 2)
    let _ = m[checked 1]
}
=== `checked` on `Simd` loads and stores | 10,6,3 7
type Table { value: i64 }
impl Table {
    fn load(self, a: i64, b: i64) -> i64 { self.value + a + b }
    fn store(inout self, a: i64, b: i64) { self.value = a + b }
}
fn sum[T: SimdElem](xs: List[T], i: usize) -> T { Simd[T, 4].load(xs, checked (i + 1) - 1).sum() }
fn main() {
    let io = BlockingIo.new()
    let checked: usize = 1
    var xs = List[f64].new()
    for i in 0..8 { xs.push(i.to_f64()) }
    assert(checked + 4 <= xs.len())
    io.println(f"{Simd[f64, 4].load(xs, checked).sum()}")
    let at = fn(i: usize) { sum(xs, i) }
    let v = Simd[f64, 4].splat(at(checked - 1))
    v.store(&xs, checked checked + 1,)
    io.println(f"{xs[checked 5]}")
    var t = Table(value: 0)
    t.store(1, 2)
    let ordered = AtomicI64.new(0)
    ordered.store(7, Ordering.Relaxed)
    io.println(f"{t.value} {ordered.load(Ordering.Relaxed)}")
}
=== `checked` on a load that goes past the end | trap
fn main() {
    let xs = List[f64].filled(6, 1.0)
    let v = Simd[f64, 4].load(xs, checked env.args().len() + 2)
    BlockingIo.new().println(f"{v.sum()}")
}
=== `checked` on a store with an index that wraps | trap
fn main() {
    var xs = List[f64].filled(6, 1.0)
    let far = 18446744073709551615usize - env.args().len()
    Simd[f64, 4].splat(0.0).store(&xs, checked far)
}
=== `checked` on another method called `load` | E0047
type Table { value: i64 }
impl Table { fn load(self, a: i64, b: i64) -> i64 { self.value + a + b } }
fn main() { let _ = Table(value: 0).load(1, checked 2) }
=== `checked` on an atomic store | E0047
fn main() { AtomicI64.new(0).store(1, checked Ordering.Relaxed) }
=== `checked` on a load without a check | E0047
fn main() {
    let xs = List[f64].filled(6, 1.0)
    let _ = unsafe { Simd[f64, 4].load_unchecked(xs, checked 0) }
}
=== `checked` keeps the check | trap
fn main() {
    let xs = List[i64].new()
    BlockingIo.new().println(f"{xs[checked 0]}")
}
"##);
}

/// Facts about multiples, about lengths of moved, new, sliced and growing lists, and about ranges.
#[test]
fn lengths_and_multiples_are_followed() {
    check_cases(r##"
=== everything in bounds | 14 25 5 43 3,6 7 2,5 8 9 2
type Grid { n: usize, cells: List[i64] }
type Two { a: Grid, k: usize }
fn quads(xs: Slice[i64]) -> i64 {
    var s: i64 = 0
    for i in 0..xs.len() / 4 { s += xs[4 * i] + xs[4 * i + 3] }
    s
}
fn shifts(xs: Slice[i64]) -> i64 {
    var s: i64 = 0
    for i in 0..xs.len() >> 1 { s += xs[(i << 1) + 1] }
    s
}
fn filled(n: usize) -> i64 {
    let xs = List[i64].filled(n, 1)
    var s: i64 = 0
    for i in 0..n { s += xs[i] }
    s
}
fn literal(move xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let g = Grid(n: i, cells: move xs)
    let t = Two(a: move g, k: 1)
    t.a.cells[t.a.n]
}
fn sliced(xs: List[i64], a: usize) -> i64 {
    if a >= xs.len() { return 0 }
    let ys = xs[a..]
    var s = ys[0]
    for i in 0..ys.len() { s += xs[a + i] }
    s
}
fn view(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    let ys = xs[..n]
    var s: i64 = 0
    for i in 0..n { s += ys[i] }
    s
}
fn smaller(xs: Slice[i64], n: usize) -> i64 {
    let end = if n < xs.len() { n } else { xs.len() }
    var s: i64 = 0
    for i in 0..end { s += xs[i] }
    s
}
fn pushed(inout xs: List[i64]) -> i64 {
    let at = xs.len()
    xs.push(3)
    xs.push(4)
    xs[at] + xs[at + 1]
}
fn vecs(xs: Slice[f64]) -> f64 {
    var i: usize = 0
    var s = Simd[f64, 4].splat(0.0)
    while i + 4 <= xs.len() {
        s = s + Simd[f64, 4].load(xs, i)
        i += 4
    }
    s.sum()
}
fn grow(n: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..n { xs.push(1) }
    var s: i64 = 0
    for i in 0..n { s += xs[i] }
    s
}
fn rest(xs: Slice[i64]) -> i64 {
    var ys = xs[checked 1..]
    ys = ys[checked 1..]
    ys[checked ys.len() - 1]
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for i in 0..10 { xs.push(i) }
    io.println(f"{quads(xs.as_slice())} {shifts(xs.as_slice())} {filled(5)} {sliced(xs, 4)} {view(xs, 3)}")
    let last = rest(xs.as_slice())
    io.println(f"{smaller(xs.as_slice(), 4)} {pushed(&xs)} {literal(move xs, 2)}")
    io.println(f"{grow(5)} {vecs(List[f64].filled(9, 1.0).as_slice())} {last} {literal(List[i64].filled(3, 2), 2)}")
}
=== a multiple that wraps | trap
fn at(xs: Slice[i64], i: usize) -> i64 {
    if i * 4 < xs.len() { xs[checked i] } else { 0 }
}
fn main() {
    let xs = List[i64].filled(3, 1)
    BlockingIo.new().println(f"{at(xs.as_slice(), 1usize << 62)}")
}
=== one more than the multiple | trap
fn main() {
    let xs = List[i64].filled(6, 1)
    var s: i64 = 0
    for i in 0..xs.len() / 4 + 1 { s += xs[checked 4 * i + 2] }
    BlockingIo.new().println(f"{s}")
}
=== a slice got shorter | trap
fn at(xs: Slice[i64], i: usize) -> i64 {
    var ys = xs
    if i >= ys.len() { return 0 }
    ys = ys[1..]
    ys[checked i]
}
fn main() { BlockingIo.new().println(f"{at(List[i64].filled(3, 1).as_slice(), 2)}") }
=== a list was cleared through a field | trap
type A { xs: List[i64], n: usize }
fn main() {
    var a = A(xs: List[i64].filled(3, 1), n: 2)
    a.xs.clear()
    a.xs.push(1)
    BlockingIo.new().println(f"{a.xs[checked a.n]}")
}
=== only one way has the smaller one | trap
fn main() {
    let xs = List[i64].filled(3, 1)
    let n: usize = 5
    let end = if n > xs.len() { n } else { xs.len() }
    var s: i64 = 0
    for i in 0..end { s += xs[checked i] }
    BlockingIo.new().println(f"{s}")
}
=== a list that does not grow every time | trap
fn main() {
    var xs = List[i64].new()
    let n: usize = 5
    for i in 0..n { if i != 3 { xs.push(1) } }
    BlockingIo.new().println(f"{xs[checked n - 1]}")
}
=== a range that ends before it starts | trap
fn cut(xs: Slice[i64], a: usize, b: usize) -> usize {
    if a > xs.len() || b > xs.len() { return 0 }
    xs[checked a..b].len()
}
fn main() { BlockingIo.new().println(f"{cut(List[i64].filled(3, 1).as_slice(), 2, 1)}") }
=== a vector over the end | trap
fn main() {
    let xs = List[f64].filled(7, 1.0)
    var i: usize = 0
    var s = Simd[f64, 4].splat(0.0)
    while i + 3 <= xs.len() {
        s = s + Simd[f64, 4].load(xs.as_slice(), checked i)
        i += 4
    }
    BlockingIo.new().println(f"{s.sum()}")
}
"##);
}

#[test]
fn proofs_about_products_and_bits_hold_when_the_program_runs() {
    check_cases(r##"
=== two indices meet, in arrays of an even and an odd length | [3, 2, 1, 0, 4] [4, 3, 2, 1, 0] [2, 1, 0]
fn turn(inout a: Array[i64, 5], k: usize) requires k < 5usize {
    var lo: usize = 0
    var hi: usize = k
    while lo < hi {
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        lo += 1
        hi -= 1
    }
}
fn turn3(inout a: Array[i64, 3], k: usize) requires k < 3usize {
    var lo: usize = 0
    var hi: usize = k
    while lo < hi {
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        lo += 1
        hi -= 1
    }
}
fn main() {
    var a: Array[i64, 5] = [0, 1, 2, 3, 4]
    turn(&a, 3)
    var b: Array[i64, 5] = [0, 1, 2, 3, 4]
    turn(&b, 4)
    var c: Array[i64, 3] = [0, 1, 2]
    turn3(&c, 2)
    let io = BlockingIo.new()
    io.println(f"[{a[0]}, {a[1]}, {a[2]}, {a[3]}, {a[4]}] [{b[0]}, {b[1]}, {b[2]}, {b[3]}, {b[4]}] [{c[0]}, {c[1]}, {c[2]}]")
}
=== a product that wraps | trap
fn main() {
    let n: usize = env.args().len() * 4294967296
    let xs = List[i64].filled(n * n + 1, 7)
    var s: i64 = 0
    for i in 1..3 { s += xs[checked i * n + 1] }
    BlockingIo.new().println(f"{s}")
}
=== a grid that is one short | trap
fn main() {
    let n = env.args().len() + 3
    var xs = List[i64].new()
    for i in 0..n {
        for j in 0..n { if i + j != 6 { xs.push(1) } }
    }
    var s: i64 = 0
    for i in 0..n { for j in 0..n { s += xs[checked i * n + j] } }
    BlockingIo.new().println(f"{s}")
}
=== the factor changes after the lists are filled | trap
fn main() {
    var n = env.args().len() + 3
    var xs = List[i64].new()
    for i in 0..n { for j in 0..n { xs.push(1) } }
    n += 1
    var s: i64 = 0
    for i in 0..n { for j in 0..n { s += xs[checked i * n + j] } }
    BlockingIo.new().println(f"{s}")
}
=== the largest number of the upper bits | 9
fn main() {
    var t: Array[i64, 256] = Array.filled(0)
    t[255] = 9
    let k: u64 = 0u64 - env.args().len().to_u64()
    BlockingIo.new().println(f"{t[k.shr(56u64).to_usize()]}")
}
=== a call that makes the list shorter | trap
fn less(inout xs: List[i64]) { let _ = xs.pop() }
fn same(inout xs: List[i64]) { xs[checked 0] = 5 less(&xs) }
fn main() {
    let n = env.args().len() + 3
    var xs = List[i64].filled(n, 1)
    same(&xs)
    var s: i64 = 0
    for i in 0..n { s += xs[checked i] }
    BlockingIo.new().println(f"{s}")
}
=== a call that swaps in another list | trap
type Two { a: List[i64], b: List[i64] }
fn same(inout t: Two) { t.a = List[i64].filled(1, 5) }
fn main() {
    let n = env.args().len() + 3
    var t = Two(a: List[i64].filled(n, 1), b: List[i64].new())
    same(&t)
    var s: i64 = 0
    for i in 0..n { s += t.a[checked i] }
    BlockingIo.new().println(f"{s}")
}
=== a deque that lost one | trap
fn main() {
    let n = env.args().len() + 3
    var q = Deque[i64].new()
    for _ in 0..n { q.push_back(1) }
    let _ = q.pop_front()
    BlockingIo.new().println(f"{q[checked n - 1]}")
}
"##);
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
    xs = ys.copy()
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
    let k = fn() -> i64 { n }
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

/// An access to nothing, `()`, checks its index too.
#[test]
fn an_index_of_nothing_is_checked() {
    check_cases(
        r##"
=== soa read | trap
@soa
type P { u: (), v: i64 }
fn main() {
    var xs = List[P].new()
    xs.push(P(u: (), v: 5))
    let i = xs.len() + 100000usize
    let p = xs[checked i]
    BlockingIo.new().println(f"{p.v}")
}
=== soa write | trap
@soa
type P { u: (), v: i64 }
fn main() {
    var xs = List[P].new()
    xs.push(P(u: (), v: 5))
    let i = xs.len() + 3usize
    xs[checked i] = P(u: (), v: 77)
    BlockingIo.new().println(f"wrote past the end, len {xs.len()}")
}
=== soa of nothing read | trap
@soa
type U { u: (), w: () }
fn main() {
    var xs = List[U].new()
    xs.push(U(u: (), w: ()))
    let i = xs.len() + 3usize
    let p = xs[checked i]
    BlockingIo.new().println("went on")
}
=== soa of nothing write | trap
@soa
type U { u: (), w: () }
fn main() {
    var xs = List[U].new()
    xs.push(U(u: (), w: ()))
    let i = xs.len() + 3usize
    xs[checked i] = U(u: (), w: ())
    BlockingIo.new().println("went on")
}
=== struct of nothing | trap
type U { u: (), w: () }
fn main() {
    var xs = List[U].new()
    xs.push(U(u: (), w: ()))
    let i = xs.len() + 3usize
    let p = xs[checked i]
    BlockingIo.new().println("went on")
}
=== list of nothing | trap
fn main() {
    let xs = List[()].new()
    let u = xs[checked 5usize]
    BlockingIo.new().println("went on after an index out of bounds")
}
=== nothing in a tuple | trap
fn main() {
    var xs = List[()].new()
    xs.push(())
    let i = xs.len() + 3usize
    let p = (xs[checked i], 1)
    BlockingIo.new().println("went on")
}
=== nothing in an array | trap
fn main() {
    var xs = List[()].new()
    xs.push(())
    let i = xs.len() + 3usize
    let p = [xs[checked i]]
    BlockingIo.new().println("went on")
}
=== nothing written | trap
fn main() {
    var xs = List[()].new()
    xs.push(())
    let i = xs.len() + 3usize
    xs[checked i] = ()
    BlockingIo.new().println("went on")
}
=== in bounds | 5 1
@soa
type P { u: (), v: i64 }
fn main() {
    var xs = List[P].new()
    xs.push(P(u: (), v: 4))
    xs[checked 0usize] = P(u: (), v: 5)
    let p = xs[checked 0usize]
    var ys = List[()].new()
    ys.push(())
    ys[checked 0usize] = ()
    let u = ys[checked 0usize]
    BlockingIo.new().println(f"{p.v} {ys.len()}")
}
"##);
}

/// Two numbers that meet have few rounds only if each takes its step once in a round.
#[test]
fn numbers_that_step_in_an_inner_loop() {
    check_cases(
        r##"
=== low | 15
fn f(a: Array[i64, 8], step: i64) -> i64 {
    var i = 0usize
    var j = 7usize
    var s = 0
    while i < j {
        assert(j > 0usize)
        s += a[j]
        var k = 0
        loop {
            i += 1usize
            k += 1
            if k >= step { break }
        }
        j -= 1usize
    }
    s
}
fn main() {
    let a: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    BlockingIo.new().println(f"{f(a, 5)}")
}
=== low, with high first | 3
fn f(inout a: Array[i64, 8], n: i64) -> i64 {
    var lo = 0usize
    var hi = 7usize
    var swaps = 0
    while lo < hi {
        assert(hi > 0usize)
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        swaps += 1
        hi -= 1usize
        loop {
            lo += 1usize
            if lo % 2usize == 0usize { break }
        }
    }
    swaps
}
fn main() {
    var a: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    BlockingIo.new().println(f"{f(&a, 1)}")
}
"##);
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
    let g = par for i in 5..2 reduce(neg: 7.5) { 1.0 }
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
    let g = par for i in 5..2 reduce(neg: 7.5) { 1.0 }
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
type W { a: i64, b: i64 }
fn add(x: W, y: W) -> W { W(a: x.a + y.a, b: x.b + y.b) }
fn main() {
    par_set_threads(8usize)
    let r = par for(grain: 1) i in 0..20000 reduce(add: W(a: 0, b: 0)) { W(a: 1, b: i) }
    BlockingIo.new().println(f"{r.a} {r.b}")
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

/// A size that wraps, or is above `i64::MAX`, stops the program.
#[test]
fn too_large_allocations_trap() {
    check_cases(
        r##"
=== list | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    var xs = List[i64].with_capacity(2305843009213693953usize)
    for i in 0..100000 { xs.push(i) }
    var s = 0
    for x in xs { s += x }
    io.println(f"{s} {xs.capacity()}")
}
=== deque | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    var xs = Deque[i64].with_capacity(2305843009213693953usize)
    for i in 0..100000 { xs.push_back(i) }
    io.println(f"{xs.len()}")
}
=== grown | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    var xs = List[i64].new()
    xs.push(1)
    xs.reserve(2305843009213693952usize)
    io.println(f"{xs.capacity()}")
}
=== map | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    let xs = Map[i64, i64].with_capacity(9223372036854775809usize)
    io.println(f"{xs.len()}")
}
=== channel | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    let c = channel[i64](18446744073709551615usize)
    io.println("no")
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

/// A comparison that is no order may stop a sort, but no element is there twice after it.
#[test]
fn a_sort_without_an_order_traps_or_ends() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    var bad = 0
    for round in 0..200 {
        var xs = List[Box[i64]].new()
        for i in 0..32 { xs.push(Box.new((i * 7919) % 101)) }
        var seed = round * 7 + 1
        xs.sort_unstable_by(fn[&seed](a: Box[i64], b: Box[i64]) -> bool {
            seed = (seed * 1103515245 + 12345) % 2147483648
            (seed / 65536) % 2 == 0 })
        for i in 0usize..xs.len() { for j in 0usize..i { if xs[i].value() == xs[j].value() && (i.wrapping_to_i64() < 0) { bad += 1 } } }
    }
    io.println(f"{bad}")
}
"##;
    let dir = std::env::temp_dir().join(format!("ks_no_order_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ks"), src.replace("let io = BlockingIo.new()", "let io = BlockingIo.new()\n    io.println(\"start\")")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["run", "t.ks"]).output().expect("run ksc");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    // A crash in the heap does not write out the first line.
    assert!(stdout.starts_with("start"), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
}

/// Only UTF-8 gets into a `String`.
#[test]
fn read_file_checks_utf8() {
    check_cases(
        r##"
=== not UTF-8 | rejected,3,ok 4
fn main() {
    let io = BlockingIo.new()
    var bad = List[u8].filled(3usize, 97u8)
    bad[checked 1usize] = 0xF0u8
    let _ = io.write_file_bytes("bad.bin", bad[..])
    match io.read_file("bad.bin") {
        Ok(s) => io.println(f"{s.byte_len()}"),
        Err(IoError.InvalidUtf8) => io.println("rejected"),
        Err(_) => io.println("other"),
    }
    match io.read_file_bytes("bad.bin") {
        Ok(b) => io.println(f"{b.len()}"),
        Err(_) => io.println("other"),
    }
    let _ = io.write_file("good.txt", "a€")
    match io.read_file("good.txt") {
        Ok(s) => io.println(f"ok {s.byte_len()}"),
        Err(_) => io.println("other"),
    }
}
"##);
}

/// A division by zero stops the program, also where the compiler could use that it is undefined in
/// LLVM. The least number divided by -1 wraps, as all other operators do.
#[test]
fn integer_division_is_defined() {
    check_cases(
        r##"
=== by zero | trap after start
fn f(xs: Slice[i64], n: i64) -> i64 { var s = 0
    for i in 0usize..xs.len() { s += xs[i] / checked n }
    s }
fn main() { let io = BlockingIo.new()
    io.println("start")
    let xs = List[i64].filled(3usize, 1)
    let z = io.args().len().wrapping_to_i64() - 1
    io.println(f"{f(xs[..], z)}") }
=== remainder that is not used | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    let z = io.args().len() - 1usize
    let r = 7usize % checked z
    io.println("no")
}
=== compound | trap after start
fn main() { let io = BlockingIo.new()
    io.println("start")
    let z = io.args().len().wrapping_to_i32() - 1i32
    var a = 9i32
    a /= checked z
    var b = 9i32
    b %= checked z
    io.println(f"{a} {b}") }
=== index into an empty list | trap after start
fn pick(xs: Slice[i64], i: usize) -> i64 { xs[i % checked xs.len()] }
fn main() { let io = BlockingIo.new()
    io.println("start")
    let xs = List[i64].new()
    io.println(f"{pick(xs[..], io.args().len() + 4usize)}") }
=== least number | -9223372036854775808 0
fn main() { let io = BlockingIo.new()
    let m = 0 - io.args().len().wrapping_to_i64()
    let big = (0 - 9223372036854775807) + m
    let q = big / checked m
    let r = big % m
    io.println(f"{q} {r}") }
=== least number, small types | -128 0 -2147483648 0
fn main() {
    let io = BlockingIo.new()
    let m = 0 - io.args().len().wrapping_to_i64()
    let (a, b) = (0i8 - 127i8 - 1i8, 0i32 - 2147483647i32 - 1i32)
    io.println(f"{a / checked m.wrapping_to_i8()} {a % checked m.wrapping_to_i8()} {b / checked m.wrapping_to_i32()} {b % checked m.wrapping_to_i32()}")
}
=== vector for | trap after -2147483648 -2147483648
fn f(inout out: List[i32], a: List[i32], b: List[i32]) requires a.len() == out.len() && b.len() == out.len() {
    vector for i in 0usize..out.len() { out[i] = a[i] / checked b[i] + a[i] % checked b[i] }
}
fn main() {
    let io = BlockingIo.new()
    let a = List[i32].filled(37usize, 0i32 - 2147483647i32 - 1i32)
    var b = List[i32].filled(37usize, 0i32 - 1i32)
    var o = List[i32].filled(37usize, 0i32)
    assert(a.len() == o.len() && b.len() == o.len())
    f(&o, a, b)
    io.println(f"{o[checked 0usize]} {o[checked 36usize]}")
    b[checked 9usize] = 0i32
    assert(a.len() == o.len() && b.len() == o.len())
    f(&o, a, b)
    io.println("no")
}
"##);
}

/// What `check --unproven` says about divisions: these are the ones with a check. A `checked` keeps it.
#[test]
fn a_proven_divisor_has_no_check() {
    let src = r##"fn plain(a: usize, n: usize) -> usize { a / checked n }
fn branch(a: usize, n: usize) -> usize { if n != 0usize { a / n } else { 0usize } }
fn known(a: i64, n: i64) -> i64 {
    assert(n > 0)
    a % n
}
fn twice(a: usize, n: usize) -> usize { a / checked n + a % n }
fn list(xs: List[i64], i: usize) -> i64 { if xs.is_empty() { 0 } else { xs[i % xs.len()] } }
fn number(a: i64) -> i64 { a / 7 }
fn small(a: i32, n: i32) -> i32 { a / checked n }
fn main() {
    var xs = List[i64].filled(3usize, 1)
    xs[checked 2usize] = 3
    let s = plain(9usize, 2usize) + branch(9usize, 2usize) + twice(9usize, 2usize)
    BlockingIo.new().println(f"{s} {known(9, 2)} {list(xs, 5usize)} {number(9)} {small(9i32, 2i32)}")
}
"##;
    let dir = std::env::temp_dir().join(format!("ks_divisors_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ks"), src).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(args).output().expect("run ksc");
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let list = run(&["check", "--unproven", "t.ks"]);
    let output = run(&["run", "t.ks"]);
    let _ = std::fs::remove_dir_all(&dir);
    // The second division of `twice` is after the check of the first one.
    assert_eq!(list.trim(), "runtime checks left: 0, and 3 with `checked`");
    assert_eq!(output.trim(), "13 1 3 1 4");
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

/// Builds `src` and runs it in its own directory, once for each `(input, threads)`.
fn build_and_run(name: &str, src: &str, runs: &[(&[u8], &str)]) -> Vec<String> {
    use std::io::Write;
    use std::process::Stdio;
    let dir = std::env::temp_dir().join(format!("ks_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ks"), src).unwrap();
    let exe = dir.join("t.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["build", "t.ks", "-o", "t.exe"]).output().expect("run ksc");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let outputs = runs.iter().map(|(input, threads)| {
        let mut child = Command::new(&exe)
            .current_dir(&dir)
            .env("KS_THREADS", threads)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run the program");
        child.stdin.take().unwrap().write_all(input).unwrap();
        let start = std::time::Instant::now();
        while child.try_wait().unwrap().is_none() {
            if start.elapsed().as_secs() > 60 {
                let _ = child.kill();
                panic!("{name} with {threads} threads hangs");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{name} with {threads} threads: {:?}", out.status);
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
    });
    let outputs = outputs.collect();
    let _ = std::fs::remove_dir_all(&dir);
    outputs
}

#[test]
fn read_line_returns_the_whole_line() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    for i in 0..8 {
        match io.read_line() {
            Ok(Some(s)) => io.println(f"{s.byte_len()} {s.count_chars()}"),
            Ok(None) => io.println("end"),
            Err(IoError.InvalidUtf8) => io.println("not UTF-8"),
            Err(_) => io.println("failed"),
        }
    }
}
"##;
    let mut input = vec![b'a'; 4095];
    input.push(b'\n');
    input.extend(vec![b'b'; 100_000]);
    // `é` lies over the old limit of 4095 bytes.
    input.extend(b"\n\n");
    input.extend(vec![b'c'; 4094]);
    input.extend("é\nx\0y\n\u{e9}".as_bytes());
    input.extend(b"\xff\nlast");
    let out = build_and_run("read_line", src, &[(&input, "1")]);
    assert_eq!(out[0], "4095 4095\n100000 100000\n0 0\n4096 4095\n3 3\nnot UTF-8\n4 4\nend\n");
}

#[test]
fn file_functions_return_the_right_error() {
    // A console's input and `/dev/full` open for writing, and refuse what is written.
    let full = if cfg!(windows) { "CONIN$" } else { "/dev/full" };
    let src = r##"fn name(e: IoError) -> Str {
    match e {
        IoError.NotFound => "NotFound",
        IoError.PermissionDenied => "PermissionDenied",
        IoError.Failed => "Failed",
        IoError.InvalidUtf8 => "InvalidUtf8",
        _ => "other",
    }
}
fn read(io: Io, path: Str) {
    match io.read_file(path) { Ok(s) => io.print(f"{s.byte_len()} "), Err(e) => io.print(f"{name(e)} ") }
    match io.read_file_bytes(path) { Ok(s) => io.println(f"{s.len()}"), Err(e) => io.println(name(e)) }
}
fn write(io: Io, path: Str, text: Str) {
    let a = match io.write_file(path, text) { Ok(_) => "ok", Err(e) => name(e) }
    let b = match io.write_file_bytes(path, text.as_bytes()) { Ok(_) => "ok", Err(e) => name(e) }
    io.println(f"{a} {b}")
}
fn main() {
    let io = BlockingIo.new()
    read(io, "missing")
    write(io, "missing/file", "x")
    write(io, ".", "x")
    var big = String.new()
    for i in 0..300000 { big.push_str("x") }
    write(io, "FULL", "x")
    write(io, "FULL", big.as_str())
    var raw = Bytes.new()
    raw.push(102u8)
    raw.push(0u8)
    let nul = String.try_from_utf8(move raw).unwrap()
    write(io, nul.as_str(), "x")
    read(io, nul.as_str())
    read(io, "f")
    write(io, "file", big.as_str())
    read(io, "file")
    write(io, "file", "")
    read(io, "file")
    var bad = Bytes.new()
    bad.push(255u8)
    bad.push(0u8)
    let _ = io.write_file_bytes("file", bad.as_slice()).unwrap()
    read(io, "file")
}
"##;
    let out = build_and_run("file_errors", &src.replace("FULL", full), &[(b"", "1")]);
    let lines: Vec<&str> = out[0].lines().collect();
    let directory = if cfg!(windows) { "PermissionDenied PermissionDenied" } else { "Failed Failed" };
    let expected = [
        "NotFound NotFound", "NotFound NotFound", directory, "Failed Failed", "Failed Failed", "Failed Failed",
        "Failed Failed", "NotFound NotFound", "ok ok", "300000 300000", "ok ok", "0 0", "InvalidUtf8 2",
    ];
    assert_eq!(lines, expected);
}

/// The body of a group holds a lock that its tasks take: they wait for the body, with one thread
/// and with more of them than a deque holds too.
#[test]
fn a_group_body_may_hold_a_lock_that_its_tasks_take() {
    let src = r##"fn work(n: i64) -> i64 {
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
    let order = log.lock().value().copy()
    if par_num_threads() == 1usize {
        io.println(f"{order[checked 0usize]} {order[checked 1usize]} {order[checked 2usize]} {order[checked 3usize]}")
    }
}
"##;
    let out = build_and_run("group_lock", src, &[(b"", "1"), (b"", "2"), (b"", "8")]);
    assert_eq!(out, ["3 30000 30000\n0 1 2 3\n", "3 30000 30000\n", "3 30000 30000\n"]);
}

/// `n != 0` is enough for a divisor of every type up to 64 bits, and `checked` keeps the check.
#[test]
fn a_divisor_is_proven_or_checked() {
    check_cases(r##"
=== proven | -3 3 -4 -6 9 -3,4 -4 0,-1 -1 -1 0,4 0,1024819115206086200
fn q64(a: i64, n: i64) -> i64 requires n != 0 { a / n }
fn q32(a: u32, n: u32) -> u32 requires n != 0 { a % n }
fn q8(a: i8, n: i8) -> i8 requires 0 != n { a / n }

fn gcd(a: i64, b: i64) -> i64 {
    var x = a
    var y = b
    while y != 0 {
        let t = x % y
        x = y
        y = t
    }
    x
}

fn fixed(a: i32, d: i32) -> i32 {
    var by = d
    if by == 0 { by = 1 }
    a / by
}

fn early(a: u8, d: u8) -> u8 {
    if d == 0 { return 0 }
    a / d
}

fn cast(a: i64, d: i32) -> i64 {
    if d == 0 { return 0 }
    a / d.to_i64()
}

fn compound(a: i64, d: i64) -> i64 {
    var x = a
    assert(d != 0)
    x /= d
    x %= d
    x
}

fn vector(inout xs: List[i64], d: i64) {
    if d == 0 { return }
    vector for i in 0..xs.len() {
        xs[i] = xs[i] / d
    }
}

fn vector_checked(inout xs: List[i64], d: i64) {
    vector for i in 0..xs.len() {
        xs[i] /= checked d
    }
}

fn index8(xs: List[i64], i: u8) -> i64 {
    if i.to_usize() < xs.len() { xs[i.to_usize()] } else { 0 }
}

fn index32(xs: List[i64], i: i32) -> i64 {
    if i >= 0 && i.wrapping_to_usize() < xs.len() { xs[i.wrapping_to_usize()] } else { 0 }
}

fn main() {
    BlockingIo.new().println(f"{q64(7, -2)} {q32(7, 4)} {q8(-9, 2)} {gcd(48, -18)} {fixed(9, 0)} {fixed(9, -3)}")
    BlockingIo.new().println(f"{early(9, 2)} {cast(9, -2)} {compound(29, 5)}")
    var xs = List[i64].filled(9, 12)
    vector(&xs, -5)
    vector_checked(&xs, 2)
    BlockingIo.new().println(f"{xs[checked 0]} {xs[checked 8]} {index8(xs, 3)} {index32(xs, -1)}")
    let checked: i64 = 3
    let z = 12 / checked
    BlockingIo.new().println(f"{z} {12 % checked}")
    var big: i64 = -9223372036854775807
    big -= 1
    let n = 0 - xs.len().wrapping_to_i64()
    BlockingIo.new().println(f"{big / checked n}")
}
=== nothing known | E0048
fn f(a: i64, n: i64) -> i64 { a / n }
fn main() { let _ = f(1, 2) }
=== may be zero | E0048
fn f(a: i64, n: i64) -> i64 { if n >= -3 { a % n } else { 0 } }
fn main() { let _ = f(1, 2) }
=== a sum that may wrap | E0048
fn f(a: i32, n: i32) -> i32 { if n >= 0i32 { a / (n + 1i32) } else { 0i32 } }
fn main() { let _ = f(1i32, 2i32) }
=== a sum that may wrap, u8 | E0048
fn f(a: u8, n: u8) -> u8 { a / (n + 1u8) }
fn main() { let _ = f(1u8, 2u8) }
=== a cast that cuts bits off | E0048
fn f(a: u8, n: i64) -> u8 { if n != 0 { a / n.wrapping_to_u8() } else { 0u8 } }
fn main() { let _ = f(1u8, 256) }
=== changed after the check | E0048
fn f(a: i64, n: i64) -> i64 { var d = n
    if d != 0 { d -= 1
        return a / d }
    0 }
fn main() { let _ = f(1, 2) }
=== compound | E0048
fn f(a: u32, n: u32) -> u32 { var x = a
    x /= n
    x }
fn main() { let _ = f(1u32, 2u32) }
=== vector for | E0048
fn f(inout xs: List[i64], n: i64) { vector for i in 0..xs.len() { xs[i] = xs[i] % n } }
fn main() { }
=== vector for over a fixed number | E0048
fn f(inout xs: Array[i64, 8], n: i64) { vector for i in 0..8 { xs[i] = xs[i] % n } }
fn main() { }
=== vector for with a condition | ok
fn f(inout xs: Array[i64, 8], n: i64) { vector for i in 0..8 { let e = xs[i]
    var q = 0
    if e != 0 { q = n / e }
    xs[i] = q } }
fn main() { BlockingIo.new().println("ok") }
=== a call that does not show it | E0046
fn f(a: i32, n: i32) -> i32 requires n != 0 { a / n }
fn main() { let _ = f(1i32, BlockingIo.new().args().len().wrapping_to_i32()) }
=== a checked call | trap
fn f(a: i32, n: i32) -> i32 requires n != 0 { a / n }
fn main() { let _ = f(1i32, checked BlockingIo.new().args().len().wrapping_to_i32() - 1i32) }
=== checked for floats | E0047
fn main() { let x = BlockingIo.new().args().len().to_f64()
    let _ = 1.0 / checked x }
=== checked for floats, compound | E0047
fn main() { var x = BlockingIo.new().args().len().to_f64()
    x /= checked x }
"##);
}

#[test]
fn escapes_in_literals() {
    check_cases(r##"
=== known | 3 0 97,3 0,true true,'"
fn main() { let io = BlockingIo.new()
    let s = "\0a\\"
    io.println(f"{s.byte_len()} {s.as_bytes()[checked 0usize]} {s.as_bytes()[checked 1usize]}")
    let t = f"\0{1}\\".to_string()
    io.println(f"{t.byte_len()} {t.as_str().as_bytes()[checked 0usize]}")
    let (a, b) = ('\'', '\0')
    io.println(f"{a == '\''} {b == '\0'}")
    io.println("\'\"") }
=== string | E0001
fn main() { let s = "a\d" }
=== format string | E0001
fn main() { let s = f"a\d{1}".to_string() }
=== char | E0001
fn main() { let s = '\d' }
"##);
}

/// Builds `src` with `flags`, runs it with `arg`, and gives what it writes to stdout and stderr.
fn build_and_stop(name: &str, flags: &[&str], src: &str, args: &[&str]) -> Vec<(bool, String, String)> {
    let dir = std::env::temp_dir().join(format!("ks_stop_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ks"), src).unwrap();
    let exe = dir.join("t.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["build", "t.ks", "-o", "t.exe"]).args(flags).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = |arg: &&str| {
        let out = Command::new(&exe).arg(arg).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (out.status.success(), text(&out.stdout), text(&out.stderr))
    };
    let results = args.iter().map(run).collect();
    let _ = std::fs::remove_dir_all(&dir);
    results
}

/// A program that stops says why and where, on one line. For std, that is where the program calls it.
#[test]
fn a_stop_says_why_and_where() {
    let src = r##"fn need(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let io = BlockingIo.new()
    let k = io.args()[checked 1usize].try_parse_i64().unwrap()
    let n = k.wrapping_to_usize()
    var xs = List[i64].filled(3, 1)
    io.println("before")
    if k == 1 { assert(k > 5 && n % 2usize == 0usize) }
    if k == 2 { io.println(f"{xs[checked n + 7usize]}") }
    if k == 3 { io.println(f"{xs[checked n..2usize].len()}") }
    if k == 4 { io.println(f"{10 / checked (k - 4)}") }
    if k == 5 {
        let o: Result[i64, i64] = Err(k)
        io.println(f"{o.unwrap()}")
    }
    if k == 6 { io.println(f"{need(xs, checked n)}") }
    if k == 7 { xs.reserve(0usize - n) }
    if k == 8 { let y = xs.remove(checked n) }
    if k == 9 { io.println("é"[checked 1usize..2usize]) }
    if k == 10 {
        for i in 0usize..n { xs[checked i] = 2 }
    }
    if k == 11 { thread_spawn(fn() { assert(false) }).join() }
    if k == 12 { xs.reserve(1usize << 59usize) }
}
"##;
    let wants = [
        ("1", "t.ks:8:17: stopped: assert failed: k > 5 && n % 2usize == 0usize"),
        ("2", "t.ks:9:30: stopped: index 9 is out of bounds: the length is 3"),
        ("3", "t.ks:10:31: stopped: range 3..2 is out of bounds: the length is 3"),
        ("4", "t.ks:11:31: stopped: division by zero"),
        ("5", "t.ks:14:23: stopped: `unwrap` of an `Err`"),
        ("6", "t.ks:16:31: stopped: this call requires `i < xs.len()`"),
        ("7", "t.ks:17:17: stopped: an allocation of 18446744073709551612 elements with 8 bytes each is too large"),
        ("8", "t.ks:18:25: stopped: this call requires `idx < self.len()`"),
        ("9", "t.ks:19:28: stopped: byte 1 is inside a character, and a `Str` cannot start or end there"),
        ("10", "t.ks:21:30: stopped: an index is out of bounds"),
        ("11", "t.ks:23:38: stopped: assert failed: false"),
        ("12", "t.ks:24:18: stopped: out of memory: an allocation of 4611686018427387928 bytes failed"),
    ];
    let args: Vec<&str> = wants.iter().map(|w| w.0).collect();
    let mut wrong = Vec::new();
    for ((ok, out, err), (arg, want)) in build_and_stop("why", &[], src, &args).into_iter().zip(wants) {
        if ok || out != "before\n" || err != format!("{want}\n") {
            wrong.push(format!("{arg}: ok {ok}, stdout {out:?}\n  wants {want}\n  got   {err}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `--check-overflow` stops where `+ - *` or a negation does not fit. The `wrapping_` functions do not
/// stop, and neither does std.
#[test]
fn overflow_stops_if_asked() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    let k = io.args()[checked 1usize].try_parse_i64().unwrap()
    let big = 9223372036854775807 - 1 + (k - k)
    let small = 250u8 + (k - k).wrapping_to_u8()
    if k == 1 { io.println(f"{big + k + 1}") }
    if k == 2 { io.println(f"{k.wrapping_to_usize() - 3usize}") }
    if k == 3 { io.println(f"{small * k.wrapping_to_u8()}") }
    if k == 4 { io.println(f"{-(-big - k + 2)}") }
    if k == 5 {
        var s = big
        s += k
        io.println(f"{s}")
    }
    if k == 6 {
        io.println(f"{big.wrapping_add(k)} {small.wrapping_mul(2u8)} {0usize.wrapping_sub(1usize)} {(-big - 2).wrapping_neg()}")
        var m = Map[i64, i64].new()
        m.insert(k, 3)
        io.println(f"{m.get(k).unwrap()}")
    }
}
"##;
    let args = ["1", "2", "3", "4", "5", "6"];
    let wraps = build_and_stop("wrap", &[], src, &args);
    assert!(wraps.iter().all(|r| r.0), "{wraps:?}");
    let last = "-9223372036854775804 244 18446744073709551615 -9223372036854775808\n3\n";
    let wants = [
        "t.ks:6:31: stopped: integer overflow in 9223372036854775807 + 1",
        "t.ks:7:31: stopped: integer overflow in 2 - 3",
        "t.ks:8:31: stopped: integer overflow in 250 * 3",
        "t.ks:9:33: stopped: integer overflow in -9223372036854775806 - 4",
        "t.ks:12:9: stopped: integer overflow in 9223372036854775806 + 5",
    ];
    for flag in ["--check-overflow", "--check-overflow=all"] {
        let stops = build_and_stop("overflow", &[flag], src, &args);
        for ((ok, _, err), want) in stops.iter().zip(wants) {
            assert!(!ok && err.trim_end() == want, "{flag} wants {want}, got {err}");
        }
        assert_eq!((stops[5].0, stops[5].1.as_str()), (true, last), "{flag}: {}", stops[5].2);
    }
    assert_eq!(wraps[5].1, last);
}

#[test]
fn print_writes_zero_bytes_and_long_lines() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    io.println("ab\0cd")
    io.print("x\0y")
    io.println("|")
    let sizes = [510, 511, 512, 5000]
    for k in 0..4 {
        let n = sizes[k]
        var s = String.new()
        for i in 0..n { s.push('a') }
        io.println(s.as_str())
    }
}
"##;
    let out = &build_and_stop("print", &[], src, &[""])[0].1;
    let long: String = [510, 511, 512, 5000].map(|n| "a".repeat(n) + "\n").concat();
    assert_eq!(*out, format!("ab\0cd\nx\0y|\n{long}"));
}

/// The place and code of each error of `ksc check` for these files, where `main.ks` is the root.
fn errors_of(name: &str, files: &[(&str, &str)]) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("ks_errors_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (file, src) in files {
        std::fs::write(dir.join(file), src).unwrap();
    }
    let args = ["check", "main.ks", "--error-format=json"];
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(args).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    let field = |line: &str, name: &str| {
        let rest = line.split_once(&format!("\"{name}\":")).unwrap_or_else(|| panic!("{line}")).1;
        rest.trim_start_matches('"').split([',', '"', '}']).next().unwrap().to_string()
    };
    let place = |l: &str| format!("{}:{} {}", field(l, "file").trim_end_matches(".ks"), field(l, "line_start"), field(l, "code"));
    err.lines().map(place).collect()
}

/// Every mistake of all functions and modules in one run, in the order of the source, and nothing
/// that only follows from one.
#[test]
fn one_run_shows_every_mistake_once() {
    let main = r##"use util
fn a() -> i64 {
    let q: i64 = "text"
    let r = q + 1
    let s = nope(3)
    let t = missing + missing
    s + r + t + missing
}
fn index(xs: List[i64], i: usize) -> i64 { xs[i] }
fn divide(a: i64, b: i64) -> i64 { a / b }
fn after_a(xs: List[i64]) -> i64 { xs[a().wrapping_to_usize()] }
fn eat(move v: List[i64]) -> usize { v.len() }
fn moved() -> usize {
    let v = List[i64].new()
    let n = eat(move v)
    let m = v.len()
    n + m + v.len()
}
fn loan() {
    var xs = List[i64].filled(3, 1)
    for x in xs { xs.push(x) }
}
fn any[T: Copy](x: T) -> T {
    let y: i64 = true
    x
}
fn unknown(x: Nothing) -> i64 { 1 }
fn main() {
    let io = BlockingIo.new()
    let k = any(1) + any(2) + unknown(1)
    any(2.0)
    any("s")
    if k { io.println("a") }
    let c = 1
    c = 2
    c += 1
    while 3 { }
    io.println(f"{a()} {index(List[i64].new(), 0)} {divide(1, 2)} {after_a(List[i64].new())} {moved()}")
    loan()
}
"##;
    let util = "pub fn helper(x: i64) {\n    let y = zzz\n    let w: bool = 1\n}\n";
    let want = [
        "main:3 E0006", "main:5 E0004", "main:6 E0003", "main:9 E0046", "main:10 E0048", "main:16 E0011", "main:21 E0041",
        "main:24 E0006", "main:27 E0005", "main:35 E0008", "main:37 E0006", "util:2 E0003", "util:3 E0006",
    ];
    let got = errors_of("many", &[("main.ks", main), ("util.ks", util)]);
    assert_eq!(got, want);
}

#[test]
fn the_parser_goes_on_after_an_error() {
    let main = r##"use util
type P { x i64 }
fn f(a: i64) -> i64 {
    let mut x = 5;
    let y = = 3
    if a > 2 {
        let z = * / 2
        x += 1;
    }
    x
}
impl P {
    fn m(self -> i64 { 1 }
    fn n(self) -> i64 { let a = = 2 }
}
fn g() {
    if true {
        let a = 1
fn h() -> i64 {
    let q: List<i64> = 3
    1
}
"##;
    let want = [
        "main:2 E0002", "main:4 E0039", "main:4 E0039", "main:5 E0002", "main:7 E0002", "main:8 E0039", "main:13 E0002",
        "main:14 E0002", "main:19 E0002", "main:20 E0039", "util:1 E0002",
    ];
    assert_eq!(errors_of("parse", &[("main.ks", main), ("util.ks", "fn u( { }\n")]), want);
    // One bracket too many or too few is one error.
    let whole = "fn f(a: i64) -> i64 {\n    let g = [a, 2]\n    if a > 1 {\n        match a {\n            2 => { 1 },\n            _ => (3),\n        }\n    } else {\n        2\n    }\n}\nfn main() { let _ = f(1) }\n";
    assert_eq!(errors_of("whole", &[("main.ks", whole)]), [""; 0]);
    for (i, _) in whole.match_indices(['{', '}', '(', ')', '[', ']']) {
        let src = format!("{}{}", &whole[..i], &whole[i + 1..]);
        assert_eq!(errors_of("bracket", &[("main.ks", &src)]).len(), 1, "{src}");
    }
}

#[test]
fn many_errors_are_counted_and_fixed_in_one_pass() {
    let dir = std::env::temp_dir().join(format!("ks_many_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ksc = |args: &[&str], rounds: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(args).env("KSC_FIX_MAX_ROUNDS", rounds).output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let wrong: String = (0..60).map(|i| format!("fn wrong{i}() -> i64 {{ \"a\" }}\n")).collect();
    std::fs::write(dir.join("t.ks"), wrong + "fn main() {}\n").unwrap();
    let (_, text) = ksc(&["check", "t.ks"], "50");
    assert!(text.ends_with("and 10 more errors\n") && text.matches("E0006").count() == 50, "{text}");
    assert_eq!(ksc(&["check", "t.ks", "--error-format=json"], "50").1.lines().count(), 60);
    std::fs::write(dir.join("t.ks"), "fn main() {\n    let mut a = 1;\n    let mut b = 2;\n    a += b;\n    b += a;\n}\n").unwrap();
    let (ok, text) = ksc(&["fix", "t.ks"], "1");
    assert!(ok && text.contains("applied 6 fix(es) to 1 file(s)"), "{text}");
    let fixed = std::fs::read_to_string(dir.join("t.ks")).unwrap();
    assert_eq!(fixed, "fn main() {\n    var a = 1\n    var b = 2\n    a += b\n    b += a\n}\n");
    // Tests stop at an overflow, except with `off`.
    let src = "@test\nfn grows() {\n    var x: u8 = 250u8\n    for i in 0..9 { x += 1u8 }\n    assert(x == 3u8)\n}\nfn main() {}\n";
    std::fs::write(dir.join("t.ks"), src).unwrap();
    let (ok, text) = ksc(&["test", "t.ks"], "1");
    assert!(!ok && text.contains("t.ks:4:21: stopped: integer overflow in 255 + 1"), "{text}");
    let (ok, text) = ksc(&["test", "--check-overflow=off", "t.ks"], "1");
    assert!(ok, "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A body that nothing uses is checked, and a name declared twice in one list is an error.
#[test]
fn nothing_wrong_is_silent() {
    let cases = [
        ("fn two(f: fn(i64) -> i64) -> i64 { nope }", "E0003"),
        ("type P { x: i64 }\nimpl P { fn two(self, f: fn(i64) -> i64) -> i64 { nope } }", "E0003"),
        ("fn two(f: fn(i64) -> Nope) -> i64 { let a = f(1)\n a }\nfn g() -> i64 { two(fn(k: i64) => k) }", "E0005"),
        ("trait T { fn a(self) -> i64\n fn a(self) -> bool }", "E0007"),
        ("trait T { type O }\ntype P { x: i64 }\nimpl T for P { type O = i64\n type O = bool }", "E0007"),
        ("enum E { A, B, A }", "E0007"),
        ("fn f(x: i64, x: i64) -> i64 { x }", "E0007"),
        ("fn f[T, T](x: T) -> i64 { 1 }", "E0007"),
        ("fn f() { let g = fn(a: i64, a: i64) => a }", "E0007"),
        ("fn f() { let (p, p) = (1, 2) }", "E0007"),
    ];
    for (src, code) in cases {
        let got = errors_of("silent", &[("main.ks", &format!("{src}\nfn main() {{}}\n"))]);
        assert!(got.len() == 1 && got[0].ends_with(code), "wants {code}, got {got:?}: {src}");
    }
    // A module without `main` is right, but not a program.
    let dir = std::env::temp_dir().join(format!("ks_no_main_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ks"), "fn f() {}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(["build", "t.ks", "--error-format=json"]).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.lines().count() == 1 && err.contains("E0004"), "{err}");
    let right = "fn two(f: fn(i64) -> i64, _: i64, _: i64) -> i64 { f(1) }\nfn main() { let (_, _) = (1, 2) }\n";
    assert_eq!(errors_of("silent_ok", &[("main.ks", right)]), [""; 0]);
}
