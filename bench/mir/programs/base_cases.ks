// Recursions whose base case stands where they call themselves.
use std.mem.Region
use std.mem.RegionId
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n < 0 { put(45) }
    let m = if n < 0 { -n } else { n }
    if m >= 10 { show(m / 10) }
    put((48 + m % 10).wrapping_to_i32())
}
fn line(n: i64) {
    show(n)
    put(10)
}
type Noisy { n: i64 }
impl Drop for Noisy {
    fn drop(inout self) { line(self.n) }
}
@derive(Clone)
type Node { left: RegionId[Node], right: RegionId[Node] }
fn make(inout r: Region, depth: i64) -> RegionId[Node] {
    if depth == 0 { return r.alloc_id(Node(left: RegionId[Node].invalid(), right: RegionId[Node].invalid())) }
    let left = make(&r, depth - 1)
    let right = make(&r, depth - 1)
    r.alloc_id(Node(left: left, right: right))
}
fn count(r: Region, id: RegionId[Node]) -> i64 {
    let n = r.get(id)
    if !n.left.is_valid() { return 1 }
    1 + count(r, n.left) + count(r, n.right)
}
// Two tests, and the leaves have an order.
fn walk(inout out: List[i64], inout at: usize, n: i64) {
    if n < 0 { return }
    if n < 2 {
        out[checked at] = n
        at += 1
        return
    }
    walk(&out, &at, n - 1)
    out[checked at] = n * 10
    at += 1
    walk(&out, &at, n - 3)
}
// The tests are in a loop, and the call is in it too.
fn skip(inout out: List[i64], from: usize, n: i64) -> i64 {
    var i = from
    var sum: i64 = 0
    while i < out.len() {
        out[i] += n
        if n > 0 { sum += skip(&out, i + 1usize, n - 1) }
        i += 1usize
    }
    sum + 1
}
// The base case changes what the second value came from.
fn both(inout x: i64, by: i64, depth: i64) -> i64 {
    if depth == 0 {
        x += 100
        return by * 2 + x
    }
    let sum = both(&x, x, depth - 1)
    x += 1
    sum + by
}
// It gives a value that has to be dropped.
fn digits(xs: List[i64], n: i64) -> List[i64] {
    if n.wrapping_to_usize() >= xs.len() {
        var one = List[i64].new()
        one.push(n)
        return one
    }
    var all = digits(xs, n + 1)
    all.push(xs[checked n.wrapping_to_usize()])
    all
}
fn noisy(inout log: i64, n: i64) -> Noisy {
    if n == 0 {
        log += 1
        return Noisy(n: log)
    }
    let a = noisy(&log, n - 1)
    let b = noisy(&log, n - 1)
    log += 10
    Noisy(n: a.n * 100 + b.n)
}
// Values that are dropped on the way out of the base case.
fn dropped(inout log: i64, n: i64) {
    let of = Noisy(n: 1000 + n)
    if n == 0 {
        log += of.n
        return
    }
    dropped(&log, n - 1)
}
fn text(inout to: String, of: Str, n: i64) {
    if n <= 1 {
        to.push_str(of)
        return
    }
    text(&to, "a", n - 1)
    to.push('|')
    text(&to, of, n - 2)
}
// Of a value that moves in, each level changes its own.
fn moved(inout log: List[i64], move p: (i64, i64), n: i64) -> i64 {
    if n <= 0 {
        log.push(p.0)
        return p.0 + p.1
    }
    let q = (p.0 + 1, p.1 * 2)
    let sum = q.0
    moved(&log, (sum, q.1), n - 1) + moved(&log, (sum, 3), n - 2) + sum
}
enum Tree { Leaf(i64), Fork(Box[Tree], Box[Tree]) }
fn grow(inout next: i64, depth: i64) -> Tree {
    if depth == 0 {
        next += 1
        return Tree.Leaf(next)
    }
    let a = grow(&next, depth - 1)
    let b = grow(&next, depth - 1)
    Tree.Fork(Box.new(move a), Box.new(move b))
}
fn total(t: Tree) -> i64 {
    match t {
        Tree.Leaf(n) => n,
        Tree.Fork(a, b) => total(a.value()) * 2 + total(b.value()),
    }
}
fn search(xs: List[i64], of: i64, lo: usize, hi: usize) -> i64 {
    if lo >= hi { return -1 }
    let mid = lo + (hi - lo) / 2usize
    let x = xs[checked mid]
    if x == of { return mid.wrapping_to_i64() }
    if x < of { search(xs, of, mid + 1usize, hi) } else { search(xs, of, lo, mid) }
}
fn fib(n: i64) -> i64 { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
fn main() {
    let nodes = region r {
        let root = make(&r, 9)
        count(r, root)
    }
    line(nodes)
    var out = List[i64].filled(16, 0)
    var at = 0usize
    walk(&out, &at, 5)
    for x in out { line(x) }
    var all = List[i64].filled(5, 0)
    line(skip(&all, 0usize, 2))
    for x in all { line(x) }
    var x = 5
    line(both(&x, 7, 0))
    line(both(&x, 7, 3))
    line(x)
    let ds = digits(all, 1)
    for d in ds { line(d) }
    var log = 0
    let last = noisy(&log, 2)
    line(last.n)
    dropped(&log, 2)
    line(log)
    var to = String.new()
    text(&to, "bc", 5)
    for b in to.as_bytes() { put(b.wrapping_to_i32()) }
    put(10)
    var seen = List[i64].new()
    line(moved(&seen, (1, 1), 4))
    for s in seen { line(s) }
    var next = 0
    line(total(grow(&next, 6)))
    line(search(all, 4, 0usize, all.len()))
    line(fib(15))
}
