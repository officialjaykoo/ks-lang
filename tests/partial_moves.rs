use std::process::Command;

fn run_pado_count_allocs(name: &str, src: &str) -> String {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s4_pm_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args(["run", "--count-allocs", src_path.to_str().unwrap()])
        .output()
        .expect("run pado run --count-allocs");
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
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s4_pm_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args(["check", src_path.to_str().unwrap()])
        .output()
        .expect("run pado check");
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
    run_pado_count_allocs(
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
    run_pado_count_allocs(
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
    let stdout = run_pado_count_allocs(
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

/// Values that say when they are dropped.
const DROPS: &str = r##"
extern "C" fn putchar(c: i32) -> i32
fn show(s: Str) { for i in 0usize..s.byte_len() { unsafe { let _ = putchar(s.as_bytes()[checked i].to_i32()) } } }
type D { n: i64 }
impl Drop for D { fn drop(inout self) { show(f"-{self.n} ".to_string().as_str()) } }
type P { a: D, b: D, c: (D, D) }
fn p(n: i64) -> P { P(a: D(n: n), b: D(n: n + 1), c: (D(n: n + 2), D(n: n + 3))) }
@cold
fn eat(move d: D) { show(f"e{d.n} ".to_string().as_str()) }
fn ps(n: i64) -> List[P] {
    var l: List[P] = List.new()
    for i in 0..n { l.push(p(i * 10)) }
    l
}
"##;

/// A moved variable has a value again after a `match` if each arm that goes on gives it one.
#[test]
fn a_value_that_each_arm_of_a_match_gives_back() {
    let src = format!("{DROPS}{}", r##"
@cold
fn every(k: i64) {
    var v = D(n: 1)
    eat(move v)
    match k { 0 => { v = D(n: 2) }, 1 => { v = D(n: 3) }, _ => { v = D(n: 4) } }
    show(f"v{v.n} ".to_string().as_str())
}
@cold
fn leaves(k: i64) -> i64 {
    var v = D(n: 1)
    for i in 0..3 {
        eat(move v)
        match k { 0 => { v = D(n: 10 + i) }, 1 => { return 5 }, 2 => { break }, 3 => { v = D(n: 20)
                continue }, _ => { v = D(n: 30) } }
        show(f"v{v.n} ".to_string().as_str())
    }
    0
}
@cold
fn part(k: i64) {
    var x = p(0)
    eat(move x.a)
    match k { 0 => { x.a = D(n: 7) }, _ => { x.a = D(n: 8) } }
    show(f"{x.a.n} ".to_string().as_str())
}
@cold
fn some(move o: Option[D]) {
    var v = o
    match v { Some(d) => { eat(move d)
            v = None }, None => { v = Some(D(n: 9)) } }
    match v { Some(d) => show(f"s{d.n} ".to_string().as_str()), None => show("none ") }
}
@cold
fn inner(a: i64, b: i64) {
    var v = D(n: 1)
    eat(move v)
    match a { 0 => { match b { 0 => { v = D(n: 2) }, _ => { v = D(n: 3) } } }, _ => { if b == 0 { v = D(n: 4) } else { return } } }
    eat(move v)
}
fn main() {
    every(0)
    every(1)
    every(5)
    show("\n")
    for k in 0..5 { let _ = leaves(k)
        show("\n") }
    part(0)
    part(1)
    show("\n")
    some(Some(D(n: 1)))
    some(None)
    show("\n")
    inner(0, 0)
    inner(0, 1)
    inner(1, 0)
    inner(1, 1)
    show("\n")
}
"##);
    let out = run_pado_count_allocs("a_value_that_each_arm_of_a_match_gives_back", &src);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "e1 -1 v2 -2 e1 -1 v3 -3 e1 -1 v4 -4 ",
            "e1 -1 v10 e10 -10 v11 e11 -11 v12 -12 ",
            "e1 -1 ",
            "e1 -1 ",
            "e1 -1 e20 -20 e20 -20 -20 ",
            "e1 -1 v30 e30 -30 v30 e30 -30 v30 -30 ",
            "e0 -0 7 -7 -1 -2 -3 e0 -0 8 -8 -1 -2 -3 ",
            "e1 -1 none s9 -9 ",
            "e1 -1 e2 -2 e1 -1 e3 -3 e1 -1 e4 -4 e1 -1 ",
        ]
    );
}

/// One arm that goes on without a new value is enough: the variable is still moved.
#[test]
fn an_arm_that_gives_no_value_back() {
    for (case, src, message) in [
        (
            "one",
            r#"
fn f(k: i64) { var v = D(n: 1)
    eat(move v)
    match k { 0 => { v = D(n: 2) }, _ => { } }
    eat(move v) }
fn main() { f(1) }
"#,
            "use of moved value `v`",
        ),
        (
            "inner",
            r#"
fn f(k: i64) { var v = D(n: 1)
    eat(move v)
    match k { 0 => { v = D(n: 2) }, _ => { if k == 3 { v = D(n: 2) } } }
    eat(move v) }
fn main() { f(1) }
"#,
            "use of moved value `v`",
        ),
        (
            "again",
            r#"
fn f(k: i64) { var v = D(n: 1)
    eat(move v)
    match k { 0 => { v = D(n: 2) }, _ => { v = D(n: 2)
            eat(move v) } }
    eat(move v) }
fn main() { f(1) }
"#,
            "use of moved value `v`",
        ),
        (
            "break",
            r#"
fn f(k: i64) { var v = D(n: 1)
    for i in 0..2 { eat(move v)
        match k { 0 => { v = D(n: 2) }, _ => { break } } }
    eat(move v) }
fn main() { f(1) }
"#,
            "use of moved value `v`",
        ),
        (
            "continue",
            r#"
fn f(k: i64) { var v = D(n: 1)
    for i in 0..2 { eat(move v)
        match k { 0 => { v = D(n: 2) }, _ => { continue } } } }
fn main() { f(1) }
"#,
            "an earlier iteration of the loop moved it",
        ),
        (
            "part",
            r#"
fn f(k: i64) { var x = p(0)
    eat(move x.a)
    match k { 0 => { x.a = D(n: 2) }, _ => { } }
    eat(move x.a) }
fn main() { f(1) }
"#,
            "cannot partially move field of `x` on only some `match` arms",
        ),
    ] {
        let src = format!("{DROPS}{src}");
        expect_compile_err(&format!("an_arm_that_gives_no_value_back_{case}"), &src, "E0011", message);
    }
}

/// The parts of the elements of `into_iter()` can be moved. The rest is dropped once, on each way out.
#[test]
fn parts_of_what_a_round_of_a_loop_owns() {
    let src = format!("{DROPS}{}", r##"
@cold
fn all() { for x in ps(2).into_iter() { eat(move x.b) } }
@cold
fn deep() { for x in ps(2).into_iter() { eat(move x.c.1)
        eat(move x.a) } }
@cold
fn leaves(k: i64) {
    for x in ps(4).into_iter() {
        eat(move x.a)
        if k == 0 { eat(move x.b)
            continue }
        if k == 1 { eat(move x.c.0)
            break }
        if k == 2 { eat(move x.b)
            return }
        show("k ")
    }
}
@cold
fn tried(n: i64) -> Result[i64, String] { if n > 0 { Err("no".to_string()) } else { Ok(n) } }
@cold
fn asks() -> Result[i64, String] {
    var s = 0
    for x in ps(3).into_iter() {
        let first = x.a
        s += tried(first.n)?
        eat(move x.b)
    }
    Ok(s)
}
@cold
fn pairs() {
    var l: List[(P, D)] = List.new()
    l.push((p(0), D(n: 5)))
    l.push((p(10), D(n: 15)))
    for (x, d) in l.into_iter() { eat(move x.a)
        if x.b.n == 1 { eat(move d)
            continue }
        show("| ") }
}
@cold
fn kept() -> List[D] {
    var out: List[D] = List.new()
    for x in ps(3).into_iter() { out.push(move x.b) }
    out
}
@cold
fn nested() {
    for x in ps(2).into_iter() {
        for y in ps(1).into_iter() { eat(move y.a) }
        let c = x.c
        let (u, v) = c
        eat(move v)
    }
}
@cold
fn matched(k: i64) {
    for x in ps(2).into_iter() {
        defer { show("d ") }
        match k { 0 => { eat(move x.a) }, 1 => { eat(move x.a)
                eat(move x.b)
                return }, _ => { eat(move x.a) } }
        show("m ")
    }
}
fn main() {
    all()
    show("\n")
    deep()
    show("\n")
    leaves(0)
    show("\n")
    leaves(1)
    show("\n")
    leaves(2)
    show("\n")
    leaves(3)
    show("\n")
    match asks() { Ok(n) => show("ok"), Err(e) => show(e.as_str()) }
    show("\n")
    pairs()
    show("\n")
    let k = kept()
    show(f"{k.len()} ".to_string().as_str())
    for d in k { show(f"{d.n} ".to_string().as_str()) }
    show("\n")
    nested()
    show("\n")
    matched(0)
    show("\n")
    matched(1)
    show("\n")
}
"##);
    let out = run_pado_count_allocs("parts_of_what_a_round_of_a_loop_owns", &src);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "e1 -1 -0 -2 -3 e11 -11 -10 -12 -13 ",
            "e3 -3 e0 -0 -1 -2 e13 -13 e10 -10 -11 -12 ",
            "e0 -0 e1 -1 -2 -3 e10 -10 e11 -11 -12 -13 e20 -20 e21 -21 -22 -23 e30 -30 e31 -31 -32 -33 ",
            "e0 -0 e2 -2 -1 -3 -10 -11 -12 -13 -20 -21 -22 -23 -30 -31 -32 -33 ",
            "e0 -0 e1 -1 -2 -3 -10 -11 -12 -13 -20 -21 -22 -23 -30 -31 -32 -33 ",
            "e0 -0 k -1 -2 -3 e10 -10 k -11 -12 -13 e20 -20 k -21 -22 -23 e30 -30 k -31 -32 -33 ",
            "e1 -1 -0 -2 -3 -10 -11 -12 -13 -20 -21 -22 -23 no",
            "e0 -0 e5 -5 -1 -2 -3 e10 -10 | -15 -11 -12 -13 ",
            "-0 -2 -3 -10 -12 -13 -20 -22 -23 3 1 11 21 ",
            "e0 -0 -1 -2 -3 e3 -3 -2 -0 -1 e0 -0 -1 -2 -3 e13 -13 -12 -10 -11 ",
            "e0 -0 m d -1 -2 -3 e10 -10 m d -11 -12 -13 ",
            "e0 -0 e1 -1 d -2 -3 -10 -11 -12 -13 ",
            "-1 -11 -21 ",
        ]
    );
}

/// A part is moved once a round, on all ways, and only out of what the round owns.
#[test]
fn parts_of_elements_that_cannot_be_moved() {
    for (case, src, message) in [
        (
            "use",
            r#"
fn main() { for x in ps(2).into_iter() { eat(move x.a)
        eat(move x.a) } }
"#,
            "use of moved field `x.a`",
        ),
        (
            "whole",
            r#"
fn main() { for x in ps(2).into_iter() { eat(move x.a)
        let y = x } }
"#,
            "use of partially moved value `x`",
        ),
        (
            "branch",
            r#"
fn main() { for x in ps(2).into_iter() { if x.a.n == 1 { eat(move x.a) }
        eat(move x.a) } }
"#,
            "cannot partially move field of `x` on only one branch of `if`",
        ),
        (
            "inner",
            r#"
fn main() { for x in ps(2).into_iter() { for k in 0..2 { eat(move x.a) } } }
"#,
            "cannot partially move field of `x` inside a loop",
        ),
        (
            "outer",
            r#"
fn main() { let y = p(5)
    for x in ps(2).into_iter() { eat(move y.a) } }
"#,
            "cannot partially move field of `y` inside a loop",
        ),
        (
            "defer",
            r#"
fn main() { for x in ps(2).into_iter() { defer { eat(D(n: x.a.n)) }
        eat(move x.a) } }
"#,
            "a `defer` above uses it",
        ),
        (
            "borrowed",
            r#"
fn main() { let l = ps(2)
    for x in l { eat(move x.a) } }
"#,
            "cannot move out of borrowed value `x`",
        ),
    ] {
        let src = format!("{DROPS}{src}");
        expect_compile_err(&format!("parts_of_elements_that_cannot_be_moved_{case}"), &src, "E0011", message);
    }
}

#[test]
fn a_part_of_an_element_with_its_own_drop() {
    expect_compile_err(
        "element_with_drop",
        r#"
type G {
    a: String,
}
impl Drop for G {
    fn drop(inout self) {}
}
fn main() {
    var l: List[G] = List.new()
    l.push(G(a: "a".to_string()))
    for x in l.into_iter() {
        let a = x.a
    }
}
"#,
        "E0011",
        "cannot move out of field of type `G` because it implements `Drop`",
    );
}

#[test]
fn a_value_moves_into_what_is_written_to_it() {
    let types = "type P { s: String, t: String }\nfn len(move p: P) -> String { move p.s }\nfn text(move xs: List[String]) -> String { String.new() }\n";
    let bodies = [
        ("field", "fn main() {\n    var p = P(s: String.new(), t: String.new())\n    p.s = len(move p)\n}\n", "moved"),
        ("element", "fn main() {\n    var xs = List[String].new()\n    xs.push(String.new())\n    xs[checked 0] = text(move xs)\n}\n", "moved"),
        (
            "deferred",
            "fn main() {\n    var p = P(s: String.new(), t: String.new())\n    defer { p = P(s: String.new(), t: String.new()) }\n    let s = move p.s\n}\n",
            "moved",
        ),
        ("after_defer", "fn main() {\n    let p = P(s: String.new(), t: String.new())\n    { defer { let _ = len(move p) } }\n    let n = p.s.byte_len()\n}\n", "moved"),
        ("part_of_view", "fn part(xs: Slice[(P, i64)]) -> Slice[(P, i64)] { xs }\nfn f(xs: List[(P, i64)]) {\n    let p = part(xs[..])[checked 0].0\n}\nfn main() {}\n", ""),
    ];
    for (name, body, text) in bodies {
        expect_compile_err(&format!("into_{name}"), &format!("{types}{body}"), "E0011", text);
    }
}

#[test]
fn only_the_moved_part_is_gone() {
    let src = r#"type P { s: String, n: i64 }
type H { f: Box[fn(i64) -> i64], all: List[String] }
fn part(xs: Slice[(P, i64)]) -> Slice[(P, i64)] { xs }
fn count(move xs: List[String]) -> usize { xs.len() }
fn main() {
    let h = H(f: Box.new(fn(x: i64) => x + 1), all: List.new())
    let n = count(move h.all)
    var xs = List[(P, i64)].new()
    xs.push((P(s: "abc".to_string(), n: 2), 5))
    BlockingIo.new().println(f"{n} {h.f(1)} {part(xs[..])[checked 0].0.s.byte_len()}".to_string().as_str())
}
"#;
    assert!(run_pado_count_allocs("only_part", src).starts_with("0 2 3"));
}

#[test]
fn a_value_without_an_owner_is_dropped() {
    let src = r#"extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
type W { n: i32 }
impl Drop for W { fn drop(inout self) { put(48 + self.n) } }
type Two { a: W, b: W }
enum E { A(W), B(Option[W], bool), C(F) }
enum F { X(i64), Y }
impl Drop for F { fn drop(inout self) { put(70) } }
fn w(n: i32) -> W { W(n: n) }
fn look(x: W) { put(76) }
fn take(move e: E) {
    match e { E.A(v) => { let k = move v }
        E.B(_, _) => put(66)
        E.C(F.X(_)) => put(67)
        E.C(_) => put(68) }
    put(46)
}
fn main() {
    let x = w(1)
    look({ move x })
    let t = Two(a: w(2), b: w(3))
    look({ move t.b })
    put(46)
    take(E.A(w(4)))
    take(E.B(Some(w(5)), true))
    take(E.C(F.X(1)))
    take(E.C(F.Y))
}
"#;
    let out = run_pado_count_allocs("no_owner", src);
    assert!(out.starts_with("L1L3.4.B5.FC.DF.2"), "{out}");
}
