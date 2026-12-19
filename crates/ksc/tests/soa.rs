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
    let dir = std::env::temp_dir().join(format!("ks_s3_soa_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("soa_test.ks");
    let exe_file = dir.join(if cfg!(windows) {
        "soa_test.exe"
    } else {
        "soa_test"
    });

    std::fs::write(
        &ks_file,
        r#"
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
type NamedItem {
    id: i64,
    label: String,
}

fn update_positions(inout ps: List[Particle], dt: f64, depth: i64) -> f64 {
    for m in ps.iter_mut() {
        m.with_mut(fn(inout p) {
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.z += p.vz * dt;
        })
    }
    if depth > 1 {
        return update_positions(&ps, dt, depth - 1) + update_positions(&ps, dt, depth - 2)
    }
    ps[0usize].x
}

fn main() {
    // 1. Basic push, len, field read/write, value semantics
    let mut ps = List[Particle].with_capacity(64usize);
    for i in 0usize..64usize {
        let f = i.to_f64();
        ps.push(Particle(
            x: f,
            y: f * 2.0,
            z: f * 3.0,
            vx: 0.5,
            vy: -0.25,
            vz: 1.0,
            mass: 10.0 + f,
            flags: i.to_u32(),
        ))
    }
    assert(ps.len() == 64usize);
    assert(ps.capacity() >= 64usize);

    // Value semantics: `var copy = ps[3]` gathers into an independent value.
    let mut p3 = ps[3usize];
    p3.x = 999.0;
    assert(ps[3usize].x == 3.0);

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
    );

    // 2. Mutable iteration via `iter_mut().with_mut`
    let depth = env.args().len().to_i64();
    let _ = update_positions(&ps, 2.0, depth);
    for i in 0usize..64usize {
        let f = i.to_f64();
        assert(ps[i].x == f + 1.0);
        assert(ps[i].y == f * 2.0 - 0.5);
        assert(ps[i].z == f * 3.0 + 2.0);
        assert(ps[i].mass == 10.0 + f);
        assert(ps[i].flags == i.to_u32())
    }

    // 3. Direct `for p in ps` and `for p in ps.iter()`
    let mut sum_x = 0.0;
    for p in ps {
        sum_x += p.x;
    }
    let mut sum_x2 = 0.0;
    for p in ps.iter() {
        sum_x2 += p.x;
    }
    assert(sum_x == sum_x2);

    // 4. `copy()`, `swap()`, `set()`, `pop()`, `clear()`
    let mut ps2 = ps.copy();
    assert(ps2.len() == 64usize);
    ps2.swap(0usize, 1usize);
    assert(ps2[0usize].flags == 1u32);
    assert(ps2[1usize].flags == 0u32);
    let popped = ps2.pop();
    match popped {
        Some(last) => assert(last.flags == 63u32),
        None => assert(false),
    }
    assert(ps2.len() == 63usize);
    ps2.clear();
    assert(ps2.is_empty());

    // 5. Non-Copy / Drop field inside `@soa` struct
    let mut items = List[NamedItem].new();
    items.push(NamedItem(id: 10, label: String.from_str("alpha")));
    items.push(NamedItem(id: 20, label: String.from_str("beta")));
    assert(items.len() == 2usize);
    assert(items[0usize].id == 10);
    assert(items[1usize].label.as_str() == "beta");
    let mut items_copy = items.copy();
    assert(items_copy[0usize].label.as_str() == "alpha");
    let _ = items_copy.pop();
    assert(items_copy.len() == 1usize)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let build_out = Command::new(ksc)
        .args([
            "build",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --emit-llvm");
    assert!(
        build_out.status.success(),
        "soa build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");
    // Verify SoA struct type layout: 8 pointers + len + cap
    assert!(
        ir.contains("%List__Particle = type { ptr, ptr, ptr, ptr, ptr, ptr, ptr, ptr, i64, i64 }"),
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
    let dir = std::env::temp_dir().join(format!("ks_s3_soa_err_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ksc = env!("CARGO_BIN_EXE_ksc");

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
    let mut ps = List[P].new();
    let _s = ps.as_slice();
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
    let mut ps = List[P].new();
    let _p = ps.as_ptr();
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
    let mut ps = List[P].new();
    for p in ps {
        p.x = 1.0;
    }
}
"#,
            "cannot mutate",
        ),
    ];

    for (name, src, expected) in cases {
        let ks_file = dir.join(format!("{name}.ks"));
        let exe_file = dir.join(format!("{name}.exe"));
        std::fs::write(&ks_file, src).unwrap();
        let out = Command::new(ksc)
            .args([
                "build",
                ks_file.to_str().unwrap(),
                "-o",
                exe_file.to_str().unwrap(),
            ])
            .output()
            .expect("run ksc build");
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
