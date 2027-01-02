// A lock that lives until the end of a group whose tasks wait: E0043.
use std.io.EventedIo
use std.rc.Rc
use std.sync.Condvar
use std.sync.Mutex
use std.sync.Receiver
use std.sync.channel
use std.thread.JoinHandle
use std.thread.thread_scope
use std.thread.thread_spawn
use std.time.Duration

fn nap(io: EventedIo) { let _ = io.sleep(Duration.from_millis(1u64)) }
fn held(io: EventedIo, mu: Mutex[i64]) {
    let o = mu.try_lock()
    task_group g { g.start(fn() { nap(io) }) }
    io.println(f"{o.is_some()}")
}
fn let_go(io: EventedIo, mu: Mutex[i64]) {
    { let o = mu.try_lock() }
    task_group g { g.start(fn() { nap(io) }) }
}
fn taken_later(io: EventedIo, mu: Mutex[i64]) {
    task_group g { g.start(fn() { nap(io) }) }
    let o = mu.try_lock()
}
fn main() {
    let io = EventedIo.new()
    let mu = Mutex[i64].new(1)
    held(io, mu)
    let_go(io, mu)
    taken_later(io, mu)
}
