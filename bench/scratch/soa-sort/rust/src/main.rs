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

#[allow(dead_code)]
struct Wide {
    key: u64,
    f0: f64,
    f1: f64,
    f2: f64,
    f3: f64,
    f4: f64,
    f5: f64,
    f6: f64,
    f7: f64,
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let n: usize = args
        .get(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2_000_000);
    assert!(n > 0);

    let mut xs: Vec<Wide> = Vec::with_capacity(n);
    let mut rng: u64 = 0x123456789ABCDEF0u64;
    for i in 0..n {
        let k = splitmix64(&mut rng);
        let b = (i % 1024) as f64;
        xs.push(Wide {
            key: k,
            f0: b,
            f1: b + 1.0,
            f2: b + 2.0,
            f3: b + 3.0,
            f4: b + 4.0,
            f5: b + 5.0,
            f6: b + 6.0,
            f7: b + 7.0,
        });
    }

    let t0 = Instant::now();
    xs.sort_by_key(|w| w.key);
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    let mut h: u64 = 0;
    let mut prev_k: u64 = 0;
    for (i, w) in xs.iter().enumerate() {
        if i > 0 {
            assert!(prev_k <= w.key);
        }
        prev_k = w.key;
        let fsum = (w.f0 + w.f7) as u64;
        h = h.wrapping_add((w.key ^ fsum).wrapping_mul(i as u64 + 1));
    }

    println!("{h} {ms:.3}");
}
