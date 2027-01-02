@derive(Copy)
type P { x: i64, y: i64 }
type Q { b: i64, a: i64, c: i64 }
fn inc(inout x: i64) -> i64 { x += 10
    1 }
fn add(a: i64, b: i64) -> i64 { a * 1000 + b }
fn px(p: P, k: i64) -> i64 { p.x * 100 + k }
fn swap_p(inout p: P) -> i64 { p = P(x: 90, y: 91)
    5 }
fn sides() -> i64 { var x = 1
    x + inc(&x) }
fn arguments() -> i64 { var x = 1
    add(x, inc(&x)) + add(inc(&x), x) }
fn parts() -> i64 { var x = 1
    let t = (x, inc(&x), x)
    let a = [x, inc(&x), x]
    t.0 + t.2 * 100 + a[0] * 10000 + a[2] * 1000000 }
fn fields() -> i64 { var x = 1
    let q = Q(c: x, a: inc(&x), b: x)
    q.c * 10000 + q.a * 100 + q.b }
fn whole() -> i64 { var p = P(x: 3, y: 4)
    let t = (p, swap_p(&p))
    t.0.x * 100 + p.x + t.1 }
fn negated() -> i64 { var x = 1
    - x + inc(&x) - x }
fn compared() -> bool { var x = 1
    x < inc(&x) }
fn added() -> i64 { var x = 1
    x += inc(&x)
    x }
fn chosen() -> i64 { var x = 1
    x + (if inc(&x) == 1 { x } else { 0 }) }
fn block() -> i64 { var x = 1
    let y = x + ({ x = 7
        x })
    y }
fn ends() -> i64 { var n = 3
    var t = 0
    for z in n..{ n = 6
        n } { t += z }
    t }
fn taken(u: (), a: i64) -> i64 { a }
fn unit_block() -> i64 { var x = 1
    taken({ x += 1 }, 5) * 10 + x }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{sides()} {arguments()} {parts()} {fields()} {whole()}")
    io.println(f"{negated()} {compared()} {added()} {chosen()} {block()} {ends()} {unit_block()} {px(P(x: 1, y: 2), 3)}")
}
