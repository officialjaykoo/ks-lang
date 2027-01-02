//! Rayon counterpart of `pado/scaling.pa`.
use rayon::prelude::*;

fn steps(n: u64) -> i64 {
    let (mut x, mut count) = (n, 0);
    while x > 1 {
        x = if x % 2 == 0 { x / 2 } else { x.wrapping_mul(3).wrapping_add(1) };
        count += 1;
    }
    count
}

fn main() {
    let n: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
    println!("{}", (1..n).into_par_iter().map(steps).sum::<i64>());
}
