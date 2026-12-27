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

/// Rejected programs must report E0040 (or the listed code); `foo` is the callee whose bounds
/// check a closure could invalidate.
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
fn first(xs: Slice[i64], g: fn()) -> i64 {
    g()
    xs[0usize]
}
fn show(s: Str, g: fn()) { g() }
fn shrink_list(inout xs: List[i64]) { let _ = xs.pop() }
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
        ("read-only capture of an inout argument", r#"
fn main() {
    var xs = List[i64].new()
    let look = fn() { let _ = xs.len() }
    let _ = foo(&xs, 0usize, look)
}
"#),
        ("slice of the captured value", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    let grow = fn[&xs]() { xs = List[i64].filled(1usize, 9) }
    let _ = first(xs[0usize..1usize], grow)
}
"#),
        ("slice held in a local", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    let grow = fn[&xs]() { xs = List[i64].filled(1usize, 9) }
    let s = xs[0usize..3usize]
    let _ = first(s[0usize..1usize], grow)
}
"#),
        ("slice and closure both captured", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    let grow = fn[&xs]() { xs = List[i64].filled(1usize, 9) }
    let s = xs[0usize..3usize]
    let run = fn() { let _ = first(s, grow) }
    run()
}
"#),
        ("Str of the captured String", r#"
fn main() {
    var n = "abc".to_string()
    show(n.as_str(), fn[&n]() { n = "xyz".to_string() })
}
"#),
        ("iterator consumer", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    let _ = xs.iter().fold(0, fn[&xs](a: i64, v: i64) -> i64 {
        xs = List[i64].filled(4usize, 1)
        a + v
    })
}
"#),
        ("iterator adapter", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    let _ = xs.iter().map(fn[&xs](v: i64) -> i64 {
        xs = List[i64].filled(4usize, 1)
        v
    }).sum()
}
"#),
        ("closure called while a loop borrows the list", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    let grow = fn[&xs]() { xs = List[i64].filled(4usize, 1) }
    for v in xs { grow() }
}
"#),
        ("row borrowed by a loop", r#"
fn main() {
    var m = List[List[i64]].new()
    let shrink = fn[&m]() { let _ = m[0usize].pop() }
    for row in m {
        shrink()
        let _ = row.len()
    }
}
"#),
        ("@soa sort key calls a closure that captured the list", r#"
fn main() {
    var ps = List[P].new()
    let shrink = fn[&ps]() { let _ = ps.pop() }
    ps.sort_by_key(fn(v: P) -> i64 {
        shrink()
        v.a
    })
}
"#),
    ];
    for (name, main) in bad {
        let ast = ks_syntax::parse(&format!("{FOO}{main}")).expect("parse");
        let err = ks_sema::check_module(&ast)
            .expect_err(&format!("`{name}` must be rejected"));
        // Loops hold a view of the list, which the closure ends.
        let looped = name.contains("loop") || name.contains("sort key");
        assert_eq!(err.code, if looped { "E0041" } else { "E0040" }, "{name}: {}", err.message);
        assert!(err.hint.is_some(), "{name}: the error must carry a hint");
    }

    // Mutation without a capture list has its own errors.
    let bad_uncaptured = [
        ("@soa sort key mutates the list", "E0041", r#"
fn main() {
    var ps = List[P].new()
    ps.sort_by_key(fn(v: P) -> i64 {
        let _ = ps.pop()
        v.a
    })
}
"#),
        ("mutating method on a read-only capture", "E0026", r#"
fn main() {
    var xs = List[i64].new()
    let f = fn() { let _ = xs.pop() }
    f()
}
"#),
        ("read-only capture passed as inout", "E0026", r#"
fn main() {
    var xs = List[i64].new()
    let f = fn() { shrink_list(&xs) }
    f()
}
"#),
    ];
    for (name, code, main) in bad_uncaptured {
        let ast = ks_syntax::parse(&format!("{FOO}{main}")).expect("parse");
        let err = ks_sema::check_module(&ast)
            .expect_err(&format!("`{name}` must be rejected with {code}"));
        assert_eq!(err.code, code, "{name}: {}", err.message);
    }

    let ok = [
        ("read-only capture of a read argument", r#"
fn main() {
    var s = S(a: List[i64].new())
    let look = fn() { let _ = s.a.len() }
    s.look(look)
    let xs = List[i64].filled(4usize, 1)
    let _ = first(xs[0usize..1usize], fn() { let _ = xs.len() })
    let _ = xs.iter().map(fn(v: i64) -> i64 => v + xs[0usize]).sum()
}
"#),
        ("mutating method and inout through a `&` capture", r#"
fn main() {
    var xs = List[i64].new()
    let f = fn[&xs]() {
        xs.push(1)
        shrink_list(&xs)
        let g = fn[&xs]() { xs.push(2) }
        g()
    }
    f()
}
"#),
        ("iteration with closures that change something else", r#"
fn main() {
    var xs = List[i64].filled(4usize, 1)
    var ys = List[i64].new()
    let keep = fn[&ys](v: i64) { ys.push(v) }
    for v in xs { keep(v) }
    let _ = xs.iter().fold(0, fn[&ys](a: i64, v: i64) -> i64 {
        ys.push(v)
        a + v
    })
    let _ = first(xs[0usize..1usize], fn[&ys]() { ys.push(1) })
}
"#),
        ("@soa sort key counts its calls", r#"
fn main() {
    var ps = List[P].new()
    var n = 0
    ps.sort_by_key(fn[&n](v: P) -> i64 {
        n += 1
        v.a
    })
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

#[test]
fn calling_a_function_in_an_element_checks_the_index() {
    let src = r#"
type W[T] { f: T }
fn dbl(x: i64) -> i64 { x * 2 }
fn next(inout i: usize) -> usize {
    i += 1
    i - 1
}
fn main() {
    var i = 0usize
    let all = [W(f: dbl), W(f: dbl)]
    assert(all[..][checked next(&i)].f(4) == 8)
    assert(i == 1)
}
"#;
    run_ok("fn_item_in_element", src, &[]);
}

#[test]
fn a_function_with_fn_parameters_checks_its_type_arguments() {
    let src = r#"
fn call(f: fn(i64) -> i64) -> i64 { f(1) }
fn main() { let _ = call[bool](fn(x) => x) }
"#;
    check_fails("fn_param_type_args", src, "function `call` expects 0 type argument(s), got 1");
}
