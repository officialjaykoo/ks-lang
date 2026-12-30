// Lists in parameters whose elements stay apart, and those whose elements can go to another one.

type Grid { a: List[f64], b: List[f64], c: List[i64] }

@soa
@derive(Copy)
type Dot { x: f64, y: f64, tag: i64 }

fn add(inout to: List[f64], from: List[f64]) {
    for i in 0..to.len() { if i < from.len() { to[checked i] += from[checked i] * 2.0 } }
}

// Each round exchanges them.
fn rounds(inout g: Grid, n: usize) -> f64 {
    for r in 0..n {
        for i in 0..g.a.len() { if i < g.b.len() { g.b[checked i] = g.a[checked i] + r.to_f64() } }
        swap(&g.a, &g.b)
        g.c[checked 0] += 1
    }
    g.a[checked 0] * 100.0 + g.b[checked 0]
}

// The callee exchanges them.
fn turn(inout g: Grid) { swap(&g.a, &g.b) }

fn asks(inout g: Grid) -> f64 {
    g.a[checked 0] = 1.0
    turn(&g)
    g.a[checked 0] = 2.0
    g.b[checked 0] * 10.0 + g.a[checked 0]
}

// This one does not, so its caller knows that they stay apart.
fn only_adds(inout g: Grid) { for i in 0..g.a.len() { if i < g.b.len() { g.b[checked i] += g.a[checked i] } } }

fn stays(inout g: Grid) -> f64 {
    g.a[checked 0] = 1.5
    only_adds(&g)
    g.b[checked 0] + g.a[checked 0]
}

fn replaced(inout a: List[f64], inout b: List[f64]) -> f64 {
    let old = a[checked 0]
    a = b.clone()
    b[checked 0] = 9.0
    a[checked 0] + b[checked 0] * old
}

// The elements of one go to the other.
fn hands_over(inout a: List[List[f64]], inout b: List[f64]) -> f64 {
    var gone = List[f64].new()
    swap(&gone, &b)
    a.push(move gone)
    b.push(4.0)
    match a.pop() {
        Some(last) => last[checked 0] * 10.0 + b[checked 0],
        None => 0.0,
    }
}

fn dots(inout all: List[Dot], xs: List[f64]) -> f64 {
    for i in 0..all.len() { if i < xs.len() { all[checked i].x = all[checked i].y + xs[checked i] } }
    all[checked 1].x + all[checked 1].tag.to_f64()
}

fn list_of[T: Copy](xs: Slice[T]) -> List[T] {
    var all = List[T].new()
    for x in xs { all.push(move x) }
    all
}

fn main() {
    let io = BlockingIo.new()
    var g = Grid(a: list_of([1.0, 2.0, 3.0][..]), b: list_of([4.0, 5.0, 6.0][..]), c: list_of([0][..]))
    let h = list_of([0.5, 0.25, 0.125][..])
    add(&g.a, h)
    io.println(f"{rounds(&g, 3)} {asks(&g)} {stays(&g)} {g.c[checked 0]}")
    io.println(f"{replaced(&g.a, &g.b)}")
    var lists = List[List[f64]].new()
    io.println(f"{hands_over(&lists, &g.a)}")
    var all = List[Dot].new()
    for i in 0..3 { all.push(Dot(x: 0.0, y: i.to_f64(), tag: i)) }
    io.println(f"{dots(&all, h)}")
}
