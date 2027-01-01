// `Simd`, `Mask` and `vector for`.
//
// A `vector for` becomes two loops: one over as many rounds at a time as there are lanes, and then one over the rest, which is like any
// other loop. In the first one, each variable of the body has a value for each lane. What is the same in all lanes stays one value: the
// variables around the loop, those of inner loops, and counters. The variable of the loop is the index of the first lane.
//
// Lanes cannot jump, so an `if` runs both ways and picks, and a `while` goes on until no lane does. A lane that is out must not stop
// the program, read memory, or change a variable: `mask` says which are in.
//
// The number of lanes is that of the typed code. Nothing here has a number of its own.

use base.names
use check.body.check_exprs
use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types
use check.ty.check_types.Kind
use mir.effects
use mir.lower_exprs.binary_of
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Op
use mir.mir_types.Step
use mir.lower.Lowering
use mir.lower_program.Program
use mir.lower_stmts.bare
use mir.lower_stmts.check_flag
use parse.files.File
use parse.tree.NONE

// What runs behind the statement that is lowered now.
@derive(Copy)
enum After {
    // A block, from one of its statements on.
    Rest(block: u32, from: u32),
    Value(u32),
    // Something that reads the local.
    Local(u32),
}

type Lanes {
    // The variable of the loop.
    variable: u32,
    count: u32,
    // By the number of a local, the place of its values, or `NONE` if it has one for all lanes.
    values: List[u32],
    // Of a `while`: each lane that still runs has the same value in it, and nothing reads it behind the loop.
    counters: List[u32],
    // `NONE` if all lanes are in.
    mask: u32,
    after: List[After],
    // Locals with another number in the loop over the rest.
    rest: List[(u32, u32)],
}

impl Lanes {
    fn of(self, p: Program, ty: u32) -> u32 {
        p.known.lanes_of(ty, self.count)
    }

    fn is_counter(self, local: u32) -> bool {
        self.counters.contains(local)
    }

    // Whether it has the same value in all lanes, and can run even if none of them is in.
    fn is_same(self, b: Body, id: u32) -> bool {
        let node = b.node(bare(b, id))
        match node.op {
            hir.Op.Local => self.values[checked node.a.to_usize()] == NONE,
            hir.Op.And => false,
            hir.Op.Or => false,
            _ => {
                if has_one(node.op) { return self.is_same(b, node.a) }
                if hir.is_binary(node.op) { return !can_stop(b, node) && self.is_same(b, node.a) && self.is_same(b, node.b) }
                is_literal(node.op)
            }
        }
    }

    // `i`, `i + offset`, `offset + i` or `i - offset`. Sema lets no other index be another one in each lane.
    fn is_stride(self, b: Body, index: u32) -> bool {
        let node = b.node(bare(b, index))
        if node.op == hir.Op.Local { return node.a == self.variable || b.locals[checked node.a.to_usize()].flags & hir.IS_STRIDE != 0 }
        let is_variable = fn(id: u32) -> bool => b.node(bare(b, id)).op == hir.Op.Local && b.node(bare(b, id)).a == self.variable
        if node.op == hir.Op.Sub { return is_variable(node.a) }
        node.op == hir.Op.Add && (is_variable(node.a) || is_variable(node.b))
    }

    fn is_read_later(self, b: Body, local: u32) -> bool {
        for of in self.after {
            let found = match of {
                After.Rest(block, from) => block_reads(b, block, from, local),
                After.Value(id) => reads(b, id, local),
                After.Local(l) => l == local,
            }
            if found { return true }
        }
        false
    }
}

impl Lowering {
    // An operation on lanes that the program names.
    pub fn lanes(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let args = b.list(node.b)
        if node.a == names.LOAD || node.a == names.LOAD_UNCHECKED {
            let (source, index) = (args[checked 0], args[checked 1])
            let kind = p.kind(b.node(source).ty)
            var from = NONE
            if kind == Kind.Slice || kind == Kind.SliceMut {
                let value = self.expr(p, f, b, source)
                from = self.hold(p, b, value, source, self.may_write(index), false)
            } else {
                let place = self.place_of(p, f, b, source)
                from = if !self.has_ended && effects.is_place(b.node(source).op) { self.hold_place(p, place, source, self.may_write(index)) } else { place }
            }
            let at = self.expr(p, f, b, index)
            return self.made_by(p, Op.Load, if node.a == names.LOAD { check_flag(b, index) } else { mir_types.IS_SURE }, from, at, node.ty, id)
        }
        if node.a == names.STORE || node.a == names.STORE_UNCHECKED {
            let (place, index) = (b.node(args[checked 1]).a, args[checked 2])
            var value = self.expr(p, f, b, args[checked 0])
            if self.has_ended { return NONE }
            value = self.hold(p, b, value, args[checked 0], self.may_write(place) || self.may_write(index), false)
            let base = self.place_of(p, f, b, place)
            let to = self.hold_place(p, base, place, self.may_write(index))
            let at = self.expr(p, f, b, index)
            self.push(Op.Store, if node.a == names.STORE { check_flag(b, index) } else { mir_types.IS_SURE }, to, value, at, id)
            return if self.has_ended { NONE } else { self.unit(p) }
        }
        let base = self.waiting.len()
        self.operands(p, f, b, node.b)
        if self.has_ended {
            self.waiting.truncate(base)
            return NONE
        }
        let list = self.take_waiting(base)
        let numbers = b.list(node.b + 1 + args.len().wrapping_to_u32())
        self.made.extra.push(numbers.len().wrapping_to_u32())
        for number in numbers { self.made.extra.push(number) }
        self.made_by(p, Op.Simd, 0, node.a, list, node.ty, id)
    }

    // `lane` is the number of the lane that it is about, or `NONE`.
    fn simd(inout self, p: Program, name: u32, args: Slice[u32], lane: u32, ty: u32, node: u32) -> u32 {
        let base = self.waiting.len()
        for arg in args { self.waiting.push(arg) }
        self.end_simd(p, name, base, lane, ty, node)
    }

    // The arguments wait from `base` on.
    fn end_simd(inout self, p: Program, name: u32, base: usize, lane: u32, ty: u32, node: u32) -> u32 {
        let list = self.take_waiting(base)
        self.made.extra.push(if lane == NONE { 0 } else { 1 })
        if lane != NONE { self.made.extra.push(lane) }
        self.made_by(p, Op.Simd, 0, name, list, ty, node)
    }

    // All lanes have the value.
    fn splat(inout self, p: Program, v: Lanes, value: u32, ty: u32, node: u32) -> u32 {
        self.simd(p, names.SPLAT, [value][..], NONE, v.of(p, ty), node)
    }

    fn two(inout self, p: Program, op: Op, left: u32, right: u32, ty: u32, node: u32) -> u32 {
        self.made_by(p, op, 0, left, right, ty, node)
    }

    fn pick(inout self, p: Program, test: u32, yes: u32, no: u32, node: u32) -> u32 {
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(yes)
        self.made.extra.push(no)
        self.made_by(p, Op.Select, 0, test, at, self.type_of(mir_types.number_of(yes)), node)
    }

    fn set(inout self, to: u32, value: u32, node: u32) {
        self.push(Op.Use, 0, to, value, NONE, node)
    }

    pub fn vector_for(inout self, p: Program, f: File, b: Body, node: Node, id: u32) {
        let (variable, first, last, count) = (b.number(node.b), b.number(node.b + 1), b.number(node.b + 2), b.number(node.b + 3))
        // Both loops read the bounds.
        var start = self.expr(p, f, b, first)
        start = self.hold(p, b, start, bare(b, first), true, false)
        var end = self.expr(p, f, b, last)
        end = self.hold(p, b, end, bare(b, last), true, false)
        if self.has_ended { return }
        let ty = b.node(first).ty
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(end)
        self.made.extra.push(count)
        let split = self.made_by(p, Op.Lanes, 0, start, at, ty, id)

        var v = Lanes(variable: variable, count: count, values: List[u32].filled(b.locals.len(), NONE), counters: List.new(), mask: NONE, after: List.new(), rest: List.new())
        let index = self.local_place(p, variable)
        let whole = self.start_count(p, index, start, split, id)
        let all = self.splat(p, v, mir_types.COPY | index, ty, id)
        let base = self.waiting.len()
        for k in 0..count { self.waiting.push(self.number(p, k.to_u64(), ty)) }
        let steps = self.end_simd(p, names.FROM, base, NONE, v.of(p, ty), id)
        let indices = self.two(p, Op.Add, all, steps, v.of(p, ty), id)
        let values = self.temp(p, v.of(p, ty))
        self.set(values, indices, id)
        v.values[checked variable.to_usize()] = values
        let _ = self.lane_block(p, f, b, node.a, &v)
        self.end_count(p, whole, ty, count, id)
        for (local, number) in v.rest { self.set_number(local, number) }

        let rest = self.start_count(p, index, split, end, id)
        let _ = self.block_value(p, f, b, node.a)
        self.end_count(p, rest, ty, 1, id)
    }

    // Its value in each lane, or `NONE` if that is `()`.
    fn lane_block(inout self, p: Program, f: File, b: Body, id: u32, inout v: Lanes) -> u32 {
        let at = b.node(id).a
        let stmts = b.list(at + 1)
        for (i, stmt) in stmts.iter().enumerate() {
            let next = i.wrapping_to_u32() + 1
            if is_counted(b, id, i) { v.counters.push(b.node(stmt).a) }
            v.after.push(After.Rest(id, next))
            self.lane_stmt(p, f, b, stmt, &v)
            let _ = v.after.pop()
        }
        if b.number(at) == NONE { NONE } else { self.lane_value(p, f, b, b.number(at), &v) }
    }

    fn lane_stmt(inout self, p: Program, f: File, b: Body, id: u32, inout v: Lanes) {
        let node = b.node(id)
        match node.op {
            hir.Op.Let => {
                let of = b.locals[checked node.a.to_usize()]
                let flags = of.flags
                if v.is_counter(node.a) { return self.stmt(p, f, b, id) }
                // An index reads this one, of the first lane, and all else the lanes. The loop over the rest has its own, so each gets one value.
                if flags & (hir.IS_SAME | hir.IS_STRIDE) != 0 {
                    v.rest.push((node.a, self.number_of(node.a)))
                    let own = self.local(p, of.ty, 0, node.a)
                    self.set_number(node.a, own)
                    let from = self.made.ins.len()
                    self.stmt(p, f, b, id)
                    self.wraps_from(from)
                }
                let value = self.lane_value(p, f, b, node.b, &v)
                let to = self.temp(p, v.of(p, b.node(node.b).ty))
                self.set(to, value, node.b)
                v.values[checked node.a.to_usize()] = to
            }
            hir.Op.For => {
                let (local, first, last) = (b.number(node.b), b.number(node.b + 1), b.number(node.b + 2))
                var start = self.expr(p, f, b, first)
                start = self.hold(p, b, start, bare(b, first), self.may_write(last), false)
                var end = self.expr(p, f, b, last)
                end = self.hold(p, b, end, bare(b, last), true, false)
                // The next round reads what this one leaves.
                v.after.push(After.Rest(node.a, 0))
                let to = self.local_place(p, local)
                let count = self.start_count(p, to, start, end, first)
                let _ = self.lane_block(p, f, b, node.a, &v)
                self.end_count(p, count, b.node(first).ty, 1, first)
                let _ = v.after.pop()
            }
            hir.Op.While => self.lane_while(p, f, b, node, &v),
            hir.Op.HoldLen => {}
            hir.Op.HoldElements => {}
            hir.Op.HoldOthers => {}
            _ => if hir.is_assign(node.op) { self.lane_assign(p, f, b, id, &v) } else {
                let _ = self.lane_value(p, f, b, id, &v)
            },
        }
    }

    fn lane_assign(inout self, p: Program, f: File, b: Body, id: u32, inout v: Lanes) {
        let node = b.node(id)
        let target = b.node(node.a)
        if target.op == hir.Op.Local {
            if v.is_counter(target.a) { return self.stmt(p, f, b, id) }
            let to = v.values[checked target.a.to_usize()]
            let old = mir_types.COPY | to
            var new = NONE
            if node.op == hir.Op.Assign { new = self.lane_value(p, f, b, node.b, &v) } else {
                v.after.push(After.Local(target.a))
                let right = self.lane_value(p, f, b, node.b, &v)
                let _ = v.after.pop()
                new = self.lane_two(p, v, hir.binary_in(node.op), old, right, target.ty, target.ty, node.a)
            }
            if v.mask != NONE { new = self.pick(p, v.mask, new, old, node.a) }
            return self.set(to, new, node.a)
        }
        // A store, which sema only lets run where all lanes are in.
        let flags = check_flag(b, target.b)
        var value = self.lane_value(p, f, b, node.b, &v)
        let (to, index) = self.stride(p, f, b, target)
        if node.op == hir.Op.Assign { return self.push(Op.Store, flags, to, value, index, node.a) }
        let old = self.made_by(p, Op.Load, flags, mir_types.COPY | to, index, v.of(p, target.ty), node.a)
        value = self.lane_two(p, v, hir.binary_in(node.op), old, value, target.ty, target.ty, node.a)
        self.push(Op.Store, flags | mir_types.SAME_INDEX, to, value, index, node.a)
    }

    fn lane_while(inout self, p: Program, f: File, b: Body, node: Node, inout v: Lanes) {
        let flags = v.of(p, check_types.BOOL)
        let running = self.temp(p, flags)
        var all = v.mask
        if all == NONE { all = self.splat(p, v, self.constant(p, ConstKind.Bool, check_types.BOOL, 1, 0), check_types.BOOL, node.a) }
        self.set(running, all, node.a)
        let (test, inside, behind) = (self.new_block(), self.new_block(), self.new_block())
        self.jump(test, node.a)
        self.begin(test)

        // `count < n && lanes`: first a jump, from which LLVM knows how often the loop runs.
        var condition = node.a
        let whole = b.node(node.a)
        if whole.op == hir.Op.And && v.is_same(b, whole.a) {
            let goes_on = self.expr(p, f, b, whole.a)
            let asks = self.new_block()
            self.end(Op.Switch, 0, goes_on, asks, behind, node.a)
            self.begin(asks)
            condition = whole.b
        }
        let outer = v.mask
        let before = self.read_now(p, mir_types.COPY | running, node.a)
        if self.needs_mask(b, condition) { v.mask = before }
        let holds = self.lane_value(p, f, b, condition, &v)
        v.mask = outer
        let next = self.two(p, Op.BitAnd, before, holds, flags, node.a)
        self.set(running, next, node.a)
        let any = self.simd(p, names.ANY, [next][..], NONE, check_types.BOOL, node.a)
        self.end(Op.Switch, 0, any, inside, behind, node.a)

        self.begin(inside)
        if block_is_safe(b, node.b) {
            // Nothing in it can go wrong in a lane that has ended. So it runs in all, and a variable that something still reads gets
            // its old value back at the end.
            var changed = List[u32].new()
            assigned(b, node.b, &changed)
            var kept = List[(u32, u32)].new()
            for local in changed {
                let place = v.values[checked local.to_usize()]
                if place == NONE || (outer == NONE && !v.is_read_later(b, local)) { continue }
                kept.push((place, self.read_now(p, mir_types.COPY | place, node.a)))
            }
            v.mask = NONE
            let _ = self.lane_block(p, f, b, node.b, &v)
            for (place, old) in kept.iter() {
                let value = self.pick(p, next, mir_types.COPY | place, old, node.a)
                self.set(place, value, node.a)
            }
        } else {
            v.mask = next
            let _ = self.lane_block(p, f, b, node.b, &v)
        }
        v.mask = outer
        self.jump(test, node.a)
        self.begin(behind)
    }

    // The value of an expression in each lane, or `NONE` for `()`. It can be the place of a variable.
    fn lane_value(inout self, p: Program, f: File, b: Body, whole: u32, inout v: Lanes) -> u32 {
        let id = bare(b, whole)
        let node = b.node(id)
        if node.op == hir.Op.Unit { return NONE }
        if v.is_same(b, id) {
            let from = self.made.ins.len()
            let value = self.expr(p, f, b, id)
            self.wraps_from(from)
            return self.splat(p, v, value, node.ty, id)
        }
        match node.op {
            hir.Op.Local => mir_types.COPY | v.values[checked node.a.to_usize()],
            hir.Op.Index => self.lane_element(p, f, b, node, id, v),
            hir.Op.If => self.lane_if(p, f, b, node, id, &v),
            hir.Op.Block => self.lane_block(p, f, b, id, &v),
            hir.Op.Relaxed => {
                let before = self.is_relaxed
                self.is_relaxed = true
                let value = self.lane_block(p, f, b, node.a, &v)
                self.is_relaxed = before
                value
            }
            hir.Op.CallBuiltin => {
                let value = self.lane_value(p, f, b, b.number(node.b + 2), &v)
                self.simd(p, names.SQRT, [value][..], NONE, v.of(p, node.ty), id)
            }
            _ => {
                if has_one(node.op) {
                    let value = self.lane_value(p, f, b, node.a, &v)
                    let op = match node.op {
                        hir.Op.Neg => Op.Neg,
                        hir.Op.Not => Op.Not,
                        hir.Op.Cast => Op.Cast,
                        hir.Op.WrappingCast => Op.WrappingCast,
                        _ => Op.TruncatedCast,
                    }
                    if op != Op.Neg && op != Op.Not && b.node(node.a).ty == node.ty { return value }
                    return self.made_by(p, op, 0, value, NONE, v.of(p, node.ty), id)
                }
                if !hir.is_binary(node.op) {
                    self.fail(id)
                    return NONE
                }
                v.after.push(After.Value(node.b))
                var left = self.lane_value(p, f, b, node.a, &v)
                let _ = v.after.pop()
                if self.may_write(node.b) { left = self.read_now(p, left, id) }
                let outer = v.mask
                if (node.op == hir.Op.And || node.op == hir.Op.Or) && self.needs_mask(b, node.b) {
                    // Only in the lanes in which the left side does not say it.
                    let open = if node.op == hir.Op.And { left } else { self.made_by(p, Op.Not, 0, left, NONE, v.of(p, check_types.BOOL), id) }
                    v.mask = self.both(p, v, outer, open, id)
                }
                let right = self.lane_value(p, f, b, node.b, &v)
                v.mask = outer
                self.lane_two(p, v, node.op, left, right, b.node(node.a).ty, node.ty, id)
            }
        }
    }

    // The lanes of `mask` in which `flags` are true.
    fn both(inout self, p: Program, v: Lanes, mask: u32, flags: u32, node: u32) -> u32 {
        if mask == NONE { flags } else { self.two(p, Op.BitAnd, mask, flags, v.of(p, check_types.BOOL), node) }
    }

    fn lane_two(inout self, p: Program, v: Lanes, op: hir.Op, left: u32, right: u32, ty: u32, result: u32, node: u32) -> u32 {
        var by = right
        if v.mask != NONE && (op == hir.Op.Div || op == hir.Op.Rem) && !check_types.is_float(ty) {
            // A lane that is out must not divide by 0.
            let one = self.splat(p, v, self.number(p, 1, ty), ty, node)
            by = self.pick(p, v.mask, by, one, node)
        }
        let of = if op == hir.Op.And { hir.Op.BitAnd } else if op == hir.Op.Or { hir.Op.BitOr } else { op }
        self.made_by(p, binary_of(of), 0, left, by, v.of(p, result), node)
    }

    fn lane_if(inout self, p: Program, f: File, b: Body, node: Node, id: u32, inout v: Lanes) -> u32 {
        let (then, other) = (b.number(node.b), b.number(node.b + 1))
        let count = v.after.len()
        v.after.push(After.Rest(then, 0))
        if other != NONE { v.after.push(After.Value(other)) }
        var test = self.lane_value(p, f, b, node.a, &v)
        v.after.truncate(count)
        // Both ways may change the variable that it is.
        test = self.read_now(p, test, id)
        let outer = v.mask
        v.mask = self.both(p, v, outer, test, id)
        var first = self.lane_block(p, f, b, then, &v)
        if first != NONE { first = self.read_now(p, first, id) }
        var second = NONE
        if other != NONE {
            let not = self.made_by(p, Op.Not, 0, test, NONE, v.of(p, check_types.BOOL), id)
            v.mask = self.both(p, v, outer, not, id)
            second = self.lane_value(p, f, b, other, &v)
        }
        v.mask = outer
        if first == NONE || second == NONE { NONE } else { self.pick(p, test, first, second, id) }
    }

    fn lane_element(inout self, p: Program, f: File, b: Body, node: Node, id: u32, v: Lanes) -> u32 {
        if v.is_stride(b, node.b) { return if v.mask == NONE { self.load(p, f, b, node, id, v) } else { self.masked_load(p, f, b, node, id, v) } }
        // The same element for all lanes.
        if v.mask == NONE {
            let place = self.place_of(p, f, b, id)
            return self.splat(p, v, mir_types.COPY | place, node.ty, id)
        }
        let to = self.no_lanes(p, v, node.ty, id)
        let behind = self.if_any(p, v.mask, id)
        let place = self.place_of(p, f, b, id)
        let value = self.splat(p, v, mir_types.COPY | place, node.ty, id)
        self.set(to, value, id)
        self.jump(behind, id)
        self.begin(behind)
        mir_types.COPY | to
    }

    // The place of the list, and the index of the first lane.
    fn stride(inout self, p: Program, f: File, b: Body, node: Node) -> (u32, u32) {
        let base = self.place_of(p, f, b, node.a)
        let place = self.hold_place(p, base, node.a, self.may_write(node.b))
        (place, self.expr(p, f, b, node.b))
    }

    fn load(inout self, p: Program, f: File, b: Body, node: Node, id: u32, v: Lanes) -> u32 {
        let (place, index) = self.stride(p, f, b, node)
        self.made_by(p, Op.Load, check_flag(b, node.b), mir_types.COPY | place, index, v.of(p, node.ty), id)
    }

    // Only the lanes that are in may read memory that may not be there.
    fn masked_load(inout self, p: Program, f: File, b: Body, node: Node, id: u32, v: Lanes) -> u32 {
        let to = self.no_lanes(p, v, node.ty, id)
        let is_safe = is_safe(b, node.b) && !self.may_write(node.b) && !has_index(b, node.a)
        let done = if is_safe { NONE } else { self.if_any(p, v.mask, id) }
        let (place, index) = self.stride(p, f, b, node)
        // Of a lane that is out, the index of `xs[i - 1]` may be below 0.
        let of = b.node(bare(b, node.b))
        let is_name = of.op == hir.Op.Local && b.locals[checked of.a.to_usize()].flags & hir.IS_BELOW != 0
        let is_below = of.op == hir.Op.Sub || is_name
        if of.op == hir.Op.Sub { self.wraps() }
        let first = self.made_by(p, Op.TruncatedCast, 0, index, NONE, check_types.USIZE, id)
        // If the list has elements for all lanes, one load reads them. What those that are out get is of no use to anybody.
        let len = self.made_by(p, Op.Len, 0, place, NONE, check_types.USIZE, id)
        let count = self.number(p, v.count.to_u64(), check_types.USIZE)
        let (one_by_one, behind) = (self.new_block(), self.new_block())
        let is_long = self.two(p, Op.GreaterEq, len, count, check_types.BOOL, id)
        let long = self.new_block()
        self.end(Op.Switch, 0, is_long, long, one_by_one, id)
        self.begin(long)
        let last = self.two(p, Op.Sub, len, count, check_types.USIZE, id)
        let fits = self.two(p, Op.LessEq, first, last, check_types.BOOL, id)
        let whole = self.new_block()
        self.end(Op.Switch, 0, fits, whole, one_by_one, id)
        self.begin(whole)
        // The condition is its check, also where the prover does not follow it.
        let loaded = self.made_by(p, Op.Load, mir_types.CHECKED, mir_types.COPY | place, first, v.of(p, node.ty), id)
        self.set(to, loaded, id)
        self.jump(behind, id)

        self.begin(one_by_one)
        let step = if check_flag(b, node.b) != 0 { Step.CheckedIndex } else { Step.Index }
        for lane in 0..v.count {
            let is_in = self.simd(p, names.GET, [v.mask][..], lane, check_types.BOOL, id)
            let (reads, next) = (self.new_block(), self.new_block())
            self.end(Op.Switch, 0, is_in, reads, next, id)
            self.begin(reads)
            let at = self.temp(p, check_types.USIZE)
            if lane == 0 { self.set(at, first, id) } else {
                var sum = self.two(p, Op.Add, first, self.number(p, lane.to_u64(), check_types.USIZE), check_types.USIZE, id)
                // A sum that starts again at 0 is an index that is too large, as for the whole load, if the first one was not below 0.
                if is_below { self.wraps() } else {
                    let starts_again = self.two(p, Op.Less, sum, first, check_types.BOOL, id)
                    let at = self.made.extra.len().wrapping_to_u32()
                    self.made.extra.push(self.number(p, 0xFFFF_FFFF_FFFF_FFFF, check_types.USIZE))
                    self.made.extra.push(sum)
                    sum = self.made_by(p, Op.Select, 0, starts_again, at, check_types.USIZE, id)
                }
                self.set(at, sum, id)
            }
            let element = self.part_of(p, place, step, self.place(at).local, node.ty)
            let value = self.read_now(p, mir_types.COPY | element, id)
            let new = self.simd(p, names.SET_METHOD, [mir_types.COPY | to, value][..], lane, v.of(p, node.ty), id)
            self.set(to, new, id)
            self.jump(next, id)
            self.begin(next)
        }
        self.jump(behind, id)
        self.begin(behind)
        if done != NONE {
            self.jump(done, id)
            self.begin(done)
        }
        mir_types.COPY | to
    }

    // The last instruction may start again at 0.
    fn wraps(inout self) {
        let last = self.made.ins.len() - 1
        self.made.ins[checked last].flags |= mir_types.WRAPS
    }

    // The same for all instructions from `from` on: a number that is the same in all lanes is computed even if no lane is in.
    fn wraps_from(inout self, from: usize) {
        for i in from..self.made.ins.len() {
            let op = self.made.ins[i].op
            if op == Op.Add || op == Op.Sub || op == Op.Mul || op == Op.Neg { self.made.ins[i].flags |= mir_types.WRAPS }
        }
    }

    // Goes on in a block that runs if a lane is in. Gives the one behind it.
    fn if_any(inout self, p: Program, mask: u32, node: u32) -> u32 {
        let any = self.simd(p, names.ANY, [mask][..], NONE, check_types.BOOL, node)
        let (some, behind) = (self.new_block(), self.new_block())
        self.end(Op.Switch, 0, any, some, behind, node)
        self.begin(some)
        behind
    }

    // A place with 0 in each lane.
    fn no_lanes(inout self, p: Program, v: Lanes, ty: u32, node: u32) -> u32 {
        let zero = self.constant(p, if ty == check_types.BOOL { ConstKind.Bool } else if check_types.is_float(ty) { ConstKind.Float } else { ConstKind.Int }, ty, 0, 0)
        let value = self.splat(p, v, zero, ty, node)
        let to = self.temp(p, v.of(p, ty))
        self.set(to, value, node)
        to
    }

    // Whether it must not run in a lane that is out.
    fn needs_mask(self, b: Body, id: u32) -> bool {
        !is_safe(b, id) || self.may_write(id)
    }
}

fn has_one(op: hir.Op) -> bool {
    op == hir.Op.Neg || op == hir.Op.Not || op == hir.Op.Cast || op == hir.Op.WrappingCast || op == hir.Op.TruncatedCast
}

fn is_literal(op: hir.Op) -> bool {
    op == hir.Op.Int || op == hir.Op.Float || op == hir.Op.Bool || op == hir.Op.Value
}

// A division of integers.
fn can_stop(b: Body, node: Node) -> bool {
    (node.op == hir.Op.Div || node.op == hir.Op.Rem || node.op == hir.Op.DivAssign || node.op == hir.Op.RemAssign) && !check_types.is_float(b.node(node.a).ty)
}

fn has_index(b: Body, id: u32) -> bool {
    let node = b.node(id)
    match node.op {
        hir.Op.Local => false,
        hir.Op.Field => has_index(b, node.a),
        hir.Op.Deref => has_index(b, node.a),
        _ => true,
    }
}

// Whether statement `i` of a block makes a variable that the `while` behind it counts up, in each round and by numbers of the program,
// and that nothing reads behind the loop. The lanes that run start together, so they agree on it.
fn is_counted(b: Body, block: u32, i: usize) -> bool {
    let stmts = b.list(b.node(block).a + 1)
    if i + 1 >= stmts.len() { return false }
    let (first, loops) = (b.node(stmts[checked i]), b.node(stmts[checked i + 1]))
    if first.op != hir.Op.Let || loops.op != hir.Op.While { return false }
    let value = b.node(bare(b, first.b))
    if !is_literal(value.op) || (value.ty != check_types.I64 && value.ty != check_types.USIZE) { return false }
    var changed = List[u32].new()
    assigned(b, loops.a, &changed)
    let inside = b.node(loops.b).a
    for stmt in b.list(inside + 1) {
        let node = b.node(stmt)
        let steps = node.op == hir.Op.AddAssign && b.node(node.a).op == hir.Op.Local && b.node(node.a).a == first.a && is_literal(b.node(bare(b, node.b)).op)
        if !steps { assigned(b, stmt, &changed) }
    }
    if b.number(inside) != NONE { assigned(b, b.number(inside), &changed) }
    !changed.contains(first.a) && !block_reads(b, block, i.wrapping_to_u32() + 2, first.a)
}

// Whether it cannot stop the program, run for ever or read memory, whatever its variables are.
fn is_safe(b: Body, whole: u32) -> bool {
    let node = b.node(bare(b, whole))
    match node.op {
        hir.Op.Unit => true,
        hir.Op.Local => true,
        hir.Op.If => is_safe(b, node.a) && block_is_safe(b, b.number(node.b)) && (b.number(node.b + 1) == NONE || is_safe(b, b.number(node.b + 1))),
        hir.Op.Block => block_is_safe(b, bare(b, whole)),
        hir.Op.Relaxed => block_is_safe(b, node.a),
        _ => {
            if has_one(node.op) { return is_safe(b, node.a) }
            if hir.is_binary(node.op) { return !can_stop(b, node) && is_safe(b, node.a) && is_safe(b, node.b) }
            is_literal(node.op)
        }
    }
}

fn block_is_safe(b: Body, id: u32) -> bool {
    let at = b.node(id).a
    for stmt in b.list(at + 1) {
        let node = b.node(stmt)
        let is_right = match node.op {
            hir.Op.Let => is_safe(b, node.b),
            hir.Op.For => is_safe(b, b.number(node.b + 1)) && is_safe(b, b.number(node.b + 2)) && block_is_safe(b, node.a),
            hir.Op.HoldLen => true,
            hir.Op.HoldElements => true,
            hir.Op.HoldOthers => true,
            // Also not in a `while`: a lane that has ended might never leave it.
            _ => if hir.is_assign(node.op) { b.node(node.a).op == hir.Op.Local && !can_stop(b, node) && is_safe(b, node.b) } else { is_safe(b, stmt) },
        }
        if !is_right { return false }
    }
    b.number(at) == NONE || is_safe(b, b.number(at))
}

// Adds the variables that a statement or expression changes, each once.
fn assigned(b: Body, id: u32, inout to: List[u32]) {
    let node = b.node(id)
    if hir.is_assign(node.op) {
        let target = b.node(node.a)
        if target.op == hir.Op.Local && !to.contains(target.a) { to.push(target.a) }
        return assigned(b, node.b, &to)
    }
    if hir.is_binary(node.op) {
        assigned(b, node.a, &to)
        return assigned(b, node.b, &to)
    }
    match node.op {
        hir.Op.Block => {
            for stmt in b.list(node.a + 1) { assigned(b, stmt, &to) }
            if b.number(node.a) != NONE { assigned(b, b.number(node.a), &to) }
        }
        hir.Op.If => {
            assigned(b, node.a, &to)
            assigned(b, b.number(node.b), &to)
            if b.number(node.b + 1) != NONE { assigned(b, b.number(node.b + 1), &to) }
        }
        hir.Op.Let => assigned(b, node.b, &to),
        hir.Op.For => {
            assigned(b, b.number(node.b + 1), &to)
            assigned(b, b.number(node.b + 2), &to)
            assigned(b, node.a, &to)
        }
        hir.Op.While => {
            assigned(b, node.a, &to)
            assigned(b, node.b, &to)
        }
        hir.Op.CallBuiltin => { for arg in b.list(node.b + 1) { assigned(b, arg, &to) } }
        _ => if has_one(node.op) || node.op == hir.Op.Relaxed || node.op == hir.Op.Checked { assigned(b, node.a, &to) },
    }
}

fn block_reads(b: Body, id: u32, from: u32, local: u32) -> bool {
    let at = b.node(id).a
    for (i, stmt) in b.list(at + 1).iter().enumerate() { if i >= from.to_usize() && reads(b, stmt, local) { return true } }
    b.number(at) != NONE && reads(b, b.number(at), local)
}

// Whether a statement or expression reads the variable.
fn reads(b: Body, id: u32, local: u32) -> bool {
    let node = b.node(id)
    if hir.is_assign(node.op) {
        let is_read = if b.node(node.a).op == hir.Op.Local { node.op != hir.Op.Assign && b.node(node.a).a == local } else { reads(b, node.a, local) }
        return is_read || reads(b, node.b, local)
    }
    if hir.is_binary(node.op) { return reads(b, node.a, local) || reads(b, node.b, local) }
    match node.op {
        hir.Op.Local => node.a == local,
        hir.Op.Let => reads(b, node.b, local),
        hir.Op.For => reads(b, b.number(node.b + 1), local) || reads(b, b.number(node.b + 2), local) || block_reads(b, node.a, 0, local),
        hir.Op.While => reads(b, node.a, local) || block_reads(b, node.b, 0, local),
        hir.Op.Index => reads(b, node.a, local) || reads(b, node.b, local),
        hir.Op.If => reads(b, node.a, local) || block_reads(b, b.number(node.b), 0, local) || (b.number(node.b + 1) != NONE && reads(b, b.number(node.b + 1), local)),
        hir.Op.Block => block_reads(b, id, 0, local),
        hir.Op.CallBuiltin => {
            for arg in b.list(node.b + 1) { if reads(b, arg, local) { return true } }
            false
        }
        _ => (has_one(node.op) || node.op == hir.Op.Relaxed || node.op == hir.Op.Checked || node.op == hir.Op.Field || node.op == hir.Op.Deref || node.op == hir.Op.CallPlace) && reads(b, node.a, local),
    }
}
