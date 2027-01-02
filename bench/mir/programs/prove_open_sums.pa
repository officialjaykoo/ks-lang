// `next` may have wrapped until an access shows that it did not.

fn no_open(xs: List[i64], ys: List[i64], i: usize) -> i64 {
    let next = i + 1
    if next < ys.len() && i > 0 { xs[checked next] } else { 0 }
}

fn no_open_minus(xs: List[i64], i: usize, n: usize) -> i64 {
    let from = i - n
    if i < xs.len() { xs[checked from] } else { 0 }
}

fn hard_open_minus(xs: List[i64], i: usize, n: usize) -> i64 {
    let from = i - n
    if n <= i && i < xs.len() { xs[checked from] } else { 0 }
}

fn no_open_minus_less(xs: List[i64], i: usize, n: usize) -> i64 {
    let from = i - n
    if n <= i + 1 && i < xs.len() { xs[checked from] } else { 0 }
}

// The first access is not proven, and shows what the second one needs.
fn settled(xs: List[i64], ys: List[i64], i: usize) -> i64 {
    let next = i + 1
    if next >= ys.len() { return 0 }
    let first = xs[checked i]
    if xs.len() <= ys.len() { first + ys[checked i] } else { 0 }
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    let ys = List[i64].filled(6, 4)
    io.println(f"{no_open(xs, ys, 4)} {no_open_minus(xs, 5, 2)} {hard_open_minus(xs, 5, 2)} {no_open_minus_less(xs, 5, 2)} {settled(xs, ys, 3)}")
}
