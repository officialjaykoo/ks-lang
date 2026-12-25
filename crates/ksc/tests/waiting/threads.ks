use std.io
use std.time
fn waits(io: Io) { io.sleep(Duration.from_millis(1u64)) }
fn main() {
    let io = IocpIo.new()
    let h = thread_spawn(fn[move io]() { waits(io) })
    h.join()
    thread_scope(fn(s) {
        s.spawn(fn() { waits(io) })
        s.spawn(fn() { waits(io) })
    })
    io.println("ok")
}
