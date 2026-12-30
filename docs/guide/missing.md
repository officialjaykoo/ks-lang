# What does not exist

Things from other languages that KS-Lang and its std do not have.

- In std: random numbers, dates and the time of day, regular expressions, a priority queue, a sorted map, `black_box`.
- In the language: names for types (`type V = Simd[f32, 8]`): write the whole type each time. Also macros, guaranteed tail calls, `goto` and labels on loops, inheritance, exceptions, default values for parameters.
- For `Simd`: a conversion to another element type.

JSON is a package: [json](json.md).

What has another name here is in [habits](habits.md). A clock is `io.now()`, `memchr` is `find_byte` of a `Slice[u8]`, and `u64.from_le_bytes` reads a number from bytes. For the text of a number as bytes, `text.write_format(f"{n}")` into a `String` that is kept takes about 4 ns, and `text.as_bytes()` has them. A C function can fill a gap in std: [c-calls](c-calls.md).

A small helper is an ordinary function, and the compiler inlines it:

```ks
fn clamped[T: Ord + Copy](x: T, low: T, high: T) -> T {
    if x < low { low } else if high < x { high } else { x }
}

@test
fn test_clamped() {
    assert(clamped(3, 5, 9) == 5)
    assert(clamped('x', 'a', 'f') == 'f')
}
```

<!-- also: random, rand, clock, time, date, regex, priority-queue, BinaryHeap, sorted-map, memchr, from_le_bytes, black_box, macros, tail-call, type-alias, alias, typedef, itoa, become, goto, label, inheritance, widen -->
