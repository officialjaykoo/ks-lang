// Each function has two accesses or divisions with `checked`. One is shown by a comparison, and the other one looks as if it were, but is not.

comptime let EIGHTS: i64 = -8

fn half_step(xs: List[i64], a: i64, k: i64) -> i64 {
    var i = a
    if i > 0 || k > 0 || xs.is_empty() { return 0 }
    // From the smallest number it gets to the largest.
    i += k
    if i < 0 { return 0 }
    xs[checked i.wrapping_to_usize()] + xs[checked 0]
}

fn half_signed_next(xs: List[i64], i: i64) -> i64 {
    let next = i + 1
    if i < 0 || next > xs.len().wrapping_to_i64() { return 0 }
    let first = xs[checked i.wrapping_to_usize()]
    if next > 0 { first + xs[checked (next - 1).wrapping_to_usize()] } else { first }
}

fn half_cut(xs: List[i64], i: usize) -> i64 {
    if i > 4294967296 { return 0 }
    let small = i.wrapping_to_u32()
    if small.to_usize() >= xs.len() { return 0 }
    xs[checked i] + xs[checked small.to_usize()]
}

fn yes_cut_less(xs: List[i64], i: usize) -> i64 {
    if i > 4294967295 { return 0 }
    let small = i.wrapping_to_u32()
    if small.to_usize() >= xs.len() { return 0 }
    xs[checked i] + xs[checked small.to_usize()]
}

fn half_cut_signed(xs: List[i64], i: i64) -> i64 {
    let small = i.wrapping_to_u32()
    if i < 0 || small.to_usize() >= xs.len() { return 0 }
    xs[checked i.wrapping_to_usize()] + xs[checked small.to_usize()]
}

fn half_divided(a: Array[i64, 5], i: usize) -> i64 {
    let half = i / 2
    if half < 3 { a[checked i] + a[checked half] } else { 0 }
}

fn later_divided(a: Array[i64, 6], i: usize) -> i64 {
    let half = i / 2
    if half < 3 { a[checked i] + a[checked half] } else { 0 }
}

// The rest has the sign of `i`, and is less than `m` without its sign.
fn half_signed_rest(a: Array[i64, 4], i: i64, m: i64) -> i64 {
    if m == 0 || m >= 5 { return 0 }
    let rest = i % checked m
    if rest < 0 { return 0 }
    a[checked rest.wrapping_to_usize()]
}

fn half_twice(xs: List[i64], i: usize) -> i64 {
    let twice = i * 2
    if twice < xs.len() { xs[checked i] + xs[checked twice] } else { 0 }
}

fn half_shifted(xs: List[i64], i: usize) -> i64 {
    let more = i << 3
    if more < xs.len() { xs[checked i] + xs[checked more] } else { 0 }
}

fn half_sum_and_difference(xs: List[i64], i: usize, n: usize) -> i64 {
    let (sum, less) = (i + n, i - n)
    if sum < xs.len() { xs[checked less] + xs[checked sum] } else { 0 }
}

fn half_other_operator(xs: List[i64], i: usize, n: usize) -> i64 {
    if i + n < xs.len() && i * n < 1000 { xs[checked i * n] + xs[checked i + n] } else { 0 }
}

fn half_other_operand(xs: List[i64], i: usize, n: usize, k: usize) -> i64 {
    if i + n < xs.len() && i + k < 1000 { xs[checked i + k] + xs[checked i + n] } else { 0 }
}

fn half_other_type(xs: List[i64], i: usize) -> i64 {
    if i.wrapping_to_u8().to_usize() < xs.len() && i.wrapping_to_u16().to_usize() < 1000 { xs[checked i.wrapping_to_u16().to_usize()] + xs[checked i.wrapping_to_u8().to_usize()] } else { 0 }
}

fn unsettled(xs: List[i64], ys: List[i64], i: usize, k: usize) -> i64 {
    let next = i + 1
    if next >= xs.len() { return 0 }
    let first = ys[checked k]
    first + xs[checked i] + xs[checked next]
}

fn half_negative_mask(xs: Array[i64, 16], i: i64) -> i64 {
    let k = i & EIGHTS
    if k < 0 { return 0 }
    xs[checked k.wrapping_to_usize()] + xs[checked 15]
}

// Only the lower 3 bits of the count matter for a `u8`.
fn no_shift[comptime N: u8](a: Array[i64, 1], x: u8) -> i64 { a[checked (x >> N).to_usize()] }

fn yes_shift[comptime N: u8](a: Array[i64, 2], x: u8) -> i64 { a[checked (x >> N).to_usize()] }

fn main() {
    let (e, g): (Array[i64, 1], Array[i64, 2]) = (Array.filled(6), Array.filled(7))
    let io = BlockingIo.new()
    let xs = List[i64].filled(9, 3)
    let (a, b): (Array[i64, 5], Array[i64, 6]) = (Array.filled(1), Array.filled(2))
    let (c, d): (Array[i64, 4], Array[i64, 16]) = (Array.filled(4), Array.filled(5))
    io.println(f"{half_step(xs, 0, 0)} {half_signed_next(xs, 5)} {half_cut(xs, 5)} {yes_cut_less(xs, 5)} {half_cut_signed(xs, 5)} {half_divided(a, 4)} {later_divided(b, 5)}")
    io.println(f"{half_signed_rest(c, 7, 4)} {half_twice(xs, 4)} {half_shifted(xs, 1)} {half_sum_and_difference(xs, 5, 2)} {half_other_operator(xs, 2, 3)} {half_other_operand(xs, 2, 3, 4)}")
    io.println(f"{half_other_type(xs, 5)} {unsettled(xs, xs, 2, 4)} {half_negative_mask(d, 9)} {no_shift[8](e, 0)} {yes_shift[7](g, 255)}")
}
