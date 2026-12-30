use std.sync.Ordering
use std.time.Duration
use std.io.EventedIo
use std.sync.AtomicI64
fn main() {
    let io = EventedIo.new()
    let done = AtomicI64.new(0)
    for r in 0..3 {
        task_group g {
            for i in 0..100 {
                g.start(fn[move i]() { 
                   let _ = io.sleep(Duration.from_nanos(5u64))
                   let _ = done.fetch_add(i, Ordering.Relaxed) })
            }
        }
        io.println(f"{done.load(Ordering.Relaxed)}")
    }
    for r in 0..3 {
        task_group g {
            for i in 0..100 {
                g.start(fn[move i]() { 
                   let _ = io.sleep(Duration.from_millis(2u64))
                   let _ = done.fetch_add(i, Ordering.Relaxed) })
            }
        }
        io.println(f"{done.load(Ordering.Relaxed)}")
    }
}
