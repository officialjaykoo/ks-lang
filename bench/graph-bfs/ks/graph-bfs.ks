use std.sync.Ordering
use std.sync.AtomicI64
// Problem 11: Graph BFS (CSR graph, deterministic generator, level-synchronous BFS).
// KS-Lang: `par for` parallel frontier + `List[AtomicI64]` (same direct layout as Rust-safe), zero unsafe.

fn splitmix64(x_in: u64) -> u64 {
    var x = x_in.wrapping_add(0x9E3779B97F4A7C15u64)
    x = x.bit_xor(x.shr(30u64)).wrapping_mul(0xBF58476D1CE4E5B9u64)
    x = x.bit_xor(x.shr(27u64)).wrapping_mul(0x94D049BB133111EBu64)
    x.bit_xor(x.shr(31u64))
}

fn main() {
    let args = env.args()
    var num_nodes: usize = 50000usize
    var num_sources: usize = 8usize
    if args.len() >= 2usize {
        match args[1usize].try_parse_usize() {
            Some(v) => { num_nodes = v },
            None => {},
        }
    }
    if args.len() >= 3usize {
        match args[2usize].try_parse_usize() {
            Some(v) => { num_sources = v },
            None => {},
        }
    }

    // Build deterministic CSR graph.
    var offsets = List[usize].with_capacity(num_nodes + 1usize)
    offsets.push(0usize)
    var total_edges: usize = 0usize
    for u in 0usize..num_nodes {
        let deg = 4usize + (splitmix64(u.to_u64() + 1u64).bit_and(7u64)).to_usize()
        total_edges += deg
        offsets.push(total_edges)
    }

    var edges = List[u32].with_capacity(total_edges)
    for u in 0usize..num_nodes {
        let start = offsets[u]
        let end = offsets[u + 1usize]
        let base = u.to_u64().wrapping_mul(16u64).wrapping_add(0x12345678u64)
        let deg = end - start
        for k in 0usize..deg {
            let h = splitmix64(base.wrapping_add(k.to_u64()))
            let v = (h.to_usize() % num_nodes).wrapping_to_u32()
            edges.push(v)
        }
    }

    var dist = List[AtomicI64].with_capacity(num_nodes)
    for _ in 0usize..num_nodes {
        dist.push(AtomicI64.new(-1))
    }

    var total_visited: i64 = 0
    var total_dist_sum: i64 = 0
    var total_weighted: u64 = 0u64
    var total_levels: i64 = 0

    assert(num_nodes != 0usize)
    for src in 0usize..num_sources {
        let reset_chunks = (num_nodes + 4095usize) / 4096usize
        par for c in 0usize..reset_chunks {
            let s = c * 4096usize
            let e_raw = s + 4096usize
            let e = if e_raw > num_nodes { num_nodes } else { e_raw }
            for d in dist[s..e] {
                d.store(-1, Ordering.Relaxed)
            }
        }

        let start_node = src % num_nodes
        dist[start_node].store(0, Ordering.Relaxed)
        var frontier = List[u32].with_capacity(64usize)
        frontier.push(start_node.wrapping_to_u32())
        var depth: i64 = 0

        while frontier.len() > 0usize {
            let next_depth = depth + 1
            let flen = frontier.len()
            var next_frontier = List[u32].new()

            if flen < 256usize {
                for u32_id in frontier[..] {
                    let u = u32_id.to_usize()
                    let s = offsets[checked u]
                    let e = offsets[checked u + 1usize]
                    for v32 in edges[checked s..e] {
                        let v = v32.to_usize()
                        if dist[checked v].load(Ordering.Relaxed) == -1 {
                            match dist[v].compare_exchange(-1, next_depth, Ordering.Relaxed, Ordering.Relaxed) {
                                Ok(_) => { next_frontier.push(v32) },
                                Err(_) => {},
                            }
                        }
                    }
                }
            } else {
                let raw_cs = flen / 64usize
                let chunk_size = if raw_cs < 256usize { 256usize } else { raw_cs }
                let num_chunks = (flen + chunk_size - 1usize) / chunk_size
                var buckets = List[List[u32]].with_capacity(num_chunks)
                for _ in 0usize..num_chunks {
                    buckets.push(List[u32].new())
                }

                par for (c, slot) in buckets.chunks_mut(1usize) {
                    let cs = c * chunk_size
                    let ce_raw = cs + chunk_size
                    let ce = if ce_raw > flen { flen } else { ce_raw }
                    assert(cs <= ce)
                    var local = List[u32].with_capacity((ce - cs) * 2usize)
                    for u32_id in frontier[cs..ce] {
                        let u = u32_id.to_usize()
                        let s = offsets[checked u]
                        let e = offsets[checked u + 1usize]
                        for v32 in edges[checked s..e] {
                            let v = v32.to_usize()
                            if dist[checked v].load(Ordering.Relaxed) == -1 {
                                match dist[v].compare_exchange(-1, next_depth, Ordering.Relaxed, Ordering.Relaxed) {
                                    Ok(_) => { local.push(v32) },
                                    Err(_) => {},
                                }
                            }
                        }
                    }
                    slot[0usize] = move local
                }

                var total_next: usize = 0usize
                for c in 0usize..num_chunks {
                    total_next += buckets[c].len()
                }
                next_frontier = List[u32].with_capacity(total_next)
                for c in 0usize..num_chunks {
                    next_frontier.extend_from_slice(buckets[c][..])
                }
            }

            frontier = move next_frontier
            depth = next_depth
        }

        total_levels += depth
        var i: usize = 0usize
        for d_atom in dist[..] {
            let d = d_atom.load(Ordering.Relaxed)
            if d >= 0 {
                total_visited += 1
                total_dist_sum += d
                total_weighted = total_weighted.wrapping_add(i.to_u64().wrapping_mul(d.wrapping_to_u64()))
            }
            i += 1usize
        }
    }

    let io = BlockingIo.new()
    io.println(f"visited={total_visited} dist_sum={total_dist_sum} levels={total_levels} checksum={total_weighted}".to_string().as_str())
}
