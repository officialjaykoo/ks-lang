// Problem 12: Aliasing kernel (KS-Lang: mutable value semantics + global noalias + `par for`, zero unsafe).

@derive(Copyable)
type Node {
    val: f64,
    vel: f64,
    acc: f64,
    mass: f64,
}

@derive(Copyable)
type Edge {
    u: usize,
    v: usize,
    k: f64,
}

fn relax_pair(inout a: Node, inout b: Node, k: f64) {
    let diff = a.val - b.val
    let force = k * diff + 0.001 * (a.vel - b.vel)
    a.acc -= force / a.mass
    b.acc += force / b.mass
    a.val += 0.0001 * a.acc
    b.val += 0.0001 * b.acc
    a.vel = 0.999 * a.vel + 0.0001 * a.acc
    b.vel = 0.999 * b.vel + 0.0001 * b.acc
}

fn run_graph(seed: u64, num_nodes: usize, num_edges: usize, iters: usize) -> f64 {
    var nodes = List[Node].with_capacity(num_nodes)
    for i in 0usize..num_nodes {
        let v = (i % 97usize).to_f64() * 0.01 - 0.5
        let m = 1.0 + (i % 13usize).to_f64() * 0.1
        nodes.push(Node(val: v, vel: 0.0, acc: 0.0, mass: m))
    }

    var edges = List[Edge].with_capacity(num_edges)
    var rng: u64 = seed
    for _ in 0usize..num_edges {
        rng = rng.bit_xor(rng.shl(13u64))
        rng = rng.bit_xor(rng.shr(7u64))
        rng = rng.bit_xor(rng.shl(17u64))
        let u = rng.to_usize() % num_nodes
        rng = rng.bit_xor(rng.shl(13u64))
        rng = rng.bit_xor(rng.shr(7u64))
        rng = rng.bit_xor(rng.shl(17u64))
        var v = rng.to_usize() % num_nodes
        if v == u {
            v = (u + 1usize) % num_nodes
        }
        let k = 0.01 + (rng.bit_and(255u64)).to_f64() * 0.0001
        edges.push(Edge(u: u, v: v, k: k))
    }

    var nodes_sl = nodes.as_slice_mut()
    let edges_sl = edges.as_slice()
    for _ in 0usize..iters {
        for ei in 0usize..num_edges {
            let e = edges_sl[ei]
            var a = nodes_sl[e.u]
            var b = nodes_sl[e.v]
            relax_pair(&a, &b, e.k)
            nodes_sl[e.u] = a
            nodes_sl[e.v] = b
        }
    }

    var checksum = 0.0
    for i in 0usize..num_nodes {
        let n = nodes[i]
        checksum += n.val * n.mass + n.vel
    }
    checksum
}

fn main() {
    let args = env.args()
    var iters: usize = 5usize
    if args.len() >= 2usize {
        match args[1usize].try_parse_usize() {
            Some(v) => { iters = v },
            None => {},
        }
    }
    let num_graphs: usize = 8usize
    let num_nodes: usize = 100000usize
    let num_edges: usize = 400000usize

    var results = List[f64].with_capacity(num_graphs)
    for _ in 0usize..num_graphs {
        results.push(0.0)
    }

    par for (g, slot) in results.chunks_mut(1usize) {
        let seed = 0x9E3779B97F4A7C15u64.bit_xor(g.to_u64() * 0x517CC1B727220A95u64)
        slot[0usize] = run_graph(seed, num_nodes, num_edges, iters)
    }

    var total = 0.0
    for g in 0usize..num_graphs {
        total += results[g]
    }
    let io = BlockingIo.new()
    io.println(f"{total:.9}".to_string().as_str())
}
