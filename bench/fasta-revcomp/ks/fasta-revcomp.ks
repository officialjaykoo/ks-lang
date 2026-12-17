comptime let IM: u32 = 139968u32
comptime let IA: u32 = 3877u32
comptime let IC: u32 = 29573u32
comptime let LINE_LEN: usize = 60usize

type Rng {
    seed: u32,
}

impl Rng {
    pub fn new() -> Rng {
        Rng(seed: 42u32)
    }

    pub fn next_f64(inout self) -> f64 {
        self.seed = (self.seed * IA + IC) % IM
        self.seed.to_f64() / IM.to_f64()
    }
}

fn push_str_bytes(inout out: Bytes, s: Str) {
    for b in s.bytes() {
        out.push(b)
    }
}

fn push_repeat(inout out: Bytes, header: Str, n: usize) {
    push_str_bytes(&out, header)
    let alu: Str = "GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGGGAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGACCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAATACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCAGCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGGAGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCCAGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA"
    let alu_bytes = alu.as_bytes()
    let alu_len = alu_bytes.len()
    var pos: usize = 0usize
    var rem: usize = n
    while rem > 0usize {
        let line = if rem < LINE_LEN { rem } else { LINE_LEN }
        var i: usize = 0usize
        while i < line {
            out.push(alu_bytes[pos])
            pos += 1usize
            if pos == alu_len {
                pos = 0usize
            }
            i += 1usize
        }
        out.push(10u8)
        rem -= line
    }
}

fn push_random_iub(inout out: Bytes, header: Str, inout rng: Rng, n: usize) {
    push_str_bytes(&out, header)
    let chars: Array[u8, 15] = [
        97u8, 99u8, 103u8, 116u8,
        66u8, 68u8, 72u8, 75u8, 77u8, 78u8, 82u8, 83u8, 86u8, 87u8, 89u8,
    ]
    let probs: Array[f64, 15] = [
        0.27, 0.39, 0.51, 0.78,
        0.80, 0.82, 0.84, 0.86, 0.88, 0.90, 0.92, 0.94, 0.96, 0.98, 1.00,
    ]
    var rem: usize = n
    while rem > 0usize {
        let line = if rem < LINE_LEN { rem } else { LINE_LEN }
        var i: usize = 0usize
        while i < line {
            let r = rng.next_f64()
            var ch = chars[14usize]
            for j in 0..15 {
                if r < probs[j] {
                    ch = chars[j]
                    break
                }
            }
            out.push(ch)
            i += 1usize
        }
        out.push(10u8)
        rem -= line
    }
}

fn push_random_hs(inout out: Bytes, header: Str, inout rng: Rng, n: usize) {
    push_str_bytes(&out, header)
    let chars: Array[u8, 4] = [97u8, 99u8, 103u8, 116u8]
    let probs: Array[f64, 4] = [
        0.3029549426680,
        0.5009432431601,
        0.6984905497467,
        1.0000000000000,
    ]
    var rem: usize = n
    while rem > 0usize {
        let line = if rem < LINE_LEN { rem } else { LINE_LEN }
        var i: usize = 0usize
        while i < line {
            let r = rng.next_f64()
            var ch = chars[3usize]
            for j in 0..4 {
                if r < probs[j] {
                    ch = chars[j]
                    break
                }
            }
            out.push(ch)
            i += 1usize
        }
        out.push(10u8)
        rem -= line
    }
}

fn build_comp_table() -> Array[u8, 256] {
    var t: Array[u8, 256] = Array.filled(0u8)
    for i in 0..256 {
        t[i] = i.wrapping_to_u8()
    }
    t[65usize] = 84u8
    t[97usize] = 84u8
    t[67usize] = 71u8
    t[99usize] = 71u8
    t[71usize] = 67u8
    t[103usize] = 67u8
    t[84usize] = 65u8
    t[116usize] = 65u8
    t[85usize] = 65u8
    t[117usize] = 65u8
    t[77usize] = 75u8
    t[109usize] = 75u8
    t[82usize] = 89u8
    t[114usize] = 89u8
    t[87usize] = 87u8
    t[119usize] = 87u8
    t[83usize] = 83u8
    t[115usize] = 83u8
    t[89usize] = 82u8
    t[121usize] = 82u8
    t[75usize] = 77u8
    t[107usize] = 77u8
    t[86usize] = 66u8
    t[118usize] = 66u8
    t[72usize] = 68u8
    t[104usize] = 68u8
    t[68usize] = 72u8
    t[100usize] = 72u8
    t[66usize] = 86u8
    t[98usize] = 86u8
    t[78usize] = 78u8
    t[110usize] = 78u8
    t
}

fn revcomp_range(inout buf: Bytes, start: usize, end: usize, table: Array[u8, 256]) {
    if start >= end {
        return
    }
    var s = buf.as_slice_mut()
    var lo = start
    var hi = end - 1usize
    while lo <= hi {
        while lo <= hi && s[lo] == 10u8 {
            lo += 1usize
        }
        while lo <= hi && s[hi] == 10u8 {
            if hi == 0usize {
                return
            }
            hi -= 1usize
        }
        if lo > hi {
            break
        }
        let a = table[s[lo].to_usize()]
        let b = table[s[hi].to_usize()]
        s[lo] = b
        s[hi] = a
        lo += 1usize
        if hi == 0usize {
            break
        }
        hi -= 1usize
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = arg_i64(1, 1000).to_usize()
    let fasta_only = args.len() >= 3usize && args[2usize].as_str() == "fasta"

    let est = n * 10usize + (n * 10usize) / LINE_LEN + 256usize
    var buf = Bytes.with_capacity(est)
    var rng = Rng.new()

    push_repeat(&buf, ">ONE Homo sapiens alu\n", n * 2usize)
    push_random_iub(&buf, ">TWO IUB ambiguity codes\n", &rng, n * 3usize)
    push_random_hs(&buf, ">THREE Homo sapiens frequency\n", &rng, n * 5usize)

    if !fasta_only {
        let table = comptime { build_comp_table() }
        let len = buf.len()
        var pos: usize = 0usize
        while pos < len {
            if buf[pos] == 62u8 {
                while pos < len && buf[pos] != 10u8 {
                    pos += 1usize
                }
                if pos < len {
                    pos += 1usize
                }
                let seq_start = pos
                while pos < len && buf[pos] != 62u8 {
                    pos += 1usize
                }
                revcomp_range(&buf, seq_start, pos, table)
            } else {
                pos += 1usize
            }
        }
    }

    // Validate UTF-8 and print in 64 KiB chunks (zero-copy transfer from Bytes to String).
    let text = String.try_from_utf8(move buf).unwrap()
    let s = text.as_str()
    let total = s.byte_len()
    var off: usize = 0usize
    while off < total {
        var end = off + 65536usize
        if end > total {
            end = total
        }
        io.print(s[off..end])
        off = end
    }
}
