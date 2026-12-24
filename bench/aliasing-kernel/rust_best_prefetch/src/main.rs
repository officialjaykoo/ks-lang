// Problem 12 with prefetch (Rust-best): the method of aliasing-kernel-prefetch.ks, unsafe disjoint &mut references + rayon.

use rayon::prelude::*;
use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};

#[derive(Clone, Copy)]
struct Node {
    val: f64,
    vel: f64,
    acc: f64,
    mass: f64,
}

#[derive(Clone, Copy)]
struct Edge {
    u: usize,
    v: usize,
    k: f64,
}

fn relax_pair(a: &mut Node, b: &mut Node, k: f64) {
    let diff = a.val - b.val;
    let force = k * diff + 0.001 * (a.vel - b.vel);
    a.acc -= force / a.mass;
    b.acc += force / b.mass;
    a.val += 0.0001 * a.acc;
    b.val += 0.0001 * b.acc;
    a.vel = 0.999 * a.vel + 0.0001 * a.acc;
    b.vel = 0.999 * b.vel + 0.0001 * b.acc;
}

fn run_graph(seed: u64, num_nodes: usize, num_edges: usize, iters: usize) -> f64 {
    let mut nodes = Vec::with_capacity(num_nodes);
    for i in 0..num_nodes {
        nodes.push(Node {
            val: ((i % 97) as f64) * 0.01 - 0.5,
            vel: 0.0,
            acc: 0.0,
            mass: 1.0 + ((i % 13) as f64) * 0.1,
        });
    }

    let mut edges = Vec::with_capacity(num_edges);
    let mut rng: u64 = seed;
    for _ in 0..num_edges {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let u = (rng as usize) % num_nodes;
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        let mut v = (rng as usize) % num_nodes;
        if v == u {
            v = (u + 1) % num_nodes;
        }
        let k = 0.01 + ((rng & 0xFF) as f64) * 0.0001;
        edges.push(Edge { u, v, k });
    }

    let ptr = nodes.as_mut_ptr();
    for _ in 0..iters {
        for (i, e) in edges.iter().enumerate() {
            if let Some(next) = edges.get(i + 16) {
                // SAFETY: both indices are < num_nodes.
                unsafe {
                    _mm_prefetch::<_MM_HINT_T0>(ptr.add(next.u).cast());
                    _mm_prefetch::<_MM_HINT_T0>(ptr.add(next.v).cast());
                }
            }
            // SAFETY: e.u < num_nodes, e.v < num_nodes, and e.u != e.v.
            unsafe {
                let a = &mut *ptr.add(e.u);
                let b = &mut *ptr.add(e.v);
                relax_pair(a, b, e.k);
            }
        }
    }

    let mut checksum = 0.0;
    for node in &nodes {
        checksum += node.val * node.mass + node.vel;
    }
    checksum
}

fn main() {
    let iters: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(5);
    let num_graphs: usize = 8;
    let num_nodes = 100_000;
    let num_edges = 400_000;

    let results: Vec<f64> = (0..num_graphs)
        .into_par_iter()
        .map(|g| {
            let seed = 0x9E37_79B9_7F4A_7C15u64 ^ ((g as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
            run_graph(seed, num_nodes, num_edges, iters)
        })
        .collect();

    let mut total = 0.0;
    for c in results {
        total += c;
    }
    println!("{:.9}", total);
}
