//! Optimized-IR shape checks for MIR lowering: block-level `@fast_math` must reach every FP
//! construct, and small constant matches must not become indirect jumps.

use std::process::Command;

/// Builds and runs `src` (its asserts check results), and returns the optimized LLVM IR.
fn build_ir(tag: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pado_mir_shape_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("t.pa");
    let exe_file = dir.join(if cfg!(windows) { "t.exe" } else { "t" });
    std::fs::write(&pado_file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", "--emit-llvm"])
        .arg(&pado_file)
        .arg("-o")
        .arg(&exe_file)
        .output()
        .expect("run pado build");
    assert!(
        out.status.success(),
        "`{tag}` build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let run = Command::new(&exe_file).output().expect("run program");
    assert!(
        run.status.success(),
        "`{tag}` run failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");
    let _ = std::fs::remove_dir_all(&dir);
    ir
}

fn ir_fn<'a>(ir: &'a str, name: &str) -> &'a str {
    let needle = format!("@{name}(");
    let start = ir
        .match_indices("define ")
        .map(|(i, _)| i)
        .find(|&i| ir[i..].lines().next().unwrap().contains(&needle))
        .unwrap_or_else(|| panic!("no `@{name}` in IR:\n{ir}"));
    let end = ir[start..].find("\n}").unwrap();
    &ir[start..start + end]
}

/// Asserts that FP lines in `fast` carry `reassoc contract` and those in `strict` do not.
fn assert_fmf(ir: &str, fast: &str, strict: &str, op: &str) {
    let f = ir_fn(ir, fast);
    let s = ir_fn(ir, strict);
    let fp = |body: &str| -> Vec<String> {
        body.lines().filter(|l| l.contains(op)).map(str::to_string).collect()
    };
    let (fl, sl) = (fp(f), fp(s));
    assert!(!fl.is_empty() && !sl.is_empty(), "no `{op}` found:\n{f}\n{s}");
    assert!(
        fl.iter().all(|l| l.contains("reassoc contract")),
        "`{fast}` lost block-level `@fast_math` on `{op}`:\n{f}"
    );
    assert!(
        sl.iter().all(|l| !l.contains("reassoc") && !l.contains("contract")),
        "`{strict}` must stay strict on `{op}`:\n{s}"
    );
}

#[test]
fn block_fast_math_reaches_vector_for_sqrt_and_simd_ops() {
    let src = r#"
@cold
fn vf_fast(xs: List[f64], inout out: List[f64], a: f64) {
    let n = xs.len()
    assert(out.len() == n)
    @fast_math {
        vector for i in 0usize..n {
            out[i] = xs[i] * a + 1.0
        }
    }
}

@cold
fn vf_strict(xs: List[f64], inout out: List[f64], a: f64) {
    let n = xs.len()
    assert(out.len() == n)
    vector for i in 0usize..n {
        out[i] = xs[i] * a + 1.0
    }
}

@cold
fn sqrt_fast(x: f64) -> f64 {
    var r = 0.0
    @fast_math {
        r = sqrt(x)
    }
    r
}

@cold
fn sqrt_strict(x: f64) -> f64 {
    sqrt(x)
}

@cold
fn simd_fast(x: f64, y: f64) -> f64 {
    let v = Simd[f64, 4].from(x, y, x, y)
    var r = 0.0
    @fast_math {
        r = v.sum()
    }
    r
}

@cold
fn simd_strict(x: f64, y: f64) -> f64 {
    let v = Simd[f64, 4].from(x, y, x, y)
    v.sum()
}

fn main() {
    var xs = List[f64].new()
    var out = List[f64].new()
    for i in 0usize..37usize {
        xs.push(i.to_f64())
        out.push(0.0)
    }
    vf_fast(xs, &out, 2.0)
    assert(out[checked 36usize] == 73.0)
    vf_strict(xs, &out, 3.0)
    assert(out[36usize] == 109.0)
    assert(sqrt_fast(out[1usize]) == 2.0)
    assert(sqrt_strict(out[1usize]) == 2.0)
    assert(simd_fast(xs[checked 1usize], xs[checked 2usize]) == 6.0)
    assert(simd_strict(xs[1usize], xs[2usize]) == 6.0)
}
"#;
    let ir = build_ir("fmf", src);
    assert_fmf(&ir, "vf_fast", "vf_strict", " = fmul ");
    assert_fmf(&ir, "sqrt_fast", "sqrt_strict", "@llvm.sqrt.f64(");
    // The reduction may be expanded into shuffles + `fadd`; without FMF it stays an ordered chain.
    let fast = ir_fn(&ir, "simd_fast");
    let strict = ir_fn(&ir, "simd_strict");
    assert!(fast.contains("reassoc"), "SIMD `sum` lost block `@fast_math`:\n{fast}");
    assert!(!strict.contains("reassoc"), "strict SIMD `sum` got FMF:\n{strict}");
}

/// `x == A || x == B` chains next to another test of the same value used to merge into one
/// switch, lowered as an indirect jump that mispredicts on random input (k-nucleotide).
#[test]
fn small_const_match_in_loop_has_no_switch() {
    let src = r#"
fn encode_base(b: u8) -> u8 {
    if b == 97u8 || b == 65u8 {
        0u8
    } else if b == 99u8 || b == 67u8 {
        1u8
    } else if b == 103u8 || b == 71u8 {
        2u8
    } else {
        3u8
    }
}

@cold
fn encode_all(raw: Slice[u8]) -> Bytes {
    var seq = Bytes.with_capacity(raw.len())
    for b in raw.iter() {
        if b == 62u8 {
            break
        }
        if b != 10u8 && b != 13u8 {
            seq.push(encode_base(b))
        }
    }
    seq
}

fn main() {
    let text = "ACGT\nacgtN>AC".to_string()
    let out = encode_all(text.as_bytes())
    let got = out.as_slice()
    assert(got.len() == 9usize)
    assert(got[0usize] == 0u8 && got[1usize] == 1u8 && got[2usize] == 2u8 && got[3usize] == 3u8)
    assert(got[4usize] == 0u8 && got[5usize] == 1u8 && got[6usize] == 2u8 && got[7usize] == 3u8)
    assert(got[8usize] == 3u8)
}
"#;
    let ir = build_ir("constmatch", src);
    let f = ir_fn(&ir, "encode_all");
    assert!(!f.contains("@encode_base("), "expected inlining:\n{f}");
    // A switch on the rare separators (`>`, newlines) is fine; one on the bases is not.
    for base in [97, 65, 99, 67, 103, 71] {
        assert!(
            !f.contains(&format!(" {base}, label ")),
            "base {base} is a switch case:\n{f}"
        );
    }
}

/// Eager evaluation applies only to compares that cannot trap: an indexing right side must
/// still be skipped when the left side decides.
#[test]
fn short_circuit_still_skips_trapping_rhs() {
    let src = r#"
@cold
fn at_end_or_zero(xs: Slice[u8], i: usize) -> bool {
    i >= xs.len() || xs[i] == 0u8
}

@cold
fn both(a: i64, b: i64) -> bool {
    a > 3 && b != 7
}

@cold
fn either(a: i64, flag: bool) -> bool {
    flag || a == 5
}

fn main() {
    var b = Bytes.with_capacity(4usize)
    b.push(0u8)
    b.push(1u8)
    assert(at_end_or_zero(b.as_slice(), 0usize))
    assert(!at_end_or_zero(b.as_slice(), 1usize))
    assert(at_end_or_zero(b.as_slice(), 99usize))
    assert(both(4, 8) && !both(4, 7) && !both(3, 8) && !both(3, 7))
    assert(either(5, false) && either(1, true) && !either(1, false))
}
"#;
    build_ir("shortcircuit", src);
}

/// A `defer` runs with the float mode of the place it was written, not of the exit that runs it.
#[test]
fn defer_keeps_the_float_mode_of_its_own_scope() {
    let src = r#"
@cold
fn strict_defer(inout out: f64, a: f64, b: f64, early: bool) {
    defer {
        out = out + a * b
    }
    @fast_math {
        if early {
            return
        }
    }
    out = 1.0
}

@cold
fn fast_defer(inout out: f64, a: f64, b: f64, early: bool) {
    @fast_math {
        defer {
            out = out + a * b
        }
        if early {
            return
        }
    }
    out = out * 2.0
}

@cold
fn strict_errdefer(inout out: f64, a: f64, b: f64, fail: bool) -> Result[i64, i64] {
    errdefer {
        out = out + a * b
    }
    @fast_math {
        if fail {
            return Err(1)
        }
    }
    Ok(0)
}

fn main() {
    var x = 5.0
    strict_defer(&x, 2.0, 3.0, true)
    assert(x == 11.0)
    strict_defer(&x, 2.0, 3.0, false)
    assert(x == 7.0)
    fast_defer(&x, 2.0, 3.0, true)
    assert(x == 13.0)
    fast_defer(&x, 2.0, 3.0, false)
    assert(x == 38.0)
    assert(strict_errdefer(&x, 2.0, 3.0, true).is_err())
    assert(x == 44.0)
    assert(strict_errdefer(&x, 2.0, 3.0, false).is_ok())
    assert(x == 44.0)
}
"#;
    let ir = build_ir("defer", src);
    let fp = |name: &str| -> Vec<String> {
        ir_fn(&ir, name)
            .lines()
            .filter(|l| l.contains(" = fmul ") || l.contains(" = fadd "))
            .map(str::to_string)
            .collect()
    };
    for name in ["strict_defer", "strict_errdefer"] {
        let ops = fp(name);
        assert!(!ops.is_empty(), "no FP ops in `{name}`:\n{ir}");
        assert!(
            ops.iter().all(|l| !l.contains("reassoc")),
            "`{name}`: `@fast_math` leaked into an outer `defer`:\n{ops:#?}"
        );
    }
    assert!(
        fp("fast_defer").iter().any(|l| l.contains("reassoc contract")),
        "`defer` inside `@fast_math` lost its flags:\n{ir}"
    );
}

/// The result of a `match`, an `if` or a block at the end of a function goes to the caller without a
/// copy on the way, after which locals are dropped and `defer` runs.
#[test]
fn large_results_are_made_in_the_return_place() {
    let ir = build_ir(
        "return_place",
        r#"type Big { name: String, a: i64, b: i64, c: i64, d: i64, e: i64, f: i64 }

// Not inlined, as `pick`.
@cold
fn big(name: Str, n: i64) -> Big {
    Big(name: name.to_string(), a: n, b: n + 1, c: n + 2, d: n + 3, e: n + 4, f: n + 5)
}

@cold
fn pick(k: i64) -> Big {
    match k {
        0 => big("zero", 0),
        1 => if k == 1 { big("one", 1) } else { big("no", 9) },
        2 => return big("two", 2)
        _ => {
            let n = k * 2
            big("more", n)
        }
    }
}

// The argument is dropped after the call, and `defer` sees the locals as they were.
fn with_locals(k: i64, inout log: List[i64]) -> Big {
    let text = f"local {k}".to_string()
    defer { log.push(text.byte_len().wrapping_to_i64()) }
    match k {
        0 => {
            let inner = f"{text} inner".to_string()
            defer { log.push(inner.byte_len().wrapping_to_i64()) }
            big(inner.as_str(), 5)
        }
        _ => { big(text.as_str(), k) }
    }
}

fn tried(k: i64, inout log: List[i64]) -> Result[Big, String] {
    errdefer { log.push(-1) }
    match k {
        0 => Ok(big("ok", 1)),
        1 => Err("one".to_string()),
        _ => {
            let b = tried(k - 1, &log)?
            Ok(b)
        }
    }
}

fn main() {
    let zero = pick(0)
    assert(zero.name.as_str() == "zero")
    let one = pick(1)
    assert(one.name.as_str() == "one" && one.f == 6)
    let two = pick(2)
    assert(two.name.as_str() == "two" && two.a == 2)
    let more = pick(5)
    assert(more.name.as_str() == "more" && more.a == 10)
    var log = List[i64].new()
    let l = with_locals(0, &log)
    assert(l.name.as_str() == "local 0 inner" && l.a == 5)
    let m = with_locals(12, &log)
    assert(m.name.as_str() == "local 12" && m.a == 12)
    assert(log.len() == 3 && log[0] == 13 && log[1] == 7 && log[2] == 8)
    log.clear()
    let ok = tried(0, &log).unwrap()
    assert(ok.a == 1 && log.is_empty())
    match tried(3, &log) {
        Ok(_) => assert(false),
        Err(e) => assert(e.as_str() == "one"),
    }
    assert(log.len() == 3)
}
"#,
    );
    let pick = ir_fn(&ir, "pick");
    assert_eq!(pick.replace("%result", "%0").matches("@big(ptr %0,").count(), 4, "not all calls write to the result:\n{pick}");
    assert!(!pick.contains("alloca %Big"), "a copy on the way:\n{pick}");
}

/// Two values of different variants are different after one comparison, however many variants there are.
#[test]
fn derived_eq_compares_variants_first() {
    let plain: Vec<String> = (0..40).map(|i| format!("V{i}")).collect();
    let src = format!(
        r#"@derive(Eq)
enum Kind {{ Name(String), Pair(i64, i64), {} }}

@derive(Eq)
enum One {{ Only(i64) }}

@derive(Eq)
enum Plain {{ A, B, C }}

fn main() {{
    let name = Kind.Name("a".to_string())
    assert(name == Kind.Name("a".to_string()) && name != Kind.Name("b".to_string()))
    assert(name != Kind.V3 && Kind.V3 != name && Kind.V3 == Kind.V3 && Kind.V3 != Kind.V4)
    assert(Kind.Pair(1, 2) == Kind.Pair(1, 2) && Kind.Pair(1, 2) != Kind.Pair(1, 3))
    assert(One.Only(1) == One.Only(1) && One.Only(1) != One.Only(2))
    let all = [Plain.A, Plain.B, Plain.C]
    for i in 0..3 {{
        for j in 0..3 {{ assert((all[i] == all[j]) == (i == j)) }}
    }}
    let io = BlockingIo.new()
    var kinds = List[Kind].new()
    for i in 0..io.args().len() {{ kinds.push(if i == 0 {{ Kind.V7 }} else {{ Kind.V8 }}) }}
    assert(kinds.iter().all(fn(k) => k == Kind.V7))
}}
"#,
        plain.join(", ")
    );
    let ir = build_ir("derived_eq", &src);
    assert!(!ir.contains("i32 30, label"), "a jump by variant:\n{ir}");
}

/// A function that calls itself does its base case where it calls: `compiler/code/base_cases.cpp`.
#[test]
fn base_cases_of_a_recursion_need_no_call() {
    let ir = build_ir(
        "base_cases",
        r#"
use std.mem.Region
use std.mem.RegionId

@derive(Clone)
type Node { left: RegionId[Node], right: RegionId[Node] }

fn make(inout r: Region, depth: i64) -> RegionId[Node] {
    if depth == 0 {
        return r.alloc_id(Node(left: RegionId[Node].invalid(), right: RegionId[Node].invalid()))
    }
    let left = make(&r, depth - 1)
    let right = make(&r, depth - 1)
    r.alloc_id(Node(left: left, right: right))
}

fn count(r: Region, id: RegionId[Node]) -> i64 {
    let n = r.get(id)
    if !n.left.is_valid() { return 1 }
    1 + count(r, n.left) + count(r, n.right)
}

// Two tests, and the leaves have an order.
fn walk(inout out: SliceMut[i64], inout at: usize, n: i64) {
    if n < 0 { return }
    if n < 2 {
        out[checked at] = n
        at += 1
        return
    }
    walk(&out, &at, n - 1)
    out[checked at] = n * 10
    at += 1
    walk(&out, &at, n - 3)
}

// The tests are in a loop, and the call is in it too.
fn skip(inout out: SliceMut[i64], from: usize, n: i64) -> i64 {
    var i = from
    var sum: i64 = 0
    while i < out.len() {
        out[i] += n
        if n > 0 { sum += skip(&out, i + 1usize, n - 1) }
        i += 1usize
    }
    sum + 1
}

fn main() {
    let nodes = region r {
        let root = make(&r, 9)
        count(r, root)
    }
    assert(nodes == 1023)

    var out = List[i64].filled(16, 0)
    var at = 0usize
    var to = out.as_slice_mut()
    walk(&to, &at, 5)
    let expected = [1, 20, 30, 0, 40, 1, 50, 1, 20]
    assert(at == expected.len())
    for i in 0usize..at { assert(to[checked i] == expected[checked i]) }

    var all = List[i64].filled(5, 0)
    var each = all.as_slice_mut()
    assert(skip(&each, 0usize, 2) == 16)
    let added = [2, 3, 4, 5, 6]
    for i in 0usize..5usize { assert(each[checked i] == added[checked i]) }
}
"#,
    );
    // More than its own two nodes: leaves in place of calls.
    let make = ir_fn(&ir, "make");
    assert!(make.matches("@Region__bump_alloc_slow(").count() > 2, "{make}");
}
