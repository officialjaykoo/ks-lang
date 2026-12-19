# 4. Control Flow and Match

`if`/`else` and `match` are expressions. Loops are `for`, `while`, and `loop` (with `break` and `continue`).

## `if` / `else` and loops

`0..n` is a half-open range (`0` to `n - 1`). When a `for` loop variable indexes an array, its type is inferred as `usize`.

```ks
@test
fn test_if_and_loops() {
    let x = 7;
    let label = if x > 5 { 1 } else { 0 };
    assert(label == 1);

    let mut sum = 0;
    for i in 0..5 {
        sum += i;
    }
    assert(sum == 10);

    let mut n = 3;
    while n > 0 {
        n -= 1;
    }
    assert(n == 0);

    let mut k = 0;
    loop {
        k += 1;
        if k == 4 {
            break
        }
    }
    assert(k == 4)
}
```

## Exhaustive `match`

Every `match` must cover all possible values of the scrutinee; missing cases are a compile error (`E0012`).

```ks
fn classify(n: i64) -> i64 {
    match n {
        0 => 100,
        1 => 200,
        _ => n * 10,
    }
}

@test
fn test_match_primitives_and_tuples() {
    assert(classify(0) == 100);
    assert(classify(3) == 30);

    let score = match (true, 5) {
        (true, n) => n * 2,
        (false, n) => n,
    };
    assert(score == 10)
}
```
