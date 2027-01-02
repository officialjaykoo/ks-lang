# Matrices

`matmul_add`: a product of matrices, 3x to 60x three loops.

`std.matmul.matmul_add` adds `a * b` to `c`. It copies parts of both into an order that fits the caches, and multiplies them with vector instructions. A matrix is one `List[f64]`, row after row: element `(i, j)` is `xs[i * columns + j]`.

- **Use it** from 8 by 8 on. For 3 by 3 or 4 by 4 write the sums out.
- **Not** a `List[List[f64]]`: each row is memory of its own.
- **Measured** against three loops with the sum inside: **3x** for 8 by 8, **16x** for 64 by 64, **61x** for 512 by 512. Against loops in the best order, `i`, `k`, `j`: **1.7x**, **2.7x**, **3.8x**.

```pado
use std.matmul.matmul_add

// `a` has `m` rows and `k` columns, `b` has `k` rows and `n` columns; row after row in one list.
fn product(m: usize, k: usize, n: usize, a: Slice[f64], b: Slice[f64]) -> List[f64] {
    assert(m > 0 && k > 0 && n > 0 && a.len() == m * k && b.len() == k * n)
    var c = List[f64].filled(m * n, 0.0)
    var work = List[f64].new()
    matmul_add(m, k, n, a, k, b, n, c.as_slice_mut(), n, &work)
    c
}

@test
fn test_product() {
    let c = product(2, 3, 1, [1.0, 2.0, 3.0, 4.0, 5.0, 6.0][..], [1.0, 0.0, 2.0][..])
    assert(c[..] == [7.0, 16.0][..])
}
```

`work` is memory that it needs: keep one `List` for many products. The strides (`k`, `n`, `n` here) are the lengths of the rows in memory, so a part of a larger matrix works too. It runs on one thread; for more, give each step of a `par for` some rows of `c`.

<!-- also: matmul, blas, gemm, linear-algebra, numpy -->
