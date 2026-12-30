use std.sync.Ordering
use std.io.EventedIo
use std.net.SocketAddr
use std.net.TcpStream
use std.sync.AtomicI64
use std.sync.AtomicU64
fn serve_one(io: Io, s: TcpStream) -> Result[usize, IoError] {
    var buf = List[u8].filled(100usize, 0u8)
    var total = 0usize
    loop {
        let n = io.tcp_read(s, buf.as_slice_mut())?
        if n == 0usize { return Ok(total) }
        io.tcp_write_all(s, buf[checked ..n])?
        total += n
    }
}
fn client(io: Io, addr: SocketAddr, i: usize) -> Result[u64, IoError] {
    let s = io.tcp_connect(addr)?
    var sum = 0u64
    var out: Array[u8, 300] = Array.filled((i % 200usize).wrapping_to_u8())
    var back = List[u8].filled(64usize, 0u8)
    for r in 0..5 {
        io.tcp_write_all(s, out[..])?
        var got = 0usize
        while got < 300usize {
            let n = io.tcp_read(s, back.as_slice_mut())?
            if n == 0usize { return Err(IoError.Failed) }
            for k in 0usize..n { sum += back[checked k].to_u64() }
            got += n
        }
    }
    io.tcp_shutdown_write(s)?
    if io.tcp_read(s, back.as_slice_mut())? != 0usize { return Err(IoError.Failed) }
    Ok(sum)
}
fn both[I: Io + Sync](io: I) -> Result[u64, IoError] {
    let l = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 512u32)?
    let addr = io.tcp_local_addr(l)?
    let sum = AtomicU64.new(0u64)
    let errors = AtomicI64.new(0)
    let echoed = AtomicU64.new(0u64)
    task_group g {
        for i in 0usize..100usize {
            g.start(fn[move i]() {
                match client(io, addr, i) {
                    Ok(n) => { let _ = sum.fetch_add(n, Ordering.Relaxed) },
                    Err(e) => { let _ = errors.fetch_add(1, Ordering.Relaxed) },
                }
            })
        }
        for i in 0..100 {
            match io.tcp_accept(l) {
                Ok(s) => g.start(fn[move s]() {
                    match serve_one(io, s) {
                        Ok(n) => { let _ = echoed.fetch_add(n.to_u64(), Ordering.Relaxed) },
                        Err(e) => { let _ = errors.fetch_add(1, Ordering.Relaxed) },
                    }
                }),
                Err(e) => { let _ = errors.fetch_add(1000, Ordering.Relaxed) },
            }
        }
    }
    io.println(f"errors {errors.load(Ordering.Relaxed)} echoed {echoed.load(Ordering.Relaxed)}")
    Ok(sum.load(Ordering.Relaxed))
}
fn main() {
    let io = EventedIo.new()
    match both(io) {
        Ok(n) => io.println(f"sum {n}"),
        Err(e) => io.println("failed"),
    }
}
