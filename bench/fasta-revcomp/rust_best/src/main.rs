//! The method of `pado/fasta_revcomp_simd.pa` with AVX2 intrinsics: 16 seeds at a time that jump ahead
//! by a block, integer limits for each lane, and lines of 60 letters as whole blocks. The comments
//! there say why it works.

use std::arch::x86_64::*;
use std::io::Write;

const IM: u32 = 139968;
const IA: u32 = 3877;
const IC: u32 = 29573;
const LINE: usize = 60;
const ROW: usize = LINE + 1;
/// A line is written as 64 bytes.
const PAD: usize = 64;
/// After this many steps a seed is the same but for a constant that is added.
const BLOCK: usize = 11664;
const HALF: usize = BLOCK / 2;
/// A line reads 32 seeds from below `HALF` on, or one later.
const TABLE: usize = HALF + 64;
const OUT: usize = 65536;
/// A seed is kept as `s / 4 - MID`, from -17496 to 17495.
const MID: i32 = 17496;
const SEEDS: i32 = 34992;

const ALU: &[u8] = b"\
GGCCGGGCGCGGTGGCTCACGCCTGTAATCCCAGCACTTTGG\
GAGGCCGAGGCGGGCGGATCACCTGAGGTCAGGAGTTCGAGA\
CCAGCCTGGCCAACATGGTGAAACCCCGTCTCTACTAAAAAT\
ACAAAAATTAGCCGGGCGTGGTGGCGCGCGCCTGTAATCCCA\
GCTACTCGGGAGGCTGAGGCAGGAGAATCGCTTGAACCCGGG\
AGGCGGAGGTTGCAGTGAGCCGAGATCGCGCCACTGCACTCC\
AGCCTGGGCGACAGAGCGAGACTCCGTCTCAAAAA";

struct Seeds {
    /// The seeds of the even and of the odd steps, and the first ones of the next block.
    even: [i16; TABLE],
    odd: [i16; TABLE],
    /// The lowest 2 bits of the first seed.
    low: u32,
    /// What one block adds to `s / 4`.
    jump: i32,
}

fn next(s: u32) -> u32 {
    (s * IA + IC) % IM
}

fn seeds() -> Seeds {
    let first = next(42);
    let mut t = Seeds { even: [0; TABLE], odd: [0; TABLE], low: first & 3, jump: 0 };
    let mut s = first;
    for i in 0..TABLE {
        if i == HALF {
            t.jump = ((s + IM - first) % IM / 4) as i32;
        }
        t.even[i] = ((s / 4) as i32 - MID) as i16;
        s = next(s);
        t.odd[i] = ((s / 4) as i32 - MID) as i16;
        s = next(s);
    }
    t
}

/// For seeds with the lowest bits `low` in lane 0, then `low + 2`, `low`, ...: a letter changes above it.
fn lane_limit(limit: u32, low: u32) -> __m256i {
    let v: [i16; 16] = std::array::from_fn(|k| {
        let own = (low + 2 * k as u32) & 3;
        (((limit + 3 - own) / 4) as i32 - MID - 1) as i16
    });
    // SAFETY: same size, and every bit pattern is a vector.
    unsafe { std::mem::transmute(v) }
}

/// The letters of one lane out of two: 16 seeds from `seeds` on.
///
/// # Safety
/// `seeds` has 16 elements.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn pick<const N: usize>(
    seeds: *const i16, plus: __m256i, top: __m256i, first: __m256i, step: &[__m256i; N], limit: &[__m256i; N],
) -> __m256i {
    let own = unsafe { _mm256_loadu_si256(seeds.cast()) };
    let over = _mm256_and_si256(_mm256_cmpgt_epi16(own, top), _mm256_set1_epi16(SEEDS as i16));
    let s = _mm256_sub_epi16(_mm256_add_epi16(own, plus), over);
    let mut x = first;
    for j in 0..N {
        x = _mm256_add_epi16(x, _mm256_and_si256(_mm256_cmpgt_epi16(s, limit[j]), step[j]));
    }
    x
}

/// The lines of `n` random letters, from the generator's step `start` on, to `buf[PAD..]`. Gives their
/// end. At the seed with `probs[j]` the letter changes from `chars[j]` to the next one.
///
/// # Safety
/// The CPU has AVX2.
#[target_feature(enable = "avx2")]
unsafe fn random_lines<const N: usize>(
    buf: &mut [u8], seeds: &Seeds, chars: &[u8], probs: &[f64; N], start: usize, n: usize,
) -> usize {
    assert!(chars.len() == N + 1 && buf.len() >= n + n.div_ceil(LINE) + 2 * PAD);
    let low = seeds.low + (start % 4) as u32;
    let limits = probs.map(|p| (0..IM).find(|&s| s as f64 / IM as f64 >= p).unwrap_or(IM));
    let step: [__m256i; N] = std::array::from_fn(|j| _mm256_set1_epi16(chars[j + 1] as i16 - chars[j] as i16));
    let (evens, odds) = (limits.map(|l| lane_limit(l, low)), limits.map(|l| lane_limit(l, low + 1)));
    let first = _mm256_set1_epi16(chars[0] as i16);
    let (even, odd) = if start % 2 == 1 { (&seeds.odd[..], &seeds.even[1..]) } else { (&seeds.even[..], &seeds.odd[..]) };
    let mut i = start % BLOCK;
    let mut add = (start / BLOCK % 12) as i32 * seeds.jump % SEEDS;
    let mut o = PAD;
    let mut left = n;
    while left > 0 {
        // Above this, `seed + add` is too large by `SEEDS`.
        let top = _mm256_set1_epi16((SEEDS - add - MID - 1) as i16);
        let plus = _mm256_set1_epi16(add as i16);
        for half in 0..2 {
            // SAFETY: `i < BLOCK`, so 32 seeds from `i / 2` on are in the tables; 64 bytes from `o` on
            // are in `buf`, as at most `n` letters and their line feeds come before and `PAD` behind.
            unsafe {
                let m = i / 2 + half * 16;
                let x = pick(even.as_ptr().add(m), plus, top, first, &step, &evens);
                let y = pick(odd.as_ptr().add(m), plus, top, first, &step, &odds);
                let both = _mm256_or_si256(x, _mm256_slli_epi16::<8>(y));
                _mm256_storeu_si256(buf.as_mut_ptr().add(o + half * 32).cast(), both);
            }
        }
        let line = left.min(LINE);
        // SAFETY: see above.
        unsafe { *buf.get_unchecked_mut(o + line) = b'\n' };
        o += line + 1;
        left -= line;
        i += LINE;
        if i >= BLOCK {
            i -= BLOCK;
            add = (add + seeds.jump) % SEEDS;
        }
    }
    o
}

/// The lines of `n` letters of `ALU`, again and again, to `buf[PAD..]`. Gives their end.
fn repeat_lines(buf: &mut [u8], n: usize) -> usize {
    assert!(buf.len() >= n + n.div_ceil(LINE) + 2 * PAD);
    let text = ALU.repeat(3);
    let mut pos = 0;
    let mut o = PAD;
    let mut left = n;
    while left > 0 {
        // SAFETY: `pos < ALU.len()`, and `text` goes on for two more; for `buf` see `random_lines`.
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr().add(pos), buf.as_mut_ptr().add(o), PAD) };
        let line = left.min(LINE);
        buf[o + line] = b'\n';
        o += line + 1;
        left -= line;
        pos += LINE;
        if pos >= ALU.len() {
            pos -= ALU.len();
        }
    }
    o
}

/// `[k]` is the complement of the letters with `k` in their lowest 4 bits: `@` to `O` and `P` to `_`.
fn complement() -> [__m256i; 2] {
    let mut t = [[0u8; 32]; 2];
    for (&a, &b) in b"ACGTUMRWSYKVHDBN".iter().zip(b"TGCAAKYWSRMBDHVN") {
        let k = (a & 31) as usize;
        t[k / 16][k % 16] = b;
        t[k / 16][k % 16 + 16] = b;
    }
    // SAFETY: same size, and every bit pattern is a vector.
    unsafe { std::mem::transmute(t) }
}

/// The 64 letters before `end`, reversed and complemented, to `out`.
///
/// # Safety
/// 64 bytes before `end` can be read, and 64 from `out` on written.
#[inline]
#[target_feature(enable = "avx2")]
unsafe fn revcomp_64(end: *const u8, out: *mut u8, t: &[__m256i; 2]) {
    let turn = _mm256_broadcastsi128_si256(_mm_setr_epi8(15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0));
    for half in 0..2 {
        unsafe {
            let v = _mm256_loadu_si256(end.sub(32 + half * 32).cast());
            let r = _mm256_permute4x64_epi64::<0b01_00_11_10>(_mm256_shuffle_epi8(v, turn));
            let k = _mm256_and_si256(r, _mm256_set1_epi8(31));
            // An index of 128 or more gives 0.
            let low = _mm256_shuffle_epi8(t[0], _mm256_add_epi8(k, _mm256_set1_epi8(112)));
            let high = _mm256_shuffle_epi8(t[1], _mm256_sub_epi8(k, _mm256_set1_epi8(16)));
            _mm256_storeu_si256(out.add(half * 32).cast(), _mm256_or_si256(low, high));
        }
    }
}

/// Writes the reverse complement of `text[PAD..end]`, whose lines have 60 letters.
///
/// # Safety
/// The CPU has AVX2.
#[target_feature(enable = "avx2")]
unsafe fn write_revcomp(to: &mut impl Write, text: &[u8], end: usize, t: &[__m256i; 2]) {
    assert!(end <= text.len());
    if end <= PAD {
        return;
    }
    // The letters in the last line: that many start each line of the output.
    let last = (end - PAD - 1) % ROW;
    let mut out = vec![0u8; OUT + 2 * PAD];
    let mut o = 0;
    // Behind the letters of the text that are left.
    let mut e = end - 1;
    loop {
        let more = e - PAD >= ROW;
        // SAFETY: `e >= PAD`, and `e - last - 1 >= PAD` if there is `more`; `o < OUT` and `last <= LINE`.
        unsafe {
            revcomp_64(text.as_ptr().add(e), out.as_mut_ptr().add(o), t);
            if more && last < LINE {
                revcomp_64(text.as_ptr().add(e - last - 1), out.as_mut_ptr().add(o + last), t);
            }
        }
        let line = if more { LINE } else { last };
        // SAFETY: see above.
        unsafe { *out.get_unchecked_mut(o + line) = b'\n' };
        o += line + 1;
        if !more {
            break;
        }
        e -= ROW;
        if o >= OUT {
            to.write_all(&out[..o]).unwrap();
            o = 0;
        }
    }
    to.write_all(&out[..o]).unwrap();
}

fn main() {
    assert!(is_x86_feature_detected!("avx2"), "this program needs AVX2");
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let fasta_only = std::env::args().nth(2).as_deref() == Some("fasta");

    let t = seeds();
    let table = complement();
    // The longest sequence, with room for a block before and behind it.
    let mut text = vec![0u8; n * 5 + (n * 5) / LINE + 1 + 2 * PAD];
    // Not `Stdout`: it looks for line feeds and copies.
    let mut out = stdout_file();
    for k in 0..3 {
        // SAFETY: AVX2 is there.
        let (head, end) = unsafe {
            match k {
                0 => (&b">ONE Homo sapiens alu\n"[..], repeat_lines(&mut text, n * 2)),
                1 => {
                    let probs = [0.27, 0.39, 0.51, 0.78, 0.80, 0.82, 0.84, 0.86, 0.88, 0.90, 0.92, 0.94, 0.96, 0.98];
                    (&b">TWO IUB ambiguity codes\n"[..], random_lines(&mut text, &t, b"acgtBDHKMNRSVWY", &probs, 0, n * 3))
                }
                _ => {
                    let probs = [0.3029549426680, 0.5009432431601, 0.6984905497467];
                    (&b">THREE Homo sapiens frequency\n"[..], random_lines(&mut text, &t, b"acgt", &probs, n * 3, n * 5))
                }
            }
        };
        out.write_all(head).unwrap();
        if fasta_only {
            out.write_all(&text[PAD..end]).unwrap();
        } else {
            // SAFETY: AVX2 is there.
            unsafe { write_revcomp(&mut *out, &text, end, &table) };
        }
    }
}

/// Standard output without a buffer.
fn stdout_file() -> std::mem::ManuallyDrop<std::fs::File> {
    #[cfg(windows)]
    // SAFETY: the handle is open as long as the program runs, and is not closed here.
    let file = unsafe {
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        std::fs::File::from_raw_handle(std::io::stdout().as_raw_handle())
    };
    #[cfg(unix)]
    // SAFETY: as above.
    let file = unsafe {
        use std::os::fd::{AsRawFd, FromRawFd};
        std::fs::File::from_raw_fd(std::io::stdout().as_raw_fd())
    };
    std::mem::ManuallyDrop::new(file)
}
