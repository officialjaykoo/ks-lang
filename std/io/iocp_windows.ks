// The network for `EventedIo`, whose waits leave the thread to other tasks. The system tells the
// completion port of the scheduler (`std/core/tasks.ks`) when an operation is done.
//
// Each operation lies in the frame of the task that waits for it, together with the buffer for as long
// as the call borrows it. So a wait must not end before the system is done with both, not even after a
// timeout or if the task is canceled: that only asks the system to stop. If the operation was faster, its
// result counts.

extern "C" fn SetFileCompletionNotificationModes(file: usize, flags: u8) -> i32
extern "C" fn CancelIoEx(file: usize, op: *u8) -> i32
extern "C" fn WSARecv(socket: usize, bufs: *u8, count: u32, n: *u32, flags: *u32, op: *u8, done: *u8) -> i32
extern "C" fn WSASend(socket: usize, bufs: *u8, count: u32, n: *u32, flags: u32, op: *u8, done: *u8) -> i32
extern "C" fn WSASendTo(socket: usize, bufs: *u8, count: u32, n: *u32, flags: u32, to: *u8, to_len: i32, op: *u8, done: *u8) -> i32
extern "C" fn WSARecvFrom(socket: usize, bufs: *u8, count: u32, n: *u32, flags: *u32, from: *u8, from_len: *i32, op: *u8, done: *u8) -> i32
extern "C" fn WSAGetOverlappedResult(socket: usize, op: *u8, n: *u32, wait: i32, flags: *u32) -> i32
extern "C" fn WSAIoctl(socket: usize, code: u32, in_buf: *u8, in_len: u32, out: *u8, out_len: u32, n: *u32, op: *u8, done: *u8) -> i32
extern "C" fn getsockopt(socket: usize, level: i32, name: i32, val: *u8, len: *i32) -> i32

/// Lets the port know the socket. What is done at once does not go through the port.
fn __iocp_join(socket: usize) -> Result[(), IoError] {
    let port = __word(__sched() + 24usize)
    let joined = !unsafe { CreateIoCompletionPort(__at(socket), __at(port), 0usize, 0u32) }.is_null()
    if joined && unsafe { SetFileCompletionNotificationModes(socket, 3u8) } != 0i32 { Ok(()) } else { Err(IoError.Failed) }
}

/// A socket of `BlockingIo` that the port may not know yet.
@cold
fn __iocp_join_late(socket: usize) {
    // It fails if this has happened before.
    let _ = unsafe { CreateIoCompletionPort(__at(socket), __at(__word(__sched() + 24usize)), 0usize, 0u32) }
    if unsafe { SetFileCompletionNotificationModes(socket, 3u8) } == 0i32 {
        __abort("the completion port for tasks failed")
    }
}

/// Waits until the system is done with `op`, and returns how many bytes it moved. `limit` is the socket
/// option that says how long that may take, or 0.
fn __iocp_wait(socket: usize, op: usize, status: i32, limit: i32) -> Result[usize, IoError] {
    if status != 0i32 {
        let code = unsafe { WSAGetLastError() }
        if code != 997i32 {
            return Err(__net_error_of(code))
        }
        var millis = 0u32
        if limit != 0i32 && __atomic_load[usize](__sched_state() + 496usize, 0i32) != 0usize {
            var len = 4i32
            let _ = unsafe { getsockopt(socket, 0xFFFFi32, limit, ptr_of(&millis).cast[u8](), ptr_of(&len)) }
        }
        return __iocp_wait_millis(socket, op, millis)
    }
    __iocp_result(socket, op)
}

/// Waits for `op`, which is under way, for up to `millis`, or without a limit if that is 0.
fn __iocp_wait_millis(socket: usize, op: usize, millis: u32) -> Result[usize, IoError] {
    if millis != 0u32 {
        __iocp_wait_until(__sched_state(), socket, op, __clock() + millis.to_usize() * 1000000usize)
    }
    while __atomic_load[u32](op + 48usize, 1i32) == 0u32 {
        if __cancels() && __canceled(__task_current()) {
            return __iocp_stop(socket, op)
        }
        __task_park()
    }
    __iocp_result(socket, op)
}

/// The system is done with `op`.
fn __iocp_result(socket: usize, op: usize) -> Result[usize, IoError] {
    if __word(op) == 0usize {
        return Ok(__word(op + 8usize))
    }
    var n = 0u32
    var flags = 0u32
    if unsafe { WSAGetOverlappedResult(socket, __at(op), ptr_of(&n), 0i32, ptr_of(&flags)) } == 0i32 {
        return Err(__net_error())
    }
    Ok(n.to_usize())
}

/// Asks the system to give up `op`, and waits until it has. It may be faster with the result.
fn __iocp_stop(socket: usize, op: usize) -> Result[usize, IoError] {
    let _ = unsafe { CancelIoEx(socket, __at(op)) }
    while __atomic_load[u32](op + 48usize, 1i32) == 0u32 { __task_park() }
    match __iocp_result(socket, op) {
        // What the system says of an operation that was given up.
        Err(IoError.TimedOut) => Err(IoError.Canceled),
        r => r,
    }
}

/// Waits for `op`, but asks the system to give up at `when`.
fn __iocp_wait_until(s: usize, socket: usize, op: usize, when: usize) {
    var node: Array[usize, 3] = [when, __task_current(), 0usize]
    let at = ptr_of(&node).addr()
    __timer_add(s, at)
    while __atomic_load[u32](op + 48usize, 1i32) == 0u32 {
        if __clock() >= when {
            // If it is done already, that has no effect.
            let _ = unsafe { CancelIoEx(socket, __at(op)) }
            break
        }
        if __cancels() && __canceled(__word(op + 32usize)) {
            break
        }
        __task_park()
    }
    __timer_remove(s, at)
}

/// An error if the task is canceled: then it begins nothing.
fn __evented_check() -> Result[(), IoError] {
    if __canceled_here() { Err(IoError.Canceled) } else { Ok(()) }
}

fn __iocp_op(t: usize) -> Array[usize, 7] {
    [0usize, 0usize, 0usize, 0usize, t, 0usize, 0usize]
}

fn __evented_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] {
    if __cancels() { __evented_check()? }
    if !stream.evented {
        __iocp_join_late(stream.socket)
    }
    var op = __iocp_op(__task_current())
    var part: Array[usize, 2] = [__net_room(buf.len()).wrapping_to_usize(), buf.as_ptr().addr()]
    var flags = 0u32
    let at = ptr_of(&op).addr()
    let status = unsafe { WSARecv(stream.socket, ptr_of(&part).cast[u8](), 1u32, Ptr[u32].null(), ptr_of(&flags), __at(at), Ptr[u8].null()) }
    __iocp_wait(stream.socket, at, status, 0x1006i32)
}

fn __evented_write(stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] {
    if __cancels() { __evented_check()? }
    if !stream.evented {
        __iocp_join_late(stream.socket)
    }
    var op = __iocp_op(__task_current())
    var part: Array[usize, 2] = [__net_len(data.len()).wrapping_to_usize(), data.as_ptr().addr()]
    let at = ptr_of(&op).addr()
    let status = unsafe { WSASend(stream.socket, ptr_of(&part).cast[u8](), 1u32, Ptr[u32].null(), 0u32, __at(at), Ptr[u8].null()) }
    __iocp_wait(stream.socket, at, status, 0x1005i32)
}

/// The address of a call that Winsock only tells for a socket. `slot` keeps it.
fn __iocp_call(slot: usize, socket: usize, id: Array[u64, 2]) -> Result[usize, IoError] {
    let known = __atomic_load[usize](slot, 0i32)
    if known != 0usize {
        return Ok(known)
    }
    var guid = id
    var found = 0usize
    var n = 0u32
    __net_check(unsafe {
        WSAIoctl(socket, 0xC8000006u32, ptr_of(&guid).cast[u8](), 16u32, ptr_of(&found).cast[u8](), 8u32, ptr_of(&n), Ptr[u8].null(), Ptr[u8].null())
    })?
    __atomic_store[usize](slot, found, 0i32)
    Ok(found)
}

/// Tells the socket what it belongs to now, without which `shutdown` and others fail.
fn __iocp_update(socket: usize, name: i32, other: usize) -> Result[(), IoError] {
    var val = other
    let len = if other == 0usize { 0i32 } else { 8i32 }
    __net_check(unsafe { setsockopt(socket, 0xFFFFi32, name, ptr_of(&val).cast[u8](), len) })
}

fn __evented_accept(listener: TcpListener) -> Result[TcpStream, IoError] {
    if __cancels() { __evented_check()? }
    if !listener.evented {
        __iocp_join_late(listener.socket)
    }
    // The new socket has to be of the same kind.
    let stream = TcpStream(socket: __net_socket(__net_name_of(listener.socket)?)?, evented: true)
    let call = __iocp_call(__sched_state() + 504usize, listener.socket, [0x11CF_CBAC_B536_7DF1u64, 0x92A1_485F_8000_CA95u64])?
    __iocp_join(stream.socket)?
    // Both addresses, which nobody reads, with 16 bytes more each.
    var addrs: Array[u64, 12] = Array.filled(0u64)
    var op = __iocp_op(__task_current())
    var n = 0u32
    let at = ptr_of(&op).addr()
    let ok = __call_c(call, listener.socket, stream.socket, ptr_of(&addrs).addr(), 0usize, 48usize, 48usize, ptr_of(&n).addr(), at)
    let _ = __iocp_wait(listener.socket, at, if ok == 0i32 { 1i32 } else { 0i32 }, 0i32)?
    __iocp_update(stream.socket, 0x700Bi32, listener.socket)?
    Ok(stream)
}

/// `millis` is the limit, or 0.
fn __evented_connect(addr: SocketAddr, millis: u32) -> Result[TcpStream, IoError] {
    if __cancels() { __evented_check()? }
    let stream = TcpStream(socket: __net_socket(addr)?, evented: true)
    let call = __iocp_call(__sched_state() + 512usize, stream.socket, [0x4660_DDF3_25A2_07B9u64, 0x3E06_748C_E576_E98Eu64])?
    __iocp_join(stream.socket)?
    // `ConnectEx` wants a socket with an address of its own: any.
    var own: Array[u64, 4] = [if addr.is_v6 { __net_family_v6() } else { 2u64 }, 0u64, 0u64, 0u64]
    __net_check(unsafe { bind(stream.socket, ptr_of(&own).cast[u8](), addr.raw_len()) })?
    var raw = addr.to_raw()
    var op = __iocp_op(__task_current())
    let at = ptr_of(&op).addr()
    let ok = __call_c(call, stream.socket, ptr_of(&raw).addr(), addr.raw_len().wrapping_to_usize(), 0usize, 0usize, 0usize, at, 0usize)
    if ok == 0i32 {
        let code = unsafe { WSAGetLastError() }
        if code != 997i32 { return Err(__net_error_of(code)) }
        let _ = __iocp_wait_millis(stream.socket, at, millis)?
    }
    __iocp_update(stream.socket, 0x7010i32, 0usize)?
    Ok(stream)
}

fn __evented_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] {
    var listener = __net_listen(addr, backlog)?
    __iocp_join(listener.socket)?
    listener.evented = true
    Ok(listener)
}

// ---- UDP ----

fn __evented_bind(addr: SocketAddr) -> Result[UdpSocket, IoError] {
    var made = __net_bind(addr)?
    __iocp_join(made.socket)?
    made.evented = true
    Ok(made)
}

fn __evented_send_to(socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError] {
    if __cancels() { __evented_check()? }
    if !socket.evented { __iocp_join_late(socket.socket) }
    var raw = to.to_raw()
    var op = __iocp_op(__task_current())
    var part: Array[usize, 2] = [__net_len(data.len()).wrapping_to_usize(), data.as_ptr().addr()]
    let (at, null) = (ptr_of(&op).addr(), Ptr[u8].null())
    let status = unsafe { WSASendTo(socket.socket, ptr_of(&part).cast[u8](), 1u32, Ptr[u32].null(), 0u32, ptr_of(&raw).cast[u8](), to.raw_len(), __at(at), null) }
    __iocp_wait(socket.socket, at, status, 0x1005i32)
}

fn __evented_receive_from(socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError] {
    if __cancels() { __evented_check()? }
    if !socket.evented { __iocp_join_late(socket.socket) }
    // The system writes the address and its length when the message comes.
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var len = 32i32
    var op = __iocp_op(__task_current())
    var part: Array[usize, 2] = [__net_len(buf.len()).wrapping_to_usize(), buf.as_ptr().addr()]
    var flags = 0u32
    let (at, null) = (ptr_of(&op).addr(), Ptr[u8].null())
    let status = unsafe { WSARecvFrom(socket.socket, ptr_of(&part).cast[u8](), 1u32, Ptr[u32].null(), ptr_of(&flags), ptr_of(&raw).cast[u8](), ptr_of(&len), __at(at), null) }
    // A message that is longer than `buf`: at once, or as the result of the wait (`STATUS_BUFFER_OVERFLOW`).
    if status != 0i32 && unsafe { WSAGetLastError() } == 10040i32 { return Ok((buf.len(), SocketAddr.from_raw(raw))) }
    let got = __iocp_wait(socket.socket, at, status, 0x1006i32)
    if __word(at) & 0xFFFF_FFFFusize == 0x8000_0005usize { return Ok((buf.len(), SocketAddr.from_raw(raw))) }
    Ok((got?, SocketAddr.from_raw(raw)))
}
