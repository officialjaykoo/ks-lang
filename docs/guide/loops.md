# `if` and loops

`if`, `for`, `while`, `loop`, ranges.

`if` is an expression. `0..n` goes from 0 to `n - 1`. A `for` variable that indexes something is a `usize`. `break` and `continue` in a `match` belong to the loop around it.

```pado
@test
fn test_if_and_loops() {
    let x = 7
    let label = if x > 5 { 1 } else { 0 }
    assert(label == 1)

    var sum = 0
    for i in 0..5 {
        sum += i
    }
    assert(sum == 10)

    var n = 3
    while n > 0 {
        n -= 1
    }
    assert(n == 0)

    var k = 0
    loop {
        k += 1
        if k == 4 {
            break
        }
    }
    assert(k == 4)
}
```

<!-- also: for, while, loop, break, continue, range, if, else -->
