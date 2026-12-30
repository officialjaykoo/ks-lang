use std.net.TcpStream
use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.net.SocketAddr
use std.sync.AtomicI64
fn quiet(io: Io, addr: SocketAddr) -> Result[u64, IoError] {
    let s = io.tcp_connect(addr)?
    io.tcp_set_read_timeout(s, Some(Duration.from_millis(40u64)))?
    var back = List[u8].filled(64usize, 0u8)
    let start = io.now()
    match io.tcp_read(s, back.as_slice_mut()) {
        Err(IoError.TimedOut) => Ok(io.now().since(start).as_millis()),
        _ => Ok(100000u64),
    }
}
fn test[I: Io + Sync](io: I) -> Result[(), IoError] {
    let l = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 512u32)?
    let addr = io.tcp_local_addr(l)?
    let ok = AtomicI64.new(0)
    task_group g {
        for i in 0..20 {
            g.start(fn() {
                match quiet(io, addr) {
                    Ok(n) => if n >= 39u64 && n < 1000u64 { let _ = ok.fetch_add(1, Ordering.Relaxed) },
                    Err(e) => {},
                }
            })
        }
        g.start(fn() {
            var open = List[TcpStream].new()
            for i in 0..20 {
                match io.tcp_accept(l) {
                    Ok(s) => open.push(move s),
                    Err(e) => {},
                }
            }
            let _ = io.sleep(Duration.from_millis(200u64))
        })
    }
    io.println(f"timeouts {ok.load(Ordering.Relaxed)}")
    let dead = SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 1u16)
    match io.tcp_connect(dead) {
        Err(IoError.ConnectionRefused) => io.println("refused"),
        Err(e) => io.println("other"),
        Ok(s) => io.println("connected"),
    }
    Ok(())
}
fn main() {
    let io = EventedIo.new()
    let _ = test(io)
}
