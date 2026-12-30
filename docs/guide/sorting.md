# Sorting

Which sort to use, and how it orders floats.

- `sort()` for numbers and all that is `Ord`; `sort_unstable()` if equal elements can be in any order. Numbers of up to 16 bits are counted, long lists of larger ones use a radix sort.
- `sort_by(cmp)` always compares, so take it only if no number can be the key: `sort_by_key(fn(p) => p.0)` is **1.9x** faster for 1,000,000 pairs, and `sort()` **2.5x** faster than `sort_by(fn(a, b) => a < b)` for numbers.
- The largest first: `sort_by_key(fn(p) => !p.0)` for an integer key.
- `sort_by_key(key)` can use the sorts for numbers. For elements of more than 16 bytes, or not `Copy`, it computes each key once.
- Floats are in a total order: `-NaN`, `-Inf`, negative numbers, `-0.0`, `0.0`, positive numbers, `Inf`, `NaN`.

```ks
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
