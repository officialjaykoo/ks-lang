use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.AtomicI64
use std.task.Task
// Many tasks.
// Usage: many-tasks start <n>  n tasks with a result each, 1000 at a time
//        many-tasks sleep <n>  n tasks that all sleep at the same time
//        many-tasks nap <n>    n tasks that sleep for 1 ms, 50 times
fn start_all[I: Io + Sync](io: I, n: i64) -> i64 {
    var sum = 0
    for round in 0..n / 1000 {
        task_group g {
            var tasks = List[Task[i64]].with_capacity(1000usize)
            for i in 0..1000 {
                tasks.push(g.start(fn [move round, move i]() { round ^ i }))
            }
            for t in tasks.into_iter() { sum += t.wait(io) }
        }
    }
    sum
}

fn sleep_all[I: Io + Sync](io: I, n: i64, times: i64, millis: u64) -> i64 {
    let sum = AtomicI64.new(0)
    task_group g {
        for i in 0..n {
            g.start(fn [move i]() {
                for _ in 0..times { let _ = io.sleep(Duration.from_millis(millis)) }
                let _ = sum.fetch_add(i, Ordering.Relaxed)
            })
        }
    }
    sum.load(Ordering.Relaxed)
}

fn main() {
    let io = EventedIo.new()
    let args = io.args()
    let n = args[checked 2].try_parse_i64().unwrap()
    let kind = args[checked 1].as_str()
    let sum = if kind == "start" { start_all(io, n) } else if kind == "sleep" { sleep_all(io, n, 1, 200u64) } else { sleep_all(io, n, 50, 1u64) }
    io.println(f"{sum}")
}
