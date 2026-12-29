@derive(Copy)
type Large { a: Array[i64, 6], n: i64 }
fn made(n: i64) -> Large { Large(a: [n, n + 1, n + 2, 3, 4, 5], n: n) }
fn chosen(n: i64) -> Large { if n > 10 { made(n) } else if n > 5 { let m = made(1)
        if n == 6 { m } else { made(2) } } else { var x = made(0)
        x.a[3] = 99
        x } }
fn early(n: i64) -> Large { for i in 0..n { if i == 3 { return made(i * 100) } }
    chosen(n) }
fn total(x: Large) -> i64 { var t = x.n
    for v in x.a[..] { t = t * 3 + v }
    t }
fn itself(x: Large) -> Large { var y = x
    y = Large(a: y.a, n: y.a[1])
    y }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{total(chosen(11))} {total(chosen(6))} {total(chosen(7))} {total(chosen(0))} {total(early(9))} {total(early(2))} {total(itself(made(4)))}")
}
