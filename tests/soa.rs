use std::process::Command;

fn extract_ir_fn(ir: &str, fn_name: &str) -> String {
    let needle = format!("@{fn_name}(");
    let mut in_fn = false;
    let mut out = String::new();
    for line in ir.lines() {
        if !in_fn && line.starts_with("define ") && line.contains(&needle) {
            in_fn = true;
        }
        if in_fn {
            out.push_str(line);
            out.push('\n');
            if line == "}" {
                break;
            }
        }
    }
    assert!(
        !out.is_empty(),
        "expected `@{fn_name}` definition in emitted LLVM IR"
    );
    out
}

#[test]
fn stage3_soa_list_layout_ops_iter_and_ir() {
    let dir = std::env::temp_dir().join(format!("pado_s3_soa_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("soa_test.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "soa_test.exe"
    } else {
        "soa_test"
    });

    std::fs::write(
        &pado_file,
        r#"
@derive(Copy)
@soa
type Particle {
    x: f64,
    y: f64,
    z: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    mass: f64,
    flags: u32,
}

@soa
@derive(Clone)
type NamedItem {
    id: i64,
    label: String,
}

fn update_positions(inout ps: List[Particle], dt: f64, depth: i64) -> f64 {
    for m in ps.iter_mut() {
        m.with_mut(fn(inout p) {
            p.x += p.vx * dt
            p.y += p.vy * dt
            p.z += p.vz * dt
        })
    }
    if depth > 1 {
        return update_positions(&ps, dt, depth - 1) + update_positions(&ps, dt, depth - 2)
    }
    ps[checked 0usize].x
}

fn main() {
    // 1. Basic push, len, field read/write, value semantics
    var ps = List[Particle].with_capacity(64usize)
    for i in 0usize..64usize {
        let f = i.to_f64()
        ps.push(Particle(
            x: f,
            y: f * 2.0,
            z: f * 3.0,
            vx: 0.5,
            vy: -0.25,
            vz: 1.0,
            mass: 10.0 + f,
            flags: i.wrapping_to_u32(),
        ))
    }
    assert(ps.len() == 64usize)
    assert(ps.capacity() >= 64usize)

    // Value semantics: `var copy = ps[3]` gathers into an independent value.
    var p3 = ps[3usize]
    p3.x = 999.0
    assert(ps[3usize].x == 3.0 && p3.x == 999.0)

    // Whole-element write scatters all fields.
    ps[3usize] = Particle(
        x: 3.0,
        y: 6.0,
        z: 9.0,
        vx: 0.5,
        vy: -0.25,
        vz: 1.0,
        mass: 13.0,
        flags: 3u32,
    )

    // 2. Mutable iteration via `iter_mut().with_mut`
    let depth = BlockingIo.new().args().len().wrapping_to_i64()
    let _ = update_positions(&ps, 2.0, depth)
    for i in 0usize..64usize {
        let f = i.to_f64()
        assert(ps[i].x == f + 1.0)
        assert(ps[i].y == f * 2.0 - 0.5)
        assert(ps[i].z == f * 3.0 + 2.0)
        assert(ps[i].mass == 10.0 + f)
        assert(ps[i].flags == i.wrapping_to_u32())
    }

    // 3. Direct `for p in ps` and `for p in ps.iter()`
    var sum_x = 0.0
    for p in ps {
        sum_x += p.x
    }
    var sum_x2 = 0.0
    for p in ps.iter() {
        sum_x2 += p.x
    }
    assert(sum_x == sum_x2)

    // 4. `clone()`, `swap()`, `set()`, `pop()`, `clear()`
    var ps2 = ps.clone()
    assert(ps2.len() == 64usize)
    ps2.swap(0usize, 1usize)
    assert(ps2[0usize].flags == 1u32)
    assert(ps2[1usize].flags == 0u32)
    let popped = ps2.pop()
    match popped {
        Some(last) => assert(last.flags == 63u32),
        None => assert(false),
    }
    assert(ps2.len() == 63usize)
    ps2.clear()
    assert(ps2.is_empty())

    // 5. Non-Copy / Drop field inside `@soa` struct
    var items = List[NamedItem].new()
    items.push(NamedItem(id: 10, label: String.from_str("alpha")))
    items.push(NamedItem(id: 20, label: String.from_str("beta")))
    assert(items.len() == 2usize)
    assert(items[0usize].id == 10)
    assert(items[1usize].label.as_str() == "beta")
    var items_copy = items.clone()
    assert(items_copy[checked 0usize].label.as_str() == "alpha")
    let _ = items_copy.pop()
    assert(items_copy.len() == 1usize)
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build_out = Command::new(pado)
        .args([
            "build",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --emit-llvm");
    assert!(
        build_out.status.success(),
        "soa build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");
    // Verify SoA struct type layout: 8 pointers + len + cap
    assert!(
        ir.contains(" = type { ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, i64, i64 }"),
        "expected SoA List__Particle type with 8 field pointers + len + cap in IR"
    );
    let upd_ir = extract_ir_fn(&ir, "update_positions");
    assert!(
        ["<2 x double>", "<4 x double>", "<8 x double>", "<16 x double>"]
            .iter()
            .any(|v| upd_ir.contains(v)),
        "`update_positions` should auto-vectorize over contiguous SoA field arrays (`<2|4|8|16 x double>`):\n{upd_ir}"
    );
    assert!(
        upd_ir.contains("!alias.scope") && upd_ir.contains("!noalias"),
        "`update_positions` should attach per-field `!alias.scope`/`!noalias` metadata:\n{upd_ir}"
    );

    let run_out = Command::new(&exe_file).output().expect("run soa_test exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "soa_test runtime failed:\nstderr: {}",
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn stage3_soa_rejects_c_and_invalid_uses_e0037() {
    let dir = std::env::temp_dir().join(format!("pado_s3_soa_err_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");

    let cases: &[(&str, &str, &str)] = &[
        (
            "soa_with_c",
            r#"
@soa
@c
type Bad { x: f64, y: f64 }
fn main() {}
"#,
            "E0037",
        ),
        (
            "c_with_soa",
            r#"
@c
@soa
type Bad2 { x: f64, y: f64 }
fn main() {}
"#,
            "E0037",
        ),
        (
            "soa_as_slice",
            r#"
@soa
type P { x: f64, y: f64 }
fn main() {
    var ps = List[P].new()
    let _s = ps.as_slice()
}
"#,
            "E0037",
        ),
        (
            "soa_as_ptr",
            r#"
@soa
type P { x: f64, y: f64 }
fn main() {
    var ps = List[P].new()
    let _p = ps.as_ptr()
}
"#,
            "E0037",
        ),
        (
            "soa_mutate_in_readonly_for",
            r#"
@soa
type P { x: f64, y: f64 }
fn main() {
    var ps = List[P].new()
    for p in ps {
        p.x = 1.0
    }
}
"#,
            "cannot mutate",
        ),
    ];

    for (name, src, expected) in cases {
        let pado_file = dir.join(format!("{name}.pa"));
        let exe_file = dir.join(format!("{name}.exe"));
        std::fs::write(&pado_file, src).unwrap();
        let out = Command::new(pado)
            .args([
                "build",
                pado_file.to_str().unwrap(),
                "-o",
                exe_file.to_str().unwrap(),
            ])
            .output()
            .expect("run pado build");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "case `{name}` should fail with `{expected}` but compiled"
        );
        assert!(
            stderr.contains(expected),
            "case `{name}` expected `{expected}`, got:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stage3_soa_sort_by_key_correctness_stability_and_rejection() {
    let dir = std::env::temp_dir().join(format!("pado_s3_soa_sort_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado_file = dir.join("soa_sort.pa");
    let exe_file = dir.join(if cfg!(windows) {
        "soa_sort.exe"
    } else {
        "soa_sort"
    });

    std::fs::write(
        &pado_file,
        r#"
@soa
type Wide {
    key: u64,
    orig: usize,
    f0: f64,
    f1: f64,
    f2: f64,
    f3: f64,
    f4: f64,
    f5: f64,
    f6: f64,
    f7: f64,
}

@soa
type NamedRow {
    tag: String,
    score: f64,
    orig: usize,
}

fn splitmix(inout s: u64) -> u64 {
    s = s + 0x9E3779B97F4A7C15u64
    var z = s
    z = (z ^ (z >> 30u64)) * 0xBF58476D1CE4E5B9u64
    z = (z ^ (z >> 27u64)) * 0x94D049BB133111EBu64
    z ^ (z >> 31u64)
}

fn main() {
    var rng: u64 = 0xCAFE123456789ABCu64

    // 1. Wide @soa List (n=400, radix path): few distinct keys (16) -> verifies stability & column alignment
    var ws = List[Wide].with_capacity(400usize)
    for i in 0usize..400usize {
        let k = splitmix(&rng) & 15u64
        let v = i.to_f64()
        ws.push(Wide(
            key: k,
            orig: i,
            f0: v,
            f1: v + 1.0,
            f2: v + 2.0,
            f3: v + 3.0,
            f4: v + 4.0,
            f5: v + 5.0,
            f6: v + 6.0,
            f7: v + 7.0,
        ))
    }
    ws.sort_by_key(fn(w) => w.key)
    for i in 0usize..400usize {
        let o = ws[i].orig.to_f64()
        assert(ws[i].f0 == o && ws[i].f7 == o + 7.0)
        if i > 0usize {
            assert(ws[i - 1usize].key < ws[i].key || (ws[i - 1usize].key == ws[i].key && ws[i - 1usize].orig < ws[i].orig))
        }
    }

    // 2. Reversed @soa List -> in-place column reverse path
    var rev = List[Wide].with_capacity(300usize)
    for i in 0usize..300usize {
        let k = (299usize - i).to_u64()
        let v = i.to_f64()
        rev.push(Wide(key: k, orig: i, f0: v, f1: v, f2: v, f3: v, f4: v, f5: v, f6: v, f7: v))
    }
    rev.sort_by_key(fn(w) => w.key)
    for i in 0usize..300usize {
        assert(rev[i].key == i.to_u64())
        assert(rev[i].orig == 299usize - i)
        assert(rev[i].f7 == (299usize - i).to_f64())
    }

    // 3. @soa List with Drop String column sorted by non-primitive String key (driftsort path, stable)
    var rows = List[NamedRow].new()
    rows.push(NamedRow(tag: String.from_str("b"), score: 2.0, orig: 0usize))
    rows.push(NamedRow(tag: String.from_str("a"), score: 1.0, orig: 1usize))
    rows.push(NamedRow(tag: String.from_str("b"), score: 3.0, orig: 2usize))
    rows.push(NamedRow(tag: String.from_str("a"), score: 4.0, orig: 3usize))
    rows.sort_by_key(fn(r) => r.tag.clone())
    assert(rows[0usize].orig == 1usize && rows[1usize].orig == 3usize)
    assert(rows[2usize].orig == 0usize && rows[3usize].orig == 2usize)
    assert(rows[0usize].tag.as_str() == "a" && rows[3usize].tag.as_str() == "b")

    BlockingIo.new().println("soa-sort-ok")
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build = Command::new(pado)
        .args(["build", pado_file.to_str().unwrap(), "-o", exe_file.to_str().unwrap()])
        .output()
        .expect("build soa_sort");
    assert!(
        build.status.success(),
        "soa_sort build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe_file).output().expect("run soa_sort");
    assert!(
        run.status.success(),
        "soa_sort run failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "soa-sort-ok");

    // Verify `.sort()` / `.sort_by()` on @soa List are rejected with E0037 guiding to `sort_by_key`.
    let bad_file = dir.join("soa_sort_bad.pa");
    let bad_exe = dir.join("soa_sort_bad.exe");
    std::fs::write(
        &bad_file,
        r#"
@soa
type P { x: f64, y: f64 }
fn main() {
    var ps = List[P].new()
    ps.sort_by(fn(a: P, b: P) => a.x < b.x)
}
"#,
    )
    .unwrap();
    let bad_out = Command::new(pado)
        .args(["build", bad_file.to_str().unwrap(), "-o", bad_exe.to_str().unwrap()])
        .output()
        .expect("build soa_sort_bad");
    assert!(!bad_out.status.success(), "expected @soa sort_by to fail");
    let stderr = String::from_utf8_lossy(&bad_out.stderr);
    assert!(
        stderr.contains("E0037") && stderr.contains("sort_by_key"),
        "expected E0037 guiding to sort_by_key, got:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn elements_end_and_are_copied_as_a_whole() {
    let dir = std::env::temp_dir().join(format!("pado_soa_whole_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (file, exe) = (dir.join("whole.pa"), dir.join("whole.exe"));
    let src = r#"
extern "C" fn putchar(c: i32) -> i32
fn put(c: i64) { unsafe { let _ = putchar(c.wrapping_to_i32()) } }
type W { n: i64 }
impl Drop for W { fn drop(inout self) { put(65 + self.n) } }
@soa type P { a: W, k: i64 }
impl Clone for P { fn clone(self) -> P { P(a: W(n: self.a.n + 1), k: self.k * 2) } }
@soa type Q { a: i64, b: (i64, bool) }
impl Drop for Q { fn drop(inout self) { put(97 + self.a) } }
@soa type R { row: List[P], n: i64 }
fn own_copy() {
    var ps = List[P].new()
    for i in 0..3 { ps.push(P(a: W(n: i), k: i)) }
    let qs = ps.clone()
    put(48 + qs[checked 2].k)
}
fn own_drop() {
    var qs = List[Q].new()
    for i in 0..5 { qs.push(Q(a: i, b: (i, true))) }
    qs[checked 1] = Q(a: 9, b: (1, false))
    qs.set(checked 2, Q(a: 10, b: (1, false)))
    put(32)
    qs.truncate(3)
    put(32)
}
fn inner_list() {
    var rs = List[R].new()
    rs.push(R(row: List.new(), n: 0))
    rs[checked 0].row.push(P(a: W(n: 1), k: 1))
    rs[checked 0].row[checked 0] = P(a: W(n: 2), k: 2)
    put(32)
}
fn main() {
    own_copy()
    put(10)
    own_drop()
    put(10)
    inner_list()
    put(10)
}
"#;
    std::fs::write(&file, src).unwrap();
    let pado = |args: &[&std::ffi::OsStr]| Command::new(env!("CARGO_BIN_EXE_pado")).args(args).output().unwrap();
    let built = pado(&["build".as_ref(), file.as_os_str(), "-o".as_ref(), exe.as_os_str()]);
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let out = String::from_utf8(Command::new(&exe).output().unwrap().stdout).unwrap().replace('\r', "");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(out, "4BCDABC\nbc de ajk\nB C\n");
}
