# 22. Proofs and `checked`

An access that could go wrong needs a proof that it cannot. Without one the program does not compile: nothing is checked behind your back when it runs.

| Needs a proof | Error | Condition |
|---|---|---|
| `xs[i]`, for a list, array, slice, `Bytes` | [E0046](../errors/E0046.md) | `i < xs.len()` |
| `xs[a..b]`, also of a `Str` | E0046 | `a <= b && b <= xs.len()` |
| `Simd` load and store of `N` lanes | E0046 | `N` elements from `i` on |
| `a / b`, `a % b` for integers | [E0048](../errors/E0048.md) | `b != 0` |
| a call of `fn f(...) requires ...` | E0046 | what `requires` says |

A proof costs nothing at run time. `xs.get(i)` needs no proof: it returns an `Option`.

## Ways to give a proof

From the cheapest on:

1. **No index at all:** `for x in xs`, `for (i, x) in xs.iter().enumerate()`, `for (x, y) in xs.iter().zip(ys.iter())`.
2. **Loop bound:** `for i in 0..xs.len() { xs[i] }`. In `for i in 1..xs.len()`, both `xs[i]` and `xs[i - 1]` are proven.
3. **One `assert` before the loop** ties lengths together: `assert(ys.len() == xs.len())`.
4. **Cut the slice first:** after `let part = xs[checked a..][checked ..n]`, `part[i]` is proven for `i < n`. One check, none in the loop.
5. **Mask or remainder:** `t[k & 15]` and `t[k % 16]` for an unsigned `k` and 16 elements; `t[k % n]` with `n = t.len()` after `n > 0`. Convert a signed number first: `x.wrapping_to_usize() & 15`.
6. **`if i < xs.len() { ... }`** where the index may really be outside.
7. **`requires`:** the caller proves it. For small functions called in loops.

```ks
fn dot(xs: Slice[f64], ys: Slice[f64]) -> f64 {
    assert(ys.len() == xs.len())
    var sum = 0.0
    for i in 0..xs.len() {
        sum += xs[i] * ys[i]
    }
    sum
}

fn step(xs: Slice[f64], i: usize) -> f64 requires i > 0 && i < xs.len() {
    xs[i] - xs[i - 1]
}

fn largest_step(xs: Slice[f64]) -> f64 {
    var best = 0.0
    for i in 1..xs.len() {
        let d = step(xs, i)
        if d > best {
            best = d
        }
    }
    best
}

// Rows of a picture: compare the row with `len / width`, not `rows * width` with `len`.
fn brightest_row(pixels: Slice[u8], width: usize) -> usize {
    assert(width > 0)
    var best = 0usize
    var best_sum = 0
    for y in 0..pixels.len() / width {
        let row = pixels[y * width..y * width + width]
        var sum = 0
        for p in row {
            sum += p.to_i64()
        }
        if sum > best_sum {
            best = y
            best_sum = sum
        }
    }
    best
}

@test
fn test_proofs() {
    let a: Array[f64, 4] = [1.0, 2.0, 5.0, 4.0]
    assert(dot(a[..], a[..]) == 46.0)
    assert(largest_step(a[..]) == 3.0)
    let picture: Array[u8, 6] = [1, 2, 9, 9, 3, 3]
    assert(brightest_row(picture[..], 2) == 1)
}
```

## What is not proven

| Written | Why | Write |
|---|---|---|
| `if i + 1 < xs.len() { xs[i] }` | `i + 1` may wrap to 0 | `if xs.len() >= 1 && i < xs.len() - 1` |
| `if a + n <= xs.len() { xs[a..a + n] }` | `a + n` may wrap | `if a <= xs.len() && n <= xs.len() - a` |
| `if i + 1 < xs.len() { xs[i + 1] }` | the sum is made twice | `let j = i + 1`, then `if j < xs.len() { xs[j] }` |
| `xs[xs.len() - 1]` | the list may be empty | `if xs.len() > 0`, or `xs.last()` |
| `for c in 0..rows[r].len() { rows[r][c] }` | lengths of elements are not followed | `let row = rows[r][..]`, then `row[c]` |
| `self.xs[i]` after `i < self.count()` | results of calls are not followed | `i < self.xs.len()` |
| `s[0..3]` after `s.byte_len() >= 3` | nor is the length of a `Str` | `s[checked 0..3]`, or index `s.as_bytes()` |
| `xs[i]` after `f(&xs)` or `xs.pop()` | the length may have changed | check after it; `push` is fine |
| `ys[i]` for `i < xs.len()` | nothing ties the two | `assert(ys.len() == xs.len())` |
| `a / b`, checked in the caller | functions are looked at one by one | `requires b != 0` |

A `while i + 8 <= n { ... i += 8 }` that starts at 0 is proven. The error message says what is known at that place, and often what to write.

## `checked`

`checked` keeps the check at run time and stops the program if it fails: `xs[checked i]`, `xs[checked a..b]`, `a / checked b`, `a % checked b`, `f(xs, checked i)` for a `requires`, `Simd[f64, 4].load(xs, checked i)`.

**Right:** the number comes from data and a wrong one is a bug or bad input that should stop the program. That is an index read from a file, one stored in another list, or a position from `find`. If bad input should be reported instead, use `if` or `get`.

**Wrong:** to silence E0046 where the index is made by the program. A proof finds a wrong bound when you compile; `checked` finds it when the program stops.

**What it costs:** in a loop that counts, `xs[checked i]` is mostly free, because the compiler checks the whole range once before the loop. It runs in every step if the index is data (about 10% in a loop of only such reads), jumps around, or depends on what the loop computes. There it only costs speed if one of 4 to 6 above would do: cut the slice once, or mask the index.

```ks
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
