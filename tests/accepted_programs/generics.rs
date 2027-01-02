//! Generic bodies, bounds and comptime parameters.

use super::check_cases;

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
fn main() { let r = f(BlockingIo.new(), "pado_probe_tmp.bin")
 assert(r.is_ok()) }
=== g_unused | E0004
fn f[T](x: T) -> i64 { x.foo() }
fn main() { }
=== g_assoc_hint | E0005 & unknown type `Nope` & import the type
trait A { type Item
 fn pick[T](self, x: T) }
type L { a: i64 }
impl A for L { type Item = Nope
 fn pick[T](self, x: T) {} }
fn main() { }
=== g_two_methods | E0005 & unknown trait `Nope` & unknown type `Gone`
type L { a: i64 }
impl L { fn a[T: Nope](self, x: T) {}
 fn b[T](self, x: Gone) {} }
fn main() { }
=== g_other_module | 5
use std.sync
fn get[T: Copy](a: sync.Arc[T]) -> T { a.get() }
fn main() { BlockingIo.new().println(f"{get(sync.Arc.new(5))}") }
=== g_endless | E0064 & `g` needs itself
fn g[T](n: i64) -> i64 { g[Option[T]](n) }
fn main() { let o = g[i64](1) }
=== g_endless_twice | E0064
fn g[T](n: i64) -> i64 { if n == 0 { 0 } else { g[(T, T)](n - 1) } }
fn main() { }
=== g_endless_closure | E0064
fn f(g: fn(i64) -> i64, n: i64) -> i64 { if n == 0 { g(1) } else { f(fn(x) => g(x) + 1, n - 1) } }
fn main() { let o = f(fn(x) => x, 3) }
=== g_ends | 2,1
fn g[T: Show](x: T, n: i64) -> i64 { if n == 0 { 1 } else { g(x, n - 1) + h[Option[T]](n) } }
fn h[T](n: i64) -> i64 { 0 }
fn f[comptime N: usize]() -> i64 { if N == 0 { 1 } else { f[N - 1]() } }
fn main() { let io = BlockingIo.new()
 let n = g(1, 3) + g(true, 2)
 io.println(f"{n}")
 io.println(f"{f[40]()}") }
=== g_op | E0022
fn add[T](a: T, b: T) -> T { a + b }
fn main() { let n = add(1, 2) }
=== g_op_ok | 3,true,7
fn add[T: Add](a: T, b: T) -> T { a + b }
fn max_val[T: Ord + Copy](a: T, b: T) -> T { if a < b { b } else { a } }
fn same[T: Eq + Clone](a: T, b: T) -> bool { let c = a.clone()
 c == b && a != b == false }
fn main() { let io = BlockingIo.new()
 io.println(f"{add(1, 2)}")
 io.println(f"{same(2, 2)}")
 io.println(f"{max_val(7, 2)}") }
=== g_ord | E0022
fn m[T: Eq](a: T, b: T) -> bool { a < b }
fn main() { let n = m(1, 2) }
=== g_copy | E0015
fn dup[T](x: T) -> T { x.clone() }
fn main() { let n = dup(1) }
=== g_listcopy | E0015
fn dup[T](x: List[T]) -> List[T] { x.clone() }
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
fn each[T: Clone](xs: List[T], f: fn(T) -> i64) -> i64 { var s = 0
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
use std.thread.thread_spawn
fn s[T](move x: T) { let h = thread_spawn(fn[move x]() -> i64 => 1) }
fn main() { s(1) }
=== g_spawn_ok | 1
use std.thread.thread_spawn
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
@derive(Show, Debug, Eq, Ord, Hash, Clone)
type P[T] { a: T }
@derive(Show, Eq, Clone)
enum E[T] { A(x: T), B }
fn main() { let io = BlockingIo.new()
 let p = P(a: 1)
 io.println(f"{p == p.clone()}")
 io.println(f"{p}".to_string().as_str()) }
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
@derive(Copy)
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
use std.mem.Region
fn f[T](inout r: Region, move x: T) { let b = r.alloc(move x) }
fn main() { }
=== std_region_ok | 5
use std.mem.Region
fn f[T: Copy](inout r: Region, x: T) -> T { let b = r.alloc(move x)
 b.with_ref(fn(v) => v) }
fn main() { region r { let k = f(&r, 5)
 BlockingIo.new().println(f"{k}") } }
=== std_mutex | E0033
use std.sync.Mutex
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

/// `x.hash()` for a `T: SimdElem + Hash` is that of `Hash`, also if a trait of the program has one, and only for a value that is a `T`.
#[test]
fn a_bound_of_std_next_to_simd_elem() {
    check_cases(
        r##"
=== e_hash | true true true 77 77
trait Mine {
    fn hash(self) -> u64
}
impl Mine for i64 {
    fn hash(self) -> u64 { 77 }
}
impl Mine for i32 {
    fn hash(self) -> u64 { 78 }
}

fn by_bound[T: Hash](x: T) -> u64 { x.hash() }
fn elem[T: SimdElem + Hash](x: T) -> u64 { x.hash() }
fn of_let[T: SimdElem + Hash](x: T) -> u64 {
    let y = x
    y.hash()
}
fn of_list[T: SimdElem + Hash](xs: List[T]) -> u64 {
    var s = 0u64
    for x in xs { s = s.wrapping_add(x.hash()) }
    s.wrapping_add(xs[checked 0].hash())
}
fn other[T: SimdElem + Hash](x: T, y: i64) -> u64 { y.hash() }
fn main() {
    let i = 5
    var xs = List[i64].new()
    xs.push(i)
    let h = by_bound(i)
    let io = BlockingIo.new()
    io.println(f"{h != 77 && elem(i) == h && elem(25u8) == by_bound(25u8)} {of_let(i) == h} {of_list(xs) == h.wrapping_add(h)} {other(i, 3)} {other(25u8, 3)}")
}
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

/// A body that is wrong for any type gets no further errors from the types that it is used with.
#[test]
fn a_wrong_generic_body_has_only_its_own_errors() {
    let dir = std::env::temp_dir().join(format!("pado_wrong_body_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = "fn g[T: Show](io: Io, x: T) { let _ = x.clone() + 1.5 }\nfn h(io: Io) { g(io, 1) }\nfn main() { }\n";
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["check", "--error-format=json", "t.pa"]).output().expect("run pado");
    let _ = std::fs::remove_dir_all(&dir);
    let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && text.contains("E0015") && !text.contains("E0006"), "{text}");
}

/// Parts of constants and of `comptime` parameters are known values, and a use without an end is an error.
#[test]
fn parts_of_known_values() {
    check_cases(
        r##"
=== parts_of_constants | 23 true 15 7
type Q { b: bool, c: Array[(i64, bool), 2] }
type P { a: i64, t: Array[i64, 2], q: (i64, Q) }
impl P { fn sum(self) -> i64 { self.a + self.t[1] } }
comptime let C = P(a: 1, t: [2, 4], q: (3, Q(b: true, c: [(5, true), (6, false)])))
comptime let D = C.q.1.c[1].0 + C.a
fn of(comptime p: P, comptime t: Array[i64, 2], i: usize) -> i64 { p.t[checked i] + t[checked i] + t[1] + p.a }
fn main() {
    let io = BlockingIo.new()
    let i = io.args().len() - 1
    if C.q.1.b { io.print(f"{C.t[checked i] + C.a + C.q.0 + C.q.1.c[checked i].0 + C.q.1.c[1].0 + C.sum() + 1} ") } else { nope() }
    io.println(f"{C.q.1.b} {of(C, [3, 9], i)} {D}")
}
=== no_field_of_a_constant | E0006
type P { a: i64 }
comptime let C = P(a: 1)
fn main() { let x = C.b }
=== behind_the_end_of_a_parameter | E0029
fn f(comptime t: Array[i64, 2]) -> i64 { t[2] }
fn main() { let x = f([1, 2]) }
=== other_values_without_an_end | E0064
fn f[comptime N: usize]() -> usize { f[N + 1]() + f[N * 2]() }
fn main() { let x = f[1]() }
=== other_values_of_two | E0064
fn f(comptime n: i64) -> i64 { g(n + 1) }
fn g(comptime n: i64) -> i64 { f(n + 1) }
fn main() { let x = f(1) }
=== without_an_end_at_compile_time | E0064
comptime let X = f[1]()
fn f[comptime N: usize]() -> usize { f[N + 1]() }
fn main() { }
=== many_values_with_an_end | 300
fn f[comptime N: usize]() -> usize { if N == 0 { 0 } else { f[N - 1]() + 1 } }
fn main() { BlockingIo.new().println(f"{f[300]()}") }
=== function_of_a_type_with_a_function | E0009
type P { a: i64 }
impl P { fn make(f: fn(i64) -> i64) -> P { P(a: f(1)) } }
fn main() { let p = P.make(fn(x: i64) => x) }
"##,
    );
}
