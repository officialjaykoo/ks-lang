// Rust-best for `k-nucleotide`: one hash map per k-mer length, as in the other programs. The map is written
// for this program: linear probing over words of 8 bytes that hold key and count, and the slots of the next
// k-mers are prefetched.

use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
use std::fmt::Write;

const COUNT_BITS: u32 = 28;
const COUNT: u64 = (1 << COUNT_BITS) - 1;
/// K-mers between the prefetch of a slot and its update.
const AHEAD: usize = 16;

/// Base codes 0 to 3, for the letters of both cases; all others count as `T`.
const CODES: [u8; 256] = {
    let mut t = [3u8; 256];
    t[b'a' as usize] = 0;
    t[b'A' as usize] = 0;
    t[b'c' as usize] = 1;
    t[b'C' as usize] = 1;
    t[b'g' as usize] = 2;
    t[b'G' as usize] = 2;
    t
};

/// `key << COUNT_BITS | count`; 0 is a free slot, as no count is 0.
struct Counts {
    slots: Vec<u64>,
    shift: u32,
    free: usize,
}

impl Counts {
    /// Room for half of `1 << bits` keys.
    fn new(bits: u32) -> Counts {
        Counts { slots: vec![0; 1 << bits], shift: 64 - bits, free: 1 << (bits - 1) }
    }

    fn slot(&self, key: u64) -> usize {
        (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> self.shift) as usize
    }

    /// Adds the count of `entry` to that of its key.
    #[inline(always)]
    fn add(&mut self, entry: u64) {
        let mask = self.slots.len() - 1;
        let mut i = self.slot(entry >> COUNT_BITS);
        loop {
            // SAFETY: `slot` gives less than `slots.len()`, a power of 2, and `mask` keeps it so.
            let s = unsafe { self.slots.get_unchecked_mut(i) };
            // The same key: only bits of the count differ. A free slot is told from key 0 by its count.
            if (*s ^ entry) >> COUNT_BITS == 0 && *s != 0 {
                *s += entry & COUNT;
                return;
            }
            if *s == 0 {
                *s = entry;
                self.free -= 1;
                if self.free == 0 {
                    self.grow();
                }
                return;
            }
            i = (i + 1) & mask;
        }
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let old = std::mem::replace(self, Counts::new(64 - self.shift + 1));
        for (i, &s) in old.slots.iter().enumerate() {
            if let Some(&next) = old.slots.get(i + AHEAD) {
                self.prefetch(next >> COUNT_BITS);
            }
            if s != 0 {
                self.add(s);
            }
        }
    }

    #[inline(always)]
    fn prefetch(&self, key: u64) {
        // SAFETY: a prefetch never faults.
        unsafe { _mm_prefetch::<_MM_HINT_T0>(self.slots.as_ptr().wrapping_add(self.slot(key)).cast()) };
    }

    fn get(&self, key: u64) -> u64 {
        let mut i = self.slot(key);
        while self.slots[i] != 0 {
            if self.slots[i] >> COUNT_BITS == key {
                return self.slots[i] & COUNT;
            }
            i = (i + 1) & (self.slots.len() - 1);
        }
        0
    }
}

fn count_kmers(seq: &[u8], k: usize) -> Counts {
    assert!(k >= 1 && 2 * k as u32 + COUNT_BITS <= 64 && seq.len() as u64 <= COUNT);
    let mut map = Counts::new((2 * k as u32 + 2).min(16));
    if seq.len() < k {
        return map;
    }
    let mask = (1u64 << (2 * k)) - 1;
    // `ahead` is the k-mer whose slot is prefetched, `key` the one that is counted.
    let roll = |key: u64, b: u8| (key << 2 | b as u64) & mask;
    let mut key = seq[..k - 1].iter().fold(0, |key, &b| roll(key, b));
    let last = &seq[k - 1..];
    if k <= 6 {
        for &b in last {
            key = roll(key, b);
            map.add(key << COUNT_BITS | 1);
        }
        return map;
    }
    let mut ahead = last.iter().take(AHEAD).fold(key, |key, &b| roll(key, b));
    let front = last.len().saturating_sub(AHEAD);
    for (&b, &a) in last.iter().zip(&last[last.len() - front..]) {
        key = roll(key, b);
        ahead = roll(ahead, a);
        map.prefetch(ahead);
        map.add(key << COUNT_BITS | 1);
    }
    for &b in &last[front..] {
        key = roll(key, b);
        map.add(key << COUNT_BITS | 1);
    }
    map
}

fn write_frequencies(out: &mut String, seq: &[u8], k: usize) {
    let counts = count_kmers(seq, k);
    let total = (seq.len() + 1 - k) as f64;
    let mut items: Vec<(u64, u64)> =
        counts.slots.iter().filter(|&&s| s != 0).map(|&s| (s >> COUNT_BITS, s & COUNT)).collect();
    // The order of the codes is that of the letters.
    items.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    for (key, count) in items {
        for i in (0..k).rev() {
            out.push(b"ACGT"[(key >> (2 * i)) as usize & 3] as char);
        }
        writeln!(out, " {:.3}", 100.0 * count as f64 / total).unwrap();
    }
    out.push('\n');
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: k-nucleotide <fasta-path>");
    let data = std::fs::read(&path).expect("read fasta file");
    let start = memchr::memmem::find(&data, b">THREE").expect("missing >THREE header");
    let start = memchr::memchr(b'\n', &data[start..]).map_or(data.len(), |p| start + p + 1);
    let end = memchr::memchr(b'>', &data[start..]).map_or(data.len(), |p| start + p);

    let mut seq = Vec::with_capacity(end - start);
    for line in data[start..end].split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        seq.extend(line.iter().map(|&b| CODES[b as usize]));
    }

    let mut out = String::new();
    write_frequencies(&mut out, &seq, 1);
    write_frequencies(&mut out, &seq, 2);
    for pat in ["GGT", "GGTA", "GGTATT", "GGTATTTTAATT", "GGTATTTTAATTTATAGT"] {
        let key = pat.bytes().fold(0u64, |key, b| key << 2 | CODES[b as usize] as u64);
        writeln!(out, "{}\t{pat}", count_kmers(&seq, pat.len()).get(key)).unwrap();
    }
    print!("{out}");
}
