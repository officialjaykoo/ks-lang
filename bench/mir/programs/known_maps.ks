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
fn all(xs: List[i64]) {
    for x in xs { show(x)
        put(32) }
    line()
}

type Index { by: Map[i64, List[i64]], order: List[i64] }
fn add(inout x: Index, k: i64, v: i64) {
    if !x.by.contains_key(k) { let _ = x.by.insert(k, List[i64].new())
        x.order.push(k) }
    match x.by.remove(k) { Some(old) => { var xs = move old
            xs.push(v)
            let _ = x.by.insert(k, move xs) }
        None => {} }
}
fn total(x: Index) -> i64 { var n = 0
    for k in x.order { match x.by.get(k) { Some(xs) => { n += xs.len().wrapping_to_i64() * k }
            None => {} } }
    n }
fn main() {
    var x = Index(by: Map.new(), order: List.new())
    for i in 0..9 { add(&x, i % 4, i) }
    show(total(x))
    line()
    all(x.order)
}
