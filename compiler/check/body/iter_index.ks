// Which indexes in the body of a `par for` belong to one iteration only: `i`, and `i * k + j` with `0 <= j < k`. They give each
// iteration its own elements, if `k` is the same in all of them and `i * k` does not wrap. `k` is the stride. Its number is that of the
// step in a path, and `parallel.ks` says which strides have to be checked before the loop starts.

use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.body.hir.Op
use check.ty.check_types
use parse.tree.NONE

// The stride of `i` alone, which is no node.
pub comptime let ONE: u32 = 0xffff_fffe

pub type IterIndex {
    // The local that counts, or `NONE` if the body is that of no `par for`.
    counter: u32,
    // The locals below this one are values from outside of the loop, which no iteration changes but for elements of its own.
    outer: u32,
    // By local: the value of one that never changes, and the bounds of the variable of a loop.
    lets: List[u32],
    ranges: List[(u32, u32)],
    // The values of the integers, by node.
    values: Map[u32, u128],
    // The nodes of the strides. They can name locals of the body whose values depend on nothing in it.
    pub strides: List[u32],
}

fn is_wide(ty: u32) -> bool {
    ty == check_types.I64 || ty == check_types.USIZE || ty == check_types.ISIZE
}

impl IterIndex {
    pub fn none() -> IterIndex {
        IterIndex(counter: NONE, outer: 0, lets: List.new(), ranges: List.new(), values: Map.new(), strides: List.new())
    }

    pub fn new(body: Body, counter: u32, outer: u32, move values: Map[u32, u128]) -> IterIndex {
        let count = body.locals.len()
        var made = IterIndex(counter: counter, outer: outer, lets: List[u32].filled(count, NONE), ranges: List[(u32, u32)].filled(count, (NONE, NONE)), values: move values, strides: List.new())
        for i in 0..body.nodes.len() {
            let node = body.nodes[checked i]
            if node.op == Op.Let && body.locals[checked node.a.to_usize()].flags & hir.IS_VAR == 0 { made.lets[checked node.a.to_usize()] = node.b }
            if node.op == Op.For { made.ranges[checked body.number(node.b).to_usize()] = (body.number(node.b + 1), body.number(node.b + 2)) }
        }
        made
    }

    pub fn is_on(self) -> bool {
        self.counter != NONE
    }

    // The number of the stride if only one iteration has this index, or else `NONE`.
    pub fn classify(inout self, body: Body, index: u32) -> u32 {
        let id = self.peel(body, index)
        if self.is_counter(body, id) { return self.own(body, ONE) }
        let node = body.node(id)
        if node.op == Op.Mul {
            let k = self.stride(body, id)
            if k != NONE && self.literal(body, k).unwrap_or(0) > 0 { return self.own(body, k) }
        }
        if node.op != Op.Add { return NONE }
        for (scaled, offset) in [(node.a, node.b), (node.b, node.a)][..].iter() {
            let k = self.stride(body, scaled)
            if k != NONE && self.is_below(body, offset, k) { return self.own(body, k) }
        }
        NONE
    }

    fn own(inout self, body: Body, stride: u32) -> u32 {
        for (i, known) in self.strides.iter().enumerate() { if self.is_same(body, known, stride) { return i.wrapping_to_u32() } }
        self.strides.push(stride)
        self.strides.len().wrapping_to_u32() - 1
    }

    // The value behind casts that keep all 64 bits, and behind locals that never change.
    fn peel(self, body: Body, id: u32) -> u32 {
        var at = id
        while at != ONE {
            let node = body.node(at)
            if node.op == Op.Checked || ((node.op == Op.Cast || node.op == Op.WrappingCast) && is_wide(node.ty) && is_wide(body.node(node.a).ty)) {
                at = node.a
            } else if node.op == Op.Local && self.lets[checked node.a.to_usize()] != NONE {
                at = self.lets[checked node.a.to_usize()]
            } else {
                break
            }
        }
        at
    }

    fn is_counter(self, body: Body, id: u32) -> bool {
        id != ONE && body.node(id).op == Op.Local && body.node(id).a == self.counter
    }

    // `k` if it is `i * k`, or `NONE`.
    fn stride(self, body: Body, id: u32) -> u32 {
        let node = body.node(self.peel(body, id))
        if node.op != Op.Mul { return NONE }
        if self.is_counter(body, self.peel(body, node.a)) { return if self.is_fixed(body, node.b) { node.b } else { NONE } }
        if self.is_counter(body, self.peel(body, node.b)) && self.is_fixed(body, node.a) { node.a } else { NONE }
    }

    // Whether `0 <= id < k`.
    fn is_below(self, body: Body, id: u32, k: u32) -> bool {
        let at = self.peel(body, id)
        if self.is_less(body, at, k, 0) { return true }
        let node = body.node(at)
        if node.op != Op.Local { return false }
        let (start, end) = self.ranges[checked node.a.to_usize()]
        if start == NONE || (node.ty != check_types.USIZE && self.literal(body, start).is_none()) || !self.is_fixed(body, end) { return false }
        self.is_same(body, end, k) || self.is_less(body, end, k, 1)
    }

    // Whether `a < k + more` for two literals.
    fn is_less(self, body: Body, a: u32, k: u32, more: u128) -> bool {
        match (self.literal(body, a), self.literal(body, k)) {
            (Some(x), Some(y)) => if more == 0 { x < y } else { x <= y },
            _ => false,
        }
    }

    // Whether it has the same value in each iteration, and cannot fail, as it also runs before the loop.
    fn is_fixed(self, body: Body, id: u32) -> bool {
        let node = body.node(id)
        match node.op {
            Op.Int => true,
            Op.Value => self.values.contains_key(id),
            Op.Local => {
                let value = self.lets[checked node.a.to_usize()]
                if value != NONE { self.is_fixed(body, value) } else { self.is_outer(body, node) }
            }
            Op.Field => self.is_outer(body, node),
            Op.Checked => self.is_fixed(body, node.a),
            Op.Cast => self.is_fixed(body, node.a),
            Op.WrappingCast => self.is_fixed(body, node.a),
            Op.TruncatedCast => self.is_fixed(body, node.a),
            Op.Add => self.is_fixed(body, node.a) && self.is_fixed(body, node.b),
            Op.Mul => self.is_fixed(body, node.a) && self.is_fixed(body, node.b),
            Op.Div => self.is_fixed(body, node.a) && self.is_fixed(body, node.b) && self.literal(body, node.b).unwrap_or(0) > 0,
            Op.Rem => self.is_fixed(body, node.a) && self.is_fixed(body, node.b) && self.literal(body, node.b).unwrap_or(0) > 0,
            _ => false,
        }
    }

    fn is_outer(self, body: Body, node: Node) -> bool {
        match node.op {
            Op.Local => node.a < self.outer,
            Op.Field => self.is_outer(body, body.node(node.a)),
            _ => false,
        }
    }

    pub fn literal(self, body: Body, id: u32) -> Option[u128] {
        let at = self.peel(body, id)
        if at == ONE { return Some(1) }
        match self.values.get(at) {
            Some(value) => Some(value),
            None => None,
        }
    }

    // Whether two values that are fixed are written the same way.
    fn is_same(self, body: Body, x: u32, y: u32) -> bool {
        match (self.literal(body, x), self.literal(body, y)) {
            (Some(m), Some(n)) => return m == n,
            _ => {}
        }
        let (p, q) = (self.peel(body, x), self.peel(body, y))
        if p == ONE || q == ONE { return p == q }
        let (a, b) = (body.node(p), body.node(q))
        if a.op != b.op { return false }
        match a.op {
            Op.Local => a.a == b.a,
            Op.Field => a.b == b.b && self.is_same(body, a.a, b.a),
            Op.Cast => a.ty == b.ty && self.is_same(body, a.a, b.a),
            Op.WrappingCast => a.ty == b.ty && self.is_same(body, a.a, b.a),
            Op.TruncatedCast => a.ty == b.ty && self.is_same(body, a.a, b.a),
            _ => hir.is_binary(a.op) && self.is_same(body, a.a, b.a) && self.is_same(body, a.b, b.b),
        }
    }
}
