// The numbers of Linux for `net_posix.ks` and `std/io/ready_posix.ks`.

extern "C" fn socket(family: i32, kind: i32, protocol: i32) -> i32
extern "C" fn accept4(socket: i32, addr: *u8, addr_len: *u32, flags: i32) -> i32

fn __net_error_of(code: i32) -> IoError {
    match code {
        1 => IoError.PermissionDenied,
        13 => IoError.PermissionDenied,
        // `EAGAIN` of a call that has a limit.
        11 => IoError.TimedOut,
        32 => IoError.ConnectionReset,
        98 => IoError.AddrInUse,
        102 => IoError.ConnectionReset,
        103 => IoError.ConnectionReset,
        104 => IoError.ConnectionReset,
        110 => IoError.TimedOut,
        111 => IoError.ConnectionRefused,
        _ => IoError.Failed,
    }
}

/// `EAGAIN`: the call would have to wait.
fn __net_would_wait(code: i32) -> bool { code == 11i32 }

/// `EINPROGRESS`: the system goes on with a `connect`.
fn __net_goes_on(code: i32) -> bool { code == 115i32 }

/// The first 16 bits of a `sockaddr_in`: `AF_INET`.
fn __net_family() -> u64 { 2u64 }

/// `SOCK_CLOEXEC`, and `SOCK_NONBLOCK` for `evented`.
fn __net_kind(evented: bool) -> i32 { if evented { 0x80800i32 } else { 0x80000i32 } }

/// A new socket. Child processes do not inherit it.
fn __net_open(evented: bool) -> i32 { unsafe { socket(2i32, 1i32 + __net_kind(evented), 6i32) } }

fn __net_take(listener: usize, evented: bool) -> i32 {
    unsafe { accept4(listener.wrapping_to_i32(), Ptr[u8].null(), Ptr[u32].null(), __net_kind(evented)) }
}

/// `O_NONBLOCK`.
fn __net_no_wait() -> i32 { 0x800i32 }

/// Nothing: each call says by itself that it does not wait.
fn __net_share(socket: usize) {}

fn __net_is_shared(socket: usize) -> bool { false }

/// `MSG_NOSIGNAL`, and `MSG_DONTWAIT`.
fn __net_send_flags(evented: bool) -> i32 { if evented { 0x4040i32 } else { 0x4000i32 } }

fn __net_receive_flags(evented: bool) -> i32 { if evented { 0x40i32 } else { 0i32 } }

// `SOL_SOCKET`, `SO_REUSEADDR`, `SO_ERROR`, `SO_RCVTIMEO` and `SO_SNDTIMEO`.

fn __net_level() -> i32 { 1i32 }

fn __net_reuse() -> i32 { 2i32 }

fn __net_last() -> i32 { 4i32 }

fn __net_read_limit() -> i32 { 20i32 }

fn __net_write_limit() -> i32 { 21i32 }
