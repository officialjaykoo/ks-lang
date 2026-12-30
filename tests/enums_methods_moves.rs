use std::process::Command;

#[test]
fn sema_rejects_non_exhaustive_enum_match() {
    let src = "\
enum Shape {
    Circle(r: f64),
    Rect(w: f64, h: f64),
    Empty,
}
fn area(s: Shape) -> f64 {
    match s {
        Shape.Circle(r) => 3.0 * r * r,
        Shape.Empty => 0.0,
    }
}
";
    let ast = ks_syntax::parse(src).expect("parse");
    let err = ks_sema::check_module(&ast).expect_err("should reject missing Rect");
    assert!(
        err.message.contains("non-exhaustive") && err.message.contains("Rect"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sema_rejects_use_after_move_sink_param() {
    let src = "\
type Boxed { v: i64 }
fn consume(move b: Boxed) -> i64 { b.v }
fn main() {
    let b = Boxed(v: 42)
    let x = consume(move b)
    assert(x + b.v == 84)
}
";
    let ast = ks_syntax::parse(src).expect("parse");
    let err = ks_sema::check_module(&ast).expect_err("should reject use after move");
    assert!(
        err.message.contains("moved"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sema_rejects_use_after_sink_self() {
    let src = "\
type Token { id: i64 }
impl Token {
    fn into_id(move self) -> i64 { self.id }
}
fn main() {
    let t = Token(id: 7)
    let x = t.into_id()
    assert(x + t.id == 14)
}
";
    let ast = ks_syntax::parse(src).expect("parse");
    let err = ks_sema::check_module(&ast).expect_err("should reject use after sink self");
    assert!(
        err.message.contains("moved"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sema_rejects_mutating_method_on_immutable_let() {
    let src = "\
type Counter { n: i64 }
impl Counter {
    fn inc(inout self) { self.n += 1 }
}
fn main() {
    let c = Counter(n: 0)
    c.inc()
}
";
    let ast = ks_syntax::parse(src).expect("parse");
    let err = ks_sema::check_module(&ast).expect_err("should reject inout self on let");
    assert!(
        err.message.contains("immutable"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn ksc_test_runs_enum_match_impl_and_move_copy() {
    let tmp = std::env::temp_dir().join("ks_stage1_features_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("features.ks");
    std::fs::write(
        &ks_file,
        "\
@derive(Copy)
type Point { x: i64, y: i64 }

impl Point {
    fn new(x: i64, y: i64) -> Point {
        Point(x: x, y: y)
    }
    fn sum(self) -> i64 {
        self.x + self.y
    }
    fn translate(inout self, dx: i64, dy: i64) {
        self.x += dx
        self.y += dy
    }
    fn into_sum(move self) -> i64 {
        self.x + self.y
    }
}

enum Shape {
    Circle(r: i64),
    Rect(w: i64, h: i64),
    Empty,
}

fn measure(s: Shape) -> i64 {
    match s {
        Shape.Circle(r) => r * r,
        Shape.Rect(w, h) => w * h,
        Shape.Empty => 0,
    }
}

fn take_point(move p: Point) -> i64 {
    p.sum()
}

@test
fn test_enum_and_match() {
    let c = Shape.Circle(r: 5)
    let r = Shape.Rect(w: 3, h: 4)
    let e = Shape.Empty
    assert(measure(c) == 25)
    assert(measure(r) == 12)
    assert(measure(e) == 0)
}

@test
fn test_impl_methods_and_moves() {
    var p = Point.new(2, 3)
    p.translate(4, 5)
    assert(p.sum() == 14)

    // Explicit copy keeps p alive
    let copied_sum = take_point(p.clone())
    assert(copied_sum == 14)
    assert(p.sum() == 14)

    // Move consumes p, then reinit restores var p
    let s1 = p.into_sum()
    assert(s1 == 14)
    p = Point.new(10, 20)
    assert(p.sum() == 30)
}
",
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
    assert!(stdout.contains("test test_enum_and_match ... ok"));
    assert!(stdout.contains("test test_impl_methods_and_moves ... ok"));
    assert!(stdout.contains("2 passed; 0 failed"));
}

#[test]
fn ksc_run_executes_with_args() {
    let tmp = std::env::temp_dir().join("ks_stage1_run_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("echo_arg.ks");
    std::fs::write(
        &ks_file,
        "\
fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let x = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(0) } else { 0 }
    io.println(f\"{x * 2}\".to_string().as_str())
}
",
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["run", ks_file.to_str().unwrap(), "--", "21"])
        .output()
        .expect("run ksc run");
    assert!(
        out.status.success(),
        "ksc run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "42\n");
}

#[test]
fn sema_rejects_unqualified_user_enum_variant() {
    let expr_src = "\
enum Shape { Circle(r: i64), Empty }
fn main() {
    let _c = Circle(r: 5)
}
";
    let err = ks_sema::check_module(&ks_syntax::parse(expr_src).unwrap())
        .expect_err("should reject unqualified Circle");
    assert!(
        err.message.contains("Shape.Circle"),
        "expected qualified suggestion, got: {}",
        err.message
    );

    let pat_src = "\
enum Shape { Circle(r: i64), Empty }
fn f(s: Shape) -> i64 {
    match s {
        Circle(r) => r,
        Shape.Empty => 0,
    }
}
";
    let err = ks_sema::check_module(&ks_syntax::parse(pat_src).unwrap())
        .expect_err("should reject unqualified pattern Circle");
    assert!(
        err.message.contains("Shape.Circle"),
        "expected qualified suggestion, got: {}",
        err.message
    );
}
