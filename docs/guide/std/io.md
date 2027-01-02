# Input and output

`Io` is what a function takes, `BlockingIo` or `EventedIo` what `main` makes (tasks that wait: [task-group](../task-group.md)). Which one to use: [stdin](../stdin.md), [output](../output.md).

```text
BlockingIo  // the real input and output
    new() -> BlockingIo  // only in `main` and `@test`
EventedIo  // waits for the network, the clock and other tasks without a thread
    new() -> EventedIo  // only in `main` and `@test`
    is Io
trait Io  // the methods of `io`: stdin, stdout, files, other programs, time, the network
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
    wait_ctrl_c(self) -> Result[(), IoError]  // waits for Ctrl+C, closing the console (Windows), or `SIGINT`/`SIGTERM` (Linux), without a busy loop
    check_canceled(self) -> Result[(), IoError]  // `Canceled` if this task is canceled, for long work
    now(self) -> Instant  // the time of a clock that never goes back
    read_file(self, path: Str) -> Result[String, IoError]  // [A] a whole file as text
    read_file_bytes(self, path: Str) -> Result[Bytes, IoError]  // [A] a whole file
    write_file(self, path: Str, content: Str) -> Result[(), IoError]  // [A] makes or replaces a file
    write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError]  // [A] the same for bytes
    open_file(self, path: Str) -> Result[File, IoError]  // opens a file to read it in pieces
    create_file(self, path: Str) -> Result[File, IoError]  // makes a file, or empties the one that is there
    edit_file(self, path: Str) -> Result[File, IoError]  // opens a file that is there, to read it and change parts of it
    append_file(self, path: Str) -> Result[File, IoError]  // opens or makes a file; `write` adds to its end
    exists(self, path: Str) -> bool  // there is a file or folder with this name
    stat(self, path: Str) -> Result[FileStat, IoError]  // its size, its last change, and whether it is a folder
    path_kind(self, path: Str) -> Result[PathKind, IoError]  // what `path` itself is, without following a link
    rename(self, from: Str, to: Str) -> Result[(), IoError]  // gives a file or folder another name or folder on the same drive; replaces a file
    remove_file(self, path: Str) -> Result[(), IoError]  // removes a file
    create_dir(self, path: Str) -> Result[(), IoError]  // makes a folder; `AlreadyExists` if the name is taken
    create_dirs(self, path: Str) -> Result[(), IoError]  // the same with the missing folders above it; no error if it is there
    read_dir(self, path: Str) -> Result[List[DirEntry], IoError]  // [A] what is in a folder, in the order of the system
    remove_dir(self, path: Str) -> Result[(), IoError]  // removes an empty folder
    run(self, command: Command) -> Result[i32, IoError]  // [A] runs a program with the input and output of this one; its exit code
    run_output(self, command: Command) -> Result[Output, IoError]  // [A] runs a program without input; its exit code and what it wrote
    env_var(self, name: Str) -> Option[String]  // [A] a variable of the environment
    exit(self, code: i32) -> Never  // ends the program with this exit code, after a `flush`; nothing is dropped, no `defer` runs
    utc_now(self) -> DateTime  // the date and time in UTC; to measure, use `now`
    random_seed(self) -> u64  // another one each time, for `Random.new`
    fill_random(self, buf: SliceMut[u8])  // random bytes that nobody can guess, for keys
    resolve_host(self, host: Str, port: u16) -> Result[List[SocketAddr], IoError]  // [A] the IPv4 and IPv6 addresses of a name, each with `port`, the best one first; it may not answer, so try the next one; `NotFound`
    udp_bind(self, addr: SocketAddr) -> Result[UdpSocket, IoError]  // a socket for messages; port 0 lets the system choose
    udp_local_addr(self, socket: UdpSocket) -> Result[SocketAddr, IoError]  // its address, with the port chosen for port 0
    udp_send(self, socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError]  // sends one message, which can get lost
    udp_receive(self, socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError]  // waits for a message; its length and its sender; what does not fit in `buf` is lost
    udp_set_receive_timeout(self, socket: UdpSocket, limit: Option[Duration]) -> Result[(), IoError]  // as `tcp_set_read_timeout`
    tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError]  // starts to listen; `[::]` takes both IPv6 and IPv4
    tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError]  // its address, with the port chosen for port 0
    tcp_peer_addr(self, stream: TcpStream) -> Result[SocketAddr, IoError]  // the address of the other side; IPv4 for an IPv4 client on `[::]`
    tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError]  // waits for the next connection
    tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError]  // opens a connection
    tcp_connect_within(self, addr: SocketAddr, limit: Option[Duration]) -> Result[TcpStream, IoError]  // `TimedOut` after that, with no socket left open; `None`: as long as the system tries, which can be minutes
    tcp_is_idle(self, stream: TcpStream) -> bool  // open and nothing to read, without a wait: for a stream that was kept for later
    tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError]  // waits, reads up to `buf.len()` bytes; 0 at the end
    tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError]  // writes a first part, returns its length
    tcp_write_all(self, stream: TcpStream, data: Slice[u8]) -> Result[(), IoError]  // writes all
    tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError]  // sends small writes at once
    tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError]  // `TimedOut` after that; `None`: no limit; zero gives `TimedOut` at once; rounded up to milliseconds, at most 24 days
    tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError]  // the same for writes
    tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError]  // says that no more data comes
    tcp_close(self, move stream: TcpStream) -> Result[(), IoError]  // closes and reports errors; a drop closes too
File  // an open file, without a buffer: each call is one of the system. Closed when it is dropped
    read(inout self, buf: SliceMut[u8]) -> Result[usize, IoError]  // the next bytes, up to `buf.len()`; 0 at the end
    read_at(self, buf: SliceMut[u8], pos: u64) -> Result[usize, IoError]  // the same from byte `pos` on
    write(inout self, data: Slice[u8]) -> Result[usize, IoError]  // writes a first part, returns its length
    write_all(inout self, data: Slice[u8]) -> Result[(), IoError]  // writes all
    write_at(self, data: Slice[u8], pos: u64) -> Result[usize, IoError]  // as `write`, at byte `pos`
    stat(self) -> Result[FileStat, IoError]  // its size and its last change
FileStat  // from `stat`, with the fields `size: u64`, `is_dir: bool` and `modified: DateTime`
enum PathKind: File, Dir, Link, Other  // from `path_kind`, without following a link
PathKind
    is Eq
DirEntry  // from `read_dir`, with the fields `name: String`, without the folder, and `is_dir: bool` (false for a link on Linux)
Path  // functions for paths, which are plain text; none asks the system
    joined(dir: Str, name: Str) -> String  // [A] `name` in the folder `dir`; `name` alone if it is a whole path
    parent(path: Str) -> Option[Str]  // the folder: `a` for `a/b`; `None` for `b` and `/`
    file_name(path: Str) -> Str  // the last name: `b.txt` for `a/b.txt`; empty if there is none
    stem(path: Str) -> Str  // the last name without its extension: `b`
    extension(path: Str) -> Str  // `txt`; empty if there is none, as for `.gitignore`
    is_absolute(path: Str) -> bool  // it does not depend on the current folder
Command  // a program to run. No shell reads the arguments. Not for `.bat` and `.cmd` (`Unsupported`): run `cmd` with `/c`
    new(program: Str) -> Command  // [A] a name to look for in `PATH`, or a path if a `/` or `\` is in it
    add_arg(inout self, arg: Str)  // [G] one more argument, as it is
    set_dir(inout self, dir: Str)  // [A] the folder it starts in
    set_env(inout self, name: Str, val: Str)  // [G] a variable, besides those of this program
    remove_env(inout self, name: Str)  // [G] without this variable
Output  // from `run_output`, with the fields `code: i32` (128 and the number of the signal, if one ended it on Linux), and `out: Bytes` and `err: Bytes` for what it wrote to stdout and stderr
DateTime  // a date and time in UTC, from `io.utc_now()`
    try_new(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option[DateTime]  // `None` if there is no such time
    try_parse(s: Str) -> Option[DateTime]  // from "2026-12-30T08:15:00Z", also with parts of a second or "+09:00", or "2026-12-30"
    from_unix_secs(secs: i64) -> DateTime  // seconds since the start of 1970
    unix_secs(self) -> i64  // the same back
    year(self) -> i64  // the year
    month(self) -> i64  // 1 to 12
    day(self) -> i64  // 1 to 31
    hour(self) -> i64  // 0 to 23
    minute(self) -> i64  // 0 to 59
    second(self) -> i64  // 0 to 59
    nanosecond(self) -> i64  // what is behind the second
    weekday(self) -> i64  // 1 for Monday to 7 for Sunday
    since(self, earlier: DateTime) -> Duration  // the time between the two; 0 if `earlier` is later
    plus(self, time: Duration) -> DateTime  // so much later
    minus(self, time: Duration) -> DateTime  // so much earlier
    is Eq, Ord, Clone, Show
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
    v6(groups: Array[u16, 8], port: u16) -> SocketAddr  // an IPv6 address: `v6([0, 0, 0, 0, 0, 0, 0, 1], 80)` is `[::1]:80`
    try_parse(s: Str) -> Option[SocketAddr]  // from "127.0.0.1:8080" or "[::1]:8080"; no host names
    port(self) -> u16  // its port
    is_v6(self) -> bool  // an IPv6 address
    is Eq, Show
TcpListener  // from `tcp_listen`
UdpSocket  // from `udp_bind`
TcpStream  // from `tcp_connect` and `tcp_accept`
enum IoError: NotFound, PermissionDenied, Failed, AddrInUse, ConnectionRefused, ConnectionReset, TimedOut, Unsupported, InvalidUtf8, Canceled, AlreadyExists  // why I/O failed
```

`File`, `FileStat`, `PathKind`, `DirEntry`, `Path`, `Command`, `Output` are in `std.io`, dates and durations in `std.time`, sockets in `std.net`. What a thread does with files, programs and `resolve_host` blocks it, also with an `EventedIo`.

```pado
use std.io.Command
use std.time.DateTime

@test
fn test_dates_and_programs() {
    let io = BlockingIo.new()
    let end = DateTime.try_parse("2026-12-31T09:00:00+09:00").unwrap()
    assert(f"{end}".to_string().as_str() == "2026-12-31T00:00:00Z" && end.weekday() == 4)
    assert(io.utc_now().since(end).as_secs_f64() >= 0.0)
    assert(io.run(Command.new("there-is-no-such-program")).is_err())
}
```
