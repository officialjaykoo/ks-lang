use std::path::PathBuf;
use std::process::Command;

fn ksc_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ksc")
}

fn imgproc_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join("imgproc")
}

#[test]
fn stage4_imgproc_filters_match_scalar_emit_simd_ir_and_cli_roundtrips_ppm() {
    let tmp = std::env::temp_dir().join("ks_test_stage4_imgproc");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let lib_src =
        std::fs::read_to_string(imgproc_dir().join("imgproc.ks")).expect("read imgproc.ks");

    let test_ks = r#"
fn abs_f64(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

fn blur_h_scalar(src: List[f64], inout dst: List[f64], w: usize, h: usize) {
    for y in 0usize..h {
        let row = y * w
        dst[checked row] = src[checked row]
        dst[checked row + 1usize] = src[checked row + 1usize]
        dst[checked row + w - 2usize] = src[checked row + w - 2usize]
        dst[checked row + w - 1usize] = src[checked row + w - 1usize]
        for x in 2usize..(w - 2usize) {
            dst[checked row + x] = (src[checked row + x - 2usize] + src[checked row + x - 1usize] * 4.0 + src[checked row + x] * 6.0 + src[checked row + x + 1usize] * 4.0 + src[checked row + x + 2usize]) * 0.0625
        }
    }
}

fn sobel_scalar(luma: List[f64], inout out: List[f64], w: usize, h: usize) {
    for y in 1usize..(h - 1usize) {
        let t = (y - 1usize) * w
        let m = y * w
        let b = (y + 1usize) * w
        for x in 1usize..(w - 1usize) {
            let gx = (luma[checked t + x + 1usize] - luma[checked t + x - 1usize]) + (luma[checked m + x + 1usize] - luma[checked m + x - 1usize]) * 2.0 + (luma[checked b + x + 1usize] - luma[checked b + x - 1usize])
            let gy = (luma[checked b + x - 1usize] - luma[checked t + x - 1usize]) + (luma[checked b + x] - luma[checked t + x]) * 2.0 + (luma[checked b + x + 1usize] - luma[checked t + x + 1usize])
            out[checked m + x] = sqrt(gx * gx + gy * gy)
        }
    }
}

@test
fn ppm_encode_decode_roundtrip_and_color_filters() {
    let img = make_gradient(19usize, 13usize)
    let encoded = encode_ppm(img)
    let decoded = match decode_ppm(encoded.as_slice()) {
        Ok(d) => d,
        Err(_) => {
            assert(false)
            return
        }
    }
    assert(decoded.width == 19usize)
    assert(decoded.height == 13usize)
    assert(decoded.pixels.len() == 247usize)
    // Top-left (0,0): r=0, g=0, b=1
    assert(abs_f64(decoded.pixels[0usize].r.to_f64()) < 0.01)
    assert(abs_f64(decoded.pixels[0usize].b.to_f64() - 1.0) < 0.01)

    // Grayscale keeps r == g == b
    var gs = make_gradient(19usize, 13usize)
    filter_grayscale(&gs)
    for i in 0usize..gs.pixels.len() {
        assert(abs_f64(gs.pixels[i].r.to_f64() - gs.pixels[i].g.to_f64()) < 0.0001)
        assert(abs_f64(gs.pixels[i].r.to_f64() - gs.pixels[i].b.to_f64()) < 0.0001)
    }

    // Contrast & Sepia stay clamped in [0, 1] (also exercises f32/f64 float literal suffixes)
    var ct = make_gradient(19usize, 13usize)
    let c_gain = 1.5f32
    let c_bias = 0.1_f32
    let tol_check = 1.0e-4f64
    assert(tol_check > 0.0f64)
    filter_contrast(&ct, c_gain, c_bias)
    for i in 0usize..ct.pixels.len() {
        assert(ct.pixels[i].r >= 0.0f32 && ct.pixels[i].r <= 1.0f32)
        assert(ct.pixels[i].g >= 0.0f32 && ct.pixels[i].g <= 1.0f32)
        assert(ct.pixels[i].b >= 0.0f32 && ct.pixels[i].b <= 1.0f32)
    }

    var sp = make_gradient(19usize, 13usize)
    filter_sepia(&sp)
    assert(sp.pixels.len() > 0usize)
    assert(sp.pixels[0usize].r >= 0.0f32 && sp.pixels[0usize].r <= 1.0f32)
}

@test
fn vector_for_blur_and_sobel_match_scalar_reference() {
    // Non-multiple-of-4 width (27) exercises both SIMD body and scalar tail
    let w = 27usize
    let h = 15usize
    let n = w * h
    var src = List[f64].with_capacity(n)
    var dst_v = List[f64].with_capacity(n)
    var dst_s = List[f64].with_capacity(n)
    for i in 0usize..n {
        let v = ((i * 37usize + 13usize) % 100usize).to_f64() * 0.01
        src.push(v)
        dst_v.push(0.0)
        dst_s.push(0.0)
    }

    blur_channel_h(src, &dst_v, w, h)
    blur_h_scalar(src, &dst_s, w, h)
    for i in 0usize..n {
        assert(abs_f64(dst_v[i] - dst_s[i]) < 0.0001)
    }

    var edge_v = List[f64].with_capacity(n)
    var edge_s = List[f64].with_capacity(n)
    for i in 0usize..n {
        edge_v.push(0.0)
        edge_s.push(0.0)
    }
    sobel_luma(src, &edge_v, w, h)
    sobel_scalar(src, &edge_s, w, h)
    for i in 0usize..n {
        assert(abs_f64(edge_v[i] - edge_s[i]) < 0.0001)
    }

    // Full end-to-end blur & sobel on Image
    var im_b = make_gradient(27usize, 15usize)
    filter_blur(&im_b)
    var im_s = make_gradient(27usize, 15usize)
    filter_sobel(&im_s)
    assert(im_s.pixels.len() == n)
}
"#;

    let combined = format!("{lib_src}\n{test_ks}");
    let ks_path = tmp.join("imgproc_test.ks");
    std::fs::write(&ks_path, combined).unwrap();

    // 1. Run @test equivalence suite
    let test_out = Command::new(ksc_bin())
        .args(["test", ks_path.to_str().unwrap()])
        .output()
        .expect("run ksc test imgproc_test.ks");
    assert!(
        test_out.status.success(),
        "stage4_imgproc tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&test_out.stdout),
        String::from_utf8_lossy(&test_out.stderr)
    );

    // 2. Build examples/imgproc/main.ks with --emit-llvm and verify SIMD IR (<4 x double>)
    let main_ks = imgproc_dir().join("main.ks");
    let cli_exe = tmp.join("ks_imgproc.exe");
    let cli_build = Command::new(ksc_bin())
        .args([
            "build",
            main_ks.to_str().unwrap(),
            "-o",
            cli_exe.to_str().unwrap(),
            "--emit-llvm",
        ])
        .output()
        .expect("build examples/imgproc/main.ks");
    assert!(
        cli_build.status.success(),
        "building examples/imgproc/main.ks failed:\n{}",
        String::from_utf8_lossy(&cli_build.stderr)
    );
    let ll_path = cli_exe.with_extension("ll");
    let ir = std::fs::read_to_string(&ll_path).expect("read ks_imgproc.ll");
    assert!(
        ir.contains("<4 x double>") || ir.contains("<8 x double>"),
        "expected SIMD vector IR (<4 x double> or <8 x double>) in ks_imgproc.ll"
    );

    // 3. Run the real CLI binary on a generated binary PPM (P6) file for all 5 filters
    let in_ppm = tmp.join("in.ppm");
    let mut ppm_bytes = Vec::from(&b"P6\n16 12\n255\n"[..]);
    for y in 0u8..12 {
        for x in 0u8..16 {
            ppm_bytes.push(x * 16);
            ppm_bytes.push(y * 20);
            ppm_bytes.push(255 - x * 10);
        }
    }
    std::fs::write(&in_ppm, &ppm_bytes).unwrap();

    for filter in ["grayscale", "contrast", "sepia", "blur", "sobel"] {
        let out_ppm = tmp.join(format!("out_{filter}.ppm"));
        let run = Command::new(&cli_exe)
            .args([filter, in_ppm.to_str().unwrap(), out_ppm.to_str().unwrap()])
            .output()
            .expect("run ks_imgproc.exe");
        assert!(
            run.status.success(),
            "ks_imgproc {filter} failed:\n{}",
            String::from_utf8_lossy(&run.stderr)
        );
        let stdout = String::from_utf8_lossy(&run.stdout);
        assert!(
            stdout.contains(&format!("ok: {filter} 16x12")),
            "unexpected ks_imgproc stdout for {filter}: {stdout}"
        );
        let out_bytes = std::fs::read(&out_ppm).expect("read output PPM");
        assert_eq!(
            out_bytes.len(),
            ppm_bytes.len(),
            "output PPM size mismatch for {filter}"
        );
        assert!(out_bytes.starts_with(b"P6\n16 12\n255\n"));
    }

    let _ = std::fs::remove_dir_all(&tmp);
}
