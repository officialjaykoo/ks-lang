// What a function requires: known inside of it, and proven or checked in front of each call.

type Row { cells: Array[i64, 12], width: usize }

fn yes_own(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[checked i] }
fn no_own(xs: List[i64], i: usize) -> i64 requires i <= xs.len() { if i == 9 { 0 } else { xs[checked i] } }
fn yes_own_sum(xs: List[i64], i: usize, n: usize) -> i64 requires i + n < xs.len() { xs[checked i + n] }
fn no_own_sum(xs: List[i64], i: usize, n: usize) -> i64 requires i + n <= xs.len() { if i == 0 { 0 } else { xs[checked i + n - 1 + 1] } }
fn yes_own_twice(xs: List[i64], i: usize) -> i64 requires 2 * i + 1 < xs.len() { xs[checked 2 * i + 1] }
fn no_own_twice(xs: List[i64], i: usize) -> i64 requires 2 * i < xs.len() { xs[checked 2 * i + 1] }
fn yes_own_field(row: Row, i: usize) -> i64 requires row.width <= 12 { if i < row.width { row.cells[checked i] } else { 0 } }
fn no_own_field(row: Row, i: usize) -> i64 requires row.width <= 13 { if i < row.width { row.cells[checked i] } else { 0 } }
fn yes_own_other(xs: List[i64], ys: List[i64]) -> i64 requires xs.len() <= ys.len() {
    var sum = 0i64
    for i in 0..xs.len() { sum += ys[checked i] }
    sum
}
fn no_own_other(xs: List[i64], ys: List[i64]) -> i64 requires ys.len() <= xs.len() {
    var sum = 0i64
    for i in 0..xs.len() { if sum < 3 { sum += ys[checked i] } }
    sum
}
fn yes_own_divisor(n: i64, d: i64) -> i64 requires d != 0 { n / checked d }
fn no_own_changed(xs: List[i64], i: usize) -> i64 requires i < xs.len() {
    var at = i
    at += 1
    if at == xs.len() { 0 } else { xs[checked at + 1] }
}

// It starts with a loop.
fn yes_own_loop(xs: List[i64], n: usize) -> i64 requires n <= xs.len() {
    var (i, sum) = (0usize, 0i64)
    while i < n {
        sum += xs[checked i]
        i += 1
    }
    sum
}

fn yes_call(xs: List[i64], i: usize) -> i64 { if i < xs.len() { yes_own(xs, checked i) } else { 0 } }
fn no_call(xs: List[i64], i: usize) -> i64 { if i <= xs.len() { yes_own(xs, checked i) } else { 0 } }
fn yes_call_unmarked(xs: List[i64]) -> i64 {
    var sum = 0i64
    for i in 0..xs.len() { sum += yes_own(xs, i) }
    sum
}
fn yes_call_sum(xs: List[i64], i: usize) -> i64 { if xs.len() > 2 && i < xs.len() - 2 { yes_own_sum(xs, checked i, checked 2) } else { 0 } }
fn no_call_sum(xs: List[i64], i: usize) -> i64 { if xs.len() > 2 && i <= xs.len() - 2 { yes_own_sum(xs, checked i, checked 2) } else { 0 } }
fn yes_call_twice(xs: List[i64], i: usize) -> i64 { if i < xs.len() / 2 { yes_own_twice(xs, checked i) } else { 0 } }
fn no_call_twice(xs: List[i64], i: usize) -> i64 { if i <= xs.len() / 2 { yes_own_twice(xs, checked i) } else { 0 } }
fn yes_call_divisor(d: i64) -> i64 { if d < 0 { yes_own_divisor(100, checked d) } else { 0 } }
fn no_call_divisor(d: i64) -> i64 { if d <= 0 { yes_own_divisor(100, checked d) } else { 0 } }
fn yes_call_field(n: usize) -> i64 {
    let row = Row(cells: Array.filled(3), width: if n < 12 { n } else { 12 })
    yes_own_field(row, 2)
}

// The first call shows it to the second one.
fn half_call_again(xs: List[i64], i: usize) -> i64 { yes_own(xs, checked i) + yes_own(xs, i) }
fn no_call_moved(xs: List[i64], i: usize) -> i64 {
    var at = i
    let first = yes_own(xs, checked at)
    at += 1
    first + yes_own(xs, checked at)
}
// The list is shorter for the second one.
fn half_call_shorter(inout xs: List[i64]) -> i64 {
    if xs.len() < 3 { return 0 }
    let last = xs.len() - 1
    let first = yes_own(xs, checked last)
    let _ = xs.pop()
    let _ = xs.pop()
    if first > 100 { yes_own(xs, checked last) } else { first }
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(7, 2)
    let ys = List[i64].filled(8, 3)
    for i in 0..xs.len() { xs[i] = i.wrapping_to_i64() + 1 }
    let row = Row(cells: Array.filled(4), width: 5)
    io.println(f"{yes_own(xs, 2)} {no_own(xs, 6)} {yes_own_sum(xs, 2, 3)} {no_own_sum(xs, 2, 3)} {yes_own_twice(xs, 2)} {no_own_twice(xs, 1)} {yes_own_field(row, 3)} {no_own_field(row, 3)}")
    io.println(f"{yes_own_other(xs, ys)} {no_own_other(ys, xs)} {yes_own_divisor(7, 2)} {no_own_changed(xs, 1)} {yes_own_loop(xs, 4)}")
    io.println(f"{yes_call(xs, 7)} {no_call(xs, 6)} {yes_call_unmarked(xs)} {yes_call_sum(xs, 4)} {no_call_sum(xs, 4)} {yes_call_twice(xs, 2)} {no_call_twice(xs, 2)}")
    io.println(f"{yes_call_divisor(-7)} {no_call_divisor(-3)} {yes_call_field(4)} {half_call_again(xs, 1)} {no_call_moved(xs, 1)} {half_call_shorter(&xs)}")
}
