// Problem 11: Graph BFS (CSR graph, deterministic generator, level-synchronous BFS).
// KS-Lang: `par for` parallel frontier + `Pool[AtomicI64]`, zero unsafe.

fn splitmix64(x_in: u64) -> u64 {
    var x = x_in + 0x9E3779B97F4A7C15u64
    x = x.bit_xor(x.shr(30u64)) * 0xBF58476D1CE4E5B9u64
    x = x.bit_xor(x.shr(27u64)) * 0x94D049BB133111EBu64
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
        let base = u.to_u64() * 16u64 + 0x12345678u64
        let deg = end - start
        for k in 0usize..deg {
            let h = splitmix64(base + k.to_u64())
            let v = (h.to_usize() % num_nodes).wrapping_to_u32()
            edges.push(v)
        }
    }

    var dist_pool = Pool[AtomicI64].with_capacity(num_nodes)
    var dist_handles = List[Handle[AtomicI64]].with_capacity(num_nodes)
    for _ in 0usize..num_nodes {
        dist_handles.push(dist_pool.insert(AtomicI64.new(-1)))
    }

    var total_visited: i64 = 0
    var total_dist_sum: i64 = 0
    var total_weighted: u64 = 0u64
    var total_levels: i64 = 0

    for src in 0usize..num_sources {
        let reset_chunks = (num_nodes + 4095usize) / 4096usize
        par for c in 0usize..reset_chunks {
            let s = c * 4096usize
            let e_raw = s + 4096usize
            let e = if e_raw > num_nodes { num_nodes } else { e_raw }
            for i in s..e {
                let _ = dist_pool.with_ref(dist_handles[i], fn(a) -> i64 {
                    a.store(-1, Ordering.Relaxed)
                    0
                })
            }
        }

        let start_node = src % num_nodes
        let _ = dist_pool.with_ref(dist_handles[start_node], fn(a) -> i64 {
            a.store(0, Ordering.Relaxed)
            0
        })
        var frontier = List[u32].with_capacity(64usize)
        frontier.push(start_node.wrapping_to_u32())
        var depth: i64 = 0

        while frontier.len() > 0usize {
            let next_depth = depth + 1
            let flen = frontier.len()
            var next_frontier = List[u32].new()

            if flen < 256usize {
                for fi in 0usize..flen {
                    let u = frontier[fi].to_usize()
                    let s = offsets[u]
                    let e = offsets[u + 1usize]
                    for ei in s..e {
                        let v32 = edges[ei]
                        let v = v32.to_usize()
                        let claimed = dist_pool.with_ref(dist_handles[v], fn(a) -> bool {
                            if a.load(Ordering.Relaxed) == -1 {
                                match a.compare_exchange(-1, next_depth, Ordering.Relaxed, Ordering.Relaxed) {
                                    Ok(_) => true,
                                    Err(_) => false,
                                }
                            } else {
                                false
                            }
                        }).unwrap_or(false)
                        if claimed {
                            next_frontier.push(v32)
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
                    var local = List[u32].with_capacity((ce - cs) * 2usize)
                    for fi in cs..ce {
                        let u = frontier[fi].to_usize()
                        let s = offsets[u]
                        let e = offsets[u + 1usize]
                        for ei in s..e {
                            let v32 = edges[ei]
                            let v = v32.to_usize()
                            let claimed = dist_pool.with_ref(dist_handles[v], fn(a) -> bool {
                                if a.load(Ordering.Relaxed) == -1 {
                                    match a.compare_exchange(-1, next_depth, Ordering.Relaxed, Ordering.Relaxed) {
                                        Ok(_) => true,
                                        Err(_) => false,
                                    }
                                } else {
                                    false
                                }
                            }).unwrap_or(false)
                            if claimed {
                                local.push(v32)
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
                    let blen = buckets[c].len()
                    for bi in 0usize..blen {
                        next_frontier.push(buckets[c][bi])
                    }
                }
            }

            frontier = move next_frontier
            depth = next_depth
        }

        total_levels += depth
        for i in 0usize..num_nodes {
            let d = dist_pool.with_ref(dist_handles[i], fn(a) -> i64 {
                a.load(Ordering.Relaxed)
            }).unwrap_or(-1)
            if d >= 0 {
                total_visited += 1
                total_dist_sum += d
                total_weighted = total_weighted + i.to_u64() * d.to_u64()
            }
        }
    }

    let io = BlockingIo.new()
    io.println(f"visited={total_visited} dist_sum={total_dist_sum} levels={total_levels} checksum={total_weighted}".to_string().as_str())
}
