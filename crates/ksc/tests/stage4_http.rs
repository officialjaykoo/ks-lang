//! `examples/http/http.ks`: the HTTP/1.1 request parser, alone and behind a socket.

use std::path::{Path, PathBuf};
use std::process::Command;

fn http_example() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/http/http.ks");
    std::fs::read_to_string(path).expect("read examples/http/http.ks")
}

fn write_program(name: &str, tests: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks_test_http_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("http.ks");
    std::fs::write(&file, format!("{}\n{tests}", http_example())).unwrap();
    file
}

fn ksc(args: &[&str], file: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(args).arg(file).output().expect("run ksc");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "ksc {args:?} failed:\n{text}");
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
    text
}

const HELPERS: &str = r#"
/// What came out, as text: `partial`, the error, or the parts of the request.
fn outcome(input: Slice[u8], seen: usize, inout headers: List[Header]) -> String {
    match parse_request(input, seen, &headers) {
        Ok(Parsed.Partial) => "partial".to_string(),
        Ok(Parsed.Head(r)) => {
            var out = f"{r.method} {r.target} {r.minor_version} keep={r.keep_alive} head={r.head_len} body={r.content_length}".to_string()
            for h in headers.iter() {
                out.write_format(f" [{h.name}={h.value}]")
            }
            out
        },
        Err(e) => error_name(e).to_string(),
    }
}

fn error_name(e: HttpError) -> Str {
    match e {
        HttpError.BadMethod => "BadMethod",
        HttpError.BadTarget => "BadTarget",
        HttpError.BadVersion => "BadVersion",
        HttpError.BadLineEnd => "BadLineEnd",
        HttpError.BadHeaderName => "BadHeaderName",
        HttpError.BadHeaderValue => "BadHeaderValue",
        HttpError.TooManyHeaders => "TooManyHeaders",
        HttpError.BadContentLength => "BadContentLength",
        HttpError.TransferEncoding => "TransferEncoding",
    }
}

/// Parses `input` whole, and then in two reads for every place it can be split at.
fn check(input: Str, want: Str) {
    check_bytes(input.as_bytes(), want)
}

fn check_bytes(input: Slice[u8], want: Str) {
    var headers = List[Header].with_capacity(8usize)
    assert(outcome(input, 0usize, &headers).as_str() == want)
    for k in 0..input.len() {
        let first = outcome(input[..k], 0usize, &headers)
        if first.as_str() == "partial" {
            assert(outcome(input, k, &headers).as_str() == want)
        } else {
            // The first read had the whole head, or enough of it to be wrong.
            assert(first.as_str() == want)
        }
    }
}
"#;

#[test]
fn requests_parse_whole_and_split_at_every_byte() {
    let tests = r#"
@test
fn plain_requests() {
    check("GET / HTTP/1.1\r\n\r\n", "GET / 1 keep=true head=18 body=0")
    check("GET / HTTP/1.0\r\n\r\n", "GET / 0 keep=false head=18 body=0")
    check("GET /a?b=c#d HTTP/1.1\r\nHost: example.com\r\nAccept: */*\r\n\r\n",
        "GET /a?b=c#d 1 keep=true head=57 body=0 [Host=example.com] [Accept=*/*]")
    check("M-SEARCH * HTTP/1.1\r\nEmpty:\r\nBlank: \t \r\nTrim: \t a b\tc \t\r\n\r\n",
        "M-SEARCH * 1 keep=true head=59 body=0 [Empty=] [Blank=] [Trim=a b\tc]")
    // Bare line feeds, and empty lines before the request.
    check("GET / HTTP/1.1\nA: b\n\n", "GET / 1 keep=true head=21 body=0 [A=b]")
    check("\r\n\nGET / HTTP/1.1\r\n\r\n", "GET / 1 keep=true head=21 body=0")
}

@test
fn long_texts_cross_the_simd_blocks() {
    var headers = List[Header].with_capacity(1usize)
    for n in 1usize..70usize {
        let long = "x".to_string().repeated(n)
        let input = f"GET /{long} HTTP/1.1\r\nName: {long}\r\n\r\n".to_string()
        let want = f"GET /{long} 1 keep=true head={input.byte_len()} body=0 [Name={long}]".to_string()
        assert(outcome(input.as_bytes(), 0usize, &headers) == want)
        // A bad byte at each place of a value of that length.
        headers.clear()
        var bytes = input.into_bytes()
        let at = bytes.len() - 4usize - n
        for i in 0..n {
            bytes.set(checked at + i, 0x7Fu8)
            assert(outcome(bytes.as_slice(), 0usize, &headers).as_str() == "BadHeaderValue")
            headers.clear()
            bytes.set(checked at + i, 120u8)
        }
    }
}

@test
fn text_beyond_ascii_is_utf8() {
    check("GET /é HTTP/1.1\r\nName: 日本語 and some more text, 끝\r\n\r\n",
        "GET /é 1 keep=true head=61 body=0 [Name=日本語 and some more text, 끝]")
    var headers = List[Header].with_capacity(8usize)
    var bytes = Bytes.from_slice("GET /? HTTP/1.1\r\nA: ?\r\n\r\n".as_bytes())
    assert(bytes.len() > 20usize)
    bytes.set(5usize, 0xFFu8)
    assert(outcome(bytes.as_slice(), 0usize, &headers).as_str() == "BadTarget")
    headers.clear()
    bytes.set(5usize, 63u8)
    bytes.set(20usize, 0xFFu8)
    assert(outcome(bytes.as_slice(), 0usize, &headers).as_str() == "BadHeaderValue")
}

@test
fn bodies() {
    check("POST /x HTTP/1.1\r\ncontent-LENGTH: 5\r\n\r\nhello", "POST /x 1 keep=true head=39 body=5 [content-LENGTH=5]")
    check("POST / HTTP/1.1\r\nContent-Length: 007\r\nContent-Length: 7\r\n\r\n",
        "POST / 1 keep=true head=59 body=7 [Content-Length=007] [Content-Length=7]")
    let input = "POST / HTTP/1.1\r\nContent-Length: 5\r\n\r\nhelloGET / HTTP/1.1\r\n\r\n".as_bytes()
    var headers = List[Header].with_capacity(8usize)
    match parse_request(input, 0usize, &headers) {
        Ok(Parsed.Head(r)) => {
            assert(Str.try_from_utf8(r.body(input)).unwrap() == "hello")
            assert(find_header(headers, "content-length").unwrap() == "5")
            assert(find_header(headers, "content").is_none())
            let rest = r.total_len()
            assert(outcome(input[checked rest..], 0usize, &headers).as_str() == "GET / 1 keep=true head=18 body=0")
        },
        _ => assert(false),
    }
}

fn keeps(version: Str, connection: Str) -> bool {
    var headers = List[Header].with_capacity(2usize)
    let input = f"GET / HTTP/1.{version}\r\nConnection: {connection}\r\n\r\n".to_string()
    match parse_request(input.as_bytes(), 0usize, &headers) {
        Ok(Parsed.Head(r)) => r.keep_alive,
        _ => {
            assert(false)
        },
    }
}

@test
fn keep_alive() {
    assert(keeps("1", "upgrade") && keeps("1", "Keep-Alive") && keeps("0", "Keep-Alive"))
    assert(keeps("0", "TE ,\tkeep-alive") && keeps("1", "closed, not-close"))
    assert(!keeps("1", "close") && !keeps("1", "TE, Close") && !keeps("0", "TE"))
    assert(!keeps("1", "keep-alive, close") && !keeps("0", "keep-alive,close"))
}
"#;
    let file = write_program("valid", &format!("{HELPERS}{tests}"));
    ksc(&["test"], &file);
}

#[test]
fn parsing_allocates_nothing() {
    let main = r#"
fn main() {
    var headers = List[Header].with_capacity(4usize)
    let input = "POST /é HTTP/1.1\r\nHost: a\r\nConnection: a, close\r\nContent-Length: 3\r\n\r\nabc".as_bytes()
    let before = alloc_count()
    for k in 0..input.len() {
        assert(parse_request(input[..k], 0usize, &headers).is_ok())
        assert(parse_request(input, k, &headers).is_ok())
    }
    assert(before > 0 && alloc_count() == before)
}
"#;
    let file = write_program("allocs", main);
    ksc(&["run", "--count-allocs"], &file);
}

/// The scans read blocks of 16 and 32 bytes, and single bytes at the end of the buffer. Both must stop
/// where a plain loop over the rules does, for every byte at every place in a block.
#[test]
fn scans_agree_with_the_rules_for_every_byte() {
    let main = r#"
fn is_token(b: u8) -> bool {
    for t in "!#$%&'*+-.0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ^_`abcdefghijklmnopqrstuvwxyz|~".as_bytes() {
        if b == t {
            return true
        }
    }
    false
}

fn check_scans(buf: Slice[u8], start: usize) {
    var i = start
    while i < buf.len() && is_token(buf[i]) {
        i += 1usize
    }
    assert(skip_token(buf, start) == i)
    let lows = [0x21u8, 0x20u8]
    let extras = [0x21u8, 9u8]
    for k in 0usize..2usize {
        var ascii = true
        i = start
        while i < buf.len() && (buf[i] >= lows[k] || buf[i] == extras[k]) && buf[i] != 0x7Fu8 {
            ascii = ascii && buf[i] < 0x80u8
            i += 1usize
        }
        let (stop, is_ascii) = skip_text(buf, start, lows[k], extras[k])
        assert(stop == i && is_ascii == ascii)
    }
}

fn main() {
    var buf = List[u8].filled(80usize, 97u8)
    for b in 0usize..256usize {
        for at in 0usize..70usize {
            buf[at] = b.wrapping_to_u8()
            check_scans(buf[..], 0usize)
            check_scans(buf[..], 3usize)
            check_scans(buf[..at + 1usize], 0usize)
            check_scans(buf[..at], 0usize)
            // Not ASCII, before the byte and after it.
            let others = [at / 2usize, at + 5usize]
            for other in others[..] {
                assert(other < buf.len())
                let old = buf[other]
                buf[other] = 0xC3u8
                check_scans(buf[..], 0usize)
                buf[other] = old
            }
            buf[at] = 97u8
        }
    }
}
"#;
    let file = write_program("scans", main);
    ksc(&["run"], &file);
}

#[test]
fn malformed_requests_are_errors() {
    let tests = r#"
@test
fn request_lines() {
    check(" GET / HTTP/1.1\r\n\r\n", "BadMethod")
    check("GE(T / HTTP/1.1\r\n\r\n", "BadMethod")
    check("GÉT / HTTP/1.1\r\n\r\n", "BadMethod")
    check("GET\r\n\r\n", "BadMethod")
    check("GET  / HTTP/1.1\r\n\r\n", "BadTarget")
    check("GET /\r\n\r\n", "BadTarget")
    check("GET /a\tb HTTP/1.1\r\n\r\n", "BadTarget")
    check("GET / HTTP/2.0\r\n\r\n", "BadVersion")
    check("GET / HTTP/1.2\r\n\r\n", "BadVersion")
    check("GET / http/1.1\r\n\r\n", "BadVersion")
    check("GET / HTTP/1.1 \r\n\r\n", "BadLineEnd")
    check("GET / HTTP/1.1\rA: b\r\n\r\n", "BadLineEnd")
    check("\rGET / HTTP/1.1\r\n\r\n", "BadLineEnd")
}

@test
fn header_lines() {
    check("GET / HTTP/1.1\r\n: b\r\n\r\n", "BadHeaderName")
    check("GET / HTTP/1.1\r\nA : b\r\n\r\n", "BadHeaderName")
    // The first fault counts, also when the end of the line is known before the name.
    check("GET / HTTP/1.1\r\nA\0: b\0\r\n\r\n", "BadHeaderName")
    check("GET / HTTP/1.1\r\nA\r\n\r\n", "BadHeaderName")
    check("GET / HTTP/1.1\r\nA: b\r\n c\r\n\r\n", "BadHeaderName")
    check("GET / HTTP/1.1\r\nA: b\rc\r\n\r\n", "BadLineEnd")
    var bytes = Bytes.from_slice("GET / HTTP/1.1\r\nA: b?c\r\n\r\n".as_bytes())
    assert(bytes.len() > 20usize)
    bytes.set(20usize, 0u8)
    check_bytes(bytes.as_slice(), "BadHeaderValue")
    check("GET / HTTP/1.1\r\nA: b\r\n\rX\r\n\r\n", "BadLineEnd")
}

@test
fn unclear_body_lengths() {
    let cases = ["", "+5", "-1", "5, 5", "5 5", "0x5", "1152921504606846976", "99999999999999999999999"]
    for v in cases[..] {
        check(f"POST / HTTP/1.1\r\nContent-Length: {v}\r\n\r\n".to_string().as_str(), "BadContentLength")
    }
    check("POST / HTTP/1.1\r\nContent-Length: 5\r\nContent-Length: 6\r\n\r\n", "BadContentLength")
    check("POST / HTTP/1.1\r\nContent-Length: 5\r\nTransfer-Encoding: chunked\r\n\r\n", "TransferEncoding")
}

@test
fn header_limit() {
    let input = "GET / HTTP/1.1\r\nA: 1\r\nB: 2\r\n\r\n".as_bytes()
    var two = List[Header].with_capacity(2usize)
    assert(outcome(input, 0usize, &two).as_str() == "GET / 1 keep=true head=30 body=0 [A=1] [B=2]")
    var one = List[Header].with_capacity(1usize)
    assert(outcome(input, 0usize, &one).as_str() == "TooManyHeaders")
}
"#;
    let file = write_program("malformed", &format!("{HELPERS}{tests}"));
    ksc(&["test"], &file);
}

/// One connection, the way a server will use the parser: the same buffer and header list for every
/// request, requests that arrive in pieces and several at once, and a close at the end.
#[cfg(windows)]
#[test]
fn requests_over_a_loopback_connection() {
    let main = r#"
use std.net.SocketAddr
use std.net.TcpStream
use std.thread.thread_spawn
fn serve(io: Io, stream: TcpStream) -> Result[usize, IoError] {
    var buf = List[u8].filled(256usize, 0u8)
    var headers = List[Header].with_capacity(8usize)
    var have = 0usize
    var seen = 0usize
    var served = 0usize
    loop {
        headers.clear()
        var used = 0usize
        var open = true
        match parse_request(buf[checked ..have], seen, &headers) {
            Ok(Parsed.Partial) => { seen = have },
            Ok(Parsed.Head(r)) => {
                if have >= r.total_len() {
                    used = r.total_len()
                    open = r.keep_alive
                    io.tcp_write_all(stream, r.target.as_bytes())?
                    io.tcp_write_all(stream, r.body(buf[checked ..have]))?
                    io.tcp_write_all(stream, "\n".as_bytes())?
                }
            },
            Err(_) => return Err(IoError.Failed),
        }
        if used > 0usize {
            assert(have <= buf.len())
            for i in used..have {
                buf[i - used] = buf[i]
            }
            have -= used
            seen = 0usize
            served += 1usize
            if !open {
                return Ok(served)
            }
            continue
        }
        let n = io.tcp_read(stream, buf.as_slice_mut()[checked have..])?
        if n == 0usize {
            return Ok(served)
        }
        have += n
    }
}

fn client(io: Io, addr: SocketAddr) -> String {
    let stream = io.tcp_connect(addr).unwrap()
    io.tcp_set_nodelay(stream, true).unwrap()
    let requests = "GET /1 HTTP/1.1\r\nHost: a\r\n\r\nPOST /2 HTTP/1.1\r\nContent-Length: 5\r\n\r\nhelloGET /3 HTTP/1.1\r\n\r\nGET /4 HTTP/1.1\r\nConnection: close\r\n\r\n".as_bytes()
    var at = 0usize
    while at < requests.len() {
        let end = if at + 7usize < requests.len() { at + 7usize } else { requests.len() }
        io.tcp_write_all(stream, requests[at..end]).unwrap()
        at = end
    }
    var answer = Bytes.new()
    var buf = List[u8].filled(16usize, 0u8)
    loop {
        let n = io.tcp_read(stream, buf.as_slice_mut()).unwrap()
        if n == 0usize { break }
        answer.push_slice(buf[checked ..n])
    }
    String.try_from_utf8(move answer).unwrap()
}

fn main() {
    let io = BlockingIo.new()
    let listener = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 1u32).unwrap()
    let addr = io.tcp_local_addr(listener).unwrap()
    let c = thread_spawn(fn[move io, move addr]() => client(io, addr))
    let served = {
        let stream = io.tcp_accept(listener).unwrap()
        serve(io, stream).unwrap()
    }
    io.println(f"{served} {c.join()}")
}
"#;
    let file = write_program("loopback", main);
    let out = ksc(&["run"], &file);
    assert!(out.replace("\r\n", "\n").contains("4 /1\n/2hello\n/3\n/4\n"), "{out}");
}
