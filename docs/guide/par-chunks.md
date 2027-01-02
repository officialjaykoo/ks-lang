# Parallel parts of a list

`chunks_mut` and `split_at_offsets_mut` in `par for`.

- `xs.chunks_mut(size)` gives parts of the same size; the last one may be shorter. A size of 0 stops the program.
- `xs.split_at_offsets_mut(offsets)` gives the parts `xs[offsets[i]..offsets[i + 1]]`. The offsets are checked once, before the loop.
- `for part in`, or `for (i, part) in` with the number of the part. The body cannot use `xs` itself (E0034).

```pado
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

<!-- also: chunks -->
