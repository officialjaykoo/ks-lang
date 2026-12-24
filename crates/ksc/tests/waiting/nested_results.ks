fn work(n: i64) -> i64 {
    var x = n
    for i in 0..300 { x = x.wrapping_mul(31).wrapping_add(i) }
    x & 7
}
fn tree[I: Io + Sync](io: I, depth: i64, seed: i64) -> i64 {
    if depth == 0 { return work(seed) }
    var sum = 0
    task_group outer {
        let a = outer.start(fn() { tree(io, depth - 1, seed * 3) })
        let b = outer.start(fn() { tree(io, depth - 1, seed * 3 + 1) })
        let _ = outer.start(fn() { tree(io, depth - 1, seed) })
        task_group inner {
            let c = inner.start(fn() { tree(io, depth - 1, seed * 3 + 2) })
            inner.start(fn() { let _ = work(seed) })
            sum += a.wait(io)
            sum += c.wait(io)
        }
        sum += b.wait(io)
    }
    sum
}
fn main() {
    let io = BlockingIo.new()
    for r in 0..5 { io.println(f"{tree(io, 7, r)}") }
}
