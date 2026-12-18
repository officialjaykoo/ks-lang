// Problem 10: binary-trees (Benchmarks Game).
// Rust-safe: bumpalo::Bump arena + rayon parallel depth loop, zero unsafe.

use bumpalo::Bump;
use rayon::prelude::*;

struct Tree<'a> {
    children: Option<(&'a Tree<'a>, &'a Tree<'a>)>,
}

fn make_tree<'a>(arena: &'a Bump, depth: i32) -> &'a Tree<'a> {
    if depth == 0 {
        arena.alloc(Tree { children: None })
    } else {
        let left = make_tree(arena, depth - 1);
        let right = make_tree(arena, depth - 1);
        arena.alloc(Tree {
            children: Some((left, right)),
        })
    }
}

fn check_tree(node: &Tree<'_>) -> i64 {
    match node.children {
        None => 1,
        Some((left, right)) => 1 + check_tree(left) + check_tree(right),
    }
}

fn main() {
    let n: i32 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);

    let min_depth: i32 = 4;
    let max_depth: i32 = if min_depth + 2 > n { min_depth + 2 } else { n };
    let stretch_depth = max_depth + 1;

    {
        let arena = Bump::new();
        let stretch = make_tree(&arena, stretch_depth);
        println!(
            "stretch tree of depth {}\t check: {}",
            stretch_depth,
            check_tree(stretch)
        );
    }

    let long_arena = Bump::new();
    let long_lived = make_tree(&long_arena, max_depth);

    let depths: Vec<i32> = (min_depth..=max_depth).step_by(2).collect();
    let results: Vec<(i32, i32, i64)> = depths
        .into_par_iter()
        .map(|depth| {
            let iterations: i32 = 1 << (max_depth - depth + min_depth);
            let mut sum: i64 = 0;
            for _ in 0..iterations {
                let arena = Bump::new();
                let tree = make_tree(&arena, depth);
                sum += check_tree(tree);
            }
            (iterations, depth, sum)
        })
        .collect();

    for (iterations, depth, sum) in results {
        println!("{}\t trees of depth {}\t check: {}", iterations, depth, sum);
    }

    println!(
        "long lived tree of depth {}\t check: {}",
        max_depth,
        check_tree(long_lived)
    );
}
