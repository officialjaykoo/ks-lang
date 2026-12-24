//! `examples/http/main.ks` and its Rust counterpart `bench/http/rust_safe` answer the same requests
//! with the same bytes, and the KS server allocates nothing per request. The KS server has two forms:
//! threads, and with no number of workers a task for each connection.
//!
//! Windows only: `BlockingIo` has no sockets elsewhere yet.
#![cfg(windows)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A running server; dropped, it is stopped.
struct Server {
    child: Child,
    addr: SocketAddr,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(exe: &Path, workers: usize) -> Server {
    let mut child = Command::new(exe)
        .args(["0", &workers.to_string()])
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the server");
    let mut line = String::new();
    BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    let addr = line.trim().strip_prefix("listening on ").expect("the address").parse().unwrap();
    Server { child, addr }
}

fn run(cmd: &mut Command) {
    let out = cmd.output().unwrap();
    assert!(out.status.success(), "{cmd:?}:\n{}", String::from_utf8_lossy(&out.stderr));
}

fn ks_exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let exe = Path::new(env!("CARGO_TARGET_TMPDIR")).join("ks_http_server.exe");
        let main = root().join("examples/http/main.ks");
        run(Command::new(env!("CARGO_BIN_EXE_ksc")).arg("build").arg(main).arg("-o").arg(&exe));
        exe
    })
}

fn rust_exe() -> &'static Path {
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| {
        let bench = root().join("bench");
        run(Command::new(env!("CARGO"))
            .args(["build", "--quiet", "-p", "http-rust-safe", "--target-dir", "target"])
            .current_dir(&bench));
        bench.join("target/debug/http-rust-safe.exe")
    })
}

fn connect(addr: SocketAddr) -> TcpStream {
    let s = TcpStream::connect(addr).unwrap();
    s.set_nodelay(true).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s
}

/// Everything the server answers to `input`, sent in blocks of `block` bytes on one connection.
fn answer(addr: SocketAddr, input: &[u8], block: usize) -> String {
    let mut s = connect(addr);
    for part in input.chunks(block) {
        // The server may have refused the request already.
        if s.write_all(part).is_err() {
            break;
        }
    }
    let _ = s.shutdown(Shutdown::Write);
    let mut out = Vec::new();
    s.read_to_end(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

fn reply(status: &str, kind: &str, extra: &str, body: &str) -> String {
    let len = body.len();
    format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {len}{extra}\r\n\r\n{body}")
}

fn refused(status: &str) -> String {
    reply(status, "text/plain", "\r\nConnection: close", status.split_once(' ').unwrap().1)
}

#[test]
fn both_servers_answer_with_the_same_bytes() {
    const CLOSE: &str = "\r\nConnection: close";
    let hello = |extra: &str| reply("200 OK", "text/plain", extra, "Hello, World!");
    let json = |extra: &str| reply("200 OK", "application/json", extra, "{\"message\":\"Hello, World!\"}");
    let missing = |extra: &str| reply("404 Not Found", "text/plain", extra, "Not Found");
    let get = |path: &str| format!("GET {path} HTTP/1.1\r\nHost: a\r\n\r\n");
    let with = |headers: &str| format!("GET /plaintext HTTP/1.1\r\nHost: a\r\n{headers}\r\n");
    let bad = || refused("400 Bad Request");

    let long = "x".repeat(20000);
    let many: String = (0..64).map(|i| format!("H{i}: v\r\n")).collect();
    let pipelined = get("/plaintext") + &get("/json") + &get("/nope") + &get("/plaintext");
    let cases = [
        ("text", get("/plaintext"), hello("")),
        ("json", get("/json"), json("")),
        ("query", get("/json?a=b?c"), json("")),
        ("not found", get("/"), missing("")),
        ("other method", get("/json").replace("GET", "POST"), missing("")),
        ("absolute target", get("http://a/json"), missing("")),
        ("head", get("/x").replace("GET", "HEAD") + &get("/json"),
            missing("").strip_suffix("Not Found").unwrap().to_string() + &json("")),
        ("pipelined", pipelined.clone(), hello("") + &json("") + &missing("") + &hello("")),
        // More than the buffer holds at once.
        ("many pipelined", pipelined.repeat(300), (hello("") + &json("") + &missing("") + &hello("")).repeat(300)),
        ("close", with("Connection: close\r\n") , hello(CLOSE)),
        ("close in a list", with("Connection: TE, Close\r\n"), hello(CLOSE)),
        ("1.0", "GET /json HTTP/1.0\r\n\r\n".into(), json(CLOSE)),
        ("1.0 keep-alive", "GET /json HTTP/1.0\r\nConnection: keep-alive\r\n\r\n".repeat(2),
            json("\r\nConnection: keep-alive").repeat(2)),
        // The body is skipped, whatever is in it.
        ("body", "POST /json HTTP/1.1\r\nHost: a\r\nContent-Length: 18\r\n\r\nGET / HTTP/1.1\r\n\r\n".to_string() + &get("/json"),
            missing("") + &json("")),
        ("large body", format!("POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 16000\r\n\r\n{}", &long[..16000]) + &get("/json"),
            missing("") + &json("")),
        ("bare line feeds", "\r\nGET /json HTTP/1.1\nHost: a\n\n".into(), json("")),
        ("incomplete", "GET /json HTTP/1.1\r\nHost: a\r\n".into(), String::new()),
        ("nothing", String::new(), String::new()),
        ("no host", "GET /json HTTP/1.1\r\n\r\n".into(), bad()),
        ("two hosts", with("Host: b\r\n"), bad()),
        ("bad method", get("/").replace("GET", "G(T"), bad()),
        ("bad target", get("/a\tb"), bad()),
        ("bad version", get("/").replace("1.1", "2.0"), bad()),
        ("space before colon", with("A : b\r\n"), bad()),
        ("folded header", with("A: b\r\n c\r\n"), bad()),
        ("lone carriage return", with("A: b\rc\r\n"), bad()),
        ("control byte", with("A: b\u{1}c\r\n"), bad()),
        ("length with sign", with("Content-Length: +1\r\n"), bad()),
        ("two lengths", with("Content-Length: 1\r\nContent-Length: 2\r\n"), bad()),
        ("huge length", with("Content-Length: 99999999999999999999\r\n"), bad()),
        ("good, then bad", get("/json") + "nonsense\r\n\r\n", json("") + &bad()),
        ("chunked", with("Transfer-Encoding: chunked\r\n"), refused("501 Not Implemented")),
        ("too many headers", with(&many), refused("431 Request Header Fields Too Large")),
        ("head too large", with(&format!("A: {long}\r\n")), refused("431 Request Header Fields Too Large")),
        ("body too large", with("Content-Length: 20000\r\n") + &long, refused("413 Content Too Large")),
    ];

    let servers = [("KS", start(ks_exe(), 2)), ("KS tasks", start(ks_exe(), 0)), ("Rust", start(rust_exe(), 2))];
    let mut wrong = String::new();
    for (name, input, want) in &cases {
        // Whole, in pieces, and for short inputs byte by byte.
        for block in [input.len().max(1), 1000, 7, 1] {
            if block < 1000 && input.len() > 1000 {
                continue;
            }
            for (lang, server) in &servers {
                let got = answer(server.addr, input.as_bytes(), block);
                if got != *want {
                    wrong += &format!("{lang}, `{name}` in blocks of {block}:\n{got:?}\nwanted\n{want:?}\n");
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Reads one reply and returns its body.
fn read_reply(s: &mut BufReader<TcpStream>) -> String {
    let mut len = 0;
    loop {
        let mut line = String::new();
        s.read_line(&mut line).unwrap();
        if let Some(n) = line.strip_prefix("Content-Length: ") {
            len = n.trim().parse().unwrap();
        }
        if line == "\r\n" {
            break;
        }
        assert!(!line.is_empty(), "the connection ended");
    }
    let mut body = vec![0; len];
    s.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

fn get(s: &mut BufReader<TcpStream>, path: &str) -> String {
    write!(s.get_mut(), "GET {path} HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
    read_reply(s)
}

/// All workers use the router at the same time; more connections than workers wait for their turn.
#[test]
fn many_connections_at_once() {
    for (exe, workers) in [(ks_exe(), 4), (ks_exe(), 0), (rust_exe(), 4)] {
        let server = start(exe, workers);
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| {
                    let mut c = BufReader::new(connect(server.addr));
                    for _ in 0..200 {
                        assert_eq!(get(&mut c, "/plaintext"), "Hello, World!");
                        assert_eq!(get(&mut c, "/json"), "{\"message\":\"Hello, World!\"}");
                        assert_eq!(get(&mut c, "/nope"), "Not Found");
                    }
                });
            }
        });
    }
}

/// Connections that say nothing, or stop inside a request, keep no thread of the task form: the others
/// are served at once, and the silent ones still work afterwards.
#[test]
fn silent_connections_block_nobody() {
    let server = start(ks_exe(), 0);
    let mut silent: Vec<_> = (0..500).map(|_| BufReader::new(connect(server.addr))).collect();
    for c in silent.iter_mut().step_by(2) {
        write!(c.get_mut(), "GET /json HT").unwrap();
    }
    let begin = std::time::Instant::now();
    for _ in 0..20 {
        let mut c = BufReader::new(connect(server.addr));
        for _ in 0..20 {
            assert_eq!(get(&mut c, "/plaintext"), "Hello, World!");
        }
    }
    // The read timeout of the server is 10 seconds: nobody waited for one.
    assert!(begin.elapsed() < Duration::from_secs(8), "{:?}", begin.elapsed());
    for (i, c) in silent.iter_mut().enumerate() {
        let rest = if i % 2 == 0 { "TP/1.1\r\nHost: a\r\n\r\n" } else { "GET /json HTTP/1.1\r\nHost: a\r\n\r\n" };
        write!(c.get_mut(), "{rest}").unwrap();
        assert_eq!(read_reply(c), "{\"message\":\"Hello, World!\"}");
    }
}

/// The example server with one more route, which tells how many allocations there were so far.
#[test]
fn requests_and_connections_allocate_nothing() {
    let dir = std::env::temp_dir().join(format!("ks_http_allocs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let example = root().join("examples/http");
    for f in ["http.ks", "server.ks"] {
        std::fs::copy(example.join(f), dir.join(f)).unwrap();
    }
    let main = std::fs::read_to_string(example.join("main.ks")).unwrap().replace("\r\n", "\n");
    let listen = "    let listener = match";
    assert_eq!(main.matches(listen).count(), 1);
    let route = r#"    router.add("GET", "/allocs", Box.new(fn(req: http.Request, out: SliceMut[u8]) -> server.Reply {
        var n = alloc_count()
        for i in 0usize..20usize {
            out[checked 19usize - i] = (n % 10).wrapping_to_u8() + 48u8
            n /= 10
        }
        server.Reply(status: 200u16, content_type: "text/plain", len: 20usize)
    }))
"#;
    std::fs::write(dir.join("main.ks"), main.replace(listen, &format!("{route}{listen}"))).unwrap();
    let exe = dir.join("server.exe");
    run(Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build", "--count-allocs", "-o"])
        .arg(&exe)
        .arg(dir.join("main.ks")));

    let server = start(&exe, 1);
    let allocs = || get(&mut BufReader::new(connect(server.addr)), "/allocs").parse::<u64>().unwrap();
    let before = allocs();
    assert!(before > 0);
    for _ in 0..20 {
        let mut c = BufReader::new(connect(server.addr));
        for _ in 0..50 {
            get(&mut c, "/plaintext");
            get(&mut c, "/json?some=query");
            get(&mut c, "/a/path/that/is/not/there");
            write!(c.get_mut(), "POST /x HTTP/1.1\r\nHost: a\r\nContent-Length: 3\r\n\r\nabc").unwrap();
            read_reply(&mut c);
        }
        // An error, and the end of the connection.
        write!(c.get_mut(), "nonsense\r\n\r\n").unwrap();
        assert_eq!(read_reply(&mut c), "Bad Request");
    }
    assert_eq!(allocs(), before);
    drop(server);

    // With tasks a connection makes its buffers, and its requests allocate nothing.
    let server = start(&exe, 0);
    let mut c = BufReader::new(connect(server.addr));
    let before = get(&mut c, "/allocs");
    for _ in 0..200 {
        get(&mut c, "/plaintext");
        get(&mut c, "/json");
    }
    assert_eq!(get(&mut c, "/allocs"), before);
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
