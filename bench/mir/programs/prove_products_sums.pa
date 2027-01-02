// Sums of more than two numbers, and facts that have to be added more than once.

fn yes_three(xs: List[i64], a: usize, b: usize, c: usize) -> i64 {
    if a > 100 || b > 100 || c > 100 || a + b + c >= xs.len() { return 0 }
    xs[checked a + b] + xs[checked b + c] + xs[checked a + c]
}

fn no_three(xs: List[i64], a: usize, b: usize, c: usize) -> i64 {
    if a > 100 || b > 100 || c > 100 || a + b + c > xs.len() { return 0 }
    xs[checked a + b] + xs[checked b + c]
}

fn hard_twice_below(xs: List[i64], h: usize, i: usize) -> i64 {
    if xs.len() > 1000 || h > xs.len() / 2 || i >= h { return 0 }
    xs[checked h + i]
}

fn yes_below_twice(xs: List[i64], h: usize, i: usize) -> i64 {
    if h > 1000 || h * 2 > xs.len() || i >= h { return 0 }
    xs[checked h + i]
}

fn no_twice_below(xs: List[i64], h: usize, i: usize) -> i64 {
    if xs.len() > 1000 || h > xs.len() / 2 || i > h { return 0 }
    xs[checked h + i]
}

fn yes_window(xs: List[i64], n: usize) -> i64 {
    var sum = 0i64
    if n > xs.len() { return 0 }
    for i in 0..xs.len() - n {
        for k in 0..n { sum += xs[checked i + k] }
    }
    sum
}

fn no_window(xs: List[i64], n: usize) -> i64 {
    var sum = 0i64
    if n > xs.len() { return 0 }
    for i in 0..xs.len() - n + 2 {
        for k in 0..n { if sum < 9 { sum += xs[checked i + k] } }
    }
    sum
}

fn yes_quarters(xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() / 4 { return 0 }
    xs[checked i * 4] + xs[checked i * 4 + 3]
}

fn no_quarters(xs: List[i64], i: usize) -> i64 {
    if i > xs.len() / 4 { return 0 }
    xs[checked i * 4 + 3]
}

fn yes_back(xs: List[i64]) -> i64 {
    var sum = 0i64
    for i in 0..xs.len() { sum += xs[checked xs.len() - 1 - i] * 2 }
    sum
}

fn no_back(xs: List[i64]) -> i64 {
    var sum = 0i64
    for i in 0..xs.len() { if sum != 0 { sum += xs[checked xs.len() - i] } else { sum = 1 } }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(13, 3)
    io.println(f"{yes_three(xs, 1, 2, 3)} {no_three(xs, 1, 2, 3)} {hard_twice_below(xs, 5, 4)} {no_twice_below(xs, 5, 4)} {yes_below_twice(xs, 5, 4)} {yes_window(xs, 4)} {no_window(xs, 4)}")
    io.println(f"{yes_quarters(xs, 2)} {no_quarters(xs, 2)} {yes_back(xs)} {no_back(xs)}")
}
