use std::process::Command;

#[test]
fn ksc_multifile_modules_build_run_and_test() {
    let tmp = std::env::temp_dir().join("ks_stage1_modules_ok");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("geo")).unwrap();

    std::fs::write(
        tmp.join("math.ks"),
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
        tmp.join("geo").join("shapes.ks"),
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

    let main_ks = tmp.join("main.ks");
    std::fs::write(
        &main_ks,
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

    let test_out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["test", main_ks.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        test_out.status.success(),
        "ksc test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&test_out.stdout),
        String::from_utf8_lossy(&test_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&test_out.stdout);
    assert!(stdout.contains("test test_cross_module_calls_types_and_traits ... ok"));
    assert!(stdout.contains("1 passed; 0 failed"));

    let run_out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["run", main_ks.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    assert!(
        run_out.status.success(),
        "ksc run failed: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_out.stdout), "42\n");
}

#[test]
fn sema_rejects_missing_and_private_module_items() {
    let tmp = std::env::temp_dir().join("ks_stage1_modules_err");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    std::fs::write(
        tmp.join("libmod.ks"),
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
    let missing_mod = tmp.join("missing_mod.ks");
    std::fs::write(&missing_mod, "use nope\nfn main() {}\n").unwrap();
    let err = ks_sema::load_program(&missing_mod).err().expect("should fail missing module").remove(0);
    assert!(
        err.message.contains("cannot find module `nope`"),
        "unexpected error: {}",
        err.message
    );

    // 2. Private function call via module qualifier
    let priv_fn = tmp.join("priv_fn.ks");
    std::fs::write(&priv_fn, "use libmod\nfn main() { let _ = libmod.secret() }\n").unwrap();
    let (mods, _) = ks_sema::into_source_modules(ks_sema::load_program(&priv_fn).unwrap());
    let err = ks_sema::check_modules(&mods).expect_err("should reject private fn").errors.remove(0);
    assert!(
        err.message.contains("is private"),
        "unexpected error: {}",
        err.message
    );

    // 3. Private type import via `use libmod.Hidden`
    let priv_type = tmp.join("priv_type.ks");
    std::fs::write(&priv_type, "use libmod.Hidden\nfn main() {}\n").unwrap();
    let (mods, _) = ks_sema::into_source_modules(ks_sema::load_program(&priv_type).unwrap());
    let err = ks_sema::check_modules(&mods).expect_err("should reject private type import").errors.remove(0);
    assert!(
        err.message.contains("is private"),
        "unexpected error: {}",
        err.message
    );

    // 4. Private method on public type
    let priv_method = tmp.join("priv_method.ks");
    std::fs::write(
        &priv_method,
        "use libmod.Public\nfn main() { let p = Public(x: 1)\n let _ = p.priv_method() }\n",
    )
    .unwrap();
    let (mods, _) = ks_sema::into_source_modules(ks_sema::load_program(&priv_method).unwrap());
    let err = ks_sema::check_modules(&mods).expect_err("should reject private method").errors.remove(0);
    assert!(
        err.message.contains("is private"),
        "unexpected error: {}",
        err.message
    );

    // 5. Missing item in module
    let missing_item = tmp.join("missing_item.ks");
    std::fs::write(&missing_item, "use libmod.does_not_exist\nfn main() {}\n").unwrap();
    let (mods, _) = ks_sema::into_source_modules(ks_sema::load_program(&missing_item).unwrap());
    let err = ks_sema::check_modules(&mods).expect_err("should reject missing item").errors.remove(0);
    assert!(
        err.message.contains("no item `does_not_exist`"),
        "unexpected error: {}",
        err.message
    );
}
