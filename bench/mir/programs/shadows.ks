fn scopes(n: i64) -> i64 { let x = n
    let y = { let x = x * 2
        let z = { let x = x + 1
            x * x }
        z + x }
    var t = x + y
    for i in 0..3 { let t2 = t + i
        let i = t2 % 5
        t += i }
    t }
fn swapped(a: i64, b: i64) -> i64 { var (x, y) = (a, b)
    swap(&x, &y)
    x * 100 + y }
fn copies() -> i64 { var a = [1, 2, 3]
    let b = a
    a[0] = 10
    var c = (a, b)
    c.0[1] = 20
    a[0] + a[1] * 10 + b[0] * 1000 + c.0[1] * 10000 }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{scopes(3)} {swapped(4, 5)} {copies()}")
}
