// Canceling while the system works on a socket. It may still write to the buffer of a read until it says that it
// is done, so the read must not end before.
use std.io.EventedIo
use std.net.SocketAddr
use std.net.TcpListener
use std.net.TcpStream
use std.sync.AtomicI64
use std.sync.Ordering
use std.time.Duration

fn is_canceled[T](move r: Result[T, IoError]) -> bool {
    match r {
        Err(IoError.Canceled) => true,
        _ => false,
    }
}

fn pair[I: Io + Sync](io: I, l: TcpListener, addr: SocketAddr) -> Result[(TcpStream, TcpStream), IoError] {
    let a = io.tcp_connect(addr)?
    let b = io.tcp_accept(l)?
    Ok((a, b))
}

// Waits that nothing but the cancel ends.
fn ends[I: Io + Sync](io: I, l: TcpListener, addr: SocketAddr) -> Result[i64, IoError] {
    let (a, b) = pair(io, l, addr)?
    let (quiet, other) = pair(io, l, addr)?
    let count = AtomicI64.new(0)
    task_group g {
        g.start(fn() { if is_canceled(io.tcp_accept(l)) { let _ = count.fetch_add(1, Ordering.Relaxed) } })
        g.start(fn() {
            var buf = List[u8].filled(4096usize, 0u8)
            if is_canceled(io.tcp_read(quiet, buf.as_slice_mut())) { let _ = count.fetch_add(10, Ordering.Relaxed) }
        })
        // Nobody reads, so the system takes no more at some time.
        g.start(fn() {
            let data = List[u8].filled(1000000usize, 7u8)
            loop {
                match io.tcp_write(b, data.as_slice()) {
                    Ok(_) => {}
                    Err(IoError.Canceled) => {
                        let _ = count.fetch_add(100, Ordering.Relaxed)
                        break
                    }
                    Err(_) => break
                }
            }
        })
        let _ = io.sleep(Duration.from_millis(30u64))
        g.cancel_all()
        // Nothing starts any more.
        g.start(fn() { if is_canceled(io.tcp_connect(addr)) { let _ = count.fetch_add(1000, Ordering.Relaxed) } })
    }
    let _ = io.tcp_close(move a)
    let _ = io.tcp_close(move b)
    let _ = io.tcp_close(move quiet)
    let _ = io.tcp_close(move other)
    Ok(count.load(Ordering.Relaxed))
}

// The answer comes while the read is canceled. After the read nobody writes to the memory of its buffer.
fn read_once[I: Io + Sync](io: I, s: TcpStream) -> i64 {
    var result = 0
    {
        var buf = List[u8].filled(4096usize, 0u8)
        result = match io.tcp_read(s, buf.as_slice_mut()) {
            Ok(n) => {
                for b in buf.as_slice()[checked 0..n] { assert(b == 9u8) }
                1
            }
            Err(IoError.Canceled) => 0,
            Err(_) => 100000,
        }
    }
    // Most likely the same memory.
    let next = List[u8].filled(4096usize, 1u8)
    for k in 0..3 {
        let _ = cancel_shield { io.sleep(Duration.from_micros(60u64)) }
        for b in next { assert(b == 1u8) }
    }
    result
}

fn races[I: Io + Sync](io: I, l: TcpListener, addr: SocketAddr, rounds: i64) -> Result[i64, IoError] {
    var done = 0
    for round in 0..rounds {
        let (a, b) = pair(io, l, addr)?
        task_group g {
            let r = g.start(fn() => read_once(io, a))
            g.start(fn() {
                let data = List[u8].filled(4096usize, 9u8)
                let _ = io.tcp_write(b, data.as_slice())
            })
            if round % 2 == 0 { let _ = io.sleep(Duration.from_micros((round % 7 * 15).wrapping_to_u64())) }
            r.cancel()
            let one = r.wait(io)
            assert(one <= 1)
            done += 1
        }
        let _ = io.tcp_close(move a)
        let _ = io.tcp_close(move b)
    }
    Ok(done)
}

// The listener still works after a canceled `tcp_accept`.
fn accepts[I: Io + Sync](io: I, l: TcpListener, addr: SocketAddr) -> Result[i64, IoError] {
    var n = 0
    for round in 0..20 {
        task_group g {
            let waits = g.start(fn() -> Option[TcpStream] { io.tcp_accept(l).ok() })
            if round % 2 == 0 { let _ = io.sleep(Duration.from_micros(40u64)) }
            waits.cancel()
            match waits.wait(io) {
                Some(s) => { let _ = io.tcp_close(move s) }
                None => {}
            }
        }
        let (a, b) = pair(io, l, addr)?
        assert(io.tcp_write(a, "x".as_bytes())? == 1)
        var buf = List[u8].filled(2usize, 0u8)
        n += io.tcp_read(b, buf.as_slice_mut())?.wrapping_to_i64()
        let _ = io.tcp_close(move a)
        let _ = io.tcp_close(move b)
    }
    Ok(n)
}

fn test[I: Io + Sync](io: I) -> Result[(), IoError] {
    let l = io.tcp_listen(SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 0u16), 512u32)?
    let addr = io.tcp_local_addr(l)?
    io.println(f"ends {ends(io, l, addr)?}")
    io.println(f"races {races(io, l, addr, 150)?}")
    io.println(f"accepts {accepts(io, l, addr)?}")
    Ok(())
}

fn main() {
    let io = EventedIo.new()
    match test(io) {
        Ok(_) => {}
        Err(_) => io.println("error"),
    }
}
