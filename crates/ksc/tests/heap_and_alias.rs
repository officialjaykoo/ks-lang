use std::process::Command;

#[test]
fn ksc_run_drop_order_drop_flags_defer_and_errdefer() {
    let tmp = std::env::temp_dir().join("ks_stage2_drop_defer_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("drop_defer.ks");
    std::fs::write(
        &ks_file,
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

fn consume(move t: Tracked) {
    show(f"C{t.id} ".to_string().as_str())
}

fn test_reverse_and_defer(io: Io) {
    let a = Tracked(id: 1)
    defer { io.print("F1 ") }
    let b = Tracked(id: 2)
    defer io.print("F2 ")
    let c = Tracked(id: 3)
    io.print("BODY ")
}

fn test_drop_flag(do_move: bool) {
    let t = Tracked(id: 10)
    if do_move {
        consume(move t)
    }
    show("END ")
}

fn test_reinit_and_overwrite() {
    var x = Tracked(id: 20)
    consume(move x)
    x = Tracked(id: 21)
    x = Tracked(id: 22)
    show("DONE ")
}

fn may_fail(fail: bool) -> Result[i64, i64] {
    if fail { Err(99) } else { Ok(7) }
}

fn test_errdefer(io: Io, fail: bool) -> Result[i64, i64] {
    let r = Tracked(id: 30)
    defer { io.print("DF ") }
    errdefer { io.print("EF ") }
    let v = may_fail(fail)?
    io.print("OK ")
    Ok(v + r.id)
}

fn test_loop_break_defer(io: Io) {
    for i in 0..3 {
        let t = Tracked(id: 40 + i)
        defer { io.print("LD ") }
        if i == 1 {
            break
        }
    }
}

fn main() {
    let io = BlockingIo.new()
    test_reverse_and_defer(io)
    io.print("| ")
    test_drop_flag(true)
    io.print("| ")
    test_drop_flag(false)
    io.print("| ")
    test_reinit_and_overwrite()
    io.print("| ")
    let r1 = test_errdefer(io, false)
    assert(r1.is_ok())
    io.print("| ")
    let r2 = test_errdefer(io, true)
    assert(r2.is_err())
    io.print("| ")
    test_loop_break_defer(io)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args(["run", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    assert!(
        out.status.success(),
        "ksc run failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let expected = concat!(
        // test_reverse_and_defer: reverse order c(3), F2, b(2), F1, a(1)
        "BODY D3 F2 D2 F1 D1 | ",
        // test_drop_flag(true): moved into consume -> C10 D10, then END (not dropped again!)
        "C10 D10 END | ",
        // test_drop_flag(false): not moved -> END, then D10 at scope exit
        "END D10 | ",
        // test_reinit_and_overwrite: consume 20 (C20 D20), reinit 21, overwrite with 22 (D21), DONE, scope exit (D22)
        "C20 D20 D21 DONE D22 | ",
        // test_errdefer(false): OK, then DF (no EF!), then D30
        "OK DF D30 | ",
        // test_errdefer(true): `?` triggers EF, then DF, then D30
        "EF DF D30 | ",
        // test_loop_break_defer: i=0 -> LD D40, i=1 break -> LD D41
        "LD D40 LD D41 ",
    );
    assert_eq!(stdout, expected);
}

#[test]
fn ksc_test_heap_containers_and_views() {
    let tmp = std::env::temp_dir().join("ks_stage2_containers_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("containers.ks");
    std::fs::write(
        &ks_file,
        r#"
enum IntList {
    Cons(i64, Box[IntList]),
    Nil,
}

fn sum_int_list(move xs: IntList) -> i64 {
    match xs {
        IntList.Nil => 0,
        IntList.Cons(head, tail) => head + sum_int_list(tail.into_inner()),
    }
}

fn sum_slice(s: Slice[i64]) -> i64 {
    var total: i64 = 0
    for i in 0usize..s.len() {
        total += s[i]
    }
    total
}

fn double_slice(s: SliceMut[i64]) {
    for i in 0usize..s.len() {
        s[i] = s[i] * 2
    }
}

@test
fn test_box_and_recursive_enum() {
    var b = Box.new(42)
    assert(b.value() == 42)
    b.set(100)
    assert(b.value() == 100)

    let b2 = b.clone()
    b.set(200)
    assert(b.value() == 200)
    assert(b2.value() == 100)
    assert(b2.into_inner() == 100)

    let xs = IntList.Cons(10, Box.new(IntList.Cons(20, Box.new(IntList.Cons(30, Box.new(IntList.Nil))))))
    assert(sum_int_list(move xs) == 60)
}

@test
fn test_list_and_slices() {
    var xs = List[i64].new()
    assert(xs.is_empty())
    for i in 0..20 {
        xs.push(i * 3)
    }
    assert(xs.len() == 20usize)
    assert(xs.capacity() >= 20usize)
    assert(xs[0usize] == 0)
    assert(xs[19usize] == 57)
    assert(xs.first().unwrap() == 0)
    assert(xs.last().unwrap() == 57)
    assert(xs.get(99usize).is_none())

    // Deep copy independence
    var ys = xs.clone()
    ys.set(checked 0usize, 999)
    assert(xs[0usize] == 0)
    assert(ys[0usize] == 999)

    // insert / remove / swap_remove / swap / reverse / pop
    ys.insert(1usize, 555)
    assert(ys[1usize] == 555)
    assert(ys.remove(1usize) == 555)
    assert(ys.swap_remove(0usize) == 999)
    assert(ys.pop().is_some())
    ys.reverse()
    ys.truncate(5usize)
    assert(ys.len() == 5usize)
    ys.shrink()
    assert(ys.capacity() == 5usize)

    // Second-class Slice[T] and SliceMut[T]
    var small = List[i64].new()
    small.push(1)
    small.push(2)
    small.push(3)
    small.push(4)
    assert(sum_slice(small.as_slice()) == 10)
    assert(sum_slice(small[1usize..3usize]) == 5)
    assert(sum_slice(small[..2usize]) == 3)
    assert(sum_slice(small[2usize..]) == 7)

    double_slice(small.as_slice_mut())
    assert(small[0usize] == 2)
    assert(small[3usize] == 8)

    // Array slicing
    let arr: Array[i64, 4] = [10, 20, 30, 40]
    assert(sum_slice(arr[1usize..3usize]) == 50)
}

@test
fn test_string_str_and_bytes() {
    let lit: Str = "  hello world  "
    assert(lit.byte_len() == 15usize)
    assert(lit.trim() == "hello world")
    assert(lit.trim_start() == "hello world  ")
    assert(lit.trim_end() == "  hello world")
    assert(lit.contains("world"))
    assert(lit.find("hello").unwrap() == 2usize)
    assert(!lit.contains("xyz"))

    var s = String.from_str("hello")
    s.push(' ')
    s.push_str("KS")
    assert(s.as_str() == "hello KS")
    assert(s.byte_len() == 8usize)
    assert(s.count_chars() == 8usize)
    assert(s.starts_with("hel"))
    assert(s.ends_with("KS"))
    assert(s[checked 0usize..5usize] == "hello")

    // Multi-byte UTF-8 push & char count
    var u = String.new()
    u.push('A')
    u.push('é')
    u.push('한')
    u.push('🦀')
    assert(u.byte_len() == 10usize)
    assert(u.count_chars() == 4usize)
    assert(u[checked 0usize..1usize] == "A")
    assert(u[checked 1usize..3usize] == "é")

    // Case & repeat & copy
    let up = s.uppercased()
    assert(up.as_str() == "HELLO KS")
    assert(up.lowercased().as_str() == "hello ks")
    assert(String.from_str("ab").repeated(3usize).as_str() == "ababab")

    // Bytes & UTF-8 validation
    let valid_bytes = s.clone().into_bytes()
    assert(valid_bytes.len() == 8usize)
    let ok_s = String.try_from_utf8(move valid_bytes)
    assert(ok_s.is_ok())
    assert(ok_s.unwrap().as_str() == "hello KS")

    var bad = Bytes.new()
    bad.push(0xFFu8)
    bad.push(0xFEu8)
    let err_s = String.try_from_utf8(move bad)
    assert(err_s.is_err())
}

@test
fn test_map_and_set() {
    var m = Map[i64, i64].new()
    assert(m.is_empty())
    for i in 0..100 {
        let prev = m.insert(i, i * 10)
        assert(prev.is_none())
    }
    assert(m.len() == 100usize)
    assert(m.contains_key(50))
    assert(m.get(50).unwrap() == 500)
    assert(!m.contains_key(999))

    // Overwrite returns old value
    assert(m.insert(50, 5050).unwrap() == 500)
    assert(m.get(50).unwrap() == 5050)

    // Remove & tombstone reuse
    assert(m.remove(50).unwrap() == 5050)
    assert(!m.contains_key(50))
    assert(m.len() == 99usize)
    assert(m.insert(50, 777).is_none())
    assert(m.get(50).unwrap() == 777)

    // Deep copy of Map[String, List[i64]]
    var sm = Map[String, List[i64]].new()
    var v1 = List[i64].new()
    v1.push(1)
    v1.push(2)
    let _ = sm.insert(String.from_str("alpha"), move v1)
    let sm2 = sm.clone()
    assert(sm2.get(String.from_str("alpha")).unwrap().len() == 2usize)

    // Set[String]
    var set = Set[String].new()
    assert(set.insert(String.from_str("one")))
    assert(!set.insert(String.from_str("one")))
    assert(set.insert(String.from_str("two")))
    assert(set.len() == 2usize)
    assert(set.contains(String.from_str("one")))
    assert(set.remove(String.from_str("one")))
    assert(!set.contains(String.from_str("one")))
    assert(set.len() == 1usize)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        out.status.success(),
        "ksc test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn sema_rejects_use_after_move_and_conditional_move() {
    let src1 = r#"
fn main() {
    let a = Box.new(1)
    let b = a
    let _ = a.value()
}
"#;
    let err1 = ks_sema::check_module(&ks_syntax::parse(src1).unwrap()).unwrap_err();
    assert_eq!(err1.code, "E0011", "unexpected: {:?}", err1);

    let src2 = r#"
fn f(cond: bool) {
    let a = List[i64].new()
    if cond {
        let _ = a
    }
    let _ = a.len()
}
"#;
    let err2 = ks_sema::check_module(&ks_syntax::parse(src2).unwrap()).unwrap_err();
    assert_eq!(err2.code, "E0011", "unexpected: {:?}", err2);
}

#[test]
fn sema_rejects_double_drop_and_direct_drop_call() {
    let src1 = r#"
type Res { id: i64 }
impl Drop for Res {
    fn drop(inout self) {}
}
fn main() {
    var r = Res(id: 1)
    r.drop()
}
"#;
    let err1 = ks_sema::check_module(&ks_syntax::parse(src1).unwrap()).unwrap_err();
    assert_eq!(err1.code, "E0025", "unexpected: {:?}", err1);

    let src2 = r#"
type Res { id: i64 }
impl Drop for Res {
    fn drop(inout self) {}
}
impl Drop for Res {
    fn drop(inout self) {}
}
"#;
    let err2 = ks_sema::check_module(&ks_syntax::parse(src2).unwrap()).unwrap_err();
    assert_eq!(err2.code, "E0017", "unexpected: {:?}", err2);

    // Calling .clone() on a Drop type that does not implement Clone
    let src3 = r#"
type NoCopy { id: i64 }
impl Drop for NoCopy {
    fn drop(inout self) {}
}
fn main() {
    let a = NoCopy(id: 1)
    let _ = a.clone()
}
"#;
    let err3 = ks_sema::check_module(&ks_syntax::parse(src3).unwrap()).unwrap_err();
    assert_eq!(err3.code, "E0015", "unexpected: {:?}", err3);
}

#[test]
fn sema_rejects_second_class_slice_and_str_escapes() {
    let cases = [
        // Returning a Slice[T] of a local
        r#"
fn bad() -> Slice[i64] {
    let xs = List[i64].filled(2usize, 1)
    xs[..]
}
"#,
        // Returning SliceMut[T]
        r#"
fn bad(s: SliceMut[i64]) -> SliceMut[i64] { s }
"#,
        // Storing Slice[T] in struct field
        r#"
type Holder { s: Slice[i64] }
fn main() { let _ = Holder(s: [1, 2][..]) }
"#,
        // Storing Slice[T] in Option
        r#"
fn bad(s: Slice[i64]) {
    let _: Option[Slice[i64]] = Some(s)
}
"#,
        // Returning a struct that holds a Str of a local
        r#"
type Person { name: Str }
fn bad() -> Person {
    let s = "Ada".to_string()
    Person(name: s.as_str())
}
"#,
    ];
    for (idx, src) in cases.iter().enumerate() {
        let ast = ks_syntax::parse(src).expect("parse");
        let err = ks_sema::check_module(&ast)
            .expect_err(&format!("case {idx} should reject second-class escape"));
        assert_eq!(err.code, "E0024", "case {idx} unexpected: {:?}", err);
    }

    // Mutating through read-only Slice[T]
    let ro_src = r#"
fn bad(s: Slice[i64]) {
    s[0usize] = 42
}
"#;
    let err = ks_sema::check_module(&ks_syntax::parse(ro_src).unwrap()).unwrap_err();
    assert!(
        err.message.contains("read-only"),
        "unexpected error: {:?}",
        err
    );
}

#[test]
fn sema_rejects_invalid_defer_and_user_mem_intrinsics() {
    let bad_defer_ret = r#"
fn bad() -> i64 {
    defer { return 1 }
    0
}
"#;
    let e1 = ks_sema::check_module(&ks_syntax::parse(bad_defer_ret).unwrap()).unwrap_err();
    assert_eq!(e1.code, "E0023", "unexpected: {:?}", e1);

    let bad_errdefer = r#"
fn bad() -> i64 {
    errdefer { BlockingIo.new().println("1") }
    0
}
"#;
    let e2 = ks_sema::check_module(&ks_syntax::parse(bad_errdefer).unwrap()).unwrap_err();
    assert_eq!(e2.code, "E0023", "unexpected: {:?}", e2);

    let bad_intrinsic = r#"
fn main() {
    let _ = __mem_alloc[i64](1usize)
}
"#;
    let e3 = ks_sema::check_module(&ks_syntax::parse(bad_intrinsic).unwrap()).unwrap_err();
    assert_eq!(e3.code, "E0025", "unexpected: {:?}", e3);
}

#[test]
fn utf8_mid_char_slice_aborts() {
    let tmp = std::env::temp_dir().join("ks_stage2_utf8_abort_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("utf8_bad.ks");
    std::fs::write(
        &ks_file,
        r#"
fn main() {
    let s: Str = "한"
    let _ = s[checked 0usize..1usize]
}
"#,
    )
    .unwrap();
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args(["run", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    assert!(
        !out.status.success(),
        "slicing mid-UTF-8 char must abort (panic=abort)"
    );
}

#[test]
fn short_circuit_eval_order_and_skipped_rhs_drop_cleanup() {
    let tmp = std::env::temp_dir().join("ks_stage2_short_circuit_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("short_circuit.ks");
    std::fs::write(
        &ks_file,
        r#"
fn bump_and_true(inout counter: i64) -> bool {
    counter += 1
    true
}

fn bump_and_false(inout counter: i64) -> bool {
    counter += 1
    false
}

@test
fn test_short_circuit_order_and_bounds_guards() {
    var calls = 0
    // `false && rhs` must not evaluate `rhs`
    assert(!(false && bump_and_true(&calls)))
    assert(calls == 0)

    // `true || rhs` must not evaluate `rhs`
    assert(true || bump_and_false(&calls))
    assert(calls == 0)

    // `true && rhs` and `false || rhs` MUST evaluate `rhs`
    assert(true && bump_and_true(&calls))
    assert(calls == 1)
    assert(false || bump_and_true(&calls))
    assert(calls == 2)

    // Bounds-guard idiom: `i < xs.len() && xs[i] == ...` must never OOB-trap
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    let sl = xs.as_slice()
    var i: usize = 0usize
    while i < sl.len() && sl[i] < 100 {
        i += 1usize
    }
    assert(i == 2usize)
    assert(!(i < sl.len() && sl[i] == 99))
}

@test
fn test_short_circuit_skipped_rhs_temporary_drop_and_map_update() {
    // Regression test: temporary `String` returned by `names[2usize]` inside a skipped
    // `&&`/`||` RHS must NOT leak a `DropTemp` cleanup into the outer scope (which
    // previously freed uninitialized stack memory on exit).
    var names = List[String].new()
    names.push(String.from_str("alpha"))
    names.push(String.from_str("beta"))

    let skipped_and = names.len() >= 3usize && names[2usize].as_str() == "gamma"
    assert(!skipped_and)

    let skipped_or = names.len() == 2usize || names[2usize].as_str() == "gamma"
    assert(skipped_or)

    // When RHS IS evaluated, the temporary `String` must be dropped cleanly without leak/crash.
    let taken_and = names.len() >= 2usize && names[1usize].as_str() == "beta"
    assert(taken_and)

    // Also verify new `Map.update` (SwissTable 16-byte SIMD group probing) and `Str.try_from_utf8`
    var counts = Map[u64, u32].new()
    var k: u64 = 0u64
    while k < 100u64 {
        counts.update(k % 25u64, 0u32, fn(c: u32) -> u32 => c + 1u32)
        k += 1u64
    }
    assert(counts.len() == 25usize)
    assert(counts.get(0u64).unwrap() == 4u32)
    assert(counts.get(24u64).unwrap() == 4u32)

    // Verify SWAR zero-copy `Str.try_from_utf8` on both pure-ASCII (>16B) and mixed UTF-8
    let ascii: Str = "0123456789abcdef0123456789abcdef"
    assert(Str.try_from_utf8(ascii.as_bytes()).unwrap() == ascii)
    let mixed: Str = "hello_world_12345678_αβγ_한글_ok"
    assert(Str.try_from_utf8(mixed.as_bytes()).unwrap() == mixed)
    var bad = Bytes.new()
    bad.push(0xFFu8)
    assert(Str.try_from_utf8(bad.as_slice()).is_err())
}
"#,
    )
    .unwrap();
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        out.status.success(),
        "short-circuit regression test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn nested_index_and_field_read_loop_has_no_alloc_or_copy() {
    let dir = std::env::temp_dir().join(format!("ks_nested_idx_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("nested.ks");
    let exe_file = dir.join(if cfg!(windows) { "nested.exe" } else { "nested" });
    std::fs::write(
        &ks_file,
        r#"
type Row {
    weight: u64,
    vals: List[u32],
}

fn sum_nested(buckets: List[List[u32]], rows: List[Row], depth: i64) -> u64 {
    var acc: u64 = 0u64
    for i in 0usize..buckets.len() {
        for j in 0usize..buckets[i].len() {
            acc += buckets[i][checked j].to_u64()
        }
    }
    for i in 0usize..rows.len() {
        acc += rows[i].weight
        for j in 0usize..rows[i].vals.len() {
            acc += rows[i].vals[checked j].to_u64()
        }
    }
    if depth > 1 {
        return acc + sum_nested(buckets, rows, depth - 1) + sum_nested(buckets, rows, depth - 2)
    }
    acc
}

fn main() {
    var buckets = List[List[u32]].new()
    var b0 = List[u32].new()
    b0.push(10u32)
    b0.push(20u32)
    var b1 = List[u32].new()
    b1.push(30u32)
    buckets.push(move b0)
    buckets.push(move b1)

    var rows = List[Row].new()
    var v0 = List[u32].new()
    v0.push(5u32)
    v0.push(7u32)
    rows.push(Row(weight: 100u64, vals: move v0))

    let depth = BlockingIo.new().args().len().wrapping_to_i64()
    let total = sum_nested(buckets, rows, depth)
    assert(total == 172u64)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let build_out = Command::new(ksc)
        .args([
            "build",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --emit-llvm");
    assert!(
        build_out.status.success(),
        "nested index build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    // Extract body of `@sum_nested` from the IR.
    let mut in_fn = false;
    let mut fn_body = String::new();
    for line in ir.lines() {
        if line.starts_with("define ") && line.contains("@sum_nested(") {
            in_fn = true;
        }
        if in_fn {
            fn_body.push_str(line);
            fn_body.push('\n');
            if line == "}" {
                break;
            }
        }
    }
    assert!(
        !fn_body.is_empty(),
        "expected `@sum_nested` definition in IR"
    );
    assert!(
        !fn_body.contains("List__grow")
            && !fn_body.contains("@malloc")
            && !fn_body.contains("@free"),
        "`@sum_nested` must not grow, malloc, or free on nested index/field reads:\n{fn_body}"
    );

    let run_out = Command::new(&exe_file).output().expect("run nested exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "nested index runtime check failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

/// The name that the code of the exported function `name` has: the compiler in KS gives it an alias.
fn inner_name<'a>(ir: &'a str, name: &'a str) -> &'a str {
    let line = ir.lines().find_map(|l| l.strip_prefix(&format!("@{name} = alias ptr, ptr @")));
    line.unwrap_or(name)
}

#[test]
fn stage3_alias_provenance_and_scoped_noalias_ir() {
    let dir = std::env::temp_dir().join(format!("ks_s3_alias_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("alias_ir.ks");
    let exe_file = dir.join(if cfg!(windows) { "alias_ir.exe" } else { "alias_ir" });
    std::fs::write(
        &ks_file,
        r#"
fn axpy_lists(inout y: List[f64], x: List[f64], a: f64, depth: i64) -> f64 {
    let n = y.len()
    assert(n <= x.len())
    for i in 0usize..n {
        y[i] = y[i] + a * x[i]
    }
    if depth > 1 {
        return y[checked 0usize] + axpy_lists(&y, x, a, depth - 1) + axpy_lists(&y, x, a, depth - 2)
    }
    y[checked 0usize]
}

fn slice_axpy(inout y: SliceMut[f64], x: Slice[f64], a: f64, depth: i64) -> f64 {
    let n = y.len()
    assert(n <= x.len())
    for i in 0usize..n {
        y[i] = y[i] + a * x[i]
    }
    if depth > 1 {
        return y[checked 0usize] + slice_axpy(&y, x, a, depth - 1) + slice_axpy(&y, x, a, depth - 2)
    }
    y[checked 0usize]
}

@export("ks_raw_axpy")
fn raw_axpy(y: *f64, x: *f64, n: usize, a: f64) {
    unsafe {
        for i in 0usize..n {
            let yi = y.offset(i.wrapping_to_isize()).read()
            let xi = x.offset(i.wrapping_to_isize()).read()
            y.offset(i.wrapping_to_isize()).write(yi + a * xi)
        }
    }
}

fn main() {
    let n = 64usize + BlockingIo.new().args().len()
    var y = List[f64].with_capacity(n)
    var x = List[f64].with_capacity(n)
    for i in 0usize..n {
        y.push(i.to_f64())
        x.push(2.0)
    }
    let depth = BlockingIo.new().args().len().wrapping_to_i64()
    let r1 = axpy_lists(&y, x, 3.0, depth)
    var ys = y.as_slice_mut()
    let xs = x.as_slice()
    let r2 = slice_axpy(&ys, xs, 1.0, depth)
    assert(r1 == 6.0 && r2 == 8.0)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let build_out = Command::new(ksc)
        .args([
            "build",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --emit-llvm");
    assert!(
        build_out.status.success(),
        "alias_ir build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    let extract_fn = |needle: &str| -> String {
        let mut in_fn = false;
        let mut body = String::new();
        for line in ir.lines() {
            if line.starts_with("define ") && line.contains(needle) {
                in_fn = true;
            }
            if in_fn {
                body.push_str(line);
                body.push('\n');
                if line == "}" {
                    break;
                }
            }
        }
        body
    };

    // 1. Proven-exclusive `axpy_lists`: has `noalias` params, `!alias.scope` / `!noalias`,
    //    ZERO `inttoptr`, and ZERO runtime `vector.memcheck`!
    let axpy = extract_fn("@axpy_lists(");
    assert!(!axpy.is_empty(), "expected `@axpy_lists` in IR");
    let axpy_sig = axpy.lines().next().unwrap();
    assert!(
        axpy_sig.matches("noalias").count() >= 2,
        "expected `noalias` on both List params of `@axpy_lists`, got:\n{axpy_sig}"
    );
    assert!(
        !axpy.contains("inttoptr"),
        "`@axpy_lists` must preserve pointer provenance (no `inttoptr`):\n{axpy}"
    );
    assert!(
        axpy.contains("!alias.scope") && axpy.contains("!noalias"),
        "expected `!alias.scope` and `!noalias` metadata in `@axpy_lists`:\n{axpy}"
    );
    assert!(
        !axpy.contains("vector.memcheck"),
        "proven-exclusive `@axpy_lists` should not need runtime `vector.memcheck`:\n{axpy}"
    );

    // 2. Non-exclusive `slice_axpy`: must NOT carry `noalias` on slice params or `!alias.scope`.
    let sl = extract_fn("@slice_axpy(");
    assert!(!sl.is_empty(), "expected `@slice_axpy` in IR");
    let sl_sig = sl.lines().next().unwrap();
    assert!(
        !sl_sig.contains("noalias"),
        "borrowed `SliceMut`/`Slice` params must NOT carry `noalias`: {sl_sig}"
    );
    assert!(
        !sl.contains("!alias.scope"),
        "`@slice_axpy` must NOT carry `!alias.scope` metadata:\n{sl}"
    );

    // 3. Exported raw-pointer `ks_raw_axpy`: must NOT carry `noalias` on params and MUST
    //    emit a runtime `vector.memcheck` (proving no static exclusivity was assumed).
    let raw = extract_fn(&format!("@{}(", inner_name(&ir, "ks_raw_axpy")));
    assert!(!raw.is_empty(), "expected `@ks_raw_axpy` in IR");
    let raw_sig = raw.lines().next().unwrap();
    assert!(
        !raw_sig.contains("noalias"),
        "raw-pointer `@export` fn must NOT carry `noalias`: {raw_sig}"
    );
    assert!(
        raw.contains("vector.memcheck"),
        "raw-pointer `@export` fn must require runtime `vector.memcheck`:\n{raw}"
    );

    let run_out = Command::new(&exe_file).output().expect("run alias_ir");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "alias_ir runtime check failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn stage3_struct_list_fields_alias_metadata_ir() {
    let dir = std::env::temp_dir().join(format!("ks_s3_struct_alias_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("struct_alias.ks");
    let exe_file = dir.join(if cfg!(windows) {
        "struct_alias.exe"
    } else {
        "struct_alias"
    });
    std::fs::write(
        &ks_file,
        r#"
type Cell {
    x: List[f64],
    y: List[f64],
    vx: List[f64],
    vy: List[f64],
    ax: List[f64],
    ay: List[f64],
}

fn step_cell(inout c: Cell, dt: f64, depth: i64) -> f64 {
    let half_dt2 = 0.5 * dt * dt
    let n = c.x.len()
    if n == 0usize {
        return 0.0
    }
    assert(c.y.len() == n && c.vx.len() == n && c.vy.len() == n && c.ax.len() == n && c.ay.len() == n)
    for i in 0usize..n {
        c.x[i] = c.x[i] + dt * c.vx[i] + half_dt2 * c.ax[i]
        c.y[i] = c.y[i] + dt * c.vy[i] + half_dt2 * c.ay[i]
        c.vx[i] = c.vx[i] + dt * c.ax[i]
        c.vy[i] = c.vy[i] + dt * c.ay[i]
    }
    if depth > 1 {
        return c.x[0usize] + step_cell(&c, dt, depth - 1) + step_cell(&c, dt, depth - 2)
    }
    c.x[0usize]
}

fn main() {
    let n = 32usize + BlockingIo.new().args().len()
    var x = List[f64].with_capacity(n)
    var y = List[f64].with_capacity(n)
    var vx = List[f64].with_capacity(n)
    var vy = List[f64].with_capacity(n)
    var ax = List[f64].with_capacity(n)
    var ay = List[f64].with_capacity(n)
    for i in 0usize..n {
        x.push(0.0)
        y.push(0.0)
        vx.push(1.0)
        vy.push(2.0)
        ax.push(0.5)
        ay.push(-0.5)
    }
    var cell = Cell(x: move x, y: move y, vx: move vx, vy: move vy, ax: move ax, ay: move ay)
    let depth = BlockingIo.new().args().len().wrapping_to_i64()
    let out = step_cell(&cell, 0.1, depth)
    assert(out > 0.0)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let build_out = Command::new(ksc)
        .args([
            "build",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --emit-llvm");
    assert!(
        build_out.status.success(),
        "struct_alias build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );
    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    let mut in_fn = false;
    let mut body = String::new();
    for line in ir.lines() {
        if line.starts_with("define ") && line.contains("@step_cell(") {
            in_fn = true;
        }
        if in_fn {
            body.push_str(line);
            body.push('\n');
            if line == "}" {
                break;
            }
        }
    }
    assert!(!body.is_empty(), "expected `@step_cell` in IR");
    let sig = body.lines().next().unwrap();
    assert!(
        sig.contains("noalias"),
        "expected `noalias` on `inout Cell` param: {sig}"
    );
    assert!(
        body.contains("!alias.scope") && body.contains("!noalias"),
        "expected `!alias.scope` and `!noalias` on `List` fields of `inout Cell`:\n{body}"
    );
    assert!(
        !body.contains("vector.memcheck"),
        "proven-exclusive `List` fields in `@step_cell` must NOT emit `vector.memcheck`:\n{body}"
    );
    assert!(
        ["<2 x double>", "<4 x double>", "<8 x double>", "<16 x double>"]
            .iter()
            .any(|v| body.contains(v)),
        "expected vectorized `double` ops (`<2|4|8|16 x double>`) in `@step_cell`:\n{body}"
    );

    let run_out = Command::new(&exe_file).output().expect("run struct_alias");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "struct_alias runtime check failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn map_update_and_insert_probe_first_regressions() {
    let dir = std::env::temp_dir().join(format!("ks_map_probe_first_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("map_probe_first.ks");
    std::fs::write(
        &ks_file,
        r#"
@test
fn test_map_update_probe_first() {
    // 1. update and insert on empty maps (cap == 0)
    var empty = Map[i64, i64].new()
    assert(empty.capacity() == 0usize)
    empty.update(7, 10, fn(v: i64) -> i64 => v + 5)
    assert(empty.len() == 1usize)
    assert(empty.capacity() == 16usize)
    assert(empty.get(7).unwrap() == 15)

    var empty2 = Map[i64, i64].new()
    assert(empty2.insert(42, 99).is_none())
    assert(empty2.len() == 1usize)
    assert(empty2.get(42).unwrap() == 99)

    // 2. Fill to exact 7/8 threshold (14 of 16), verify hits do not grow,
    //    then trigger a grow on a miss and verify all old + new entries.
    var m = Map[i64, i64].new()
    var k: i64 = 0
    while k < 14 {
        m.update(k, 0, fn(v: i64) -> i64 => v + 10)
        k += 1
    }
    assert(m.len() == 14usize)
    assert(m.capacity() == 16usize)

    // Repeated hits at 7/8 load must not trigger a grow.
    var r: i64 = 0
    while r < 20 {
        var h: i64 = 0
        while h < 14 {
            m.update(h, 0, fn(v: i64) -> i64 => v + 1)
            h += 1
        }
        r += 1
    }
    assert(m.capacity() == 16usize)
    assert(m.len() == 14usize)
    assert(m.get(0).unwrap() == 30)
    assert(m.get(13).unwrap() == 30)

    // 3. Reuse a tombstone after remove at 7/8 load without growing.
    let removed = m.remove(5)
    assert(removed.unwrap() == 30)
    assert(m.len() == 13usize)
    m.update(5, 0, fn(v: i64) -> i64 => v + 77)
    assert(m.len() == 14usize)
    assert(m.capacity() == 16usize)
    assert(m.get(5).unwrap() == 77)

    // 4. Miss into an EMPTY slot past 7/8 triggers grow and preserves all keys/values.
    var g: i64 = 14
    while g < 40 {
        m.update(g, g * 2, fn(v: i64) -> i64 => v + 1)
        g += 1
    }
    assert(m.len() == 40usize)
    assert(m.capacity() >= 64usize)
    var check: i64 = 0
    while check < 14 {
        let expected = if check == 5 { 77 } else { 30 }
        assert(m.get(check).unwrap() == expected)
        check += 1
    }
    while check < 40 {
        assert(m.get(check).unwrap() == check * 2 + 1)
        check += 1
    }

    // 5. Set.insert delegates to Map.insert: empty, repeated hit, and grow.
    var s = Set[i64].new()
    var i: i64 = 0
    while i < 20 {
        assert(s.insert(i))
        assert(!s.insert(i))
        i += 1
    }
    assert(s.len() == 20usize)
    assert(s.contains(0) && s.contains(19))
}
"#,
    )
    .unwrap();
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "map probe-first regression test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
