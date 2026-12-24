type Stats {
    objects: u64,
    arrays: u64,
    strings: u64,
    numbers: u64,
    bools: u64,
    nulls: u64,
    str_bytes: u64,
}

// What an escape stands for: `\\n` is 10. 0 = not a simple escape.
fn build_escape_table() -> Array[u8, 256] {
    var t: Array[u8, 256] = Array.filled(0u8)
    t[34] = 34u8
    t[47] = 47u8
    t[92] = 92u8
    t[98] = 8u8
    t[102] = 12u8
    t[110] = 10u8
    t[114] = 13u8
    t[116] = 9u8
    t
}

comptime let ESCAPE: Array[u8, 256] = build_escape_table()

// The value of a hex digit, 255 for other bytes.
fn build_hex_table() -> Array[u8, 256] {
    var t: Array[u8, 256] = Array.filled(255u8)
    for i in 0usize..10 {
        t[48 + i] = i.wrapping_to_u8()
    }
    for i in 0usize..6 {
        t[65 + i] = (10 + i).wrapping_to_u8()
        t[97 + i] = (10 + i).wrapping_to_u8()
    }
    t
}

comptime let HEX: Array[u8, 256] = build_hex_table()

comptime let POW10_U64: Array[u64, 19] = [
    1u64, 10u64, 100u64, 1000u64, 10000u64, 100000u64, 1000000u64, 10000000u64, 100000000u64, 1000000000u64,
    10000000000u64, 100000000000u64, 1000000000000u64, 10000000000000u64, 100000000000000u64,
    1000000000000000u64, 10000000000000000u64, 100000000000000000u64, 1000000000000000000u64,
]

comptime let POW10: Array[f64, 309] = [
    1.0e0, 1.0e1, 1.0e2, 1.0e3, 1.0e4, 1.0e5, 1.0e6, 1.0e7, 1.0e8, 1.0e9,
    1.0e10, 1.0e11, 1.0e12, 1.0e13, 1.0e14, 1.0e15, 1.0e16, 1.0e17, 1.0e18, 1.0e19,
    1.0e20, 1.0e21, 1.0e22, 1.0e23, 1.0e24, 1.0e25, 1.0e26, 1.0e27, 1.0e28, 1.0e29,
    1.0e30, 1.0e31, 1.0e32, 1.0e33, 1.0e34, 1.0e35, 1.0e36, 1.0e37, 1.0e38, 1.0e39,
    1.0e40, 1.0e41, 1.0e42, 1.0e43, 1.0e44, 1.0e45, 1.0e46, 1.0e47, 1.0e48, 1.0e49,
    1.0e50, 1.0e51, 1.0e52, 1.0e53, 1.0e54, 1.0e55, 1.0e56, 1.0e57, 1.0e58, 1.0e59,
    1.0e60, 1.0e61, 1.0e62, 1.0e63, 1.0e64, 1.0e65, 1.0e66, 1.0e67, 1.0e68, 1.0e69,
    1.0e70, 1.0e71, 1.0e72, 1.0e73, 1.0e74, 1.0e75, 1.0e76, 1.0e77, 1.0e78, 1.0e79,
    1.0e80, 1.0e81, 1.0e82, 1.0e83, 1.0e84, 1.0e85, 1.0e86, 1.0e87, 1.0e88, 1.0e89,
    1.0e90, 1.0e91, 1.0e92, 1.0e93, 1.0e94, 1.0e95, 1.0e96, 1.0e97, 1.0e98, 1.0e99,
    1.0e100, 1.0e101, 1.0e102, 1.0e103, 1.0e104, 1.0e105, 1.0e106, 1.0e107, 1.0e108, 1.0e109,
    1.0e110, 1.0e111, 1.0e112, 1.0e113, 1.0e114, 1.0e115, 1.0e116, 1.0e117, 1.0e118, 1.0e119,
    1.0e120, 1.0e121, 1.0e122, 1.0e123, 1.0e124, 1.0e125, 1.0e126, 1.0e127, 1.0e128, 1.0e129,
    1.0e130, 1.0e131, 1.0e132, 1.0e133, 1.0e134, 1.0e135, 1.0e136, 1.0e137, 1.0e138, 1.0e139,
    1.0e140, 1.0e141, 1.0e142, 1.0e143, 1.0e144, 1.0e145, 1.0e146, 1.0e147, 1.0e148, 1.0e149,
    1.0e150, 1.0e151, 1.0e152, 1.0e153, 1.0e154, 1.0e155, 1.0e156, 1.0e157, 1.0e158, 1.0e159,
    1.0e160, 1.0e161, 1.0e162, 1.0e163, 1.0e164, 1.0e165, 1.0e166, 1.0e167, 1.0e168, 1.0e169,
    1.0e170, 1.0e171, 1.0e172, 1.0e173, 1.0e174, 1.0e175, 1.0e176, 1.0e177, 1.0e178, 1.0e179,
    1.0e180, 1.0e181, 1.0e182, 1.0e183, 1.0e184, 1.0e185, 1.0e186, 1.0e187, 1.0e188, 1.0e189,
    1.0e190, 1.0e191, 1.0e192, 1.0e193, 1.0e194, 1.0e195, 1.0e196, 1.0e197, 1.0e198, 1.0e199,
    1.0e200, 1.0e201, 1.0e202, 1.0e203, 1.0e204, 1.0e205, 1.0e206, 1.0e207, 1.0e208, 1.0e209,
    1.0e210, 1.0e211, 1.0e212, 1.0e213, 1.0e214, 1.0e215, 1.0e216, 1.0e217, 1.0e218, 1.0e219,
    1.0e220, 1.0e221, 1.0e222, 1.0e223, 1.0e224, 1.0e225, 1.0e226, 1.0e227, 1.0e228, 1.0e229,
    1.0e230, 1.0e231, 1.0e232, 1.0e233, 1.0e234, 1.0e235, 1.0e236, 1.0e237, 1.0e238, 1.0e239,
    1.0e240, 1.0e241, 1.0e242, 1.0e243, 1.0e244, 1.0e245, 1.0e246, 1.0e247, 1.0e248, 1.0e249,
    1.0e250, 1.0e251, 1.0e252, 1.0e253, 1.0e254, 1.0e255, 1.0e256, 1.0e257, 1.0e258, 1.0e259,
    1.0e260, 1.0e261, 1.0e262, 1.0e263, 1.0e264, 1.0e265, 1.0e266, 1.0e267, 1.0e268, 1.0e269,
    1.0e270, 1.0e271, 1.0e272, 1.0e273, 1.0e274, 1.0e275, 1.0e276, 1.0e277, 1.0e278, 1.0e279,
    1.0e280, 1.0e281, 1.0e282, 1.0e283, 1.0e284, 1.0e285, 1.0e286, 1.0e287, 1.0e288, 1.0e289,
    1.0e290, 1.0e291, 1.0e292, 1.0e293, 1.0e294, 1.0e295, 1.0e296, 1.0e297, 1.0e298, 1.0e299,
    1.0e300, 1.0e301, 1.0e302, 1.0e303, 1.0e304, 1.0e305, 1.0e306, 1.0e307, 1.0e308
]

// `serde_json` stops at this depth too.
comptime let MAX_DEPTH: usize = 127

// The byte at `at`, or 0 behind the end, which is no part of any JSON token.
fn byte_at(s: Slice[u8], at: usize) -> u8 {
    if at < s.len() { s[at] } else { 0u8 }
}

// The next byte that is not white space. Compact input has none, so that is asked first.
fn next_token(s: Slice[u8], at: usize) -> usize {
    if byte_at(s, at) > 32u8 { at } else { Str.skip_ascii_ws(s, at) }
}

// Behind the byte `b`, with white space in front of it or not. Stops the program without it.
fn behind(s: Slice[u8], at: usize, b: u8) -> usize {
    if byte_at(s, at) == b {
        return at + 1
    }
    let pos = Str.skip_ascii_ws(s, at)
    assert(byte_at(s, pos) == b)
    pos + 1
}

// Whether `significand * 10 + digit` is a `u64`.
fn fits(significand: u64, digit: u64) -> bool {
    significand < 1844674407370955161u64 || (significand == 1844674407370955161u64 && digit <= 5u64)
}

fn is_digit(b: u8) -> bool {
    b.wrapping_sub(48u8) <= 9u8
}

// The number that the digits in `s[at..at + n]` are, up to 18 of them.
fn digits(s: Slice[u8], at: usize, n: usize) -> u64 {
    let (first, _) = u64.from_le_bytes(s, checked at).leading_digits()
    if n <= 8 { first } else { more_digits(s, at + 8, n - 8, first) }
}

@cold
fn more_digits(s: Slice[u8], at: usize, n: usize, first: u64) -> u64 {
    let pow10 = POW10_U64
    let (second, _) = u64.from_le_bytes(s, checked at).leading_digits()
    if n <= 8 {
        return first * pow10[checked n] + second
    }
    let (third, _) = u64.from_le_bytes(s, checked at + 8).leading_digits()
    (first * 100000000u64 + second) * pow10[checked n - 8] + third
}

fn parse_hex4(s: Slice[u8], at: usize) -> u32 {
    let hex = HEX
    let a = hex[byte_at(s, at).to_usize()].to_u32()
    let b = hex[byte_at(s, at + 1).to_usize()].to_u32()
    let c = hex[byte_at(s, at + 2).to_usize()].to_u32()
    let d = hex[byte_at(s, at + 3).to_usize()].to_u32()
    assert((a | b | c | d) < 16u32)
    (a << 12u32) | (b << 8u32) | (c << 4u32) | d
}

// `significand * 10^exponent` in the way `serde_json` computes it, so that both get the same bits.
// Up to 2^53 and 10^22 that is the closest `f64`.
fn to_float(significand: u64, exponent: i64) -> f64 {
    let pow10 = POW10
    var f = significand.to_f64()
    var e = exponent
    while e < -308 && f != 0.0 {
        f = f / 1.0e308
        e += 308
    }
    if f == 0.0 {
        return f
    }
    assert(e <= 308)
    if e < 0 {
        return f / pow10[checked (-e).wrapping_to_usize()]
    }
    f = f * pow10[checked e.wrapping_to_usize()]
    assert(f <= 1.7976931348623157e308)
    f
}

type Parser {
    stats: Stats,
    // The last number, so that no conversion is left out.
    number: f64,
    scratch: List[u8],
}

// Every `parse_` function starts at a position and returns the one behind what it read.
// UTF-8 is checked in the strings: the grammar has no other place for bytes above 127.
impl Parser {
    fn new() -> Parser {
        Parser(
            stats: Stats(
                objects: 0u64,
                arrays: 0u64,
                strings: 0u64,
                numbers: 0u64,
                bools: 0u64,
                nulls: 0u64,
                str_bytes: 0u64,
            ),
            number: 0.0,
            scratch: List[u8].filled(256, 0u8),
        )
    }

    // `at` is behind the opening quote.
    fn parse_string(inout self, s: Slice[u8], at: usize) -> usize {
        let (end, is_plain) = Str.find_quote(s, at)
        if !is_plain || end >= s.len() {
            return self.parse_other_string(s, at, end)
        }
        self.stats.strings += 1u64
        self.stats.str_bytes += (end - at).to_u64()
        end + 1
    }

    // Text with something that is not plain in front of the first quote, which is at `end`.
    @cold
    fn parse_other_string(inout self, s: Slice[u8], at: usize, end: usize) -> usize {
        if at >= 3 && end - at < 32 && at + 32 <= s.len() {
            let v = Simd[u8, 32].load(s, checked at)
            // Up to the quote: UTF-8 is wrong there if a character is cut off.
            let text = (1u64 << (end - at + 1).to_u64()) - 1u64
            let escapes = ((v == Simd[u8, 32].splat(92u8)) | (v < Simd[u8, 32].splat(32u8))).to_bitmask()
            if (escapes & text) == 0u64 {
                assert((Str.utf8_errors(s, checked at) & text) == 0u64)
                self.stats.strings += 1u64
                self.stats.str_bytes += (end - at).to_u64()
                return end + 1
            }
        }
        self.parse_escaped(s, at)
    }

    // Any string: the text with its escapes replaced goes to `scratch`.
    @cold
    fn parse_escaped(inout self, s: Slice[u8], at: usize) -> usize {
        let escape = ESCAPE
        var pos = at
        var out = 0usize
        // The next `left` bytes were looked at: a bit for each one that is not plain text.
        var special = 0u64
        var left = 0usize
        var is_ascii = true
        loop {
            if self.scratch.len() < out + 40 {
                let more = self.scratch.len()
                self.scratch.extend_from_slice(List[u8].filled(more, 0u8)[..])
            }
            if pos + 32 <= s.len() {
                let v = Simd[u8, 32].load(s, checked pos)
                v.store(&self.scratch, checked out)
                if left == 0 {
                    is_ascii = is_ascii & (v < Simd[u8, 32].splat(128u8)).all()
                    special = ((v == Simd[u8, 32].splat(34u8)) | (v == Simd[u8, 32].splat(92u8)) | (v < Simd[u8, 32].splat(32u8))).to_bitmask()
                    left = 32
                }
                if special == 0u64 {
                    pos += left
                    out += left
                    left = 0
                    continue
                }
                let n = special.trailing_zeros().to_usize()
                pos += n
                out += n
                // Behind an escape of two bytes.
                left = if n + 2 < left { left - n - 2 } else { 0 }
                special = (special >> n.to_u64()) >> 2u64
            }
            let b = byte_at(s, pos)
            pos += 1
            if b == 92u8 {
                let e = byte_at(s, pos)
                pos += 1
                let c = escape[e.to_usize()]
                if c != 0u8 {
                    self.scratch[checked out] = c
                    out += 1
                } else {
                    assert(e == 117u8)
                    left = 0
                    var cp = parse_hex4(s, pos)
                    pos += 4
                    if (cp & 0xF800u32) == 0xD800u32 {
                        assert(cp < 0xDC00u32 && byte_at(s, pos) == 92u8 && byte_at(s, pos + 1) == 117u8)
                        let low = parse_hex4(s, pos + 2)
                        pos += 6
                        assert(low >= 0xDC00u32 && low <= 0xDFFFu32)
                        cp = 0x10000u32 + ((cp - 0xD800u32) << 10u32) + (low - 0xDC00u32)
                    }
                    out = self.put_char(cp, out)
                }
            } else if b == 34u8 {
                self.stats.strings += 1u64
                self.stats.str_bytes += out.to_u64()
                // An escape is no part of a character, so the text can be checked as it is written.
                assert(is_ascii || Str.try_from_utf8(s[checked at..pos - 1]).is_ok())
                return pos
            } else {
                assert(b >= 32u8)
                is_ascii = is_ascii & (b < 128u8)
                self.scratch[checked out] = b
                out += 1
                left = 0
            }
        }
    }

    // Writes `cp` as UTF-8 to `scratch`.
    fn put_char(inout self, cp: u32, at: usize) -> usize {
        if cp < 0x80u32 {
            self.scratch[checked at] = cp.wrapping_to_u8()
            return at + 1
        }
        if cp < 0x800u32 {
            self.scratch[checked at] = (0xC0u32 | (cp >> 6u32)).wrapping_to_u8()
            self.scratch[checked at + 1] = (0x80u32 | (cp & 63u32)).wrapping_to_u8()
            return at + 2
        }
        if cp < 0x10000u32 {
            self.scratch[checked at] = (0xE0u32 | (cp >> 12u32)).wrapping_to_u8()
            self.scratch[checked at + 1] = (0x80u32 | ((cp >> 6u32) & 63u32)).wrapping_to_u8()
            self.scratch[checked at + 2] = (0x80u32 | (cp & 63u32)).wrapping_to_u8()
            return at + 3
        }
        self.scratch[checked at] = (0xF0u32 | (cp >> 18u32)).wrapping_to_u8()
        self.scratch[checked at + 1] = (0x80u32 | ((cp >> 12u32) & 63u32)).wrapping_to_u8()
        self.scratch[checked at + 2] = (0x80u32 | ((cp >> 6u32) & 63u32)).wrapping_to_u8()
        self.scratch[checked at + 3] = (0x80u32 | (cp & 63u32)).wrapping_to_u8()
        at + 4
    }

    // Up to 18 digits, with a point or not. One mask gives both ends, so that the next position does
    // not wait for two loads. The rest is for `parse_long_number`.
    fn parse_number(inout self, s: Slice[u8], at: usize) -> usize {
        let is_negative = byte_at(s, at) == 45u8
        let start = if is_negative { at + 1 } else { at }
        if start + 48 <= s.len() {
            let v = Simd[u8, 32].load(s, checked start) - Simd[u8, 32].splat(48u8)
            let others = (v > Simd[u8, 32].splat(9u8)).to_bitmask() | 0x100000000u64
            let n = others.trailing_zeros().to_usize()
            let dot = start + n
            let after = s[checked dot]
            // One zero at the start is a digit, but no more follow it.
            if (n >= 1) & (n <= 18) & ((n == 1) | (s[checked start] != 48u8)) {
                if after == 46u8 {
                    let end = start + (others & (others - 1u64)).trailing_zeros().to_usize()
                    let m = end - dot - 1
                    if (m >= 1) & (n + m <= 18) & ((byte_at(s, end) | 32u8) != 101u8) {
                        let pow10 = POW10
                        let scale = POW10_U64
                        let all = digits(s, start, n) * scale[checked m] + digits(s, dot + 1, m)
                        let f = all.wrapping_to_i64().to_f64() / pow10[checked m]
                        self.number = if is_negative { -f } else { f }
                        self.stats.numbers += 1u64
                        return end
                    }
                } else if (after | 32u8) != 101u8 {
                    let f = digits(s, start, n).wrapping_to_i64().to_f64()
                    self.number = if is_negative { -f } else { f }
                    self.stats.numbers += 1u64
                    return dot
                }
            }
        }
        self.parse_long_number(s, at)
    }

    @cold
    fn parse_long_number(inout self, s: Slice[u8], at: usize) -> usize {
        var pos = at
        let is_negative = byte_at(s, pos) == 45u8
        if is_negative {
            pos += 1
        }
        assert(is_digit(byte_at(s, pos)))
        assert(byte_at(s, pos) != 48u8 || !is_digit(byte_at(s, pos + 1)))
        // The digits that fit in a `u64`; the ones behind them count only for the exponent.
        var significand = 0u64
        var exponent = 0
        var is_full = false
        var is_float = false
        while is_digit(byte_at(s, pos)) {
            let digit = (byte_at(s, pos) - 48u8).to_u64()
            if is_full || !fits(significand, digit) {
                is_full = true
                is_float = true
                exponent += 1
            } else {
                significand = significand * 10u64 + digit
            }
            pos += 1
        }
        if byte_at(s, pos) == 46u8 {
            is_float = true
            pos += 1
            assert(is_digit(byte_at(s, pos)))
            while is_digit(byte_at(s, pos)) {
                let digit = (byte_at(s, pos) - 48u8).to_u64()
                if is_full || !fits(significand, digit) {
                    is_full = true
                } else {
                    significand = significand * 10u64 + digit
                    exponent -= 1
                }
                pos += 1
            }
        }
        if (byte_at(s, pos) | 32u8) == 101u8 {
            is_float = true
            pos += 1
            let sign = byte_at(s, pos)
            if sign == 43u8 || sign == 45u8 {
                pos += 1
            }
            assert(is_digit(byte_at(s, pos)))
            var e = 0
            while is_digit(byte_at(s, pos)) {
                if e < 100000000000 {
                    e = e * 10 + (byte_at(s, pos) - 48u8).to_i64()
                }
                pos += 1
            }
            exponent += if sign == 45u8 { -e } else { e }
        }
        let f = if is_float { to_float(significand, exponent) } else { significand.to_f64() }
        self.number = if is_negative { -f } else { f }
        self.stats.numbers += 1u64
        pos
    }

    // `at` is where the key starts. Returns where its value does.
    fn parse_key(inout self, s: Slice[u8], at: usize) -> usize {
        behind(s, self.parse_string(s, behind(s, at, 34u8)), 58u8)
    }

    fn parse_value(inout self, s: Slice[u8], at: usize) -> usize {
        var pos = at
        // The array or object that `pos` is in, and the ones around it: `true` for an object.
        var in_object = false
        var outer: Array[bool, 128] = Array.filled(false)
        var depth = 0usize
        loop {
            var b = byte_at(s, pos)
            if b <= 32u8 {
                pos = Str.skip_ascii_ws(s, pos)
                b = byte_at(s, pos)
            }
            if b == 34u8 {
                pos = self.parse_string(s, pos + 1)
            } else if b == 123u8 || b == 91u8 {
                assert(depth < MAX_DEPTH)
                outer[depth & 127] = in_object
                depth += 1
                in_object = b == 123u8
                pos = next_token(s, pos + 1)
                if in_object {
                    self.stats.objects += 1u64
                    if byte_at(s, pos) != 125u8 {
                        pos = self.parse_key(s, pos)
                        continue
                    }
                } else {
                    self.stats.arrays += 1u64
                    if byte_at(s, pos) != 93u8 {
                        continue
                    }
                }
                // Empty: closed below.
            } else if b == 116u8 {
                assert(byte_at(s, pos + 1) == 114u8 && byte_at(s, pos + 2) == 117u8 && byte_at(s, pos + 3) == 101u8)
                self.stats.bools += 1u64
                pos += 4
            } else if b == 102u8 {
                assert(byte_at(s, pos + 1) == 97u8 && byte_at(s, pos + 2) == 108u8 && byte_at(s, pos + 3) == 115u8 && byte_at(s, pos + 4) == 101u8)
                self.stats.bools += 1u64
                pos += 5
            } else if b == 110u8 {
                assert(byte_at(s, pos + 1) == 117u8 && byte_at(s, pos + 2) == 108u8 && byte_at(s, pos + 3) == 108u8)
                self.stats.nulls += 1u64
                pos += 4
            } else {
                pos = self.parse_number(s, pos)
            }
            // Behind a value: the next one, or the end of what it is in.
            loop {
                if depth == 0 {
                    return pos
                }
                var c = byte_at(s, pos)
                if c <= 32u8 {
                    pos = Str.skip_ascii_ws(s, pos)
                    c = byte_at(s, pos)
                }
                pos += 1
                if c == 44u8 {
                    if in_object {
                        pos = self.parse_key(s, pos)
                    }
                    break
                }
                let end = if in_object { 125u8 } else { 93u8 }
                assert(c == end)
                depth -= 1
                in_object = outer[depth & 127]
            }
        }
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() >= 2usize)
    let iters = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1usize) } else { 1usize }
    let raw = io.read_file_bytes(args[1usize].as_str()).unwrap()
    let raw_slice = raw.as_slice()

    var last_stats = Stats(
        objects: 0u64,
        arrays: 0u64,
        strings: 0u64,
        numbers: 0u64,
        bools: 0u64,
        nulls: 0u64,
        str_bytes: 0u64,
    )
    var it: usize = 0usize
    while it < iters {
        var p = Parser.new()
        let end = p.parse_value(raw_slice, 0)
        assert(next_token(raw_slice, end) == raw_slice.len())
        assert(p.number == p.number)
        last_stats = p.stats
        it += 1usize
    }

    let st = last_stats
    let out = f"objects={st.objects} arrays={st.arrays} strings={st.strings} numbers={st.numbers} bools={st.bools} nulls={st.nulls} str_bytes={st.str_bytes}\n".to_string()
    io.print(out.as_str())
}
