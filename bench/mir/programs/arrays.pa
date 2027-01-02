fn times(a: Array[Array[i64, 3], 3], b: Array[Array[i64, 3], 3]) -> Array[Array[i64, 3], 3] {
    var c: Array[Array[i64, 3], 3] = [[0, 0, 0], [0, 0, 0], [0, 0, 0]]
    for i in 0..3 { for j in 0..3 { for k in 0..3 { c[i][j] += a[i][k] * b[k][j] } } }
    c
}
fn trace(a: Array[Array[i64, 3], 3]) -> i64 { var t = 0
    for i in 0..3 { t += a[i][i] }
    t }
fn unit() -> Array[Array[i64, 3], 3] { let row: Array[i64, 3] = Array.filled(0)
    var a: Array[Array[i64, 3], 3] = Array.filled(row)
    for i in 0..3 { a[i][i] = 1 }
    a }
fn power(a: Array[Array[i64, 3], 3], n: i64) -> Array[Array[i64, 3], 3] { var r = unit()
    for _ in 0..n { r = times(r, a) }
    r }
fn main() {
    let io = BlockingIo.new()
    let a = [[1, 1, 0], [1, 0, 1], [0, 1, 1]]
    let r = power(a, 10)
    io.println(f"{trace(r)} {r[0][0]} {r[0][1]} {r[2][1]}")
}
