# `match`

Patterns: values, tuples, structs, nested ones.

A `match` is an expression and must cover every value, else it is an error (E0012). There are no guards, ranges or `1 | 2`: use `if`. A `match` on an error of std, such as `IoError`, always needs a `_` arm: std can get more kinds. For enums see [enums](enums.md).

```pado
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

A struct pattern names its fields: `x: 0` tests the field `x`, `y` alone binds the field `y`, and `..` leaves out the rest.

```pado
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

<!-- also: pattern, switch, case -->
