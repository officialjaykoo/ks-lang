// A sum that may wrap says nothing, and one that cannot does.

fn yes_next(xs: List[i64], i: usize) -> i64 { if i < xs.len() && i + 1 < xs.len() { xs[checked i + 1] } else { 0 } }

fn yes_next_alone(xs: List[i64], i: usize) -> i64 { if i + 1 < xs.len() { xs[checked i + 1] } else { 0 } }

fn no_next_wraps(xs: List[i64], i: usize) -> i64 { if i + 1 < xs.len() { xs[checked i] } else { 0 } }

fn no_two_next(xs: List[i64], i: usize) -> i64 { if i + 1 < xs.len() { xs[checked i + 2] } else { 0 } }

fn yes_two_of_three(xs: List[i64], i: usize) -> i64 { if i < 1000 && i + 2 < xs.len() { xs[checked i + 1] } else { 0 } }

fn yes_step(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    i += 1
    if i < xs.len() { xs[checked i - 1] + xs[checked i] } else { 0 }
}

fn no_step(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    i += 1
    xs[checked i]
}

fn no_step_wraps(xs: List[i64], n: usize) -> i64 {
    var i = n
    i += 1
    if i >= xs.len() { return 0 }
    xs[checked i - 1]
}

fn no_step_back(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    i -= 1
    xs[checked i]
}

fn yes_step_back(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() || i == 0 { return 0 }
    i -= 1
    xs[checked i]
}

// The access of `i` itself shows that `i + 1` did not wrap, and the other way around it does not.
fn after(xs: List[i64], i: usize) -> i64 {
    let next = i + 1
    if next >= xs.len() { return 0 }
    let first = xs[checked i]
    first + xs[checked next - 1]
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    io.println(f"{yes_next(xs, 4)} {yes_next_alone(xs, 4)} {no_next_wraps(xs, 4)} {no_two_next(xs, 3)} {yes_two_of_three(xs, 3)} {yes_step(xs, 3)} {no_step(xs, 3)}")
    io.println(f"{no_step_wraps(xs, 3)} {no_step_back(xs, 3)} {yes_step_back(xs, 3)} {after(xs, 3)}")
}
