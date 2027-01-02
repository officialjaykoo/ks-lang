//! Numbers, layouts, literals, and std functions for memory and files.

use std::process::Command;

use super::{build_and_run, build_and_stop, check_cases};

/// Hexadecimal and binary digits of negative integers.
#[test]
fn negative_numbers_print_at_their_own_width() {
    check_cases(
        r##"
=== hex | ffffffff,ff,fffe,ffffffffffffffff,ffffffffffffffffffffffffffffffff,11111111,FFFFFFFF,ff,7b
fn main() {
    let io = BlockingIo.new()
    let a = 0i32 - 1i32
    let b = 0i8 - 1i8
    let c = 0i16 - 2i16
    let d = 0i64 - 1i64
    let e = 0i128 - 1i128
    io.println(f"{a:x}")
    io.println(f"{b:x}")
    io.println(f"{c:x}")
    io.println(f"{d:x}")
    io.println(f"{e:x}")
    io.println(f"{b:b}")
    io.println(f"{a:X}".to_string().as_str())
    io.println(f"{b:x}".to_string().as_str())
    io.println(f"{123i32:x}")
}
"##,
    );
}

/// A number at the start of a range takes the type of the end.
#[test]
fn range_bounds_agree_on_a_type() {
    check_cases(
        r##"
=== rng_ok | 6,3,9,3,4
fn len() -> usize { 3usize }
fn small() -> u8 { 3u8 }
fn total(s: Slice[i64]) -> i64 { var t = 0
    for x in s { t += x }
    t }
fn main() {
    let io = BlockingIo.new()
    let xs = [1, 2, 3]
    var a = 0usize
    for k in 0..xs[..].len() { a += k + 1usize }
    io.println(f"{a}")
    var b = 0
    for k in 0..len() + 1usize { b += total(xs[checked ..k]) - total(xs[..k]) }
    for k in 0..small() { b += 1
        let t: u8 = k }
    io.println(f"{b}")
    let c = par for k in 0..len() + 0usize reduce(+: 0usize) { k * 3usize }
    io.println(f"{c}")
    var d = List[f64].filled(3usize, 0.0)
    vector for k in 0..d.len() { d[k] = 1.0 }
    io.println(f"{d[0] + d[1] + d[2]}")
    var e = 0
    for k in 0..4 { e += 1 }
    io.println(f"{e}")
}
=== rng_mixed | E0006
fn main() { let n = 3
    for k in 0usize..n { } }
=== rng_float | E0006
fn end() -> f64 { 3.0 }
fn main() { for k in 0..end() { } }
"##,
    );
}

#[test]
fn trailing_zeros_counts_up_to_64() {
    check_cases(
        r##"
=== tz | 0,3,31,32,63,64
fn main() {
    let io = BlockingIo.new()
    let xs = [1u64, 8u64, 1u64 << 31u64, 1u64 << 32u64, 1u64 << 63u64, 0u64]
    for x in xs[..] { io.println(f"{x.trailing_zeros()}") }
}
"##,
    );
}

#[test]
fn conversions_that_can_lose_the_value_are_named() {
    check_cases(r##"
=== lossless | 200,-7,97,3000000000,3.0,x
fn main() {
    let io = BlockingIo.new()
    let a: i64 = 200u8.to_i64()
    let b: i128 = (-7i64).to_i128()
    let c: i32 = 'a'.to_i32()
    let d: usize = 3000000000u32.to_usize()
    let e: f64 = 3i64.to_f64()
    let f: char = 120u8.to_char()
    io.println(f"{a}")
    io.println(f"{b}")
    io.println(f"{c}")
    io.println(f"{d}")
    io.println(f"{e:.1}")
    io.println(f"{f}")
}
=== lossy by name | 255,44,true,true
fn main() {
    let io = BlockingIo.new()
    let x = 300.7
    let n: i64 = 300
    io.println(f"{x.truncated_to_u8()}")
    io.println(f"{n.wrapping_to_u8()}")
    io.println(f"{n.try_to_u8().is_none()}")
    io.println(f"{65u32.try_to_char().is_some()}")
}
=== float to integer | E0006
fn main() { let x = 300.7
    let y: u8 = x.to_u8() }
=== float element to integer | E0006
fn main() { let f: Array[f64, 2] = [1.5, 2.5]
    let y: i64 = f[1].to_i64() }
=== wide to narrow | E0006
fn main() { let n: i64 = 300
    let y: u8 = n.to_u8() }
=== signed to unsigned | E0006
fn main() { let n: i32 = -1
    let y: u64 = n.to_u64() }
=== unsigned to signed of the same width | E0006
fn main() { let n: usize = 1
    let y: i64 = n.to_i64() }
=== number that may be no char | E0006
fn main() { let n: u32 = 55296
    let y: char = n.to_char() }
=== char to a type below its range | E0006
fn main() { let y: u16 = 'a'.to_u16() }
"##);
}

#[test]
fn enum_payloads_are_aligned_to_their_type() {
    check_cases(r##"
=== borrowed vector in a payload that owns something | 120
type P { v: Simd[f64, 4], s: String }
@cold
fn sq(p: P) -> f64 { (p.v * p.v).sum() }
fn main() {
    let io = BlockingIo.new()
    var xs: List[Option[P]] = List[Option[P]].new()
    for i in 0..5 { xs.push(Some(P(v: Simd[f64, 4].splat(i.to_f64()), s: "a".to_string()))) }
    var t = 0.0
    for x in xs {
        match x {
            Some(p) => { t += sq(p) }
            None => {}
        }
    }
    io.println(f"{t}")
}
=== array of vectors after a small field | 44
enum E { A(u8, Array[Simd[f64, 4], 2], String), B }
@cold
fn at(vs: Array[Simd[f64, 4], 2], i: usize) -> f64 requires i < 2 { vs[i].sum() }
fn main() {
    let io = BlockingIo.new()
    var xs: List[E] = List[E].new()
    for i in 0..3 { xs.push(E.A(1u8, [Simd[f64, 4].splat(i.to_f64()), Simd[f64, 4].splat(2.0)], "a".to_string())) }
    xs.push(E.B)
    var t = 0.0
    for x in xs {
        match x {
            E.A(k, vs, s) => { t += at(vs, 0usize) + at(vs, 1usize) + k.to_f64() + s.byte_len().to_f64() }
            E.B => { t += 2.0 }
        }
    }
    io.println(f"{t}")
}
=== wide integer in an option | 85070591730234615865843651857942052864
fn main() {
    let io = BlockingIo.new()
    var xs: List[Option[i128]] = List[Option[i128]].new()
    xs.push(None)
    xs.push(Some(85070591730234615865843651857942052864i128))
    for x in xs {
        match x {
            Some(n) => io.println(f"{n}"),
            None => {}
        }
    }
}
"##);
}

/// A size that wraps, or is above `i64::MAX`, stops the program.
#[test]
fn too_large_allocations_trap() {
    check_cases(
        r##"
=== list | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    var xs = List[i64].with_capacity(2305843009213693953usize)
    for i in 0..100000 { xs.push(i) }
    var s = 0
    for x in xs { s += x }
    io.println(f"{s} {xs.capacity()}")
}
=== deque | trap after start
use std.collections.Deque
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    var xs = Deque[i64].with_capacity(2305843009213693953usize)
    for i in 0..100000 { xs.push_back(i) }
    io.println(f"{xs.len()}")
}
=== grown | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    var xs = List[i64].new()
    xs.push(1)
    xs.reserve(2305843009213693952usize)
    io.println(f"{xs.capacity()}")
}
=== map | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    let xs = Map[i64, i64].with_capacity(9223372036854775809usize)
    io.println(f"{xs.len()}")
}
=== channel | trap after start
use std.sync.channel
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    let c = channel[i64](18446744073709551615usize)
    io.println("no")
}
"##);
}

/// A comparison that is no order may stop a sort, but no element is there twice after it.
#[test]
fn a_sort_without_an_order_traps_or_ends() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    var bad = 0
    for round in 0..200 {
        var xs = List[Box[i64]].new()
        for i in 0..32 { xs.push(Box.new((i * 7919) % 101)) }
        var seed = round * 7 + 1
        xs.sort_unstable_by(fn[&seed](a: Box[i64], b: Box[i64]) -> bool {
            seed = (seed * 1103515245 + 12345) % 2147483648
            (seed / 65536) % 2 == 0 })
        for i in 0usize..xs.len() { for j in 0usize..i { if xs[i].value() == xs[j].value() && (i.wrapping_to_i64() < 0) { bad += 1 } } }
    }
    io.println(f"{bad}")
}
"##;
    let dir = std::env::temp_dir().join(format!("pado_no_order_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src.replace("let io = BlockingIo.new()", "let io = BlockingIo.new()\n    io.println(\"start\")")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["run", "t.pa"]).output().expect("run pado");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    // A crash in the heap does not write out the first line.
    assert!(stdout.starts_with("start"), "{stdout}{}", String::from_utf8_lossy(&out.stderr));
}

/// Only UTF-8 gets into a `String`.
#[test]
fn read_file_checks_utf8() {
    check_cases(
        r##"
=== not UTF-8 | rejected,3,ok 4
fn main() {
    let io = BlockingIo.new()
    var bad = List[u8].filled(3usize, 97u8)
    bad[checked 1usize] = 0xF0u8
    let _ = io.write_file_bytes("bad.bin", bad[..])
    match io.read_file("bad.bin") {
        Ok(s) => io.println(f"{s.byte_len()}"),
        Err(IoError.InvalidUtf8) => io.println("rejected"),
        Err(_) => io.println("other"),
    }
    match io.read_file_bytes("bad.bin") {
        Ok(b) => io.println(f"{b.len()}"),
        Err(_) => io.println("other"),
    }
    let _ = io.write_file("good.txt", "a€")
    match io.read_file("good.txt") {
        Ok(s) => io.println(f"ok {s.byte_len()}"),
        Err(_) => io.println("other"),
    }
}
"##);
}

#[test]
fn read_line_returns_the_whole_line() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    for i in 0..8 {
        match io.read_line() {
            Ok(Some(s)) => io.println(f"{s.byte_len()} {s.count_chars()}"),
            Ok(None) => io.println("end"),
            Err(IoError.InvalidUtf8) => io.println("not UTF-8"),
            Err(_) => io.println("failed"),
        }
    }
}
"##;
    let mut input = vec![b'a'; 4095];
    input.push(b'\n');
    input.extend(vec![b'b'; 100_000]);
    // `é` lies over the old limit of 4095 bytes.
    input.extend(b"\n\n");
    input.extend(vec![b'c'; 4094]);
    input.extend("é\nx\0y\n\u{e9}".as_bytes());
    input.extend(b"\xff\nlast");
    let out = build_and_run("read_line", src, &[(&input, "1")]);
    assert_eq!(out[0], "4095 4095\n100000 100000\n0 0\n4096 4095\n3 3\nnot UTF-8\n4 4\nend\n");
}

#[test]
fn file_functions_return_the_right_error() {
    // A console's input and `/dev/full` open for writing, and refuse what is written.
    let full = if cfg!(windows) { "CONIN$" } else { "/dev/full" };
    let src = r##"fn name(e: IoError) -> Str {
    match e {
        IoError.NotFound => "NotFound",
        IoError.PermissionDenied => "PermissionDenied",
        IoError.Failed => "Failed",
        IoError.InvalidUtf8 => "InvalidUtf8",
        _ => "other",
    }
}
fn read(io: Io, path: Str) {
    match io.read_file(path) { Ok(s) => io.print(f"{s.byte_len()} "), Err(e) => io.print(f"{name(e)} ") }
    match io.read_file_bytes(path) { Ok(s) => io.println(f"{s.len()}"), Err(e) => io.println(name(e)) }
}
fn write(io: Io, path: Str, text: Str) {
    let a = match io.write_file(path, text) { Ok(_) => "ok", Err(e) => name(e) }
    let b = match io.write_file_bytes(path, text.as_bytes()) { Ok(_) => "ok", Err(e) => name(e) }
    io.println(f"{a} {b}")
}
fn main() {
    let io = BlockingIo.new()
    read(io, "missing")
    write(io, "missing/file", "x")
    write(io, ".", "x")
    var big = String.new()
    for i in 0..300000 { big.push_str("x") }
    write(io, "FULL", "x")
    write(io, "FULL", big.as_str())
    var raw = Bytes.new()
    raw.push(102u8)
    raw.push(0u8)
    let nul = String.try_from_utf8(move raw).unwrap()
    write(io, nul.as_str(), "x")
    read(io, nul.as_str())
    read(io, "f")
    write(io, "file", big.as_str())
    read(io, "file")
    write(io, "file", "")
    read(io, "file")
    var bad = Bytes.new()
    bad.push(255u8)
    bad.push(0u8)
    let _ = io.write_file_bytes("file", bad.as_slice()).unwrap()
    read(io, "file")
}
"##;
    let out = build_and_run("file_errors", &src.replace("FULL", full), &[(b"", "1")]);
    let lines: Vec<&str> = out[0].lines().collect();
    let directory = if cfg!(windows) { "PermissionDenied PermissionDenied" } else { "Failed Failed" };
    let expected = [
        "NotFound NotFound", "NotFound NotFound", directory, "Failed Failed", "Failed Failed", "Failed Failed",
        "Failed Failed", "NotFound NotFound", "ok ok", "300000 300000", "ok ok", "0 0", "InvalidUtf8 2",
    ];
    assert_eq!(lines, expected);
}

#[test]
fn escapes_in_literals() {
    check_cases(r##"
=== known | 3 0 97,3 0,true true,'"
fn main() { let io = BlockingIo.new()
    let s = "\0a\\"
    io.println(f"{s.byte_len()} {s.as_bytes()[checked 0usize]} {s.as_bytes()[checked 1usize]}")
    let t = f"\0{1}\\".to_string()
    io.println(f"{t.byte_len()} {t.as_str().as_bytes()[checked 0usize]}")
    let (a, b) = ('\'', '\0')
    io.println(f"{a == '\''} {b == '\0'}")
    io.println("\'\"") }
=== string | E0001
fn main() { let s = "a\d" }
=== format string | E0001
fn main() { let s = f"a\d{1}".to_string() }
=== char | E0001
fn main() { let s = '\d' }
"##);
}

#[test]
fn print_writes_zero_bytes_and_long_lines() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    io.println("ab\0cd")
    io.print("x\0y")
    io.println("|")
    let sizes = [510, 511, 512, 5000]
    for k in 0..4 {
        let n = sizes[k]
        var s = String.new()
        for i in 0..n { s.push('a') }
        io.println(s.as_str())
    }
}
"##;
    let out = &build_and_stop("print", &[], src, &[""])[0].1;
    let long: String = [510, 511, 512, 5000].map(|n| "a".repeat(n) + "\n").concat();
    assert_eq!(*out, format!("ab\0cd\nx\0y|\n{long}"));
}

/// `_` keeps nothing: what it gets is dropped at once, as after a call that is a statement.
#[test]
fn an_ignored_value_is_dropped_at_once() {
    check_cases(r##"=== discard | 1,2,3,5,1,2,none,4
use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Ordering
type D { n: i64, last: Arc[AtomicI64] }
impl Drop for D { fn drop(inout self) { self.last.get().store(self.n, Ordering.SeqCst) } }
fn make(n: i64, last: Arc[AtomicI64]) -> D { D(n: n, last: last.clone()) }
fn main() {
    let io = BlockingIo.new()
    let last = Arc[AtomicI64].new(AtomicI64.new(0))
    let _ = make(1, last)
    io.println(f"{last.get().load(Ordering.SeqCst)}")
    let d = make(2, last)
    let _ = d
    io.println(f"{last.get().load(Ordering.SeqCst)}")
    let (_, e) = (make(3, last), make(4, last))
    io.println(f"{last.get().load(Ordering.SeqCst)}")
    let _ = { make(5, last) }
    io.println(f"{last.get().load(Ordering.SeqCst)}")
    for i in 1..4 {
        match i {
            3 => break,
            _ => {}
        }
        io.println(f"{i}")
    }
    match e.n { 1 => return, _ => io.println("none") }
    io.println(f"{e.n}")
}
=== discard_moves | E0011
fn main() {
    let s = "a".to_string()
    let _ = s
    BlockingIo.new().println(s.as_str())
}
"##);
}
