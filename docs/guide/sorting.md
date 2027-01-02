# Sorting

Which sort to use, and how it orders floats.

- `sort()` for numbers and all that is `Ord`; `sort_unstable()` if equal elements can be in any order. Numbers of up to 16 bits are counted, long lists of larger ones use a radix sort.
- For numbers, `sort()` is **2x** to **4x** faster than `sort_by(fn(a, b) => a < b)`, which always compares.
- The largest first: `sort_by_key(fn(p) => !p.0)` for an integer key.
- `sort_by_key(key)` can use the sorts for numbers. For elements of more than 16 bytes, or not `Copy`, it computes each key once.
- `sort_by_key` or `sort_by`? For small `Copy` elements they are as fast as each other, and `sort_by_key` is **1.9x** faster at 1,000,000. For larger elements, or with a `String` inside: `sort_by` up to about 100 elements (`sort_by_key` is 1.5x to 4x slower there), `sort_by_key` from about 1,000 on, or if the key takes time.
- Floats are in a total order: `-NaN`, `-Inf`, negative numbers, `-0.0`, `0.0`, positive numbers, `Inf`, `NaN`.

```pado
@test
fn test_sorting() {
    var nums = List[i64].new()
    nums.push(30)
    nums.push(-5)
    nums.push(10)
    nums.sort()
    assert(nums[0usize] == -5 && nums[1usize] == 10 && nums[2usize] == 30)

    var pairs = List[(u64, i64)].new()
    pairs.push((2u64, 1))
    pairs.push((1u64, 2))
    pairs.push((2u64, 3))
    pairs.sort_by_key(fn(p: (u64, i64)) => p.0)
    assert(pairs[0usize].1 == 2 && pairs[1usize].1 == 1 && pairs[2usize].1 == 3)
}
```

<!-- also: sort, order, compare -->
