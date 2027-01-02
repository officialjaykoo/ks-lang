//! `SocketAddr`, and TCP through `Io` on the loopback address.

use std::process::Command;

fn run_pado(name: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pado_test_tcp_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.pa");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("run").arg(&file).output().expect("run pado");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "{name} failed:\n{stdout}{}", String::from_utf8_lossy(&out.stderr));
    stdout
}

#[test]
fn socket_addresses_parse_and_show() {
    let out = run_pado(
        "addr",
        r#"
use std.net.SocketAddr
fn main() {
    let io = BlockingIo.new()
    let cases = ["0.0.0.0:0", "127.0.0.1:8080", "255.255.255.255:65535", "10.0.200.1:80"]
    for s in cases[..] {
        let addr = SocketAddr.try_parse(s).unwrap()
        assert(f"{addr}".to_string().as_str() == s)
    }
    assert(SocketAddr.try_parse("1.2.3.4:5").unwrap() == SocketAddr.v4(1u8, 2u8, 3u8, 4u8, 5u16))
    assert(SocketAddr.v4(1u8, 2u8, 3u8, 4u8, 5u16) != SocketAddr.v4(1u8, 2u8, 3u8, 4u8, 6u16))
    assert(SocketAddr.v4(1u8, 2u8, 3u8, 4u8, 40000u16).port() == 40000u16)
    let cases = ["", "1.2.3.4", "1.2.3.4:", "1.2.3:5", "1.2.3.4.5:6", "256.2.3.4:5", "1.2.3.4:65536",
              "01.2.3.4:5", "1.2.3.4:05", "1..3.4:5", " 1.2.3.4:5", "1.2.3.4:5 ", "1.2.3.4:-5", "localhost:80",
              "99999999999999999999.2.3.4:5"]
    for s in cases[..] {
        assert(SocketAddr.try_parse(s).is_none())
    }
    io.println("ok")
}
"#,
    );
    assert_eq!(out, "ok\n");
}

/// IPv6: text, TCP and UDP with both kinds of `Io`.
#[test]
fn ipv6() {
    let out = run_pado(
        "ipv6",
        r#"
use std.net.SocketAddr
use std.io.EventedIo
use std.time.Duration

fn talk[I: Io + Sync](io: I, addr: SocketAddr) {
    let l = io.tcp_listen(addr, 8u32).unwrap()
    let at = io.tcp_local_addr(l).unwrap()
    task_group g {
        g.start(fn() {
            let c = io.tcp_accept(l).unwrap()
            let _ = io.tcp_write(c, "hi".as_bytes()).unwrap()
            let _ = io.tcp_close(move c)
        })
        let s = io.tcp_connect_within(at, Some(Duration.from_secs(3u64))).unwrap()
        var buf = List[u8].filled(8, 0)
        assert(io.tcp_read(s, buf.as_slice_mut()).unwrap() == 2)
        let _ = io.tcp_close(move s)
    }
    let a = io.udp_bind(addr).unwrap()
    let b = io.udp_bind(addr).unwrap()
    let _ = io.udp_send(a, "abc".as_bytes(), io.udp_local_addr(b).unwrap()).unwrap()
    var buf = List[u8].filled(8, 0)
    let (n, from) = io.udp_receive(b, buf.as_slice_mut()).unwrap()
    assert(n == 3 && from == io.udp_local_addr(a).unwrap())
}

fn main() {
    let one = SocketAddr.v6([0, 0, 0, 0, 0, 0, 0, 1], 0)
    assert(one.is_v6() && !SocketAddr.v4(1, 2, 3, 4, 5).is_v6() && one != SocketAddr.v4(0, 0, 0, 0, 0))
    let cases = [("[::1]:80", "[::1]:80"), ("[::]:0", "[::]:0"), ("[2001:DB8:0:0:1:0:0:1]:443", "[2001:db8::1:0:0:1]:443"),
                 ("[::ffff:1.2.3.4]:1", "[::ffff:102:304]:1"), ("[1:2:3:4:5:6:7:8]:9", "[1:2:3:4:5:6:7:8]:9"),
                 ("[fe80::]:1", "[fe80::]:1"), ("[1:0:3:4:5:6:7:8]:1", "[1:0:3:4:5:6:7:8]:1")]
    for (from, to) in cases[..] {
        assert(f"{SocketAddr.try_parse(from).unwrap()}".to_string().as_str() == to)
    }
    let wrong = ["[::1]", "[::1]:", "::1:80", "[1::2::3]:1", "[1:2:3]:1", "[:1]:1", "[1:]:1", "[12345::]:1", "[1:2:3:4:5:6:7::8]:1",
                 "[g::]:1", "[1:2:3:4:5:6:7:8:9]:1", "[]:1", "[::1.2.3]:1", "[::1]:65536"]
    for s in wrong[..] { assert(SocketAddr.try_parse(s).is_none()) }
    let io = BlockingIo.new()
    // A machine without IPv6 cannot listen there.
    if io.tcp_listen(one, 1u32).is_ok() {
        talk(io, one)
        talk(EventedIo.new(), one)
    }
    talk(EventedIo.new(), SocketAddr.v4(127, 0, 0, 1, 0))
    io.println("ok")
}
"#,
    );
    assert_eq!(out, "ok\n");
}

/// The program's own `accept`, `send` and `recv` stay apart from the functions of the system library.
#[test]
fn echo_over_loopback() {
    let out = run_pado(
        "echo",
        r#"
use std.net.SocketAddr
use std.net.TcpListener
use std.thread.thread_spawn
fn accept(x: i64) -> i64 { x + 1 }
fn send(x: i64) -> i64 { x * 2 }
fn recv(x: i64) -> i64 { x * 3 }

fn echo(io: Io, listener: TcpListener) -> Result[usize, IoError] {
    let stream = io.tcp_accept(listener)?
    io.tcp_set_nodelay(stream, true)?
    var buf = List[u8].filled(1000usize, 0u8)
    var total = 0usize
    loop {
        let n = io.tcp_read(stream, buf.as_slice_mut())?
        if n == 0usize {
            return Ok(total)
        }
        io.tcp_write_all(stream, buf[checked ..n])?
        total += n
    }
}

/// Sends blocks of growing size and reads each back.
fn client(io: Io, addr: SocketAddr) -> Result[usize, IoError] {
    let stream = io.tcp_connect(addr)?
    var data = List[u8].filled(20000usize, 0u8)
    for i in 0..data.len() {
        data[i] = (i % 251usize).wrapping_to_u8()
    }
    var back = List[u8].filled(20000usize, 0u8)
    var total = 0usize
    let cases = [1usize, 2usize, 999usize, 1000usize, 1001usize, 20000usize]
    for size in cases[..] {
        io.tcp_write_all(stream, data[checked ..size])?
        var have = 0usize
        while have < size {
            let n = io.tcp_read(stream, back.as_slice_mut()[have..size])?
            if n == 0usize { return Err(IoError.Failed) }
            have += n
        }
        for i in 0..size {
            assert(back[i] == data[i])
        }
        total += size
    }
    io.tcp_close(move stream)?
    Ok(total)
}

fn main() {
    let io = BlockingIo.new()
    let listener = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 16u32).unwrap()
    let addr = io.tcp_local_addr(listener).unwrap()
    assert(addr.port() != 0u16)
    let c = thread_spawn(fn[move io, move addr]() => client(io, addr).unwrap())
    let n = echo(io, listener).unwrap()
    assert(n == c.join())
    io.println(f"{n} {accept(1)} {send(4)} {recv(2)}")
}
"#,
    );
    assert_eq!(out, "23003 2 8 6\n");
}

#[test]
fn errors_and_drops() {
    let out = run_pado(
        "errors",
        r#"
use std.net.SocketAddr
fn main() {
    let io = BlockingIo.new()
    let any = SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16)
    let addr = {
        let listener = io.tcp_listen(any, 1u32).unwrap()
        let addr = io.tcp_local_addr(listener).unwrap()
        match io.tcp_listen(addr, 1u32) {
            Err(IoError.AddrInUse) => io.println("in use"),
            _ => assert(false),
        }
        // Dropping a stream closes it: the other side reads the end.
        let a = io.tcp_connect(addr).unwrap()
        {
            let b = io.tcp_accept(listener).unwrap()
            io.tcp_write_all(b, "bye".as_bytes()).unwrap()
        }
        var buf = List[u8].filled(8usize, 0u8)
        var have = 0usize
        loop {
            let n = io.tcp_read(a, buf.as_slice_mut()[checked have..]).unwrap()
            if n == 0usize { break }
            have += n
        }
        assert(have == 3usize)
        addr
    }
    match io.tcp_connect(addr) {
        Err(IoError.ConnectionRefused) => io.println("refused"),
        _ => assert(false),
    }
}
"#,
    );
    assert_eq!(out, "in use\nrefused\n");
}

#[test]
fn timeouts_and_shutdown() {
    let out = run_pado(
        "timeouts",
        r#"
use std.net.SocketAddr
use std.time.Duration
fn main() {
    let io = BlockingIo.new()
    let listener = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 1u32).unwrap()
    let a = io.tcp_connect(io.tcp_local_addr(listener).unwrap()).unwrap()
    let b = io.tcp_accept(listener).unwrap()
    var buf = List[u8].filled(65536usize, 0u8)
    // The other side gets no more data, and can still send some.
    io.tcp_shutdown_write(a).unwrap()
    assert(io.tcp_read(b, buf.as_slice_mut()).unwrap() == 0usize)
    io.tcp_write_all(b, "late".as_bytes()).unwrap()
    assert(io.tcp_read(a, buf.as_slice_mut()).unwrap() == 4usize)
    io.tcp_set_read_timeout(a, Some(Duration.from_millis(50u64))).unwrap()
    match io.tcp_read(a, buf.as_slice_mut()) {
        Err(IoError.TimedOut) => io.println("read"),
        _ => assert(false),
    }
    // Nobody reads: the buffers of the system fill up.
    io.tcp_set_write_timeout(b, Some(Duration.from_millis(50u64))).unwrap()
    loop {
        match io.tcp_write(b, buf[..]) {
            Ok(_) => {},
            Err(IoError.TimedOut) => {
                io.println("write")
                break
            },
            Err(_) => assert(false),
        }
    }
}
"#,
    );
    assert_eq!(out, "read\nwrite\n");
}

/// A limit shorter than a millisecond is one of a millisecond, the longest one is still a limit, `None` is none, and zero is over.
#[test]
fn limits_of_any_length() {
    let out = run_pado(
        "limits",
        r#"
use std.io.EventedIo
use std.net.SocketAddr
use std.net.TcpStream
use std.time.Duration
fn reads(io: Io, a: TcpStream, b: TcpStream, limit: Option[Duration], comes: bool) -> Str {
    var buf = List[u8].filled(8usize, 0u8)
    io.tcp_set_read_timeout(a, limit).unwrap()
    // With a short limit nothing comes, and without one this would never end.
    if comes { io.tcp_write_all(b, "x".as_bytes()).unwrap() }
    match io.tcp_read(a, buf.as_slice_mut()) {
        Ok(_) => "data",
        Err(IoError.TimedOut) => "timed out",
        Err(_) => "failed",
    }
}
fn all(io: Io, out: BlockingIo) {
    let listener = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 1u32).unwrap()
    let a = io.tcp_connect(io.tcp_local_addr(listener).unwrap()).unwrap()
    let b = io.tcp_accept(listener).unwrap()
    let limits = [(Duration.from_nanos(!0u64), true), (Duration.from_secs(5000000u64), true), (Duration.from_micros(999u64), false), (Duration.from_nanos(1u64), false)]
    for (limit, comes) in limits[..] { out.println(reads(io, a, b, Some(limit), comes)) }
    // The short limit stays.
    let zero = Some(Duration.from_secs(0u64))
    match (io.tcp_set_read_timeout(a, zero), io.tcp_set_write_timeout(a, zero)) {
        (Err(IoError.TimedOut), Err(IoError.TimedOut)) => out.println("over"),
        _ => out.println("no error"),
    }
    match io.tcp_read(a, List[u8].filled(8usize, 0u8).as_slice_mut()) {
        Err(IoError.TimedOut) => out.println("timed out"),
        _ => out.println("no limit"),
    }
    out.println(reads(io, a, b, None, true))
}
fn main() {
    let io = BlockingIo.new()
    all(io, io)
    all(EventedIo.new(), io)
}
"#,
    );
    let one = "data\ndata\ntimed out\ntimed out\nover\ntimed out\ndata\n";
    assert_eq!(out, format!("{one}{one}"));
}

/// 192.0.2.1 is reserved for examples: nobody answers there.
#[test]
fn connecting_has_a_limit() {
    let out = run_pado(
        "connect_within",
        r#"
use std.io.EventedIo
use std.net.SocketAddr
use std.time.Duration
fn all[I: Io + Sync](io: I, out: BlockingIo) {
    let nobody = SocketAddr.v4(192, 0, 2, 1, 80)
    let start = io.now()
    match io.tcp_connect_within(nobody, Some(Duration.from_millis(100))) {
        Err(IoError.TimedOut) => out.println("timed out"),
        _ => out.println("no limit"),
    }
    let gone = io.now().since(start).as_millis()
    if gone < 99 || gone >= 2000 { out.println(f"after {gone} ms") }
    match io.tcp_connect_within(nobody, Some(Duration.from_secs(0))) {
        Err(IoError.TimedOut) => out.println("over"),
        _ => out.println("no limit"),
    }
    // A connection that comes in time waits as any other one, with its own limits, and `None` is `tcp_connect`.
    let listener = io.tcp_listen(SocketAddr.v4(127, 0, 0, 1, 0), 4).unwrap()
    let addr = io.tcp_local_addr(listener).unwrap()
    for limit in [Some(Duration.from_secs(20)), None][..] {
        let a = io.tcp_connect_within(addr, limit).unwrap()
        let b = io.tcp_accept(listener).unwrap()
        var buf = List[u8].filled(8, 0)
        io.tcp_set_read_timeout(a, Some(Duration.from_millis(50))).unwrap()
        match io.tcp_read(a, buf.as_slice_mut()) {
            Err(IoError.TimedOut) => out.println("waits"),
            _ => out.println("does not wait"),
        }
        io.tcp_write_all(b, "x".as_bytes()).unwrap()
        io.tcp_set_read_timeout(a, None).unwrap()
        assert(io.tcp_read(a, buf.as_slice_mut()).unwrap() == 1)
    }
    match io.tcp_connect_within(SocketAddr.v4(127, 0, 0, 1, 1), Some(Duration.from_secs(20))) {
        Err(IoError.ConnectionRefused) => out.println("refused"),
        _ => out.println("other"),
    }
}
fn main() {
    let io = BlockingIo.new()
    all(io, io)
    all(EventedIo.new(), io)
}
"#,
    );
    let one = "timed out\nover\nwaits\nwaits\nrefused\n";
    assert_eq!(out, format!("{one}{one}"));
}

#[test]
fn a_kept_stream_tells_if_it_is_idle() {
    let out = run_pado(
        "idle",
        r#"
use std.io.EventedIo
use std.net.SocketAddr
use std.time.Duration
fn all[I: Io + Sync](io: I, out: BlockingIo) {
    let listener = io.tcp_listen(SocketAddr.v4(127, 0, 0, 1, 0), 4).unwrap()
    let addr = io.tcp_local_addr(listener).unwrap()
    let a = io.tcp_connect(addr).unwrap()
    let b = io.tcp_accept(listener).unwrap()
    var buf = List[u8].filled(8, 0)
    var seen = List[bool].new()
    seen.push(io.tcp_is_idle(a))
    io.tcp_write_all(b, "late".as_bytes()).unwrap()
    io.sleep(Duration.from_millis(50)).unwrap()
    // It takes nothing out.
    seen.push(io.tcp_is_idle(a))
    seen.push(io.tcp_is_idle(a))
    assert(io.tcp_read(a, buf.as_slice_mut()).unwrap() == 4)
    seen.push(io.tcp_is_idle(a))
    io.tcp_close(move b).unwrap()
    io.sleep(Duration.from_millis(50)).unwrap()
    seen.push(io.tcp_is_idle(a))
    // One that is closed with something unread ends with an error instead.
    let c = io.tcp_connect(addr).unwrap()
    {
        let d = io.tcp_accept(listener).unwrap()
        io.tcp_write_all(c, "unread".as_bytes()).unwrap()
        io.sleep(Duration.from_millis(50)).unwrap()
        seen.push(io.tcp_is_idle(c))
    }
    io.sleep(Duration.from_millis(50)).unwrap()
    seen.push(io.tcp_is_idle(c))
    for one in seen { out.print(if one { "idle " } else { "no " }) }
    out.println("")
}
fn main() {
    let io = BlockingIo.new()
    all(io, io)
    all(EventedIo.new(), io)
}
"#,
    );
    let one = "idle no no idle no idle no \n";
    assert_eq!(out, format!("{one}{one}"));
}

#[test]
fn peer_addr_dual_stack_and_exclusive_bind() {
    let out = run_pado(
        "peer_dual",
        r#"
use std.io.EventedIo
use std.net.SocketAddr
use std.time.Duration

fn check_v4[I: Io + Sync](io: I) {
    let listener = io.tcp_listen(SocketAddr.v4(127, 0, 0, 1, 0), 8).unwrap()
    let addr = io.tcp_local_addr(listener).unwrap()
    // Second listener on the same port must fail (SO_EXCLUSIVEADDRUSE on Windows).
    assert(io.tcp_listen(addr, 8).is_err())
    task_group g {
        g.start(fn() {
            let s = io.tcp_accept(listener).unwrap()
            let peer = io.tcp_peer_addr(s).unwrap()
            assert(!peer.is_v6() && peer.port() != 0u16)
            assert(f"{peer}".to_string().as_str().starts_with("127.0.0.1:"))
            io.tcp_write_all(s, "ok".as_bytes()).unwrap()
            let _ = io.tcp_close(move s)
        })
        let c = io.tcp_connect(addr).unwrap()
        let peer = io.tcp_peer_addr(c).unwrap()
        assert(peer == addr)
        var buf = List[u8].filled(8, 0)
        assert(io.tcp_read(c, buf.as_slice_mut()).unwrap() == 2)
        let _ = io.tcp_close(move c)
    }
}

fn check_dual[I: Io + Sync](io: I) {
    let any_v6 = SocketAddr.v6([0, 0, 0, 0, 0, 0, 0, 0], 0)
    let listener = match io.tcp_listen(any_v6, 8) {
        Ok(l) => l,
        Err(_) => return,
    }
    let port = io.tcp_local_addr(listener).unwrap().port()
    // IPv4 client connects to `[::]:port` and peer_addr comes out as IPv4.
    task_group g {
        g.start(fn() {
            let s = io.tcp_accept(listener).unwrap()
            let peer = io.tcp_peer_addr(s).unwrap()
            assert(!peer.is_v6() && peer.port() != 0u16)
            assert(f"{peer}".to_string().as_str().starts_with("127.0.0.1:"))
            io.tcp_write_all(s, "4".as_bytes()).unwrap()
            let _ = io.tcp_close(move s)
        })
        let c = io.tcp_connect_within(SocketAddr.v4(127, 0, 0, 1, port), Some(Duration.from_secs(3))).unwrap()
        var buf = List[u8].filled(4, 0)
        assert(io.tcp_read(c, buf.as_slice_mut()).unwrap() == 1 && buf[0] == 52u8)
        let _ = io.tcp_close(move c)
    }
    // IPv6 client connects to `[::]:port` and peer_addr comes out as IPv6 `[::1]:...`.
    task_group g {
        g.start(fn() {
            let s = io.tcp_accept(listener).unwrap()
            let peer = io.tcp_peer_addr(s).unwrap()
            assert(peer.is_v6() && peer.port() != 0u16)
            assert(f"{peer}".to_string().as_str().starts_with("[::1]:"))
            io.tcp_write_all(s, "6".as_bytes()).unwrap()
            let _ = io.tcp_close(move s)
        })
        let c = io.tcp_connect_within(SocketAddr.v6([0, 0, 0, 0, 0, 0, 0, 1], port), Some(Duration.from_secs(3))).unwrap()
        var buf = List[u8].filled(4, 0)
        assert(io.tcp_read(c, buf.as_slice_mut()).unwrap() == 1 && buf[0] == 54u8)
        let _ = io.tcp_close(move c)
    }
}

fn main() {
    let io = BlockingIo.new()
    check_v4(io)
    check_v4(EventedIo.new())
    check_dual(io)
    check_dual(EventedIo.new())
    io.println("ok")
}
"#,
    );
    assert_eq!(out, "ok\n");
}

#[test]
fn wait_ctrl_c_can_be_canceled() {
    let out = run_pado(
        "ctrl_c_cancel",
        r#"
use std.io.EventedIo
use std.sync.AtomicBool
use std.sync.Ordering
use std.time.Duration

fn main() {
    let io = EventedIo.new()
    let got_cancel = AtomicBool.new(false)
    task_group g {
        g.start(fn() {
            match io.wait_ctrl_c() {
                Err(IoError.Canceled) => { got_cancel.store(true, Ordering.Release) }
                _ => {}
            }
        })
        io.sleep(Duration.from_millis(50)).unwrap()
        g.cancel_all()
    }
    assert(got_cancel.load(Ordering.Acquire))
    io.println("ok")
}
"#,
    );
    assert_eq!(out, "ok\n");
}
