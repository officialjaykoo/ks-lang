use std::process::Command;

#[test]
fn pado_test_with_mir_executes_drops_moves_partial_moves_defer_and_errdefer() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_mir_s3_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(
        &src_path,
        r#"
type PairBox {
    a: Box[i64],
    b: Box[i64],
}

fn read_box(b: Box[i64]) -> i64 {
    b.value()
}

fn take_box(move b: Box[i64]) -> i64 {
    b.value()
}

fn conditional_move(flag: bool) -> i64 {
    let b = Box.new(77)
    var out: i64 = 0
    if flag {
        out = take_box(move b)
    } else {
        out = read_box(b)
    }
    out
}

fn partial_move_and_overwrite() -> i64 {
    var p = PairBox(a: Box.new(10), b: Box.new(20))
    let moved_a = p.a
    let v1 = moved_a.value() + p.b.value()
    // Overwrite partially moved struct: must drop live `p.b` and skip already-moved `p.a`.
    p = PairBox(a: Box.new(30), b: Box.new(40))
    let v2 = p.a.value() + p.b.value()
    v1 + v2
}

fn defer_order(inout log: i64) {
    defer {
        log = log * 10 + 1
    }
    defer {
        log = log * 10 + 2
    }
    log = log * 10 + 9
}

fn may_fail(fail: bool) -> Result[Box[i64], i64] {
    if fail {
        return Err(99)
    }
    Ok(Box.new(55))
}

fn errdefer_test(fail: bool, inout log: i64) -> Result[i64, i64] {
    let _owned = Box.new(1)
    defer {
        log = log * 10 + 1
    }
    errdefer {
        log = log * 10 + 2
    }
    let b = may_fail(fail)?
    Ok(b.value())
}

fn match_move_option(move opt: Option[Box[i64]]) -> i64 {
    match opt {
        Some(b) => b.value()
        None => -1
    }
}

@test
fn test_mir3_box_borrow_sink_and_conditional_move() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    assert(read_box(Box.new(11)) == 11)
    assert(take_box(Box.new(22)) == 22)
    assert(conditional_move(true) == 77)
    assert(conditional_move(false) == 77)
    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir3_partial_move_and_overwrite() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    assert(partial_move_and_overwrite() == 100)
    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir3_defer_order() {
    var dlog: i64 = 0
    defer_order(&dlog)
    assert(dlog == 921)
}

@test
fn test_mir3_errdefer_ok_and_err() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    var ok_log: i64 = 0
    let r_ok = errdefer_test(false, &ok_log)
    let v_ok = match r_ok {
        Ok(v) => v
        Err(_) => -1
    }
    assert(v_ok == 55)
    assert(ok_log == 1)

    var err_log: i64 = 0
    let r_err = errdefer_test(true, &err_log)
    let v_err = match r_err {
        Ok(_) => -1
        Err(e) => e
    }
    assert(v_err == 99)
    assert(err_log == 21)

    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir3_match_move_option() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    assert(match_move_option(Some(Box.new(88))) == 88)
    assert(match_move_option(None) == -1)
    let rval = match Some(Box.new(44)) {
        Some(b) => b.value()
        None => -1
    }
    assert(rval == 44)
    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#,
    )
    .unwrap();

    // Verify all user functions lower to MIR.
    let chk = Command::new(pado)
        .args(["check", src_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run pado check --emit-mir");
    let chk_out = String::from_utf8_lossy(&chk.stdout);
    let chk_err = String::from_utf8_lossy(&chk.stderr);
    assert!(
        chk.status.success(),
        "pado check --emit-mir failed\nstdout:\n{chk_out}\nstderr:\n{chk_err}"
    );
    for fname in [
        "read_box",
        "take_box",
        "conditional_move",
        "partial_move_and_overwrite",
        "defer_order",
        "may_fail",
        "errdefer_test",
        "match_move_option",
        "test_mir3_box_borrow_sink_and_conditional_move",
        "test_mir3_partial_move_and_overwrite",
        "test_mir3_defer_order",
        "test_mir3_errdefer_ok_and_err",
        "test_mir3_match_move_option",
    ] {
        assert!(
            chk_out.contains(&format!("fn {fname}(")),
            "expected `{fname}` to lower to MIR:\n{chk_out}"
        );
    }

    // Compile and run via `--mir`.
    let out = Command::new(pado)
        .args(["test", "--mir", src_path.to_str().unwrap()])
        .output()
        .expect("run pado test --mir");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        out.status.success(),
        "pado test --mir failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
