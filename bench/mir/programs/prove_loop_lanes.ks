// The main loop of a `vector for` goes some rounds at a time.

fn yes_twice(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for i in 0..xs.len() { out[checked i] = xs[checked i] * 2 }
    out
}

fn yes_from_one(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for (width: 4) i in 1..xs.len() { out[checked i] = xs[checked i] - xs[checked i - 1] }
    out
}

fn half_one_more(xs: Slice[i64], n: usize) -> List[i64] {
    var out = List[i64].filled(n, 0)
    if n > xs.len() + 1 { return out }
    vector for (width: 4) i in 0..n { out[checked i] = xs[checked i] }
    out
}

fn yes_not_more(xs: Slice[i64], n: usize) -> List[i64] {
    var out = List[i64].filled(n, 0)
    if n > xs.len() { return out }
    vector for (width: 4) i in 0..n { out[checked i] = xs[checked i] }
    out
}

fn yes_start(xs: Slice[i64], first: usize) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for (width: 4) i in first..xs.len() { out[checked i] = xs[checked i] }
    out
}

fn half_next(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len() - 1, 0)
    vector for (width: 4) i in 0..out.len() { out[checked i] = xs[checked i + 1] }
    out
}

// What is left over at the end starts at `first` or behind it.
fn yes_minus_start(xs: Slice[i64], first: usize) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    if first < 3 { return out }
    vector for (width: 4) i in first..xs.len() { out[checked i] = xs[checked i - 3] + first.wrapping_to_i64() }
    out
}

fn half_minus_more(xs: Slice[i64], first: usize) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    if first < 3 { return out }
    vector for (width: 4) i in first..xs.len() { out[checked i] = xs[checked i - 4] + first.wrapping_to_i64() }
    out
}

// The start may be behind the end.
fn yes_late(xs: Slice[i64], n: usize) -> List[i64] {
    var out = List[i64].filled(n, 0)
    if n > xs.len() { return out }
    vector for (width: 4) i in 9..n { out[checked i] = xs[checked i - 9] }
    out
}

// It runs at least once, so the main loop ends at `n` or before it.
fn half_one_more_some(xs: Slice[i64], n: usize) -> List[i64] {
    var out = List[i64].filled(n, 0)
    if n == 0 || n > xs.len() + 1 { return out }
    vector for (width: 4) i in 0..n { out[checked i] = xs[checked i] }
    out
}

fn half_before_one(xs: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    if xs.len() < 3 { return out }
    vector for (width: 4) i in 2..xs.len() { out[checked i] = xs[checked i - 3] }
    out
}

// It never runs.
fn yes_over(xs: Slice[i64], n: usize) -> List[i64] {
    var out = List[i64].filled(9, 0)
    if n > 5 { return out }
    vector for (width: 4) i in 5..n { out[checked i] = xs[checked i - 5] }
    out
}

fn hard_masked(xs: Slice[i64], ys: Slice[i64]) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    vector for (width: 4) i in 0..xs.len() {
        var x = 0i64
        if ys[checked i] > 3 { x = xs[checked i] }
        out[checked i] = x
    }
    out
}

fn show(io: Io, name: Str, xs: List[i64]) {
    for x in xs { io.println(f"{name} {x}") }
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for i in 0..21i64 { xs.push(i * i) }
    let (a, b, c) = (yes_twice(xs[..]), yes_from_one(xs[..]), half_one_more(xs[..], 20))
    show(io, "a", a)
    show(io, "b", b)
    show(io, "c", c)
    let (d, e, f) = (yes_not_more(xs[..], 19), yes_start(xs[..], 3), half_next(xs[..]))
    show(io, "d", d)
    show(io, "e", e)
    show(io, "f", f)
    let (g, k, l) = (yes_minus_start(xs[..], 4), yes_late(xs[..], 20), hard_masked(xs[..], xs[..]))
    show(io, "g", g)
    show(io, "k", k)
    show(io, "l", l)
    let (m, n) = (half_one_more_some(xs[..], 19), yes_over(xs[..], 4))
    show(io, "m", m)
    show(io, "n", n)
    show(io, "o", half_before_one(xs[checked 0..2]))
    let h = half_minus_more(xs[..], 4)
    show(io, "h", h)
}
