// graph-bfs edge benchmark: direction-optimizing BFS on one thread, in safe KS-Lang.
// Method: Beamer, Asanovic, Patterson, "Direction-Optimizing Breadth-First Search", as in `bfs.cc` of the
// GAP Benchmark Suite (https://arxiv.org/abs/1508.03619). Same graph and output as `graph-bfs.ks`.
//
// - Top-down goes through a queue. A bit for each visited node (188 KB, so in the L2 cache) decides without
//   a branch whether a node joins it. The offsets and the edges of the nodes ahead are prefetched.
// - Bottom-up looks for each new node for a visited one among the sources of its edges. All that were
//   visited before this level are in the frontier or have no edge to a new node, so one bitmap serves both.
// - The rule for the switch counts nodes, not edges: here the degree does not depend on the node.
// - The reverse edges are sorted by target in two passes, so that each part of the second fits in L2.
// - The distances are bytes. A level above 254 stops the program.

fn splitmix64(x_in: u64) -> u64 {
    var x = x_in.wrapping_add(0x9E3779B97F4A7C15u64)
    x = x.bit_xor(x.shr(30u64)).wrapping_mul(0xBF58476D1CE4E5B9u64)
    x = x.bit_xor(x.shr(27u64)).wrapping_mul(0x94D049BB133111EBu64)
    x.bit_xor(x.shr(31u64))
}

// The edges of node `u` are `edges[offsets[u]..offsets[u + 1]]`.
type Graph {
    offsets: List[u32],
    edges: List[u32],
}

fn generate(n: usize) -> Graph requires n > 0usize {
    var offsets = List[u32].with_capacity(n + 1usize)
    offsets.push(0u32)
    var m = 0u64
    for u in 0usize..n {
        m += 4u64 + splitmix64(u.to_u64() + 1u64).bit_and(7u64)
        offsets.push(m.wrapping_to_u32())
    }
    assert(m < 4294967296u64)

    // `h % n` with a multiplication: the quotient from `inv` is right or 1 too small.
    let n64 = n.to_u64()
    assert(n64 != 0u64)
    let inv = 18446744073709551615u64 / n64
    var edges = List[u32].with_capacity(m.to_usize())
    var start = 0u32
    for u in 0usize..n {
        let end = offsets[checked u + 1usize]
        let base = u.to_u64().wrapping_mul(16u64).wrapping_add(0x12345678u64)
        for k in 0u32..end - start {
            let h = splitmix64(base.wrapping_add(k.to_u64()))
            let q = ((h.to_u128() * inv.to_u128()) >> 64).wrapping_to_u64()
            let r = h.wrapping_sub(q.wrapping_mul(n64))
            edges.push((if r >= n64 { r - n64 } else { r }).wrapping_to_u32())
        }
        start = end
    }
    Graph(offsets: move offsets, edges: move edges)
}

fn reverse(g: Graph, n: usize) -> Graph {
    // Targets with the same value above these bits are one part: 16384 offsets and about 500 KB of edges.
    let part_bits = 14usize
    let m = g.edges.len()
    let parts = (n >> part_bits) + 1usize
    var at = List[usize].filled(parts + 1usize, 0usize)
    for v in g.edges {
        at[checked (v.to_usize() >> part_bits) + 1usize] += 1usize
    }
    for p in 1usize..at.len() {
        at[p] += at[p - 1usize]
    }
    // Each edge as `target << 32 | source`, by part. After it `at[p]` is the end of part `p`.
    var pairs = List[u64].filled(m, 0u64)
    for u in 0usize..n {
        let s = g.offsets[checked u].to_usize()
        let e = g.offsets[checked u + 1usize].to_usize()
        for v in g.edges[checked s..e] {
            let p = v.to_usize() >> part_bits
            let i = at[checked p]
            pairs[checked i] = v.to_u64() << 32 | u.to_u64()
            at[checked p] = i + 1usize
        }
    }

    // While a part is filled, `offsets[v + 1]` is where the next edge to `v` goes: in the end, its end.
    var offsets = List[u32].filled(n + 2usize, 0u32)
    var edges = List[u32].filled(m, 0u32)
    var start = 0usize
    for p in 0usize..parts {
        let part = pairs[checked start..at[checked p]]
        let first = p << part_bits
        let last = if first + (1usize << part_bits) < n { first + (1usize << part_bits) } else { n }
        for x in part {
            offsets[checked (x >> 32).to_usize() + 1usize] += 1u32
        }
        var sum = start.wrapping_to_u32()
        for v in first..last {
            let count = offsets[checked v + 1usize]
            offsets[checked v + 1usize] = sum
            sum += count
        }
        for x in part {
            let v = (x >> 32).to_usize()
            let i = offsets[checked v + 1usize]
            edges[checked i.to_usize()] = x.wrapping_to_u32()
            offsets[checked v + 1usize] = i + 1u32
        }
        start = at[checked p]
    }
    Graph(offsets: move offsets, edges: move edges)
}

// Adds the nodes behind `queue[lo..hi]` at `hi`, and returns where they end.
fn top_down(g: Graph, inout queue: List[u32], inout visited: List[u64], lo: usize, hi: usize) -> usize {
    // How far ahead in the queue the offsets and then the edges are prefetched.
    let offsets_ahead = 64usize
    let edges_ahead = 32usize
    var len = hi
    for i in lo..hi {
        if i + offsets_ahead < hi {
            g.offsets.prefetch(queue[checked i + offsets_ahead].to_usize())
            g.edges.prefetch(g.offsets[checked queue[checked i + edges_ahead].to_usize()].to_usize())
        }
        let u = queue[checked i].to_usize()
        let s = g.offsets[checked u].to_usize()
        let e = g.offsets[checked u + 1usize].to_usize()
        for v in g.edges[checked s..e] {
            let w = (v / 64u32).to_usize()
            let old = visited[checked w]
            queue[checked len] = v
            len += (1u64 - ((old >> (v % 64u32)) & 1u64)).to_usize()
            visited[checked w] = old | (1u64 << (v % 64u32))
        }
    }
    len
}

// Puts the nodes with an edge from a visited one into `next`, and returns how many they are.
fn bottom_up(back: Graph, visited: List[u64], inout next: List[u64], inout dist: List[u8], depth: u8) -> usize
    requires next.len() == visited.len() {
    var count = 0usize
    for w in 0usize..visited.len() {
        var todo = !visited[w]
        var found = 0u64
        while todo != 0u64 {
            let b = todo.trailing_zeros()
            todo = todo & (todo - 1u64)
            let v = w * 64usize + b.to_usize()
            let from = back.edges[checked back.offsets[checked v].to_usize()..back.offsets[checked v + 1usize].to_usize()]
            // Four at a time without a branch: most nodes find one in the first four. The last four may
            // overlap those before.
            let len = from.len()
            var any = 0u64
            if len >= 4usize {
                any = seen(visited, from[0usize]) | seen(visited, from[1usize]) | seen(visited, from[2usize]) | seen(visited, from[3usize])
                var i = 4usize
                while any & 1u64 == 0u64 && i < len {
                    let k = if i < len - 4usize { i } else { len - 4usize }
                    any = seen(visited, from[k]) | seen(visited, from[k + 1usize]) | seen(visited, from[k + 2usize]) | seen(visited, from[k + 3usize])
                    i += 4usize
                }
            } else {
                for u in from {
                    any = any | seen(visited, u)
                }
            }
            if any & 1u64 != 0u64 {
                found = found | (1u64 << b)
                dist[checked v] = depth
            }
        }
        next[w] = found
        count += found.count_ones().to_usize()
    }
    count
}

// In bit 0, whether `u` is visited.
fn seen(visited: List[u64], u: u32) -> u64 {
    visited[checked (u / 64u32).to_usize()] >> (u % 64u32)
}

fn main() {
    let args = env.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(50000usize) } else { 50000usize }
    let num_sources = if args.len() > 2usize { args[2usize].try_parse_usize().unwrap_or(8usize) } else { 8usize }
    assert(n > 0usize && n < 4294967296usize)

    let g = generate(n)
    let back = reverse(g, n)

    let words = (n + 63usize) / 64usize
    var dist = List[u8].filled(n, 255u8)
    var visited = List[u64].filled(words, 0u64)
    var next = List[u64].filled(words, 0u64)
    // One more than the nodes: `top_down` writes a node before it knows whether it stays.
    var queue = List[u32].filled(n + 1usize, 0u32)

    // A frontier above 1 / alpha of the new nodes goes bottom-up; below 1 / beta of all, top-down again.
    let alpha = 3usize
    let beta = 18usize

    var total_visited = 0u64
    var total_dist_sum = 0u64
    var total_weighted = 0u64
    var total_levels = 0u64

    for src in 0usize..num_sources {
        for i in 0usize..n {
            dist[i] = 255u8
        }
        for w in 0usize..words {
            visited[w] = 0u64
        }
        // The bits behind the last node count as visited.
        if n % 64usize != 0usize {
            visited[checked words - 1usize] = 18446744073709551615u64 << (n % 64usize).to_u64()
        }
        let first = src % n
        dist[first] = 0u8
        visited[checked first / 64usize] = visited[checked first / 64usize] | (1u64 << (first % 64usize).to_u64())
        queue[0usize] = first.wrapping_to_u32()

        var lo = 0usize
        var hi = 1usize
        var count = 1usize
        var reached = 1usize
        var depth = 0u64
        var is_bottom_up = false
        while count > 0usize {
            depth += 1u64
            assert(depth < 255u64)
            let level = depth.wrapping_to_u8()
            if count * alpha > n - reached {
                is_bottom_up = true
            }
            if is_bottom_up {
                let before = count
                count = bottom_up(back, visited, &next, &dist, level)
                for w in 0usize..words {
                    visited[w] = visited[w] | next[w]
                }
                if count < n / beta && count < before {
                    is_bottom_up = false
                    lo = 0usize
                    hi = 0usize
                    for w in 0usize..words {
                        var bits = next[w]
                        while bits != 0u64 {
                            queue[checked hi] = (w * 64usize).wrapping_to_u32() + bits.trailing_zeros()
                            hi += 1usize
                            bits = bits & (bits - 1u64)
                        }
                    }
                }
            } else {
                let end = top_down(g, &queue, &visited, lo, hi)
                for v in queue[checked hi..end] {
                    dist[checked v.to_usize()] = level
                }
                lo = hi
                hi = end
                count = hi - lo
            }
            reached += count
        }

        total_levels += depth
        for i in 0usize..n {
            let d = dist[i].to_u64()
            if d != 255u64 {
                total_visited += 1u64
                total_dist_sum += d
                total_weighted = total_weighted.wrapping_add(i.to_u64().wrapping_mul(d))
            }
        }
    }

    let io = BlockingIo.new()
    io.println(f"visited={total_visited} dist_sum={total_dist_sum} levels={total_levels} checksum={total_weighted}".to_string().as_str())
}
