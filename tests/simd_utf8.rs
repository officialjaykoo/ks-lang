use std::process::Command;

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

#[test]
fn simd_utf8_validates_ascii_multibyte_boundaries_and_rejects_all_invalid_classes() {
    let tmp = std::env::temp_dir().join("pado_test_simd_utf8");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let src = r#"
fn check_valid(b: Bytes) -> bool {
    match Str.try_from_utf8(b.as_slice()) {
        Ok(_) => true,
        Err(_) => false,
    }
}

fn push_ascii(inout b: Bytes, n: usize) {
    var i: usize = 0usize
    while i < n {
        b.push(97u8)
        i += 1usize
    }
}

fn push2(inout b: Bytes, a: u8, c: u8) {
    b.push(a)
    b.push(c)
}

fn push3(inout b: Bytes, a: u8, c: u8, d: u8) {
    b.push(a)
    b.push(c)
    b.push(d)
}

fn push4(inout b: Bytes, a: u8, c: u8, d: u8, e: u8) {
    b.push(a)
    b.push(c)
    b.push(d)
    b.push(e)
}

@test
fn ascii_all_lengths() {
    var n: usize = 0usize
    while n <= 96usize {
        var b = Bytes.with_capacity(n)
        push_ascii(&b, n)
        assert(check_valid(b))
        n += 1usize
    }
}

@test
fn valid_multibyte_across_every_chunk_alignment() {
    var pad: usize = 0usize
    while pad <= 36usize {
        var b = Bytes.with_capacity(pad + 64usize)
        push_ascii(&b, pad)
        push2(&b, 0xC2u8, 0x80u8)
        push2(&b, 0xDFu8, 0xBFu8)
        push3(&b, 0xE0u8, 0xA0u8, 0x80u8)
        push3(&b, 0xEDu8, 0x9Fu8, 0xBFu8)
        push3(&b, 0xEEu8, 0x80u8, 0x80u8)
        push4(&b, 0xF0u8, 0x90u8, 0x80u8, 0x80u8)
        push4(&b, 0xF4u8, 0x8Fu8, 0xBFu8, 0xBFu8)
        push_ascii(&b, 33usize)
        assert(check_valid(b))
        pad += 1usize
    }
}

@test
fn invalid_utf8_rejected_at_every_offset() {
    var pad: usize = 0usize
    while pad <= 36usize {
        // 1. Lone continuation byte
        var b1 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b1, pad)
        b1.push(0x80u8)
        push_ascii(&b1, 18usize)
        assert(!check_valid(b1))

        // 2. Overlong 2-byte (C0 80, C1 BF)
        var b2 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b2, pad)
        push2(&b2, 0xC0u8, 0x80u8)
        push_ascii(&b2, 18usize)
        assert(!check_valid(b2))

        var b2b = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b2b, pad)
        push2(&b2b, 0xC1u8, 0xBFu8)
        push_ascii(&b2b, 18usize)
        assert(!check_valid(b2b))

        // 3. Overlong 3-byte (E0 9F 80)
        var b3 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b3, pad)
        push3(&b3, 0xE0u8, 0x9Fu8, 0x80u8)
        push_ascii(&b3, 18usize)
        assert(!check_valid(b3))

        // 4. UTF-16 Surrogates (ED A0 80, ED BF BF)
        var b4 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b4, pad)
        push3(&b4, 0xEDu8, 0xA0u8, 0x80u8)
        push_ascii(&b4, 18usize)
        assert(!check_valid(b4))

        var b4b = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b4b, pad)
        push3(&b4b, 0xEDu8, 0xBFu8, 0xBFu8)
        push_ascii(&b4b, 18usize)
        assert(!check_valid(b4b))

        // 5. Overlong 4-byte (F0 8F 80 80)
        var b5 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b5, pad)
        push4(&b5, 0xF0u8, 0x8Fu8, 0x80u8, 0x80u8)
        push_ascii(&b5, 18usize)
        assert(!check_valid(b5))

        // 6. > U+10FFFF (F4 90 80 80, F5 80 80 80)
        var b6 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b6, pad)
        push4(&b6, 0xF4u8, 0x90u8, 0x80u8, 0x80u8)
        push_ascii(&b6, 18usize)
        assert(!check_valid(b6))

        var b6b = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b6b, pad)
        push4(&b6b, 0xF5u8, 0x80u8, 0x80u8, 0x80u8)
        push_ascii(&b6b, 18usize)
        assert(!check_valid(b6b))

        // 7. Truncated 3-byte mid-stream (E2 82 'a')
        var b7 = Bytes.with_capacity(pad + 20usize)
        push_ascii(&b7, pad)
        push2(&b7, 0xE2u8, 0x82u8)
        push_ascii(&b7, 18usize)
        assert(!check_valid(b7))

        // 8. Truncated 2/3/4-byte at EOF
        var b8a = Bytes.with_capacity(pad + 2usize)
        push_ascii(&b8a, pad)
        b8a.push(0xC2u8)
        assert(!check_valid(b8a))

        var b8b = Bytes.with_capacity(pad + 3usize)
        push_ascii(&b8b, pad)
        push2(&b8b, 0xE2u8, 0x82u8)
        assert(!check_valid(b8b))

        var b8c = Bytes.with_capacity(pad + 4usize)
        push_ascii(&b8c, pad)
        push3(&b8c, 0xF0u8, 0x90u8, 0x80u8)
        assert(!check_valid(b8c))

        // 9. Extra 5th continuation byte after valid 4-byte sequence
        var b9 = Bytes.with_capacity(pad + 24usize)
        push_ascii(&b9, pad)
        push4(&b9, 0xF0u8, 0x9Fu8, 0x98u8, 0x80u8)
        b9.push(0x80u8)
        push_ascii(&b9, 18usize)
        assert(!check_valid(b9))

        pad += 1usize
    }
}
"#;

    let pado_path = tmp.join("simd_utf8.pa");
    std::fs::write(&pado_path, src).unwrap();

    let out = Command::new(pado_bin())
        .args(["test", pado_path.to_str().unwrap()])
        .output()
        .expect("run pado test simd_utf8.pa");
    assert!(
        out.status.success(),
        "simd_utf8 tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = std::fs::remove_dir_all(&tmp);
}
