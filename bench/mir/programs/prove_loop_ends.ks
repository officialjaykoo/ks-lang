// Loops up to an end, over it, down to zero and past it.

fn yes_less(xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i < xs.len() {
        sum += xs[checked i]
        i += 1
    }
    sum
}

fn no_less_eq(xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i <= xs.len() {
        if sum > 2 { return sum }
        sum += xs[checked i]
        i += 1
    }
    sum
}

fn yes_for(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    var sum = 0i64
    for i in 0..n { sum += xs[checked i] }
    sum
}

fn no_for(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() + 1 { return 0 }
    var sum = 0i64
    for i in 0..n { sum += xs[checked i] }
    sum
}

fn yes_down(xs: List[i64]) -> i64 {
    var (i, sum) = (xs.len(), 0i64)
    while i > 0 {
        i -= 1
        sum += xs[checked i]
    }
    sum
}

fn no_down_late(xs: List[i64]) -> i64 {
    var (i, sum) = (xs.len(), 0i64)
    while i > 0 {
        if i < xs.len() { sum += 1 }
        if sum > 1 { sum += xs[checked i] }
        i -= 1
        if sum > 3 { break }
    }
    sum
}

// Past zero it goes on at the largest number.
fn no_down_past(xs: List[i64], n: usize) -> i64 {
    if n >= xs.len() { return 0 }
    var (i, sum) = (n, 0i64)
    loop {
        sum += xs[checked i]
        i -= 1
        if sum > 5 { break }
    }
    sum
}

fn yes_down_stops(xs: List[i64], n: usize) -> i64 {
    if n >= xs.len() { return 0 }
    var (i, sum) = (n, 0i64)
    loop {
        sum += xs[checked i]
        if i == 0 { break }
        i -= 1
    }
    sum
}

fn yes_two_steps(xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i + 1 < xs.len() {
        sum += xs[checked i + 1]
        i += 2
    }
    sum
}

fn no_two_steps(xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i + 1 < xs.len() {
        sum += xs[checked i + 2]
        i += 2
        if sum > 3 { break }
    }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    io.println(f"{yes_less(xs)} {no_less_eq(xs)} {yes_for(xs, 6)} {no_for(xs, 6)} {yes_down(xs)} {no_down_late(xs)} {no_down_past(xs, 5)} {yes_down_stops(xs, 5)} {yes_two_steps(xs)} {no_two_steps(xs)}")
}
