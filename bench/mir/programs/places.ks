type Bank { of: Array[i64, 4], reads: i64 }
impl Bank {
    fn at(self, i: usize) -> let i64 { self.of[checked i] }
    fn slot(inout self, i: usize) -> inout i64 { self.reads += 1
        self.of[checked i] }
}
type Two { a: Bank, b: Bank }
impl Two { fn second(inout self) -> inout Bank { self.b } }
fn moved(inout b: Bank, i: usize, j: usize, n: i64) { b.slot(i) -= n
    b.slot(j) += n }
fn total(b: Bank) -> i64 { b.at(0) + b.at(1) + b.at(2) + b.at(3) }
fn run() -> i64 { var t = Two(a: Bank(of: [10, 20, 30, 40], reads: 0), b: Bank(of: [1, 1, 1, 1], reads: 0))
    moved(&t.a, 0, 3, 5)
    moved(&t.second(), 1, 2, 7)
    t.second().slot(0) = t.a.at(3)
    total(t.a) * 1000000 + total(t.b) * 1000 + t.a.reads * 10 + t.b.reads }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{run()}")
}
