//! `bench/http/rust_safe` with a Tokio task for each connection: the counterpart of the task form of
//! `examples/http`. It must answer every request with the same bytes.
//! Usage: http [port]

#[path = "../../../../http/rust_safe/src/parse.rs"]
mod parse;

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::sync::Arc;
use std::time::Duration;

use parse::{Request, parse};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

const BUFFER_LEN: usize = 16384;
const TIMEOUT: Duration = Duration::from_secs(10);

struct Reply {
    status: u16,
    content_type: &'static str,
    len: usize,
}

type Handler = Box<dyn Fn(&Request, &mut [u8]) -> Reply + Send + Sync>;

struct Route {
    method: String,
    handler: Handler,
}

/// Handlers by path, and by method for each path.
#[derive(Default)]
struct Router {
    paths: HashMap<String, Vec<Route>>,
}

impl Router {
    fn add(&mut self, method: &str, path: &str, handler: Handler) {
        self.paths.entry(path.into()).or_default().push(Route { method: method.into(), handler });
    }

    /// The reply to `req`, with its body in `out`.
    fn reply(&self, req: &Request, out: &mut [u8]) -> Reply {
        let path = req.target.split('?').next().unwrap_or("");
        let routes = self.paths.get(path).map_or(&[][..], |routes| routes);
        match routes.iter().find(|r| r.method == req.method) {
            Some(route) => (route.handler)(req, out),
            None => text(404, reason(404), out),
        }
    }
}

/// The buffers of a connection, made once.
struct Buffers {
    buf: Vec<u8>,
    body: Vec<u8>,
    out: Vec<u8>,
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

async fn read(stream: &mut TcpStream, to: &mut [u8]) -> io::Result<usize> {
    timeout(TIMEOUT, stream.read(to)).await?
}

async fn write(stream: &mut TcpStream, from: &[u8]) -> io::Result<()> {
    timeout(TIMEOUT, stream.write_all(from)).await?
}

/// Replies with an error and ends the connection, after reading what the client still sends:
/// closing with unread data could lose the reply.
#[cold]
async fn refuse(stream: &mut TcpStream, status: u16, b: &mut Buffers) -> io::Result<()> {
    let reply = text(status, reason(status), &mut b.body);
    write_head(&mut b.out, &reply, 1, false);
    b.out.extend_from_slice(&b.body[..reply.len]);
    write(stream, &b.out).await?;
    stream.shutdown().await?;
    for _ in 0..64 {
        if read(stream, &mut b.buf).await? == 0 {
            break;
        }
    }
    Ok(())
}

async fn serve_connection(stream: &mut TcpStream, router: &Router, b: &mut Buffers) -> io::Result<()> {
    stream.set_nodelay(true)?;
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
                        return refuse(stream, 400, b).await;
                    }
                    if needed > b.buf.len() {
                        return refuse(stream, 413, b).await;
                    }
                    if have - start >= needed {
                        let reply = router.reply(&req, &mut b.body);
                        write_head(&mut b.out, &reply, req.minor_version, req.keep_alive);
                        if req.method != "HEAD" {
                            b.out.extend_from_slice(&b.body[..reply.len]);
                        }
                        write(stream, &b.out).await?;
                        if !req.keep_alive {
                            return Ok(());
                        }
                        start += needed;
                        (seen, needed) = (0, 1);
                        continue;
                    }
                }
                Err(status) => return refuse(stream, status, b).await,
            }
        }

        if start == have {
            (start, have) = (0, 0);
        } else if have == b.buf.len() {
            if start == 0 {
                return refuse(stream, 431, b).await;
            }
            b.buf.copy_within(start..have, 0);
            have -= start;
            start = 0;
        }
        let n = read(stream, &mut b.buf[have..]).await?;
        if n == 0 {
            return Ok(());
        }
        have += n;
    }
}

async fn serve(port: u16, router: Arc<Router>) -> io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    println!("listening on {}", listener.local_addr()?);
    loop {
        match listener.accept().await {
            Ok((mut stream, _)) => {
                let router = router.clone();
                tokio::spawn(async move {
                    let mut buffers = Buffers {
                        buf: vec![0; BUFFER_LEN],
                        body: vec![0; BUFFER_LEN],
                        out: Vec::with_capacity(BUFFER_LEN + 256),
                    };
                    // An error or a timeout ends this connection only.
                    drop(serve_connection(&mut stream, &router, &mut buffers).await);
                });
            }
            Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
            Err(e) => return Err(e),
        }
    }
}

fn main() -> io::Result<()> {
    let port: u16 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(8080);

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

    let router = Arc::new(router);
    tasks_rust::runtime().block_on(async { tokio::spawn(serve(port, router)).await.unwrap() })
}
