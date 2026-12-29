// A value that a condition chooses, and a repeated expression whose parts change.

fn least(a: usize, b: usize) -> usize { if a < b { a } else { b } }

fn most(a: usize, b: usize) -> usize { if a < b { b } else { a } }

fn hard_least(xs: List[i64], i: usize) -> i64 { if xs.is_empty() { 0 } else { xs[checked least(i, xs.len() - 1)] } }

fn no_most(xs: List[i64], i: usize) -> i64 { if xs.is_empty() { 0 } else { xs[checked most(i, xs.len() - 1)] } }

fn no_least(xs: List[i64], i: usize) -> i64 { if xs.is_empty() { 0 } else { xs[checked least(i, xs.len())] } }

fn yes_repeated(xs: List[i64], i: usize, n: usize) -> i64 { if i * n + 1 < xs.len() { xs[checked i * n + 1] } else { 0 } }

fn no_repeated_other(xs: List[i64], i: usize, n: usize) -> i64 { if i * n + 1 < xs.len() { xs[checked i * n + 2] } else { 0 } }

fn no_repeated_changed(xs: List[i64], a: usize, n: usize) -> i64 {
    var i = a
    if i * n + 1 >= xs.len() { return 0 }
    i = n
    xs[checked i * n + 1]
}

fn hard_bits(xs: List[i64], h: u64, m: u64) -> i64 { if (h.shr(7) & m).to_usize() < xs.len() { xs[checked (h.shr(7) & m).to_usize()] } else { 0 } }

fn no_bits(xs: List[i64], h: u64, m: u64) -> i64 { if (h.shr(7) & m).to_usize() < xs.len() { xs[checked (h.shr(8) & m).to_usize()] } else { 0 } }

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    io.println(f"{hard_least(xs, 99)} {no_most(xs, 2)} {no_least(xs, 2)} {yes_repeated(xs, 2, 2)} {no_repeated_other(xs, 1, 2)} {no_repeated_changed(xs, 1, 2)} {hard_bits(xs, 640, 7)} {no_bits(xs, 640, 7)}")
}
