// Problem 8: Aliasing kernel (Rust-safe, RefCell prevents noalias and adds borrow checks).

use std::cell::RefCell;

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

#[inline(never)]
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

fn build_graph(num_nodes: usize, num_edges: usize) -> (Vec<RefCell<Node>>, Vec<Edge>) {
    let mut nodes = Vec::with_capacity(num_nodes);
    for i in 0..num_nodes {
        nodes.push(RefCell::new(Node {
            val: ((i % 97) as f64) * 0.01 - 0.5,
            vel: 0.0,
            acc: 0.0,
            mass: 1.0 + ((i % 13) as f64) * 0.1,
        }));
    }

    let mut edges = Vec::with_capacity(num_edges);
    let mut rng: u64 = 0x9E37_79B9_7F4A_7C15;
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
    (nodes, edges)
}

fn main() {
    let iters: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(10);
    let num_nodes = 100_000;
    let num_edges = 400_000;
    let (nodes, edges) = build_graph(num_nodes, num_edges);

    for _ in 0..iters {
        for e in &edges {
            let mut a = nodes[e.u].borrow_mut();
            let mut b = nodes[e.v].borrow_mut();
            relax_pair(&mut a, &mut b, e.k);
        }
    }

    let mut checksum = 0.0;
    for node in &nodes {
        let n = node.borrow();
        checksum += n.val * n.mass + n.vel;
    }
    println!("{:.9}", checksum);
}
