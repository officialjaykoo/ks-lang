//! Regression tests for Chunk 10 code review:
//! Closures, `Box[fn(..)]`, and iterator adapters/chains.

use std::path::PathBuf;
use std::process::Command;

fn run_ok(tag: &str, src: &str, extra_args: &[&str]) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_ci_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&ks_file, src).unwrap();

    let mut args = vec![
        "build",
        ks_file.to_str().unwrap(),
        "-o",
        exe_file.to_str().unwrap(),
    ];
    args.extend_from_slice(extra_args);

    let build = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(&args)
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

fn check_fails(tag: &str, src: &str, expected_substr: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("ks_rev_ci_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join(format!("{tag}.ks"));
    std::fs::write(&ks_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["check", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc check");
    assert!(
        !out.status.success(),
        "{tag}: expected ksc check to fail, but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(expected_substr),
        "{tag}: expected error containing `{expected_substr}`, got:\n{stderr}"
    );
}

#[test]
fn boxed_fn_drops_temporary_aggregate_args_without_leak() {
    let src = r#"
fn call_boxed() {
    let f: Box[fn(String) -> usize] = Box.new(fn(s: String) -> usize => s.byte_len())
    var total: usize = 0usize
    for i in 0usize..5usize {
        total += f(String.from_str("hello"))
    }
    assert(total == 25usize)
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    call_boxed()
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("boxed_fn_temp_arg_drop", src, &["--count-allocs"]);
}

#[test]
fn inout_callable_rejected_for_boxed_fn_and_iter_adapters() {
    let bad_boxed = r#"
fn main() {
    let f: Box[fn(i64) -> i64] = Box.new(fn(inout x: i64) -> i64 {
        x += 1
        x
    })
    let _ = f(1)
}
"#;
    check_fails("boxed_fn_inout_param", bad_boxed, "inout");

    let bad_iter_closure = r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let _ = xs.iter().map(fn(inout x: i64) -> i64 {
        x += 1
        x
    }).count()
}
"#;
    check_fails("iter_map_inout_closure", bad_iter_closure, "inout");

    let bad_iter_fn = r#"
fn bump(inout x: i64) -> i64 {
    x += 1
    x
}

fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let _ = xs.iter().map(bump).count()
}
"#;
    check_fails("iter_map_inout_fn", bad_iter_fn, "inout");
}

#[test]
fn iter_take_skip_zip_chain_reject_mismatched_types_cleanly() {
    let bad_take = r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let _ = xs.iter().take("abc").count()
}
"#;
    check_fails("iter_take_bad_ty", bad_take, "usize");

    let bad_skip = r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let _ = xs.iter().skip(true).count()
}
"#;
    check_fails("iter_skip_bad_ty", bad_skip, "usize");

    let bad_zip = r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let _ = xs.iter().zip(42).count()
}
"#;
    check_fails("iter_zip_non_iter", bad_zip, "Iter");

    let bad_chain = r#"
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    var ys = List[Str].new()
    ys.push("hi")
    let _ = xs.iter().chain(ys.iter()).count()
}
"#;
    check_fails("iter_chain_item_mismatch", bad_chain, "mismatch");
}

#[test]
fn closure_captures_outer_vars_in_par_for_header() {
    let src = r#"
fn main() {
    let n: usize = 64usize
    let g: usize = 16usize
    let init: i64 = 0
    let run = fn() -> i64 {
        par for(grain: g) i in 0usize..n reduce(+: init) {
            1
        }
    }
    assert(run() == 64)
}
"#;
    run_ok("closure_par_for_free_vars", src, &[]);
}

/// Rejected programs must report E0040; `foo` is the callee whose bounds check a closure
/// could invalidate.
#[test]
fn call_rejects_argument_also_captured_by_ref_in_closure() {
    const FOO: &str = r#"
fn foo(inout xs: List[i64], i: usize, g: fn()) -> i64 {
    if i < xs.len() {
        g()
        return xs[i]
    }
    0
}
type S { a: List[i64] }
impl S {
    fn run(inout self, g: fn()) { g() }
    fn look(self, g: fn()) { g() }
}
@soa
type P { a: i64, b: i64 }
"#;
    let bad = [
        ("closure in a local", r#"
fn main() {
    var xs = List[i64].new()
    xs.push(123)
    let args = BlockingIo.new().args()
    let i = args.len() - args.len()
    let shrink = fn[&xs]() { let _ = xs.pop() }
    BlockingIo.new().println(f"{foo(&xs, i, shrink)}".to_string().as_str())
}
"#),
        ("closure literal", r#"
fn main() {
    var xs = List[i64].new()
    let _ = foo(&xs, 0usize, fn[&xs]() { let _ = xs.pop() })
}
"#),
        ("field of the captured value", r#"
fn main() {
    var s = S(a: List[i64].new())
    let shrink = fn[&s]() { let _ = s.a.pop() }
    let _ = foo(&s.a, 0usize, shrink)
}
"#),
        ("inout receiver", r#"
fn main() {
    var s = S(a: List[i64].new())
    let shrink = fn[&s]() { let _ = s.a.pop() }
    s.run(shrink)
}
"#),
        ("read receiver", r#"
fn main() {
    var s = S(a: List[i64].new())
    let shrink = fn[&s]() { let _ = s.a.pop() }
    s.look(shrink)
}
"#),
        ("closure captured by another closure", r#"
fn main() {
    var xs = List[i64].new()
    let shrink = fn[&xs]() { let _ = xs.pop() }
    let outer = fn() { shrink() }
    let _ = foo(&xs, 0usize, outer)
}
"#),
        ("the called closure itself", r#"
fn main() {
    var xs = List[i64].new()
    let f = fn[&xs](inout ys: List[i64]) {
        let _ = xs.pop()
        ys.push(1)
    }
    f(&xs)
}
"#),
        ("inside a closure body", r#"
fn main() {
    var xs = List[i64].new()
    let shrink = fn[&xs]() { let _ = xs.pop() }
    let run = fn[&xs]() { let _ = foo(&xs, 0usize, shrink) }
    run()
}
"#),
        ("List.sort_by_key", r#"
fn main() {
    var xs = List[i64].new()
    xs.sort_by_key(fn[&xs](v: i64) -> i64 {
        let _ = xs.pop()
        v
    })
}
"#),
        ("@soa List.sort_by_key", r#"
fn main() {
    var ps = List[P].new()
    ps.sort_by_key(fn[&ps](v: P) -> i64 {
        let _ = ps.pop()
        v.a
    })
}
"#),
    ];
    for (name, main) in bad {
        let ast = ks_syntax::parse(&format!("{FOO}{main}")).expect("parse");
        let err = ks_sema::check_module(&ast)
            .expect_err(&format!("`{name}` must be rejected with E0040"));
        assert_eq!(err.code, "E0040", "{name}: {}", err.message);
        assert!(err.hint.is_some(), "{name}: E0040 must carry a hint");
    }

    let ok = [
        ("read-only capture", r#"
fn main() {
    var xs = List[i64].new()
    let look = fn() { let _ = xs.len() }
    let _ = foo(&xs, 0usize, look)
}
"#),
        ("`&` capture of another value", r#"
fn main() {
    var xs = List[i64].new()
    var n = 0
    let bump = fn[&n]() { n += 1 }
    let _ = foo(&xs, 0usize, bump)
}
"#),
        ("scalar passed by value", r#"
fn twice(n: usize, g: fn()) { g() }
fn main() {
    var xs = List[i64].new()
    var n = 0usize
    twice(n, fn[&n]() { n += 1usize })
    twice(xs.len(), fn[&xs]() { let _ = xs.pop() })
}
"#),
        ("separate calls", r#"
fn main() {
    var xs = List[i64].new()
    let shrink = fn[&xs]() { let _ = xs.pop() }
    shrink()
    let _ = foo(&xs, 0usize, fn() {})
}
"#),
    ];
    for (name, main) in ok {
        let ast = ks_syntax::parse(&format!("{FOO}{main}")).expect("parse");
        if let Err(e) = ks_sema::check_module(&ast) {
            panic!("`{name}` must compile, got {}: {}", e.code, e.message);
        }
    }
}
