# What does not exist

Things from other languages that KS-Lang and its std do not have.

- In std: random numbers, a clock and dates, regular expressions, JSON, a priority queue, a sorted map, prefetching, a search for one byte (`memchr`), numbers from or to bytes (`from_le_bytes`), `black_box`.
- In the language: macros, guaranteed tail calls, `goto` and labels on loops, inheritance, exceptions, default values for parameters.
- For `Simd`: a conversion to another element type.

What has another name here is in [habits](habits.md). A C function can fill a gap in std: [c-calls](c-calls.md).

A small helper is an ordinary function, and the compiler inlines it:

```ks
fn smaller[T: Ord + Copy](a: T, b: T) -> T {
    if b < a { b } else { a }
}

@test
fn test_smaller() {
    assert(smaller(3, 2) == 2)
    assert(smaller(1.5, 2.5) == 1.5)
}
```

<!-- also: random, rand, clock, time, date, regex, json, priority-queue, BinaryHeap, sorted-map, prefetch, memchr, from_le_bytes, black_box, macros, tail-call, become, goto, label, inheritance, widen -->
