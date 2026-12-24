use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn ksc_test_primitives_casts_index_and_blocking_io() {
    let tmp = std::env::temp_dir().join("ks_stage1_m9_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let data_file = tmp.join("io_test.txt");
    let data_path_str = data_file.to_str().unwrap().replace('\\', "/");
    let missing_path_str = tmp
        .join("does_not_exist_12345.txt")
        .to_str()
        .unwrap()
        .replace('\\', "/");

    let ks_file = tmp.join("m9.ks");
    let src = format!(
        r#"
type Vec3 {{
    x: i64,
    y: i64,
    z: i64,
}}

impl Index for Vec3 {{
    type Idx = i64
    type Output = i64
    fn index(self, idx: i64) -> i64 {{
        match idx {{
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }}
    }}
}}

fn roundtrip_io[I: Io](io: I, path: Str) -> Result[String, IoError] {{
    io.write_file(path, "hello_ks_io")?
    let got = io.read_file(path)?
    Ok(got)
}}

@test
fn test_all_primitives_and_char() {{
    let a8: i8 = -10
    let a16: i16 = 300
    let a32: i32 = -70000
    let a64: i64 = 1000000
    let a128: i128 = 1000000000000
    let aisz: isize = -42

    let b8: u8 = 200
    let b16: u16 = 50000
    let b32: u32 = 3000000
    let b64: u64 = 9000000
    let b128: u128 = 123456789012345
    let busz: usize = 99

    let f1: f32 = 1.5
    let f2: f64 = f1.to_f64() + 2.5
    assert(f2 == 4.0)

    assert(a8.to_i64() + a16.to_i64() == 290)
    assert(a32.to_i64() == -70000)
    assert(a64 + aisz.to_i64() == 999958)
    assert((a128 + 1).wrapping_to_i64() == 1000000000001)
    assert(b8.to_u64() + b16.to_u64() == 50200u64)
    assert(b32.to_u64() + b64 == 12000000u64)
    assert((b128 - 5).wrapping_to_u64() == 123456789012340u64)
    assert(busz.wrapping_to_i64() == 99)

    let ch: char = 'A'
    let code = ch.to_u32()
    assert(code == 65u32)
    let matched = match ch {{
        'A' => 1,
        'B' => 2,
        _ => 0,
    }}
    assert(matched == 1)
}}

@test
fn test_numeric_conversions() {{
    // try_to_T checked conversions
    let ok_u8: Option[u8] = 200.try_to_u8()
    let bad_u8: Option[u8] = 300.try_to_u8()
    let neg_u8: Option[u8] = (-1).try_to_u8()
    assert(ok_u8.unwrap() == 200u8)
    assert(bad_u8.is_none())
    assert(neg_u8.is_none())

    let ok_ch: Option[char] = 66u32.try_to_char()
    let bad_surrogate: Option[char] = 0xD800u32.try_to_char()
    assert(ok_ch.unwrap() == 'B')
    assert(bad_surrogate.is_none())

    // wrapping_to_T bit truncation
    assert(300.wrapping_to_u8() == 44u8)

    // truncated_to_T saturating float->int
    assert(1000.0.truncated_to_u8() == 255u8)
    assert((-5.0).truncated_to_u8() == 0u8)
    assert(42.9.truncated_to_i32() == 42i32)
}}

@test
fn test_index_operator_trait() {{
    let v = Vec3(x: 10, y: 20, z: 30)
    assert(v[0] == 10)
    assert(v[1] == 20)
    assert(v[2] == 30)
}}

@test
fn test_file_buffers_are_freed() {{
    let io = BlockingIo.new()
    let a0 = alloc_count()
    let d0 = dealloc_count()
    if true {{
        io.write_file("{data_path_str}", "0123456789").unwrap()
        var s = io.read_file("{data_path_str}").unwrap()
        s.push_str("abc")
        assert(s.as_str() == "0123456789abc")
        let b = io.read_file_bytes("{data_path_str}").unwrap()
        assert(b.len() == 10usize)
        io.write_file("{data_path_str}", "").unwrap()
        assert(io.read_file("{data_path_str}").unwrap().as_str().is_empty())
    }}
    assert(alloc_count() - a0 >= 3usize)
    assert(alloc_count() - a0 == dealloc_count() - d0)
}}

@test
fn test_blocking_io_files() {{
    let io = BlockingIo.new()
    let res = roundtrip_io(io, "{data_path_str}")
    assert(res.is_ok())

    let miss = io.read_file("{missing_path_str}")
    assert(miss.is_err())
}}
"#
    );
    std::fs::write(&ks_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        out.status.success(),
        "ksc test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("test test_all_primitives_and_char ... ok"));
    assert!(stdout.contains("test test_numeric_conversions ... ok"));
    assert!(stdout.contains("test test_index_operator_trait ... ok"));
    assert!(stdout.contains("test test_blocking_io_files ... ok"));
    assert!(stdout.contains("test test_file_buffers_are_freed ... ok"));
    assert!(stdout.contains("5 passed; 0 failed"));

    let written = std::fs::read_to_string(&data_file).unwrap();
    assert_eq!(written, "hello_ks_io");
}

#[test]
fn ksc_run_blocking_io_stdin_and_println() {
    let tmp = std::env::temp_dir().join("ks_stage1_m9_stdin");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("echo.ks");
    std::fs::write(
        &ks_file,
        r#"
fn main() {
    let io = BlockingIo.new()
    let line = io.read_line().unwrap().unwrap()
    io.println(line.as_str())
}
"#,
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["run", ks_file.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn ksc run");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"ping_from_stdin\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "ksc run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ping_from_stdin\n");
}

#[test]
fn diagnostics_show_error_codes_hints_and_ksc_explain() {
    // 1. Sema error carries stable code E0022 for non-indexable struct
    let src = "type Foo { x: i64 }\nfn main() { let f = Foo(x: 1)\n let _ = f[0] }\n";
    let err = ks_sema::check_module(&ks_syntax::parse(src).unwrap())
        .expect_err("should reject indexing Foo");
    assert_eq!(err.code, "E0022");
    assert!(err.hint.is_some());

    // 2. CLI build prints error code [E0008] and Help hint in ariadne output
    let tmp = std::env::temp_dir().join("ks_stage1_m9_diag");
    std::fs::create_dir_all(&tmp).unwrap();
    let bad_file = tmp.join("bad.ks");
    std::fs::write(&bad_file, "fn main() {\n    let x = 1\n    x = 2\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", bad_file.to_str().unwrap()])
        .output()
        .expect("run ksc build");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0008"), "expected E0008 in stderr:\n{stderr}");
    assert!(stderr.contains("var"), "expected fix hint mentioning `var`:\n{stderr}");

    // 3. `ksc explain E0011` prints title + example
    let exp = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["explain", "E0011"])
        .output()
        .expect("run ksc explain");
    assert!(exp.status.success());
    let exp_out = String::from_utf8_lossy(&exp.stdout);
    assert!(exp_out.contains("E0011") && exp_out.contains("moved") && exp_out.contains("Example:"));

    // 4. `ksc explain E9999` fails cleanly
    let bad_exp = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["explain", "E9999"])
        .output()
        .expect("run ksc explain E9999");
    assert!(!bad_exp.status.success());
}
