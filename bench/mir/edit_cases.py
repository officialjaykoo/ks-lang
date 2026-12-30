"""Changes of small programs for `run.py edits`: each one is about something that a unit depends on beside its own code."""

# What each case starts with, and then what it changes: the old text and the new one. Each change goes on from the last.
CASES = {
    # Only what `grow` does to its list is another thing: its caller has other proofs. Then the same one function further away.
    'summary': ("""fn grow(inout xs: List[i64]) { if xs.len() > 3 { xs[0] = 5 } }
fn middle(inout xs: List[i64]) { grow(&xs) }
fn far(inout xs: List[i64], i: usize) -> i64 {
    if i < xs.len() {
        middle(&xs)
        return xs[checked i]
    }
    0
}
fn near(inout xs: List[i64], i: usize) -> i64 {
    if i < xs.len() {
        grow(&xs)
        return xs[checked i]
    }
    0
}
fn main() {
    var xs = List[i64].filled(3, 1)
    let _ = far(&xs, 1) + near(&xs, 2)
}
""", [('xs[0] = 5', 'let _ = xs.pop()'), ('let _ = xs.pop()', 'xs[0] = 6'), ('middle(&xs)\n        return xs[checked i]', 'middle(&xs)\n        return xs[i]'), ('xs[0] = 6', 'xs.clear()'), ('xs.clear()', 'xs[1] = 7'),
         ('{ grow(&xs) }', '{ xs.push(1) }'), ('{ xs.push(1) }', '{ grow(&xs) }')]),
    # Only the `requires` of a function: its callers are not checked again.
    'requires': ("""fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn first(xs: List[i64]) -> i64 { if xs.len() > 0 { at(xs, 0) } else { 0 } }
fn second(xs: List[i64]) -> i64 { if xs.len() > 1 { at(xs, 1) } else { first(xs) } }
fn any(xs: List[i64], n: usize) -> i64 { at(xs, checked n) }
fn main() {
    let xs = List[i64].filled(3, 1)
    let _ = first(xs) + second(xs) + any(xs, 2)
}
""", [('requires i < xs.len() ', 'requires i + 1 < xs.len() '), ('requires i + 1 < xs.len() { xs[i] }', '{ xs[checked i] }'), ('{ xs[checked i] }', 'requires i < xs.len() && i < 9 { xs[i] }'),
         ('requires i < xs.len() && i < 9 ', 'requires i < xs.len() && i < 1 '), ('requires i < xs.len() && i < 1 ', 'requires i < xs.len() '), ('xs.len() > 0 { at', 'xs.len() > 2 { at')]),
    # A type gets a `drop`, a cell, a pointer or another field, also far inside of another one.
    'types': ("""use std.sync.AtomicI64
type In { n: i64, m: i64 }
type Mid { a: In, b: i64 }
type Out { mid: Mid, xs: List[Mid] }
fn reads(a: Out, inout b: Out) -> i64 {
    b.mid.b += a.mid.b
    a.mid.b
}
fn keeps(move a: Out) -> i64 { a.mid.b }
fn gives[T](move a: T, move b: T) -> usize { 3 }
fn make(n: i64) -> Mid { Mid(a: In(n: n, m: n), b: n) }
fn main() {
    var (a, b) = (Out(mid: make(1), xs: List.new()), Out(mid: make(2), xs: List.new()))
    b.xs.push(make(3))
    let _ = reads(a, &b) + keeps(move a)
    let _ = gives(make(1), make(2)) + gives(move b, Out(mid: make(4), xs: List.new()))
    let _ = gives(3, 4)
}
// End.
""", [('// End.', 'impl Drop for In { fn drop(inout self) { self.n = 0 } }'), ('type In { n: i64, m: i64 }', 'type In { n: i64, m: AtomicI64 }'), ('In(n: n, m: n)', 'In(n: n, m: AtomicI64.new(n))'),
         ('impl Drop for In { fn drop(inout self) { self.n = 0 } }', '// End.'), ('type In { n: i64, m: AtomicI64 }', 'type In { n: i64, m: i64, more: List[i64] }'), ('m: AtomicI64.new(n)', 'm: n, more: List.new()'),
         ('type In { n: i64, m: i64, more: List[i64] }', 'type In { n: i64, m: i64 }'), ('m: n, more: List.new()', 'm: n'), ('type Mid { a: In, b: i64 }', 'type Mid { b: i64, a: In }'), ('// End.', 'impl Drop for Mid { fn drop(inout self) { self.b = 9 } }'),
         ('self.b = 9', 'self.b = self.a.n')]),
    # Functions become recursive, alone and in a circle, and stop to be.
    'recursion': ("""fn low(n: i64) -> i64 { if n < 2 { n } else { n / 2 } }
fn high(n: i64) -> i64 { if n < 3 { n } else { low(n - 1) + low(n - 2) } }
fn all(n: i64) -> i64 { high(n) + low(n) }
fn main() { let _ = all(9) }
""", [('n / 2', 'low(n - 1) + low(n - 2)'), ('low(n - 1) + low(n - 2) } }\nfn high', 'high(n - 1) } }\nfn high'), ('{ high(n - 1) } }\nfn high', '{ all(n - 1) } }\nfn high'), ('{ all(n - 1) } }\nfn high', '{ n / 3 } }\nfn high'),
         ('low(n - 1) + low(n - 2)', 'high(n - 1) + high(n - 2)'), ('n / 3', 'n * 3 + 1 - n / 4')]),
    # A loop keeps the memory of its region only if what it calls does not come back to it.
    'regions': ("""extern "C" fn putchar(c: i32) -> i32
type T { n: i64 }
fn step(n: i64) -> i64 {
    if n > 100 { deep(n) } else { step(n + 1) }
}
fn deep(n: i64) -> i64 {
    unsafe { let _ = putchar(48) }
    if n > 200 { n } else { deep(n + 1) }
}
fn other(n: i64) -> i64 { if n > 100 { n } else { rounds(n - 1) } }
fn rounds(n: i64) -> i64 {
    var all = 0
    for i in 0..n {
        region r {
            let t = r.alloc(T(n: i))
            all += t.with_ref(fn(x: T) -> i64 { x.n })
        }
        all += step(i)
    }
    all
}
fn main() { let _ = rounds(9) + other(3) }
""", [('{ deep(n + 1) }', '{ deep(n + 1) + rounds(n - 1) }'), ('{ deep(n + 1) + rounds(n - 1) }', '{ deep(n + 1) }')]),
    # What a recursion calls gets too large to stand in it more than once.
    'sizes': ("""fn worth(n: i64) -> i64 { n + 1 }
fn walk(inout out: List[i64], inout at: usize, n: i64) {
    if n < 2 {
        out[checked at] = worth(n)
        at += 1
        return
    }
    walk(&out, &at, n - 1)
    out[checked at] = n
    at += 1
    walk(&out, &at, n - 2)
}
fn main() {
    var out = List[i64].filled(200, 0)
    var at = 0usize
    walk(&out, &at, 9)
}
""", [('{ n + 1 }', '{ ' + 'n * 3 ^ n / 5 + ' * 40 + 'n }'), ('{ ' + 'n * 3 ^ n / 5 + ' * 40 + 'n }', '{ n + 2 }')]),
    # A function starts to wait, and with it all that call it. Then it calls itself, and waits where it must not.
    'waits': ("""use std.io.EventedIo
use std.sync.Mutex
use std.time.Duration
fn nap(io: Io) { let _ = io.args() }
fn more(io: Io, n: i64) -> i64 {
    nap(io)
    n + 1
}
fn locked(io: Io, all: Mutex[i64]) -> i64 {
    let guard = all.lock()
    more(io, 2)
}
fn main() {
    let io = EventedIo.new()
    let all = Mutex.new(3)
    let _ = more(io, 1)
    let _ = locked(io, all)
}
""", [('let _ = io.args()', 'let _ = io.sleep(Duration.from_millis(1u64))'), ('    more(io, 2)\n', '    3\n'), ('    nap(io)\n    n + 1', '    nap(io)\n    if n > 3 { more(io, n - 1) } else { n + 1 }'),
         ('    nap(io)\n    if n > 3 { more(io, n - 1) } else { n + 1 }', '    nap(io)\n    n + 2'), ('let _ = io.sleep(Duration.from_millis(1u64))', 'let _ = io.args()')]),
    # Instances that shared their code no longer can, and then can again.
    'shared': ("""type A { n: i64 }
type B { n: i64 }
fn both[T](move x: T, move y: T) -> List[T] {
    var all = List[T].new()
    all.push(move x)
    all.push(move y)
    all
}
fn count[T](xs: List[T]) -> usize {
    var n = 0usize
    for _ in xs { n += 1 }
    n
}
fn main() {
    let (a, b) = (both(A(n: 1), A(n: 2)), both(B(n: 1), B(n: 2)))
    let _ = count(a) + count(b)
}
// End.
""", [('// End.', 'impl Drop for B { fn drop(inout self) { self.n = 1 } }'), ('impl Drop for B { fn drop(inout self) { self.n = 1 } }', '// End.'), ('type B { n: i64 }', '@soa\ntype B { n: i64 }'), ('@soa\ntype B', 'type B'),
         ('for _ in xs { n += 1 }', 'for i in 0..xs.len() { n += i }'), ('type A {', '@derive(Copy)\ntype A {')]),
    # C gets to know a function, by a name or as a value.
    'outside': ("""type Two { a: List[i64], b: List[i64] }
fn move_all(inout t: Two) { for i in 0..t.a.len() { t.b.push(t.a[i]) } }
fn twice(n: i32) -> i32 { n * 2 }
extern "C" fn signal(n: i32, f: extern "C" fn(i32) -> i32) -> usize
fn takes(n: i32) -> i32 {
    // Here.
    n
}
fn main() {
    var t = Two(a: List[i64].filled(1, 1), b: List.new())
    move_all(&t)
    let _ = twice(3) + takes(1)
}
""", [('fn twice', '@export("edit_twice") pub fn twice'), ('// Here.', 'unsafe { let _ = signal(n, twice) }'), ('@export("edit_twice") pub fn twice', 'fn twice'), ('unsafe { let _ = signal(n, twice) }', '// Here.'),
         ('t.b.push(t.a[i])', 't.b.push(t.a[i] + 1)')]),
    # Code of others calls a closure that is another one now.
    'closures': ("""fn run(f: fn(usize) -> i64, n: usize) -> i64 { if n > 3 { f(n) } else { f(0) } }
fn sum(xs: List[i64]) -> i64 {
    var seen = 0
    let of = fn(i: usize) -> i64 { if i < xs.len() { xs[i] } else { 0 } }
    seen += run(of, 1)
    var most = xs.clone()
    most.sort_by_key(fn(x) => -x)
    seen + most[checked 0]
}
fn other(xs: List[i64]) -> i64 { run(fn(i) => i.wrapping_to_i64(), xs.len()) }
fn main() { let _ = sum(List[i64].filled(2, 1)) + other(List[i64].filled(1, 1)) }
""", [('=> -x)', '=> x * 3)'), ('if i < xs.len() { xs[i] } else { 0 }', 'xs[checked i]'), ('xs[checked i]', 'if i <= 2 && xs.len() > 2 { xs[i] } else { 1 }'), ('=> x * 3)', '=> x / 3)'),
         ('fn sum(', 'fn new_one(n: i64) -> i64 { run(fn(i) => n + i.wrapping_to_i64(), 2) }\nfn sum('), ('    var seen = 0\n', '    var seen = run(fn(i) => 1, 2)\n'), ('fn(i) => i.wrapping_to_i64()', 'fn(i) => {\n    assert(i < 5)\n    i.wrapping_to_i64()\n}')]),
    # Loops for threads and for lanes, whose numbers go on behind each other.
    'loops': ("""fn before(n: i64) -> i64 { n }
fn fill(inout xs: List[i64], ys: List[i64]) {
    if ys.len() != xs.len() { return }
    par for i in 0..xs.len() { xs[i] = ys[i] + 1 }
}
fn add(xs: List[i64]) -> i64 {
    var sum = 0
    for i in 0..xs.len() { sum += xs[i] }
    sum
}
fn main() {
    var xs = List[i64].filled(3, 1)
    let ys = xs.clone()
    fill(&xs, ys)
    let _ = add(xs) + before(1)
}
""", [('fn before(n: i64) -> i64 { n }', 'fn before(n: i64) -> i64 {\n    var xs = List[i64].filled(9, n)\n    par for i in 0..xs.len() { xs[i] = n }\n    xs[checked 2]\n}'), ('ys[i] + 1', 'ys[i] * 2'), ('    par for i in 0..xs.len() { xs[i] = ys', '    for i in 0..xs.len() { xs[i] = ys'),
         ('    par for i in 0..xs.len() { xs[i] = n }\n', ''), ('fn main', 'type Late { n: i64 }\nimpl Drop for Late { fn drop(inout self) { self.n = 0 } }\nfn late() -> i64 {\n    let l = Late(n: 2)\n    l.n\n}\nfn main'),
         ('    let l = Late(n: 2)\n    l.n\n', '    2\n'), ('    2\n', '    let l = Late(n: 3)\n    l.n\n')]),
    # Errors come and go: of the types, of proofs, and in a file with both.
    'errors': ("""fn at(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[i] } else { 0 } }
fn add(xs: List[i64]) -> i64 { at(xs, 1) + at(xs, 2) }
fn main() { let _ = add(List[i64].filled(1, 1)) }
""", [('if i < xs.len() { xs[i] } else { 0 }', 'xs[i]'), ('fn add', '\n\nfn add'), ('at(xs, 2) }', 'at(xs, "2") }'), ('{ xs[i] }', '{ xs[i + 1] }'), ('at(xs, "2") }', 'at(xs, 2) }'), ('{ xs[i + 1] }', '{ xs[checked i] }'), ('fn at(', 'fn att('),
         ('fn att(', 'fn at('), ('-> i64 { xs[checked i] }', '-> Missing { xs[checked i] }'), ('-> Missing { xs[checked i] }', '-> i64 { xs[checked i] + xs[checked 0] }')]),
    # What ends a group early: `__uses_cancel` in std.
    'cancels': ("""use std.io.EventedIo
use std.time.Duration
fn nap(io: Io) { let _ = io.sleep(Duration.from_millis(1u64)) }
fn many[I: Io + Sync](io: I) { task_group g { for _ in 0..2 { g.start(fn() { nap(io) }) } } }
fn main() {
    let io = EventedIo.new()
    many(io)
}
""", [('nap(io) }) } }', 'nap(io) }) }\n    g.cancel_all() }'), ('\n    g.cancel_all() }', ' }'), ('for _ in 0..2', 'for _ in 0..3')]),
}


def texts():
    """For each case all of its texts, one after the other."""
    for name, (text, changes) in CASES.items():
        made = [text]
        for old, new in changes:
            assert made[-1].count(old) >= 1, (name, old)
            made.append(made[-1].replace(old, new, 1))
        yield name, made
