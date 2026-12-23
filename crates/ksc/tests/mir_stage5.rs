use std::process::Command;

#[test]
fn ksc_test_with_mir_executes_simd_soa_vector_for_par_for_multiversion_and_bounds_elim() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_mir_s5_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(
        &src_path,
        r#"
@soa
type Point2 {
    x: f64,
    y: f64,
}

@multiversion(avx2)
fn mv_lookup(tbl_in: Array[u8, 16], idx_in: Array[u8, 16]) -> u8 {
    let tbl = Simd[u8, 16].load(tbl_in, 0usize)
    let idx = Simd[u8, 16].load(idx_in, 0usize)
    let out = tbl.table_lookup_16(idx)
    out.get(0) + out.get(1) + out.get(2)
}

fn sum_unchecked_loop(xs: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for i in 0usize..xs.len() {
        acc += xs[i]
    }
    acc
}

fn saxpy_vec_for(a: Slice[f64], b: Slice[f64], inout out: List[f64]) {
    let n = a.len()
    vector for(width: 4) i in 0usize..n {
        out[i] = a[i] * 2.0 + b[i]
    }
}

@test
fn test_mir5_simd_ops_load_store_and_masks() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    if true {
        var buf = List[f64].filled(8usize, 0.0)
        let v1 = Simd[f64, 4].from(1.0, 2.0, 3.0, 4.0)
        let v2 = Simd[f64, 4].splat(10.0)
        let v3 = v1.mul_add(Simd[f64, 4].splat(2.0), v2)
        // [12.0, 14.0, 16.0, 18.0] -> sum = 60.0
        assert(v3.sum() == 60.0)
        v3.store(&buf, 2usize)

        let loaded = Simd[f64, 4].load(buf, 2usize)
        assert(loaded.get(0) == 12.0)
        assert(loaded.get(3) == 18.0)

        let mask = loaded > Simd[f64, 4].splat(15.0)
        assert(mask.any())
        assert(!mask.all())
        let chosen = mask.select(loaded, Simd[f64, 4].splat(0.0))
        assert(chosen.sum() == 34.0)
    }

    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir5_soa_layout_and_field_projection() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    if true {
        var ps = List[Point2].with_capacity(16usize)
        for i in 0..8 {
            let f = i.to_f64()
            ps.push(Point2(x: f, y: f * 10.0))
        }
        // Direct SoA field projection inside canonical 0..ps.len() loop.
        for i in 0usize..ps.len() {
            ps[i].x += 1.0
        }
        // Whole-element gather & scatter.
        let p0 = ps[0usize]
        assert(p0.x == 1.0)
        assert(p0.y == 0.0)
        ps[1usize] = Point2(x: 99.0, y: 88.0)
        assert(ps[1usize].x == 99.0)
        assert(ps[1usize].y == 88.0)
        assert(ps[7usize].x == 8.0)
        assert(ps[7usize].y == 70.0)
    }

    assert(alloc_count() - a0 > 0usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}

@test
fn test_mir5_vector_for() {
    let n: usize = 19usize
    var a = List[f64].with_capacity(n)
    var b = List[f64].with_capacity(n)
    var out = List[f64].filled(n, 0.0)
    for i in 0..19 {
        let f = i.to_f64()
        a.push(f)
        b.push(1.0)
    }
    saxpy_vec_for(a.as_slice(), b.as_slice(), &out)
    assert(out[0usize] == 1.0)
    assert(out[4usize] == 9.0)
    assert(out[18usize] == 37.0)
}

@test
fn test_mir5_par_for_and_reduce() {
    par_set_threads(4usize)
    var arr: Array[i64, 256] = Array.filled(0)
    par for(grain: 32) i in 0..256 {
        arr[i] = i.wrapping_to_i64() * 3
    }
    assert(arr[0usize] == 0)
    assert(arr[100usize] == 300)
    assert(arr[255usize] == 765)

    let s = par for i in 1..1001 reduce(+: 0) {
        i
    }
    assert(s == 500500)
}

@test
fn test_mir5_multiversion_and_bounds_elim() {
    var tbl: Array[u8, 16] = Array.filled(0u8)
    for i in 0usize..16usize {
        tbl[i] = (i * 2usize).wrapping_to_u8()
    }
    var idx: Array[u8, 16] = Array.filled(0u8)
    idx[0usize] = 3u8
    idx[1usize] = 5u8
    idx[2usize] = 20u8
    assert(mv_lookup(tbl, idx) == 16u8)

    var xs = List[i64].new()
    for i in 1..11 {
        xs.push(i)
    }
    assert(sum_unchecked_loop(xs.as_slice()) == 55)
}
"#,
    )
    .unwrap();

    // Verify all user functions lower to MIR and bounds-check elimination triggers.
    let chk = Command::new(ksc)
        .args(["check", src_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run ksc check --emit-mir");
    let chk_out = String::from_utf8_lossy(&chk.stdout);
    let chk_err = String::from_utf8_lossy(&chk.stderr);
    assert!(
        chk.status.success(),
        "ksc check --emit-mir failed\nstdout:\n{chk_out}\nstderr:\n{chk_err}"
    );
    for fname in [
        "mv_lookup",
        "sum_unchecked_loop",
        "saxpy_vec_for",
        "test_mir5_simd_ops_load_store_and_masks",
        "test_mir5_soa_layout_and_field_projection",
        "test_mir5_vector_for",
        "test_mir5_par_for_and_reduce",
        "test_mir5_multiversion_and_bounds_elim",
    ] {
        assert!(
            chk_out.contains(&format!("fn {fname}(")),
            "expected `{fname}` to lower to MIR:\n{chk_out}"
        );
    }
    assert!(
        chk_out.contains("[unchecked _"),
        "expected MIR bounds-check elimination `[unchecked _...]` in --emit-mir output:\n{chk_out}"
    );
    assert!(
        !chk_out.contains("[unlowered:"),
        "expected 0 unlowered functions in --emit-mir output:\n{chk_out}"
    );

    // Compile and run via `--mir`.
    let out = Command::new(ksc)
        .args(["test", "--mir", src_path.to_str().unwrap()])
        .output()
        .expect("run ksc test --mir");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        out.status.success(),
        "ksc test --mir failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
