// A divisor that is not zero, and one that may be.

fn yes_above(a: i64, b: i64) -> i64 { if b > 0 { a / checked b } else { 0 } }

fn no_not_below(a: i64, b: i64) -> i64 { if b >= 0 { a / checked b } else { 0 } }

fn yes_not_zero(a: i64, b: i64) -> i64 { if b != 0 { a % checked b } else { 0 } }

fn no_other_number(a: i64, b: i64) -> i64 { if b != 1 { a % checked b } else { 0 } }

fn yes_below(a: i64, b: i64) -> i64 { if b < 0 { a / checked b } else { 0 } }

fn no_count(xs: List[u64], n: usize) -> usize { n / checked xs.len() }

fn yes_length(xs: List[u64], n: usize) -> usize { if xs.is_empty() { 0 } else { n / checked xs.len() } }

fn after(a: u32, b: u32) -> u32 {
    let first = a / checked b
    first + a % checked b
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[u64].filled(6, 1)
    io.println(f"{yes_above(7, 2)} {no_not_below(7, 2)} {yes_not_zero(7, 2)} {no_other_number(7, 2)} {yes_below(7, -2)} {no_count(xs, 20)} {yes_length(xs, 20)}")
}
