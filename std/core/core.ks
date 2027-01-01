@lang(Add) pub trait Add {
    fn add(self, rhs: Self) -> Self
}

@lang(Sub) pub trait Sub {
    fn sub(self, rhs: Self) -> Self
}

@lang(Mul) pub trait Mul {
    fn mul(self, rhs: Self) -> Self
}

@lang(Div) pub trait Div {
    fn div(self, rhs: Self) -> Self
}

@lang(Rem) pub trait Rem {
    fn rem(self, rhs: Self) -> Self
}

@lang(Neg) pub trait Neg {
    fn neg(self) -> Self
}

@lang(BitAnd) pub trait BitAnd {
    fn bitand(self, rhs: Self) -> Self
}

@lang(BitOr) pub trait BitOr {
    fn bitor(self, rhs: Self) -> Self
}

@lang(BitXor) pub trait BitXor {
    fn bitxor(self, rhs: Self) -> Self
}

@lang(Shl) pub trait Shl {
    fn shl(self, rhs: Self) -> Self
}

@lang(Shr) pub trait Shr {
    fn shr(self, rhs: Self) -> Self
}

@lang(Not) pub trait Not {
    fn not(self) -> Self
}

@lang(Eq) pub trait Eq {
    fn eq(self, rhs: Self) -> bool
}

@lang(Ord) pub trait Ord {
    fn lt(self, rhs: Self) -> bool
}

@lang(Index) pub trait Index {
    type Idx
    type Output
    fn index(self, idx: Idx) -> Output
}

@lang(Drop) pub trait Drop {
    fn drop(inout self)
}

@lang(Clone) pub trait Clone {
    fn clone(self) -> Self
}

pub trait Hash {
    fn hash(self) -> u64
}

fn __hash_mix_u64(x: u64) -> u64 {
    // Per-process seeded foldhash-style mixer (128-bit folded multiply):
    // 1 hoisted seed load + xor + mulq + xorq with full 64-bit avalanche.
    __folded_mul_u64(__bit_xor_u64(x, __hash_seed()), 0x2d358dccaa6c78a5u64)
}

pub fn hash_unseeded_u64(x: u64) -> u64 {
    __folded_mul_u64(x, 0x2d358dccaa6c78a5u64)
}

pub fn swap[T](inout a: T, inout b: T) {
    let pa = ptr_of(&a)
    let pb = ptr_of(&b)
    let va = __ptr_read[T](pa, 0usize)
    let vb = __ptr_read[T](pb, 0usize)
    __ptr_write[T](pa, 0usize, move vb)
    __ptr_write[T](pb, 0usize, move va)
}

fn __hash_bytes(ptr: usize, len: usize) -> u64 {
    var h = __folded_mul_u64(__bit_xor_u64(__hash_seed(), len.to_u64()), 0x2d358dccaa6c78a5u64)
    var i: usize = 0usize
    while i + 8usize <= len {
        let w = __mem_read_u64_unaligned(ptr, i)
        h = __folded_mul_u64(__bit_xor_u64(h, w), 0x8bb84b93962eacc9u64)
        i += 8usize
    }
    var tail: u64 = 0u64
    var shift: u64 = 0u64
    while i < len {
        let b = __mem_read[u8](ptr, i)
        tail = __bit_or_u64(tail, __bit_shl_u64(b.to_u64(), shift))
        shift += 8u64
        i += 1usize
    }
    __folded_mul_u64(__bit_xor_u64(h, tail), 0x2d358dccaa6c78a5u64)
}

impl Hash for i8 {
    fn hash(self) -> u64 { __hash_mix_u64(self.wrapping_to_u64()) }
}
impl Hash for i16 {
    fn hash(self) -> u64 { __hash_mix_u64(self.wrapping_to_u64()) }
}
impl Hash for i32 {
    fn hash(self) -> u64 { __hash_mix_u64(self.wrapping_to_u64()) }
}
impl Hash for i64 {
    fn hash(self) -> u64 { __hash_mix_u64(self.wrapping_to_u64()) }
}
impl Hash for isize {
    fn hash(self) -> u64 { __hash_mix_u64(self.wrapping_to_u64()) }
}
impl Hash for u8 {
    fn hash(self) -> u64 { __hash_mix_u64(self.to_u64()) }
}

// `+ - *` and negation that wrap also where `--check-overflow` stops the program.
impl i8 {
    pub fn wrapping_add(self, rhs: i8) -> i8 { self + rhs }
    pub fn wrapping_sub(self, rhs: i8) -> i8 { self - rhs }
    pub fn wrapping_mul(self, rhs: i8) -> i8 { self * rhs }
    pub fn wrapping_neg(self) -> i8 { -self }
}
impl i16 {
    pub fn wrapping_add(self, rhs: i16) -> i16 { self + rhs }
    pub fn wrapping_sub(self, rhs: i16) -> i16 { self - rhs }
    pub fn wrapping_mul(self, rhs: i16) -> i16 { self * rhs }
    pub fn wrapping_neg(self) -> i16 { -self }
}
impl i32 {
    pub fn wrapping_add(self, rhs: i32) -> i32 { self + rhs }
    pub fn wrapping_sub(self, rhs: i32) -> i32 { self - rhs }
    pub fn wrapping_mul(self, rhs: i32) -> i32 { self * rhs }
    pub fn wrapping_neg(self) -> i32 { -self }
}
impl i64 {
    pub fn wrapping_add(self, rhs: i64) -> i64 { self + rhs }
    pub fn wrapping_sub(self, rhs: i64) -> i64 { self - rhs }
    pub fn wrapping_mul(self, rhs: i64) -> i64 { self * rhs }
    pub fn wrapping_neg(self) -> i64 { -self }
}
impl isize {
    pub fn wrapping_add(self, rhs: isize) -> isize { self + rhs }
    pub fn wrapping_sub(self, rhs: isize) -> isize { self - rhs }
    pub fn wrapping_mul(self, rhs: isize) -> isize { self * rhs }
    pub fn wrapping_neg(self) -> isize { -self }
}
impl u8 {
    pub fn wrapping_add(self, rhs: u8) -> u8 { self + rhs }
    pub fn wrapping_sub(self, rhs: u8) -> u8 { self - rhs }
    pub fn wrapping_mul(self, rhs: u8) -> u8 { self * rhs }
}
impl u16 {
    pub fn wrapping_add(self, rhs: u16) -> u16 { self + rhs }
    pub fn wrapping_sub(self, rhs: u16) -> u16 { self - rhs }
    pub fn wrapping_mul(self, rhs: u16) -> u16 { self * rhs }
}
impl u32 {
    pub fn wrapping_add(self, rhs: u32) -> u32 { self + rhs }
    pub fn wrapping_sub(self, rhs: u32) -> u32 { self - rhs }
    pub fn wrapping_mul(self, rhs: u32) -> u32 { self * rhs }
}
impl u64 {
    pub fn wrapping_add(self, rhs: u64) -> u64 { self + rhs }
    pub fn wrapping_sub(self, rhs: u64) -> u64 { self - rhs }
    pub fn wrapping_mul(self, rhs: u64) -> u64 { self * rhs }
}
impl usize {
    pub fn wrapping_add(self, rhs: usize) -> usize { self + rhs }
    pub fn wrapping_sub(self, rhs: usize) -> usize { self - rhs }
    pub fn wrapping_mul(self, rhs: usize) -> usize { self * rhs }
}

impl u64 {
    /// The number of zero bits below the lowest one; 64 for 0. For a `Mask.to_bitmask()`, that is
    /// the first lane that is set.
    pub fn trailing_zeros(self) -> u32 {
        // Most masks have up to 32 lanes: a count of 32 bits keeps what is computed from them narrow.
        let low = self.wrapping_to_u32()
        if low != 0u32 {
            return __ctz_u32(low)
        }
        __ctz_u64(self).wrapping_to_u32()
    }

    /// The number of zero bits above the highest one; 64 for 0.
    pub fn leading_zeros(self) -> u32 { __clz_u64(self).wrapping_to_u32() }

    /// The 8 bytes in the other order. LLVM makes `bswap` of it.
    pub fn swap_bytes(self) -> u64 {
        let ones = ((self & 0x00ff00ff00ff00ffu64) << 8u64) | ((self >> 8u64) & 0x00ff00ff00ff00ffu64)
        let twos = ((ones & 0x0000ffff0000ffffu64) << 16u64) | ((ones >> 16u64) & 0x0000ffff0000ffffu64)
        (twos << 32u64) | (twos >> 32u64)
    }

    /// The number of one bits. LLVM makes `popcnt` of it.
    pub fn count_ones(self) -> u32 {
        let pairs = self - ((self >> 1u64) & 0x5555555555555555u64)
        let fours = (pairs & 0x3333333333333333u64) + ((pairs >> 2u64) & 0x3333333333333333u64)
        let bytes = (fours + (fours >> 4u64)) & 0x0f0f0f0f0f0f0f0fu64
        ((bytes * 0x0101010101010101u64) >> 56u64).wrapping_to_u32()
    }

    pub fn bit_and(self, rhs: u64) -> u64 { __bit_and_u64(self, rhs) }
    pub fn bit_or(self, rhs: u64) -> u64 { __bit_or_u64(self, rhs) }
    pub fn bit_xor(self, rhs: u64) -> u64 { __bit_xor_u64(self, rhs) }
    pub fn shl(self, bits: u64) -> u64 { __bit_shl_u64(self, bits) }
    pub fn shr(self, bits: u64) -> u64 { __bit_shr_u64(self, bits) }
}

impl u8 {
    pub fn bit_and(self, rhs: u8) -> u8 { __bit_and_u8(self, rhs) }
    pub fn bit_or(self, rhs: u8) -> u8 { __bit_or_u8(self, rhs) }
    pub fn shl(self, bits: u8) -> u8 { __bit_shl_u8(self, bits) }
    pub fn shr(self, bits: u8) -> u8 { __bit_shr_u8(self, bits) }
}

// The classes of ASCII, once for `u8` and `char`. `| 32` makes a small letter of a capital one, and a letter
// of nothing else.
fn __ascii_digit(c: u32) -> bool { c >= 48u32 && c <= 57u32 }
fn __ascii_upper(c: u32) -> bool { c >= 65u32 && c <= 90u32 }
fn __ascii_lower(c: u32) -> bool { c >= 97u32 && c <= 122u32 }
fn __ascii_letter(c: u32) -> bool { __ascii_lower(c | 32u32) }
fn __ascii_hexdigit(c: u32) -> bool {
    let low = c | 32u32
    __ascii_digit(c) || (low >= 97u32 && low <= 102u32)
}

impl u8 {
    /// `0` to `9`.
    pub fn is_ascii_digit(self) -> bool { __ascii_digit(self.to_u32()) }
    /// `0` to `9`, `a` to `f` or `A` to `F`.
    pub fn is_ascii_hexdigit(self) -> bool { __ascii_hexdigit(self.to_u32()) }
    /// `a` to `z` or `A` to `Z`.
    pub fn is_ascii_alphabetic(self) -> bool { __ascii_letter(self.to_u32()) }
    /// `a` to `z`, `A` to `Z` or `0` to `9`.
    pub fn is_ascii_alphanumeric(self) -> bool { __ascii_letter(self.to_u32()) || __ascii_digit(self.to_u32()) }
    /// `A` to `Z`.
    pub fn is_ascii_uppercase(self) -> bool { __ascii_upper(self.to_u32()) }
    /// `a` to `z`.
    pub fn is_ascii_lowercase(self) -> bool { __ascii_lower(self.to_u32()) }
}

impl char {
    /// `0` to `9`.
    pub fn is_ascii_digit(self) -> bool { __ascii_digit(self.to_u32()) }
    /// `0` to `9`, `a` to `f` or `A` to `F`.
    pub fn is_ascii_hexdigit(self) -> bool { __ascii_hexdigit(self.to_u32()) }
    /// `a` to `z` or `A` to `Z`.
    pub fn is_ascii_alphabetic(self) -> bool { __ascii_letter(self.to_u32()) }
    /// `a` to `z`, `A` to `Z` or `0` to `9`.
    pub fn is_ascii_alphanumeric(self) -> bool { __ascii_letter(self.to_u32()) || __ascii_digit(self.to_u32()) }
    /// `A` to `Z`.
    pub fn is_ascii_uppercase(self) -> bool { __ascii_upper(self.to_u32()) }
    /// `a` to `z`.
    pub fn is_ascii_lowercase(self) -> bool { __ascii_lower(self.to_u32()) }
}

impl bool {
    pub fn bit_and(self, rhs: bool) -> bool { __bit_and_bool(self, rhs) }
    pub fn bit_or(self, rhs: bool) -> bool { __bit_or_bool(self, rhs) }
    pub fn to_u8(self) -> u8 { __bool_to_u8(self) }
}

pub fn alloc_count() -> usize {
    __alloc_count()
}

pub fn dealloc_count() -> usize {
    __dealloc_count()
}
impl Hash for u16 {
    fn hash(self) -> u64 { __hash_mix_u64(self.to_u64()) }
}
impl Hash for u32 {
    fn hash(self) -> u64 { __hash_mix_u64(self.to_u64()) }
}
impl Hash for u64 {
    fn hash(self) -> u64 { __hash_mix_u64(self) }
}
impl Hash for usize {
    fn hash(self) -> u64 { __hash_mix_u64(self.to_u64()) }
}
impl Hash for char {
    fn hash(self) -> u64 { __hash_mix_u64(self.to_u32().to_u64()) }
}
impl Hash for bool {
    fn hash(self) -> u64 {
        if self { __hash_mix_u64(1u64) } else { __hash_mix_u64(0u64) }
    }
}

@lang(IoError) pub enum IoError {
    NotFound,
    PermissionDenied,
    Failed,
    AddrInUse,
    ConnectionRefused,
    // The other side, or the network, ended the connection.
    ConnectionReset,
    TimedOut,
    // This `Io` cannot do it on this platform.
    Unsupported,
    // The text is not UTF-8. `read_file_bytes` reads it as it is.
    InvalidUtf8,
    // The task that waited was canceled. What it waited for has not happened.
    Canceled,
    // There is a file or folder with this name.
    AlreadyExists,
}

/// What a program does with the world around it, and how it waits. A program may have an `Io` of its own.
///
/// What a method that waits must do for a task that is canceled: a wait that has not begun returns
/// `Err(Canceled)`, as `self.check_canceled()?` at its start does. One that has begun may end early with
/// that error, but not before nothing uses its arguments any more. If it has its result by then, it returns
/// the result. A method that leaves its waits to another `Io` needs none of this.
pub trait Io {
    fn print(self, s: Str)
    fn println(self, s: Str)
    fn eprint(self, s: Str)
    fn eprintln(self, s: Str)
    /// Writes out what `print`, `println` and `write_bytes` have kept back. If the output is a file or a pipe, that
    /// may be everything since the start; it is written at the end of the program at the latest.
    fn flush(self)
    fn write_file(self, path: Str, content: Str) -> Result[(), IoError]
    fn write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError]
    fn read_file(self, path: Str) -> Result[String, IoError]
    fn read_file_bytes(self, path: Str) -> Result[Bytes, IoError]
    /// The next line of the standard input, without its end (`\n` or `\r\n`), or `None` at the end of
    /// the input. A line that is not UTF-8 is `Err(InvalidUtf8)`, and the next call goes on after it.
    fn read_line(self) -> Result[Option[String], IoError]
    /// `read_line` into `line`, whose memory is used again. `false` at the end of the input. `line` is
    /// empty after `false` and after an error.
    fn read_line_into(self, inout line: String) -> Result[bool, IoError]
    /// The same for a line of any bytes.
    fn read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError]
    /// All that is left of the standard input. If it is not UTF-8, it is lost: use `read_all_bytes`.
    fn read_all(self) -> Result[String, IoError]
    fn read_all_bytes(self) -> Result[Bytes, IoError]
    /// Puts the next bytes of the standard input in `buf` and returns how many: what is there, so it can be less than
    /// fits. 0 at the end of the input, or if `buf` is empty.
    fn read(self, buf: SliceMut[u8]) -> Result[usize, IoError]
    /// Puts the next whole lines, with their ends, in `block`, whose memory is used again: as many as it has room for, or
    /// 512 KB if that is under 64 KB. It grows only for a longer line. `false` at the end of the input, whose last line may
    /// have no end. The start of a line behind them stays for the next call, so several threads can take blocks in turns.
    /// `block` is empty after `false` and after an error.
    fn read_lines_into(self, inout block: Bytes) -> Result[bool, IoError]
    /// Writes to the same buffer as `print` and `println`.
    fn write_bytes(self, data: Slice[u8])
    fn args(self) -> List[String]

    /// Waits for at least `time`. The only error is `Canceled`.
    fn sleep(self, time: Duration) -> Result[(), IoError]
    /// `Err(Canceled)` if the task that calls this is canceled, and not in a `cancel_shield`. For long
    /// work without a wait.
    fn check_canceled(self) -> Result[(), IoError] {
        if __canceled_here() { Err(IoError.Canceled) } else { Ok(()) }
    }
    // For the waits in std: until the `u32` at `at` may be something else than `seen`, until a task is done
    // (`std/core/cells.ks`), and how long to look before a wait is worth it. With `may_stop` the first is false
    // if the task was canceled, and the word only counts changes: whoever cancels adds to it.
    fn __wait_on(self, at: usize, seen: u32, may_stop: bool) -> bool {
        __thread_blocks()
        __thread_wait_on(at, seen, may_stop)
    }
    fn __wait_task(self, cell: usize) { __cell_help(cell) }
    fn __patience(self) -> u32 { 10u32 }
    fn now(self) -> Instant

    /// Starts to listen on `addr`. The system keeps up to `backlog` connections until they are
    /// accepted.
    fn tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError]
    /// The address `listener` got, with the port the system chose for port 0.
    fn tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError]
    /// Waits for the next connection. `ConnectionReset` is about that connection only: call again.
    fn tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError]
    fn tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError]
    /// Waits for data and reads what is there, at most `buf.len()` bytes. `Ok(0)`: the other side
    /// sends no more, or `buf` is empty.
    fn tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError]
    /// Writes the start of `data` and returns how many bytes that was.
    fn tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError]
    /// With `on`, small writes go out at once instead of waiting for the last one to arrive.
    fn tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError]
    /// A `tcp_read` that has waited for `limit` fails with `TimedOut`. `None`, as at the start: no limit. The
    /// limit is rounded up to whole milliseconds, and one of more than 24 days ends after 24 days. A limit of zero
    /// is over already: this gives `TimedOut`, and the limit from before stays.
    /// After a timeout, or if the task was canceled, the only safe thing to do with a stream is to close it.
    fn tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError]
    /// The same for a `tcp_write` that waits because the other side does not read.
    fn tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError]
    /// Tells the other side that no more data comes. Reading still works.
    fn tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError]
    fn tcp_close(self, move stream: TcpStream) -> Result[(), IoError]

    fn tcp_write_all(self, stream: TcpStream, data: Slice[u8]) -> Result[(), IoError] {
        var at = 0usize
        while at < data.len() {
            let n = self.tcp_write(stream, data[at..])?
            if n == 0usize {
                return Err(IoError.Failed)
            }
            at += n
        }
        Ok(())
    }

    // What follows is the same for each `Io` that does not say something else, and blocks the thread.

    /// Opens a file to read it in pieces.
    fn open_file(self, path: Str) -> Result[File, IoError] { __file_open(path, 0u32) }
    /// Makes a file, or empties the one that is there, to write and read it.
    fn create_file(self, path: Str) -> Result[File, IoError] { __file_open(path, 1u32) }
    /// Opens a file that is there, to read it and to change parts of it.
    fn edit_file(self, path: Str) -> Result[File, IoError] { __file_open(path, 2u32) }
    /// Opens or makes a file whose `write` adds to its end.
    fn append_file(self, path: Str) -> Result[File, IoError] { __file_open(path, 3u32) }
    fn exists(self, path: Str) -> bool { __exists(path) }
    fn stat(self, path: Str) -> Result[FileStat, IoError] { __stat(path) }
    /// `Err(AlreadyExists)` if there is something with this name.
    fn create_dir(self, path: Str) -> Result[(), IoError] { __make_dir(path) }
    /// The same with all folders above it that are missing. It is no error if it is there.
    fn create_dirs(self, path: Str) -> Result[(), IoError] { __make_dirs(path) }
    /// What is in a folder, but not what is in the folders in it. The order is that of the system.
    fn read_dir(self, path: Str) -> Result[List[DirEntry], IoError] { __read_dir(path) }
    /// Removes an empty folder.
    fn remove_dir(self, path: Str) -> Result[(), IoError] { __remove_dir(path) }
    fn remove_file(self, path: Str) -> Result[(), IoError] { __remove_file(path) }
    /// Gives a file or folder another name or place on the same drive. A file with the name `to` is replaced.
    fn rename(self, from: Str, to: Str) -> Result[(), IoError] { __rename(from, to) }

    /// Runs a program with the input and output of this one, waits for its end, and returns its exit code.
    fn run(self, command: Command) -> Result[i32, IoError] { __command_run(command) }
    /// The same with an empty input, and returns what it wrote.
    fn run_output(self, command: Command) -> Result[Output, IoError] { __command_output(command) }
    /// `None` if there is no such variable.
    fn env_var(self, name: Str) -> Option[String] { __env_var(name) }
    /// Ends the program at once with this exit code. What `print` kept back is written, but nothing is dropped, and no `defer` runs.
    fn exit(self, code: i32) -> Never {
        unsafe { exit(code) }
        __abort("the program goes on after its end")
    }

    fn utc_now(self) -> DateTime { __utc_now() }
    /// A seed for `Random.new` that is another one each time.
    fn random_seed(self) -> u64 {
        var seed = 0u64
        __fill_random(ptr_of(&seed).cast[u8](), 8usize)
        seed
    }
    /// Fills `buf` with random bytes that nobody can guess, as for keys.
    fn fill_random(self, buf: SliceMut[u8]) { __fill_random(buf.as_ptr(), buf.len()) }

    /// `tcp_connect`, but `TimedOut` if there is no connection after `limit`, and then no socket stays open. `None`: as long as the
    /// system tries, which can be minutes. The limit is rounded up as in `tcp_set_read_timeout`, and one of zero is over already.
    /// It is only about connecting: reads and writes have limits of their own.
    fn tcp_connect_within(self, addr: SocketAddr, limit: Option[Duration]) -> Result[TcpStream, IoError] {
        self.check_canceled()?
        __net_connect_within(addr, __net_millis(limit)?)
    }
    /// Whether the connection is open and has nothing to read. It never waits. For a stream that was kept for later: `false` if the
    /// other side has closed it, or has sent something that nobody asked for. It can still close right after this.
    fn tcp_is_idle(self, stream: TcpStream) -> bool { __net_is_idle(stream.socket) }
    /// The addresses of a name like `localhost`, each with `port`, IPv6 ones too. The first is the one that the system would take, but
    /// it may lead nowhere: try the next one if it does not answer.
    fn resolve_host(self, host: Str, port: u16) -> Result[List[SocketAddr], IoError] { __net_resolve(host, port) }
    /// A socket that receives what comes to `addr`, and sends from there. With port 0 the system chooses one.
    fn udp_bind(self, addr: SocketAddr) -> Result[UdpSocket, IoError] { __net_bind(addr) }
    fn udp_local_addr(self, socket: UdpSocket) -> Result[SocketAddr, IoError] { __net_name_of(socket.socket) }
    /// Sends one message. It may get lost, also without an error.
    fn udp_send(self, socket: UdpSocket, data: Slice[u8], to: SocketAddr) -> Result[usize, IoError] { __net_send_to(socket, data, to) }
    /// Waits for the next message and returns its length and who sent it. What does not fit in `buf` is lost.
    fn udp_receive(self, socket: UdpSocket, buf: SliceMut[u8]) -> Result[(usize, SocketAddr), IoError] { __net_receive_from(socket, buf) }
    /// The same as `tcp_set_read_timeout`, for `udp_receive`.
    fn udp_set_receive_timeout(self, socket: UdpSocket, limit: Option[Duration]) -> Result[(), IoError] { __net_set_receive_timeout(socket, __net_millis(limit)?) }
}

extern "C" fn exit(code: i32)

// What comes from outside is a `String` only if it is UTF-8.
fn __io_string(move buf: List[u8]) -> Result[String, IoError] {
    if __is_utf8_valid(buf.ptr.addr(), buf.len) {
        Ok(String(buf: move buf))
    } else {
        Err(IoError.InvalidUtf8)
    }
}

fn __io_line_into(inout line: List[u8]) -> Result[bool, IoError] {
    let found = __io_read_line(&line)
    if found.is_err() {
        line.clear()
    }
    found
}

extern "C" fn fflush(file: *u8) -> i32

pub type BlockingIo {
    _tag: u8,
}

impl BlockingIo {
    pub fn new() -> BlockingIo {
        BlockingIo(_tag: 0u8)
    }
}

impl Io for BlockingIo {
    fn print(self, s: Str) {
        __io_print(s)
    }

    fn println(self, s: Str) {
        __io_println(s)
    }

    fn eprint(self, s: Str) {
        __io_eprint(s)
    }

    fn eprintln(self, s: Str) {
        __io_eprint(s)
        __io_eprint("\n")
    }

    fn flush(self) {
        let _ = unsafe { fflush(Ptr[u8].null()) }
    }

    fn write_bytes(self, data: Slice[u8]) {
        // `print` writes by length, and does not look at the bytes.
        __io_print(__str_from_raw(__slice_raw_ptr[u8](data), data.len()))
    }

    fn write_file(self, path: Str, content: Str) -> Result[(), IoError] {
        __io_write_file(path, content.as_bytes())
    }

    fn read_file(self, path: Str) -> Result[String, IoError] {
        __io_string(__io_read_file(path)?)
    }

    fn read_line(self) -> Result[Option[String], IoError] {
        var line = List[u8].new()
        if __io_read_line(&line)? { Ok(Some(__io_string(move line)?)) } else { Ok(None) }
    }

    fn read_line_into(self, inout line: String) -> Result[bool, IoError] {
        let found = __io_line_into(&line.buf)?
        if !__is_utf8_valid(line.buf.ptr.addr(), line.buf.len) {
            line.clear()
            return Err(IoError.InvalidUtf8)
        }
        Ok(found)
    }

    fn read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError] {
        __io_line_into(&line.data)
    }

    fn read_all(self) -> Result[String, IoError] {
        __io_string(__io_read_all()?)
    }

    fn read_all_bytes(self) -> Result[Bytes, IoError] {
        Ok(Bytes(data: __io_read_all()?))
    }

    fn read(self, buf: SliceMut[u8]) -> Result[usize, IoError] {
        __io_read_some(buf)
    }

    fn read_lines_into(self, inout block: Bytes) -> Result[bool, IoError] {
        let found = __io_read_lines(&block.data)
        if found.is_err() { block.clear() }
        found
    }

    fn args(self) -> List[String] {
        __collect_args()
    }

    fn write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError] {
        __io_write_file(path, data)
    }

    fn read_file_bytes(self, path: Str) -> Result[Bytes, IoError] {
        Ok(Bytes(data: __io_read_file(path)?))
    }

    fn sleep(self, time: Duration) -> Result[(), IoError] { __thread_sleep_for(time) }

    fn now(self) -> Instant { Instant(nanos: __clock().to_u64()) }

    fn tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError] { __net_listen(addr, backlog) }

    fn tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError] { __net_local_addr(listener) }

    // Nothing interrupts the next four once they have begun.

    fn tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError] {
        self.check_canceled()?
        __net_accept(listener)
    }

    fn tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError] {
        self.check_canceled()?
        __net_connect(addr)
    }

    fn tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError] {
        self.check_canceled()?
        __net_read(stream, buf)
    }

    fn tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError] {
        self.check_canceled()?
        __net_write(stream, data)
    }

    fn tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError] { __net_set_nodelay(stream, on) }

    fn tcp_set_read_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] {
        __net_set_read_timeout(stream, __net_millis(limit)?)
    }
    fn tcp_set_write_timeout(self, stream: TcpStream, limit: Option[Duration]) -> Result[(), IoError] {
        __net_set_write_timeout(stream, __net_millis(limit)?)
    }
    fn tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError] {
        __net_shutdown_write(stream)
    }
    fn tcp_close(self, move stream: TcpStream) -> Result[(), IoError] {
        let socket = stream.socket
        __mem_forget[TcpStream](move stream)
        __net_close(socket)
    }
}

@lang(Option) pub enum Option[T] {
    Some(T),
    None,
}

@lang(Result) pub enum Result[T, E] {
    Ok(T),
    Err(E),
}

impl [T] Option[T] {
    pub fn is_some(self) -> bool {
        match self {
            Some(_) => true,
            None => false,
        }
    }

    pub fn is_none(self) -> bool {
        match self {
            Some(_) => false,
            None => true,
        }
    }

    pub fn unwrap(move self) -> T {
        match self {
            Some(v) => v,
            None => {
                __abort("`unwrap` of a `None`")
            }
        }
    }

    pub fn unwrap_or(move self, move default: T) -> T {
        match self {
            Some(v) => v,
            None => default,
        }
    }

    // Moves the value out and leaves `None`.
    pub fn take(inout self) -> Option[T] {
        var old: Option[T] = None
        swap(&self, &old)
        old
    }

    // Puts `val` in and returns what was there.
    pub fn replace(inout self, move val: T) -> Option[T] {
        var old = Some(val)
        swap(&self, &old)
        old
    }

    /// The value, or what `f` returns: it only runs for `None`.
    pub fn unwrap_or_else(move self, f: fn() -> T) -> T {
        match self {
            Some(v) => v,
            None => f(),
        }
    }

    /// `Some(f(v))` for `Some(v)`.
    pub fn map[B](move self, f: fn(T) -> B) -> Option[B] {
        match self {
            Some(v) => Some(f(v)),
            None => None,
        }
    }

    /// `Ok(v)` for `Some(v)`, and `Err(err)` for `None`.
    pub fn ok_or[E](move self, move err: E) -> Result[T, E] {
        match self {
            Some(v) => Ok(v),
            None => Err(err),
        }
    }
}

impl [T, E] Result[T, E] {
    pub fn is_ok(self) -> bool {
        match self {
            Ok(_) => true,
            Err(_) => false,
        }
    }

    pub fn is_err(self) -> bool {
        match self {
            Ok(_) => false,
            Err(_) => true,
        }
    }

    pub fn unwrap(move self) -> T {
        match self {
            Ok(v) => v,
            Err(_) => {
                __abort("`unwrap` of an `Err`")
            }
        }
    }

    pub fn unwrap_or(move self, move default: T) -> T {
        match self {
            Ok(v) => v,
            Err(_) => default,
        }
    }

    /// The value, or `f(e)` for `Err(e)`.
    pub fn unwrap_or_else(move self, f: fn(E) -> T) -> T {
        match self {
            Ok(v) => v,
            Err(e) => f(e),
        }
    }

    /// `Ok(f(v))` for `Ok(v)`.
    pub fn map[B](move self, f: fn(T) -> B) -> Result[B, E] {
        match self {
            Ok(v) => Ok(f(v)),
            Err(e) => Err(e),
        }
    }

    /// `Err(f(e))` for `Err(e)`: another error, for a function whose `?` needs that.
    pub fn map_err[B](move self, f: fn(E) -> B) -> Result[T, B] {
        match self {
            Ok(v) => Ok(v),
            Err(e) => Err(f(e)),
        }
    }

    pub fn ok(move self) -> Option[T] {
        match self {
            Ok(v) => Some(v),
            Err(_) => None,
        }
    }

    pub fn err(move self) -> Option[E] {
        match self {
            Ok(_) => None,
            Err(e) => Some(e),
        }
    }
}

impl [T] Slice[T] {
    pub fn len(self) -> usize {
        __slice_len[T](self)
    }

    pub fn is_empty(self) -> bool {
        __slice_len[T](self) == 0usize
    }

    pub fn as_ptr(self) -> *T {
        __slice_raw_ptr[T](self)
    }

    /// Starts to load element `i` into the cache; for `i` out of range it does nothing useful, and no harm.
    pub fn prefetch(self, i: usize) {
        __ptr_prefetch[T](__slice_raw_ptr[T](self), i)
    }
}

/// States for the prover that the index in `Some(value)` satisfies `value + extra <= bound`.
fn __some_within[T](move value: T, extra: usize, bound: usize) -> Option[T] {
    Some(move value)
}

impl [T] SliceMut[T] {
    pub fn len(self) -> usize {
        __slice_mut_len[T](self)
    }

    pub fn is_empty(self) -> bool {
        __slice_mut_len[T](self) == 0usize
    }

    pub fn as_ptr(self) -> *T {
        __slice_mut_raw_ptr[T](self)
    }

    /// Starts to load element `i` into the cache; for `i` out of range it does nothing useful, and no harm.
    pub fn prefetch(self, i: usize) {
        __ptr_prefetch[T](__slice_mut_raw_ptr[T](self), i)
    }

    pub fn as_slice(self) -> Slice[T] {
        __slice_from_raw[T](__slice_mut_raw_ptr[T](self), __slice_mut_len[T](self))
    }

    /// The elements before `mid` and the rest, as two views that can be written at the same time.
    pub fn split_at_mut(self, mid: usize) -> (SliceMut[T], SliceMut[T]) requires mid <= self.len() {
        let n = __slice_mut_len[T](self)
        let p = __slice_mut_raw_ptr[T](self)
        (__slice_mut_from_raw[T](p, mid), __slice_mut_from_raw[T](__ptr_offset[T](p, mid), n - mid))
    }

    pub fn swap(inout self, i: usize, j: usize) requires i < self.len() && j < self.len() {
        if i == j {
            return
        }
        let p = __slice_mut_raw_ptr[T](self)
        let a = __ptr_read[T](p, i)
        let b = __ptr_read[T](p, j)
        __ptr_write[T](p, i, move b)
        __ptr_write[T](p, j, move a)
    }
}

impl [T: Copy] SliceMut[T] {
    /// Copies all of `other` over the elements of this view.
    pub fn copy_from_slice(self, other: Slice[T]) requires other.len() == self.len() {
        __ptr_copy_nonoverlapping[T](__slice_raw_ptr[T](other), __slice_mut_raw_ptr[T](self), __slice_mut_len[T](self))
    }

    /// Copies the `count` elements from `from` on to where `to` is. The two parts may overlap.
    pub fn copy_within(self, from: usize, to: usize, count: usize) requires from + count <= self.len() && to + count <= self.len() {
        let p = __slice_mut_raw_ptr[T](self)
        __ptr_copy[T](__ptr_offset[T](p, from), __ptr_offset[T](p, to), count)
    }

    /// Sets all elements to `val`.
    pub fn fill(self, val: T) {
        let n = __slice_mut_len[T](self)
        let p = __slice_mut_raw_ptr[T](self)
        var i = 0usize
        while i < n {
            __ptr_write[T](p, i, val)
            i += 1usize
        }
    }
}

// A value of a `Sendable` type may move to another thread. A value of a `Sync` type may be shared
// by several threads. Both follow from the fields; `unsafe impl` states what the fields cannot show.
@lang(Sendable) pub trait Sendable {}
@lang(Sync) pub trait Sync {}

// A value of a `Copy` type is used again after it was passed on: the type owns nothing that needs a
// `drop`, and is not the only view that may write to a place. A type of a program asks for it with
// `@derive(Copy)`; the compiler checks the fields, so there is no `impl Copy`.
@lang(Copy) pub trait Copy {}

// The types a `Simd` can hold: `i8` to `i64`, `u8` to `u64`, `f32` and `f64`.
@lang(SimdElem) pub trait SimdElem {}
