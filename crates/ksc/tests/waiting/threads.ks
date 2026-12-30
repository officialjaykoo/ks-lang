use std.io.EventedIo
use std.thread.thread_scope
use std.thread.thread_spawn
use std.time.Duration
fn waits(io: Io) { let _ = io.sleep(Duration.from_millis(1u64)) }
fn main() {
    let io = EventedIo.new()
    let h = thread_spawn(fn[move io]() { waits(io) })
    h.join()
    thread_scope(fn(s) {
        s.spawn(fn() { waits(io) })
        s.spawn(fn() { waits(io) })
    })
    io.println("ok")
}
