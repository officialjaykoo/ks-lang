// Functions that wait in many places: what they still need has to be there afterwards.
use std.io.EventedIo
use std.sync.channel
use std.thread.JoinHandle
use std.thread.thread_spawn
use std.time.Duration
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line(n: i64) {
    show(n)
    put(10)
}
type Noisy { n: i64 }
impl Drop for Noisy {
    fn drop(inout self) { line(self.n) }
}
fn nap(io: Io) { let _ = io.sleep(Duration.from_millis(1u64)) }
fn in_loop(io: Io, xs: List[i64]) -> i64 {
    var sum = 0
    for x in xs {
        let before = sum + x
        if x % 2 == 0 { nap(io) }
        sum = before * 2
    }
    for i in 0..3 {
        if i == 1 { continue }
        nap(io)
        sum += i
    }
    sum
}
fn across_drops(io: Io, early: bool) -> i64 {
    let a = Noisy(n: 1)
    {
        let b = Noisy(n: 2)
        nap(io)
    }
    let c = Noisy(n: 3)
    if early { return 30 }
    nap(io)
    let d = move c
    nap(io)
    d.n + a.n
}
fn in_closure(io: Io, n: i64) -> i64 {
    var count = n
    var add = fn [&count](k: i64) {
        nap(io)
        count += k
    }
    add(3)
    add(4)
    count
}
fn never_reached(io: Io, n: i64) -> i64 {
    if n > 1000 { nap(io) }
    let xs = List[i64].filled(2, n)
    if false { nap(io) }
    xs[0] + xs[1]
}
fn lent(io: Io, inout xs: List[List[i64]], i: usize) -> i64 {
    xs[checked i].push(later(io, 7))
    let all = xs[checked i][..]
    nap(io)
    all.len().wrapping_to_i64() + all[checked 0]
}
fn later(io: Io, n: i64) -> i64 {
    nap(io)
    n
}
fn texts(io: Io, name: Str) -> String {
    let a = f"<{name}>".to_string()
    nap(io)
    let b = a.clone()
    nap(io)
    f"{a}{b}".to_string()
}
fn matched(io: Io, of: Option[List[i64]]) -> i64 {
    match of {
        Some(xs) => {
            nap(io)
            xs.len().wrapping_to_i64()
        }
        None => later(io, -1),
    }
}
fn fails(io: Io, n: i64) -> Result[i64, i64] {
    let of = Noisy(n: 40 + n)
    let x = check(io, n)?
    nap(io)
    Ok(x + of.n)
}
fn check(io: Io, n: i64) -> Result[i64, i64] {
    nap(io)
    if n > 1 { Err(n) } else { Ok(n) }
}
fn joined(io: Io) -> i64 {
    var hs = List[JoinHandle[i64]].new()
    for i in 0..3 { hs.push(thread_spawn(fn [move i]() { i * 5 })) }
    var sum = 0
    for h in hs.into_iter() { sum += h.join_on(io) }
    sum
}
fn received(io: EventedIo) -> i64 {
    let (tx, rx) = channel[i64](1usize)
    var sum = 0
    task_group g {
        g.start(fn [move tx]() { for i in 0..4 { let _ = tx.send_on(io, i) } })
        for _ in 0..4 { sum += rx.recv_on(io).unwrap_or(0) }
    }
    sum
}
fn numbers() -> List[i64] {
    var xs = List[i64].new()
    for i in 1..5 { xs.push(i) }
    xs
}
fn main() {
    let io = EventedIo.new()
    line(in_loop(io, numbers()))
    line(across_drops(io, true))
    line(across_drops(io, false))
    line(in_closure(io, 10))
    line(never_reached(io, 8))
    var xs = List[List[i64]].new()
    xs.push(List[i64].new())
    line(lent(io, &xs, 0))
    line(texts(io, "ab").byte_len().wrapping_to_i64())
    line(matched(io, Some(List[i64].filled(4, 1))))
    line(matched(io, None))
    line(fails(io, 1).unwrap_or(-5))
    line(fails(io, 2).unwrap_or(-5))
    line(joined(io))
    line(received(io))
}
