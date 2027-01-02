use std::process::Command;

fn run_pado(name: &str, src: &str) -> String {
    let tmp = std::env::temp_dir().join("pado_slicing_and_extend_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join(format!("{name}.pa"));
    std::fs::write(&pado_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado");
    assert!(
        out.status.success(),
        "pado run {name} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n")
}

fn build_and_expect_trap(name: &str, src: &str) {
    let tmp = std::env::temp_dir().join("pado_slicing_and_extend_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join(format!("{name}.pa"));
    let exe_file = tmp.join(if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    });
    std::fs::write(&pado_file, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", pado_file.to_str().unwrap(), "-o", exe_file.to_str().unwrap()])
        .output()
        .expect("build pado");
    assert!(
        build.status.success(),
        "pado build {name} failed:\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&exe_file).output().expect("run exe");
    assert!(
        !run.status.success(),
        "expected {name} to trap/abort on out-of-range slice, but it succeeded with stdout:\n{}",
        String::from_utf8_lossy(&run.stdout)
    );
}

#[test]
fn subslicing_iteration_nested_empty_and_mut() {
    let out = run_pado(
        "subslicing_core",
        r#"
use std.sync.AtomicI64
use std.sync.Ordering
fn sum_slice(s: Slice[u32]) -> u64 {
    var total: u64 = 0u64
    for v in s {
        total += v.to_u64()
    }
    total
}

fn sum_slice_iter(s: Slice[u32]) -> u64 {
    var total: u64 = 0u64
    for v in s.iter() {
        total += v.to_u64()
    }
    total
}

fn add_one_mut(s: SliceMut[u32]) {
    for i in 0usize..s.len() {
        s[i] = s[i] + 1u32
    }
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[u32].new()
    for i in 0usize..6usize {
        xs.push((i * 10usize).wrapping_to_u32())
    }
    // xs = [0, 10, 20, 30, 40, 50]

    // Direct `for v in xs[a..b]` and `xs[..b]`, `xs[a..]`, `xs[..]`
    var mid_sum: u64 = 0u64
    assert(xs.len() >= 6)
    for v in xs[1usize..4usize] {
        mid_sum += v.to_u64()
    }
    let head_sum = sum_slice(xs[..3usize])
    let tail_sum = sum_slice_iter(xs[3usize..])
    let full_sum = sum_slice(xs[..])

    // Empty slices: a..a at start, middle, and end
    let empty_0 = sum_slice(xs[0usize..0usize])
    let empty_m = sum_slice(xs[3usize..3usize])
    let empty_e = sum_slice(xs[6usize..6usize])
    let empty_len = xs[2usize..2usize].len()

    // Nested slice of a slice: xs[1..5] = [10, 20, 30, 40], [1..3] = [20, 30]
    let outer = xs[1usize..5usize]
    let inner = outer[1usize..3usize]
    let nested_sum = sum_slice(inner)

    // Mutable sub-slice via SliceMut[T]
    let sm = xs.as_slice_mut()
    add_one_mut(sm[2usize..5usize])
    var after_mut: u64 = 0u64
    for v in xs[..] {
        after_mut += v.to_u64()
    }

    // Non-Copy slice iteration (borrowing String elements without copy)
    var words = List[String].new()
    words.push(String.from_str("aa"))
    words.push(String.from_str("bbb"))
    words.push(String.from_str("cccc"))
    var chars_mid: usize = 0usize
    for w in words[1usize..3usize] {
        chars_mid += w.byte_len()
    }

    // Interior-mutable non-Copy slice iteration (AtomicI64)
    var atoms = List[AtomicI64].with_capacity(4usize)
    for _ in 0usize..4usize {
        atoms.push(AtomicI64.new(0))
    }
    for a in atoms[checked 1usize..3usize] {
        a.store(7, Ordering.Relaxed)
    }
    var atom_sum: i64 = 0
    for a in atoms[..] {
        atom_sum += a.load(Ordering.Relaxed)
    }

    io.println(f"mid={mid_sum} head={head_sum} tail={tail_sum} full={full_sum}".to_string().as_str())
    io.println(f"empty={empty_0},{empty_m},{empty_e},{empty_len} nested={nested_sum}".to_string().as_str())
    io.println(f"after_mut={after_mut} words={chars_mid} atoms={atom_sum}".to_string().as_str())
}
"#,
    );
    assert_eq!(
        out,
        "mid=60 head=30 tail=120 full=150\nempty=0,0,0,0 nested=50\nafter_mut=153 words=7 atoms=14"
    );
}

#[test]
fn slice_out_of_range_panics() {
    // start > end
    build_and_expect_trap(
        "oob_start_gt_end",
        r#"
fn main() {
    let io = BlockingIo.new()
    var xs = List[u32].new()
    xs.push(1u32)
    xs.push(2u32)
    xs.push(3u32)
    let s = xs[checked 2usize..1usize]
    io.println(f"{s.len()}".to_string().as_str())
}
"#,
    );

    // end > len
    build_and_expect_trap(
        "oob_end_gt_len",
        r#"
fn main() {
    let io = BlockingIo.new()
    var xs = List[u32].new()
    xs.push(1u32)
    xs.push(2u32)
    let s = xs[checked 0usize..3usize]
    io.println(f"{s.len()}".to_string().as_str())
}
"#,
    );

    // nested slice end > outer slice len
    build_and_expect_trap(
        "oob_nested_slice",
        r#"
fn main() {
    let io = BlockingIo.new()
    var xs = List[u32].new()
    for i in 0usize..5usize {
        xs.push(i.wrapping_to_u32())
    }
    let outer = xs[checked 1usize..3usize]
    let bad = outer[checked 0usize..3usize]
    io.println(f"{bad.len()}".to_string().as_str())
}
"#,
    );
}

#[test]
fn list_extend_from_slice_copy_and_drop_types() {
    let out = run_pado(
        "extend_from_slice",
        r#"
fn main() {
    let io = BlockingIo.new()

    // Plain-data Copy type (u32): empty extend, multiple extends across growth
    var src = List[u32].new()
    for i in 0usize..10usize {
        src.push((i + 1usize).wrapping_to_u32())
    }
    var dst = List[u32].new()
    dst.extend_from_slice(src[0usize..0usize])
    assert(src.len() >= 8)
    dst.extend_from_slice(src[2usize..5usize])
    dst.extend_from_slice(src[..])
    dst.extend_from_slice(src[8usize..])

    var sum: u64 = 0u64
    for v in dst[..] {
        sum += v.to_u64()
    }

    // Non-trivial Clone type with Drop (String): deep copy, no double-free
    var s_src = List[String].new()
    s_src.push(String.from_str("alpha"))
    s_src.push(String.from_str("beta"))
    s_src.push(String.from_str("gamma"))

    var s_dst = List[String].new()
    s_dst.push(String.from_str("zero"))
    s_dst.extend_from_slice(s_src[1usize..3usize])
    s_dst.extend_from_slice(s_src[0usize..0usize])

    var total_bytes: usize = 0usize
    for s in s_dst[..] {
        total_bytes += s.byte_len()
    }

    io.println(f"u32_len={dst.len()} u32_sum={sum} str_len={s_dst.len()} str_bytes={total_bytes}".to_string().as_str())
}
"#,
    );
    // dst = [3,4,5, 1..10, 9,10] -> len = 3 + 10 + 2 = 15, sum = 12 + 55 + 19 = 86
    // s_dst = ["zero", "beta", "gamma"] -> len = 3, bytes = 4 + 4 + 5 = 13
    assert_eq!(out, "u32_len=15 u32_sum=86 str_len=3 str_bytes=13");
}

#[test]
fn subslice_loop_ir_has_single_range_check_and_extend_uses_memcpy() {
    let tmp = std::env::temp_dir().join("pado_slicing_and_extend_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("ir_check.pa");
    let exe_file = tmp.join(if cfg!(windows) { "ir_check.exe" } else { "ir_check" });
    std::fs::write(
        &pado_file,
        r#"
fn sum_edges(edges: List[u32], s: usize, e: usize, depth: i64) -> u64 {
    var acc: u64 = 0u64
    for v32 in edges[checked s..e] {
        acc += v32.to_u64()
    }
    if depth > 1 {
        return acc + sum_edges(edges, s, e, depth - 1) + sum_edges(edges, s, e, depth - 2)
    }
    acc
}

fn join_u32(inout dst: List[u32], src: Slice[u32]) {
    dst.extend_from_slice(src)
}

fn main() {
    let io = BlockingIo.new()
    let argc = io.args().len()
    let n = 32usize + argc
    var edges = List[u32].with_capacity(n)
    for i in 0usize..n {
        edges.push(i.wrapping_to_u32())
    }
    let s = argc
    let e = n - 1usize
    let total = sum_edges(edges, s, e, argc.wrapping_to_i64())
    var out = List[u32].new()
    join_u32(&out, edges[checked s..e])
    io.println(f"{total} {out.len()}".to_string().as_str())
}
"#,
    )
    .unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            "--emit-llvm",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("pado build --emit-llvm");
    assert!(
        build.status.success(),
        "pado build --emit-llvm failed:\nstderr:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    // Extract `@sum_edges(` body and verify it has exactly 1 `@llvm.trap()`
    // (the single `s <= e && e <= edges.len` range check before the loop,
    // with zero per-element bounds checks inside the loop).
    let mut in_fn = false;
    let mut sum_edges_body = String::new();
    for line in ir.lines() {
        if line.starts_with("define ") && line.contains("@sum_edges(") {
            in_fn = true;
        }
        if in_fn {
            sum_edges_body.push_str(line);
            sum_edges_body.push('\n');
            if line == "}" {
                break;
            }
        }
    }
    assert!(
        !sum_edges_body.is_empty(),
        "could not find @sum_edges in emitted IR"
    );
    let trap_count = sum_edges_body.matches("@llvm.trap()").count();
    assert_eq!(
        trap_count, 1,
        "expected exactly 1 @llvm.trap() (single pre-loop range check) in @sum_edges, got {trap_count}:\n{sum_edges_body}"
    );

    // Verify `List[u32].extend_from_slice` lowers to bulk `llvm.memcpy`.
    assert!(
        ir.contains("llvm.memcpy"),
        "expected llvm.memcpy in IR for List[u32].extend_from_slice"
    );
}

#[test]
fn returned_views_and_split_at_mut_run() {
    let out = run_pado(
        "returned_views",
        r#"
type Word { text: Str, n: usize }
fn front(xs: List[i64], n: usize) -> Slice[i64] { xs[checked 0usize..n] }
fn tail(a: Array[i64, 4]) -> Slice[i64] { a[2usize..4usize] }
fn halves(xs: Slice[i64], at: usize) -> (Slice[i64], Slice[i64]) { (xs[checked ..at], xs[at..]) }
fn word(line: String, a: usize, b: usize) -> Word { Word(text: line.as_str()[checked a..b], n: b - a) }

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for i in 0..8 { xs.push(i) }
    let f = front(xs, 3usize)
    let arr: Array[i64, 4] = [5, 6, 7, 8]
    let t = tail(arr)
    let (l, r) = halves(xs[..], 6usize)
    let line = "hello world".to_string()
    var words = List[Word].new()
    words.push(word(line, 0usize, 5usize))
    words.push(word(line, 6usize, 11usize))
    assert(t.len() >= 2)
    io.println(f"{f.len()} {f[checked 2usize]} {t[0usize]} {t[1usize]} {l.len()} {r[checked 1usize]} {words[1usize].text} {words[0usize].n}".to_string().as_str())

    assert(xs.len() >= 8)
    let (a, b) = xs.as_slice_mut().split_at_mut(4usize)
    par for i in 0usize..4usize { a[checked i] = b[checked i] * 10 }
    assert(b.len() >= 4)
    b[0usize] = a[checked 3usize]
    let (c, d) = b.split_at_mut(4usize)
    io.println(f"{xs[0usize]} {xs[3usize]} {xs[4usize]} {xs[7usize]}".to_string().as_str())
}
"#,
    );
    assert_eq!(out, "3 2 7 8 6 7 world 5\n40 70 70 7");
}

#[test]
fn split_at_mut_aborts_past_the_end() {
    build_and_expect_trap(
        "split_at_mut_abort",
        "fn main() {\n    var xs = List[i64].filled(2usize, 1)\n    let (a, b) = xs.as_slice_mut().split_at_mut(checked 3usize)\n    a[checked 0usize] = 1\n}\n",
    );
}

/// `prefetch` takes any index without a proof, also of an empty list, and changes nothing.
#[test]
fn prefetch_takes_any_index() {
    let src = r#"
fn main() {
    let xs = List[u32].filled(1000, 7u32)
    var a: Array[(u64, u64), 8] = Array.filled((1u64, 2u64))
    var ys = List[u32].filled(3, 7u32)
    let none = List[String].new()
    for i in [0usize, 999, 1000, 1 << 40, 1 << 63, 18446744073709551615][..] {
        xs.prefetch(i)
        xs[10..20].prefetch(i)
        a[..].prefetch(i)
        ys.as_slice_mut().prefetch(i)
        none.prefetch(i)
    }
    a[0] = (3u64, 4u64)
    assert(xs[checked 999] == 7u32 && a[0].1 == 4u64 && a[7].1 == 2u64 && none.is_empty())
}
"#;
    run_pado("prefetch_any_index", src);
}
