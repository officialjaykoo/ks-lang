# Input and output

`Io` is what a function takes, `BlockingIo` or `EventedIo` what `main` makes (tasks that wait: [task-group](../task-group.md)). Which one to use: [stdin](../stdin.md), [output](../output.md).

```text
BlockingIo  // the real input and output
    new() -> BlockingIo  // only in `main` and `@test`
EventedIo  // waits for the network, the clock and other tasks without a thread
    new() -> EventedIo  // only in `main` and `@test`
    is Io
trait Io  // stdin, stdout, files, TCP: the methods of `io`
    print(self, s: Str)  // to stdout; also takes f"..."
    println(self, s: Str)  // the same with a line end
    write_bytes(self, data: Slice[u8])  // bytes to stdout, in order with `print`
    flush(self)  // sends what stdout has kept back
    eprint(self, s: Str)  // to stderr, at once; also takes f"..."
    eprintln(self, s: Str)  // the same with a line end
    read_lines_into(self, inout block: Bytes) -> Result[bool, IoError]  // [G] the next block of whole lines, 512 KB from an empty `Bytes`; `false` at the end; several threads can take turns
    read(self, buf: SliceMut[u8]) -> Result[usize, IoError]  // the next bytes, up to `buf.len()`, or fewer; 0 at the end
    read_all_bytes(self) -> Result[Bytes, IoError]  // [A] the rest of stdin
    read_all(self) -> Result[String, IoError]  // [A] the same as text; input that is not UTF-8 is lost
    read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError]  // [G] the next line, without its end; `false` at the end
    read_line_into(self, inout line: String) -> Result[bool, IoError]  // [G] the same as text
    read_line(self) -> Result[Option[String], IoError]  // [A] a new `String` for each line; `None` at the end
    args(self) -> List[String]  // [A] the program and its arguments
    sleep(self, time: Duration) -> Result[(), IoError]  // waits for at least that long; the only error is `Canceled`
    check_canceled(self) -> Result[(), IoError]  // `Canceled` if this task is canceled, for long work
    now(self) -> Instant  // the time of a clock that never goes back
    read_file(self, path: Str) -> Result[String, IoError]  // [A] a whole file as text
    read_file_bytes(self, path: Str) -> Result[Bytes, IoError]  // [A] a whole file
    write_file(self, path: Str, content: Str) -> Result[(), IoError]  // [A] makes or replaces a file
    write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError]  // [A] the same for bytes
    tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError]  // starts to listen
    tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError]  // its address, with the port chosen for port 0
    tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError]  // waits for the next connection
    tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError]  // opens a connection
    tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError]  // waits, reads up to `buf.len()` bytes; 0 at the end
    tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError]  // writes a first part, returns its length
    tcp_write_all(self, stream: TcpStream, data: Slice[u8]) -> Result[(), IoError]  // writes all
    tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError]  // sends small writes at once
    tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError]  // `TimedOut` after that; `None`: no limit; zero gives `TimedOut` at once; rounded up to milliseconds, at most 24 days
    tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError]  // the same for writes
    tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError]  // says that no more data comes
    tcp_close(self, move stream: TcpStream) -> Result[(), IoError]  // closes and reports errors; a drop closes too
Duration  // a length of time
    from_nanos(n: u64) -> Duration  // nanoseconds
    from_micros(n: u64) -> Duration  // microseconds
    from_millis(n: u64) -> Duration  // milliseconds
    from_secs(n: u64) -> Duration  // seconds
    as_nanos(self) -> u64  // in nanoseconds
    as_millis(self) -> u64  // in milliseconds, rounded down
    as_secs_f64(self) -> f64  // in seconds
    is Eq, Ord
Instant  // a point in time, from `io.now()`
    since(self, earlier: Instant) -> Duration  // the time between the two; 0 if `earlier` is later
SocketAddr  // an address for TCP
    v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr  // an IPv4 address
    try_parse(s: Str) -> Option[SocketAddr]  // from "127.0.0.1:8080"; no host names
    port(self) -> u16  // its port
    is Eq, Show
TcpListener  // from `tcp_listen`
TcpStream  // from `tcp_connect` and `tcp_accept`
enum IoError: NotFound, PermissionDenied, Failed, AddrInUse, ConnectionRefused, ConnectionReset, TimedOut, Unsupported, InvalidUtf8, Canceled  // why I/O failed
```
