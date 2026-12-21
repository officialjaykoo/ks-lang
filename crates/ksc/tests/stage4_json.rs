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
            JsonDoc(nodes: List[JsonNode].new(), ints: List[i64].new(), floats: List[f64].new(), unescaped: String.new())
        }
    }
}

fn unwrap_idx(opt: Option[usize]) -> usize {
    match opt {
        Some(i) => i,
        None => {
            assert(false)
            0usize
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
