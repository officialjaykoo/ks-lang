//! Tokio counterpart of `pado/many_tasks.pa`.
use std::time::Duration;

async fn start_all(n: i64) -> i64 {
    let mut sum = 0;
    for round in 0..n / 1000 {
        let mut tasks = Vec::with_capacity(1000);
        for i in 0..1000 {
            tasks.push(tokio::spawn(async move { round ^ i }));
        }
        for t in tasks {
            sum += t.await.unwrap();
        }
    }
    sum
}

async fn sleep_all(n: i64, times: i64, millis: u64) -> i64 {
    let mut tasks = Vec::with_capacity(n as usize);
    for i in 0..n {
        tasks.push(tokio::spawn(async move {
            for _ in 0..times {
                tokio::time::sleep(Duration::from_millis(millis)).await;
            }
            i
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
    let n = args[2].parse().unwrap();
    let run = async move {
        match args[1].as_str() {
            "start" => start_all(n).await,
            "sleep" => sleep_all(n, 1, 200).await,
            _ => sleep_all(n, 50, 1).await,
        }
    };
    println!("{}", tasks_rust::runtime().block_on(async { tokio::spawn(run).await.unwrap() }));
}
