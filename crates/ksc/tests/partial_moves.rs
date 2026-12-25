use std::process::Command;

fn run_ks_count_allocs(name: &str, src: &str) -> String {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s4_pm_{name}_{}", std::process::id()));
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

fn expect_compile_err(name: &str, src: &str, expected_code: &str, expected_substr: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s4_pm_err_{name}_{}", std::process::id()));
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
        "{name}: expected compile error `{expected_code}`, but check succeeded"
    );
    assert!(
        stderr.contains(expected_code),
        "{name}: expected error code `{expected_code}`, got:\n{stderr}"
    );
    assert!(
        stderr.contains(expected_substr),
        "{name}: expected `{expected_substr}` in stderr, got:\n{stderr}"
    );
}

#[test]
fn partial_move_zero_allocs_for_string_and_list_fields() {
    run_ks_count_allocs(
        "zero_allocs",
        r#"
type Bundle {
    name: String,
    nums: List[i64],
}

fn sink_str(move s: String) -> usize {
    s.byte_len()
}

fn sink_list(move xs: List[i64]) -> i64 {
    assert(xs.len() >= 2)
    xs[0usize] + xs[1usize]
}

fn main() {
    let d0 = dealloc_count()
    let a0 = alloc_count()

    {
        var xs = List[i64].new()
        xs.push(10)
        xs.push(32)
        let b = Bundle(name: "alpha_beta_gamma".to_string(), nums: move xs)

        let before_move_allocs = alloc_count()
        let s = b.name
        let sum = sink_list(move b.nums)
        let after_move_allocs = alloc_count()

        assert(after_move_allocs == before_move_allocs)
        assert(s.byte_len() == 16usize)
        assert(sum == 42)
    }

    {
        var xs = List[i64].new()
        xs.push(7)
        xs.push(8)
        let b = Bundle(name: "move_arg_string".to_string(), nums: move xs)

        let before = alloc_count()
        let n = sink_str(move b.name)
        let after = alloc_count()
        assert(after == before)
        assert(n == 15usize)
        assert(b.nums.len() == 2usize)
    }

    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#,
    );
}

#[test]
fn partial_move_std_containers_accept_moved_values() {
    run_ks_count_allocs(
        "std_containers",
        r#"
use std.mem.Pool
use std.rc.Rc
use std.sync.Arc
type Point {
    x: i64,
    y: i64,
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    {
        // String (non-Copy) into Rc, Arc, Pool, Box.
        let s_rc = "rc_hello".to_string()
        let r = Rc.new(move s_rc)
        assert(r.with_ref(fn(s) { s.byte_len() }) == 8usize)

        let s_arc = "arc_world".to_string()
        let a = Arc.new(move s_arc)
        assert(a.with_ref(fn(s) { s.byte_len() }) == 9usize)

        var pool = Pool[String].new()
        let s_pool = "pool_item".to_string()
        let h = pool.insert(move s_pool)
        let plen = pool.with_ref(h, fn(s) { s.byte_len() }).unwrap()
        assert(plen == 9usize)

        let s_box = "box_value".to_string()
        let b = Box.new(move s_box)
        assert(b.into_inner().byte_len() == 9usize)

        // Copy aggregate into Region.alloc (Region rejects Drop types with E0035),
        // plus Rc, Arc, Pool, Box (regression check for Copy-aggregate `move val: T`).
        let reg_sum = region reg {
            let pt = Point(x: 10, y: 32)
            let rb = reg.alloc(move pt)
            rb.with_ref(fn(p) { p.x + p.y })
        }
        assert(reg_sum == 42)

        let r_pt = Rc.new(Point(x: 3, y: 4))
        assert(r_pt.with_ref(fn(p) { p.x + p.y }) == 7)
        let a_pt = Arc.new(Point(x: 5, y: 6))
        assert(a_pt.with_ref(fn(p) { p.x + p.y }) == 11)
        var pt_pool = Pool[Point].new()
        let hp = pt_pool.insert(Point(x: 7, y: 8))
        assert(pt_pool.with_ref(hp, fn(p) { p.x + p.y }).unwrap() == 15)
        let b_pt = Box.new(Point(x: 9, y: 10))
        let bp = b_pt.into_inner()
        assert(bp.x + bp.y == 19)
    }

    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#,
    );
}

#[test]
fn partial_move_drops_only_live_fields_and_supports_reinit_and_nested() {
    let stdout = run_ks_count_allocs(
        "drops_and_reinit",
        r#"
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }

type Tracked {
    id: i64,
}

impl Drop for Tracked {
    fn drop(inout self) {
        show(f"D{self.id} ".to_string().as_str())
    }
}

type Pair {
    a: Tracked,
    b: Tracked,
}

type Outer {
    inner: Pair,
    extra: Tracked,
}

fn consume_tracked(move t: Tracked) {
    show(f"C{t.id} ".to_string().as_str())
}

fn consume_pair(move p: Pair) {
    show(f"P{p.a.id},{p.b.id} ".to_string().as_str())
}

fn test_move_one() {
    let p = Pair(a: Tracked(id: 1), b: Tracked(id: 2))
    let x = p.a
    assert(p.b.id == 2)
    consume_tracked(move x)
    show("END1 ")
}

fn test_move_both() {
    let p = Pair(a: Tracked(id: 3), b: Tracked(id: 4))
    let x = p.a
    let y = p.b
    consume_tracked(move x)
    consume_tracked(move y)
    show("END2 ")
}

fn test_move_nested() {
    let o = Outer(
        inner: Pair(a: Tracked(id: 5), b: Tracked(id: 6)),
        extra: Tracked(id: 7),
    )
    let x = o.inner.a
    assert(o.inner.b.id == 6)
    assert(o.extra.id == 7)
    consume_tracked(move x)
    show("END3 ")
}

fn test_reinit_and_whole_use() {
    var p = Pair(a: Tracked(id: 8), b: Tracked(id: 9))
    let x = p.a
    consume_tracked(move x)
    p.a = Tracked(id: 10)
    consume_pair(move p)
    show("END4 ")
}

fn test_overwrite_partial_struct() {
    var p = Pair(a: Tracked(id: 11), b: Tracked(id: 12))
    let x = p.a
    consume_tracked(move x)
    p = Pair(a: Tracked(id: 13), b: Tracked(id: 14))
    show("END5 ")
}

fn may_fail(fail: bool) -> Result[i64, i64] {
    if fail { Err(1) } else { Ok(2) }
}

fn test_early_try(fail: bool) -> Result[i64, i64] {
    let p = Pair(a: Tracked(id: 15), b: Tracked(id: 16))
    let x = p.a
    let v = may_fail(fail)?
    consume_tracked(move x)
    Ok(v + p.b.id)
}

fn test_early_return(move p: Pair) -> Tracked {
    return p.a
}

fn main() {
    let io = BlockingIo.new()
    let a0 = alloc_count()
    let d0 = dealloc_count()

    test_move_one()
    io.print("| ")
    test_move_both()
    io.print("| ")
    test_move_nested()
    io.print("| ")
    test_reinit_and_whole_use()
    io.print("| ")
    test_overwrite_partial_struct()
    io.print("| ")
    let r = test_early_try(true)
    assert(r.is_err())
    io.print("| ")
    let p17 = Pair(a: Tracked(id: 17), b: Tracked(id: 18))
    let t = test_early_return(move p17)
    consume_tracked(move t)

    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#,
    );

    let expected = concat!(
        // test_move_one: x(1) consumed -> C1 D1, END1, scope drops only p.b -> D2
        "C1 D1 END1 D2 | ",
        // test_move_both: x(3) -> C3 D3, y(4) -> C4 D4, END2, p drops nothing
        "C3 D3 C4 D4 END2 | ",
        // test_move_nested: x(5) -> C5 D5, END3, o drops inner.b(6) and extra(7)
        "C5 D5 END3 D6 D7 | ",
        // test_reinit_and_whole_use: x(8) -> C8 D8, p.a = 10 (no drop of 8!), consume_pair(p) -> P10,9 D10 D9, END4
        "C8 D8 P10,9 D10 D9 END4 | ",
        // test_overwrite_partial_struct: x(11) -> C11 D11, overwrite p drops only 12 -> D12, END5, scope drops 13, 14
        "C11 D11 D12 END5 D13 D14 | ",
        // test_early_try(true): `?` drops x(15) then p.b(16) (not p.a!)
        "D15 D16 | ",
        // test_early_return: returns p.a(17), drops p.b(18) -> D18, then consume_tracked(17) -> C17 D17
        "D18 C17 D17 ",
    );
    assert_eq!(stdout, expected);
}

#[test]
fn partial_move_compile_errors() {
    // 1. Use of moved field.
    expect_compile_err(
        "use_after_field_move",
        r#"
type Pair {
    a: String,
    b: String,
}

fn main() {
    let p = Pair(a: "hello".to_string(), b: "world".to_string())
    let x = p.a
    let y = p.a
}
"#,
        "E0011",
        "use of moved field `p.a`",
    );

    // 2. Whole-struct use after partial move.
    expect_compile_err(
        "use_whole_after_partial_move",
        r#"
type Pair {
    a: String,
    b: String,
}

fn take(move p: Pair) {}

fn main() {
    let p = Pair(a: "hello".to_string(), b: "world".to_string())
    let x = p.a
    take(move p)
}
"#,
        "E0011",
        "use of partially moved value `p`",
    );

    // 3. Conditional partial move in `if`.
    expect_compile_err(
        "conditional_if_partial_move",
        r#"
type Pair {
    a: String,
    b: String,
}

fn check(cond: bool) {
    let p = Pair(a: "hello".to_string(), b: "world".to_string())
    if cond {
        let x = p.a
    }
}

fn main() {
    check(true)
}
"#,
        "E0011",
        "cannot partially move field of `p` on only one branch of `if`",
    );

    // 4. Conditional partial move in `match`.
    expect_compile_err(
        "conditional_match_partial_move",
        r#"
type Pair {
    a: String,
    b: String,
}

fn check(n: i64) {
    let p = Pair(a: "hello".to_string(), b: "world".to_string())
    match n {
        0 => { let x = p.a }
        _ => {}
    }
}

fn main() {
    check(0)
}
"#,
        "E0011",
        "cannot partially move field of `p` on only some `match` arms",
    );

    // 5. Partial move inside a loop without re-init.
    expect_compile_err(
        "loop_partial_move",
        r#"
type Pair {
    a: String,
    b: String,
}

fn main() {
    let p = Pair(a: "hello".to_string(), b: "world".to_string())
    for i in 0..3 {
        let x = p.a
    }
}
"#,
        "E0011",
        "cannot partially move field of `p` inside a loop without re-initializing it",
    );

    // 6. Partial move out of a type implementing `Drop`.
    expect_compile_err(
        "drop_type_partial_move",
        r#"
type Guard {
    name: String,
    tag: i64,
}

impl Drop for Guard {
    fn drop(inout self) {}
}

fn main() {
    let g = Guard(name: "guard".to_string(), tag: 1)
    let s = g.name
}
"#,
        "E0011",
        "cannot move out of field of type `Guard` because it implements `Drop`",
    );
}
