use std.io.EventedIo
use std.thread.JoinHandle
use std.thread.thread_spawn
// Threads that are joined on every way, so that no end of a value has to wait for one.
fn both(io: Io, flag: bool) -> i64 {
    let h = thread_spawn(fn() { 5 })
    if flag { return h.join_on(io) }
    h.join_on(io) + 1
}

fn list(io: Io, n: i64) -> i64 {
    var hs = List[JoinHandle[i64]].new()
    for i in 0..n { hs.push(thread_spawn(fn[move i]() { i * 3 })) }
    var sum = 0
    for h in hs.into_iter() { sum += h.join_on(io) }
    sum
}

fn in_a_task[I: Io + Sync](io: I) -> i64 {
    task_group g {
        let h = thread_spawn(fn() { 7 })
        g.start(fn[move h]() { h.join_on(io) }).wait(io)
    }
}

fn maybe(io: Io, move h: Option[JoinHandle[i64]]) -> i64 {
    match h {
        Some(h) => h.join_on(io),
        None => 0,
    }
}

fn main() {
    let io = EventedIo.new()
    // A thread of its own may block as it likes.
    thread_spawn(fn() { let h = thread_spawn(fn() { 5 }) }).join_on(io)
    let some = maybe(io, Some(thread_spawn(fn() { 9 })))
    io.println(f"{both(io, true)} {both(io, false)} {list(io, 9)} {in_a_task(io)} {some} {maybe(io, None)}")
}
