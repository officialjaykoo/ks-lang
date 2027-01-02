//! Tokio counterpart of `pado/mixed.pa`.
use std::time::Duration;

fn work(mut x: u64) -> u64 {
    for _ in 0..20000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
    }
    x
}

async fn all(tasks: u64, rounds: u64) -> u64 {
    let started: Vec<_> = (0..tasks)
        .map(|i| {
            tokio::spawn(async move {
                let mut x = i + 1;
                for _ in 0..rounds {
                    x = work(x);
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                x
            })
        })
        .collect();
    let mut sum = 0u64;
    for t in started {
        sum = sum.wrapping_add(t.await.unwrap());
    }
    sum
}

fn main() {
    let mut args = std::env::args().skip(1).map(|a| a.parse().unwrap());
    let (tasks, rounds) = (args.next().unwrap(), args.next().unwrap());
    let rt = tasks_rust::runtime();
    println!("{}", rt.block_on(async { tokio::spawn(all(tasks, rounds)).await.unwrap() }));
}
