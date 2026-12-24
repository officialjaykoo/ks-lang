use std::path::PathBuf;
use std::process::Command;

fn ksc_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ksc")
}

fn json_example_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join("json")
        .join("json.ks")
}

#[test]
fn stage4_json_parser_rfc8259_conformance_and_direct_state_machine_jumps() {
    let tmp = std::env::temp_dir().join("ks_test_stage4_json");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    let json_lib = std::fs::read_to_string(json_example_path()).expect("read examples/json/json.ks");

    let tests_ks = r#"
fn is_ok_str(s: Str) -> bool {
    match parse_json_str(s) {
        Ok(_) => true,
        Err(_) => false,
    }
}

fn assert_some_bool(opt: Option[bool], expected: bool) {
    match opt {
        Some(v) => assert(v == expected),
        None => assert(false),
    }
}

fn assert_some_i64(opt: Option[i64], expected: i64) {
    match opt {
        Some(v) => assert(v == expected),
        None => assert(false),
    }
}

fn unwrap_doc(s: Str) -> JsonDoc {
    match parse_json_str(s) {
        Ok(d) => d,
        Err(_) => {
            assert(false)
        }
    }
}

fn unwrap_idx(opt: Option[usize]) -> usize {
    match opt {
        Some(i) => i,
        None => {
            assert(false)
        }
    }
}

@test
fn parse_primitives_and_numbers() {
    let d1 = unwrap_doc("null")
    assert(d1.is_null(d1.root()))

    let d2 = unwrap_doc("true")
    assert_some_bool(d2.as_bool(d2.root()), true)

    let d3 = unwrap_doc("  false  ")
    assert_some_bool(d3.as_bool(d3.root()), false)

    let d4 = unwrap_doc("-42")
    assert_some_i64(d4.as_i64(d4.root()), -42)

    let d5 = unwrap_doc("3.25e2")
    match d5.as_f64(d5.root()) {
        Some(v) => assert(v > 324.99 && v < 325.01),
        None => assert(false),
    }
}

fn assert_f64(src: Str, expected: f64) {
    // Near the end of the text, and with room behind it for the 32-byte steps.
    let long = f"[{src},\"                                                                \"]".to_string()
    let d = unwrap_doc(src)
    let l = unwrap_doc(long.as_str())
    match (d.as_f64(0), l.as_f64(1)) {
        (Some(a), Some(b)) => assert(a == expected && b == expected),
        _ => assert(false),
    }
}

@test
fn parse_numbers_like_serde_json() {
    assert_f64("0.1", 0.1)
    assert_f64("-65.613616999999977", -65.613616999999977)
    assert_f64("75771.563414839", 75771.563414839)
    assert_f64("12345678.12345678", 12345678.12345678)
    assert_f64("8128657070499962283", 8128657070499962283.0)
    assert_f64("12345678901234567890123", 1.2345678901234568e22)
    assert_f64("1e22", 1.0e22)
    assert_f64("5e-324", 5.0e-324)
    assert_f64("1e-400", 0.0)
    assert_f64("0e999999999999", 0.0)
    assert_f64("1.7976931348623157e308", 1.7976931348623157e308)
    let max = unwrap_doc("-9223372036854775807")
    assert_some_i64(max.as_i64(0), -9223372036854775807)
    let too_big = unwrap_doc("9223372036854775808")
    assert(too_big.tag(0) == tag_float())
    match parse_json_str("1e999") {
        Ok(_) => assert(false),
        Err(e) => assert(e.code == 24),
    }
}

@test
fn parse_strings_simd_long_and_escapes_and_surrogates() {
    // > 64 bytes plain string exercises the 32B SIMD string scanner
    let s_long = "\"abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789\""
    let d_long = unwrap_doc(s_long)
    assert(d_long.tag(d_long.root()) == tag_str_raw())
    match d_long.as_str(d_long.root(), s_long) {
        Some(v) => assert(v == "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"),
        None => assert(false),
    }

    // Escapes + \u0041 ('A') + UTF-16 surrogate pair \uD83D\uDE00 (U+1F600)
    let s_esc = "\"hi\\n\\t\\\"\\\\\\/\\u0041\\uD83D\\uDE00\""
    let d_esc = unwrap_doc(s_esc)
    assert(d_esc.tag(d_esc.root()) == tag_str_esc())
    match d_esc.as_str(d_esc.root(), s_esc) {
        Some(v) => {
            let bs = v.as_bytes()
            assert(bs.len() == 12usize)
            assert(bs[7usize] == 65u8)
            assert(bs[8usize] == 0xF0u8)
            assert(bs[9usize] == 0x9Fu8)
            assert(bs[10usize] == 0x98u8)
            assert(bs[11usize] == 0x80u8)
        }
        None => assert(false),
    }
}

@test
fn parse_nested_objects_and_arrays_with_tape_queries() {
    let src = "{\"empty_obj\":{},\"empty_arr\":[],\"nested\":{\"a\":[10,20,{\"k\":\"v\"}],\"b\":true},\"after\":99}"
    let doc = unwrap_doc(src)
    let root = doc.root()
    assert(doc.len(root) == 4usize)

    // O(1) skip over nested subtree to reach "after"
    let after_idx = unwrap_idx(doc.get(root, src, "after"))
    assert_some_i64(doc.as_i64(after_idx), 99)

    let nested = unwrap_idx(doc.get(root, src, "nested"))
    let arr = unwrap_idx(doc.get(nested, src, "a"))
    assert(doc.len(arr) == 3usize)
    let elem2 = unwrap_idx(doc.at(arr, 2usize))
    let k_val = unwrap_idx(doc.get(elem2, src, "k"))
    match doc.as_str(k_val, src) {
        Some(v) => assert(v == "v"),
        None => assert(false),
    }
}

@test
fn reject_invalid_rfc8259_inputs_and_invalid_utf8() {
    assert(!is_ok_str(""))
    assert(!is_ok_str("   "))
    assert(!is_ok_str("01"))
    assert(!is_ok_str("-01"))
    assert(!is_ok_str("1."))
    assert(!is_ok_str("1e"))
    assert(!is_ok_str("[1, 2,]"))
    assert(!is_ok_str("{\"a\": 1,}"))
    assert(!is_ok_str("{a: 1}"))
    assert(!is_ok_str("{\"a\" 1}"))
    assert(!is_ok_str("true false"))
    assert(!is_ok_str("\"unterminated"))
    assert(!is_ok_str("\"bad\\xescape\""))
    assert(!is_ok_str("\"lone high \\uD800\""))
    assert(!is_ok_str("\"lone low \\uDC00\""))
    assert(!is_ok_str("\"bad pair \\uD800\\u0041\""))

    // Invalid UTF-8 rejected via SIMD UTF-8 check in parse_json_bytes
    var bad = Bytes.new()
    bad.push(34u8)
    bad.push(0xFFu8)
    bad.push(34u8)
    match parse_json_bytes(bad.as_slice()) {
        Ok(_) => assert(false),
        Err(e) => assert(e.code == 1),
    }

    // Excessive nesting depth (> 512) rejected cleanly without stack overflow
    var deep = Bytes.with_capacity(1100usize)
    var k: usize = 0usize
    while k < 520usize {
        deep.push(91u8)
        k += 1usize
    }
    k = 0usize
    while k < 520usize {
        deep.push(93u8)
        k += 1usize
    }
    match parse_json_bytes(deep.as_slice()) {
        Ok(_) => assert(false),
        Err(e) => assert(e.code == 3),
    }
}
"#;

    let combined = format!("{json_lib}\n{tests_ks}");
    let ks_path = tmp.join("json_test.ks");
    std::fs::write(&ks_path, combined).unwrap();

    // 1. Verify MIR Direct State-Machine Jumps fired on `parse_json_str`
    let chk = Command::new(ksc_bin())
        .args(["check", ks_path.to_str().unwrap(), "--emit-mir"])
        .output()
        .expect("run ksc check --emit-mir");
    assert!(
        chk.status.success(),
        "ksc check failed:\n{}",
        String::from_utf8_lossy(&chk.stderr)
    );
    let mir_txt = String::from_utf8_lossy(&chk.stdout);
    let parse_mir = mir_txt
        .split("fn parse_json_str(")
        .nth(1)
        .expect("parse_json_str in MIR")
        .split("\nfn ")
        .next()
        .unwrap();
    let mut hdr_bb: Option<String> = None;
    let mut cur_bb = String::new();
    for line in parse_mir.lines() {
        let t = line.trim();
        if t.starts_with("bb") && t.ends_with(':') {
            cur_bb = t.trim_end_matches(':').to_string();
        } else if hdr_bb.is_none() && t.starts_with("switchInt(") {
            hdr_bb = Some(cur_bb.clone());
        }
    }
    let hdr_bb = hdr_bb.expect("dispatch switchInt header in parse_json_str");
    let goto_hdr = format!("goto -> {hdr_bb};");
    let backedge_count = parse_mir.matches(&goto_hdr).count();
    assert_eq!(
        backedge_count, 0,
        "expected 0 `goto -> {hdr_bb};` edges in `parse_json_str` (all state transitions should jump directly), got {backedge_count}"
    );

    // 2. Run all @test RFC 8259 conformance tests
    let run = Command::new(ksc_bin())
        .args(["test", ks_path.to_str().unwrap()])
        .output()
        .expect("run ksc test json_test.ks");
    assert!(
        run.status.success(),
        "stage4_json tests failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );

    // 3. Build and run `examples/json/main.ks` CLI binary on a real JSON file
    let main_ks = json_example_path().parent().unwrap().join("main.ks");
    let cli_exe = tmp.join("ks_json_cli.exe");
    let sample_json = tmp.join("sample.json");
    std::fs::write(&sample_json, r#"{"users":[{"id":1,"name":"Alice"},{"id":2,"name":"Bob"}]}"#)
        .unwrap();
    let cli_build = Command::new(ksc_bin())
        .args([
            "build",
            main_ks.to_str().unwrap(),
            "-o",
            cli_exe.to_str().unwrap(),
        ])
        .output()
        .expect("build examples/json/main.ks");
    assert!(
        cli_build.status.success(),
        "building examples/json/main.ks failed:\n{}",
        String::from_utf8_lossy(&cli_build.stderr)
    );
    let cli_run = Command::new(&cli_exe)
        .arg(sample_json.to_str().unwrap())
        .output()
        .expect("run ks_json_cli.exe");
    assert!(
        cli_run.status.success(),
        "running ks_json_cli.exe failed:\n{}",
        String::from_utf8_lossy(&cli_run.stderr)
    );
    let cli_out = String::from_utf8_lossy(&cli_run.stdout);
    assert!(
        cli_out.contains("ok: nodes="),
        "unexpected ks_json_cli output: {cli_out}"
    );

    let _ = std::fs::remove_dir_all(&tmp);
}

/// The parser of the benchmark: the same counts, and the same inputs refused, as `serde_json`.
#[test]
fn bench_json_parser_accepts_what_serde_json_does() {
    let tmp = std::env::temp_dir().join("ks_test_bench_json");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench/json/ks/json.ks");
    let exe = tmp.join("json.exe");
    let build = Command::new(ksc_bin()).args(["build", src.to_str().unwrap(), "-o", exe.to_str().unwrap()]).output().unwrap();
    assert!(build.status.success(), "{}", String::from_utf8_lossy(&build.stderr));
    let file = tmp.join("in.json");
    let run = |json: &[u8]| {
        std::fs::write(&file, json).unwrap();
        let out = Command::new(&exe).arg(&file).output().unwrap();
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    // Near the end of the input, and with room behind it for the 32-byte steps.
    let both = |json: &[u8]| {
        let padded = [json, &[b' '; 64]].concat();
        let (short, long) = (run(json), run(&padded));
        assert_eq!(short, long, "{}", String::from_utf8_lossy(json));
        short
    };
    let mixed = "{\"a\": [1, -2.50, 1e3, 0, 12345678901234567890123, 1234567.7654321], \"\u{3b1}\u{3b2}\\n\\u00e9\\ud83d\\ude00\":\n{\"t\": true, \"f\": false, \"n\": null, \"e\": [], \"o\": {}}}";
    assert_eq!(both(mixed.as_bytes()).unwrap(), "objects=3 arrays=2 strings=7 numbers=6 bools=2 nulls=1 str_bytes=17");
    let long = format!("[\"{}\\\"{}\u{d55c}\"]", "x".repeat(40), "y".repeat(70));
    assert_eq!(both(long.as_bytes()).unwrap(), "objects=0 arrays=1 strings=1 numbers=0 bools=0 nulls=0 str_bytes=114");
    for depth in [127, 128] {
        let json = "[".repeat(depth) + &"]".repeat(depth);
        assert_eq!(both(json.as_bytes()).is_some(), depth == 127, "{depth}");
    }
    for ok in ["-9223372036854775809", "1e-400", "0e999999999999", "\"\u{1f600}\"", " [ ] ", "0.0", "-0"] {
        assert!(both(ok.as_bytes()).is_some(), "{ok}");
    }
    let bad: [&[u8]; 28] = [
        b"", b" ", b"01", b"-", b"1.", b".5", b"1e", b"1e+", b"+1", b"1.2.3", b"1e999", b"[1,]", b"[1 2]", b"[1}", b"{\"a\"}", b"{\"a\":1,}",
        b"{1:2}", b"tru", b"nulL", b"\"a", b"\"\\x\"", b"\"\\ud800\"", b"\"\\udc00\"", b"\"\n\"", b"\"\xce\"", b"[\"abc\xed\xa0\x80\"]", b"[\"\\n\xce\"]", b"1 \xc3\xa9",
    ];
    // Between the short and the long way to read a number.
    for ok in ["123456789012345678", "1234567890123456789", "18446744073709551615", "12.3456789012345678", "123456789.012345678901", "-65.613616999999977"] {
        assert!(both(ok.as_bytes()).is_some(), "{ok}");
    }
    for json in bad {
        assert_eq!(both(json), None, "{}", String::from_utf8_lossy(json));
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

/// `ksc test` also checks for overflow.
#[test]
fn std_pieces_of_a_text_scanner() {
    let tmp = std::env::temp_dir().join("ks_test_text_scanner");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let src = r#"
@test
fn digits() {
    let text = "90817263".as_bytes()
    for other in 0..256 {
        let stop = other.wrapping_to_u8()
        for n in 0usize..9 {
            var bytes: Array[u8, 8] = Array.filled(stop)
            var want = 0u64
            for i in 0usize..n {
                bytes[checked i] = text[checked i]
                want = want * 10u64 + (text[checked i] - 48u8).to_u64()
            }
            if stop < 48u8 || stop > 57u8 {
                let (value, count) = u64.from_le_bytes(bytes[..], 0).leading_digits()
                assert(value == want && count == n)
            }
        }
    }
}

@test
fn white_space() {
    let spaces: Array[u8, 4] = [32u8, 10u8, 13u8, 9u8]
    for other in 0..256 {
        let stop = other.wrapping_to_u8()
        if stop == 32u8 || (stop >= 9u8 && stop <= 13u8 && stop != 11u8 && stop != 12u8) { continue }
        for n in 0usize..70 {
            // Only spaces behind the first byte, then all four of them.
            for mixed in 0usize..2 {
                var text: Array[u8, 80] = Array.filled(stop)
                text[2] = 10u8
                for i in 0usize..n {
                    text[checked 3 + i] = if mixed == 1 { spaces[i % 4] } else { 32u8 }
                }
                assert(Str.skip_ascii_ws(text[..], 2) == n + 3)
                assert(Str.skip_ascii_ws(text[checked ..n + 3], 2) == n + 3)
            }
        }
    }
    let text = "a  ".as_bytes()
    assert(Str.skip_ascii_ws(text, 0) == 0 && Str.skip_ascii_ws(text, 3) == 3)
    assert(Str.skip_ascii_ws(text, 9) == 3 && Str.skip_ascii_ws(text, 18446744073709551615usize) == 3)
}

@test
fn quotes() {
    for other in 0..256 {
        let b = other.wrapping_to_u8()
        if b == 34u8 { continue }
        let plain = b >= 32u8 && b < 128u8 && b != 92u8
        for n in 1usize..70 {
            var text: Array[u8, 80] = Array.filled(97u8)
            text[checked 1 + n] = 34u8
            // Behind the quote it does not count.
            text[checked 2 + n] = b
            let (end, is_plain) = Str.find_quote(text[..], 1)
            assert(end == n + 1 && is_plain)
            text[checked n] = b
            let (end2, is_plain2) = Str.find_quote(text[..], 1)
            assert(end2 == n + 1 && is_plain2 == plain)
            let (end3, is_plain3) = Str.find_quote(text[checked ..n + 1], 1)
            assert(end3 == n + 1 && is_plain3 == plain)
        }
    }
    let (end, is_plain) = Str.find_quote("ab".as_bytes(), 18446744073709551615usize)
    assert(end == 2 && is_plain)
}

@test
fn whole_numbers() {
    let text = "1844674407370955161598"
    var want = 0u64
    for n in 1usize..21 {
        // At the end of the text, and with room behind for the 8-byte steps.
        want = want * 10u64 + (text.as_bytes()[checked n - 1] - 48u8).to_u64()
        let part = Str.try_from_utf8(text.as_bytes()[checked ..n]).unwrap()
        assert(part.try_parse_usize().unwrap() == want.to_usize())
        let more = f"{part}x ".to_string()
        assert(more.try_parse_usize().is_none())
        let list = f"000{part}, -7            ".to_string()
        var at = 0usize
        assert(usize.try_next(list.as_bytes(), &at).unwrap() == want.to_usize() && at == n + 3)
        at += 1
        assert(i64.try_next(list.as_bytes(), &at).unwrap() == -7 && at == n + 7)
        at = 0
        assert(i64.try_next(list.as_bytes(), &at).is_some() == (want <= 9223372036854775807u64))
    }
    assert("18446744073709551616".try_parse_usize().is_none())
    assert("184467440737095516150".try_parse_usize().is_none())
    assert("000000000000000000000000018".try_parse_usize().unwrap() == 18usize)
}

fn is_next(b: u8) -> bool { b >= 128u8 && b < 192u8 }

// By the table of the Unicode standard: how many of `c` are one character, or 0.
fn char_len(c: Array[u8, 4]) -> usize {
    let (a, b) = (c[0], c[1])
    if a < 128u8 { return 1 }
    if a >= 0xC2u8 && a <= 0xDFu8 && is_next(b) { return 2 }
    let low = if a == 0xE0u8 { 0xA0u8 } else if a == 0xF0u8 { 0x90u8 } else { 0x80u8 }
    let high = if a == 0xEDu8 { 0x9Fu8 } else if a == 0xF4u8 { 0x8Fu8 } else { 0xBFu8 }
    if b < low || b > high || !is_next(c[2]) { return 0 }
    if a >= 0xE0u8 && a <= 0xEFu8 { return 3 }
    if a >= 0xF0u8 && a <= 0xF4u8 && is_next(c[3]) { return 4 }
    0
}

@test
fn utf8() {
    let seconds: Array[u8, 10] = [0x41u8, 0x7Fu8, 0x80u8, 0x8Fu8, 0x90u8, 0x9Fu8, 0xA0u8, 0xBFu8, 0xC2u8, 0xFFu8]
    let others: Array[u8, 4] = [0x41u8, 0x80u8, 0xBFu8, 0xC2u8]
    for lead in 0xC0..0x100 {
        let a = lead.wrapping_to_u8()
        for b in seconds[..] {
            for c in others[..] {
                for d in others[..] {
                    let bytes: Array[u8, 4] = [a, b, c, d]
                    let n = char_len(bytes)
                    let k = if n == 0 { 4usize } else { n }
                    // Over the borders of the 16- and 32-byte steps.
                    for at in 28usize..40 {
                        var text: Array[u8, 80] = Array.filled(97u8)
                        for i in 0usize..k {
                            text[checked at + i] = bytes[checked i]
                        }
                        assert(Str.try_from_utf8(text[..]).is_ok() == (n != 0))
                        let errors = Str.utf8_errors(text[..], 16)
                        let more = Str.utf8_errors(text[..], 48)
                        assert(((errors | more) == 0u64) == (n != 0))
                    }
                }
            }
        }
    }
}
"#;
    let ks = tmp.join("scan.ks");
    std::fs::write(&ks, src).unwrap();
    let out = Command::new(ksc_bin()).args(["test", ks.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
