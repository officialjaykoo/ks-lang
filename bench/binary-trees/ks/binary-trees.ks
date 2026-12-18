// Problem 10: binary-trees (Benchmarks Game).
// KS-Lang: lexical `region r { ... }` bump arena + `par for`, zero unsafe.

@derive(Copyable)
type TreeNode {
    left: i32,
    right: i32,
}

fn make_tree(inout buf: SliceMut[TreeNode], inout next_id: usize, depth: i64) -> i32 {
    let id = next_id
    next_id += 1usize
    if depth == 0 {
        buf[id] = TreeNode(left: -1i32, right: -1i32)
        return id.wrapping_to_i32()
    }
    let l = make_tree(&buf, &next_id, depth - 1)
    let r = make_tree(&buf, &next_id, depth - 1)
    buf[id] = TreeNode(left: l, right: r)
    id.wrapping_to_i32()
}

fn check_tree(buf: Slice[TreeNode], id: i32) -> i64 {
    let n = buf[id.to_usize()]
    if n.left < 0i32 {
        return 1
    }
    1 + check_tree(buf, n.left) + check_tree(buf, n.right)
}

fn tree_node_count(depth: i64) -> usize {
    (1u64.shl((depth + 1).to_u64()) - 1u64).to_usize()
}

fn main() {
    let args = env.args()
    var n: i64 = 10
    if args.len() >= 2usize {
        match args[1usize].try_parse_i64() {
            Some(v) => { n = v },
            None => {},
        }
    }

    let min_depth: i64 = 4
    let max_depth: i64 = if min_depth + 2 > n { min_depth + 2 } else { n }
    let stretch_depth = max_depth + 1
    let io = BlockingIo.new()

    let stretch_check = region r {
        var buf = r.alloc_slice(tree_node_count(stretch_depth), TreeNode(left: -1i32, right: -1i32))
        var next_id = 0usize
        let root = make_tree(&buf, &next_id, stretch_depth)
        check_tree(buf.as_slice(), root)
    }
    io.println(f"stretch tree of depth {stretch_depth}\t check: {stretch_check}".to_string().as_str())

    region long_r {
        var long_buf = long_r.alloc_slice(tree_node_count(max_depth), TreeNode(left: -1i32, right: -1i32))
        var long_next = 0usize
        let long_root = make_tree(&long_buf, &long_next, max_depth)

        let num_depths = ((max_depth - min_depth) / 2 + 1).to_usize()
        var results = List[i64].with_capacity(num_depths)
        for _ in 0usize..num_depths {
            results.push(0)
        }

        par for (idx, chunk) in results.chunks_mut(1usize) {
            let depth = min_depth + idx.to_i64() * 2
            let shift = (max_depth - depth + min_depth).to_u64()
            let iterations = (1u64.shl(shift)).to_i64()
            let count = tree_node_count(depth)
            var sum: i64 = 0
            for _ in 0..iterations {
                let c = region r {
                    var buf = r.alloc_slice(count, TreeNode(left: -1i32, right: -1i32))
                    var next_id = 0usize
                    let root = make_tree(&buf, &next_id, depth)
                    check_tree(buf.as_slice(), root)
                }
                sum += c
            }
            chunk[0usize] = sum
        }

        for idx in 0usize..num_depths {
            let depth = min_depth + idx.to_i64() * 2
            let shift = (max_depth - depth + min_depth).to_u64()
            let iterations = (1u64.shl(shift)).to_i64()
            let sum = results[idx]
            io.println(f"{iterations}\t trees of depth {depth}\t check: {sum}".to_string().as_str())
        }

        let long_check = check_tree(long_buf.as_slice(), long_root)
        io.println(f"long lived tree of depth {max_depth}\t check: {long_check}".to_string().as_str())
    }
}
