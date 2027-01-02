// Masks, remainders, shifts and divisions.

fn yes_mask(a: Array[i64, 16], i: usize) -> i64 { a[checked i & 15] }

fn no_mask(a: Array[i64, 16], i: usize) -> i64 { a[checked i & 16] }

fn yes_signed_mask(a: Array[i64, 16], i: i64) -> i64 { a[checked (i & 15).wrapping_to_usize()] }

fn no_signed_mask(a: Array[i64, 16], i: i64) -> i64 { a[checked (i & -8).wrapping_to_usize()] }

fn yes_rest(xs: List[i64], i: usize) -> i64 { if xs.is_empty() { 0 } else { xs[checked i % checked xs.len()] } }

fn yes_rest_number(a: Array[i64, 16], i: usize) -> i64 { a[checked i % 16] }

fn no_rest_number(a: Array[i64, 16], i: usize) -> i64 { a[checked i % 17] }

fn no_signed_rest(a: Array[i64, 16], i: i64) -> i64 { a[checked (i % 16).wrapping_to_usize()] }

fn yes_top(a: Array[i64, 16], x: u64) -> i64 { a[checked (x >> 60).to_usize()] }

fn no_top(a: Array[i64, 16], x: u64) -> i64 { a[checked (x >> 59).to_usize()] }

fn yes_top_small(a: Array[i64, 16], x: u8) -> i64 { a[checked (x >> 4).to_usize()] }

fn no_top_small(a: Array[i64, 16], x: u8) -> i64 { a[checked (x >> 3).to_usize()] }

fn yes_half(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[checked i / 2] } else { 0 } }

fn no_twice(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[checked i * 2] } else { 0 } }

fn yes_mask_itself(a: Array[i64, 8], n: usize) -> i64 {
    var i = n
    i &= 7
    a[checked i]
}

fn no_mask_itself(a: Array[i64, 8], n: usize) -> i64 {
    var i = n
    i &= 8
    a[checked i]
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    let a: Array[i64, 16] = Array.filled(2)
    let b: Array[i64, 8] = Array.filled(1)
    io.println(f"{yes_mask(a, 99)} {no_mask(a, 3)} {yes_signed_mask(a, -1)} {no_signed_mask(a, 9)} {yes_rest(xs, 77)} {yes_rest_number(a, 99)} {no_rest_number(a, 15)} {no_signed_rest(a, 9)}")
    io.println(f"{yes_top(a, 18446744073709551615)} {no_top(a, 5)} {yes_top_small(a, 255)} {no_top_small(a, 127)} {yes_half(xs, 5)} {no_twice(xs, 2)} {yes_mask_itself(b, 99)} {no_mask_itself(b, 7)}")
}
