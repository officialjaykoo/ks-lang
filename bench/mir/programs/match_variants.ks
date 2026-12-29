@derive(Copy)
type P { x: i64, y: i64 }
@derive(Copy)
enum Shape { Nothing, Circle(i64), Box(i64, i64), At(P, bool), Deep(Option[i64]) }
fn area(s: Shape) -> i64 {
    match s {
        Shape.Nothing => 0,
        Shape.Circle(r) => 3 * r * r,
        Shape.Box(w, h) => w * h,
        Shape.At(p, true) => p.x + p.y,
        Shape.At(P(x: 1, y), _) => -y,
        Shape.At(_, _) => -1,
        Shape.Deep(Some(0)) => 100,
        Shape.Deep(Some(n)) => n,
        Shape.Deep(None) => 200,
    }
}
fn is_box(s: Shape) -> bool { match s { Shape.Box(_, _) => true, _ => false } }
fn mixed(s: Shape) -> i64 { match s { Shape.Circle(1) => 1, Shape.Box(1, _) => 2, Shape.Circle(2) => 3, _ => 4 } }
fn name(s: Shape) -> Str { match s { Shape.Nothing => "nothing", Shape.Circle(_) => "circle", _ => "other" } }
fn main() {
    let io = BlockingIo.new()
    let all = [Shape.Nothing, Shape.Circle(2), Shape.Box(3, 4), Shape.At(P(x: 5, y: 6), true), Shape.At(P(x: 1, y: 8), false), Shape.At(P(x: 2, y: 8), false), Shape.Deep(Some(0)), Shape.Deep(Some(9)), Shape.Deep(None), Shape.Circle(1), Shape.Box(1, 1)]
    for i in 0..11 { io.println(f"{area(all[i])} {is_box(all[i])} {mixed(all[i])} {name(all[i])}") }
}
