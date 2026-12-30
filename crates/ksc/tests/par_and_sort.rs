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
        let v = i.wrapping_to_i64()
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
    var grid_buf = List[i64].with_capacity((h * w).wrapping_to_usize())
    for _k in 0..(h * w) {
        grid_buf.push(0)
    }
    let grid = grid_buf.as_slice_mut()
    par for y in 0..h {
        for x in 0..w {
            grid[checked (y * w + x).wrapping_to_usize()] = y * 100 + x
        }
    }
    assert(grid_buf[checked 0usize] == 0)
    assert(grid_buf[checked (5 * w + 7).wrapping_to_usize()] == 507)
    assert(grid_buf[checked (31 * w + 31).wrapping_to_usize()] == 3131)

    let io = BlockingIo.new()
    io.println(f"{sum1}".to_string().as_str())
    io.println(f"{grid_buf[checked (31 * w + 31).wrapping_to_usize()]}".to_string().as_str())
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
use std.sync.AtomicI64
use std.sync.Mutex
use std.sync.Ordering
fn main() {
    par_set_threads(4usize)
    let counter = AtomicI64.new(0)
    let mu = Mutex.new(0i64)
    let label = String.from_str("tg-ok")

    task_group g {
        for i in 0..8 {
            let v = i + 1
            g.start(fn[move v]() {
                assert(label.byte_len() == 5usize)
                let _ = counter.fetch_add(v, Ordering.Relaxed)
                var lk = mu.lock()
                lk.value_mut() += v
            })
        }
        // Nested task_group must never deadlock (help-stealing)
        g.start(fn() {
            task_group inner {
                inner.start(fn() {
                    let _ = counter.fetch_add(100, Ordering.Relaxed)
                })
                inner.start(fn() {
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
            let v0 = inp[checked (y * 64 + x).wrapping_to_usize()]
            var zr = v0
            var zi = 0.25
            for _it in 0..8 {
                let nr = zr * zr - zi * zi + v0
                let ni = 2.0 * zr * zi + 0.1
                zr = nr
                zi = ni
            }
            out[checked (y * 64 + x).wrapping_to_usize()] = zr * zr + zi * zi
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
fn par_for_keeps_the_pointer_of_a_list_of_atomics_in_a_register() {
    let dir = std::env::temp_dir().join(format!("ks_par_atomics_ir_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("bins.ks");
    let exe = dir.join(if cfg!(windows) { "bins.exe" } else { "bins" });
    let text = r#"
use std.sync.AtomicU64
use std.sync.Ordering
fn main() {
    // The program has one argument, its name, but the compiler does not know that.
    let n = 2048usize * BlockingIo.new().args().len()
    var bins = List[AtomicU64].with_capacity(n)
    for _ in 0usize..n { bins.push(AtomicU64.new(0u64)) }
    par for i in 0usize..100000usize {
        let _ = bins[checked (i.wrapping_mul(7usize) & 2047usize)].fetch_add(1u64, Ordering.Relaxed)
    }
    var sum = 0u64
    for b in bins[..] { sum += b.load(Ordering.Relaxed) }
    let io = BlockingIo.new()
    io.println(f"{sum}".to_string().as_str())
}
"#;
    std::fs::write(&src, text).unwrap();
    let args = ["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), "--emit-llvm"];
    let build = Command::new(env!("CARGO_BIN_EXE_ksc")).args(args).output().unwrap();
    assert!(build.status.success(), "build failed:\n{}", String::from_utf8_lossy(&build.stderr));
    let run = Command::new(&exe).output().unwrap();
    let ir = std::fs::read_to_string(exe.with_extension("ll")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "100000");

    let chunk = ir.split("\ndefine ").find(|f| f.lines().next().unwrap().contains("@__ks_par_chunk_") || f.lines().next().unwrap().contains("@part")).expect("a chunk function");
    let chunk = &chunk[..chunk.find("\n}").unwrap()];
    let (_, in_loop) = chunk.split_once(" = phi ").expect("a loop");
    assert!(in_loop.contains("atomicrmw"), "no atomic operation in the loop:\n{chunk}");
    assert!(in_loop.contains("@llvm.trap()"), "the index is no longer checked, so this tests nothing:\n{chunk}");
    assert!(!in_loop.contains("= load ptr"), "the loop loads the pointer of the list:\n{chunk}");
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
        g.start(fn[&x]() { x += 1 })
    }
}
"#,
        "E0033",
    );

    // 7. `TaskGroup` escaping function return -> E0024
    expect_err(
        "tg_escape",
        r#"
use std.task.TaskGroup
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
    let xs = List[i64].new()
    par for chunk in xs.chunks_mut(4usize) {
        let _ = chunk.len()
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
    var xs = List[i64].with_capacity(8usize)
    for i in 0..8 { xs.push(i) }
    par for (bi, chunk) in xs.chunks_mut(4usize) {
        chunk[0usize] = xs[bi]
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
    var xs: Array[i64, 8] = Array.filled(0)
    let offs: Array[usize, 3] = [0usize, 4usize, 8usize]
    par for (bi, chunk) in xs.split_at_offsets_mut(offs) {
        xs[bi] = 1
        let _ = chunk.len()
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
    par_set_threads(4usize)

    // 1. Even chunks with uneven tail on List[i64]
    var xs = List[i64].with_capacity(10usize)
    for i in 0..10 {
        xs.push(i)
    }
    par for(grain: 1) (bi, chunk) in xs.chunks_mut(4usize) {
        let base = (bi * 100usize).wrapping_to_i64()
        for k in 0..chunk.len() {
            chunk[k] = base + chunk[k]
        }
    }
    assert(xs.len() >= 10)
    assert(xs[0usize] == 0)
    assert(xs[3usize] == 3)
    assert(xs[4usize] == 104)
    assert(xs[7usize] == 107)
    assert(xs[8usize] == 208)
    assert(xs[9usize] == 209)

    // 2. Chunks without index on Array[i64, 8]
    var arr: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    par for chunk in arr.chunks_mut(3usize) {
        for k in 0..chunk.len() {
            chunk[k] = chunk[k] * 10
        }
    }
    assert(arr[0] == 10)
    assert(arr[7] == 80)

    // 3. Uneven offsets (including an empty bucket) + in-place sort_unstable
    var flat = List[i64].with_capacity(9usize)
    let init_vals: Array[i64, 9] = [30, 10, 20, 99, 5, 4, 3, 2, 1]
    for i in 0..9 {
        flat.push(init_vals[i])
    }
    let offs: Array[usize, 5] = [0usize, 3usize, 3usize, 4usize, 9usize]
    var lens: Array[usize, 4] = Array.filled(0usize)
    par for(grain: 1) (b, bucket) in flat.split_at_offsets_mut(offs) {
        lens[b] = bucket.len()
        bucket.sort_unstable()
    }
    assert(lens[0] == 3usize)
    assert(lens[1] == 0usize)
    assert(lens[2] == 1usize)
    assert(lens[3] == 5usize)
    assert(flat[0usize] == 10 && flat[1usize] == 20 && flat[2usize] == 30)
    assert(flat[3usize] == 99)
    assert(flat[4usize] == 1 && flat[8usize] == 5)

    BlockingIo.new().println("chunks-ok")
}
"#,
    );
    assert_eq!(out.trim(), "chunks-ok");
}

#[test]
fn par_for_chunks_mut_32_bands_splits_and_computes_correctly() {
    let out = run_ks(
        "par_chunks_mut_32_bands",
        r#"
use std.sync.AtomicI64
use std.sync.Ordering
fn main() {
    par_set_threads(4usize)
    assert(par_num_threads() == 4usize)

    // 32 bands of 64 elements (matching matmul n=2048, bs=64): verify every band is
    // visited once with exact chunk length 64 and disjoint writes produce exact values,
    // without depending on OS thread scheduling, core count, or CPU affinity.
    var buf = List[i64].filled(32usize * 64usize, -1)
    var band_lens: Array[usize, 32] = Array.filled(0usize)
    let bands_done = AtomicI64.new(0)

    par for(grain: 1) (bi, band) in buf.chunks_mut(64usize) {
        let _ = bands_done.fetch_add(1, Ordering.SeqCst)
        band_lens[checked bi] = band.len()
        for j in 0usize..band.len() {
            band[j] = (bi * 1000usize + j).wrapping_to_i64()
        }
    }

    assert(bands_done.load(Ordering.SeqCst) == 32)
    for bi in 0usize..32usize {
        assert(band_lens[bi] == 64usize)
        for j in 0usize..64usize {
            assert(buf[bi * 64usize + j] == (bi * 1000usize + j).wrapping_to_i64())
        }
    }
    BlockingIo.new().println("chunks-32-ok")
}
"#,
    );
    assert_eq!(out.trim(), "chunks-32-ok");
}

#[test]
fn std_sort_unstable_and_stable_correctness_and_stability() {
    let out = run_ks(
        "std_sort_suite",
        r#"
@derive(Copy)
type Pair {
    key: i64,
    orig: i64,
}

fn check_sorted(xs: List[i64]) {
    var i: usize = 1usize
    while i < xs.len() {
        assert(xs[i - 1usize] <= xs[i])
        i += 1usize
    }
}

fn splitmix(inout s: u64) -> u64 {
    s = s + 0x9E3779B97F4A7C15u64
    var z = s
    z = z.bit_xor(z.shr(30u64)) * 0xBF58476D1CE4E5B9u64
    z = z.bit_xor(z.shr(27u64)) * 0x94D049BB133111EBu64
    z.bit_xor(z.shr(31u64))
}

fn main() {
    // 1. Edge cases: empty, 1, small
    var e1 = List[i64].new()
    e1.sort()
    e1.sort_unstable()
    assert(e1.len() == 0usize)

    var one = List[i64].new()
    one.push(42)
    one.sort()
    one.sort_unstable()
    assert(one[0usize] == 42)

    // 2. Random (2000 elements): both sort and sort_unstable produce identical sorted output
    var rng: u64 = 0xDEADBEEF12345678u64
    var r_stable = List[i64].with_capacity(2000usize)
    var r_unstable = List[i64].with_capacity(2000usize)
    for _ in 0..2000 {
        let v = (splitmix(&rng) % 100000u64).wrapping_to_i64() - 50000
        r_stable.push(v)
        r_unstable.push(v)
    }
    r_stable.sort()
    r_unstable.sort_unstable()
    check_sorted(r_stable)
    check_sorted(r_unstable)
    assert(r_stable.len() >= 2000)
    for i in 0..2000 {
        assert(r_stable[i] == r_unstable[checked i])
    }

    // 3. Already sorted (1000 elements)
    var asc1 = List[i64].with_capacity(1000usize)
    var asc2 = List[i64].with_capacity(1000usize)
    for i in 0..1000 {
        asc1.push(i)
        asc2.push(i)
    }
    asc1.sort()
    asc2.sort_unstable()
    assert(asc1.len() >= 1000)
    assert(asc2.len() >= 1000)
    for i in 0..1000 {
        assert(asc1[i] == i.wrapping_to_i64() && asc2[i] == i.wrapping_to_i64())
    }

    // 4. Strictly reversed (1000 elements)
    var rev1 = List[i64].with_capacity(1000usize)
    var rev2 = List[i64].with_capacity(1000usize)
    for i in 0..1000 {
        rev1.push(999 - i)
        rev2.push(999 - i)
    }
    rev1.sort()
    rev2.sort_unstable()
    assert(rev1.len() >= 1000)
    assert(rev2.len() >= 1000)
    for i in 0..1000 {
        assert(rev1[i] == i.wrapping_to_i64() && rev2[i] == i.wrapping_to_i64())
    }

    // 5. Many duplicates (1500 elements with only 7 distinct values) + all equal
    var dup1 = List[i64].with_capacity(1500usize)
    var dup2 = List[i64].with_capacity(1500usize)
    for i in 0..1500 {
        let v = (i * 37) % 7
        dup1.push(v)
        dup2.push(v)
    }
    dup1.sort()
    dup2.sort_unstable()
    check_sorted(dup1)
    check_sorted(dup2)
    assert(dup1.len() >= 1500)
    assert(dup2.len() >= 1500)
    for i in 0..1500 {
        assert(dup1[i] == dup2[i])
    }

    var eq = List[i64].with_capacity(500usize)
    for _ in 0..500 { eq.push(7) }
    eq.sort_unstable()
    eq.sort()
    assert(eq.len() >= 500)
    assert(eq[0usize] == 7 && eq[499usize] == 7)

    // 6. Stability test for `sort_by` on 600 `(key, orig)` pairs with 11 distinct keys
    var pairs = List[Pair].with_capacity(600usize)
    for i in 0..600 {
        pairs.push(Pair(key: (i * 13) % 11, orig: i))
    }
    pairs.sort_by(fn(a: Pair, b: Pair) => a.key < b.key)
    var idx: usize = 1usize
    while idx < pairs.len() {
        let prev = pairs[idx - 1usize]
        let cur = pairs[idx]
        assert(prev.key <= cur.key)
        if prev.key == cur.key {
            assert(prev.orig < cur.orig)
        }
        idx += 1usize
    }

    // 7. Non-Copy `Drop` type (`List[String]`) with both `sort` and `sort_unstable`
    var words = List[String].new()
    words.push(String.from_str("delta"))
    words.push(String.from_str("alpha"))
    words.push(String.from_str("charlie"))
    words.push(String.from_str("bravo"))
    words.sort_unstable()
    assert(words[0usize].as_str() == "alpha")
    assert(words[1usize].as_str() == "bravo")
    assert(words[2usize].as_str() == "charlie")
    assert(words[3usize].as_str() == "delta")
    words.sort_by(fn(a: String, b: String) => b < a)
    assert(words[0usize].as_str() == "delta")
    assert(words[3usize].as_str() == "alpha")

    BlockingIo.new().println("sort-ok")
}
"#,
    );
    assert_eq!(out.trim(), "sort-ok");
}

#[test]
fn std_sort_randomized_hardening_all_sizes_and_patterns() {
    let src = r#"
@derive(Copy)
type Item {
    key: i64,
    orig: i64,
}

fn splitmix(inout s: u64) -> u64 {
    s = s + 0x9E3779B97F4A7C15u64
    var z = s
    z = z.bit_xor(z.shr(30u64)) * 0xBF58476D1CE4E5B9u64
    z = z.bit_xor(z.shr(27u64)) * 0x94D049BB133111EBu64
    z.bit_xor(z.shr(31u64))
}

// Simple O(n^2) stable reference insertion sort.
fn ref_sort(inout xs: List[i64]) {
    let n = xs.len()
    var i: usize = 1usize
    while i < n {
        var j = i
        while j > 0usize && xs[j] < xs[j - 1usize] {
            xs.swap(j, j - 1usize)
            j -= 1usize
        }
        i += 1usize
    }
}

fn verify_case(base: List[i64], do_ref: bool) {
    let n = base.len()
    var a = base.clone()
    var b = base.clone()
    a.sort_unstable()
    b.sort()
    var i: usize = 1usize
    while i < n {
        assert(a[checked i - 1usize] <= a[checked i])
        assert(b[checked i - 1usize] <= b[checked i])
        i += 1usize
    }
    assert(n <= a.len())
    for k in 0..n {
        assert(a[k] == b[checked k])
    }
    if do_ref {
        var r = base.clone()
        ref_sort(&r)
        assert(n <= r.len())
        for k in 0..n {
            assert(a[k] == r[k])
        }
    }
}

fn test_size(io: BlockingIo, n: usize, inout rng: u64, do_ref: bool) {
    // Pattern 0: random
    io.println(f"case i64 n={n} pattern=random".to_string().as_str())
    var p0 = List[i64].with_capacity(n)
    for _ in 0..n { p0.push((splitmix(&rng) % 10000u64).wrapping_to_i64() - 5000) }
    verify_case(p0, do_ref)

    // Pattern 1: sorted
    io.println(f"case i64 n={n} pattern=sorted".to_string().as_str())
    var p1 = List[i64].with_capacity(n)
    for i in 0..n { p1.push(i.wrapping_to_i64()) }
    verify_case(p1, do_ref)

    // Pattern 2: reversed
    io.println(f"case i64 n={n} pattern=reversed".to_string().as_str())
    var p2 = List[i64].with_capacity(n)
    for i in 0..n { p2.push((n - i).wrapping_to_i64()) }
    verify_case(p2, do_ref)

    // Pattern 3: all-equal
    io.println(f"case i64 n={n} pattern=all-equal".to_string().as_str())
    var p3 = List[i64].with_capacity(n)
    for _ in 0..n { p3.push(42) }
    verify_case(p3, do_ref)

    // Pattern 4: few distinct (% 5)
    io.println(f"case i64 n={n} pattern=few-5".to_string().as_str())
    var p4 = List[i64].with_capacity(n)
    for _ in 0..n { p4.push((splitmix(&rng) % 5u64).wrapping_to_i64()) }
    verify_case(p4, do_ref)

    // Pattern 5: sawtooth (i % 17)
    io.println(f"case i64 n={n} pattern=sawtooth-17".to_string().as_str())
    var p5 = List[i64].with_capacity(n)
    for i in 0..n { p5.push((i % 17usize).wrapping_to_i64()) }
    verify_case(p5, do_ref)

    // Stability check for `sort_by`
    io.println(f"case Item n={n} pattern=sort_by-stability".to_string().as_str())
    var items = List[Item].with_capacity(n)
    for i in 0..n {
        items.push(Item(key: (splitmix(&rng) % 7u64).wrapping_to_i64(), orig: i.wrapping_to_i64()))
    }
    items.sort_by(fn(x: Item, y: Item) => x.key < y.key)
    var j: usize = 1usize
    while j < n {
        let prev = items[j - 1usize]
        let cur = items[j]
        assert(prev.key <= cur.key)
        if prev.key == cur.key {
            assert(prev.orig < cur.orig)
        }
        j += 1usize
    }
}

fn main() {
    let io = BlockingIo.new()
    var rng: u64 = 0xCAFEBABE12345678u64
    // Exhaustive sizes 0..=130 (covers 0, 1, 24, 64, 128 and every boundary around them)
    for sz in 0usize..131usize {
        test_size(io, sz, &rng, true)
    }
    // Larger sizes around block boundaries (128, 192, 256, 384, 512, 1024)
    let big: Array[usize, 12] = [
        131usize, 150usize, 191usize, 192usize, 193usize, 255usize,
        256usize, 257usize, 384usize, 511usize, 512usize, 1024usize,
    ]
    for k in 0..12 {
        test_size(io, big[k], &rng, big[k] <= 257usize)
    }
    io.println("hardening-ok")
}
"#;
    let out = run_ks("std_sort_hardening", src);
    assert!(
        out.trim().ends_with("hardening-ok"),
        "expected hardening-ok, got:\n{out}"
    );

    // Also run the exact same hardening suite with `--no-sort-dispatch` (driftsort/ipnsort only)
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_sort_hard_nodisp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();
    let out_nodisp = Command::new(ksc)
        .args(["run", "--no-sort-dispatch", src_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out_nodisp.status.success(),
        "hardening --no-sort-dispatch failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out_nodisp.stdout),
        String::from_utf8_lossy(&out_nodisp.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out_nodisp.stdout)
            .trim()
            .ends_with("hardening-ok")
    );
}

#[test]
fn std_sort_type_dispatch_floats_and_sort_by_key() {
    let src = r#"
@derive(Copy)
type Rec {
    k: u64,
    orig: usize,
}

@derive(Copy)
type WideRec {
    k: u64,
    orig: usize,
    pad0: u64,
    pad1: u64,
}

type StrRec {
    tag: String,
    orig: usize,
}

fn f32_bits(x: f32) -> u32 {
    var v = x
    unsafe { ptr_of(&v).cast[u32]().read() }
}

fn f32_from_bits(b: u32) -> f32 {
    var v = b
    unsafe { ptr_of(&v).cast[f32]().read() }
}

fn f64_bits(x: f64) -> u64 {
    var v = x
    unsafe { ptr_of(&v).cast[u64]().read() }
}

fn f64_from_bits(b: u64) -> f64 {
    var v = b
    unsafe { ptr_of(&v).cast[f64]().read() }
}

fn splitmix(inout s: u64) -> u64 {
    s = s + 0x9E3779B97F4A7C15u64
    var z = s
    z = (z ^ (z >> 30u64)) * 0xBF58476D1CE4E5B9u64
    z = (z ^ (z >> 27u64)) * 0x94D049BB133111EBu64
    z ^ (z >> 31u64)
}

fn main() {
    var rng: u64 = 0x1122334455667788u64

    // 1. Counting sort: bool (n = 128)
    var bs = List[bool].with_capacity(128usize)
    var false_cnt: usize = 0usize
    for _ in 0..128 {
        let b = (splitmix(&rng) & 1u64) == 1u64
        if !b { false_cnt += 1usize }
        bs.push(b)
    }
    bs.sort()
    assert(bs.len() >= 128)
    for i in 0usize..128usize {
        assert(bs[i] == (i >= false_cnt))
    }

    // 2. Counting sort: u8 & i8 (n = 300, negative values)
    var u8s = List[u8].with_capacity(300usize)
    var i8s = List[i8].with_capacity(300usize)
    for _ in 0..300 {
        let r = splitmix(&rng)
        u8s.push(r.wrapping_to_u8())
        i8s.push(r.wrapping_to_i8())
    }
    u8s.sort()
    i8s.sort()
    assert(u8s.len() >= 300)
    for i in 1usize..300usize {
        assert(u8s[checked i - 1usize] <= u8s[i])
        assert(i8s[checked i - 1usize] <= i8s[checked i])
    }

    // 3. Counting sort: u16 & i16 (n = 4200, above 4096 threshold, negative values)
    var u16s = List[u16].with_capacity(4200usize)
    var i16s = List[i16].with_capacity(4200usize)
    for _ in 0..4200 {
        let r = splitmix(&rng)
        u16s.push(r.wrapping_to_u16())
        i16s.push(r.wrapping_to_i16())
    }
    u16s.sort()
    i16s.sort()
    assert(u16s.len() >= 4200)
    for i in 1usize..4200usize {
        assert(u16s[checked i - 1usize] <= u16s[i])
        assert(i16s[checked i - 1usize] <= i16s[checked i])
    }

    // 4. Radix sort: u32, i32, u64, i64, usize, isize (n = 400, above 256 threshold)
    var u32s = List[u32].with_capacity(400usize)
    var i32s = List[i32].with_capacity(400usize)
    var u64s = List[u64].with_capacity(400usize)
    var i64s = List[i64].with_capacity(400usize)
    var uszs = List[usize].with_capacity(400usize)
    var iszs = List[isize].with_capacity(400usize)
    for _ in 0..400 {
        let r = splitmix(&rng)
        u32s.push(r.wrapping_to_u32())
        i32s.push(r.wrapping_to_i32())
        u64s.push(r)
        i64s.push(r.wrapping_to_i64())
        uszs.push(r.to_usize())
        iszs.push(r.wrapping_to_isize())
    }
    u32s.sort()
    i32s.sort()
    u64s.sort()
    i64s.sort()
    uszs.sort()
    iszs.sort()
    assert(u32s.len() >= 400)
    for i in 1usize..400usize {
        assert(u32s[checked i - 1usize] <= u32s[i])
        assert(i32s[checked i - 1usize] <= i32s[checked i])
        assert(u64s[checked i - 1usize] <= u64s[checked i])
        assert(i64s[checked i - 1usize] <= i64s[checked i])
        assert(uszs[checked i - 1usize] <= uszs[checked i])
        assert(iszs[checked i - 1usize] <= iszs[checked i])
    }

    // 5. Float total_cmp order: f32 and f64 (including -NaN payloads, -Inf, -1.0, -0.0, +0.0, +1.0, +Inf, +NaN payloads)
    // Test both small (comparison path) and n = 300 (radix path).
    var fs = List[f64].with_capacity(300usize)
    let neg_nan_big = f64_from_bits(0xFFF8000000000002u64)
    let neg_nan_sml = f64_from_bits(0xFFF8000000000001u64)
    let neg_inf     = f64_from_bits(0xFFF0000000000000u64)
    let neg_zero    = f64_from_bits(0x8000000000000000u64)
    let pos_zero    = f64_from_bits(0x0000000000000000u64)
    let pos_inf     = f64_from_bits(0x7FF0000000000000u64)
    let pos_nan_sml = f64_from_bits(0x7FF8000000000001u64)
    let pos_nan_big = f64_from_bits(0x7FF8000000000002u64)

    fs.push(pos_nan_big)
    fs.push(pos_zero)
    fs.push(neg_zero)
    fs.push(neg_nan_sml)
    fs.push(pos_inf)
    fs.push(neg_inf)
    fs.push(pos_nan_sml)
    fs.push(neg_nan_big)
    fs.push(1.5)
    fs.push(-1.5)
    for i in 0..290 {
        let v = (i.to_f64() - 145.0) * 0.25
        if v != 0.0 {
            fs.push(v)
        } else {
            fs.push(2.25)
        }
    }
    fs.sort()
    assert(f64_bits(fs[0usize]) == f64_bits(neg_nan_big))
    assert(f64_bits(fs[1usize]) == f64_bits(neg_nan_sml))
    assert(f64_bits(fs[2usize]) == f64_bits(neg_inf))
    assert(fs.len() >= 300)
    assert(f64_bits(fs[297usize]) == f64_bits(pos_inf))
    assert(f64_bits(fs[298usize]) == f64_bits(pos_nan_sml))
    assert(f64_bits(fs[299usize]) == f64_bits(pos_nan_big))
    // Verify -0.0 comes strictly before +0.0
    var idx_nz: usize = 0usize
    var idx_pz: usize = 0usize
    for i in 0usize..300usize {
        let b = f64_bits(fs[i])
        if b == 0x8000000000000000u64 { idx_nz = i }
        if b == 0x0000000000000000u64 { idx_pz = i }
    }
    assert(idx_nz + 1usize == idx_pz)

    // Small f32 list (comparison path) must also use total_cmp order
    var f32s = List[f32].new()
    let f32_nz = f32_from_bits(0x80000000u32)
    let f32_pz = f32_from_bits(0x00000000u32)
    let f32_nn = f32_from_bits(0xFFC00001u32)
    let f32_pn = f32_from_bits(0x7FC00001u32)
    f32s.push(f32_pn)
    f32s.push(f32_pz)
    f32s.push(f32_nz)
    f32s.push(f32_nn)
    f32s.sort()
    assert(f32_bits(f32s[0usize]) == 0xFFC00001u32)
    assert(f32_bits(f32s[1usize]) == 0x80000000u32)
    assert(f32_bits(f32s[2usize]) == 0x00000000u32)
    assert(f32_bits(f32s[3usize]) == 0x7FC00001u32)

    // 6a. `sort_by_key` on small Copy Rec (<= 16 B -> direct sort): stable
    var recs = List[Rec].with_capacity(400usize)
    for i in 0usize..400usize {
        recs.push(Rec(k: splitmix(&rng) & 15u64, orig: i))
    }
    recs.sort_by_key(fn(r: Rec) => r.k)
    for i in 1usize..400usize {
        let prev = recs[i - 1usize]
        let cur = recs[i]
        assert(prev.k < cur.k || (prev.k == cur.k && prev.orig < cur.orig))
    }

    // 6b. `sort_by_key` on wide WideRec (> 16 B -> cached-key path): stable + key called ONCE per element
    var wrecs = List[WideRec].with_capacity(400usize)
    for i in 0usize..400usize {
        wrecs.push(WideRec(k: splitmix(&rng) & 15u64, orig: i, pad0: 0u64, pad1: 0u64))
    }
    var key_calls: usize = 0usize
    wrecs.sort_by_key(fn[&key_calls](r: WideRec) -> u64 {
        key_calls += 1usize
        r.k
    })
    assert(key_calls == 400usize)
    for i in 1usize..400usize {
        let prev = wrecs[i - 1usize]
        let cur = wrecs[i]
        assert(prev.k < cur.k || (prev.k == cur.k && prev.orig < cur.orig))
    }

    // 7. `sort_by_key` (non-primitive String key -> cached driftsort): stable + key called ONCE per element
    var srecs = List[StrRec].new()
    srecs.push(StrRec(tag: String.from_str("b"), orig: 0usize))
    srecs.push(StrRec(tag: String.from_str("a"), orig: 1usize))
    srecs.push(StrRec(tag: String.from_str("b"), orig: 2usize))
    srecs.push(StrRec(tag: String.from_str("a"), orig: 3usize))
    var skey_calls: usize = 0usize
    {
        var sm = srecs.as_slice_mut()
        sm.sort_by_key(fn[&skey_calls](r: StrRec) -> String {
            skey_calls += 1usize
            r.tag.clone()
        })
    }
    assert(skey_calls == 4usize)
    assert(srecs[0usize].orig == 1usize && srecs[1usize].orig == 3usize)
    assert(srecs[2usize].orig == 0usize && srecs[3usize].orig == 2usize)

    // 8. `sort_by` with user comparator NEVER takes the radix path (custom descending order + call count)
    var desc = List[u64].with_capacity(400usize)
    for _ in 0..400 {
        desc.push(splitmix(&rng))
    }
    var cmp_calls: usize = 0usize
    desc.sort_by(fn[&cmp_calls](a: u64, b: u64) -> bool {
        cmp_calls += 1usize
        a > b
    })
    assert(cmp_calls > 400usize)
    assert(desc.len() >= 400)
    for i in 1usize..400usize {
        assert(desc[checked i - 1usize] >= desc[i])
    }

    BlockingIo.new().println("dispatch-ok")
}
"#;
    // Run with default type-dispatch ON
    let out_disp = run_ks("sort_dispatch_on", src);
    assert_eq!(out_disp.trim(), "dispatch-ok");

    // Also verify `--no-sort-dispatch` builds and produces identical results
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_sort_nodisp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();
    let out_nodisp = Command::new(ksc)
        .args(["run", "--no-sort-dispatch", src_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out_nodisp.status.success(),
        "--no-sort-dispatch failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out_nodisp.stdout),
        String::from_utf8_lossy(&out_nodisp.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out_nodisp.stdout).trim(), "dispatch-ok");
}

const RACE_PRELUDE: &str = r#"
type Pair { w: usize, a: List[i64], b: List[i64] }
type Count { n: i64 }
fn list() -> List[i64] { List[i64].filled(64usize, 1) }
fn pair() -> Pair { Pair(w: 4usize, a: list(), b: list()) }
fn total(xs: Slice[i64]) -> i64 { xs.iter().sum() }
fn put(xs: SliceMut[i64], i: usize) requires i < xs.len() { xs[i] = 1 }
fn step(inout c: Count) { c.n += 1 }
"#;

/// `(what, rejected body of main, accepted twin)`. Rejections must be E0034.
fn check_races(cases: &[(&str, &str, &str)]) {
    let check = |body: &str| {
        let src = format!("{RACE_PRELUDE}fn main() {{\n{body}\n}}\n");
        let ast = ks_syntax::parse(&src).unwrap_or_else(|e| panic!("{e:?}\n{src}"));
        ks_sema::check_module(&ast).map(|_| ()).map_err(|e| (e.code.to_string(), e.message))
    };
    let mut wrong = Vec::new();
    for (what, reject, accept) in cases {
        match check(reject) {
            Err((code, _)) if code == "E0034" => {}
            other => wrong.push(format!("{what}: expected E0034, got {other:?}")),
        }
        if let Err(e) = check(accept) {
            wrong.push(format!("{what}: the accepted twin must compile, got {e:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn par_for_reads_of_the_written_list() {
    check_races(&[
        (
            "a view made before the loop",
            "var xs = list()\nlet s = xs[0usize..64usize]\npar for i in 0usize..63usize { xs[i] = s[i + 1usize] }",
            "var xs = list()\nlet c = xs.clone()\nlet s = c[0usize..64usize]\npar for i in 0usize..63usize { xs[i] = s[i + 1usize] }",
        ),
        (
            "a view iterated by the loop",
            "var xs = list()\npar for (i, x) in xs.as_slice() { xs[i] = x * 2 }",
            "var xs = list()\npar for (i, x) in xs { xs[i] = x * 2 }",
        ),
        (
            "match",
            "var xs = list()\npar for i in 0usize..63usize { xs[i] = match xs[i + 1usize] { 0 => 1, v => v } }",
            "var xs = list()\npar for i in 0usize..63usize { xs[i] = match xs[i] { 0 => 1, v => v } }",
        ),
        (
            "tuple literal",
            "var xs = list()\npar for i in 0usize..63usize {\nlet t = (xs[i + 1usize], 1)\nxs[i] = t.0\n}",
            "var xs = list()\npar for i in 0usize..63usize {\nlet t = (xs[i], 1)\nxs[i] = t.0\n}",
        ),
        (
            "closure",
            "var xs = list()\npar for i in 0usize..63usize {\nlet f = fn(k: usize) -> i64 { xs[k] }\nxs[i] = f(i + 1usize)\n}",
            "var xs = list()\nlet ys = list()\npar for i in 0usize..63usize {\nlet f = fn(k: usize) -> i64 { ys[k] }\nxs[i] = f(i + 1usize)\n}",
        ),
        (
            "iterator",
            "var xs = list()\npar for i in 0usize..64usize { xs[i] = xs.iter().sum() }",
            "var xs = list()\nlet t = xs.iter().sum()\npar for i in 0usize..64usize { xs[i] = t }",
        ),
        (
            "argument",
            "var xs = list()\npar for i in 0usize..64usize { xs[i] = total(xs.as_slice()) }",
            "var xs = list()\npar for i in 0usize..64usize { xs[i] = xs[i] + xs.len().wrapping_to_i64() }",
        ),
        (
            "a slice made in the body",
            "var xs = list()\npar for i in 0usize..63usize {\nlet s = xs[i..64usize]\nxs[i] = s[1usize]\n}",
            "var rows = List[List[i64]].new()\nrows.push(list())\npar for i in 0usize..1usize {\nlet r = rows[i].as_slice_mut()\nfor j in 0usize..63usize { r[j] = r[j + 1usize] }\n}",
        ),
        (
            "fields",
            "var s = pair()\npar for i in 0usize..63usize { s.a[i] = s.a[i + 1usize] }",
            "var s = pair()\npar for i in 0usize..63usize { s.a[i] = s.b[i + 1usize] }",
        ),
        (
            "two lists that read each other",
            "var xs = list()\nvar ys = list()\npar for i in 0usize..63usize {\nxs[i] = ys[i + 1usize]\nys[i] = 2\n}",
            "var xs = list()\nvar ys = list()\npar for i in 0usize..63usize {\nxs[i] = ys[i]\nys[i] = 2\n}",
        ),
    ]);
}

#[test]
fn par_for_strides() {
    check_races(&[
        (
            "two strides on one list",
            "var xs = list()\npar for i in 0usize..5usize {\nxs[i * 2usize + 1usize] = 1\nxs[i * 3usize + 1usize] = 2\n}",
            "var xs = list()\npar for i in 0usize..5usize {\nxs[i * 3usize] = 1\nxs[i * 3usize + 1usize] = xs[i * 3usize + 2usize]\n}",
        ),
        (
            "a stride that differs per iteration",
            "var xs = list()\npar for i in 0usize..5usize {\nlet k = 8usize - i\nfor j in 0usize..k { xs[i * k + j] = 1 }\n}",
            "var xs = list()\nlet w = 4usize\npar for i in 0usize..5usize {\nlet k = w * 2usize\nfor j in 0usize..k { xs[i * k + j] = 1 }\n}",
        ),
        (
            "a stride changed inside the loop",
            "var xs = list()\npar for i in 0usize..5usize {\nvar k = 2usize\nk += i\nfor j in 0usize..k { xs[i * k + j] = 1 }\n}",
            "var s = pair()\npar for y in 0usize..16usize { for x in 0usize..s.w { s.a[y * s.w + x] = 1 } }",
        ),
        (
            "an offset past the stride",
            "var xs = list()\nlet w = 4usize\nlet h = 5usize\npar for i in 0usize..4usize { for j in 0usize..h { xs[i * w + j] = 1 } }",
            "var xs = list()\nlet w = 4usize\npar for i in 0usize..4usize { for j in 0usize..w { xs[i * w + j] = 1 } }",
        ),
        (
            "a stride that may be zero",
            "var xs = list()\nlet w = 0usize\npar for i in 0usize..4usize { xs[i * w] = 1 }",
            "var xs = list()\npar for i in 0usize..4usize {\nlet at = i * 8usize\nxs[at] = 1\n}",
        ),
        (
            "rows and columns of one grid",
            "var g = List[List[i64]].new()\npar for y in 0usize..4usize { for x in 0usize..4usize { g[x][y] = g[y][x] } }",
            "var g = List[List[i64]].new()\npar for y in 0usize..4usize { for x in 0usize..4usize { g[x][y] = 1 } }",
        ),
    ]);
}

#[test]
fn par_for_changes_outside_its_own_elements() {
    check_races(&[
        (
            "a copy of an outer mutable view",
            "var xs = list()\nlet m = xs.as_slice_mut()\npar for i in 0usize..5usize {\nlet t = m\nt[0usize] = 1\n}",
            "var xs = list()\nlet m = xs.as_slice_mut()\npar for i in 0usize..5usize { m[i] = m[i] + 1 }",
        ),
        (
            "a mutable view passed on",
            "var xs = list()\nlet m = xs.as_slice_mut()\npar for i in 0usize..5usize { put(m, i) }",
            "var rows = List[List[i64]].new()\nrows.push(list())\npar for i in 0usize..1usize { put(rows[i].as_slice_mut(), 0usize) }",
        ),
        (
            "a method that changes its receiver",
            "var m = Map[i64, i64].new()\npar for i in 0..8 { let _ = m.insert(i, i) }",
            "var rows = List[List[i64]].new()\nrows.push(list())\npar for i in 0usize..1usize { rows[i].push(1) }",
        ),
        (
            "an `inout` argument",
            "var c = Count(n: 0)\npar for i in 0..8 { step(&c) }",
            "var cs = List[Count].new()\ncs.push(Count(n: 0))\npar for i in 0usize..1usize { step(&cs[i]) }",
        ),
        (
            "moving a captured value",
            "var xs = list()\npar for i in 0..8 { let y = move xs }",
            "var xs = list()\npar for i in 0..8 { let y = xs.clone() }",
        ),
        (
            "iter_mut",
            "var xs = list()\npar for i in 0..8 { for x in xs.iter_mut() { x.set(1) } }",
            "var xs = list()\npar for i in 0..8 { for x in xs { let _ = x } }",
        ),
        (
            "a region",
            "region r { par for i in 0..8 { let b = r.alloc(1) } }",
            "par for i in 0..8 { region r { let b = r.alloc(1) } }",
        ),
        (
            "the offsets that split the chunks",
            "var xs = list()\nvar offs: Array[usize, 3] = [0usize, 4usize, 64usize]\npar for (b, c) in xs.split_at_offsets_mut(offs) { offs[b] = 0usize }",
            "var xs = list()\nvar offs: Array[usize, 3] = [0usize, 4usize, 64usize]\npar for (b, c) in xs.split_at_offsets_mut(offs) { c[0usize] = offs[b + 1usize].wrapping_to_i64() }",
        ),
        (
            "a nested loop over the same list",
            "var xs = list()\npar for i in 0..8 { par for j in 0usize..8usize { xs[j] = 1 } }",
            "var xs = list()\nlet ys = list()\npar for i in 0usize..8usize {\nxs[i] = par for j in 0usize..8usize reduce(+: 0) { ys[j] }\n}",
        ),
    ]);
}

/// Every loop shape the checker accepts must give the serial result, whatever the thread count.
#[test]
fn accepted_par_loops_match_a_serial_run() {
    let src = r#"
type Pair { a: List[i64], b: List[i64] }
type Grid { w: usize, cells: List[i64] }

fn seed(n: usize) -> List[i64] {
    var xs = List[i64].with_capacity(n)
    for i in 0usize..n { xs.push((i.wrapping_to_i64() * 7919) % 1009) }
    xs
}

fn main() {
    let n = 4096usize
    let w = 16usize
    for threads in 1usize..9usize {
        par_set_threads(threads)
        for _ in 0..20 {
            // Different fields of one value.
            var p = Pair(a: seed(n), b: seed(n + 1usize))
            var q = Pair(a: seed(n), b: seed(n + 1usize))
            par for(grain: 1) i in 0usize..n { p.a[i] = p.a[checked i] * 3 + p.b[checked i + 1usize] }
            for i in 0usize..n { q.a[i] = q.a[checked i] * 3 + q.b[checked i + 1usize] }

            // A stride read from a field, and one computed in the body.
            var g = Grid(w: w, cells: seed(n))
            var h = Grid(w: w, cells: seed(n))
            par for(grain: 1) y in 0usize..(n / w) {
                for x in 0usize..g.w { g.cells[checked y * g.w + x] += (y * x).wrapping_to_i64() }
            }
            for y in 0usize..(n / w) {
                for x in 0usize..h.w { h.cells[checked y * h.w + x] += (y * x).wrapping_to_i64() }
            }
            var s = seed(n)
            var t = seed(n)
            par for(grain: 1) i in 0usize..(n / 4usize) {
                let k = 4usize
                let at = i * k
                s[at] = s[checked at + 1usize] + s[checked at + 3usize]
                s[at + 2usize] = s[at]
            }
            for i in 0usize..(n / 4usize) {
                t[i * 4usize] = t[checked i * 4usize + 1usize] + t[checked i * 4usize + 3usize]
                t[i * 4usize + 2usize] = t[i * 4usize]
            }

            // The iterated list is also the written one.
            var u = seed(n)
            var v = seed(n)
            par for(grain: 1) (i, x) in u { u[i] = x * x }
            assert(n <= q.a.len())
            for i in 0usize..n { v[i] = v[checked i] * v[i] }

            assert(n <= p.a.len())
            for i in 0usize..n {
                assert(p.a[i] == q.a[i])
                assert(g.cells[checked i] == h.cells[checked i])
                assert(s[checked i] == t[checked i])
                assert(u[checked i] == v[checked i])
            }
        }
    }
    BlockingIo.new().println("same")
}
"#;
    assert_eq!(run_ks("par_vs_serial", src).trim(), "same");
}

/// `i * stride` must not wrap: with a stride of 2^63, iterations 0 and 2 would write one element.
#[test]
fn par_for_checks_that_the_stride_cannot_wrap() {
    let program = |stride: &str, end: &str| {
        format!(
            r#"
fn main() {{
    var xs = List[i64].filled(4usize, 0)
    let k: usize = "{stride}".try_parse_usize().unwrap_or(0usize)
    let n: usize = "{end}".try_parse_usize().unwrap_or(0usize)
    par for i in 0usize..n {{
        if i % 2usize == 0usize {{
            for j in 0usize..k {{
                if j > 0usize {{ break }}
                if i == 0usize {{ xs[checked i * k + j] = 1 }}
            }}
        }}
    }}
    BlockingIo.new().println("done")
}}
"#
        )
    };
    assert_eq!(run_ks("stride_fits", &program("2", "2")).trim(), "done");
    // No iterations, so nothing can wrap.
    assert_eq!(run_ks("stride_unused", &program("9223372036854775807", "0")).trim(), "done");

    let dir = std::env::temp_dir().join(format!("ks_s2_par_wrap_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("main.ks");
    std::fs::write(&path, program("9223372036854775807", "3")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["run", path.to_str().unwrap()]).output();
    let _ = std::fs::remove_dir_all(&dir);
    let out = out.unwrap();
    assert!(!out.status.success(), "a stride that wraps must stop the program");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("done"));
}

#[test]
fn par_for_over_ranges_of_large_numbers() {
    let src = "\
fn main() {
    let few = BlockingIo.new().args().len() + 2usize
    let large = 18446744073709551615usize - few
    let half = 9223372036854775808usize + few
    var sum = 0
    let starts = [large, half, few + 1usize, few]
    for k in 0..4 {
        let low = starts[k]
        let s = par for i in low..few reduce(+: 0) { 1 }
        sum = sum + s
    }
    assert(sum == 0)
    let s = par for i in 0usize..few reduce(+: 0) { 1 }
    assert(s > 2)
    // Across the largest `i64`, in one part and in many.
    let from = 9223372036854775808usize - few
    let s = par for i in from..half reduce(+: 0) { if i >= from && i < half { 1 } else { 1000 } }
    let all = par for i in 0usize..few * 2usize reduce(+: 0) { 1 }
    assert(s == all)
    let s = par for i in from - 5000usize..half + 5000usize reduce(+: 0) { 1 }
    assert(s > 10004 && s < 10100)
    // Signed ranges still start below zero.
    let s = par for i in -3..4 reduce(+: 0) { i * i }
    assert(s == 28)
    let below = -3
    let s = par for i in 4..below reduce(+: 0) { 1 }
    assert(s == 0)
}
";
    run_ks("large_start", src);
}
