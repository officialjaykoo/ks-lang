fn first(xs: Slice[i64], stop: i64) -> i64 {
    var t = 0
    for i in 0..xs.len() {
        match xs[i] {
            0 => continue,
            9 => break,
            8 => return -1,
            n => { t += n }
        }
        t = match t % 4 { 0 => t + 1, 1 => { if t > stop { break }
                t }, _ => t }
    }
    t
}
fn all_leave(n: i64) -> i64 { match n { 0 => return 5, 1 => return 6, _ => return n } }
fn as_value(n: i64) -> i64 { 1 + (match n { 0 => 1, 1 => return 100, _ => 3 }) * 2 }
@derive(Copy)
type Large { a: Array[i64, 5], n: i64 }
fn made(n: i64) -> Large { Large(a: [n, 1, 2, 3, 4], n: n) }
fn large(n: i64) -> Large { match n { 0 => made(10), 1 => { let m = made(20)
            m }, 2 => return made(30), _ => Large(a: [0, 0, 0, 0, n], n: 1) } }
fn sum(x: Large) -> i64 { x.a[0] + x.a[4] * 100 + x.n * 10000 }
fn effects(inout n: i64) -> i64 { n += 1
    n }
fn once() -> i64 { var n = 0
    let v = match effects(&n) { 1 => effects(&n), _ => 100 }
    v * 10 + n }
fn changes() -> i64 { var x = 3
    match x { 3 => { x = 4
            x }, n => n } }
fn main() {
    let io = BlockingIo.new()
    let a = [1, 0, 2, 5, 9, 7]
    let b = [1, 8, 2]
    io.println(f"{first(a[..], 100)} {first(a[..], 0)} {first(b[..], 100)} {all_leave(0)} {all_leave(1)} {all_leave(2)}")
    io.println(f"{as_value(0)} {as_value(1)} {as_value(2)} {sum(large(0))} {sum(large(1))} {sum(large(2))} {sum(large(3))} {once()} {changes()}")
}
