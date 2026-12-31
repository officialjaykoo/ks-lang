// TCP over IPv4 and IPv6. The calls are methods of `Io` (`io.tcp_connect(addr)`, `io.tcp_read(stream, buf)`),
// because all but the shortest of them wait. The types here own the sockets; `net_windows.ks`
// (`net_posix.ks` elsewhere) talks to the system.

/// A limit in milliseconds for the system, where 0 is none. It is rounded up, so that no limit turns into 0.
/// `poll` takes 31 bits, and more would be no limit there: then it is the longest that fits, 24 days.
fn __net_millis(limit: Option[Duration]) -> Result[u32, IoError] {
    match limit {
        None => Ok(0u32),
        Some(time) => {
            let nanos = time.as_nanos()
            // Who computes what is left of a time gets zero when it is over, and must not wait without a limit.
            if nanos == 0u64 {
                return Err(IoError.TimedOut)
            }
            let millis = (nanos - 1u64) / 1000000u64 + 1u64
            Ok(if millis > 0x7FFF_FFFFu64 { 0x7FFF_FFFFu32 } else { millis.wrapping_to_u32() })
        },
    }
}

/// An address, IPv4 or IPv6, and a port.
pub type SocketAddr {
    // The bytes of the address in their order, the first one lowest, as in the C API. IPv4 uses four of them.
    ip: Array[u64, 2],
    // Which network of this machine an address like `fe80::1` is in. 0 for all others.
    scope: u32,
    port: u16,
    is_v6: bool,
}

impl SocketAddr {
    /// `SocketAddr.v4(127, 0, 0, 1, 8080)`. Port 0 lets the system choose one when listening.
    pub fn v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr {
        SocketAddr.__v4(a.to_u64() | (b.to_u64() << 8u32) | (c.to_u64() << 16u32) | (d.to_u64() << 24u32), port)
    }

    fn __v4(ip: u64, port: u16) -> SocketAddr { SocketAddr(ip: [ip, 0u64], scope: 0u32, port: port, is_v6: false) }

    /// The eight numbers of an IPv6 address: `SocketAddr.v6([0, 0, 0, 0, 0, 0, 0, 1], 8080)` is `[::1]:8080`.
    pub fn v6(groups: Array[u16, 8], port: u16) -> SocketAddr {
        var ip: Array[u64, 2] = [0u64, 0u64]
        for i in 0usize..8usize {
            let two = ((groups[i] >> 8u16) | ((groups[i] & 255u16) << 8u16)).to_u64() << ((i & 3usize) * 16usize)
            if i < 4usize { ip[0usize] = ip[0usize] | two } else { ip[1usize] = ip[1usize] | two }
        }
        SocketAddr(ip: ip, scope: 0u32, port: port, is_v6: true)
    }

    /// Reads `127.0.0.1:8080` and `[::1]:8080`. Host names are not looked up.
    pub fn try_parse(s: Str) -> Option[SocketAddr] {
        let text = s.as_bytes()
        if text.is_empty() { return None }
        if text[0usize] == 91u8 {
            let end = match text.find_byte(93u8) { Some(end) => end, None => return None }
            let groups = match __net_parse_v6(text[checked 1usize..end]) { Some(groups) => groups, None => return None }
            let rest = text[checked end + 1usize..]
            if rest.is_empty() || rest[0usize] != 58u8 { return None }
            return match __net_parse_number(rest[1usize..], 65535u32) { Some(port) => Some(SocketAddr.v6(groups, port.wrapping_to_u16())), None => None }
        }
        let colon = match text.find_byte(58u8) { Some(at) => at, None => return None }
        let ip = match __net_parse_v4(text[checked ..colon]) { Some(ip) => ip, None => return None }
        match __net_parse_number(text[checked colon + 1usize..], 65535u32) { Some(port) => Some(SocketAddr.__v4(ip.to_u64(), port.wrapping_to_u16())), None => None }
    }

    pub fn port(self) -> u16 {
        self.port
    }

    pub fn is_v6(self) -> bool { self.is_v6 }

    fn __with_port(self, port: u16) -> SocketAddr { SocketAddr(ip: self.ip, scope: self.scope, port: port, is_v6: self.is_v6) }

    /// A `sockaddr_in` or `sockaddr_in6`, of which `raw_len` bytes count.
    fn to_raw(self) -> Array[u64, 4] {
        let port = ((self.port.to_u64() >> 8u64) << 16u64) | ((self.port.to_u64() & 255u64) << 24u64)
        if self.is_v6 { return [__net_family_v6() | port, self.ip[0usize], self.ip[1usize], self.scope.to_u64()] }
        [2u64 | port | (self.ip[0usize] << 32u64), 0u64, 0u64, 0u64]
    }

    fn raw_len(self) -> i32 { if self.is_v6 { 28i32 } else { 16i32 } }

    fn from_raw(raw: Array[u64, 4]) -> SocketAddr {
        let port = ((((raw[0usize] >> 16u64) & 255u64) << 8u64) | ((raw[0usize] >> 24u64) & 255u64)).wrapping_to_u16()
        if raw[0usize] & 0xFFFFu64 != __net_family_v6() { return SocketAddr.__v4(raw[0usize] >> 32u64, port) }
        SocketAddr(ip: [raw[1usize], raw[2usize]], scope: raw[3usize].wrapping_to_u32(), port: port, is_v6: true)
    }

    /// The same from memory of the system, which may end behind the last byte that counts.
    fn __from_system(at: usize) -> SocketAddr {
        let words = Ptr[u64].from_addr(at)
        var raw: Array[u64, 4] = [__ptr_read[u64](words, 0usize), 0u64, 0u64, 0u64]
        if raw[0usize] & 0xFFFFu64 == __net_family_v6() {
            raw = [raw[0usize], __ptr_read[u64](words, 1usize), __ptr_read[u64](words, 2usize), __ptr_read[u32](Ptr[u32].from_addr(at), 6usize).to_u64()]
        }
        SocketAddr.from_raw(raw)
    }

    fn __group(self, i: usize) -> u64 {
        let two = (if i < 4usize { self.ip[0usize] } else { self.ip[1usize] }) >> ((i & 3usize) * 16usize)
        ((two & 255u64) << 8u64) | ((two >> 8u64) & 255u64)
    }
}

/// Digits only, without a zero in front.
fn __net_parse_number(text: Slice[u8], max: u32) -> Option[u32] {
    if text.is_empty() || text.len() > 5usize || (text.len() > 1usize && text[0usize] == 48u8) { return None }
    var n = 0u32
    for b in text {
        if b < 48u8 || b > 57u8 { return None }
        n = n * 10u32 + (b - 48u8).to_u32()
    }
    if n > max { None } else { Some(n) }
}

/// Four numbers with dots between them.
fn __net_parse_v4(text: Slice[u8]) -> Option[u32] {
    var (ip, start, count) = (0u32, 0usize, 0u32)
    for i in 0usize..text.len() + 1usize {
        if i < text.len() && text[i] != 46u8 { continue }
        if count == 4u32 { return None }
        match __net_parse_number(text[checked start..i], 255u32) {
            Some(n) => { ip |= n << (count * 8u32) }
            None => return None,
        }
        count += 1u32
        start = i + 1usize
    }
    if count == 4u32 { Some(ip) } else { None }
}

/// Up to eight numbers of up to four hexadecimal digits. One `::` stands for zeros, and the last two can be an IPv4 address (RFC 4291 §2.2).
fn __net_parse_v6(text: Slice[u8]) -> Option[Array[u16, 8]] {
    var groups: Array[u16, 8] = Array.filled(0u16)
    var (count, at) = (0usize, 0usize)
    // The number of groups in front of `::`.
    var gap: Option[usize] = None
    if text.len() >= 2usize && text[0usize] == 58u8 {
        if text[1usize] != 58u8 { return None }
        gap = Some(0usize)
        at = 2usize
    }
    while at < text.len() {
        if count == 8usize { return None }
        let start = at
        var n = 0u32
        while at < text.len() {
            let b = text[at]
            let digit = if b >= 48u8 && b <= 57u8 { b - 48u8 } else if b >= 97u8 && b <= 102u8 { b - 87u8 } else if b >= 65u8 && b <= 70u8 { b - 55u8 } else { break }
            n = (n << 4u32) | digit.to_u32()
            at += 1usize
            if at - start > 4usize { return None }
        }
        if at < text.len() && text[at] == 46u8 {
            let ip = match __net_parse_v4(text[checked start..]) { Some(ip) => ip, None => return None }
            if count > 6usize { return None }
            groups[checked count] = (((ip & 255u32) << 8u32) | ((ip >> 8u32) & 255u32)).wrapping_to_u16()
            groups[checked count + 1usize] = ((((ip >> 16u32) & 255u32) << 8u32) | (ip >> 24u32)).wrapping_to_u16()
            count += 2usize
            at = text.len()
            break
        }
        if at == start { return None }
        groups[checked count] = n.wrapping_to_u16()
        count += 1usize
        if at == text.len() { break }
        if text[at] != 58u8 { return None }
        at += 1usize
        if at == text.len() { return None }
        if text[at] == 58u8 {
            if gap.is_some() { return None }
            gap = Some(count)
            at += 1usize
        }
    }
    match gap {
        Some(front) => {
            if count == 8usize { return None }
            var made: Array[u16, 8] = Array.filled(0u16)
            for i in 0usize..front { made[checked i] = groups[checked i] }
            for i in front..count { made[checked 8usize - count + i] = groups[checked i] }
            Some(made)
        }
        None => if count == 8usize { Some(groups) } else { None },
    }
}

impl Eq for SocketAddr {
    fn eq(self, rhs: SocketAddr) -> bool {
        self.ip[0usize] == rhs.ip[0usize] && self.ip[1usize] == rhs.ip[1usize] && self.port == rhs.port && self.is_v6 == rhs.is_v6 && self.scope == rhs.scope
    }
}

impl Show for SocketAddr {
    fn show(self, inout out: String) {
        if !self.is_v6 {
            for i in 0u32..4u32 {
                ((self.ip[0usize] >> (i * 8u32)) & 255u64).show(&out)
                out.push(if i == 3u32 { ':' } else { '.' })
            }
            self.port.show(&out)
            return
        }
        // The longest run of zeros is `::`, the first one of several (RFC 5952).
        var (from, len, i) = (8usize, 1usize, 0usize)
        while i < 8usize {
            var end = i
            while end < 8usize && self.__group(end) == 0u64 { end += 1usize }
            if end - i > len {
                from = i
                len = end - i
            }
            i = end + 1usize
        }
        let digits = "0123456789abcdef".as_bytes()
        out.push('[')
        i = 0usize
        while i < 8usize {
            if i == from {
                out.push_str("::")
                i += len
                continue
            }
            if i > 0usize && i != from + len { out.push(':') }
            let n = self.__group(i)
            var shift = if n >= 4096u64 { 12u64 } else if n >= 256u64 { 8u64 } else if n >= 16u64 { 4u64 } else { 0u64 }
            loop {
                out.push(digits[((n >> shift) & 15u64).wrapping_to_usize()].to_char())
                if shift == 0u64 { break }
                shift -= 4u64
            }
            i += 1usize
        }
        out.push_str("]:")
        self.port.show(&out)
    }
}

/// A socket that waits for connections. Made by `io.tcp_listen`; closed when it is dropped.
pub type TcpListener {
    socket: usize,
    // The port of the tasks knows it. On Linux it never blocks then.
    evented: bool,
}

impl Drop for TcpListener {
    fn drop(inout self) {
        let _ = __net_close(self.socket)
    }
}

/// One end of a connection. Made by `io.tcp_connect` and `io.tcp_accept`; closed when it is
/// dropped, or by `io.tcp_close`, which also reports errors.
pub type TcpStream {
    socket: usize,
    evented: bool,
}

impl Drop for TcpStream {
    fn drop(inout self) {
        let _ = __net_close(self.socket)
    }
}

/// A socket for single messages, without a connection. Made by `io.udp_bind`; closed when it is dropped.
pub type UdpSocket {
    socket: usize,
    evented: bool,
}

impl Drop for UdpSocket {
    fn drop(inout self) {
        let _ = __net_close(self.socket)
    }
}
