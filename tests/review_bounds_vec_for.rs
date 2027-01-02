//! Regression tests for Chunk 2 code review:
//! what is proven, and `vector for`.

use std::path::PathBuf;
use std::process::Command;

#[path = "support/check.rs"]
mod support;

fn compile_binary(tag: &str, src: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_rev_bv_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join(format!("{tag}.pa"));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&pado_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build");
    assert!(
        out.status.success(),
        "pado build failed for {tag}:\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    exe_file
}

fn run_ok(tag: &str, src: &str) -> String {
    let exe = compile_binary(tag, src);
    let out = Command::new(&exe).output().expect("run binary");
    assert!(
        out.status.success(),
        "{tag} failed with {:?}\nstdout:\n{}\nstderr:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

fn run_expect_abort(tag: &str, src: &str) {
    let exe = compile_binary(tag, src);
    let out = Command::new(&exe).output().expect("run binary");
    assert!(
        !out.status.success(),
        "expected `{tag}` to abort on out-of-range index, but it exited with {:?}\nstdout:\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn vector_for_unit_stride_overflow_traps() {
    // Unmasked vector load: `idx0 = usize::MAX - 1`, `idx0 + 4` wraps to `2 <= len`.
    // Must trap instead of bypassing the vector bounds check.
    let unmasked_src = r#"
fn main() {
    var xs = List[f64].filled(8usize, 42.0)
    var out = List[f64].filled(4usize, 0.0)
    let args = BlockingIo.new().args()
    let z = args.len() - args.len()
    let off = z - 2usize
    vector for i in 0usize..4usize {
        out[i] = xs[checked off + i]
    }
    BlockingIo.new().println(f"{out[0usize]}".to_string().as_str())
}
"#;
    run_expect_abort("vf_overflow_unmasked", unmasked_src);

    // Masked vector load: `idx0 = usize::MAX - 2`, active lane 3 wraps `idx0 + 3` to `0 < len`.
    let masked_src = r#"
fn main() {
    var xs = List[f64].filled(8usize, 42.0)
    var out = List[f64].filled(4usize, 0.0)
    let args = BlockingIo.new().args()
    let z = args.len() - args.len()
    let off = z - 2usize
    vector for i in 0usize..4usize {
        var v = 0.0
        if i == 3usize {
            v = xs[checked off + i]
        }
        out[i] = v
    }
    BlockingIo.new().println(f"{out[3usize]}".to_string().as_str())
}
"#;
    run_expect_abort("vf_overflow_masked", masked_src);
}

#[test]
fn vector_for_loop_carried_unit_stride_offset_rejected_and_same_offset_ok() {
    let bad_cases = [
        (
            "shifted_const_offset",
            r#"
fn main() {
    var a = List[f64].filled(16usize, 1.0)
    vector for i in 0usize..8usize {
        a[i + 1usize] = a[i] + 1.0
    }
}
"#,
        ),
        (
            "different_local_offsets",
            r#"
fn f(inout a: List[f64], b1: usize, b2: usize) {
    vector for i in 0usize..8usize {
        a[b1 + i] = a[b2 + i] + 1.0
    }
}
fn main() {}
"#,
        ),
        (
            "two_writes_different_offsets",
            r#"
fn main() {
    var a = List[f64].filled(16usize, 0.0)
    vector for i in 0usize..8usize {
        a[i] = 1.0
        a[i + 1usize] = 2.0
    }
}
"#,
        ),
    ];

    for (name, src) in bad_cases {
        let err = support::check(src)
            .expect_err(&format!("expected E0036 for `{name}`, but sema succeeded"));
        assert_eq!(
            err.code, "E0036",
            "expected E0036 for `{name}`, got {} ({})",
            err.code, err.message
        );
    }

    // Valid: read and write use the exact same unit-stride offset, and read-only container
    // may be read at multiple unit-stride offsets.
    let ok_src = r#"
fn main() {
    var a = List[f64].filled(16usize, 0.0)
    var out = List[f64].filled(8usize, 0.0)
    for k in 0usize..16usize {
        a[k] = k.to_f64()
    }
    let base = 2usize
    vector for i in 0usize..8usize {
        a[base + i] = a[base + i] + 10.0
    }
    vector for i in 0usize..8usize {
        out[i] = a[i] + a[i + 1usize]
    }
    assert(a[2usize] == 12.0)
    assert(a[9usize] == 19.0)
    assert(out[2usize] == 25.0)
}
"#;
    run_ok("vf_same_offset_ok", ok_src);
}

#[test]
fn vector_for_nested_locals_and_mutations_in_if_expr() {
    let src = r#"
fn main() {
    var a = List[f64].new()
    var out1 = List[f64].filled(8usize, 0.0)
    var out2 = List[f64].filled(8usize, 0.0)
    for k in 0usize..8usize {
        a.push(k.to_f64() - 3.5)
    }

    // `let` inside `if` expression on the RHS of `let` previously panicked in codegen.
    vector for i in 0usize..8usize {
        let x = if a[checked i] > 0.0 {
            let t = a[i] * 2.0
            t + 1.0
        } else {
            let u = -a[i]
            u + 2.0
        }
        out1[i] = x
    }

    // Mutation of a `var` inside an `if`-expression RHS inside a trap-free `while` loop
    // must be masked so inactive lanes are not corrupted.
    vector for i in 0usize..8usize {
        var acc = 0.0
        var cnt = 0
        let limit = (i + 1usize).wrapping_to_i64()
        while cnt < limit {
            let _ = if a[i] > 0.0 {
                acc += 2.0
                1.0
            } else {
                acc += 1.0
                0.0
            }
            cnt += 1
        }
        out2[i] = acc
    }

    for k in 0usize..8usize {
        let v = a[k]
        let exp1 = if v > 0.0 { v * 2.0 + 1.0 } else { -v + 2.0 }
        assert(out1[k] == exp1)
        let step = if v > 0.0 { 2.0 } else { 1.0 }
        let exp2 = (k + 1usize).to_f64() * step
        assert(out2[k] == exp2)
    }
}
"#;
    run_ok("vf_nested_if_locals", src);
}

#[test]
fn bounds_check_not_eliminated_when_cond_rhs_mutates_container() {
    let all_src = r#"
fn shrink(inout xs: List[i64]) -> bool {
    let _ = xs.pop()
    true
}

fn shrink_false(inout xs: List[i64]) -> bool {
    let _ = xs.pop()
    false
}

fn bce_and_mut(inout xs: List[i64], i: usize) -> i64 {
    if i < xs.len() && shrink(&xs) {
        return xs[checked i]
    }
    0
}

fn bce_while_and_mut(inout xs: List[i64], i: usize) -> i64 {
    var acc: i64 = 0
    while i < xs.len() && shrink(&xs) {
        acc += xs[checked i]
    }
    acc
}

fn bce_or_mut_early_exit(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() || shrink_false(&xs) {
        return 0
    }
    xs[checked i]
}

fn main() {}
"#;
    for name in ["bce_and_mut", "bce_while_and_mut", "bce_or_mut_early_exit"] {
        // Each alone, as `checked` is what the others have.
        let at = all_src.find(&format!("fn {name}(")).unwrap();
        let end = at + all_src[at..].find("\n}").unwrap();
        let src = format!("{}{}{}", &all_src[..at], all_src[at..end].replace("[checked ", "["), &all_src[end..]);
        let found = support::check_with_proofs(&src);
        assert!(matches!(&found, Err(e) if e.code == "E0046"), "`{name}`: {found:?}");
    }

    // Runtime verification: `i = 0`, `xs` has 1 element, `shrink(&xs)` pops it to len 0,
    // so `xs[0]` MUST abort instead of reading freed/OOB memory.
    let oob_src = r#"
fn shrink(inout xs: List[i64]) -> bool {
    let _ = xs.pop()
    true
}

fn main() {
    var xs = List[i64].new()
    xs.push(123)
    let args = BlockingIo.new().args()
    let i = args.len() - args.len()
    if i < xs.len() && shrink(&xs) {
        BlockingIo.new().println(f"{xs[checked i]}".to_string().as_str())
    }
}
"#;
    run_expect_abort("bce_and_mut_oob", oob_src);
}

/// Closures with a `&` capture may shrink the container (or change the index) on any call,
/// so no bounds fact on a `&`-captured local may survive one.
#[test]
fn bounds_check_not_eliminated_when_closure_mutates_captured_local() {
    let cases = [
        (
            "straight_line",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(123)
    let args = BlockingIo.new().args()
    let i = args.len() - args.len()
    let shrink = fn[&xs]() { let _ = xs.pop() }
    if i < xs.len() {
        shrink()
        BlockingIo.new().println(f"{xs[checked i]}".to_string().as_str())
    }
}
"#,
        ),
        (
            "for_loop",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(123)
    let shrink = fn[&xs]() { let _ = xs.pop() }
    var acc = 0
    for i in 0usize..xs.len() {
        shrink()
        acc += xs[checked i]
    }
    BlockingIo.new().println(f"{acc}".to_string().as_str())
}
"#,
        ),
        (
            "nest_versioning",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(123)
    let args = BlockingIo.new().args()
    let n = args.len() - args.len() + 1usize
    let shrink = fn[&xs]() { let _ = xs.pop() }
    var acc = 0
    for i in 0usize..n {
        shrink()
        acc += xs[checked i]
    }
    BlockingIo.new().println(f"{acc}".to_string().as_str())
}
"#,
        ),
        (
            "higher_order",
            r#"
fn call(f: fn()) { f() }

fn main() {
    var xs = List[i64].new()
    xs.push(123)
    let args = BlockingIo.new().args()
    let i = args.len() - args.len()
    let shrink = fn[&xs]() { let _ = xs.pop() }
    if i < xs.len() {
        call(shrink)
        BlockingIo.new().println(f"{xs[checked i]}".to_string().as_str())
    }
}
"#,
        ),
        (
            "captured_index",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(123)
    xs.push(456)
    let _ = xs.pop()
    let args = BlockingIo.new().args()
    var i = args.len() - args.len()
    let bump = fn[&i]() { i += 1usize }
    if i < xs.len() {
        bump()
        BlockingIo.new().println(f"{xs[checked i]}".to_string().as_str())
    }
}
"#,
        ),
    ];
    let mut failed = Vec::new();
    for (name, src) in cases {
        let exe = compile_binary(&format!("bce_closure_{name}"), src);
        let out = Command::new(&exe).output().expect("run binary");
        if out.status.success() {
            failed.push(name);
        }
    }
    assert!(failed.is_empty(), "read out of bounds instead of aborting: {failed:?}");
}

/// A `usize` bound by a match pattern inside the loop has no value before the loop, so the
/// nest-versioning guard must not read it as an invariant.
#[test]
fn nest_versioning_does_not_treat_pattern_binding_as_invariant() {
    let src = r#"
fn pick(xs: List[i64], pado: List[i64]) -> i64 {
    var acc = 0
    var r = 0usize
    while r < pado.len() {
        // The guard before this loop sees `k` from the previous `while` iteration.
        for i in r..r + 1usize {
            let o: Option[usize] = if pado[i] >= 0 { Some(pado[i].wrapping_to_usize()) } else { None }
            match o {
                Some(k) => { acc += xs[checked k] }
                None => {}
            }
        }
        r += 1usize
    }
    acc
}

fn main() {
    var xs = List[i64].new()
    xs.push(123)
    var pado = List[i64].new()
    pado.push(0)
    pado.push(0)
    pado.push(5)
    BlockingIo.new().println(f"{pick(xs, pado)}".to_string().as_str())
}
"#;
    run_expect_abort("nest_version_pattern_bind", src);
}
