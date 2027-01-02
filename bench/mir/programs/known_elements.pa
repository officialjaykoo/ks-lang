// What a function does to its parameters, for its callers.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line() { put(10) }
fn list(xs: Slice[i64]) -> List[i64] {
    var ys = List[i64].new()
    for x in xs { ys.push(x) }
    ys
}
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}

// A list in an element of the parameter.
fn grow(inout rows: List[List[i64]], i: usize) { rows[checked i].push(1) }
fn write(inout rows: List[List[i64]], i: usize) { rows[checked i][checked 0] = 9 }
fn other(inout rows: List[List[i64]]) { rows[checked 0] = List[i64].new() }
fn more(inout rows: List[List[i64]]) { rows.push(list([1][..])) }
fn change(inout xs: List[i64]) { xs.push(3) }
fn pass(inout rows: List[List[i64]]) { change(&rows[checked 1]) }
fn main() {
    var rows = List[List[i64]].new()
    more(&rows)
    more(&rows)
    grow(&rows, 0)
    write(&rows, 1)
    pass(&rows)
    for row in rows { all(row) }
    other(&rows)
    show(rows[checked 0].len().wrapping_to_i64())
    line()
}
