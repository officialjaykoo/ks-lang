// Recursions of many shapes, for `run.py bench`: what a base case at the calls is worth.
use std.mem.Region
use std.mem.RegionId

@derive(Clone)
type Node { key: i64, left: RegionId[Node], right: RegionId[Node] }
@derive(Clone)
type Four { a: RegionId[Four], b: RegionId[Four], c: RegionId[Four], d: RegionId[Four], n: i64 }
enum Term { Number(i64), Add(Box[Term], Box[Term]), Mul(Box[Term], Box[Term]) }

fn build(inout r: Region, lo: i64, hi: i64) -> RegionId[Node] {
    if lo >= hi { return RegionId[Node].invalid() }
    let mid = lo + (hi - lo) / 2
    let left = build(&r, lo, mid)
    let right = build(&r, mid + 1, hi)
    r.alloc_id(Node(key: mid, left: left, right: right))
}
fn sum(r: Region, id: RegionId[Node]) -> i64 {
    if !id.is_valid() { return 0 }
    let n = r.get(id)
    n.key + sum(r, n.left) + sum(r, n.right)
}
fn depth(r: Region, id: RegionId[Node]) -> i64 {
    if !id.is_valid() { return 0 }
    let n = r.get(id)
    let (a, b) = (depth(r, n.left), depth(r, n.right))
    if a > b { a + 1 } else { b + 1 }
}
// The keys in order, into a list.
fn collect(r: Region, id: RegionId[Node], inout to: List[i64]) {
    if !id.is_valid() { return }
    let n = r.get(id)
    collect(r, n.left, &to)
    to.push(n.key)
    collect(r, n.right, &to)
}

fn quarter(inout r: Region, level: i64) -> RegionId[Four] {
    if level == 0 {
        let no = RegionId[Four].invalid()
        return r.alloc_id(Four(a: no, b: no, c: no, d: no, n: 1))
    }
    let a = quarter(&r, level - 1)
    let b = quarter(&r, level - 1)
    let c = quarter(&r, level - 1)
    let d = quarter(&r, level - 1)
    r.alloc_id(Four(a: a, b: b, c: c, d: d, n: 0))
}
fn weigh(r: Region, id: RegionId[Four]) -> i64 {
    let of = r.get(id)
    if !of.a.is_valid() { return of.n }
    weigh(r, of.a) + weigh(r, of.b) + weigh(r, of.c) + weigh(r, of.d)
}

fn term(level: i64, seed: i64) -> Term {
    if level == 0 { return Term.Number(seed % 7) }
    let a = term(level - 1, seed * 3 + 1)
    let b = term(level - 1, seed + 5)
    if seed % 2 == 0 { Term.Add(Box.new(move a), Box.new(move b)) } else { Term.Mul(Box.new(move a), Box.new(move b)) }
}
fn eval(t: Term) -> i64 {
    match t {
        Term.Number(n) => n,
        Term.Add(a, b) => eval(a.value()).wrapping_add(eval(b.value())),
        Term.Mul(a, b) => eval(a.value()).wrapping_mul(eval(b.value())) % 1000003,
    }
}

fn hanoi(inout pegs: Array[i64, 3], n: i64, from: usize, to: usize) {
    if n == 0 { return }
    let by = 3usize - from - to
    hanoi(&pegs, n - 1, from, by)
    pegs[checked from] -= n
    pegs[checked to] += n
    hanoi(&pegs, n - 1, by, to)
}

fn fib(n: i64) -> i64 { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let what = args[checked 1usize].as_str()
    let n = args[checked 2usize].try_parse_i64().unwrap()
    let rounds = args[checked 3usize].try_parse_i64().unwrap()
    var all: i64 = 0
    if what == "fib" { for _ in 0..rounds { all += fib(n) } }
    if what == "hanoi" {
        var pegs = [0, 0, 0]
        for i in 0..rounds { hanoi(&pegs, n, (i % 3).wrapping_to_usize(), ((i + 1) % 3).wrapping_to_usize()) }
        all = pegs[0] + pegs[1] * 3 + pegs[2] * 7
    }
    if what == "build" {
        for _ in 0..rounds {
            all += region r {
                let root = build(&r, 0, n)
                r.get(root).key
            }
        }
    }
    if what == "sum" || what == "depth" || what == "collect" {
        region r {
            let root = build(&r, 0, n)
            var keys = List[i64].with_capacity(n.wrapping_to_usize())
            for _ in 0..rounds {
                if what == "sum" { all += sum(r, root) } else if what == "depth" { all += depth(r, root) } else {
                    keys.clear()
                    collect(r, root, &keys)
                    all += keys.len().wrapping_to_i64()
                }
            }
        }
    }
    if what == "four" {
        for _ in 0..rounds {
            all += region r {
                let root = quarter(&r, n)
                weigh(r, root)
            }
        }
    }
    if what == "term" {
        let t = term(n, 1)
        for _ in 0..rounds { all += eval(t) }
    }
    io.println(f"{what} {all}")
}
