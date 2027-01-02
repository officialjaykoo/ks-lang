// Rust-best for `graph-bfs-dir`: the method, layout and prefetch of `pado/graph_bfs_dir.pa`, which
// explains them, without bounds checks. Direction-optimizing BFS after Beamer et al. and `bfs.cc` of the
// GAP Benchmark Suite (https://arxiv.org/abs/1508.03619).
//
// The code LLVM makes of the traversals is fragile: with `n < 1 << 32` in the first `assert!`, they take 15 %
// longer. The check of `m` implies it, as `m >= 4 * n`.
//
// SAFETY of the unchecked accesses: every edge is a node (below `n`), offsets rise up to the number of
// edges, `queue` has room for each node once and one more, and bitmaps have a bit for each node. The bits
// behind the last node count as visited.

use std::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};

const PART_BITS: usize = 14;
const OFFSETS_AHEAD: usize = 64;
const EDGES_AHEAD: usize = 32;
const ALPHA: usize = 3;
const BETA: usize = 18;

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[inline(always)]
fn prefetch<T>(xs: &[T], i: usize) {
    // SAFETY: a prefetch never faults, and `wrapping_add` allows any address.
    unsafe { _mm_prefetch::<_MM_HINT_T0>(xs.as_ptr().wrapping_add(i).cast()) }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(50_000);
    let num_sources: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(8);
    assert!(n > 0);

    // The graph.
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

    // The reverse edges: first by part of the target, then by target.
    let parts = (n >> PART_BITS) + 1;
    let mut start = vec![0usize; parts + 1];
    for &v in &edges {
        start[(v as usize >> PART_BITS) + 1] += 1;
    }
    for p in 1..=parts {
        start[p] += start[p - 1];
    }
    let mut at = start.clone();
    let mut pairs = vec![0u64; m];
    for u in 0..n {
        unsafe {
            for &v in edges.get_unchecked(offsets[u] as usize..offsets[u + 1] as usize) {
                let i = at.get_unchecked_mut(v as usize >> PART_BITS);
                *pairs.get_unchecked_mut(*i) = (v as u64) << 32 | u as u64;
                *i += 1;
            }
        }
    }
    let mut back_offsets = vec![0u32; n + 2];
    let mut back_edges = vec![0u32; m];
    for p in 0..parts {
        let part = &pairs[start[p]..start[p + 1]];
        let mut sum = start[p] as u32;
        unsafe {
            for &x in part {
                *back_offsets.get_unchecked_mut((x >> 32) as usize + 1) += 1;
            }
            for v in p << PART_BITS..((p + 1) << PART_BITS).min(n) {
                sum += std::mem::replace(&mut back_offsets[v + 1], sum);
            }
            for &x in part {
                let i = back_offsets.get_unchecked_mut((x >> 32) as usize + 1);
                *back_edges.get_unchecked_mut(*i as usize) = x as u32;
                *i += 1;
            }
        }
    }

    let words = n.div_ceil(64);
    let mut dist = vec![255u8; n];
    let mut visited = vec![0u64; words];
    let mut next = vec![0u64; words];
    let mut queue = vec![0u32; n + 1];
    let (mut total_visited, mut total_dist_sum, mut total_weighted, mut total_levels) = (0u64, 0u64, 0u64, 0u64);
    for src in 0..num_sources {
        dist.fill(255);
        visited.fill(0);
        if n % 64 != 0 {
            visited[words - 1] = !0 << (n % 64);
        }
        let first = src % n;
        dist[first] = 0;
        visited[first / 64] |= 1 << (first % 64);
        queue[0] = first as u32;

        let (mut lo, mut hi) = (0usize, 1usize);
        let mut count = 1usize;
        let mut reached = 1usize;
        let mut depth = 0usize;
        let mut is_bottom_up = false;
        while count > 0 {
            depth += 1;
            assert!(depth < 255);
            let level = depth as u8;
            if count * ALPHA > n - reached {
                is_bottom_up = true;
            }
            if is_bottom_up {
                let before = count;
                count = 0;
                for w in 0..words {
                    unsafe {
                        let mut todo = !*visited.get_unchecked(w);
                        let mut found = 0u64;
                        while todo != 0 {
                            let b = todo.trailing_zeros() as usize;
                            todo &= todo - 1;
                            let v = w * 64 + b;
                            let s = *back_offsets.get_unchecked(v) as usize;
                            let e = *back_offsets.get_unchecked(v + 1) as usize;
                            let seen = |i: usize| {
                                let u = *back_edges.get_unchecked(i);
                                *visited.get_unchecked(u as usize / 64) >> (u % 64)
                            };
                            let four = |i: usize| seen(i) | seen(i + 1) | seen(i + 2) | seen(i + 3);
                            let mut any = 0u64;
                            if s + 4 <= e {
                                any = four(s);
                                let mut i = s + 4;
                                while any & 1 == 0 && i < e {
                                    any = four(i.min(e - 4));
                                    i += 4;
                                }
                            } else {
                                for i in s..e {
                                    any |= seen(i);
                                }
                            }
                            if any & 1 != 0 {
                                found |= 1 << b;
                                *dist.get_unchecked_mut(v) = level;
                            }
                        }
                        *next.get_unchecked_mut(w) = found;
                        count += found.count_ones() as usize;
                    }
                }
                for w in 0..words {
                    visited[w] |= next[w];
                }
                if count < n / BETA && count < before {
                    is_bottom_up = false;
                    (lo, hi) = (0, 0);
                    for w in 0..words {
                        let mut bits = next[w];
                        while bits != 0 {
                            unsafe { *queue.get_unchecked_mut(hi) = (w * 64) as u32 + bits.trailing_zeros() };
                            hi += 1;
                            bits &= bits - 1;
                        }
                    }
                }
            } else {
                let mut len = hi;
                unsafe {
                    for i in lo..hi {
                        if i + OFFSETS_AHEAD < hi {
                            prefetch(&offsets, *queue.get_unchecked(i + OFFSETS_AHEAD) as usize);
                            let u = *queue.get_unchecked(i + EDGES_AHEAD) as usize;
                            prefetch(&edges, *offsets.get_unchecked(u) as usize);
                        }
                        let u = *queue.get_unchecked(i) as usize;
                        let (s, e) = (*offsets.get_unchecked(u) as usize, *offsets.get_unchecked(u + 1) as usize);
                        for &v in edges.get_unchecked(s..e) {
                            let word = visited.get_unchecked_mut(v as usize / 64);
                            let bit = 1u64 << (v % 64);
                            *queue.get_unchecked_mut(len) = v;
                            len += (*word & bit == 0) as usize;
                            *word |= bit;
                        }
                    }
                    for &v in &queue[hi..len] {
                        *dist.get_unchecked_mut(v as usize) = level;
                    }
                }
                (lo, hi) = (hi, len);
                count = hi - lo;
            }
            reached += count;
        }

        total_levels += depth as u64;
        for (i, &d) in dist.iter().enumerate() {
            if d != 255 {
                total_visited += 1;
                total_dist_sum += d as u64;
                total_weighted = total_weighted.wrapping_add((i as u64).wrapping_mul(d as u64));
            }
        }
    }

    println!("visited={total_visited} dist_sum={total_dist_sum} levels={total_levels} checksum={total_weighted}");
}
