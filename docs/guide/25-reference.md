# 25. Reference of `std` and `Io`

Every public type, function and method. `cargo test -p ksc --test guide_reference` compares this chapter with std. Nothing here needs a `use`.

- A line at the margin is a type; the lines below are its methods. One without `self` is called on the type: `List[i64].new()`, `i64.try_parse(s)`.
- **`[A]`** allocates. **`[G]`** allocates only when it runs out of room. Anything else does not allocate.
- `inout self` needs a `var`. `move self` uses the value up. An `inout` argument is written `&x`, a `move` argument `move x`.
- `lent T` is the element where it is: a copy if `T` is `Copy`, else a view. Write `.copy()` to keep it.
- `requires` has to be proven at the call, or checked with `checked`: `xs.remove(checked i)` ([chapter 22](22-proofs-and-checked.md)).
- `[T: Ord]` in front of a method: only for such a `T`. `is` lists the traits of a type. `is Copyable` means `x.copy()`, which is `[A]` for a type that owns memory; for `Rc` and `Arc` it only counts one more owner.

## Input and output

All of these are methods of `io`. [Chapter 11](11-io.md) says which one to use.

```text
BlockingIo
    new() -> BlockingIo  // only in `main` and `@test`
trait Io
    print(self, s: Str)  // to stdout; also takes f"..."
    println(self, s: Str)  // the same with a line end
    write_bytes(self, data: Slice[u8])  // bytes to stdout, in order with `print`
    flush(self)  // sends what stdout has kept back
    eprint(self, s: Str)  // to stderr, at once; also takes f"..."
    eprintln(self, s: Str)  // the same with a line end
    read_all_bytes(self) -> Result[Bytes, IoError]  // [A] the rest of stdin
    read_all(self) -> Result[String, IoError]  // [A] the same as text; input that is not UTF-8 is lost
    read_line_bytes_into(self, inout line: Bytes) -> Result[bool, IoError]  // [G] the next line, without its end; `false` at the end
    read_line_into(self, inout line: String) -> Result[bool, IoError]  // [G] the same as text
    read_line(self) -> Result[Option[String], IoError]  // [A] a new `String` for each line; `None` at the end
    args(self) -> List[String]  // [A] the program and its arguments
    read_file(self, path: Str) -> Result[String, IoError]  // [A] a whole file as text
    read_file_bytes(self, path: Str) -> Result[Bytes, IoError]  // [A] a whole file
    write_file(self, path: Str, content: Str) -> Result[(), IoError]  // [A] makes or replaces a file
    write_file_bytes(self, path: Str, data: Slice[u8]) -> Result[(), IoError]  // [A] the same for bytes
    tcp_listen(self, addr: SocketAddr, backlog: u32) -> Result[TcpListener, IoError]  // starts to listen
    tcp_local_addr(self, listener: TcpListener) -> Result[SocketAddr, IoError]  // its address, with the port chosen for port 0
    tcp_accept(self, listener: TcpListener) -> Result[TcpStream, IoError]  // waits for the next connection
    tcp_connect(self, addr: SocketAddr) -> Result[TcpStream, IoError]  // opens a connection
    tcp_read(self, stream: TcpStream, buf: SliceMut[u8]) -> Result[usize, IoError]  // waits, reads up to `buf.len()` bytes; 0 at the end
    tcp_write(self, stream: TcpStream, data: Slice[u8]) -> Result[usize, IoError]  // writes a first part, returns its length
    tcp_write_all(self, stream: TcpStream, data: Slice[u8]) -> Result[(), IoError]  // writes all
    tcp_set_nodelay(self, stream: TcpStream, on: bool) -> Result[(), IoError]  // sends small writes at once
    tcp_set_read_timeout(self, stream: TcpStream, millis: u32) -> Result[(), IoError]  // `TimedOut` after that; 0: no limit
    tcp_set_write_timeout(self, stream: TcpStream, millis: u32) -> Result[(), IoError]  // the same for writes
    tcp_shutdown_write(self, stream: TcpStream) -> Result[(), IoError]  // says that no more data comes
    tcp_close(self, move stream: TcpStream) -> Result[(), IoError]  // closes and reports errors; a drop closes too
SocketAddr
    v4(a: u8, b: u8, c: u8, d: u8, port: u16) -> SocketAddr  // an IPv4 address
    try_parse(s: Str) -> Option[SocketAddr]  // from "127.0.0.1:8080"; no host names
    port(self) -> u16  // its port
    is Eq, Show
TcpListener  // from `tcp_listen`
TcpStream  // from `tcp_connect` and `tcp_accept`
enum IoError: NotFound, PermissionDenied, Failed, AddrInUse, ConnectionRefused, ConnectionReset, TimedOut, Unsupported, InvalidUtf8
```

## Numbers

Use operators for `+ - * / % & | ^ << >>`. Single numbers have no `abs`, `min`, `max` or `pow`: write `if a < b { a } else { b }`.

```text
i64, usize
    try_parse(s: Slice[u8]) -> Option[Self]  // all of `s` is one number, with spaces around it or not
    try_next(s: Slice[u8], inout at: usize) -> Option[Self]  // skips spaces and line ends, reads a number, moves `at` behind it
i8, i16, i32, i64, isize, u8, u16, u32, u64, usize
    wrapping_add(self, rhs: Self) -> Self  // wraps, also where overflow is checked (`ksc test`)
    wrapping_sub(self, rhs: Self) -> Self  // the same for `-`
    wrapping_mul(self, rhs: Self) -> Self  // the same for `*`
i8, i16, i32, i64, isize
    wrapping_neg(self) -> Self  // the same for unary `-`
u64
    trailing_zeros(self) -> u32  // zero bits below the lowest one; 64 for 0
    bit_xor(self, rhs: Self) -> Self  // `^`
u64, u8
    shl(self, bits: Self) -> Self  // `<<`
    shr(self, bits: Self) -> Self  // `>>`
u64, u8, bool
    bit_and(self, rhs: Self) -> Self  // `&`
    bit_or(self, rhs: Self) -> Self  // `|`
bool
    to_u8(self) -> u8  // 0 or 1
built in: numbers
    to_i64(self) -> i64  // to a type that has every value of this one, or from integer to float; also for the other types
    try_to_u8(self) -> Option[u8]  // `None` if it does not fit
    wrapping_to_u32(self) -> u32  // keeps the low bits; between integers
    truncated_to_i32(self) -> i32  // from a float: toward zero, stops at the limits
built in: functions
    sqrt(x: f64) -> f64  // the square root
    assert(ok: bool)  // stops the program if false; it is a proof for what follows
    cold_path()  // this branch is rare
    compile_error(message: Str)  // a compile error where a `comptime` condition leads to it
functions
    swap[T](inout a: T, inout b: T)  // swaps two variables
    hash_unseeded_u64(x: u64) -> u64  // the same hash in every run
    alloc_count() -> usize  // allocations so far, in `ksc test` or with `--count-allocs`; else 0
    dealloc_count() -> usize  // the same for frees
```

## `Option` and `Result`

```text
enum Option[T]: Some(T), None
Option[T]
    is_some(self) -> bool  // `match` gives the value
    is_none(self) -> bool  // the opposite
    unwrap(move self) -> T  // stops the program at `None`
    unwrap_or(move self, move default: T) -> T  // `default` is always evaluated
    take(inout self) -> Option[T]  // leaves `None`
    replace(inout self, move val: T) -> Option[T]  // puts a value in, returns the old one
    is Show, Debug
enum Result[T, E]: Ok(T), Err(E)
Result[T, E]
    is_ok(self) -> bool  // `match` gives the value, `?` returns the error
    is_err(self) -> bool  // the opposite
    unwrap(move self) -> T  // stops the program at `Err`
    unwrap_or(move self, move default: T) -> T  // `default` is always evaluated
    ok(move self) -> Option[T]  // drops the error
    err(move self) -> Option[E]  // drops the value
    is Show, Debug
```

## `List`, arrays and slices

`xs[i]` and `xs[a..b]` need a proof or `checked`. `xs[a..b]` is a `Slice`; a part to write to is `xs.as_slice_mut()[a..b]`.

```text
List[T]
    new() -> List[T]  // empty
    with_capacity(cap: usize) -> List[T]  // [A] empty, with room for `cap`
    [T: Copyable] filled(len: usize, val: T) -> List[T]  // [A] `len` copies of `val`
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the elements there is room for
    push(inout self, move val: T)  // [G] adds at the end
    pop(inout self) -> Option[T]  // takes the last one
    get(self, idx: usize) -> Option[lent T]  // `None` out of range
    first(self) -> Option[lent T]  // the first one
    last(self) -> Option[lent T]  // the last one
    set(inout self, idx: usize, move val: T) requires idx < self.len()  // like `xs[idx] = val`
    swap(inout self, i: usize, j: usize) requires i < self.len() && j < self.len()  // swaps two elements
    insert(inout self, idx: usize, move val: T) requires idx <= self.len()  // [G] moves the elements after it: O(n)
    remove(inout self, idx: usize) -> T requires idx < self.len()  // moves the elements after it: O(n)
    swap_remove(inout self, idx: usize) -> T requires idx < self.len()  // the last one takes its place: O(1)
    [T: Copyable] extend_from_slice(inout self, other: Slice[T])  // [G] adds copies of all of `other`
    retain(inout self, pred: fn(T) -> bool)  // keeps those for which `pred` is true
    truncate(inout self, new_len: usize)  // drops the elements from `new_len` on
    clear(inout self)  // drops all, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    shrink(inout self)  // [A] gives unused memory back
    reverse(inout self)  // in place
    [T: Ord] sort(inout self)  // [A] stable
    [T: Ord] sort_unstable(inout self)  // equal ones in any order; [A] only for very long lists of numbers
    sort_by(inout self, cmp: fn(T, T) -> bool)  // [A] stable; `cmp(a, b)`: `a` comes before `b`
    sort_unstable_by(inout self, cmp: fn(T, T) -> bool)  // equal ones in any order
    sort_by_key[K: Ord](inout self, key: fn(T) -> K)  // [A] stable
    [T: Ord] binary_search(self, target: T) -> Result[usize, usize]  // sorted list: `Ok(where it is)` or `Err(where it belongs)`
    iter(self) -> SliceIter[T]  // `for x in xs` does the same
    iter_mut(inout self) -> SliceMutIter[T]  // gives `MutElem[T]`
    into_iter(move self) -> ListIntoIter[T]  // gives the elements themselves
    as_slice(self) -> Slice[T]  // like `xs[..]`
    as_slice_mut(inout self) -> SliceMut[T]  // a view to write to
    as_ptr(self) -> *T  // for `unsafe` code
    is Copyable, Show, Debug, Index
Slice[T], SliceMut[T]
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    iter(self) -> SliceIter[T]  // `for x in s` does the same
    as_ptr(self) -> *T  // for `unsafe` code
SliceMut[T]
    as_slice(self) -> Slice[T]  // to read only
    swap(inout self, i: usize, j: usize) requires i < self.len() && j < self.len()  // swaps two elements
    split_at_mut(self, mid: usize) -> (SliceMut[T], SliceMut[T]) requires mid <= self.len()  // two parts to write to at once
    iter_mut(inout self) -> SliceMutIter[T]  // gives `MutElem[T]`
    [T: Ord] sort(inout self)  // [A] all sorts as for `List`
    [T: Ord] sort_unstable(inout self)  // [A] as for `List`
    sort_by(inout self, cmp: fn(T, T) -> bool)  // [A] as for `List`
    sort_unstable_by(inout self, cmp: fn(T, T) -> bool)  // as for `List`
    sort_by_key[K: Ord](inout self, key: fn(T) -> K)  // [A] as for `List`
MutElem[T]
    get(self) -> lent T  // the element
    set(self, move val: T)  // replaces it
built in: Array[T, N]
    filled(val: T) -> Array[T, N]  // `let a: Array[i64, 8] = Array.filled(0)`
    len(self) -> usize  // `N`; `a[..]` is a `Slice` with its other methods
    is_empty(self) -> bool  // `N == 0`
built in: List[T], SliceMut[T] and Array[T, N] in `par for`
    chunks_mut(inout self, size: usize)  // parts of `size` elements, one for each iteration
    split_at_offsets_mut(inout self, offsets: Slice[usize])  // parts `offsets[i]..offsets[i + 1]`
```

## Strings and bytes

A string is UTF-8. Positions and lengths are in bytes.

```text
Str, String
    byte_len(self) -> usize  // the length in bytes; there is no `len()`
    count_chars(self) -> usize  // the number of characters: O(n)
    is_empty(self) -> bool  // no bytes
    as_bytes(self) -> Slice[u8]  // a view; the way to look at single bytes
    as_ptr(self) -> *u8  // for `unsafe` code
    to_string(self) -> String  // [A] a copy
    try_parse_i64(self) -> Option[i64]  // like `i64.try_parse`
    try_parse_usize(self) -> Option[usize]  // like `usize.try_parse`
    trim(self) -> Str  // without white space at both ends
    trim_start(self) -> Str  // at the start
    trim_end(self) -> Str  // at the end
    starts_with(self, prefix: Str) -> bool  // compares the start
    ends_with(self, suffix: Str) -> bool  // compares the end
    find(self, needle: Str) -> Option[usize]  // the byte where it first starts
    contains(self, needle: Str) -> bool  // it is somewhere
    chars(self) -> Chars  // gives `char`
    bytes(self) -> SliceIter[u8]  // gives `u8`
    lines(self) -> Lines  // gives `Str`, without line ends
    split(self, sep: Str) -> Split  // gives `Str`; two separators in a row give an empty one
    is Eq, Ord, Hash, Show, Debug
Str
    try_from_utf8(s: Slice[u8]) -> Result[Str, Utf8Error]  // a view of bytes as text
    unsafe from_utf8_unchecked(s: Slice[u8]) -> Str  // without the check
String
    new() -> String  // empty
    with_capacity(cap: usize) -> String  // [A] empty, with room for `cap` bytes
    from_str(s: Str) -> String  // [A] a copy
    try_from_utf8(move bytes: Bytes) -> Result[String, Utf8Error]  // keeps the memory of `bytes`
    capacity(self) -> usize  // the bytes there is room for
    as_str(self) -> Str  // a view
    into_bytes(move self) -> Bytes  // keeps the memory
    push(inout self, c: char)  // [G] adds a character
    push_str(inout self, s: Str)  // [G] adds a string
    clear(inout self)  // empties it, keeps the memory
    truncate(inout self, new_len: usize)  // cuts off the bytes from `new_len` on; stops the program inside a character
    uppercase(inout self)  // a to z only, in place
    lowercase(inout self)  // A to Z only, in place
    uppercased(self) -> String  // [A] a changed copy
    lowercased(self) -> String  // [A] a changed copy
    repeated(self, n: usize) -> String  // [A] `n` times in a row
    iter(self) -> Chars  // like `chars()`
    into_iter(move self) -> ListIntoIter[u8]  // gives the bytes
    is Copyable
built in: format strings
    to_string(self) -> String  // [A] `f"{a} {b:.2}".to_string()`
    write_format(inout self, f: Format)  // [G] adds to a `String`: `buf.write_format(f"{a}")`
Bytes
    new() -> Bytes  // empty
    with_capacity(cap: usize) -> Bytes  // [A] empty, with room for `cap`
    from_slice(s: Slice[u8]) -> Bytes  // [A] a copy
    len(self) -> usize  // the number of bytes
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the bytes there is room for
    push(inout self, b: u8)  // [G] adds a byte
    push_slice(inout self, s: Slice[u8])  // [G] adds bytes
    pop(inout self) -> Option[u8]  // takes the last one
    get(self, idx: usize) -> Option[u8]  // `None` out of range
    set(inout self, idx: usize, b: u8) requires idx < self.len()  // changes a byte
    clear(inout self)  // empties it, keeps the memory
    as_slice(self) -> Slice[u8]  // a view
    as_slice_mut(inout self) -> SliceMut[u8]  // a view to write to
    as_ptr(self) -> *u8  // for `unsafe` code
    iter(self) -> SliceIter[u8]  // gives `u8`
    iter_mut(inout self) -> SliceMutIter[u8]  // gives `MutElem[u8]`
    into_iter(move self) -> ListIntoIter[u8]  // gives `u8`
    is Copyable, Eq, Hash, Show, Debug, Index
enum Utf8Error: InvalidUtf8
CString
    from_str(s: Str) -> CString  // [A] a copy with a zero byte at the end
    as_ptr(self) -> *u8  // for a C function
    byte_len(self) -> usize  // without the zero byte
    is Copyable
functions
    unsafe cstr_to_string(p: *u8) -> String  // [A] a copy of a C string
```

## `Map`, `Set` and `Deque`

The keys of a `Map` and the elements of a `Set` are `Hash + Eq`. The order in them is not fixed. With `String` keys, `get`, `has_key`, `remove` and `contains` also take a `Str`.

```text
Map[K, V]
    new() -> Map[K, V]  // empty
    with_capacity(min_cap: usize) -> Map[K, V]  // [A] room for that many
    len(self) -> usize  // the number of keys
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // slots; it grows before all are used
    get(self, key: K) -> Option[lent V]  // the value of `key`
    has_key(self, key: K) -> bool  // `key` is there
    insert(inout self, move key: K, move val: V) -> Option[V]  // [G] sets a value, returns the old one
    update(inout self, move key: K, move default: V, f: fn(V) -> V)  // [G] sets `f(old value)`, or `f(default)` for a new key
    remove(inout self, key: K) -> Option[V]  // takes the value out
    clear(inout self)  // empties it, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    iter(self) -> MapIter[K, V]  // gives `(lent K, lent V)`
    iter_mut(inout self) -> MapIterMut[K, V]  // gives `(lent K, MutElem[V])`
    keys(self) -> MapKeys[K, V]  // gives `lent K`
    values(self) -> MapValues[K, V]  // gives `lent V`
    into_iter(move self) -> MapIntoIter[K, V]  // gives `(K, V)`
    is Copyable, Show, Debug
Set[T]
    new() -> Set[T]  // empty
    with_capacity(cap: usize) -> Set[T]  // [A] room for that many
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // slots
    contains(self, val: T) -> bool  // it is there
    insert(inout self, move val: T) -> bool  // [G] `false` if it was there
    remove(inout self, val: T) -> bool  // `false` if it was not there
    clear(inout self)  // empties it, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    union(self, other: Set[T]) -> UnionIter[T]  // gives those in one or both
    intersection(self, other: Set[T]) -> IntersectionIter[T]  // gives those in both
    difference(self, other: Set[T]) -> DifferenceIter[T]  // gives those only in `self`
    iter(self) -> SetIter[T]  // gives `lent T`
    into_iter(move self) -> SetIntoIter[T]  // gives `T`
    is Copyable, Show, Debug
Deque[T]
    new() -> Deque[T]  // empty
    with_capacity(cap: usize) -> Deque[T]  // [A] room for that many
    len(self) -> usize  // the number of elements
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // the elements there is room for
    push_back(inout self, move val: T)  // [G] adds at the end
    push_front(inout self, move val: T)  // [G] adds at the start
    pop_front(inout self) -> Option[T]  // takes the first one
    pop_back(inout self) -> Option[T]  // takes the last one
    front(self) -> Option[lent T]  // the first one
    back(self) -> Option[lent T]  // the last one
    get(self, i: usize) -> Option[lent T]  // `None` out of range
    value(self, i: usize) -> let T requires i < self.len()  // the element in place, to read
    value_mut(inout self, i: usize) -> inout T requires i < self.len()  // the element in place: `q.value_mut(i) += 1`
    clear(inout self)  // empties it, keeps the memory
    reserve(inout self, additional: usize)  // [G] makes room for that many more
    iter(self) -> DequeIter[T]  // gives `lent T`
    is Copyable, Show, Debug, Index
```

## Iterators

These are methods of what `iter()`, `into_iter()`, `keys()`, `chars()`, `split()` and the like return, and of your own types that are `Iter`.

```text
built in: any Iter
    map(f: fn(Item) -> B)  // gives `f(x)`
    filter(f: fn(Item) -> bool)  // gives those for which `f` is true
    enumerate()  // gives `(index, x)`
    zip(other: Iter)  // gives `(x, y)`, until one ends
    take(n: usize)  // the first `n`
    skip(n: usize)  // all but the first `n`
    chain(other: Iter)  // then those of `other`
    fold(init: B, f: fn(B, Item) -> B) -> B  // one value from all
    sum() -> Item  // of numbers
    count() -> usize  // how many
    any(f: fn(Item) -> bool) -> bool  // true for one
    all(f: fn(Item) -> bool) -> bool  // true for all
    find(f: fn(Item) -> bool) -> Option[Item]  // the first for which `f` is true
    collect() -> C  // [A] into the type asked for: `let ys: List[i64] = ...`; also `Set`, `Map`, `String`
SliceIter[T]
    rev(move self) -> SliceRevIter[T]  // from the end
    is Iter
ListIntoIter[T]
    rev(move self) -> ListIntoIter[T]  // from the end
    is Iter
SoaIter[T]
    rev(move self) -> SoaRevIter[T]  // from the end; of a `@soa` list
    is Iter
```

## `Simd` and `Mask`

See [chapter 23](23-simd-and-vector-for.md).

```text
built in: Simd[T, N]
    splat(v: T) -> Simd[T, N]  // `v` in every lane
    from(v0: T, v1: T, ...) -> Simd[T, N]  // `N` values
    load(xs: Slice[T], i: usize) -> Simd[T, N]  // `xs[i..i + N]`; also from a `List` or an array
    store(self, inout xs: List[T], i: usize)  // to `xs[i..i + N]`; also to a `SliceMut` or an array
    load_unchecked(xs: Slice[T], i: usize) -> Simd[T, N]  // `unsafe`, without a proof
    store_unchecked(self, inout xs: List[T], i: usize)  // `unsafe`, without a proof
    get(self, lane: usize) -> T  // one lane; `lane` is a constant
    set(self, lane: usize, v: T) -> Simd[T, N]  // a new vector with one lane changed; `lane` is a constant
    min(self, other: Simd[T, N]) -> Simd[T, N]  // in each lane; a number wins over a NaN, `self` over an equal one
    max(self, other: Simd[T, N]) -> Simd[T, N]  // the same
    min_fast(self, other: Simd[T, N]) -> Simd[T, N]  // floats only; `min`, but a NaN in `self` stays
    max_fast(self, other: Simd[T, N]) -> Simd[T, N]  // the same
    abs(self) -> Simd[T, N]  // in each lane
    sqrt(self) -> Simd[T, N]  // floats only
    floor(self) -> Simd[T, N]  // floats only
    ceil(self) -> Simd[T, N]  // floats only
    round(self) -> Simd[T, N]  // floats only; halves away from zero
    mul_add(self, b: Simd[T, N], c: Simd[T, N]) -> Simd[T, N]  // floats only; `self * b + c`, rounded once
    sum(self) -> T  // of all lanes; integers wrap
    product(self) -> T  // of all lanes
    reduce_min(self) -> T  // the smallest lane
    reduce_max(self) -> T  // the largest lane
    shuffle(self, i0: usize, i1: usize, ...) -> Simd[T, N]  // lane `k` is the old lane `ik`; `N` constants
    table_lookup_16(self, idx: Simd[u8, N]) -> Simd[u8, N]  // `u8` with 16 or 32 lanes; looks up in each 16 bytes, 0 for 16 and above
built in: Mask[T, N]
    any(self) -> bool  // at least one lane is true
    all(self) -> bool  // all are
    to_bitmask(self) -> u64  // bit `k` is lane `k`
    select(self, a: Simd[T, N], b: Simd[T, N]) -> Simd[T, N]  // `a` where true, else `b`
```

## Owners and memory

```text
Box[T]
    new(move val: T) -> Box[T]  // [A] one value on the heap
    value(self) -> let T  // the value in place, to read
    value_mut(inout self) -> inout T  // the value in place: `b.value_mut() += 1`
    get(self) -> lent T  // the value
    set(inout self, move val: T)  // replaces it
    into_inner(move self) -> T  // takes it out
    is Copyable, Show, Debug
Rc[T]
    new(move val: T) -> Rc[T]  // [A] a value with several owners in one thread
    clone(self) -> Rc[T]  // one more owner; `copy()` is the same
    downgrade(self) -> RcWeak[T]  // a pointer that does not keep it alive
    ptr_eq(self, other: Rc[T]) -> bool  // the same allocation
Arc[T]
    new(move val: T) -> Arc[T]  // [A] a value with several owners in several threads
    clone(self) -> Arc[T]  // one more owner; `copy()` is the same
    downgrade(self) -> ArcWeak[T]  // a pointer that does not keep it alive
    ptr_eq(self, other: Arc[T]) -> bool  // the same allocation
Rc[T], Arc[T]
    get(self) -> lent T  // the value, to read
    strong_count(self) -> usize  // owners
    weak_count(self) -> usize  // weak pointers
    is Copyable
RcWeak[T]
    new() -> RcWeak[T]  // points to nothing
    clone(self) -> RcWeak[T]  // one more
    upgrade(self) -> Option[Rc[T]]  // `None` if the value is gone
ArcWeak[T]
    new() -> ArcWeak[T]  // points to nothing
    clone(self) -> ArcWeak[T]  // one more
    upgrade(self) -> Option[Arc[T]]  // `None` if the value is gone
RcWeak[T], ArcWeak[T]
    strong_count(self) -> usize  // owners
    weak_count(self) -> usize  // weak pointers
    is Copyable
built in: Rc[T], Arc[T]
    with_ref(self, f: fn(T) -> R) -> R  // reads the value in place
    get_mut(inout self, f: fn(inout T) -> R) -> Option[R]  // changes it if there is no other owner
    make_mut(inout self, f: fn(inout T) -> R) -> R  // changes it, or [A] a copy if there is another owner
Region
    alloc[T](inout self, move val: T) -> RegionBox[T]  // [G] in the region
    alloc_id[T](inout self, move val: T) -> RegionId[T]  // [G] the same, with a handle that values in the region can hold
    alloc_slice[T: Copyable](inout self, len: usize, fill: T) -> SliceMut[T]  // [G] `len` elements
    get[T: Copyable](self, id: RegionId[T]) -> T  // a copy
    set[T](inout self, id: RegionId[T], move val: T)  // replaces it
    chunk_count(self) -> usize  // allocations it has made
    bytes_used(self) -> usize  // bytes given out
RegionBox[T]
    value(self) -> let T  // the value in place, to read
    value_mut(inout self) -> inout T  // the value in place
    get(self) -> lent T  // the value
    set(inout self, move val: T)  // replaces it
    as_ptr(self) -> *T  // for `unsafe` code
RegionId[T]
    invalid() -> RegionId[T]  // points to nothing
    is_valid(self) -> bool  // not `invalid()`
    is Copyable, Eq
Pool[T]
    new() -> Pool[T]  // empty
    with_capacity(cap: usize) -> Pool[T]  // [A] room for that many
    len(self) -> usize  // the values in it
    is_empty(self) -> bool  // `len() == 0`
    capacity(self) -> usize  // slots
    insert(inout self, move val: T) -> Handle[T]  // [G] adds a value; uses free slots again
    get(self, h: Handle[T]) -> Option[lent T]  // `None` if it was removed
    set(inout self, h: Handle[T], move val: T) -> bool  // `false` if it was removed
    is_alive(self, h: Handle[T]) -> bool  // it was not removed
    remove(inout self, h: Handle[T]) -> Option[T]  // takes it out
built in: Pool[T]
    with_mut(inout self, h: Handle[T], f: fn(inout T) -> R) -> Option[R]  // changes a value in place; `with_ref` reads it
Handle[T]
    invalid() -> Handle[T]  // points to nothing
    index(self) -> u32  // its slot
    generation(self) -> u32  // tells it from older handles of the same slot
    is Copyable, Eq, Hash
```

## Threads

See chapters [18](18-threads-and-sync.md) and [19](19-parallelism-and-task-groups.md). The methods of locks and atomics take `self`, so no `var` is needed to share one.

```text
functions
    thread_scope(f: fn(ThreadScope))  // [A] waits for all threads started in it
    channel[T](cap: usize) -> (Sender[T], Receiver[T])  // [A] room for `cap` values; 0: no limit
built in: thread functions
    thread_spawn(f: fn() -> T) -> JoinHandle[T]  // [A] starts a thread with a `fn[move x]() { ... }`
    par_set_threads(n: usize)  // threads for `par for` and `task_group`
    par_num_threads() -> usize  // how many those are
JoinHandle[T]
    join(move self) -> T  // waits for the thread; a drop waits too
ThreadScope  // in `thread_scope`
TaskGroup  // in `task_group g { ... }`
built in: ThreadScope
    spawn(self, f: fn())  // [A] starts a thread that can read the variables around it
built in: TaskGroup
    start(self, f: fn())  // [A] starts a task on the threads of `par for`
Mutex[T]
    new(move val: T) -> Mutex[T]  // unlocked
    lock(self) -> MutexGuard[T]  // waits; unlocks when the guard is dropped
    try_lock(self) -> Option[MutexGuard[T]]  // `None` if it is locked
    into_inner(move self) -> T  // takes the value out
MutexGuard[T], RwLockWriteGuard[T]
    value(self) -> let T  // the value in place, to read
    value_mut(inout self) -> inout T  // the value in place: `g.value_mut() += 1`
    swap(inout self, move val: T) -> T  // puts a value in, returns the old one
RwLock[T]
    new(move val: T) -> RwLock[T]  // [A] unlocked
    read(self) -> RwLockReadGuard[T]  // waits for a writer; several can read
    write(self) -> RwLockWriteGuard[T]  // waits for all others
    into_inner(move self) -> T  // takes the value out
RwLockReadGuard[T]
    value(self) -> let T  // the value in place, to read
Condvar
    new() -> Condvar  // nobody waits
    wait[T](self, inout guard: MutexGuard[T])  // unlocks, sleeps, locks again; call it in a `while`
    notify_one(self)  // wakes one
    notify_all(self)  // wakes all
Sender[T]
    send(self, move val: T) -> Result[(), SendError]  // waits if it is full; [G] without a limit
    close(inout self)  // ends the channel for all senders
    clone(self) -> Sender[T]  // one more
Receiver[T]
    recv(self) -> Result[T, RecvError]  // waits; an error when it is closed and empty
    try_recv(self) -> Result[T, TryRecvError]  // does not wait
    clone(self) -> Receiver[T]  // one more
enum SendError: Disconnected
enum RecvError: Disconnected
enum TryRecvError: Empty, Disconnected
enum Ordering: Relaxed, Acquire, Release, AcqRel, SeqCst
AtomicI64
    new(v: V) -> AtomicI64  // `V` is `i64`
AtomicU64
    new(v: V) -> AtomicU64  // `V` is `u64`
AtomicUsize
    new(v: V) -> AtomicUsize  // `V` is `usize`
AtomicBool
    new(v: V) -> AtomicBool  // `V` is `bool`
AtomicPtr[T]
    new(p: V) -> AtomicPtr[T]  // `V` is `*T`
    store(self, p: V, ord: Ordering)  // writes
    swap(self, p: V, ord: Ordering) -> V  // writes, returns the old value
AtomicI64, AtomicU64, AtomicUsize, AtomicBool
    store(self, v: V, ord: Ordering)  // writes
    swap(self, v: V, ord: Ordering) -> V  // writes, returns the old value
AtomicI64, AtomicU64, AtomicUsize, AtomicBool, AtomicPtr[T]
    load(self, ord: Ordering) -> V  // reads
    compare_exchange(self, current: V, new: V, success: Ordering, failure: Ordering) -> Result[V, V]  // writes `new` if it holds `current`: `Ok(old)`, else `Err(old)`
AtomicI64, AtomicU64, AtomicUsize
    fetch_add(self, v: V, ord: Ordering) -> V  // adds, returns the old value
    fetch_sub(self, v: V, ord: Ordering) -> V  // subtracts, returns the old value
```

## Traits and pointers

`@derive` writes `Eq`, `Ord`, `Hash`, `Show`, `Debug` and `Copyable` for a type.

```text
trait Copyable: copy(self) -> Self
trait Copy  // copied by use
trait Eq: eq(self, rhs: Self) -> bool  // == !=
trait Ord: lt(self, rhs: Self) -> bool  // < <= > >=
trait Hash: hash(self) -> u64
trait Show: show(self, inout buf: String)  // {x}
trait Debug: debug(self, inout buf: String)  // {x:?}
trait Drop: drop(inout self)
trait Iter: type Item; next(inout self) -> Option[Item]
trait Index: type Idx; type Output; index(self, idx: Idx) -> Output  // x[i]
trait Add: add(self, rhs: Self) -> Self  // +
trait Sub: sub(self, rhs: Self) -> Self  // -
trait Mul: mul(self, rhs: Self) -> Self  // *
trait Div: div(self, rhs: Self) -> Self  // /
trait Rem: rem(self, rhs: Self) -> Self  // %
trait Neg: neg(self) -> Self  // -x
trait Not: not(self) -> Self  // !x
trait BitAnd: bitand(self, rhs: Self) -> Self  // &
trait BitOr: bitor(self, rhs: Self) -> Self  // |
trait BitXor: bitxor(self, rhs: Self) -> Self  // ^
trait Shl: shl(self, rhs: Self) -> Self  // <<
trait Shr: shr(self, rhs: Self) -> Self  // >>
trait Sendable  // may move to another thread
trait Sync  // may be read by several threads
trait SimdElem  // may be in a `Simd`
UnsafeCell[T]
    new(move value: T) -> UnsafeCell[T]  // may change behind a shared reference
    get(self) -> *T  // the address of the value
    into_inner(move self) -> T  // takes the value out
built in: *T
    null() -> *T  // `Ptr[T].null()`
    from_addr(addr: usize) -> *T  // `Ptr[T].from_addr(a)`
    is_null(self) -> bool  // no address
    addr(self) -> usize  // the address as a number
    cast[U](self) -> *U  // the same address
    read(self) -> T  // `unsafe`
    write(self, move val: T)  // `unsafe`
    offset(self, count: isize) -> *T  // `unsafe`; in elements
built in: pointer functions
    ptr_of(inout x: T) -> *T  // the address of a variable
built in: env
    args() -> List[String]  // [A] `env.args()`, like `io.args()`
```

## The built-in names in use

```ks
@test
fn test_numbers_and_text() {
    assert(7u8.to_i64() == 7 && 300.try_to_u8().is_none() && 300.wrapping_to_u32() == 300u32)
    assert(sqrt(2.25).truncated_to_i32() == 1i32)
    assert(env.args().len() > 0)
    var buf = String.new()
    buf.write_format(f"{1}-{2}")
    assert(buf == f"{1}-2".to_string())
    if buf.is_empty() {
        cold_path()
    }
}

fn half(comptime n: i64) -> i64 {
    if n % 2 != 0 {
        compile_error("an odd number")
    }
    n / 2
}

@test
fn test_comptime() {
    assert(half(8) == 4)
}

@test
fn test_iterators() {
    let a = List[i64].filled(3, 2)
    let b: List[i64] = a.iter().map(fn(x) => x + 1).chain(a.iter()).skip(1usize).take(3usize).collect()
    assert(b.iter().filter(fn(x) => x == 3).count() == 2 && b.iter().sum() == 8)
    assert(b.iter().zip(a.iter()).fold(0, fn(s, p) => s + p.0 * p.1) == 16)
    assert(b.iter().any(fn(x) => x == 2) && !b.iter().all(fn(x) => x == 2))
    assert(b.iter().find(fn(x) => x < 3).unwrap() == 2)
    for (i, x) in b.iter().enumerate() {
        assert(x == (if i < 2 { 3 } else { 2 }))
    }
}

@test
fn test_simd() {
    var xs: Array[f64, 4] = Array.filled(1.5)
    assert(xs.len() == 4 && !xs.is_empty())
    let a = Simd[f64, 4].load(xs, 0)
    let b = Simd[f64, 4].from(1.0, -2.0, 3.0, -4.0)
    b.abs().sqrt().floor().ceil().round().store(&xs, 0)
    assert(xs[0] == 1.0 && xs[3] == 2.0)
    let one = Simd[f64, 4].splat(1.0)
    assert(a.mul_add(one, one).get(2) == 2.5 && one.set(1, 5.0).product() == 5.0)
    assert(a.min(b).reduce_min() == -4.0 && a.max(b).reduce_max() == 3.0 && b.sum() == -2.0)
    assert(a.min_fast(b).get(1) == -2.0 && a.max_fast(b).get(1) == 1.5)
    assert(b.shuffle(3, 2, 1, 0).get(0) == -4.0)
    let up = b > one
    assert(up.any() && !up.all() && up.to_bitmask() == 4u64 && up.select(b, one).sum() == 6.0)
    unsafe {
        Simd[f64, 4].load_unchecked(xs, 0).store_unchecked(&xs, 0)
    }
    let table = Simd[u8, 16].splat(7u8)
    assert(table.table_lookup_16(Simd[u8, 16].splat(16u8)).reduce_max() == 0u8)
}

@test
fn test_owners_and_pointers() {
    var a = Rc.new(1)
    assert(a.get_mut(fn(inout x) { x += 1 }).is_some())
    a.make_mut(fn(inout x) { x += 1 })
    assert(a.with_ref(fn(x) => x) == 3)
    var pool = Pool[i64].new()
    let h = pool.insert(4)
    let _ = pool.with_mut(h, fn(inout x) { x += 1 })
    assert(pool.get(h).unwrap() == 5)

    var n = 6
    let p = ptr_of(&n)
    unsafe {
        p.offset(0isize).write(p.read() + 1)
    }
    assert(n == 7 && !p.is_null() && Ptr[i64].null().is_null())
    assert(Ptr[i64].from_addr(p.addr()).cast[u8]().addr() == p.addr())
}

@test
fn test_threads() {
    par_set_threads(2usize)
    assert(par_num_threads() == 2)
    let hits = AtomicI64.new(0)
    thread_scope(fn(s: ThreadScope) {
        s.spawn(fn() {
            let _ = hits.fetch_add(1, Ordering.Relaxed)
        })
    })
    task_group g {
        g.start(fn() {
            let _ = hits.fetch_add(1, Ordering.Relaxed)
        })
    }
    assert(hits.load(Ordering.SeqCst) == 2 && thread_spawn(fn() => 5).join() == 5)

    var xs = List[i64].filled(4, 1)
    par for (i, part) in xs.chunks_mut(2usize) {
        for x in part.iter_mut() {
            x.set(i.wrapping_to_i64())
        }
    }
    let ends: Array[usize, 3] = [0, 1, 4]
    par for part in xs.split_at_offsets_mut(ends) {
        part.sort()
    }
    assert(xs.iter().sum() == 2)
}
```
