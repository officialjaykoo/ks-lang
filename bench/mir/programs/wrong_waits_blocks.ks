// What blocks a thread in a function that waits: E0060. Only ends of values that happen count.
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
fn five() -> JoinHandle[i64] { thread_spawn(fn() { 5 }) }
fn get(rx: Receiver[i64]) -> bool { rx.recv().is_ok() }
fn below() { let h = five() }
type Holder { handle: JoinHandle[i64], n: i64 }
impl Holder {
    fn finish(move self) -> i64 { self.handle.join() }
}
fn calls(io: EventedIo) {
    nap(io)
    let (tx, rx) = channel[i64](1usize)
    let _ = get(rx)
    let _ = rx.recv()
    let f = fn() { let _ = rx.recv() }
    f()
    below()
    let _ = Holder(handle: five(), n: 3).finish()
}
fn all_joined(io: EventedIo) {
    var hs = List[JoinHandle[i64]].new()
    hs.push(five())
    for h in hs.into_iter() { let _ = h.join_on(io) }
    let h = five()
    let _ = h.join_on(io)
}
fn leaves_early(io: EventedIo) {
    var hs = List[JoinHandle[i64]].new()
    hs.push(five())
    for h in hs.into_iter() {
        let _ = h.join_on(io)
        break
    }
}
fn one_way(io: EventedIo, now: bool) {
    let h = five()
    if now { return }
    let _ = h.join_on(io)
}
fn new_value(io: EventedIo) {
    var h = five()
    h = five()
    let _ = h.join_on(io)
}
fn part_left(io: EventedIo) {
    let of = Holder(handle: five(), n: 3)
    let h = move of.handle
    let _ = h.join_on(io)
    let other = Holder(handle: five(), n: of.n)
    nap(io)
}
fn in_values(io: EventedIo) {
    nap(io)
    let a = Some(five())
    let b = (five(), 3)
    let h = five()
    let c = Box.new(fn [move h]() -> i64 { 3 })
}
fn in_list(io: EventedIo) {
    nap(io)
    var hs = List[JoinHandle[i64]].new()
    hs.push(five())
}
fn in_loop(io: EventedIo) {
    for i in 0..3 {
        let h = five()
        nap(io)
        if i == 1 { continue }
        let _ = h.join_on(io)
    }
}
fn in_task(io: EventedIo) {
    let h = five()
    task_group g { g.start(fn [move h]() { nap(io) }) }
}
fn result_of_task(io: EventedIo) {
    task_group g {
        let t = g.start(fn() {
            nap(io)
            five()
        })
    }
}
fn does_not_wait() {
    let h = five()
    let (tx, rx) = channel[i64](1usize)
    let _ = rx.recv()
}
fn main() {
    let io = EventedIo.new()
    calls(io)
    all_joined(io)
    leaves_early(io)
    one_way(io, true)
    new_value(io)
    part_left(io)
    in_values(io)
    in_list(io)
    in_loop(io)
    in_task(io)
    result_of_task(io)
    thread_scope(fn(s) { s.spawn(fn() { does_not_wait() }) })
}
