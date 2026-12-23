# 14. Closures and Iterators

KS-Lang closures are **non-escaping and monomorphized by default** (zero allocation, zero indirect calls). When a closure must escape its scope (stored in a struct/list or returned), wrap it explicitly in `Box[fn(..)]` and move all captured variables.

## Closures and capture modes

- Single-expression closure: `fn(x) => x * 2`
- Block closure: `fn(x) { ... }`
- Default capture is read-only (`let`). Use `[&x]` to capture by `inout` mutation and `[move x]` to transfer ownership; a `Copy` value such as an `i64` is copied and stays usable.
- Functions taking `fn(A) -> R` are monomorphized per concrete closure at compile time.

```ks
fn apply(f: fn(i64) -> i64, x: i64) -> i64 {
    f(x)
}

fn make_offset(delta: i64) -> Box[fn(i64) -> i64] {
    let d = Box.new(delta)
    Box.new(fn[move d](x: i64) -> i64 => x + d.get())
}

@test
fn test_closures() {
    let scale = 3
    assert(apply(fn(x) => x * scale, 7) == 21)

    var total = 0
    let add_to_total = fn[&total](x: i64) {
        total += x
    }
    add_to_total(4)
    add_to_total(6)
    assert(total == 10)

    let plus5 = make_offset(5)
    assert(plus5(12) == 17)
}
```

## `Iter`, `for ... in`, adapters, and consumers

- Any type implementing `Iter` (`type Item` + `fn next(inout self) -> Option[Item]`) works with `for x in iter` and `for (a, b) in iter`.
- Iterators that borrow a container or view (`list.iter()`, `list.iter_mut()`, `s.lines()`, `set.union(other)`, and adapters wrapping them) are **second-class** and cannot be stored in structs or returned.
- They never copy an element that owns memory: `xs.iter()` over a `List[String]` lends each `String` to the closure or loop. `.collect()` needs owned elements, so copy them where you want that: `xs.iter().map(fn(x) => x.copy()).collect()`.
- Owning iterators (`list.into_iter()`, `map.into_iter()`, `set.into_iter()`) take ownership and drop any unconsumed elements on `Drop`.
- Zero-cost adapters: `map`, `filter`, `enumerate`, `zip`, `take`, `skip`, `chain`, `rev`.
- Consumers: `fold`, `sum`, `count`, `any`, `all`, `find`, `collect` (into `List`, `Set`, `Map`, or `String`).

```ks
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

Elements that are not `Copy` are lent, so this allocates only for the one written copy:

```ks
@test
fn test_lent_elements() {
    var names = List[String].new()
    names.push("ada".to_string())
    names.push("grace".to_string())

    assert(names.iter().map(fn(s) => s.byte_len()).sum() == 8usize)
    let long: List[String] = names.iter().filter(fn(s) => s.byte_len() > 3usize).map(fn(s) => s.copy()).collect()
    assert(long.len() > 0)
    assert(long[0usize].as_str() == "grace")
}
```

## String and Set iterators

```ks
@test
fn test_string_and_set_iterators() {
    let s: Str = "a,bb,ccc"
    assert(s.split(",").count() == 3usize)
    assert("one\ntwo\nthree".lines().count() == 3usize)

    let copy: String = "KS🦀".chars().collect()
    assert(copy.as_str() == "KS🦀")

    var a = Set[i64].new()
    let _ = a.insert(1)
    let _ = a.insert(2)
    var b = Set[i64].new()
    let _ = b.insert(2)
    let _ = b.insert(3)

    let inter: Set[i64] = a.intersection(b).collect()
    assert(inter.len() == 1usize && inter.contains(2))
}
```
