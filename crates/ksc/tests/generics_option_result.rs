use std::process::Command;

#[test]
fn ksc_test_generics_option_result_try_and_tuples() {
    let tmp = std::env::temp_dir().join("ks_stage1_generics_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("generics.ks");
    std::fs::write(
        &ks_file,
        r#"
type Boxed[T] { val: T }

impl[T] Boxed[T] {
    fn new(v: T) -> Boxed[T] {
        Boxed(val: v)
    }
    fn get(self) -> T {
        self.val
    }
    fn set(inout self, v: T) {
        self.val = v;
    }
    fn into_inner(sink self) -> T {
        self.val
    }
}

type Pair[A, B] { first: A, second: B }

enum Either[L, R] {
    Left(L),
    Right(R),
}

fn id[T](x: T) -> T {
    x
}

fn swap[A, B](p: (A, B)) -> (B, A) {
    let (a, b) = p;
    (b, a)
}

fn safe_div(a: i64, b: i64) -> Option[i64] {
    if b == 0 {
        None
    } else {
        Some(a / b)
    }
}

fn div_then_add(a: i64, b: i64, c: i64) -> Option[i64] {
    let q = safe_div(a, b)?;
    Some(q + c)
}

fn checked_sub(a: i64, b: i64) -> Result[i64, i64] {
    if b > a {
        Err(b - a)
    } else {
        Ok(a - b)
    }
}

fn sub_chain(a: i64, b: i64, c: i64) -> Result[i64, i64] {
    let x = checked_sub(a, b)?;
    let y = checked_sub(x, c)?;
    Ok(y * 2)
}

fn check_positive(n: i64) -> Result[(), i64] {
    if n < 0 {
        Err(-n)
    } else {
        Ok(())
    }
}

fn validate_and_double(n: i64) -> Result[i64, i64] {
    check_positive(n)?;
    Ok(n * 2)
}

@test
fn test_generic_fn_struct_enum() {
    assert(id(42) == 42);
    assert(id[i64](99) == 99);
    assert(id(true));

    let mut b = Boxed[i64].new(10);
    assert(b.get() == 10);
    b.set(25);
    assert(b.get() == 25);
    let inner = b.into_inner();
    assert(inner == 25);

    let p = Pair(first: 7, second: true);
    assert(p.first == 7);
    assert(p.second);

    let e1: Either[i64, bool] = Either.Left(123);
    let e2 = Either[i64, bool].Right(true);
    let v1 = match e1 {
        Either.Left(n) => n,
        Either.Right(_) => 0,
    };
    let v2 = match e2 {
        Either.Left(_) => 0,
        Either.Right(flag) => if flag { 1 } else { 2 },
    };
    assert(v1 == 123);
    assert(v2 == 1)
}

@test
fn test_option_result_prelude_and_try() {
    let some_v: Option[i64] = Some(15);
    let none_v: Option[i64] = None;
    assert(some_v.is_some());
    assert(!some_v.is_none());
    assert(none_v.is_none());
    assert(some_v.unwrap() == 15);
    assert(none_v.unwrap_or(99) == 99);

    assert(div_then_add(20, 4, 3).unwrap() == 8);
    assert(div_then_add(20, 0, 3).is_none());

    let ok_r: Result[i64, i64] = Ok(50);
    let err_r: Result[i64, i64] = Err(7);
    assert(ok_r.is_ok());
    assert(err_r.is_err());
    assert(ok_r.unwrap() == 50);
    assert(err_r.unwrap_or(11) == 11);
    assert(ok_r.ok().unwrap() == 50);
    assert(err_r.err().unwrap() == 7);

    assert(sub_chain(10, 3, 2).unwrap() == 10);
    let bad = sub_chain(10, 12, 1);
    assert(bad.is_err());
    assert(bad.err().unwrap() == 2);

    assert(validate_and_double(6).unwrap() == 12);
    assert(validate_and_double(-4).err().unwrap() == 4)
}

@test
fn test_tuples() {
    let mut t: (i64, bool) = (10, false);
    assert(t.0 == 10);
    assert(!t.1);
    t.0 = 42;
    t.1 = true;
    assert(t.0 == 42);
    assert(t.1);

    let (x, y) = swap((100, 200));
    assert(x == 200);
    assert(y == 100);

    let score = match (1, 5) {
        (0, n) => n,
        (1, n) => n * 10,
        (_, _) => -1,
    };
    assert(score == 50)
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        out.status.success(),
        "ksc test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("test test_generic_fn_struct_enum ... ok"));
    assert!(stdout.contains("test test_option_result_prelude_and_try ... ok"));
    assert!(stdout.contains("test test_tuples ... ok"));
    assert!(stdout.contains("3 passed; 0 failed"));
}

#[test]
fn sema_rejects_try_mismatched_return_type() {
    let src = r#"
fn bad_opt(x: Option[i64]) -> i64 {
    x?
}
"#;
    let err = ks_sema::check_module(&ks_syntax::parse(src).unwrap())
        .expect_err("should reject `?` on Option in i64 function");
    assert!(
        err.message.contains("Option"),
        "unexpected error: {}",
        err.message
    );

    let err_mismatch = r#"
fn bad_res(x: Result[i64, i64]) -> Result[i64, bool] {
    let v = x?;
    Ok(v)
}
"#;
    let err2 = ks_sema::check_module(&ks_syntax::parse(err_mismatch).unwrap())
        .expect_err("should reject `?` with mismatched Result error type");
    assert!(
        err2.message.contains("error type mismatch"),
        "unexpected error: {}",
        err2.message
    );
}
