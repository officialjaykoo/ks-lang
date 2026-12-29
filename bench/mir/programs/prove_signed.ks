// Signed sums can wrap at both ends.

fn yes_minus(xs: List[i64], i: i64) -> i64 { if i > 0 && i <= xs.len().wrapping_to_i64() { xs[checked (i - 1).wrapping_to_usize()] } else { 0 } }

fn no_minus(xs: List[i64], i: i64) -> i64 { if i >= 0 && i <= xs.len().wrapping_to_i64() { xs[checked (i - 1).wrapping_to_usize()] } else { 0 } }

fn yes_plus(xs: List[i64], i: i64) -> i64 { if i >= -1 && i < xs.len().wrapping_to_i64() - 1 { xs[checked (i + 1).wrapping_to_usize()] } else { 0 } }

fn no_plus(xs: List[i64], i: i64) -> i64 { if i >= -1 && i < xs.len().wrapping_to_i64() { xs[checked (i + 1).wrapping_to_usize()] } else { 0 } }

// `i + 1` can wrap to the smallest number, which is less than anything.
fn no_wraps(xs: List[i64], i: i64) -> i64 { if i >= 0 && i + 1 <= xs.len().wrapping_to_i64() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn hard_known_less(xs: List[i64], i: i64) -> i64 { if i >= 0 && i < 100 && i + 1 <= xs.len().wrapping_to_i64() { xs[checked i.wrapping_to_usize()] } else { 0 } }

fn later_negated(xs: List[i64], i: i64) -> i64 { if i <= 0 && i > -4 && xs.len() > 3 { xs[checked (-i).wrapping_to_usize()] } else { 0 } }

fn no_negated(xs: List[i64], i: i64) -> i64 { if i <= 0 && i >= -4 && xs.len() > 3 { xs[checked (-i).wrapping_to_usize()] } else { 0 } }

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    io.println(f"{yes_minus(xs, 6)} {no_minus(xs, 6)} {yes_plus(xs, -1)} {no_plus(xs, 4)} {no_wraps(xs, 5)} {hard_known_less(xs, 5)} {later_negated(xs, -3)} {no_negated(xs, -4)}")
}
