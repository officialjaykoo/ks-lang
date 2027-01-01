use std.sync.Ordering
use std.io.EventedIo
use std.sync.AtomicI64
use std.sync.channel
// Values through channels between tasks.
// Usage: channels many <messages>   four senders, one receiver, room for 100
//        channels pairs <messages>  1000 pairs of tasks that answer each other, room for 1
fn many[I: Io + Sync](io: I, n: i64) -> i64 {
    let (tx, rx) = channel[i64](100usize)
    task_group g {
        for s in 0..4 {
            let tx = tx.clone()
            g.start(fn [move s, move tx]() {
                for i in 0..n / 4 { let _ = tx.send_on(io, i * 4 + s) }
            })
        }
        let sum = g.start(fn() {
            var sum = 0
            for _ in 0..n / 4 * 4 { sum += rx.recv_on(io).unwrap() }
            sum
        })
        sum.wait(io)
    }
}

fn pairs[I: Io + Sync](io: I, n: i64) -> i64 {
    let sum = AtomicI64.new(0)
    task_group g {
        for _ in 0..1000 {
            let (ask, asked) = channel[i64](1usize)
            let (tell, told) = channel[i64](1usize)
            g.start(fn [move asked, move tell]() {
                loop {
                    match asked.recv_on(io) {
                        Ok(x) => { let _ = tell.send_on(io, x + 1) },
                        Err(_) => break,
                    }
                }
            })
            g.start(fn [move ask, move told]() {
                var x = 0
                for _ in 0..n / 2000 {
                    let _ = ask.send_on(io, x)
                    x = told.recv_on(io).unwrap()
                }
                let _ = sum.fetch_add(x, Ordering.Relaxed)
            })
        }
    }
    sum.load(Ordering.Relaxed)
}

fn main() {
    let io = EventedIo.new()
    let args = io.args()
    let n = args[checked 2].try_parse_i64().unwrap()
    let sum = if args[checked 1].as_str() == "many" { many(io, n) } else { pairs(io, n) }
    io.println(f"{sum}")
}
