// Problem 11: Graph BFS (CSR graph, deterministic generator, level-synchronous BFS).
// Rust-safe: rayon parallel frontier + Vec<AtomicI64>, zero unsafe.

use rayon::prelude::*;
use std::sync::atomic::{AtomicI64, Ordering};

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn build_csr(num_nodes: usize) -> (Vec<usize>, Vec<u32>) {
    let mut offsets = Vec::with_capacity(num_nodes + 1);
    offsets.push(0);
    let mut total_edges: usize = 0;
    for u in 0..num_nodes {
        let deg = 4 + ((splitmix64(u as u64 + 1) & 7) as usize);
        total_edges += deg;
        offsets.push(total_edges);
    }
    let mut edges = Vec::with_capacity(total_edges);
    for u in 0..num_nodes {
        let start = offsets[u];
        let end = offsets[u + 1];
        let base = (u as u64).wrapping_mul(16).wrapping_add(0x1234_5678);
        for k in 0..(end - start) {
            let h = splitmix64(base.wrapping_add(k as u64));
            let v = (h as usize) % num_nodes;
            edges.push(v as u32);
        }
    }
    (offsets, edges)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num_nodes: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50_000);
    let num_sources: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(8);

    let (offsets, edges) = build_csr(num_nodes);
    let dist: Vec<AtomicI64> = (0..num_nodes).map(|_| AtomicI64::new(-1)).collect();

    let mut total_visited: i64 = 0;
    let mut total_dist_sum: i64 = 0;
    let mut total_weighted: u64 = 0;
    let mut total_levels: i64 = 0;

    for src in 0..num_sources {
        dist.par_chunks(4096).for_each(|chunk| {
            for d in chunk {
                d.store(-1, Ordering::Relaxed);
            }
        });

        let start_node = src % num_nodes;
        dist[start_node].store(0, Ordering::Relaxed);
        let mut frontier: Vec<u32> = vec![start_node as u32];
        let mut depth: i64 = 0;

        while !frontier.is_empty() {
            let next_depth = depth + 1;
            let next_frontier: Vec<u32> = if frontier.len() < 256 {
                let mut next = Vec::new();
                for &u32_id in &frontier {
                    let u = u32_id as usize;
                    let s = offsets[u];
                    let e = offsets[u + 1];
                    for &v32 in &edges[s..e] {
                        let v = v32 as usize;
                        if dist[v].load(Ordering::Relaxed) == -1
                            && dist[v]
                                .compare_exchange(-1, next_depth, Ordering::Relaxed, Ordering::Relaxed)
                                .is_ok()
                        {
                            next.push(v32);
                        }
                    }
                }
                next
            } else {
                let chunk_size = (frontier.len() / 64).max(256);
                let buckets: Vec<Vec<u32>> = frontier
                    .par_chunks(chunk_size)
                    .map(|chunk| {
                        let mut local = Vec::with_capacity(chunk.len() * 2);
                        for &u32_id in chunk {
                            let u = u32_id as usize;
                            let s = offsets[u];
                            let e = offsets[u + 1];
                            for &v32 in &edges[s..e] {
                                let v = v32 as usize;
                                if dist[v].load(Ordering::Relaxed) == -1
                                    && dist[v]
                                        .compare_exchange(
                                            -1,
                                            next_depth,
                                            Ordering::Relaxed,
                                            Ordering::Relaxed,
                                        )
                                        .is_ok()
                                {
                                    local.push(v32);
                                }
                            }
                        }
                        local
                    })
                    .collect();
                let total_next: usize = buckets.iter().map(|b| b.len()).sum();
                let mut next = Vec::with_capacity(total_next);
                for b in buckets {
                    next.extend_from_slice(&b);
                }
                next
            };
            frontier = next_frontier;
            depth = next_depth;
        }

        total_levels += depth;
        for (i, d_atom) in dist.iter().enumerate() {
            let d = d_atom.load(Ordering::Relaxed);
            if d >= 0 {
                total_visited += 1;
                total_dist_sum += d;
                total_weighted = total_weighted.wrapping_add((i as u64).wrapping_mul(d as u64));
            }
        }
    }

    println!(
        "visited={} dist_sum={} levels={} checksum={}",
        total_visited, total_dist_sum, total_levels, total_weighted
    );
}
