// The `Io` for tasks that wait without a thread. `std/io/iocp_windows.ks` has its network, and
// `std/io/ready_posix.ks` on other systems.

/// An `Io` for programs that wait for many things at once: a task that waits for the network, for
/// the clock, for a channel or for other tasks leaves its thread to the others. Files, the standard
/// input and the output still block the thread, for a short time as a rule.
pub type EventedIo {
    _tag: u8,
}

impl EventedIo {
    pub fn new() -> EventedIo {
        EventedIo(_tag: 0u8)
    }
}

impl Io for EventedIo {
    fn print(self, s: Str) { BlockingIo.new().print(s) }
    fn println(self, s: Str) { BlockingIo.new().println(s) }
    fn eprint(self, s: Str) { BlockingIo.new().eprint(s) }
    fn eprintln(self, s: Str) { BlockingIo.new().eprintln(s) }
    fn flush(self) { BlockingIo.new().flush() }
    fn write_bytes(self, data: Slice[u8]) { BlockingIo.new().write_bytes(data) }
    fn write_file(self, path: Str, content: Str) -> Result[(), IoError] { BlockingIo.new().write_file(path, content) }
    fn write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError] {
        BlockingIo.new().write_file_bytes(path, data)
    }
    fn read_file(self, path: Str) -> Result[String, IoError] { BlockingIo.new().read_file(path) }
    fn read_file_bytes(self, path: Str) -> Result[Bytes, IoError] { BlockingIo.new().read_file_bytes(path) }
    fn read_line(self) -> Result[Option[String], IoError] { BlockingIo.new().read_line() }
    fn read_line_into(self, inout line: String) -> Result[bool, IoError] { BlockingIo.new().read_line_into(&line) }
    fn read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError] {
        BlockingIo.new().read_line_bytes_into(&line)
    }
    fn read_all(self) -> Result[String, IoError] { BlockingIo.new().read_all() }
    fn read_all_bytes(self) -> Result[Bytes, IoError] { BlockingIo.new().read_all_bytes() }
    fn read(self, buf: SliceMut[u8]) -> Result[usize, IoError] { BlockingIo.new().read(buf) }
    fn read_lines_into(self, inout block: Bytes) -> Result[bool, IoError] { BlockingIo.new().read_lines_into(&block) }
    fn args(self) -> List[String] { __collect_args() }

    fn sleep(self, time: Duration) -> Result[(), IoError] { __task_sleep(__clock_after(time)) }
    fn now(self) -> Instant { Instant(nanos: __clock().to_u64()) }
    fn __wait_on(self, at: usize, seen: u32, may_stop: bool) -> bool { __lot_wait(at, seen, may_stop) }
    fn __wait_task(self, cell: usize) { __cell_wait_task(self, cell) }
    fn __patience(self) -> u32 { 2u32 }

    fn tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { __evented_listen(addr, backlog) }
    fn tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError] { __net_local_addr(listener) }
    fn tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError] { __evented_accept(listener) }
    fn tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError] { __evented_connect(addr, 0u32) }
    fn tcp_connect_within(self, addr: SocketAddr, limit: Option[Duration]) -> Result[TcpStream, IoError] { __evented_connect(addr, __net_millis(limit)?) }
    fn tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] { __evented_read(stream, buf) }
    fn tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] { __evented_write(stream, data) }
    fn tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError] { __net_set_nodelay(stream, on) }
    fn tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] { __net_set_read_timeout(stream, __net_millis(limit)?) }
    fn tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] { __net_set_write_timeout(stream, __net_millis(limit)?) }
    fn tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError] { __net_shutdown_write(stream) }
    fn udp_bind(self, addr: SocketAddr) -> Result[UdpSocket, IoError] { __evented_bind(addr) }
    fn udp_send(self, socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError] { __evented_send_to(socket, data, to) }
    fn udp_receive(self, socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError] { __evented_receive_from(socket, buf) }
    fn tcp_close(self, move stream: TcpStream) -> Result[(), IoError] {
        let socket = stream.socket
        __mem_forget[TcpStream](move stream)
        __net_close(socket)
    }
}
