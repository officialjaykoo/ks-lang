// Views, raw pointers and cells in a type: two parameters can lead to the same memory.

use std.sync.AtomicI64
use std.sync.Ordering

type Hands { at: *i64, count: i64 }
type Cell { n: AtomicI64, step: i64 }
type Named { name: Str, xs: List[i64] }

fn through(a: Slice[i64], b: Slice[i64]) -> i64 {
    var sum = 0
    for i in 0..min_of(a.len(), b.len()) { sum += a[checked i] * b[checked i] }
    sum
}

fn min_of(a: usize, b: usize) -> usize { if a < b { a } else { b } }

fn write_both(a: Hands, b: Hands) -> i64 {
    var sum = 0
    for i in 0..4 {
        unsafe {
            a.at.write(i + a.count)
            sum = sum * 10 + b.at.read()
            b.at.write(i * 2)
            sum = sum * 10 + a.at.read()
        }
    }
    sum
}

fn step_both(a: Cell, b: Cell) -> i64 {
    var sum = 0
    for _ in 0..4 {
        a.n.store(a.n.load(Ordering.SeqCst) + a.step, Ordering.SeqCst)
        sum = sum * 10 + b.n.load(Ordering.SeqCst)
        b.n.store(b.n.load(Ordering.SeqCst) + b.step, Ordering.SeqCst)
        sum = sum * 10 + a.n.load(Ordering.SeqCst)
    }
    sum
}

fn names(inout a: Named, b: Named) -> usize {
    a.xs.push(b.xs.len().wrapping_to_i64())
    a.name.byte_len() * 10 + b.name.byte_len() + a.xs.len()
}

fn main() {
    let io = BlockingIo.new()
    let xs = [1, 2, 3, 4, 5, 6]
    io.println(f"{through(xs[..], xs[checked 1..])}")
    var n = 7
    unsafe {
        let at = ptr_of(&n)
        io.println(f"{write_both(Hands(at: at, count: 3), Hands(at: at, count: 1))}")
    }
    let cell = Cell(n: AtomicI64.new(0), step: 1)
    io.println(f"{step_both(cell, cell)}")
    var a = Named(name: "one", xs: List.new())
    io.println(f"{names(&a, Named(name: \"three\", xs: List.new()))}")
}
