# Chapter 17: `unsafe` and C FFI

KS-Lang is memory-safe by default: safe code cannot dereference raw pointers, call foreign C functions, or trigger undefined behavior. When you need to interface with C libraries or perform low-level pointer operations, you opt in explicitly with `unsafe`.

## What Requires `unsafe`

Creating or inspecting a raw pointer `*T` is **safe** (`Ptr[T].null()`, `Ptr[T].from_addr(addr)`, `ptr_of(&x)`, `.as_ptr()`, `.is_null()`, `.addr()`, `.cast[U]()`).
Only operations that can cause undefined behavior require an `unsafe { ... }` block or an `unsafe fn`:

1. Dereferencing or offsetting a raw pointer: `.read()`, `.write(val)`, `.offset(n)`.
2. Calling an `unsafe fn`.
3. Calling an `extern "C" fn`.
4. Declaring that a type is `Sendable` or `Sync`: `unsafe impl` (see [Chapter 18](18-threads-and-sync.md)).

```ks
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

## Calling C Functions (`extern "C"`) and C Strings

Declare foreign C functions with `extern "C" fn`. Only C-ABI-compatible types may appear in an `extern "C" fn` signature: primitives, `*T`, `@c` structs, C function pointers `extern "C" fn(...) -> ...`, and `()`.

KS-Lang views (`Str`, `Slice[T]`, `SliceMut[T]`) and owned buffers (`String`, `Bytes`, `List[T]`) do **not** cross the C boundary directly — pass `.as_ptr()` and `.len()` (or `.byte_len()`), or wrap a string in `CString` when C expects a NUL-terminated `const char*`:

```ks
extern "C" fn strlen(s: *u8) -> usize
extern "C" fn abs(x: i32) -> i32

fn main() {
    let cs = CString.from_str("hello from ks")
    let len = unsafe { strlen(cs.as_ptr()) }
    assert(len == 13usize)

    let back = unsafe { cstr_to_string(cs.as_ptr()) }
    assert(back.as_str() == "hello from ks")

    let a = unsafe { abs(-99i32) }
    assert(a == 99i32)
}
```

## Passing KS-Lang Functions to C as Callbacks

Use the function pointer type `extern "C" fn(A, B) -> R` in `extern "C" fn` parameters. Any non-generic top-level KS-Lang `fn` with matching C-ABI parameter and return types can be passed directly (capturing closures are rejected at compile time with `E0032`):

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

## C-Compatible Structs (`@c`) and Exporting Functions (`@export`)

Annotate a struct with `@c` to guarantee C field order and C ABI layout (every field must itself be C-ABI-compatible). Annotate a top-level function with `@export("symbol_name")` to expose it with external linkage and the C calling convention so C code can call into KS-Lang:

```ks
@c
type Vec2 {
    x: f64,
    y: f64,
}

@export("ks_vec2_dot")
fn vec2_dot(a: *Vec2, b: *Vec2) -> f64 {
    let va = unsafe { a.read() }
    let vb = unsafe { b.read() }
    va.x * vb.x + va.y * vb.y
}

fn main() {
    var a = Vec2(x: 3.0, y: 4.0)
    var b = Vec2(x: 2.0, y: 5.0)
    let d = vec2_dot(ptr_of(&a), ptr_of(&b))
    assert(d == 26.0)
}
```

## Linking C Libraries

To link static (`.a`) or dynamic (`.so` / `.dll.a`) C libraries on Windows or Linux, pass `-L <dir>` and `-l <lib>` to `ksc build`, `ksc run`, or `ksc test`, or attach `@link("m")` to an `extern "C" fn` declaration:

```text
ksc build app.ks -L ./c_libs -l mylib -o app
```
