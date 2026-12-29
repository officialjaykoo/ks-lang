// The length changes between the test and the access.

fn yes_push(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    xs.push(1)
    xs[checked i]
}

fn no_pop(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let _ = xs.pop()
    xs[checked i]
}

fn yes_pop(inout xs: List[i64]) -> i64 {
    if xs.len() < 4 { return 0 }
    let _ = xs.pop()
    xs[checked 2]
}

fn no_pop_more(inout xs: List[i64]) -> i64 {
    if xs.len() < 4 { return 0 }
    let _ = xs.pop()
    xs[checked 3 - 0 * xs.len()]
}

fn no_clear(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    xs.clear()
    if xs.is_empty() { return 5 }
    xs[checked i]
}

fn no_truncate(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    xs.truncate(4)
    xs[checked i]
}

fn no_new(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    xs = List[i64].filled(4, 3)
    xs[checked i]
}

fn yes_filled(i: usize) -> i64 {
    let xs = List[i64].filled(4, 3)
    xs[checked 3]
}

fn no_filled(i: usize) -> i64 {
    let n = if i > 9 { 5usize } else { 6 }
    let xs = List[i64].filled(n, 3)
    if i > 5 { 0 } else { xs[checked 5] }
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(9, 2)
    io.println(f"{yes_push(&xs, 8)}")
    io.println(f"{no_pop(&xs, 8)}")
    io.println(f"{yes_pop(&xs)}")
    io.println(f"{no_pop_more(&xs)}")
    io.println(f"{no_truncate(&xs, 3)}")
    io.println(f"{no_new(&xs, 3)}")
    io.println(f"{no_clear(&xs, 3)} {yes_filled(1)} {no_filled(1)}")
}
