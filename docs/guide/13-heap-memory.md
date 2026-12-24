# 13. Heap Memory, `Drop`, and `defer`

KS-Lang manages heap memory with single-owner value semantics: heap values move by default, deep copies are explicit via `.copy()` (`Copyable`), and destructors (`Drop`) run automatically at scope exit in reverse declaration order.

## `Drop`, drop flags, `defer`, and `errdefer`

- Implement `Drop` (`fn drop(inout self)`) for custom cleanup. Never call `.drop()` directly — the compiler invokes it automatically at scope exit in reverse order.
- If a value is moved on only some control-flow paths, a stack drop flag ensures it is destroyed at most once.
- `defer { ... }` / `defer stmt` runs in reverse order on every exit from the enclosing block (normal exit, `return`, `?`, `break`, `continue`).
- `errdefer { ... }` runs only when the enclosing `Result`-returning function exits with `Err`.

```ks
type Guard {
    id: i64,
}

impl Drop for Guard {
    fn drop(inout self) {
        let _ = self.id
    }
}

fn step(inout log: List[i64], fail: bool) -> Result[i64, i64] {
    let g = Guard(id: 1)
    defer { log.push(1) }
    errdefer { log.push(10) }
    if fail {
        return Err(1)
    }
    Ok(g.id)
}

@test
fn test_drop_and_defer() {
    var log = List[i64].new()
    assert(step(&log, false).unwrap() == 1)
    assert(log.len() == 1)
    assert(step(&log, true).is_err())
    assert(log.len() == 3)
}
```

## `Box[T]`, `List[T]`, and second-class slices (`Slice[T]` / `SliceMut[T]`)

- `Box.new(val)` allocates a single value on the heap (`get()`, `set()`, `into_inner()`, `.copy()`).
- `List[T]` is a growable heap array (`push`, `pop`, `get`, `first`, `last`, `set`, `insert`, `remove`, `swap_remove`, `swap`, `reverse`, `truncate`, `clear`, `reserve`, `shrink`, `extend_from_slice`, `copy`). `extend_from_slice(Slice[T])` (for `T: Copyable`) reserves once and bulk-copies (`memcpy` for plain-data `Copy` `T`).
- `Deque[T]` is a ring buffer with fast changes at both ends (`push_back`, `push_front`, `pop_back`, `pop_front`, `front`, `back`, `get`, `value(i)`, `value_mut(i)`, `iter`, `clear`, `reserve`, `copy`), Rust's `VecDeque`.
- `Slice[T]` and `SliceMut[T]` are **second-class views** obtained via `list.as_slice()`, `list.as_slice_mut()`, or sub-slicing (`list[a..b]`, `slice[a..b]`, `slice_mut[a..b]`, `xs[..b]`, `xs[a..]`, `xs[..]`; the range needs a proof or `checked`, see [chapter 22](22-proofs-and-checked.md)). `for x in slice` iterates with no per-element bounds checks. Slices can be passed to functions but not stored in structs/enums. A function may return a `Slice[T]` that borrows from a `let` or `inout` parameter.

```ks
fn sum_slice(s: Slice[i64]) -> i64 {
    var acc: i64 = 0
    for v in s {
        acc += v
    }
    acc
}

fn scale_slice(s: SliceMut[i64], factor: i64) {
    for i in 0usize..s.len() {
        s[i] = s[i] * factor
    }
}

@test
fn test_box_list_and_slices() {
    var b = Box.new(10)
    let b2 = b.copy()
    b.set(25)
    assert(b.get() == 25)
    assert(b2.get() == 10)

    var xs = List[i64].new()
    xs.push(1)
    xs.push(2)
    xs.push(3)
    xs.push(4)
    let mid = xs[1usize..4usize]
    assert(sum_slice(mid[0usize..2usize]) == 5)

    var joined = List[i64].new()
    joined.extend_from_slice(xs[1usize..3usize])
    joined.extend_from_slice(xs[3usize..])
    assert(joined.len() == 3usize)
    assert(sum_slice(joined[..]) == 9)

    scale_slice(xs.as_slice_mut(), 10)
    assert(xs[0usize] == 10)
    assert(xs[3usize] == 40)
}
```

## Sorting (`sort`, `sort_unstable`, `sort_by`, `sort_by_key`)

- `List[T]` and `SliceMut[T]` provide stable `sort()` / `sort_by(cmp)` / `sort_by_key(key)` and unstable `sort_unstable()` / `sort_unstable_by(cmp)`.
- `sort()` / `sort_unstable()` dispatch by element type at compile time (counting sort for `bool`/`u8`/`i8`/`u16`/`i16`, stable 11-bit LSD radix sort for 32/64-bit integers and floats, driftsort/ipnsort for small, already-sorted/reversed, and general inputs). `sort_by` always uses comparison sort.
- Floating-point `sort()` / `sort_unstable()` on `f32`/`f64` use total order matching Rust's `f64::total_cmp` (`-NaN` < `-Inf` < finite negatives < `-0.0` < `+0.0` < finite positives < `+Inf` < `+NaN`, with `NaN` ordered by sign and payload).
- `sort_by_key(key: fn(T) -> K)` is stable. For small `Copy` element types (`<= 16` bytes), it sorts elements directly without a gather pass (like Rust's `sort_by_key`, using direct radix sort for primitive keys at `len >= 1_000_000` and driftsort otherwise). For wider (`> 16` bytes) or non-`Copy` element types and for `@soa List[T]`, it computes `key(elem)` **once per element** and permutes once (like Rust's `sort_by_cached_key`).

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

## `String`, `Str`, `Bytes`, `Map[K, V]`, and `Set[T]`

- `String` is an owned UTF-8 buffer; `Str` is a second-class UTF-8 view (`s.byte_len()`, `s.count_chars()`, `s.trim()`, `s[a..b]`). `Bytes` holds unvalidated bytes (`String.try_from_utf8(move b)`).
- `Map[K, V]` and `Set[T]` are open-addressed hash tables requiring `K: Hash + Eq` (deep copy via `.copy()` when keys and values are `Copyable`).

```ks
@test
fn test_strings_maps_and_sets() {
    var s = String.from_str("hello")
    s.push(' ')
    s.push_str("world")
    assert(s.byte_len() == 11usize)
    assert(s[checked 0usize..5usize] == "hello")
    assert(s.uppercased().as_str() == "HELLO WORLD")

    var m = Map[String, i64].new()
    let _ = m.insert(String.from_str("a"), 1)
    let _ = m.insert(String.from_str("b"), 2)
    let m2 = m.copy()
    assert(m2.get(String.from_str("b")).unwrap() == 2)

    var set = Set[i64].new()
    assert(set.insert(10))
    assert(!set.insert(10))
    assert(set.contains(10))
}
```
