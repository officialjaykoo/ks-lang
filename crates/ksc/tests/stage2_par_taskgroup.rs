use std::path::PathBuf;
use std::process::Command;

fn run_ks(name: &str, src: &str) -> String {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_par_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn expect_err(name: &str, src: &str, code: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_par_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    let exe_path = dir.join(if cfg!(windows) { "out.exe" } else { "out" });
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "{name} unexpectedly succeeded");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(code),
        "{name}: expected error code `{code}`, got:\n{stderr}"
    );
}

#[test]
fn par_for_disjoint_array_and_2d_rows() {
    let out = run_ks(
        "par_disjoint",
        r#"
fn main() {
    assert(par_num_threads() >= 1usize)
    par_set_threads(4usize)
    assert(par_num_threads() == 4usize)

    // 1D disjoint write into Array
    var a: Array[i64, 1024] = Array.filled(0)
    par for(grain: 32) i in 0..1024 {
        let v = i.to_i64()
        a[i] = v * v
    }
    var sum1: i64 = 0
    for i in 0..1024 {
        sum1 += a[i]
    }
    // sum_{i=0}^{1023} i^2 = 1023 * 1024 * 2047 / 6 = 357389824
    assert(sum1 == 357389824)

    // 2D Mandelbrot-style row write into SliceMut via `y * w + x`
    let h: i64 = 32
    let w: i64 = 32
    var grid_buf = List[i64].with_capacity((h * w).to_usize())
    for _k in 0..(h * w) {
        grid_buf.push(0)
    }
    let grid = grid_buf.as_slice_mut()
    par for y in 0..h {
        for x in 0..w {
            grid[(y * w + x).to_usize()] = y * 100 + x
        }
    }
    assert(grid_buf[0usize] == 0)
    assert(grid_buf[(5 * w + 7).to_usize()] == 507)
    assert(grid_buf[(31 * w + 31).to_usize()] == 3131)

    let io = BlockingIo.new()
    io.println(f"{sum1}".to_string().as_str())
    io.println(f"{grid_buf[(31 * w + 31).to_usize()]}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "357389824\n3131");
}

#[test]
fn par_for_slice_and_reductions() {
    let out = run_ks(
        "par_reduce",
        r#"
fn max_pair(a: i64, b: i64) -> i64 {
    if a > b { a } else { b }
}

fn main() {
    par_set_threads(4usize)
    var xs = List[i64].with_capacity(2000usize)
    for i in 1..2001 {
        xs.push(i)
    }

    // Sum over range
    let s1 = par for i in 1..2001 reduce(+: 0) {
        i
    }
    assert(s1 == 2001000)

    // Sum over slice
    let sl = xs.as_slice()
    let s2 = par for x in sl reduce(+: 0) {
        x * 2
    }
    assert(s2 == 4002000)

    // Min & Max reductions
    let mn = par for x in xs reduce(min: 9999999) {
        x
    }
    let mx = par for x in xs reduce(max: -1) {
        x
    }
    assert(mn == 1)
    assert(mx == 2000)

    // Custom associative op reduction (function item and closure)
    let c1 = par for x in sl reduce(max_pair: 0) {
        x
    }
    let c2 = par for i in 1..11 reduce(fn(a: i64, b: i64) -> i64 { a * b }: 1) {
        i
    }
    assert(c1 == 2000)
    assert(c2 == 3628800)

    // 1-thread mode produces identical results
    par_set_threads(1usize)
    let s3 = par for i in 1..2001 reduce(+: 0) {
        i
    }
    assert(s3 == s1)

    let io = BlockingIo.new()
    io.println(f"{s1}".to_string().as_str())
    io.println(f"{c2}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "2001000\n3628800");
}

#[test]
fn task_group_fork_join_and_nested() {
    let out = run_ks(
        "task_group",
        r#"
fn main() {
    par_set_threads(4usize)
    let counter = AtomicI64.new(0)
    let mu = Mutex.new(0i64)
    let label = String.from_str("tg-ok")

    task_group g {
        for i in 0..8 {
            let v = i + 1
            g.spawn(fn[move v]() {
                assert(label.byte_len() == 5usize)
                let _ = counter.fetch_add(v, Ordering.Relaxed)
                var lk = mu.lock()
                lk.set(lk.get() + v)
            })
        }
        // Nested task_group must never deadlock (help-stealing)
        g.start(fn() {
            task_group inner {
                inner.spawn(fn() {
                    let _ = counter.fetch_add(100, Ordering.Relaxed)
                })
                inner.spawn(fn() {
                    let _ = counter.fetch_add(200, Ordering.Relaxed)
                })
            }
        })
    }

    assert(counter.load(Ordering.SeqCst) == 336)
    assert(mu.into_inner() == 36)
    BlockingIo.new().println(f"{counter.load(Ordering.SeqCst)}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "336");
}

#[test]
fn par_for_kernel_ir_vectorization() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_par_ir_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("mandel_row.ks");
    let exe_path = dir.join(if cfg!(windows) { "mandel.exe" } else { "mandel" });
    let ll_path: PathBuf = exe_path.with_extension("ll");

    let src = r#"
fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(256) } else { 256 }
    var out: Array[f64, 4096] = Array.filled(0.0)
    let inp: Array[f64, 4096] = Array.filled(n.to_f64() * 0.01)
    par for y in 0..64 {
        for x in 0..64 {
            let v0 = inp[(y * 64 + x).to_usize()]
            var zr = v0
            var zi = 0.25
            for _it in 0..8 {
                let nr = zr * zr - zi * zi + v0
                let ni = 2.0 * zr * zi + 0.1
                zr = nr
                zi = ni
            }
            out[(y * 64 + x).to_usize()] = zr * zr + zi * zi
        }
    }
    io.println(f"{out[0]:.4}".to_string().as_str())
}
"#;
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
            "--emit-llvm",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "par_for IR build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir = std::fs::read_to_string(&ll_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let has_vector = ir.contains("<4 x double>") || ir.contains("<2 x double>");
    assert!(
        has_vector,
        "expected LLVM to vectorize the per-chunk par for body (<4 x double> or <2 x double>)"
    );
}

#[test]
fn rejection_par_for_races_and_task_group_safety() {
    // 1. Direct write to outer scalar -> E0034
    expect_err(
        "par_outer_scalar_write",
        r#"
fn main() {
    var sum: i64 = 0
    par for i in 0..100 {
        sum += i
    }
}
"#,
        "E0034",
    );

    // 2. Non-disjoint write to outer array (`a[0] = i`) -> E0034
    expect_err(
        "par_non_disjoint_idx",
        r#"
fn main() {
    var a: Array[i64, 100] = Array.filled(0)
    par for i in 0..100 {
        a[0] = i
    }
}
"#,
        "E0034",
    );

    // 3. Loop-carried read/write race (`a[i] = a[i - 1]`) -> E0034
    expect_err(
        "par_loop_carried_race",
        r#"
fn main() {
    var a: Array[i64, 100] = Array.filled(1)
    par for i in 1..100 {
        a[i] = a[i - 1]
    }
}
"#,
        "E0034",
    );

    // 4. Mutating method `.push()` on outer List -> E0034
    expect_err(
        "par_mut_method_push",
        r#"
fn main() {
    var xs = List[i64].new()
    par for i in 0..10 {
        xs.push(i)
    }
}
"#,
        "E0034",
    );

    // 5. `break` exiting `par for` -> E0034
    expect_err(
        "par_break",
        r#"
fn main() {
    par for i in 0..10 {
        if i == 5 {
            break
        }
    }
}
"#,
        "E0034",
    );

    // 6. `task_group` mutable `&` capture -> E0033
    expect_err(
        "tg_mut_capture",
        r#"
fn main() {
    var x: i64 = 0
    task_group g {
        g.spawn(fn[&x]() { x += 1 })
    }
}
"#,
        "E0033",
    );

    // 7. `TaskGroup` escaping function return -> E0024
    expect_err(
        "tg_escape",
        r#"
fn bad() -> TaskGroup {
    task_group g {
        return g
    }
}
fn main() {}
"#,
        "E0024",
    );
}
