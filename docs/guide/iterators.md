# Iterators

`map`, `filter`, `collect`, and a `for` over anything.

- Your own type works in a `for` if it implements `Iter`: [traits](traits.md) has one.
- An iterator over something it does not own (`xs.iter()`, `s.lines()`) cannot be stored in a `type` or returned.
- Elements that own memory are lent, never copied: `xs.iter()` of a `List[String]` shows each `String` to the closure. `collect()` needs its own elements: `.map(fn(x) => x.clone())`.
- `xs.into_iter()` gives the elements away.
- Without a loop: `var parts = line.split(" ")`, then `parts.next()` is an `Option`.

All methods: [`Iter`](std/iterators.md).

```pado
@test
fn test_iterators_and_adapters() {
    var xs = List[i64].new()
    for i in 1..6 {
        xs.push(i)
    }

    let total = xs.iter().map(fn(x) => x * 2).filter(fn(x) => x > 4).sum()
    assert(total == 24)

    let doubled: List[i64] = xs.iter().map(fn(x) => x * 10).take(3usize).collect()
    assert(doubled.len() == 3usize)
    assert(doubled[2usize] == 30)

    var weighted = 0
    for (i, v) in xs.iter().enumerate() {
        weighted += i.wrapping_to_i64() * v
    }
    assert(weighted == 40)

    // In-place mutation via iter_mut(), sort, retain, and binary_search
    for e in xs.iter_mut() {
        e.set(e.get() * 2)
    }
    xs.sort_by(fn(a, b) => a > b)
    assert(xs.len() > 0)
    assert(xs[0usize] == 10)
    xs.sort()
    assert(xs.binary_search(6).unwrap() == 2usize)
    xs.retain(fn(x) => x >= 6)
    assert(xs.len() == 3usize)
}
```

```pado
@test
fn test_lent_elements() {
    var names = List[String].new()
    names.push("ada".to_string())
    names.push("grace".to_string())

    assert(names.iter().map(fn(s) => s.byte_len()).sum() == 8usize)
    let long: List[String] = names.iter().filter(fn(s) => s.byte_len() > 3usize).map(fn(s) => s.clone()).collect()
    assert(long.len() > 0)
    assert(long[0usize].as_str() == "grace")
}
```

<!-- also: Split, Lines, Chars, next, iterator, iter, for-in, yield, lent -->
