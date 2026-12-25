// Strings of C.

@lang(CString) pub type CString {
    buf: Bytes,
}

impl CString {
    pub fn from_str(s: Str) -> CString {
        let n = s.byte_len()
        var b = Bytes.with_capacity(n + 1usize)
        b.push_slice(s.as_bytes())
        b.push(0u8)
        CString(buf: move b)
    }

    pub fn as_ptr(self) -> *u8 {
        self.buf.as_ptr()
    }

    pub fn byte_len(self) -> usize {
        self.buf.len() - 1usize
    }
}

impl Copyable for CString {
    fn copy(self) -> CString {
        CString(buf: self.buf.copy())
    }
}

pub unsafe fn cstr_to_string(p: *u8) -> String {
    var b = Bytes.new()
    if p.is_null() {
        return String.new()
    }
    var i: isize = 0isize
    loop {
        let ch = p.offset(i).read()
        if ch == 0u8 {
            break
        }
        b.push(ch)
        i += 1isize
    }
    match String.try_from_utf8(move b) {
        Ok(s) => s,
        Err(_) => String.new(),
    }
}
