//! Tokio counterpart of `pado/channels.pa`.
use tokio::sync::mpsc::channel;

async fn many(n: i64) -> i64 {
    let (tx, mut rx) = channel(100);
    for s in 0..4 {
        let tx = tx.clone();
        tokio::spawn(async move {
            for i in 0..n / 4 {
                let _ = tx.send(i * 4 + s).await;
            }
        });
    }
    let sum = tokio::spawn(async move {
        let mut sum = 0;
        for _ in 0..n / 4 * 4 {
            sum += rx.recv().await.unwrap();
        }
        sum
    });
    sum.await.unwrap()
}

async fn pairs(n: i64) -> i64 {
    let mut started = Vec::with_capacity(1000);
    for _ in 0..1000 {
        let (ask, mut asked) = channel::<i64>(1);
        let (tell, mut told) = channel::<i64>(1);
        tokio::spawn(async move {
            while let Some(x) = asked.recv().await {
                let _ = tell.send(x + 1).await;
            }
        });
        started.push(tokio::spawn(async move {
            let mut x = 0;
            for _ in 0..n / 2000 {
                let _ = ask.send(x).await;
                x = told.recv().await.unwrap();
            }
            x
        }));
    }
    let mut sum = 0;
    for t in started {
        sum += t.await.unwrap();
    }
    sum
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let n = args[2].parse().unwrap();
    let is_many = args[1] == "many";
    let run = async move { if is_many { many(n).await } else { pairs(n).await } };
    println!("{}", tasks_rust::runtime().block_on(async { tokio::spawn(run).await.unwrap() }));
}
