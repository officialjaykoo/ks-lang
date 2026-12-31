// The blocking socket calls of `BlockingIo` on every system but Windows. `net_linux.ks` has the numbers.
//
// A socket of an evented `Io` never blocks. Here that means: wait with `poll`, and call again.

extern "C" fn bind(socket: i32, addr: *u8, addr_len: u32) -> i32
extern "C" fn listen(socket: i32, backlog: i32) -> i32
extern "C" fn connect(socket: i32, addr: *u8, addr_len: u32) -> i32
extern "C" fn recv(socket: i32, buf: *u8, len: usize, flags: i32) -> isize
extern "C" fn send(socket: i32, buf: *u8, len: usize, flags: i32) -> isize
extern "C" fn setsockopt(socket: i32, level: i32, name: i32, val: *u8, len: u32) -> i32
extern "C" fn getsockopt(socket: i32, level: i32, name: i32, val: *u8, len: *u32) -> i32
extern "C" fn shutdown(socket: i32, how: i32) -> i32
extern "C" fn getsockname(socket: i32, addr: *u8, addr_len: *u32) -> i32
extern "C" fn close(file: i32) -> i32
extern "C" fn poll(files: *u8, count: u64, millis: i32) -> i32

/// What went wrong in the last call of this thread.
@cold
fn __net_error() -> IoError { __net_error_of(__io_errno()) }

fn __net_check(status: i32) -> Result[(), IoError] {
    if status == 0i32 { Ok(()) } else { Err(__net_error()) }
}

fn __net_family(addr: SocketAddr) -> i32 { if addr.is_v6 { __net_family_v6().wrapping_to_i32() } else { 2i32 } }

fn __net_socket(addr: SocketAddr, evented: bool) -> Result[usize, IoError] {
    let socket = __net_open(__net_family(addr), evented)
    if socket < 0i32 { Err(__net_error()) } else { Ok(socket.wrapping_to_usize()) }
}

/// Waits up to `millis` until a socket has something to read (1) or room (4). -1: without a limit. False at the end.
fn __net_poll(socket: usize, what: usize, millis: i32) -> bool {
    var file = socket | (what << 32u32)
    loop {
        let n = unsafe { poll(ptr_of(&file).cast[u8](), 1u64, millis) }
        if n >= 0i32 || __io_errno() != 4i32 {
            return n != 0i32
        }
    }
}

/// How many milliseconds a stream has for a call, or 0 without a limit.
fn __net_limit(socket: usize, name: i32) -> usize {
    var time: Array[i64, 2] = [0i64, 0i64]
    var len = 16u32
    let _ = unsafe { getsockopt(socket.wrapping_to_i32(), __net_level(), name, ptr_of(&time).cast[u8](), ptr_of(&len)) }
    (time[0].wrapping_mul(1000i64) + (time[1] + 999i64) / 1000i64).wrapping_to_usize()
}

/// After a call that failed: nothing if it can start again.
@cold
fn __net_again(socket: usize, evented: bool, what: usize, limit: i32) -> Result[(), IoError] {
    let code = __io_errno()
    if code == 4i32 {
        return Ok(())
    }
    if !evented || !__net_would_wait(code) {
        return Err(__net_error_of(code))
    }
    let millis = if limit == 0i32 { 0usize } else { __net_limit(socket, limit) }
    if __net_poll(socket, what, if millis == 0usize { -1i32 } else { millis.wrapping_to_i32() }) { Ok(()) } else { Err(IoError.TimedOut) }
}

/// What came of a `connect` that went on without this thread.
fn __net_connected(socket: usize) -> Result[(), IoError] {
    var code = 0i32
    var len = 4u32
    __net_check(unsafe { getsockopt(socket.wrapping_to_i32(), __net_level(), __net_last(), ptr_of(&code).cast[u8](), ptr_of(&len)) })?
    if code == 0i32 { Ok(()) } else { Err(__net_error_of(code)) }
}

fn __net_listen_as(addr: SocketAddr, backlog: u32, evented: bool) -> Result[TcpListener, IoError] {
    let listener = TcpListener(socket: __net_socket(addr, evented)?, evented: evented)
    // Without it a server cannot start again for a minute. Two programs still cannot share a port.
    var on = 1u32
    __net_check(unsafe { setsockopt(listener.socket.wrapping_to_i32(), __net_level(), __net_reuse(), ptr_of(&on).cast[u8](), 4u32) })?
    var raw = addr.to_raw()
    __net_check(unsafe { bind(listener.socket.wrapping_to_i32(), ptr_of(&raw).cast[u8](), addr.raw_len().wrapping_to_u32()) })?
    __net_check(unsafe { listen(listener.socket.wrapping_to_i32(), backlog.wrapping_to_i32()) })?
    Ok(listener)
}

fn __net_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { __net_listen_as(addr, backlog, false) }

fn __net_accept(listener: TcpListener) -> Result[TcpStream, IoError] {
    loop {
        let socket = __net_take(listener.socket, false)
        if socket >= 0i32 {
            return Ok(TcpStream(socket: socket.wrapping_to_usize(), evented: false))
        }
        // An evented `Io` may have used it before, so that it does not block any more.
        __net_again(listener.socket, true, 1usize, 0i32)?
    }
}

fn __net_connect(addr: SocketAddr) -> Result[TcpStream, IoError] {
    let stream = TcpStream(socket: __net_socket(addr, false)?, evented: false)
    var raw = addr.to_raw()
    if unsafe { connect(stream.socket.wrapping_to_i32(), ptr_of(&raw).cast[u8](), addr.raw_len().wrapping_to_u32()) } != 0i32 {
        let code = __io_errno()
        if code != 4i32 {
            return Err(__net_error_of(code))
        }
        // After a signal the system goes on with it.
        let _ = __net_poll(stream.socket, 4usize, -1i32)
        __net_connected(stream.socket)?
    }
    Ok(stream)
}

/// With a limit, or without one if `millis` is 0.
fn __net_connect_within(addr: SocketAddr, millis: u32) -> Result[TcpStream, IoError] {
    if millis == 0u32 { return __net_connect(addr) }
    // It does not block at first, so that the wait is one of `poll`.
    let stream = TcpStream(socket: __net_socket(addr, true)?, evented: false)
    var raw = addr.to_raw()
    if unsafe { connect(stream.socket.wrapping_to_i32(), ptr_of(&raw).cast[u8](), addr.raw_len().wrapping_to_u32()) } != 0i32 {
        let code = __io_errno()
        if !__net_goes_on(code) && code != 4i32 { return Err(__net_error_of(code)) }
        if !__net_poll(stream.socket, 4usize, millis.wrapping_to_i32()) { return Err(IoError.TimedOut) }
        __net_connected(stream.socket)?
    }
    // `F_SETFL`: a new socket has no other flags.
    __net_check(unsafe { fcntl(stream.socket.wrapping_to_i32(), 4i32, 0i32) })?
    Ok(stream)
}

/// Whether a read would have to wait: nothing is there, not even an end or an error.
fn __net_is_idle(socket: usize) -> bool { !__net_poll(socket, 1usize, 0i32) }

fn __net_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] {
    loop {
        let n = unsafe { recv(stream.socket.wrapping_to_i32(), buf.as_ptr(), buf.len(), 0i32) }
        if n >= 0isize {
            return Ok(n.wrapping_to_usize())
        }
        __net_again(stream.socket, stream.evented, 1usize, __net_read_limit())?
    }
}

fn __net_write(stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] {
    loop {
        let n = unsafe { send(stream.socket.wrapping_to_i32(), data.as_ptr(), data.len(), __net_send_flags(false)) }
        if n >= 0isize {
            return Ok(n.wrapping_to_usize())
        }
        __net_again(stream.socket, stream.evented, 4usize, __net_write_limit())?
    }
}

fn __net_set_nodelay(stream: TcpStream, on: bool) -> Result[(), IoError] {
    var raw = if on { 1u32 } else { 0u32 }
    __net_check(unsafe { setsockopt(stream.socket.wrapping_to_i32(), 6i32, 1i32, ptr_of(&raw).cast[u8](), 4u32) })
}

/// The system keeps the limit, but only for calls that block. `EventedIo` looks in the cell of the stream, at
/// `at`, or asks the system for a stream of `BlockingIo` once this has noted that there is a limit. That does
/// not start the scheduler.
fn __net_set_timeout(socket: usize, evented: bool, name: i32, at: usize, millis: u32) -> Result[(), IoError] {
    if evented {
        __ready_set_limit(socket, at, millis)
    } else if millis != 0u32 {
        __atomic_store[usize](__sched_state() + 496usize, 1usize, 0i32)
    }
    var time: Array[i64, 2] = [(millis / 1000u32).to_i64(), (millis % 1000u32).to_i64() * 1000i64]
    __net_check(unsafe { setsockopt(socket.wrapping_to_i32(), __net_level(), name, ptr_of(&time).cast[u8](), 16u32) })
}

fn __net_set_read_timeout(stream: TcpStream, millis: u32) -> Result[(), IoError] {
    __net_set_timeout(stream.socket, stream.evented, __net_read_limit(), 48usize, millis)
}

fn __net_set_write_timeout(stream: TcpStream, millis: u32) -> Result[(), IoError] {
    __net_set_timeout(stream.socket, stream.evented, __net_write_limit(), 56usize, millis)
}

fn __net_shutdown_write(stream: TcpStream) -> Result[(), IoError] {
    __net_check(unsafe { shutdown(stream.socket.wrapping_to_i32(), 1i32) })
}

fn __net_local_addr(listener: TcpListener) -> Result[SocketAddr, IoError] {
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var len = 32u32
    __net_check(unsafe { getsockname(listener.socket.wrapping_to_i32(), ptr_of(&raw).cast[u8](), ptr_of(&len)) })?
    Ok(SocketAddr.from_raw(raw))
}

fn __net_close(socket: usize) -> Result[(), IoError] {
    __net_check(unsafe { close(socket.wrapping_to_i32()) })
}

// ---- UDP and names ----

extern "C" fn recvfrom(socket: i32, buf: *u8, len: usize, flags: i32, from: *u8, from_len: *u32) -> isize
extern "C" fn sendto(socket: i32, buf: *u8, len: usize, flags: i32, to: *u8, to_len: u32) -> isize
extern "C" fn getaddrinfo(name: *u8, service: *u8, hints: *u8, found: **u8) -> i32
extern "C" fn freeaddrinfo(found: *u8)

fn __net_bind(addr: SocketAddr) -> Result[UdpSocket, IoError] { __net_bind_as(addr, false) }

fn __net_bind_as(addr: SocketAddr, evented: bool) -> Result[UdpSocket, IoError] {
    let socket = __net_open_udp(__net_family(addr), evented)
    if socket < 0i32 { return Err(__net_error()) }
    let made = UdpSocket(socket: socket.wrapping_to_usize(), evented: evented)
    var raw = addr.to_raw()
    __net_check(unsafe { bind(socket, ptr_of(&raw).cast[u8](), addr.raw_len().wrapping_to_u32()) })?
    Ok(made)
}

fn __net_send_to(socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError] {
    var raw = to.to_raw()
    loop {
        let n = unsafe { sendto(socket.socket.wrapping_to_i32(), data.as_ptr(), data.len(), __net_send_flags(false), ptr_of(&raw).cast[u8](), to.raw_len().wrapping_to_u32()) }
        if n >= 0isize { return Ok(n.wrapping_to_usize()) }
        __net_again(socket.socket, socket.evented, 4usize, 0i32)?
    }
}

fn __net_receive_from(socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError] {
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    loop {
        var len = 32u32
        let n = unsafe { recvfrom(socket.socket.wrapping_to_i32(), buf.as_ptr(), buf.len(), 0i32, ptr_of(&raw).cast[u8](), ptr_of(&len)) }
        if n >= 0isize { return Ok((n.wrapping_to_usize(), SocketAddr.from_raw(raw))) }
        __net_again(socket.socket, socket.evented, 1usize, __net_read_limit())?
    }
}

fn __net_name_of(socket: usize) -> Result[SocketAddr, IoError] {
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var len = 32u32
    __net_check(unsafe { getsockname(socket.wrapping_to_i32(), ptr_of(&raw).cast[u8](), ptr_of(&len)) })?
    Ok(SocketAddr.from_raw(raw))
}

fn __net_set_receive_timeout(socket: UdpSocket, millis: u32) -> Result[(), IoError] {
    __net_set_timeout(socket.socket, socket.evented, __net_read_limit(), 48usize, millis)
}

fn __net_resolve(host: Str, port: u16) -> Result[List[SocketAddr], IoError] {
    let name = __path_c(host)?
    // An `addrinfo` that asks for TCP, so that each address comes once.
    var hints: Array[u64, 6] = [0u64, 1u64 | (6u64 << 32u64), 0u64, 0u64, 0u64, 0u64]
    var found = Ptr[u8].null()
    let code = unsafe { getaddrinfo(name.as_ptr(), Ptr[u8].null(), ptr_of(&hints).cast[u8](), ptr_of(&found)) }
    // `EAI_NONAME` and `EAI_NODATA`.
    if code == -2i32 || code == -5i32 { return Err(IoError.NotFound) }
    if code != 0i32 { return Err(IoError.Failed) }
    var all = List[SocketAddr].new()
    var at = found
    while !at.is_null() {
        // Word 3 is the address, and 5 the next one. The order is that of the system (RFC 6724): first what it can most likely reach.
        all.push(SocketAddr.__from_system(__word(at.addr() + 24usize)).__with_port(port))
        at = Ptr[u8].from_addr(__word(at.addr() + 40usize))
    }
    unsafe { freeaddrinfo(found) }
    Ok(all)
}
