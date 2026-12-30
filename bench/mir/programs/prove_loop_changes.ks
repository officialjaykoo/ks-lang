// The bound, the length or the counter changes in the loop.

fn yes_push(n: usize) -> i64 {
    var xs = List[i64].new()
    xs.push(1)
    var (i, sum) = (0usize, 0i64)
    while i < n {
        sum += xs[checked i]
        xs.push(2)
        i += 1
    }
    sum
}

fn no_push_sometimes(n: usize) -> i64 {
    var xs = List[i64].new()
    xs.push(1)
    var (i, sum) = (0usize, 0i64)
    while i < n {
        sum += xs[checked i]
        if sum < 90 { xs.push(2) }
        i += 1
    }
    sum
}

fn no_pop(inout xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    let n = xs.len()
    while i < n / 2 {
        sum += xs[checked i]
        let _ = xs.pop()
        i += 1
    }
    sum
}

fn yes_pop(inout xs: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    while i < xs.len() {
        sum += xs[checked i]
        let _ = xs.pop()
        i += 1
    }
    sum
}

fn no_bound_grows(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    var (i, end, sum) = (0usize, n, 0i64)
    while i < end {
        sum += xs[checked i]
        if sum > 100 { end += 1 }
        i += 1
    }
    sum
}

fn yes_bound_shrinks(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    var (i, end, sum) = (0usize, n, 0i64)
    while i < end {
        sum += xs[checked i]
        end -= 1
        i += 1
    }
    sum
}

fn no_list_changes(xs: List[i64], inout ys: List[i64]) -> i64 {
    var (i, sum) = (0usize, 0i64)
    let n = ys.len()
    while i < n {
        sum += ys[checked i]
        if sum > 100 { ys = xs.clone() }
        i += 1
    }
    sum
}

// The counter goes back to the start.
fn yes_ring(xs: List[i64], n: usize) -> i64 {
    if xs.is_empty() { return 0 }
    var (at, sum) = (0usize, 0i64)
    for _ in 0..n {
        sum += xs[checked at]
        at += 1
        if at == xs.len() { at = 0 }
    }
    sum
}

fn no_ring(xs: List[i64], n: usize) -> i64 {
    if xs.is_empty() { return 0 }
    var (at, sum) = (0usize, 0i64)
    for _ in 0..n {
        sum += xs[checked at]
        at += 1
        if at > xs.len() { at = 0 }
    }
    sum
}

fn no_ring_jumps(xs: List[i64], n: usize) -> i64 {
    if xs.is_empty() { return 0 }
    var (at, sum) = (0usize, 0i64)
    for _ in 0..n {
        sum += xs[checked at]
        at += 2
        if at == xs.len() { at = 0 }
    }
    sum
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    var (a, b, c) = (xs.clone(), xs.clone(), xs.clone())
    io.println(f"{yes_push(5)} {no_push_sometimes(5)} {no_pop(&a)} {yes_pop(&b)} {no_bound_grows(xs, 6)} {yes_bound_shrinks(xs, 6)} {no_list_changes(xs, &c)} {yes_ring(xs, 20)} {no_ring(xs, 5)} {no_ring_jumps(xs, 9)}")
}
