// What evaluating an expression can do to those beside it, for all nodes of a body at once.

use base.names
use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.body.hir.Op
use parse.tree.NONE

// Another operand could read what it writes. Set unless it surely writes nothing.
pub comptime let WRITES: u8 = 1
// It can leave the expression that it is a part of: `?`, `return`, `break`, `continue`.
pub comptime let EXITS: u8 = 2
// It says that it is rarely run.
pub comptime let IS_COLD: u8 = 4

pub fn find(b: Body, inout all: List[u8]) {
    all.clear()
    for id in 0..b.nodes.len() { all.push(of_node(b, b.nodes[id], all)) }
}

pub fn is_place(op: Op) -> bool {
    op == Op.Local || op == Op.Field || op == Op.Index || op == Op.Deref || op == Op.CallPlace
}

fn of_one(b: Body, id: u32, all: List[u8]) -> u8 {
    if id == NONE { return 0 }
    // Children come before their parent, but for what a loop or `defer` puts in front of its block.
    if id.to_usize() < all.len() { all[checked id.to_usize()] } else { of_node(b, b.node(id), all) }
}

fn of_all(b: Body, list: Slice[u32], all: List[u8]) -> u8 {
    var found = 0u8
    for id in list { found |= of_one(b, id, all) }
    found
}

fn of_node(b: Body, node: Node, all: List[u8]) -> u8 {
    let flows = WRITES | EXITS
    match node.op {
        Op.Local => 0,
        Op.Int => 0,
        Op.Float => 0,
        Op.Str => 0,
        Op.Bool => 0,
        Op.Char => 0,
        Op.Value => 0,
        Op.Unit => 0,
        Op.Function => 0,
        Op.ExternGlobal => 0,
        Op.Make => of_all(b, b.list(node.a), all) & flows,
        Op.Variant => of_all(b, b.list(node.a), all) & flows,
        Op.Array => of_all(b, b.list(node.a), all) & flows,
        Op.Tuple => of_all(b, b.list(node.a), all) & flows,
        Op.Slice => (of_one(b, node.a, all) | of_one(b, b.number(node.b), all) | of_one(b, b.number(node.b + 1), all)) & flows,
        Op.Index => (of_one(b, node.a, all) | of_one(b, node.b, all)) & flows,
        Op.Deref => of_one(b, node.a, all) & flows,
        Op.Call => WRITES | of_all(b, b.list(node.b), all) & EXITS,
        Op.CallValue => WRITES | (of_one(b, node.a, all) | of_all(b, b.list(node.b), all)) & EXITS,
        Op.CallBuiltin => {
            let args = of_all(b, b.list(node.b + 1), all) & flows
            if node.a == names.SQRT { return args }
            args | WRITES | (if node.a == names.COLD_PATH { IS_COLD } else { 0 })
        }
        Op.CallPlace => WRITES | of_one(b, node.a, all) & EXITS,
        // Its body runs later.
        Op.Closure => of_all(b, b.list(node.b + 2), all) & WRITES,
        Op.BoxClosure => WRITES | of_one(b, node.a, all) & EXITS,
        Op.Inside => WRITES | (of_one(b, node.a, all) | of_one(b, b.number(node.b), all)) & EXITS,
        Op.Spawn => WRITES | (of_one(b, node.a, all) | of_one(b, node.b, all)) & EXITS,
        Op.Lanes => of_all(b, b.list(node.b), all) & flows | (if node.a == names.STORE || node.a == names.STORE_UNCHECKED { flows } else { 0 }),
        Op.If => {
            let ways = of_one(b, b.number(node.b), all) | of_one(b, b.number(node.b + 1), all)
            (of_one(b, node.a, all) | ways) & flows
        }
        Op.Match => {
            var found = WRITES | of_one(b, node.a, all) & EXITS
            for i in 0..b.number(node.b) { found |= of_one(b, b.number(node.b + 2 + 2 * i), all) & EXITS }
            found
        }
        Op.Block => {
            let stmts = of_all(b, b.list(node.a + 1), all)
            of_one(b, b.number(node.a), all) | stmts & (EXITS | IS_COLD) | (if b.number(node.a + 1) > 0 { WRITES } else { 0 })
        }
        Op.Relaxed => of_one(b, node.a, all),
        Op.Try => flows,
        Op.Return => flows,
        Op.Break => flows,
        Op.Continue => flows,
        Op.ParFor => flows,
        Op.VectorFor => flows,
        Op.SortColumns => flows,
        Op.Let => of_one(b, node.b, all),
        Op.Lend => of_one(b, node.b, all) & EXITS,
        Op.For => WRITES | (of_one(b, node.a, all) | of_one(b, b.number(node.b + 1), all) | of_one(b, b.number(node.b + 2), all)) & EXITS,
        Op.While => WRITES | (of_one(b, node.a, all) | of_one(b, node.b, all)) & EXITS,
        Op.Loop => WRITES | of_one(b, node.a, all) & EXITS,
        Op.HoldLen => 0,
        Op.HoldElements => 0,
        Op.HoldOthers => 0,
        Op.Defer => 0,
        Op.ErrDefer => 0,
        Op.AnyPattern => 0,
        Op.Bind => 0,
        Op.IntPattern => 0,
        Op.BoolPattern => 0,
        Op.CharPattern => 0,
        Op.VariantPattern => 0,
        Op.PartsPattern => 0,
        Op.Assign => of_one(b, node.a, all) & EXITS | of_one(b, node.b, all),
        _ => {
            // One value, or two.
            let second = if hir.is_binary(node.op) || hir.is_assign(node.op) { of_one(b, node.b, all) } else { 0 }
            (of_one(b, node.a, all) | second) & flows
        }
    }
}
