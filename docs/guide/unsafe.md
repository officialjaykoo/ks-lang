# `unsafe` and pointers

What needs `unsafe`, and raw pointers `*T`.

Making and comparing a pointer is safe. These need an `unsafe { ... }` or an `unsafe fn` around them:

1. `.read()`, `.write(val)` and `.offset(n)` of a pointer
2. a call of an `unsafe fn` or of a C function (including `std.ffi.slice_from_raw` and `std.ffi.slice_mut_from_raw` to view a C pointer and length as a `Slice[T]` or `SliceMut[T]`)
3. `unsafe impl`, see [own-lock](own-lock.md)

```pado
unsafe fn swap_raw(a: *i64, b: *i64) {
    let tmp = a.read()
    a.write(b.read())
    b.write(tmp)
}

fn main() {
    var x: i64 = 10
    var y: i64 = 25
    let px = ptr_of(&x)
    let py = ptr_of(&y)
    assert(!px.is_null())
    unsafe {
        swap_raw(px, py)
    }
    assert(x == 25 && y == 10)
}
```

<!-- also: pointer, raw, ptr -->
