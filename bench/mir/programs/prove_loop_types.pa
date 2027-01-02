// Counters with other types, and those that wrap.

fn yes_u32(xs: List[i64], n: u32) -> i64 {
    var (i, sum) = (0u32, 0i64)
    while i < n && i.to_usize() < xs.len() {
        sum += xs[checked i.to_usize()]
        i += 1
    }
    sum
}

fn no_u32(xs: List[i64], n: u32) -> i64 {
    var (i, sum) = (0u32, 0i64)
    while i < n {
        sum += xs[checked i.to_usize()]
        i += 1
    }
    sum
}

fn yes_signed(xs: List[i64]) -> i64 {
    var i = 0i64
    var sum = 0i64
    let n = xs.len().wrapping_to_i64()
    while i < n {
        sum += xs[checked i.wrapping_to_usize()]
        i += 1
    }
    sum
}

fn no_signed(xs: List[i64]) -> i64 {
    var i = 0i64
    var sum = 0i64
    let n = xs.len().wrapping_to_i64()
    while i < n {
        i += 1
        if sum > 3 { return sum }
        sum += xs[checked i.wrapping_to_usize()]
    }
    sum
}

fn no_signed_down(xs: List[i64]) -> i64 {
    var i = xs.len().wrapping_to_i64() - 1
    var sum = 0i64
    while i >= -1 {
        if sum > 9 { break }
        sum += xs[checked i.wrapping_to_usize()]
        i -= 1
    }
    sum
}

fn yes_signed_down(xs: List[i64]) -> i64 {
    var i = xs.len().wrapping_to_i64() - 1
    var sum = 0i64
    while i >= 0 {
        sum += xs[checked i.wrapping_to_usize()]
        i -= 1
    }
    sum
}

// It wraps at 256, and then `i` is 0 again.
fn yes_u8(all: Array[i64, 256]) -> i64 {
    var (i, sum) = (0u8, 0i64)
    loop {
        sum += all[checked i.to_usize()]
        i += 1
        if i == 0 { break }
    }
    sum
}

fn no_u8(all: Array[i64, 255]) -> i64 {
    var (i, sum) = (0u8, 0i64)
    loop {
        sum += all[checked i.to_usize()]
        i += 1
        if i == 200 { break }
    }
    sum
}

fn no_step_wraps(xs: List[i64], by: usize) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i < xs.len() {
        sum += xs[checked i + by]
        i += 1
        if sum > 3 { break }
    }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(5, 3)
    let (a, b): (Array[i64, 256], Array[i64, 255]) = (Array.filled(1), Array.filled(2))
    io.println(f"{yes_u32(xs, 9)} {no_u32(xs, 5)} {yes_signed(xs)} {no_signed(xs)} {no_signed_down(xs)} {yes_signed_down(xs)} {yes_u8(a)} {no_u8(b)} {no_step_wraps(xs, 1)}")
}
