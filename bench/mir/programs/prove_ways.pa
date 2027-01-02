// What is known behind two ways is the weaker one of both.

fn yes_else(xs: List[i64], i: usize) -> i64 { if xs.len() <= i { 0 } else { xs[checked i] } }

fn yes_same(xs: List[i64], i: usize, is: bool) -> i64 {
    if is { if i >= xs.len() { return 0 } } else { if xs.len() <= i { return 1 } }
    xs[checked i]
}

fn no_second_weaker(xs: List[i64], i: usize, is: bool) -> i64 {
    if is { if i >= xs.len() { return 0 } } else { if i > xs.len() { return 1 } }
    xs[checked i]
}

fn no_first_weaker(xs: List[i64], i: usize, is: bool) -> i64 {
    if is { if i > xs.len() { return 0 } } else { if i >= xs.len() { return 1 } }
    xs[checked i]
}

fn yes_least(xs: List[i64], ys: List[i64], i: usize) -> i64 {
    let n = if xs.len() < ys.len() { xs.len() } else { ys.len() }
    if i < n { xs[checked i] + ys[checked i] } else { 0 }
}

fn no_most(xs: List[i64], ys: List[i64], i: usize) -> i64 {
    let n = if xs.len() > ys.len() { xs.len() } else { ys.len() }
    if i < n { xs[checked i] + ys[checked i] } else { 0 }
}

fn no_one_test(xs: List[i64], i: usize, is: bool) -> i64 {
    if is { if i >= xs.len() { return 0 } }
    xs[checked i]
}

// The same name is another list in each round, so only the access of the loop itself is proven.
fn named(all: List[List[i64]], i: usize) -> i64 {
    var sum = 0
    var is_in = false
    for xs in all {
        if is_in { sum += xs[checked i] }
        is_in = i < xs.len()
    }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let (xs, ys) = (List[i64].filled(6, 1), List[i64].filled(6, 2))
    io.println(f"{yes_else(xs, 5)} {yes_same(xs, 5, true)} {no_second_weaker(xs, 5, false)} {no_first_weaker(xs, 5, true)} {yes_least(xs, ys, 5)} {no_most(xs, ys, 5)} {no_one_test(xs, 5, false)}")
    var all = List[List[i64]].new()
    all.push(xs.clone())
    all.push(ys.clone())
    io.println(f"{named(all, 5)}")
}
