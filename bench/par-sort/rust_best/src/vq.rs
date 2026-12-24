//! A quicksort of `u64` with AVX2, after vqsort of Google Highway (Blacher, Giesen, Kuehne and Wassenberg,
//! "Vectorized and performance-portable Quicksort", 2022), as `sort_unstable` of KS-Lang uses. The keys are
//! sorted as `i64`, with the top bit flipped before and after.

use std::arch::x86_64::*;

/// Lanes of a vector, and vectors read in one turn of the partition.
const N: usize = 4;
const UNROLL: usize = 4;
const TURN: usize = N * UNROLL;
/// Keys of the largest network: 16 rows of vectors.
const BASE: usize = 64;

/// Row `m`: the lanes whose bit is set in `m`, then the others, as halves of 32 bits.
const PARTITION: [[u32; 8]; 16] = {
    let mut t = [[0u32; 8]; 16];
    let mut m = 0;
    while m < 16 {
        let (mut at, mut side) = (0, 0);
        while side < 2 {
            let mut lane = 0;
            while lane < 4 {
                if m >> lane & 1 != side {
                    t[m][at] = 2 * lane as u32;
                    t[m][at + 1] = 2 * lane as u32 + 1;
                    at += 2;
                }
                lane += 1;
            }
            side += 1;
        }
        m += 1;
    }
    t
};

pub fn sort(v: &mut [u64]) {
    // `sort_unstable` finds these in one pass too.
    if v.is_sorted() {
        return;
    }
    assert!(is_x86_feature_detected!("avx2") && is_x86_feature_detected!("popcnt"));
    for x in v.iter_mut() {
        *x ^= 1 << 63;
    }
    // SAFETY: the CPU has what it needs, and `u64` and `i64` have the same layout.
    unsafe {
        let keys = std::slice::from_raw_parts_mut(v.as_mut_ptr().cast::<i64>(), v.len());
        quicksort(keys, 2 * v.len().ilog2());
    }
    for x in v.iter_mut() {
        *x ^= 1 << 63;
    }
}

#[target_feature(enable = "avx2,popcnt")]
fn quicksort(mut v: &mut [i64], mut turns: u32) {
    while v.len() > BASE {
        if turns == 0 {
            v.sort_unstable();
            return;
        }
        turns -= 1;
        let pivot = pivot(v);
        let mid = partition::<false>(v, pivot);
        if mid == 0 {
            // The pivot is the least key: those equal to it are done.
            let equal = partition::<true>(v, pivot);
            v = &mut v[equal..];
            continue;
        }
        let (left, right) = v.split_at_mut(mid);
        quicksort(left, turns);
        v = right;
    }
    small_sort(v);
}

/// The median of medians of 3, over keys from the whole slice, as in ipnsort.
fn pivot(v: &[i64]) -> i64 {
    fn median(v: &[i64], a: usize, b: usize, c: usize, n: usize) -> i64 {
        let at = |i: usize| if n < 8 { v[i] } else { median(v, i, i + n / 8 * 4, i + n / 8 * 7, n / 8) };
        let (a, b, c) = (at(a), at(b), at(c));
        a.max(b).min(a.min(b).max(c))
    }
    let n = v.len() / 8;
    median(v, 0, n * 4, n * 7, n)
}

/// Moves the keys below `pivot`, with `EQUAL` also those equal to it, to the front; gives their number.
#[target_feature(enable = "avx2,popcnt")]
fn partition<const EQUAL: bool>(v: &mut [i64], pivot: i64) -> usize {
    let len = v.len();
    assert!(len >= 2 * TURN);
    let p = _mm256_set1_epi64x(pivot);
    let base = v.as_mut_ptr();
    // The keys below go to `write`, the others end at `write + room`; there is one position to keep.
    let split = |x: __m256i, write: usize, room: usize| {
        let below = if EQUAL {
            !_mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpgt_epi64(x, p))) & 15
        } else {
            _mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpgt_epi64(p, x)))
        } as usize;
        // SAFETY: see the loops below for the stores.
        unsafe {
            let order = _mm256_loadu_si256(PARTITION.get_unchecked(below).as_ptr().cast());
            let x = _mm256_permutevar8x32_epi32(x, order);
            _mm256_storeu_si256(base.add(write).cast(), x);
            _mm256_storeu_si256(base.add(write + room - N).cast(), x);
        }
        write + below.count_ones() as usize
    };
    // SAFETY: the reads are between `read_l` and `read_r`. Always `2 * TURN` keys have been read more than
    // written, and a side with too few free places is the one read next, so the stores of a turn, each of a
    // whole vector at both ends, overwrite only keys that have been read. What is held at the end fills the
    // free places exactly.
    unsafe {
        let load = |i: usize| _mm256_loadu_si256(base.add(i).cast());
        let first: [__m256i; UNROLL] = std::array::from_fn(|i| load(i * N));
        let last: [__m256i; UNROLL] = std::array::from_fn(|i| load(len - TURN + i * N));
        let (mut read_l, mut read_r) = (TURN, len - TURN);
        let (mut write, mut room) = (0, len);
        while read_r - read_l >= TURN {
            let from = if read_l - write <= TURN {
                read_l += TURN;
                read_l - TURN
            } else {
                read_r -= TURN;
                read_r
            };
            let x: [__m256i; UNROLL] = std::array::from_fn(|i| load(from + i * N));
            write = split(x[0], write, room);
            write = split(x[1], write, room - N);
            write = split(x[2], write, room - 2 * N);
            write = split(x[3], write, room - 3 * N);
            room -= TURN;
        }
        // Less than one turn is unread.
        let count = read_r - read_l;
        let rest: [__m256i; UNROLL] = std::array::from_fn(|i| load(read_l + i * N));
        for x in &rest[..count / N] {
            write = split(*x, write, room);
            room -= N;
        }
        let keys = std::mem::transmute::<[__m256i; UNROLL], [i64; TURN]>(rest);
        for &x in &keys[count / N * N..count] {
            base.add(write).write(x);
            base.add(write + room - 1).write(x);
            write += if EQUAL { x <= pivot } else { x < pivot } as usize;
            room -= 1;
        }
        for x in first.into_iter().chain(last) {
            write = split(x, write, room);
            room -= N;
        }
        write
    }
}

#[inline]
#[target_feature(enable = "avx2")]
fn min_max(a: __m256i, b: __m256i) -> (__m256i, __m256i) {
    // 4 operations, where two blends take 6.
    let change = _mm256_and_si256(_mm256_cmpgt_epi64(a, b), _mm256_xor_si256(a, b));
    (_mm256_xor_si256(a, change), _mm256_xor_si256(b, change))
}

#[inline]
#[target_feature(enable = "avx2")]
fn reverse(x: __m256i) -> __m256i {
    _mm256_permute4x64_epi64::<0b00_01_10_11>(x)
}

/// Sorts a vector whose keys rise and then fall, or the other way round.
#[inline]
#[target_feature(enable = "avx2")]
fn sort_row(x: __m256i) -> __m256i {
    let (lo, hi) = min_max(x, _mm256_permute4x64_epi64::<0b01_00_11_10>(x));
    let y = _mm256_blend_epi32::<0b1111_0000>(lo, hi);
    let (lo, hi) = min_max(y, _mm256_shuffle_epi32::<0b01_00_11_10>(y));
    _mm256_blend_epi32::<0b1100_1100>(lo, hi)
}

#[inline]
#[target_feature(enable = "avx2")]
fn transpose(r: [__m256i; 4]) -> [__m256i; 4] {
    let (a, b) = (_mm256_unpacklo_epi64(r[0], r[1]), _mm256_unpackhi_epi64(r[0], r[1]));
    let (c, d) = (_mm256_unpacklo_epi64(r[2], r[3]), _mm256_unpackhi_epi64(r[2], r[3]));
    [
        _mm256_permute2x128_si256::<0x20>(a, c),
        _mm256_permute2x128_si256::<0x20>(b, d),
        _mm256_permute2x128_si256::<0x31>(a, c),
        _mm256_permute2x128_si256::<0x31>(b, d),
    ]
}

#[inline]
#[target_feature(enable = "avx2")]
fn load<const K: usize, const R: usize>(keys: &[i64; K]) -> [__m256i; R] {
    const { assert!(K == N * R) };
    // SAFETY: `R` vectors.
    std::array::from_fn(|i| unsafe { _mm256_loadu_si256(keys.as_ptr().add(N * i).cast()) })
}

#[inline]
#[target_feature(enable = "avx2")]
fn store<const K: usize, const R: usize>(keys: &mut [i64; K], v: [__m256i; R]) {
    const { assert!(K == N * R) };
    for (i, x) in v.into_iter().enumerate() {
        // SAFETY: `R` vectors.
        unsafe { _mm256_storeu_si256(keys.as_mut_ptr().add(N * i).cast(), x) };
    }
}

// The networks have no loops, as LLVM does not unroll them: first a sorting network over the columns, for 16
// rows the one of 60 comparisons (Green), and then bitonic merges.
macro_rules! sort2 {
    ($v:ident; $($a:literal $b:literal),*) => { $(($v[$a], $v[$b]) = min_max($v[$a], $v[$b]);)* };
}
macro_rules! each {
    ($v:ident; $f:ident; $($i:literal),*) => { $($v[$i] = $f($v[$i]);)* };
}

/// Up to 16 keys.
#[target_feature(enable = "avx2")]
fn network_16(keys: &mut [i64; 16]) {
    let mut v: [__m256i; 4] = load(keys);
    sort2!(v; 0 1, 2 3, 0 2, 1 3, 1 2);
    // Columns to rows.
    let r = v;
    [v[0], v[1], v[2], v[3]] = transpose([r[0], r[1], r[2], r[3]]);
    // Merges of two columns, twice, and then of all.
    each!(v; reverse; 1, 3);
    sort2!(v; 0 1, 2 3);
    each!(v; sort_row; 0, 1, 2, 3);
    each!(v; reverse; 2, 3);
    sort2!(v; 0 3, 1 2, 0 1, 2 3);
    each!(v; sort_row; 0, 1, 2, 3);
    store(keys, v);
}

/// Up to 32 keys.
#[target_feature(enable = "avx2")]
fn network_32(keys: &mut [i64; 32]) {
    let mut v: [__m256i; 8] = load(keys);
    sort2!(v; 0 1, 2 3, 4 5, 6 7, 0 2, 1 3, 4 6, 5 7, 1 2, 5 6, 0 4, 1 5, 2 6, 3 7, 2 4, 3 5, 1 2, 3 4, 5 6);
    // Column `c` to the vectors from `c * 2` on.
    let r = v;
    [v[0], v[2], v[4], v[6]] = transpose([r[0], r[1], r[2], r[3]]);
    [v[1], v[3], v[5], v[7]] = transpose([r[4], r[5], r[6], r[7]]);
    // Merges of two columns, twice, and then of all.
    each!(v; reverse; 2, 3, 6, 7);
    sort2!(v; 0 3, 4 7, 1 2, 5 6, 0 1, 4 5, 2 3, 6 7);
    each!(v; sort_row; 0, 1, 2, 3, 4, 5, 6, 7);
    each!(v; reverse; 4, 5, 6, 7);
    sort2!(v; 0 7, 1 6, 2 5, 3 4, 0 2, 1 3, 4 6, 5 7, 0 1, 2 3, 4 5, 6 7);
    each!(v; sort_row; 0, 1, 2, 3, 4, 5, 6, 7);
    store(keys, v);
}

/// Up to 64 keys.
#[target_feature(enable = "avx2")]
fn network_64(keys: &mut [i64; 64]) {
    let mut v: [__m256i; 16] = load(keys);
    sort2!(v; 0 13, 1 12, 2 15, 3 14, 4 8, 5 6, 7 11, 9 10, 0 5, 1 7, 2 9, 3 4, 6 13, 8 14, 10 15, 11 12,
        0 1, 2 3, 4 5, 6 8, 7 9, 10 11, 12 13, 14 15, 0 2, 1 3, 4 10, 5 11, 6 7, 8 9, 12 14, 13 15,
        1 2, 3 12, 4 6, 5 7, 8 10, 9 11, 13 14, 1 4, 2 6, 5 8, 7 10, 9 13, 11 14, 2 4, 3 6, 9 12,
        11 13, 3 5, 6 8, 7 9, 10 12, 3 4, 5 6, 7 8, 9 10, 11 12, 6 7, 8 9);
    // Column `c` to the vectors from `c * 4` on.
    let r = v;
    [v[0], v[4], v[8], v[12]] = transpose([r[0], r[1], r[2], r[3]]);
    [v[1], v[5], v[9], v[13]] = transpose([r[4], r[5], r[6], r[7]]);
    [v[2], v[6], v[10], v[14]] = transpose([r[8], r[9], r[10], r[11]]);
    [v[3], v[7], v[11], v[15]] = transpose([r[12], r[13], r[14], r[15]]);
    // Merges of two columns, twice, and then of all.
    each!(v; reverse; 4, 5, 6, 7, 12, 13, 14, 15);
    sort2!(v; 0 7, 8 15, 1 6, 9 14, 2 5, 10 13, 3 4, 11 12, 0 2, 8 10, 1 3, 9 11, 4 6, 12 14, 5 7, 13 15,
        0 1, 8 9, 2 3, 10 11, 4 5, 12 13, 6 7, 14 15);
    each!(v; sort_row; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    each!(v; reverse; 8, 9, 10, 11, 12, 13, 14, 15);
    sort2!(v; 0 15, 1 14, 2 13, 3 12, 4 11, 5 10, 6 9, 7 8, 0 4, 1 5, 2 6, 3 7, 8 12, 9 13, 10 14, 11 15,
        0 2, 1 3, 4 6, 5 7, 8 10, 9 11, 12 14, 13 15, 0 1, 2 3, 4 5, 6 7, 8 9, 10 11, 12 13, 14 15);
    each!(v; sort_row; 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    store(keys, v);
}

/// Up to `BASE` keys.
#[target_feature(enable = "avx2")]
fn small_sort(v: &mut [i64]) {
    if v.len() <= 7 {
        for i in 1..v.len() {
            let x = v[i];
            let mut j = i;
            while j > 0 && v[j - 1] > x {
                v[j] = v[j - 1];
                j -= 1;
            }
            v[j] = x;
        }
        return;
    }
    let mut keys = [i64::MAX; BASE];
    keys[..v.len()].copy_from_slice(v);
    match v.len() {
        ..=16 => network_16(keys.first_chunk_mut().unwrap()),
        17..=32 => network_32(keys.first_chunk_mut().unwrap()),
        _ => network_64(&mut keys),
    }
    v.copy_from_slice(&keys[..v.len()]);
}

#[cfg(test)]
mod tests {
    #[test]
    fn sorts_like_std() {
        let mut state = 1u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for n in (0..300).chain([1000, 4096, 100_000]) {
            for mask in [u64::MAX, 1 << 63 | 7, 1, 0, 0xFFFF] {
                for shape in 0..4 {
                    let mut a: Vec<u64> = (0..n).map(|_| next() & mask).collect();
                    match shape {
                        1 => a.sort(),
                        2 => a.sort_by(|x, y| y.cmp(x)),
                        3 => {
                            a.sort();
                            a.rotate_left(n / 3);
                        }
                        _ => {}
                    }
                    let mut b = a.clone();
                    super::sort(&mut a);
                    b.sort();
                    assert!(a == b, "{n} {mask:x} {shape}");
                }
            }
        }
    }
}
