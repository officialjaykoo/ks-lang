fn a(f: extern "D" fn(i64) -> i64) {}
fn b(f: extern fn(i64) -> i64) {}
fn c[T: Iter, T.Item](x: T) {}
fn d[T: Iter, T.Item 1](x: T) {}
fn e(x: Box[fn() + Foo]) {}
fn g(x: *) {}
fn h(x: Array[i64, N *]) {}
fn i(x: Array[i64, N * 2]) -> let {}
fn j(x: a.b.c) {}
fn k(x: (i64, i64) y: i64) {}
fn l(x: [i64]) {}
fn m(x: List<List<i64>>) {}
fn n(x: fn(i64)) -> fn() -> {}
trait T { type A type B }
impl X for Y { type A = i64 type B = i64 }
fn o(x: i64) requires {}
fn p(x: i64) requires x > 1, {}
