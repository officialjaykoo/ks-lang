@lang(Show) pub trait Show {
    fn show(self, inout buf: String)
}

@lang(Debug) pub trait Debug {
    fn debug(self, inout buf: String)
}

pub fn __hash_combine(h: u64, x: u64) -> u64 {
    let mixed = __wrapping_mul_u64(h, 0x9e3779b97f4a7c15u64)
    __hash_mix_u64(__bit_xor_u64(mixed, x))
}

fn __fmt_u64_base(val: u64, base: u64, upper: bool, inout buf: String) {
    if val == 0u64 {
        buf.push('0')
        return
    }
    var tmp: Array[u8, 64] = Array.filled(0u8)
    var n: usize = 0usize
    var v = val
    while v > 0u64 {
        let d = (v % base).wrapping_to_u8()
        let ch: u8 = if d < 10u8 {
            48u8 + d
        } else if upper {
            55u8 + d
        } else {
            87u8 + d
        }
        tmp[checked n] = ch
        n += 1usize
        v = v / base
    }
    buf.buf.reserve(n)
    var i = n
    while i > 0usize {
        i -= 1usize
        buf.buf.push(tmp[i])
    }
}

fn __fmt_i64(val: i64, inout buf: String) {
    if val < 0 {
        buf.push('-')
        let mag = __wrapping_add_u64(__bit_xor_u64(val.wrapping_to_u64(), 0xFFFFFFFFFFFFFFFFu64), 1u64)
        __fmt_u64_base(mag, 10u64, false, &buf)
    } else {
        __fmt_u64_base(val.wrapping_to_u64(), 10u64, false, &buf)
    }
}

fn __fmt_u128_base(val: u128, base: u128, upper: bool, inout buf: String) {
    if val == 0u128 {
        buf.push('0')
        return
    }
    var tmp: Array[u8, 128] = Array.filled(0u8)
    var n: usize = 0usize
    var v = val
    while v > 0u128 {
        let d = (v % base).wrapping_to_u8()
        let ch: u8 = if d < 10u8 {
            48u8 + d
        } else if upper {
            55u8 + d
        } else {
            87u8 + d
        }
        tmp[checked n] = ch
        n += 1usize
        v = v / base
    }
    buf.buf.reserve(n)
    var i = n
    while i > 0usize {
        i -= 1usize
        buf.buf.push(tmp[i])
    }
}

fn __fmt_u128(val: u128, inout buf: String) {
    if val == 0u128 {
        buf.push('0')
        return
    }
    var tmp: Array[u8, 40] = Array.filled(0u8)
    var n: usize = 0usize
    var v = val
    while v > 0u128 {
        let d = (v % 10u128).wrapping_to_u8()
        tmp[checked n] = 48u8 + d
        n += 1usize
        v = v / 10u128
    }
    buf.buf.reserve(n)
    var i = n
    while i > 0usize {
        i -= 1usize
        buf.buf.push(tmp[i])
    }
}

fn __fmt_i128(val: i128, inout buf: String) {
    if val < 0i128 {
        buf.push('-')
        let mag = 0u128 - val.wrapping_to_u128()
        __fmt_u128(mag, &buf)
    } else {
        __fmt_u128(val.wrapping_to_u128(), &buf)
    }
}

fn __fmt_f64(val: f64, prec: i32, inout buf: String) {
    buf.buf.reserve(64usize)
    let dst = __ptr_offset[u8](buf.buf.ptr, buf.buf.len).addr()
    let written = __fmt_f64_buf(val, prec, dst, 64usize)
    let actual = if written < 63usize { written } else { 63usize }
    buf.buf.len += actual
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
    buf.push('"')
    for c in s.chars() {
        __fmt_escaped_char_inner(c, true, &buf)
    }
    buf.push('"')
}

// Pads the slice `buf[start..buf.byte_len()]` in place to at least `width` chars.
// align: 0 = left, 1 = right, 2 = center.
fn __fmt_pad_in_place(inout buf: String, start: usize, width: usize, align: u8, fill: char) {
    let cur_str = __str_from_raw(__ptr_offset[u8](buf.buf.ptr, start), buf.buf.len - start)
    let cur_chars = cur_str.chars().count()
    if cur_chars >= width {
        return
    }
    let pad = width - cur_chars
    if align == 0u8 {
        var i: usize = 0usize
        while i < pad {
            buf.push(fill)
            i += 1usize
        }
        return
    }
    let left_pad = if align == 1u8 { pad } else { pad / 2usize }
    let right_pad = pad - left_pad
    var fill_buf = String.new()
    fill_buf.push(fill)
    let fill_bytes = fill_buf.byte_len()
    let shift = left_pad * fill_bytes
    let content_bytes = buf.buf.len - start
    buf.buf.reserve(shift + right_pad * fill_bytes)
    if content_bytes > 0usize && shift > 0usize {
        __ptr_copy[u8](__ptr_offset[u8](buf.buf.ptr, start), __ptr_offset[u8](buf.buf.ptr, start + shift), content_bytes)
    }
    var i: usize = 0usize
    while i < left_pad {
        __ptr_copy_nonoverlapping[u8](fill_buf.buf.ptr, __ptr_offset[u8](buf.buf.ptr, start + i * fill_bytes), fill_bytes)
        i += 1usize
    }
    buf.buf.len += shift
    var r: usize = 0usize
    while r < right_pad {
        buf.push(fill)
        r += 1usize
    }
}

// --- `io.print(f"...")`, `io.println(f"...")` and `io.eprintln(f"...")` ---
// The text is collected in `mem` and never on the heap. A text longer than `mem` goes out in parts.
type __Line {
    mem: Array[u8, 1024],
    len: usize,
    err: bool,
}

fn __line_new(err: bool) -> __Line {
    __Line(mem: Array.filled(0u8), len: 0usize, err: err)
}

fn __line_send[I: Io](io: I, err: bool, s: Str) {
    if err { io.eprint(s) } else { io.print(s) }
}

fn __line_flush[I: Io](io: I, inout line: __Line) {
    if line.len > 0usize {
        __line_send[I](io, line.err, __str_from_raw(ptr_of(&line.mem).cast[u8](), line.len))
        line.len = 0usize
    }
}

fn __line_str[I: Io](io: I, inout line: __Line, s: Str) {
    let n = __str_len(s)
    if n > 1024usize - line.len {
        __line_flush[I](io, &line)
        if n > 1024usize {
            __line_send[I](io, line.err, s)
            return
        }
    }
    __ptr_copy_nonoverlapping[u8](__str_raw_ptr(s), __ptr_offset[u8](ptr_of(&line.mem).cast[u8](), line.len), n)
    line.len += n
}

// Memory for the text of one number or character, the longest being 128 binary digits. A `String`
// over it has room to spare, so it does not grow; it must be forgotten, not dropped.
fn __line_part(inout mem: Array[u8, 192]) -> String {
    String(buf: List[u8](ptr: ptr_of(&mem).cast[u8](), len: 0usize, cap: 192usize))
}

fn __line_fill[I: Io](io: I, inout line: __Line, count: usize, fill: char) {
    var mem: Array[u8, 192] = Array.filled(0u8)
    var part = __line_part(&mem)
    part.push(fill)
    var i: usize = 0usize
    while i < count {
        __line_str[I](io, &line, part.as_str())
        i += 1usize
    }
    __mem_forget[String](move part)
}

// align: 0 = left, 1 = right, 2 = center.
fn __line_padded[I: Io](io: I, inout line: __Line, s: Str, width: usize, align: u8, fill: char) {
    let chars = if width == 0usize { 0usize } else { s.chars().count() }
    let pad = if chars < width { width - chars } else { 0usize }
    let before = if align == 0u8 { 0usize } else if align == 1u8 { pad } else { pad / 2usize }
    if pad > 0usize { __line_fill[I](io, &line, before, fill) }
    __line_str[I](io, &line, s)
    if pad > 0usize { __line_fill[I](io, &line, pad - before, fill) }
}

fn __line_string[I: Io](io: I, inout line: __Line, s: String, width: usize, align: u8, fill: char) {
    __line_padded[I](io, &line, s.as_str(), width, align, fill)
}

fn __line_quoted[I: Io](io: I, inout line: __Line, s: Str, width: usize, align: u8, fill: char) {
    var mem: Array[u8, 192] = Array.filled(0u8)
    var part = __line_part(&mem)
    var chars: usize = 2usize
    if width > 0usize {
        for c in s.chars() {
            part.clear()
            __fmt_escaped_char_inner(c, true, &part)
            chars += part.as_str().chars().count()
        }
    }
    let pad = if chars < width { width - chars } else { 0usize }
    let before = if align == 0u8 { 0usize } else if align == 1u8 { pad } else { pad / 2usize }
    __line_fill[I](io, &line, before, fill)
    __line_str[I](io, &line, "\"")
    for c in s.chars() {
        part.clear()
        __fmt_escaped_char_inner(c, true, &part)
        __line_str[I](io, &line, part.as_str())
    }
    __line_str[I](io, &line, "\"")
    __line_fill[I](io, &line, pad - before, fill)
    __mem_forget[String](move part)
}

fn __line_quoted_string[I: Io](io: I, inout line: __Line, s: String, width: usize, align: u8, fill: char) {
    __line_quoted[I](io, &line, s.as_str(), width, align, fill)
}

// The compiler passes only numbers, `bool` and `char` to the two below.
fn __line_show[I: Io, T: Show](io: I, inout line: __Line, v: T, width: usize, align: u8, fill: char) {
    var mem: Array[u8, 192] = Array.filled(0u8)
    var part = __line_part(&mem)
    v.show(&part)
    __line_padded[I](io, &line, part.as_str(), width, align, fill)
    __mem_forget[String](move part)
}

fn __line_debug[I: Io, T: Debug](io: I, inout line: __Line, v: T, width: usize, align: u8, fill: char) {
    var mem: Array[u8, 192] = Array.filled(0u8)
    var part = __line_part(&mem)
    v.debug(&part)
    __line_padded[I](io, &line, part.as_str(), width, align, fill)
    __mem_forget[String](move part)
}

fn __line_base[I: Io](io: I, inout line: __Line, v: u128, base: u128, upper: bool, width: usize, align: u8, fill: char) {
    var mem: Array[u8, 192] = Array.filled(0u8)
    var part = __line_part(&mem)
    __fmt_u128_base(v, base, upper, &part)
    __line_padded[I](io, &line, part.as_str(), width, align, fill)
    __mem_forget[String](move part)
}

fn __line_float[I: Io](io: I, inout line: __Line, v: f64, prec: i32, width: usize, align: u8, fill: char) {
    var mem: Array[u8, 192] = Array.filled(0u8)
    var part = __line_part(&mem)
    __fmt_f64(v, prec, &part)
    __line_padded[I](io, &line, part.as_str(), width, align, fill)
    __mem_forget[String](move part)
}

fn __line_end[I: Io](io: I, inout line: __Line, newline: bool) {
    if !newline {
        __line_flush[I](io, &line)
    } else if line.err {
        __line_str[I](io, &line, "\n")
        __line_flush[I](io, &line)
    } else {
        io.println(__str_from_raw(ptr_of(&line.mem).cast[u8](), line.len))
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
        buf.push('\'')
        __fmt_escaped_char_inner(self, false, &buf)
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
                buf.push_str("Some(")
                v.show(&buf)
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
                buf.push_str("Some(")
                v.debug(&buf)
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
                buf.push_str("Ok(")
                v.show(&buf)
                buf.push(')')
            }
            Err(e) => {
                buf.push_str("Err(")
                e.show(&buf)
                buf.push(')')
            }
        }
    }
}
impl[T: Debug, E: Debug] Debug for Result[T, E] {
    fn debug(self, inout buf: String) {
        match self {
            Ok(v) => {
                buf.push_str("Ok(")
                v.debug(&buf)
                buf.push(')')
            }
            Err(e) => {
                buf.push_str("Err(")
                e.debug(&buf)
                buf.push(')')
            }
        }
    }
}

impl[T: Show] Show for Box[T] {
    fn show(self, inout buf: String) {
        __place_at[T](self.ptr, 0usize).show(&buf)
    }
}
impl[T: Debug] Debug for Box[T] {
    fn debug(self, inout buf: String) {
        buf.push_str("Box(")
        __place_at[T](self.ptr, 0usize).debug(&buf)
        buf.push(')')
    }
}

impl[T: Show] Show for List[T] {
    fn show(self, inout buf: String) {
        buf.push('[')
        var i: usize = 0usize
        while i < self.len {
            if i > 0usize {
                buf.push_str(", ")
            }
            __place_at[T](self.ptr, i).show(&buf)
            i += 1usize
        }
        buf.push(']')
    }
}
impl[T: Debug] Debug for List[T] {
    fn debug(self, inout buf: String) {
        buf.push('[')
        var i: usize = 0usize
        while i < self.len {
            if i > 0usize {
                buf.push_str(", ")
            }
            __place_at[T](self.ptr, i).debug(&buf)
            i += 1usize
        }
        buf.push(']')
    }
}

impl Show for Bytes {
    fn show(self, inout buf: String) { self.data.show(&buf) }
}
impl Debug for Bytes {
    fn debug(self, inout buf: String) {
        buf.push_str("Bytes(")
        self.data.debug(&buf)
        buf.push(')')
    }
}

impl[K: Show, V: Show] Show for Map[K, V] {
    fn show(self, inout buf: String) {
        buf.push('{')
        var first = true
        var i: usize = 0usize
        while i < self.cap {
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false
                __place_at[K](self.keys, i).show(&buf)
                buf.push_str(": ")
                __place_at[V](self.vals, i).show(&buf)
            }
            i += 1usize
        }
        buf.push('}')
    }
}
impl[K: Debug, V: Debug] Debug for Map[K, V] {
    fn debug(self, inout buf: String) {
        buf.push('{')
        var first = true
        var i: usize = 0usize
        while i < self.cap {
            if __ptr_read[u8](self.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false
                __place_at[K](self.keys, i).debug(&buf)
                buf.push_str(": ")
                __place_at[V](self.vals, i).debug(&buf)
            }
            i += 1usize
        }
        buf.push('}')
    }
}

impl[T: Show] Show for Set[T] {
    fn show(self, inout buf: String) {
        buf.push('{')
        var first = true
        var i: usize = 0usize
        while i < self.inner.cap {
            if __ptr_read[u8](self.inner.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false
                __place_at[T](self.inner.keys, i).show(&buf)
            }
            i += 1usize
        }
        buf.push('}')
    }
}
impl[T: Debug] Debug for Set[T] {
    fn debug(self, inout buf: String) {
        buf.push('{')
        var first = true
        var i: usize = 0usize
        while i < self.inner.cap {
            if __ptr_read[u8](self.inner.ctrl, i) >= 0x80u8 {
                if !first {
                    buf.push_str(", ")
                }
                first = false
                __place_at[T](self.inner.keys, i).debug(&buf)
            }
            i += 1usize
        }
        buf.push('}')
    }
}

// `Array[T, N]`. The impls for tuples are made by the compiler, in `derive.rs`.

impl[T: Eq, comptime N: usize] Eq for Array[T, N] {
    fn eq(self, rhs: Self) -> bool {
        for i in 0..N {
            if self[i] != rhs[i] {
                return false
            }
        }
        true
    }
}
impl[T: Eq + Ord, comptime N: usize] Ord for Array[T, N] {
    fn lt(self, rhs: Self) -> bool {
        for i in 0..N {
            if self[i] != rhs[i] {
                return self[i] < rhs[i]
            }
        }
        false
    }
}
impl[T: Eq] Eq for Slice[T] {
    fn eq(self, rhs: Self) -> bool {
        let n = self.len()
        if n != rhs.len() {
            return false
        }
        for i in 0..n {
            if self[i] != rhs[i] {
                return false
            }
        }
        true
    }
}
impl[T: Eq + Ord] Ord for Slice[T] {
    fn lt(self, rhs: Self) -> bool {
        let n = if self.len() < rhs.len() { self.len() } else { rhs.len() }
        for i in 0..n {
            if self[i] != rhs[i] {
                return self[i] < rhs[i]
            }
        }
        self.len() < rhs.len()
    }
}
impl[T: Hash, comptime N: usize] Hash for Array[T, N] {
    fn hash(self) -> u64 {
        var h = 0xcbf29ce484222325u64
        for i in 0..N {
            h = __hash_combine(h, self[i].hash())
        }
        h
    }
}
impl[T: Copyable, comptime N: usize] Copyable for Array[T, N] {
    fn copy(self) -> Self {
        // The bytes first, so that there is an array to write the copies to; the old bytes are not dropped.
        var out = __ptr_read[Array[T, N]](__slice_raw_ptr[T](self[..]).cast[Array[T, N]](), 0usize)
        let p = ptr_of(&out).cast[T]()
        for i in 0..N {
            __ptr_write[T](p, i, self[i].copy())
        }
        out
    }
}
impl[T: Show, comptime N: usize] Show for Array[T, N] {
    fn show(self, inout buf: String) {
        buf.push('[')
        for i in 0..N {
            if i > 0usize {
                buf.push_str(", ")
            }
            self[i].show(&buf)
        }
        buf.push(']')
    }
}
impl[T: Debug, comptime N: usize] Debug for Array[T, N] {
    fn debug(self, inout buf: String) {
        buf.push('[')
        for i in 0..N {
            if i > 0usize {
                buf.push_str(", ")
            }
            self[i].debug(&buf)
        }
        buf.push(']')
    }
}
