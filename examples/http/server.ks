// An HTTP/1.1 server on threads: every worker accepts connections from the one listener and serves
// one connection at a time. A worker makes its buffers once, so a request allocates nothing.
//
// A connection that is open but silent keeps its worker busy until the read timeout ends it, so have
// at least as many workers as connections that stay open.

use http

/// What a handler wrote.
pub type Reply {
    status: u16,
    content_type: Str,
    /// Bytes of the body at the start of the buffer that the handler got.
    len: usize,
}

/// Handlers by method and path. Filled once; then all workers read it at the same time, which is
/// why a handler has to be `Sync`.
pub type Router {
    // The key is the start of the request line: `GET /path`.
    routes: Map[String, Box[fn(http.Request, SliceMut[u8]) -> Reply + Sync]],
}

impl Router {
    pub fn new() -> Router {
        Router(routes: Map[String, Box[fn(http.Request, SliceMut[u8]) -> Reply + Sync]].new())
    }

    /// `handler` gets the request and the buffer for the body of its reply. The path has no `?`:
    /// the query is left out when a request is looked up.
    pub fn add(inout self, method: Str, path: Str, move handler: Box[fn(http.Request, SliceMut[u8]) -> Reply + Sync]) {
        let _ = self.routes.insert(f"{method} {path}".to_string(), move handler)
    }
}

/// Bytes that a request can have, head and body together, and the most a handler can reply.
pub fn buffer_len() -> usize { 16384usize }
fn max_headers() -> usize { 64usize }
fn timeout_millis() -> u32 { 10000u32 }

/// Serves connections from `listener` with `workers` threads. Returns when no worker can accept
/// connections any more.
pub fn serve[I: Io + Sync](io: I, listener: TcpListener, router: Router, workers: usize) {
    thread_scope(fn(s: ThreadScope) {
        for _ in 0..workers {
            s.spawn(fn() {
                if work(io, listener, router).is_err() {
                    io.eprintln("a worker stopped: it cannot accept connections")
                }
            })
        }
    })
}

fn work(io: Io, listener: TcpListener, router: Router) -> Result[(), IoError] {
    var buf = List[u8].filled(buffer_len(), 0u8)
    var body = List[u8].filled(buffer_len(), 0u8)
    var headers = List[http.Header].with_capacity(max_headers())
    var key = String.with_capacity(buffer_len())
    var out = Bytes.with_capacity(buffer_len() + 256usize)
    loop {
        match io.tcp_accept(listener) {
            Ok(stream) => {
                // An error or a timeout ends this connection only.
                let _ = serve_connection(io, stream, router, &buf, &body, &headers, &key, &out)
                headers.clear()
            },
            Err(IoError.ConnectionReset) => {},
            Err(e) => return Err(e),
        }
    }
}

fn serve_connection(
    io: Io,
    stream: TcpStream,
    router: Router,
    inout buf: List[u8],
    inout body: List[u8],
    inout headers: List[http.Header],
    inout key: String,
    inout out: Bytes,
) -> Result[(), IoError] {
    io.tcp_set_nodelay(stream, true)?
    io.tcp_set_read_timeout(stream, timeout_millis())?
    io.tcp_set_write_timeout(stream, timeout_millis())?
    // The bytes that are not used yet are `buf[start..have]`.
    var start = 0usize
    var have = 0usize
    // What the parser saw of the current request, and the bytes it needs before it is worth to look
    // again.
    var seen = 0usize
    var needed = 1usize
    loop {
        if have - start >= needed {
            // 0 as long as nothing is wrong.
            var error = 0u16
            var used = 0usize
            var keep_alive = true
            match http.parse_request(buf[start..have], seen, &headers) {
                Ok(http.Parsed.Partial) => {
                    seen = have - start
                    needed = seen + 1usize
                },
                Ok(http.Parsed.Head(req)) => {
                    needed = req.total_len()
                    if !has_one_host(headers, req.minor_version) {
                        error = 400u16
                    } else if needed > buf.len() {
                        error = 413u16
                    } else if have - start >= needed {
                        key.clear()
                        key.push_str(req.method)
                        key.push(' ')
                        key.push_str(without_query(req.target))
                        let reply = match router.routes.get(key) {
                            Some(handler) => handler(req, body.as_slice_mut()),
                            None => text(404u16, reason(404u16), body.as_slice_mut()),
                        }
                        keep_alive = req.keep_alive
                        write_head(&out, reply, req.minor_version, keep_alive)
                        if req.method != "HEAD" {
                            out.push_slice(body[..reply.len])
                        }
                        io.tcp_write_all(stream, out.as_slice())?
                        used = needed
                    }
                },
                Err(http.HttpError.TooManyHeaders) => { error = 431u16 },
                Err(http.HttpError.TransferEncoding) => { error = 501u16 },
                Err(_) => { error = 400u16 },
            }
            headers.clear()
            if error != 0u16 {
                return refuse(io, stream, error, &buf, &body, &out)
            }
            if used > 0usize {
                if !keep_alive {
                    return Ok(())
                }
                start += used
                seen = 0usize
                needed = 1usize
                continue
            }
        }

        if start == have {
            start = 0usize
            have = 0usize
        } else if have == buf.len() {
            if start == 0usize {
                return refuse(io, stream, 431u16, &buf, &body, &out)
            }
            for i in start..have {
                buf[i - start] = buf[i]
            }
            have -= start
            start = 0usize
        }
        let n = io.tcp_read(stream, buf.as_slice_mut()[have..])?
        if n == 0usize {
            return Ok(())
        }
        have += n
    }
}

/// Replies with an error and ends the connection: where the next request starts is unknown.
@cold
fn refuse(
    io: Io,
    stream: TcpStream,
    status: u16,
    inout buf: List[u8],
    inout body: List[u8],
    inout out: Bytes,
) -> Result[(), IoError] {
    let reply = text(status, reason(status), body.as_slice_mut())
    write_head(&out, reply, 1u8, false)
    out.push_slice(body[..reply.len])
    io.tcp_write_all(stream, out.as_slice())?
    // Closing with unread data resets the connection, and the client may lose the reply. So read what
    // it still sends, up to a limit.
    io.tcp_shutdown_write(stream)?
    for _ in 0..64 {
        if io.tcp_read(stream, buf.as_slice_mut())? == 0usize {
            break
        }
    }
    Ok(())
}

/// HTTP/1.1 requires exactly one `Host`; HTTP/1.0 may leave it out.
fn has_one_host(headers: List[http.Header], minor_version: u8) -> bool {
    var hosts = 0usize
    for h in headers.iter() {
        if h.name.byte_len() == 4usize && http.is_same_name(h.name, "host") {
            hosts += 1usize
        }
    }
    hosts == 1usize || (hosts == 0usize && minor_version == 0u8)
}

fn without_query(target: Str) -> Str {
    let bytes = target.as_bytes()
    for i in 0..bytes.len() {
        if bytes[i] == 63u8 {
            return target[..i]
        }
    }
    target
}

/// Starts `out` again with the head of `reply`. The body comes after it, so that one write sends both.
fn write_head(inout out: Bytes, reply: Reply, minor_version: u8, keep_alive: bool) {
    out.clear()
    out.push_slice("HTTP/1.1 ".as_bytes())
    push_number(&out, reply.status.to_usize())
    out.push(32u8)
    out.push_slice(reason(reply.status).as_bytes())
    out.push_slice("\r\nContent-Type: ".as_bytes())
    out.push_slice(reply.content_type.as_bytes())
    out.push_slice("\r\nContent-Length: ".as_bytes())
    push_number(&out, reply.len)
    if !keep_alive {
        out.push_slice("\r\nConnection: close".as_bytes())
    } else if minor_version == 0u8 {
        out.push_slice("\r\nConnection: keep-alive".as_bytes())
    }
    out.push_slice("\r\n\r\n".as_bytes())
}

fn push_number(inout out: Bytes, n: usize) {
    var digits: Array[u8, 20] = Array.filled(0u8)
    var at = 20usize
    var rest = n
    loop {
        at -= 1usize
        digits[at] = (rest % 10usize).wrapping_to_u8() + 48u8
        rest /= 10usize
        if rest == 0usize { break }
    }
    out.push_slice(digits[at..])
}

fn reason(status: u16) -> Str {
    match status {
        200u16 => "OK",
        400u16 => "Bad Request",
        404u16 => "Not Found",
        413u16 => "Content Too Large",
        431u16 => "Request Header Fields Too Large",
        501u16 => "Not Implemented",
        _ => "Unknown",
    }
}

/// Writes `s` to `out` at `at` and returns the position after it.
pub fn put(out: SliceMut[u8], at: usize, s: Str) -> usize {
    let bytes = s.as_bytes()
    for i in 0..bytes.len() {
        out[at + i] = bytes[i]
    }
    at + bytes.len()
}

/// A reply with `body` as plain text.
pub fn text(status: u16, body: Str, out: SliceMut[u8]) -> Reply {
    Reply(status: status, content_type: "text/plain", len: put(out, 0usize, body))
}
