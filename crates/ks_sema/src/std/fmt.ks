pub trait Show {
    fn show(self, inout buf: String);
}

pub trait Debug {
    fn debug(self, inout buf: String);
}

pub fn __hash_combine(h: u64, x: u64) -> u64 {
    let mixed = __wrapping_mul_u64(h, 0x9e3779b97f4a7c15u64);
    __hash_mix_u64(__bit_xor_u64(mixed, x))
}

fn __fmt_u64_base(val: u64, base: u64, upper: bool, inout buf: String) {
    if val == 0u64 {
        buf.push('0');
        return
    }
    let mut tmp: Array[u8, 64] = Array.filled(0u8);
    let mut n: usize = 0usize;
    let mut v = val;
    while v > 0u64 {
        let d = (v % base).wrapping_to_u8();
        let ch: u8 = if d < 10u8 {
            48u8 + d
        } else if upper {
            55u8 + d
        } else {
            87u8 + d
        };
        tmp[n] = ch;
        n += 1usize;
        v = v / base;
    }
    buf.buf.reserve(n);
    let mut i = n;
    while i > 0usize {
        i -= 1usize;
        buf.buf.push(tmp[i])
    }
}

fn __fmt_i64(val: i64, inout buf: String) {
    if val < 0 {
        buf.push('-');
        let mag = __wrapping_add_u64(__bit_xor_u64(val.wrapping_to_u64(), 0xFFFFFFFFFFFFFFFFu64), 1u64);
        __fmt_u64_base(mag, 10u64, false, &buf)
    } else {
        __fmt_u64_base(val.wrapping_to_u64(), 10u64, false, &buf)
    }
}

fn __fmt_u128_base(val: u128, base: u128, upper: bool, inout buf: String) {
    if val == 0u128 {
        buf.push('0');
        return
    }
    let mut tmp: Array[u8, 128] = Array.filled(0u8);
    let mut n: usize = 0usize;
    let mut v = val;
    while v > 0u128 {
        let d = (v % base).wrapping_to_u8();
        let ch: u8 = if d < 10u8 {
            48u8 + d
        } else if upper {
            55u8 + d
        } else {
            87u8 + d
        };
        tmp[n] = ch;
        n += 1usize;
        v = v / base;
    }
    buf.buf.reserve(n);
    let mut i = n;
    while i > 0usize {
        i -= 1usize;
        buf.buf.push(tmp[i])
    }
}

fn __fmt_u128(val: u128, inout buf: String) {
    if val == 0u128 {
        buf.push('0');
        return
    }
    let mut tmp: Array[u8, 40] = Array.filled(0u8);
    let mut n: usize = 0usize;
    let mut v = val;
    while v > 0u128 {
        let d = (v % 10u128).wrapping_to_u8();
        tmp[n] = 48u8 + d;
        n += 1usize;
        v = v / 10u128;
    }
    buf.buf.reserve(n);
    let mut i = n;
    while i > 0usize {
        i -= 1usize;
        buf.buf.push(tmp[i])
    }
}

fn __fmt_i128(val: i128, inout buf: String) {
    if val < 0i128 {
        buf.push('-');
        let mag = 0u128 - val.wrapping_to_u128();
        __fmt_u128(mag, &buf)
    } else {
        __fmt_u128(val.wrapping_to_u128(), &buf)
    }
}

fn __fmt_f64(val: f64, prec: i32, inout buf: String) {
    buf.buf.reserve(64usize);
    let dst = __ptr_offset[u8](buf.buf.ptr, buf.buf.len).addr();
    let written = __fmt_f64_buf(val, prec, dst, 64usize);
    let actual = if written < 63usize { written } else { 63usize };
    buf.buf.len += actual;
}

fn __fmt_escaped_char_inner(c: char, quote_double: bool, inout buf: String) {
    match c {
        '\n' => buf.push_str("\\n"),
        '\r' => buf.push_str("\\r"),
        '\t' => buf.push_str("\\t"),
        '\\' => buf.push_str("\\\\"),
        '"' => {
            if quote_double {
                buf.push_str("\\\"")
            } else {
                buf.push('"')
            }
        }
        '\'' => {
            if !quote_double {
                buf.push_str("\\'")
            } else {
                buf.push('\'')
            }
        }
        _ => buf.push(c),
    }
}

fn __fmt_escaped_str(s: Str, inout buf: String) {
    buf.push('"');
    for c in s.chars() {
        __fmt_escaped_char_inner(c, true, &buf)
    }
    buf.push('"')
}

// Pads the slice `buf[start..buf.byte_len()]` in place to at least `width` chars.
// align: 0 = left, 1 = right, 2 = center.
fn __fmt_pad_in_place(inout buf: String, start: usize, width: usize, align: u8, fill: char) {
    let cur_str = __str_from_raw(__ptr_offset[u8](buf.buf.ptr, start), buf.buf.len - start);
    let cur_chars = cur_str.chars().count();
    if cur_chars >= width {
        return
    }
    let pad = width - cur_chars;
    if align == 0u8 {
        let mut i: usize = 0usize;
        while i < pad {
            buf.push(fill);
            i += 1usize;
        }
        return
    }
    let left_pad = if align == 1u8 { pad } else { pad / 2usize };
    let right_pad = pad - left_pad;
    let mut fill_buf = String.new();
    fill_buf.push(fill);
    let fill_bytes = fill_buf.byte_len();
    let shift = left_pad * fill_bytes;
    let content_bytes = buf.buf.len - start;
    buf.buf.reserve(shift + right_pad * fill_bytes);
    if content_bytes > 0usize && shift > 0usize {
        __ptr_copy[u8](__ptr_offset[u8](buf.buf.ptr, start), __ptr_offset[u8](buf.buf.ptr, start + shift), content_bytes)
    }
    let mut i: usize = 0usize;
    while i < left_pad {
        __ptr_copy_nonoverlapping[u8](fill_buf.buf.ptr, __ptr_offset[u8](buf.buf.ptr, start + i * fill_bytes), fill_bytes);
        i += 1usize;
    }
    buf.buf.len += shift;
    let mut r: usize = 0usize;
    while r < right_pad {
        buf.push(fill);
        r += 1usize;
    }
}

// --- Primitive Show & Debug impls ---

impl Show for bool {
    fn show(self, inout buf: String) {
        if self { buf.push_str("true") } else { buf.push_str("false") }
    }
}
impl Debug for bool {
    fn debug(self, inout buf: String) { self.show(&buf) }
}

impl Show for char {
    fn show(self, inout buf: String) { buf.push(self) }
}
impl Debug for char {
    fn debug(self, inout buf: String) {
        buf.push('\'');
        __fmt_escaped_char_inner(self, false, &buf);
        buf.push('\'')
    }
}

impl Show for i8 {
    fn show(self, inout buf: String) { __fmt_i64(self.to_i64(), &buf) }
}
impl Debug for i8 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for i16 {
    fn show(self, inout buf: String) { __fmt_i64(self.to_i64(), &buf) }
}
impl Debug for i16 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for i32 {
    fn show(self, inout buf: String) { __fmt_i64(self.to_i64(), &buf) }
}
impl Debug for i32 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for i64 {
    fn show(self, inout buf: String) { __fmt_i64(self, &buf) }
}
impl Debug for i64 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for isize {
    fn show(self, inout buf: String) { __fmt_i64(self.to_i64(), &buf) }
}
impl Debug for isize {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for i128 {
    fn show(self, inout buf: String) { __fmt_i128(self, &buf) }
}
impl Debug for i128 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}

impl Show for u8 {
    fn show(self, inout buf: String) { __fmt_u64_base(self.to_u64(), 10u64, false, &buf) }
}
impl Debug for u8 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for u16 {
    fn show(self, inout buf: String) { __fmt_u64_base(self.to_u64(), 10u64, false, &buf) }
}
impl Debug for u16 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for u32 {
    fn show(self, inout buf: String) { __fmt_u64_base(self.to_u64(), 10u64, false, &buf) }
}
impl Debug for u32 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for u64 {
    fn show(self, inout buf: String) { __fmt_u64_base(self, 10u64, false, &buf) }
}
impl Debug for u64 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for usize {
    fn show(self, inout buf: String) { __fmt_u64_base(self.to_u64(), 10u64, false, &buf) }
}
impl Debug for usize {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for u128 {
    fn show(self, inout buf: String) { __fmt_u128(self, &buf) }
}
impl Debug for u128 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}

impl Show for f32 {
    fn show(self, inout buf: String) { __fmt_f64(self.to_f64(), -1i32, &buf) }
}
impl Debug for f32 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}
impl Show for f64 {
    fn show(self, inout buf: String) { __fmt_f64(self, -1i32, &buf) }
}
impl Debug for f64 {
    fn debug(self, inout buf: String) { self.show(&buf) }
}

// --- Str & String Show / Debug ---

impl Show for Str {
    fn show(self, inout buf: String) { buf.push_str(self) }
}
impl Debug for Str {
    fn debug(self, inout buf: String) { __fmt_escaped_str(self, &buf) }
}

impl Show for String {
    fn show(self, inout buf: String) { buf.push_str(self.as_str()) }
}
impl Debug for String {
    fn debug(self, inout buf: String) { __fmt_escaped_str(self.as_str(), &buf) }
}

// --- Option, Result, Box, List, Bytes, Map, Set Show & Debug ---

impl[T: Show] Show for Option[T] {
    fn show(self, inout buf: String) {
        match self {
            Some(v) => {
                buf.push_str("Some(");
                v.show(&buf);
                buf.push(')')
            }
            None => buf.push_str("None"),
        }
    }
}
impl[T: Debug] Debug for Option[T] {
    fn debug(self, inout buf: String) {
        match self {
            Some(v) => {
                buf.push_str("Some(");
                v.debug(&buf);
                buf.push(')')
            }
            None => buf.push_str("None"),
        }
    }
}

impl[T: Show, E: Show] Show for Result[T, E] {
    fn show(self, inout buf: String) {
        match self {
            Ok(v) => {
                buf.push_str("Ok(");
                v.show(&buf);
                buf.push(')')
            }
            Err(e) => {
                buf.push_str("Err(");
                e.show(&buf);
                buf.push(')')
            }
        }
    }
}
impl[T: Debug, E: Debug] Debug for Result[T, E] {
    fn debug(self, inout buf: String) {
        match self {
            Ok(v) => {
                buf.push_str("Ok(");
                v.debug(&buf);
                buf.push(')')
            }
            Err(e) => {
                buf.push_str("Err(");
                e.debug(&buf);
                buf.push(')')
            }
        }
    }
}

impl[T: Show] Show for Box[T] {
    fn show(self, inout buf: String) {
        let v = __ptr_read[T](self.ptr, 0usize);
        v.show(&buf);
        __mem_forget[T](move v)
    }
}
impl[T: Debug] Debug for Box[T] {
    fn debug(self, inout buf: String) {
        buf.push_str("Box(");
        let v = __ptr_read[T](self.ptr, 0usize);
        v.debug(&buf);
        __mem_forget[T](move v);
        buf.push(')')
    }
}

impl[T: Show] Show for List[T] {
    fn show(self, inout buf: String) {
        buf.push('[');
        let mut i: usize = 0usize;
        while i < self.len {
            if i > 0usize {
                buf.push_str(", ")
            }
            let v = __ptr_read[T](self.ptr, i);
            v.show(&buf);
            __mem_forget[T](move v);
            i += 1usize;
        }
        buf.push(']')
    }
}
impl[T: Debug] Debug for List[T] {
    fn debug(self, inout buf: String) {
        buf.push('[');
        let mut i: usize = 0usize;
        while i < self.len {
            if i > 0usize {
                buf.push_str(", ")
            }
            let v = __ptr_read[T](self.ptr, i);
            v.debug(&buf);
            __mem_forget[T](move v);
            i += 1usize;
        }
        buf.push(']')
    }
}

impl Show for Bytes {
    fn show(self, inout buf: String) { self.data.show(&buf) }
}
impl Debug for Bytes {
    fn debug(self, inout buf: String) {
        buf.push_str("Bytes(");
        self.data.debug(&buf);
        buf.push(')')
    }
}

impl[K: Show, V: Show] Show for Map[K, V] {
    fn show(self, inout buf: String) {
        buf.push('{');
        let mut first = true;
        let mut i: usize = 0usize;
        while i < self.cap {
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false;
                let k = __mem_read[K](self.keys, i);
                k.show(&buf);
                __mem_forget[K](move k);
                buf.push_str(": ");
                let v = __mem_read[V](self.vals, i);
                v.show(&buf);
                __mem_forget[V](move v)
            }
            i += 1usize;
        }
        buf.push('}')
    }
}
impl[K: Debug, V: Debug] Debug for Map[K, V] {
    fn debug(self, inout buf: String) {
        buf.push('{');
        let mut first = true;
        let mut i: usize = 0usize;
        while i < self.cap {
            if __mem_read[u8](self.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false;
                let k = __mem_read[K](self.keys, i);
                k.debug(&buf);
                __mem_forget[K](move k);
                buf.push_str(": ");
                let v = __mem_read[V](self.vals, i);
                v.debug(&buf);
                __mem_forget[V](move v)
            }
            i += 1usize;
        }
        buf.push('}')
    }
}

impl[T: Show] Show for Set[T] {
    fn show(self, inout buf: String) {
        buf.push('{');
        let mut first = true;
        let mut i: usize = 0usize;
        while i < self.inner.cap {
            if __mem_read[u8](self.inner.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false;
                let k = __mem_read[T](self.inner.keys, i);
                k.show(&buf);
                __mem_forget[T](move k)
            }
            i += 1usize;
        }
        buf.push('}')
    }
}
impl[T: Debug] Debug for Set[T] {
    fn debug(self, inout buf: String) {
        buf.push('{');
        let mut first = true;
        let mut i: usize = 0usize;
        while i < self.inner.cap {
            if __mem_read[u8](self.inner.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false;
                let k = __mem_read[T](self.inner.keys, i);
                k.debug(&buf);
                __mem_forget[T](move k)
            }
            i += 1usize;
        }
        buf.push('}')
    }
}
