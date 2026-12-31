use std::path::PathBuf;
use std::process::Command;

#[path = "support/check.rs"]
mod support;

fn run_ks_with_args(name: &str, src: &str, extra_args: &[&str]) -> String {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_ffi_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    std::fs::write(&src_path, src).unwrap();

    let mut args = vec!["run", src_path.to_str().unwrap()];
    args.extend_from_slice(extra_args);
    let out = Command::new(ksc).args(&args).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn run_ks(name: &str, src: &str) -> String {
    run_ks_with_args(name, src, &[])
}

fn expect_err(name: &str, src: &str, code: &str) {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_ffi_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.ks");
    let exe_path = dir.join(if cfg!(windows) { "out.exe" } else { "out" });
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args(["build", src_path.to_str().unwrap(), "-o", exe_path.to_str().unwrap()])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !out.status.success(),
        "{name} unexpectedly succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(code),
        "{name}: expected error code `{code}`, got:\n{stderr}"
    );
}

#[test]
fn raw_pointers_and_unsafe_fn() {
    let out = run_ks(
        "raw_ptrs",
        r#"
unsafe fn swap_raw(a: *i64, b: *i64) {
    let tmp = a.read()
    a.write(b.read())
    b.write(tmp)
}

fn main() {
    let null_p: *i64 = Ptr[i64].null()
    assert(null_p.is_null())
    assert(null_p.addr() == 0usize)

    var x: i64 = 10
    var y: i64 = 25
    let px = ptr_of(&x)
    let py = ptr_of(&y)
    assert(!px.is_null())
    let roundtrip = Ptr[i64].from_addr(px.addr())
    assert(roundtrip.addr() == px.addr())

    unsafe {
        swap_raw(px, py)
    }
    let io = BlockingIo.new()
    io.println(f"{x}".to_string().as_str())
    io.println(f"{y}".to_string().as_str())

    var arr: Array[i32, 4] = [10i32, 20i32, 30i32, 40i32]
    let p0: *i32 = ptr_of(&arr).cast[i32]()
    let sum = unsafe {
        p0.offset(0isize).read() + p0.offset(2isize).read() + p0.offset(3isize).read()
    }
    io.println(f"{sum}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "25\n10\n80");
}

#[test]
fn libc_extern_c_and_cstring() {
    let out = run_ks(
        "libc_cstring",
        r#"
use std.ffi.CString
use std.ffi.cstr_to_string
extern "C" fn strlen(s: *u8) -> usize
extern "C" fn abs(x: i32) -> i32
extern "C" fn memcmp(a: *u8, b: *u8, n: usize) -> i32

fn main() {
    let cs = CString.from_str("hello world")
    let n = unsafe { strlen(cs.as_ptr()) }
    assert(n == 11usize)
    assert(cs.byte_len() == 11usize)

    let round = unsafe { cstr_to_string(cs.as_ptr()) }
    assert(round.as_str() == "hello world")

    let a = unsafe { abs(-42i32) }
    assert(a == 42i32)

    let s1 = "abcdef"
    let s2 = "abcxyz"
    let c1 = unsafe { memcmp(s1.as_ptr(), s2.as_ptr(), 3usize) }
    let c2 = unsafe { memcmp(s1.as_ptr(), s2.as_ptr(), 6usize) }
    assert(c1 == 0i32)
    assert(c2 < 0i32)
    let io = BlockingIo.new()
    io.println(f"{n}".to_string().as_str())
    io.println(f"{a}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "11\n42");
}

#[test]
fn c_callback_qsort() {
    let out = run_ks(
        "qsort_cb",
        r#"
extern "C" fn qsort(
    base: *u8,
    nmemb: usize,
    size: usize,
    compar: extern "C" fn(*u8, *u8) -> i32,
)

fn cmp_i32(a: *u8, b: *u8) -> i32 {
    let av = unsafe { a.cast[i32]().read() }
    let bv = unsafe { b.cast[i32]().read() }
    if av < bv {
        -1i32
    } else if av > bv {
        1i32
    } else {
        0i32
    }
}

fn main() {
    var xs = List[i32].new()
    xs.push(42i32)
    xs.push(7i32)
    xs.push(19i32)
    xs.push(-3i32)
    xs.push(100i32)
    unsafe {
        qsort(xs.as_ptr().cast[u8](), xs.len(), 4usize, cmp_i32)
    }
    let io = BlockingIo.new()
    for x in xs.iter() {
        io.println(f"{x}".to_string().as_str())
    }
}
"#,
    );
    assert_eq!(out.trim(), "-3\n7\n19\n42\n100");
}

/// The output of a program that is linked with a library made of `c_src`.
fn run_with_c(name: &str, c_src: &str, ks_src: &str) -> String {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let cc = std::env::var("KS_CC").unwrap_or_else(|_| "clang".to_string());
    let dir = std::env::temp_dir().join(format!("ks_s2_ffi_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let c_path = dir.join("helper.c");
    let obj_path = dir.join("helper.o");
    let lib_path = dir.join("libhelper.a");
    std::fs::write(&c_path, c_src).unwrap();

    let st_cc = Command::new(&cc)
        .args(["-c", "-O2", c_path.to_str().unwrap(), "-o", obj_path.to_str().unwrap()])
        .status()
        .expect("run clang -c");
    assert!(st_cc.success(), "clang -c helper.c failed");

    let ar = if cfg!(windows) { "llvm-ar" } else { "ar" };
    let st_ar = Command::new(ar)
        .args(["rcs", lib_path.to_str().unwrap(), obj_path.to_str().unwrap()])
        .status()
        .or_else(|_| {
            Command::new("ar")
                .args(["rcs", lib_path.to_str().unwrap(), obj_path.to_str().unwrap()])
                .status()
        })
        .expect("run ar rcs");
    assert!(st_ar.success(), "ar rcs libhelper.a failed");

    let ks_path = dir.join("main.ks");
    std::fs::write(&ks_path, ks_src).unwrap();

    let out = Command::new(ksc)
        .args([
            "run",
            ks_path.to_str().unwrap(),
            "-L",
            dir.to_str().unwrap(),
            "-l",
            "helper",
        ])
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

/// A C library that takes a pointer to a `@c` struct, and calls an `@export` function.
#[test]
fn c_struct_and_static_lib_export_roundtrip() {
    let c_src = r#"
#include <stdint.h>

typedef struct {
    int64_t x;
    int64_t y;
} CPoint;

extern int64_t ks_scale_sum(const CPoint* p, int64_t factor);

int64_t c_dot(const CPoint* a, const CPoint* b) {
    return a->x * b->x + a->y * b->y;
}

int64_t c_call_ks(const CPoint* p, int64_t factor) {
    return ks_scale_sum(p, factor) + 1;
}
"#;
    let ks_src = r#"
@c
type CPoint {
    x: i64,
    y: i64,
}

@export("ks_scale_sum")
fn scale_sum(p: *CPoint, factor: i64) -> i64 {
    let pt = unsafe { p.read() }
    (pt.x + pt.y) * factor
}

extern "C" fn c_dot(a: *CPoint, b: *CPoint) -> i64
extern "C" fn c_call_ks(p: *CPoint, factor: i64) -> i64

fn main() {
    var a = CPoint(x: 3, y: 4)
    var b = CPoint(x: 5, y: 6)
    let dot = unsafe { c_dot(ptr_of(&a), ptr_of(&b)) }
    let cb = unsafe { c_call_ks(ptr_of(&a), 10) }
    let io = BlockingIo.new()
    io.println(f"{dot}".to_string().as_str())
    io.println(f"{cb}".to_string().as_str())
}
"#;
    assert_eq!(run_with_c("clib", c_src, ks_src), "39\n71");
}

/// Numbers of 8 and 16 bits fill 32 bits in registers, and on macOS those that have no register lie close together.
#[test]
fn small_numbers_across_c() {
    let c_src = r#"
#include <stdbool.h>
#include <stdint.h>

int c_wide(int8_t a, uint8_t b, int16_t c, uint16_t d) { return a + 2 * b + 3 * c + 4 * d; }
int8_t c_sum(int8_t a, int8_t b) { return (int8_t)(a + b); }
bool c_not(bool a) { return !a; }

int64_t c_many(int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, int64_t f, int64_t g, int64_t h,
               int8_t i, int16_t j, bool k, int32_t l, uint8_t m, double n) {
    return a + b + c + d + e + f + g + h + i * 10 + j * 100 + k * 1000 + l * 10000 + m * 100000 + (int64_t)n;
}

extern int8_t ks_less(int8_t a);
extern bool ks_is_odd(uint16_t a);

int c_back(int a, int8_t (*f)(int8_t)) { return ks_less((int8_t)a) * 1000 + f((int8_t)a) * 10 + ks_is_odd((uint16_t)a); }
"#;
    let ks_src = r#"
extern "C" fn c_wide(a: i8, b: u8, c: i16, d: u16) -> i32
extern "C" fn c_sum(a: i8, b: i8) -> i8
extern "C" fn c_not(a: bool) -> bool
extern "C" fn c_many(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64, i: i8, j: i16, k: bool, l: i32, m: u8, n: f64) -> i64
extern "C" fn c_back(a: i32, f: extern "C" fn(i8) -> i8) -> i32

@export("ks_less")
fn less(a: i8) -> i8 { a.wrapping_sub(100i8) }

@export("ks_is_odd")
fn is_odd(a: u16) -> bool { a & 1u16 == 1u16 }

fn more(a: i8) -> i8 { a.wrapping_add(100i8) }

// The bits above the small number are not its sign, or zeros.
fn wide(n: i64) -> i32 {
    unsafe { c_wide(n.wrapping_to_i8(), n.wrapping_to_u8(), n.wrapping_to_i16(), n.wrapping_to_u16()) }
}

fn many(n: i64) -> i64 {
    unsafe { c_many(1, 2, 3, 4, 5, 6, 7, 8, n.wrapping_to_i8(), n.wrapping_to_i16(), n > 5, n.wrapping_to_i32(), n.wrapping_to_u8(), 0.5) }
}

fn main() {
    let io = BlockingIo.new()
    let n = 0x7654_3210_FEDC_FFFE + io.args().len().wrapping_to_i64() - 1
    let small = unsafe { c_sum(n.wrapping_to_i8(), 100i8) }
    let turned = unsafe { c_not(n > 5) }
    let back = unsafe { c_back(-100, more) }
    io.println(f"{wide(n)} {small} {turned} {back} {many(n & 0xFFFF)}")
}
"#;
    // -2 + 2 * 254 - 3 * 2 + 4 * 65534; 56 for `-100 - 100` in 8 bits, and 0 for `-100 + 100`.
    assert_eq!(run_with_c("small", c_src, ks_src), format!("{} 98 false 56000 {}", 262636, 36 - 20 - 200 + 1000 + 655340000 + 25400000));
}

/// The name that the code of the exported function `name` has: the compiler in KS gives it an alias.
fn inner_name<'a>(ir: &'a str, name: &'a str) -> &'a str {
    let line = ir.lines().find_map(|l| l.strip_prefix(&format!("@{name} = alias ptr, ptr @")));
    line.unwrap_or(name)
}

#[test]
fn noalias_ir_verification() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let dir = std::env::temp_dir().join(format!("ks_s2_noalias_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("kernel.ks");
    let exe_path = dir.join(if cfg!(windows) { "kernel.exe" } else { "kernel" });
    let ll_path: PathBuf = exe_path.with_extension("ll");

    let src = r#"
@c
type Pair {
    a: f64,
    b: f64,
}

type RawWrap {
    p: *f64,
    n: usize,
}

// Safe exclusive inout + let aggregate -> MUST get noalias.
fn safe_axpy(inout y: Array[f64, 64], x: Array[f64, 64], a: f64) {
    for i in 0..64 {
        y[i] = y[i] + a * x[i]
    }
}

// Raw pointer params -> MUST NOT get noalias.
unsafe fn raw_axpy(y: *f64, x: *f64, n: usize, a: f64) {
    var i: usize = 0usize
    while i < n {
        let yi = y.offset(i.wrapping_to_isize()).read()
        let xi = x.offset(i.wrapping_to_isize()).read()
        y.offset(i.wrapping_to_isize()).write(yi + a * xi)
        i += 1usize
    }
}

// Aggregate containing `*T` -> MUST NOT get noalias.
fn touch_wrap(inout w: RawWrap) {
    unsafe {
        if !w.p.is_null() {
            w.p.write(1.0)
        }
    }
}

// @export C-ABI function -> MUST NOT get noalias.
@export("ks_exported_add")
fn exported_add(a: *Pair, b: *Pair) -> f64 {
    let pa = unsafe { a.read() }
    let pb = unsafe { b.read() }
    pa.a + pb.b
}

fn main() {
    var y: Array[f64, 64] = Array.filled(1.0)
    let x: Array[f64, 64] = Array.filled(2.0)
    safe_axpy(&y, x, 3.0)
    var z: f64 = 0.0
    var w = RawWrap(p: ptr_of(&z), n: 1usize)
    touch_wrap(&w)
    unsafe {
        raw_axpy(ptr_of(&z), ptr_of(&z), 1usize, 2.0)
    }
    BlockingIo.new().println(f"{y[0] + z:.1}".to_string().as_str())
}
"#;
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(ksc)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
            "--emit-llvm",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "noalias build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir = std::fs::read_to_string(&ll_path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    // Check `@export` function has external linkage and NO `noalias`.
    let exported_line = ir
        .lines()
        .find(|l| l.contains(&format!("@{}(", inner_name(&ir, "ks_exported_add"))))
        .expect("ks_exported_add missing in IR");
    assert!(
        !exported_line.contains("noalias"),
        "@export function must never have noalias: {exported_line}"
    );
    assert!(
        !exported_line.contains("define private") || inner_name(&ir, "ks_exported_add") != "ks_exported_add",
        "@export function must have external linkage: {exported_line}"
    );

    // Check safe_axpy (if not inlined, or check noalias is absent on any remaining raw/wrap/export defs).
    for line in ir.lines() {
        if line.contains("@raw_axpy(") || line.contains("@touch_wrap(") {
            assert!(
                !line.contains("noalias"),
                "unsafe/raw-pointer function must not have noalias: {line}"
            );
        }
    }
    // Confirm safe_axpy was fully optimized/inlined into main or carries noalias on its params.
    if let Some(safe_line) = ir.lines().find(|l| l.contains("@safe_axpy(")) {
        assert!(
            safe_line.contains("noalias"),
            "safe_axpy must carry noalias: {safe_line}"
        );
    }
}

#[test]
fn rejection_unsafe_outside_block() {
    expect_err(
        "unsafe_fn_outside",
        r#"
unsafe fn danger() -> i64 { 1 }
fn main() { let _ = danger() }
"#,
        "E0031",
    );
    expect_err(
        "extern_outside",
        r#"
extern "C" fn abs(x: i32) -> i32
fn main() { let _ = abs(-1i32) }
"#,
        "E0031",
    );
    expect_err(
        "ptr_read_outside",
        r#"
fn main() {
    var x: i64 = 5
    let p = ptr_of(&x)
    let _ = p.read()
}
"#,
        "E0031",
    );
    expect_err(
        "ptr_write_outside",
        r#"
fn main() {
    var x: i64 = 5
    let p = ptr_of(&x)
    p.write(6)
}
"#,
        "E0031",
    );
    expect_err(
        "ptr_offset_outside",
        r#"
fn main() {
    var x: i64 = 5
    let p = ptr_of(&x)
    let _ = p.offset(1isize)
}
"#,
        "E0031",
    );
}

#[test]
fn rejection_ffi_invalid_types_and_callbacks() {
    expect_err(
        "extern_str",
        r#"
extern "C" fn bad(s: Str)
fn main() {}
"#,
        "E0032",
    );
    expect_err(
        "extern_slice",
        r#"
extern "C" fn bad(s: Slice[u8])
fn main() {}
"#,
        "E0032",
    );
    expect_err(
        "extern_non_c_struct",
        r#"
type Plain { x: i64 }
extern "C" fn bad(p: Plain)
fn main() {}
"#,
        "E0032",
    );
    expect_err(
        "closure_as_c_callback",
        r#"
extern "C" fn qsort(base: *u8, nmemb: usize, size: usize, compar: extern "C" fn(*u8, *u8) -> i32)
fn main() {
    let k: i32 = 1i32
    var x: i32 = 0i32
    unsafe {
        qsort(ptr_of(&x).cast[u8](), 1usize, 4usize, fn(a: *u8, b: *u8) -> i32 { k })
    }
}
"#,
        "E0032",
    );
    expect_err(
        "extern_by_val_c_struct_param",
        r#"
@c
type Pt { x: i64, y: i64 }
extern "C" fn bad(p: Pt)
fn main() {}
"#,
        "E0032",
    );
    expect_err(
        "export_by_val_c_struct_ret",
        r#"
@c
type Pt { x: i64, y: i64 }
@export("bad_ret")
fn bad() -> Pt { Pt(x: 1, y: 2) }
fn main() {}
"#,
        "E0032",
    );
}

#[test]
fn extern_declaration_mismatch_and_identical_duplicate() {
    // Runtime symbol mismatch (`clock` is declared internally as `() -> i64`).
    expect_err(
        "extern_clock_i32_mismatch",
        r#"
extern "C" fn clock() -> i32
fn main() {}
"#,
        "E0038",
    );
    // Runtime symbol mismatch (`strlen` is declared internally as `(ptr) -> i64`).
    expect_err(
        "extern_strlen_i32_mismatch",
        r#"
extern "C" fn strlen(s: *u8) -> i32
fn main() {}
"#,
        "E0038",
    );
    // Runtime variadic symbol mismatch (`printf`).
    expect_err(
        "extern_printf_variadic_mismatch",
        r#"
extern "C" fn printf(fmt: *u8) -> i32
fn main() {}
"#,
        "E0038",
    );
    // Conflicting duplicate user extern declarations.
    expect_err(
        "extern_user_conflict",
        r#"
extern "C" fn my_c_sym(x: i32) -> i32
extern "C" fn my_c_sym(x: i64) -> i32
fn main() {}
"#,
        "E0038",
    );

    // Runtime symbol mismatch (`fflush` is declared internally as `(*u8) -> i32`).
    expect_err(
        "extern_fflush_mismatch",
        r#"
extern "C" fn fflush() -> i32
fn main() {}
"#,
        "E0038",
    );

    // Identical duplicate extern declarations and runtime-matching `clock() -> i64` / `fflush(*u8) -> i32` are accepted.
    let ok_src = r#"
extern "C" fn clock() -> i64
extern "C" fn fflush(stream: *u8) -> i32
extern "C" fn my_c_sym(x: i32) -> i32
extern "C" fn my_c_sym(x: i32) -> i32
fn main() {}
"#;
    support::check(ok_src).expect("identical duplicate and runtime-matching extern should pass");
}

/// A library that is only looked for at run time: one of the system, functions with 1 and with 12 parameters, and what is not there.
#[test]
fn a_library_is_found_when_the_program_runs() {
    let src = r#"
use std.ffi.Library
use std.ffi.call_address
fn digits(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64, i: i64, j: i64, k: i64, l: i64) -> i64 {
    var n = 0
    for x in [a, b, c, d, e, f, g, h, i, j, k, l][..] { n = n * 16 + x }
    n
}
fn main() {
    let io = BlockingIo.new()
    unsafe {
        let math = Library.open("LIBRARY").unwrap()
        let abs = math.find("abs").unwrap()
        let minus = (-7i32).to_i64().wrapping_to_usize()
        assert(call_address(abs, [minus, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).wrapping_to_i32() == 7)
        var own: extern "C" fn(i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64) -> i64 = digits
        assert(call_address(ptr_of(&own).cast[usize]().read(), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]) == 0x1234_5678_9ABC)
        assert(math.find("no_such_function").is_none())
        assert(Library.open("no-such-library.xyz").is_none() && Library.open("a\0b").is_none())
    }
    io.println("ok")
}
"#;
    let src = src.replace("LIBRARY", if cfg!(windows) { "msvcrt.dll" } else { "libc.so.6" });
    assert_eq!(run_ks("library", &src).trim(), "ok");
}
