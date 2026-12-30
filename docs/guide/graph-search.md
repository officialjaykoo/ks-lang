# Search through a graph

Level by level, from both sides, with one bit for each node.

Three things make the search over a large graph fast: the edges stand in one list, a bit for each node says whether it was seen, and a large level is searched from the other side, by the nodes that are still new.

- **Use it** for graphs of 100,000 nodes and more in which all is a few steps away: friends, links, roles.
- **Not** for long thin graphs, such as roads or a maze: no level is ever large. Then keep only the edges in one list and the `level`.
- **Measured**, 1,500,000 nodes with 8 edges each: **3.9x** a `Deque` with a distance for each node. The program `graph-bfs-dir` in `bench`, with more of this, is **7.5x** our safe Rust program.

```ks
// The neighbors of node `u` are `to[start[u]..start[u + 1]]`, and each edge is there in both directions.
type Graph { start: List[u32], to: List[u32] }

impl Graph {
    fn len(self) -> usize { if self.start.is_empty() { 0 } else { self.start.len() - 1 } }

    fn neighbors(self, u: usize) -> Slice[u32] {
        self.to[checked self.start[checked u].to_usize()..self.start[checked u + 1].to_usize()]
    }
}

fn has(bits: List[u64], v: u32) -> bool {
    bits[checked (v / 64).to_usize()] >> (v % 64).to_u64() & 1 == 1
}

// The distance of each node from `first`, or 255.
fn distances(g: Graph, first: u32) -> List[u8] {
    let n = g.len()
    var dist = List[u8].filled(n, 255)
    var seen = List[u64].filled(n / 64 + 1, 0)
    var level = List[u32].with_capacity(n)
    var next = List[u32].with_capacity(n)
    level.push(first)
    dist[checked first.to_usize()] = 0
    seen[checked (first / 64).to_usize()] = 1u64 << (first % 64).to_u64()
    var (depth, left) = (0u8, n)
    while !level.is_empty() {
        assert(depth < 254)
        depth += 1
        left = left.wrapping_sub(level.len())
        next.clear()
        if level.len() * 8 < left {
            // A small level: from its nodes to new ones.
            for (i, u) in level.iter().enumerate() {
                if i + 16 < level.len() { g.start.prefetch(level[i + 16].to_usize()) }
                for v in g.neighbors(u.to_usize()) {
                    let (word, bit) = ((v / 64).to_usize(), 1u64 << (v % 64).to_u64())
                    let old = seen[checked word]
                    if old & bit == 0 {
                        seen[checked word] = old | bit
                        dist[checked v.to_usize()] = depth
                        next.push(v)
                    }
                }
            }
        } else {
            // A large one: each new node looks for a neighbor in it, and most find one at once.
            for v in 0..n {
                if dist[v] != 255 { continue }
                for u in g.neighbors(v) {
                    if has(seen, u) {
                        dist[v] = depth
                        next.push(v.wrapping_to_u32())
                        break
                    }
                }
            }
            for v in next { seen[checked (v / 64).to_usize()] = seen[checked (v / 64).to_usize()] | 1u64 << (v % 64).to_u64() }
        }
        swap(&level, &next)
    }
    dist
}

fn graph(n: usize, edges: Slice[(u32, u32)]) -> Graph {
    var start = List[u32].filled(n + 2, 0)
    for (a, b) in edges {
        start[checked a.to_usize() + 2] += 1
        start[checked b.to_usize() + 2] += 1
    }
    for i in 1..start.len() { start[i] += start[i - 1] }
    var to = List[u32].filled(edges.len() * 2, 0)
    for (a, b) in edges {
        for (from, other) in [(a, b), (b, a)][..] {
            let at = start[checked from.to_usize() + 1]
            to[checked at.to_usize()] = other
            start[checked from.to_usize() + 1] = at + 1
        }
    }
    let _ = start.pop()
    Graph(start: move start, to: move to)
}

@test
fn test_distances() {
    let g = graph(6, [(0u32, 1u32), (1u32, 2u32), (0u32, 3u32), (3u32, 2u32), (2u32, 4u32)][..])
    assert(distances(g, 0)[..] == [0u8, 1u8, 2u8, 1u8, 3u8, 255u8][..])
}
```

If the edges have a direction, the second way needs a graph with all edges turned around.

<!-- also: bfs, dijkstra, shortest-path, bitmap, bitset, breadth-first -->
