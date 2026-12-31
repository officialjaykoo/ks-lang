// The network for `EventedIo` on every system but Windows, whose waits leave the thread to other tasks. After
// Tokio and Go: a call is tried first, and only if it would block, the task waits until the port of the
// scheduler (`std/core/tasks_linux.ks`) says that the socket is ready, and tries again. So nothing is under
// way while a task waits: it can give up at once, after a timeout or if it is canceled.
//
// Each socket has a cell, which stays for the next socket with the same number. So an event that comes
// late finds it: at worst a task tries once more for nothing.
//  0  a lock      4  1 as soon as one side is closed or broken: reading never has to wait then
//  8  the tasks that wait to read, and 16 to write: a list of nodes in their frames
// 24  how often it became ready to read, and 32 to write
// 40  that number plus 1 when a read found less than it had room for: until the next event there is no more
// 48  after how many milliseconds a read gives up, and 56 a write, or 0
//
// A node: 0 the next one, 8 the task, 16 1 as soon as an event has taken it out of the list.

extern "C" fn fcntl(file: i32, what: i32, value: i32) -> i32

/// The cell of a socket, which exists for good once it was needed. 0 for one of more than 4 million.
fn __ready_cell(socket: usize) -> usize {
    if socket >= 4194304usize {
        return 0usize
    }
    let table = __ready_part(__sched_state() + 504usize, 32768usize)
    __ready_part(table + (socket >> 10u32) * 8usize, 65536usize) + (socket & 1023usize) * 64usize
}

/// The memory that the word at `at` leads to. The first who needs it makes it.
fn __ready_part(at: usize, bytes: usize) -> usize {
    let known = __atomic_load[usize](at, 1i32)
    if known != 0usize { known } else { __ready_part_new(at, bytes) }
}

@noinline
fn __ready_part_new(at: usize, bytes: usize) -> usize {
    let made = __lines_new(bytes)
    let swapped = __atomic_cmpxchg[usize](at, 0usize, made, 4i32, 1i32)
    // If another thread was faster, this one stays unused.
    if swapped.0 { made } else { swapped.1 }
}

/// Lets the port know a new socket.
fn __ready_join(socket: usize) -> Result[(), IoError] {
    let cell = __ready_cell(socket)
    if cell == 0usize {
        return Err(IoError.Failed)
    }
    __atomic_store[u32](cell + 4usize, 0u32, 0i32)
    __atomic_store[usize](cell + 40usize, 0usize, 0i32)
    __atomic_store[usize](cell + 48usize, 0usize, 0i32)
    __atomic_store[usize](cell + 56usize, 0usize, 0i32)
    if __port_watch(__word(__sched() + 24usize), socket, cell) == 0i32 { Ok(()) } else { Err(IoError.Failed) }
}

/// A socket of `BlockingIo` that the port may not know yet.
@cold
fn __ready_join_late(socket: usize) -> Result[(), IoError] {
    let cell = __ready_cell(socket)
    if cell == 0usize {
        return Err(IoError.Failed)
    }
    // `EEXIST`: this has happened before.
    let code = __port_watch(__word(__sched() + 24usize), socket, cell)
    if code == 0i32 || code == 17i32 { Ok(()) } else { Err(IoError.Failed) }
}

/// Something happened at a socket. Called by the worker that got the event.
fn __ready_event(cell: usize, reads: bool, writes: bool, closed: bool) {
    __spin_lock(cell)
    if closed {
        __atomic_store[u32](cell + 4usize, 1u32, 0i32)
    }
    if reads { __ready_call(cell, 8usize) }
    if writes { __ready_call(cell, 16usize) }
    __spin_unlock(cell)
}

/// Wakes all that wait at one side.
fn __ready_call(cell: usize, side: usize) {
    let count = cell + side + 16usize
    __atomic_store[usize](count, __word(count).wrapping_add(1usize), 2i32)
    var node = __word(cell + side)
    __set_word(cell + side, 0usize)
    while node != 0usize {
        let next = __word(node)
        let t = __word(node + 8usize)
        // Its frame may be gone right after this.
        __atomic_store[usize](node + 16usize, 1usize, 2i32)
        __task_wake(t)
        node = next
    }
}

/// Takes a node out of its list. False if an event was faster.
fn __ready_leave(cell: usize, side: usize, node: usize) -> bool {
    __spin_lock(cell)
    let waits = __word(node + 16usize) == 0usize
    if waits {
        var at = cell + side
        while __word(at) != node {
            at = __word(at)
        }
        __set_word(at, __word(node))
    }
    __spin_unlock(cell)
    waits
}

/// Waits for an event at one side after the `seen` that the caller knows of, but not beyond `when`, if that is
/// not 0.
fn __ready_wait(cell: usize, side: usize, seen: usize, when: usize) -> Result[(), IoError] {
    var node: Array[usize, 3] = [0usize, __task_current(), 0usize]
    let at = ptr_of(&node).addr()
    __spin_lock(cell)
    if __word(cell + side + 16usize) != seen {
        __spin_unlock(cell)
        return Ok(())
    }
    __set_word(at, __word(cell + side))
    __set_word(cell + side, at)
    __spin_unlock(cell)
    if when != 0usize {
        return __ready_wait_until(cell, side, at, when)
    }
    while __atomic_load[usize](at + 16usize, 1i32) == 0usize {
        if __cancels() && __canceled(__task_current()) {
            return if __ready_leave(cell, side, at) { Err(IoError.Canceled) } else { Ok(()) }
        }
        __task_park()
    }
    Ok(())
}

fn __ready_wait_until(cell: usize, side: usize, at: usize, when: usize) -> Result[(), IoError] {
    let s = __sched_state()
    var timer: Array[usize, 3] = [when, __task_current(), 0usize]
    let own = ptr_of(&timer).addr()
    var stops = false
    var late = false
    __timer_add(s, own)
    while __atomic_load[usize](at + 16usize, 1i32) == 0usize {
        if __cancels() && __canceled(__task_current()) {
            stops = true
            break
        }
        if __clock() >= when {
            late = true
            break
        }
        __task_park()
    }
    __timer_remove(s, own)
    if (stops || late) && __ready_leave(cell, side, at) {
        return Err(if stops { IoError.Canceled } else { IoError.TimedOut })
    }
    Ok(())
}

/// Notes the limit of a stream, whose cell has it at 48 or 56, so that no wait has to ask the system.
fn __ready_set_limit(socket: usize, at: usize, millis: u32) {
    let cell = __ready_cell(socket)
    if cell != 0usize {
        __atomic_store[usize](cell + at, millis.to_usize(), 0i32)
    }
}

/// When a call has to end that starts to wait now, or 0. The limit is in the cell at `at`; for a stream of
/// `BlockingIo` the system knows it as the option `limit`.
fn __ready_deadline(socket: usize, evented: bool, cell: usize, at: usize, limit: i32) -> usize {
    let millis = if evented {
        __atomic_load[usize](cell + at, 0i32)
    } else if __atomic_load[usize](__sched_state() + 496usize, 0i32) == 0usize {
        0usize
    } else { __net_limit(socket, limit) }
    if millis == 0usize { 0usize } else { __clock() + millis * 1000000usize }
}

/// An error if the task is canceled: then it begins nothing.
fn __evented_check() -> Result[(), IoError] {
    if __canceled_here() { Err(IoError.Canceled) } else { Ok(()) }
}

/// After a call that failed: true if it has to wait, false if it can start again.
fn __ready_must_wait() -> Result[bool, IoError] {
    let code = __io_errno()
    if __net_would_wait(code) { Ok(true) } else if code == 4i32 { Ok(false) } else { Err(__net_error_of(code)) }
}

fn __evented_read(stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] {
    if __cancels() { __evented_check()? }
    if !stream.evented { __ready_join_late(stream.socket)? }
    let cell = __ready_cell(stream.socket)
    var when = 0usize
    loop {
        let seen = __atomic_load[usize](cell + 24usize, 1i32)
        // The last read took all there was, so another one would find nothing.
        let is_empty = stream.evented && __atomic_load[usize](cell + 40usize, 0i32) == seen.wrapping_add(1usize) && __atomic_load[u32](cell + 4usize, 0i32) == 0u32
        if !is_empty {
            let n = unsafe { recv(stream.socket.wrapping_to_i32(), buf.as_ptr(), buf.len(), __net_receive_flags(true)) }
            if n >= 0isize {
                if n > 0isize && n.wrapping_to_usize() < buf.len() {
                    __atomic_store[usize](cell + 40usize, seen.wrapping_add(1usize), 0i32)
                }
                return Ok(n.wrapping_to_usize())
            }
            if !__ready_must_wait()? { continue }
        }
        if when == 0usize { when = __ready_deadline(stream.socket, stream.evented, cell, 48usize, __net_read_limit()) }
        __ready_wait(cell, 8usize, seen, when)?
    }
}

fn __evented_write(stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] {
    if __cancels() { __evented_check()? }
    if !stream.evented { __ready_join_late(stream.socket)? }
    let cell = __ready_cell(stream.socket)
    var when = 0usize
    loop {
        let seen = __atomic_load[usize](cell + 32usize, 1i32)
        let n = unsafe { send(stream.socket.wrapping_to_i32(), data.as_ptr(), data.len(), __net_send_flags(true)) }
        if n >= 0isize {
            return Ok(n.wrapping_to_usize())
        }
        if !__ready_must_wait()? { continue }
        if when == 0usize { when = __ready_deadline(stream.socket, stream.evented, cell, 56usize, __net_write_limit()) }
        __ready_wait(cell, 16usize, seen, when)?
    }
}

fn __evented_accept(listener: TcpListener) -> Result[TcpStream, IoError] {
    if __cancels() { __evented_check()? }
    if !listener.evented {
        __ready_join_late(listener.socket)?
        // `F_SETFL`: a listener has no other flags.
        let _ = unsafe { fcntl(listener.socket.wrapping_to_i32(), 4i32, __net_no_wait()) }
    }
    let cell = __ready_cell(listener.socket)
    loop {
        let seen = __atomic_load[usize](cell + 24usize, 1i32)
        let socket = __net_take(listener.socket, true)
        if socket >= 0i32 {
            let stream = TcpStream(socket: socket.wrapping_to_usize(), evented: true)
            __ready_join(stream.socket)?
            return Ok(stream)
        }
        if !__ready_must_wait()? { continue }
        __ready_wait(cell, 8usize, seen, 0usize)?
    }
}

/// `millis` is the limit, or 0.
fn __evented_connect(addr: SocketAddr, millis: u32) -> Result[TcpStream, IoError] {
    if __cancels() { __evented_check()? }
    let stream = TcpStream(socket: __net_socket(addr, true)?, evented: true)
    var raw = addr.to_raw()
    if unsafe { connect(stream.socket.wrapping_to_i32(), ptr_of(&raw).cast[u8](), addr.raw_len().wrapping_to_u32()) } != 0i32 {
        let code = __io_errno()
        // After a signal the system goes on with it too.
        if !__net_goes_on(code) && code != 4i32 {
            return Err(__net_error_of(code))
        }
    }
    // Not before `connect`: a socket without a connection counts as closed.
    __ready_join(stream.socket)?
    let cell = __ready_cell(stream.socket)
    let when = if millis == 0u32 { 0usize } else { __clock() + millis.to_usize() * 1000000usize }
    loop {
        let seen = __atomic_load[usize](cell + 32usize, 1i32)
        // An event can also be an old one, of a socket that had this number before.
        if __net_poll(stream.socket, 4usize, 0i32) { break }
        __ready_wait(cell, 16usize, seen, when)?
    }
    __net_connected(stream.socket)?
    Ok(stream)
}

fn __evented_listen(addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] {
    let listener = __net_listen_as(addr, backlog, true)?
    __ready_join(listener.socket)?
    Ok(listener)
}

// ---- UDP ----

fn __evented_bind(addr: SocketAddr) -> Result[UdpSocket, IoError] {
    let made = __net_bind_as(addr, true)?
    __ready_join(made.socket)?
    Ok(made)
}

fn __evented_send_to(socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError] {
    if __cancels() { __evented_check()? }
    if !socket.evented { __ready_join_late(socket.socket)? }
    let cell = __ready_cell(socket.socket)
    var raw = to.to_raw()
    loop {
        let seen = __atomic_load[usize](cell + 32usize, 1i32)
        let n = unsafe { sendto(socket.socket.wrapping_to_i32(), data.as_ptr(), data.len(), __net_send_flags(true), ptr_of(&raw).cast[u8](), to.raw_len().wrapping_to_u32()) }
        if n >= 0isize { return Ok(n.wrapping_to_usize()) }
        if !__ready_must_wait()? { continue }
        __ready_wait(cell, 16usize, seen, 0usize)?
    }
}

fn __evented_receive_from(socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError] {
    if __cancels() { __evented_check()? }
    if !socket.evented { __ready_join_late(socket.socket)? }
    let cell = __ready_cell(socket.socket)
    var raw: Array[u64, 4] = [0u64, 0u64, 0u64, 0u64]
    var when = 0usize
    loop {
        let seen = __atomic_load[usize](cell + 24usize, 1i32)
        var len = 32u32
        let n = unsafe { recvfrom(socket.socket.wrapping_to_i32(), buf.as_ptr(), buf.len(), __net_receive_flags(true), ptr_of(&raw).cast[u8](), ptr_of(&len)) }
        if n >= 0isize { return Ok((n.wrapping_to_usize(), SocketAddr.from_raw(raw))) }
        if !__ready_must_wait()? { continue }
        if when == 0usize { when = __ready_deadline(socket.socket, socket.evented, cell, 48usize, __net_read_limit()) }
        __ready_wait(cell, 8usize, seen, when)?
    }
}
