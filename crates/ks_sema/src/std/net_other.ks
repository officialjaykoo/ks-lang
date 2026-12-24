// `BlockingIo` has no sockets on this platform yet: every call says so.

fn __net_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { Err(IoError.Unsupported) }

fn __net_accept(listener: TcpListener) -> Result[TcpStream, IoError] { Err(IoError.Unsupported) }

fn __net_connect(addr: SocketAddr) -> Result[TcpStream, IoError] { Err(IoError.Unsupported) }

fn __net_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }

fn __net_write(stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }

fn __net_set_nodelay(stream: TcpStream, on: bool) -> Result[(), IoError] { Err(IoError.Unsupported) }

fn __net_set_read_timeout(stream: TcpStream, millis: u32) -> Result[(), IoError] { Err(IoError.Unsupported) }

fn __net_set_write_timeout(stream: TcpStream, millis: u32) -> Result[(), IoError] { Err(IoError.Unsupported) }

fn __net_shutdown_write(stream: TcpStream) -> Result[(), IoError] { Err(IoError.Unsupported) }

fn __net_local_addr(listener: TcpListener) -> Result[SocketAddr, IoError] { Err(IoError.Unsupported) }

fn __net_close(socket: usize) -> Result[(), IoError] { Err(IoError.Unsupported) }

// The same for `IocpIo`.
fn __iocp_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { Err(IoError.Unsupported) }

fn __iocp_accept(listener: TcpListener) -> Result[TcpStream, IoError] { Err(IoError.Unsupported) }

fn __iocp_connect(addr: SocketAddr) -> Result[TcpStream, IoError] { Err(IoError.Unsupported) }

fn __iocp_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }

fn __iocp_write(stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] { Err(IoError.Unsupported) }
