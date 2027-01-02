fn steps(start: u64) -> u64 {
    var (n, count) = (start, 0u64)
    while n != 1 {
        n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 }
        count += 1
    }
    count
}
fn skips(most: i64) -> i64 {
    var t = 0
    for i in 0..most {
        if i % 3 == 0 { continue }
        for j in i..most {
            if j * i > 40 { break }
            t += j
        }
        if t > 500 { break }
    }
    t
}
fn first_square(above: i64) -> i64 {
    var i = 0
    loop {
        i += 1
        if i * i <= above { continue }
        break
    }
    i
}
fn endless(n: i64) -> i64 {
    var i = n
    loop {
        if i % 7 == 0 { return i }
        i += 1
    }
}
fn nothing(n: i64) -> i64 { var c = 0
    for _ in 5..n { c += 1 }
    c }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{steps(27)} {steps(1)} {skips(20)} {skips(0)}")
    io.println(f"{first_square(50)} {endless(15)} {endless(14)} {nothing(3)} {nothing(9)}")
}
