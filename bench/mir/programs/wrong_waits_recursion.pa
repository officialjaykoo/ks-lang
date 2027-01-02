// Functions that wait and call themselves: E0058.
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
fn ping(io: EventedIo, n: i64) { if n > 0 { pong(io, n - 1) } }
fn pong(io: EventedIo, n: i64) {
    nap(io)
    ping(io, n)
    ping(io, n - 1)
}
type Tree { kids: List[Tree], n: i64 }
impl Tree {
    fn walk(self, io: EventedIo) -> i64 {
        var sum = self.n
        for kid in self.kids { sum += kid.walk(io) }
        nap(io)
        sum
    }
}
fn generic[T: Copy](io: EventedIo, x: T, n: i64) {
    nap(io)
    if n > 0 { generic(io, x, n - 1) }
}
fn through_tasks(io: EventedIo, n: i64) {
    if n > 0 { task_group g { g.start(fn() { through_tasks(io, n - 1) }) } }
    nap(io)
}
fn does_not_wait(n: i64) -> i64 { if n > 0 { does_not_wait(n - 1) } else { 0 } }
fn main() {
    let io = EventedIo.new()
    ping(io, 3)
    let tree = Tree(kids: List.new(), n: 3)
    io.println(f"{tree.walk(io)}")
    generic(io, 1, 2)
    generic(io, true, 2)
    through_tasks(io, 3)
    io.println(f"{does_not_wait(3)}")
}
