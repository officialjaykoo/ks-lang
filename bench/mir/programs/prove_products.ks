// Rows and columns: an index that is a product.

fn yes_table(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { sum += xs[checked i * cols + k] }
    }
    sum
}

fn half_table_last(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { if sum < 3 { sum += xs[checked i * cols + k + 1] } }
    }
    sum
}

fn half_table_rows(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var sum = 0i64
    for i in 0..rows + 1 {
        for k in 0..cols { if sum < 3 { sum += xs[checked i * cols + k] } }
    }
    sum
}

// The columns and the rows are not the same.
fn half_table_turned(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var sum = 0i64
    for i in 0..cols {
        for k in 0..rows { if sum < 3 { sum += xs[checked i * cols + k] } }
    }
    sum
}

// The size may wrap, and is then small.
fn no_size_wraps(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if rows * cols > xs.len() { return 0 }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { if sum < 9 { sum += xs[checked i * cols + k] } }
    }
    sum
}

fn yes_size_small(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if rows > 1000 || cols > 1000 || rows * cols > xs.len() { return 0 }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { sum += xs[checked i * cols + k] }
    }
    sum
}

fn yes_filled(rows: usize, cols: usize) -> i64 {
    if rows > 100 || cols > 100 { return 0 }
    var xs = List[i64].filled(rows * cols, 1)
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols {
            xs[checked i * cols + k] = 2
            sum += xs[checked i * cols + k]
        }
    }
    sum
}

fn half_divided_up(xs: List[i64], n: usize) -> i64 {
    if n == 0 { return 0 }
    let rows = xs.len() / checked n
    if rows * n == xs.len() { return 0 }
    xs[checked rows * n + 1]
}

fn yes_divided(xs: List[i64], n: usize) -> i64 {
    if n == 0 { return 0 }
    let rows = xs.len() / checked n
    if rows == 0 { return 0 }
    xs[checked (rows - 1) * n]
}

fn half_changed_width(xs: List[i64], rows: usize, width: usize) -> i64 {
    var cols = width
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    var sum = 0i64
    for i in 0..rows {
        for k in 0..cols { if sum < 5 { sum += xs[checked i * cols + k] } }
        cols += 1
        if sum > 4 { break }
    }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(13, 3)
    io.println(f"{yes_table(xs, 4, 3)} {half_table_last(xs, 4, 3)} {half_table_rows(xs, 4, 3)} {half_table_turned(xs, 3, 3)} {no_size_wraps(xs, 4, 3)}")
    io.println(f"{yes_size_small(xs, 4, 3)} {yes_filled(4, 5)} {half_divided_up(xs, 6)} {yes_divided(xs, 4)} {half_changed_width(xs, 4, 3)}")
}
