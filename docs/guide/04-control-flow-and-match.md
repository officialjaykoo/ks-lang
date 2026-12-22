# 4. Control Flow and Match

`if`/`else` and `match` are expressions. Loops are `for`, `while`, and `loop` (with `break` and `continue`).

## `if` / `else` and loops

`0..n` is a half-open range (`0` to `n - 1`). When a `for` loop variable indexes an array, its type is inferred as `usize`.

```ks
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
    assert(classify(0) == 100)
    assert(classify(3) == 30)

    let score = match (true, 5) {
        (true, n) => n * 2,
        (false, n) => n,
    }
    assert(score == 10)
}
```

Patterns nest. A struct pattern names its fields: `x: 0` tests the field `x`, `y` alone binds the field `y`, and `..` leaves out the rest.

```ks
type Point { x: i64, y: i64 }

fn height(p: Option[Point]) -> i64 {
    match p {
        Some(Point(x: 0, y)) => y,
        Some(Point(y, ..)) => y + 100,
        None => -1,
    }
}

@test
fn test_nested_patterns() {
    assert(height(Some(Point(x: 0, y: 5))) == 5)
    assert(height(Some(Point(x: 1, y: 5))) == 105)
    assert(height(None) == -1)
}
```

## Functions that never return

A function with the return type `Never` does not come back; the compiler checks that its end cannot be reached. A call to it, like `assert(false)`, fits where any type is expected.

```ks
fn fail(io: Io, code: i64) -> Never {
    io.println(f"error {code}".to_string().as_str())
    assert(false)
}

fn first(io: Io, v: Option[i64]) -> i64 {
    match v {
        Some(x) => x,
        None => fail(io, 1),
    }
}

@test
fn test_never() {
    assert(first(BlockingIo.new(), Some(3)) == 3)
}
```
