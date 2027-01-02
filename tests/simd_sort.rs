use std::process::Command;

#[test]
fn simd_builtins_prelude_only_rejected_in_user_code() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s3_simd_priv_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(
        &src_path,
        r#"
fn main() {
    let _ = __simd_has_avx2()
}
"#,
    )
    .unwrap();
    let out = Command::new(pado)
        .args(["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .expect("run pado build");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "user code must not be allowed to call prelude SIMD intrinsics");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("internal to the standard library prelude"),
        "expected prelude-only error, got:\n{stderr}"
    );
}

#[test]
fn sort_uses_avx2_only_where_the_target_has_it() {
    let src = r#"
fn main() {
    let n = BlockingIo.new().args().len()
    var a = List[u64].filled(300usize * n, n.to_u64())
    var b = List[f32].filled(300usize * n, n.to_f32())
    a.sort_unstable()
    b.sort()
    BlockingIo.new().println(f"{a.len() + b.len()}")
}
"#;
    let dir = std::env::temp_dir().join(format!("pado_sort_gate_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let ir = |cpu: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "--emit-llvm", &format!("--target-cpu={cpu}")]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        std::fs::read_to_string(dir.join("t.ll")).unwrap()
    };
    let (without, with) = (ir("x86-64"), ir("x86-64-v3"));
    let _ = std::fs::remove_dir_all(&dir);
    // Without AVX2 no such instruction may be left, or the program would stop on an old CPU.
    assert!(!without.contains("llvm.x86.avx2"));
    assert!(with.contains("llvm.x86.avx2.permd"));
}

// `sort` and `sort_unstable` of numbers with 32 and 64 bits against ipnsort: every length from 0 to 1000 with
// every pattern, among them the extreme keys and the special values of floats, bit for bit.
#[test]
fn sorts_of_numbers_match_ipnsort() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_vq_sort_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(
        &src_path,
        r#"
fn next(inout state: u64) -> u64 {
    state = state.wrapping_add(0x9E3779B97F4A7C15u64)
    var z = state
    z = z.bit_xor(z.shr(30u64)).wrapping_mul(0xBF58476D1CE4E5B9u64)
    z = z.bit_xor(z.shr(27u64)).wrapping_mul(0x94D049BB133111EBu64)
    z.bit_xor(z.shr(31u64))
}

fn key(pattern: usize, i: u64, n: u64, r: u64) -> u64 {
    match pattern {
        0usize => r,
        1usize => i * 3u64,
        2usize => (n - i) * 3u64,
        3usize => r % 5u64,
        4usize => i % 37u64,
        5usize => 42u64,
        6usize => if i < n / 2u64 { i } else { n - i },
        7usize => if r % 3u64 == 0u64 { 0u64 } else if r % 3u64 == 1u64 { 18446744073709551615u64 } else { 9223372036854775807u64 + r % 4u64 },
        // Sorted but for one key.
        8usize => if i == n / 2u64 { r } else { i * 1000003u64 },
        // Sorted, and then a few others: `sort` merges.
        9usize => if i < n / 100u64 * 95u64 { i * 1000003u64 } else { r },
        // Few bits: radix sort from 3 million keys on.
        10usize => r % 4194304u64,
        // As `f64`: both zeros, both infinities, NaNs of both signs with some payloads, and others.
        _ => match r % 16u64 {
            0u64 => 0u64,
            1u64 => 0x8000000000000000u64,
            2u64 => 0x7FF0000000000000u64,
            3u64 => 0xFFF0000000000000u64,
            4u64 => 0x7FF8000000000000u64 + r / 16u64 % 5u64,
            5u64 => 0xFFF8000000000000u64 + r / 16u64 % 5u64,
            6u64 => 0x7FF0000000000001u64 + r / 16u64 % 5u64,
            7u64 => 0xFFF0000000000001u64 + r / 16u64 % 5u64,
            8u64 => 1u64,
            9u64 => 0x8000000000000001u64,
            10u64 => 0x7FFFFFFFFFFFFFFFu64,
            11u64 => 0xFFFFFFFFFFFFFFFFu64,
            _ => f64_bits((r / 16u64 % 2000u64).to_f64() / 8.0 - 125.0),
        },
    }
}

fn f64_bits(x: f64) -> u64 {
    var v = x
    unsafe { ptr_of(&v).cast[u64]().read() }
}

fn f64_from_bits(b: u64) -> f64 {
    var v = b
    unsafe { ptr_of(&v).cast[f64]().read() }
}

// The place of the bits of an `f64` in the order of `total_cmp`.
fn place(bits: u64) -> u64 {
    if bits >= 0x8000000000000000u64 { 18446744073709551615u64 - bits } else { bits + 0x8000000000000000u64 }
}

fn check(pattern: usize, n: usize, inout rng: u64) {
    var u = List[u64].with_capacity(n)
    for i in 0usize..n {
        let r = next(&rng)
        u.push(key(pattern, i.to_u64(), n.to_u64(), r))
    }
    var s = List[i64].with_capacity(n)
    var us = List[usize].with_capacity(n)
    var is = List[isize].with_capacity(n)
    var f = List[f64].with_capacity(n)
    for i in 0usize..u.len() {
        s.push(u[i].wrapping_to_i64())
        us.push(u[i].to_usize())
        is.push(u[i].wrapping_to_isize())
        f.push(f64_from_bits(u[i]))
    }
    var u_want = u.clone()
    var s_want = s.clone()
    var f_want = u.clone()
    u_want.sort_unstable_by(fn(x: u64, y: u64) => x < y)
    s_want.sort_unstable_by(fn(x: i64, y: i64) => x < y)
    f_want.sort_unstable_by(fn(x: u64, y: u64) => place(x) < place(y))
    var u2 = u.clone()
    var s2 = s.clone()
    var f2 = f.clone()
    u.sort_unstable()
    s.sort_unstable()
    f.sort_unstable()
    us.as_slice_mut().sort_unstable()
    is.as_slice_mut().sort()
    u2.sort()
    s2.sort()
    f2.as_slice_mut().sort()
    assert(u.len() == n && s.len() == n && f.len() == n && us.len() == n && is.len() == n)
    assert(u2.len() == n && s2.len() == n && f2.len() == n)
    assert(u_want.len() == n && s_want.len() == n && f_want.len() == n)
    for i in 0usize..n {
        assert(u[i] == u_want[i] && u2[i] == u_want[i] && us[i].to_u64() == u_want[i])
        assert(s[i] == s_want[i] && s2[i] == s_want[i] && is[i].to_i64() == s_want[i])
        assert(f64_bits(f[i]) == f_want[i] && f64_bits(f2[i]) == f_want[i])
    }
}

fn f32_bits(x: f32) -> u32 {
    var v = x
    unsafe { ptr_of(&v).cast[u32]().read() }
}

fn f32_from_bits(b: u32) -> f32 {
    var v = b
    unsafe { ptr_of(&v).cast[f32]().read() }
}

// As `key`, but of 32 bits.
fn key32(pattern: usize, i: u64, n: u64, r: u64) -> u32 {
    let k = match pattern {
        7usize => if r % 3u64 == 0u64 { 0u64 } else if r % 3u64 == 1u64 { 4294967295u64 } else { 2147483647u64 + r % 4u64 },
        8usize => if i == n / 2u64 { r } else { i * 1003u64 },
        9usize => if i < n / 100u64 * 95u64 { i * 1003u64 } else { r },
        11usize => match r % 16u64 {
            0u64 => 0u64,
            1u64 => 0x80000000u64,
            2u64 => 0x7F800000u64,
            3u64 => 0xFF800000u64,
            4u64 => 0x7FC00000u64 + r / 16u64 % 5u64,
            5u64 => 0xFFC00000u64 + r / 16u64 % 5u64,
            6u64 => 0x7F800001u64 + r / 16u64 % 5u64,
            7u64 => 0xFF800001u64 + r / 16u64 % 5u64,
            8u64 => 1u64,
            9u64 => 0x80000001u64,
            10u64 => 0x7FFFFFFFu64,
            11u64 => 0xFFFFFFFFu64,
            _ => f32_bits((r / 16u64 % 2000u64).to_f32() / 8.0f32 - 125.0f32).to_u64(),
        },
        _ => key(pattern, i, n, r),
    }
    k.wrapping_to_u32()
}

fn place32(bits: u32) -> u32 {
    if bits >= 0x80000000u32 { 4294967295u32 - bits } else { bits + 0x80000000u32 }
}

fn check32(pattern: usize, n: usize, inout rng: u64) {
    var u = List[u32].with_capacity(n)
    for i in 0usize..n {
        let r = next(&rng)
        u.push(key32(pattern, i.to_u64(), n.to_u64(), r))
    }
    var s = List[i32].with_capacity(n)
    var f = List[f32].with_capacity(n)
    for i in 0usize..u.len() {
        s.push(u[i].wrapping_to_i32())
        f.push(f32_from_bits(u[i]))
    }
    var u_want = u.clone()
    var s_want = s.clone()
    var f_want = u.clone()
    u_want.sort_unstable_by(fn(x: u32, y: u32) => x < y)
    s_want.sort_unstable_by(fn(x: i32, y: i32) => x < y)
    f_want.sort_unstable_by(fn(x: u32, y: u32) => place32(x) < place32(y))
    var u2 = u.clone()
    var s2 = s.clone()
    var f2 = f.clone()
    u.sort_unstable()
    s.sort_unstable()
    f.sort_unstable()
    u2.sort()
    s2.as_slice_mut().sort()
    f2.sort()
    assert(u.len() == n && s.len() == n && f.len() == n && u2.len() == n && s2.len() == n && f2.len() == n)
    assert(u_want.len() == n && s_want.len() == n && f_want.len() == n)
    for i in 0usize..n {
        assert(u[i] == u_want[i] && u2[i] == u_want[i])
        assert(s[i] == s_want[i] && s2[i] == s_want[i])
        assert(f32_bits(f[i]) == f_want[i] && f32_bits(f2[i]) == f_want[i])
    }
}

fn check_part32(pattern: usize, n: usize, limit: usize, inout rng: u64) {
    var s = List[i32].with_capacity(n + 2usize)
    var want = List[i32].with_capacity(n)
    s.push(77i32)
    for i in 0usize..n {
        let r = next(&rng)
        let k = key32(pattern, i.to_u64(), n.to_u64(), r).wrapping_to_i32()
        s.push(k)
        want.push(k)
    }
    s.push(78i32)
    want.sort_unstable_by(fn(x: i32, y: i32) => x < y)
    var whole = s.as_slice_mut()
    __vq_sort_part_i32(&whole, 1usize, n, limit)
    assert(s.len() == n + 2usize && want.len() == n)
    assert(s[0usize] == 77i32 && s[n + 1usize] == 78i32)
    for i in 0usize..n { assert(s[i + 1usize] == want[i]) }
}

// The keys next to the sorted part stay, also when heapsort takes over at the limit.
fn check_part(pattern: usize, n: usize, limit: usize, inout rng: u64) {
    var s = List[i64].with_capacity(n + 2usize)
    var want = List[i64].with_capacity(n)
    s.push(77i64)
    for i in 0usize..n {
        let r = next(&rng)
        let k = key(pattern, i.to_u64(), n.to_u64(), r).wrapping_to_i64()
        s.push(k)
        want.push(k)
    }
    s.push(78i64)
    want.sort_unstable_by(fn(x: i64, y: i64) => x < y)
    var whole = s.as_slice_mut()
    __vq_sort_part_i64(&whole, 1usize, n, limit)
    assert(s.len() == n + 2usize && want.len() == n)
    assert(s[0usize] == 77i64 && s[n + 1usize] == 78i64)
    for i in 0usize..n { assert(s[i + 1usize] == want[i]) }
}

fn main() {
    var rng = 1u64
    for pattern in 0usize..12usize {
        for n in 0usize..1001usize {
            check(pattern, n, &rng)
            check_part(pattern, n, 100usize, &rng)
            check32(pattern, n, &rng)
            check_part32(pattern, n, 100usize, &rng)
        }
        for limit in 0usize..6usize {
            check_part(pattern, 3000usize, limit, &rng)
            check_part32(pattern, 3000usize, limit, &rng)
        }
        check(pattern, 50000usize, &rng)
        check32(pattern, 50000usize, &rng)
    }
    check(10usize, 3000001usize, &rng)
    check32(9usize, 1000001usize, &rng)
    BlockingIo.new().println("ok")
}
"#,
    )
    .unwrap();
    // Without AVX2 too, where other sorts run.
    for cpu in ["native", "x86-64-v2"] {
        let out = Command::new(pado)
            .args(["run", &format!("--target-cpu={cpu}"), src_path.to_str().unwrap()])
            .output()
            .expect("run pado run");
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "ok",
            "{cpu}: stdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
