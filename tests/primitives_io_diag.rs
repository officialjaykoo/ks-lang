use std::io::Write;
use std::process::{Command, Stdio};

#[path = "support/check.rs"]
mod support;

#[test]
fn pado_test_primitives_casts_index_and_blocking_io() {
    let tmp = std::env::temp_dir().join("pado_stage1_m9_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let data_file = tmp.join("io_test.txt");
    let data_path_str = data_file.to_str().unwrap().replace('\\', "/");
    let missing_path_str = tmp
        .join("does_not_exist_12345.txt")
        .to_str()
        .unwrap()
        .replace('\\', "/");

    let pado_file = tmp.join("m9.pa");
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
    io.write_file(path, "hello_pado_io")?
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
    std::fs::write(&pado_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["test", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        out.status.success(),
        "pado test failed:\nstdout: {}\nstderr: {}",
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
    assert_eq!(written, "hello_pado_io");
}

/// What `try_to_T` has to give, as lines `assert(..)`.
fn try_casts() -> String {
    let mut out = String::new();
    macro_rules! chars_to {
        ($($t:ident)*) => {$(
            // The last character that fits, the first that does not, and the last of all.
            let last = u32::try_from($t::MAX).unwrap_or(u32::MAX).min(0x10FFFF);
            for n in [0, last, (last + 1).min(0x10FFFF), 0x10FFFF] {
                let t = stringify!($t);
                out += &match $t::try_from(n) {
                    Ok(v) => format!("    assert(c({n}u32).try_to_{t}().unwrap() == {v}{t})\n"),
                    Err(_) => format!("    assert(c({n}u32).try_to_{t}().is_none())\n"),
                };
            }
        )*};
    }
    chars_to!(i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize);

    // Half a step above the largest `f32`: what is below rounds to it, the rest to infinity.
    let end = 2f64.powi(128) - 2f64.powi(103);
    let (below, whole) = (end.next_down(), end as u128);
    out += &format!(
        "    let inf = 1.0e300 * 1.0e300
    let nan = inf - inf
    assert(c(0x10FFFFu32).try_to_f32().unwrap() == 1114111.0f32 && c(65u32).try_to_f64().unwrap() == 65.0)
    assert(c(233u32).try_to_char().unwrap() == c(233u32))
    assert(65.9.try_to_char().unwrap() == c(65u32) && 65.0f32.try_to_char().unwrap() == c(65u32))
    assert(1114111.0.try_to_char().unwrap() == c(0x10FFFFu32) && 1114112.0.try_to_char().is_none())
    assert(55295.0.try_to_char().is_some() && 55296.0.try_to_char().is_none())
    assert(57343.0.try_to_char().is_none() && 57344.0.try_to_char().is_some())
    assert((-1.0).try_to_char().is_none() && nan.try_to_char().is_none() && inf.try_to_char().is_none())
    assert({below:?}.try_to_f32().unwrap() == {:?}f32 && {end:?}.try_to_f32().is_none())
    assert((-{below:?}).try_to_f32().is_some() && (-{end:?}).try_to_f32().is_none())
    assert(inf.try_to_f32().is_some() && (-inf).try_to_f32().is_some() && nan.try_to_f32().is_some())
    assert(0.1.try_to_f32().unwrap() == 0.1f32 && 0.1f32.try_to_f64().unwrap() != 0.1 && 0.1.try_to_f64().unwrap() == 0.1)
    assert({}u128.try_to_f32().unwrap() == {:?}f32 && {whole}u128.try_to_f32().is_none())
    assert({whole}u128.try_to_f64().is_some() && (-1).try_to_f32().unwrap() == -1.0f32)
    assert(18014399583223809.try_to_f32().unwrap() == 18014400656965632.0f32)
    assert(255.9.try_to_u8().unwrap() == 255u8 && 256.0.try_to_u8().is_none() && (-1.0).try_to_u8().is_none())
    assert((-128.0).try_to_i8().unwrap() == -128i8 && 128.0.try_to_i8().is_none() && nan.try_to_i64().is_none())
    assert(9223372036854775808.0.try_to_i64().is_none() && 1.0e30f32.try_to_i128().is_some())
    assert({:?}f32.try_to_u128().is_some() && {end:?}.try_to_u128().is_some() && inf.try_to_u128().is_none())\n",
        f32::MAX, whole - 1, f32::MAX, f32::MAX,
    );
    out
}

#[test]
fn try_to_gives_none_for_what_does_not_fit_also_at_compile_time() {
    let dir = std::env::temp_dir().join(format!("pado_try_to_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.pa");
    let casts = try_casts();
    let src = format!("fn c(n: u32) -> char {{ n.try_to_char().unwrap() }}\nfn casts() {{\n{casts}}}\ncomptime {{ casts() }}\nfn main() {{ casts() }}\n");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("run").arg(&file).output().unwrap();
    assert!(out.status.success(), "{}\n{casts}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `x.wrapping_to_T()` and `x.truncated_to_T()` for all pairs of types, with what `as` of Rust gives. One
/// function for each type of `x`; its `k` is 0, which the optimizer must not know.
fn direct_casts() -> (String, Vec<&'static str>) {
    trait Text {
        fn text(self) -> String;
    }
    macro_rules! whole {
        ($($t:ident)*) => {$(impl Text for $t {
            fn text(self) -> String {
                // The smallest number has no literal: `-128` is `-` before 128.
                #[allow(unused_comparisons)]
                if self < 0 { format!("({}{t} - 1{t})", self + 1, t = stringify!($t)) } else { format!("{self}{}", stringify!($t)) }
            }
        })*};
    }
    macro_rules! float {
        ($($t:ident $big:literal)*) => {$(impl Text for $t {
            fn text(self) -> String {
                let inf = concat!("(", $big, stringify!($t), " * ", $big, stringify!($t), ")");
                if self.is_nan() {
                    format!("({inf} - {inf})")
                } else if self.is_infinite() {
                    format!("({}{inf})", if self < 0.0 { "-" } else { "" })
                } else {
                    format!("({self:?}{})", stringify!($t))
                }
            }
        })*};
    }
    whole!(i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize);
    float!(f32 "1.0e38" f64 "1.0e300");

    let mut out = String::new();
    // `$x` as Pado writes it, and as a number of Rust.
    macro_rules! to_all {
        ($text:expr, $x:expr, $($t:ident)*) => {
            out += &format!("    x = {}\n", $text);
            $(for kind in ["wrapping", "truncated"] {
                let (want, t) = ($x as $t, stringify!($t));
                #[allow(clippy::eq_op)]
                let same = if want != want { "r != r".into() } else { format!("r == {}", want.text()) };
                out += &format!("    {{\n        let r = x.{kind}_to_{t}()\n        assert({same})\n    }}\n");
            })*
        };
    }
    macro_rules! from {
        ($s:ident: $($x:expr),*) => {
            let s = stringify!($s);
            out += &format!("fn from_{s}(k: {s}) {{\n    var x = k\n");
            $(let x: $s = $x;
            to_all!(format!("{} + k", x.text()), x, i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64);)*
            out += "}\n";
        };
    }
    macro_rules! from_whole {
        ($($s:ident)*) => {$(from!($s: $s::MIN, $s::MAX, 100, $s::MAX / 3 * 2);)*};
    }
    from_whole!(i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize);
    from!(i64: -1, 0x1_2345_6789, 18014399583223809);
    out = out.replacen("fn from_i64(k", "fn from_i64_limits(k", 1);
    from!(f32: f32::NAN, f32::INFINITY, f32::NEG_INFINITY, f32::MAX, -2.9, 255.9, 256.0, 1e10, -1e10, 0.1);
    from!(f64: f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, f64::MIN, -0.9, -129.0, 999.0, 65536.5, 4294967296.0,
        9223372036854775808.0, -9223372036854775808.0, 18446744073709551616.0, 1.0e39, -1.0e39, 0.1);
    out += "fn from_char(k: u32) {\n    var x = 'a'\n";
    for n in [0u32, 0xE9, 0xD7FF, 0xE000, 0x10FFFF] {
        to_all!(format!("({n}u32 + k).try_to_char().unwrap()"), n, i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64);
    }
    out += "}\n";
    (out, vec!["i8", "i16", "i32", "i64", "i64_limits", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "char"])
}

#[test]
fn direct_conversions_are_the_same_at_compile_time() {
    let dir = std::env::temp_dir().join(format!("pado_direct_to_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("t.pa");
    let (fns, names) = direct_casts();
    let calls = |zero: &str| -> String {
        let ty = |n: &str| if n == "char" { "u32".into() } else { n.replace("_limits", "") };
        names.iter().map(|n| format!("    from_{n}({zero}.wrapping_to_{}())\n", ty(n))).collect()
    };
    let src = format!(
        "{fns}comptime {{\n{}}}\nfn main() {{\n    let zero = BlockingIo.new().args().len() / 1000\n{}
    // In lanes.
    let xs = [1.0e30f32, -1.0e30f32, 2.9f32, -2.9f32, 1.0e10f32, 7.0f32, 0.0f32, -1.0f32]
    var out = List[i32].filled(8usize, 0i32)
    vector for i in 0usize..8usize {{ out[i] = xs[i].wrapping_to_i32() }}
    assert(out[..] == [2147483647i32, -2147483647i32 - 1i32, 2i32, -2i32, 2147483647i32, 7i32, 0i32, -1i32][..])\n}}\n",
        calls("0"), calls("zero"),
    );
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("run").arg(&file).output().unwrap();
    let error: String = String::from_utf8_lossy(&out.stderr).chars().take(3000).collect();
    assert!(out.status.success(), "{}: {error}", file.display());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pado_run_blocking_io_stdin_and_println() {
    let tmp = std::env::temp_dir().join("pado_stage1_m9_stdin");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("echo.pa");
    std::fs::write(
        &pado_file,
        r#"
fn main() {
    let io = BlockingIo.new()
    let line = io.read_line().unwrap().unwrap()
    io.println(line.as_str())
}
"#,
    )
    .unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", pado_file.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn pado run");
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(b"ping_from_stdin\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "pado run failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "ping_from_stdin\n");
}

/// Every way to read goes on where the last one stopped, also in the middle of a block, and no byte is lost or read twice.
#[test]
fn blocks_of_stdin_mix_with_lines() {
    let tmp = std::env::temp_dir().join("pado_stdin_blocks");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("blocks.pa");
    std::fs::write(
        &pado_file,
        r#"
fn count[I: Io + Sync](io: I, workers: usize) -> (usize, usize) {
    var parts = List[(usize, usize)].filled(workers, (0usize, 0usize))
    par for(grain: 1) i in 0..parts.len() {
        var block = Bytes.new()
        var (lines, bytes) = (0usize, 0usize)
        while io.read_lines_into(&block).unwrap() {
            bytes += block.len()
            for b in block.as_slice() { if b == 10 { lines += 1 } }
        }
        assert(block.is_empty())
        parts[i] = (lines, bytes)
    }
    parts.iter().fold((0usize, 0usize), fn(a, b) => (a.0 + b.0, a.1 + b.1))
}

fn main() {
    let io = BlockingIo.new()
    assert(io.read_line().unwrap().unwrap().as_str() == "first")
    var few = List[u8].filled(3, 0)
    assert(io.read(few.as_slice_mut()[..0]).unwrap() == 0)
    assert(io.read(few.as_slice_mut()).unwrap() == 3)
    assert(few[..] == "sec".as_bytes())
    var block = Bytes.with_capacity(65536)
    assert(io.read_lines_into(&block).unwrap())
    assert(block.as_slice()[checked ..4] == "ond\n".as_bytes())
    assert(block.as_slice()[checked block.len() - 1] == 10)
    let (lines, bytes) = count(io, 4)
    var before = 0usize
    for b in block.as_slice() { if b == 10 { before += 1 } }
    io.println(f"{before + lines} {block.len() + bytes}")
    assert(io.read(few.as_slice_mut()).unwrap() == 0)
}
"#,
    )
    .unwrap();
    let exe = tmp.join("blocks.exe");
    let built = Command::new(env!("CARGO_BIN_EXE_pado")).args(["build", pado_file.to_str().unwrap(), "-o", exe.to_str().unwrap()]).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    // Short lines, one that is longer than a block, and a last one without its end.
    let mut rest = "ond\n".to_string();
    for i in 0..300_000 {
        rest += &format!("{i}\n");
        if i == 200_000 {
            rest += &"x".repeat(1_500_000);
        }
    }
    rest += "last";
    let input = tmp.join("in.txt");
    std::fs::write(&input, format!("first\r\nsec{rest}")).unwrap();
    let want = format!("{} {}\n", rest.matches('\n').count(), rest.len());

    let file = Command::new(&exe).stdin(std::fs::File::open(&input).unwrap()).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&file.stdout), want, "{}", String::from_utf8_lossy(&file.stderr));

    let mut child = Command::new(&exe).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut pipe = child.stdin.take().unwrap();
    for part in std::fs::read(&input).unwrap().chunks(70_001) {
        pipe.write_all(part).unwrap();
    }
    drop(pipe);
    let piped = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&piped.stdout), want, "{}", String::from_utf8_lossy(&piped.stderr));
}

#[test]
fn diagnostics_show_error_codes_hints_and_pado_explain() {
    // 1. Sema error carries stable code E0022 for non-indexable struct
    let src = "type Foo { x: i64 }\nfn main() { let f = Foo(x: 1)\n let _ = f[0] }\n";
    let err = support::check(src)
        .expect_err("should reject indexing Foo");
    assert_eq!(err.code, "E0022");
    assert!(err.hint.is_some());

    // 2. CLI build prints error code [E0008] and Help hint in ariadne output
    let tmp = std::env::temp_dir().join("pado_stage1_m9_diag");
    std::fs::create_dir_all(&tmp).unwrap();
    let bad_file = tmp.join("bad.pa");
    std::fs::write(&bad_file, "fn main() {\n    let x = 1\n    x = 2\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", bad_file.to_str().unwrap()])
        .output()
        .expect("run pado build");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("E0008"), "expected E0008 in stderr:\n{stderr}");
    assert!(stderr.contains("var"), "expected fix hint mentioning `var`:\n{stderr}");

    // 3. `pado explain E0011` prints title + example
    let exp = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["explain", "E0011"])
        .output()
        .expect("run pado explain");
    assert!(exp.status.success());
    let exp_out = String::from_utf8_lossy(&exp.stdout);
    assert!(exp_out.contains("E0011") && exp_out.contains("moved") && exp_out.contains("Example:"));

    // 4. `pado explain E9999` fails cleanly
    let bad_exp = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["explain", "E9999"])
        .output()
        .expect("run pado explain E9999");
    assert!(!bad_exp.status.success());
}

fn run_pado(name: &str, src: &str) -> String {
    let tmp = std::env::temp_dir().join(format!("pado_test_{name}"));
    std::fs::create_dir_all(&tmp).unwrap();
    let file = tmp.join(format!("{name}.pa"));
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", file.to_str().unwrap()])
        .output()
        .expect("run pado");
    assert!(
        out.status.success(),
        "pado run {name} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn part1_review_fixes() {
    // 1.1: unit pattern `()` in `match`
    let unit_pat = r#"
fn unit_ok() -> Result[(), i64] { Ok(()) }
fn main() {
    let n = match unit_ok() {
        Ok(()) => 7,
        Err(e) => e,
    }
    BlockingIo.new().println(f"{n}")
}
"#;
    assert_eq!(run_pado("part1_unit_pat", unit_pat), "7");

    // 1.3: `for (a, b) in xs.iter()` over `List[(String, i64)]` with `a` and `b` borrowed
    let iter_tuple = r#"
fn main() {
    var xs: List[(String, i64)] = List.new()
    xs.push(("ab".to_string(), 10))
    xs.push(("cde".to_string(), 20))
    var total = 0
    for (a, b) in xs.iter() {
        total += a.byte_len().wrapping_to_i64() + b
    }
    // `xs` is still usable because `a` and `b` were borrowed.
    BlockingIo.new().println(f"{total} {xs.len()}")
}
"#;
    assert_eq!(run_pado("part1_iter_tuple", iter_tuple), "35 2");

    // 1.4: f-string unclosed `{` help mentions `"` and putting the value in a `let`
    let tmp = std::env::temp_dir().join("pado_part1_fstr_diag");
    std::fs::create_dir_all(&tmp).unwrap();
    let bad_fstr = tmp.join("bad_fstr.pa");
    std::fs::write(&bad_fstr, "fn main() {\n    let s = f\"user {get(\"id\")}\"\n}\n").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build", bad_fstr.to_str().unwrap()])
        .output()
        .expect("run pado build");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("ends the f-string") && stderr.contains("let"), "unexpected stderr:\n{stderr}");

    // 1.5: custom `impl Io` without `wait_ctrl_c` compiles and returns `Err(IoError.Unsupported)`
    let custom_io = r#"
use std.time.Duration
use std.time.Instant
use std.net.SocketAddr
use std.net.TcpListener
use std.net.TcpStream

type DummyIo { t: Instant }
impl Io for DummyIo {
    fn print(self, s: Str) {}
    fn println(self, s: Str) {}
    fn eprint(self, s: Str) {}
    fn eprintln(self, s: Str) {}
    fn flush(self) {}
    fn write_file(self, path: Str, content: Str) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn read_file(self, path: Str) -> Result[String, IoError] { Err(IoError.Unsupported) }
    fn read_file_bytes(self, path: Str) -> Result[Bytes, IoError] { Err(IoError.Unsupported) }
    fn read_line(self) -> Result[Option[String], IoError] { Err(IoError.Unsupported) }
    fn read_line_into(self, inout line: String) -> Result[bool, IoError] { Err(IoError.Unsupported) }
    fn read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError] { Err(IoError.Unsupported) }
    fn read_all(self) -> Result[String, IoError] { Err(IoError.Unsupported) }
    fn read_all_bytes(self) -> Result[Bytes, IoError] { Err(IoError.Unsupported) }
    fn read(self, buf: SliceMut[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }
    fn read_lines_into(self, inout block: Bytes) -> Result[bool, IoError] { Err(IoError.Unsupported) }
    fn write_bytes(self, data: Slice[u8]) {}
    fn args(self) -> List[String] { List.new() }
    fn sleep(self, time: Duration) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn now(self) -> Instant { self.t }
    fn tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { Err(IoError.Unsupported) }
    fn tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError] { Err(IoError.Unsupported) }
    fn tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError] { Err(IoError.Unsupported) }
    fn tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError] { Err(IoError.Unsupported) }
    fn tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }
    fn tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }
    fn tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError] { Err(IoError.Unsupported) }
    fn tcp_close(self, move stream: TcpStream) -> Result[(), IoError] { Err(IoError.Unsupported) }
}
fn main() {
    let io = BlockingIo.new()
    let d = DummyIo(t: io.now())
    let ok = match d.wait_ctrl_c() { Err(IoError.Unsupported) => 1, _ => 0 }
    io.println(f"{ok}")
}
"#;
    assert_eq!(run_pado("part1_custom_io", custom_io), "1");

    // 1.9: `io.path_kind` on dir, file, and missing path
    let path_kind_src = r#"
use std.io.PathKind

fn main() {
    let io = BlockingIo.new()
    let dir = f"pado_path_kind_{io.random_seed()}".to_string()
    let file = f"{dir}/a.txt".to_string()
    let miss = f"{dir}/none.txt".to_string()
    io.create_dir(dir.as_str()).unwrap()
    io.write_file(file.as_str(), "hi").unwrap()
    assert(io.path_kind(dir.as_str()).unwrap() == PathKind.Dir)
    assert(io.path_kind(file.as_str()).unwrap() == PathKind.File)
    match io.path_kind(miss.as_str()) { Err(IoError.NotFound) => {}, _ => assert(false) }
    let _ = io.remove_file(file.as_str())
    let _ = io.remove_dir(dir.as_str())
    io.println("ok")
}
"#;
    assert_eq!(run_pado("part1_path_kind", path_kind_src), "ok");
}
