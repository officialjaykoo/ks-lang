use std::process::Command;

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

#[test]
fn std_base64_full_suite() {
    let tmp = std::env::temp_dir().join("pado_test_std_base64");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let src = r#"
use std.base64.Alphabet
use std.base64.DecodeError
use std.base64.Encoding
use std.base64.Padding

fn is_std_char(b: u8) -> bool {
    (b >= 65u8 && b <= 90u8) || (b >= 97u8 && b <= 122u8) || (b >= 48u8 && b <= 57u8) || b == 43u8 || b == 47u8
}

fn is_url_char(b: u8) -> bool {
    (b >= 65u8 && b <= 90u8) || (b >= 97u8 && b <= 122u8) || (b >= 48u8 && b <= 57u8) || b == 45u8 || b == 95u8
}

fn expect_err[T](move res: Result[T, DecodeError], want: DecodeError) {
    match res {
        Ok(_) => assert(false),
        Err(got) => assert(got == want),
    }
}

@test
fn rfc4648_vectors() {
    let std = Encoding.standard()
    let std_np = Encoding.standard_no_padding()
    let url = Encoding.url_safe()
    let url_np = Encoding.url_safe_no_padding()

    assert(std.encode("".as_bytes()).as_str() == "")
    assert(std.encode("f".as_bytes()).as_str() == "Zg==")
    assert(std.encode("fo".as_bytes()).as_str() == "Zm8=")
    assert(std.encode("foo".as_bytes()).as_str() == "Zm9v")
    assert(std.encode("foob".as_bytes()).as_str() == "Zm9vYg==")
    assert(std.encode("fooba".as_bytes()).as_str() == "Zm9vYmE=")
    assert(std.encode("foobar".as_bytes()).as_str() == "Zm9vYmFy")

    assert(std_np.encode("f".as_bytes()).as_str() == "Zg")
    assert(std_np.encode("fo".as_bytes()).as_str() == "Zm8")
    assert(std_np.encode("foob".as_bytes()).as_str() == "Zm9vYg")
    assert(std_np.encode("fooba".as_bytes()).as_str() == "Zm9vYmE")

    assert(std.try_decode("".as_bytes()).unwrap().as_slice() == "".as_bytes())
    assert(std.try_decode("Zg==".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    assert(std.try_decode("Zm8=".as_bytes()).unwrap().as_slice() == "fo".as_bytes())
    assert(std.try_decode("Zm9v".as_bytes()).unwrap().as_slice() == "foo".as_bytes())
    assert(std.try_decode("Zm9vYg==".as_bytes()).unwrap().as_slice() == "foob".as_bytes())
    assert(std.try_decode("Zm9vYmE=".as_bytes()).unwrap().as_slice() == "fooba".as_bytes())
    assert(std.try_decode("Zm9vYmFy".as_bytes()).unwrap().as_slice() == "foobar".as_bytes())

    // Differentiate +/ vs -_ (bytes 0xFB, 0xFF, 0xBF -> +/+/)
    var special = Bytes.new()
    special.push(0xFBu8)
    special.push(0xFFu8)
    special.push(0xBFu8)
    assert(std.encode(special.as_slice()).as_str() == "+/+/" )
    assert(url.encode(special.as_slice()).as_str() == "-_-_" )
    assert(std.try_decode("+/+/".as_bytes()).unwrap() == special)
    assert(url.try_decode("-_-_".as_bytes()).unwrap() == special)
    assert(url_np.encode(special.as_slice()).as_str() == "-_-_")
    expect_err(std.try_decode("-_-_".as_bytes()), DecodeError.InvalidByte(0usize, 45u8))
    expect_err(url.try_decode("+/+/".as_bytes()), DecodeError.InvalidByte(0usize, 43u8))
}

@test
fn roundtrip_lengths_0_to_300_and_prefix_preservation() {
    let encs: Array[Encoding, 4] = [
        Encoding.standard(),
        Encoding.standard_no_padding(),
        Encoding.url_safe(),
        Encoding.url_safe_no_padding(),
    ]
    var input = Bytes.with_capacity(300usize)
    for n in 0usize..301usize {
        if n > 0usize {
            input.push(((n * 37usize + 13usize) & 255usize).wrapping_to_u8())
        }
        for e in encs[..] {
            let encoded = e.encode(input.as_slice())
            assert(encoded.byte_len() == e.encoded_len(n))

            var prefixed_str = String.from_str("PRE:")
            e.encode_into(input.as_slice(), &prefixed_str)
            assert(prefixed_str.byte_len() == 4usize + encoded.byte_len())
            assert(prefixed_str.as_str()[checked 0usize..4usize] == "PRE:")
            assert(prefixed_str.as_str()[checked 4usize..] == encoded.as_str())

            let decoded = e.try_decode(encoded.as_bytes()).unwrap()
            assert(decoded == input)

            var prefixed_bytes = Bytes.from_slice("HDR".as_bytes())
            let wrote = e.try_decode_into(encoded.as_bytes(), &prefixed_bytes).unwrap()
            assert(wrote == n)
            assert(prefixed_bytes.len() == 3usize + n)
            assert(prefixed_bytes.as_slice()[checked 0usize..3usize] == "HDR".as_bytes())
            assert(prefixed_bytes.as_slice()[checked 3usize..] == input.as_slice())
        }
    }
}

@test
fn every_byte_value_in_avx2_block() {
    // 256 bytes -> hits the 32-byte AVX2 encode and decode loops with every u8 value 0..=255.
    var all = Bytes.with_capacity(256usize)
    for i in 0usize..256usize {
        all.push(i.wrapping_to_u8())
    }
    let std = Encoding.standard()
    let url = Encoding.url_safe()

    let s_enc = std.encode(all.as_slice())
    assert(s_enc.byte_len() == std.encoded_len(256usize))
    assert(std.try_decode(s_enc.as_bytes()).unwrap() == all)

    let u_enc = url.encode(all.as_slice())
    assert(u_enc.byte_len() == url.encoded_len(256usize))
    assert(url.try_decode(u_enc.as_bytes()).unwrap() == all)

    // Also test with every 6-bit symbol 0..63 repeated across a 64-byte SIMD-decoded block.
    var syms = Bytes.with_capacity(64usize)
    for i in 0usize..48usize {
        syms.push(((i * 5usize + 1usize) & 255usize).wrapping_to_u8())
    }
    let s64 = std.encode(syms.as_slice())
    assert(s64.byte_len() == 64usize)
    assert(std.try_decode(s64.as_bytes()).unwrap() == syms)
}

@test
fn every_wrong_byte_at_every_position() {
    let std = Encoding.standard()
    let url = Encoding.url_safe()
    // 48-byte valid encoded block: covers AVX2 block [0..32], scalar quad [32..44], and suffix [44..48].
    var buf = Bytes.filled(48usize, 65u8) // 'A' * 48
    var out = Bytes.from_slice("KEEP".as_bytes())

    for pos in 0usize..48usize {
        for b_i in 0usize..256usize {
            let b = b_i.wrapping_to_u8()
            if b == 61u8 {
                continue // '=' tested separately in padding_cases
            }
            if !is_std_char(b) {
                buf[checked pos] = b
                expect_err(std.try_decode(buf.as_slice()), DecodeError.InvalidByte(pos, b))
                expect_err(std.try_decode_into(buf.as_slice(), &out), DecodeError.InvalidByte(pos, b))
                assert(out.as_slice() == "KEEP".as_bytes())
                buf[checked pos] = 65u8
            }
            if !is_url_char(b) {
                buf[checked pos] = b
                expect_err(url.try_decode(buf.as_slice()), DecodeError.InvalidByte(pos, b))
                buf[checked pos] = 65u8
            }
        }
    }
}

@test
fn padding_and_length_and_trailing_bits() {
    let req = Encoding.standard()
    let opt = Encoding.standard().with_padding(Padding.Optional)
    let ref_pad = Encoding.standard().with_padding(Padding.Refused)

    // Invalid length (mod 4 == 1)
    expect_err(req.try_decode("A".as_bytes()), DecodeError.InvalidLength(0usize))
    expect_err(opt.try_decode("A".as_bytes()), DecodeError.InvalidLength(0usize))
    expect_err(ref_pad.try_decode("A".as_bytes()), DecodeError.InvalidLength(0usize))
    expect_err(req.try_decode("AAAAA".as_bytes()), DecodeError.InvalidLength(4usize))
    // 65 'A's -> hits SIMD path then invalid length at 64
    var a65 = Bytes.filled(65usize, 65u8)
    expect_err(req.try_decode(a65.as_slice()), DecodeError.InvalidLength(64usize))

    // Padding modes on valid 2-symbol and 3-symbol tails
    assert(req.try_decode("Zg==".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    expect_err(req.try_decode("Zg=".as_bytes()), DecodeError.InvalidPadding(3usize))
    expect_err(req.try_decode("Zg".as_bytes()), DecodeError.InvalidPadding(2usize))
    assert(req.try_decode("Zm8=".as_bytes()).unwrap().as_slice() == "fo".as_bytes())
    expect_err(req.try_decode("Zm8".as_bytes()), DecodeError.InvalidPadding(3usize))

    assert(opt.try_decode("Zg==".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    assert(opt.try_decode("Zg=".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    assert(opt.try_decode("Zg".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    assert(opt.try_decode("Zm8=".as_bytes()).unwrap().as_slice() == "fo".as_bytes())
    assert(opt.try_decode("Zm8".as_bytes()).unwrap().as_slice() == "fo".as_bytes())

    assert(ref_pad.try_decode("Zg".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    assert(ref_pad.try_decode("Zm8".as_bytes()).unwrap().as_slice() == "fo".as_bytes())
    expect_err(ref_pad.try_decode("Zg==".as_bytes()), DecodeError.InvalidPadding(2usize))
    expect_err(ref_pad.try_decode("Zg=".as_bytes()), DecodeError.InvalidPadding(2usize))
    expect_err(ref_pad.try_decode("Zm8=".as_bytes()), DecodeError.InvalidPadding(3usize))

    // Misplaced '=' -> InvalidByte at the '=' position
    expect_err(req.try_decode("=".as_bytes()), DecodeError.InvalidByte(0usize, 61u8))
    expect_err(req.try_decode("====".as_bytes()), DecodeError.InvalidByte(0usize, 61u8))
    expect_err(req.try_decode("A===".as_bytes()), DecodeError.InvalidByte(1usize, 61u8))
    expect_err(req.try_decode("AA=A".as_bytes()), DecodeError.InvalidByte(2usize, 61u8))
    expect_err(opt.try_decode("AA=A".as_bytes()), DecodeError.InvalidByte(2usize, 61u8))
    expect_err(ref_pad.try_decode("AA=A".as_bytes()), DecodeError.InvalidByte(2usize, 61u8))
    expect_err(req.try_decode("Zg==AAAA".as_bytes()), DecodeError.InvalidByte(2usize, 61u8))
    expect_err(req.try_decode("AAA==".as_bytes()), DecodeError.InvalidByte(3usize, 61u8))

    // Non-zero trailing bits
    // 2-symbol tail: low 4 bits of second symbol must be 0 ('A'=0, 'Q'=16, 'g'=32, 'w'=48 are valid)
    assert(req.try_decode("AA==".as_bytes()).is_ok())
    assert(req.try_decode("AQ==".as_bytes()).is_ok())
    assert(req.try_decode("Ag==".as_bytes()).is_ok())
    assert(req.try_decode("Aw==".as_bytes()).is_ok())
    expect_err(req.try_decode("AB==".as_bytes()), DecodeError.InvalidTrailingBits(1usize, 66u8))
    expect_err(req.try_decode("AP==".as_bytes()), DecodeError.InvalidTrailingBits(1usize, 80u8))
    expect_err(opt.try_decode("AB".as_bytes()), DecodeError.InvalidTrailingBits(1usize, 66u8))

    // 3-symbol tail: low 2 bits of third symbol must be 0 ('A'=0, 'E'=4, 'I'=8, ... are valid)
    assert(req.try_decode("AAA=".as_bytes()).is_ok())
    assert(req.try_decode("AAE=".as_bytes()).is_ok())
    expect_err(req.try_decode("AAB=".as_bytes()), DecodeError.InvalidTrailingBits(2usize, 66u8))
    expect_err(req.try_decode("AAC=".as_bytes()), DecodeError.InvalidTrailingBits(2usize, 67u8))
    expect_err(req.try_decode("AAD=".as_bytes()), DecodeError.InvalidTrailingBits(2usize, 68u8))
    expect_err(opt.try_decode("AAB".as_bytes()), DecodeError.InvalidTrailingBits(2usize, 66u8))
}

@test
fn ignore_whitespace_mail_and_pem() {
    let pem = Encoding.standard().with_ignore_whitespace()
    let pem_opt = Encoding.standard().with_padding(Padding.Optional).with_ignore_whitespace()
    let pem_ref = Encoding.standard().with_padding(Padding.Refused).with_ignore_whitespace()

    // Strict rejects whitespace
    expect_err(Encoding.standard().try_decode("Zm9v\n".as_bytes()), DecodeError.InvalidByte(4usize, 10u8))
    expect_err(Encoding.standard().try_decode(" Zm9v".as_bytes()), DecodeError.InvalidByte(0usize, 32u8))

    // Whitespace-only input decodes to empty (including form feed 0x0C)
    var ws_only = Bytes.from_slice(" \t\r\n ".as_bytes())
    ws_only.push(12u8)
    assert(pem.try_decode(ws_only.as_slice()).unwrap().is_empty())

    // Multi-line PEM with 64-byte lines (hits 32-byte SIMD path + line breaks)
    var payload = Bytes.with_capacity(200usize)
    for i in 0usize..200usize {
        payload.push(((i * 19usize + 7usize) & 255usize).wrapping_to_u8())
    }
    let raw = Encoding.standard().encode(payload.as_slice())
    var wrapped = Bytes.from_slice("  \r\n".as_bytes())
    var k = 0usize
    while k < raw.byte_len() {
        let end = if k + 64usize < raw.byte_len() { k + 64usize } else { raw.byte_len() }
        wrapped.push_slice(raw.as_bytes()[checked k..end])
        wrapped.push_slice("\r\n".as_bytes())
        k = end
    }
    wrapped.push_slice("\t ".as_bytes())
    wrapped.push(12u8)
    assert(pem.try_decode(wrapped.as_slice()).unwrap() == payload)

    // Whitespace between '=' and '='
    assert(pem.try_decode(" Z g = \n = ".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    assert(pem_opt.try_decode(" Z g \r\n".as_bytes()).unwrap().as_slice() == "f".as_bytes())
    expect_err(pem_ref.try_decode(" Z g = =".as_bytes()), DecodeError.InvalidPadding(5usize))

    // Exact original offset reported even with whitespace before the error
    expect_err(pem.try_decode("Zm9v\r\n!".as_bytes()), DecodeError.InvalidByte(6usize, 33u8))
    expect_err(pem.try_decode("  AB== ".as_bytes()), DecodeError.InvalidTrailingBits(3usize, 66u8))
    expect_err(pem.try_decode(" \nA ".as_bytes()), DecodeError.InvalidLength(2usize))
    expect_err(pem.try_decode("Zg== \n AAAA".as_bytes()), DecodeError.InvalidByte(2usize, 61u8))
}

@test
fn chunked_piecewise_joining() {
    let std = Encoding.standard()
    var data = Bytes.with_capacity(100usize)
    for i in 0usize..100usize {
        data.push(((i * 11usize + 3usize) & 255usize).wrapping_to_u8())
    }
    // Split encode on multiple of 3 (e.g. 30 + 30 + 40)
    var joined_enc = String.new()
    std.encode_into(data.as_slice()[checked 0usize..30usize], &joined_enc)
    std.encode_into(data.as_slice()[checked 30usize..60usize], &joined_enc)
    std.encode_into(data.as_slice()[checked 60usize..100usize], &joined_enc)
    assert(joined_enc == std.encode(data.as_slice()))

    // Split decode on multiple of 4 (e.g. 40 + 40 + rest)
    var joined_dec = Bytes.new()
    assert(std.try_decode_into(joined_enc.as_bytes()[checked 0usize..40usize], &joined_dec).unwrap() == 30usize)
    assert(std.try_decode_into(joined_enc.as_bytes()[checked 40usize..80usize], &joined_dec).unwrap() == 30usize)
    assert(std.try_decode_into(joined_enc.as_bytes()[checked 80usize..], &joined_dec).unwrap() == 40usize)
    assert(joined_dec == data)

    // Verify DecodeError Show formatting
    let msg = f"{DecodeError.InvalidByte(5usize, 33u8)}".to_string()
    assert(msg.as_str() == "invalid base64 byte 33 at offset 5")
}
"#;

    let file = tmp.join("base64_test.pa");
    std::fs::write(&file, src).unwrap();

    let out = Command::new(pado_bin())
        .args(["test", file.to_str().unwrap()])
        .output()
        .expect("failed to run pado test");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "pado test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
