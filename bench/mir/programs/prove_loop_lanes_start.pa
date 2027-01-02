// Where the main loop of a `vector for` ends, as the loop behind it sees that.

// The main loop may not run at all: then the rest starts at `first`, and not behind it.
fn half_behind_start(xs: Slice[i64], first: usize) -> List[i64] {
    var out = List[i64].filled(xs.len(), 0)
    if first < 1 { return out }
    vector for (width: 4) i in first..xs.len() { out[checked i] = xs[checked i - 2] }
    out
}

// It runs, and with two lanes the last round starts two in front of `n`.
fn half_two_lanes(xs: Slice[i64], n: usize) -> List[i64] {
    var out = List[i64].filled(n, 0)
    if n == 0 || n > xs.len() { return out }
    vector for (width: 2) i in 0..n { out[checked i] = xs[checked i + 1] }
    out
}

// The way out of the main loop says that the rest starts at 5 or behind it, also with a sign.
fn yes_signed(n: i64) {
    vector for (width: 4) i in 5..n { var x = 100 / i
        if x > 9 { x = 0 } }
}

fn show(io: Io, xs: List[i64]) {
    for x in xs { io.println(f"{x}") }
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for i in 0..21i64 { xs.push(i * i) }
    show(io, half_behind_start(xs[..], 2))
    show(io, half_two_lanes(xs[..], 20))
    yes_signed(30)
    yes_signed(3)
}
