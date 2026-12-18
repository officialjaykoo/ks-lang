type Stats {
    objects: u64,
    arrays: u64,
    strings: u64,
    numbers: u64,
    bools: u64,
    nulls: u64,
    str_bytes: u64,
}

fn build_str_table() -> Array[u8, 256] {
    // 0 = normal byte, 1 = '"' (end), 2 = '\' (escape), 3 = invalid control (< 0x20)
    var t: Array[u8, 256] = Array.filled(0u8)
    for i in 0..32 {
        t[i] = 3u8
    }
    t[34usize] = 1u8
    t[92usize] = 2u8
    t
}

comptime let STR_CLASS: Array[u8, 256] = build_str_table()

type Parser {
    pos: usize,
    stats: Stats,
}

impl Parser {
    fn new() -> Parser {
        Parser(
            pos: 0usize,
            stats: Stats(
                objects: 0u64,
                arrays: 0u64,
                strings: 0u64,
                numbers: 0u64,
                bools: 0u64,
                nulls: 0u64,
                str_bytes: 0u64,
            ),
        )
    }

    fn skip_ws(inout self, s: Slice[u8]) {
        var pos = self.pos
        let len = s.len()
        while pos < len {
            let b = s[pos]
            if b == 32u8 || b == 9u8 || b == 10u8 || b == 13u8 {
                pos += 1usize
            } else {
                break
            }
        }
        self.pos = pos
    }

    fn parse_hex4(inout self, s: Slice[u8]) -> u32 {
        let len = s.len()
        var pos = self.pos
        assert(pos + 4usize <= len)
        var acc: u32 = 0u32
        var i: usize = 0usize
        while i < 4usize {
            let b = s[pos]
            pos += 1usize
            let d: u32 = if b >= 48u8 && b <= 57u8 {
                (b - 48u8).to_u32()
            } else if b >= 65u8 && b <= 70u8 {
                (b - 55u8).to_u32()
            } else if b >= 97u8 && b <= 102u8 {
                (b - 87u8).to_u32()
            } else {
                assert(false)
                0u32
            }
            acc = acc * 16u32 + d
            i += 1usize
        }
        self.pos = pos
        acc
    }

    fn parse_string(inout self, s: Slice[u8]) {
        let len = s.len()
        var pos = self.pos
        assert(pos < len && s[pos] == 34u8)
        pos += 1usize
        let str_class = STR_CLASS
        var bytes: u64 = 0u64
        while pos < len {
            let b = s[pos]
            let cls = str_class[b.to_usize()]
            if cls == 0u8 {
                pos += 1usize
                bytes += 1u64
            } else if cls == 1u8 {
                self.pos = pos + 1usize
                self.stats.strings += 1u64
                self.stats.str_bytes += bytes
                return
            } else if cls == 2u8 {
                pos += 1usize
                assert(pos < len)
                let esc = s[pos]
                pos += 1usize
                if esc == 34u8 || esc == 92u8 || esc == 47u8 || esc == 98u8 || esc == 102u8 || esc == 110u8 || esc == 114u8 || esc == 116u8 {
                    bytes += 1u64
                } else if esc == 117u8 {
                    self.pos = pos
                    let cp = self.parse_hex4(s)
                    pos = self.pos
                    if cp < 0x80u32 {
                        bytes += 1u64
                    } else if cp < 0x800u32 {
                        bytes += 2u64
                    } else {
                        bytes += 3u64
                    }
                } else {
                    assert(false)
                }
            } else {
                assert(false)
            }
        }
        assert(false)
    }

    fn parse_number(inout self, s: Slice[u8]) {
        let len = s.len()
        var pos = self.pos
        if pos < len && s[pos] == 45u8 {
            pos += 1usize
        }
        assert(pos < len)
        let first = s[pos]
        if first == 48u8 {
            pos += 1usize
        } else {
            assert(first >= 49u8 && first <= 57u8)
            pos += 1usize
            while pos < len {
                let d = s[pos]
                if d >= 48u8 && d <= 57u8 {
                    pos += 1usize
                } else {
                    break
                }
            }
        }
        if pos < len && s[pos] == 46u8 {
            pos += 1usize
            assert(pos < len && s[pos] >= 48u8 && s[pos] <= 57u8)
            while pos < len {
                let d = s[pos]
                if d >= 48u8 && d <= 57u8 {
                    pos += 1usize
                } else {
                    break
                }
            }
        }
        if pos < len && (s[pos] == 101u8 || s[pos] == 69u8) {
            pos += 1usize
            if pos < len && (s[pos] == 43u8 || s[pos] == 45u8) {
                pos += 1usize
            }
            assert(pos < len && s[pos] >= 48u8 && s[pos] <= 57u8)
            while pos < len {
                let d = s[pos]
                if d >= 48u8 && d <= 57u8 {
                    pos += 1usize
                } else {
                    break
                }
            }
        }
        self.pos = pos
        self.stats.numbers += 1u64
    }

    fn parse_array(inout self, s: Slice[u8]) {
        let len = s.len()
        self.pos += 1usize
        self.stats.arrays += 1u64
        self.skip_ws(s)
        if self.pos < len && s[self.pos] == 93u8 {
            self.pos += 1usize
            return
        }
        loop {
            self.parse_value(s)
            self.skip_ws(s)
            assert(self.pos < len)
            let b = s[self.pos]
            if b == 44u8 {
                self.pos += 1usize
                self.skip_ws(s)
            } else if b == 93u8 {
                self.pos += 1usize
                return
            } else {
                assert(false)
            }
        }
    }

    fn parse_object(inout self, s: Slice[u8]) {
        let len = s.len()
        self.pos += 1usize
        self.stats.objects += 1u64
        self.skip_ws(s)
        if self.pos < len && s[self.pos] == 125u8 {
            self.pos += 1usize
            return
        }
        loop {
            self.parse_string(s)
            self.skip_ws(s)
            assert(self.pos < len && s[self.pos] == 58u8)
            self.pos += 1usize
            self.skip_ws(s)
            self.parse_value(s)
            self.skip_ws(s)
            assert(self.pos < len)
            let b = s[self.pos]
            if b == 44u8 {
                self.pos += 1usize
                self.skip_ws(s)
            } else if b == 125u8 {
                self.pos += 1usize
                return
            } else {
                assert(false)
            }
        }
    }

    fn parse_value(inout self, s: Slice[u8]) {
        let len = s.len()
        self.skip_ws(s)
        assert(self.pos < len)
        let b = s[self.pos]
        if b == 123u8 {
            self.parse_object(s)
        } else if b == 91u8 {
            self.parse_array(s)
        } else if b == 34u8 {
            self.parse_string(s)
        } else if b == 116u8 {
            assert(self.pos + 4usize <= len && s[self.pos + 1usize] == 114u8 && s[self.pos + 2usize] == 117u8 && s[self.pos + 3usize] == 101u8)
            self.pos += 4usize
            self.stats.bools += 1u64
        } else if b == 102u8 {
            assert(self.pos + 5usize <= len && s[self.pos + 1usize] == 97u8 && s[self.pos + 2usize] == 108u8 && s[self.pos + 3usize] == 115u8 && s[self.pos + 4usize] == 101u8)
            self.pos += 5usize
            self.stats.bools += 1u64
        } else if b == 110u8 {
            assert(self.pos + 4usize <= len && s[self.pos + 1usize] == 117u8 && s[self.pos + 2usize] == 108u8 && s[self.pos + 3usize] == 108u8)
            self.pos += 4usize
            self.stats.nulls += 1u64
        } else {
            self.parse_number(s)
        }
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    assert(args.len() >= 2usize)
    let path = args[1usize]
    let iters = arg_i64(2, 1).to_usize()
    let raw = io.read_file(path.as_str()).unwrap()
    let raw_slice = raw.as_bytes()

    var last_stats = Stats(
        objects: 0u64,
        arrays: 0u64,
        strings: 0u64,
        numbers: 0u64,
        bools: 0u64,
        nulls: 0u64,
        str_bytes: 0u64,
    )
    var it: usize = 0usize
    while it < iters {
        // Zero-copy UTF-8 validation via SWAR fast path (no 103 MB copy per iteration).
        let text = Str.from_utf8(raw_slice).unwrap()
        let bytes = text.as_bytes()

        var p = Parser.new()
        p.parse_value(bytes)
        p.skip_ws(bytes)
        assert(p.pos == bytes.len())
        last_stats = p.stats
        it += 1usize
    }

    let st = last_stats
    let out = f"objects={st.objects} arrays={st.arrays} strings={st.strings} numbers={st.numbers} bools={st.bools} nulls={st.nulls} str_bytes={st.str_bytes}\n".to_string()
    io.print(out.as_str())
}
