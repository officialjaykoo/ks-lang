// Instances that can share their code, but not what is known about their parameters.

type Plain { n: i64 }
type Holder { n: *i64 }

trait Bumps { fn bump(inout self) -> i64 }

impl Bumps for Plain {
    fn bump(inout self) -> i64 {
        self.n += 1
        self.n
    }
}

impl Bumps for Holder {
    fn bump(inout self) -> i64 {
        unsafe {
            self.n.write(self.n.read() + 1)
            self.n.read()
        }
    }
}

fn twice[T: Bumps](inout a: T, inout b: T) -> i64 {
    var sum = 0
    for _ in 0..3 { sum = sum * 10 + a.bump() * 2 + b.bump() }
    sum
}

// The same code for both, and only one of the closures changes something.
fn call(f: fn() -> i64, g: fn() -> i64) -> i64 { f() * 100 + g() * 10 + f() }

// The first drops nothing that others have, and the second does.
fn last[T](move xs: List[T], move ys: List[T]) -> usize { xs.len() * 10 + ys.len() }

fn list_of[T: Copy](xs: Slice[T]) -> List[T] {
    var all = List[T].new()
    for x in xs { all.push(move x) }
    all
}

fn main() {
    let io = BlockingIo.new()
    var (a, b) = (Plain(n: 0), Plain(n: 5))
    io.println(f"{twice(&a, &b)}")
    var n = 1
    unsafe {
        let at = ptr_of(&n)
        var (c, d) = (Holder(n: at), Holder(n: at))
        io.println(f"{twice(&c, &d)}")
    }
    var at = 3
    let grows = fn [move at]() -> i64 {
        at += 1
        at
    }
    let k = 3
    let stays = fn [move k]() -> i64 { k }
    io.println(f"{call(grows, grows)} {call(stays, stays)}")
    io.println(f"{last(list_of([1, 2][..]), list_of([3][..]))} {last(list_of([\"a\"][..]), list_of([\"b\", \"c\"][..]))}")
}
