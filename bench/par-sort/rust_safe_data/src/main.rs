// `rust_safe` with other data: sorted, sorted but for swaps of 1 % of the keys, or 1000 different keys.
// Usage: par-sort <n> <random | sorted | nearly-sorted | duplicates>
// 256-bucket top-byte radix histogram + scatter + rayon parallel per-bucket sort_unstable.
// Run with RAYON_NUM_THREADS=1 for single-threaded baseline.

use rayon::prelude::*;

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(100_000);
    assert!(n > 0);

    let mut keys = Vec::with_capacity(n);
    let mut counts = [0usize; 256];
    let mut rng: u64 = 0x1234_5678_9ABC_DEF0;
    let step = u64::MAX / n as u64;
    let data = std::env::args().nth(2).unwrap_or("random".to_string());
    for i in 0..n {
        let k = match data.as_str() {
            "random" => splitmix64(&mut rng),
            "sorted" | "nearly-sorted" => i as u64 * step,
            "duplicates" => splitmix64(&mut rng) % 1000 * (u64::MAX / 1000),
            _ => panic!("unknown data"),
        };
        counts[(k >> 56) as usize] += 1;
        keys.push(k);
    }
    if data == "nearly-sorted" {
        for _ in 0..n / 100 {
            let i = (splitmix64(&mut rng) % n as u64) as usize;
            let j = (splitmix64(&mut rng) % n as u64) as usize;
            keys.swap(i, j);
        }
    }

    let mut starts = [0usize; 256];
    let mut acc = 0usize;
    for b in 0..256 {
        starts[b] = acc;
        acc += counts[b];
    }

    let mut buckets: Vec<Vec<u64>> = counts.iter().map(|&c| Vec::with_capacity(c)).collect();
    for &k in &keys {
        buckets[(k >> 56) as usize].push(k);
    }

    let results: Vec<(bool, u64, u64, u64)> = buckets
        .par_iter_mut()
        .enumerate()
        .map(|(b, bucket)| {
            bucket.sort_unstable();
            let start = starts[b];
            if bucket.is_empty() {
                return (false, 0, 0, 0);
            }
            let mut h: u64 = 0;
            let mut prev = bucket[0];
            for (i, &v) in bucket.iter().enumerate() {
                assert!(prev <= v);
                prev = v;
                let gidx = (start + i) as u64;
                h = h.wrapping_add(v.wrapping_mul(gidx.wrapping_add(1)));
            }
            (true, bucket[0], bucket[bucket.len() - 1], h)
        })
        .collect();

    let mut min_v = 0u64;
    let mut max_v = 0u64;
    let mut have_any = false;
    let mut checksum = 0u64;
    for &(non_empty, first, last, h) in &results {
        if non_empty {
            if !have_any {
                min_v = first;
                have_any = true;
            } else {
                assert!(max_v <= first);
            }
            max_v = last;
            checksum = checksum.wrapping_add(h);
        }
    }

    println!("{} {} {} {}", n, min_v, max_v, checksum);
}
