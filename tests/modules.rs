use std::process::Command;

#[path = "support/check.rs"]
mod support;

#[test]
fn pado_multifile_modules_build_run_and_test() {
    let tmp = std::env::temp_dir().join("pado_stage1_modules_ok");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("geo")).unwrap();

    std::fs::write(
        tmp.join("math.pa"),
        r#"
fn helper(x: i64) -> i64 {
    x * 2
}

pub fn add_doubled(a: i64, b: i64) -> i64 {
    helper(a) + helper(b)
}

pub type Vec2 { pub x: i64, pub y: i64 }

impl Vec2 {
    pub fn dot(self, other: Vec2) -> i64 {
        self.x * other.x + self.y * other.y
    }
    fn internal(self) -> i64 {
        self.x
    }
}

impl Add for Vec2 {
    fn add(self, rhs: Self) -> Self {
        Vec2(x: self.x + rhs.x, y: self.y + rhs.y)
    }
}
"#,
    )
    .unwrap();

    std::fs::write(
        tmp.join("geo").join("shapes.pa"),
        r#"
pub enum Shape {
    Circle(r: i64),
    Empty,
}

pub fn area_approx(s: Shape) -> i64 {
    match s {
        Shape.Circle(r) => 3 * r * r,
        Shape.Empty => 0,
    }
}
"#,
    )
    .unwrap();

    let main_pado = tmp.join("main.pa");
    std::fs::write(
        &main_pado,
        r#"
use math
use math.Vec2
use geo.shapes

fn helper(x: i64) -> i64 {
    x + 100
}

@test
fn test_cross_module_calls_types_and_traits() {
    assert(helper(5) == 105)
    assert(math.add_doubled(3, 4) == 14)

    let a = math.Vec2(x: 1, y: 2)
    let b = Vec2(x: 3, y: 4)
    let c = a + b
    assert(c.dot(Vec2(x: 1, y: 1)) == 10)

    let s = shapes.Shape.Circle(r: 4)
    let e = shapes.Shape.Empty
    assert(shapes.area_approx(s) == 48)
    let tag = match s {
        shapes.Shape.Circle(r) => r,
        shapes.Shape.Empty => 0,
    }
    assert(tag == 4)
    assert(shapes.area_approx(e) == 0)
}

fn main() {
    BlockingIo.new().println(f"{math.add_doubled(10, 11)}".to_string().as_str())
}
"#,
    )
    .unwrap();

    let test_out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["test", main_pado.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        test_out.status.success(),
        "pado test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&test_out.stdout),
        String::from_utf8_lossy(&test_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&test_out.stdout);
    assert!(stdout.contains("test test_cross_module_calls_types_and_traits ... ok"));
    assert!(stdout.contains("1 passed; 0 failed"));

    let run_out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", main_pado.to_str().unwrap()])
        .output()
        .expect("run pado run");
    assert!(
        run_out.status.success(),
        "pado run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_out.stdout), "42\n");
}

#[test]
fn sema_rejects_missing_and_private_module_items() {
    let tmp = std::env::temp_dir().join("pado_stage1_modules_err");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    std::fs::write(
        tmp.join("libmod.pa"),
        r#"
fn secret() -> i64 { 1 }
type Hidden { x: i64 }
pub type Public { x: i64 }
impl Public {
    fn priv_method(self) -> i64 { self.x }
}
"#,
    )
    .unwrap();

    // 1. Missing module
    let missing_mod = tmp.join("missing_mod.pa");
    std::fs::write(&missing_mod, "use nope\nfn main() {}\n").unwrap();
    let err = support::check_file(&missing_mod, false).expect_err("should fail missing module");
    assert!(
        err.message.contains("cannot find module `nope`"),
        "unexpected error: {}",
        err.message
    );

    // 2. Private function call via module qualifier
    let priv_fn = tmp.join("priv_fn.pa");
    std::fs::write(&priv_fn, "use libmod\nfn main() { let _ = libmod.secret() }\n").unwrap();
    let err = support::check_file(&priv_fn, false).expect_err("should reject private fn");
    assert!(
        err.message.contains("is private"),
        "unexpected error: {}",
        err.message
    );

    // 3. Private type import via `use libmod.Hidden`
    let priv_type = tmp.join("priv_type.pa");
    std::fs::write(&priv_type, "use libmod.Hidden\nfn main() {}\n").unwrap();
    let err = support::check_file(&priv_type, false).expect_err("should reject private type import");
    assert!(
        err.message.contains("is private"),
        "unexpected error: {}",
        err.message
    );

    // 4. Private method on public type
    let priv_method = tmp.join("priv_method.pa");
    std::fs::write(
        &priv_method,
        "use libmod.Public\nfn main() { let p = Public(x: 1)\n let _ = p.priv_method() }\n",
    )
    .unwrap();
    let err = support::check_file(&priv_method, false).expect_err("should reject private method");
    assert!(
        err.message.contains("is private"),
        "unexpected error: {}",
        err.message
    );

    // 5. Missing item in module
    let missing_item = tmp.join("missing_item.pa");
    std::fs::write(&missing_item, "use libmod.does_not_exist\nfn main() {}\n").unwrap();
    let err = support::check_file(&missing_item, false).expect_err("should reject missing item");
    assert!(
        err.message.contains("no item `does_not_exist`"),
        "unexpected error: {}",
        err.message
    );
}
