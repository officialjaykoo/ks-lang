//! Right programs, each with the nearest wrong ones.

use std::process::Command;

/// `=== name | wanted`, then the program behind what all share. What is wanted is an error (`E0011 & part of the message`), or what the
/// program prints, with `,` between lines, or `passes` for one with a `@test`, which also stops at an overflow. A wrong program without a `main` gets an empty one.
fn check_cases(shared: &str, cases: &str) {
    let pado = env!("CARGO_BIN_EXE_pado");
    let mut bad = String::new();
    for case in cases.split("=== ").skip(1) {
        let (head, text) = case.split_once('\n').unwrap();
        let (name, want) = head.split_once(" | ").unwrap();
        let dir = std::env::temp_dir().join(format!("pado_right_{name}_{}_{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let end = if text.contains("fn main()") { "" } else { "fn main() {}\n" };
        std::fs::write(dir.join("t.pa"), format!("{shared}{text}{end}")).unwrap();
        let is_wrong = want.starts_with("E00");
        let out = Command::new(pado).current_dir(&dir).args([if is_wrong { "check" } else if want == "passes" { "test" } else { "run" }, "--error-format=json", "t.pa"]).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let is_right = if is_wrong {
            !out.status.success() && want.split(" & ").all(|part| stdout.contains(part) || stderr.contains(part))
        } else {
            out.status.success() && (want == "passes" || stdout.lines().collect::<Vec<_>>().join(",") == want)
        };
        if !is_right {
            bad += &format!("`{name}` wants {want}:\n{stdout}{stderr}\n");
        }
    }
    assert!(bad.is_empty(), "{bad}");
}

/// A part of a value may be gone behind a `for` or `while`. Each one is dropped once, or not at all if it moved.
#[test]
fn a_field_moved_before_a_break() {
    check_cases(
        r##"extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for b in s.as_bytes() { unsafe { let _ = putchar(b.to_i32()) } } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(f"-{self.n} ".to_string().as_str()) } }
type P { a: D, b: D, c: (D, D) }
fn p(n: i64) -> P { P(a: D(n: n), b: D(n: n + 1), c: (D(n: n + 2), D(n: n + 3))) }
fn eat(move d: D) { show(f"e{d.n} ".to_string().as_str()) }
"##,
        r##"
=== right | e11 -11 -10 -12 -13 ,e23 -23 r20 -20 -21 -22 ,e30 -30 e32 -32 -31 -33 ,e3 -3 -1 -2 -4 ,e40 -40 n49 -49 -41 -42 -43 ,e50 -50 -51 -52 -53 n60 -60 -61 -62 -63 ,e70 -70 -71 -72 -73 e74 -74 -75 -76 -77 ,e80 -80 -81 -82 -83 ,e90 -90 -91 -92 -93 ,e11 -11 -10 -12 -13 ,e23 -23 r20 -20 -21 -22 ,e30 -30 e32 -32 -31 -33 ,e3 -3 -1 -2 -4 ,e40 -40 n49 -49 -41 -42 -43 ,e50 -50 -51 -52 -53 n60 -60 -61 -62 -63 ,e70 -70 -71 -72 -73 -74 -75 -76 -77 ,e80 -80 -81 -82 -83 ,e90 -90 -91 -92 -93 ,-10 -11 -12 -13 ,r20 -20 -21 -22 -23 ,-30 -31 -32 -33 ,-1 -2 -3 -4 ,-40 n49 -49 -41 -42 -43 ,-50 -51 -52 -53 n60 -60 -61 -62 -63 ,-70 -71 -72 -73 -74 -75 -76 -77 ,-80 -81 -82 -83 ,-90 -91 -92 -93 ,e90 -90 -91 -92 -93 ,e81 -81 -80 -82 -83 
fn in_for(k: i64) { let x = p(10)
 for i in 0..3 { if i == k { eat(move x.b)
 break } } }
fn in_while(k: i64) { let x = p(20)
 var i = 0
 while i < 3 { if i == k { eat(move x.c.1)
 break }
 i += 1 }
 show(f"r{x.a.n} ".to_string().as_str()) }
fn in_iter(k: i64) { let x = p(30)
 for i in [0, 1, 2][..].iter() { if i == k { eat(move x.a)
 eat(move x.c.0)
 break } } }
fn param(k: i64, move x: P) { for i in 0..3 { if i == k { eat(move x.c.0)
 break } } }
fn given_back(k: i64) { var x = p(40)
 for i in 0..3 { if i == k { eat(move x.a)
 break } }
 x.a = D(n: 49)
 show(f"n{x.a.n} ".to_string().as_str()) }
fn whole_again(k: i64) { var x = p(50)
 for i in 0..3 { if i == k { eat(move x.a)
 break } }
 x = p(60)
 show(f"n{x.a.n} ".to_string().as_str()) }
fn nested(k: i64) { for j in 0..2 { let x = p(70 + 4 * j)
 for i in 0..3 { if i == k + j { eat(move x.a)
 break } } } }
fn other_ways(k: i64) { let x = p(80)
 for i in 0..5 { if i == k { eat(move x.a)
 break }
 if i == k + 1 { eat(move x.b)
 break }
 if i > 2 { break } } }
fn leaves(k: i64) -> Option[i64] { let x = p(90)
 for i in 0..3 { if i == k { eat(move x.a)
 break } }
 if k == 1 { return Some(x.b.n) }
 let y = if k == 2 { Option[i64].None } else { Some(4) }
 let z = y?
 Some(z + 1) }
fn main() {
 for k in [0, 2, 9][..] {
 in_for(k)
 show("\n")
 in_while(k)
 show("\n")
 in_iter(k)
 show("\n")
 param(k, p(1))
 show("\n")
 given_back(k)
 show("\n")
 whole_again(k)
 show("\n")
 nested(k)
 show("\n")
 other_ways(k)
 show("\n")
 let _ = leaves(k)
 show("\n") }
 let _ = leaves(1)
 show("\n")
 other_ways(-1)
 show("\n")
}
=== used_behind | E0011 & x.a
fn f(k: i64) { let x = p(1)
 for i in 0..3 { if i == k { eat(move x.a)
 break } }
 let n = x.a.n }
=== moved_behind | E0011
fn f(k: i64) { let x = p(1)
 var i = 0
 while i < 3 { if i == k { eat(move x.a)
 break }
 i += 1 }
 eat(move x.a) }
=== whole_behind | E0011
fn whole(move x: P) {}
fn f(k: i64) { let x = p(1)
 for i in [1, 2][..].iter() { if i == k { eat(move x.a)
 break } }
 whole(move x) }
=== goes_on | E0011 & only one branch
fn f(k: i64) { let x = p(1)
 for i in 0..3 { if i == k { eat(move x.a)
 if k > 1 { break } } } }
=== continues | E0011 & inside a loop
fn f(k: i64) { let x = p(1)
 for i in 0..3 { if i == k { eat(move x.a)
 continue }
 if i > k { break } } }
=== round_again | E0011
fn f(k: i64) { let x = p(1)
 for j in 0..2 { for i in 0..3 { if i == k { eat(move x.a)
 break } } } }
=== in_a_loop | E0011 & leave the loop
fn f(k: i64) { let x = p(1)
 var i = 0
 loop { i += 1
 if i == k { eat(move x.a)
 break }
 if i > 5 { break } } }
=== if_behind | E0011 & only one branch
fn f(k: i64) { let x = p(1)
 for i in 0..3 { if i == k { eat(move x.a)
 break } }
 if k > 1 { eat(move x.b) } }
=== needed_by_defer | E0011 & defer
fn f(k: i64) { let x = p(1)
 defer { show(f"{x.a.n}".to_string().as_str()) }
 for i in 0..3 { if i == k { eat(move x.a)
 break } } }
=== own_drop | E0011 & implements `Drop`
type O { a: D }
impl Drop for O { fn drop(inout self) {} }
fn f(k: i64) { let x = O(a: D(n: 1))
 for i in 0..3 { if i == k { eat(move x.a)
 break } } }
=== viewed | E0041
type S { a: String, b: String }
fn take(move s: String) {}
fn f(k: i64) -> usize { let x = S(a: "a".to_string(), b: "b".to_string())
 let v = x.a.as_str()
 for i in 0..3 { if i == k { take(move x.a)
 break } }
 v.byte_len() }
"##,
    );
}

/// `break` and `continue` of a loop that is in the block of the `defer` itself.
#[test]
fn a_loop_in_a_defer() {
    check_cases(
        r##""##,
        r##"
=== right | 00 d02 dn11 0,00 d02 dn11 10 d12 dn11 -1,x1 
fn f(io: BlockingIo, k: i64) -> i64 {
 for i in 0..3 {
 defer {
 for j in 0..5 { if j == 1 { continue }
 if j == 3 { break }
 defer { io.print("d") }
 io.print(f"{i}{j} ") }
 var n = 0
 loop { n += 1
 while n < 10 { n += 3
 if n > 5 { break } }
 if n > 7 { break } }
 io.print(f"n{n} ") }
 if i == k { return i }
 if i == 1 { break } }
 -1 }
fn g(io: BlockingIo, k: i64) -> Result[i64, i64] { errdefer { for x in [1, 2, 3][..] { if x == 2 { break }
 io.print(f"x{x} ") } }
 if k > 0 { Err(k) } else { Ok(k) } }
fn main() { let io = BlockingIo.new()
 io.println(f"{f(io, 0)}")
 io.println(f"{f(io, 9)}")
 let _ = g(io, 0)
 let _ = g(io, 1)
 io.println("") }
=== breaks | E0023 & `break`
fn main() { for i in 0..3 { defer { break } } }
=== breaks_behind_a_loop | E0023 & `break`
fn main() { for i in 0..3 { defer { for j in 0..2 { break }
 if i == 1 { break } } } }
=== continues | E0023 & `continue`
fn main() { for i in 0..3 { defer { while i > 5 { continue }
 continue } } }
=== defer_in_a_loop_in_a_defer | E0023 & `break`
fn main() { defer { for j in 0..2 { defer { break } } } }
=== behind_an_inner_defer | E0023 & `break`
fn main() { for i in 0..2 { defer { for j in 0..2 { defer { let _ = j } }
 break } } }
=== returns | E0023 & `return`
fn main() { defer { for j in 0..2 { return } } }
=== tries | E0019
fn f(x: Option[i64]) -> Option[i64] { defer { for j in 0..2 { let y = x? } }
 x }
fn main() { let _ = f(None) }
=== no_loop | E0023
fn main() { defer { break } }
=== in_a_closure | E0062
fn main() { defer { for j in 0..2 { let f = fn() { break }
 f() } } }
"##,
    );
}

/// `x.go()` for a `T: SimdElem + Q` is that of `Q`, and only for a value that is a `T`.
#[test]
fn a_method_of_a_bound_next_to_simd_elem() {
    check_cases(
        r##"trait Q { fn go(self) -> i64 }
trait R { fn go(self) -> i64 }
impl Q for f32 { fn go(self) -> i64 { 1 } }
impl R for f32 { fn go(self) -> i64 { 2 } }
impl Q for i32 { fn go(self) -> i64 { 3 } }
impl R for i32 { fn go(self) -> i64 { 4 } }
trait Q1 { fn no(self) -> i64 }
trait R1 { fn no(self) -> i64 }
impl Q1 for f64 { fn no(self) -> i64 { 5 } }
impl R1 for f64 { fn no(self) -> i64 { 6 } }
"##,
        r##"
=== right | 1111 3333 2 4 5 1 3
fn f[T: SimdElem + Q](xs: Slice[T], y: T) -> i64 { var s = y.go()
 for x in xs { s += 10 * x.go() }
 if xs.len() > 0 { s += 100 * xs[0].go() }
 let z = xs[checked 0] + y
 s + 1000 * z.go() }
fn g[T: SimdElem + R](x: T) -> i64 { x.go() }
fn one[T: SimdElem + Q1](x: T) -> i64 { x.no() }
type W[T: SimdElem + Q] { x: T }
impl[T: SimdElem + Q] W[T] { fn on(self) -> i64 { self.x.go() } }
fn main() { let io = BlockingIo.new()
 io.println(f"{f([1.0f32][..], 2.0f32)} {f([1i32][..], 2i32)} {g(1.0f32)} {g(1i32)} {one(1.0f64)} {W(x: 1.0f32).on()} {W(x: 1i32).on()}") }
=== let_and_two | 3 1 4 3 4
fn a_let[T: SimdElem + Q](x: T) -> i64 { let y = x
 y.go() }
fn two[T: SimdElem + Q, U: SimdElem + R](x: T, y: U) -> i64 { let (a, b) = (x, y)
 a.go() * 10 + b.go() }
fn main() { let io = BlockingIo.new()
 io.println(f"{a_let(1i32)} {a_let(1.0f32)} {two(1i32, 1i32) % 10} {two(1i32, 1.0f32) / 10} {two(1.0f32, 1i32) % 10}") }
=== another_value | E0006 & ambiguous
fn f[T: SimdElem + Q](x: T, y: f32) -> i64 { x.go() + y.go() }
fn main() { let _ = f(1.0f32, 1.0f32) }
=== a_number | E0006 & ambiguous
fn f[T: SimdElem + Q](x: T) -> i64 { let y = 1i32
 x.go() + y.go() }
fn main() { let _ = f(1i32) }
=== only_one_type | E0006 & ambiguous
fn f[T: SimdElem + Q1](x: T, y: f64) -> i64 { x.no() + y.no() }
fn main() { let _ = f(1.0, 1.0) }
=== hidden_parameter | E0006 & ambiguous
fn f[T: SimdElem + Q1](x: T) -> i64 { let x = 1.0
 x.no() }
fn main() { let _ = f(1.0) }
=== hidden_by_a_let | E0006 & ambiguous
fn f[T: SimdElem + Q1](x: T) -> i64 { let y = 1.0
 x.no() + y.no() }
fn main() { let _ = f(1.0) }
=== one_type_has_it | 5 560 560 5
fn a_let[T: SimdElem + Q1](x: T) -> i64 { let y = x
 y.no() }
fn elem[T: SimdElem + Q1](xs: Slice[T]) -> i64 { var s = 0
 for x in xs { s += x.no() }
 if xs.len() > 0 { s += 10 * xs[0].no() }
 let z = xs[checked 0] + xs[checked 0]
 s + 100 * z.no() }
fn helped[T: SimdElem + Q1](xs: Slice[T]) -> i64 { elem(xs) + xs[checked 0].no() }
type W[T: SimdElem + Q1] { x: T }
impl[T: SimdElem + Q1] W[T] { fn on(self) -> i64 { let y = self.x
 y.no() } }
fn main() { BlockingIo.new().println(f"{a_let(1.0)} {elem([1.0, 2.0][..])} {helped([1.0][..])} {W(x: 1.0).on()}") }
=== another_type_without_it | E0015 & f32
fn g[T: SimdElem + Q1](x: T) -> i64 { let y = x
 y.no() + h(1.0f32) }
fn h[T: SimdElem + Q1](x: T) -> i64 { x.no() }
fn main() { let _ = g(1.0) }
=== both_bounds | E0006 & ambiguous
fn f[T: SimdElem + Q + R](x: T) -> i64 { x.go() }
fn main() { let _ = f(1.0f32) }
=== other_parameter | 1
fn f[T: SimdElem + Q, U: SimdElem + R](x: T, y: U) -> i64 { x.go() }
fn main() { BlockingIo.new().println(f"{f(1.0f32, 1.0f32)}") }
=== bound_without_it | E0006 & ambiguous
trait Z { fn z(self) -> i64 }
impl Z for f32 { fn z(self) -> i64 { 1 } }
impl Z for i32 { fn z(self) -> i64 { 1 } }
fn f[T: SimdElem + Z](x: T) -> i64 { x.go() }
fn main() { let _ = f(1.0f32) }
=== no_parameter | E0006 & ambiguous
fn main() { let _ = 1.0f32.go() }
"##,
    );
}

/// What the prover knows of a `String` after `push`, `push_str`, `truncate` and `clone`.
#[test]
fn the_length_of_a_string() {
    check_cases(
        r##""##,
        r##"
=== right | 99 122 108 7 3 3 4 98 120
fn pushes(move s: String, c: char) -> u8 requires s.byte_len() >= 2 { s.push(c)
 let b = s.as_bytes()
 b[2] }
fn texts(t: Str) -> u8 requires t.byte_len() >= 1 { var s = String.new()
 s.push_str("ab")
 s.push_str(t)
 s.as_bytes()[2] }
fn cut(move s: String) -> u8 requires s.byte_len() >= 5 { s.truncate(3)
 s.as_bytes()[2] }
fn most(move s: String, a: Array[i64, 8]) -> i64 { s.truncate(7)
 a[s.byte_len()] }
fn upper(c: char, a: Array[i64, 8]) -> i64 { var s = String.new()
 s.push(c)
 s.push('a')
 if s.byte_len() < 8 { a[s.byte_len()] } else { 0 } }
fn at_most(a: Array[i64, 5], c: char) -> i64 { var s = String.new()
 s.push(c)
 a[s.byte_len()] }
fn copy(s: String, i: usize) -> u8 requires i < s.byte_len() { let t = s.clone()
 t.as_bytes()[i] }
fn rounds(t: Str) -> u8 { var s = "x".to_string()
 for i in 0..3 { s.push('é')
 s.push_str(t) }
 s.as_bytes()[0] }
fn main() { let io = BlockingIo.new()
 let a = [0, 1, 2, 3, 4, 5, 6, 7]
 let (one, two, three) = (pushes("ab".to_string(), 'c'), texts("z"), cut("hello".to_string()))
 let (four, five) = (most("0123456789".to_string(), a), most("012".to_string(), a))
 let (six, seven, eight, nine) = (upper('é', a), at_most([0, 1, 2, 3, 4], '😀'), copy("abc".to_string(), 1), rounds("q"))
 io.println(f"{one} {two} {three} {four} {five} {six} {seven} {eight} {nine}") }
=== one_character_is_not_two_bytes | E0046
fn f(move s: String, c: char) -> u8 requires s.byte_len() >= 2 { s.push(c)
 s.as_bytes()[3] }
=== four_bytes | E0046
fn f(a: Array[i64, 4], c: char) -> i64 { var s = String.new()
 s.push(c)
 a[s.byte_len()] }
=== maybe_nothing | E0046
fn f(t: Str) -> u8 { var s = String.new()
 s.push_str(t)
 s.as_bytes()[0] }
=== other_text | E0046
fn f(t: Str, u: Str, i: usize) -> u8 requires i < t.byte_len() { var s = String.new()
 s.push_str(u)
 s.as_bytes()[i] }
=== no_most | E0046
fn f(t: Str, a: Array[i64, 4]) -> i64 { var s = String.new()
 s.push_str(t)
 a[s.byte_len()] }
=== shorter_before | E0046
fn f(move s: String) -> u8 { s.truncate(3)
 s.as_bytes()[2] }
=== cut_off | E0046
fn f(move s: String, i: usize) -> u8 requires i < s.byte_len() { s.truncate(3)
 s.as_bytes()[i] }
=== cut_somewhere | E0046
fn f(move s: String, n: usize) -> u8 requires s.byte_len() >= 5 { s.truncate(n)
 s.as_bytes()[0] }
=== as_long_as_that | E0046
fn f(move s: String, a: Array[i64, 7]) -> i64 { s.truncate(7)
 a[s.byte_len()] }
=== cut_in_a_loop | E0046
fn f(move s: String) -> u8 requires s.byte_len() >= 5 { for i in 0usize..3 { s.truncate(2 - i) }
 s.as_bytes()[1] }
=== copy_changes | E0046
fn f(s: String, i: usize) -> u8 requires i < s.byte_len() { var t = s.clone()
 t.clear()
 t.as_bytes()[i] }
=== first_one_grows | E0046
fn f(move s: String) -> u8 { let t = s.clone()
 s.push('a')
 t.as_bytes()[s.byte_len() - 1] }
=== clone_of_the_program | E0046
type W { s: String }
impl Clone for W { fn clone(self) -> W { W(s: String.new()) } }
fn f(w: W) -> u8 requires w.s.byte_len() >= 1 { let v = w.clone()
 v.s.as_bytes()[0] }
"##,
    );
}

/// What `compiler/reshape.pa` found: another shape of a right program is right too.
#[test]
fn other_shapes() {
    check_cases(
        r##""##,
        r##"
=== right | right
type P { x: i64 }
type S { xs: List[String], n: i64 }

fn read_x(p: *P) -> i64 { unsafe { p.read() }.x }

fn first(c: bool, n: usize) -> usize {
    let a = if c { 5 } else { n }
    let b = match n { 1 => 7, 2 => return 9, _ => n }
    let d = match c { true => 1, false => { let k = n
        k + 1 } }
    let e = if n == 3 { return 4 } else if c { 2 } else { n }
    a + b + d + e
}

fn maybe(c: bool, n: usize) -> Option[usize] {
    let a = if c { None } else { Some(n) }
    let b = match n { 1 => None, _ => Some(n + 1) }
    let d = match a { None => 0, Some(x) => x }
    if d == 100 { a } else { b }
}

fn lengths(made: List[(usize, List[String])]) -> usize {
    var sum = 0usize
    for (k, xs) in made {
        for x in xs { sum += x.byte_len() * k }
        for i in 0..xs.len() { sum += xs[i].byte_len() }
    }
    sum
}

fn parts(made: List[(usize, S)], inout seen: List[String]) {
    for (_, s) in made { for x in s.xs { seen.push(x.clone()) } }
}

fn twice(x: i64) -> i64 { x * 2 }
fn table(i: usize) -> i64 {
    let all = [twice, twice]
    all[checked (i + 0)](4)
}

fn list(xs: Slice[Str]) -> List[String] {
    var made = List[String].new()
    for x in xs { made.push(x.to_string()) }
    made
}

fn plain(xs: Slice[f64], idx: Slice[usize], inout out: List[f64], base: usize, n: usize) {
    let top = xs.len()
    assert(top >= 8 && n <= top - 8 && base < top && n <= top - base && n <= out.len() && idx.len() >= 2)
    let two = idx.len().min(2)
    vector for i in 0..n {
        var s = 0.0
        for j in 0..two { s += xs[i + j] }
        out[i] = s + xs[base + i] + xs[i + base] + xs[base]
    }
}

fn named(xs: Slice[f64], idx: Slice[usize], inout out: List[f64], base: usize, n: usize) {
    let top = xs.len()
    assert(top >= 8 && n <= top - 8 && base < top && n <= top - base && n <= out.len() && idx.len() >= 2)
    let two = idx.len().min(2)
    vector for i in 0..n {
        var s = 0.0
        let from = base
        let to = two
        let at = from + i
        for j in 0..to {
            let p = i + j
            s += xs[p]
        }
        let zero = 0usize
        out[i + zero] = s + xs[at] + xs[i + from] + xs[from]
    }
}

fn picks(xs: Slice[i64], inout out: List[i64]) {
    let n = xs.len()
    assert(out.len() == n)
    vector for i in 0..n {
        let k = i.wrapping_to_i64() * 3
        let q = i + 0
        let v = match xs[q] > 2 { true => k, false => 0 - k }
        var w = 1
        match v < 0 { false => { w = 2 }, _ => { w = v } }
        out[i] = w + k
    }
}

fn main() {
    let p = P(x: 11)
    assert(read_x(ptr_of(&p)) == 11)
    assert(first(true, 8) == 5 + 8 + 1 + 2 && first(false, 8) == 8 + 8 + 9 + 8 && first(true, 1) == 5 + 7 + 1 + 2)
    assert(first(false, 2) == 9 && first(false, 3) == 4)
    assert(maybe(true, 1).is_none() && maybe(false, 100).unwrap() == 100 && maybe(false, 3).unwrap() == 4)
    var made = List[(usize, List[String])].new()
    made.push((2, list(["ab", "c"][..])))
    made.push((1, list(["xyz"][..])))
    assert(lengths(made) == 6 + 3 + 3 + 3)
    var some = List[(usize, S)].new()
    some.push((1, S(xs: list(["q"][..]), n: 1)))
    var seen = List[String].new()
    parts(some, &seen)
    assert(seen.len() == 1)
    assert(table(0) == 8 && table(1) == 8)
    assert(4611686018427387904 == 2.pow(62) && 1i32 == 1)
    var xs = List[f64].new()
    for i in 0..40 { xs.push(i.to_f64() * 1.5) }
    for n in 0usize..24 {
        var a = List[f64].filled(24, 0.0)
        var b = List[f64].filled(24, 0.0)
        plain(xs[..], [1usize, 2][..], &a, 5, n)
        named(xs[..], [1usize, 2][..], &b, 5, n)
        for i in 0..24 { assert(a[i] == b[i]) }
    }
    let ys: Array[i64, 11] = [1, 2, 3, 4, 5, 0, 7, 8, 1, 9, 2]
    var out = List[i64].filled(11, 0)
    picks(ys[..], &out)
    for i in 0..11 {
        let k = i.wrapping_to_i64() * 3
        let v = if ys[i] > 2 { k } else { 0 - k }
        assert(out[i] == (if v < 0 { v } else { 2 }) + k)
    }
    BlockingIo.new().println("right")
}
=== names_for_offsets | passes
fn plain(xs: Slice[i64], inout out: List[i64]) {
    let n = xs.len()
    assert(out.len() == n)
    vector for i in 0..n {
        var r = xs[i]
        if i > 0 { r += xs[checked i - 1] }
        if i + 1 < n { r += 100 * xs[checked i + 1] }
        if xs[i] > 2 { r += 10000 * xs[checked 0] }
        if i > 2 { r = r * 3 + xs[checked i - 3] }
        out[i] = r
    }
    vector for i in 1..n { out[i] = out[i] + xs[i - 1] }
}

fn named(xs: Slice[i64], inout out: List[i64]) {
    let n = xs.len()
    assert(out.len() == n)
    vector for i in 0..n {
        var r = xs[i]
        if i > 0 {
            let before = i - 1
            r += xs[checked before]
        }
        if i + 1 < n {
            let next = i + 1
            r += 100 * xs[checked next]
        }
        if xs[i] > 2 {
            let zero = 0usize
            r += 10000 * xs[checked zero]
        }
        if i > 2 {
            let three = 3usize
            let p = i - three
            let q = p
            r = r * 3 + xs[checked q]
        }
        out[i] = r
    }
    vector for i in 1..n { let p = i - 1
        out[i] = out[i] + xs[p] }
}

@test
fn test_all() {
    for n in 0usize..30 {
        var xs = List[i64].new()
        for i in 0..n { xs.push((i.wrapping_to_i64() * 7) % 5) }
        var (a, b) = (List[i64].filled(n, 0), List[i64].filled(n, 0))
        plain(xs[..], &a)
        named(xs[..], &b)
        for i in 0..n { assert(a[checked i] == b[checked i]) }
    }
}
=== no_lane_is_in | passes
fn go(xs: List[usize], inout out: List[usize], b: usize) {
    vector for i in 0..xs.len() {
        var r = xs[i]
        if b > 0 { r = r + (b - 1) }
        if b > 0 {
            let k = b - 1
            r = r + xs[checked k]
        }
        out[checked i] = r
    }
}
@test
fn t() { var o = List[usize].filled(9, 0)
    go(List[usize].filled(9, 1), &o, 0)
    assert(o[checked 3] == 1) }
=== index_twice | E0036 & unit-stride or uniform
fn f(xs: List[f64], inout out: List[f64], n: usize) { vector for i in 0..n { let k = i * 2
 out[checked i] = xs[checked k] } }
=== other_offset | E0036 & different unit-stride
fn f(inout out: List[f64], n: usize) { vector for i in 0..n { let p = i + 1
 out[checked p] = out[checked i] } }
=== one_element | E0036 & read at uniform index
fn f(inout out: List[f64], n: usize, b: usize) { vector for i in 0..n { let q = b
 out[checked i] = out[checked q] } }
=== inner_index | E0036 & inner loop variable
fn f(inout out: List[f64], n: usize) { vector for i in 0..n { for j in 0usize..2 { let p = i + j
 out[checked p] = 1.0 } } }
=== inner_bounds | E0036 & must be uniform
fn f(inout out: List[f64], n: usize) { vector for i in 0..n { let k = i
 for j in 0..k { }
 out[checked i] = 1.0 } }
=== it_changes | E0036 & unit-stride or uniform
fn f(xs: List[f64], inout out: List[f64], n: usize) { vector for i in 0..n { var k = 1usize
 k += 1
 out[checked i] = xs[checked k] } }
=== only_nothing | E0014
fn f(c: bool) { let _ = if c { None } else { None } }
=== text_or_number | E0006 & branch mismatch
fn f(c: bool) { let _ = if c { 5 } else { "x" } }
=== too_large | E0053
fn f(c: bool, n: u8) -> u8 { let a = if c { 300 } else { n }
 a }
=== part_is_empty | E0046
fn f(made: List[(usize, List[i64])]) { for (k, xs) in made { let _ = xs[k] } }
=== part_changes | E0008
fn f(made: List[(usize, List[i64])]) { for (k, xs) in made { xs.clear() } }
"##,
    );
}

/// A newline counts in a block, however many `( )` and `[ ]` are around it, and not behind its `}`.
#[test]
fn newlines_in_a_block_in_brackets() {
    check_cases(
        r##"fn apply(f: fn(i64) -> i64, n: i64) -> i64 { f(n) }
fn two(n: i64, f: fn(i64) -> i64, g: fn(i64) -> i64) -> i64 { g(f(n)) }
"##,
        r##"
=== right | -7 7 16 -7 -7 4 -9 -2 -5 4 4
fn main() {
    let io = BlockingIo.new()
    var last = 0
    let a = apply(fn[&last](x) {
        last = x
        -x
    }, 7)
    let b = apply(fn(x) {
        let y = x
        (y + 1) * 2
    }, 7)
    let c = apply(fn(x) {
        match (x, x > 3) {
            (7, true) => {
                let y = x
                -y
            }
            (_, _) => 1,
        }
    }, 7)
    let d = apply(fn(x) {
        let y = if x > 3 {
            let z = x
            -z
        } else {
            1
        }
        if y > 0 {
            return 1
        }
        y
    }, 7)
    let e = apply(fn(x) {
        let y = [x, 4]
        [y[1], x][0]
    }, 7)
    let f = apply(fn(x) {
        let v = List[i64].filled(1, x)
        unsafe {
            let p = v.as_ptr()
            p.write(9)
            -p.read()
        }
    }, 7)
    let g = two(
        3,
        fn(x) {
            let y = x
            -y
        },
        fn(x) => x
            + 1,
    )
    let h = [1, apply(fn(x) {
        let z = x
        -z
    }, 5), 3
    ]
    let i = (apply(fn(x) {
        x
    }, 4)
        - apply(fn(x) => x, 1)
        + 1)
    let j = (if last > 7 { 3 }
        else { 4 })
    io.println(f"{a} {last} {b} {c} {d} {e} {f} {g} {h[1]} {i} {j}")
}
=== else_on_its_own_line | E0002 & without an `if` before it
fn f() -> i64 { apply(fn(x) {
    if x > 1 { 1 }
    else { 2 }
}, 7) }
=== operator_in_front | E0002 & found `Plus`
fn f() -> i64 { apply(fn(x) {
    let y = x
        + 1
    y
}, 7) }
=== a_missing_bracket | E0002 & expected `)`
fn f() -> i64 { apply(fn(x) {
    let y = (x + 1
    y
}, 7) }
"##,
    );
}

/// The new value is dropped once, at the end of the statement, as for a method.
#[test]
fn a_function_in_a_field_of_a_new_value() {
    check_cases(
        r##"extern "C" fn putchar(c: i32) -> i32
type N { c: i32 }
impl Drop for N { fn drop(inout self) { let _ = unsafe { putchar(self.c) } } }
type W { own: N, cb: Box[fn(i64) -> i64] }
fn boxed(c: i32) -> Box[fn(i64) -> i64] { let k = N(c: c)
 Box.new(fn[move k](x: i64) -> i64 { k.c.to_i64() + x }) }
fn make(c: i32) -> W { W(own: N(c: c), cb: boxed(c + 32)) }
fn show(a: i64) -> i64 { let _ = unsafe { putchar(46) }
 a }
"##,
        r##"
=== right | .Aa!DdCcBb!.Dd!DdDd!EeDd!Dd!Dd!Dd!
fn end() { let _ = unsafe { putchar(33) } }
fn leaves() -> i64 { if make(68).cb(1) > 0 { return make(69).cb(2) }
 0 }
fn main() {
 let a = make(65).cb(4) + show(5)
 assert(a == 106)
 end()
 let b = make(66).cb(make(67).cb(make(68).cb(0)))
 assert(b == 98 + 99 + 100)
 end()
 if make(68).cb(4) > 3 { let _ = show(1) }
 end()
 for i in 0..2 { let _ = make(68).cb(i) }
 end()
 let _ = leaves()
 end()
 let c = (if a > 0 { make(68) } else { make(69) }).cb(4)
 end()
 let d = W(own: N(c: 68), cb: boxed(100)).cb(1) + Some(1).unwrap()
 end()
 let e = (make(68), 1).0.cb(4)
 end()
 assert(c + d + e == 104 + 102 + 104) }
=== a_method_of_that_name | E0007 & the function in the field `cb`
impl W { fn cb(self, x: i64) -> i64 { x } }
=== not_a_function | E0004
fn f() -> i64 { make(1).own(3) }
=== wrong_type | E0006 & expected `i64`
fn f() -> i64 { make(1).cb(true) }
"##,
    );
}

/// Std passes the function on to others, which a closure that owns something could not do.
#[test]
fn std_gets_a_closure_that_owns_something() {
    check_cases(
        "",
        r##"
=== sorts | 1 3,3 1
fn main() {
    let io = BlockingIo.new()
    let mark = "abc".to_string()
    var xs = List[i64].new()
    xs.push(3)
    xs.push(1)
    xs.sort_by(fn[move mark](a, b) => a < b && mark.byte_len() > 0)
    io.println(f"{xs[checked 0]} {xs[checked 1]}")
    let sign = -1
    let key: Box[fn(i64) -> i64] = Box.new(fn[move sign](a: i64) -> i64 => a * sign)
    xs.sort_by_key(key)
    io.println(f"{xs[checked 0]} {xs[checked 1]}")
}
"##,
    );
}

/// The types of the fields of a type with its own `Drop` came too late for a table, which stopped the compiler instead of these errors.
#[test]
fn errors_next_to_a_channel_that_nobody_made() {
    check_cases(
        "",
        r##"
=== wrong | E0006 & at least one arm & E0003
use std.sync.channel
fn naps(io: Io) -> bool {
    match io.sleep(Duration.from_secs(1000u64)) {
    }
    task_group g {
        for i in 0..3 {
            g.start(fn() {
            })
            g.start(fn() {
                match rx0.recv_on(io) {
                }
            })
            g.start(fn() {
                loop {
match full.send_on(io, named_1) {
                        Err(SendError.Canceled) => {
                        }
                    }
                }
            })
            g.start(fn() {
            })
            g.start(fn() {
                while io.check_canceled().is_ok() {
                }
            })
            g.start(fn() {
                task_group inner {
                    for k in 0..3 {
                        inner.start(fn() {
                        })
                    }
                }
            })
        }
    }
}
fn keeps[I: Io + Sync](io: I) -> i64 {
    let (tx, rx) = channel[i64](8)
    task_group g {
        let t = g.start(fn() -> i64 {
            match rx.recv_on(io) {
            }
        })
    }
}
"##,
    );
}
