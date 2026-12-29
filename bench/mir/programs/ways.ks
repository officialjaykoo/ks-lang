fn kind(n: i64) -> i64 {
    let a = if n < 0 { -1 } else if n == 0 { 0 } else { 1 }
    let b = if n % 2 == 0 { a * 10 } else { let c = a + 1
        c * 100 }
    a + b
}
fn early(n: i64) -> i64 {
    if n > 100 { return 1 }
    if n > 50 {
        if n % 2 == 0 { return 2 } else { return 3 }
    }
    var x = n
    if x < 10 { x += 5 }
    x
}
fn both(n: i64) -> i64 { if n > 3 { return n * 2 } else { return n * 3 } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{kind(-4)} {kind(-3)} {kind(0)} {kind(7)} {kind(8)}")
    io.println(f"{early(101)} {early(60)} {early(61)} {early(3)} {early(20)} {both(3)} {both(4)}")
}
