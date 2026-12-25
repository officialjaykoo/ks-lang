// HTTP/1.1 request heads (Stage 4.4), parsed in place.
//
// The method, the target and the headers are views into the read buffer, and the headers go into a
// list that the caller made once per connection: parsing allocates nothing.
//
//     var buf = List[u8].filled(8192usize, 0u8)
//     var headers = List[Header].with_capacity(64usize)
//     loop {
//         headers.clear()
//         match parse_request(buf[..have], seen, &headers) {
//             Ok(Parsed.Partial) => ...    // read more, then parse again with `seen` = the old `have`
//             Ok(Parsed.Head(req)) => ...  // the body is `req.body(buf[..have])` once `have >= req.total_len()`
//             Err(e) => ...                // answer 400 and close: where the next request starts is unknown
//         }
//     }
//
// The design follows picohttpparser (Kazuho Oku and others, MIT or Perl licence): scan with SIMD for
// the byte that ends a name, target or value, and look only for the end of the head when a request arrives
// in pieces. The accepted bytes are those of Rust's httparse (Sean McArthur and others, MIT). No code
// is copied from either.
//
// Not supported: `Transfer-Encoding` (chunked bodies). It is an error, because a server that skips it
// would read the body as the next request.

pub type Header {
    name: Str,
    value: Str,
}

pub type Request {
    pub method: Str,
    pub target: Str,
    /// 1 for HTTP/1.1, 0 for HTTP/1.0.
    pub minor_version: u8,
    /// The client wants to send another request on this connection.
    pub keep_alive: bool,
    /// HTTP/1.1 requires exactly one `Host`; HTTP/1.0 may leave it out. A server has to answer 400
    /// if this is false.
    pub has_one_host: bool,
    /// Bytes up to the body.
    head_len: usize,
    content_length: usize,
}

pub enum Parsed {
    /// Everything so far is fine, but the head has not ended.
    Partial,
    Head(Request),
}

pub enum HttpError {
    BadMethod,
    BadTarget,
    BadVersion,
    BadLineEnd,
    BadHeaderName,
    BadHeaderValue,
    /// More headers than the list has room for.
    TooManyHeaders,
    /// Not a number, too large, or two different ones.
    BadContentLength,
    TransferEncoding,
}

impl Request {
    /// Bytes of the whole request. The next one starts there.
    pub fn total_len(self) -> usize {
        self.head_len + self.content_length
    }

    /// The body, if `buf` (the bytes that were parsed, and any that came after) has all of it.
    pub fn body(self, buf: Slice[u8]) -> Slice[u8] {
        buf[checked self.head_len..self.total_len()]
    }
}

/// The value of the first header called `name`, in any case.
pub fn find_header(headers: List[Header], name: Str) -> Option[Str] {
    for h in headers.iter() {
        if is_same_name(h.name, name) {
            return Some(h.value)
        }
    }
    None
}

/// Parses the request at the start of `buf`. `seen` is the length of `buf` at the last call that
/// returned `Partial` for this request, and 0 at the first call. `headers` keeps its capacity: a
/// request with more headers is an error.
pub fn parse_request(buf: Slice[u8], seen: usize, inout headers: List[Header]) -> Result[Parsed, HttpError] {
    headers.clear()
    // A client that sends one byte at a time must not make each byte cost a parse of the whole head.
    if seen > 0usize && !has_head_end(buf, seen) {
        return Ok(Parsed.Partial)
    }
    let n = buf.len()
    // Some clients send an empty line after a body.
    var i = 0usize
    while i < n && (buf[i] == 13u8 || buf[i] == 10u8) {
        match line_end(buf, i)? {
            Some(next) => { i = next },
            None => return Ok(Parsed.Partial),
        }
    }

    let method_start = i
    i = skip_token(buf, i)
    if i == n {
        return Ok(Parsed.Partial)
    }
    if i == method_start || buf[checked i] != 32u8 {
        return Err(HttpError.BadMethod)
    }
    let method = ascii(buf[checked method_start..i])

    let target_start = i + 1usize
    let (target_end, target_ascii) = skip_text(buf, target_start, 0x21u8, 0x21u8)
    if target_end == n {
        return Ok(Parsed.Partial)
    }
    if target_end == target_start || buf[checked target_end] != 32u8 {
        return Err(HttpError.BadTarget)
    }
    let target = if target_ascii {
        ascii(buf[checked target_start..target_end])
    } else {
        match text(buf[checked target_start..target_end]) {
            Some(s) => s,
            None => return Err(HttpError.BadTarget),
        }
    }
    i = target_end + 1usize

    let version = "HTTP/1.".as_bytes()
    for b in version {
        if i == n {
            return Ok(Parsed.Partial)
        }
        if buf[i] != b {
            return Err(HttpError.BadVersion)
        }
        i += 1usize
    }
    if i == n {
        return Ok(Parsed.Partial)
    }
    if buf[i] != 48u8 && buf[i] != 49u8 {
        return Err(HttpError.BadVersion)
    }
    let minor_version = buf[i] - 48u8
    match line_end(buf, i + 1usize)? {
        Some(next) => { i = next },
        None => return Ok(Parsed.Partial),
    }

    var length: Option[usize] = None
    var hosts = 0usize
    var wants_close = false
    var wants_keep_alive = false
    loop {
        if i == n {
            return Ok(Parsed.Partial)
        }
        if buf[checked i] == 13u8 || buf[i] == 10u8 {
            match line_end(buf, i)? {
                Some(next) => { i = next },
                None => return Ok(Parsed.Partial),
            }
            break
        }

        // A line that starts with a space would continue the value before it. That is obsolete, and
        // servers that disagree about it can be tricked, so it fails here as a name.
        let name_start = i
        // The bytes that end a value cannot be in a name, so the search for the end of the line starts
        // here as well: it does not have to wait for the end of the name.
        let (line_stop, line_ascii) = skip_text(buf, name_start, 0x20u8, 9u8)
        i = skip_token(buf, name_start)
        if i == n {
            return Ok(Parsed.Partial)
        }
        if i == name_start || buf[checked i] != 58u8 {
            return Err(HttpError.BadHeaderName)
        }
        let name = ascii(buf[checked name_start..i])

        i += 1usize
        while i < n && is_blank(buf[i]) {
            i += 1usize
        }
        let value_start = i
        i = line_stop
        if i == n {
            return Ok(Parsed.Partial)
        }
        if buf[checked i] != 13u8 && buf[i] != 10u8 {
            return Err(HttpError.BadHeaderValue)
        }
        var value_end = i
        while value_end > value_start && is_blank(buf[value_end - 1usize]) {
            value_end -= 1usize
        }
        let value = if line_ascii {
            ascii(buf[checked value_start..value_end])
        } else {
            match text(buf[checked value_start..value_end]) {
                Some(s) => s,
                None => return Err(HttpError.BadHeaderValue),
            }
        }
        match line_end(buf, i)? {
            Some(next) => { i = next },
            None => return Ok(Parsed.Partial),
        }

        if headers.len() == headers.capacity() {
            return Err(HttpError.TooManyHeaders)
        }
        headers.push(Header(name: name, value: value))

        match name.byte_len() {
            4usize => {
                if is_same_name(name, "host") {
                    hosts += 1usize
                }
            },
            10usize => {
                if is_same_name(name, "connection") {
                    // Nearly always one of the two alone.
                    if is_same_name(value, "keep-alive") {
                        wants_keep_alive = true
                    } else if is_same_name(value, "close") {
                        wants_close = true
                    } else {
                        wants_close = wants_close || has_token(value, "close")
                        wants_keep_alive = wants_keep_alive || has_token(value, "keep-alive")
                    }
                }
            },
            14usize => {
                if is_same_name(name, "content-length") {
                    let len = match parse_length(value) {
                        Some(len) => len,
                        None => return Err(HttpError.BadContentLength),
                    }
                    match length {
                        Some(other) => {
                            if other != len {
                                return Err(HttpError.BadContentLength)
                            }
                        },
                        None => { length = Some(len) },
                    }
                }
            },
            17usize => {
                if is_same_name(name, "transfer-encoding") {
                    return Err(HttpError.TransferEncoding)
                }
            },
            _ => {},
        }
    }

    Ok(Parsed.Head(Request(
        method: method,
        target: target,
        minor_version: minor_version,
        keep_alive: !wants_close && (minor_version == 1u8 || wants_keep_alive),
        has_one_host: hosts == 1usize || (hosts == 0usize && minor_version == 0u8),
        head_len: i,
        content_length: match length { Some(len) => len, None => 0usize },
    )))
}

/// True if an empty line ends after the first `seen` bytes, which had none.
fn has_head_end(buf: Slice[u8], seen: usize) -> bool {
    var i = if seen > 2usize { seen - 2usize } else { 0usize }
    while i + 1usize < buf.len() {
        if buf[checked i] == 10u8 {
            let next = buf[checked i + 1usize]
            if next == 10u8 || (next == 13u8 && i + 2usize < buf.len() && buf[i + 2usize] == 10u8) {
                return true
            }
        }
        i += 1usize
    }
    false
}

/// The position after the line end at `i`; `None` if it is not all there yet.
fn line_end(buf: Slice[u8], i: usize) -> Result[Option[usize], HttpError] requires i <= buf.len() {
    if i == buf.len() {
        return Ok(None)
    }
    if buf[i] == 10u8 {
        return Ok(Some(i + 1usize))
    }
    if buf[i] != 13u8 {
        return Err(HttpError.BadLineEnd)
    }
    if i + 1usize == buf.len() {
        return Ok(None)
    }
    if buf[i + 1usize] != 10u8 {
        return Err(HttpError.BadLineEnd)
    }
    Ok(Some(i + 2usize))
}

/// The first position from `start` on whose byte cannot be in a method or a header name: anything
/// but letters, digits and ``!#$%&'*+-.^_`|~``.
fn skip_token(buf: Slice[u8], start: usize) -> usize {
    // A byte is allowed if the entry for its low four bits has the bit for its high four bits.
    let by_low = Simd[u8, 16].from(
        0xE8u8, 0xFCu8, 0xF8u8, 0xFCu8, 0xFCu8, 0xFCu8, 0xFCu8, 0xFCu8,
        0xF8u8, 0xF8u8, 0xF4u8, 0x54u8, 0xD0u8, 0x54u8, 0xF4u8, 0x70u8,
    )
    let bit_of_high = Simd[u8, 16].from(
        0x01u8, 0x02u8, 0x04u8, 0x08u8, 0x10u8, 0x20u8, 0x40u8, 0x80u8,
        0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8, 0u8,
    )
    let low_bits = Simd[u8, 16].splat(0x0Fu8)
    let none = Simd[u8, 16].splat(0u8)
    var i = start
    while i < buf.len() && buf.len() - i >= 16usize {
        let v = Simd[u8, 16].load(buf, i)
        let allowed = by_low.table_lookup_16(v & low_bits) & bit_of_high.table_lookup_16(v >> 4u8)
        let stops = (allowed == none).to_bitmask()
        if stops != 0u64 {
            return i + stops.trailing_zeros().to_usize()
        }
        i += 16usize
    }
    while i < buf.len() {
        let b = buf[i].to_u64()
        // One bit for each allowed byte below 64, and below 128.
        let allowed = if b < 64u64 { 0x03FF6CFA00000000u64 } else if b < 128u64 { 0x57FFFFFFC7FFFFFEu64 } else { 0u64 }
        if (allowed >> (b & 63u64)) & 1u64 == 0u64 {
            break
        }
        i += 1usize
    }
    i
}

/// The first position from `start` on whose byte is not in `low..=0x7E`, not `extra` and below 0x80,
/// and whether all bytes before it are ASCII.
fn skip_text(buf: Slice[u8], start: usize, low: u8, extra: u8) -> (usize, bool) {
    let lows = Simd[u8, 32].splat(low)
    let deletes = Simd[u8, 32].splat(0x7Fu8)
    let extras = Simd[u8, 32].splat(extra)
    var i = start
    // The bytes from 0x80 on, in any of the vectors.
    var others = 0u64
    while i < buf.len() && buf.len() - i >= 32usize {
        let v = Simd[u8, 32].load(buf, i)
        let stops = (((v < lows) & (v != extras)) | (v == deletes)).to_bitmask()
        let high = (v > deletes).to_bitmask()
        if stops != 0u64 {
            others |= high & (stops - 1u64) & !stops
            return (i + stops.trailing_zeros().to_usize(), others == 0u64)
        }
        others |= high
        i += 32usize
    }
    while i < buf.len() {
        let b = buf[i]
        if b >= 0x80u8 {
            others = 1u64
        } else if (b < low || b == 0x7Fu8) && b != extra {
            break
        }
        i += 1usize
    }
    (i, others == 0u64)
}

fn ascii(bytes: Slice[u8]) -> Str {
    // Only called on what `skip_token` or an ASCII `skip_text` went over.
    unsafe { Str.from_utf8_unchecked(bytes) }
}

/// `bytes` as text; `None` if they are not UTF-8.
@cold
fn text(bytes: Slice[u8]) -> Option[Str] {
    match Str.try_from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(_) => None,
    }
}

fn is_blank(b: u8) -> bool {
    b == 32u8 || b == 9u8
}

fn lowercase(b: u8) -> u8 {
    if b >= 65u8 && b <= 90u8 { b + 32u8 } else { b }
}

/// True if the names are equal in any case.
pub fn is_same_name(a: Str, b: Str) -> bool {
    let x = a.as_bytes()
    let y = b.as_bytes()
    if x.len() != y.len() {
        return false
    }
    for i in 0..x.len() {
        if lowercase(x[i]) != lowercase(y[i]) {
            return false
        }
    }
    true
}

/// True if `token` is in the comma-separated list `value`.
fn has_token(value: Str, token: Str) -> bool {
    let bytes = value.as_bytes()
    var start = 0usize
    for i in 0..bytes.len() + 1usize {
        if i == bytes.len() || bytes[i] == 44u8 {
            if is_same_name(value[checked start..i].trim(), token) {
                return true
            }
            start = i + 1usize
        }
    }
    false
}

/// Digits only: a sign, a list or a space is where servers start to disagree. Lengths of 2^60 and
/// more are refused, so `total_len` cannot overflow.
fn parse_length(value: Str) -> Option[usize] {
    let digits = value.as_bytes()
    if digits.is_empty() {
        return None
    }
    var n = 0usize
    for b in digits {
        if b < 48u8 || b > 57u8 {
            return None
        }
        n = n * 10usize + (b - 48u8).to_usize()
        if n >= 1152921504606846976usize {
            return None
        }
    }
    Some(n)
}
