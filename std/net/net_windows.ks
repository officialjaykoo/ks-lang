// The blocking socket calls of `BlockingIo`: Winsock.

extern "C" fn WSAStartup(version: u16, data: *u8) -> i32
extern "C" fn WSAGetLastError() -> i32
extern "C" fn WSASocketW(family: i32, kind: i32, protocol: i32, info: *u8, group: u32, flags: u32) -> usize
extern "C" fn bind(socket: usize, addr: *u8, addr_len: i32) -> i32
extern "C" fn listen(socket: usize, backlog: i32) -> i32
extern "C" fn accept(socket: usize, addr: *u8, addr_len: *i32) -> usize
extern "C" fn connect(socket: usize, addr: *u8, addr_len: i32) -> i32
extern "C" fn ioctlsocket(socket: usize, code: u32, val: *u32) -> i32
extern "C" fn select(count: i32, reads: *u8, writes: *u8, errors: *u8, time: *i32) -> i32
extern "C" fn recv(socket: usize, buf: *u8, len: i32, flags: i32) -> i32
extern "C" fn send(socket: usize, buf: *u8, len: i32, flags: i32) -> i32
extern "C" fn setsockopt(socket: usize, level: i32, name: i32, val: *u8, len: i32) -> i32
extern "C" fn shutdown(socket: usize, how: i32) -> i32
extern "C" fn getsockname(socket: usize, addr: *u8, addr_len: *i32) -> i32
extern "C" fn closesocket(socket: usize) -> i32
extern "C" fn recvfrom(socket: usize, buf: *u8, len: i32, flags: i32, from: *u8, from_len: *i32) -> i32
extern "C" fn sendto(socket: usize, buf: *u8, len: i32, flags: i32, to: *u8, to_len: i32) -> i32
extern "C" fn GetAddrInfoW(name: *u16, service: *u16, hints: *u8, found: **u8) -> i32
extern "C" fn FreeAddrInfoW(found: *u8)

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

/// `AF_INET6`.
fn __net_family_v6() -> u64 { 23u64 }

fn __net_socket(addr: SocketAddr) -> Result[usize, IoError] { __net_socket_of(__net_family(addr), 1i32, 6i32) }

fn __net_family(addr: SocketAddr) -> i32 { if addr.is_v6 { 23i32 } else { 2i32 } }

fn __net_start() {
    var data: Array[u64, 64] = Array.filled(0u64)
    let _ = unsafe { WSAStartup(0x0202u16, ptr_of(&data).cast[u8]()) }
}

fn __net_socket_of(family: i32, kind: i32, protocol: i32) -> Result[usize, IoError] {
    // Overlapped, so that an evented `Io` can use it too, and not inherited by child processes.
    let null = Ptr[u8].null()
    var socket = unsafe { WSASocketW(family, kind, protocol, null, 0u32, 0x81u32) }
    if socket == !0usize && unsafe { WSAGetLastError() } == 10093i32 {
        // The first socket of the process: Winsock is not started yet.
        __net_start()
        socket = unsafe { WSASocketW(family, kind, protocol, null, 0u32, 0x81u32) }
    }
    if socket == !0usize { Err(__net_error()) } else { Ok(socket) }
}

fn __net_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] {
    let listener = TcpListener(socket: __net_socket(addr)?, evented: false)
    // No `SO_REUSEADDR`: on Windows it lets two programs share a port that is in use.
    var raw = addr.to_raw()
    __net_check(unsafe { bind(listener.socket, ptr_of(&raw).cast[u8](), addr.raw_len()) })?
    __net_check(unsafe { listen(listener.socket, backlog.wrapping_to_i32()) })?
    Ok(listener)
}

fn __net_accept(listener: TcpListener) -> Result[TcpStream, IoError] {
    let socket = unsafe { accept(listener.socket, Ptr[u8].null(), Ptr[i32].null()) }
    if socket == !0usize { Err(__net_error()) } else { Ok(TcpStream(socket: socket, evented: false)) }
}

fn __net_connect(addr: SocketAddr) -> Result[TcpStream, IoError] {
    let stream = TcpStream(socket: __net_socket(addr)?, evented: false)
    var raw = addr.to_raw()
    __net_check(unsafe { connect(stream.socket, ptr_of(&raw).cast[u8](), addr.raw_len()) })?
    Ok(stream)
}

/// With a limit, or without one if `millis` is 0.
fn __net_connect_within(addr: SocketAddr, millis: u32) -> Result[TcpStream, IoError] {
    if millis == 0u32 { return __net_connect(addr) }
    let stream = TcpStream(socket: __net_socket(addr)?, evented: false)
    // `FIONBIO`: only for this call the socket does not block.
    var on = 1u32
    __net_check(unsafe { ioctlsocket(stream.socket, 0x8004_667Eu32, ptr_of(&on)) })?
    var raw = addr.to_raw()
    if unsafe { connect(stream.socket, ptr_of(&raw).cast[u8](), addr.raw_len()) } != 0i32 {
        // `WSAEWOULDBLOCK`: the system goes on with it.
        let code = unsafe { WSAGetLastError() }
        if code != 10035i32 { return Err(__net_error_of(code)) }
        // An `fd_set` is a count and the sockets. The one for errors is told if there is no connection.
        var writes: Array[usize, 2] = [1usize, stream.socket]
        var errors: Array[usize, 2] = [1usize, stream.socket]
        // `select` can say up to 5 ms too early that the time is over.
        let end = __clock() + millis.to_usize() * 1000000usize
        var left = millis
        loop {
            var time: Array[i32, 2] = [(left / 1000u32).wrapping_to_i32(), (left % 1000u32 * 1000u32).wrapping_to_i32()]
            let n = unsafe { select(0i32, Ptr[u8].null(), ptr_of(&writes).cast[u8](), ptr_of(&errors).cast[u8](), ptr_of(&time).cast[i32]()) }
            if n < 0i32 { return Err(__net_error()) }
            if n > 0i32 { break }
            let now = __clock()
            if now >= end { return Err(IoError.TimedOut) }
            left = ((end - now - 1usize) / 1000000usize + 1usize).wrapping_to_u32()
            writes = [1usize, stream.socket]
            errors = [1usize, stream.socket]
        }
        // `select` leaves the sockets that something happened to. `SO_ERROR` only says why there is no connection: with one it often
        // took a tick of the clock of Windows, 15 ms.
        if errors[0] != 0usize {
            var why = 0i32
            var len = 4i32
            __net_check(unsafe { getsockopt(stream.socket, 0xFFFFi32, 0x1007i32, ptr_of(&why).cast[u8](), ptr_of(&len)) })?
            return Err(__net_error_of(why))
        }
    }
    on = 0u32
    __net_check(unsafe { ioctlsocket(stream.socket, 0x8004_667Eu32, ptr_of(&on)) })?
    Ok(stream)
}

/// A single call transfers at most this many bytes.
fn __net_len(len: usize) -> i32 {
    if len > 0x7FFF_FFFFusize { 0x7FFF_FFFFi32 } else { len.wrapping_to_i32() }
}

/// Whether a read would have to wait: nothing is there, not even an end or an error.
fn __net_is_idle(socket: usize) -> bool {
    // An `fd_set` is a count and the sockets.
    var reads: Array[usize, 2] = [1usize, socket]
    var time: Array[i32, 2] = [0i32, 0i32]
    let null = Ptr[u8].null()
    unsafe { select(0i32, ptr_of(&reads).cast[u8](), null, null, ptr_of(&time).cast[i32]()) == 0i32 }
}

/// The room that one read of a stream hands to the system. At each call Windows locks all of the memory that it could write to, also
/// what stays empty: 1 GB read with all that is left as the room took 3.9 s, and in pieces of 256 KB 0.6 s. Writes and files, whose
/// calls use all of it, do not have this cost.
fn __net_room(len: usize) -> i32 {
    if len > 262144usize { 262144i32 } else { len.wrapping_to_i32() }
}

fn __net_count(n: i32) -> Result[usize, IoError] {
    if n < 0i32 { Err(__net_error()) } else { Ok(n.wrapping_to_usize()) }
}

fn __net_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] {
    __net_count(unsafe { recv(stream.socket, buf.as_ptr(), __net_room(buf.len()), 0i32) })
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
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var len = 32i32
    __net_check(unsafe { getsockname(listener.socket, ptr_of(&raw).cast[u8](), ptr_of(&len)) })?
    Ok(SocketAddr.from_raw(raw))
}

fn __net_close(socket: usize) -> Result[(), IoError] {
    __net_check(unsafe { closesocket(socket) })
}

// ---- UDP and names ----

fn __net_bind(addr: SocketAddr) -> Result[UdpSocket, IoError] {
    let made = UdpSocket(socket: __net_socket_of(__net_family(addr), 2i32, 17i32)?, evented: false)
    // `SIO_UDP_CONNRESET` off: else a message to somebody who is not there would make the next wait for a message fail.
    var (off, n) = (0u32, 0u32)
    let null = Ptr[u8].null()
    __net_check(unsafe { WSAIoctl(made.socket, 0x9800_000Cu32, ptr_of(&off).cast[u8](), 4u32, null, 0u32, ptr_of(&n), null, null) })?
    var raw = addr.to_raw()
    __net_check(unsafe { bind(made.socket, ptr_of(&raw).cast[u8](), addr.raw_len()) })?
    Ok(made)
}

fn __net_send_to(socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError] {
    var raw = to.to_raw()
    __net_count(unsafe { sendto(socket.socket, data.as_ptr(), __net_len(data.len()), 0i32, ptr_of(&raw).cast[u8](), to.raw_len()) })
}

fn __net_receive_from(socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError] {
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var len = 32i32
    let n = unsafe { recvfrom(socket.socket, buf.as_ptr(), __net_len(buf.len()), 0i32, ptr_of(&raw).cast[u8](), ptr_of(&len)) }
    // 10040: the message was longer. What fits is there, as on other systems.
    if n < 0i32 && unsafe { WSAGetLastError() } != 10040i32 { return Err(__net_error()) }
    Ok((if n < 0i32 { buf.len() } else { n.wrapping_to_usize() }, SocketAddr.from_raw(raw)))
}

fn __net_name_of(socket: usize) -> Result[SocketAddr, IoError] {
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var len = 32i32
    __net_check(unsafe { getsockname(socket, ptr_of(&raw).cast[u8](), ptr_of(&len)) })?
    Ok(SocketAddr.from_raw(raw))
}

fn __net_set_receive_timeout(socket: UdpSocket, millis: u32) -> Result[(), IoError] {
    if millis != 0u32 { __atomic_store[usize](__sched_state() + 496usize, 1usize, 0i32) }
    var raw = millis
    __net_check(unsafe { setsockopt(socket.socket, 0xFFFFi32, 0x1006i32, ptr_of(&raw).cast[u8](), 4i32) })
}

fn __net_resolve(host: Str, port: u16) -> Result[List[SocketAddr], IoError] {
    let name = __wide(host)?
    // An `ADDRINFOW` that asks for TCP, so that each address comes once.
    var hints: Array[u64, 6] = [0u64, 1u64 | (6u64 << 32u64), 0u64, 0u64, 0u64, 0u64]
    var found = Ptr[u8].null()
    var code = unsafe { GetAddrInfoW(name.ptr, Ptr[u16].null(), ptr_of(&hints).cast[u8](), ptr_of(&found)) }
    if code == 10093i32 {
        __net_start()
        code = unsafe { GetAddrInfoW(name.ptr, Ptr[u16].null(), ptr_of(&hints).cast[u8](), ptr_of(&found)) }
    }
    // There is no such name, or it has no address.
    if code == 11001i32 || code == 11004i32 { return Err(IoError.NotFound) }
    if code != 0i32 { return Err(__net_error_of(code)) }
    var all = List[SocketAddr].new()
    var at = found
    while !at.is_null() {
        // Word 4 is the address, and 5 the next one. The order is that of the system (RFC 6724): first what it can most likely reach.
        all.push(SocketAddr.__from_system(__word(at.addr() + 32usize)).__with_port(port))
        at = Ptr[u8].from_addr(__word(at.addr() + 40usize))
    }
    unsafe { FreeAddrInfoW(found) }
    Ok(all)
}
