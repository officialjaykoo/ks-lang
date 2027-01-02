# Lists

`List`, the growable array, and `Box`; views of them.

`xs[a..b]`, `xs[..b]`, `xs[a..]` and `xs[..]` are a `Slice`: a view, not a copy. To write to a part: `xs.as_slice_mut()[a..b]`. The range needs a proof or `checked`: [proofs](proofs.md).

A `SliceMut` parameter can be written to with `s[i] = x`. For `s.sort()`, `s.swap(i, j)` or `v.store(&s, i)` it has to be a `var`: after `var w = s`, `w` writes to the same elements.

Two slices are compared with `==` and `<`, element by element.

A view can be passed to a function, and returned if it comes from a parameter, but not stored in a `type`. All methods: [`List`](std/lists.md), [`Slice`](std/lists.md), [`Box`](std/owners.md).

```pado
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
    let b2 = b.clone()
    b.set(25)
    assert(b.value() == 25)
    assert(b2.value() == 10)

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

<!-- also: vec, list, slice, slices, heap, view -->
