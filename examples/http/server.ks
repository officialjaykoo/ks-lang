// An HTTP/1.1 server, in two forms with the same code for a connection.
//
// `serve_tasks` starts a task for each connection. With an `EventedIo` a silent connection costs its
// buffers and no thread, so there may be thousands.
//
// `serve` has threads: every worker accepts connections from the one listener and serves one at a time.
// A connection that is open but silent keeps its worker busy until the read timeout ends it, so have
// at least as many workers as connections that stay open.
//
// A worker or a connection makes its buffers once, so a request allocates nothing.

use std.thread.ThreadScope
use std.thread.thread_scope
use std.net.TcpListener
use std.net.TcpStream
use std.time.Duration
use http

/// What a handler wrote.
pub type Reply {
    pub status: u16,
    pub content_type: Str,
    /// Bytes of the body at the start of the buffer that the handler got.
    pub len: usize,
}

type Route {
    method: String,
    handler: Box[fn(http.Request, SliceMut[u8]) -> Reply + Sync],
}

/// Handlers by path, and by method for each path. Filled once; then all workers read it at the same
/// time, which is why a handler has to be `Sync`.
pub type Router {
    paths: Map[String, List[Route]],
}

impl Router {
    pub fn new() -> Router {
        Router(paths: Map[String, List[Route]].new())
    }

    /// `handler` gets the request and the buffer for the body of its reply. The path has no `?`:
    /// the query is left out when a request is looked up.
    pub fn add(inout self, method: Str, path: Str, move handler: Box[fn(http.Request, SliceMut[u8]) -> Reply + Sync]) {
        var routes = match self.paths.remove(path) { Some(routes) => routes, None => List[Route].new() }
        routes.push(Route(method: method.to_string(), handler: move handler))
        let _ = self.paths.insert(path.to_string(), move routes)
    }

    /// The reply to `req`, with its body in `out`.
    fn reply(self, req: http.Request, out: SliceMut[u8]) -> Reply {
        match self.paths.get(without_query(req.target)) {
            Some(routes) => {
                let routes = routes.as_slice()
                for i in 0..routes.len() {
                    if routes[i].method.as_str() == req.method {
                        return routes[i].handler(req, out)
                    }
                }
            },
            None => {},
        }
        text(404u16, reason(404u16), out)
    }
}

/// Bytes that a request can have, head and body together, and the most a handler can reply.
pub fn buffer_len() -> usize { 16384usize }
fn max_headers() -> usize { 64usize }
fn time_limit() -> Duration { Duration.from_secs(10u64) }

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

/// Serves each connection from `listener` in a task of its own. Returns when `io` can accept no more and
/// the last connection has ended.
pub fn serve_tasks[I: Io + Sync](io: I, listener: TcpListener, router: Router) {
    task_group g {
        loop {
            match io.tcp_accept(listener) {
                Ok(stream) => g.start(fn [move stream]() {
                    var buf = List[u8].filled(buffer_len(), 0u8)
                    var body = List[u8].filled(buffer_len(), 0u8)
                    var headers = List[http.Header].with_capacity(max_headers())
                    var out = Bytes.with_capacity(buffer_len() + 256usize)
                    // An error or a timeout ends this connection only.
                    let _ = serve_connection(io, stream, router, &buf, &body, &headers, &out)
                }),
                Err(IoError.ConnectionReset) => {},
                Err(_) => {
                    io.eprintln("the server cannot accept connections any more")
                    break
                },
            }
        }
    }
}

fn work(io: Io, listener: TcpListener, router: Router) -> Result[(), IoError] {
    var buf = List[u8].filled(buffer_len(), 0u8)
    var body = List[u8].filled(buffer_len(), 0u8)
    var headers = List[http.Header].with_capacity(max_headers())
    var out = Bytes.with_capacity(buffer_len() + 256usize)
    loop {
        match io.tcp_accept(listener) {
            Ok(stream) => {
                // An error or a timeout ends this connection only.
                let _ = serve_connection(io, stream, router, &buf, &body, &headers, &out)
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
    inout out: Bytes,
) -> Result[(), IoError] {
    io.tcp_set_nodelay(stream, true)?
    io.tcp_set_read_timeout(stream, Some(time_limit()))?
    io.tcp_set_write_timeout(stream, Some(time_limit()))?
    // The bytes that are not used yet are `buf[start..have]`.
    var start = 0usize
    var have = 0usize
    // What the parser saw of the current request, and the bytes it needs before it is worth to look
    // again.
    var seen = 0usize
    var needed = 1usize
    loop {
        assert(start <= have && have <= buf.len())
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
                    if !req.has_one_host {
                        error = 400u16
                    } else if needed > buf.len() {
                        error = 413u16
                    } else if have - start >= needed {
                        let reply = router.reply(req, body.as_slice_mut())
                        keep_alive = req.keep_alive
                        write_head(&out, reply, req.minor_version, keep_alive)
                        if req.method != "HEAD" {
                            // The handler chose the length.
                            out.push_slice(body[checked ..reply.len])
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
        assert(have <= buf.len())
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
    out.push_slice(body[checked ..reply.len])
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

fn without_query(target: Str) -> Str {
    let bytes = target.as_bytes()
    for i in 0..bytes.len() {
        if bytes[i] == 63u8 {
            // Stops if no character ends there.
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
    // No `usize` has more digits.
    while at > 0usize {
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
    let to = out[checked at..]
    assert(bytes.len() <= to.len())
    for i in 0..bytes.len() {
        to[i] = bytes[i]
    }
    at + bytes.len()
}

/// A reply with `body` as plain text.
pub fn text(status: u16, body: Str, out: SliceMut[u8]) -> Reply {
    Reply(status: status, content_type: "text/plain", len: put(out, 0usize, body))
}
