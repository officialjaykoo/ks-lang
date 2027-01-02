// Rust-best for `fannkuch-simd`: the method of `pado/fannkuch_simd.pa`, which explains it, with AVX2 intrinsics.

use rayon::prelude::*;
use std::arch::x86_64::*;

#[target_feature(enable = "avx2")]
fn identity() -> __m128i {
    _mm_setr_epi8(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15)
}

/// `turns()[k]` moves lane 0 behind lane `k`.
#[target_feature(enable = "avx2")]
fn turns() -> [__m128i; 16] {
    std::array::from_fn(|k| {
        let lanes: [u8; 16] = std::array::from_fn(|i| if i < k { i + 1 } else if i == k { 0 } else { i } as u8);
        // SAFETY: 16 bytes.
        unsafe { _mm_loadu_si128(lanes.as_ptr().cast()) }
    })
}

/// The next permutation of the layers from `from` on.
#[inline]
#[target_feature(enable = "avx2")]
fn step(perm: &mut __m128i, count: &mut [u8; 16], turn: &[__m128i; 16], from: usize) {
    for layer in from..16 {
        *perm = _mm_shuffle_epi8(*perm, turn[layer]);
        count[layer] += 1;
        if count[layer] <= layer as u8 {
            break;
        }
        count[layer] = 0;
    }
}

/// One permutation at a time, for `n` from 3 to 5, where a task has less than 24.
#[target_feature(enable = "avx2")]
fn small(n: usize) -> (i64, i64) {
    let turn = turns();
    let lane = identity();
    let mut perm = lane;
    let mut count = [0u8; 16];
    let (mut checksum, mut max_flips) = (0i64, 0i64);
    while count[n] == 0 {
        let mut p = perm;
        let mut flips = 0i64;
        while _mm_extract_epi8::<0>(p) > 0 {
            let first = _mm_shuffle_epi8(p, _mm_setzero_si128());
            let stay = _mm_cmpgt_epi8(lane, first);
            p = _mm_shuffle_epi8(p, _mm_blendv_epi8(_mm_sub_epi8(first, lane), lane, stay));
            flips += 1;
        }
        checksum += if count[1] == 0 { flips } else { -flips };
        max_flips = max_flips.max(flips);
        step(&mut perm, &mut count, &turn, 1);
    }
    (checksum, max_flips)
}

struct Tables {
    turn: [__m128i; 16],
    starts: Vec<__m128i>,
    /// `ahead[g][i]` has the lanes of the permutations `8 * g + 2 * i` and the next one.
    ahead: [[__m256i; 4]; 3],
}

#[target_feature(enable = "avx2")]
fn tables(n: usize) -> Tables {
    let turn = turns();
    let mut starts = Vec::with_capacity(n * (n - 1));
    let mut outer = turn[0];
    for _ in 0..n {
        let mut inner = outer;
        for _ in 0..n - 1 {
            starts.push(inner);
            inner = _mm_shuffle_epi8(inner, turn[n - 2]);
        }
        outer = _mm_shuffle_epi8(outer, turn[n - 1]);
    }
    let mut ahead = [[_mm256_setzero_si256(); 4]; 3];
    let mut at = turn[0];
    for g in 0..3 {
        for i in 0..4 {
            let next = _mm_shuffle_epi8(at, turn[1]);
            ahead[g][i] = _mm256_set_m128i(next, at);
            at = _mm_shuffle_epi8(_mm_shuffle_epi8(next, turn[1]), turn[2]);
            if (g * 4 + i) % 3 == 2 {
                at = _mm_shuffle_epi8(at, turn[3]);
            }
        }
    }
    Tables { turn, starts, ahead }
}

#[target_feature(enable = "avx2")]
fn run_task(n: usize, task: usize, t: &Tables) -> (i64, i64) {
    let zero = _mm256_setzero_si256();
    let minus_one = _mm256_set1_epi8(-1);
    let lane = _mm256_broadcastsi128_si256(identity());
    let inner_rot = (task % (n - 1)) as u8;
    let mut base = t.starts[task];
    let mut count = [0u8; 16];
    count[n - 2] = inner_rot;
    let mut checksum = 0i64;
    let mut most = zero;
    while count[n - 2] == inner_rot {
        let bases = _mm256_broadcastsi128_si256(base);
        for ahead in &t.ahead {
            let mut perm = [zero; 4];
            let mut first = [zero; 4];
            // The rounds in which a permutation was done already, negative.
            let mut idle = [zero; 4];
            for i in 0..4 {
                perm[i] = _mm256_shuffle_epi8(bases, ahead[i]);
                first[i] = _mm256_shuffle_epi8(perm[i], zero);
            }
            let mut rounds = zero;
            loop {
                let any = _mm256_or_si256(_mm256_or_si256(first[0], first[1]), _mm256_or_si256(first[2], first[3]));
                if _mm256_testz_si256(any, any) != 0 {
                    break;
                }
                // Two flips for one test of the end.
                for _ in 0..2 {
                    rounds = _mm256_sub_epi8(rounds, minus_one);
                    for i in 0..4 {
                        idle[i] = _mm256_add_epi8(idle[i], _mm256_cmpeq_epi8(first[i], zero));
                        // Lanes behind `first` stay. For them `first - lane` is negative, which looks up 0.
                        let stay = _mm256_and_si256(_mm256_cmpgt_epi8(lane, first[i]), perm[i]);
                        let flipped = _mm256_shuffle_epi8(perm[i], _mm256_sub_epi8(first[i], lane));
                        first[i] = _mm256_shuffle_epi8(perm[i], first[i]);
                        perm[i] = _mm256_or_si256(flipped, stay);
                    }
                }
            }
            for idle in idle {
                let flips = _mm256_add_epi8(rounds, idle);
                checksum += _mm256_extract_epi8::<0>(flips) as i64 - _mm256_extract_epi8::<16>(flips) as i64;
                most = _mm256_max_epu8(most, flips);
            }
        }
        step(&mut base, &mut count, &t.turn, 4);
    }
    let mut lanes = [0u8; 32];
    // SAFETY: 32 bytes.
    unsafe { _mm256_storeu_si256(lanes.as_mut_ptr().cast(), most) };
    (checksum, *lanes.iter().max().unwrap() as i64)
}

fn fannkuch(n: usize) -> (i64, i64) {
    assert!(n <= 16 && is_x86_feature_detected!("avx2"));
    // SAFETY: the CPU has AVX2.
    match n {
        0 | 1 => (0, 0),
        2 => (-1, 1),
        3..6 => unsafe { small(n) },
        _ => {
            let t = unsafe { tables(n) };
            (0..t.starts.len())
                .into_par_iter()
                .with_max_len(1)
                .map(|task| unsafe { run_task(n, task, &t) })
                .reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1.max(b.1)))
        }
    }
}

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(7);
    let (checksum, max_flips) = fannkuch(n);
    println!("{checksum}\nPfannkuchen({n}) = {max_flips}");
}
