trait Shape { fn area(self) -> i64
    fn twice(self) -> i64 { self.area() * 2 } }
@derive(Copy)
type Square { side: i64 }
@derive(Copy)
type Flat { a: i64, b: i64 }
impl Shape for Square { fn area(self) -> i64 { self.side * self.side } }
impl Shape for Flat { fn area(self) -> i64 { self.a * self.b }
    fn twice(self) -> i64 { self.a * self.b * 2 + 1 } }
impl Add for Square { fn add(self, other: Square) -> Square { Square(side: self.side + other.side) } }
fn largest[T: Ord + Copy](a: T, b: T) -> T { if a < b { b } else { a } }
fn both[T: Shape](a: T, b: T) -> i64 { a.area() + b.twice() }
fn swapped[A: Copy, B: Copy](p: (A, B)) -> (B, A) { (p.1, p.0) }
fn all() -> i64 { let s = Square(side: 3) + Square(side: 1)
    both(s, Square(side: 2)) * 1000 + both(Flat(a: 2, b: 5), Flat(a: 1, b: 1)) }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{largest(3, 5)} {largest(2.5, 1.0)} {largest('a', 'b')} {all()} {swapped((1, true)).0} {swapped((1, true)).1}")
}
