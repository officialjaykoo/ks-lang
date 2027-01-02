use std::process::Command;

#[test]
fn pado_test_show_debug_and_fstrings() {
    let tmp = std::env::temp_dir().join("pado_stage2_fmt_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("fmt.pa");
    std::fs::write(
        &pado_file,
        r#"
@test
fn test_primitives_and_strings() {
    assert(f"{true} {false}".to_string().as_str() == "true false")
    assert(f"{'A'} {'A':?}".to_string().as_str() == "A 'A'")
    assert(f"{42} {-7} {0}".to_string().as_str() == "42 -7 0")
    let u: u8 = 255u8
    let big: i128 = -123456789012345678901234i128
    assert(f"{u} {big}".to_string().as_str() == "255 -123456789012345678901234")
    let s = String.from_str("hi\nthere")
    assert(f"{s}".to_string().as_str() == "hi\nthere")
    assert(f"{s:?}".to_string().as_str() == "\"hi\\nthere\"")
    let raw: Str = "a\"b"
    assert(f"{raw:?}".to_string().as_str() == "\"a\\\"b\"")
}

@test
fn test_format_specs() {
    assert(f"{255:x} {255:X} {10:b}".to_string().as_str() == "ff FF 1010")
    // Full-width 128-bit hex and binary formatting
    let big_u128: u128 = 340282366920938463463374607431768211455u128
    assert(f"{big_u128:x}".to_string().as_str() == "ffffffffffffffffffffffffffffffff")
    assert(f"{big_u128:X}".to_string().as_str() == "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF")
    let big_bit: u128 = 18446744073709551616u128
    assert(f"{big_bit:x}".to_string().as_str() == "10000000000000000")
    assert(f"{big_bit:b}".to_string().as_str() == "10000000000000000000000000000000000000000000000000000000000000000")
    let neg_i128: i128 = -1i128
    assert(f"{neg_i128:x}".to_string().as_str() == "ffffffffffffffffffffffffffffffff")
    assert(f"{42:06}".to_string().as_str() == "000042")
    assert(f"{255:04X}".to_string().as_str() == "00FF")
    assert(f"{3.14159:.2}".to_string().as_str() == "3.14")
    assert(f"{3.14159:8.2}".to_string().as_str() == "    3.14")
    let w: Str = "hi"
    assert(f"[{w:<5}] [{w:>5}] [{w:*^6}]".to_string().as_str() == "[hi   ] [   hi] [**hi**]")
    assert(f"{{escaped}} = {1 + 2}".to_string().as_str() == "{escaped} = 3")
}

@test
fn test_write_format_single_buffer() {
    var buf = String.with_capacity(64usize)
    buf.push_str("start:")
    buf.write_format(f" x={10}, hex={31:x}, pi={3.5:.1}")
    buf.write_format(f" [done]")
    assert(buf.as_str() == "start: x=10, hex=1f, pi=3.5 [done]")
}

@test
fn test_containers_and_tuples_show_debug() {
    let opt1: Option[i64] = Some(9)
    let opt2: Option[i64] = None
    assert(f"{opt1} {opt2}".to_string().as_str() == "Some(9) None")
    assert(f"{opt1:?} {opt2:?}".to_string().as_str() == "Some(9) None")

    let r1: Result[i64, Str] = Ok(5)
    let r2: Result[i64, Str] = Err("bad")
    assert(f"{r1} {r2}".to_string().as_str() == "Ok(5) Err(bad)")
    assert(f"{r2:?}".to_string().as_str() == "Err(\"bad\")")

    let b = Box.new(77)
    assert(f"{b} {b:?}".to_string().as_str() == "77 Box(77)")

    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    xs.push(3)
    assert(f"{xs}".to_string().as_str() == "[1, 2, 3]")
    assert(f"{xs:?}".to_string().as_str() == "[1, 2, 3]")

    var bs = Bytes.new()
    bs.push(10u8)
    bs.push(20u8)
    assert(f"{bs}".to_string().as_str() == "[10, 20]")
    assert(f"{bs:?}".to_string().as_str() == "Bytes([10, 20])")

    var m = Map[i64, Str].new()
    let _ = m.insert(1, "one")
    assert(f"{m}".to_string().as_str() == "{1: one}")
    assert(f"{m:?}".to_string().as_str() == "{1: \"one\"}")

    var st = Set[i64].new()
    let _ = st.insert(42)
    assert(f"{st}".to_string().as_str() == "{42}")
    assert(f"{st:?}".to_string().as_str() == "{42}")

    let tup = (1, "ok", true)
    assert(f"{tup}".to_string().as_str() == "(1, ok, true)")
    assert(f"{tup:?}".to_string().as_str() == "(1, \"ok\", true)")
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["test", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        out.status.success(),
        "pado test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

#[test]
fn pado_test_derive_structs_and_enums() {
    let tmp = std::env::temp_dir().join("pado_stage2_derive_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("derive.pa");
    std::fs::write(
        &pado_file,
        r#"
@derive(Eq, Ord, Hash, Show, Debug, Clone)
type User {
    id: i64,
    name: String,
}

@derive(Eq, Ord, Hash, Show, Debug, Clone)
type Pair[A, B] {
    first: A,
    second: B,
}

@derive(Eq, Ord, Hash, Show, Debug, Clone)
enum Event {
    Quit,
    Click(i64, i64),
    Message(String),
}

@derive(Eq, Show, Debug, Clone)
enum Maybe[T] {
    Empty,
    Full(T),
}

@test
fn test_derive_struct_with_heap_fields() {
    let u1 = User(id: 1, name: String.from_str("Alice"))
    let u2 = u1.clone()
    let u3 = User(id: 2, name: String.from_str("Bob"))

    assert(u1 == u2)
    assert(u1 != u3)
    assert(u1 < u3)
    assert(u1.hash() == u2.hash())
    assert(f"{u1}".to_string().as_str() == "User(id: 1, name: Alice)")
    assert(f"{u1:?}".to_string().as_str() == "User { id: 1, name: \"Alice\" }")

    // Derived Hash + Eq allows use as Map keys!
    var scores = Map[User, i64].new()
    let _ = scores.insert(u1.clone(), 100)
    let _ = scores.insert(u3.clone(), 200)
    assert(scores.get(u2).unwrap() == 100)

    // Derived Ord allows List.sort()!
    var users = List[User].new()
    users.push(u3.clone())
    users.push(u1.clone())
    users.sort()
    let first_u = users[0usize].clone()
    let second_u = users[1usize].clone()
    assert(first_u.id == 1)
    assert(second_u.id == 2)
}

@test
fn test_derive_generic_struct_and_enum() {
    let p1 = Pair(first: 1, second: String.from_str("a"))
    let p2 = p1.clone()
    assert(p1 == p2)
    assert(f"{p1}".to_string().as_str() == "Pair(first: 1, second: a)")
    assert(f"{p1:?}".to_string().as_str() == "Pair { first: 1, second: \"a\" }")

    let e1 = Event.Quit
    let e2 = Event.Click(10, 20)
    let e3 = Event.Message(String.from_str("hello"))
    let e3_copy = e3.clone()

    assert(e1 == Event.Quit)
    assert(e1 != e2)
    assert(e3 == e3_copy)
    assert(e3.hash() == e3_copy.hash())
    assert(e1 < e2)
    assert(e2 < e3)
    assert(Event.Click(10, 19) < e2)

    assert(f"{e1}".to_string().as_str() == "Quit")
    assert(f"{e1:?}".to_string().as_str() == "Event.Quit")
    assert(f"{e2}".to_string().as_str() == "Click(10, 20)")
    assert(f"{e2:?}".to_string().as_str() == "Event.Click(10, 20)")
    assert(f"{e3}".to_string().as_str() == "Message(hello)")
    assert(f"{e3:?}".to_string().as_str() == "Event.Message(\"hello\")")

    let m1: Maybe[String] = Maybe.Full(String.from_str("ok"))
    let m2 = m1.clone()
    assert(m1 == m2)
    assert(f"{m1:?}".to_string().as_str() == "Maybe.Full(\"ok\")")
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["test", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        out.status.success(),
        "pado test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

#[test]
fn pado_run_args() {
    let tmp = std::env::temp_dir().join("pado_stage2_args_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("args.pa");
    std::fs::write(
        &pado_file,
        r#"
fn main() {
    let io = BlockingIo.new()
    let a1 = io.args()
    assert(a1.len() == 4usize)
    assert(a1[1usize].as_str() == "hello")
    assert(a1[2usize].as_str() == "world")
    assert(a1[3usize].as_str() == "42")
    io.println(f"count={a1.len()} first={a1[1usize]}".to_string().as_str())
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", pado_file.to_str().unwrap(), "--", "hello", "world", "42"])
        .output()
        .expect("run pado run");
    assert!(
        out.status.success(),
        "pado run failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("count=4 first=hello"),
        "unexpected stdout: {stdout}"
    );
}

#[test]
fn pado_rejects_invalid_fmt_and_derive() {
    let tmp = std::env::temp_dir().join("pado_stage2_fmt_reject_test");
    std::fs::create_dir_all(&tmp).unwrap();

    let cases: &[(&str, &str, &str)] = &[
        (
            "missing_show.pa",
            r#"
type Opaque { x: i64 }
fn main() {
    let o = Opaque(x: 1)
    let _s = f"{o}".to_string()
}
"#,
            "E0027",
        ),
        (
            "missing_debug.pa",
            r#"
type Opaque { x: i64 }
fn main() {
    let o = Opaque(x: 1)
    let _s = f"{o:?}".to_string()
}
"#,
            "E0027",
        ),
        (
            "hex_non_int.pa",
            r#"
fn main() {
    let _s = f"{3.14:x}".to_string()
}
"#,
            "E0027",
        ),
        (
            "prec_non_float.pa",
            r#"
fn main() {
    let _s = f"{42:.2}".to_string()
}
"#,
            "E0027",
        ),
        (
            "standalone_fstr.pa",
            r#"
fn main() {
    let _s = f"hello {1}"
}
"#,
            "E0027",
        ),
        (
            "malformed_fstr.pa",
            r#"
fn main() {
    let _s = f"unclosed {1".to_string()
}
"#,
            "E0027",
        ),
        (
            "unknown_derive.pa",
            r#"
@derive(Serialize)
type Foo { x: i64 }
fn main() {}
"#,
            "E0028",
        ),
        (
            "derive_on_fn.pa",
            r#"
@derive(Eq)
fn foo() {}
fn main() {}
"#,
            "E0028",
        ),
        (
            "move_out_of_borrowed_match.pa",
            r#"
enum Wrap { Val(String) }
fn steal(w: Wrap) -> String {
    match w {
        Wrap.Val(s) => s,
    }
}
fn main() {}
"#,
            "E0011",
        ),
    ];

    for (fname, src, expected_code) in cases {
        let p = tmp.join(fname);
        std::fs::write(&p, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", p.to_str().unwrap()])
            .output()
            .expect("run pado build");
        assert!(
            !out.status.success(),
            "expected `{fname}` to fail with {expected_code}, but it succeeded"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(expected_code),
            "expected `{fname}` error to contain `{expected_code}`, got:\n{stderr}"
        );
    }
}

/// An error inside a placeholder points at the placeholder, also after escapes and non-ASCII text.
#[test]
fn fstring_errors_point_into_the_placeholder() {
    let dir = std::env::temp_dir().join(format!("pado_fstr_span_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.pa");
    for (literal, at) in [
        (r#"f"a\t\"{1 + 2}\" {nope(\"é\", 1)} é""#, r#"nope(\"é\", 1)"#),
        (r#"f"é {n + } é""#, " } é"),
        (r#"f"é {n:.2} { n:Q}""#, "{ n:Q}"),
        (r#"f"é } é""#, "} é"),
        (r#"f"é {n""#, "{n"),
        // In an f-string in an f-string, and in one more.
        (r#"f"é\t{f\"é\\t{n + ü} {n + }\"} é""#, "ü} {n"),
        (r#"f"é\t{f\"é\\t{n} {n + }\"} é""#, " }\\\"} é"),
        (r#"f"é\t{f\"é\\t{n:Q}\"} é""#, "{n:Q}"),
        (r#"f"é\t{f\"é\\q{n}\"} é""#, "\\\\q"),
        (r#"f"é\t{f\"é\\t{f\\\"é\\\\t{n + } é\\\"} é\"} é""#, " } é\\\\\\\"}"),
        (r#"f"é\t{f\"é\\t{f\\\"é\\\\t{\\\\\\\"é\\\\\\\" nope} é\\\"} é\"} é""#, "nope"),
        (r#"f"é\t{f\"é\\t{f\\\"é } é\\\"} é\"} é""#, "} é\\\\\\\"}"),
    ] {
        let src = format!("fn main() {{\n    let n = 1.5\n    let s = {literal}.to_string()\n}}\n");
        std::fs::write(&file, &src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["check", "--error-format=json"])
            .arg(&file)
            .output()
            .expect("run pado check");
        let text = String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
        let want = format!("\"start\":{},", src.find(at).unwrap());
        assert!(!out.status.success() && text.contains(&want), "{literal}: wants {want}\n{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The place of an error in the third f-string was inside of the `é`, and the compiler crashed, also if there was an
/// error of the lexer too.
#[test]
fn an_error_in_a_deep_fstring_is_reported() {
    let file = std::env::temp_dir().join(format!("pado_fstr_deep_{}.pa", std::process::id()));
    let literal = r##"f"a {f\"a {f\\\"é\\\\n{&x} {x:>3}\\\":?} b {y + 1}\":?} b {y + 1}""##;
    std::fs::write(&file, format!("fn f() {{\nlet _ = {literal}\n}}\nfn g() {{\nlet _ = $\n}}\n")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("check").arg(&file).output().expect("run pado check");
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.code() == Some(1) && text.contains("E0027") && !text.contains("panicked"), "{text}");
    let _ = std::fs::remove_file(&file);
}

/// The compiler took the number of the function for that of the placeholder, and stopped with an index out of bounds.
#[test]
fn a_placeholder_whose_type_lacks_a_bound_is_reported() {
    let file = std::env::temp_dir().join(format!("pado_fstr_bound_{}.pa", std::process::id()));
    let written = "impl[T: Show] Show for Wrap[T] {\n    fn show(self, inout buf: String) { buf.write_format(f\"<{self.value}>\") }\n}";
    for (derive, of) in [("", written), ("@derive(Show)", "")] {
        for value in ["w", "(1, w)"] {
            let src = format!("type Hidden {{ n: i64 }}\n{derive}\ntype Wrap[T] {{ value: T }}\n{of}\nfn main() {{\n    let w = Wrap(value: Hidden(n: 1))\n    let s = f\"a {{{value}}}\".to_string()\n}}\n");
            std::fs::write(&file, &src).unwrap();
            let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["check", "--error-format=json"]).arg(&file).output().expect("run pado check");
            let text = String::from_utf8_lossy(&out.stderr);
            let place = format!("\"start\":{},", src.find(&format!("{value}}}")).unwrap());
            assert!(out.status.code() == Some(1) && text.contains("type `Hidden` does not implement trait `Show`") && text.contains(&place), "{src}\n{text}");
        }
    }
    let _ = std::fs::remove_file(&file);
}

/// Tuples and arrays have the traits that all their parts have, and use them without an allocation.
#[test]
fn pado_test_tuples_and_arrays_as_keys() {
    let tmp = std::env::temp_dir().join(format!("pado_tuple_traits_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let ok = tmp.join("ok.pa");
    std::fs::write(
        &ok,
        r#"
@test
fn keys() {
    var m = Map[(i64, String), i64].new()
    let _ = m.insert((1, "a".to_string()), 2)
    let _ = m.insert((1, "b".to_string()), 3)
    assert(m.len() == 2)
    let k = (1, "b".to_string())
    let n = alloc_count()
    assert(m.get(k).unwrap() == 3)
    assert(m.contains_key(k) && k == k.clone())
    assert(alloc_count() == n + 1)
    var s = Set[(i64, i64)].new()
    assert(s.insert((1, 2)) && s.insert((2, 1)) && !s.insert((1, 2)))
    var a = Set[Array[u8, 3]].new()
    assert(a.insert([1, 2, 3]) && !a.insert([1, 2, 3]))
    var xs: List[(i64, String)] = List.new()
    xs.push((2, "x".to_string()))
    xs.push((1, "z".to_string()))
    xs.push((1, "y".to_string()))
    xs.sort()
    assert(f"{xs:?}".to_string().as_str() == "[(1, \"y\"), (1, \"z\"), (2, \"x\")]")
    let names: Array[String, 2] = ["p".to_string(), "q".to_string()]
    var two = names.clone()
    two[0].push('!')
    assert(names < two && names != two && f"{two}".to_string().as_str() == "[p!, q]")
    var ys = List[(i64, i64)].new()
    ys.push((3, 1))
    ys.push((1, 9))
    ys.push((1, 2))
    ys.sort_unstable()
    assert(ys[checked 0] == (1, 2) && ys[checked 2] == (3, 1))
    let one = (5,)
    assert(f"{one}".to_string().as_str() == "(5,)")
    let nested = ((1, 2), [3, 4])
    assert(nested == nested && nested.hash() == nested.clone().hash())
}
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["test", ok.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));

    // Floats have no `Hash`.
    let bad = tmp.join("bad.pa");
    std::fs::write(&bad, "fn main() {\n    let m = Map[(i64, f64), i64].new()\n    assert(m.is_empty())\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["check", bad.to_str().unwrap()]).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && err.contains("E0015") && err.contains("Hash"), "{err}");
    let _ = std::fs::remove_dir_all(&tmp);
}
