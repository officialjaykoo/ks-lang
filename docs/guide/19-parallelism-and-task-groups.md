# Chapter 19: Data Parallelism (`par for`) and `task_group`

KS-Lang includes a lazily started, Chase-Lev work-stealing thread pool shared by `par for` and `task_group`. By default it sizes itself to the machine's CPU count; you can override the thread count via `KS_THREADS=<N>` in the environment or `par_set_threads(n: usize)` in code, and query it with `par_num_threads() -> usize`.

## Parallel Loops (`par for`)

`par for` executes iterations across the worker pool while statically proving at compile time that iterations cannot race (`E0034`):

- Reading `Sync` outer variables is allowed.
- Writing to an outer `Array[T, N]`, `SliceMut[T]`, or `List[T]` is allowed only when the compiler proves the index is disjoint across iterations: `out[i]` or `out[i * stride + j]` (where `j` is bounded by an inner `for j in 0..stride` loop).
- `stride` is a literal or a value made outside the loop, and every access to that list uses the same one. If it is not a small literal, the loop checks once, before it starts, that `i * stride` cannot overflow.
- The body may read the list it writes only at the iteration's own elements, also through a view. Different fields are separate: `s.a[i] = s.b[i + 1usize]` is allowed.
- Synchronized shared writes may go through `Atomic*`, `Mutex[T]`, or `RwLock[T]`.
- Optional grain size can be specified with `par for(grain: 64) i in 0..n { ... }`.

```ks
fn main() {
    par_set_threads(4usize)

    var squares: Array[i64, 256] = Array.filled(0)
    par for(grain: 32) i in 0..256 {
        let v = i.wrapping_to_i64()
        squares[i] = v * v
    }

    assert(squares[0] == 0)
    assert(squares[10] == 100)
    assert(squares[255] == 65025)
}
```

## Disjoint Mutable Chunks (`chunks_mut` and `split_at_offsets_mut`)

When each parallel iteration owns a contiguous mutable slice of a `var` / `inout` `List[T]`, `SliceMut[T]`, or `Array[T, N]`, iterate its disjoint chunks directly without copying:

- `xs.chunks_mut(chunk_size)` splits `xs` into non-overlapping `SliceMut[T]` chunks of length `chunk_size` (the last chunk may be shorter; `chunk_size == 0` traps).
- `xs.split_at_offsets_mut(offsets)` splits `xs` into uneven non-overlapping `SliceMut[T]` chunks `xs[offsets[i]..offsets[i + 1]]` (monotonicity and bounds are validated once before spawning).
- Bind either `chunk` or `(idx, chunk)` where `idx: usize` is the chunk index. Direct reads or writes to the chunked source container inside the `par for` body are rejected (`E0034`).

```ks
fn main() {
    par_set_threads(4usize)

    var xs = List[i64].with_capacity(8usize)
    for i in 0..8 {
        xs.push(8 - i)
    }

    let offs: Array[usize, 3] = [0usize, 4usize, 8usize]
    par for(grain: 1) (b, bucket) in xs.split_at_offsets_mut(offs) {
        bucket.sort_unstable()
        if b == 0usize {
            assert(bucket[checked 0usize] == 5)
        }
    }

    assert(xs.len() == 8)
    assert(xs[0usize] == 5 && xs[3usize] == 8)
    assert(xs[4usize] == 1 && xs[7usize] == 4)
}
```

## Parallel Reductions (`reduce`)

Use `reduce(op: init)` on a `par for` over a range or slice/array/list. Each worker accumulates into a private per-chunk value (letting LLVM auto-vectorize the chunk loop), and `init` and the chunk results are combined left-to-right. `init` counts once, whatever the number of chunks.

The number of chunks depends on the threads and on what they are doing, so the operator has to be associative. Float `+` and `*` are not quite: the last digits of the result can differ between runs. Use one thread or a plain loop where they must not.

The reduced value must be a `Copy` type. As in a plain `for`, an element that is not `Copy` is only lent to the body, so moving it out is an error (`E0011`).

Built-in associative ops are `+`, `*`, `min`, and `max`, or you can supply any associative `fn(T, T) -> T`:

```ks
fn main() {
    var xs = List[i64].with_capacity(1000usize)
    for i in 1..1001 {
        xs.push(i)
    }

    let total = par for x in xs.as_slice() reduce(+: 0) {
        x
    }
    let hi = par for x in xs reduce(max: 0) {
        x
    }
    let fact = par for i in 1..11 reduce(fn(a: i64, b: i64) -> i64 { a * b }: 1) {
        i
    }

    assert(total == 500500)
    assert(hi == 1000)
    assert(fact == 3628800)
}
```

## Structured Fork-Join (`task_group`)

`task_group g { ... }` runs tasks started via `g.start(fn() { ... })` on the same work-stealing pool and waits for every task to finish before leaving the block. The waiting thread helps with tasks from inside the group, and never with others, so nested groups and `par for` loops do not deadlock, even with a lock held around them. Their bodies must not take that same lock.

`TaskGroup` is second-class (`E0024`) and enforces the same `Sendable`/`Sync` rules as `thread_scope` (`E0033`): `let` captures must be `Sync`, `move` captures must be `Sendable`, and `&` mutable captures are rejected.

A task may run until its block ends, so changing, moving or dropping what it captured before then is rejected too (`E0033`).

```ks
fn main() {
    let total = AtomicI64.new(0)

    task_group g {
        for i in 1..9 {
            let v = i
            g.start(fn[move v]() {
                let _ = total.fetch_add(v * v, Ordering.Relaxed)
            })
        }
    }

    assert(total.load(Ordering.SeqCst) == 204)
}
```
