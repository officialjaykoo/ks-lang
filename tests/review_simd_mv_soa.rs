//! Regression tests for Chunk 8 code review:
//! `Simd`, `multiversion`, `@soa`, and `@fast_math`.

use std::path::PathBuf;
use std::process::Command;

fn run_ok(tag: &str, src: &str, extra_args: &[&str]) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_rev_sms_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join(format!("{}.pa", tag.replace('-', "_")));
    let exe_file = dir.join(if cfg!(windows) {
        format!("{tag}.exe")
    } else {
        tag.to_string()
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&pado_file, src).unwrap();

    let mut args = vec![
        "build",
        pado_file.to_str().unwrap(),
        "-o",
        exe_file.to_str().unwrap(),
    ];
    args.extend_from_slice(extra_args);

    let build = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(&args)
        .output()
        .expect("run pado build");
    assert!(
        build.status.success(),
        "pado build failed for {tag}:\nstderr:\n{}",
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
fn simd_load_from_temporary_list_does_not_leak() {
    let src = r#"
fn make_vals() -> List[f64] {
    List[f64].filled(8usize, 3.5)
}

fn run_loads() {
    for _ in 0..10 {
        let v = Simd[f64, 4].load(make_vals(), checked 2usize)
        assert(v.sum() == 14.0)
    }
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    run_loads()
    assert(alloc_count() - a0 == 10usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("simd_temp_list_drop", src, &["--count-allocs"]);
}

#[test]
fn simd_table_lookup_16_works_under_baseline_x86_64_and_multiversion() {
    let src = r#"
@multiversion(avx2)
fn lookup_mv(tbl_in: Array[u8, 16], idx_in: Array[u8, 16]) -> u8 {
    let tbl = Simd[u8, 16].load(tbl_in, 0usize)
    let idx = Simd[u8, 16].load(idx_in, 0usize)
    let out = tbl.table_lookup_16(idx)
    out.get(0) + out.get(1) + out.get(2)
}

fn lookup_base(tbl_in: Array[u8, 16], idx_in: Array[u8, 16]) -> u8 {
    let tbl = Simd[u8, 16].load(tbl_in, 0usize)
    let idx = Simd[u8, 16].load(idx_in, 0usize)
    let out = tbl.table_lookup_16(idx)
    out.get(0) + out.get(1) + out.get(2)
}

fn main() {
    var tbl: Array[u8, 16] = Array.filled(0u8)
    for i in 0usize..16usize {
        tbl[i] = (i * 2usize).wrapping_to_u8()
    }
    var idx: Array[u8, 16] = Array.filled(0u8)
    idx[0usize] = 3u8
    idx[1usize] = 5u8
    idx[2usize] = 20u8 // out of range -> 0

    assert(lookup_base(tbl, idx) == 16u8)
    assert(lookup_mv(tbl, idx) == 16u8)
}
"#;
    // Must build cleanly on baseline `--target-cpu=x86-64` without illegal SSSE3 intrinsic.
    run_ok("simd_tbl16_x86_64", src, &["--target-cpu=x86-64"]);
}

#[test]
fn simd_store_inside_inout_closure_capture_works() {
    let src = r#"
fn main() {
    var dst = List[f64].filled(4usize, 0.0)
    let f = fn[&dst]() {
        let v = Simd[f64, 4].splat(7.0)
        v.store(&dst, checked 0usize)
    }
    f()
    assert(dst[checked 0usize] == 7.0)
    assert(dst[checked 3usize] == 7.0)
}
"#;
    run_ok("simd_store_closure_inout", src, &[]);
}

fn check_fails(tag: &str, src: &str, expected_substr: &str) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_rev_sms_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join(format!("{tag}.pa"));
    std::fs::write(&pado_file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["check", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado check");
    assert!(
        !out.status.success(),
        "{tag}: expected pado check to fail, but it succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(expected_substr),
        "{tag}: expected error containing `{expected_substr}`, got:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn soa_whole_element_let_value_call_and_method_without_corruption() {
    let src = r#"
@soa
type Particle {
    x: f64,
    y: f64,
}

impl Particle {
    fn sum(self) -> f64 {
        self.x + self.y
    }
}

@soa
type Item {
    name: String,
    val: i64,
}

fn inspect_item(it: Item) -> i64 {
    it.val + it.name.byte_len().wrapping_to_i64()
}

fn run_test() {
    var ps = List[Particle].new()
    ps.push(Particle(x: 1.0, y: 2.0))
    ps.push(Particle(x: 3.0, y: 4.0))
    assert(ps[0usize].sum() == 3.0)
    assert(ps[1usize].sum() == 7.0)
    var total = 0.0
    for p in ps {
        total += p.sum()
    }
    assert(total == 10.0)

    var items = List[Item].new()
    items.push(Item(name: String.from_str("ab"), val: 10))
    items.push(Item(name: String.from_str("cde"), val: 20))
    assert(inspect_item(items[0usize]) == 12)
    assert(inspect_item(items[1usize]) == 23)
    // Field-level inout method on @soa element must still work.
    items[0usize].name.push('!')
    assert(items[0usize].name.as_str() == "ab!")
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    run_test()
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("soa_whole_elem_let_call", src, &["--count-allocs"]);
}

#[test]
fn soa_whole_element_inout_rejected_with_e0037() {
    let bad_arg = r#"
@soa
type Particle {
    x: f64,
    y: f64,
}

fn bump(inout p: Particle) {
    p.x += 1.0
}

fn main() {
    var ps = List[Particle].new()
    ps.push(Particle(x: 1.0, y: 2.0))
    bump(&ps[0usize])
}
"#;
    check_fails("soa_inout_arg_e0037", bad_arg, "E0037");

    let bad_method = r#"
@soa
type Particle {
    x: f64,
    y: f64,
}

impl Particle {
    fn bump(inout self) {
        self.x += 1.0
    }
}

fn main() {
    var ps = List[Particle].new()
    ps.push(Particle(x: 1.0, y: 2.0))
    ps[0usize].bump()
}
"#;
    check_fails("soa_inout_method_e0037", bad_method, "E0037");
}

#[test]
fn soa_sort_by_key_handles_borrowed_string_key_without_uaf_and_rejects_non_clone_key() {
    let bad_non_clone = r#"
type NoCopyKey {
    s: String,
}

impl Eq for NoCopyKey {
    fn eq(self, other: NoCopyKey) -> bool {
        self.s.as_str() == other.s.as_str()
    }
}

impl Ord for NoCopyKey {
    fn lt(self, rhs: NoCopyKey) -> bool {
        self.s.as_str() < rhs.s.as_str()
    }
}

@soa
type Item {
    k: NoCopyKey,
    val: i64,
}

fn main() {
    var items = List[Item].new()
    items.push(Item(k: NoCopyKey(s: String.from_str("b")), val: 2))
    items.push(Item(k: NoCopyKey(s: String.from_str("a")), val: 1))
    items.sort_by_key(fn(it) => it.k)
}
"#;
    check_fails("soa_sort_non_clone_key", bad_non_clone, "cannot move out of borrowed place: `NoCopyKey` is not `Copy`");

    // A borrowed `String` key once caused UAF + double-free. It must be copied, and is dropped once.
    let ok_src = r#"
@soa
type Item {
    name: String,
    val: i64,
}

fn run_sort() {
    var items = List[Item].new()
    items.push(Item(name: String.from_str("beta"), val: 2))
    items.push(Item(name: String.from_str("alpha"), val: 1))
    let do_sort = fn[&items]() {
        items.sort_by_key(fn(it) => it.name.clone())
    }
    do_sort()
    assert(items[checked 0usize].val == 1)
    assert(items[checked 1usize].val == 2)
    assert(items[checked 0usize].name.as_str() == "alpha")
    assert(items[checked 1usize].name.as_str() == "beta")
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()
    run_sort()
    assert(alloc_count() - a0 == dealloc_count() - d0)
}
"#;
    run_ok("soa_sort_string_key_and_closure", ok_src, &["--count-allocs"]);
}

#[test]
fn table_lookup_16_gives_the_same_for_every_index_on_every_cpu() {
    let src = r#"
fn expected(t: Slice[u8], i: usize, at: usize) -> u8 {
    if i < 16 { t[checked at / 16 * 16 + i] } else { 0u8 }
}
fn look16(t: Slice[u8], x: Slice[u8]) -> List[u8] requires t.len() >= 32 && x.len() >= 256 {
    var out = List[u8].filled(256, 0u8)
    let table = Simd[u8, 16].load(t, 0)
    for k in 0usize..16 { table.table_lookup_16(Simd[u8, 16].load(x, k * 16)).store(&out, checked k * 16) }
    out
}
fn look32(t: Slice[u8], x: Slice[u8]) -> List[u8] requires t.len() >= 32 && x.len() >= 256 {
    var out = List[u8].filled(256, 0u8)
    let table = Simd[u8, 32].load(t, 0)
    for k in 0usize..8 { table.table_lookup_16(Simd[u8, 32].load(x, k * 32)).store(&out, checked k * 32) }
    out
}
fn fast16(t: Slice[u8], x: Slice[u8]) -> List[u8] requires t.len() >= 32 && x.len() >= 256 {
    var out = List[u8].filled(256, 0u8)
    let table = Simd[u8, 16].load(t, 0)
    for k in 0usize..16 { table.table_lookup_16_fast(Simd[u8, 16].load(x, k * 16)).store(&out, checked k * 16) }
    out
}
fn fast32(t: Slice[u8], x: Slice[u8]) -> List[u8] requires t.len() >= 32 && x.len() >= 256 {
    var out = List[u8].filled(256, 0u8)
    let table = Simd[u8, 32].load(t, 0)
    for k in 0usize..8 { table.table_lookup_16_fast(Simd[u8, 32].load(x, k * 32)).store(&out, checked k * 32) }
    out
}
fn main() {
    var t = List[u8].filled(32, 0u8)
    for i in 0..t.len() { t[i] = (i * 37 + 11).wrapping_to_u8() }
    // Each index value comes to each lane.
    for turn in 0usize..32 {
        var x = List[u8].filled(256, 0u8)
        for i in 0..x.len() { x[i] = (i + turn).wrapping_to_u8() }
        assert(x.len() >= 256)
        assert(t.len() >= 32)
        let a = look16(t[..], x[..])
        let b = look32(t[..], x[..])
        let c = fast16(t[..], x[..])
        let d = fast32(t[..], x[..])
        for i in 0..x.len() {
            let low = if x[i] < 128u8 { (x[i] % 16u8).to_usize() } else { 16usize }
            assert(c[checked i] == expected(t[..], low, 0))
            assert(d[checked i] == expected(t[..], low, i % 32))
            assert(a[checked i] == expected(t[..], x[i].to_usize(), 0))
            assert(b[checked i] == expected(t[..], x[i].to_usize(), i % 32))
        }
    }
}
"#;
    run_ok("lookup_native", src, &[]);
    for cpu in ["x86-64", "x86-64-v2", "x86-64-v3"] {
        if cfg!(target_arch = "x86_64") {
            run_ok(&format!("lookup_{cpu}"), src, &[&format!("--target-cpu={cpu}")]);
        }
    }
    if cfg!(target_arch = "x86_64") {
        for (cpu, name) in [("x86-64", ""), ("x86-64-v2", "ssse3.pshuf.b"), ("x86-64-v3", "avx2.pshuf.b")] {
            let tag = format!("lookup_ir_{cpu}");
            run_ok(&tag, src, &["--emit-llvm", &format!("--target-cpu={cpu}")]);
            let ir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("pado_rev_sms_{tag}")).join(format!("{tag}.ll"));
            let ir = std::fs::read_to_string(ir).unwrap();
            assert_eq!(ir.contains("pshuf.b"), !name.is_empty(), "{cpu}");
            assert!(ir.contains(name), "{cpu}");
        }
    }
}

const FLAT: &str = r#"
@soa
@derive(Copy)
type Flat { x: i64, a: Array[i64, 2] }
fn make() -> List[Flat] {
    var ps = List[Flat].new()
    for i in 0..5 { ps.push(Flat(x: 5 - i, a: [i, 2])) }
    ps
}
"#;

#[test]
fn closures_on_soa_elements_have_their_captures() {
    let src = format!("{FLAT}{}", r#"
fn main() {
    var ps = make()
    var n = 0
    let k = 2
    let name = "abc".to_string()
    for m in ps.iter_mut() {
        let first = m.with_mut(fn[&n](inout p) {
            p.x *= k
            n += p.x
            p.a[checked 0]
        })
        assert(first < 5)
    }
    for m in ps.iter_mut() { m.with_mut(fn[move k](inout p) { p.x += k }) }
    ps.sort_by_key(fn[move name](p) => p.x + name.byte_len().wrapping_to_i64())
    assert(n == 30 && ps[checked 0].x == 4 && ps[checked 0].a[checked 0] == 4)
}
"#);
    run_ok("soa_closure_captures", &src, &[]);
}

#[test]
fn closures_on_soa_elements_are_checked_like_others() {
    let cases = [
        ("for m in ps.iter_mut() { m.with_mut(fn(inout p) { n += p.x }) }", "cannot mutate `n` in a closure that captured it read-only"),
        ("for m in ps.iter_mut() { m.with_mut(fn(inout p) { p.x = 3\nreturn }) }", "`return` cannot leave a closure"),
        ("for m in ps.iter_mut() { m.with_mut(fn(inout p) { if p.x > 2 { break } }) }", "`break` outside of a loop"),
        ("for m in ps.iter_mut() { m.with_ref(fn(p) { inc(&p.x) }) }", "cannot mutate through read-only iterator binding `p`"),
        ("for m in ps.iter_mut() { let k = m\nk.with_mut(fn(inout p) { p.x = 1 }) }", "`m` stands for an element of an `@soa` list"),
        ("let v = ps[checked 0].a[..]\nps.sort_by_key(fn(p) => p.x)\nassert(v[checked 0] == 0)", "use of `v` after `ps` changed"),
        ("for p in ps { ps.sort_by_key(fn(q) => q.x) }", "but `ps` changed during the loop"),
    ];
    for (body, expected) in cases {
        let src = format!("{FLAT}fn inc(inout x: i64) {{ x += 1 }}\nfn main() {{\nvar ps = make()\nvar n = 0\n{body}\n}}\n");
        check_fails("soa_closure", &src, expected);
    }
}

#[test]
fn methods_of_simd_need_the_right_arguments() {
    for (tag, src, message) in [
        ("store_slice", "fn f(v: Simd[f64, 4], inout to: Slice[f64]) { v.store(&to, 0) }\nfn main() {}", "found `Slice[f64]`"),
        ("store_captured", "fn f(v: Simd[f64, 4], inout to: List[f64]) { let g = fn() { v.store(&to, 0) }\n g() }\nfn main() {}", "captured it read-only"),
        ("stray_mark", "fn f(v: Simd[f64, 4], inout w: Simd[f64, 4]) -> Simd[f64, 4] { v.min(&w) }\nfn main() {}", "E0009"),
        ("derived_eq", "@derive(Eq)\ntype P { v: Simd[f64, 4] }\nfn main() {}", "`@derive` cannot compare a field of type `Simd[f64, 4]`"),
    ] {
        check_fails(tag, src, message);
    }
}

#[test]
fn an_soa_list_names_the_methods_that_it_does_not_have() {
    let list = |body: &str| {
        format!(
            "@soa\n@derive(Copy)\ntype Q {{ x: f64, y: i64 }}\n@soa\ntype N {{ name: String, y: i64 }}\nfn made() -> List[Q] {{ List.new() }}\nfn eat(move s: String) {{}}\n\
             fn f(inout qs: List[Q], inout ns: List[N], rs: List[Q], move t: String) {{ {body} }}\nfn main() {{}}"
        )
    };
    for (tag, body, message) in [
        ("retain", "qs.retain(fn(q) => q.x > 0.0)", "`@soa` `List[Q]` does not support `.retain()` here"),
        ("reverse", "qs.reverse()", "`@soa` `List[Q]` does not support `.reverse()` here"),
        ("index", "let a = made()[checked 0].y", "so `.index()` cannot lend a whole element"),
        // Its fields could be copied, but `N` does not say that it can be.
        ("copy", "let a = ns.clone()", "`N` does not implement trait `Clone`"),
        ("type_args", "qs.push[i64](Q(x: 1.0, y: 1))", "expects 0 type argument(s)"),
        ("captured", "let g = fn() { rs.sort_by_key(fn(q) => q.x) }", "captured it read-only"),
        // The key is made for each element, so this gave the same `String` away more than once.
        ("moves_each_time", "qs.sort_by_key(fn(q) { eat(move t)\n q.y })", "use of moved value `t`"),
        ("moves_taken", "qs.sort_by_key(fn[move t](q) { eat(move t)\n q.y })", "use of moved value `t`"),
    ] {
        check_fails(tag, &list(body), message);
    }
}
