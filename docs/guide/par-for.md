# Parallel loops

`par for`: a loop on all cores.

The threads are started once, one for each core, or as many as `PADO_THREADS` or `par_set_threads(n)` say. The compiler proves that no two steps write the same element (E0034):

- `out[i]`, or `out[i * stride + j]` in an inner `for j in 0..stride`. `stride` is a literal or a value from outside the loop, the same for all uses of the list.
- The body may read a list that it writes only at its own elements. Different fields are separate: `s.a[i] = s.b[i + 1usize]` is fine.
- Atomics and locks can be used by all steps.
- **When it pays:** if the whole loop takes about 100 µs or more. Measured with steps of 100 ns on 6 threads: **0.5x** with 20 steps, **1x** with 1,000, **4.6x** with 100,000. If loops are inside each other, put `par` on the outer one.
- `par for(grain: 64)` does not split parts of 64 steps or fewer; rarely needed, as threads take parts from each other: no grain that was tried was faster than none.

For a part of a list for each step see [par-chunks](par-chunks.md), for sums see [par-reduce](par-reduce.md).

```pado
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

<!-- also: parallel, par, openmp, rayon -->
