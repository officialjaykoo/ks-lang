// Two tasks compute for long after what they read. A third one still hears of its connection at once.
use std.io.EventedIo
use std.net.SocketAddr
use std.net.TcpStream
use std.thread.thread_spawn
use std.time.Duration
fn serve(io: Io, s: TcpStream) -> Result[(), IoError] {
    var buf = List[u8].filled(1usize, 0u8)
    let _ = io.tcp_read(s, buf.as_slice_mut())?
    if buf[checked 0] == 1u8 {
        let start = io.now()
        while io.now().since(start).as_millis() < 600u64 {}
    }
    io.tcp_write_all(s, buf[..])
}
fn ask(io: Io, addr: SocketAddr) -> Result[u64, IoError] {
    let a = io.tcp_connect(addr)?
    let b = io.tcp_connect(addr)?
    let c = io.tcp_connect(addr)?
    let _ = io.sleep(Duration.from_millis(50u64))
    io.tcp_write_all(a, [1u8][..])?
    let _ = io.sleep(Duration.from_millis(50u64))
    io.tcp_write_all(b, [1u8][..])?
    let _ = io.sleep(Duration.from_millis(50u64))
    let start = io.now()
    io.tcp_write_all(c, [2u8][..])?
    var buf = List[u8].filled(1usize, 0u8)
    let _ = io.tcp_read(c, buf.as_slice_mut())?
    let took = io.now().since(start).as_millis()
    let _ = io.tcp_read(a, buf.as_slice_mut())?
    let _ = io.tcp_read(b, buf.as_slice_mut())?
    Ok(took)
}
fn main() {
    let io = EventedIo.new()
    let own = BlockingIo.new()
    let l = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 16u32).unwrap()
    let addr = io.tcp_local_addr(l).unwrap()
    // Not a worker, so it does not help.
    let asks = thread_spawn(fn[move own, move addr]() => ask(own, addr).unwrap())
    task_group g {
        for i in 0..3 {
            let stream = io.tcp_accept(l).unwrap()
            g.start(fn[move stream]() { let _ = serve(io, stream) })
        }
    }
    let took = asks.join_on(io)
    io.println(if took < 300u64 { "at once" } else { "late" })
}
