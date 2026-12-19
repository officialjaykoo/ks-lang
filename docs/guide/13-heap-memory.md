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
        let _ = self.id;
    }
}

fn step(fail: bool) -> Result[i64, i64] {
    let g = Guard(id: 1);
    let mut cleaned = 0;
    defer { cleaned += 1; }
    errdefer { cleaned += 10; }
    if fail {
        return Err(1)
    }
    Ok(g.id)
}

@test
fn test_drop_and_defer() {
    assert(step(false).unwrap() == 1);
    assert(step(true).is_err())
}
```

## `Box[T]`, `List[T]`, and second-class slices (`Slice[T]` / `SliceMut[T]`)

- `Box.new(val)` allocates a single value on the heap (`get()`, `set()`, `into_inner()`, `.copy()`).
- `List[T]` is a growable heap array (`push`, `pop`, `get`, `first`, `last`, `set`, `insert`, `remove`, `swap_remove`, `swap`, `reverse`, `truncate`, `clear`, `reserve`, `shrink`, `extend_from_slice`, `copy`). `extend_from_slice(Slice[T])` (for `T: Copyable`) reserves once and bulk-copies (`memcpy` for plain-data `Copy` `T`).
- `Slice[T]` and `SliceMut[T]` are **second-class views** obtained via `list.as_slice()`, `list.as_slice_mut()`, or sub-slicing (`list[a..b]`, `slice[a..b]`, `slice_mut[a..b]`, `xs[..b]`, `xs[a..]`, `xs[..]`, checking `a <= b <= len` once). `for x in slice` iterates with no per-element bounds checks. Slices can be passed to functions, but cannot be stored in structs/enums or returned.

```ks
fn sum_slice(s: Slice[i64]) -> i64 {
    let mut acc: i64 = 0;
    for v in s {
        acc += v;
    }
    acc
}

fn scale_slice(s: SliceMut[i64], factor: i64) {
    for i in 0usize..s.len() {
        s[i] = s[i] * factor;
    }
}

@test
fn test_box_list_and_slices() {
    let mut b = Box.new(10);
    let b2 = b.copy();
    b.set(25);
    assert(b.get() == 25);
    assert(b2.get() == 10);

    let mut xs = List[i64].new();
    xs.push(1);
    xs.push(2);
    xs.push(3);
    xs.push(4);
    let mid = xs[1usize..4usize];
    assert(sum_slice(mid[0usize..2usize]) == 5);

    let mut joined = List[i64].new();
    joined.extend_from_slice(xs[1usize..3usize]);
    joined.extend_from_slice(xs[3usize..]);
    assert(joined.len() == 3usize);
    assert(sum_slice(joined[..]) == 9);

    scale_slice(xs.as_slice_mut(), 10);
    assert(xs[0usize] == 10);
    assert(xs[3usize] == 40)
}
```

## `String`, `Str`, `Bytes`, `Map[K, V]`, and `Set[T]`

- `String` is an owned UTF-8 buffer; `Str` is a second-class UTF-8 view (`s.byte_len()`, `s.count_chars()`, `s.trim()`, `s[a..b]`). `Bytes` holds unvalidated bytes (`String.try_from_utf8(move b)`).
- `Map[K, V]` and `Set[T]` are open-addressed hash tables requiring `K: Hash + Eq` (deep copy via `.copy()` when keys and values are `Copyable`).

```ks
@test
fn test_strings_maps_and_sets() {
    let mut s = String.from_str("hello");
    s.push(' ');
    s.push_str("world");
    assert(s.byte_len() == 11usize);
    assert(s[0usize..5usize] == "hello");
    assert(s.uppercased().as_str() == "HELLO WORLD");

    let mut m = Map[String, i64].new();
    let _ = m.insert(String.from_str("a"), 1);
    let _ = m.insert(String.from_str("b"), 2);
    let m2 = m.copy();
    assert(m2.get(String.from_str("b")).unwrap() == 2);

    let mut set = Set[i64].new();
    assert(set.insert(10));
    assert(!set.insert(10));
    assert(set.contains(10))
}
```
