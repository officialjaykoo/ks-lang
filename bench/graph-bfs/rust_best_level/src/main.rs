// Rust-best for `graph-bfs`: the same level-synchronous top-down BFS. Distances are bytes, offsets have 32
// bits, what the next nodes need is prefetched, and a node is entered without a branch.
//
// No compare-exchange: two threads that find a node in the same level store the same distance, and at worst
// both add it to the next frontier, which changes no distance.

use rayon::prelude::*;
use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

const NOT_SEEN: u8 = 255;
/// Frontier nodes between the prefetch of an offset, of the edges, and their use.
const OFFSETS_AHEAD: usize = 32;
const EDGES_AHEAD: usize = 16;

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn build_csr(n: usize) -> (Vec<u32>, Vec<u32>) {
    let mut offsets = Vec::with_capacity(n + 1);
    offsets.push(0u32);
    let mut m = 0usize;
    for u in 0..n {
        m += 4 + (splitmix64(u as u64 + 1) & 7) as usize;
        offsets.push(m as u32);
    }
    assert!(m < 1 << 32);
    // `h % n` with a multiplication: the quotient from `inv` is right or 1 too small.
    let inv = u64::MAX / n as u64;
    let mut edges = Vec::with_capacity(m);
    for u in 0..n {
        let base = (u as u64).wrapping_mul(16).wrapping_add(0x1234_5678);
        for k in 0..offsets[u + 1] - offsets[u] {
            let h = splitmix64(base.wrapping_add(k as u64));
            let q = ((h as u128 * inv as u128) >> 64) as u64;
            let r = h.wrapping_sub(q.wrapping_mul(n as u64));
            edges.push(if r >= n as u64 { r - n as u64 } else { r } as u32);
        }
    }
    (offsets, edges)
}

#[inline(always)]
fn prefetch<T>(xs: &[T], i: usize) {
    // SAFETY: a prefetch never faults, and `wrapping_add` allows any address.
    unsafe { _mm_prefetch::<_MM_HINT_T0>(xs.as_ptr().wrapping_add(i).cast()) }
}

/// Appends the nodes behind `frontier` that no level had yet.
fn expand(frontier: &[u32], offsets: &[u32], edges: &[u32], dist: &[AtomicU8], depth: u8, next: &mut Vec<u32>) {
    for (i, &u) in frontier.iter().enumerate() {
        // SAFETY: all nodes are below `n`, which is `dist.len()` and `offsets.len() - 1`; offsets rise up to
        // `edges.len()`; `reserve` makes room for all edges of `u`.
        unsafe {
            if let Some(&a) = frontier.get(i + OFFSETS_AHEAD) {
                prefetch(offsets, a as usize);
                let b = *frontier.get_unchecked(i + EDGES_AHEAD);
                prefetch(edges, *offsets.get_unchecked(b as usize) as usize);
            }
            let (s, e) = (*offsets.get_unchecked(u as usize), *offsets.get_unchecked(u as usize + 1));
            next.reserve((e - s) as usize);
            let mut len = next.len();
            let out = next.as_mut_ptr();
            for &v in edges.get_unchecked(s as usize..e as usize) {
                let d = dist.get_unchecked(v as usize);
                let old = d.load(Relaxed);
                out.add(len).write(v);
                len += (old == NOT_SEEN) as usize;
                d.store(old.min(depth), Relaxed);
            }
            next.set_len(len);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50_000);
    let num_sources: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(8);
    assert!(n > 0);

    let (offsets, edges) = build_csr(n);
    let threads = rayon::current_num_threads();
    let mut dist: Vec<AtomicU8> = (0..n).map(|_| AtomicU8::new(NOT_SEEN)).collect();
    let (mut frontier, mut next) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let (mut visited, mut dist_sum, mut weighted, mut levels) = (0u64, 0u64, 0u64, 0u64);
    for src in 0..num_sources {
        dist.iter_mut().for_each(|d| *d.get_mut() = NOT_SEEN);
        *dist[src % n].get_mut() = 0;
        frontier.clear();
        frontier.push((src % n) as u32);
        let mut depth = 0u8;
        while !frontier.is_empty() {
            depth += 1;
            assert!(depth < NOT_SEEN);
            next.clear();
            if threads == 1 || frontier.len() < 256 {
                expand(&frontier, &offsets, &edges, &dist, depth, &mut next);
            } else {
                let parts: Vec<Vec<u32>> = frontier
                    .par_chunks((frontier.len() / 64).max(256))
                    .map(|part| {
                        let mut local = Vec::with_capacity(part.len() * 2);
                        expand(part, &offsets, &edges, &dist, depth, &mut local);
                        local
                    })
                    .collect();
                parts.iter().for_each(|p| next.extend_from_slice(p));
            }
            std::mem::swap(&mut frontier, &mut next);
        }
        levels += depth as u64;
        for (i, d) in dist.iter_mut().enumerate() {
            let d = *d.get_mut();
            let (seen, d) = if d == NOT_SEEN { (0, 0) } else { (1, d as u64) };
            visited += seen;
            dist_sum += d;
            weighted = weighted.wrapping_add(i as u64 * d);
        }
    }
    println!("visited={visited} dist_sum={dist_sum} levels={levels} checksum={weighted}");
}
