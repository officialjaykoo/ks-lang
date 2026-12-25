// Text as `{:?}` and `{}` of Rust write it, which the messages of the parser contain. `{x:?}` of KS leaves
// control characters as they are, and `{x}` of an `f64` has 6 digits.

fn push_unicode_escape(c: char, inout buf: String) {
    buf.write_format(f"\\u{{{c.to_u32():x}}}")
}

// Whether Rust writes `c` as `\u{..}`: control and format characters, those for private use, and the marks of
// the common blocks that belong to the character before them.
fn is_escaped(c: char) -> bool {
    let n = c.to_u32()
    if n < 0x300u32 {
        return n < 0x20u32 || (n >= 0x7Fu32 && n < 0xA1u32) || n == 0xADu32
    }
    n < 0x370u32 ||
        (n >= 0x2000u32 && n <= 0x200Fu32) ||
        (n >= 0x2028u32 && n <= 0x202Fu32) ||
        (n >= 0x205Fu32 && n <= 0x206Fu32) ||
        (n >= 0x20D0u32 && n <= 0x20F0u32) ||
        n == 0x3000u32 ||
        (n >= 0xE000u32 && n <= 0xF8FFu32) ||
        (n >= 0xFE00u32 && n <= 0xFE0Fu32) ||
        n == 0xFEFFu32 ||
        n >= 0xE0000u32
}

// `c.escape_debug()`, but `'` and `"` only if they are asked for.
fn push_escaped(c: char, single: bool, double: bool, inout buf: String) {
    match c {
        '\0' => buf.push_str("\\0"),
        '\n' => buf.push_str("\\n"),
        '\r' => buf.push_str("\\r"),
        '\t' => buf.push_str("\\t"),
        '\\' => buf.push_str("\\\\"),
        '\'' => buf.push_str(if single { "\\'" } else { "'" }),
        '"' => buf.push_str(if double { "\\\"" } else { "\"" }),
        _ => {
            if is_escaped(c) { push_unicode_escape(c, &buf) } else { buf.push(c) }
        }
    }
}

pub fn escape_debug(c: char) -> String {
    var buf = String.new()
    push_escaped(c, true, true, &buf)
    buf
}

pub fn debug_char(c: char, inout buf: String) {
    buf.push('\'')
    push_escaped(c, true, false, &buf)
    buf.push('\'')
}

pub fn debug_str(s: Str, inout buf: String) {
    buf.push('"')
    for c in s.chars() {
        push_escaped(c, false, true, &buf)
    }
    buf.push('"')
}

// The fewest digits that give `v` again, and where the point is: `0.DIGITS * 10^point`. For `v > 0`.
fn shortest_digits(v: f64) -> (String, i64) {
    let exact = f"{v:.1074}".to_string()
    let whole = exact.find(".").unwrap()
    var point = whole.wrapping_to_i64()
    var digits = List[u8].new()
    for b in exact.bytes() {
        if b == 46u8 { continue }
        if digits.is_empty() && b == 48u8 {
            point -= 1
            continue
        }
        digits.push(b)
    }
    var n = 1usize
    while true {
        var rounded = String.new()
        var (first, at) = (digits[checked ..n].iter().collect[List[u8]](), point)
        round_up(digits[..], n, &first, &at)
        for b in first { rounded.push(b.to_u32().try_to_char().unwrap()) }
        if n >= 17 || f"0.{rounded}e{at}".to_string().try_parse_f64().unwrap() == v {
            return (rounded, at)
        }
        n += 1
    }
    (String.new(), 0)
}

// Rounds the first `n` of `digits`, which are in `first`, by those behind them.
fn round_up(digits: Slice[u8], n: usize, inout first: List[u8], inout point: i64) {
    if n >= digits.len() || digits[n] < 53u8 {
        return
    }
    let is_half = digits[n] == 53u8 && digits[checked n + 1..].iter().all(fn(b) => b == 48u8)
    if is_half && first[checked n - 1] % 2 == 0 {
        return
    }
    var i = n
    while i > 0 {
        i -= 1
        if first[checked i] < 57u8 {
            first[checked i] += 1
            return
        }
        first[checked i] = 48u8
    }
    first.insert(0, 49u8)
    let _ = first.pop()
    point += 1
}

// `v` without an exponent; `.0` behind a whole number if `is_debug`.
fn push_plain(v: f64, is_debug: bool, inout buf: String) {
    let (digits, point) = if v == 0.0 { ("0".to_string(), 1) } else { shortest_digits(v) }
    var trimmed = digits.as_str()
    while trimmed.byte_len() > 1 && trimmed.ends_with("0") {
        trimmed = trimmed[checked ..trimmed.byte_len() - 1]
    }
    let len = trimmed.byte_len().wrapping_to_i64()
    if point <= 0 {
        buf.push_str("0.")
        for _ in point..0 { buf.push('0') }
        buf.push_str(trimmed)
    } else if point >= len {
        buf.push_str(trimmed)
        for _ in len..point { buf.push('0') }
        if is_debug { buf.push_str(".0") }
    } else {
        let at = point.wrapping_to_usize()
        buf.push_str(trimmed[checked ..at])
        buf.push('.')
        buf.push_str(trimmed[checked at..])
    }
}

// `{v}` of Rust, for a literal, which has no sign.
pub fn show_f64(v: f64) -> String {
    var buf = String.new()
    if v > 1.0e308 && v == v + v { buf.push_str("inf") } else { push_plain(v, false, &buf) }
    buf
}

// `{v:?}` of Rust, for a literal, which has no sign.
pub fn debug_f64(v: f64, inout buf: String) {
    if v > 1.0e308 && v == v + v {
        buf.push_str("inf")
        return
    }
    if v == 0.0 || (v >= 1.0e-4 && v < 1.0e16) {
        push_plain(v, true, &buf)
        return
    }
    let (digits, point) = shortest_digits(v)
    buf.push_str(digits[checked ..1])
    var rest = digits[checked 1..]
    while rest.ends_with("0") {
        rest = rest[checked ..rest.byte_len() - 1]
    }
    if !rest.is_empty() { buf.write_format(f".{rest}") }
    buf.write_format(f"e{point - 1}")
}

@test
fn test_floats() {
    let samples = ["0.1", "1.0", "0.30000000000000004", "123456789.125", "0.00001", "1e16", "1.5e-7", "1.7976931348623157e308", "5e-324", "1e23", "9007199254740993e0"]
    for t in samples[..] {
        var buf = String.new()
        debug_f64(t.try_parse_f64().unwrap(), &buf)
        let want = if t == "9007199254740993e0" { "9007199254740992.0" } else if t == "0.00001" { "1e-5" } else { t }
        assert(buf.as_str() == want)
    }
    assert(show_f64(1.0e23).as_str() == "100000000000000000000000")
    assert(show_f64(2.0).as_str() == "2")
}
