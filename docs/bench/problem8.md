# Problem 8: Aliasing Kernel

## Shape

A graph/mesh relaxation loop over `100,000` nodes and `400,000` edges `(u, v, k)` with `u != v`.
On every iteration, each edge updates both endpoint `Node`s in place via `relax_pair(a, b, k)`:

- Reads `a.val`, `b.val`, `a.vel`, `b.vel`, `a.mass`, `b.mass`
- Updates `a.acc`, `b.acc`, `a.val`, `b.val`, `a.vel`, `b.vel`

## Why safe Rust cannot get `noalias` here

In Rust's aliasing model (Tree Borrows, PLDI 2025), obtaining two simultaneous `&mut Node` references into the same `Vec<Node>` is disallowed in safe code without `split_at_mut` or interior mutability:

1. **`RefCell<Node>` (`Rust-safe`):** Storing `Vec<RefCell<Node>>` and calling `nodes[u].borrow_mut()` and `nodes[v].borrow_mut()` wraps each `Node` in `UnsafeCell`. Because `UnsafeCell` permits interior mutability, the compiler cannot emit `noalias` on `&RefCell<Node>`, and every edge pays runtime borrow-flag checks and writes plus bounds checks.
2. **Index-based `&mut [Node]`:** Passing `(nodes: &mut [Node], u, v)` gives LLVM only a single slice pointer; without proving `u != v` at compile time, LLVM must treat `nodes[u]` and `nodes[v]` as potentially aliasing and reload fields after stores.
3. **`split_at_mut`:** Adds a branch (`u < v` vs `u > v`), an equality panic check (`u == v`), and two bounds checks per edge.

`Rust-best` uses `unsafe` (`nodes.as_mut_ptr().add(u/v)`) to materialize two disjoint `&mut Node` references (`noalias`) with zero bounds or borrow checks. KS-Lang (Stage 2+) provides the same `noalias` guarantee in safe code via second-class `inout` exclusivity checks.
