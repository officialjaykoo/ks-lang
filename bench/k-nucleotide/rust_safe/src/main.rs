use rustc_hash::FxHashMap;
use std::io::Write;

#[inline]
fn encode_base(b: u8) -> u8 {
    match b {
        b'a' | b'A' => 0,
        b'c' | b'C' => 1,
        b'g' | b'G' => 2,
        _ => 3,
    }
}

#[inline]
fn decode_base(code: u8) -> u8 {
    match code {
        0 => b'A',
        1 => b'C',
        2 => b'G',
        _ => b'T',
    }
}

fn decode_key(mut key: u64, k: usize) -> String {
    let mut buf = vec![0u8; k];
    for i in (0..k).rev() {
        buf[i] = decode_base((key & 3) as u8);
        key >>= 2;
    }
    String::from_utf8(buf).unwrap()
}

fn encode_pattern(pat: &str) -> u64 {
    pat.bytes()
        .fold(0u64, |acc, b| (acc << 2) | (encode_base(b) as u64))
}

fn count_kmers(seq: &[u8], k: usize) -> FxHashMap<u64, u32> {
    let mut map: FxHashMap<u64, u32> = FxHashMap::default();
    if seq.len() < k {
        return map;
    }
    let mask: u64 = if k == 32 { u64::MAX } else { (1u64 << (2 * k)) - 1 };
    let mut key: u64 = 0;
    for &b in &seq[..k] {
        key = (key << 2) | (b as u64);
    }
    *map.entry(key).or_insert(0) += 1;
    for &b in &seq[k..] {
        key = ((key << 2) | (b as u64)) & mask;
        *map.entry(key).or_insert(0) += 1;
    }
    map
}

fn write_frequencies(out: &mut String, seq: &[u8], k: usize) {
    let counts = count_kmers(seq, k);
    let total = (seq.len() + 1 - k) as f64;
    let mut items: Vec<(String, u32)> = counts
        .into_iter()
        .map(|(key, c)| (decode_key(key, k), c))
        .collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, count) in items {
        let pct = 100.0 * (count as f64) / total;
        let _ = std::fmt::Write::write_fmt(out, format_args!("{name} {pct:.3}\n"));
    }
    out.push('\n');
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: k-nucleotide <fasta-path>");
    let data = std::fs::read(&path).expect("read fasta file");

    // Locate `>THREE` header
    let marker = b">THREE";
    let start_pos = data
        .windows(marker.len())
        .position(|w| w == marker)
        .expect("missing >THREE header");
    let after_header = data[start_pos..]
        .iter()
        .position(|&b| b == b'\n')
        .map(|p| start_pos + p + 1)
        .unwrap_or(data.len());

    // Extract and 2-bit encode sequence bytes until next '>' or EOF
    let mut seq = Vec::with_capacity(data.len().saturating_sub(after_header));
    for &b in &data[after_header..] {
        if b == b'>' {
            break;
        }
        if b != b'\n' && b != b'\r' {
            seq.push(encode_base(b));
        }
    }

    let mut out = String::with_capacity(512);
    write_frequencies(&mut out, &seq, 1);
    write_frequencies(&mut out, &seq, 2);

    for pat in [
        "GGT",
        "GGTA",
        "GGTATT",
        "GGTATTTTAATT",
        "GGTATTTTAATTTATAGT",
    ] {
        let counts = count_kmers(&seq, pat.len());
        let key = encode_pattern(pat);
        let c = counts.get(&key).copied().unwrap_or(0);
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{c}\t{pat}\n"));
    }

    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle.write_all(out.as_bytes()).unwrap();
}
