use std::io::Write;

const IM: u32 = 139968;
const IA: u32 = 3877;
const IC: u32 = 29573;
const LINE_LEN: usize = 60;

const ALU: &[u8] = b"\
GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGG\
GAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGA\
CCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAAT\
ACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCA\
GCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGG\
AGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCC\
AGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA";

struct Rng {
    seed: u32,
}

impl Rng {
    fn new() -> Self {
        Self { seed: 42 }
    }
    #[inline]
    fn next_f64(&mut self) -> f64 {
        self.seed = (self.seed * IA + IC) % IM;
        (self.seed as f64) / (IM as f64)
    }
}

fn push_repeat(out: &mut Vec<u8>, header: &[u8], n: usize) {
    out.extend_from_slice(header);
    let alu_len = ALU.len();
    let mut pos = 0usize;
    let mut rem = n;
    while rem > 0 {
        let line = rem.min(LINE_LEN);
        for _ in 0..line {
            out.push(ALU[pos]);
            pos += 1;
            if pos == alu_len {
                pos = 0;
            }
        }
        out.push(b'\n');
        rem -= line;
    }
}

fn push_random(out: &mut Vec<u8>, header: &[u8], table: &[(u8, f64)], rng: &mut Rng, n: usize) {
    out.extend_from_slice(header);
    let mut rem = n;
    while rem > 0 {
        let line = rem.min(LINE_LEN);
        for _ in 0..line {
            let r = rng.next_f64();
            let mut ch = table[table.len() - 1].0;
            for &(b, p) in table {
                if r < p {
                    ch = b;
                    break;
                }
            }
            out.push(ch);
        }
        out.push(b'\n');
        rem -= line;
    }
}

fn build_comp_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    for i in 0..256 {
        t[i] = i as u8;
    }
    let pairs: &[(u8, u8)] = &[
        (b'A', b'T'), (b'a', b'T'),
        (b'C', b'G'), (b'c', b'G'),
        (b'G', b'C'), (b'g', b'C'),
        (b'T', b'A'), (b't', b'A'),
        (b'U', b'A'), (b'u', b'A'),
        (b'M', b'K'), (b'm', b'K'),
        (b'R', b'Y'), (b'r', b'Y'),
        (b'W', b'W'), (b'w', b'W'),
        (b'S', b'S'), (b's', b'S'),
        (b'Y', b'R'), (b'y', b'R'),
        (b'K', b'M'), (b'k', b'M'),
        (b'V', b'B'), (b'v', b'B'),
        (b'H', b'D'), (b'h', b'D'),
        (b'D', b'H'), (b'd', b'H'),
        (b'B', b'V'), (b'b', b'V'),
        (b'N', b'N'), (b'n', b'N'),
    ];
    for &(k, v) in pairs {
        t[k as usize] = v;
    }
    t
}

fn revcomp_in_place(buf: &mut [u8], table: &[u8; 256]) {
    if buf.is_empty() {
        return;
    }
    let mut lo = 0usize;
    let mut hi = buf.len() - 1;
    while lo <= hi {
        while lo <= hi && buf[lo] == b'\n' {
            lo += 1;
        }
        while lo <= hi && buf[hi] == b'\n' {
            if hi == 0 {
                return;
            }
            hi -= 1;
        }
        if lo > hi {
            break;
        }
        let a = table[buf[lo] as usize];
        let b = table[buf[hi] as usize];
        buf[lo] = b;
        buf[hi] = a;
        lo += 1;
        if hi == 0 {
            break;
        }
        hi -= 1;
    }
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1000);
    let fasta_only = std::env::args().nth(2).as_deref() == Some("fasta");

    let iub: [(u8, f64); 15] = [
        (b'a', 0.27),
        (b'c', 0.39),
        (b'g', 0.51),
        (b't', 0.78),
        (b'B', 0.80),
        (b'D', 0.82),
        (b'H', 0.84),
        (b'K', 0.86),
        (b'M', 0.88),
        (b'N', 0.90),
        (b'R', 0.92),
        (b'S', 0.94),
        (b'V', 0.96),
        (b'W', 0.98),
        (b'Y', 1.00),
    ];
    let homosapiens: [(u8, f64); 4] = [
        (b'a', 0.3029549426680),
        (b'c', 0.5009432431601),
        (b'g', 0.6984905497467),
        (b't', 1.0000000000000),
    ];

    let est = n * 10 + (n * 10) / LINE_LEN + 256;
    let mut buf = Vec::with_capacity(est);
    let mut rng = Rng::new();

    push_repeat(&mut buf, b">ONE Homo sapiens alu\n", n * 2);
    push_random(&mut buf, b">TWO IUB ambiguity codes\n", &iub, &mut rng, n * 3);
    push_random(&mut buf, b">THREE Homo sapiens frequency\n", &homosapiens, &mut rng, n * 5);

    if !fasta_only {
        let table = build_comp_table();
        let len = buf.len();
        let mut pos = 0usize;
        while pos < len {
            if buf[pos] == b'>' {
                while pos < len && buf[pos] != b'\n' {
                    pos += 1;
                }
                if pos < len {
                    pos += 1;
                }
                let seq_start = pos;
                while pos < len && buf[pos] != b'>' {
                    pos += 1;
                }
                revcomp_in_place(&mut buf[seq_start..pos], &table);
            } else {
                pos += 1;
            }
        }
    }

    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle.write_all(&buf).unwrap();
}
