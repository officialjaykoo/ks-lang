@derive(Copy)
type Point { x: i64, y: i64 }
@derive(Copy)
type Box2 { low: Point, high: Point, id: u8 }
impl Point {
    fn plus(self, other: Point) -> Point { Point(x: self.x + other.x, y: self.y + other.y) }
    fn shift(inout self, by: i64) { self.x += by
        self.y -= by }
}
fn area(b: Box2) -> i64 { (b.high.x - b.low.x) * (b.high.y - b.low.y) }
fn grown(b: Box2) -> Box2 { var c = b
    c.high = c.high.plus(Point(y: 1, x: 2))
    c.low.shift(1)
    c.id += 1
    c }
fn pick(a: Box2, b: Box2) -> Box2 { if area(a) > area(b) { a } else { b } }
fn main() {
    let io = BlockingIo.new()
    let b = Box2(low: Point(x: 0, y: 0), high: Point(x: 3, y: 4), id: 9)
    let c = grown(b)
    io.println(f"{area(b)} {area(c)} {c.low.x} {c.low.y} {c.id} {pick(b, c).id} {pick(c, b).high.y}")
}
