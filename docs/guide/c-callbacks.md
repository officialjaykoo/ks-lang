# Callbacks for C

Pass a function to C.

The parameter has the type `extern "C" fn(A, B) -> R`. Any function of a module fits if it is not generic; a closure that captures something does not (E0032).

```ks
extern "C" fn qsort(
    base: *u8,
    nmemb: usize,
    size: usize,
    compar: extern "C" fn(*u8, *u8) -> i32,
)

fn cmp_i32(a: *u8, b: *u8) -> i32 {
    let av = unsafe { a.cast[i32]().read() }
    let bv = unsafe { b.cast[i32]().read() }
    if av < bv {
        -1i32
    } else if av > bv {
        1i32
    } else {
        0i32
    }
}

fn main() {
    var xs = List[i32].new()
    xs.push(30i32)
    xs.push(10i32)
    xs.push(20i32)
    unsafe {
        qsort(xs.as_ptr().cast[u8](), xs.len(), 4usize, cmp_i32)
    }
    assert(xs[0usize] == 10i32 && xs[1usize] == 20i32 && xs[2usize] == 30i32)
}
```

<!-- also: qsort, function-pointer -->
