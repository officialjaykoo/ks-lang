// What a closure or the kernel of a `par for` knows from the place where it is made or started.

fn own(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }

fn yes_closure_length(xs: List[i64], ys: List[i64]) -> i64 {
    if xs.len() != ys.len() { return 0 }
    let f = fn(i: usize) -> i64 => if i < xs.len() { ys[checked i] } else { 0 }
    f(1) + f(100)
}
fn no_closure_length(xs: List[i64], ys: List[i64]) -> i64 {
    if xs.len() > ys.len() + 1 { return 0 }
    let f = fn(i: usize) -> i64 => if i < xs.len() { ys[checked i] } else { 0 }
    f(1) + f(100)
}
fn yes_closure_number(xs: List[i64], n: usize) -> i64 {
    if n >= xs.len() { return 0 }
    let f = fn(k: i64) -> i64 => xs[checked n] * k
    f(2) + f(3)
}
fn no_closure_number(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    let f = fn(k: i64) -> i64 => xs[checked n] * k
    f(2) + f(3)
}
fn yes_closure_call(xs: List[i64], n: usize) -> i64 {
    if n >= xs.len() { return 0 }
    let f = fn(k: i64) -> i64 => own(xs, checked n) * k
    f(2)
}
fn no_closure_call(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    let f = fn(k: i64) -> i64 => own(xs, checked n) * k
    f(2)
}
// The closure changes what it took, so the second time it is something else.
fn no_closure_changes(xs: List[i64], n: usize) -> i64 {
    if n >= xs.len() { return 0 }
    var at = n
    let f = fn [move at]() -> i64 {
        let x = xs[checked at]
        at += 1
        x
    }
    f() + f()
}
// What it took is known, but not a variable of the function around it that has changed since.
fn no_closure_later(xs: List[i64], n: usize) -> i64 {
    var at = n
    if at >= xs.len() { return 0 }
    at += 1
    let f = fn(k: i64) -> i64 => xs[checked at] * k
    f(2)
}
fn hard_closure_in_closure(xs: List[i64], n: usize) -> i64 {
    if n >= xs.len() { return 0 }
    let f = fn(k: i64) -> i64 {
        let g = fn(j: i64) -> i64 => xs[checked n] * j
        g(k) + g(1)
    }
    f(2)
}

fn yes_kernel_range(xs: List[i64]) -> i64 { par for i in 0..xs.len() reduce(+: 0) { xs[checked i] } }
fn no_kernel_range(xs: List[i64]) -> i64 { par for i in 0..xs.len() + 1 reduce(+: 0) { if i == xs.len() { 0 } else { xs[checked i + 1 - 1 + i / 100] } } }
fn yes_kernel_two(xs: List[i64], ys: List[i64]) -> i64 {
    if xs.len() > ys.len() { return 0 }
    par for i in 0..xs.len() reduce(+: 0) { xs[checked i] * ys[checked i] }
}
fn half_kernel_two(xs: List[i64], ys: List[i64]) -> i64 {
    if xs.len() > ys.len() + 1 { return 0 }
    par for i in 0..xs.len() reduce(+: 0) { xs[checked i] * ys[checked i] }
}
fn yes_kernel_start(xs: List[i64], n: usize) -> i64 { par for i in 1..xs.len() reduce(+: 0) { xs[checked i - 1] } }
fn no_kernel_start(xs: List[i64], n: usize) -> i64 {
    if n == 0 { return 0 }
    par for i in n - 1..xs.len() reduce(+: 0) { xs[checked i - 1] }
}
fn yes_kernel_call(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    par for i in 0..n reduce(+: 0) { own(xs, checked i) }
}
fn no_kernel_call(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() + 1 { return 0 }
    par for i in 0..n reduce(+: 0) { own(xs, checked i) }
}
fn yes_kernel_rows(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    par for i in 0..rows reduce(+: 0) {
        var sum = 0i64
        for k in 0..cols { sum += xs[checked i * cols + k] }
        sum
    }
}
fn rows_too_far(xs: List[i64], rows: usize, cols: usize) -> i64 {
    if cols == 0 || rows > xs.len() / checked cols { return 0 }
    par for i in 0..rows reduce(+: 0) {
        var sum = 0i64
        for k in 0..cols { if k + 1 < cols { sum += xs[checked i * cols + k + 2] } }
        sum
    }
}
// The kernel gets the constant itself.
fn yes_kernel_constant(small: Array[i64, 8]) -> i64 {
    let n = 7usize
    par for i in 0usize..3 reduce(+: 0) { small[checked n] + i.wrapping_to_i64() }
}
fn no_kernel_constant(small: Array[i64, 8], n: usize) -> i64 {
    if n > 8 { return 0 }
    par for i in 0usize..3 reduce(+: 0) { small[checked n] + i.wrapping_to_i64() }
}
fn yes_kernel_closure(xs: List[i64]) -> i64 {
    par for i in 0..xs.len() reduce(+: 0) {
        let f = fn(k: i64) -> i64 => xs[checked i] * k
        f(2)
    }
}
fn yes_closure_kernel(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    let f = fn(k: i64) -> i64 { par for i in 0..n reduce(+: 0) { xs[checked i] * k } }
    f(3)
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(6, 2)
    let ys = List[i64].filled(6, 3)
    for i in 0..xs.len() { xs[i] = i.wrapping_to_i64() + 1 }
    let small: Array[i64, 8] = Array.filled(3)
    io.println(f"{yes_closure_length(xs, ys)} {no_closure_length(xs, ys)} {yes_closure_number(xs, 2)} {no_closure_number(xs, 2)} {yes_closure_call(xs, 5)} {no_closure_call(xs, 5)}")
    io.println(f"{no_closure_changes(xs, 1)} {no_closure_later(xs, 2)} {hard_closure_in_closure(xs, 4)} {yes_kernel_range(xs)} {no_kernel_range(List[i64].filled(1, 5))}")
    io.println(f"{yes_kernel_two(xs, ys)} {half_kernel_two(xs, ys)} {yes_kernel_start(xs, 1)} {no_kernel_start(xs, 2)} {yes_kernel_call(xs, 6)} {no_kernel_call(xs, 6)}")
    io.println(f"{yes_kernel_rows(xs, 2, 3)} {rows_too_far(xs, 1, 3)} {yes_kernel_constant(small)} {no_kernel_constant(small, 7)} {yes_kernel_closure(xs)} {yes_closure_kernel(xs, 5)}")
}
