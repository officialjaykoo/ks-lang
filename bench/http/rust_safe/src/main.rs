//! The Rust counterpart of `examples/http`: the same worker pool, buffers, router and replies on
//! `std::net` and `httparse`. Both servers must answer every request with the same bytes.
//! Usage: http-rust-safe [port] [workers]

use std::collections::HashMap;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::time::Duration;

const BUFFER_LEN: usize = 16384;
const MAX_HEADERS: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(10);

struct Request<'a> {
    method: &'a str,
    target: &'a str,
    minor_version: u8,
    keep_alive: bool,
    total_len: usize,
    has_one_host: bool,
}

struct Reply {
    status: u16,
    content_type: &'static str,
    len: usize,
}

type Handler = Box<dyn Fn(&Request, &mut [u8]) -> Reply + Sync>;

#[derive(Default)]
struct Router {
    routes: HashMap<String, Handler>,
}

impl Router {
    fn add(&mut self, method: &str, path: &str, handler: Handler) {
        self.routes.insert(format!("{method} {path}"), handler);
    }
}

/// The buffers of a worker, made once.
struct Buffers {
    buf: Vec<u8>,
    body: Vec<u8>,
    key: String,
    out: Vec<u8>,
}

fn has_token(value: &[u8], token: &str) -> bool {
    value.split(|&b| b == b',').any(|t| t.trim_ascii().eq_ignore_ascii_case(token.as_bytes()))
}

fn parse_length(value: &[u8]) -> Option<usize> {
    if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let n = std::str::from_utf8(value).ok()?.parse::<usize>().ok()?;
    (n < 1 << 60).then_some(n)
}

/// True if an empty line ends after the first `seen` bytes, which had none.
fn has_head_end(buf: &[u8], seen: usize) -> bool {
    let tail = &buf[seen.saturating_sub(2)..];
    tail.windows(2).any(|w| w == b"\n\n") || tail.windows(3).any(|w| w == b"\n\r\n")
}

/// The request at the start of `buf`, `None` if its head is not all there, or the status to refuse
/// it with.
fn parse(buf: &[u8], seen: usize) -> Result<Option<Request<'_>>, u16> {
    if seen > 0 && !has_head_end(buf, seen) {
        return Ok(None);
    }
    let mut headers = [httparse::EMPTY_HEADER; MAX_HEADERS];
    let mut req = httparse::Request::new(&mut headers);
    let head_len = match req.parse(buf) {
        Ok(httparse::Status::Complete(n)) => n,
        Ok(httparse::Status::Partial) => return Ok(None),
        Err(httparse::Error::TooManyHeaders) => return Err(431),
        Err(_) => return Err(400),
    };
    let minor_version = req.version.ok_or(400u16)?;
    let (mut length, mut hosts) = (None, 0);
    let (mut wants_close, mut wants_keep_alive) = (false, false);
    for h in req.headers.iter() {
        match h.name.len() {
            4 if h.name.eq_ignore_ascii_case("host") => hosts += 1,
            10 if h.name.eq_ignore_ascii_case("connection") => {
                wants_close |= has_token(h.value, "close");
                wants_keep_alive |= has_token(h.value, "keep-alive");
            }
            14 if h.name.eq_ignore_ascii_case("content-length") => {
                let n = parse_length(h.value).ok_or(400u16)?;
                if length.is_some_and(|other| other != n) {
                    return Err(400);
                }
                length = Some(n);
            }
            17 if h.name.eq_ignore_ascii_case("transfer-encoding") => return Err(501),
            _ => {}
        }
    }
    Ok(Some(Request {
        method: req.method.ok_or(400u16)?,
        target: req.path.ok_or(400u16)?,
        minor_version,
        keep_alive: !wants_close && (minor_version == 1 || wants_keep_alive),
        total_len: head_len + length.unwrap_or(0),
        has_one_host: hosts == 1 || (hosts == 0 && minor_version == 0),
    }))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        _ => "Unknown",
    }
}

fn put(out: &mut [u8], at: usize, s: &str) -> usize {
    out[at..at + s.len()].copy_from_slice(s.as_bytes());
    at + s.len()
}

fn text(status: u16, body: &str, out: &mut [u8]) -> Reply {
    Reply { status, content_type: "text/plain", len: put(out, 0, body) }
}

fn push_number(out: &mut Vec<u8>, mut n: usize) {
    let mut digits = [0u8; 20];
    let mut at = digits.len();
    loop {
        at -= 1;
        digits[at] = (n % 10) as u8 + b'0';
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[at..]);
}

fn write_head(out: &mut Vec<u8>, reply: &Reply, minor_version: u8, keep_alive: bool) {
    out.clear();
    out.extend_from_slice(b"HTTP/1.1 ");
    push_number(out, reply.status.into());
    out.push(b' ');
    out.extend_from_slice(reason(reply.status).as_bytes());
    out.extend_from_slice(b"\r\nContent-Type: ");
    out.extend_from_slice(reply.content_type.as_bytes());
    out.extend_from_slice(b"\r\nContent-Length: ");
    push_number(out, reply.len);
    if !keep_alive {
        out.extend_from_slice(b"\r\nConnection: close");
    } else if minor_version == 0 {
        out.extend_from_slice(b"\r\nConnection: keep-alive");
    }
    out.extend_from_slice(b"\r\n\r\n");
}

/// Replies with an error and ends the connection, after reading what the client still sends:
/// closing with unread data could lose the reply.
#[cold]
fn refuse(mut stream: &TcpStream, status: u16, b: &mut Buffers) -> io::Result<()> {
    let reply = text(status, reason(status), &mut b.body);
    write_head(&mut b.out, &reply, 1, false);
    b.out.extend_from_slice(&b.body[..reply.len]);
    stream.write_all(&b.out)?;
    stream.shutdown(Shutdown::Write)?;
    for _ in 0..64 {
        if stream.read(&mut b.buf)? == 0 {
            break;
        }
    }
    Ok(())
}

fn serve_connection(mut stream: &TcpStream, router: &Router, b: &mut Buffers) -> io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let (mut start, mut have) = (0, 0);
    let (mut seen, mut needed) = (0, 1);
    loop {
        if have - start >= needed {
            match parse(&b.buf[start..have], seen) {
                Ok(None) => {
                    seen = have - start;
                    needed = seen + 1;
                }
                Ok(Some(req)) => {
                    needed = req.total_len;
                    if !req.has_one_host {
                        return refuse(stream, 400, b);
                    }
                    if needed > b.buf.len() {
                        return refuse(stream, 413, b);
                    }
                    if have - start >= needed {
                        b.key.clear();
                        b.key.push_str(req.method);
                        b.key.push(' ');
                        b.key.push_str(req.target.split('?').next().unwrap_or(""));
                        let reply = match router.routes.get(&b.key) {
                            Some(handler) => handler(&req, &mut b.body),
                            None => text(404, reason(404), &mut b.body),
                        };
                        write_head(&mut b.out, &reply, req.minor_version, req.keep_alive);
                        if req.method != "HEAD" {
                            b.out.extend_from_slice(&b.body[..reply.len]);
                        }
                        stream.write_all(&b.out)?;
                        if !req.keep_alive {
                            return Ok(());
                        }
                        start += needed;
                        (seen, needed) = (0, 1);
                        continue;
                    }
                }
                Err(status) => return refuse(stream, status, b),
            }
        }

        if start == have {
            (start, have) = (0, 0);
        } else if have == b.buf.len() {
            if start == 0 {
                return refuse(stream, 431, b);
            }
            b.buf.copy_within(start..have, 0);
            have -= start;
            start = 0;
        }
        let n = stream.read(&mut b.buf[have..])?;
        if n == 0 {
            return Ok(());
        }
        have += n;
    }
}

fn work(listener: &TcpListener, router: &Router) -> io::Result<()> {
    let mut buffers = Buffers {
        buf: vec![0; BUFFER_LEN],
        body: vec![0; BUFFER_LEN],
        key: String::with_capacity(BUFFER_LEN),
        out: Vec::with_capacity(BUFFER_LEN + 256),
    };
    loop {
        match listener.accept() {
            // An error or a timeout ends this connection only.
            Ok((stream, _)) => drop(serve_connection(&stream, router, &mut buffers)),
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            Err(e) => return Err(e),
        }
    }
}

fn main() -> io::Result<()> {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().and_then(|a| a.parse().ok()).unwrap_or(8080);
    let workers: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(8);

    let mut router = Router::default();
    router.add("GET", "/plaintext", Box::new(|_, out| text(200, "Hello, World!", out)));
    router.add(
        "GET",
        "/json",
        Box::new(|_, out| {
            let mut len = put(out, 0, "{\"message\":\"");
            len = put(out, len, "Hello, World!");
            len = put(out, len, "\"}");
            Reply { status: 200, content_type: "application/json", len }
        }),
    );

    let listener = TcpListener::bind(("127.0.0.1", port))?;
    println!("listening on {}", listener.local_addr()?);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                if work(&listener, &router).is_err() {
                    eprintln!("a worker stopped: it cannot accept connections");
                }
            });
        }
    });
    Ok(())
}
