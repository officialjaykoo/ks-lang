// TCP over IPv4. The calls are methods of `Io` (`io.tcp_connect(addr)`, `io.tcp_read(stream, buf)`),
// because all but the shortest of them wait. The types here own the sockets; `net_windows.ks`
// (`net_posix.ks` elsewhere) talks to the system.

/// An IPv4 address and a port.
pub type SocketAddr {
    // The first byte of the address is the lowest one, as in the `sockaddr_in` of the C API.
    ip: u32,
    port: u16,
}

impl SocketAddr {
    /// `SocketAddr.v4(127, 0, 0, 1, 8080)`. Port 0 lets the system choose one when listening.
    pub fn v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr {
        let ip = a.to_u32() | (b.to_u32() << 8u32) | (c.to_u32() << 16u32) | (d.to_u32() << 24u32)
        SocketAddr(ip: ip, port: port)
    }

    /// Reads `127.0.0.1:8080`. Host names are not looked up.
    pub fn try_parse(s: Str) -> Option[SocketAddr] {
        let text = s.as_bytes()
        var ip = 0u32
        var at = 0usize
        for i in 0u32..5u32 {
            // Four numbers of the address, then the port.
            let max = if i == 4u32 { 65535u32 } else { 255u32 }
            let start = at
            var n = 0u32
            while at < text.len() && text[at] >= 48u8 && text[at] <= 57u8 {
                n = n * 10u32 + (text[at] - 48u8).to_u32()
                at += 1usize
                if n > max {
                    return None
                }
            }
            if at == start || (at > start + 1usize && text[start] == 48u8) {
                return None
            }
            if i == 4u32 {
                return if at == text.len() { Some(SocketAddr(ip: ip, port: n.wrapping_to_u16())) } else { None }
            }
            if at == text.len() || text[at] != (if i == 3u32 { 58u8 } else { 46u8 }) {
                return None
            }
            at += 1usize
            ip |= n << (i * 8u32)
        }
        None
    }

    pub fn port(self) -> u16 {
        self.port
    }

    /// The first 8 bytes of a `sockaddr_in`; the other 8 are zero.
    fn to_raw(self) -> u64 {
        let port = self.port.to_u64()
        2u64 | ((port >> 8u64) << 16u64) | ((port & 255u64) << 24u64) | (self.ip.to_u64() << 32u64)
    }

    fn from_raw(raw: u64) -> SocketAddr {
        let port = (((raw >> 16u64) & 255u64) << 8u64) | ((raw >> 24u64) & 255u64)
        SocketAddr(ip: (raw >> 32u64).wrapping_to_u32(), port: port.wrapping_to_u16())
    }
}

impl Eq for SocketAddr {
    fn eq(self, rhs: SocketAddr) -> bool {
        self.ip == rhs.ip && self.port == rhs.port
    }
}

impl Show for SocketAddr {
    fn show(self, inout out: String) {
        for i in 0u32..4u32 {
            ((self.ip >> (i * 8u32)) & 255u32).show(&out)
            out.push(if i == 3u32 { ':' } else { '.' })
        }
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
