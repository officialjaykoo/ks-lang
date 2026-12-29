// Unsigned subtraction wraps below zero.

fn yes_before(xs: List[i64], i: usize) -> i64 { if i > 0 && i <= xs.len() { xs[checked i - 1] } else { 0 } }

fn no_before(xs: List[i64], i: usize) -> i64 { if i <= xs.len() { xs[checked i - 1] } else { 0 } }

fn no_before_far(xs: List[i64], i: usize) -> i64 { if i > 1 && i <= xs.len() + 1 { xs[checked i - 1] } else { 0 } }

fn yes_two_before(xs: List[i64], i: usize) -> i64 { if i >= 2 && i < xs.len() { xs[checked i - 2] } else { 0 } }

fn no_two_before(xs: List[i64], i: usize) -> i64 { if i >= 1 && i < xs.len() { xs[checked i - 2] } else { 0 } }

fn yes_last(xs: List[i64]) -> i64 { if xs.is_empty() { 0 } else { xs[checked xs.len() - 1] } }

fn no_last(xs: List[i64]) -> i64 { xs[checked xs.len() - 1] }

fn later_mirror(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[checked xs.len() - 1 - i] } else { 0 } }

fn no_mirror(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[checked xs.len() - i] } else { 0 } }

fn later_difference(xs: List[i64], a: usize, b: usize) -> i64 { if a <= b && b < xs.len() { xs[checked b - a] } else { 0 } }

fn no_difference(xs: List[i64], a: usize, b: usize) -> i64 { if b < xs.len() { xs[checked b - a] } else { 0 } }

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    io.println(f"{yes_before(xs, 6)} {no_before(xs, 6)} {no_before_far(xs, 6)} {yes_two_before(xs, 2)} {no_two_before(xs, 2)} {yes_last(xs)} {no_last(xs)}")
    io.println(f"{later_mirror(xs, 0)} {no_mirror(xs, 1)} {later_difference(xs, 1, 5)} {no_difference(xs, 1, 5)}")
}
