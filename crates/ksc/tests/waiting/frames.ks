use std.sync.Ordering
use std.io.EventedIo
use std.sync.Arc
use std.sync.AtomicI64
use std.sync.Mutex
use std.time.Duration
type Loud {
    name: String,
    log: Arc[Mutex[List[String]]],
}
impl Drop for Loud {
    fn drop(inout self) {
        var g = self.log.get().lock()
        g.value_mut().push(self.name.clone())
    }
}

trait Step {
    fn step(self, io: Io, x: i64) -> i64
}
type Slow { by: i64 }
type Fast { by: i64 }
impl Step for Slow {
    fn step(self, io: Io, x: i64) -> i64 {
        let _ = io.sleep(Duration.from_millis(1u64))
        x + self.by
    }
}
impl Step for Fast {
    fn step(self, io: Io, x: i64) -> i64 { x * self.by }
}

fn twice[S: Step](io: Io, s: S, x: i64) -> i64 {
    let a = s.step(io, x)
    let b = s.step(io, a)
    a * 1000 + b
}

fn sum_slowly(io: Io, xs: Slice[i64], inout total: i64) {
    for i in 0..xs.len() {
        if i % 5 == 0 { let _ = io.sleep(Duration.from_nanos(1000u64)) }
        total += xs[i]
    }
}

fn first_even(io: Io, xs: List[i64]) -> Option[i64] {
    for x in xs {
        let _ = io.sleep(Duration.from_nanos(0u64))
        if x % 2 == 0 { return Some(x) }
    }
    None
}

fn failing(io: Io, n: i64) -> Result[String, IoError] {
    let s = f"n{n}".to_string()
    let _ = io.sleep(Duration.from_nanos(10u64))
    if n > 2 { return Err(IoError.TimedOut) }
    Ok(s)
}

fn chain(io: Io) -> Result[i64, IoError] {
    var total = 0
    for i in 0..5 {
        let s = failing(io, i)?
        total += s.byte_len().try_to_i64().unwrap()
    }
    Ok(total)
}

fn main() {
    let io = EventedIo.new()
    println_all(io)
}

fn println_all[I: Io + Sync](io: I) {
    io.println(f"{twice(io, Slow(by: 3), 4)} {twice(io, Fast(by: 3), 4)}")
    var xs = List[i64].new()
    for i in 0..23 { xs.push(i) }
    var total = 100
    sum_slowly(io, xs[..], &total)
    io.println(f"{total}")
    var evens = List[i64].new()
    evens.push(3)
    evens.push(5)
    evens.push(8)
    evens.push(9)
    io.println(f"{first_even(io, evens).unwrap()}")
    match chain(io) {
        Ok(n) => io.println(f"ok {n}"),
        Err(e) => io.println("err"),
    }
    let log = Arc.new(Mutex[List[String]].new(List[String].new()))
    {
        let a = Loud(name: "a".to_string(), log: log.clone())
        let _ = io.sleep(Duration.from_millis(1u64))
        let b = Loud(name: "b".to_string(), log: log.clone())
        let _ = io.sleep(Duration.from_millis(1u64))
    }
    let done = AtomicI64.new(0)
    task_group g {
        for i in 0..100 {
            let who = Loud(name: f"t{i}".to_string(), log: log.clone())
            g.start(fn[move i, move who]() {
                var acc = 0
                for k in 0..10 {
                    let _ = io.sleep(Duration.from_nanos(((i * k) % 7).try_to_u64().unwrap()))
                    acc += k * i
                }
                let _ = done.fetch_add(acc, Ordering.Relaxed)
            })
        }
    }
    var logged = 0usize
    {
        let g = log.get().lock()
        logged = g.value().len()
    }
    io.println(f"{done.load(Ordering.Relaxed)} {logged}")
}
