// The blocking socket calls of `BlockingIo`: Winsock.

/// The first 16 bits of a `sockaddr_in`: `AF_INET`.
fn __net_family() -> u64 { 2u64 }

extern "C" fn WSAStartup(version: u16, data: *u8) -> i32
extern "C" fn WSAGetLastError() -> i32
extern "C" fn WSASocketW(family: i32, kind: i32, protocol: i32, info: *u8, group: u32, flags: u32) -> usize
extern "C" fn bind(socket: usize, addr: *u8, addr_len: i32) -> i32
extern "C" fn listen(socket: usize, backlog: i32) -> i32
extern "C" fn accept(socket: usize, addr: *u8, addr_len: *i32) -> usize
extern "C" fn connect(socket: usize, addr: *u8, addr_len: i32) -> i32
extern "C" fn recv(socket: usize, buf: *u8, len: i32, flags: i32) -> i32
extern "C" fn send(socket: usize, buf: *u8, len: i32, flags: i32) -> i32
extern "C" fn setsockopt(socket: usize, level: i32, name: i32, val: *u8, len: i32) -> i32
extern "C" fn shutdown(socket: usize, how: i32) -> i32
extern "C" fn getsockname(socket: usize, addr: *u8, addr_len: *i32) -> i32
extern "C" fn closesocket(socket: usize) -> i32

/// What went wrong in the last call of this thread.
@cold
fn __net_error() -> IoError { __net_error_of(unsafe { WSAGetLastError() }) }

fn __net_error_of(code: i32) -> IoError {
    match code {
        10013 => IoError.PermissionDenied,
        64 => IoError.ConnectionReset,
        995 => IoError.TimedOut,
        1225 => IoError.ConnectionRefused,
        10048 => IoError.AddrInUse,
        10052 => IoError.ConnectionReset,
        10053 => IoError.ConnectionReset,
        10054 => IoError.ConnectionReset,
        10060 => IoError.TimedOut,
        10061 => IoError.ConnectionRefused,
        _ => IoError.Failed,
    }
}

fn __net_check(status: i32) -> Result[(), IoError] {
    if status == 0i32 { Ok(()) } else { Err(__net_error()) }
}

fn __net_socket() -> Result[usize, IoError] {
    // Overlapped, so that an evented `Io` can use it too, and not inherited by child processes.
    let null = Ptr[u8].null()
    var socket = unsafe { WSASocketW(2i32, 1i32, 6i32, null, 0u32, 0x81u32) }
    if socket == !0usize && unsafe { WSAGetLastError() } == 10093i32 {
        // The first socket of the process: Winsock is not started yet.
        var data: Array[u64, 64] = Array.filled(0u64)
        let _ = unsafe { WSAStartup(0x0202u16, ptr_of(&data).cast[u8]()) }
        socket = unsafe { WSASocketW(2i32, 1i32, 6i32, null, 0u32, 0x81u32) }
    }
    if socket == !0usize { Err(__net_error()) } else { Ok(socket) }
}

fn __net_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] {
    let listener = TcpListener(socket: __net_socket()?, evented: false)
    // No `SO_REUSEADDR`: on Windows it lets two programs share a port that is in use.
    var raw: Array[u64, 2] = [addr.to_raw(), 0u64]
    __net_check(unsafe { bind(listener.socket, ptr_of(&raw).cast[u8](), 16i32) })?
    __net_check(unsafe { listen(listener.socket, backlog.wrapping_to_i32()) })?
    Ok(listener)
}

fn __net_accept(listener: TcpListener) -> Result[TcpStream, IoError] {
    let socket = unsafe { accept(listener.socket, Ptr[u8].null(), Ptr[i32].null()) }
    if socket == !0usize { Err(__net_error()) } else { Ok(TcpStream(socket: socket, evented: false)) }
}

fn __net_connect(addr: SocketAddr) -> Result[TcpStream, IoError] {
    let stream = TcpStream(socket: __net_socket()?, evented: false)
    var raw: Array[u64, 2] = [addr.to_raw(), 0u64]
    __net_check(unsafe { connect(stream.socket, ptr_of(&raw).cast[u8](), 16i32) })?
    Ok(stream)
}

/// A single call transfers at most this many bytes.
fn __net_len(len: usize) -> i32 {
    if len > 0x7FFF_FFFFusize { 0x7FFF_FFFFi32 } else { len.wrapping_to_i32() }
}

fn __net_count(n: i32) -> Result[usize, IoError] {
    if n < 0i32 { Err(__net_error()) } else { Ok(n.wrapping_to_usize()) }
}

fn __net_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] {
    __net_count(unsafe { recv(stream.socket, buf.as_ptr(), __net_len(buf.len()), 0i32) })
}

fn __net_write(stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] {
    __net_count(unsafe { send(stream.socket, data.as_ptr(), __net_len(data.len()), 0i32) })
}

fn __net_set_option(stream: TcpStream, level: i32, name: i32, val: u32) -> Result[(), IoError] {
    var raw = val
    __net_check(unsafe { setsockopt(stream.socket, level, name, ptr_of(&raw).cast[u8](), 4i32) })
}

fn __net_set_nodelay(stream: TcpStream, on: bool) -> Result[(), IoError] {
    __net_set_option(stream, 6i32, 1i32, if on { 1u32 } else { 0u32 })
}

/// The system keeps the limit, but only for calls that block. `EventedIo` asks for it before a wait once
/// this has noted that there is one, whichever `Io` set it. That does not start the scheduler.
fn __net_set_timeout(stream: TcpStream, name: i32, millis: u32) -> Result[(), IoError] {
    if millis != 0u32 {
        __atomic_store[usize](__sched_state() + 496usize, 1usize, 0i32)
    }
    __net_set_option(stream, 0xFFFFi32, name, millis)
}

fn __net_set_read_timeout(stream: TcpStream, millis: u32) -> Result[(), IoError] {
    __net_set_timeout(stream, 0x1006i32, millis)
}

fn __net_set_write_timeout(stream: TcpStream, millis: u32) -> Result[(), IoError] {
    __net_set_timeout(stream, 0x1005i32, millis)
}

fn __net_shutdown_write(stream: TcpStream) -> Result[(), IoError] {
    __net_check(unsafe { shutdown(stream.socket, 1i32) })
}

fn __net_local_addr(listener: TcpListener) -> Result[SocketAddr, IoError] {
    var raw: Array[u64, 2] = [0u64, 0u64]
    var len = 16i32
    __net_check(unsafe { getsockname(listener.socket, ptr_of(&raw).cast[u8](), ptr_of(&len)) })?
    Ok(SocketAddr.from_raw(raw[0]))
}

fn __net_close(socket: usize) -> Result[(), IoError] {
    __net_check(unsafe { closesocket(socket) })
}
