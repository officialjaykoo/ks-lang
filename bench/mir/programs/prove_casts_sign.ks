// Casts that change the sign.

fn yes_not_below(xs: List[i64], i: i64) -> i64 { if i >= 0 && i < xs.len().wrapping_to_i64() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn no_below(xs: List[i64], i: i64) -> i64 { if i < xs.len().wrapping_to_i64() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn no_one_below(xs: List[i64], i: i64) -> i64 { if i >= -1 && i < xs.len().wrapping_to_i64() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn no_same(xs: List[i64], i: i64) -> i64 { if i >= 0 && i <= xs.len().wrapping_to_i64() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn yes_small(xs: List[i64], i: i32) -> i64 { if i >= 0 && i.wrapping_to_usize() < xs.len() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn yes_wraps_large(xs: List[i64], i: i64) -> i64 {
    let k = i.wrapping_to_usize()
    if k < xs.len() { xs[checked k] } else { 0 }
}

// 200 as an `i8` is below zero.
fn no_to_i8(xs: List[i64], i: u8) -> i64 { if i.wrapping_to_i8() < 5 && xs.len() > 5 { xs[checked i.to_usize()] } else { 0 } }

fn hard_to_i8(xs: List[i64], i: u8) -> i64 { if i < 128 && i.wrapping_to_i8() < 5 && xs.len() > 5 { xs[checked i.to_usize()] } else { 0 } }

fn no_to_i8_far(xs: List[i64], i: u8) -> i64 { if i <= 128 && i.wrapping_to_i8() < 5 && xs.len() > 5 { xs[checked i.to_usize()] } else { 0 } }

fn yes_divides(a: u64, b: i64) -> u64 { if b != 0 { a / checked b.wrapping_to_u64() } else { 0 } }

fn no_divides(a: u32, b: i64) -> u32 { if b != 0 { a / checked b.wrapping_to_u32() } else { 0 } }

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    io.println(f"{yes_not_below(xs, 5)} {no_below(xs, 5)} {no_one_below(xs, 0)} {no_same(xs, 5)} {yes_small(xs, 5)} {yes_wraps_large(xs, -1)}")
    io.println(f"{no_to_i8(xs, 4)} {hard_to_i8(xs, 4)} {no_to_i8_far(xs, 4)} {yes_divides(9, -1)} {no_divides(9, 2)}")
}
