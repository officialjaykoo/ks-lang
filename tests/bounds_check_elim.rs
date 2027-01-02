//! What the prover proves and what not, and where a program stops with `checked`.

use std::path::PathBuf;
use std::process::Command;

#[path = "support/check.rs"]
mod support;

fn compile_binary(tag: &str, src: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(tag);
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

/// Without `checked`, so each would be an error if it was not proven.
#[test]
fn proven_bounds_patterns_run_correctly() {
    let src = r#"
@soa
type Body {
    x: f64,
    y: f64,
}

fn bce_list_len(xs: List[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc += xs[i]
    }
    acc
}

fn bce_list_subrange(xs: List[i64], a: usize) -> i64 {
    var acc: i64 = 0
    for i in a..xs.len() {
        acc += xs[i]
    }
    acc
}

fn bce_slice_mut_len(inout s: SliceMut[i64], scale: i64) -> i64 {
    var acc: i64 = 0
    for i in 0usize..s.len() {
        s[i] = s[i] * scale
        acc += s[i]
    }
    acc
}

fn bce_guarded_if_bound(xs: Slice[i64], a: usize, b: usize) -> i64 {
    var acc: i64 = 0
    if b <= xs.len() {
        for i in a..b {
            acc += xs[i]
        }
    }
    acc
}

fn bce_early_exit_bound(xs: Slice[i64], a: usize, b: usize) -> i64 {
    if b > xs.len() {
        return -1
    }
    var acc: i64 = 0
    for i in a..b {
        acc += xs[i]
    }
    acc
}

fn bce_dominating_if_idx(xs: Slice[i64], idx: usize) -> i64 {
    if idx < xs.len() {
        return xs[idx]
    }
    0
}

fn bce_while_len(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    var i: usize = 0usize
    while i < xs.len() {
        acc += xs[i]
        i += 1usize
    }
    acc
}

fn bce_let_len_alias(xs: List[i64]) -> i64 {
    let n = xs.len()
    var acc: i64 = 0
    for i in 0usize..n {
        acc += xs[i]
    }
    acc
}

fn bce_array_comptime_n(a: Array[i64, 8], n: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..8usize {
        acc += a[i]
    }
    if n <= 8usize {
        for j in 0usize..n {
            acc += a[j]
        }
    }
    acc
}

fn bce_soa_list_len(inout ps: List[Body]) -> f64 {
    var acc: f64 = 0.0
    for i in 0usize..ps.len() {
        ps[i].x += 1.0
        acc += ps[i].x + ps[i].y
    }
    acc
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)

    let r1 = bce_list_len(xs)
    let r2 = bce_list_subrange(xs, 1usize)
    let r3 = bce_guarded_if_bound(xs.as_slice(), 1usize, 3usize)
    let r4 = bce_early_exit_bound(xs.as_slice(), 0usize, 2usize)
    let r5 = bce_dominating_if_idx(xs.as_slice(), 2usize)
    let r6 = bce_while_len(xs.as_slice())
    let r7 = bce_let_len_alias(xs)

    var sm = xs.as_slice_mut()
    let r8 = bce_slice_mut_len(&sm, 2)

    var arr: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    let r9 = bce_array_comptime_n(arr, 4usize)

    var ps = List[Body].new()
    ps.push(Body(x: 1.0, y: 2.0))
    ps.push(Body(x: 3.0, y: 4.0))
    let r10 = bce_soa_list_len(&ps)

    io.println(f"{r1} {r2} {r3} {r4} {r5} {r6} {r7} {r8} {r9} {r10:.1}".to_string().as_str())
}
"#;
    let exe = compile_binary("bce_proven", src);
    let run = Command::new(&exe).output().expect("run bce_proven");
    assert!(
        run.status.success(),
        "bce_proven failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );
    // r1=100, r2=90, r3=50, r4=30, r5=30, r6=100, r7=100, r8=200, r9=36+10=46, r10=4.0+8.0=12.0
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "100 90 50 30 30 100 100 200 46 12.0"
    );
}

#[test]
fn unproven_and_resized_patterns_are_not_proven() {
    let shrink = "fn shrink_list(inout xs: List[i64]) {\n    let _ = xs.pop()\n}\nfn main() {}\n";
    for src in [
        r#"fn keep_unknown_bound(xs: Slice[i64], n: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..n {
        acc += xs[i]
    }
    acc
}"#,
        r#"fn keep_resized_pop(inout xs: List[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        let _ = xs.pop()
        acc += xs[i]
    }
    acc
}"#,
        r#"fn keep_inout_call(inout xs: List[i64]) -> i64 {
    let n = xs.len()
    var acc: i64 = 0
    for i in 0usize..n {
        shrink_list(&xs)
        acc += xs[i]
    }
    acc
}"#,
        r#"fn keep_while_mutated_idx(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    var i: usize = 0usize
    while i < xs.len() {
        i += 1usize
        acc += xs[i]
    }
    acc
}"#,
        r#"fn nest_mutated_inner_bound(xs: Slice[i64], n: usize) -> i64 {
    var acc: i64 = 0
    var m: usize = 1usize
    for i in 0usize..n {
        m += 1usize
        for j in 0usize..m {
            acc += xs[j]
        }
    }
    acc
}"#,
        r#"fn nest_resized_container(inout xs: List[i64], rows: usize, cols: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..rows {
        for j in 0usize..cols {
            let _ = xs.pop()
            acc += xs[i * cols + j]
        }
    }
    acc
}"#,
    ] {
        let found = support::check_with_proofs(&format!("{shrink}{src}\n"));
        assert!(matches!(&found, Err(e) if e.code == "E0046"), "{found:?}\n{src}");
    }
}

#[test]
fn out_of_range_indexing_still_panics_at_runtime() {
    let cases = [
        (
            "bce_oob_list",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    let io = BlockingIo.new()
    let args = io.args()
    let idx = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(5usize) } else { 5usize }
    io.println(f"{xs[checked idx]}".to_string().as_str())
}
"#,
        ),
        (
            "bce_oob_resized_in_loop",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        let _ = xs.pop()
        acc += xs[checked i]
    }
    BlockingIo.new().println(f"{acc}".to_string().as_str())
}
"#,
        ),
        (
            "bce_oob_slice",
            r#"
fn main() {
    var xs = List[i64].new()
    xs.push(10)
    let s = xs.as_slice()
    let io = BlockingIo.new()
    let args = io.args()
    let idx = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    io.println(f"{s[checked idx]}".to_string().as_str())
}
"#,
        ),
    ];

    for (tag, src) in cases {
        let exe = compile_binary(tag, src);
        let out = Command::new(&exe).output().expect("run oob binary");
        assert!(
            !out.status.success(),
            "expected `{tag}` to abort on out-of-range index, but it exited with {:?}",
            out.status
        );
    }
}

#[test]
fn loop_versioning_guard_failure_traps_at_exact_element() {
    // `xs` has length 5, `k = 2`, `n = 5` -> guard `n <= len && k <= len - n` (`5 <= 5 && 2 <= 0`)
    // fails, so the checked fallback loop must run iterations j = 0, 1, 2 (indices 2, 3, 4),
    // write j = 3 to unbuffered stderr (`eprintln` -> raw OS `write(fd=2)` which survives
    // `llvm.trap`, unlike block-buffered C `printf` stdout on a pipe), and trap on `xs[5]`.
    let src = r#"
fn run_guarded(io: BlockingIo, s: Slice[i64], k: usize, n: usize) -> i64 {
    var acc: i64 = 0
    for j in 0usize..n {
        io.eprintln(f"{j}".to_string().as_str())
        acc += s[checked k + j]
    }
    acc
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)
    xs.push(50)

    let args = io.args()
    let k = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(2usize) } else { 2usize }
    let n = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(5usize) } else { 5usize }
    let acc = run_guarded(io, xs.as_slice(), k, n)
    io.println(f"done {acc}".to_string().as_str())
}
"#;
    let exe = compile_binary("bce_lv_exact_trap", src);

    // Guard passes (`k=1, n=4`, indices 1..5 in len 5): fast path runs and computes 20+30+40+50=140.
    let ok_out = Command::new(&exe)
        .args(["1", "4"])
        .output()
        .expect("run bce_lv_exact_trap (in-bounds)");
    assert!(
        ok_out.status.success(),
        "expected in-bounds call (k=1, n=4) to succeed, stderr:\n{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&ok_out.stdout).trim(), "done 140");

    // Guard fails (`k=2, n=5`, index 5 OOB): slow path runs j=0..2, prints j=3, traps on s[5].
    let trap_out = Command::new(&exe)
        .args(["2", "5"])
        .output()
        .expect("run bce_lv_exact_trap (oob)");
    assert!(
        !trap_out.status.success(),
        "expected guard-failed versioned loop to trap at j=3, but it exited with {:?}",
        trap_out.status
    );
    let stderr = String::from_utf8_lossy(&trap_out.stderr).replace("\r\n", "\n");
    let (printed, stop) = stderr.trim().rsplit_once('\n').expect("lines");
    assert!(stop.ends_with(".pa:6:9: stopped: index 5 is out of bounds: the length is 5"), "{stderr}");
    assert_eq!(
        printed,
        "0\n1\n2\n3",
        "expected exact trap on j=3 (index 5) after running j=0..2, got stderr:\n{stderr}"
    );
}

#[test]
fn println_output_is_written_before_a_stop() {
    let src = r#"
fn normal_println_only(io: Io, s: Str) {
    io.println(s)
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)
    xs.push(50)

    let args = io.args()
    let k = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(2usize) } else { 2usize }
    let n = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(5usize) } else { 5usize }
    let s = xs.as_slice()
    var acc: i64 = 0
    for j in 0usize..n {
        io.println(f"{j}".to_string().as_str())
        acc += s[checked k + j]
    }
    normal_println_only(io, f"done {acc}".to_string().as_str())
}
"#;
    // Piped `stdout` lines printed before an out-of-range index survive the trap.
    let exe = compile_binary("bce_trap_flush", src);
    let out = Command::new(&exe)
        .args(["2", "5"])
        .output()
        .expect("run bce_trap_flush");
    assert!(
        !out.status.success(),
        "expected out-of-range trap, but exited with {:?}",
        out.status
    );
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(
        stdout.trim(),
        "0\n1\n2\n3",
        "expected buffered `println` lines before trap to be flushed to piped stdout, got:\n{stdout}"
    );
}

#[test]
fn loop_nest_versioning_slow_path_traps_at_exact_element() {
    let src = r#"
fn nested_sum(io: Io, s: Slice[i64], rows: usize, cols: usize) -> i64 {
    var acc: i64 = 0
    for i in 0usize..rows {
        let row = i * cols
        for j in 0usize..cols {
            io.println(f"{i},{j}".to_string().as_str())
            acc += s[checked row + j]
        }
    }
    acc
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    xs.push(40)
    xs.push(50)

    let args = io.args()
    let rows = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(3usize) } else { 3usize }
    let cols = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(2usize) } else { 2usize }
    let acc = nested_sum(io, xs.as_slice(), rows, cols)
    io.println(f"done {acc}".to_string().as_str())
}
"#;
    let exe = compile_binary("bce_nest_exact_trap", src);

    // Fast path (`rows=2, cols=2`, max index 3 < 5): computes 10+20+30+40=100.
    let ok_out = Command::new(&exe)
        .args(["2", "2"])
        .output()
        .expect("run bce_nest_exact_trap (in-bounds)");
    assert!(
        ok_out.status.success(),
        "expected in-bounds nest (2x2) to succeed, stderr:\n{}",
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let ok_stdout = String::from_utf8_lossy(&ok_out.stdout).replace("\r\n", "\n");
    assert!(ok_stdout.trim().ends_with("done 100"), "got:\n{ok_stdout}");

    // Slow path (`rows=3, cols=2`, max index 5 == len 5): runs (0,0)..(2,0), prints (2,1), traps on s[5].
    let trap_out = Command::new(&exe)
        .args(["3", "2"])
        .output()
        .expect("run bce_nest_exact_trap (oob)");
    assert!(
        !trap_out.status.success(),
        "expected guard-failed nest to trap at (2,1), exited with {:?}",
        trap_out.status
    );
    let stdout = String::from_utf8_lossy(&trap_out.stdout).replace("\r\n", "\n");
    assert_eq!(
        stdout.trim(),
        "0,0\n0,1\n1,0\n1,1\n2,0\n2,1",
        "expected exact trap at (2,1) (index 5), got stdout:\n{stdout}"
    );
}

/// The length of a list in a tuple is followed like that of a list in a struct.
#[test]
fn lists_in_tuples_are_proven() {
    let bin = compile_binary(
        "bce_tuple_lists",
        r#"
type W { t: (i64, List[i64]), n: i64 }
@cold
fn a(v: (i64, List[i64])) -> i64 { var s = v.0
    for e in v.1 { s += e }
    s }
@cold
fn b(v: (List[String], (i64, List[i64]))) -> i64 {
    var s = 0
    for e in v.1.1 { s = s * 10 + e }
    for t in v.0 { s = s * 10 + t.byte_len().wrapping_to_i64() }
    s
}
@cold
fn c(inout v: (i64, List[i64])) -> i64 {
    var s = 0
    for i in 0..v.1.len() { v.0 += v.1[i]
        v.1[i] = 1
        s += v.1[i] }
    s + v.0
}
@cold
fn d(w: W) -> i64 { var s = 0
    for e in w.t.1 { s += e * w.n }
    s }
@cold
fn e(n: i64) -> i64 {
    var l: List[i64] = List.new()
    for i in 0..n { l.push(i) }
    let t = (l, n)
    let u = t
    var s = 0
    for i in 0..u.0.len() { s += u.0[i] }
    let (x, y) = u
    for i in 0..x.len() { s += x[i] * y }
    s
}
fn main() {
    let v = (1, list([1, 2, 3][..]))
    var w = (0, list([4, 5][..]))
    let z = (strs(), (0, list([7, 8][..])))
    let q = W(t: (0, list([1, 2][..])), n: 3)
    let r = c(&w)
    BlockingIo.new().println(f"{a(v)} {b(z)} {r} {d(q)} {e(4)}")
}
fn list(xs: Slice[i64]) -> List[i64] { var l: List[i64] = List.new()
    for x in xs { l.push(x) }
    l }
fn strs() -> List[String] { var l: List[String] = List.new()
    l.push("a".to_string())
    l }
"#,
    );
    let out = Command::new(&bin).output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "7 781 11 9 30");
}

/// What changes the list, the tuple, or which list it is ends what was known about its length.
/// Without `checked`, so each range is proven; and the program knows what comes out.
const TEXT_RANGES: &str = r#"
type Part { name: String, view: Str, from: usize }
fn head(s: Str) -> Str { if s.byte_len() >= 3 { s[0..3] } else { "" } }
fn first(s: Str) -> Str { if s.is_empty() { "-" } else { s[..1] } }
fn within(s: Str, a: usize, b: usize) -> Str { if a <= b && b <= s.byte_len() { s[a..b] } else { "" } }
fn twice(s: Str, n: usize) -> Str {
    if n > s.byte_len() { return "" }
    let t = s[n..]
    if t.byte_len() >= 2 { t[..2] } else { t[..] }
}
fn bytes(s: Str) -> i64 {
    var n = 0
    let b = s.as_bytes()
    for i in 0..s.byte_len() { n += b[i].to_i64() }
    if b.len() >= 2 { n += s[..2].byte_len().wrapping_to_i64() }
    n
}
fn literal() -> Str { let s = "hello"
    s[1..4] }
fn constant() -> Str { "hello"[1..5] }
fn owned(s: String) -> Str { if s.byte_len() >= 3 { s[1..3] } else { s[..] } }
fn owned_bytes(s: String, i: usize) -> u8 { if i < s.byte_len() { s.as_bytes()[i] } else { 0u8 } }
fn field(p: Part) -> usize {
    var n = 0usize
    if p.name.byte_len() >= 2 { n += p.name[..2].byte_len() }
    if p.from <= p.view.byte_len() { n += p.view[p.from..].byte_len() }
    n
}
fn upper(inout s: String) -> usize {
    if s.byte_len() < 2 { return 0 }
    s.uppercase()
    s[..2].byte_len()
}
fn copied(s: Str) -> String {
    let t = s.to_string()
    if s.byte_len() >= 2 { t[..2].to_string() } else { t }
}
fn again(inout s: String) -> usize {
    s.push_str("abc")
    if s.byte_len() < 3 { return 0 }
    let a = s[..3].byte_len()
    s.clear()
    a + s[0..0].byte_len()
}
fn scan(s: Str) -> usize {
    var n = 0usize
    var i: usize = 0
    while i < s.byte_len() { n += s[i..].byte_len() + s[..i].byte_len() + s[i..i + 1].byte_len()
        i += 1 }
    n
}
fn trimmed(s: Str) -> Str { var t = s
    while t.byte_len() > 1 { t = t[..t.byte_len() - 1] }
    t }
fn main() {
    assert(head("abcd") == "abc" && head("ab") == "" && first("") == "-" && first("xy") == "x")
    assert(within("hello", 1, 3) == "el" && within("hello", 3, 1) == "" && within("hello", 2, 9) == "" && within("", 0, 0) == "")
    assert(twice("abcdef", 3) == "de" && twice("abcd", 3) == "d" && twice("ab", 3) == "" && twice("ab", 2) == "")
    assert(bytes("ab") == 197 && literal() == "ell" && constant() == "ello")
    let s = "hey".to_string()
    assert(owned(s) == "ey" && owned_bytes(s, 1) == 101u8 && owned_bytes(s, 3) == 0u8)
    assert(field(Part(name: "abc".to_string(), view: "xyz", from: 1)) == 4 && field(Part(name: String.new(), view: "", from: 1)) == 0)
    var u = "abc".to_string()
    assert(upper(&u) == 2 && u.as_str() == "ABC" && again(&u) == 3 && u.is_empty())
    assert(copied("abc").as_str() == "ab" && copied("a").as_str() == "a" && scan("abc") == 12 && trimmed("abc") == "a")
}
"#;

#[test]
fn ranges_of_text_are_proven() {
    let out = Command::new(compile_binary("bce_text_ranges", TEXT_RANGES)).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn ranges_of_text_that_may_be_too_long_are_not_proven() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bce_text_not_proven");
    std::fs::create_dir_all(&dir).unwrap();
    let cases = r#"
fn pushed(inout s: String) -> Str { if s.byte_len() >= 3 { s.push('x') }
    s[..3] }
---
fn cleared(inout s: String) -> usize { if s.byte_len() < 3 { return 0 }
    s.clear()
    s[..3].byte_len() }
---
fn truncated(inout s: String, n: usize) -> usize { if s.byte_len() < 3 { return 0 }
    s.truncate(n)
    s[..3].byte_len() }
---
fn called(inout s: String) -> usize { if s.byte_len() < 3 { return 0 }
    fill(&s)
    s[..3].byte_len() }
---
fn other(s: Str, t: Str) -> Str { if s.byte_len() >= 3 { t[..3] } else { "" } }
---
fn replaced(s: Str, t: Str) -> Str { var u = s
    if u.byte_len() < 3 { return "" }
    u = t
    u[..3] }
---
fn field_changed(inout p: Part) -> usize { if p.name.byte_len() < 3 { return 0 }
    p.name = String.new()
    p.name[..3].byte_len() }
---
fn whole_changed(inout p: Part) -> usize { if p.view.byte_len() < 3 { return 0 }
    p = Part(name: String.new(), view: "", from: 0)
    p.view[..3].byte_len() }
---
fn other_field(p: Part) -> usize { if p.view.byte_len() < 3 { return 0 }
    p.name[..3].byte_len() }
---
fn swapped(inout a: String, inout b: String) -> usize { if a.byte_len() < 3 { return 0 }
    swap(&a, &b)
    a[..3].byte_len() }
---
fn empty(s: Str) -> Str { if s.is_empty() { s[..1] } else { "" } }
---
fn not_empty(s: Str) -> Str { if s.is_empty() { "" } else { s[..2] } }
---
fn too_long() -> Str { "abc"[..4] }
---
fn backwards(s: Str, a: usize, b: usize) -> Str { if a <= s.byte_len() && b <= s.byte_len() { s[a..b] } else { "" } }
---
fn wraps(s: Str, i: usize) -> Str { if i + 2 <= s.byte_len() { s[i..i + 2] } else { "" } }
---
fn chars(s: Str) -> Str { if s.count_chars() >= 3 { s[..3] } else { "" } }
---
fn part(s: Str) -> Str { if s.byte_len() < 3 { return "" }
    let t = s[1..]
    t[..3] }
---
fn merged(s: Str, k: bool) -> Str { var t = s
    let n = t.byte_len()
    if k { t = "" }
    t[..n] }
---
fn looped(inout s: String) -> usize { var n = 0usize
    for i in 0..s.byte_len() { n += s[i..].byte_len()
        s.clear() }
    n }
"#;
    for (i, case) in cases.split("---").enumerate() {
        let path = dir.join(format!("text_{i}.pa"));
        let src = format!("type Part {{ name: String, view: Str, from: usize }}\n@cold\nfn fill(inout s: String) {{ s.truncate(1) }}\n{case}\nfn main() {{ }}\n");
        std::fs::write(&path, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("check").arg(&path).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && stderr.contains("E0046") && stderr.matches("Error").count() == 1, "{case}: {stderr}");
    }
}

#[test]
fn a_proven_range_of_text_still_stops_inside_a_character() {
    let src = r#"
fn head(s: Str) -> Str { if s.byte_len() >= 2 { s[..2] } else { "" } }
fn main() {
    let io = BlockingIo.new()
    io.println(head("abc"))
    io.println(head("aéb"))
    io.println("not here")
}
"#;
    let out = Command::new(compile_binary("bce_text_cut", src)).output().unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!out.status.success() && stdout.trim() == "ab" && stderr.contains("inside a character"), "{stdout}{stderr}");
}

#[test]
fn lists_in_tuples_that_change_are_not_proven() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("bce_tuple_changes");
    std::fs::create_dir_all(&dir).unwrap();
    for (case, src) in [
        (
            "callpart",
            r#"
@cold
fn h(inout l: List[i64]) { l.clear() }
fn f(inout v: (i64, List[i64])) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        h(&v.1) }
    s }
fn main() { }
"#,
        ),
        (
            "ifmerge",
            r#"
fn f(w: List[i64], k: bool) -> i64 { var t = (w.clone(), 1)
    let n = t.0.len()
    if k { t = (List.new(), 1) }
    var s = 0
    for i in 0..n { s += t.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "pop",
            r#"
fn f(inout v: (i64, List[i64])) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        let _ = v.1.pop() }
    s }
fn main() { }
"#,
        ),
        (
            "destruct",
            r#"
fn f(w: List[i64]) -> i64 { var t = (w.clone(), w.clone())
    t.1.clear()
    let (a, b) = t
    var s = 0
    for i in 0..a.len() { s += b[i] }
    s }
fn main() { }
"#,
        ),
        (
            "lenself",
            r#"
fn f(inout v: (usize, List[i64])) -> i64 { v.0 = v.1.len()
    var s = 0
    v.1.clear()
    for i in 0..v.0 { s += v.1[i] }
    s }
fn main() { }
"#,
        ),
        (
            "samelen",
            r#"
fn f(a: List[i64], b: List[i64]) -> i64 { var t = (a.clone(), b.clone())
    var s = 0
    for i in 0..t.0.len() { s += t.1[i] }
    s }
fn main() { }
"#,
        ),
        (
            "swaplists",
            r#"
fn f(a: List[i64], b: List[i64]) -> i64 { let t = (a.clone(), b.clone())
    let u = (t.1.clone(), t.0.clone())
    var s = 0
    for i in 0..a.len() { s += u.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "matcharm",
            r#"
fn f(w: List[i64], k: i64) -> i64 { var t = (w.clone(), 1)
    let n = t.0.len()
    match k { 0 => { t.0.clear() }, _ => { } }
    var s = 0
    for i in 0..n { s += t.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "breaks",
            r#"
fn f(w: List[i64], k: i64) -> i64 { var t = (w.clone(), 1)
    let n = t.0.len()
    loop { t.0 = List.new()
        break }
    var s = 0
    for i in 0..n { s += t.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "clear",
            r#"
fn f(inout v: (i64, List[i64])) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        v.1.clear() }
    s }
fn main() { }
"#,
        ),
        (
            "part",
            r#"
fn f(inout v: (i64, List[i64]), w: List[i64]) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        v.1 = w.clone() }
    s }
fn main() { }
"#,
        ),
        (
            "whole",
            r#"
fn f(inout v: (i64, List[i64]), w: List[i64]) -> i64 { var s = 0
    for i in 0..v.1.len() { s += v.1[i]
        v = (0, w.clone()) }
    s }
fn main() { }
"#,
        ),
        (
            "inner",
            r#"
fn f(w: List[i64]) -> i64 { var t = ((w.clone(), 1), 1)
    var s = 0
    for i in 0..t.0.0.len() { s += t.0.0[i]
        t.0 = (List.new(), 2) }
    s }
fn main() { }
"#,
        ),
        (
            "swap",
            r#"
fn f(inout v: (List[i64], List[i64])) -> i64 { var s = 0
    let n = v.0.len()
    swap(&v.0, &v.1)
    for i in 0..n { s += v.0[i] }
    s }
fn main() { }
"#,
        ),
        (
            "push",
            r#"
fn f(inout v: (i64, List[i64])) {
    for e in v.1 {
        v.1.push(e)
    }
}
fn main() {}
"#,
        ),
    ] {
        let path = dir.join(format!("{case}.pa"));
        std::fs::write(&path, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("check").arg(&path).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let code = if case == "push" { "E0041" } else { "E0046" };
        assert!(!out.status.success() && stderr.contains(code), "{case}: {stderr}");
    }
}
