//! Right programs that the compiler in Rust refuses, each with the nearest wrong ones. With that compiler these tests do nothing.

use std::process::Command;

/// `=== name | wanted`, then the program behind what all share. What is wanted is an error (`E0011 & part of the message`), or what the
/// program prints, with `,` between lines. A wrong program without a `main` gets an empty one.
fn check_cases(shared: &str, cases: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    if !String::from_utf8_lossy(&Command::new(ksc).arg("help").output().unwrap().stdout).contains("ksc new") {
        eprintln!("skipped: this is the compiler in Rust");
        return;
    }
    let mut bad = String::new();
    for case in cases.split("=== ").skip(1) {
        let (head, text) = case.split_once('\n').unwrap();
        let (name, want) = head.split_once(" | ").unwrap();
        let dir = std::env::temp_dir().join(format!("ks_right_{name}_{}_{:?}", std::process::id(), std::thread::current().id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let end = if text.contains("fn main()") { "" } else { "fn main() {}\n" };
        std::fs::write(dir.join("t.ks"), format!("{shared}{text}{end}")).unwrap();
        let is_wrong = want.starts_with("E00");
        let out = Command::new(ksc).current_dir(&dir).args([if is_wrong { "check" } else { "run" }, "--error-format=json", "t.ks"]).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        let is_right = if is_wrong {
            !out.status.success() && want.split(" & ").all(|part| stdout.contains(part) || stderr.contains(part))
        } else {
            out.status.success() && stdout.lines().collect::<Vec<_>>().join(",") == want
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
