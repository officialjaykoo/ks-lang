//! Regression tests for Chunk 6 code review:
//! generics, traits, and `comptime`.

use std::path::PathBuf;
use std::process::Command;

fn expect_compile_err(tag: &str, src: &str, needle: &str) {
    let ast = ks_syntax::parse(src).unwrap_or_else(|e| panic!("parse {tag}: {e:?}"));
    let err = ks_sema::check_module(&ast)
        .expect_err(&format!("expected compile error for `{tag}`, but sema succeeded"));
    assert!(
        err.message.contains(needle) || err.code == needle,
        "{tag}: expected error containing `{needle}`, got [{}] {}",
        err.code,
        err.message
    );
}

fn run_ok(tag: &str, src: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_gtc_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args([
            "build",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build");
    assert!(
        build.status.success(),
        "ksc build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let out = Command::new(&exe_file).output().expect("run binary");
    assert!(
        out.status.success(),
        "{tag} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn conditional_trait_impl_bounds_enforced() {
    // `List[NoCopy]` must NOT satisfy `T: Copyable` because `NoCopy` does not implement `Copyable`.
    expect_compile_err(
        "list_nocopy_not_copyable",
        r#"
type NoCopy {
    xs: List[i64],
}

fn dup[T: Copyable](x: T) -> T {
    x.copy()
}

fn main() {
    let ys = List[NoCopy].new()
    let _ = dup(ys)
}
"#,
        "does not implement trait `Copyable`",
    );

    // `Wrap[NoOrd]` must NOT satisfy `T: Ord` when `impl[T: Ord] Ord for Wrap[T]`.
    expect_compile_err(
        "wrap_noord_not_ord",
        r#"
type NoOrd {
    v: i64,
}

type Wrap[T] {
    inner: T,
}

impl[T: Ord] Ord for Wrap[T] {
    fn lt(self, rhs: Wrap[T]) -> bool {
        self.inner < rhs.inner
    }
}

fn check_ord[T: Ord](a: T, b: T) -> bool {
    a < b
}

fn main() {
    let a = Wrap[NoOrd](inner: NoOrd(v: 1))
    let b = Wrap[NoOrd](inner: NoOrd(v: 2))
    let _ = check_ord(a, b)
}
"#,
        "does not implement trait `Ord`",
    );
}

#[test]
fn ambiguous_trait_method_is_rejected() {
    expect_compile_err(
        "ambiguous_trait_method",
        r#"
trait Alpha {
    fn ping(self) -> i64
}

trait Beta {
    fn ping(self) -> i64
}

type S {
    x: i64,
}

impl Alpha for S {
    fn ping(self) -> i64 {
        self.x + 1
    }
}

impl Beta for S {
    fn ping(self) -> i64 {
        self.x + 2
    }
}

fn main() {
    let s = S(x: 10)
    let _ = s.ping()
}
"#,
        "ambiguous trait method",
    );
}

#[test]
fn comptime_i128_try_cast_f32_precision_and_array_mangling() {
    let src = r#"
comptime let F32_TINY_SUM: f32 = 1.0 + 0.00000001
comptime let F32_THIRD: f32 = 1.0 / 3.0

comptime {
    let a: u128 = 100u128
    let ok = a.try_to_i128()
    assert(ok.is_some())
    assert(ok.unwrap() == 100i128)

    let max_u128: u128 = 0u128 - 1u128
    assert(max_u128.try_to_i128().is_none())
    let one_c: f32 = 1.0
    assert(F32_TINY_SUM == one_c)
}

fn sum_with_arr(comptime arr: Array[i64, 2], x: i64) -> i64 {
    let a = arr
    a[0usize] + a[1usize] + x
}

fn main() {
    // f32 comptime arithmetic must match runtime f32 rounding
    let one: f32 = 1.0
    let three: f32 = 3.0
    assert(F32_THIRD == one / three)
    assert(F32_TINY_SUM == one)

    // Distinct comptime Array[i64, 2] arguments must not collide in mangled symbol names
    let r1 = sum_with_arr([1, 2], 100)
    let r2 = sum_with_arr([10, 20], 100)
    assert(r1 == 103)
    assert(r2 == 130)
}
"#;
    run_ok("comptime_i128_f32_arr", src);
}
