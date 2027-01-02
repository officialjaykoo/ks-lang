//! The accesses that the prover always proves, whatever the code around them is. The set is
//! written down in `compiler/prove/prover.pa`. A case here may never become unproven: only add.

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

/// A check before a call that is always true goes, and the call then has to prove the same without it.
#[test]
fn a_checked_call_after_a_search_compiles() {
    let file = std::env::temp_dir().join(format!("pado_search_{}.pa", std::process::id()));
    let code = "fn add(x: i64, inout all: List[i64]) {\n var (low, high) = (0usize, all.len())\n while low < high {\n let middle = low + (high - low) / 2\n \
                if all[checked middle] < x { low = middle + 1 } else { high = middle }\n }\n all.insert(checked low, x)\n}\n\
                fn main() {\n var all = List[i64].new()\n for x in [5, 1, 9][..] { add(x, &all) }\n assert(all[checked 0] == 1 && all[checked 2] == 9)\n}\n";
    std::fs::write(&file, code).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["run", file.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_file(&file);
}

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
    let n = BlockingIo.new().args().len()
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
    let dir = std::env::temp_dir().join(format!("pado_proven_set_{name}_{copies}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.pa");
    std::fs::write(&path, &text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["check", "--unproven"]).arg(&path).output().unwrap();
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

/// Functions and whether everything in them is proven. If not, what the message says. Each is called
/// with numbers around the ends of the list and of `usize`, so a wrong proof would read past it.
const WRITTEN: &[(&str, &str, Option<&str>)] = &[
    // The same expression twice.
    ("sum_twice", "if i + 1 < xs.len() { s += xs[i + 1] }", None),
    ("sum_in_loop", "var k = 0usize\n while k + 1 < xs.len() { s += xs[k + 1]\n k += 1 }", None),
    ("sum_of_two", "if i + h < xs.len() { s += xs[i + h] }", None),
    ("sum_named", "let j = i + 1\n if j < xs.len() { s += xs[i + 1] }", None),
    ("nested", "if i * 3 + h < xs.len() { s += xs[i * 3 + h] }", None),
    ("product", "if i * 3 < xs.len() { s += xs[i * 3] }", None),
    ("shift_and_mask", "if (i << 2) & 63 < xs.len() { s += xs[(i << 2) & 63] }", None),
    ("cast", "if (x ^ 1).wrapping_to_usize() < xs.len() { s += 1 }\n if (x + 1).wrapping_to_usize() < xs.len() { s += xs[(x + 1).wrapping_to_usize()] }", None),
    ("early", "if i + 1 >= xs.len() { return 0 }\n s += xs[i + 1]", None),
    ("lengths", "if i < xs.len() - h { s += 1 }\n if xs.len() - h < xs.len() { s += xs[xs.len() - h] }", None),
    ("changed", "var k = i\n if k + 1 < xs.len() { k += 1\n s += xs[k + 1] }", Some("k + 1 < xs.len()")),
    ("changed_after", "var k = i\n if k + 1 < xs.len() { s += xs[k + 1]\n k += 1\n s += xs[k + 1] }", Some("k + 1 < xs.len()")),
    ("changed_on_one_way", "var k = i\n if k + 1 < xs.len() { if h > 2 { k += 1 }\n s += xs[k + 1] }", Some("k + 1 < xs.len()")),
    ("changed_in_loop", "var k = i\n if k + 1 < xs.len() { for r in 0..h { s += xs[k + 1]\n k += 1 } }", Some("k + 1 < xs.len()")),
    ("changed_list", "var ys = xs.clone()\n if i + 1 < ys.len() { let _ = ys.pop()\n s += ys[i + 1] }", Some("i + 1 < ys.len()")),
    ("other_sum", "if i + 1 < xs.len() { s += xs[i + 2] }", Some("i + 2 < xs.len()")),
    ("wrapped_part", "if i + 1 < xs.len() { s += xs[i] }", Some("`i + 1` may wrap")),
    ("wrapped_smaller", "if i + 2 < xs.len() { s += xs[i + 1] }", Some("i + 1 < xs.len()")),
    ("narrow", "let n = i.wrapping_to_u32()\n if (n + 1).wrapping_to_usize() < xs.len() { s += xs[n.wrapping_to_usize() + 1] }", Some("< xs.len()")),
    // A mask that is not below zero.
    ("mask", "let t = List[i64].filled(16, 1)\n s += t[(x & 15).wrapping_to_usize()]", None),
    ("mask_first", "let t = List[i64].filled(16, 1)\n s += t[(15 & x).wrapping_to_usize()]", None),
    ("mask_array", "var t: Array[i64, 16] = Array.filled(1)\n s += t[(x & 15).wrapping_to_usize()]", None),
    ("mask_assigned", "let t = List[i64].filled(16, 1)\n var k = x\n k &= 15\n s += t[k.wrapping_to_usize()]", None),
    ("mask_by_number", "let t = List[i64].filled(16, 1)\n let m = x.wrapping_to_i32()\n if m >= 0 && m < 16 { s += t[(-m & m).wrapping_to_usize()] }", None),
    ("mask_too_wide", "let t = List[i64].filled(16, 1)\n s += t[(x & 16).wrapping_to_usize()]", Some("< t.len()")),
    ("mask_below_zero", "let t = List[i64].filled(16, 1)\n s += t[(x & -16).wrapping_to_usize()]", Some("< t.len()")),
    ("mask_by_any", "let t = List[i64].filled(16, 1)\n if x < 16 { s += t[(x & (0 - x)).wrapping_to_usize()] }", Some("< t.len()")),
    // Two halves.
    ("half", "let m = xs.len() / 2\n for k in 0..m { s += xs[m + k] }", None),
    ("half_turned", "let m = xs.len() / 2\n for k in 0..m { s += xs[k + m] }", None),
    ("half_condition", "if h <= xs.len() / 2 && i < h { s += xs[h + i] }", None),
    ("half_bounded", "if h <= xs.len() && 2 * h <= xs.len() && i < h { s += xs[h + i] }", None),
    ("last_third", "let m = xs.len() / 3\n for k in 0..m { s += xs[k] + xs[2 * m + k] }", None),
    ("half_wraps", "if 2 * h <= xs.len() && i < h { s += xs[h + i] }", Some("`2 * h` may wrap, so comparing it proves nothing about `h`: write `h <= xs.len() / 2`")),
    ("half_wraps_turned", "if xs.len() >= h * 2 && i < h { s += xs[i + h] }", Some("`h * 2` may wrap")),
    ("half_too_far", "let m = xs.len() / 2\n for k in 0..m { s += xs[m + k + 1] }", Some("< xs.len()")),
    ("half_equal", "let m = xs.len() / 2\n if i <= m { s += xs[m + i] }", Some("m + i < xs.len()")),
];

#[test]
fn what_is_written_twice_masked_or_halved() {
    let dir = std::env::temp_dir().join(format!("pado_written_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut wrong = Vec::new();
    let head = |name: &str, code: &str| format!("fn {name}(xs: List[i64], i: usize, h: usize, x: i64) -> i64 {{\n var s = 0\n {code}\n s\n}}\n");
    let pado = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(args).env("NO_COLOR", "1").output().unwrap();
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (mut all, mut calls) = (String::new(), String::new());
    for (name, code, message) in WRITTEN {
        let file = dir.join(format!("{name}.pa"));
        let text = head(name, code);
        std::fs::write(&file, format!("{text}fn main() {{ let xs = List[i64].filled(9, 1)\n assert({name}(xs, 1, 1, 1) >= 0) }}\n")).unwrap();
        let (ok, said) = pado(&["check", file.to_str().unwrap()]);
        let as_wanted = match message {
            None => ok,
            Some(message) => !ok && said.contains("E0046") && said.contains(message),
        };
        if !as_wanted {
            wrong.push(format!("{name}: {code}\n{said}"));
        }
        if message.is_none() {
            all += &text;
            calls += &format!(" t += {name}(xs, i, h, x)\n");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // What is proven runs with every number that may wrap.
    let file = dir.join("all.pa");
    let exe = dir.join("all.exe");
    let main = format!(
        "fn main() {{\n let one = BlockingIo.new().args().len()\n var near = List[usize].new()\n for k in 0usize..12usize {{ near.push(k * one)\n near.push(0usize - k * one)\n \
         near.push((1usize << 63) + k * one)\n near.push((1usize << 63) - k * one)\n near.push(0usize - (1usize << 62) + k * one) }}\n var t = 0\n \
         for n in 0usize..11usize {{ let xs = List[i64].filled(n * one, 1)\n for i in near {{ for h in near {{ let x = i.wrapping_to_i64()\n{calls} }} }} }}\n \
         assert(t > 0)\n}}\n"
    );
    std::fs::write(&file, all + &main).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", file.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success() && run.stderr.is_empty(), "{}", String::from_utf8_lossy(&run.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pado_check_proofs_emits_runtime_checks() {
    let dir = std::env::temp_dir().join(format!("pado_check_proofs_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.pa");
    let exe_plain = dir.join("plain.exe");
    let exe_chk = dir.join("chk.exe");
    let src = r#"
fn need(xs: Slice[i64], i: usize) -> i64 requires i < xs.len() {
    xs[i]
}
fn work(xs: Slice[i64], d: i64) -> i64 {
    var s = 0
    for i in 0..xs.len() { s += xs[i] }
    if xs.len() >= 2 {
        let p = xs[1..xs.len()]
        s += need(p, 0)
    }
    if d > 0 { s += 100 / d }
    s
}
fn main() {
    let n = BlockingIo.new().args().len() + 2
    let a = List[i64].filled(n, 10)
    assert(work(a.as_slice(), n.wrapping_to_i64() + 2) > 0)
}
"#;
    std::fs::write(&file, src).unwrap();

    let raw_plain = dir.join("plain.raw.ll");
    let raw_chk = dir.join("chk.raw.ll");
    let plain = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", file.to_str().unwrap(), "-o", exe_plain.to_str().unwrap(), &format!("--raw={}", raw_plain.display())])
        .env_remove("PADO_CHECK_PROOFS")
        .output()
        .unwrap();
    assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
    let ll_plain = std::fs::read_to_string(&raw_plain).unwrap();
    assert!(!ll_plain.contains("proof is wrong"), "plain build must not contain proof-check strings");

    let chk = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", file.to_str().unwrap(), "-o", exe_chk.to_str().unwrap(), &format!("--raw={}", raw_chk.display())])
        .env("PADO_CHECK_PROOFS", "1")
        .output()
        .unwrap();
    assert!(chk.status.success(), "{}", String::from_utf8_lossy(&chk.stderr));
    let ll_chk = std::fs::read_to_string(&raw_chk).unwrap();
    assert!(ll_chk.contains("proof is wrong: index"), "missing index proof check in IR");
    assert!(ll_chk.contains("proof is wrong: range"), "missing range proof check in IR");
    assert!(ll_chk.contains("proof is wrong: division by zero"), "missing division proof check in IR");
    assert!(ll_chk.contains("proof is wrong: this call requires"), "missing requires proof check in IR");

    let run = Command::new(&exe_chk).output().unwrap();
    assert!(run.status.success() && run.stderr.is_empty(), "{}", String::from_utf8_lossy(&run.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn eight_prover_patterns_and_nearest_wrong() {
    let dir = std::env::temp_dir().join(format!("pado_eight_patterns_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let ok_src = r#"
use std.collections.Table

@derive(Id, Copy, Eq)
type RowId { n: u32 }

type Boxed { xs: List[i64] }

fn need_lt(xs: Slice[i64], n: usize) -> i64 requires n < xs.len() {
    xs[n]
}

fn p1_search(s: Slice[u8], xs: Slice[i64], text: Str, owned: String) -> i64 {
    var acc = 0i64
    acc += match s.find_byte(61u8) { Some(i) => s[i].to_i64(), None => 0 }
    acc += match xs.index_of(7) { Some(i) => xs[i], None => 0 }
    acc += match text.find("=") {
        Some(i) => text[..i].byte_len().wrapping_to_i64() + text[i + 1..].byte_len().wrapping_to_i64(),
        None => 0,
    }
    acc += match owned.find("=") {
        Some(i) => owned.as_str()[..i].byte_len().wrapping_to_i64() + owned.as_str()[i + 1..].byte_len().wrapping_to_i64(),
        None => 0,
    }
    acc
}

fn p2_enumerate(a: Slice[i64], b: Slice[i64]) -> i64 {
    if a.len() != b.len() { return 0 }
    var s = 0
    for (i, x) in a.iter().enumerate() { s += x * b[i] }
    s
}

fn p3_bsearch(xs: Slice[i64], x: i64) -> usize {
    var lo = 0usize
    var hi = xs.len()
    while lo < hi {
        let mid = lo + (hi - lo) / 2
        if xs[mid] < x { lo = mid + 1 } else { hi = mid }
    }
    lo
}

fn p4_filter_copy(xs: Slice[i64], inout out: List[i64]) -> usize {
    if out.len() < xs.len() { return 0 }
    var n = 0usize
    for i in 0..xs.len() {
        if xs[i] > 0 {
            out[n] = xs[i]
            n += 1
        }
    }
    n
}

fn p5_split(o: SliceMut[i64], k: usize) -> i64 {
    let n = o.len()
    if k > n { return 0 }
    let (a, b) = o.split_at_mut(k)
    var s = 0
    for i in 0..k { s += a[i] }
    for i in 0..n - k { s += b[i] }
    s
}

fn p6_as_slice(o: SliceMut[i64], n: usize) -> i64 {
    if n >= o.len() { return 0 }
    need_lt(o.as_slice(), n)
}

fn p7_par_field(inout g: Boxed) {
    par for i in 0..g.xs.len() { g.xs[i] = 2 }
}

fn p8_table_ids(inout t: Table[RowId, i64]) -> i64 {
    var s = 0
    for id in t.ids() {
        s += t[id]
        t[id] = s
        let _ = t.push(s)
    }
    s
}

fn main() {
    let txt = "ab=cde"
    let owned = "x=yz".to_string()
    let xs = [1, 3, 7, 9]
    assert(p1_search(txt.as_bytes(), xs[..], txt, owned) == 61 + 7 + 5 + 3)
    assert(p2_enumerate(xs[..], xs[..]) == 1 + 9 + 49 + 81)
    assert(p3_bsearch(xs[..], 7) == 2)
    assert(p3_bsearch(xs[..], 100) == 4)
    var out = List[i64].filled(4, 0)
    assert(p4_filter_copy(xs[..], &out) == 4)
    assert(p5_split(out.as_slice_mut(), 2) == 20)
    assert(p6_as_slice(out.as_slice_mut(), 3) == 9)
    var g = Boxed(xs: List[i64].filled(8, 0))
    p7_par_field(&g)
    assert(g.xs[checked 0] == 2 && g.xs[checked 7] == 2)
    var t = Table[RowId, i64].new()
    let _ = t.push(10)
    let _ = t.push(20)
    assert(p8_table_ids(&t) == 30)
    assert(t.len() == 4)
}
"#;
    let ok_file = dir.join("ok.pa");
    let ok_exe = dir.join("ok.exe");
    std::fs::write(&ok_file, ok_src).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", ok_file.to_str().unwrap(), "-o", ok_exe.to_str().unwrap()])
        .env("PADO_CHECK_PROOFS", "1")
        .output()
        .unwrap();
    assert!(built.status.success(), "ok.pa failed to build:\n{}", String::from_utf8_lossy(&built.stderr));
    let run = Command::new(&ok_exe).output().unwrap();
    assert!(run.status.success() && run.stderr.is_empty(), "ok.exe failed:\n{}", String::from_utf8_lossy(&run.stderr));

    let wrongs: &[(&str, &str)] = &[
        ("search_mutated", "fn f(inout xs: List[i64]) -> i64 {\n let o = xs.index_of(7)\n xs.clear()\n match o { Some(i) => xs[i], None => 0 }\n}\nfn main() {}"),
        ("search_other_slice", "fn f(a: Slice[u8], b: Slice[u8]) -> u8 {\n match a.find_byte(61u8) { Some(i) => b[i], None => 0 }\n}\nfn main() {}"),
        ("search_empty_needle", "fn f(s: Str) -> usize {\n match s.find(\"\") { Some(i) => s[i + 1..].byte_len(), None => 0 }\n}\nfn main() {}"),
        ("enumerate_shortened", "fn f(a: Slice[i64], inout b: List[i64]) -> i64 {\n if a.len() != b.len() { return 0 }\n var s = 0\n for (i, x) in a.iter().enumerate() { let _ = b.pop()\n s += x * b[i] }\n s\n}\nfn main() {}"),
        ("bsearch_le", "fn f(xs: Slice[i64], x: i64) -> usize {\n var lo = 0usize\n var hi = xs.len()\n while lo <= hi {\n let mid = lo + (hi - lo) / 2\n if xs[mid] < x { lo = mid + 1 } else { hi = mid }\n }\n lo\n}\nfn main() {}"),
        ("bsearch_hi_plus1", "fn f(xs: Slice[i64], x: i64) -> usize {\n var lo = 0usize\n var hi = xs.len()\n while lo <= hi {\n let mid = lo + (hi - lo) / 2\n if xs[mid] < x { lo = mid + 1 } else { hi = mid + 1 }\n }\n lo\n}\nfn main() {}"),
        ("counter_plus2", "fn f(xs: Slice[i64], inout out: List[i64]) {\n if out.len() < xs.len() { return }\n var n = 0usize\n for i in 0..xs.len() { if xs[i] > 0 { out[n] = xs[i]\n n += 2 } }\n}\nfn main() {}"),
        ("counter_inner_loop", "fn f(xs: Slice[i64], inout out: List[i64]) {\n if out.len() < xs.len() { return }\n var n = 0usize\n for i in 0..xs.len() { for _ in 0..2 { out[n] = xs[i]\n n += 1 } }\n}\nfn main() {}"),
        ("counter_shortened", "fn f(xs: Slice[i64], inout out: List[i64]) {\n if out.len() < xs.len() { return }\n var n = 0usize\n for i in 0..xs.len() { let _ = out.pop()\n out[n] = xs[i]\n n += 1 }\n}\nfn main() {}"),
        ("split_k_changed", "fn f(o: SliceMut[i64], k_in: usize) -> i64 {\n var k = k_in\n if k > o.len() { return 0 }\n let (a, _) = o.split_at_mut(k)\n k += 1\n var s = 0\n for i in 0..k { s += a[i] }\n s\n}\nfn main() {}"),
        ("as_slice_le", "fn need(xs: Slice[i64], n: usize) -> i64 requires n < xs.len() { xs[n] }\nfn f(o: SliceMut[i64], n: usize) -> i64 { if n <= o.len() { need(o.as_slice(), n) } else { 0 } }\nfn main() {}"),
        ("par_field_oob", "type G { xs: List[i64] }\nfn f(inout g: G) { par for i in 0..g.xs.len() + 1 { g.xs[i] = 2 } }\nfn main() {}"),
        ("table_other_id", "use std.collections.Table\n@derive(Id, Copy, Eq)\ntype R { n: u32 }\nfn f(a: Table[R, i64], b: Table[R, i64]) -> i64 { var s = 0\n for id in a.ids() { s += b[id] }\n s }\nfn main() {}"),
        ("table_truncated", "use std.collections.Table\n@derive(Id, Copy, Eq)\ntype R { n: u32 }\nfn f(inout t: Table[R, i64]) -> i64 { var s = 0\n for id in t.ids() { t.truncate(0)\n s += t[id] }\n s }\nfn main() {}"),
    ];
    let mut bad = Vec::new();
    for (name, src) in wrongs {
        let f = dir.join(format!("wrong_{name}.pa"));
        std::fs::write(&f, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["check", f.to_str().unwrap()])
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        if out.status.success() || !err.contains("E0046") {
            bad.push(format!("{name}: expected E0046, got ok={}\n{err}", out.status.success()));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
