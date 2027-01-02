# Strings and bytes

A string is UTF-8. Positions and lengths are in bytes. See [strings](../strings.md), [formatting](../formatting.md).

```text
Str, String  // text: a view, an owner
    byte_len(self) -> usize  // the length in bytes; there is no `len()`
    count_chars(self) -> usize  // the number of characters: O(n)
    is_empty(self) -> bool  // no bytes
    as_bytes(self) -> Slice[u8]  // a view; the way to look at single bytes
    as_ptr(self) -> *u8  // for `unsafe` code
    to_string(self) -> String  // [A] a copy
    try_parse_i64(self) -> Option[i64]  // like `i64.try_parse`
    try_parse_u64(self) -> Option[u64]  // like `u64.try_parse`
    try_parse_usize(self) -> Option[usize]  // like `usize.try_parse`
    try_parse_f64(self) -> Option[f64]  // like `f64.try_parse`
    trim(self) -> Str  // without white space at both ends
    trim_start(self) -> Str  // at the start
    trim_end(self) -> Str  // at the end
    starts_with(self, prefix: Str) -> bool  // compares the start
    ends_with(self, suffix: Str) -> bool  // compares the end
    find(self, needle: Str) -> Option[usize]  // the byte where it first starts
    contains(self, needle: Str) -> bool  // it is somewhere
    strip_prefix(self, prefix: Str) -> Option[Str]  // a view of the text after `prefix`; `None` if it does not start with it. `prefix` has to live as long as the result
    strip_suffix(self, suffix: Str) -> Option[Str]  // a view of the text before `suffix`; `None` if it does not end with it. `suffix` has to live as long as the result
    split_once(self, sep: Str) -> Option[(Str, Str)]  // views of the text before and after the first `sep`; `None` without one. An empty `sep` is found at the start. `sep` has to live as long as the result
    rsplit_once(self, sep: Str) -> Option[(Str, Str)]  // the same for the last `sep`; an empty one is found at the end
    replaced(self, from: Str, to: Str) -> String  // [A] a copy with `to` in place of each `from`; the same text if `from` is empty
    chars(self) -> Chars  // gives `char`
    char_indices(self) -> CharIndices  // gives `(usize, char)`: the byte where each character starts, and the character; no `rev()`
    bytes(self) -> SliceIter[u8]  // gives `u8`
    lines(self) -> Lines  // gives `Str`, without line ends
    split_whitespace(self) -> SplitWhitespace  // gives the words, as `Str`: what is between spaces, tabs and line ends, never an empty one
    split(self, sep: Str) -> Split  // gives `Str`; two separators in a row give an empty one
    is Eq, Ord, Hash, Show, Debug, Encode
Str
    try_from_utf8(s: Slice[u8]) -> Result[Str, Utf8Error]  // a view of bytes as text
    utf8_errors(s: Slice[u8], at: usize) -> u64 requires at >= 3 && at + 32 <= s.len()  // for scanners: bit `k` is set if `s[at + k]` cannot come next in UTF-8; a character that is cut off sets the bit behind it
    skip_ascii_ws(s: Slice[u8], at: usize) -> usize  // for scanners: the first byte from `at` on that is no space, tab or line end, or `s.len()`
    find_quote(s: Slice[u8], at: usize) -> (usize, bool)  // for scanners: the first `"` from `at` on, or `s.len()`; and whether the bytes before it are ASCII without `\` and without bytes below 32
    unsafe from_utf8_unchecked(s: Slice[u8]) -> Str  // without the check
String
    new() -> String  // empty
    with_capacity(cap: usize) -> String  // [A] empty, with room for `cap` bytes
    from_str(s: Str) -> String  // [A] a copy
    try_from_utf8(move bytes: Bytes) -> Result[String, Utf8Error]  // keeps the memory of `bytes`
    capacity(self) -> usize  // the bytes there is room for
    as_str(self) -> Str  // a view
    into_bytes(move self) -> Bytes  // keeps the memory
    push(inout self, c: char)  // [G] adds a character
    push_str(inout self, s: Str)  // [G] adds a string
    clear(inout self)  // empties it, keeps the memory
    truncate(inout self, new_len: usize)  // cuts off the bytes from `new_len` on; stops the program inside a character
    uppercase(inout self)  // a to z only, in place
    lowercase(inout self)  // A to Z only, in place
    uppercased(self) -> String  // [A] a changed copy
    lowercased(self) -> String  // [A] a changed copy
    repeated(self, n: usize) -> String  // [A] `n` times in a row
    iter(self) -> Chars  // like `chars()`
    into_iter(move self) -> ListIntoIter[u8]  // gives the bytes
    is Clone, Decode
built in: format strings  // `f"..."`
    to_string(self) -> String  // [A] `f"{a} {b:.2}".to_string()`
built in: Str
    clone(self) -> Str  // the same view; `to_string()` copies the text
built in: String
    write_format(inout self, f: Format)  // [G] adds text: `buf.write_format(f"{a}")`
Bytes  // a growable list of bytes
    new() -> Bytes  // empty
    with_capacity(cap: usize) -> Bytes  // [A] empty, with room for `cap`
    filled(len: usize, val: u8) -> Bytes  // [A] `len` times `val`
    from_slice(s: Slice[u8]) -> Bytes  // [A] a copy
    len(self) -> usize  // the number of bytes
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the bytes there is room for
    push(inout self, b: u8)  // [G] adds a byte
    push_slice(inout self, s: Slice[u8])  // [G] adds bytes
    pop(inout self) -> Option[u8]  // takes the last one
    get(self, idx: usize) -> Option[u8]  // `None` out of range
    set(inout self, idx: usize, b: u8) requires idx < self.len()  // like `b[idx] = byte`
    reverse(inout self)  // the last byte first
    map_bytes(inout self, table: Array[u8, 256])  // `table[b]` in place of each byte `b`
    reverse_map_bytes(inout self, table: Array[u8, 256])  // both in one pass
    clear(inout self)  // empties it, keeps the memory
    truncate(inout self, new_len: usize)  // keeps the first `new_len` bytes, keeps the memory
    resize(inout self, new_len: usize, val: u8)  // [G] resizes to `new_len`, filling new bytes with `val`
    as_slice(self) -> Slice[u8]  // a view
    as_slice_mut(inout self) -> SliceMut[u8]  // a view to write to
    as_ptr(self) -> *u8  // for `unsafe` code
    iter(self) -> SliceIter[u8]  // gives `u8`
    iter_mut(inout self) -> SliceMutIter[u8]  // gives `MutElem[u8]`
    into_iter(move self) -> ListIntoIter[u8]  // gives `u8`
    is Clone, Eq, Hash, Show, Debug, Index, Encode, Decode
enum Utf8Error: InvalidUtf8  // bytes that are not UTF-8
CString  // a string for C
    from_str(s: Str) -> CString  // [A] a copy with a zero byte at the end
    as_ptr(self) -> *u8  // for a C function
    byte_len(self) -> usize  // without the zero byte
    is Clone
functions
    unsafe cstr_to_string(p: *u8) -> String  // [A] a copy of a C string
    unsafe call_address(function: usize, a: Array[usize, 12]) -> usize  // calls a C function at an address with up to 12 numbers or pointers, no floats; it does not see those that it does not take
    unsafe slice_from_raw[T](p: *T, count: usize) -> Slice[T]  // a read-only view of `count` elements at `p`
    unsafe slice_mut_from_raw[T](p: *T, count: usize) -> SliceMut[T]  // a mutable view of `count` elements at `p`
Library  // a C library that is looked for when the program runs, for one that is not on every system. It stays loaded
    unsafe open(name: Str) -> Option[Library]  // [A] by name from where the system has its own, or by its whole path; `None` if it is not there
    find(self, name: Str) -> Option[usize]  // [A] the address of a function
CLong  // C `long` (32-bit signed on Windows, 64-bit on Linux)
    from_i32(x: i32) -> CLong  // from a 32-bit signed integer
    from_i64(x: i64) -> CLong  // from a 64-bit signed integer (wrapping on Windows)
    as_i32(self) -> i32  // to a 32-bit signed integer (wrapping on Linux)
    as_i64(self) -> i64  // to a 64-bit signed integer
CULong  // C `unsigned long` (32-bit unsigned on Windows, 64-bit on Linux)
    from_u32(x: u32) -> CULong  // from a 32-bit unsigned integer
    from_u64(x: u64) -> CULong  // from a 64-bit unsigned integer (wrapping on Windows)
    as_u32(self) -> u32  // to a 32-bit unsigned integer (wrapping on Linux)
    as_u64(self) -> u64  // to a 64-bit unsigned integer
CChar  // C `char` (signed on x86-64, unsigned on ARM64 Linux)
    from_i8(x: i8) -> CChar  // from a signed byte
    from_u8(x: u8) -> CChar  // from an unsigned byte
    as_i8(self) -> i8  // to a signed byte
    as_u8(self) -> u8  // to an unsigned byte
```

```pado
@test
fn test_text() {
    var buf = String.new()
    buf.write_format(f"{1}-{2}")
    assert(buf == f"{1}-2".to_string())
}

@test
fn test_parts() {
    let line = "path=a=b.pa".to_string()
    let (key, value) = line.split_once("=").unwrap()
    assert(key == "path" && value == "a=b.pa")
    assert(line.rsplit_once("=").unwrap().1 == "b.pa")
    assert(line.strip_suffix(".pa").unwrap() == "path=a=b")
    assert(line.strip_prefix("b").is_none() && key.clone() == "path")
}

// The byte after the name that `text` starts with.
fn name_end(text: Str) -> usize {
    for (i, c) in text.char_indices() {
        if !(c.is_ascii_alphanumeric() || c == '_') {
            return i
        }
    }
    text.byte_len()
}

@test
fn test_name_end() {
    assert(name_end("max_2(a)") == 5 && name_end("é") == 0 && name_end("x") == 1)
}
```
