use std.mem.Region
use std.mem.RegionId
// Problem 10: binary-trees (Benchmarks Game).
// KS-Lang: per-node `Region.alloc_id` bump allocation + `par for`, zero unsafe.

@derive(Copyable)
type TreeNode {
    left: RegionId[TreeNode],
    right: RegionId[TreeNode],
}

fn make_tree(inout r: Region, depth: i64) -> RegionId[TreeNode] {
    if depth == 0 {
        return r.alloc_id(TreeNode(
            left: RegionId[TreeNode].invalid(),
            right: RegionId[TreeNode].invalid(),
        ))
    }
    let l = make_tree(&r, depth - 1)
    let r_node = make_tree(&r, depth - 1)
    r.alloc_id(TreeNode(left: l, right: r_node))
}

fn check_tree(r: Region, id: RegionId[TreeNode]) -> i64 {
    let n = r.get(id)
    if !n.left.is_valid() {
        return 1
    }
    1 + check_tree(r, n.left) + check_tree(r, n.right)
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
        let root = make_tree(&r, stretch_depth)
        check_tree(r, root)
    }
    io.println(f"stretch tree of depth {stretch_depth}\t check: {stretch_check}".to_string().as_str())

    region long_r {
        let long_root = make_tree(&long_r, max_depth)

        let num_depths = ((max_depth - min_depth) / 2 + 1).wrapping_to_usize()
        var results = List[i64].with_capacity(num_depths)
        for _ in 0usize..num_depths {
            results.push(0)
        }

        par for (idx, chunk) in results.chunks_mut(1usize) {
            let depth = min_depth + idx.wrapping_to_i64() * 2
            let shift = (max_depth - depth + min_depth).wrapping_to_u64()
            let iterations = (1u64.shl(shift)).wrapping_to_i64()
            var sum: i64 = 0
            for _ in 0..iterations {
                let c = region r {
                    let root = make_tree(&r, depth)
                    check_tree(r, root)
                }
                sum += c
            }
            chunk[0usize] = sum
        }

        for idx in 0usize..num_depths {
            let depth = min_depth + idx.wrapping_to_i64() * 2
            let shift = (max_depth - depth + min_depth).wrapping_to_u64()
            let iterations = (1u64.shl(shift)).wrapping_to_i64()
            let sum = results[idx]
            io.println(f"{iterations}\t trees of depth {depth}\t check: {sum}".to_string().as_str())
        }

        let long_check = check_tree(long_r, long_root)
        io.println(f"long lived tree of depth {max_depth}\t check: {long_check}".to_string().as_str())
    }
}
