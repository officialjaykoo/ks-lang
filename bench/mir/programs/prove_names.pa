// Numbers that change where something else still names them: products, constants that are not, and what holds at only one way out.

fn no_product_index(xs: List[i64], i: usize, n: usize) -> i64 {
    var k = i
    if k < 100 && n < 100 && k * n + k < xs.len() {
        k += 1
        return xs[checked k * n + k - 1]
    }
    0
}

fn no_twice_written(small: Array[i64, 8], c: bool) -> i64 {
    var n = 4usize
    if c { n = 5 }
    par for i in 0..4 reduce(+: 0) { small[checked n + i] }
}

fn yes_once_written(small: Array[i64, 8]) -> i64 {
    let n = 4usize
    par for i in 0..4 reduce(+: 0) { small[checked n + i] }
}

fn no_two_ways(xs: List[i64], n: usize, inout out: i64) {
    var m = 0usize
    defer { out += par for i in 0..m reduce(+: 0) { xs[checked i] } }
    if n > xs.len() { return }
    m = n
    out += 1
    if n == 3 { return }
    m = n + 1
}

fn hard_two_ways(xs: List[i64], n: usize, inout out: i64) {
    var m = 0usize
    defer { out += par for i in 0..m reduce(+: 0) { xs[checked i] } }
    if n > xs.len() { return }
    m = n
    out += 1
    if n == 3 { return }
    m = xs.len()
}

fn no_first_way(xs: List[i64], n: usize, inout out: i64) {
    var m = n + 1
    defer { out += par for i in 0..m reduce(+: 0) { xs[checked i] } }
    if n == 3 { return }
    m = n
    if n > xs.len() { m = xs.len() }
    assert(m <= xs.len())
}

fn no_below_zero(xs: List[i64], a: i64) -> i64 {
    par for i in a..3 reduce(+: 0) { if i < 0 { 0 } else { xs[checked (i + 1).wrapping_to_usize()] } }
}

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(12, 2)
    let small: Array[i64, 8] = Array.filled(3)
    var out = 0i64
    io.println(f"{no_product_index(xs, 3, 2)}")
    io.println(f"{no_twice_written(small, false)} {yes_once_written(small)}")
    no_two_ways(xs, 3, &out)
    no_two_ways(xs, 5, &out)
    hard_two_ways(xs, 13, &out)
    no_first_way(xs, 3, &out)
    no_first_way(xs, 20, &out)
    hard_two_ways(xs, 5, &out)
    io.println(f"{out} {no_below_zero(xs, -2)}")
}
