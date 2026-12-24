// Rust-best for `par-sort` and `par-sort-data`: the same steps, with a vectorized quicksort of the buckets
// (`vq.rs`). A scatter through buffers of a cache line with streaming stores was 3 % slower.
// Usage: par-sort <n> [random | sorted | nearly-sorted | duplicates]

mod vq;

use rayon::prelude::*;

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn make_keys(n: usize, data: &str) -> Vec<u64> {
    let mut rng = 0x1234_5678_9ABC_DEF0u64;
    let step = u64::MAX / n as u64;
    match data {
        "random" => (0..n).map(|_| splitmix64(&mut rng)).collect(),
        "sorted" => (0..n as u64).map(|i| i * step).collect(),
        "nearly-sorted" => {
            let mut keys: Vec<u64> = (0..n as u64).map(|i| i * step).collect();
            for _ in 0..n / 100 {
                let i = (splitmix64(&mut rng) % n as u64) as usize;
                let j = (splitmix64(&mut rng) % n as u64) as usize;
                keys.swap(i, j);
            }
            keys
        }
        "duplicates" => (0..n).map(|_| splitmix64(&mut rng) % 1000 * (u64::MAX / 1000)).collect(),
        _ => panic!("unknown data"),
    }
}

/// The keys by top byte; `starts` has the first place of each bucket.
fn scatter(keys: &[u64], starts: &[usize; 257]) -> Vec<u64> {
    let mut flat = Vec::with_capacity(keys.len());
    let out: *mut u64 = flat.as_mut_ptr();
    let mut at = *starts;
    for &k in keys {
        let i = &mut at[(k >> 56) as usize];
        // SAFETY: `at[b]` runs from `starts[b]` to `starts[b + 1]`, all up to `keys.len()`.
        unsafe { out.add(*i).write(k) };
        *i += 1;
    }
    // SAFETY: each place was written once.
    unsafe { flat.set_len(keys.len()) };
    flat
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(100_000);
    let data = args.get(2).map_or("random", |s| s.as_str());
    assert!(n > 0);

    let keys = make_keys(n, data);
    let mut starts = [0usize; 257];
    for &k in &keys {
        starts[(k >> 56) as usize + 1] += 1;
    }
    for b in 0..256 {
        starts[b + 1] += starts[b];
    }
    let mut flat = scatter(&keys, &starts);

    let mut buckets = Vec::with_capacity(256);
    let mut rest = &mut flat[..];
    for b in 0..256 {
        let (bucket, tail) = rest.split_at_mut(starts[b + 1] - starts[b]);
        buckets.push((starts[b] as u64, bucket));
        rest = tail;
    }
    let results: Vec<Option<(u64, u64, u64)>> = buckets
        .into_par_iter()
        .with_max_len(1)
        .map(|(start, bucket)| {
            vq::sort(bucket);
            assert!(bucket.is_sorted());
            let hash = bucket.iter().zip(start + 1..).fold(0u64, |h, (&v, i)| h.wrapping_add(v.wrapping_mul(i)));
            Some((*bucket.first()?, *bucket.last()?, hash))
        })
        .collect();

    let results: Vec<_> = results.into_iter().flatten().collect();
    assert!(results.windows(2).all(|w| w[0].1 <= w[1].0));
    let checksum = results.iter().fold(0u64, |h, r| h.wrapping_add(r.2));
    println!("{n} {} {} {checksum}", results[0].0, results[results.len() - 1].1);
}
