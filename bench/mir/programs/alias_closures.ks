// One call gets the same closure twice. If it changes what it took, no parameter that is lent may be told to be alone.

fn both(f: fn() -> i64, g: fn() -> i64) -> i64 {
    let a = f()
    let b = g()
    let c = f()
    a * 100 + b * 10 + c
}

fn pair(x: fn() -> i64, y: fn() -> i64, n: i64) -> i64 {
    var sum = 0
    for i in 0..n { sum += x() * (i + 1) + y() }
    sum
}

// Only looks: here the same closure twice does no harm.
fn looks(x: fn(i64) -> i64, y: fn(i64) -> i64, n: i64) -> i64 {
    var sum = 0
    for i in 0..n { sum += x(i) - 2 * y(i + 1) }
    sum
}

fn counter(start: i64) -> i64 {
    var at = start
    let next = fn [move at]() -> i64 {
        at += 1
        at
    }
    both(next, next) * 1000 + pair(next, next, 4)
}

fn table(k: i64) -> i64 {
    let xs = [k, k + 1, k + 2, k + 3]
    let get = fn [move xs](i: i64) -> i64 { xs[checked (i & 3).wrapping_to_usize()] }
    looks(get, get, 9)
}

fn main() {
    let io = BlockingIo.new()
    io.println(f"{counter(0)} {counter(5)} {table(3)}")
}
