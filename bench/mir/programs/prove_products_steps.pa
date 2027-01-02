// Rows that are counted, squares, and products of signed numbers.

// `at` goes up by one row in each round.
fn yes_row_starts(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var (i, sum) = (0usize, 0i64)
    while i < rows {
        let row = xs[checked i * cols..(i + 1) * cols]
        for x in row { sum += x }
        i += 1
    }
    sum
}

fn half_row_starts(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var (i, sum) = (0usize, 0i64)
    while i < rows {
        let row = xs[checked i * cols..(i + 2) * cols]
        for x in row { sum += x }
        i += 1
        if sum > 9 { break }
    }
    sum
}

fn yes_two_loops(rows: usize, cols: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..rows {
        for k in 0..cols { xs.push(i.wrapping_to_i64() + k.wrapping_to_i64()) }
    }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { sum += xs[checked i * cols + k] }
    }
    sum
}

fn no_two_loops(rows: usize, cols: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..rows {
        for k in 0..cols { if k != 50 { xs.push(i.wrapping_to_i64() + k.wrapping_to_i64()) } }
    }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { sum += xs[checked i * cols + k] }
    }
    sum
}

fn no_two_loops_more(rows: usize, cols: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..rows {
        for k in 0..cols { xs.push(i.wrapping_to_i64() + k.wrapping_to_i64()) }
    }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { if sum < 2 { sum += xs[checked i * cols + k + 1] } }
    }
    sum
}

fn yes_two_loops_square(n: usize) -> i64 {
    var xs = List[i64].new()
    for _ in 0..n {
        for _ in 0..n { xs.push(2) }
    }
    var sum = 0i64
    for i in 0..n {
        for k in 0..n { sum += xs[checked i * n + k] }
    }
    sum
}

fn no_wrapped_product(xs: List[i64], a: usize, b: usize) -> i64 {
    let c = a * b
    // The product may wrap, so `a` says nothing.
    if c >= xs.len() || b == 0 { return 0 }
    xs[checked a]
}

fn no_wrapped_twice(xs: List[i64], a: usize) -> i64 {
    let c = a * 2
    if c >= xs.len() { return 0 }
    xs[checked a]
}

fn hard_twice(xs: List[i64], a: usize) -> i64 {
    if a > 1000 { return 0 }
    let c = a * 2
    if c >= xs.len() { return 0 }
    xs[checked a]
}

// A sum that fits in 32 bits, and one that may not.
fn no_wrapped_small(xs: List[i64], a: u32, b: u32) -> i64 {
    let c = a * b
    if b == 0 || c.to_usize() >= xs.len() { return 0 }
    xs[checked a.to_usize()]
}

// `c` is what `w` was before.
fn half_copy_before(xs: List[i64], rows: usize, cols: usize, small: usize) -> i64 {
    var w = cols
    let c = w
    w = small
    if w == 0 || rows > xs.len() / checked w { return 0 }
    var sum = 0i64
    for i in 0..rows { if sum < 9 { sum += xs[checked i * c] } }
    sum
}

fn yes_copy_after(xs: List[i64], rows: usize, cols: usize, small: usize) -> i64 {
    var w = cols
    w = small
    let c = w
    if c == 0 || rows > xs.len() / checked c { return 0 }
    var sum = 0i64
    for i in 0..rows { sum += xs[checked i * c] }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(13, 3)
    io.println(f"{yes_row_starts(xs, 4, 3)} {half_row_starts(xs, 4, 3)} {yes_two_loops(3, 4)} {no_two_loops(3, 4)} {no_two_loops_more(3, 4)} {yes_two_loops_square(3)}")
    io.println(f"{no_wrapped_product(xs, 3, 2)} {no_wrapped_twice(xs, 6)} {hard_twice(xs, 6)} {no_wrapped_small(xs, 6, 2)} {half_copy_before(xs, 6, 3, 2)} {yes_copy_after(xs, 6, 3, 2)}")
}
