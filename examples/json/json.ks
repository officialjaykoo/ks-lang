// RFC 8259 JSON Parser (Stage 4.1)
//
// An example, and a test of the compiler. Programs use the package that came from it: `ksc doc json`.
//
// Combines all three Stage 4.1 pillars:
//   1. SIMD UTF-8 validation (`Str.try_from_utf8` -> 32B ASCII + 16B Keiser-Lemire)
//   2. 32-byte SIMD scans of strings, white space and digits (`Str.find_quote`, `Str.skip_ascii_ws`)
//   3. `loop { match state { ... } }` compiled via MIR Direct State-Machine Jumps
//
// Zero per-node heap allocations: values live in a flat Tape (`List[JsonNode]`)
// with O(1) subtree-skip pointers on containers, and unescaped strings are zero-copy
// slices into the input `Str`.

pub fn tag_null() -> u8 { 0u8 }
pub fn tag_bool() -> u8 { 1u8 }
pub fn tag_int() -> u8 { 2u8 }
pub fn tag_float() -> u8 { 3u8 }
pub fn tag_str_raw() -> u8 { 4u8 }
pub fn tag_str_esc() -> u8 { 5u8 }
pub fn tag_array() -> u8 { 6u8 }
pub fn tag_object() -> u8 { 7u8 }

pub type JsonError {
    pub pos: usize,
    pub code: i64,
}

@derive(Copy)
pub type JsonNode {
    tag: u8,
    a: u64,
    b: u64,
}

pub type JsonDoc {
    nodes: List[JsonNode],
    ints: List[i64],
    floats: List[f64],
    unescaped: String,
}

enum ParseState {
    Value,
    AfterValue,
    ObjFirstKey,
    ObjKey,
    ObjColon,
    ArrFirst,
    ArrNext,
    Done,
}

fn frame_array() -> u8 { 0u8 }
fn frame_object() -> u8 { 1u8 }
fn max_depth() -> usize { 512usize }

@derive(Copy)
type ContainerFrame {
    kind: u8,
    node_idx: usize,
    count: u64,
}

// Indexes into the lists come from the caller or from the nodes, so they are `checked`.
impl JsonDoc {
    pub fn root(self) -> usize {
        0usize
    }

    pub fn node_count(self) -> usize {
        self.nodes.len()
    }

    pub fn tag(self, idx: usize) -> u8 {
        self.nodes[checked idx].tag
    }

    pub fn is_null(self, idx: usize) -> bool {
        self.nodes[checked idx].tag == tag_null()
    }

    pub fn as_bool(self, idx: usize) -> Option[bool] {
        let n = self.nodes[checked idx]
        if n.tag != tag_bool() {
            return None
        }
        Some(n.a != 0u64)
    }

    pub fn as_i64(self, idx: usize) -> Option[i64] {
        let n = self.nodes[checked idx]
        if n.tag != tag_int() {
            return None
        }
        Some(self.ints[checked n.a.to_usize()])
    }

    pub fn as_f64(self, idx: usize) -> Option[f64] {
        let n = self.nodes[checked idx]
        if n.tag == tag_float() {
            return Some(self.floats[checked n.a.to_usize()])
        }
        if n.tag == tag_int() {
            return Some(self.ints[checked n.a.to_usize()].to_f64())
        }
        None
    }

    pub fn as_str(self, idx: usize, src: Str) -> Option[Str] {
        let n = self.nodes[checked idx]
        if n.tag == tag_str_raw() {
            let off = n.a.to_usize()
            let len = n.b.to_usize()
            return Some(src[checked off..off + len])
        }
        if n.tag == tag_str_esc() {
            let off = n.a.to_usize()
            let len = n.b.to_usize()
            let u = self.unescaped.as_str()
            return Some(u[checked off..off + len])
        }
        None
    }

    pub fn len(self, idx: usize) -> usize {
        let n = self.nodes[checked idx]
        if n.tag == tag_array() || n.tag == tag_object() {
            return n.a.to_usize()
        }
        0usize
    }

    pub fn next_sibling(self, idx: usize) -> usize {
        let n = self.nodes[checked idx]
        if n.tag == tag_array() || n.tag == tag_object() {
            return n.b.to_usize()
        }
        idx + 1usize
    }

    pub fn at(self, arr_idx: usize, elem_i: usize) -> Option[usize] {
        let arr = self.nodes[checked arr_idx]
        if arr.tag != tag_array() || elem_i >= arr.a.to_usize() {
            return None
        }
        var cur = arr_idx + 1usize
        var k: usize = 0usize
        while k < elem_i {
            cur = self.next_sibling(cur)
            k += 1usize
        }
        Some(cur)
    }

    pub fn get(self, obj_idx: usize, src: Str, key: Str) -> Option[usize] {
        let obj = self.nodes[checked obj_idx]
        if obj.tag != tag_object() {
            return None
        }
        let pairs = obj.a.to_usize()
        var cur = obj_idx + 1usize
        var k: usize = 0usize
        while k < pairs {
            let key_ok = match self.as_str(cur, src) {
                Some(ks) => ks == key,
                None => false,
            }
            let val_idx = cur + 1usize
            if key_ok {
                return Some(val_idx)
            }
            cur = self.next_sibling(val_idx)
            k += 1usize
        }
        None
    }
}

fn hex_digit(c: u8) -> i64 {
    if c >= 48u8 && c <= 57u8 {
        return (c - 48u8).to_i64()
    }
    if c >= 97u8 && c <= 102u8 {
        return (c - 97u8).to_i64() + 10
    }
    if c >= 65u8 && c <= 70u8 {
        return (c - 65u8).to_i64() + 10
    }
    - 1
}

fn parse_hex4(bytes: Slice[u8], pos: usize) -> i64 requires pos <= bytes.len() {
    if pos + 4usize > bytes.len() {
        return -1
    }
    let d0 = hex_digit(bytes[pos])
    let d1 = hex_digit(bytes[pos + 1usize])
    let d2 = hex_digit(bytes[pos + 2usize])
    let d3 = hex_digit(bytes[pos + 3usize])
    if d0 < 0 || d1 < 0 || d2 < 0 || d3 < 0 {
        return -1
    }
    (d0 << 12) | (d1 << 8) | (d2 << 4) | d3
}

fn push_utf8_codepoint(inout out: Bytes, cp: i64) {
    if cp < 0x80 {
        out.push(cp.wrapping_to_u8())
    } else if cp < 0x800 {
        out.push((0xC0 | (cp >> 6)).wrapping_to_u8())
        out.push((0x80 | (cp & 0x3F)).wrapping_to_u8())
    } else if cp < 0x10000 {
        out.push((0xE0 | (cp >> 12)).wrapping_to_u8())
        out.push((0x80 | ((cp >> 6) & 0x3F)).wrapping_to_u8())
        out.push((0x80 | (cp & 0x3F)).wrapping_to_u8())
    } else {
        out.push((0xF0 | (cp >> 18)).wrapping_to_u8())
        out.push((0x80 | ((cp >> 12) & 0x3F)).wrapping_to_u8())
        out.push((0x80 | ((cp >> 6) & 0x3F)).wrapping_to_u8())
        out.push((0x80 | (cp & 0x3F)).wrapping_to_u8())
    }
}

/// The first `"`, `\` or control character from `start` on, or `bytes.len()`.
fn special_at(bytes: Slice[u8], start: usize) -> usize {
    var i = start
    while i + 32usize <= bytes.len() {
        let v = Simd[u8, 32].load(bytes, checked i)
        let hit = ((v == Simd[u8, 32].splat(34u8)) | (v == Simd[u8, 32].splat(92u8)) | (v < Simd[u8, 32].splat(0x20u8))).to_bitmask()
        if hit != 0u64 {
            return i + hit.trailing_zeros().to_usize()
        }
        i += 32usize
    }
    while i < bytes.len() && bytes[i] != 34u8 && bytes[i] != 92u8 && bytes[i] >= 0x20u8 {
        i += 1usize
    }
    i
}

/// Scans a JSON string starting at the opening `"` (`pos`) and returns `(next_pos, node)`.
fn parse_string(
    bytes: Slice[u8],
    start_pos: usize,
    inout unescaped: Bytes,
) -> Result[(usize, JsonNode), JsonError] {
    let content_start = start_pos + 1usize
    let (end, is_plain) = Str.find_quote(bytes, content_start)
    if is_plain && end < bytes.len() {
        return Ok((end + 1usize, JsonNode(tag: tag_str_raw(), a: content_start.to_u64(), b: (end - content_start).to_u64())))
    }
    parse_other_string(bytes, start_pos, &unescaped)
}

/// Any string: with escapes, characters that are not ASCII, or an error.
@cold
fn parse_other_string(
    bytes: Slice[u8],
    start_pos: usize,
    inout unescaped: Bytes,
) -> Result[(usize, JsonNode), JsonError] {
    let n = bytes.len()
    let content_start = start_pos + 1usize
    var i = special_at(bytes, content_start)
    if i < n && bytes[i] == 34u8 {
        return Ok((i + 1usize, JsonNode(tag: tag_str_raw(), a: content_start.to_u64(), b: (i - content_start).to_u64())))
    }

    // The string has escapes: its text without them goes to `unescaped`.
    let esc_start = unescaped.len()
    var from = content_start
    while i < n {
        unescaped.push_slice(bytes[checked from..i])
        let c = bytes[i]
        if c == 34u8 {
            let esc_len = unescaped.len() - esc_start
            return Ok((i + 1usize, JsonNode(tag: tag_str_esc(), a: esc_start.to_u64(), b: esc_len.to_u64())))
        }
        if c != 92u8 {
            return Err(JsonError(pos: i, code: 10))
        }
        i += 1usize
        if i >= n {
            return Err(JsonError(pos: i, code: 12))
        }
        let esc = bytes[i]
        if esc == 34u8 {
            unescaped.push(34u8)
            i += 1usize
        } else if esc == 92u8 {
            unescaped.push(92u8)
            i += 1usize
        } else if esc == 47u8 {
            unescaped.push(47u8)
            i += 1usize
        } else if esc == 98u8 {
            unescaped.push(8u8)
            i += 1usize
        } else if esc == 102u8 {
            unescaped.push(12u8)
            i += 1usize
        } else if esc == 110u8 {
            unescaped.push(10u8)
            i += 1usize
        } else if esc == 114u8 {
            unescaped.push(13u8)
            i += 1usize
        } else if esc == 116u8 {
            unescaped.push(9u8)
            i += 1usize
        } else if esc == 117u8 {
            let cp = parse_hex4(bytes, i + 1usize)
            if cp < 0 {
                return Err(JsonError(pos: i, code: 13))
            }
            i += 5usize
            if cp >= 0xD800 && cp <= 0xDBFF {
                // High surrogate must be followed by \uDC00..\uDFFF
                if i + 6usize > n || bytes[i] != 92u8 || bytes[i + 1usize] != 117u8 {
                    return Err(JsonError(pos: i, code: 14))
                }
                let lo = parse_hex4(bytes, i + 2usize)
                if lo < 0xDC00 || lo > 0xDFFF {
                    return Err(JsonError(pos: i, code: 14))
                }
                i += 6usize
                let full_cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00)
                push_utf8_codepoint(&unescaped, full_cp)
            } else if cp >= 0xDC00 && cp <= 0xDFFF {
                // Lone low surrogate is invalid
                return Err(JsonError(pos: i, code: 15))
            } else {
                push_utf8_codepoint(&unescaped, cp)
            }
        } else {
            return Err(JsonError(pos: i, code: 16))
        }
        from = i
        i = special_at(bytes, i)
    }
    Err(JsonError(pos: start_pos, code: 11))
}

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

// The byte at `at`, or 0 behind the end, which is no part of any number.
fn byte_at(s: Slice[u8], at: usize) -> u8 {
    if at < s.len() { s[at] } else { 0u8 }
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

// `significand * 10^exponent` in the way `serde_json` computes it. Up to 2^53 and 10^22 that is the
// closest `f64`. Infinite if it is too big.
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
    if e < 0 {
        return f / pow10[checked (-e).wrapping_to_usize()]
    }
    if e > 308 { 1.0 / 0.0 } else { f * pow10[checked e.wrapping_to_usize()] }
}

/// Parses an RFC 8259 number starting at `start_pos`. One mask gives both ends of up to 18 digits,
/// with a point or not; the rest is for `parse_long_number`.
fn parse_number(
    bytes: Slice[u8],
    start_pos: usize,
    inout ints: List[i64],
    inout floats: List[f64],
) -> Result[(usize, JsonNode), JsonError] {
    let is_negative = byte_at(bytes, start_pos) == 45u8
    let start = if is_negative { start_pos + 1 } else { start_pos }
    if start + 48 <= bytes.len() {
        let v = Simd[u8, 32].load(bytes, checked start) - Simd[u8, 32].splat(48u8)
        let others = (v > Simd[u8, 32].splat(9u8)).to_bitmask() | 0x80000000u64
        let n = others.trailing_zeros().to_usize()
        let dot = start + n
        let after = bytes[checked dot]
        // One zero at the start is a digit, but no more follow it.
        if (n >= 1) & (n <= 18) & ((n == 1) | (bytes[checked start] != 48u8)) {
            if after == 46u8 {
                let end = start + (others & (others - 1u64)).trailing_zeros().to_usize()
                let m = end - dot - 1
                if (m >= 1) & (n + m <= 18) & ((byte_at(bytes, end) | 32u8) != 101u8) {
                    let pow10 = POW10
                    let scale = POW10_U64
                    let all = digits(bytes, start, n) * scale[checked m] + digits(bytes, dot + 1, m)
                    let f = all.wrapping_to_i64().to_f64() / pow10[checked m]
                    let idx = floats.len()
                    floats.push(if is_negative { -f } else { f })
                    return Ok((end, JsonNode(tag: tag_float(), a: idx.to_u64(), b: 0u64)))
                }
            } else if (after | 32u8) != 101u8 {
                let value = digits(bytes, start, n).wrapping_to_i64()
                let idx = ints.len()
                ints.push(if is_negative { 0 - value } else { value })
                return Ok((dot, JsonNode(tag: tag_int(), a: idx.to_u64(), b: 0u64)))
            }
        }
    }
    parse_long_number(bytes, start_pos, &ints, &floats)
}

@cold
fn parse_long_number(
    bytes: Slice[u8],
    start_pos: usize,
    inout ints: List[i64],
    inout floats: List[f64],
) -> Result[(usize, JsonNode), JsonError] {
    var i = start_pos
    let is_negative = byte_at(bytes, i) == 45u8
    if is_negative {
        i += 1
    }
    if !is_digit(byte_at(bytes, i)) {
        return Err(JsonError(pos: if i < bytes.len() { i } else { start_pos }, code: 20))
    }
    if bytes[checked i] == 48u8 && is_digit(byte_at(bytes, i + 1)) {
        // Leading zero followed by digit (e.g. `01`) is invalid in RFC 8259
        return Err(JsonError(pos: i + 1, code: 21))
    }
    // The digits that fit in a `u64`; the ones behind them count only for the exponent.
    var significand = 0u64
    var exponent = 0
    var is_full = false
    var is_float = false
    while is_digit(byte_at(bytes, i)) {
        let digit = (byte_at(bytes, i) - 48u8).to_u64()
        if is_full || !fits(significand, digit) {
            is_full = true
            exponent += 1
        } else {
            significand = significand * 10u64 + digit
        }
        i += 1
    }
    if byte_at(bytes, i) == 46u8 {
        is_float = true
        i += 1
        if !is_digit(byte_at(bytes, i)) {
            return Err(JsonError(pos: i, code: 22))
        }
        while is_digit(byte_at(bytes, i)) {
            let digit = (byte_at(bytes, i) - 48u8).to_u64()
            if is_full || !fits(significand, digit) {
                is_full = true
            } else {
                significand = significand * 10u64 + digit
                exponent -= 1
            }
            i += 1
        }
    }
    if (byte_at(bytes, i) | 32u8) == 101u8 {
        is_float = true
        i += 1
        let sign = byte_at(bytes, i)
        if sign == 43u8 || sign == 45u8 {
            i += 1
        }
        if !is_digit(byte_at(bytes, i)) {
            return Err(JsonError(pos: i, code: 23))
        }
        var e = 0
        while is_digit(byte_at(bytes, i)) {
            if e < 100000000000 {
                e = e * 10 + (byte_at(bytes, i) - 48u8).to_i64()
            }
            i += 1
        }
        exponent += if sign == 45u8 { -e } else { e }
    }

    // Numbers without a point that are no `i64` are floats.
    if !is_float && !is_full && significand <= 9223372036854775807u64 {
        let value = significand.wrapping_to_i64()
        let idx = ints.len()
        ints.push(if is_negative { 0 - value } else { value })
        return Ok((i, JsonNode(tag: tag_int(), a: idx.to_u64(), b: 0u64)))
    }
    let f = to_float(significand, exponent)
    if f > 1.7976931348623157e308 {
        return Err(JsonError(pos: start_pos, code: 24))
    }
    let idx = floats.len()
    floats.push(if is_negative { -f } else { f })
    Ok((i, JsonNode(tag: tag_float(), a: idx.to_u64(), b: 0u64)))
}

/// Validates UTF-8 via SIMD (`Str.try_from_utf8`) and parses RFC 8259 JSON into a `JsonDoc`.
pub fn parse_json_bytes(input: Slice[u8]) -> Result[JsonDoc, JsonError] {
    let s = match Str.try_from_utf8(input) {
        Ok(valid) => valid,
        Err(_) => return Err(JsonError(pos: 0usize, code: 1)),
    }
    parse_json_str(s)
}

/// Parses a valid UTF-8 JSON `Str` into a flat-arena `JsonDoc`.
pub fn parse_json_str(src: Str) -> Result[JsonDoc, JsonError] {
    let bytes = src.as_bytes()
    let n = bytes.len()
    let est = (n / 8usize) + 8usize
    var nodes = List[JsonNode].with_capacity(est)
    var ints = List[i64].new()
    var floats = List[f64].new()
    var unescaped = Bytes.new()
    var stack = List[ContainerFrame].with_capacity(32usize)

    var pos = Str.skip_ascii_ws(bytes, 0usize)
    var state = ParseState.Value

    loop {
        match state {
            ParseState.Value => {
                pos = Str.skip_ascii_ws(bytes, pos)
                if pos >= n {
                    return Err(JsonError(pos: pos, code: 2))
                }
                let c = bytes[pos]
                if c == 123u8 {
                    // '{'
                    if stack.len() >= max_depth() {
                        return Err(JsonError(pos: pos, code: 3))
                    }
                    let node_idx = nodes.len()
                    nodes.push(JsonNode(tag: tag_object(), a: 0u64, b: 0u64))
                    stack.push(ContainerFrame(kind: frame_object(), node_idx: node_idx, count: 0u64))
                    pos += 1usize
                    state = ParseState.ObjFirstKey
                } else if c == 91u8 {
                    // '['
                    if stack.len() >= max_depth() {
                        return Err(JsonError(pos: pos, code: 3))
                    }
                    let node_idx = nodes.len()
                    nodes.push(JsonNode(tag: tag_array(), a: 0u64, b: 0u64))
                    stack.push(ContainerFrame(kind: frame_array(), node_idx: node_idx, count: 0u64))
                    pos += 1usize
                    state = ParseState.ArrFirst
                } else if c == 34u8 {
                    // '"'
                    let res = parse_string(bytes, pos, &unescaped)
                    match res {
                        Ok(pair) => {
                            pos = pair.0
                            nodes.push(move pair.1)
                            state = ParseState.AfterValue
                        }
                        Err(e) => return Err(e),
                    }
                } else if c == 116u8 {
                    // "true"
                    if pos + 4usize > n || bytes[pos + 1usize] != 114u8 || bytes[pos + 2usize] != 117u8 || bytes[pos + 3usize] != 101u8 {
                        return Err(JsonError(pos: pos, code: 4))
                    }
                    nodes.push(JsonNode(tag: tag_bool(), a: 1u64, b: 0u64))
                    pos += 4usize
                    state = ParseState.AfterValue
                } else if c == 102u8 {
                    // "false"
                    if pos + 5usize > n || bytes[pos + 1usize] != 97u8 || bytes[pos + 2usize] != 108u8 || bytes[pos + 3usize] != 115u8 || bytes[pos + 4usize] != 101u8 {
                        return Err(JsonError(pos: pos, code: 4))
                    }
                    nodes.push(JsonNode(tag: tag_bool(), a: 0u64, b: 0u64))
                    pos += 5usize
                    state = ParseState.AfterValue
                } else if c == 110u8 {
                    // "null"
                    if pos + 4usize > n || bytes[pos + 1usize] != 117u8 || bytes[pos + 2usize] != 108u8 || bytes[pos + 3usize] != 108u8 {
                        return Err(JsonError(pos: pos, code: 4))
                    }
                    nodes.push(JsonNode(tag: tag_null(), a: 0u64, b: 0u64))
                    pos += 4usize
                    state = ParseState.AfterValue
                } else if c == 45u8 || (c >= 48u8 && c <= 57u8) {
                    let res = parse_number(bytes, pos, &ints, &floats)
                    match res {
                        Ok(pair) => {
                            pos = pair.0
                            nodes.push(move pair.1)
                            state = ParseState.AfterValue
                        }
                        Err(e) => return Err(e),
                    }
                } else {
                    return Err(JsonError(pos: pos, code: 5))
                }
            }

            ParseState.ObjFirstKey => {
                pos = Str.skip_ascii_ws(bytes, pos)
                if pos >= n {
                    return Err(JsonError(pos: pos, code: 6))
                }
                if bytes[pos] == 125u8 {
                    // Empty object `{}`
                    pos += 1usize
                    let top_idx = stack.len() - 1usize
                    let frame = stack[top_idx]
                    let _ = stack.pop()
                    let end_idx = nodes.len().to_u64()
                    nodes.set(checked frame.node_idx, JsonNode(tag: tag_object(), a: 0u64, b: end_idx))
                    state = ParseState.AfterValue
                } else {
                    state = ParseState.ObjKey
                }
            }

            ParseState.ObjKey => {
                pos = Str.skip_ascii_ws(bytes, pos)
                if pos >= n || bytes[pos] != 34u8 {
                    return Err(JsonError(pos: pos, code: 7))
                }
                let res = parse_string(bytes, pos, &unescaped)
                match res {
                    Ok(pair) => {
                        pos = pair.0
                        nodes.push(move pair.1)
                        state = ParseState.ObjColon
                    }
                    Err(e) => return Err(e),
                }
            }

            ParseState.ObjColon => {
                pos = Str.skip_ascii_ws(bytes, pos)
                if pos >= n || bytes[pos] != 58u8 {
                    return Err(JsonError(pos: pos, code: 8))
                }
                pos += 1usize
                state = ParseState.Value
            }

            ParseState.ArrFirst => {
                pos = Str.skip_ascii_ws(bytes, pos)
                if pos >= n {
                    return Err(JsonError(pos: pos, code: 6))
                }
                if bytes[pos] == 93u8 {
                    // Empty array `[]`
                    pos += 1usize
                    let top_idx = stack.len() - 1usize
                    let frame = stack[top_idx]
                    let _ = stack.pop()
                    let end_idx = nodes.len().to_u64()
                    nodes.set(checked frame.node_idx, JsonNode(tag: tag_array(), a: 0u64, b: end_idx))
                    state = ParseState.AfterValue
                } else {
                    state = ParseState.Value
                }
            }

            ParseState.AfterValue => {
                if stack.is_empty() {
                    state = ParseState.Done
                } else {
                    let top_idx = stack.len() - 1usize
                    let frame = stack[top_idx]
                    let new_count = frame.count + 1u64
                    stack.set(top_idx, ContainerFrame(kind: frame.kind, node_idx: frame.node_idx, count: new_count))
                    pos = Str.skip_ascii_ws(bytes, pos)
                    if pos >= n {
                        return Err(JsonError(pos: pos, code: 6))
                    }
                    let c = bytes[pos]
                    if frame.kind == frame_array() {
                        if c == 44u8 {
                            pos += 1usize
                            state = ParseState.ArrNext
                        } else if c == 93u8 {
                            pos += 1usize
                            let _ = stack.pop()
                            let end_idx = nodes.len().to_u64()
                            nodes.set(checked frame.node_idx, JsonNode(tag: tag_array(), a: new_count, b: end_idx))
                            state = ParseState.AfterValue
                        } else {
                            return Err(JsonError(pos: pos, code: 9))
                        }
                    } else {
                        if c == 44u8 {
                            pos += 1usize
                            state = ParseState.ObjKey
                        } else if c == 125u8 {
                            pos += 1usize
                            let _ = stack.pop()
                            let end_idx = nodes.len().to_u64()
                            nodes.set(checked frame.node_idx, JsonNode(tag: tag_object(), a: new_count, b: end_idx))
                            state = ParseState.AfterValue
                        } else {
                            return Err(JsonError(pos: pos, code: 9))
                        }
                    }
                }
            }

            ParseState.ArrNext => {
                state = ParseState.Value
            }

            ParseState.Done => {
                break
            }
        }
    }

    pos = Str.skip_ascii_ws(bytes, pos)
    if pos != n {
        return Err(JsonError(pos: pos, code: 30))
    }

    let unesc_str = match String.try_from_utf8(move unescaped) {
        Ok(s) => s,
        Err(_) => return Err(JsonError(pos: 0usize, code: 1)),
    }
    Ok(JsonDoc(nodes: nodes, ints: ints, floats: floats, unescaped: unesc_str))
}
