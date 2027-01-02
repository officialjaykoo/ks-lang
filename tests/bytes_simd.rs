//! `reverse`, `map_bytes`, `reverse_map_bytes` and `find_byte` against a loop: each length up to 100 and some
//! longer ones, starts that are not aligned, and tables that change from 0 to 16 rows of 16 bytes.

use std::process::Command;

const SRC: &str = r#"
fn fill(n: usize, seed: usize) -> List[u8] {
    var out = List[u8].with_capacity(n)
    var x = seed.to_u64() + 1u64
    for _ in 0usize..n {
        x = x.wrapping_mul(6364136223846793005u64).wrapping_add(1442695040888963407u64)
        out.push(x.shr(56u64).wrapping_to_u8())
    }
    out
}

// Changes the first `rows` blocks of 16.
fn table(rows: usize) -> Array[u8, 256] {
    var t: Array[u8, 256] = Array.filled(0u8)
    for i in 0usize..256usize {
        t[i] = if i < rows * 16usize { (i * 7usize + 3usize).wrapping_to_u8() } else { i.wrapping_to_u8() }
    }
    t
}

fn check(n: usize, from: usize, rows: usize) {
    let xs = fill(n + from + 40usize, n * 64usize + from)
    let t = table(rows)
    var a = xs.clone()
    var b = xs.clone()
    var c = xs.clone()
    a.as_slice_mut()[checked from..from + n].reverse()
    b.as_slice_mut()[checked from..from + n].map_bytes(t)
    c.as_slice_mut()[checked from..from + n].reverse_map_bytes(t)
    for i in 0usize..xs.len() {
        let x = xs[i]
        if i < from || i >= from + n {
            assert(a[checked i] == x && b[checked i] == x && c[checked i] == x)
        } else {
            let y = xs[checked from + n - 1usize - (i - from)]
            assert(a[checked i] == y && b[checked i] == t[x.to_usize()] && c[checked i] == t[y.to_usize()])
        }
    }
}

fn check_find(n: usize, from: usize) {
    var xs = List[u8].filled(n + from + 40usize, 1u8)
    for i in 0usize..n {
        // Hits outside of the view and behind the first one do not count.
        for k in 0usize..xs.len() {
            xs[k] = if k < from || k >= from + n || k == from + i || k > from + i + 5usize { 200u8 } else { 1u8 }
        }
        assert(xs.as_slice()[checked from..from + n].find_byte(200u8).unwrap_or(n) == i)
    }
    for k in 0usize..xs.len() {
        xs[k] = if k < from || k >= from + n { 200u8 } else { 1u8 }
    }
    assert(xs.as_slice()[checked from..from + n].find_byte(200u8).is_none())
}

fn main() {
    for n in 0usize..101usize {
        for from in 0usize..34usize {
            check(n, from, 16usize)
        }
        for from in 0usize..4usize {
            check_find(n, from)
        }
    }
    for rows in 0usize..17usize {
        for n in 200usize..400usize {
            check(n, n % 32usize, rows)
        }
        for n in 1000usize..1100usize {
            check(n, 1usize, rows)
        }
    }
    var b = Bytes.from_slice("GATTACA".as_bytes())
    b.reverse()
    assert(b == Bytes.from_slice("ACATTAG".as_bytes()))
    var t = table(0usize)
    t[65usize] = 84u8
    b.map_bytes(t)
    b.reverse_map_bytes(t)
    assert(b == Bytes.from_slice("GTTTTCT".as_bytes()))
    var words = List[String].new()
    for i in 0usize..5usize { words.push(f"{i}".to_string()) }
    words.reverse()
    assert(words[checked 0usize].as_str() == "4" && words[checked 2usize].as_str() == "2" && words[checked 4usize].as_str() == "0")
    var ns = List[i64].new()
    for i in 0i64..4i64 { ns.push(i) }
    ns.as_slice_mut().reverse()
    assert(ns[checked 0usize] == 3 && ns[checked 1usize] == 2 && ns[checked 3usize] == 0)
}
"#;

#[test]
fn byte_functions_match_a_loop() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let src = dir.join("bytes_simd.pa");
    std::fs::write(&src, SRC).unwrap();
    let oldest = if cfg!(target_arch = "x86_64") { "x86-64" } else { "armv8-a" };
    for cpu in ["native", oldest] {
        let exe = dir.join(format!("bytes_simd_{cpu}{}", std::env::consts::EXE_SUFFIX));
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap(), &format!("--target-cpu={cpu}")])
            .output()
            .expect("run pado build");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&exe).output().expect("run binary");
        assert!(run.status.success(), "{cpu}: {}", String::from_utf8_lossy(&run.stderr));
    }
}
