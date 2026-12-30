// Calls that wait where nothing can wait: E0059.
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
fn in_loop(io: EventedIo, xs: List[i64]) {
    par for x in xs { if x > 3 { nap(io) } }
}
fn in_kernel_of_kernel(io: EventedIo) {
    par for i in 0..4 { par for j in 0..i { nap(io) } }
}
fn in_shared(io: EventedIo) -> i64 {
    let rc = Rc[i64].new(3)
    rc.with_ref(fn(x) {
        nap(io)
        x
    })
}
fn in_elements(io: EventedIo, inout xs: List[i64]) {
    for x in xs.iter_mut() { x.with_mut(fn(inout v) { nap(io) }) }
}
fn never_called(io: EventedIo) {
    if false { par for i in 0..4 { nap(io) } }
}
fn right_ways(io: EventedIo) {
    let f = fn() { nap(io) }
    f()
    task_group g { g.start(fn() { nap(io) }) }
}
fn main() {
    let io = EventedIo.new()
    in_loop(io, List[i64].new())
    in_kernel_of_kernel(io)
    let _ = in_shared(io)
    var xs = List[i64].filled(3, 1)
    in_elements(io, &xs)
    right_ways(io)
    never_called(io)
    let f: Box[fn(EventedIo) -> ()] = Box.new(fn(io: EventedIo) { nap(io) })
    f(io)
}
