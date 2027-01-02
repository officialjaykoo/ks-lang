use std::path::PathBuf;
use std::process::Command;

#[path = "support/check.rs"]
mod support;

fn run_pado_with_args(name: &str, src: &str, extra_args: &[&str]) -> String {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_ffi_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let mut args = vec!["run", src_path.to_str().unwrap()];
    args.extend_from_slice(extra_args);
    let out = Command::new(pado).args(&args).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn run_pado(name: &str, src: &str) -> String {
    run_pado_with_args(name, src, &[])
}

fn expect_err(name: &str, src: &str, code: &str) {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_ffi_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "out.exe" } else { "out" });
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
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
    let out = run_pado(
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
    let out = run_pado(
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
    let out = run_pado(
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
fn run_with_c(name: &str, c_src: &str, pado_src: &str) -> String {
    let pado = env!("CARGO_BIN_EXE_pado");
    let cc = std::env::var("PADO_CC").unwrap_or_else(|_| "clang".to_string());
    let dir = std::env::temp_dir().join(format!("pado_s2_ffi_{name}_{}", std::process::id()));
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

    let pado_path = dir.join("main.pa");
    std::fs::write(&pado_path, pado_src).unwrap();

    let out = Command::new(pado)
        .args([
            "run",
            pado_path.to_str().unwrap(),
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

extern int64_t pado_scale_sum(const CPoint* p, int64_t factor);

int64_t c_dot(const CPoint* a, const CPoint* b) {
    return a->x * b->x + a->y * b->y;
}

int64_t c_call_pado(const CPoint* p, int64_t factor) {
    return pado_scale_sum(p, factor) + 1;
}
"#;
    let pado_src = r#"
@c
type CPoint {
    x: i64,
    y: i64,
}

@export("pado_scale_sum")
fn scale_sum(p: *CPoint, factor: i64) -> i64 {
    let pt = unsafe { p.read() }
    (pt.x + pt.y) * factor
}

extern "C" fn c_dot(a: *CPoint, b: *CPoint) -> i64
extern "C" fn c_call_pado(p: *CPoint, factor: i64) -> i64

fn main() {
    var a = CPoint(x: 3, y: 4)
    var b = CPoint(x: 5, y: 6)
    let dot = unsafe { c_dot(ptr_of(&a), ptr_of(&b)) }
    let cb = unsafe { c_call_pado(ptr_of(&a), 10) }
    let io = BlockingIo.new()
    io.println(f"{dot}".to_string().as_str())
    io.println(f"{cb}".to_string().as_str())
}
"#;
    assert_eq!(run_with_c("clib", c_src, pado_src), "39\n71");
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

extern int8_t pado_less(int8_t a);
extern bool pado_is_odd(uint16_t a);

int c_back(int a, int8_t (*f)(int8_t)) { return pado_less((int8_t)a) * 1000 + f((int8_t)a) * 10 + pado_is_odd((uint16_t)a); }
"#;
    let pado_src = r#"
extern "C" fn c_wide(a: i8, b: u8, c: i16, d: u16) -> i32
extern "C" fn c_sum(a: i8, b: i8) -> i8
extern "C" fn c_not(a: bool) -> bool
extern "C" fn c_many(a: i64, b: i64, c: i64, d: i64, e: i64, f: i64, g: i64, h: i64, i: i8, j: i16, k: bool, l: i32, m: u8, n: f64) -> i64
extern "C" fn c_back(a: i32, f: extern "C" fn(i8) -> i8) -> i32

@export("pado_less")
fn less(a: i8) -> i8 { a.wrapping_sub(100i8) }

@export("pado_is_odd")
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
    assert_eq!(run_with_c("small", c_src, pado_src), format!("{} 98 false 56000 {}", 262636, 36 - 20 - 200 + 1000 + 655340000 + 25400000));
}

/// The name that the code of the exported function `name` has: the compiler in Pado gives it an alias.
fn inner_name<'a>(ir: &'a str, name: &'a str) -> &'a str {
    let line = ir.lines().find_map(|l| l.strip_prefix(&format!("@{name} = alias ptr, ptr @")));
    line.unwrap_or(name)
}

#[test]
fn noalias_ir_verification() {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_noalias_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("kernel.pa");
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
@export("pado_exported_add")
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

    let out = Command::new(pado)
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
        .find(|l| l.contains(&format!("@{}(", inner_name(&ir, "pado_exported_add"))))
        .expect("pado_exported_add missing in IR");
    assert!(
        !exported_line.contains("noalias"),
        "@export function must never have noalias: {exported_line}"
    );
    assert!(
        !exported_line.contains("define private") || inner_name(&ir, "pado_exported_add") != "pado_exported_add",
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
        "extern_by_val_non_c_struct_param",
        r#"
type Pt { x: i64, y: i64 }
extern "C" fn bad(p: Pt)
fn main() {}
"#,
        "E0032",
    );
    expect_err(
        "export_by_val_non_c_struct_ret",
        r#"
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
    assert_eq!(run_pado("library", &src).trim(), "ok");
}

/// Part 1 C interop: variadics with default promotions, @c structs by value (1..24 B, ints/floats/mixed)
/// across extern/callback/@export against real C, @union, extern "C" let, extern "C" fn calls, Option[*T]/Option[CFn].
#[test]
fn part1_c_abi_full_with_real_c() {
    let dir = std::env::temp_dir().join(format!("pado_p1_cabi_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let c_src = r#"
#include <stdint.h>
#include <stddef.h>

typedef struct { uint8_t a; } S1;
typedef struct { uint8_t a; uint8_t b; uint8_t c; } S3;
typedef struct { int32_t a; } S4;
typedef struct { float a; float b; } S8F;
typedef struct { int32_t a; float b; } S8M;
typedef struct { float a; float b; float c; } S12F;
typedef struct { int64_t a; double b; } S16M;
typedef struct { int64_t a; int64_t b; int32_t c; } S24;
typedef union { int32_t i; float f; } U4;

typedef struct {
    int32_t *p;
    int32_t (*cb)(int32_t);
} OptBox;

int32_t c_global_num = 12345;

S1 c_s1(S1 v) { S1 r = { (uint8_t)(v.a + 1) }; return r; }
S3 c_s3(S3 v) { S3 r = { (uint8_t)(v.a + 1), (uint8_t)(v.b + 2), (uint8_t)(v.c + 3) }; return r; }
S4 c_s4(S4 v) { S4 r = { v.a * 3 }; return r; }
S8F c_s8f(S8F v) { S8F r = { v.a + 1.5f, v.b * 2.0f }; return r; }
S8M c_s8m(S8M v) { S8M r = { v.a + 10, v.b + 0.25f }; return r; }
S12F c_s12f(S12F v) { S12F r = { v.a + 1.0f, v.b + 2.0f, v.c + 3.0f }; return r; }
S16M c_s16m(S16M v) { S16M r = { v.a + 100, v.b + 2.5 }; return r; }
S24 c_s24(S24 v) { S24 r = { v.a + 1, v.b + 2, v.c + 3 }; return r; }
U4 c_u4(U4 v) { U4 r; r.i = v.i + 1; return r; }

int32_t c_opt_ptr(int32_t *p) { return p ? (*p + 1) : -1; }
int32_t *c_ret_opt(int32_t *p, int32_t want_null) { return want_null ? NULL : p; }
int32_t c_opt_box(OptBox b) {
    int32_t s = b.p ? *b.p : -10;
    int32_t t = b.cb ? b.cb(5) : -20;
    return s + t;
}

typedef S16M (*cb_s16m_t)(S16M);
typedef S24 (*cb_s24_t)(S24);
S16M c_call_cb16(cb_s16m_t cb, S16M v) { return cb(v); }
S24 c_call_cb24(cb_s24_t cb, S24 v) { return cb(v); }

extern S16M pado_exp_s16m(S16M v);
extern S24 pado_exp_s24(S24 v);
int64_t c_test_exports(void) {
    S16M a = { 7, 3.5 };
    S16M ra = pado_exp_s16m(a);
    S24 b = { 10, 20, 30 };
    S24 rb = pado_exp_s24(b);
    return ra.a + (int64_t)(ra.b * 2.0) + rb.a + rb.b + rb.c;
}
"#;
    let c_path = dir.join("helper.c");
    let obj_path = dir.join("helper.o");
    let lib_path = dir.join("libhelper.a");
    std::fs::write(&c_path, c_src).unwrap();

    let cc = Command::new("clang")
        .args(["-O2", "-c", c_path.to_str().unwrap(), "-o", obj_path.to_str().unwrap()])
        .output()
        .expect("clang -c");
    assert!(cc.status.success(), "clang failed: {}", String::from_utf8_lossy(&cc.stderr));
    let ar = Command::new("llvm-ar")
        .args(["rcs", lib_path.to_str().unwrap(), obj_path.to_str().unwrap()])
        .output()
        .expect("llvm-ar");
    assert!(ar.status.success(), "llvm-ar failed: {}", String::from_utf8_lossy(&ar.stderr));

    let pado_src = r#"
@c
@derive(Copy)
type S1 { a: u8 }
@c
@derive(Copy)
type S3 { a: u8, b: u8, c: u8 }
@c
@derive(Copy)
type S4 { a: i32 }
@c
@derive(Copy)
type S8F { a: f32, b: f32 }
@c
@derive(Copy)
type S8M { a: i32, b: f32 }
@c
@derive(Copy)
type S12F { a: f32, b: f32, c: f32 }
@c
@derive(Copy)
type S16M { a: i64, b: f64 }
@c
@derive(Copy)
type S24 { a: i64, b: i64, c: i32 }

@c
@union
@derive(Copy)
type U4 { i: i32, f: f32 }

@c
@derive(Copy)
type OptBox {
    p: Option[*i32],
    cb: Option[extern "C" fn(i32) -> i32],
}

extern "C" let c_global_num: i32
extern "C" fn snprintf(buf: *u8, n: usize, fmt: *u8, ...) -> i32
extern "C" fn c_s1(v: S1) -> S1
extern "C" fn c_s3(v: S3) -> S3
extern "C" fn c_s4(v: S4) -> S4
extern "C" fn c_s8f(v: S8F) -> S8F
extern "C" fn c_s8m(v: S8M) -> S8M
extern "C" fn c_s12f(v: S12F) -> S12F
extern "C" fn c_s16m(v: S16M) -> S16M
extern "C" fn c_s24(v: S24) -> S24
extern "C" fn c_u4(v: U4) -> U4
extern "C" fn c_opt_ptr(p: Option[*i32]) -> i32
extern "C" fn c_ret_opt(p: Option[*i32], want_null: i32) -> Option[*i32]
extern "C" fn c_opt_box(b: OptBox) -> i32
extern "C" fn c_call_cb16(cb: extern "C" fn(S16M) -> S16M, v: S16M) -> S16M
extern "C" fn c_call_cb24(cb: extern "C" fn(S24) -> S24, v: S24) -> S24
extern "C" fn c_test_exports() -> i64

fn add_ten(x: i32) -> i32 { x + 10 }

@export("pado_exp_s16m")
fn exp_s16m(v: S16M) -> S16M { S16M(a: v.a * 2, b: v.b + 1.0) }

@export("pado_exp_s24")
fn exp_s24(v: S24) -> S24 { S24(a: v.a + 1, b: v.b + 2, c: v.c + 3) }

fn cb16(v: S16M) -> S16M { S16M(a: v.a + 5, b: v.b * 2.0) }
fn cb24(v: S24) -> S24 { S24(a: v.a * 2, b: v.b * 3, c: v.c * 4) }

fn main() {
    var a_opt: Array[Option[*i32], 2] = [None, None]
    assert(ptr_of(&a_opt[1]).addr() - ptr_of(&a_opt[0]).addr() == 8)
    var a_cfn: Array[Option[extern "C" fn(i32) -> i32], 2] = [None, None]
    assert(ptr_of(&a_cfn[1]).addr() - ptr_of(&a_cfn[0]).addr() == 8)
    var a_u4: Array[U4, 2] = [U4(i: 0), U4(i: 0)]
    assert(ptr_of(&a_u4[1]).addr() - ptr_of(&a_u4[0]).addr() == 4)

    unsafe {
        // 1. Variadic with C default argument promotions (i8, u16, f32).
        var buf: Array[u8, 64] = Array.filled(0)
        let n = snprintf(ptr_of(&buf[0]), 64usize, "%d %u %.1f\0".as_bytes().as_ptr(), -5i8, 42u16, 2.5f32)
        assert(n == 9)
        let s = Str.from_utf8_unchecked(buf[checked ..n.wrapping_to_usize()])
        assert(s == "-5 42 2.5")

        // 2. @c structs by value (1..24 bytes).
        assert(c_s1(S1(a: 10)).a == 11)
        let r3 = c_s3(S3(a: 1, b: 2, c: 3))
        assert(r3.a == 2 && r3.b == 4 && r3.c == 6)
        assert(c_s4(S4(a: 7)).a == 21)
        let r8f = c_s8f(S8F(a: 2.0, b: 3.0))
        assert(r8f.a == 3.5 && r8f.b == 6.0)
        let r8m = c_s8m(S8M(a: 5, b: 1.5))
        assert(r8m.a == 15 && r8m.b == 1.75)
        let r12 = c_s12f(S12F(a: 1.0, b: 2.0, c: 3.0))
        assert(r12.a == 2.0 && r12.b == 4.0 && r12.c == 6.0)
        let r16 = c_s16m(S16M(a: 20, b: 1.5))
        assert(r16.a == 120 && r16.b == 4.0)
        let r24 = c_s24(S24(a: 10, b: 20, c: 30))
        assert(r24.a == 11 && r24.b == 22 && r24.c == 33)

        // 3. @union by value and field access.
        var u = U4(i: 41)
        let ur = c_u4(u)
        assert(ur.i == 42)
        u.i = 99
        assert(u.i == 99)

        // 4. extern "C" let global.
        assert(c_global_num == 12345)

        // 5. Calling extern "C" fn value directly in unsafe.
        let fp: extern "C" fn(S16M) -> S16M = cb16
        let rfp = fp(S16M(a: 3, b: 4.0))
        assert(rfp.a == 8 && rfp.b == 8.0)

        // 6. Option[*T] and Option[extern "C" fn(..)] in C signatures and @c structs.
        var x = 70i32
        assert(c_opt_ptr(None) == -1)
        assert(c_opt_ptr(Some(ptr_of(&x))) == 71)
        assert(c_ret_opt(Some(ptr_of(&x)), 1).is_none())
        let got_p = c_ret_opt(Some(ptr_of(&x)), 0).unwrap()
        assert(got_p.read() == 70)
        assert(c_opt_box(OptBox(p: None, cb: None)) == -30)
        assert(c_opt_box(OptBox(p: Some(ptr_of(&x)), cb: Some(add_ten))) == 85)

        // 7. Callbacks and @export with structs by value.
        let rc16 = c_call_cb16(cb16, S16M(a: 10, b: 2.5))
        assert(rc16.a == 15 && rc16.b == 5.0)
        let rc24 = c_call_cb24(cb24, S24(a: 2, b: 3, c: 4))
        assert(rc24.a == 4 && rc24.b == 9 && rc24.c == 16)
        assert(c_test_exports() == 14 + 9 + 11 + 22 + 33)
    }
    BlockingIo.new().println("part1-ok")
}
"#;
    let pado_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&pado_path, pado_src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let build = Command::new(pado)
        .args([
            "build",
            pado_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
            "-L",
            dir.to_str().unwrap(),
            "-l",
            "helper",
        ])
        .output()
        .expect("pado build part1");
    assert!(
        build.status.success(),
        "pado build failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run part1");
    assert!(run.status.success(), "part1 failed: {}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "part1-ok");
    let _ = std::fs::remove_dir_all(&dir);

    // Negative checks: union read without unsafe, global without unsafe, CFnType call without unsafe, @union without @c.
    expect_err("union_read_safe", "@c\n@union\ntype U { a: i32, b: f32 }\nfn main() {\n    let u = U(a: 1)\n    let _ = u.a\n}\n", "E0031");
    expect_err("union_no_c", "@union\ntype U { a: i32, b: f32 }\nfn main() {}\n", "E0032");
    expect_err("global_safe", "extern \"C\" let g: i32\nfn main() { let _ = g }\n", "E0031");
    expect_err("cfn_call_safe", "fn f(x: i32) -> i32 { x }\nfn main() { let p: extern \"C\" fn(i32) -> i32 = f\n let _ = p(1) }\n", "E0031");
}

/// Extended real-C ABI stress test (Batch A):
/// - 1..11 mixed scalar/struct args (including SysV register exhaustion + sret)
/// - mixed-type unions (float/double/int/double) returned from Pado wrapper & C
/// - arrays & nested structs
/// - 9..16 byte returns from callbacks with multiple parameters
/// - C mutating its own by-value copy
/// - `@export("kk") fn kk` with `-g` and `--emit-llvm`
#[test]
fn c_abi_edge_cases_with_real_c() {
    let dir = std::env::temp_dir().join(format!("pado_c_abi_edges_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let c_src = r#"
#include <stdint.h>

typedef struct { int64_t a; int64_t b; } S16;
typedef struct { float a; float b; float c; } S12F;
typedef struct { int32_t x; int32_t y; } Inner;
typedef struct { Inner in; float arr[2]; int32_t tag; } Nested;
typedef struct { int64_t a; int64_t b; int64_t c; } S24;
typedef union { float f; double d; int32_t i; double d2; } MixedU;

// 11 mixed args: tests SysV 6-int/8-SSE register boundary (S16 spills cleanly to byval, later scalars use remaining regs).
S24 c_mix11(
    int64_t a1, int64_t a2, int64_t a3, int64_t a4,
    S16 s5,
    int64_t a6,
    double f1, double f2, double f3,
    S12F s10,
    Nested n11
) {
    // Mutate local copies to ensure Pado caller's originals are unaffected.
    s5.a += 1000;
    n11.in.x += 2000;
    S24 r;
    r.a = a1 + a2 + a3 + a4 + (s5.a - 1000) + s5.b + a6;
    r.b = (int64_t)(f1 + f2 + f3 + s10.a + s10.b + s10.c);
    r.c = (n11.in.x - 2000) + n11.in.y + (int64_t)(n11.arr[0] + n11.arr[1]) + n11.tag;
    return r;
}

MixedU c_roundtrip_union(MixedU u, MixedU (*cb)(int32_t, int32_t, MixedU)) {
    MixedU r = cb(10, 20, u);
    return r;
}

S16 c_call_cb16(S16 (*cb)(int32_t, S16, int32_t), S16 v) {
    return cb(3, v, 7);
}

S12F c_call_cb12(S12F (*cb)(int32_t, int32_t, S12F), S12F v) {
    return cb(1, 2, v);
}

extern S16 kk(S16 x);

int64_t c_call_kk(void) {
    S16 in = { 11, 22 };
    S16 out = kk(in);
    return out.a * 100 + out.b;
}
"#;
    let c_path = dir.join("edges.c");
    let obj_path = dir.join("edges.o");
    let lib_path = dir.join("libedges.a");
    std::fs::write(&c_path, c_src).unwrap();

    let cc = std::env::var("PADO_CC").unwrap_or_else(|_| "clang".to_string());
    let st_cc = Command::new(&cc)
        .args(["-c", "-O2", c_path.to_str().unwrap(), "-o", obj_path.to_str().unwrap()])
        .status()
        .expect("run clang -c");
    assert!(st_cc.success(), "clang -c edges.c failed");
    let ar = if cfg!(windows) { "llvm-ar" } else { "ar" };
    let st_ar = Command::new(ar)
        .args(["rcs", lib_path.to_str().unwrap(), obj_path.to_str().unwrap()])
        .status()
        .or_else(|_| Command::new("ar").args(["rcs", lib_path.to_str().unwrap(), obj_path.to_str().unwrap()]).status())
        .expect("run ar");
    assert!(st_ar.success(), "ar rcs libedges.a failed");

    let pado_src = r#"
@c type S16 { a: i64, b: i64 }
@c type S12F { a: f32, b: f32, c: f32 }
@c type Inner { x: i32, y: i32 }
@c type Nested { inner: Inner, arr: Array[f32, 2], tag: i32 }
@c type S24 { a: i64, b: i64, c: i64 }
@c @union type MixedU { f: f32, d: f64, i: i32, d2: f64 }

extern "C" fn c_mix11(
    a1: i64, a2: i64, a3: i64, a4: i64,
    s5: S16, a6: i64,
    f1: f64, f2: f64, f3: f64,
    s10: S12F, n11: Nested
) -> S24

extern "C" fn c_roundtrip_union(u: MixedU, cb: extern "C" fn(i32, i32, MixedU) -> MixedU) -> MixedU
extern "C" fn c_call_cb16(cb: extern "C" fn(i32, S16, i32) -> S16, v: S16) -> S16
extern "C" fn c_call_cb12(cb: extern "C" fn(i32, i32, S12F) -> S12F, v: S12F) -> S12F
extern "C" fn c_call_kk() -> i64

fn cb_union(a: i32, b: i32, u: MixedU) -> MixedU {
    let d = unsafe { u.d }
    MixedU(d: d + (a + b).to_f64())
}

fn cb16(a: i32, s: S16, b: i32) -> S16 {
    S16(a: s.a + a.to_i64(), b: s.b + b.to_i64())
}

fn cb12(a: i32, b: i32, s: S12F) -> S12F {
    S12F(a: s.a + a.to_f32(), b: s.b + b.to_f32(), c: s.c + 5.0f32)
}

@export("kk")
pub fn kk(x: S16) -> S16 {
    S16(a: x.a + 1, b: x.b + 2)
}

fn main() {
    let s5 = S16(a: 50, b: 60)
    let n11 = Nested(inner: Inner(x: 7, y: 8), arr: [1.0f32, 2.0f32], tag: 9)
    let r = unsafe { c_mix11(1, 2, 3, 4, s5, 5, 1.0, 2.0, 3.0, S12F(a: 4.0f32, b: 5.0f32, c: 6.0f32), n11) }
    assert(r.a == 1 + 2 + 3 + 4 + 50 + 60 + 5)
    assert(r.b == 21)
    assert(r.c == 7 + 8 + 3 + 9)
    // Caller's copies must be unchanged after C mutated its by-value copies.
    assert(s5.a == 50 && n11.inner.x == 7)

    // Mixed union roundtrip through C and Pado callback.
    let u_out = unsafe { c_roundtrip_union(MixedU(d: 3.5), cb_union) }
    assert(unsafe { u_out.d } == 33.5)

    // 16-byte and 12-byte returns from multi-param callbacks.
    let r16 = unsafe { c_call_cb16(cb16, S16(a: 100, b: 200)) }
    assert(r16.a == 103 && r16.b == 207)
    let r12 = unsafe { c_call_cb12(cb12, S12F(a: 10.0f32, b: 20.0f32, c: 30.0f32)) }
    assert(r12.a == 11.0f32 && r12.b == 22.0f32 && r12.c == 35.0f32)

    // @export("kk") fn kk
    assert(unsafe { c_call_kk() } == 1224)
    BlockingIo.new().println("edges-ok")
}
"#;
    let pado_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&pado_path, pado_src).unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    // Build with `-g` AND `--emit-llvm` to exercise item 6 (`@export("kk") fn kk` symbol clash).
    let build = Command::new(pado)
        .args([
            "build",
            "-g",
            "--emit-llvm",
            pado_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
            "-L",
            dir.to_str().unwrap(),
            "-l",
            "edges",
        ])
        .output()
        .expect("pado build edges");
    assert!(
        build.status.success(),
        "pado build edges failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe_path).output().expect("run edges");
    assert!(run.status.success(), "edges failed: {}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "edges-ok");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Batch D: writing and `ptr_of(&...)` on `extern "C" let` globals (scalar, struct field, array element),
/// and runtime stop when `Option.Some` receives a null pointer (while C null returns remain `None`).
#[test]
fn extern_global_write_and_option_some_null() {
    let c_src = r#"
#include <stdint.h>
typedef struct { int32_t a; int64_t b; } GPair;
int32_t g_scalar = 10;
GPair g_pair = { 1, 2 };
int32_t g_arr[4] = { 10, 20, 30, 40 };

int64_t c_check_globals(int32_t *ps, int64_t *pb, int32_t *pa) {
    if (ps != &g_scalar || pb != &g_pair.b || pa != &g_arr[2]) return -1;
    return (int64_t)g_scalar + (int64_t)g_pair.a + g_pair.b + (int64_t)g_arr[2];
}
"#;
    let pado_src = r#"
@c type GPair { a: i32, b: i64 }
extern "C" let g_scalar: i32
extern "C" let g_pair: GPair
extern "C" let g_arr: Array[i32, 4]
extern "C" fn c_check_globals(ps: *i32, pb: *i64, pa: *i32) -> i64

fn main() {
    unsafe {
        g_scalar = 42
        g_pair.a = 100
        g_pair.b = 200
        g_arr[2] = 99
        let total = c_check_globals(ptr_of(&g_scalar), ptr_of(&g_pair.b), ptr_of(&g_arr[2]))
        assert(total == 42 + 100 + 200 + 99)
    }
    BlockingIo.new().println("globals-ok")
}
"#;
    assert_eq!(run_with_c("extern_globals_mut", c_src, pado_src), "globals-ok");

    // Writing or taking ptr_of(&g) outside unsafe must fail with E0031.
    expect_err("global_write_safe", "extern \"C\" let g: i32\nfn main() { g = 1 }\n", "E0031");
    expect_err("global_ptrof_safe", "extern \"C\" let g: i32\nfn main() { let _ = ptr_of(&g) }\n", "E0031");

    // `Option.Some(null)` and `List[*i32].pop()` of a null element must stop with "null pointer in Option.Some".
    let dir = std::env::temp_dir().join(format!("pado_opt_null_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");
    for (tag, code) in [
        ("direct", "fn main() { let p: *i32 = unsafe { Ptr[i32].null() }\n let _x: Option[*i32] = Some(p) }\n"),
        ("pop", "fn main() { var xs = List[*i32].new()\n xs.push(unsafe { Ptr[i32].null() })\n let _ = xs.pop() }\n"),
    ] {
        let p = dir.join(format!("{tag}.pa"));
        std::fs::write(&p, code).unwrap();
        let out = Command::new(pado).args(["run", p.to_str().unwrap()]).output().unwrap();
        assert!(!out.status.success(), "{tag}: expected stop on null in Option.Some");
        let combined = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        assert!(combined.contains("null pointer in Option.Some"), "{tag}: expected message, got: {combined}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pado_build_lib_shared_and_static() {
    let dir = std::env::temp_dir().join(format!("pado_build_lib_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let pado_src = r#"
/// A 2D point.
@c
@derive(Copy)
pub type Point { pub x: i32, pub y: i32 }

/// Number union.
@c
@union
@derive(Copy)
pub type Num { pub i: i64, pub f: f64 }

/// Operation kind.
@derive(Copy, Eq)
pub enum Op { Add, Mul }

fn private_helper(x: i64) -> i64 { x + 1 }

/// Evaluates a point with Op.
@export
pub fn eval_point(p: Point, op: Op) -> i64 {
    match op {
        Op.Add => p.x.to_i64() + p.y.to_i64(),
        Op.Mul => p.x.to_i64() * p.y.to_i64(),
    }
}

/// Calls a C callback twice.
@export
pub fn apply_cb(x: i64, cb: extern "C" fn(i64) -> i64) -> i64 {
    unsafe { cb(cb(x)) }
}

/// Runs a Map + par for lazily without main.
@export
pub fn parallel_sum(n: i64) -> i64 {
    var m = Map[i64, i64].new()
    let _ = m.insert(1, 10)
    let bonus = m.get(1).unwrap_or(0)
    let s = par for i in 0..n reduce(+: 0) { i }
    private_helper(s + bonus) - 1
}
"#;
    let pado_path = dir.join("mymath.pa");
    std::fs::write(&pado_path, pado_src).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");
    let cc = std::env::var("PADO_CC").unwrap_or_else(|_| "clang".to_string());
    let cxx = if cc.contains("gcc") { cc.replace("gcc", "g++") } else { format!("{cc}++") };

    let lib_path = dir.join(if cfg!(windows) { "mymath.dll" } else { "libmymath.so" });
    let hdr_path = dir.join(if cfg!(windows) { "mymath.h" } else { "libmymath.h" });
    let build = Command::new(pado)
        .args(["build", "--lib", pado_path.to_str().unwrap(), "-o", lib_path.to_str().unwrap()])
        .output()
        .expect("pado build --lib");
    assert!(build.status.success(), "pado build --lib failed: {}", String::from_utf8_lossy(&build.stderr));
    let hdr = std::fs::read_to_string(&hdr_path).expect("generated header");
    assert!(hdr.contains("extern \"C\"") && hdr.contains("/// Evaluates a point") && !hdr.contains("private_helper"));

    let c_src = format!(r#"
#include <assert.h>
#include <stdio.h>
#include "{}"
static int64_t dbl(int64_t x) {{ return x * 2; }}
int main(void) {{
    Point p = {{ 6, 7 }};
    assert(eval_point(p, Op_Add) == 13);
    assert(eval_point(p, Op_Mul) == 42);
    assert(apply_cb(5, dbl) == 20);
    assert(parallel_sum(1000) == 499510);
    printf("ok\n");
    return 0;
}}
"#, hdr_path.file_name().unwrap().to_str().unwrap());
    let c_path = dir.join("host.c");
    let cpp_path = dir.join("host.cpp");
    std::fs::write(&c_path, &c_src).unwrap();
    std::fs::write(&cpp_path, format!("#include \"{}\"\nint main() {{ Point p{{3, 4}}; return (int)eval_point(p, Op_Add) - 7; }}\n", hdr_path.file_name().unwrap().to_str().unwrap())).unwrap();

    let link_arg = if cfg!(windows) { dir.join("mymath.dll.a") } else { lib_path.clone() };
    let c_exe = dir.join(if cfg!(windows) { "host_c.exe" } else { "host_c" });
    let mut cmd_c = Command::new(&cc);
    cmd_c.args(["-std=c11", "-Wall", "-Wextra", "-Werror", c_path.to_str().unwrap(), link_arg.to_str().unwrap(), "-o", c_exe.to_str().unwrap()]);
    if !cfg!(windows) { cmd_c.arg(format!("-Wl,-rpath,{}", dir.to_str().unwrap())); }
    let st = cmd_c.output().expect("compile C host");
    assert!(st.status.success(), "C compile failed: {}", String::from_utf8_lossy(&st.stderr));
    let run_c = Command::new(&c_exe).output().expect("run C host");
    assert!(run_c.status.success() && String::from_utf8_lossy(&run_c.stdout).trim() == "ok");

    let cpp_exe = dir.join(if cfg!(windows) { "host_cpp.exe" } else { "host_cpp" });
    let mut cmd_cpp = Command::new(&cxx);
    cmd_cpp.args(["-std=c++17", "-Wall", "-Wextra", "-Werror", cpp_path.to_str().unwrap(), link_arg.to_str().unwrap(), "-o", cpp_exe.to_str().unwrap()]);
    if !cfg!(windows) { cmd_cpp.arg(format!("-Wl,-rpath,{}", dir.to_str().unwrap())); }
    let st_cpp = cmd_cpp.output().expect("compile C++ host");
    assert!(st_cpp.status.success(), "C++ compile failed: {}", String::from_utf8_lossy(&st_cpp.stderr));
    assert!(Command::new(&cpp_exe).status().expect("run C++ host").success());

    // Static library build.
    let static_path = dir.join("libmymath.a");
    let build_s = Command::new(pado)
        .args(["build", "--lib=static", pado_path.to_str().unwrap(), "-o", static_path.to_str().unwrap()])
        .output()
        .expect("pado build --lib=static");
    assert!(build_s.status.success() && static_path.exists());

    // Alignment, words of C as names, and debug info.
    let wide_pado = dir.join("wide.pa");
    std::fs::write(&wide_pado, "@c\n@align(32)\n@derive(Copy)\npub type Wide { pub a: i64 }\n@export\npub fn wide(register: Wide) -> Wide { Wide(a: register.a + 1) }\n").unwrap();
    let wide_a = dir.join("wide.a");
    let out = Command::new(pado).args(["build", "--lib=static", "-g1", wide_pado.to_str().unwrap(), "-o", wide_a.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "--lib -g1: {}", String::from_utf8_lossy(&out.stderr));
    let wide_c = dir.join("wide.c");
    std::fs::write(&wide_c, "#include \"wide.h\"\nint main(void) { Wide w = { 41 }; return sizeof(Wide) == 32 && _Alignof(Wide) == 32 && wide(w).a == 42 ? 0 : 1; }\n").unwrap();
    let wide_exe = dir.join(if cfg!(windows) { "wide.exe" } else { "wide" });
    let out = Command::new(&cc).args([wide_c.to_str().unwrap(), wide_a.to_str().unwrap(), "-o", wide_exe.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "wide.c: {}", String::from_utf8_lossy(&out.stderr));
    assert!(Command::new(&wide_exe).status().unwrap().success());

    // Non-C type refusal.
    let bad_pado = dir.join("bad.pa");
    std::fs::write(&bad_pado, "@export\npub fn bad(s: String) -> i32 { 0 }\n").unwrap();
    let bad_out = Command::new(pado).args(["build", "--lib", bad_pado.to_str().unwrap()]).output().unwrap();
    assert!(!bad_out.status.success(), "expected String in @export to be refused");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn check_memory_catches_pado_and_c_bugs() {
    let dir = std::env::temp_dir().join(format!("pado_check_mem_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");

    // Clean program passes with --check-memory.
    let ok_pado = dir.join("ok.pa");
    std::fs::write(&ok_pado, "fn main() {\n    var xs = List[i64].new()\n    for i in 0..64 { xs.push(i) }\n    assert(xs.len() == 64)\n}\n").unwrap();
    let ok = Command::new(pado).args(["run", "--check-memory", ok_pado.to_str().unwrap()]).output().unwrap();
    assert!(ok.status.success(), "clean --check-memory failed: {}", String::from_utf8_lossy(&ok.stderr));

    // Pado unsafe: UAF, double free, write past end.
    let pado_cases = [
        ("pado_uaf", "extern \"C\" fn malloc(n: usize) -> *u8\nextern \"C\" fn free(p: *u8)\nfn main() { unsafe { let p = malloc(32usize)\n p.write(1u8)\n free(p)\n p.write(2u8) } }\n"),
        ("pado_df", "extern \"C\" fn malloc(n: usize) -> *u8\nextern \"C\" fn free(p: *u8)\nfn main() { unsafe { let p = malloc(32usize)\n free(p)\n free(p) } }\n"),
        ("pado_oob", "fn main() { let xs = List[u8].filled(16, 0u8)\n unsafe { xs.as_ptr().offset(16).write(99u8) } }\n"),
    ];
    for (tag, src) in pado_cases {
        let p = dir.join(format!("{tag}.pa"));
        std::fs::write(&p, src).unwrap();
        let out = Command::new(pado).args(["run", "--check-memory", p.to_str().unwrap()]).output().unwrap();
        assert!(!out.status.success(), "{tag}: expected --check-memory to catch bug");
    }

    // C [c] package: UAF, double free, write past end.
    let c_cases = [
        ("c_uaf", "#include <stdlib.h>\nvoid c_bug(void) { volatile char *p = (volatile char *)malloc(32); p[0] = 1; free((void *)p); p[0] = 2; }\n"),
        ("c_df", "#include <stdlib.h>\nvoid c_bug(void) { void *p = malloc(32); free(p); free(p); }\n"),
        ("c_oob", "#include <stdlib.h>\nvoid c_bug(void) { volatile char *p = (volatile char *)malloc(16); p[16] = 99; free((void *)p); }\n"),
    ];
    for (tag, c_src) in c_cases {
        let pkg = dir.join(tag);
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::create_dir_all(pkg.join("c")).unwrap();
        std::fs::write(pkg.join("pado.toml"), "[package]\nname = \"app\"\n\n[c]\nsources = [\"c/bug.c\"]\n").unwrap();
        std::fs::write(pkg.join("c/bug.c"), c_src).unwrap();
        std::fs::write(pkg.join("src/main.pa"), "extern \"C\" fn c_bug()\nfn main() { unsafe { c_bug() } }\n").unwrap();
        let out = Command::new(pado).args(["run", "--check-memory"]).current_dir(&pkg).output().unwrap();
        assert!(!out.status.success(), "{tag}: expected --check-memory to catch C bug");
    }

    // C [c] package: function-pointer hook struct UAF must be caught.
    {
        let pkg = dir.join("c_hooks_uaf");
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::create_dir_all(pkg.join("c")).unwrap();
        std::fs::write(pkg.join("pado.toml"), "[package]\nname = \"app\"\n\n[c]\nsources = [\"c/hooks.c\"]\n").unwrap();
        std::fs::write(pkg.join("c/hooks.c"), "#include <stdlib.h>\ntypedef struct { void *(*alloc)(size_t); void (*dealloc)(void *); } Hooks;\nHooks global_hooks = { malloc, free };\nvoid c_hooks_bug(void) { volatile char *p = (volatile char *)global_hooks.alloc(32); p[0] = 1; global_hooks.dealloc((void *)p); p[0] = 2; }\n").unwrap();
        std::fs::write(pkg.join("src/main.pa"), "extern \"C\" fn c_hooks_bug()\nfn main() { unsafe { c_hooks_bug() } }\n").unwrap();
        let out = Command::new(pado).args(["run", "--check-memory"]).current_dir(&pkg).output().unwrap();
        assert!(!out.status.success(), "c_hooks_uaf: expected --check-memory to catch UAF through function pointers");
    }

    // C [c] package: strdup + free and 20,000 x 1 MB alloc/free loop must pass.
    {
        let pkg = dir.join("c_ok_extra");
        std::fs::create_dir_all(pkg.join("src")).unwrap();
        std::fs::create_dir_all(pkg.join("c")).unwrap();
        std::fs::write(pkg.join("pado.toml"), "[package]\nname = \"app\"\n\n[c]\nsources = [\"c/ok.c\"]\n").unwrap();
        std::fs::write(
            pkg.join("c/ok.c"),
            "#include <stdlib.h>\n#include <string.h>\n#ifdef _WIN32\n#define DUP _strdup\n#else\n#define DUP strdup\n#endif\nint c_ok_extra(void) {\n    char *s = DUP(\"hello\");\n    if (!s || strcmp(s, \"hello\") != 0) return 1;\n    free(s);\n    for (int i = 0; i < 20000; i++) {\n        char *p = (char *)malloc(1024 * 1024);\n        if (!p) return 2;\n        p[0] = (char)i;\n        free(p);\n    }\n#ifdef _WIN32\n    volatile size_t a = (size_t)1 << 33;\n    if (calloc(a, a) != NULL) return 3;\n    volatile size_t big = (size_t)-4;\n    if (malloc(big) != NULL) return 4;\n#endif\n    return 0;\n}\n",
        ).unwrap();
        std::fs::write(pkg.join("src/main.pa"), "extern \"C\" fn c_ok_extra() -> i32\nfn main() { assert(unsafe { c_ok_extra() } == 0) }\n").unwrap();
        let out = Command::new(pado).args(["run", "--check-memory"]).current_dir(&pkg).output().unwrap();
        assert!(out.status.success(), "c_ok_extra failed: {}", String::from_utf8_lossy(&out.stderr));
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ffi_slice_from_raw_and_unit_data() {
    let dir = std::env::temp_dir().join(format!("pado_ffi_slice_raw_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let pado = env!("CARGO_BIN_EXE_pado");
    let src = r#"
use std.ffi.slice_from_raw
use std.ffi.slice_mut_from_raw

fn main() {
    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    let ro = unsafe { slice_from_raw[i64](xs.as_ptr(), xs.len()) }
    assert(ro.len() == 3 && ro[0usize] == 10 && ro[2usize] == 30)
    var rw = unsafe { slice_mut_from_raw[i64](xs.as_ptr(), xs.len()) }
    assert(rw.len() == 3)
    rw[1usize] = 99
    assert(xs[1usize] == 99)
}
"#;
    let p = dir.join("raw_slice.pa");
    std::fs::write(&p, src).unwrap();
    let out = Command::new(pado).args(["run", p.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "slice_from_raw failed: {}", String::from_utf8_lossy(&out.stderr));
    let _ = std::fs::remove_dir_all(&dir);
}
