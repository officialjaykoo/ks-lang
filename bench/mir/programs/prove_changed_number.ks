// The index changes between the test and the access: by itself, through `inout`, and through a closure.

fn add(inout n: usize) { n += 1 }

fn yes_kept(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    var other = 0usize
    add(&other)
    xs[checked i]
}

fn no_inout(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    add(&i)
    xs[checked i]
}

fn no_assigned(xs: List[i64], n: usize, m: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    i = m
    xs[checked i]
}

fn no_one_way(xs: List[i64], n: usize, m: usize, is: bool) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    if is { i = m }
    xs[checked i]
}

fn yes_copy(xs: List[i64], n: usize, m: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    let k = i
    i = m
    if i > 99 { return 1 }
    xs[checked k]
}

fn twice(f: fn()) {
    f()
    f()
}

fn no_closure(xs: List[i64], n: usize) -> i64 {
    var i = n
    if i >= xs.len() { return 0 }
    twice(fn [&i]() { i += 1 })
    xs[checked i]
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(9, 2)
    io.println(f"{yes_kept(xs, 8)} {no_inout(xs, 3)} {no_assigned(xs, 3, 4)} {no_one_way(xs, 3, 5, true)} {yes_copy(xs, 3, 30)} {no_closure(xs, 2)}")
}
