//! What the prover may and may not conclude: bounds, `requires` and divisors.

use std::process::Command;

use super::check_cases;

/// The `alias.scope` facts of two lists must not outlive the point where their buffers trade places.
#[test]
fn list_buffers_that_trade_places_are_read_right() {
    check_cases(
        r##"
=== trade | 10,20,30,40,50,60
type Two { cur: List[i64], next: List[i64] }
fn exch(inout a: List[i64], inout b: List[i64]) -> i64 {
    swap(&a, &b)
    1
}
fn viaclosure(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 10
    let f = fn[&a, &b]() { swap(&a, &b) }
    f()
    b[checked 0]
}
fn viatuple(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 20
    let t = (exch(&a, &b), 2)
    b[checked 0] + t.0 - 1
}
fn viaarray(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 30
    let t = [exch(&a, &b), 2]
    b[checked 0] + t[0] - 1
}
fn flip(inout s: Two) { swap(&s.cur, &s.next) }
fn viastruct(inout s: Two) -> i64 {
    s.cur[checked 0] = 40
    flip(&s)
    s.next[checked 0]
}
fn set(inout a: List[i64], move c: List[i64]) { a = move c }
fn viamove(inout a: List[i64], move c: List[i64]) -> i64 {
    c[checked 0] = 50
    set(&a, move c)
    a[checked 0]
}
fn take(inout a: List[i64]) -> List[i64] {
    var e = mk(0)
    swap(&a, &e)
    move e
}
fn viatake(inout a: List[i64], inout b: List[i64]) -> i64 {
    a[checked 0] = 60
    let t = take(&a)
    set(&b, move t)
    b[checked 0]
}
fn mk(v: i64) -> List[i64] {
    var l = List[i64].new()
    l.push(v)
    l.push(v)
    l
}
fn main() {
    let io = BlockingIo.new()
    var a = mk(1)
    var b = mk(2)
    io.println(f"{viaclosure(&a, &b)}")
    io.println(f"{viatuple(&a, &b)}")
    io.println(f"{viaarray(&a, &b)}")
    var s = Two(cur: mk(3), next: mk(4))
    io.println(f"{viastruct(&s)}")
    io.println(f"{viamove(&a, mk(9))}")
    io.println(f"{viatake(&a, &b)}")
}
=== lists_in_lists | 7008,2003
fn mk(v: i64) -> List[i64] {
    var l = List[i64].new()
    l.push(v)
    l.push(v)
    l
}
fn nested(inout xs: List[List[i64]], inout ys: List[i64], move n: List[i64]) -> i64 {
    let before = xs[checked 0][checked 0]
    xs[0] = move n
    let r = xs[0][checked 0]
    ys[checked 0] = r
    before * 1000 + r
}
fn lens(inout xs: List[List[i64]], inout ys: List[i64], move n: List[i64]) -> usize {
    let before = xs[checked 0].len()
    xs[0] = move n
    ys[checked 0] = 4
    before * 1000usize + xs[0].len()
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[List[i64]].new()
    xs.push(mk(7))
    var ys = mk(1)
    io.println(f"{nested(&xs, &ys, mk(8))}")
    var z = mk(8)
    z.push(3)
    io.println(f"{lens(&xs, &ys, move z)}")
}
"##,
    );
}

#[test]
fn bounds_checks_stay_where_facts_end() {
    check_cases(r##"
=== facts that hold drop checks and keep results | 10,7,3,45,60
fn sum(xs: List[i64]) -> i64 {
    var s: i64 = 0
    var i = 0usize
    while i < xs.len() {
        let at = i
        i += 1usize
        s += xs[at]
    }
    s
}
fn pick(xs: Slice[i64], i: usize) -> i64 {
    let ok = i < xs.len()
    if !ok { return 7 }
    xs[i]
}
fn grid(a: List[i64], n: usize, m: usize) -> i64 {
    var s: i64 = 0
    for i in 0usize..n {
        let row = i * m
        for j in 0usize..m {
            let at = row + j
            if a[checked at] > 100 { return a[at] }
            s += a[at]
        }
    }
    s
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for k in 1..5 { xs.push(k) }
    io.println(f"{sum(xs)}")
    io.println(f"{pick(xs.as_slice(), 4usize)}")
    io.println(f"{pick(xs.as_slice(), 2usize)}")
    var g = List[i64].new()
    for k in 0..10 { g.push(k) }
    io.println(f"{grid(g, 2usize, 5usize)}")
    var t: i64 = 0
    for i in 0usize..3usize { for _ in 0usize..2usize { t += xs[checked i] * 5 } }
    io.println(f"{t}")
}
=== a list that got shorter inside the loop | trap
fn main() {
    var xs = List[i64].new()
    for k in 0..4 { xs.push(k) }
    let n = xs.len()
    var s: i64 = 0
    for i in 0usize..n {
        s += xs[checked i]
        let _ = xs.pop()
    }
    BlockingIo.new().println(f"{s}")
}
=== an index that moved on after its test | trap
fn at(xs: List[i64], from: usize) -> i64 {
    var i = from
    if i < xs.len() {
        i += 1usize
        return xs[checked i]
    }
    0
}
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    BlockingIo.new().println(f"{at(xs, 0usize)}")
}
=== a nest whose last row is not there | trap
fn grid(a: List[i64], n: usize, m: usize) -> i64 {
    var s: i64 = 0
    for i in 0usize..n { for j in 0usize..m { s += a[checked i * m + j] } }
    s
}
fn main() {
    var g = List[i64].new()
    for k in 0..9 { g.push(k) }
    BlockingIo.new().println(f"{grid(g, 2usize, 5usize)}")
}
=== sums, fields and passed indices drop checks and keep results | 12,6,30,2,0
type Ring { buf: List[i64], at: usize }
fn next(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { r.at = 0 }
    r.at += 1
    r.buf[checked r.at - 1]
}
fn backwards(xs: List[i64]) -> i64 {
    var i = xs.len()
    var s: i64 = 0
    while i > 0 {
        i -= 1
        s = s * 2 + xs[i]
    }
    s
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for k in 1..4 { xs.push(k * 2) }
    io.println(f"{xs[checked 1] + xs[checked 1 + 1] + xs[0]}")
    var r = Ring(buf: xs.clone(), at: 2)
    io.println(f"{next(&r)}")
    io.println(f"{backwards(xs) - 4}")
    io.println(f"{next(&r)}")
    io.println(f"{xs[7 % xs.len()] - 4}")
}
=== a sum that wraps past its test | trap
fn at(xs: List[i64], i: usize) -> i64 {
    if i + 1 < xs.len() { xs[checked i] } else { 0 }
}
fn main() {
    var xs = List[i64].new()
    for k in 0..4 { xs.push(k) }
    BlockingIo.new().println(f"{at(xs, xs.len() - 5)}")
}
=== a difference below zero | trap
fn at(xs: List[i64], i: usize) -> i64 {
    if i <= xs.len() { xs[checked i - 1] } else { 0 }
}
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    BlockingIo.new().println(f"{at(xs, 0)}")
}
=== a field that a call changed | trap
type Ring { buf: List[i64], at: usize }
fn bump(inout r: Ring) { r.at += 9 }
fn at(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { return 0 }
    bump(&r)
    r.buf[checked r.at]
}
fn main() {
    var r = Ring(buf: List[i64].new(), at: 0)
    r.buf.push(1)
    BlockingIo.new().println(f"{at(&r)}")
}
=== a list that lost the element that was read | trap
fn main() {
    var xs = List[i64].new()
    xs.push(1)
    let i = xs.len() - 1
    var s = xs[i]
    let _ = xs.pop()
    s += xs[checked i]
    BlockingIo.new().println(f"{s}")
}
=== a vector loop from anywhere to anywhere | 0 1 8 15 16 0
fn add(xs: SliceMut[i64], from: usize, to: usize) {
    vector for(width: 4) i in from..to { xs[checked i] += 1 }
}
fn count(from: usize, to: usize) -> i64 {
    var xs = List[i64].filled(16, 0)
    add(xs.as_slice_mut(), from, to)
    var s: i64 = 0
    for i in 0..xs.len() { if i >= from && i < to { s += xs[i] } else { s -= xs[i] } }
    s
}
fn main() {
    let io = BlockingIo.new()
    io.println(f"{count(9, 3)} {count(4, 5)} {count(1, 9)} {count(1, 16)} {count(0, 16)} {count(17, 17)}")
}
=== a vector loop past the end | trap
fn add(xs: SliceMut[i64], to: usize) requires to <= xs.len() {
    vector for(width: 4) i in 0..to { xs[i] += 1 }
}
fn main() {
    var xs = List[i64].filled(7, 0)
    add(xs.as_slice_mut(), checked 8)
    BlockingIo.new().println(f"{xs[0]}")
}
=== a number that has no opposite | trap
fn at(xs: List[i64], t: i64) -> i64 {
    if t >= 0 { return 0 }
    let n = -t
    if n < 1 { xs[checked n.wrapping_to_usize()] } else { 0 }
}
fn main() {
    BlockingIo.new().println(f"{at(List[i64].filled(3, 1), -9223372036854775807 - 1)}")
}
=== a bound that only one way tested | trap
fn at(xs: List[i64], i: usize, c: bool) -> i64 {
    if c { if i >= xs.len() { return 0 } }
    xs[checked i]
}
fn main() {
    let xs = List[i64].new()
    BlockingIo.new().println(f"{at(xs, 0usize, false)}")
}
"##);
}

/// `requires` is a fact in the function and a goal at each call; `checked` marks an index.
#[test]
fn calls_prove_what_functions_require() {
    check_cases(r##"
=== facts in the body, goals at the calls | 3 1,1 1 2,0,3,5
type Grid { w: usize, h: usize, cells: List[i64] }
impl Grid {
    fn at(self, x: usize, y: usize) -> i64
        requires x < self.w && y < self.h && self.cells.len() >= 1 {
        self.cells[checked y * self.w + x]
    }
}
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn two(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { at(xs, i) + at(xs, i + 1) }
fn first[T: Clone](xs: List[T]) -> T requires xs.len() != 0 { xs[0].clone() }
fn main() {
    let io = BlockingIo.new()
    let requires = 5
    let checked: usize = 1
    var xs = List[i64].new()
    for i in 0..5 { xs.push(i) }
    if xs.len() > 2 {
        io.println(f"{two(xs, 1)} {xs[checked]}")
        io.println(f"{xs[checked checked]} {xs[checked..][checked 0]} {xs[checked ..2].len()}")
    }
    if xs.len() > 0 { io.println(f"{first(xs)}") }
    let g = Grid(w: 2, h: 2, cells: move xs)
    if g.w > 1 && g.h > 1 && g.cells.len() > 0 { io.println(f"{g.at(1, 1)}") }
    io.println(f"{requires}")
}
=== in a loop, a closure and a parallel loop | 3,1
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(3, 1)
    var s: i64 = 0
    for i in 0..xs.len() { s += at(xs, i) }
    io.println(f"{s}")
    let get = fn(ys: List[i64], i: usize) { if i < ys.len() { at(ys, i) } else { 0 } }
    par for i in 0..xs.len() { let _ = at(xs, i) }
    io.println(f"{get(xs, 2)}")
}
=== parallel loops know lengths and conditions around them | 12,36,0
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn first(xs: SliceMut[i64]) -> i64 requires xs.len() > 0 { xs[0] }
fn dot(xs: List[i64], ys: List[i64]) -> i64 {
    if ys.len() < xs.len() { return 0 }
    par for i in 0..xs.len() reduce(+: 0) { at(xs, i) * at(ys, i) }
}
fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 1)
    let ys = List[i64].filled(6, 2)
    io.println(f"{dot(xs, ys)}")
    var s: i64 = 0
    for _ in 0..3 { s += dot(xs, ys) }
    io.println(f"{s}")
    io.println(f"{dot(xs, List[i64].new())}")
    var cells = List[i64].filled(5, 7)
    par for (_, slot) in cells.chunks_mut(1) { let _ = first(slot) }
}
=== a parallel loop goes past the end of a list | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(3, 1)
    par for i in 0..xs.len() + 1 { let _ = at(xs, i) }
}
=== a parallel loop starts from one place that knows less | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn all(xs: List[i64], n: usize) {
    if n <= xs.len() { par for i in 0..n { let _ = at(xs, i) } }
    par for i in 0..n { let _ = at(xs, i) }
}
fn main() { all(List[i64].filled(3, 1), 3) }
=== a parallel loop may start below zero | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(3, 1)
    par for i in -2..3 { let _ = at(xs, i.wrapping_to_usize()) }
}
=== a call that may be out of range | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn get(xs: List[i64], i: usize) -> i64 { if i <= xs.len() { at(xs, i) } else { 0 } }
fn main() { let _ = get(List[i64].filled(3, 1), 1) }
=== the list changed before the call | E0046
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn get(inout xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let _ = xs.pop()
    at(xs, i)
}
fn main() {
    var xs = List[i64].filled(3, 1)
    let _ = get(&xs, 1)
}
=== the sum in a condition does not wrap, the one in a call may | E0046
fn less(a: usize, b: usize) requires a + 1 <= b {}
fn test(a: usize, b: usize) { if a + 1 <= b { less(a, b) } }
fn main() { test(1, 2) }
=== the caller has to require it too | E0046
fn half(n: usize) -> usize requires n >= 2 { n / 2 }
fn quarter(n: usize) -> usize requires n >= 3 { half(half(n)) }
fn main() { let _ = quarter(8) }
=== the bytes of a text | 1370
type Line { text: String, at: usize }

fn of_str(s: Str, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn of_string(s: String, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn of_field(l: Line) -> u8 requires l.at < l.text.byte_len() { l.text.as_bytes()[l.at] }
fn part(s: Str, a: usize, b: usize) -> usize requires a <= b && b <= s.byte_len() { s.as_bytes()[a..b].len() }
fn first(s: Str) -> u8 requires s.byte_len() > 0 { of_str(s, 0) }

fn main() {
    let io = BlockingIo.new()
    let s = "hello".to_string()
    var sum = 0u64
    for i in 0..s.byte_len() { sum += of_string(s, i).to_u64() + of_str(s.as_str(), i).to_u64() }
    let l = Line(text: "abc".to_string(), at: 2)
    if l.at < l.text.byte_len() { sum += of_field(l).to_u64() }
    let t = s.as_str()
    if t.byte_len() >= 3 { sum += part(t, 1, 3).to_u64() + first(t).to_u64() }
    sum += of_str(t, checked io.args().len()).to_u64()
    io.println(f"{sum}")
}
=== the bytes of a literal text | 101 104 119
comptime let WORD: Str = "words"
fn of_str(s: Str, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn main() {
    let io = BlockingIo.new()
    let n = io.args().len() - 1
    let (a, b, c) = (of_str("hello", 1), of_str("hello", checked n), of_str(WORD, checked n))
    io.println(f"{a} {b} {c}")
}
=== a literal text that is too short | E0046 & cannot prove `i < s.byte_len()`
fn of_str(s: Str, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn main() { let _ = of_str("abc", 3) }
=== a literal text and a checked index | trap
fn of_str(s: Str, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn main() { let _ = of_str("abc", checked BlockingIo.new().args().len() + 2) }
=== one byte behind a text | E0046
fn beyond(s: Str, i: usize) -> u8 requires i <= s.byte_len() { s.as_bytes()[i] }
fn main() { let _ = beyond("abc", 1) }
=== nothing says that the text is that long | E0046 & cannot prove `n < s.byte_len()`
fn of_string(s: String, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn main() { let _ = of_string("hello".to_string(), 1)
    let s = "hello".to_string()
    let n = BlockingIo.new().args().len()
    let _ = of_string(s, n) }
=== the text changed before the call | E0046
fn of_string(s: String, i: usize) -> u8 requires i < s.byte_len() { s.as_bytes()[i] }
fn get(inout s: String, i: usize) -> u8 {
    if i >= s.byte_len() { return 0 }
    s.clear()
    of_string(s, i)
}
fn main() { var s = "hello".to_string()
    let _ = get(&s, 1) }
=== characters are counted, so that is no length | E0047
fn f(s: Str, i: usize) requires i < s.count_chars() {}
fn main() { f("a", 0) }
=== signed numbers | E0047
fn f(i: i64) requires i > 0 {}
fn main() { f(1) }
=== a product of variables | E0047
fn f(i: usize, j: usize) requires i * j > 0 {}
fn main() { f(1, 1) }
=== one of two conditions | E0047
fn f(i: usize) requires i > 3 || i == 0 {}
fn main() { f(0) }
=== not a condition | E0006
fn f(i: usize) requires i {}
fn main() { f(1) }
=== no one calls `main` | E0047
fn main() requires 1 < 2 {}
=== methods of a trait, also through a type parameter | 3 5 1 9
use std.collections.Deque
trait Get { fn get(self, i: usize) -> i64 }
type A { cells: List[i64] }
impl Get for A { fn get(self, i: usize) -> i64 requires i < self.cells.len() { self.cells[i] } }
impl Index for A {
    type Idx = usize
    type Output = i64
    fn index(self, i: usize) -> i64 requires i < self.cells.len() { self.cells[i] }
}
fn first[T: Get](x: T) -> i64 { x.get(checked 0) }
fn list(a: i64, b: i64, c: i64) -> List[i64] { var xs = List[i64].new()
    xs.push(a)
        xs.push(b)
            xs.push(c)
                xs }
fn main() {
    let a = A(cells: list(3, 4, 5))
    let s = if a.cells.len() > 2 { a[2] } else { 0 }
    var q = Deque[i64].new()
    q.push_back(1)
    let one = q[checked 0]
    q.value_mut(checked 0) = 9
    BlockingIo.new().println(f"{first(a)} {s} {one} {if q.len() > 0 { q[0] } else { 0 }}")
}
=== a method of a trait that nothing proves | E0046
type A { cells: List[i64] }
impl Index for A {
    type Idx = usize
    type Output = i64
    fn index(self, i: usize) -> i64 requires i < self.cells.len() { self.cells[i] }
}
fn at(a: A, i: usize) -> i64 { a[i] }
fn main() { let _ = at(A(cells: List[i64].filled(3, 1)), 1) }
=== std would call it too | E0047
type A { n: i64 }
impl Eq for A { fn eq(self, rhs: A) -> bool requires 1 < 2 { true } }
fn main() {}
=== `checked` on an argument | 7 2,7 1 5,8 2 9,1
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn checked(n: i64) -> i64 { n + 1 }
fn list(a: i64, b: i64, c: i64) -> List[i64] { var xs = List[i64].new()
    xs.push(a)
        xs.push(b)
            xs.push(c)
                xs }
fn change(inout xs: List[i64], i: usize) {
    xs.set(checked i, 7)
    xs.swap(i, checked i + 1)
    xs.insert(checked i, 8)
    let _ = xs.remove(checked i + 2)
}
fn main() {
    let io = BlockingIo.new()
    var xs = list(2, 2, 5)
    xs.set(checked 0, 7)
    io.println(f"{at(xs, checked 0)} {at(xs, checked 1)}")
    xs = list(1, 7, 5)
    io.println(f"{xs[checked 1]} {xs[checked 0]} {at(xs, checked 2)}")
    xs = list(8, 1, 2)
    change(&xs, 1)
    io.println(f"{xs[checked 1]} {xs[checked 2]} {checked(8)}")
    io.println(f"{xs.swap_remove(checked 2) - 1}")
}
=== `checked` before a call keeps the check | trap
fn at(xs: List[i64], i: usize) -> i64 requires i < xs.len() { xs[i] }
fn main() {
    let xs = List[i64].filled(1, 1)
    BlockingIo.new().println(f"{at(xs, checked BlockingIo.new().args().len() + 1)}")
}
=== std checks what it requires, here a removal | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    let _ = xs.remove(checked BlockingIo.new().args().len() + 1)
}
=== an insertion past the end | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    xs.insert(checked BlockingIo.new().args().len() + 2, 1)
}
=== a swap whose second index is too large | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    xs.swap(0, checked BlockingIo.new().args().len() + 1)
}
=== an element of `Bytes` | trap
fn main() {
    let b = Bytes.new()
    BlockingIo.new().println(f"{b[checked BlockingIo.new().args().len()]}")
}
=== an element of a `@soa` list | trap
@soa type P { x: f64, y: f64 }
fn main() {
    var ps = List[P].new()
    ps.push(P(x: 1.0, y: 1.0))
    ps.set(checked BlockingIo.new().args().len() + 1, P(x: 1.0, y: 1.0))
}
=== a loop over a part of a `@soa` list that is too long | trap
@soa type P { x: f64, y: f64 }
fn sum(ps: List[P], n: usize) -> f64 {
    var s = 0.0
    for i in 0..n { s += ps[checked i].x }
    s
}
fn main() {
    var ps = List[P].new()
    ps.push(P(x: 1.0, y: 1.0))
    BlockingIo.new().println(f"{sum(ps, BlockingIo.new().args().len() + 200)}")
}
=== two parts of a slice | trap
fn main() {
    var xs = List[i64].filled(1, 1)
    let (a, b) = xs.as_slice_mut().split_at_mut(checked BlockingIo.new().args().len() + 2)
}
=== `checked` on an argument that nothing is required of | E0047
fn main() {
    let xs = List[i64].filled(3, 1)
    let _ = xs.get(checked 1)
}
=== `checked` on a condition with arithmetic | 3 5
fn next(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i + 1] }
fn part(xs: List[i64], a: usize, n: usize) -> i64 requires a + 2 * n <= xs.len() && n > 0 { xs[a + n] + n.wrapping_to_i64() }
fn main() {
    var xs = List[i64].filled(3, 3)
    let n = BlockingIo.new().args().len()
    BlockingIo.new().println(f"{next(xs, checked n)} {part(xs, checked n, checked n) + 1}")
}
=== `checked` on a condition with arithmetic that is wrong by one | trap
fn next(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i + 1] }
fn main() { BlockingIo.new().println(f"{next(List[i64].filled(2, 1), checked BlockingIo.new().args().len())}") }
=== `checked` on a condition whose sum does not fit in 64 bits | trap
fn next(xs: List[i64], i: usize) -> i64 requires i + 1 < xs.len() { xs[i] }
fn main() { BlockingIo.new().println(f"{next(List[i64].filled(2, 1), checked 0usize - BlockingIo.new().args().len())}") }
=== a function value hides it | E0047
fn f(i: usize) requires i > 0 {}
fn main() { let g = f }
=== `checked` on a map | E0022
fn main() {
    var m = Map[usize, i64].new()
    let _ = m.insert(1, 2)
    let _ = m[checked 1]
}
=== `checked` on `Simd` loads and stores | 10,6,3 7
use std.sync.AtomicI64
use std.sync.Ordering
type Table { value: i64 }
impl Table {
    fn load(self, a: i64, b: i64) -> i64 { self.value + a + b }
    fn store(inout self, a: i64, b: i64) { self.value = a + b }
}
fn sum[T: SimdElem](xs: List[T], i: usize) -> T { Simd[T, 4].load(xs, checked (i + 1) - 1).sum() }
fn main() {
    let io = BlockingIo.new()
    let checked: usize = 1
    var xs = List[f64].new()
    for i in 0..8 { xs.push(i.to_f64()) }
    assert(checked + 4 <= xs.len())
    io.println(f"{Simd[f64, 4].load(xs, checked).sum()}")
    let at = fn(i: usize) { sum(xs, i) }
    let v = Simd[f64, 4].splat(at(checked - 1))
    v.store(&xs, checked checked + 1,)
    io.println(f"{xs[checked 5]}")
    var t = Table(value: 0)
    t.store(1, 2)
    let ordered = AtomicI64.new(0)
    ordered.store(7, Ordering.Relaxed)
    io.println(f"{t.value} {ordered.load(Ordering.Relaxed)}")
}
=== `checked` on a load that goes past the end | trap
fn main() {
    let xs = List[f64].filled(6, 1.0)
    let v = Simd[f64, 4].load(xs, checked BlockingIo.new().args().len() + 2)
    BlockingIo.new().println(f"{v.sum()}")
}
=== `checked` on a store with an index that wraps | trap
fn main() {
    var xs = List[f64].filled(6, 1.0)
    let far = 18446744073709551615usize - BlockingIo.new().args().len()
    Simd[f64, 4].splat(0.0).store(&xs, checked far)
}
=== `checked` on another method called `load` | E0047
type Table { value: i64 }
impl Table { fn load(self, a: i64, b: i64) -> i64 { self.value + a + b } }
fn main() { let _ = Table(value: 0).load(1, checked 2) }
=== `checked` on an atomic store | E0047
use std.sync.AtomicI64
use std.sync.Ordering
fn main() { AtomicI64.new(0).store(1, checked Ordering.Relaxed) }
=== `checked` on a load without a check | E0047
fn main() {
    let xs = List[f64].filled(6, 1.0)
    let _ = unsafe { Simd[f64, 4].load_unchecked(xs, checked 0) }
}
=== `checked` keeps the check | trap
fn main() {
    let xs = List[i64].new()
    BlockingIo.new().println(f"{xs[checked 0]}")
}
"##);
}

/// Facts about multiples, about lengths of moved, new, sliced and growing lists, and about ranges.
#[test]
fn lengths_and_multiples_are_followed() {
    check_cases(r##"
=== everything in bounds | 14 25 5 43 3,6 7 2,5 8 9 2
type Grid { n: usize, cells: List[i64] }
type Two { a: Grid, k: usize }
fn quads(xs: Slice[i64]) -> i64 {
    var s: i64 = 0
    for i in 0..xs.len() / 4 { s += xs[4 * i] + xs[4 * i + 3] }
    s
}
fn shifts(xs: Slice[i64]) -> i64 {
    var s: i64 = 0
    for i in 0..xs.len() >> 1 { s += xs[(i << 1) + 1] }
    s
}
fn filled(n: usize) -> i64 {
    let xs = List[i64].filled(n, 1)
    var s: i64 = 0
    for i in 0..n { s += xs[i] }
    s
}
fn literal(move xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let g = Grid(n: i, cells: move xs)
    let t = Two(a: move g, k: 1)
    t.a.cells[t.a.n]
}
fn sliced(xs: List[i64], a: usize) -> i64 {
    if a >= xs.len() { return 0 }
    let ys = xs[a..]
    var s = ys[0]
    for i in 0..ys.len() { s += xs[a + i] }
    s
}
fn view(xs: List[i64], n: usize) -> i64 {
    if n > xs.len() { return 0 }
    let ys = xs[..n]
    var s: i64 = 0
    for i in 0..n { s += ys[i] }
    s
}
fn smaller(xs: Slice[i64], n: usize) -> i64 {
    let end = if n < xs.len() { n } else { xs.len() }
    var s: i64 = 0
    for i in 0..end { s += xs[i] }
    s
}
fn pushed(inout xs: List[i64]) -> i64 {
    let at = xs.len()
    xs.push(3)
    xs.push(4)
    xs[at] + xs[at + 1]
}
fn vecs(xs: Slice[f64]) -> f64 {
    var i: usize = 0
    var s = Simd[f64, 4].splat(0.0)
    while i + 4 <= xs.len() {
        s = s + Simd[f64, 4].load(xs, i)
        i += 4
    }
    s.sum()
}
fn grow(n: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..n { xs.push(1) }
    var s: i64 = 0
    for i in 0..n { s += xs[i] }
    s
}
fn rest(xs: Slice[i64]) -> i64 {
    var ys = xs[checked 1..]
    ys = ys[checked 1..]
    ys[checked ys.len() - 1]
}
fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].new()
    for i in 0..10 { xs.push(i) }
    io.println(f"{quads(xs.as_slice())} {shifts(xs.as_slice())} {filled(5)} {sliced(xs, 4)} {view(xs, 3)}")
    let last = rest(xs.as_slice())
    io.println(f"{smaller(xs.as_slice(), 4)} {pushed(&xs)} {literal(move xs, 2)}")
    io.println(f"{grow(5)} {vecs(List[f64].filled(9, 1.0).as_slice())} {last} {literal(List[i64].filled(3, 2), 2)}")
}
=== a multiple that wraps | trap
fn at(xs: Slice[i64], i: usize) -> i64 {
    if i * 4 < xs.len() { xs[checked i] } else { 0 }
}
fn main() {
    let xs = List[i64].filled(3, 1)
    BlockingIo.new().println(f"{at(xs.as_slice(), 1usize << 62)}")
}
=== one more than the multiple | trap
fn main() {
    let xs = List[i64].filled(6, 1)
    var s: i64 = 0
    for i in 0..xs.len() / 4 + 1 { s += xs[checked 4 * i + 2] }
    BlockingIo.new().println(f"{s}")
}
=== a slice got shorter | trap
fn at(xs: Slice[i64], i: usize) -> i64 {
    var ys = xs
    if i >= ys.len() { return 0 }
    ys = ys[1..]
    ys[checked i]
}
fn main() { BlockingIo.new().println(f"{at(List[i64].filled(3, 1).as_slice(), 2)}") }
=== a list was cleared through a field | trap
type A { xs: List[i64], n: usize }
fn main() {
    var a = A(xs: List[i64].filled(3, 1), n: 2)
    a.xs.clear()
    a.xs.push(1)
    BlockingIo.new().println(f"{a.xs[checked a.n]}")
}
=== only one way has the smaller one | trap
fn main() {
    let xs = List[i64].filled(3, 1)
    let n: usize = 5
    let end = if n > xs.len() { n } else { xs.len() }
    var s: i64 = 0
    for i in 0..end { s += xs[checked i] }
    BlockingIo.new().println(f"{s}")
}
=== a list that does not grow every time | trap
fn main() {
    var xs = List[i64].new()
    let n: usize = 5
    for i in 0..n { if i != 3 { xs.push(1) } }
    BlockingIo.new().println(f"{xs[checked n - 1]}")
}
=== a range that ends before it starts | trap
fn cut(xs: Slice[i64], a: usize, b: usize) -> usize {
    if a > xs.len() || b > xs.len() { return 0 }
    xs[checked a..b].len()
}
fn main() { BlockingIo.new().println(f"{cut(List[i64].filled(3, 1).as_slice(), 2, 1)}") }
=== a vector over the end | trap
fn main() {
    let xs = List[f64].filled(7, 1.0)
    var i: usize = 0
    var s = Simd[f64, 4].splat(0.0)
    while i + 3 <= xs.len() {
        s = s + Simd[f64, 4].load(xs.as_slice(), checked i)
        i += 4
    }
    BlockingIo.new().println(f"{s.sum()}")
}
"##);
}

#[test]
fn proofs_about_products_and_bits_hold_when_the_program_runs() {
    check_cases(r##"
=== two indices meet, in arrays of an even and an odd length | [3, 2, 1, 0, 4] [4, 3, 2, 1, 0] [2, 1, 0]
fn turn(inout a: Array[i64, 5], k: usize) requires k < 5usize {
    var lo: usize = 0
    var hi: usize = k
    while lo < hi {
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        lo += 1
        hi -= 1
    }
}
fn turn3(inout a: Array[i64, 3], k: usize) requires k < 3usize {
    var lo: usize = 0
    var hi: usize = k
    while lo < hi {
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        lo += 1
        hi -= 1
    }
}
fn main() {
    var a: Array[i64, 5] = [0, 1, 2, 3, 4]
    turn(&a, 3)
    var b: Array[i64, 5] = [0, 1, 2, 3, 4]
    turn(&b, 4)
    var c: Array[i64, 3] = [0, 1, 2]
    turn3(&c, 2)
    let io = BlockingIo.new()
    io.println(f"[{a[0]}, {a[1]}, {a[2]}, {a[3]}, {a[4]}] [{b[0]}, {b[1]}, {b[2]}, {b[3]}, {b[4]}] [{c[0]}, {c[1]}, {c[2]}]")
}
=== a product that wraps | trap
fn main() {
    let n: usize = BlockingIo.new().args().len() * 4294967296
    let xs = List[i64].filled(n * n + 1, 7)
    var s: i64 = 0
    for i in 1..3 { s += xs[checked i * n + 1] }
    BlockingIo.new().println(f"{s}")
}
=== a grid that is one short | trap
fn main() {
    let n = BlockingIo.new().args().len() + 3
    var xs = List[i64].new()
    for i in 0..n {
        for j in 0..n { if i + j != 6 { xs.push(1) } }
    }
    var s: i64 = 0
    for i in 0..n { for j in 0..n { s += xs[checked i * n + j] } }
    BlockingIo.new().println(f"{s}")
}
=== the factor changes after the lists are filled | trap
fn main() {
    var n = BlockingIo.new().args().len() + 3
    var xs = List[i64].new()
    for i in 0..n { for j in 0..n { xs.push(1) } }
    n += 1
    var s: i64 = 0
    for i in 0..n { for j in 0..n { s += xs[checked i * n + j] } }
    BlockingIo.new().println(f"{s}")
}
=== the largest number of the upper bits | 9
fn main() {
    var t: Array[i64, 256] = Array.filled(0)
    t[255] = 9
    let k: u64 = 0u64 - BlockingIo.new().args().len().to_u64()
    BlockingIo.new().println(f"{t[k.shr(56u64).to_usize()]}")
}
=== a call that makes the list shorter | trap
fn less(inout xs: List[i64]) { let _ = xs.pop() }
fn same(inout xs: List[i64]) { xs[checked 0] = 5
    less(&xs) }
fn main() {
    let n = BlockingIo.new().args().len() + 3
    var xs = List[i64].filled(n, 1)
    same(&xs)
    var s: i64 = 0
    for i in 0..n { s += xs[checked i] }
    BlockingIo.new().println(f"{s}")
}
=== a call that swaps in another list | trap
type Two { a: List[i64], b: List[i64] }
fn same(inout t: Two) { t.a = List[i64].filled(1, 5) }
fn main() {
    let n = BlockingIo.new().args().len() + 3
    var t = Two(a: List[i64].filled(n, 1), b: List[i64].new())
    same(&t)
    var s: i64 = 0
    for i in 0..n { s += t.a[checked i] }
    BlockingIo.new().println(f"{s}")
}
=== a deque that lost one | trap
use std.collections.Deque
fn main() {
    let n = BlockingIo.new().args().len() + 3
    var q = Deque[i64].new()
    for _ in 0..n { q.push_back(1) }
    let _ = q.pop_front()
    BlockingIo.new().println(f"{q[checked n - 1]}")
}
"##);
}

/// An access to nothing, `()`, checks its index too.
#[test]
fn an_index_of_nothing_is_checked() {
    check_cases(
        r##"
=== soa read | trap
@soa
@derive(Copy)
type P { u: (), v: i64 }
fn main() {
    var xs = List[P].new()
    xs.push(P(u: (), v: 5))
    let i = xs.len() + 100000usize
    let p = xs[checked i]
    BlockingIo.new().println(f"{p.v}")
}
=== soa write | trap
@soa
type P { u: (), v: i64 }
fn main() {
    var xs = List[P].new()
    xs.push(P(u: (), v: 5))
    let i = xs.len() + 3usize
    xs[checked i] = P(u: (), v: 77)
    BlockingIo.new().println(f"wrote past the end, len {xs.len()}")
}
=== soa of nothing read | trap
@soa
@derive(Copy)
type U { u: (), w: () }
fn main() {
    var xs = List[U].new()
    xs.push(U(u: (), w: ()))
    let i = xs.len() + 3usize
    let p = xs[checked i]
    BlockingIo.new().println("went on")
}
=== soa of nothing write | trap
@soa
type U { u: (), w: () }
fn main() {
    var xs = List[U].new()
    xs.push(U(u: (), w: ()))
    let i = xs.len() + 3usize
    xs[checked i] = U(u: (), w: ())
    BlockingIo.new().println("went on")
}
=== struct of nothing | trap
@derive(Copy)
type U { u: (), w: () }
fn main() {
    var xs = List[U].new()
    xs.push(U(u: (), w: ()))
    let i = xs.len() + 3usize
    let p = xs[checked i]
    BlockingIo.new().println("went on")
}
=== list of nothing | trap
fn main() {
    let xs = List[()].new()
    let u = xs[checked 5usize]
    BlockingIo.new().println("went on after an index out of bounds")
}
=== nothing in a tuple | trap
fn main() {
    var xs = List[()].new()
    xs.push(())
    let i = xs.len() + 3usize
    let p = (xs[checked i], 1)
    BlockingIo.new().println("went on")
}
=== nothing in an array | trap
fn main() {
    var xs = List[()].new()
    xs.push(())
    let i = xs.len() + 3usize
    let p = [xs[checked i]]
    BlockingIo.new().println("went on")
}
=== nothing written | trap
fn main() {
    var xs = List[()].new()
    xs.push(())
    let i = xs.len() + 3usize
    xs[checked i] = ()
    BlockingIo.new().println("went on")
}
=== in bounds | 5 1
@soa
@derive(Copy)
type P { u: (), v: i64 }
fn main() {
    var xs = List[P].new()
    xs.push(P(u: (), v: 4))
    xs[checked 0usize] = P(u: (), v: 5)
    let p = xs[checked 0usize]
    var ys = List[()].new()
    ys.push(())
    ys[checked 0usize] = ()
    let u = ys[checked 0usize]
    BlockingIo.new().println(f"{p.v} {ys.len()}")
}
"##);
}

/// Two numbers that meet have few rounds only if each takes its step once in a round.
#[test]
fn numbers_that_step_in_an_inner_loop() {
    check_cases(
        r##"
=== low | 15
fn f(a: Array[i64, 8], step: i64) -> i64 {
    var i = 0usize
    var j = 7usize
    var s = 0
    while i < j {
        assert(j > 0usize)
        s += a[j]
        var k = 0
        loop {
            i += 1usize
            k += 1
            if k >= step { break }
        }
        j -= 1usize
    }
    s
}
fn main() {
    let a: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    BlockingIo.new().println(f"{f(a, 5)}")
}
=== low, with high first | 3
fn f(inout a: Array[i64, 8], n: i64) -> i64 {
    var lo = 0usize
    var hi = 7usize
    var swaps = 0
    while lo < hi {
        assert(hi > 0usize)
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        swaps += 1
        hi -= 1usize
        loop {
            lo += 1usize
            if lo % 2usize == 0usize { break }
        }
    }
    swaps
}
fn main() {
    var a: Array[i64, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    BlockingIo.new().println(f"{f(&a, 1)}")
}
"##);
}

/// A division by zero stops the program, also where the compiler could use that it is undefined in
/// LLVM. The least number divided by -1 wraps, as all other operators do.
#[test]
fn integer_division_is_defined() {
    check_cases(
        r##"
=== by zero | trap after start
fn f(xs: Slice[i64], n: i64) -> i64 { var s = 0
    for i in 0usize..xs.len() { s += xs[i] / checked n }
    s }
fn main() { let io = BlockingIo.new()
    io.println("start")
    let xs = List[i64].filled(3usize, 1)
    let z = io.args().len().wrapping_to_i64() - 1
    io.println(f"{f(xs[..], z)}") }
=== remainder that is not used | trap after start
fn main() {
    let io = BlockingIo.new()
    io.println("start")
    let z = io.args().len() - 1usize
    let r = 7usize % checked z
    io.println("no")
}
=== compound | trap after start
fn main() { let io = BlockingIo.new()
    io.println("start")
    let z = io.args().len().wrapping_to_i32() - 1i32
    var a = 9i32
    a /= checked z
    var b = 9i32
    b %= checked z
    io.println(f"{a} {b}") }
=== index into an empty list | trap after start
fn pick(xs: Slice[i64], i: usize) -> i64 { xs[i % checked xs.len()] }
fn main() { let io = BlockingIo.new()
    io.println("start")
    let xs = List[i64].new()
    io.println(f"{pick(xs[..], io.args().len() + 4usize)}") }
=== least number | -9223372036854775808 0
fn main() { let io = BlockingIo.new()
    let m = 0 - io.args().len().wrapping_to_i64()
    let big = (0 - 9223372036854775807) + m
    let q = big / checked m
    let r = big % m
    io.println(f"{q} {r}") }
=== least number, small types | -128 0 -2147483648 0
fn main() {
    let io = BlockingIo.new()
    let m = 0 - io.args().len().wrapping_to_i64()
    let (a, b) = (0i8 - 127i8 - 1i8, 0i32 - 2147483647i32 - 1i32)
    io.println(f"{a / checked m.wrapping_to_i8()} {a % checked m.wrapping_to_i8()} {b / checked m.wrapping_to_i32()} {b % checked m.wrapping_to_i32()}")
}
=== vector for | trap after -2147483648 -2147483648
fn f(inout out: List[i32], a: List[i32], b: List[i32]) requires a.len() == out.len() && b.len() == out.len() {
    vector for i in 0usize..out.len() { out[i] = a[i] / checked b[i] + a[i] % checked b[i] }
}
fn main() {
    let io = BlockingIo.new()
    let a = List[i32].filled(37usize, 0i32 - 2147483647i32 - 1i32)
    var b = List[i32].filled(37usize, 0i32 - 1i32)
    var o = List[i32].filled(37usize, 0i32)
    assert(a.len() == o.len() && b.len() == o.len())
    f(&o, a, b)
    io.println(f"{o[checked 0usize]} {o[checked 36usize]}")
    b[checked 9usize] = 0i32
    assert(a.len() == o.len() && b.len() == o.len())
    f(&o, a, b)
    io.println("no")
}
"##);
}

/// What `check --unproven` says about divisions: these are the ones with a check. A `checked` keeps it.
#[test]
fn a_proven_divisor_has_no_check() {
    let src = r##"fn plain(a: usize, n: usize) -> usize { a / checked n }
fn branch(a: usize, n: usize) -> usize { if n != 0usize { a / n } else { 0usize } }
fn known(a: i64, n: i64) -> i64 {
    assert(n > 0)
    a % n
}
fn twice(a: usize, n: usize) -> usize { a / checked n + a % n }
fn list(xs: List[i64], i: usize) -> i64 { if xs.is_empty() { 0 } else { xs[i % xs.len()] } }
fn number(a: i64) -> i64 { a / 7 }
fn small(a: i32, n: i32) -> i32 { a / checked n }
fn main() {
    var xs = List[i64].filled(3usize, 1)
    xs[checked 2usize] = 3
    let s = plain(9usize, 2usize) + branch(9usize, 2usize) + twice(9usize, 2usize)
    BlockingIo.new().println(f"{s} {known(9, 2)} {list(xs, 5usize)} {number(9)} {small(9i32, 2i32)}")
}
"##;
    let dir = std::env::temp_dir().join(format!("pado_divisors_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(args).output().expect("run pado");
        assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let list = run(&["check", "--unproven", "t.pa"]);
    let output = run(&["run", "t.pa"]);
    let _ = std::fs::remove_dir_all(&dir);
    // The second division of `twice` is after the check of the first one.
    assert_eq!(list.trim(), "runtime checks left: 0, and 3 with `checked`");
    assert_eq!(output.trim(), "13 1 3 1 4");
}

/// `n != 0` is enough for a divisor of every type up to 64 bits, and `checked` keeps the check.
#[test]
fn a_divisor_is_proven_or_checked() {
    check_cases(r##"
=== proven | -3 3 -4 -6 9 -3,4 -4 0,-1 -1 -1 0,4 0,1024819115206086200
fn q64(a: i64, n: i64) -> i64 requires n != 0 { a / n }
fn q32(a: u32, n: u32) -> u32 requires n != 0 { a % n }
fn q8(a: i8, n: i8) -> i8 requires 0 != n { a / n }

fn gcd(a: i64, b: i64) -> i64 {
    var x = a
    var y = b
    while y != 0 {
        let t = x % y
        x = y
        y = t
    }
    x
}

fn fixed(a: i32, d: i32) -> i32 {
    var by = d
    if by == 0 { by = 1 }
    a / by
}

fn early(a: u8, d: u8) -> u8 {
    if d == 0 { return 0 }
    a / d
}

fn cast(a: i64, d: i32) -> i64 {
    if d == 0 { return 0 }
    a / d.to_i64()
}

fn compound(a: i64, d: i64) -> i64 {
    var x = a
    assert(d != 0)
    x /= d
    x %= d
    x
}

fn vectored(inout xs: List[i64], d: i64) {
    if d == 0 { return }
    vector for i in 0..xs.len() {
        xs[i] = xs[i] / d
    }
}

fn vector_checked(inout xs: List[i64], d: i64) {
    vector for i in 0..xs.len() {
        xs[i] /= checked d
    }
}

fn index8(xs: List[i64], i: u8) -> i64 {
    if i.to_usize() < xs.len() { xs[i.to_usize()] } else { 0 }
}

fn index32(xs: List[i64], i: i32) -> i64 {
    if i >= 0 && i.wrapping_to_usize() < xs.len() { xs[i.wrapping_to_usize()] } else { 0 }
}

fn main() {
    BlockingIo.new().println(f"{q64(7, -2)} {q32(7, 4)} {q8(-9, 2)} {gcd(48, -18)} {fixed(9, 0)} {fixed(9, -3)}")
    BlockingIo.new().println(f"{early(9, 2)} {cast(9, -2)} {compound(29, 5)}")
    var xs = List[i64].filled(9, 12)
    vectored(&xs, -5)
    vector_checked(&xs, 2)
    BlockingIo.new().println(f"{xs[checked 0]} {xs[checked 8]} {index8(xs, 3)} {index32(xs, -1)}")
    let checked: i64 = 3
    let z = 12 / checked
    BlockingIo.new().println(f"{z} {12 % checked}")
    var big: i64 = -9223372036854775807
    big -= 1
    let n = 0 - xs.len().wrapping_to_i64()
    BlockingIo.new().println(f"{big / checked n}")
}
=== nothing known | E0048
fn f(a: i64, n: i64) -> i64 { a / n }
fn main() { let _ = f(1, 2) }
=== may be zero | E0048
fn f(a: i64, n: i64) -> i64 { if n >= -3 { a % n } else { 0 } }
fn main() { let _ = f(1, 2) }
=== a sum that may wrap | E0048
fn f(a: i32, n: i32) -> i32 { if n >= 0i32 { a / (n + 1i32) } else { 0i32 } }
fn main() { let _ = f(1i32, 2i32) }
=== a sum that may wrap, u8 | E0048
fn f(a: u8, n: u8) -> u8 { a / (n + 1u8) }
fn main() { let _ = f(1u8, 2u8) }
=== a cast that cuts bits off | E0048
fn f(a: u8, n: i64) -> u8 { if n != 0 { a / n.wrapping_to_u8() } else { 0u8 } }
fn main() { let _ = f(1u8, 256) }
=== changed after the check | E0048
fn f(a: i64, n: i64) -> i64 { var d = n
    if d != 0 { d -= 1
        return a / d }
    0 }
fn main() { let _ = f(1, 2) }
=== compound | E0048
fn f(a: u32, n: u32) -> u32 { var x = a
    x /= n
    x }
fn main() { let _ = f(1u32, 2u32) }
=== vector for | E0048
fn f(inout xs: List[i64], n: i64) { vector for i in 0..xs.len() { xs[i] = xs[i] % n } }
fn main() { }
=== vector for over a fixed number | E0048
fn f(inout xs: Array[i64, 8], n: i64) { vector for i in 0..8 { xs[i] = xs[i] % n } }
fn main() { }
=== vector for with a condition | ok
fn f(inout xs: Array[i64, 8], n: i64) { vector for i in 0..8 { let e = xs[i]
    var q = 0
    if e != 0 { q = n / e }
    xs[i] = q } }
fn main() { BlockingIo.new().println("ok") }
=== a call that does not show it | E0046
fn f(a: i32, n: i32) -> i32 requires n != 0 { a / n }
fn main() { let _ = f(1i32, BlockingIo.new().args().len().wrapping_to_i32()) }
=== a checked call | trap
fn f(a: i32, n: i32) -> i32 requires n != 0 { a / n }
fn main() { let _ = f(1i32, checked BlockingIo.new().args().len().wrapping_to_i32() - 1i32) }
=== checked for floats | E0047
fn main() { let x = BlockingIo.new().args().len().to_f64()
    let _ = 1.0 / checked x }
=== checked for floats, compound | E0047
fn main() { var x = BlockingIo.new().args().len().to_f64()
    x /= checked x }
"##);
}

/// The start of a block can get more facts than it had when the next one was looked at, and more facts can say less at its end. The check of
/// proofs said for each of these that the compiler is wrong.
#[test]
fn more_facts_at_the_start_of_a_block() {
    check_cases(
        r##"
=== more facts than are put together |  227
fn f(io: Io, token: List[u8], given: Array[usize, 4], last: bool) -> usize {
    if !token.is_empty() {
        var at = 0usize
        while at + 9 <= token.len() && token[checked at] == 22 {
            let end = at + 5 + token[checked at + 4].to_usize()
            at += 5
            while at + 4 <= end {
                io.print(f" {token[checked at]}")
                at += 4 + token[checked at + 1].to_usize()
            }
        }
    }
    if last { given[2] } else { 0 }
}
fn main() {
    let io = BlockingIo.new()
    let n = f(io, List[u8].filled(20, 22), [0, 0, 7, 0], true)
    io.println(f"{n}")
}
=== in a loop that never runs | 7
fn f(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    while j < a.len() {
        i += 2 + a[checked i + 0].to_usize()
        if i + 4 <= i {
            while i + 2 <= j {
                j += 1 + a[checked j + 0].to_usize()
                i += 6 + a[checked i + 0].to_usize()
            }
        }
    }
    if last { c[2] + s } else { 0 }
}
fn main() {
    let io = BlockingIo.new()
    let n = f(io, List[u8].new(), List[u8].new(), [0, 0, 7, 0], true)
    io.println(f"{n}")
}
=== behind a loop that never runs | 7
fn f(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    while i + 5 <= i {
        if j < i {
            io.print(f"{a[checked i]}")
            i += 3
        }
        i += 2
    }
    while i + 1 <= a.len() {
    }
    if last { c[2] + s } else { 0 }
}
fn main() {
    let io = BlockingIo.new()
    let n = f(io, List[u8].new(), List[u8].new(), [0, 0, 7, 0], true)
    io.println(f"{n}")
}
=== a sum that is known not to wrap | 7
fn f(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    i += 1 + a[checked i + 2].to_usize()
    while i < a.len() {
        let x0 = j + 7
        if i + 2 <= a.len() && a[checked x0] == 4 {
            while i + 2 <= i {
                let x1 = x0 + 2 + a[checked i].to_usize()
                i += 5
            }
            while i < a.len() && a[checked x0] == 26 {
                j += 3
            }
        }
    }
    if last { c[2] + s } else { 0 }
}
fn main() {
    let io = BlockingIo.new()
    let n = f(io, List[u8].filled(3, 9), List[u8].new(), [0, 0, 7, 0], true)
    io.println(f"{n}")
}
=== what was known before | 8
fn f(io: Io, a: List[u8], b: List[u8], c: Array[usize, 4], last: bool) -> usize {
    var s = 0usize
    var i = 0usize
    var j = 1usize
    while j < i && a[checked i] == 18 {
        let x0 = j * 2
        j += 1 + a[checked x0 + 0].to_usize()
        if x0 + 5 <= a.len() && a[checked i] == 7 {
            j += 4 + a[checked j + 1].to_usize()
            i += 3 + a[checked x0 + 2].to_usize()
        }
    }
    while j + 4 <= a.len() && a[checked i] == 37 {
    }
    if last { c[2] + s + i + j } else { 0 }
}
fn main() {
    let io = BlockingIo.new()
    let n = f(io, List[u8].new(), List[u8].new(), [0, 0, 7, 0], true)
    io.println(f"{n}")
}
"##,
    );
}
