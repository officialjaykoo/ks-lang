type FreqEntry {
    name: String,
    count: u32,
}

impl Copyable for FreqEntry {
    fn copy(self) -> FreqEntry {
        FreqEntry(name: self.name.copy(), count: self.count)
    }
}

fn encode_base(b: u8) -> u8 {
    if b == 97u8 || b == 65u8 {
        0u8
    } else if b == 99u8 || b == 67u8 {
        1u8
    } else if b == 103u8 || b == 71u8 {
        2u8
    } else {
        3u8
    }
}

fn decode_base(code: u8) -> char {
    if code == 0u8 {
        'A'
    } else if code == 1u8 {
        'C'
    } else if code == 2u8 {
        'G'
    } else {
        'T'
    }
}

fn decode_key(key: u64, k: usize) -> String {
    let mut out = String.with_capacity(k);
    let mut i: usize = k;
    while i > 0usize {
        i -= 1usize;
        let shift = (i * 2usize).to_u64();
        let code = key.shr(shift).bit_and(3u64).wrapping_to_u8();
        out.push(decode_base(code))
    }
    out
}

fn encode_pattern(pat: Str) -> u64 {
    pat.bytes().fold(0u64, fn(acc: u64, b: u8) -> u64 => acc.shl(2u64).bit_or(encode_base(b).to_u64()))
}

fn count_kmers(seq: Slice[u8], k: usize) -> Map[u64, u32] {
    let mut map = Map[u64, u32].new();
    if seq.len() < k {
        return map
    }
    let mask = (1u64).shl((2usize * k).to_u64()) - 1u64;
    let mut key: u64 = 0u64;
    for b in seq[..k].iter() {
        key = key.shl(2u64).bit_or(b.to_u64());
    }
    map.update(key, 0u32, fn(c: u32) -> u32 => c + 1u32);
    for b in seq[k..].iter() {
        key = key.shl(2u64).bit_or(b.to_u64()).bit_and(mask);
        map.update(key, 0u32, fn(c: u32) -> u32 => c + 1u32)
    }
    map
}

fn write_frequencies(inout out: String, seq: Slice[u8], k: usize) {
    let counts = count_kmers(seq, k);
    let total = (seq.len() + 1usize - k).to_f64();
    let mut items = List[FreqEntry].with_capacity(counts.len());
    for (key, c) in counts.iter() {
        items.push(FreqEntry(name: decode_key(key, k), count: c))
    }
    items.sort_by(fn(a: FreqEntry, b: FreqEntry) -> bool {
        if a.count != b.count {
            a.count > b.count
        } else {
            a.name < b.name
        }
    });
    for entry in items.iter() {
        let pct = 100.0 * entry.count.to_f64() / total;
        out.write_format(f"{entry.name} {pct:.3}\n")
    }
    out.push('\n')
}

fn write_count(inout out: String, seq: Slice[u8], pat: Str) {
    let counts = count_kmers(seq, pat.byte_len());
    let key = encode_pattern(pat);
    let c = counts.get(key).unwrap_or(0u32);
    out.write_format(f"{c}\t{pat}\n")
}

fn main() {
    let io = BlockingIo.new();
    let args = io.args();
    assert(args.len() >= 2usize);
    let path = args[1usize];
    let data = io.read_file(path.as_str()).unwrap();
    let raw = data.as_bytes();

    // Locate `>THREE` header
    let start_pos = data.find(">THREE").unwrap();
    let mut pos = start_pos;
    while pos < raw.len() && raw[pos] != 10u8 {
        pos += 1usize;
    }
    if pos < raw.len() {
        pos += 1usize;
    }

    // Extract and 2-bit encode sequence bytes until next '>' or EOF
    let mut seq = Bytes.with_capacity(raw.len() - pos);
    for b in raw[pos..].iter() {
        if b == 62u8 {
            break
        }
        if b != 10u8 && b != 13u8 {
            seq.push(encode_base(b))
        }
    }

    let mut out = String.with_capacity(512usize);
    let seq_view = seq.as_slice();
    write_frequencies(&out, seq_view, 1usize);
    write_frequencies(&out, seq_view, 2usize);

    write_count(&out, seq_view, "GGT");
    write_count(&out, seq_view, "GGTA");
    write_count(&out, seq_view, "GGTATT");
    write_count(&out, seq_view, "GGTATTTTAATT");
    write_count(&out, seq_view, "GGTATTTTAATTTATAGT");
    io.print(out.as_str())
}
