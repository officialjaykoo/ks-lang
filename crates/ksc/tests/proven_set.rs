//! The accesses that the prover always proves, whatever the code around them is. The set is
//! written down in `ks_mir/src/passes/bounds.rs`. A case here may never become unproven: only add.

use std::process::Command;

/// Each case is what stands in `f`; `NOISE` is replaced by code that has nothing to do with it.
const CASES: &[(&str, &str)] = &[
    ("condition", "NOISE\n if i < xs.len() { s = s + xs[i] }\n NOISE"),
    ("early_return", "if i >= xs.len() { return 0 }\n NOISE\n s = s + xs[i]\n NOISE"),
    ("two_conditions", "if a < xs.len() && b < xs.len() {\n NOISE\n s = s + xs[a] + xs[b]\n }\n NOISE"),
    ("whole_list", "NOISE\n for j in 0..xs.len() {\n NOISE\n s = s + xs[j]\n }\n NOISE"),
    ("asserted_end", "assert(a <= xs.len())\n NOISE\n for j in 0..a { s = s + xs[j] }\n NOISE"),
    ("copied_length", "let m = xs.len()\n NOISE\n for j in 0..m { s = s + xs[j] }\n NOISE"),
    ("chain", "assert(a <= b)\n assert(b <= c)\n NOISE\n assert(c <= xs.len())\n if i < a {\n NOISE\n s = s + xs[i]\n }\n NOISE"),
    ("chain_backwards", "assert(c <= xs.len())\n assert(b <= c)\n NOISE\n assert(a <= b)\n if i < a {\n NOISE\n s = s + xs[i]\n }\n NOISE"),
    ("same_length", "assert(xs.len() == ys.len())\n NOISE\n for j in 0..xs.len() { s = s + ys[j] }\n NOISE"),
    ("while_counter", "var j = 0usize\n NOISE\n while j < xs.len() {\n NOISE\n s = s + xs[j]\n j = j + 1usize\n }\n NOISE"),
    ("offsets", "if xs.len() > 2usize && i < xs.len() - 2usize {\n NOISE\n s = s + xs[i] + xs[i + 1usize] + xs[i + 2usize]\n }\n NOISE"),
    ("one_before", "NOISE\n for j in 1..xs.len() { s = s + xs[j - 1usize] }\n NOISE"),
    ("inner_loop", "NOISE\n for j in 0..xs.len() {\n for k in 0..j {\n NOISE\n s = s + xs[k]\n }\n }\n NOISE"),
    ("part", "if a <= b && b <= xs.len() {\n NOISE\n let p = xs[a..b]\n if p.len() > 0usize { s = s + p[0] }\n }\n NOISE"),
    ("array", "let t = [1, 2, 3, 4]\n NOISE\n if i < 4usize { s = s + t[i] }\n NOISE"),
    ("requires", "if a <= xs.len() {\n NOISE\n s = s + first(xs, a, q, r)\n }\n NOISE"),
    ("par_for", "NOISE\n let z = par for j in 0..xs.len() reduce(+: 0) { xs[j] }\n s = s + z\n NOISE"),
    ("par_for_end", "assert(a <= xs.len())\n NOISE\n let z = par for j in 0..a reduce(+: 0) { xs[j] }\n s = s + z\n NOISE"),
];

/// Loops, products and comparisons with the numbers of the case, `copies` times.
fn noise(copies: usize, next: &mut usize) -> String {
    let mut out = String::new();
    for _ in 0..copies {
        let n = *next;
        *next += 1;
        out += &format!(
            "var t{n} = 0usize
    for u{n} in 0..q {{
        for w{n} in 0..r {{
            if u{n} * r + w{n} < ys.len() && w{n} < b {{ t{n} = t{n} + u{n} * w{n} }}
        }}
    }}
    if t{n} < a && c <= t{n} {{ s = s + 1 }}
    "
        );
    }
    out
}

fn unproven(name: &str, case: &str, copies: usize) -> String {
    let src = format!(
        "\
fn first(xs: List[i64], n: usize, q: usize, r: usize) -> i64 requires n <= xs.len() {{
    var s = 0
    for j in 0..n {{ s = s + xs[j] }}
    s
}}
fn f(xs: List[i64], ys: List[i64], a: usize, b: usize, c: usize, i: usize, q: usize, r: usize) -> i64 {{
    var s = 0
    {case}
    s
}}
fn main() {{
    let n = env.args().len()
    let xs = List[i64].filled(n, 1)
    let ys = List[i64].filled(n, 1)
    assert(f(xs, ys, n, n, n, n, n, n) >= 0)
}}
"
    );
    let mut parts = src.split("NOISE");
    let mut text = parts.next().unwrap().to_string();
    let mut next = 0;
    for part in parts {
        text += &noise(copies, &mut next);
        text += part;
    }
    let dir = std::env::temp_dir().join(format!("ks_proven_set_{name}_{copies}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.ks");
    std::fs::write(&path, &text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["check", "--unproven"]).arg(&path).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{name}: {}\n{text}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap().replace("\r\n", "\n")
}

fn stays_proven(copies: usize) {
    let lost: Vec<String> = CASES
        .iter()
        .map(|(name, case)| (name, unproven(name, case, copies)))
        .filter(|(_, text)| text != "runtime checks left: 0\n")
        .map(|(name, text)| format!("{name}: {text}"))
        .collect();
    assert!(lost.is_empty(), "with {copies} unrelated parts:\n{}", lost.join("\n"));
}

#[test]
fn the_set_is_proven() {
    stays_proven(0);
}

#[test]
fn the_set_is_proven_next_to_unrelated_code() {
    stays_proven(1);
}

#[test]
fn the_set_is_proven_next_to_much_unrelated_code() {
    stays_proven(6);
}

#[test]
fn one_step_too_far_is_not_proven() {
    for (name, case) in [
        ("too_far", "if i <= xs.len() { s = s + xs[i] }\n NOISE"),
        ("other_list", "NOISE\n for j in 0..xs.len() { s = s + ys[j] }"),
        ("broken_chain", "assert(a <= b)\n assert(c <= xs.len())\n NOISE\n if i < a { s = s + xs[i] }"),
    ] {
        assert_eq!(unproven(name, case, 1).lines().last(), Some("runtime checks left: 1"), "{name}");
    }
}
