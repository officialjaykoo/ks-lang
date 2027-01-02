// `&&`, `||`, `!` and a condition in a variable.

fn yes_stored(xs: List[i64], i: usize) -> i64 {
    let is_in = i < xs.len()
    if is_in { xs[checked i] } else { 0 }
}

fn no_stored(xs: List[i64], n: usize) -> i64 {
    var i = n
    let is_in = i < xs.len()
    i = n / 1 + 0 * xs.len()
    if is_in { xs[checked i ^ 1] } else { 0 }
}

fn no_stored_list(inout xs: List[i64], i: usize) -> i64 {
    let is_in = i < xs.len()
    xs.truncate(3)
    if is_in { xs[checked i] } else { 0 }
}

fn yes_not(xs: List[i64], i: usize) -> i64 {
    let is_out = !(i < xs.len())
    if !is_out { xs[checked i] } else { 0 }
}

fn no_not(xs: List[i64], i: usize) -> i64 {
    let is_in = !(i > xs.len())
    if is_in { xs[checked i] } else { 0 }
}

fn no_or(xs: List[i64], i: usize, is: bool) -> i64 { if i < xs.len() || is { xs[checked i] } else { 0 } }

fn yes_both(xs: List[i64], i: usize, is: bool) -> i64 { if is && i < xs.len() { xs[checked i] } else { 0 } }

fn yes_known_same(xs: List[i64], ys: List[i64], i: usize) -> i64 { if xs.len() == ys.len() && i < xs.len() { ys[checked i] } else { 0 } }

fn no_known_other(xs: List[i64], ys: List[i64], i: usize) -> i64 { if xs.len() != ys.len() && i < xs.len() { ys[checked i] } else { 0 } }

fn yes_not_same(xs: List[i64], i: usize) -> i64 { if i <= xs.len() && i != xs.len() { xs[checked i] } else { 0 } }

fn yes_assert(xs: List[i64], i: usize) -> i64 {
    assert(i < xs.len())
    xs[checked i]
}

fn no_assert(xs: List[i64], i: usize) -> i64 {
    assert(i <= xs.len())
    xs[checked i]
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(6, 1)
    let ys = List[i64].filled(5, 2)
    io.println(f"{yes_stored(xs, 5)} {no_stored(xs, 4)} {yes_not(xs, 5)} {no_not(xs, 5)} {no_or(xs, 1, true)} {yes_both(xs, 2, true)}")
    io.println(f"{yes_known_same(xs, ys, 1)} {no_known_other(xs, ys, 1)} {yes_not_same(xs, 3)} {yes_assert(xs, 5)} {no_assert(xs, 5)}")
    io.println(f"{no_stored_list(&xs, 2)}")
}
