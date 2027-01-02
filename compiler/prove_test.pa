// Tests of `prove/`.

use prove.terms.Fact
use prove.terms.LEN
use prove.terms.NOTHING
use prove.terms.Number
use prove.terms.Terms
use prove.terms.VALUE
use prove.terms.just

@test
fn sums_are_there_once_and_in_order() {
    var t = Terms.new()
    let (far, near) = (t.step(t.step(0, 1), 7), t.step(0, 2))
    let a = t.term(VALUE, 9, 0)
    let b = t.term(LEN, 3, far)
    let c = t.term(LEN, 3, near)
    let d = t.term(LEN, 3, 0)
    assert(t.compare_terms(a, b) < 0 && t.compare_terms(b, c) < 0 && t.compare_terms(d, b) < 0 && t.compare_terms(c, b) > 0)
    let one = t.at_most(just(a), just(d), -1)
    let two = t.at_most(just(a), Number(term: d, value: -1), 0)
    assert(one.sum == two.sum && one.max == -1 && two.max == -1 && t.is_simple(one.sum) && !t.is_low(one.sum))
    let back = t.opposite(one)
    assert(back.max == 0 && t.factor(back.sum, d) == 1 && t.factor(back.sum, b) == 0)
    assert(t.plus(one, 1, Fact(sum: back.sum, max: 0)).sum == NOTHING)
    assert(t.moved(far, t.step(0, 1), near) == t.step(near, 7))
    for i in 0..1000u32 {
        let term = t.term(VALUE, i, 0)
        let _ = t.bound(term, 3, 0)
    }
    assert(t.at_most(just(a), just(d), 5).sum == one.sum)
    t.clear()
    assert(t.count() == 0)
}
