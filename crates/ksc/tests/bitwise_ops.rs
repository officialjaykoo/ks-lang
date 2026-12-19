use std::process::Command;

fn run_ks(name: &str, src: &str) -> String {
    let tmp = std::env::temp_dir().join("ks_bitwise_ops_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join(format!("{name}.ks"));
    std::fs::write(&ks_file, src).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["run", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc");
    assert!(
        out.status.success(),
        "ksc run {name} failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().replace("\r\n", "\n")
}

#[test]
fn bitwise_signed_unsigned_and_bool() {
    let out = run_ks(
        "signed_unsigned_bool",
        r#"
fn main() {
    let io = BlockingIo.new();

    // Unsigned integers
    let u8_and = 0xF0u8 & 0x3Cu8;
    let u8_or = 0xF0u8 | 0x0Fu8;
    let u8_xor = 0xAAu8 ^ 0x55u8;
    let u8_shl = 1u8 << 3;
    let u8_shr = 0x80u8 >> 1;

    let u16_and = 0x0FF0u16 & 0x00FFu16;
    let u16_or = 0x1000u16 | 0x0001u16;
    let u16_xor = 0xFF00u16 ^ 0x0FF0u16;
    let u16_shl = 1u16 << 12;
    let u16_shr = 0x8000u16 >> 1;

    let u32_and = 0xF0F0u32 & 0x0FF0u32;
    let u32_or = 0xF000u32 | 0x000Fu32;
    let u32_xor = 0xFFu32 ^ 0x0Fu32;
    let u32_shl = 1u32 << 16;
    let u32_shr = 0x80000000u32 >> 1;

    let u64_and = 0xFF00u64 & 0x0FF0u64;
    let u64_or = 0xF0u64 | 0x0Fu64;
    let u64_xor = 0xAAu64 ^ 0xFFu64;
    let u64_shl = 1u64 << 40;
    let u64_shr = 0x8000000000000000u64 >> 63;

    let us_and = 0x5Ausize & 0x3Cusize;
    let us_shl = 1usize << 5;
    let us_shr = 64usize >> 2;

    // Signed integers (arithmetic right shift)
    let i8_and = (-1i8) & 0x0Fi8;
    let i8_shr = (-8i8) >> 1;
    let i8_shl = 1i8 << 6;
    let i8_xor = (-1i8) ^ 0x0Fi8;

    let i32_shr = (-16i32) >> 2;
    let i32_and = (-1i32) & 255i32;
    let i32_or = 12i32 | 3i32;
    let i32_xor = 12i32 ^ 10i32;
    let i32_shl = 3i32 << 4;

    let i64_shr = (-64i64) >> 3;
    let i64_and = (-1i64) & 0xFF;
    let i64_or = 0x10i64 | 0x05;
    let i64_xor = 0xFFi64 ^ 0xAA;
    let i64_shl = 7i64 << 3;

    let is_shr = (-32isize) >> 2;

    // bool bitwise & | ^
    let b1 = true & false;
    let b2 = true & true;
    let b3 = false | true;
    let b4 = false | false;
    let b5 = true ^ true;
    let b6 = true ^ false;

    // Mixed integer types for shift amount
    let s_u8: u8 = 4u8;
    let s_i8: i8 = 2i8;
    let s_usize: usize = 3usize;
    let s_i64: i64 = 5i64;
    let m1 = 1u64 << s_u8;
    let m2 = 64u32 >> s_i8;
    let m3 = (-32i32) >> s_usize;
    let m4 = 1u8 << s_i64;

    let l1 = f"{u8_and} {u8_or} {u8_xor} {u8_shl} {u8_shr}".to_string();
    let l2 = f"{u16_and} {u16_or} {u16_xor} {u16_shl} {u16_shr}".to_string();
    let l3 = f"{u32_and} {u32_or} {u32_xor} {u32_shl} {u32_shr}".to_string();
    let l4 = f"{u64_and} {u64_or} {u64_xor} {u64_shl} {u64_shr}".to_string();
    let l5 = f"{us_and} {us_shl} {us_shr}".to_string();
    let l6 = f"{i8_and} {i8_shr} {i8_shl} {i8_xor}".to_string();
    let l7 = f"{i32_shr} {i32_and} {i32_or} {i32_xor} {i32_shl}".to_string();
    let l8 = f"{i64_shr} {i64_and} {i64_or} {i64_xor} {i64_shl} {is_shr}".to_string();
    let l9 = f"{b1} {b2} {b3} {b4} {b5} {b6}".to_string();
    let l10 = f"{m1} {m2} {m3} {m4}".to_string();

    io.println(l1.as_str());
    io.println(l2.as_str());
    io.println(l3.as_str());
    io.println(l4.as_str());
    io.println(l5.as_str());
    io.println(l6.as_str());
    io.println(l7.as_str());
    io.println(l8.as_str());
    io.println(l9.as_str());
    io.println(l10.as_str())
}
"#,
    );
    assert_eq!(
        out,
        "\
48 255 255 8 64
240 4097 61680 4096 16384
240 61455 240 65536 1073741824
3840 255 85 1099511627776 1
24 32 16
15 -4 64 -16
-4 255 15 6 48
-8 255 21 85 56 -8
false true true false false true
16 16 -4 32"
    );
}

#[test]
fn bitwise_precedence() {
    let out = run_ks(
        "precedence",
        r#"
fn main() {
    let io = BlockingIo.new();
    let a = 6;
    let b = 3;
    let c = 2;
    let eq_check = a & b == c;

    let x = 1;
    let y = 6;
    let z = 3;
    let chain = x | y ^ z << 2;

    let add_shl = 1 + 2 << 3;
    let mul_add_shl = 3 * 2 + 1 << 1;
    let band_bxor_bor = 8 | 4 & 6 ^ 2;
    let not_and = !0u8 & 0x0Fu8;
    let logic_mix = a & b == 2 && x | y == 7 || false;

    let line = f"{eq_check} {chain} {add_shl} {mul_add_shl} {band_bxor_bor} {not_and} {logic_mix}".to_string();
    io.println(line.as_str())
}
"#,
    );
    assert_eq!(out, "true 11 24 14 14 15 true");
}

#[test]
fn bitwise_compound_assignments() {
    let out = run_ks(
        "compound",
        r#"
fn main() {
    let io = BlockingIo.new();

    let mut u: u32 = 0xFFu32;
    u &= 0x0Fu32;
    let u1 = u;
    u |= 0xA0u32;
    let u2 = u;
    u ^= 0xFFu32;
    let u3 = u;
    u <<= 2u8;
    let u4 = u;
    u >>= 3usize;
    let u5 = u;

    let mut s: i32 = -64i32;
    s >>= 2u8;
    let s1 = s;
    s <<= 1i64;
    let s2 = s;
    s &= 0xFFi32;
    let s3 = s;
    s |= 0x01i32;
    let s4 = s;
    s ^= 0xFFi32;
    let s5 = s;

    let mut bf: bool = true;
    bf &= false;
    let b1 = bf;
    bf |= true;
    let b2 = bf;
    bf ^= true;
    let b3 = bf;

    let l1 = f"{u1} {u2} {u3} {u4} {u5}".to_string();
    let l2 = f"{s1} {s2} {s3} {s4} {s5}".to_string();
    let l3 = f"{b1} {b2} {b3}".to_string();
    io.println(l1.as_str());
    io.println(l2.as_str());
    io.println(l3.as_str())
}
"#,
    );
    assert_eq!(
        out,
        "\
15 175 80 320 40
-16 -32 224 225 30
false true false"
    );
}

#[test]
fn bitwise_not_on_ints_and_bools() {
    let out = run_ks(
        "unary_not",
        r#"
fn main() {
    let io = BlockingIo.new();
    let n_u8 = !0u8;
    let n_u8_alt = !0xAAu8;
    let n_u16 = !0u16;
    let n_u32 = !0u32;
    let n_i8 = !0i8;
    let n_i8_neg = !(-1i8);
    let n_i32 = !0i32;
    let n_i64_neg = !(-1i64);
    let n_i64_42 = !42i64;
    let n_bt = !true;
    let n_bf = !false;

    let l1 = f"{n_u8} {n_u8_alt} {n_u16} {n_u32}".to_string();
    let l2 = f"{n_i8} {n_i8_neg} {n_i32} {n_i64_neg} {n_i64_42}".to_string();
    let l3 = f"{n_bt} {n_bf}".to_string();
    io.println(l1.as_str());
    io.println(l2.as_str());
    io.println(l3.as_str())
}
"#,
    );
    assert_eq!(
        out,
        "\
255 85 65535 4294967295
-1 0 -1 0 -43
false true"
    );
}

#[test]
fn shift_by_width_masked_and_signedness() {
    let out = run_ks(
        "shift_by_width",
        r#"
fn main() {
    let io = BlockingIo.new();
    let mut sh8: u32 = 8u32;
    let mut sh32: u32 = 32u32;
    let mut sh33: u32 = 33u32;
    let mut sh64: u8 = 64u8;
    let mut sh65: i32 = 65i32;

    let r1 = 1u8 << sh8;
    let r2 = 1u32 << sh32;
    let r3 = 1u32 << sh33;
    let r4 = 8u32 >> sh32;
    let r5 = 1u64 << sh64;
    let r6 = 1u64 << sh65;
    let r7 = (-8i32) >> sh32;
    let r8 = (-8i32) >> sh33;
    let r9 = 0x80u8 >> 1u8;
    let r10 = (-128i8) >> 1u8;

    let line = f"{r1} {r2} {r3} {r4} {r5} {r6} {r7} {r8} {r9} {r10}".to_string();
    io.println(line.as_str())
}
"#,
    );
    assert_eq!(out, "1 1 2 8 1 2 -8 -4 64 -64");
}

#[test]
fn amp_call_mark_next_to_binary_bitand() {
    let out = run_ks(
        "amp_call_mark_and_bitand",
        r#"
fn mix_into(inout acc: u64, mask: u64) {
    acc = (acc ^ mask) + 1u64;
}

fn apply_mask(mask: u64, inout acc: u64) {
    acc &= mask;
}

fn main() {
    let io = BlockingIo.new();
    let a = 0xF0u64;
    let b = 0x3Cu64;
    let c = 0x7Fu64;
    let mut acc: u64 = 0x0Fu64;
    mix_into(&acc, a & b);
    let mid = acc;
    apply_mask(a & c, &acc);
    let line = f"{mid} {acc}".to_string();
    io.println(line.as_str())
}
"#,
    );
    assert_eq!(out, "64 64");
}

#[test]
fn user_type_bitwise_traits() {
    let out = run_ks(
        "user_type_traits",
        r#"
type Flags { bits: u32 }

impl BitAnd for Flags {
    fn bitand(self, rhs: Self) -> Self { Flags(bits: self.bits & rhs.bits) }
}

impl BitOr for Flags {
    fn bitor(self, rhs: Self) -> Self { Flags(bits: self.bits | rhs.bits) }
}

impl BitXor for Flags {
    fn bitxor(self, rhs: Self) -> Self { Flags(bits: self.bits ^ rhs.bits) }
}

impl Shl for Flags {
    fn shl(self, rhs: Self) -> Self { Flags(bits: self.bits << rhs.bits) }
}

impl Shr for Flags {
    fn shr(self, rhs: Self) -> Self { Flags(bits: self.bits >> rhs.bits) }
}

impl Not for Flags {
    fn not(self) -> Self { Flags(bits: !self.bits) }
}

fn xor_both[T: BitXor](a: T, b: T) -> T {
    a ^ b
}

fn main() {
    let io = BlockingIo.new();
    let f1 = Flags(bits: 0b1100u32);
    let f2 = Flags(bits: 0b1010u32);
    let r_xor = f1 ^ f2;
    let r_and = f1 & f2;
    let r_or = f1 | f2;
    let r_shl = f1 << Flags(bits: 2u32);
    let r_shr = f1 >> Flags(bits: 1u32);
    let r_not = !f1;
    let r_gen = xor_both(f1, f2);
    let r_prim = xor_both(0xAAu32, 0x0Fu32);

    let line = f"{r_xor.bits} {r_and.bits} {r_or.bits} {r_shl.bits} {r_shr.bits} {r_not.bits} {r_gen.bits} {r_prim}".to_string();
    io.println(line.as_str())
}
"#,
    );
    assert_eq!(out, "6 8 14 48 6 4294967283 6 165");
}

#[test]
fn rem_assign_and_user_type_compound_assign() {
    let out = run_ks(
        "rem_and_user_compound",
        r#"
type Acc { v: u32 }

impl Add for Acc {
    fn add(self, rhs: Self) -> Self { Acc(v: self.v + rhs.v) }
}

impl BitXor for Acc {
    fn bitxor(self, rhs: Self) -> Self { Acc(v: self.v ^ rhs.v) }
}

fn main() {
    let io = BlockingIo.new();

    let mut u32v: u32 = 29u32;
    u32v %= 6u32;
    let mut u64v: u64 = 100u64;
    u64v %= 7u64;
    let mut i32v: i32 = -29i32;
    i32v %= 6i32;
    let mut i64v: i64 = 47i64;
    i64v %= 10i64;

    let mut a = Acc(v: 0b1100u32);
    a ^= Acc(v: 0b1010u32);
    let after_xor = a.v;
    a += Acc(v: 10u32);
    let after_add = a.v;

    let line = f"{u32v} {u64v} {i32v} {i64v} {after_xor} {after_add}".to_string();
    io.println(line.as_str())
}
"#,
    );
    assert_eq!(out, "5 2 -5 7 6 16");
}
