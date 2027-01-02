// Both ends of a range, and what is in it.

fn yes_range(xs: List[i64], a: usize, b: usize) -> usize { if a <= b && b <= xs.len() { xs[checked a..b].len() } else { 0 } }

fn no_range(xs: List[i64], a: usize, b: usize) -> usize { if a <= b { xs[checked a..b].len() } else { 0 } }

fn no_start(xs: List[i64], a: usize, b: usize) -> usize { if b <= xs.len() && a < xs.len() { xs[checked a..b].len() } else { 0 } }

fn yes_from(xs: List[i64], a: usize) -> usize { if a <= xs.len() { xs[checked a..].len() } else { 0 } }

fn yes_part(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() || n < 3 { return 0 }
    let part = xs[checked ..n]
    part[checked 2]
}

fn yes_get(xs: Slice[i64], i: usize) -> i64 { if i < xs.len() { xs[checked i] } else { 0 } }

fn no_part(xs: Slice[i64], n: usize) -> i64 {
    let part = xs[checked ..n]
    part[checked 1]
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 2)
    io.println(f"{yes_range(xs, 1, 6)} {no_range(xs, 2, 3)} {no_start(xs, 1, 5)} {yes_from(xs, 6)} {yes_part(xs, 3)} {yes_get(xs[..], 2)} {no_part(xs[..], 2)}")
}
