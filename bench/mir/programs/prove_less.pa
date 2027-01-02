// The bound that is just enough for `<` and `<=`, and the one that is one off.

fn yes_less(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[checked i] } else { 0 } }

fn no_less_or_same(xs: List[i64], i: usize) -> i64 { if i <= xs.len() { xs[checked i] } else { 0 } }

fn yes_not_less(xs: List[i64], i: usize) -> i64 { if i >= xs.len() { 0 } else { xs[checked i] } }

fn no_not_more(xs: List[i64], i: usize) -> i64 { if i > xs.len() { 0 } else { xs[checked i] } }

fn yes_by_number(xs: List[i64]) -> i64 { if xs.len() > 3 { xs[checked 3] } else { 0 } }

fn no_by_number(xs: List[i64]) -> i64 { if xs.len() >= 3 { xs[checked 3] } else { 0 } }

fn yes_chain(xs: List[i64], a: usize, b: usize) -> i64 { if a <= b && b < xs.len() { xs[checked a] } else { 0 } }

fn no_chain(xs: List[i64], a: usize, b: usize) -> i64 { if a <= b && b <= xs.len() { xs[checked a] } else { 0 } }

fn no_other_way(xs: List[i64], a: usize, b: usize) -> i64 { if a >= b && b < xs.len() { xs[checked a] } else { 0 } }

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(5, 7)
    io.println(f"{yes_less(xs, 4)} {no_less_or_same(xs, 4)} {yes_not_less(xs, 5)} {no_not_more(xs, 6)} {yes_by_number(xs)} {no_by_number(xs)}")
    io.println(f"{yes_chain(xs, 1, 4)} {no_chain(xs, 1, 5)} {no_other_way(xs, 4, 1)}")
}
