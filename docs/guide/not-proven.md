# What is not proven

Conditions that look right but are no proof, and what to write.

The error message says what is known at that place, and often what to write.

| Written | Why | Write |
|---|---|---|
| `if i + 1 < xs.len() { xs[i] }` | `i + 1` may wrap to 0 | `if xs.len() >= 1 && i < xs.len() - 1` |
| `if a + n <= xs.len() { xs[a..a + n] }` | `a + n` may wrap | `if a <= xs.len() && n <= xs.len() - a` |
| `xs[xs.len() - 1]` | the list may be empty | `if xs.len() > 0`, or `xs.last()` |
| `for c in 0..rows[r].len() { rows[r][c] }` | lengths of elements are not followed | `let row = rows[r][..]`, then `row[c]` |
| `self.xs[i]` after `i < self.count()` | results of calls are not followed | `i < self.xs.len()` |
| `s[..i]` with `i` from `s.find(":")` | nor is what `find` says about the length | `s.split_once(":")`, or `s[checked ..i]` |
| `xs[i]` after `f(&xs)` or `xs.pop()` | the length may have changed | check after it; `push` to a list is fine |
| `s[0..3]` after `s.push('x')` or `s.push_str(t)` | the length of a `String` is not followed there | compare `s.byte_len()` after it |
| `ys[i]` for `i < xs.len()` | nothing ties the two | `assert(ys.len() == xs.len())` |
| `a / b`, checked in the caller | functions are looked at one by one | `requires b != 0` |

```ks
fn rises(xs: Slice[i64], i: usize) -> bool {
    if xs.len() >= 1 && i < xs.len() - 1 { xs[i] < xs[i + 1] } else { false }
}

fn part(xs: Slice[i64], a: usize, n: usize) -> Slice[i64] {
    if a <= xs.len() && n <= xs.len() - a { xs[a..a + n] } else { xs[..0] }
}

// That no character is cut is checked at run time, also with a proof.
fn head(s: Str) -> Str {
    if s.byte_len() >= 3 { s[0..3] } else { s }
}

@test
fn test_guards() {
    assert(head("hello") == "hel" && head("hi") == "hi")
    let xs: Array[i64, 3] = [1, 5, 4]
    assert(rises(xs[..], 0) && !rises(xs[..], 1) && !rises(xs[..], 2))
    assert(part(xs[..], 1, 2).len() == 2 && part(xs[..], 2, 2).is_empty())
}
```

<!-- also: wrap -->
