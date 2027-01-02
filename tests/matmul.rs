use std::process::Command;

/// `matmul_add` against the plain loop: sizes around the block sizes, rows further apart than
/// they are long, nothing written beside C, and no allocation for a `work` that has the room.
#[test]
fn matmul_add_matches_the_plain_loop() {
    let src = r#"
use std.matmul.matmul_add
fn filled(rows: usize, stride: usize, seed: usize) -> List[f64] {
    var xs = List[f64].with_capacity(rows * stride)
    for i in 0usize..rows * stride {
        xs.push(((i * 7919 + seed) % 1009).to_f64() * 0.01 - 5.0)
    }
    xs
}

fn check(m: usize, k: usize, n: usize, gap: usize, inout work: List[f64]) {
    let a_stride = k + gap
    let b_stride = n + gap * 2
    let c_stride = n + gap
    let a = filled(m, a_stride, 1)
    let b = filled(k, b_stride, 2)
    var c = filled(m, c_stride, 3)
    var plain = c.clone()
    for i in 0usize..m {
        for p in 0usize..k {
            let x = a[checked i * a_stride + p]
            for j in 0usize..n {
                plain[checked i * c_stride + j] += x * b[checked p * b_stride + j]
            }
        }
    }
    matmul_add(m, k, n, a.as_slice(), a_stride, b.as_slice(), b_stride, c.as_slice_mut(), c_stride, &work)
    for i in 0usize..c.len() {
        let d = c[i] - plain[checked i]
        assert(d < 1.0e-9 && d > -1.0e-9)
        if c_stride > 0usize && i % c_stride >= n {
            assert(d == 0.0)
        }
    }
}

@test
fn test_sizes() {
    var work = List[f64].new()
    let inner: Array[usize, 4] = [0, 1, 2, 17]
    let sizes: Array[usize, 12] = [0, 1, 3, 4, 5, 6, 7, 8, 9, 13, 24, 31]
    for m in sizes[..] {
        for k in inner[..] {
            for n in sizes[..] {
                check(m, k, n, 0, &work)
                check(m, k, n, 3, &work)
            }
        }
    }
    check(75, 260, 130, 0, &work)
    check(144, 256, 128, 5, &work)
    check(80, 515, 67, 1, &work)
    check(7, 3, 4090, 0, &work)
    check(1, 300, 300, 0, &work)
    check(150, 1, 150, 2, &work)
}

@test
fn test_work_is_used_again() {
    let a = filled(200, 200, 1)
    var c = filled(200, 200, 2)
    var work = List[f64].new()
    matmul_add(200, 200, 200, a.as_slice(), 200, a.as_slice(), 200, c.as_slice_mut(), 200, &work)
    let before = alloc_count()
    matmul_add(200, 200, 200, a.as_slice(), 200, a.as_slice(), 200, c.as_slice_mut(), 200, &work)
    assert(alloc_count() == before)
}
"#;
    let dir = std::env::temp_dir().join(format!("pado_matmul_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let run = |name: &str, src: &str, args: &[&str]| {
        let path = dir.join(name);
        std::fs::write(&path, src).unwrap();
        Command::new(env!("CARGO_BIN_EXE_pado")).args(args).arg(&path).output().expect("run pado")
    };
    for target in ["--target-cpu=native", "--target-cpu=x86-64"] {
        let out = run("sizes.pa", src, &["test", target]);
        assert!(out.status.success(), "{target}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    }
    // A slice that is too short stops the program.
    let short = "use std.matmul.matmul_add\nfn main() {\n    let a = [1.0, 2.0, 3.0]\n    var c = List[f64].filled(4, 0.0)\n    var w = List[f64].new()\n    matmul_add(2, 2, 2, a[..], 2, a[..], 2, c.as_slice_mut(), 2, &w)\n}\n";
    let out = run("short.pa", short, &["run"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && !stderr.contains("[E"), "too short, but it ran, or it did not compile: {stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}
