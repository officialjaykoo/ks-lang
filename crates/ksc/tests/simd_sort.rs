use std::process::Command;

#[test]
fn simd_builtins_prelude_only_rejected_in_user_code() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s3_simd_priv_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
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
    let out = Command::new(ksc)
        .args(["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .expect("run ksc build");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!out.status.success(), "user code must not be allowed to call prelude SIMD intrinsics");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("internal to the standard library prelude"),
        "expected prelude-only error, got:\n{stderr}"
    );
}

#[test]
fn simd_avx2_builtins_runtime_results() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s3_simd_run_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(
        &src_path,
        r#"
fn main() {
    let ok = __simd_selftest_avx2()
    if ok {
        BlockingIo.new().println("avx2_ok")
    } else {
        BlockingIo.new().println("no_avx2")
    }
}
"#,
    )
    .unwrap();
    let out = Command::new(ksc)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "simd_avx2_builtins_runtime_results failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let trimmed = stdout.trim();
    assert!(
        trimmed == "avx2_ok" || trimmed == "no_avx2",
        "unexpected output: {trimmed}"
    );
}

#[test]
fn simd_avx2_compile_time_gate_ir() {
    let src = r#"
fn main() {
    let n = env.args().len()
    var a = List[u64].filled(4usize, n.to_u64())
    var b = List[u32].filled(8usize, n.wrapping_to_u32())
    a[1usize] = n.to_u64() + 7u64
    b[2usize] = n.wrapping_to_u32() + 13u32
    let c = __simd_gate_ir_probe(&a, &b, n.wrapping_to_u32())
    let out = c + a[0usize].to_usize() + b[0usize].to_usize()
    BlockingIo.new().println(f"{out}".to_string().as_str())
}
"#;
    let ast = ks_syntax::parse(src).expect("parse");
    let hir = ks_sema::check_module(&ast).expect("sema check_module");

    // Non-AVX2 target: must emit ZERO AVX2 intrinsics, ZERO compress tables, and ZERO 256-bit vector ops.
    let ir_no_avx2 =
        ks_codegen::emit_ir_with_avx2_override(&ks_mir::lower_and_verify(&hir).expect("MIR"), "simd_no_avx2", false).expect("ir no_avx2");
    assert!(
        !ir_no_avx2.contains("llvm.x86.avx2"),
        "non-AVX2 IR must not emit llvm.x86.avx2 intrinsics"
    );
    assert!(
        !ir_no_avx2.contains("__ks_avx2_compress_"),
        "non-AVX2 IR must not emit AVX2 compress tables"
    );
    assert!(
        !ir_no_avx2.contains("<4 x i64>") && !ir_no_avx2.contains("<8 x i32>"),
        "non-AVX2 IR must not emit 256-bit vector ops"
    );

    // AVX2 target: must emit 256-bit vector ops and both compress tables.
    let ir_avx2 =
        ks_codegen::emit_ir_with_avx2_override(&ks_mir::lower_and_verify(&hir).expect("MIR"), "simd_avx2", true).expect("ir avx2");
    assert!(
        ir_avx2.contains("<4 x i64>") || ir_avx2.contains("<8 x i32>"),
        "AVX2 IR should emit 256-bit vector ops"
    );
    assert!(
        ir_avx2.contains("__ks_avx2_compress_64") && ir_avx2.contains("__ks_avx2_compress_32"),
        "AVX2 IR should emit both 64-bit and 32-bit compress permute tables"
    );
}

#[test]
fn avx2_sort_unstable_matches_ipnsort_all_four_int_types() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s3_avx2_sort_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(
        &src_path,
        r#"
fn splitmix64(inout state: u64) -> u64 {
    state = state + 0x9E3779B97F4A7C15u64
    var z = state
    z = z.bit_xor(z.shr(30u64)) * 0xBF58476D1CE4E5B9u64
    z = z.bit_xor(z.shr(27u64)) * 0x94D049BB133111EBu64
    z.bit_xor(z.shr(31u64))
}

fn check_u64(inout a: List[u64], inout b: List[u64], use_slice: bool) -> u64 {
    if use_slice {
        var sm = a.as_slice_mut()
        __avx2_sort_slicemut_u64(&sm)
    } else {
        __avx2_sort_list_u64(&a)
    }
    b.sort_unstable()
    assert(a.len() == b.len())
    var acc = 0u64
    var i = 0usize
    while i < a.len() {
        let va = a[i]
        let vb = b[i]
        assert(va == vb)
        if i > 0usize {
            assert(a[i - 1usize] <= va)
        }
        acc = acc.bit_xor(va + i.to_u64())
        i += 1usize
    }
    acc
}

fn check_i64(inout a: List[i64], inout b: List[i64], use_slice: bool) -> u64 {
    if use_slice {
        var sm = a.as_slice_mut()
        __avx2_sort_slicemut_i64(&sm)
    } else {
        __avx2_sort_list_i64(&a)
    }
    b.sort_unstable()
    assert(a.len() == b.len())
    var acc = 0u64
    var i = 0usize
    while i < a.len() {
        let va = a[i]
        let vb = b[i]
        assert(va == vb)
        if i > 0usize {
            assert(a[i - 1usize] <= va)
        }
        acc = acc.bit_xor(va.wrapping_to_u64() + i.to_u64())
        i += 1usize
    }
    acc
}

fn check_u32(inout a: List[u32], inout b: List[u32], use_slice: bool) -> u64 {
    if use_slice {
        var sm = a.as_slice_mut()
        __avx2_sort_slicemut_u32(&sm)
    } else {
        __avx2_sort_list_u32(&a)
    }
    b.sort_unstable()
    assert(a.len() == b.len())
    var acc = 0u64
    var i = 0usize
    while i < a.len() {
        let va = a[i]
        let vb = b[i]
        assert(va == vb)
        if i > 0usize {
            assert(a[i - 1usize] <= va)
        }
        acc = acc.bit_xor(va.to_u64() + i.to_u64())
        i += 1usize
    }
    acc
}

fn check_i32(inout a: List[i32], inout b: List[i32], use_slice: bool) -> u64 {
    if use_slice {
        var sm = a.as_slice_mut()
        __avx2_sort_slicemut_i32(&sm)
    } else {
        __avx2_sort_list_i32(&a)
    }
    b.sort_unstable()
    assert(a.len() == b.len())
    var acc = 0u64
    var i = 0usize
    while i < a.len() {
        let va = a[i]
        let vb = b[i]
        assert(va == vb)
        if i > 0usize {
            assert(a[i - 1usize] <= va)
        }
        acc = acc.bit_xor(va.to_i64().wrapping_to_u64() + i.to_u64())
        i += 1usize
    }
    acc
}

fn main() {
    var rng = 0x9e3779b97f4a7c15u64
    var checksum = 0u64

    // 1. All sizes 0..=300 randomized for all four types (alternating List and SliceMut)
    var n = 0usize
    while n <= 300usize {
        let use_slice = (n % 2usize) == 1usize

        var au64 = List[u64].with_capacity(n)
        var bu64 = List[u64].with_capacity(n)
        var ai64 = List[i64].with_capacity(n)
        var bi64 = List[i64].with_capacity(n)
        var au32 = List[u32].with_capacity(n)
        var bu32 = List[u32].with_capacity(n)
        var ai32 = List[i32].with_capacity(n)
        var bi32 = List[i32].with_capacity(n)

        var i = 0usize
        while i < n {
            let vu64 = splitmix64(&rng)
            au64.push(vu64)
            bu64.push(vu64)

            let vi64 = vu64.wrapping_to_i64()
            ai64.push(vi64)
            bi64.push(vi64)

            let vu32 = vu64.shr(32u64).wrapping_to_u32()
            au32.push(vu32)
            bu32.push(vu32)

            let vi32 = vu32.wrapping_to_i32()
            ai32.push(vi32)
            bi32.push(vi32)
            i += 1usize
        }

        checksum = checksum.bit_xor(check_u64(&au64, &bu64, use_slice))
        checksum = checksum.bit_xor(check_i64(&ai64, &bi64, use_slice))
        checksum = checksum.bit_xor(check_u32(&au32, &bu32, use_slice))
        checksum = checksum.bit_xor(check_i32(&ai32, &bi32, use_slice))
        n += 1usize
    }

    // 2. Adversarial distributions (n = 513): many duplicates, all-equal, sorted, reversed, min/max
    let edge_n = 513usize
    var mode = 0
    while mode < 5 {
        var au64 = List[u64].with_capacity(edge_n)
        var bu64 = List[u64].with_capacity(edge_n)
        var ai64 = List[i64].with_capacity(edge_n)
        var bi64 = List[i64].with_capacity(edge_n)
        var au32 = List[u32].with_capacity(edge_n)
        var bu32 = List[u32].with_capacity(edge_n)
        var ai32 = List[i32].with_capacity(edge_n)
        var bi32 = List[i32].with_capacity(edge_n)

        let u64_max = 18446744073709551615u64
        let i64_max = 9223372036854775807i64
        let i64_min = (-9223372036854775807i64) - 1i64
        let u32_max = 4294967295u32
        let i32_max = 2147483647i32
        let i32_min = (-2147483647i32) - 1i32

        var i = 0usize
        while i < edge_n {
            var vu64 = 0u64
            var vi64 = 0i64
            var vu32 = 0u32
            var vi32 = 0i32
            if mode == 0 {
                // many duplicates
                let k = (splitmix64(&rng) % 5u64).wrapping_to_i64()
                vu64 = k.wrapping_to_u64()
                vi64 = k - 2i64
                vu32 = k.wrapping_to_u32()
                vi32 = (k - 2i64).wrapping_to_i32()
            } else if mode == 1 {
                // all equal
                vu64 = 42u64
                vi64 = -42i64
                vu32 = 42u32
                vi32 = -42i32
            } else if mode == 2 {
                // already sorted
                let ii = i.wrapping_to_i64()
                vu64 = i.to_u64()
                vi64 = ii - 256i64
                vu32 = i.wrapping_to_u32()
                vi32 = (ii - 256i64).wrapping_to_i32()
            } else if mode == 3 {
                // reversed
                let rev = (edge_n - 1usize - i).wrapping_to_i64()
                vu64 = rev.wrapping_to_u64()
                vi64 = rev - 256i64
                vu32 = rev.wrapping_to_u32()
                vi32 = (rev - 256i64).wrapping_to_i32()
            } else {
                // min / max / boundary values
                let r = i % 6usize
                if r == 0usize {
                    vu64 = 0u64
                    vi64 = i64_min
                    vu32 = 0u32
                    vi32 = i32_min
                } else if r == 1usize {
                    vu64 = u64_max
                    vi64 = i64_max
                    vu32 = u32_max
                    vi32 = i32_max
                } else if r == 2usize {
                    vu64 = 1u64
                    vi64 = -1i64
                    vu32 = 1u32
                    vi32 = -1i32
                } else if r == 3usize {
                    vu64 = u64_max - 1u64
                    vi64 = 0i64
                    vu32 = u32_max - 1u32
                    vi32 = 0i32
                } else if r == 4usize {
                    vu64 = 9223372036854775808u64
                    vi64 = 1i64
                    vu32 = 2147483648u32
                    vi32 = 1i32
                } else {
                    vu64 = 9223372036854775807u64
                    vi64 = i64_min + 1i64
                    vu32 = 2147483647u32
                    vi32 = i32_min + 1i32
                }
            }
            au64.push(vu64)
            bu64.push(vu64)
            ai64.push(vi64)
            bi64.push(vi64)
            au32.push(vu32)
            bu32.push(vu32)
            ai32.push(vi32)
            bi32.push(vi32)
            i += 1usize
        }

        checksum = checksum.bit_xor(check_u64(&au64, &bu64, false))
        checksum = checksum.bit_xor(check_i64(&ai64, &bi64, true))
        checksum = checksum.bit_xor(check_u32(&au32, &bu32, false))
        checksum = checksum.bit_xor(check_i32(&ai32, &bi32, true))
        mode += 1
    }

    // 3. Large randomized inputs (20,000 elements) for all four types
    let big_n = 20000usize
    var lau64 = List[u64].with_capacity(big_n)
    var lbu64 = List[u64].with_capacity(big_n)
    var lai64 = List[i64].with_capacity(big_n)
    var lbi64 = List[i64].with_capacity(big_n)
    var lau32 = List[u32].with_capacity(big_n)
    var lbu32 = List[u32].with_capacity(big_n)
    var lai32 = List[i32].with_capacity(big_n)
    var lbi32 = List[i32].with_capacity(big_n)
    var j = 0usize
    while j < big_n {
        let vu64 = splitmix64(&rng)
        lau64.push(vu64)
        lbu64.push(vu64)
        let vi64 = vu64.wrapping_to_i64()
        lai64.push(vi64)
        lbi64.push(vi64)
        let vu32 = vu64.shr(32u64).wrapping_to_u32()
        lau32.push(vu32)
        lbu32.push(vu32)
        let vi32 = vu32.wrapping_to_i32()
        lai32.push(vi32)
        lbi32.push(vi32)
        j += 1usize
    }
    checksum = checksum.bit_xor(check_u64(&lau64, &lbu64, true))
    checksum = checksum.bit_xor(check_i64(&lai64, &lbi64, false))
    checksum = checksum.bit_xor(check_u32(&lau32, &lbu32, true))
    checksum = checksum.bit_xor(check_i32(&lai32, &lbi32, false))

    BlockingIo.new().println(f"all_ok:{checksum}".to_string().as_str())
}
"#,
    )
    .unwrap();
    let out = Command::new(ksc)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "avx2_sort_unstable test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.trim().starts_with("all_ok:"),
        "expected all_ok:<checksum>, got:\n{stdout}"
    );
}

// The sort of `std/sort_vq.ks` against ipnsort: every length from 0 to 1000 with every pattern, the
// keys next to the sorted part, the extreme keys, and the heapsort that takes over at the limit.
#[test]
fn vq_sort_matches_ipnsort() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_vq_sort_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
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
        _ => if i == n / 2u64 { r } else { i * 1000003u64 },
    }
}

fn check(pattern: usize, n: usize, limit: usize, inout rng: u64) {
    var a = List[u64].with_capacity(n + 2usize)
    a.push(77u64)
    for i in 0usize..n {
        let r = next(&rng)
        a.push(key(pattern, i.to_u64(), n.to_u64(), r))
    }
    a.push(78u64)
    var s = List[i64].with_capacity(n + 2usize)
    for i in 0usize..a.len() { s.push(a[i].wrapping_to_i64()) }
    var u_want = List[u64].with_capacity(n)
    var s_want = List[i64].with_capacity(n)
    for i in 0usize..a.len() {
        if i > 0usize && i <= n {
            u_want.push(a[i])
            s_want.push(s[i])
        }
    }
    var u_list = u_want.copy()
    var s_list = s_want.copy()
    u_want.sort_unstable_by(fn(x: u64, y: u64) => x < y)
    s_want.sort_unstable_by(fn(x: i64, y: i64) => x < y)

    var whole = s.as_slice_mut()
    __vq_sort_part_i64(&whole, 1usize, n, limit)
    assert(s.len() == n + 2usize && s_want.len() == n)
    assert(s[0usize] == 77i64 && s[n + 1usize] == 78i64)
    for i in 0usize..n { assert(s[i + 1usize] == s_want[i]) }

    __vq_sort_list_u64(&u_list)
    var view = s_list.as_slice_mut()
    __vq_sort_slicemut_i64(&view)
    assert(u_list.len() == n && s_list.len() == n && u_want.len() == n)
    for i in 0usize..n {
        assert(u_list[i] == u_want[i])
        assert(s_list[i] == s_want[i])
    }
}

fn main() {
    var rng = 1u64
    for pattern in 0usize..9usize {
        for n in 0usize..1001usize { check(pattern, n, 100usize, &rng) }
        for limit in 0usize..6usize { check(pattern, 3000usize, limit, &rng) }
        check(pattern, 50000usize, 100usize, &rng)
    }
    BlockingIo.new().println("ok")
}
"#,
    )
    .unwrap();
    let out = Command::new(ksc)
        .args(["run", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "ok",
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
