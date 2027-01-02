//! Tokio counterpart of `pado/arc.pa`.
use std::sync::Arc;

async fn run(is_shared: bool, clones: i64) -> i64 {
    let one = Arc::new(1i64);
    let mut tasks = Vec::with_capacity(64);
    for _ in 0..64 {
        let mine = if is_shared { one.clone() } else { Arc::new(1i64) };
        tasks.push(tokio::spawn(async move {
            let mut n = 0;
            for _ in 0..clones / 64 / 1000 {
                for _ in 0..1000 {
                    let other = mine.clone();
                    n += *other;
                }
                tokio::task::yield_now().await;
            }
            n
        }));
    }
    let mut sum = 0;
    for t in tasks {
        sum += t.await.unwrap();
    }
    sum
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let run = run(args[1] == "shared", args[2].parse().unwrap());
    println!("{}", tasks_rust::runtime().block_on(async { tokio::spawn(run).await.unwrap() }));
}
