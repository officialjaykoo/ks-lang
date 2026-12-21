use std::process::Command;

#[test]
fn ksc_test_with_mir_executes_aggregates_match_try_slice_and_sret() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_mir_s2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(
        &src_path,
        r#"
// <= 16 bytes (register aggregate return)
type Pair {
    x: i64,
    y: i64,
}

// > 16 bytes (sret aggregate return)
type Big4 {
    a: i64,
    b: i64,
    c: i64,
    d: i64,
}

enum Shape {
    Circle(i64),
    Rect(i64, i64),
    Empty,
}

fn make_pair(x: i64, y: i64) -> Pair {
    Pair(x: x, y: y)
}

fn swap_pair(p: Pair) -> Pair {
    Pair(x: p.y, y: p.x)
}

fn make_big(v: i64) -> Big4 {
    Big4(a: v, b: v + 1, c: v + 2, d: v + 3)
}

fn sum_big(b: Big4) -> i64 {
    b.a + b.b + b.c + b.d
}

fn area(s: Shape) -> i64 {
    match s {
        Shape.Circle(r) => r * r * 3
        Shape.Rect(w, h) => w * h
        Shape.Empty => 0
    }
}

fn match_tuple(t: (i64, bool)) -> i64 {
    match t {
        (0, true) => 100
        (v, false) => -v
        (v, true) => v * 2
    }
}

fn safe_div(a: i64, b: i64) -> Option[i64] {
    if b == 0 {
        return None
    }
    Some(a / b)
}

fn div_chain(a: i64, b: i64, c: i64) -> Option[i64] {
    let q1 = safe_div(a, b)?
    let q2 = safe_div(q1, c)?
    Some(q2 + 1)
}

fn sum_slice(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc += xs[i]
    }
    acc
}

@test
fn test_mir_chunk2_aggregates_match_try_slice() {
    // Structs: 16B register return + >16B sret return + indirect params
    let p = swap_pair(make_pair(3, 7))
    assert(p.x == 7 && p.y == 3)
    let b = make_big(10)
    assert(sum_big(b) == 46)

    // Tuples & tuple indexing & tuple match
    let tup = (12, true)
    assert(tup.0 == 12 && tup.1)
    assert(match_tuple((0, true)) == 100)
    assert(match_tuple((5, false)) == -5)
    assert(match_tuple((9, true)) == 18)

    // Enums & match
    assert(area(Shape.Circle(4)) == 48)
    assert(area(Shape.Rect(5, 6)) == 30)
    assert(area(Shape.Empty) == 0)

    // `?` operator on Option
    let r1 = match div_chain(100, 5, 4) {
        Some(v) => v
        None => -1
    }
    let r2 = match div_chain(100, 0, 4) {
        Some(v) => v
        None => -1
    }
    assert(r1 == 6)
    assert(r2 == -1)

    // TryCast (`try_to_*`)
    let ok_u8 = 200i64.try_to_u8()
    let bad_u8 = 300i64.try_to_u8()
    let ok_flag = match ok_u8 {
        Some(v) => v == 200u8
        None => false
    }
    let bad_flag = match bad_u8 {
        Some(_) => false
        None => true
    }
    assert(ok_flag)
    assert(bad_flag)

    // Arrays, Array.filled, and sub-slicing
    var arr = [10, 20, 30, 40, 50]
    arr[2] = 35
    assert(sum_slice(arr[1usize..4usize]) == 95)

    let filled: Array[i64, 24] = Array.filled(7i64)
    assert(sum_slice(filled[0usize..24usize]) == 168)
}
"#,
    )
    .unwrap();

    // First verify --emit-mir lowers every user function in this file to MIR (none unlowered).
    let chk = Command::new(ksc)
        .args(["check", src_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run ksc check --emit-mir");
    let chk_out = String::from_utf8_lossy(&chk.stdout);
    let chk_err = String::from_utf8_lossy(&chk.stderr);
    assert!(
        chk.status.success(),
        "ksc check --emit-mir failed\nstdout:\n{chk_out}\nstderr:\n{chk_err}"
    );
    for fname in [
        "make_pair",
        "swap_pair",
        "make_big",
        "sum_big",
        "area",
        "match_tuple",
        "safe_div",
        "div_chain",
        "sum_slice",
        "test_mir_chunk2_aggregates_match_try_slice",
    ] {
        assert!(
            chk_out.contains(&format!("fn {fname}(")),
            "expected `{fname}` to lower to MIR:\n{chk_out}"
        );
    }

    // Then compile and execute via `--mir`!
    let out = Command::new(ksc)
        .args(["test", "--mir", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc test --mir");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        out.status.success(),
        "ksc test --mir failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
