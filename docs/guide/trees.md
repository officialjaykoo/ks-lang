# Many small nodes

A tree in a region: over 4x a tree of `Box`.

Each `Box.new` asks for memory, and each node is freed alone. A region takes memory in large pieces, and frees all of them at once.

- **Use it** if the nodes are made together and not needed later: a tree for one request, one file, one step.
- **Not** if nodes come and go one by one: `Pool` ([pools](pools.md)). Also not for nodes with a `String` or `List` inside (E0035); keep those in a `List` beside the region and its index in the node.
- **Measured**, build and sum a tree: **4.7x** with 1,000 nodes, **4.3x** with 1,000,000.

```pado
use std.mem.Region
use std.mem.RegionId

@derive(Copy)
type Node { key: i64, left: RegionId[Node], right: RegionId[Node] }

fn build(inout r: Region, from: i64, to: i64) -> RegionId[Node] {
    if from >= to {
        return RegionId[Node].invalid()
    }
    let mid = from + (to - from) / 2
    let left = build(&r, from, mid)
    let right = build(&r, mid + 1, to)
    r.alloc_id(Node(key: mid, left: left, right: right))
}

fn sum(r: Region, id: RegionId[Node]) -> i64 {
    if !id.is_valid() {
        return 0
    }
    let node = r.get(id)
    node.key + sum(r, node.left) + sum(r, node.right)
}

fn tree_sum(n: i64) -> i64 {
    region r {
        let root = build(&r, 0, n)
        sum(r, root)
    }
}

@test
fn test_tree() {
    assert(tree_sum(1000) == 499500)
}
```

A `RegionId` has 8 bytes and is `Copy`; `RegionId[Node].invalid()` stands for "no node". What leaves the region has to be a plain value, here the sum. More: [regions](regions.md).

<!-- also: nodes, syntax-tree, bump-allocator, binary-tree -->
