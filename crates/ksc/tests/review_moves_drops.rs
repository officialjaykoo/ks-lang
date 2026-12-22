use std::process::Command;

fn run_ks_count_allocs(name: &str, src: &str) -> String {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_rev_md_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["run", "--count-allocs", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc run --count-allocs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn expect_check_err(name: &str, src: &str, expected_substr: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_rev_md_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["check", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc check");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "{name}: expected compile error containing `{expected_substr}`, but check succeeded"
    );
    assert!(
        stderr.contains(expected_substr),
        "{name}: expected `{expected_substr}` in stderr, got:\n{stderr}"
    );
}

#[test]
fn drop_temp_short_circuit_no_ub_and_while_cond_no_leak() {
    run_ks_count_allocs(
        "drop_temp",
        r#"
fn check_str(s: String) -> bool {
    s.byte_len() > 0usize
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    {
        if false && check_str("never_allocated_short_circuit".to_string()) {
            assert(false)
        }
        if true || check_str("never_allocated_or_short_circuit".to_string()) {
            assert(true)
        }
    }
    assert(alloc_count() == a0)
    assert(dealloc_count() == d0)

    let a1 = alloc_count()
    let d1 = dealloc_count()
    {
        var count = 0
        while count < 5 && check_str("while_cond_temp_string".to_string()) {
            count += 1
        }
        assert(count == 5)
    }
    assert(alloc_count() - a1 == 5usize)
    assert(dealloc_count() - d1 == 5usize)
}
"#,
    );
}

#[test]
fn discarded_place_stmt_does_not_double_free() {
    run_ks_count_allocs(
        "discard_place",
        r#"
fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    {
        let s = "keep_me_alive_please".to_string()
        s
        assert(s.byte_len() == 20usize)

        var xs = List[String].new()
        xs.push("first_element_string".to_string())
        xs[0usize]
        assert(xs[0usize].byte_len() == 20usize)

        let s2 = "explicit_move_drop".to_string()
        move s2
    }
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#,
    );
}

#[test]
fn closure_move_capture_rejects_borrowed_locals() {
    expect_check_err(
        "closure_move_let_param",
        r#"
fn steal(s: String) -> Box[fn() -> usize] {
    Box.new(fn[move s]() -> usize => s.byte_len())
}
fn main() {}
"#,
        "cannot move out of borrowed value `s`",
    );

    expect_check_err(
        "closure_move_for_elem",
        r#"
fn main() {
    var xs = List[String].new()
    xs.push("abc".to_string())
    for s in xs.as_slice() {
        let c = fn[move s]() -> usize => s.byte_len()
        assert(c() == 3usize)
    }
}
"#,
        "cannot move out of borrowed value `s`",
    );
}

#[test]
fn nested_closure_rejects_non_copy_parent_capture_double_free() {
    expect_check_err(
        "nested_closure_move",
        r#"
fn main() {
    let s = "hello".to_string()
    let outer = fn[move s]() -> usize {
        let inner = fn[move s]() -> usize => s.byte_len()
        inner()
    }
    assert(outer() == 5usize)
}
"#,
        "cannot move non-Copy captured value `s`",
    );

    expect_check_err(
        "nested_closure_implicit",
        r#"
fn main() {
    let s = "hello".to_string()
    let outer = fn[move s]() -> usize {
        let inner = fn() -> usize => s.byte_len()
        inner()
    }
    assert(outer() == 5usize)
}
"#,
        "cannot capture non-Copy value `s`",
    );
}

#[test]
fn method_let_self_vs_inout_arg_exclusivity() {
    expect_check_err(
        "let_self_inout_overlap",
        r#"
type Pair {
    x: i64,
    y: i64,
}

impl Pair {
    fn read_and_mut(self, inout other: Pair) -> i64 {
        other.x = other.x + self.y
        other.x
    }
}

fn main() {
    var p = Pair(x: 1, y: 2)
    let _ = p.read_and_mut(&p)
}
"#,
        "exclusivity violation",
    );

    // Disjoint fields remain allowed.
    run_ks_count_allocs(
        "disjoint_self_inout_ok",
        r#"
type Pair {
    x: i64,
    y: i64,
}

impl Pair {
    fn read_and_mut(self, inout other: Pair) -> i64 {
        other.x = other.x + self.y
        other.x
    }
}

type Holder {
    a: Pair,
    b: Pair,
}

fn main() {
    var h = Holder(a: Pair(x: 1, y: 10), b: Pair(x: 5, y: 20))
    let r = h.a.read_and_mut(&h.b)
    assert(r == 15)
    assert(h.b.x == 15)
}
"#,
    );
}

#[test]
fn for_loop_over_as_slice_locks_container() {
    expect_check_err(
        "for_as_slice_push",
        r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    for x in xs.as_slice() {
        xs.push(x)
    }
}
"#,
        "changed during the loop",
    );

    expect_check_err(
        "for_as_bytes_mutate",
        r#"
fn main() {
    var s = "abc".to_string()
    for b in s.as_bytes() {
        if b == 97u8 {
            s.push_str("x")
        }
    }
}
"#,
        "changed during the loop",
    );

    expect_check_err(
        "for_field_slice_mutate",
        r#"
type BoxList {
    xs: List[i64],
}

fn main() {
    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    var h = BoxList(xs: move xs)
    for x in h.xs[0usize..2usize] {
        h.xs.push(x)
    }
}
"#,
        "changed during the loop",
    );
}

#[test]
fn match_temporary_and_wildcard_drop_no_leak() {
    run_ks_count_allocs(
        "match_temp_wild_drop",
        r#"
enum PairEnum {
    Pair(a: String, b: String),
    Empty,
}

fn take_str(move s: String) -> usize {
    s.byte_len()
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    {
        let r1 = match Some("temp_wild_one".to_string()) {
            Some(_) => 1,
            None => 0,
        }
        assert(r1 == 1)

        let r2 = match Some("temp_wild_two".to_string()) {
            None => 0,
            _ => 2,
        }
        assert(r2 == 2)

        let r3 = match PairEnum.Pair("keep_a".to_string(), "drop_b".to_string()) {
            PairEnum.Pair(a, _) => a.byte_len(),
            PairEnum.Empty => 0usize,
        }
        assert(r3 == 6usize)

        let e = PairEnum.Pair("owned_a".to_string(), "owned_b".to_string())
        let r4 = match e {
            PairEnum.Pair(a, _) => take_str(move a),
            PairEnum.Empty => 0usize,
        }
        assert(r4 == 7usize)
    }
    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#,
    );
}
