// Tasks that start tasks, down to almost no work: what a task costs.
// Usage: fork-join <n>
fn fib[I: Io + Sync](io: I, n: i64) -> i64 {
    if n < 2 { return n }
    task_group g {
        let a = g.start(fn() { fib(io, n - 1) })
        let b = fib(io, n - 2)
        a.wait(io) + b
    }
}

fn main() {
    let io = BlockingIo.new()
    let n = io.args()[checked 1].try_parse_i64().unwrap()
    io.println(f"{fib(io, n)}")
}
