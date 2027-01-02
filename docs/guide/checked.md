# `checked`

A check at run time instead of a proof: when it is right, what it costs.

`checked` stops the program if the check fails: `xs[checked i]`, `xs[checked a..b]`, `a / checked b`, `a % checked b`, `f(xs, checked i)` for a `requires`, `Simd[f64, 4].load(xs, checked i)`.

**Right:** the number comes from data and a wrong one is a bug or bad input that should stop the program. That is an index read from a file, one stored in another list, or a position from `find`. If bad input should be reported instead, use `if` or `get`.

**Wrong:** to silence E0046 where the index is made by the program. A proof finds a wrong bound when you compile; `checked` finds it when the program stops. Ways to prove it: [proofs](proofs.md).

**What it costs:** in a loop that counts, `xs[checked i]` is mostly free, because the compiler checks the whole range once before the loop. It runs in every step if the index is data (about 10% in a loop of only such reads), jumps around, or depends on what the loop computes. There, cut the slice once or mask the index if that is possible.

```pado
// The indices are data: `checked`. The bins are not: a proof.
fn gather(values: Slice[i64], order: Slice[usize]) -> i64 {
    var sum = 0
    for i in order {
        sum = sum * 10 + values[checked i]
    }
    sum
}

fn last_digits(values: Slice[u64]) -> Array[i64, 10] {
    var bins: Array[i64, 10] = Array.filled(0)
    for v in values {
        bins[(v % 10).wrapping_to_usize()] += 1
    }
    bins
}

// `from` and `n` are data: checked once, before the loop.
fn sum_part(values: Slice[i64], from: usize, n: usize) -> i64 {
    let part = values[checked from..][checked ..n]
    var sum = 0
    for i in 0..n {
        sum += part[i]
    }
    sum
}

@test
fn test_checked() {
    let v: Array[i64, 4] = [4, 5, 6, 7]
    let order: Array[usize, 3] = [3, 0, 1]
    assert(gather(v[..], order[..]) == 745)
    assert(sum_part(v[..], 1, 2) == 11)
    let u: Array[u64, 3] = [12, 22, 5]
    assert(last_digits(u[..])[2] == 2)
}
```

<!-- also: check, bounds-check -->
