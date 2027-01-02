// A place that a call changes is found before the arguments, so its indices were in bounds from then on.
extern "C" fn putchar(c: i32) -> i32
fn show(n: i64) {
    if n >= 10 { show(n / 10) }
    unsafe { let _ = putchar((48 + n % 10).wrapping_to_i32()) }
}
type R { row: List[i64], n: i64 }
fn more(n: i64) -> i64 { n + 1 }
fn yes_behind_call(inout rs: List[R]) -> i64 {
    if rs.len() < 3 { return 0 }
    rs[2].row.push(more(40))
    rs[2].n + rs[1].n
}
fn half_from_place(inout rs: List[R], i: usize) -> i64 {
    rs[checked i].row.push(more(40))
    rs[i].n
}
fn no_other_place(inout rs: List[R], i: usize) -> i64 {
    rs[checked i + 1].row.push(more(40))
    rs[checked i + 2].n
}
fn main() {
    var rs = List[R].new()
    for i in 0..4 { rs.push(R(row: List[i64].new(), n: i * 7)) }
    show(yes_behind_call(&rs))
    show(half_from_place(&rs, 3))
    show(no_other_place(&rs, 1))
}
