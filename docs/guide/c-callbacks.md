# Callbacks for C

Pass a function to C or call a C function pointer value.

The type is `extern "C" fn(A, B) -> R` (or `Option[extern "C" fn(A, B) -> R]` when nullable). Any non-generic module function fits; a closure that captures state does not (E0032). A value of type `extern "C" fn(..)` can also be called directly inside `unsafe`.

```pado
extern "C" fn qsort(
    base: *u8,
    nmemb: usize,
    size: usize,
    compar: extern "C" fn(*u8, *u8) -> i32,
)

fn cmp_i32(a: *u8, b: *u8) -> i32 {
    let av = unsafe { a.cast[i32]().read() }
    let bv = unsafe { b.cast[i32]().read() }
    if av < bv { -1i32 } else if av > bv { 1i32 } else { 0i32 }
}

fn add_one(x: i32) -> i32 { x + 1 }

fn main() {
    var xs = List[i32].new()
    xs.push(30i32)
    xs.push(10i32)
    xs.push(20i32)
    unsafe { qsort(xs.as_ptr().cast[u8](), xs.len(), 4usize, cmp_i32) }
    assert(xs[0usize] == 10i32 && xs[1usize] == 20i32 && xs[2usize] == 30i32)

    // Calling a C function pointer value directly in unsafe.
    let fp: extern "C" fn(i32) -> i32 = add_one
    assert(unsafe { fp(41) } == 42)
}
```

<!-- also: qsort, function-pointer -->
