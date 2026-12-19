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
    let mut t: Array[u8, 256] = Array.filled(0u8);
    for i in 0..32 {
        t[i] = 3u8;
    }
    t[34usize] = 1u8;
    t[92usize] = 2u8;
    t
}

comptime let STR_CLASS: Array[u8, 256] = build_str_table();

fn build_pow10_table() -> Array[f64, 23] {
    let mut t: Array[f64, 23] = Array.filled(1.0);
    let mut v: f64 = 1.0;
    for i in 0..23 {
        t[i] = v;
        v = v * 10.0;
    }
    t
}

comptime let POW10: Array[f64, 23] = build_pow10_table();

type Parser {
    pos: usize,
    stats: Stats,
    scratch: Bytes,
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
            scratch: Bytes.with_capacity(256usize),
        )
    }

    fn skip_ws(inout self, s: Slice[u8]) {
        let mut pos = self.pos;
        let len = s.len();
        while pos < len {
            let b = s[pos];
            if b == 32u8 || b == 9u8 || b == 10u8 || b == 13u8 {
                pos += 1usize;
            } else {
                break
            }
        }
        self.pos = pos;
    }

    fn parse_hex4(inout self, s: Slice[u8]) -> u32 {
        let len = s.len();
        let mut pos = self.pos;
        assert(pos + 4usize <= len);
        let mut acc: u32 = 0u32;
        let mut i: usize = 0usize;
        while i < 4usize {
            let b = s[pos];
            pos += 1usize;
            let d: u32 = if b >= 48u8 && b <= 57u8 {
                (b - 48u8).to_u32()
            } else if b >= 65u8 && b <= 70u8 {
                (b - 55u8).to_u32()
            } else if b >= 97u8 && b <= 102u8 {
                (b - 87u8).to_u32()
            } else {
                assert(false);
                0u32
            };
            acc = acc * 16u32 + d;
            i += 1usize;
        }
        self.pos = pos;
        acc
    }

    fn push_utf8(inout self, cp: u32) {
        if cp < 0x80u32 {
            self.scratch.push(cp.wrapping_to_u8())
        } else if cp < 0x800u32 {
            self.scratch.push((0xC0u32 + cp / 64u32).wrapping_to_u8());
            self.scratch.push((0x80u32 + cp % 64u32).wrapping_to_u8())
        } else if cp < 0x10000u32 {
            self.scratch.push((0xE0u32 + cp / 4096u32).wrapping_to_u8());
            self.scratch.push((0x80u32 + (cp / 64u32) % 64u32).wrapping_to_u8());
            self.scratch.push((0x80u32 + cp % 64u32).wrapping_to_u8())
        } else {
            self.scratch.push((0xF0u32 + cp / 262144u32).wrapping_to_u8());
            self.scratch.push((0x80u32 + (cp / 4096u32) % 64u32).wrapping_to_u8());
            self.scratch.push((0x80u32 + (cp / 64u32) % 64u32).wrapping_to_u8());
            self.scratch.push((0x80u32 + cp % 64u32).wrapping_to_u8())
        }
    }

    fn parse_string_escaped(inout self, s: Slice[u8], start: usize, first_esc: usize) {
        let len = s.len();
        let str_class = STR_CLASS;
        self.scratch.clear();
        if first_esc > start {
            self.scratch.push_slice(s[start..first_esc])
        }
        let mut pos = first_esc;
        let mut chunk_start = first_esc;
        while pos < len {
            let b = s[pos];
            let cls = str_class[b.to_usize()];
            if cls == 0u8 {
                pos += 1usize;
            } else if cls == 1u8 {
                if pos > chunk_start {
                    self.scratch.push_slice(s[chunk_start..pos])
                }
                self.pos = pos + 1usize;
                self.stats.strings += 1u64;
                self.stats.str_bytes += self.scratch.len().to_u64();
                return
            } else if cls == 2u8 {
                if pos > chunk_start {
                    self.scratch.push_slice(s[chunk_start..pos])
                }
                pos += 1usize;
                assert(pos < len);
                let esc = s[pos];
                pos += 1usize;
                if esc == 34u8 {
                    self.scratch.push(34u8)
                } else if esc == 92u8 {
                    self.scratch.push(92u8)
                } else if esc == 47u8 {
                    self.scratch.push(47u8)
                } else if esc == 98u8 {
                    self.scratch.push(8u8)
                } else if esc == 102u8 {
                    self.scratch.push(12u8)
                } else if esc == 110u8 {
                    self.scratch.push(10u8)
                } else if esc == 114u8 {
                    self.scratch.push(13u8)
                } else if esc == 116u8 {
                    self.scratch.push(9u8)
                } else if esc == 117u8 {
                    self.pos = pos;
                    let mut cp = self.parse_hex4(s);
                    pos = self.pos;
                    if cp >= 0xD800u32 && cp <= 0xDBFFu32 {
                        assert(pos + 2usize <= len && s[pos] == 92u8 && s[pos + 1usize] == 117u8);
                        self.pos = pos + 2usize;
                        let low = self.parse_hex4(s);
                        pos = self.pos;
                        assert(low >= 0xDC00u32 && low <= 0xDFFFu32);
                        cp = 0x10000u32 + ((cp - 0xD800u32) * 1024u32) + (low - 0xDC00u32);
                    } else {
                        assert(!(cp >= 0xDC00u32 && cp <= 0xDFFFu32))
                    }
                    self.push_utf8(cp)
                } else {
                    assert(false)
                }
                chunk_start = pos;
            } else {
                assert(false)
            }
        }
        assert(false)
    }

    fn parse_string(inout self, s: Slice[u8]) {
        let len = s.len();
        let mut pos = self.pos;
        assert(pos < len && s[pos] == 34u8);
        pos += 1usize;
        let start = pos;
        let str_class = STR_CLASS;
        while pos < len {
            let b = s[pos];
            let cls = str_class[b.to_usize()];
            if cls == 0u8 {
                pos += 1usize;
            } else if cls == 1u8 {
                self.pos = pos + 1usize;
                self.stats.strings += 1u64;
                self.stats.str_bytes += (pos - start).to_u64();
                return
            } else if cls == 2u8 {
                self.parse_string_escaped(s, start, pos);
                return
            } else {
                assert(false)
            }
        }
        assert(false)
    }

    fn parse_number(inout self, s: Slice[u8]) {
        let len = s.len();
        let mut pos = self.pos;
        let mut neg = false;
        if pos < len && s[pos] == 45u8 {
            neg = true;
            pos += 1usize;
        }
        assert(pos < len);
        let mut significand: u64 = 0u64;
        let mut overflow = false;
        let first = s[pos];
        if first == 48u8 {
            pos += 1usize;
        } else {
            assert(first >= 49u8 && first <= 57u8);
            significand = (first - 48u8).to_u64();
            pos += 1usize;
            while pos < len {
                let d = s[pos];
                if d >= 48u8 && d <= 57u8 {
                    let digit = (d - 48u8).to_u64();
                    if significand <= 1844674407370955161u64 {
                        significand = significand * 10u64 + digit;
                    } else {
                        overflow = true;
                    }
                    pos += 1usize;
                } else {
                    break
                }
            }
        }
        let mut is_float = false;
        let mut frac_digits: i64 = 0;
        if pos < len && s[pos] == 46u8 {
            is_float = true;
            pos += 1usize;
            assert(pos < len && s[pos] >= 48u8 && s[pos] <= 57u8);
            while pos < len {
                let d = s[pos];
                if d >= 48u8 && d <= 57u8 {
                    let digit = (d - 48u8).to_u64();
                    if significand <= 900719925474099u64 {
                        significand = significand * 10u64 + digit;
                        frac_digits += 1;
                    }
                    pos += 1usize;
                } else {
                    break
                }
            }
        }
        let mut exp_val: i64 = 0;
        if pos < len && (s[pos] == 101u8 || s[pos] == 69u8) {
            is_float = true;
            pos += 1usize;
            let mut exp_neg = false;
            if pos < len && (s[pos] == 43u8 || s[pos] == 45u8) {
                exp_neg = s[pos] == 45u8;
                pos += 1usize;
            }
            assert(pos < len && s[pos] >= 48u8 && s[pos] <= 57u8);
            while pos < len {
                let d = s[pos];
                if d >= 48u8 && d <= 57u8 {
                    if exp_val < 10000 {
                        exp_val = exp_val * 10 + (d - 48u8).to_i64();
                    }
                    pos += 1usize;
                } else {
                    break
                }
            }
            if exp_neg {
                exp_val = -exp_val;
            }
        }
        if is_float || overflow {
            let pow10 = POW10;
            let mut fv: f64 = significand.to_f64();
            let mut total_exp = exp_val - frac_digits;
            if total_exp >= 0 {
                while total_exp > 22 {
                    fv = fv * 1.0e22;
                    total_exp -= 22;
                }
                fv = fv * pow10[total_exp.to_usize()];
            } else {
                let mut neg_exp = -total_exp;
                while neg_exp > 22 {
                    fv = fv / 1.0e22;
                    neg_exp -= 22;
                }
                fv = fv / pow10[neg_exp.to_usize()];
            }
            if neg {
                fv = -fv;
            }
            assert(fv == fv)
        } else if neg {
            assert(significand <= 9223372036854775808u64)
        }
        self.pos = pos;
        self.stats.numbers += 1u64;
    }

    fn parse_array(inout self, s: Slice[u8]) {
        let len = s.len();
        self.pos += 1usize;
        self.stats.arrays += 1u64;
        self.skip_ws(s);
        if self.pos < len && s[self.pos] == 93u8 {
            self.pos += 1usize;
            return
        }
        loop {
            self.parse_value(s);
            self.skip_ws(s);
            assert(self.pos < len);
            let b = s[self.pos];
            if b == 44u8 {
                self.pos += 1usize;
                self.skip_ws(s)
            } else if b == 93u8 {
                self.pos += 1usize;
                return
            } else {
                assert(false)
            }
        }
    }

    fn parse_object(inout self, s: Slice[u8]) {
        let len = s.len();
        self.pos += 1usize;
        self.stats.objects += 1u64;
        self.skip_ws(s);
        if self.pos < len && s[self.pos] == 125u8 {
            self.pos += 1usize;
            return
        }
        loop {
            self.parse_string(s);
            self.skip_ws(s);
            assert(self.pos < len && s[self.pos] == 58u8);
            self.pos += 1usize;
            self.skip_ws(s);
            self.parse_value(s);
            self.skip_ws(s);
            assert(self.pos < len);
            let b = s[self.pos];
            if b == 44u8 {
                self.pos += 1usize;
                self.skip_ws(s)
            } else if b == 125u8 {
                self.pos += 1usize;
                return
            } else {
                assert(false)
            }
        }
    }

    fn parse_value(inout self, s: Slice[u8]) {
        let len = s.len();
        self.skip_ws(s);
        assert(self.pos < len);
        let b = s[self.pos];
        if b == 123u8 {
            self.parse_object(s)
        } else if b == 91u8 {
            self.parse_array(s)
        } else if b == 34u8 {
            self.parse_string(s)
        } else if b == 116u8 {
            assert(self.pos + 4usize <= len && s[self.pos + 1usize] == 114u8 && s[self.pos + 2usize] == 117u8 && s[self.pos + 3usize] == 101u8);
            self.pos += 4usize;
            self.stats.bools += 1u64;
        } else if b == 102u8 {
            assert(self.pos + 5usize <= len && s[self.pos + 1usize] == 97u8 && s[self.pos + 2usize] == 108u8 && s[self.pos + 3usize] == 115u8 && s[self.pos + 4usize] == 101u8);
            self.pos += 5usize;
            self.stats.bools += 1u64;
        } else if b == 110u8 {
            assert(self.pos + 4usize <= len && s[self.pos + 1usize] == 117u8 && s[self.pos + 2usize] == 108u8 && s[self.pos + 3usize] == 108u8);
            self.pos += 4usize;
            self.stats.nulls += 1u64;
        } else {
            self.parse_number(s)
        }
    }
}

fn main() {
    let io = BlockingIo.new();
    let args = io.args();
    assert(args.len() >= 2usize);
    let path = args[1usize];
    let iters = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(1usize) } else { 1usize };
    let raw = io.read_file(path.as_str()).unwrap();
    let raw_slice = raw.as_bytes();

    let mut last_stats = Stats(
        objects: 0u64,
        arrays: 0u64,
        strings: 0u64,
        numbers: 0u64,
        bools: 0u64,
        nulls: 0u64,
        str_bytes: 0u64,
    );
    let mut it: usize = 0usize;
    while it < iters {
        // Zero-copy UTF-8 validation via SWAR fast path (no 103 MB copy per iteration).
        let text = Str.from_utf8(raw_slice).unwrap();
        let bytes = text.as_bytes();

        let mut p = Parser.new();
        p.parse_value(bytes);
        p.skip_ws(bytes);
        assert(p.pos == bytes.len());
        last_stats = p.stats;
        it += 1usize;
    }

    let st = last_stats;
    let out = f"objects={st.objects} arrays={st.arrays} strings={st.strings} numbers={st.numbers} bools={st.bools} nulls={st.nulls} str_bytes={st.str_bytes}\n".to_string();
    io.print(out.as_str())
}
