use std.time.Duration
use std.io.EventedIo
use std.net.SocketAddr
use std.net.TcpListener
use std.time.Instant
// The limits are set with `BlockingIo` only, and the waits are those of `EventedIo`.
fn on_time[I: Io](io: I, start: Instant) -> bool {
    let n = io.now().since(start).as_millis()
    n >= 39u64 && n < 1000u64
}
// 0 reads, 1 writes more than the system takes, 2 reads after the limit is off again.
fn client[I: Io, B: Io](io: I, b: B, addr: SocketAddr, what: i64) -> Result[(), IoError] {
    let s = io.tcp_connect(addr)?
    var data = List[u8].filled(1048576usize, 0u8)
    if what == 1 {
        b.tcp_set_write_timeout(s, Duration.from_millis(40u64))?
        for i in 0..200 {
            let start = io.now()
            match io.tcp_write(s, data.as_slice()) {
                Ok(n) => {},
                Err(IoError.TimedOut) => {
                    io.println(if on_time(io, start) { "write timed out on time" } else { "write timed out late" })
                    return Ok(())
                },
                Err(e) => {
                    io.println("write failed")
                    return Ok(())
                },
            }
        }
        io.println("write never waited")
        return Ok(())
    }
    b.tcp_set_read_timeout(s, Duration.from_millis(40u64))?
    if what == 2 {
        b.tcp_set_read_timeout(s, Duration.from_secs(0u64))?
    }
    let start = io.now()
    match io.tcp_read(s, data.as_slice_mut()) {
        Ok(n) => io.println(f"read {n}"),
        Err(IoError.TimedOut) => io.println(if on_time(io, start) { "read timed out on time" } else { "read timed out late" }),
        Err(e) => io.println("read failed"),
    }
    Ok(())
}
fn server[I: Io](io: I, l: TcpListener, what: i64) -> Result[(), IoError] {
    let s = io.tcp_accept(l)?
    if what == 2 {
        let _ = io.sleep(Duration.from_millis(200u64))
        let byte = List[u8].filled(1usize, 7u8)
        let _ = io.tcp_write(s, byte.as_slice())?
    }
    let _ = io.sleep(Duration.from_millis(1200u64))
    Ok(())
}
fn test[I: Io + Sync, B: Io + Sync](io: I, b: B, what: i64) -> Result[(), IoError] {
    let l = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 8u32)?
    let addr = io.tcp_local_addr(l)?
    task_group g {
        g.start(fn() { let _ = client(io, b, addr, what) })
        g.start(fn() { let _ = server(io, l, what) })
    }
    Ok(())
}
fn main() {
    let io = EventedIo.new()
    let b = BlockingIo.new()
    for what in 0..3 {
        let _ = test(io, b, what)
    }
}
