// Rust-best for `binary-trees`: the same trees, each node allocated on its own from an arena, and one arena
// per depth, whose memory the next tree uses again. A node is two indices of 32 bits.

use rayon::prelude::*;

#[derive(Clone, Copy)]
struct Node {
    left: u32,
    right: u32,
}

/// No child; index 0 of an arena is a leaf.
const NONE: u32 = 0;

struct Arena {
    nodes: Vec<Node>,
}

impl Arena {
    /// Room for one tree of this depth.
    fn new(depth: u32) -> Arena {
        Arena { nodes: Vec::with_capacity(2 << depth) }
    }

    #[inline(always)]
    fn alloc(&mut self, left: u32, right: u32) -> u32 {
        let i = self.nodes.len();
        debug_assert!(i < self.nodes.capacity());
        // SAFETY: a tree of depth `d` has `(2 << d) - 1` nodes, and `new` has room for them.
        unsafe {
            self.nodes.as_mut_ptr().add(i).write(Node { left, right });
            self.nodes.set_len(i + 1);
        }
        i as u32
    }

    fn make(&mut self, depth: u32) -> u32 {
        if depth == 1 {
            let left = self.alloc(NONE, NONE);
            let right = self.alloc(NONE, NONE);
            return self.alloc(left, right);
        }
        let left = self.make(depth - 1);
        let right = self.make(depth - 1);
        self.alloc(left, right)
    }

    /// The nodes of the tree. The first node is a leaf, so only `right` tells an inner node.
    fn check(&self, i: u32) -> i64 {
        // SAFETY: `make` gives only indices of nodes.
        let n = unsafe { *self.nodes.get_unchecked(i as usize) };
        if n.right == NONE { 1 } else { 1 + self.check(n.left) + self.check(n.right) }
    }

    fn tree(&mut self, depth: u32) -> i64 {
        self.nodes.clear();
        let root = self.make(depth);
        self.check(root)
    }
}

fn main() {
    let n: u32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let min_depth = 4;
    let max_depth = n.max(min_depth + 2);
    assert!(max_depth < 30);

    let stretch = max_depth + 1;
    println!("stretch tree of depth {stretch}\t check: {}", Arena::new(stretch).tree(stretch));

    let mut long = Arena::new(max_depth);
    let long_root = long.make(max_depth);

    let depths: Vec<u32> = (min_depth..=max_depth).step_by(2).collect();
    let results: Vec<(u32, u32, i64)> = depths
        .into_par_iter()
        .map(|depth| {
            let iterations = 1 << (max_depth - depth + min_depth);
            let mut arena = Arena::new(depth);
            (iterations, depth, (0..iterations).map(|_| arena.tree(depth)).sum())
        })
        .collect();
    for (iterations, depth, sum) in results {
        println!("{iterations}\t trees of depth {depth}\t check: {sum}");
    }
    println!("long lived tree of depth {max_depth}\t check: {}", long.check(long_root));
}
