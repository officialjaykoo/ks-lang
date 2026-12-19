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
    assert(par_num_threads() >= 1usize);
    par_set_threads(4usize);
    assert(par_num_threads() == 4usize);

    // 1D disjoint write into Array
    let mut a: Array[i64, 1024] = Array.filled(0);
    par for(grain: 32) i in 0..1024 {
        let v = i.to_i64();
        a[i] = v * v;
    }
    let mut sum1: i64 = 0;
    for i in 0..1024 {
        sum1 += a[i];
    }
    // sum_{i=0}^{1023} i^2 = 1023 * 1024 * 2047 / 6 = 357389824
    assert(sum1 == 357389824);

    // 2D Mandelbrot-style row write into SliceMut via `y * w + x`
    let h: i64 = 32;
    let w: i64 = 32;
    let mut grid_buf = List[i64].with_capacity((h * w).to_usize());
    for _k in 0..(h * w) {
        grid_buf.push(0)
    }
    let grid = grid_buf.as_slice_mut();
    par for y in 0..h {
        for x in 0..w {
            grid[(y * w + x).to_usize()] = y * 100 + x;
        }
    }
    assert(grid_buf[0usize] == 0);
    assert(grid_buf[(5 * w + 7).to_usize()] == 507);
    assert(grid_buf[(31 * w + 31).to_usize()] == 3131);

    let io = BlockingIo.new();
    io.println(f"{sum1}".to_string().as_str());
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
    par_set_threads(4usize);
    let mut xs = List[i64].with_capacity(2000usize);
    for i in 1..2001 {
        xs.push(i)
    }

    // Sum over range
    let s1 = par for i in 1..2001 reduce(+: 0) {
        i
    };
    assert(s1 == 2001000);

    // Sum over slice
    let sl = xs.as_slice();
    let s2 = par for x in sl reduce(+: 0) {
        x * 2
    };
    assert(s2 == 4002000);

    // Min & Max reductions
    let mn = par for x in xs reduce(min: 9999999) {
        x
    };
    let mx = par for x in xs reduce(max: -1) {
        x
    };
    assert(mn == 1);
    assert(mx == 2000);

    // Custom associative op reduction (function item and closure)
    let c1 = par for x in sl reduce(max_pair: 0) {
        x
    };
    let c2 = par for i in 1..11 reduce(fn(a: i64, b: i64) -> i64 { a * b }: 1) {
        i
    };
    assert(c1 == 2000);
    assert(c2 == 3628800);

    // 1-thread mode produces identical results
    par_set_threads(1usize);
    let s3 = par for i in 1..2001 reduce(+: 0) {
        i
    };
    assert(s3 == s1);

    let io = BlockingIo.new();
    io.println(f"{s1}".to_string().as_str());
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
    par_set_threads(4usize);
    let counter = AtomicI64.new(0);
    let mu = Mutex.new(0i64);
    let label = String.from_str("tg-ok");

    task_group g {
        for i in 0..8 {
            let v = i + 1;
            g.start(fn[move v]() {
                assert(label.byte_len() == 5usize);
                let _ = counter.fetch_add(v, Ordering.Relaxed);
                let mut lk = mu.lock();
                lk.set(lk.get() + v)
            })
        }
        // Nested task_group must never deadlock (help-stealing)
        g.start(fn() {
            task_group inner {
                inner.start(fn() {
                    let _ = counter.fetch_add(100, Ordering.Relaxed);
                });
                inner.start(fn() {
                    let _ = counter.fetch_add(200, Ordering.Relaxed);
                })
            }
        })
    }

    assert(counter.load(Ordering.SeqCst) == 336);
    assert(mu.into_inner() == 36);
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
    let io = BlockingIo.new();
    let args = io.args();
    let n = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(256) } else { 256 };
    let mut out: Array[f64, 4096] = Array.filled(0.0);
    let inp: Array[f64, 4096] = Array.filled(n.to_f64() * 0.01);
    par for y in 0..64 {
        for x in 0..64 {
            let v0 = inp[(y * 64 + x).to_usize()];
            let mut zr = v0;
            let mut zi = 0.25;
            for _it in 0..8 {
                let nr = zr * zr - zi * zi + v0;
                let ni = 2.0 * zr * zi + 0.1;
                zr = nr;
                zi = ni;
            }
            out[(y * 64 + x).to_usize()] = zr * zr + zi * zi;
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

    let has_vector = ["<2 x double>", "<4 x double>", "<8 x double>", "<16 x double>"]
        .iter()
        .any(|v| ir.contains(v));
    assert!(
        has_vector,
        "expected LLVM to vectorize the per-chunk par for body (`<2|4|8|16 x double>`)"
    );
}

#[test]
fn rejection_par_for_races_and_task_group_safety() {
    // 1. Direct write to outer scalar -> E0034
    expect_err(
        "par_outer_scalar_write",
        r#"
fn main() {
    let mut sum: i64 = 0;
    par for i in 0..100 {
        sum += i;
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
    let mut a: Array[i64, 100] = Array.filled(0);
    par for i in 0..100 {
        a[0] = i;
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
    let mut a: Array[i64, 100] = Array.filled(1);
    par for i in 1..100 {
        a[i] = a[i - 1];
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
    let mut xs = List[i64].new();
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
    let mut x: i64 = 0;
    task_group g {
        g.start(fn[&x]() { x += 1; })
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

    // 8. `chunks_mut` on immutable `let` List -> E0034
    expect_err(
        "par_chunks_immutable",
        r#"
fn main() {
    let xs = List[i64].new();
    par for chunk in xs.chunks_mut(4usize) {
        let _ = chunk.len();
    }
}
"#,
        "E0034",
    );

    // 9. Direct access to chunked source inside `par for` body -> E0034
    expect_err(
        "par_chunks_alias_read",
        r#"
fn main() {
    let mut xs = List[i64].with_capacity(8usize);
    for i in 0..8 { xs.push(i) }
    par for (bi, chunk) in xs.chunks_mut(4usize) {
        chunk[0usize] = xs[bi];
    }
}
"#,
        "E0034",
    );

    // 10. Direct write to chunked source inside `split_at_offsets_mut` body -> E0034
    expect_err(
        "par_offsets_alias_write",
        r#"
fn main() {
    let mut xs: Array[i64, 8] = Array.filled(0);
    let offs: Array[usize, 3] = [0usize, 4usize, 8usize];
    par for (bi, chunk) in xs.split_at_offsets_mut(offs) {
        xs[bi] = 1;
        let _ = chunk.len();
    }
}
"#,
        "E0034",
    );
}

#[test]
fn par_for_chunks_mut_and_split_at_offsets() {
    let out = run_ks(
        "par_chunks_mut",
        r#"
fn main() {
    par_set_threads(4usize);

    // 1. Even chunks with uneven tail on List[i64]
    let mut xs = List[i64].with_capacity(10usize);
    for i in 0..10 {
        xs.push(i)
    }
    par for(grain: 1) (bi, chunk) in xs.chunks_mut(4usize) {
        let base = (bi * 100usize).to_i64();
        for k in 0..chunk.len() {
            chunk[k] = base + chunk[k];
        }
    }
    assert(xs[0usize] == 0);
    assert(xs[3usize] == 3);
    assert(xs[4usize] == 104);
    assert(xs[7usize] == 107);
    assert(xs[8usize] == 208);
    assert(xs[9usize] == 209);

    // 2. Chunks without index on Array[i64, 8]
    let mut arr: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8];
    par for chunk in arr.chunks_mut(3usize) {
        for k in 0..chunk.len() {
            chunk[k] = chunk[k] * 10;
        }
    }
    assert(arr[0] == 10);
    assert(arr[7] == 80);

    // 3. Uneven offsets (including an empty bucket) + in-place sort_unstable
    let mut flat = List[i64].with_capacity(9usize);
    let init_vals: Array[i64, 9] = [30, 10, 20, 99, 5, 4, 3, 2, 1];
    for i in 0..9 {
        flat.push(init_vals[i])
    }
    let offs: Array[usize, 5] = [0usize, 3usize, 3usize, 4usize, 9usize];
    let mut lens: Array[usize, 4] = Array.filled(0usize);
    par for(grain: 1) (b, bucket) in flat.split_at_offsets_mut(offs) {
        lens[b] = bucket.len();
        bucket.sort_unstable()
    }
    assert(lens[0] == 3usize);
    assert(lens[1] == 0usize);
    assert(lens[2] == 1usize);
    assert(lens[3] == 5usize);
    assert(flat[0usize] == 10 && flat[1usize] == 20 && flat[2usize] == 30);
    assert(flat[3usize] == 99);
    assert(flat[4usize] == 1 && flat[8usize] == 5);

    BlockingIo.new().println("chunks-ok")
}
"#,
    );
    assert_eq!(out.trim(), "chunks-ok");
}

#[test]
fn std_sort_unstable_and_stable_correctness_and_stability() {
    let out = run_ks(
        "std_sort_suite",
        r#"
type Pair {
    key: i64,
    orig: i64,
}

fn check_sorted(xs: List[i64]) {
    let mut i: usize = 1usize;
    while i < xs.len() {
        assert(xs[i - 1usize] <= xs[i]);
        i += 1usize;
    }
}

fn splitmix(inout s: u64) -> u64 {
    s = s + 0x9E3779B97F4A7C15u64;
    let mut z = s;
    z = z.bit_xor(z.shr(30u64)) * 0xBF58476D1CE4E5B9u64;
    z = z.bit_xor(z.shr(27u64)) * 0x94D049BB133111EBu64;
    z.bit_xor(z.shr(31u64))
}

fn main() {
    // 1. Edge cases: empty, 1, small
    let mut e1 = List[i64].new();
    e1.sort();
    e1.sort_unstable();
    assert(e1.len() == 0usize);

    let mut one = List[i64].new();
    one.push(42);
    one.sort();
    one.sort_unstable();
    assert(one[0usize] == 42);

    // 2. Random (2000 elements): both sort and sort_unstable produce identical sorted output
    let mut rng: u64 = 0xDEADBEEF12345678u64;
    let mut r_stable = List[i64].with_capacity(2000usize);
    let mut r_unstable = List[i64].with_capacity(2000usize);
    for _ in 0..2000 {
        let v = (splitmix(&rng) % 100000u64).wrapping_to_i64() - 50000;
        r_stable.push(v);
        r_unstable.push(v)
    }
    r_stable.sort();
    r_unstable.sort_unstable();
    check_sorted(r_stable);
    check_sorted(r_unstable);
    for i in 0..2000 {
        assert(r_stable[i] == r_unstable[i])
    }

    // 3. Already sorted (1000 elements)
    let mut asc1 = List[i64].with_capacity(1000usize);
    let mut asc2 = List[i64].with_capacity(1000usize);
    for i in 0..1000 {
        asc1.push(i);
        asc2.push(i)
    }
    asc1.sort();
    asc2.sort_unstable();
    for i in 0..1000 {
        assert(asc1[i] == i.to_i64() && asc2[i] == i.to_i64())
    }

    // 4. Strictly reversed (1000 elements)
    let mut rev1 = List[i64].with_capacity(1000usize);
    let mut rev2 = List[i64].with_capacity(1000usize);
    for i in 0..1000 {
        rev1.push(999 - i);
        rev2.push(999 - i)
    }
    rev1.sort();
    rev2.sort_unstable();
    for i in 0..1000 {
        assert(rev1[i] == i.to_i64() && rev2[i] == i.to_i64())
    }

    // 5. Many duplicates (1500 elements with only 7 distinct values) + all equal
    let mut dup1 = List[i64].with_capacity(1500usize);
    let mut dup2 = List[i64].with_capacity(1500usize);
    for i in 0..1500 {
        let v = (i * 37) % 7;
        dup1.push(v);
        dup2.push(v)
    }
    dup1.sort();
    dup2.sort_unstable();
    check_sorted(dup1);
    check_sorted(dup2);
    for i in 0..1500 {
        assert(dup1[i] == dup2[i])
    }

    let mut eq = List[i64].with_capacity(500usize);
    for _ in 0..500 { eq.push(7) }
    eq.sort_unstable();
    eq.sort();
    assert(eq[0usize] == 7 && eq[499usize] == 7);

    // 6. Stability test for `sort_by` on 600 `(key, orig)` pairs with 11 distinct keys
    let mut pairs = List[Pair].with_capacity(600usize);
    for i in 0..600 {
        pairs.push(Pair(key: (i * 13) % 11, orig: i))
    }
    pairs.sort_by(fn(a: Pair, b: Pair) => a.key < b.key);
    let mut idx: usize = 1usize;
    while idx < pairs.len() {
        let prev = pairs[idx - 1usize];
        let cur = pairs[idx];
        assert(prev.key <= cur.key);
        if prev.key == cur.key {
            assert(prev.orig < cur.orig)
        }
        idx += 1usize;
    }

    // 7. Non-Copy `Drop` type (`List[String]`) with both `sort` and `sort_unstable`
    let mut words = List[String].new();
    words.push(String.from_str("delta"));
    words.push(String.from_str("alpha"));
    words.push(String.from_str("charlie"));
    words.push(String.from_str("bravo"));
    words.sort_unstable();
    assert(words[0usize].as_str() == "alpha");
    assert(words[1usize].as_str() == "bravo");
    assert(words[2usize].as_str() == "charlie");
    assert(words[3usize].as_str() == "delta");
    words.sort_by(fn(a: String, b: String) => b < a);
    assert(words[0usize].as_str() == "delta");
    assert(words[3usize].as_str() == "alpha");

    BlockingIo.new().println("sort-ok")
}
"#,
    );
    assert_eq!(out.trim(), "sort-ok");
}

#[test]
fn std_sort_randomized_hardening_all_sizes_and_patterns() {
    let out = run_ks(
        "std_sort_hardening",
        r#"
type Item {
    key: i64,
    orig: i64,
}

fn splitmix(inout s: u64) -> u64 {
    s = s + 0x9E3779B97F4A7C15u64;
    let mut z = s;
    z = z.bit_xor(z.shr(30u64)) * 0xBF58476D1CE4E5B9u64;
    z = z.bit_xor(z.shr(27u64)) * 0x94D049BB133111EBu64;
    z.bit_xor(z.shr(31u64))
}

// Simple O(n^2) stable reference insertion sort.
fn ref_sort(inout xs: List[i64]) {
    let n = xs.len();
    let mut i: usize = 1usize;
    while i < n {
        let mut j = i;
        while j > 0usize && xs[j] < xs[j - 1usize] {
            xs.swap(j, j - 1usize);
            j -= 1usize;
        }
        i += 1usize;
    }
}

fn verify_case(base: List[i64], do_ref: bool) {
    let n = base.len();
    let mut a = base.copy();
    let mut b = base.copy();
    a.sort_unstable();
    b.sort();
    let mut i: usize = 1usize;
    while i < n {
        assert(a[i - 1usize] <= a[i]);
        assert(b[i - 1usize] <= b[i]);
        i += 1usize;
    }
    for k in 0..n {
        assert(a[k] == b[k])
    }
    if do_ref {
        let mut r = base.copy();
        ref_sort(&r);
        for k in 0..n {
            assert(a[k] == r[k])
        }
    }
}

fn test_size(n: usize, inout rng: u64, do_ref: bool) {
    // Pattern 0: random
    let mut p0 = List[i64].with_capacity(n);
    for _ in 0..n { p0.push((splitmix(&rng) % 10000u64).wrapping_to_i64() - 5000) }
    verify_case(p0, do_ref);

    // Pattern 1: sorted
    let mut p1 = List[i64].with_capacity(n);
    for i in 0..n { p1.push(i.to_i64()) }
    verify_case(p1, do_ref);

    // Pattern 2: reversed
    let mut p2 = List[i64].with_capacity(n);
    for i in 0..n { p2.push((n - i).to_i64()) }
    verify_case(p2, do_ref);

    // Pattern 3: all-equal
    let mut p3 = List[i64].with_capacity(n);
    for _ in 0..n { p3.push(42) }
    verify_case(p3, do_ref);

    // Pattern 4: few distinct (% 5)
    let mut p4 = List[i64].with_capacity(n);
    for _ in 0..n { p4.push((splitmix(&rng) % 5u64).wrapping_to_i64()) }
    verify_case(p4, do_ref);

    // Pattern 5: sawtooth (i % 17)
    let mut p5 = List[i64].with_capacity(n);
    for i in 0..n { p5.push((i % 17usize).to_i64()) }
    verify_case(p5, do_ref);

    // Stability check for `sort_by`
    let mut items = List[Item].with_capacity(n);
    for i in 0..n {
        items.push(Item(key: (splitmix(&rng) % 7u64).wrapping_to_i64(), orig: i.to_i64()))
    }
    items.sort_by(fn(x: Item, y: Item) => x.key < y.key);
    let mut j: usize = 1usize;
    while j < n {
        let prev = items[j - 1usize];
        let cur = items[j];
        assert(prev.key <= cur.key);
        if prev.key == cur.key {
            assert(prev.orig < cur.orig)
        }
        j += 1usize;
    }
}

fn main() {
    let mut rng: u64 = 0xCAFEBABE12345678u64;
    // Exhaustive sizes 0..=130 (covers 0, 1, 24, 64, 128 and every boundary around them)
    for sz in 0usize..131usize {
        test_size(sz, &rng, true)
    }
    // Larger sizes around block boundaries (128, 192, 256, 384, 512, 1024)
    let big: Array[usize, 12] = [
        131usize, 150usize, 191usize, 192usize, 193usize, 255usize,
        256usize, 257usize, 384usize, 511usize, 512usize, 1024usize,
    ];
    for k in 0..12 {
        test_size(big[k], &rng, big[k] <= 257usize)
    }
    BlockingIo.new().println("hardening-ok")
}
"#,
    );
    assert_eq!(out.trim(), "hardening-ok");
}
