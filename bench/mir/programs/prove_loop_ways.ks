// Several ways go back to the start of a loop. What holds on each of them has to be found where they meet, before that.

fn yes_wraps(xs: Slice[u8], period: usize, n: usize) -> i64 {
    var pos = 0usize
    var sum = 0
    var left = n
    while left > 0 {
        assert(pos + 64 <= xs.len())
        sum += xs[pos + 3].to_i64()
        left -= 1
        pos += 60
        if pos >= period { pos -= period }
    }
    sum
}
// The same without a condition of its own, and with nothing behind the `if`.
fn yes_endless(xs: Slice[u8], period: usize, n: usize) -> i64 {
    var pos = 0usize
    var sum = 0
    var left = n
    loop {
        if left == 0 { break }
        assert(pos + 64 <= xs.len())
        sum += xs[pos + 3].to_i64()
        left -= 1
        pos += 60
        if pos >= period { pos -= period } else if left == 7 { pos = 0 }
    }
    sum
}
// One of the ways does not know it.
fn no_wraps(xs: Slice[u8], next: usize, n: usize) -> i64 {
    var pos = 0usize
    var sum = 0
    var left = n
    while left > 0 {
        assert(pos.wrapping_add(64) <= xs.len())
        sum += xs[checked pos + 3].to_i64()
        left -= 1
        pos += 60
        if left == next { pos = next }
    }
    sum
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[u8].new()
    for i in 0..200usize { xs.push((i % 251).wrapping_to_u8()) }
    io.println(f"{yes_wraps(xs[..], 100, 9)} {yes_endless(xs[..], 90, 9)} {no_wraps(xs[..], 2, 4)}")
}
