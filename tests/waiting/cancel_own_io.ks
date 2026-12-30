// What an `Io` of the program does about canceled tasks: nothing where another one waits for it, and
// `self.check_canceled()?` before a wait of its own.
use std.net.SocketAddr
use std.net.TcpListener
use std.net.TcpStream
use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.channel
use std.time.Duration
use std.time.Instant

// A clock that only runs while somebody sleeps, as tests like it.
type Fast {
    inner: BlockingIo,
    naps: AtomicI64,
}

impl Io for Fast {
    fn sleep(self, time: Duration) -> Result[(), IoError] {
        for _ in 0..time.as_millis() {
            self.check_canceled()?
            let _ = self.naps.fetch_add(1, Ordering.Relaxed)
            self.inner.sleep(Duration.from_micros(10u64))?
        }
        Ok(())
    }

    fn now(self) -> Instant { self.inner.now() }
    fn print(self, s: Str) { self.inner.print(s) }
    fn println(self, s: Str) { self.inner.println(s) }
    fn eprint(self, s: Str) { self.inner.eprint(s) }
    fn eprintln(self, s: Str) { self.inner.eprintln(s) }
    fn flush(self) { self.inner.flush() }
    fn write_file(self, path: Str, content: Str) -> Result[(), IoError] { self.inner.write_file(path, content) }
    fn write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError] { self.inner.write_file_bytes(path, data) }
    fn read_file(self, path: Str) -> Result[String, IoError] { self.inner.read_file(path) }
    fn read_file_bytes(self, path: Str) -> Result[Bytes, IoError] { self.inner.read_file_bytes(path) }
    fn read_line(self) -> Result[Option[String], IoError] { self.inner.read_line() }
    fn read_line_into(self, inout line: String) -> Result[bool, IoError] { self.inner.read_line_into(&line) }
    fn read(self, buf: SliceMut[u8]) -> Result[usize, IoError] { self.inner.read(buf) }
    fn read_lines_into(self, inout block: Bytes) -> Result[bool, IoError] { self.inner.read_lines_into(&block) }
    fn read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError] { self.inner.read_line_bytes_into(&line) }
    fn read_all(self) -> Result[String, IoError] { self.inner.read_all() }
    fn read_all_bytes(self) -> Result[Bytes, IoError] { self.inner.read_all_bytes() }
    fn write_bytes(self, data: Slice[u8]) { self.inner.write_bytes(data) }
    fn args(self) -> List[String] { self.inner.args() }
    fn tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { self.inner.tcp_listen(addr, backlog) }
    fn tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError] { self.inner.tcp_local_addr(listener) }
    fn tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError] { self.inner.tcp_accept(listener) }
    fn tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError] { self.inner.tcp_connect(addr) }
    fn tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] { self.inner.tcp_read(stream, buf) }
    fn tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] { self.inner.tcp_write(stream, data) }
    fn tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError] { self.inner.tcp_set_nodelay(stream, on) }
    fn tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] { self.inner.tcp_set_read_timeout(stream, limit) }
    fn tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] { self.inner.tcp_set_write_timeout(stream, limit) }
    fn tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError] { self.inner.tcp_shutdown_write(stream) }
    fn tcp_close(self, move stream: TcpStream) -> Result[(), IoError] { self.inner.tcp_close(move stream) }
    fn tcp_write_all(self, stream: TcpStream, data: Slice[u8]) -> Result[(), IoError] { self.inner.tcp_write_all(stream, data) }
}

fn work(io: Io, millis: u64) -> Result[i64, IoError] {
    io.sleep(Duration.from_millis(millis))?
    io.sleep(Duration.from_millis(1u64))?
    Ok(1)
}

fn main() {
    let io = Fast(inner: BlockingIo.new(), naps: AtomicI64.new(0))
    let (_tx, rx) = channel[i64](1)
    task_group g {
        let short = g.start(fn() => work(io, 3u64))
        let long = g.start(fn() => work(io, 1000000000000u64))
        let waits = g.start(fn() => rx.recv_on(io).is_err())
        io.println(f"{short.wait(io).is_ok()}")
        long.cancel()
        waits.cancel()
        io.println(f"{long.wait(io).is_err()} {waits.wait(io)}")
    }
    io.println(f"{io.naps.load(Ordering.Relaxed) >= 4}")
}
