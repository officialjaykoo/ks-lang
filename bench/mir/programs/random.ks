type Random { state: u64 }
impl Random {
    fn next(inout self) -> u64 { self.state ^= self.state << 13u64
        self.state ^= self.state >> 7u64
        self.state ^= self.state << 17u64
        self.state }
    fn below(inout self, n: u64) -> u64 { self.next() % checked n }
}
fn walk(seed: u64, n: i64) -> i64 { var r = Random(state: seed)
    var (x, y, far) = (0, 0, 0)
    for _ in 0..n { let d = r.below(4)
        if d == 0 { x += 1 } else if d == 1 { x -= 1 } else if d == 2 { y += 1 } else { y -= 1 }
        let now = (if x < 0 { -x } else { x }) + (if y < 0 { -y } else { y })
        if now > far { far = now } }
    far * 10000 + x * 100 + y }
fn shuffled(seed: u64) -> i64 { var r = Random(state: seed)
    var a = [0, 1, 2, 3, 4, 5, 6, 7]
    var i = 7usize
    while i > 0 { let j = r.below(i.to_u64() + 1).to_usize()
        let t = a[checked i]
        a[checked i] = a[checked j]
        a[checked j] = t
        i -= 1 }
    var n = 0
    for x in a[..] { n = n * 8 + x }
    n }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{walk(42, 1000)} {walk(7, 5000)} {shuffled(1)} {shuffled(99)}")
}
