// RFC 8259 JSON Parser (Stage 4.1)
//
// Combines all three Stage 4.1 pillars:
//   1. SIMD UTF-8 validation (`Str.try_from_utf8` -> 32B ASCII + 16B Keiser-Lemire)
//   2. 32-byte SIMD plain-string scanning (`Simd[u8, 32]`)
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
    pos: usize,
    code: i64,
}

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

fn skip_ws(bytes: Slice[u8], start: usize) -> usize {
    let n = bytes.len()
    var i = start
    while i < n {
        let c = bytes[i]
        if c == 32u8 || c == 9u8 || c == 10u8 || c == 13u8 {
            i += 1usize
        } else {
            break
        }
    }
    i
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
    -1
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

/// Scans a JSON string starting at the opening `"` (`pos`).
/// Uses 32-byte SIMD to skip plain unescaped runs and returns `(next_pos, node)`.
fn parse_string(
    bytes: Slice[u8],
    start_pos: usize,
    inout unescaped: Bytes,
) -> Result[(usize, JsonNode), JsonError] {
    let n = bytes.len()
    let content_start = start_pos + 1usize
    var i = content_start

    // Fast path: scan 32 bytes at a time for `"`, `\`, or control chars (< 0x20)
    let quote_32 = Simd[u8, 32].splat(34u8)
    let bs_32 = Simd[u8, 32].splat(92u8)
    let ctrl_32 = Simd[u8, 32].splat(0x20u8)
    while i + 32usize <= n {
        let v = unsafe { Simd[u8, 32].load_unchecked(bytes, i) }
        let hit = (v == quote_32) | (v == bs_32) | (v < ctrl_32)
        if hit.any() {
            break
        }
        i += 32usize
    }

    // Scalar scan until closing `"` or first `\`
    while i < n {
        let c = bytes[i]
        if c == 34u8 {
            let raw_len = i - content_start
            return Ok((i + 1usize, JsonNode(tag: tag_str_raw(), a: content_start.to_u64(), b: raw_len.to_u64())))
        }
        if c == 92u8 {
            break
        }
        if c < 0x20u8 {
            return Err(JsonError(pos: i, code: 10))
        }
        i += 1usize
    }
    if i >= n {
        return Err(JsonError(pos: start_pos, code: 11))
    }

    // Slow path: string contains escape sequences — copy prefix + unescape into `unescaped`
    let esc_start = unescaped.len()
    if i > content_start {
        unescaped.push_slice(bytes[content_start..i])
    }

    while i < n {
        let c = bytes[i]
        if c == 34u8 {
            let esc_len = unescaped.len() - esc_start
            return Ok((i + 1usize, JsonNode(tag: tag_str_esc(), a: esc_start.to_u64(), b: esc_len.to_u64())))
        }
        if c < 0x20u8 {
            return Err(JsonError(pos: i, code: 10))
        }
        if c != 92u8 {
            unescaped.push(c)
            i += 1usize
            continue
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
    }
    Err(JsonError(pos: start_pos, code: 11))
}

fn pow10_f64(exp: i64) -> f64 {
    var e = exp
    var neg = false
    if e < 0 {
        neg = true
        e = -e
    }
    var base: f64 = 10.0
    var acc: f64 = 1.0
    while e > 0 {
        if (e & 1) != 0 {
            acc = acc * base
        }
        base = base * base
        e = e >> 1
    }
    if neg {
        1.0 / acc
    } else {
        acc
    }
}

/// Parses an RFC 8259 number starting at `start_pos`.
fn parse_number(
    bytes: Slice[u8],
    start_pos: usize,
    inout ints: List[i64],
    inout floats: List[f64],
) -> Result[(usize, JsonNode), JsonError] {
    let n = bytes.len()
    var i = start_pos
    var neg = false
    if i < n && bytes[i] == 45u8 {
        neg = true
        i += 1usize
    }
    if i >= n {
        return Err(JsonError(pos: start_pos, code: 20))
    }

    var mant: u64 = 0u64
    var digits: usize = 0usize
    var overflow_int = false

    let first = bytes[i]
    if first == 48u8 {
        i += 1usize
        if i < n && bytes[i] >= 48u8 && bytes[i] <= 57u8 {
            // Leading zero followed by digit (e.g. `01`) is invalid in RFC 8259
            return Err(JsonError(pos: i, code: 21))
        }
    } else if first >= 49u8 && first <= 57u8 {
        while i < n && bytes[i] >= 48u8 && bytes[i] <= 57u8 {
            let d = (bytes[i] - 48u8).to_u64()
            if digits < 18usize {
                mant = mant * 10u64 + d
                digits += 1usize
            } else {
                overflow_int = true
            }
            i += 1usize
        }
    } else {
        return Err(JsonError(pos: i, code: 20))
    }

    var is_float = false
    var frac_exp: i64 = 0
    if i < n && bytes[i] == 46u8 {
        is_float = true
        i += 1usize
        if i >= n || bytes[i] < 48u8 || bytes[i] > 57u8 {
            return Err(JsonError(pos: i, code: 22))
        }
        while i < n && bytes[i] >= 48u8 && bytes[i] <= 57u8 {
            let d = (bytes[i] - 48u8).to_u64()
            if digits < 18usize {
                mant = mant * 10u64 + d
                digits += 1usize
                frac_exp -= 1
            }
            i += 1usize
        }
    }

    var exp_val: i64 = 0
    if i < n && (bytes[i] == 101u8 || bytes[i] == 69u8) {
        is_float = true
        i += 1usize
        var exp_neg = false
        if i < n && (bytes[i] == 43u8 || bytes[i] == 45u8) {
            exp_neg = bytes[i] == 45u8
            i += 1usize
        }
        if i >= n || bytes[i] < 48u8 || bytes[i] > 57u8 {
            return Err(JsonError(pos: i, code: 23))
        }
        while i < n && bytes[i] >= 48u8 && bytes[i] <= 57u8 {
            let d = (bytes[i] - 48u8).to_i64()
            if exp_val < 10000 {
                exp_val = exp_val * 10 + d
            }
            i += 1usize
        }
        if exp_neg {
            exp_val = -exp_val
        }
    }

    if !is_float && !overflow_int {
        let v = if neg { 0 - mant.wrapping_to_i64() } else { mant.wrapping_to_i64() }
        let idx = ints.len()
        ints.push(v)
        return Ok((i, JsonNode(tag: tag_int(), a: idx.to_u64(), b: 0u64)))
    }

    let total_exp = frac_exp + exp_val
    var fv = mant.to_f64() * pow10_f64(total_exp)
    if neg {
        fv = -fv
    }
    let idx = floats.len()
    floats.push(fv)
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

    var pos = skip_ws(bytes, 0usize)
    var state = ParseState.Value

    loop {
        match state {
            ParseState.Value => {
                pos = skip_ws(bytes, pos)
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
                pos = skip_ws(bytes, pos)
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
                pos = skip_ws(bytes, pos)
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
                pos = skip_ws(bytes, pos)
                if pos >= n || bytes[pos] != 58u8 {
                    return Err(JsonError(pos: pos, code: 8))
                }
                pos += 1usize
                state = ParseState.Value
            }

            ParseState.ArrFirst => {
                pos = skip_ws(bytes, pos)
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
                    pos = skip_ws(bytes, pos)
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

    pos = skip_ws(bytes, pos)
    if pos != n {
        return Err(JsonError(pos: pos, code: 30))
    }

    let unesc_str = match String.try_from_utf8(move unescaped) {
        Ok(s) => s,
        Err(_) => return Err(JsonError(pos: 0usize, code: 1)),
    }
    Ok(JsonDoc(nodes: nodes, ints: ints, floats: floats, unescaped: unesc_str))
}
