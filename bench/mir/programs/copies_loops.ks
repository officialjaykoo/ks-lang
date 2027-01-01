// Loops that get a copy without checks, and loops that must not. Each runs with a list that is just long enough, and with one that is not in
// `stops_*.ks`.
fn rows(xs: List[f64], n: usize, m: usize) -> f64 {
    var all = 0.0
    for i in 0..n { for j in 0..m { all += xs[checked i * m + j] * (i + 2 * j + 1).wrapping_to_i64().to_f64() } }
    all
}

// The end of the inner loop depends on the outer one.
fn triangle(inout xs: List[i64], n: usize) -> i64 {
    var all = 0
    for i in 0..n {
        for j in 0..i {
            xs[checked i * n + j] += (i * 10 + j).wrapping_to_i64()
            all += xs[checked i * n + j]
        }
    }
    all
}

fn leaves(xs: List[i64], n: usize, m: usize, wanted: i64) -> i64 {
    for i in 0..n {
        for j in 0..m {
            let at = i * m + j
            if xs[checked at] == wanted { return at.wrapping_to_i64() }
            if xs[checked at] > 100 { break }
            if xs[checked at] < 0 { continue }
        }
    }
    - 1
}

// The list gets longer, so nothing is known about its length in front of the loop.
fn grows(inout xs: List[i64], n: usize) -> i64 {
    var all = 0
    for i in 0..n {
        for j in 0..3 {
            xs.push((i + j).wrapping_to_i64())
            all += xs[checked i * 3 + j]
        }
    }
    all
}

// The step is no variable of a loop.
fn strided(xs: List[i64], step: usize, n: usize) -> i64 {
    var (all, at) = (0, 0usize)
    for i in 0..n {
        all += xs[checked at] + xs[checked i * step]
        at += step
    }
    all
}

fn two(inout out: List[f64], a: List[f64], b: List[f64], n: usize) {
    for i in 0..n {
        for j in 0..n {
            var sum = 0.0
            for k in 0..n { sum += a[checked i * n + k] * b[checked k * n + j] }
            out[checked i * n + j] = sum
        }
    }
}

fn behind(xs: List[i64], n: usize) -> i64 {
    var all = 0
    for i in 0..n { all += xs[checked i * 2] }
    for i in 0..n { all += 100 * xs[checked i * 2 + 1] }
    all
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[f64].filled(12, 1.5)
    io.println(f"{rows(xs, 3, 4)} {rows(xs, 0, 4)} {rows(xs, 4, 0)} {rows(xs, 1, 12)}")
    var ys = List[i64].filled(25, 1)
    io.println(f"{triangle(&ys, 5)} {triangle(&ys, 0)} {triangle(&ys, 1)}")
    io.println(f"{leaves(ys, 5, 5, 32)} {leaves(ys, 9, 5, 32)} {leaves(ys, 5, 5, 99)}")
    var few = List[i64].new()
    io.println(f"{grows(&few, 4)} {few.len()}")
    io.println(f"{strided(few, 3, 4)} {strided(few, 0, 9)}")
    var out = List[f64].filled(9, 0.0)
    two(&out, List[f64].filled(9, 2.0), List[f64].filled(9, 0.5), 3)
    io.println(f"{out[0]} {out[8]} {behind(few, 6)} {behind(few, 0)}")
}
