// `break`, `continue`, and loops in loops.

fn yes_continue(xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i < xs.len() {
        i += 1
        if i % 2 == 0 { continue }
        sum += xs[checked i - 1]
    }
    sum
}

fn no_continue(xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i < xs.len() {
        i += 1
        if i % 2 == 0 { continue }
        sum += xs[checked i]
    }
    sum
}

fn yes_found(xs: List[i64], x: i64) -> i64 {
    var i = 0usize
    while i < xs.len() {
        if xs[checked i] == x { break }
        i += 1
    }
    if i < xs.len() { xs[checked i] } else { 0 }
}

fn half_found(xs: List[i64], x: i64) -> i64 {
    var i = 0usize
    while i < xs.len() {
        if xs[checked i] == x { break }
        i += 1
    }
    xs[checked i]
}

fn hard_behind_break(xs: List[i64]) -> i64 {
    var (i, last) = (0usize, 0usize)
    loop {
        if i >= xs.len() { break }
        last = i
        i += 1
    }
    if i > 0 { xs[checked last] } else { 0 }
}

fn yes_pairs(xs: List[i64]) -> i64 {
    var sum = 0i64
    for i in 0..xs.len() {
        for k in i + 1..xs.len() { sum += xs[checked i] * xs[checked k] }
    }
    sum
}

fn no_pairs_late(xs: List[i64]) -> i64 {
    var sum = 0i64
    for i in 0..xs.len() {
        for k in i + 1..xs.len() { if sum < 9 { sum += xs[checked k + 1] } }
        if sum > 2 { break }
    }
    sum
}

fn half_inner(xs: List[i64], n: usize) -> i64 {
    var sum = 0i64
    for i in 0..xs.len() {
        for k in 0..n { sum += xs[checked i] + xs[checked k] }
    }
    sum
}

fn yes_sorted(xs: List[i64]) -> List[i64] {
    var ys = xs.copy()
    for i in 1..ys.len() {
        var k = i
        while k > 0 && ys[checked k - 1] > ys[checked k] {
            let x = ys[checked k]
            ys[checked k] = ys[checked k - 1]
            ys[checked k - 1] = x
            k -= 1
        }
    }
    ys
}

fn hard_until(xs: List[i64], n: usize) -> i64 {
    var (low, high, sum) = (0usize, xs.len(), 0i64)
    while low < high {
        let middle = low + (high - low) / 2
        sum += xs[checked middle]
        if middle < n { low = middle + 1 } else { high = middle }
    }
    sum
}

fn no_until(xs: List[i64], n: usize) -> i64 {
    var (low, high, sum) = (0usize, xs.len(), 0i64)
    while low <= high {
        let middle = low + (high - low) / 2
        if sum > 2 { break }
        sum += xs[checked middle]
        if middle < n { low = middle + 1 } else { high = middle }
    }
    sum
}

// Two counters that go up together stay as far apart as they were.
fn yes_together(xs: List[i64]) -> i64 {
    var (i, k, sum) = (0usize, 1usize, 0i64)
    while k < xs.len() {
        if i < k { sum += xs[checked i + 1] }
        i += 1
        k += 1
    }
    sum
}

fn no_together(xs: List[i64]) -> i64 {
    var (i, k, sum) = (0usize, 1usize, 0i64)
    while k < xs.len() {
        if i < k { sum += xs[checked i + 2] }
        if sum > 3 { break }
        i += 1
        k += 1
    }
    sum
}

// `start` may be below zero, and then `i` gets too large.
fn no_together_below(xs: Array[i64, 8], start: i64) -> i64 {
    var i = 0i64
    var k = start
    var sum = 0i64
    while k < 8 {
        if i == k { sum += 1 }
        sum += xs[checked i.wrapping_to_usize()]
        i += 1
        k += 1
    }
    sum
}

fn yes_together_above(xs: Array[i64, 8], start: i64) -> i64 {
    if start < 0 { return 0 }
    var i = 0i64
    var k = start
    var sum = 0i64
    while k < 8 {
        if i == k { sum += 1 }
        sum += xs[checked i.wrapping_to_usize()]
        i += 1
        k += 1
    }
    sum
}

// With an even length, the last access of `no_continue` is inside.
fn longer(xs: List[i64]) -> List[i64] {
    var all = xs.copy()
    all.push(7)
    all
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(5, 3)
    var ys = List[i64].new()
    for x in [4i64, 1, 3, 2, 5][..] { ys.push(x) }
    io.println(f"{yes_continue(xs)} {no_continue(longer(ys))} {yes_found(ys, 3)} {half_found(ys, 3)} {hard_behind_break(ys)} {yes_pairs(ys)} {no_pairs_late(ys)} {half_inner(ys, 4)} {hard_until(ys, 3)} {no_until(ys, 3)} {yes_together(ys)} {no_together(ys)} {no_together_below(Array.filled(2), 0)} {yes_together_above(Array.filled(2), 3)}")
    let sorted = yes_sorted(ys)
    for x in sorted { io.println(f"{x}") }
}
