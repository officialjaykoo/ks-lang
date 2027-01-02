//! Numbers to and from text, and comparing, searching and replacing text, against Rust: a Pado program and
//! the test go through the same pseudo-random values and must write the same lines.

use std::fmt::Write;
use std::process::Command;

const SRC: &str = r#"
fn next(inout s: u64) -> u64 {
    s = s.wrapping_add(0x9E3779B97F4A7C15u64)
    var z = s
    z = (z ^ (z >> 30u64)).wrapping_mul(0xBF58476D1CE4E5B9u64)
    z = (z ^ (z >> 27u64)).wrapping_mul(0x94D049BB133111EBu64)
    z ^ (z >> 31u64)
}

fn from_bits(b: u64) -> f64 {
    let v = b
    unsafe { ptr_of(&v).cast[f64]().read() }
}

fn to_bits(x: f64) -> u64 {
    let v = x
    unsafe { ptr_of(&v).cast[u64]().read() }
}

// Few different letters, so that parts are often equal.
fn letters(inout s: u64, n: u64) -> String {
    var out = String.new()
    for _ in 0u64..n { out.push_str(if next(&s) % 5u64 == 0u64 { "b" } else { "a" }) }
    out
}

fn integers(inout s: u64, inout out: String) {
    for _ in 0..3000 {
        let v = next(&s) >> (next(&s) % 64u64)
        let i = v.wrapping_to_i64()
        out.write_format(f"{v} {i} {0i64.wrapping_sub(i)} {v.wrapping_to_i32()} {v.wrapping_to_u16()} {v.wrapping_to_i8()} ")
        let w = (v.to_u128() << 64u128) | next(&s).to_u128()
        out.write_format(f"{w} {w.wrapping_to_i128()} [{i:>24}]\n")
    }
    var p = 1u64
    for _ in 0..20 {
        out.write_format(f"{p} {p.wrapping_sub(1u64)} {0i64.wrapping_sub(p.wrapping_to_i64())}\n")
        p = p.wrapping_mul(10u64)
    }
    out.write_format(f"{-9223372036854775807 - 1} {18446744073709551615u64} {340282366920938463463374607431768211455u128}\n")
}

fn fixed(x: f64, inout out: String) {
    out.write_format(f"{x:.0} {x:.1} {x:.2} {x:.3} {x:.6} {x:.9} {x:.15} {x:.17} {x:.18} {x:.30}\n")
}

fn floats(inout s: u64, inout out: String) {
    for _ in 0..3000 {
        let bits = next(&s)
        // Any size, then what is common, then ties.
        fixed(from_bits(if bits >> 52u64 & 2047u64 == 2047u64 { 0u64 } else { bits }), &out)
        fixed((bits >> 20u64).to_f64() / 1000000.0, &out)
        fixed((bits >> 50u64).to_f64() / 64.0 - 100.0, &out)
        fixed((bits >> 40u64).to_f64() / 1048576.0 / 1048576.0, &out)
    }
    let values = [0.0, -0.0, 0.5, 1.5, 2.5, 0.25, 0.75, 9.995, 0.9999999999, 99.5, -0.001, 18446744073709549568.0, 18446744073709551616.0, 1e300, 5e-324]
    for x in values[..] {
        fixed(x, &out)
    }
}

fn parse(t: Str, inout out: String) {
    match t.try_parse_f64() {
        Some(x) => out.write_format(f"{to_bits(x):x}\n"),
        None => out.write_format(f"none {t}\n"),
    }
}

fn numbers(inout s: u64, inout out: String) {
    for _ in 0..20000 {
        let digits = next(&s) >> (next(&s) % 64u64)
        let e = (next(&s) % 60u64).wrapping_to_i64() - 30
        parse(f"{digits}e{e}".to_string().as_str(), &out)
        parse(f"-{digits % 1000000u64}.{next(&s) >> (next(&s) % 64u64)}".to_string().as_str(), &out)
        parse(f"{digits}.{next(&s) % 100u64}E+{next(&s) % 320u64}".to_string().as_str(), &out)
        // Halfway between two values, and next to it.
        let half = (next(&s) >> 10u64) | 0x20000000000001u64
        parse(f"{half}".to_string().as_str(), &out)
        parse(f"{half}.5".to_string().as_str(), &out)
        parse(f"{(half >> 1u64).to_f64() / 1024.0:.10}".to_string().as_str(), &out)
    }
    for i in 0u64..2000u64 {
        // Halfway between two large values, one less and one more.
        let half = ((next(&s) >> 10u64) | 0x20000000000001u64).to_u128() << (next(&s) % 70u64).to_u128()
        parse(f"{half - 1u128}".to_string().as_str(), &out)
        parse(f"{half}".to_string().as_str(), &out)
        parse(f"{half}.000000000000000000000000000001".to_string().as_str(), &out)
        // Tiny ones, some with fewer bits than others, with all their digits and with some.
        let x = from_bits(next(&s) >> (2u64 + next(&s) % 60u64) & 0x007FFFFFFFFFFFFFu64)
        if i % 8u64 == 0u64 { parse(f"{x:.1074}".to_string().as_str(), &out) }
        parse(f"{x:.330}".to_string().as_str(), &out)
        parse(f"{next(&s)}{next(&s)}e-{340u64 + next(&s) % 30u64}".to_string().as_str(), &out)
        parse(f"{next(&s)}{next(&s)}e{265u64 + next(&s) % 10u64}".to_string().as_str(), &out)
    }
    let values = ["", "-", ".", "+.", "1.", ".5", "+7", "1e", "1e+", "e5", "1e5x", "0x10", "1_0", "--1", "0", "-0", "0e999", "inf", "-Infinity", "NaN", "nano",
        "1e400", "1e-400", "4.9e-324", "2.4703282292062327e-324", "2.4703282292062328e-324", "1.7976931348623157e308", "1.7976931348623159e308",
        "9007199254740993", "9007199254740993.0000000000000000000000000001", "100000000000000000000000000000000", "0.000000000000000000000000001",
        "1e99999999999999999999", "123456789012345678901234567890e-10", "12345678", "1234567.8", "12 3", "1.2.3", "18446744073709551615", "99999999999999999999"]
    for t in values[..] {
        parse(t, &out)
    }
    assert(" 1.5\n".try_parse_f64().unwrap() == 1.5 && "x".to_string().try_parse_f64().is_none())
    // f64.from_decimal: halfway ties, smallest subnormal, largest f64, overflow, extreme exponents, m = 0
    let imin = -9223372036854775807 - 1
    let imax = 9223372036854775807
    assert(f64.from_decimal(0u64, 0) == 0.0 && f64.from_decimal(0u64, imin) == 0.0 && f64.from_decimal(0u64, imax) == 0.0)
    assert(f64.from_decimal(1u64, imin) == 0.0 && to_bits(f64.from_decimal(1u64, imax)) == 0x7FF0000000000000u64)
    assert(to_bits(f64.from_decimal(10000000000000000000u64, imax)) == 0x7FF0000000000000u64 && f64.from_decimal(10000000000000000000u64, imin) == 0.0)
    assert(to_bits(f64.from_decimal(9007199254740993u64, 0)) == to_bits(9007199254740992.0))
    assert(to_bits(f64.from_decimal(9007199254740995u64, 0)) == to_bits(9007199254740996.0))
    assert(to_bits(f64.from_decimal(5u64, -324)) == 1u64)
    assert(to_bits(f64.from_decimal(10000000000000000000u64, -342)) == 2u64)
    assert(to_bits(f64.from_decimal(18446744073709551615u64, -343)) == 0u64)
    assert(to_bits(f64.from_decimal(24703282292062327u64, -340)) == 0u64)
    assert(to_bits(f64.from_decimal(24703282292062328u64, -340)) == 1u64)
    assert(to_bits(f64.from_decimal(17976931348623157u64, 292)) == 0x7FEFFFFFFFFFFFFFu64)
    assert(to_bits(f64.from_decimal(17976931348623159u64, 292)) == 0x7FF0000000000000u64)
}

fn texts(inout s: u64, inout out: String) {
    for i in 0u64..6000u64 {
        let t = letters(&s, next(&s) % 140u64)
        let w = letters(&s, 1u64 + next(&s) % (1u64 + i % 40u64))
        let at = match t.find(w.as_str()) { Some(k) => k, None => 999usize }
        out.write_format(f"{at} {t.contains(w.as_str())} {t.starts_with(w.as_str())} {t.ends_with(w.as_str())} {t < w} {w < t} {t == w} ")
        for part in t.split(w.as_str()) { out.write_format(f"{part}|") }
        let changed = t.replaced(w.as_str(), "-+-")
        out.write_format(f" {changed}\n")
        // Equal but for one byte.
        let u = t.clone()
        assert(u == t && !(u < t) && u.as_bytes() == t.as_bytes())
        if t.byte_len() > 0usize {
            let k = next(&s).to_usize() % checked t.byte_len()
            var b = Bytes.from_slice(t.as_bytes())
            b.set(checked k, 99u8)
            let changed = String.try_from_utf8(move b).unwrap()
            assert(!(changed == t) && t < changed && !(changed < t))
        }
    }
    assert("aXbX".replaced("X", "") == "ab".to_string() && "ab".replaced("", "x") == "ab".to_string() && "".replaced("a", "b").is_empty())
    var words = List[Str].new()
    words.push("a")
    words.push("")
    words.push("bc")
    let (some, none) = (words.joined(", "), List[String].new().joined("x").byte_len())
    let umlauts = List.filled(3usize, "ä".to_string()).joined("")
    out.write_format(f"{some} {none} {umlauts}\n")
    var lines = 0
    for line in "a\r\nbc\n\n0123456789012345678901234567890123456789\nlast".lines() {
        lines += 1
        out.write_format(f"<{line}>")
    }
    assert(lines == 5)
}

fn pair(p: Option[(Str, Str)], inout out: String) {
    match p {
        Some((a, b)) => out.write_format(f"[{a}|{b}]"),
        None => out.push_str("none "),
    }
}

fn part(p: Option[Str], inout out: String) {
    match p {
        Some(a) => out.write_format(f"[{a}]"),
        None => out.push_str("none "),
    }
}

fn cut(t: Str, w: Str, inout out: String) {
    part(t.strip_prefix(w), &out)
    part(t.strip_suffix(w), &out)
    pair(t.split_once(w), &out)
    pair(t.rsplit_once(w), &out)
    out.push_str("\n")
}

fn cuts(inout s: u64, inout out: String) {
    let values = ["", "a", "aa", "aaa", "aaaa", "ab", "aba", "ababa", "key=value=x", "=", "==", "=a", "a=", "äö", "äöä", "€ä€", "ö", "0123456789012345678=0123456789"]
    for t in values[..] {
        for w in values[..] { cut(t, w, &out) }
    }
    for _ in 0..3000 {
        let t = letters(&s, next(&s) % 90u64)
        let w = letters(&s, next(&s) % 24u64)
        cut(t.as_str(), w.as_str(), &out)
    }
    // On a `String`. The parts are views of it.
    let t = "pre.mid.post".to_string()
    let (a, b) = t.rsplit_once(".").unwrap()
    assert(a == "pre.mid" && b == "post" && b.as_ptr().addr() == t.as_ptr().addr() + 8usize)
    let (a, b) = t.split_once(".").unwrap()
    assert(a == "pre" && b == "mid.post" && a.as_ptr().addr() == t.as_ptr().addr())
    assert(t.strip_prefix("pre.").unwrap() == "mid.post" && t.strip_suffix(".post").unwrap() == "pre.mid" && t.strip_prefix("x").is_none())
}

fn classes(inout out: String) {
    for i in 0u32..256u32 {
        let b = i.wrapping_to_u8()
        out.write_format(f"{b.is_ascii_digit()} {b.is_ascii_hexdigit()} {b.is_ascii_alphabetic()} {b.is_ascii_alphanumeric()} {b.is_ascii_uppercase()} {b.is_ascii_lowercase()}\n")
    }
    // ASCII, then the characters whose low bits are those of an ASCII letter or digit.
    for from in [0u32, 0x100u32, 0x2100u32, 0xFF00u32, 0x10000u32, 0x10FF00u32][..] {
        for i in 0u32..256u32 {
            let c = (from + i).try_to_char().unwrap()
            out.write_format(f"{c.is_ascii_digit()} {c.is_ascii_hexdigit()} {c.is_ascii_alphabetic()} {c.is_ascii_alphanumeric()} {c.is_ascii_uppercase()} {c.is_ascii_lowercase()}\n")
        }
    }
}

fn indices(t: Str, inout out: String) {
    for (i, c) in t.char_indices() { out.write_format(f"{i}{c} ") }
    out.push_str("\n")
}

fn characters(inout s: u64, inout out: String) {
    var all = String.new()
    var ascii = String.new()
    for i in 0u64..4000u64 {
        // Lengths of 1 to 4 bytes each.
        let c = (next(&s) % (if i % 4u64 == 0u64 { 0x7Fu64 } else if i % 4u64 == 1u64 { 0x7FFu64 } else if i % 4u64 == 2u64 { 0xD7FFu64 } else { 0x10FFFFu64 })).wrapping_to_u32()
        match c.try_to_char() { Some(c) => all.push(c), None => {} }
        ascii.push('x')
        // Every length, with a wrong byte or without.
        let bytes = ascii.as_bytes()
        let n = (i % 300u64).to_usize()
        if n <= bytes.len() {
            assert(Str.try_from_utf8(bytes[..n]).is_ok())
            if n > 0usize {
                var bad = Bytes.from_slice(bytes[..n])
                bad.set(checked next(&s).to_usize() % n, (128u64 + next(&s) % 128u64).wrapping_to_u8())
                assert(Str.try_from_utf8(bad.as_slice()).is_err())
            }
        }
    }
    let bytes = all.as_bytes()
    var good = 0
    for from in 0usize..400usize {
        for n in 0usize..40usize {
            if Str.try_from_utf8(bytes[checked from..from + n]).is_ok() { good += 1 }
        }
    }
    out.write_format(f"{all.byte_len()} {good}\n{all}\n")
    for t in ["", "a", "é", "€", "🦀", "aé€🦀z", "🦀€éa"][..] { indices(t, &out) }
    // On a `String`, and on a part of it, where the offsets start at 0 again.
    var last = 0usize
    for (i, c) in all.char_indices() {
        out.write_format(f"{i}:{c.to_u32()} ")
        last = i
    }
    indices(all.as_str()[checked last..], &out)
    var it = all.char_indices()
    while it.next().is_some() {}
    assert(it.next().is_none() && all.char_indices().count() == all.count_chars())
}

// Texts of all lengths that are integers, or nearly.
fn wholes(inout s: u64, inout out: String) {
    let others: Array[Str, 12] = [" ", "+", "-", "/", ":", "0", "a", "\n", "é", ".", "\t", "€"]
    for i in 0u64..40000u64 {
        var t = String.new()
        match next(&s) % 8u64 {
            0u64 => t.push_str("-"),
            1u64 => t.push_str("+"),
            2u64 => t.push_str(" -"),
            3u64 => t.push_str("00"),
            _ => {},
        }
        let n = i % 23u64
        let bad = next(&s) % 60u64
        for k in 0u64..n {
            if k == bad {
                t.push_str(others[checked (next(&s) % 12u64).to_usize()])
            } else {
                t.write_format(f"{next(&s) % 10u64}")
            }
        }
        if next(&s) % 9u64 == 0u64 { t.push_str(" \n") }
        whole(t.as_str(), &out)
    }
    let edges: Array[Str, 11] = ["9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616", "-", "+", "+-1", "-0", ""]
    for t in edges[..] {
        whole(t, &out)
    }
    assert("18446744073709551615".to_string().try_parse_u64().unwrap() == 18446744073709551615u64)
    assert("18446744073709551616".to_string().try_parse_u64().is_none())
    var pos = 0usize
    let seq = " 0 42 +18446744073709551615 x".as_bytes()
    assert(u64.try_next(seq, &pos).unwrap() == 0u64)
    assert(u64.try_next(seq, &pos).unwrap() == 42u64)
    assert(u64.try_next(seq, &pos).unwrap() == 18446744073709551615u64)
    assert(u64.try_next(seq, &pos).is_none())
}

fn whole(t: Str, inout out: String) {
    match t.try_parse_i64() { Some(v) => out.write_format(f"{v} "), None => out.push_str("none ") }
    match t.try_parse_u64() { Some(v) => out.write_format(f"{v} "), None => out.push_str("none ") }
    match t.try_parse_usize() { Some(v) => out.write_format(f"{v}\n"), None => out.push_str("none\n") }
}

fn main() {
    var s = 11u64
    var out = String.new()
    integers(&s, &out)
    floats(&s, &out)
    numbers(&s, &out)
    texts(&s, &out)
    cuts(&s, &out)
    classes(&out)
    characters(&s, &out)
    BlockingIo.new().print(out.as_str())
    // Without a buffer that grows.
    BlockingIo.new().println(f"{1e300:.1} {-1.5:.120} {2.5:>8.1}")
    var more = String.new()
    wholes(&s, &more)
    BlockingIo.new().print(more.as_str())
}
"#;

fn next(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E3779B97F4A7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^ (z >> 31)
}

fn letters(s: &mut u64, n: u64) -> String {
    (0..n).map(|_| if next(s) % 5 == 0 { 'b' } else { 'a' }).collect()
}

fn fixed(x: f64, out: &mut String) {
    writeln!(out, "{x:.0} {x:.1} {x:.2} {x:.3} {x:.6} {x:.9} {x:.15} {x:.17} {x:.18} {x:.30}").unwrap();
}

fn parse(t: &str, out: &mut String) {
    match t.parse::<f64>() {
        Ok(x) => writeln!(out, "{:x}", x.to_bits()).unwrap(),
        Err(_) => writeln!(out, "none {t}").unwrap(),
    }
}

fn cut(t: &str, w: &str, out: &mut String) {
    for p in [t.strip_prefix(w), t.strip_suffix(w)] {
        out.push_str(&p.map_or("none ".into(), |p| format!("[{p}]")));
    }
    for p in [t.split_once(w), t.rsplit_once(w)] {
        out.push_str(&p.map_or("none ".into(), |(a, b)| format!("[{a}|{b}]")));
    }
    out.push('\n');
}

fn classes(of: [bool; 6], out: &mut String) {
    out.push_str(&of.map(|x| x.to_string()).join(" "));
    out.push('\n');
}

fn indices(t: &str, out: &mut String) {
    for (i, c) in t.char_indices() {
        write!(out, "{i}{c} ").unwrap();
    }
    out.push('\n');
}

fn whole(t: &str, out: &mut String) {
    let t = t.trim_matches([' ', '\t', '\r', '\n']);
    match t.parse::<i64>() {
        Ok(v) => write!(out, "{v} ").unwrap(),
        Err(_) => out.push_str("none "),
    }
    match t.parse::<u64>() {
        Ok(v) => write!(out, "{v} ").unwrap(),
        Err(_) => out.push_str("none "),
    }
    match t.parse::<usize>() {
        Ok(v) => writeln!(out, "{v}").unwrap(),
        Err(_) => out.push_str("none\n"),
    }
}

fn expected() -> String {
    let s = &mut 11u64;
    let mut out = String::new();
    for _ in 0..3000 {
        let v = next(s) >> (next(s) % 64);
        let i = v as i64;
        write!(out, "{v} {i} {} {} {} {} ", 0i64.wrapping_sub(i), v as i32, v as u16, v as i8).unwrap();
        let w = ((v as u128) << 64) | next(s) as u128;
        writeln!(out, "{w} {} [{i:>24}]", w as i128).unwrap();
    }
    let mut p = 1u64;
    for _ in 0..20 {
        writeln!(out, "{p} {} {}", p.wrapping_sub(1), 0i64.wrapping_sub(p as i64)).unwrap();
        p = p.wrapping_mul(10);
    }
    writeln!(out, "{} {} {}", i64::MIN, u64::MAX, u128::MAX).unwrap();

    for _ in 0..3000 {
        let bits = next(s);
        fixed(f64::from_bits(if (bits >> 52) & 2047 == 2047 { 0 } else { bits }), &mut out);
        fixed((bits >> 20) as f64 / 1000000.0, &mut out);
        fixed((bits >> 50) as f64 / 64.0 - 100.0, &mut out);
        fixed((bits >> 40) as f64 / 1048576.0 / 1048576.0, &mut out);
    }
    for x in [
        0.0, -0.0, 0.5, 1.5, 2.5, 0.25, 0.75, 9.995, 0.9999999999, 99.5, -0.001, 18446744073709549568.0, 18446744073709551616.0, 1e300, 5e-324,
    ] {
        fixed(x, &mut out);
    }

    for _ in 0..20000 {
        let digits = next(s) >> (next(s) % 64);
        let e = (next(s) % 60) as i64 - 30;
        parse(&format!("{digits}e{e}"), &mut out);
        parse(&format!("-{}.{}", digits % 1000000, next(s) >> (next(s) % 64)), &mut out);
        parse(&format!("{digits}.{}E+{}", next(s) % 100, next(s) % 320), &mut out);
        let half = (next(s) >> 10) | 0x20000000000001;
        parse(&format!("{half}"), &mut out);
        parse(&format!("{half}.5"), &mut out);
        parse(&format!("{:.10}", (half >> 1) as f64 / 1024.0), &mut out);
    }
    for i in 0..2000 {
        let half = (((next(s) >> 10) | 0x20000000000001) as u128) << (next(s) % 70);
        parse(&format!("{}", half - 1), &mut out);
        parse(&format!("{half}"), &mut out);
        parse(&format!("{half}.000000000000000000000000000001"), &mut out);
        let x = f64::from_bits((next(s) >> (2 + next(s) % 60)) & 0x007FFFFFFFFFFFFF);
        if i % 8 == 0 {
            parse(&format!("{x:.1074}"), &mut out);
        }
        parse(&format!("{x:.330}"), &mut out);
        parse(&format!("{}{}e-{}", next(s), next(s), 340 + next(s) % 30), &mut out);
        parse(&format!("{}{}e{}", next(s), next(s), 265 + next(s) % 10), &mut out);
    }
    for t in [
        "", "-", ".", "+.", "1.", ".5", "+7", "1e", "1e+", "e5", "1e5x", "0x10", "1_0", "--1", "0", "-0", "0e999", "inf", "-Infinity", "NaN", "nano",
        "1e400", "1e-400", "4.9e-324", "2.4703282292062327e-324", "2.4703282292062328e-324", "1.7976931348623157e308", "1.7976931348623159e308",
        "9007199254740993", "9007199254740993.0000000000000000000000000001", "100000000000000000000000000000000", "0.000000000000000000000000001",
        "1e99999999999999999999", "123456789012345678901234567890e-10", "12345678", "1234567.8", "12 3", "1.2.3", "18446744073709551615", "99999999999999999999",
    ] {
        parse(t, &mut out);
    }

    for i in 0..6000u64 {
        let n = next(s) % 140;
        let t = letters(s, n);
        let n = 1 + next(s) % (1 + i % 40);
        let w = letters(s, n);
        let at = t.find(&w).unwrap_or(999);
        write!(out, "{at} {} {} {} {} {} {} ", t.contains(&w), t.starts_with(&w), t.ends_with(&w), t < w, w < t, t == w).unwrap();
        for part in t.split(&w) {
            write!(out, "{part}|").unwrap();
        }
        writeln!(out, " {}", t.replace(&w, "-+-")).unwrap();
        if !t.is_empty() {
            next(s);
        }
    }
    writeln!(out, "a, , bc 0 äää").unwrap();
    out.push_str("<a><bc><><0123456789012345678901234567890123456789><last>");

    let values = ["", "a", "aa", "aaa", "aaaa", "ab", "aba", "ababa", "key=value=x", "=", "==", "=a", "a=", "äö", "äöä", "€ä€", "ö", "0123456789012345678=0123456789"];
    for t in values {
        for w in values {
            cut(t, w, &mut out);
        }
    }
    for _ in 0..3000 {
        let n = next(s) % 90;
        let t = letters(s, n);
        let n = next(s) % 24;
        let w = letters(s, n);
        cut(&t, &w, &mut out);
    }

    for b in 0..=255u8 {
        classes([b.is_ascii_digit(), b.is_ascii_hexdigit(), b.is_ascii_alphabetic(), b.is_ascii_alphanumeric(), b.is_ascii_uppercase(), b.is_ascii_lowercase()], &mut out);
    }
    for from in [0, 0x100, 0x2100, 0xFF00, 0x10000, 0x10FF00] {
        for i in 0..256 {
            let c = char::from_u32(from + i).unwrap();
            classes([c.is_ascii_digit(), c.is_ascii_hexdigit(), c.is_ascii_alphabetic(), c.is_ascii_alphanumeric(), c.is_ascii_uppercase(), c.is_ascii_lowercase()], &mut out);
        }
    }

    let mut all = String::new();
    for i in 0..4000u64 {
        let c = (next(s) % [0x7F, 0x7FF, 0xD7FF, 0x10FFFF][i as usize % 4]) as u32;
        all.extend(char::from_u32(c));
        let n = i % 300;
        if n <= i + 1 && n > 0 {
            next(s);
            next(s);
        }
    }
    let mut good = 0;
    for from in 0..400 {
        for n in 0..40 {
            good += std::str::from_utf8(&all.as_bytes()[from..from + n]).is_ok() as u32;
        }
    }
    writeln!(out, "{} {good}\n{all}", all.len()).unwrap();
    for t in ["", "a", "é", "€", "🦀", "aé€🦀z", "🦀€éa"] {
        indices(t, &mut out);
    }
    for (i, c) in all.char_indices() {
        write!(out, "{i}:{} ", c as u32).unwrap();
    }
    indices(&all[all.char_indices().last().unwrap().0..], &mut out);
    writeln!(out, "{:.1} {:.120} {:>8.1}", 1e300, -1.5, 2.5).unwrap();

    let others = [" ", "+", "-", "/", ":", "0", "a", "\n", "é", ".", "\t", "€"];
    for i in 0..40000u64 {
        let mut t = String::from(["-", "+", " -", "00", "", "", "", ""][next(s) as usize % 8]);
        let bad = next(s) % 60;
        for k in 0..i % 23 {
            if k == bad {
                t.push_str(others[next(s) as usize % 12]);
            } else {
                write!(t, "{}", next(s) % 10).unwrap();
            }
        }
        if next(s) % 9 == 0 {
            t.push_str(" \n");
        }
        whole(&t, &mut out);
    }
    for t in [
        "9223372036854775807", "9223372036854775808", "-9223372036854775808", "-9223372036854775809", "18446744073709551615", "18446744073709551616", "-", "+",
        "+-1", "-0", "",
    ] {
        whole(t, &mut out);
    }
    out
}

#[test]
fn text_functions_do_what_those_of_rust_do() {
    let dir = std::env::temp_dir().join(format!("pado_text_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("text.pa");
    std::fs::write(&src, SRC).unwrap();
    let expected = expected();
    for cpu in ["native", "x86-64-v2"] {
        let exe = dir.join(format!("text_{cpu}{}", std::env::consts::EXE_SUFFIX));
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", &format!("--target-cpu={cpu}"), src.to_str().unwrap(), "-o", exe.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let run = Command::new(&exe).output().unwrap();
        assert!(run.status.success(), "{cpu}: {}", String::from_utf8_lossy(&run.stderr));
        let found = String::from_utf8_lossy(&run.stdout);
        // Not one text of a megabyte in the message.
        for (i, (a, b)) in found.lines().zip(expected.lines()).enumerate() {
            assert_eq!(a, b, "{cpu}: line {i}");
        }
        assert_eq!(found.len(), expected.len(), "{cpu}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
