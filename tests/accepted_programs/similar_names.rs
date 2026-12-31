//! What the compiler says to common mistakes, and what `ksc fix` does with them.

use super::*;

/// The errors of `ksc check` as JSON, and `src` after `ksc fix`.
fn check_and_fix(name: &str, src: &str) -> (Vec<String>, String) {
    let dir = std::env::temp_dir().join(format!("ks_similar_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.ks"), src).unwrap();
    let ksc = |args: &[&str]| Command::new(env!("CARGO_BIN_EXE_ksc")).current_dir(&dir).args(args).output().unwrap();
    let errors = String::from_utf8_lossy(&ksc(&["check", "t.ks", "--error-format=json"]).stderr).lines().map(String::from).collect();
    ksc(&["fix", "t.ks"]);
    let fixed = std::fs::read_to_string(dir.join("t.ks")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    (errors, fixed)
}

/// Each error has the code and the hint, in this order, and no fix changes the program.
fn assert_hints(name: &str, src: &str, want: &[(&str, &str)]) {
    let (errors, fixed) = check_and_fix(name, src);
    assert_eq!(errors.len(), want.len(), "{errors:#?}");
    for (error, (code, hint)) in errors.iter().zip(want) {
        assert!(error.contains(&format!("\"code\":\"{code}\"")) && error.contains(hint), "want {code} `{hint}`:\n{error}");
    }
    assert_eq!(fixed, src);
}

/// There is one error, with `hint`, and `ksc fix` makes `right` of the program, which is right.
fn assert_fixed(name: &str, src: &str, hint: &str, right: &str) {
    let (errors, fixed) = check_and_fix(name, src);
    assert!(errors.len() == 1 && errors[0].contains(hint), "want `{hint}`: {errors:#?}");
    assert_eq!(fixed, right);
    assert_eq!(errors_of(name, &[("main.ks", right)]), [""; 0]);
}

#[test]
fn an_unknown_name_suggests_what_is_there() {
    let src = r#"enum Color { Red, Green }
type P { x: i64 }
impl P { fn make() -> P { P(x: 1) }
    fn norm(self) -> i64 { self.x } }
fn helper_sum(x: i64) -> i64 { x }
fn ask(io: Io) { let _ = io.read_to_end() }
fn main() {
    let io = BlockingIo.new()
    let t = io.foo()
    let u = io.read_stdin()
    var xs = List[i64].new()
    xs.append(3)
    xs.pushh(3)
    xs.fooo()
    xs.filled(1usize, 2)
    let a = "abc".length()
    var m = Map[i64, i64].new()
    m.has_key(1)
    helper_sun(1)
    let q = List[i64].filed(3, 1)
    let r = i64.foo("1")
    let c = Color.Blue(1)
    let p = P.mak()
    let n = P.norm()
    let e = [1, 2]
    let k = e.iter().count()
    let s = xs.iter().summ()
}
"#;
    let want = [
        ("E0004", "in KS-Lang this is `read_all_bytes`"),
        ("E0004", "has: `append_file`, `args`"),
        ("E0004", "in KS-Lang this is `read_all`"),
        ("E0004", "in KS-Lang this is `push`"),
        ("E0004", "did you mean `push`?"),
        ("E0004", "`List[i64]` has: "),
        ("E0004", "`List.filled(..)`"),
        ("E0004", "in KS-Lang this is `byte_len`"),
        ("E0004", "in KS-Lang this is `contains_key`"),
        ("E0004", "did you mean `helper_sum`?"),
        ("E0004", "did you mean `filled`?"),
        ("E0004", "`i64` has: `decode`, `try_next`, `try_parse`"),
        ("E0004", "`Color` has: `Green`, `Red`"),
        ("E0004", "did you mean `make`?"),
        ("E0004", "`x.norm(..)`"),
        ("E0004", "`xs[..].iter(..)`"),
        ("E0004", "did you mean `sum`?"),
    ];
    assert_hints("names", src, &want);
}

#[test]
fn the_content_of_a_box_is_its_value() {
    let want = [("E0004", "in KS-Lang this is `value`")];
    assert_hints("box_get", "fn main() {\n    let b = Box.new(1)\n    let x = b.get()\n}\n", &want);
    assert_hints("region_box_get", "fn main() {\n    region r {\n        let c = r.alloc(1)\n        let y = c.get()\n    }\n}\n", &want);
}

#[test]
fn a_class_of_characters_is_one_of_ascii() {
    let src = r#"fn f(b: u8, c: char) {
    let d = b.is_digit()
    let e = c.is_alphabetic()
    let f = c.is_alphanumeric()
    let g = c.is_uppercase()
    let h = b.is_lowercase()
    let i = c.is_hexdigit()
}
fn main() { }
"#;
    let names = ["digit", "alphabetic", "alphanumeric", "uppercase", "lowercase", "hexdigit"];
    let hints = names.map(|n| format!("in KS-Lang this is `is_ascii_{n}`, which is false for all that is not ASCII"));
    let want: Vec<(&str, &str)> = hints.iter().map(|h| ("E0004", h.as_str())).collect();
    assert_hints("ascii", src, &want);
}

#[test]
fn a_private_trait_of_std_is_not_suggested() {
    let src = "fn main() {\n    7.foo()\n    7u8.bit()\n}\n";
    let all = "`i64` has: `abs`, `debug`, `encode`, `hash`, `max`, `min`, `pow`, `show`, `try_add`, `try_mul`, `try_sub`, `wrapping_add`, `wrapping_mul`, `wrapping_neg`, `wrapping_sub`\"";
    assert_hints("private_trait", src, &[("E0004", all), ("E0004", "`u8` has: `bit_and`, `bit_or`, `debug`")]);
}

#[test]
fn no_conversion_makes_a_number_that_is_no_char() {
    let src = "fn main() {\n    let a = 55296.wrapping_to_char()\n    let b = 1.0e9.truncated_to_char()\n    let c = 65.0.to_char()\n    let d = 7u8.wrapping_to_char()\n    let e = 65u32.to_char()\n}\ncomptime { let f = 55296.wrapping_to_char() }\n";
    let want = ["E0022", "E0022", "E0006", "E0022", "E0006", "E0022"].map(|code| (code, "write `.try_to_char()`"));
    assert_hints("no_char", src, &want);
}

#[test]
fn an_unknown_simd_name_suggests_what_is_there() {
    let src = r#"fn main() {
    let v = Simd[f32, 8].splat(1.0f32)
    let a = v.reduce_sum()
    let b = v.hsum()
    let c = v.simd_le(v)
    let d = v.foo()
    let e = (v <= v).movemask()
    let f = (v <= v).foo()
    let g = Simd[f32, 8].zeros()
}
"#;
    let want = [
        ("E0006", "in KS-Lang this is `sum`"),
        ("E0006", "in KS-Lang this is `sum`"),
        ("E0006", "the operator `<=`"),
        ("E0006", "`Simd[f32, 8]` has: `abs`, "),
        ("E0006", "in KS-Lang this is `to_bitmask`"),
        ("E0006", "`Mask[f32, 8]` has: `all`, `any`, `select`, `to_bitmask`"),
        ("E0006", "`Simd[f32, 8]` has: `from`, `load`, `splat`"),
    ];
    assert_hints("simd_names", src, &want);
}

#[test]
fn a_loop_over_a_list_without_a_name_takes_its_elements() {
    let src = "fn f() -> List[i64] { List[i64].filled(3usize, 2) }\nfn main() {\n    var sum = 0\n    for x in f() { sum += x }\n    assert(sum == 6)\n}\n";
    assert_fixed("into_iter", src, "add `.into_iter()`", &src.replace("in f()", "in f().into_iter()"));
    let src = "type P { x: i64 }\nfn main() {\n    for x in [1, 2] { }\n    for x in \"ab\" { }\n    for x in P(x: 1) { }\n}\n";
    assert_hints("no_loop", src, &[("E0015", "`a[..]`"), ("E0015", "`.chars()`"), ("E0015", "add `impl Trait")]);
}

#[test]
fn a_range_to_write_in_is_of_a_mutable_view() {
    let src = "type G { xs: List[i64] }\nfn fill(xs: SliceMut[i64]) { }\nfn go(io: Io, inout g: G) { fill(g.xs[checked 1usize..3usize]) }\nfn main() { }\n";
    assert_fixed("range_mut", src, "xs.as_slice_mut()[a..b]", &src.replace("g.xs[", "g.xs.as_slice_mut()["));
    let src = "fn fill(xs: SliceMut[i64]) { }\nfn go(ys: List[i64], a: Slice[i64]) {\n    fill(ys[..])\n    fill(a[..])\n}\nfn main() { }\n";
    assert_hints("range_let", src, &[("E0006", "where the list is a `var` or an `inout` parameter"), ("E0006", "\"hint\":null")]);
}

#[test]
fn a_divisor_that_wraps_says_so() {
    let src = "fn f(s: usize, k: usize) -> usize {\n    let layers = k + 1usize\n    s / layers\n}\nfn g(s: i64, k: i64) -> i64 { s % (k + 2) }\nfn h(s: usize, k: usize) -> usize { s / k }\nfn main() { assert(f(1usize, 1usize) + h(1usize, 1usize) + g(1, 1).wrapping_to_usize() > 0usize) }\n";
    let want = [
        ("E0048", "`k + 1` can wrap around to 0"),
        ("E0048", "`k + 2` is 0 if `k` is -2"),
        ("E0048", "nothing is known here about these numbers. Make sure"),
    ];
    assert_hints("wraps", src, &want);
    // The advice works.
    let right = "fn f(s: usize, k: usize) -> usize {\n    assert(k < 1000usize)\n    let layers = k + 1usize\n    s / layers\n}\n\
        fn g(s: i64, k: i64) -> i64 {\n    assert(k >= 0 && k < 1000)\n    s % (k + 2)\n}\nfn main() { assert(f(1usize, 1usize) == 0usize && g(1, 1) == 1) }\n";
    assert_eq!(errors_of("wraps_right", &[("main.ks", right)]), [""; 0]);
}

#[test]
fn a_width_needs_its_name_and_else_its_brace() {
    let src = "fn main() {\n    vector for(8) i in 0usize..8usize { }\n}\n";
    assert_fixed("width", src, "`vector for(width: 8)`", &src.replace("(8)", "(width: 8)"));
    let src = "fn main() {\n    let x = 3\n    if x == 1 {\n        assert(false)\n    }\n    else {\n        assert(true)\n    }\n}\n";
    assert_fixed("else", src, "on the same line", &src.replace("}\n    else", "} else"));
    // A comment would be lost, or there is no `if`.
    let src = "fn main() {\n    let x = 3\n    if x == 1 {\n    }\n    // why\n    else { }\n}\n";
    assert_hints("else_comment", src, &[("E0002", "on the same line")]);
    let src = "fn main() {\n    let x = 3\n    while x == 1 {\n    }\n    else { }\n}\n";
    assert_hints("else_while", src, &[("E0002", "on the same line")]);
}
