// Strings of C, and libraries that are only looked for when the program runs.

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

impl Clone for CString {
    fn clone(self) -> CString {
        CString(buf: self.buf.clone())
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

/// A library of C that is looked for when the program runs. For one that is not on every system: `@link` needs it to build the program. It
/// stays loaded until the program ends.
@derive(Copy)
pub type Library {
    handle: usize,
}

impl Library {
    /// Loads a library by its name, as `secur32.dll` or `libz.so.1`, from where the system has its own, or by its whole path. `None` if it is
    /// not there. It runs what the library does when it is loaded, so it has to be one to trust.
    pub unsafe fn open(name: Str) -> Option[Library] {
        let handle = __library_open(name)
        if handle == 0usize { None } else { Some(Library(handle: handle)) }
    }

    /// The address of one of its functions, for `call_address`.
    pub fn find(self, name: Str) -> Option[usize] {
        let at = __library_find(self.handle, CString.from_str(name))
        if at == 0usize { None } else { Some(at) }
    }
}

/// Calls the C function at an address with up to 12 numbers or pointers; it does not see those that it has no parameter for. The result is a
/// word whose upper bits mean nothing if the function returns less: `.wrapping_to_i32()`. It has to be a function without floats, and with a
/// fixed number of parameters.
pub unsafe fn call_address(function: usize, a: Array[usize, 12]) -> usize {
    __call_c_12(function, a[0], a[1], a[2], a[3], a[4], a[5], a[6], a[7], a[8], a[9], a[10], a[11])
}

/// A read-only view of `count` contiguous elements starting at `p`. The caller must guarantee that `p` is properly aligned and valid for reading `count` initialized `T` values, and that the memory is not modified or freed while the view is in use.
pub unsafe fn slice_from_raw[T](p: *T, count: usize) -> Slice[T] {
    __slice_from_raw[T](p, count)
}

/// A mutable view of `count` contiguous elements starting at `p`. The caller must guarantee that `p` is properly aligned, valid for reading and writing `count` initialized `T` values, and exclusively accessed (no aliasing pointers or views) while the view is in use.
pub unsafe fn slice_mut_from_raw[T](p: *T, count: usize) -> SliceMut[T] {
    __slice_mut_from_raw[T](p, count)
}
