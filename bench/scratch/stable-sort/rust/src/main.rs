use std::env;
use std::time::Instant;

#[inline(always)]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E3779B97F4A7C15u64);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9u64);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EBu64);
    z ^ (z >> 31)
}

#[inline(always)]
fn gen_key(pattern: i32, i: usize, n: usize, rng: &mut u64) -> u64 {
    match pattern {
        0 => splitmix64(rng),
        1 | 4 => i as u64,
        2 => (n - 1 - i) as u64,
        5 => {
            let block_len = (n + 15) / 16;
            let blk = i / block_len;
            let pos = i % block_len;
            (pos * 16 + (15 - blk)) as u64
        }
        _ => splitmix64(rng) & 15u64,
    }
}

fn run_u64(pattern: i32, n: usize) -> (u64, f64) {
    let mut xs: Vec<u64> = Vec::with_capacity(n);
    let mut rng: u64 = 0x123456789ABCDEF0u64;
    for i in 0..n {
        xs.push(gen_key(pattern, i, n, &mut rng));
    }
    if pattern == 4 {
        let swaps = n / 100;
        let nu = n as u64;
        for _ in 0..swaps {
            let a = (splitmix64(&mut rng) % nu) as usize;
            let b = (splitmix64(&mut rng) % nu) as usize;
            xs.swap(a, b);
        }
    }

    let t0 = Instant::now();
    xs.sort();
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut h: u64 = 0;
    let mut prev: u64 = 0;
    for (i, &v) in xs.iter().enumerate() {
        if i > 0 {
            assert!(prev <= v);
        }
        prev = v;
        h = h.wrapping_add(v.wrapping_mul(i as u64 + 1));
    }
    (h, ms)
}

fn run_f64(pattern: i32, n: usize) -> (u64, f64) {
    let mut xs: Vec<f64> = Vec::with_capacity(n);
    let mut rng: u64 = 0x123456789ABCDEF0u64;
    for i in 0..n {
        let raw = gen_key(pattern, i, n, &mut rng);
        let mag = ((raw & 0x000F_FFFF_FFFF_FFFFu64) as f64) / 4503599627370496.0;
        let v = if (raw >> 63) == 1 { -mag } else { mag };
        xs.push(v);
    }

    let t0 = Instant::now();
    xs.sort_by(|a, b| a.total_cmp(b));
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut h: u64 = 0;
    let mut prev: f64 = 0.0;
    for (i, &v) in xs.iter().enumerate() {
        if i > 0 {
            assert!(prev.total_cmp(&v).is_le());
        }
        prev = v;
        h = h.wrapping_add(v.to_bits().wrapping_mul(i as u64 + 1));
    }
    (h, ms)
}

fn run_pair(pattern: i32, n: usize, use_by_key: bool) -> (u64, f64) {
    let mut xs: Vec<(u64, u32)> = Vec::with_capacity(n);
    let mut rng: u64 = 0x123456789ABCDEF0u64;
    for i in 0..n {
        let k = gen_key(pattern, i, n, &mut rng);
        xs.push((k, i as u32));
    }

    let t0 = Instant::now();
    if use_by_key {
        xs.sort_by_key(|x| x.0);
    } else {
        xs.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut h: u64 = 0;
    let mut prev_k: u64 = 0;
    let mut prev_v: u32 = 0;
    for (i, &(k, v)) in xs.iter().enumerate() {
        if i > 0 {
            assert!(prev_k < k || (prev_k == k && prev_v < v));
        }
        prev_k = k;
        prev_v = v;
        h = h.wrapping_add((k ^ (v as u64)).wrapping_mul(i as u64 + 1));
    }
    (h, ms)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let kind = args.get(1).map(|s| s.as_str()).unwrap_or("u64");
    let pat_str = args.get(2).map(|s| s.as_str()).unwrap_or("random");
    let n: usize = args
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10_000_000);
    assert!(n > 0);

    let pattern = match pat_str {
        "random" => 0,
        "sorted" => 1,
        "reversed" => 2,
        "few" => 3,
        "swaps1pct" => 4,
        "blocks16" => 5,
        _ => panic!("unknown pattern: {pat_str}"),
    };

    let (checksum, ms) = match kind {
        "u64" => run_u64(pattern, n),
        "f64" => run_f64(pattern, n),
        "pair" => run_pair(pattern, n, false),
        "pair_key" => run_pair(pattern, n, true),
        _ => panic!("unknown kind: {kind}"),
    };

    println!("{checksum} {ms:.3}");
}
