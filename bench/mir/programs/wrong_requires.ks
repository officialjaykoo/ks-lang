// Calls that do not say `checked` and do not meet what the function `requires` (E0046): `wrong_` once, `right_` never. Not run.

fn own(xs: List[i64], i: usize) -> usize requires i < xs.len() { if xs[i] > 0 { i + 1 } else { i } }
fn two(xs: List[i64], i: usize, j: usize) -> i64 requires i < xs.len() && j < xs.len() { xs[i] + xs[j] }

fn right_call(xs: List[i64], i: usize) -> usize { if i < xs.len() { own(xs, i) } else { 0 } }
fn wrong_call(xs: List[i64], i: usize) -> usize { if i <= xs.len() { own(xs, i) } else { 0 } }
fn wrong_again(xs: List[i64], i: usize) -> usize { own(xs, own(xs, checked i)) }
fn wrong_next(xs: List[i64], i: usize, j: usize) -> usize { own(xs, checked i) + own(xs, j) }
fn wrong_other_list(xs: List[i64], ys: List[i64], i: usize) -> usize { own(xs, checked i) + own(ys, i) }
fn wrong_second(xs: List[i64], i: usize, j: usize) -> i64 { two(xs, checked i, j) }
fn wrong_first(xs: List[i64], i: usize, j: usize) -> i64 { two(xs, i, checked j) }
fn wrong_closure(xs: List[i64], n: usize) -> usize {
    if n > xs.len() { return 0 }
    let f = fn(k: usize) -> usize { if k <= n { own(xs, k) } else { 0 } }
    f(1)
}
fn wrong_kernel(xs: List[i64]) -> usize { par for i in 0..xs.len() + 1 reduce(+: 0) { own(xs, i) } }
fn right_kernel(xs: List[i64]) -> usize { par for i in 0..xs.len() reduce(+: 0) { own(xs, i) } }

fn main() {
    let xs = List[i64].filled(4, 1)
    let _ = right_call(xs, 1) + wrong_call(xs, 1) + wrong_again(xs, 1) + wrong_next(xs, 1, 2) + wrong_other_list(xs, xs, 1)
    let _ = wrong_second(xs, 1, 2) + wrong_first(xs, 1, 2)
    let _ = wrong_closure(xs, 3) + wrong_kernel(xs) + right_kernel(xs)
}
