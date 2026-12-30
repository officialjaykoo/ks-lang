// The numbers of macOS for `net_posix.ks` and `std/io/ready_posix.ks`.

extern "C" fn socket(family: i32, kind: i32, protocol: i32) -> i32
extern "C" fn accept(socket: i32, addr: *u8, addr_len: *u32) -> i32

fn __net_error_of(code: i32) -> IoError {
    match code {
        1 => IoError.PermissionDenied,
        13 => IoError.PermissionDenied,
        // `EAGAIN` of a call that has a limit.
        35 => IoError.TimedOut,
        32 => IoError.ConnectionReset,
        48 => IoError.AddrInUse,
        52 => IoError.ConnectionReset,
        53 => IoError.ConnectionReset,
        54 => IoError.ConnectionReset,
        60 => IoError.TimedOut,
        61 => IoError.ConnectionRefused,
        _ => IoError.Failed,
    }
}

/// `EAGAIN`: the call would have to wait.
fn __net_would_wait(code: i32) -> bool { code == 35i32 }

/// `EINPROGRESS`: the system goes on with a `connect`.
fn __net_goes_on(code: i32) -> bool { code == 36i32 }

/// The first 16 bits of a `sockaddr_in`: its size, and `AF_INET`.
fn __net_family() -> u64 { 0x210u64 }

/// Sets whether a socket of this program waits. Child processes do not inherit it, but one that starts at the same
/// time in another thread can: macOS has no call that does all of it at once.
fn __net_set_up(socket: i32, waits: bool) -> i32 {
    if socket >= 0i32 {
        // `F_SETFD` with `FD_CLOEXEC`, and `F_SETFL`.
        let _ = unsafe { fcntl(socket, 2i32, 1i32) }
        let _ = unsafe { fcntl(socket, 4i32, if waits { 0i32 } else { __net_no_wait() }) }
    }
    socket
}

fn __net_open(evented: bool) -> i32 { __net_set_up(unsafe { socket(2i32, 1i32, 6i32) }, !evented) }

/// The new socket would wait or not like the listener does.
fn __net_take(listener: usize, evented: bool) -> i32 {
    __net_set_up(unsafe { accept(listener.wrapping_to_i32(), Ptr[u8].null(), Ptr[u32].null()) }, !evented)
}

/// `O_NONBLOCK`.
fn __net_no_wait() -> i32 { 4i32 }

/// Lets no call wait at a stream of `BlockingIo` that `EventedIo` uses: `send` does not know `MSG_DONTWAIT` here.
fn __net_share(socket: usize) { let _ = unsafe { fcntl(socket.wrapping_to_i32(), 4i32, __net_no_wait()) } }

/// Whether `__net_share` has been there: `F_GETFL`.
fn __net_is_shared(socket: usize) -> bool { unsafe { fcntl(socket.wrapping_to_i32(), 3i32, 0i32) } & __net_no_wait() != 0i32 }

/// `MSG_NOSIGNAL`, which macOS has since 14.4.
fn __net_send_flags(evented: bool) -> i32 { 0x80000i32 }

fn __net_receive_flags(evented: bool) -> i32 { 0i32 }

// `SOL_SOCKET`, `SO_REUSEADDR`, `SO_ERROR`, `SO_RCVTIMEO` and `SO_SNDTIMEO`.

fn __net_level() -> i32 { 0xFFFFi32 }

fn __net_reuse() -> i32 { 4i32 }

fn __net_last() -> i32 { 0x1007i32 }

fn __net_read_limit() -> i32 { 0x1006i32 }

fn __net_write_limit() -> i32 { 0x1005i32 }
