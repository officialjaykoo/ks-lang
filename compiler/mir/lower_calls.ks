// Lowering of calls, and of the checks in front of them.

use base.names
use check.decl.decls
use check.body.hir
use check.body.hir.Body
use check.body.hir.Fact
use check.body.hir.Term
use check.ty.check_types
use mir.cleanups.What
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Op
use mir.mir_types.Step
use mir.known
use mir.lower.Lowering
use mir.lower_program.Program
use mir.lower_stmts.bare
use mir.lower_stmts.check_flag
use parse.files.File
use parse.tree.NodeKind
use parse.tree.NONE

// The argument that a function of the compiler takes, or `NONE`. All others are only looked at.
fn taken_by(name: u32) -> u32 {
    if name == names.MEM_FORGET { 0 } else if name == names.WRITE { 1 } else if name == names.PTR_WRITE || name == names.MEM_WRITE { 2 } else { NONE }
}

impl Lowering {
    pub fn call(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        let is_result = self.is_result
        self.is_result = false
        let node = b.node(id)
        self.call_item(p, f, b, node.a, node.b, node.ty, is_result, id)
    }

    // Calls the function of a `FnItem` with the `[n, nodes]` at `list`.
    pub fn call_item(inout self, p: Program, f: File, b: Body, item: u32, list: u32, ty: u32, is_result: bool, id: u32) -> u32 {
        let row = p.checked_program.heads.pool.item(item).row()
        let is_extern = p.checked_program.heads.decls.rows[checked row].kind == NodeKind.ExternFn
        let callee = if is_extern { NONE } else { p.body_of(item) }
        if callee == NONE && !is_extern {
            self.fail(id)
            return NONE
        }
        let base = self.waiting.len()
        self.arguments(p, f, b, NONE, list, callee, NONE)
        if self.has_ended {
            self.waiting.truncate(base)
            return NONE
        }
        if callee != NONE { self.check_required(p, b, p.checked_program.bodies.bodies[checked callee.to_usize()], list, item, base, id) }
        let of = self.function_number(item)
        let behind = self.new_block()
        let to = self.target(p, ty, is_result)
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(behind)
        let _ = self.take_waiting(base)
        self.end(Op.Call, 0, to, of, at, id)
        self.begin(behind)
        self.result_of(p, to, is_result)
    }

    // Where the value of a call goes, or `NONE` if it is `()`.
    pub fn target(inout self, p: Program, ty: u32, is_result: bool) -> u32 {
        if ty == check_types.UNIT { return NONE }
        if is_result { self.whole(mir_types.RESULT) } else { self.temp(p, ty) }
    }

    pub fn result_of(inout self, p: Program, to: u32, is_result: bool) -> u32 {
        if to == NONE { return self.unit(p) }
        if !is_result { self.ends_later(p, to, What.Moment) }
        mir_types.COPY | to
    }

    // Puts the arguments of the `[n, nodes]` at `list` behind `waiting`. The function has the body `callee`, if that is not `NONE`. If it is a
    // closure in the place `on`, that is the first one. The argument `sink` is taken.
    pub fn arguments(inout self, p: Program, f: File, b: Body, on: u32, list: u32, callee: u32, sink: u32) {
        let nodes = b.list(list)
        if on != NONE {
            let place = self.place_of(p, f, b, on)
            if self.has_ended { return }
            let held = self.hold_place(p, place, on, nodes.iter().any(fn(id) => self.may_write(id)))
            self.waiting.push(mir_types.INOUT | held)
        }
        var writes_until = 0usize
        var exits_until = 0usize
        for (i, node) in nodes.iter().enumerate() {
            if self.may_write(node) { writes_until = i }
            if self.may_exit(node) { exits_until = i }
        }
        for (i, id) in nodes.iter().enumerate() {
            let node = b.node(id)
            if node.op == hir.Op.Inout {
                let place = self.place_of(p, f, b, node.a)
                if self.has_ended { return }
                let held = self.hold_place(p, place, node.a, i < writes_until)
                self.waiting.push(mir_types.INOUT | held)
                continue
            }
            let value = self.expr(p, f, b, id)
            if self.has_ended { return }
            let takes = i.wrapping_to_u32() == sink || callee != NONE && p.checked_program.bodies.bodies[checked callee.to_usize()].locals[checked i].flags & hir.IS_MOVE != 0
            let own = if takes { self.taken(p, value, id, i < exits_until) } else { self.looked_at(p, b, value, id) }
            let held = self.hold(p, b, own, bare(b, id), i < writes_until, !takes && p.has(node.ty, known.IS_AGGREGATE))
            self.waiting.push(held)
        }
    }

    // A function that only the compiler knows.
    pub fn builtin(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        let node = b.node(id)
        if node.a == names.ABORT {
            let nodes = b.list(node.b + 1)
            let why = if nodes.len() == 1 && b.node(nodes[0]).op == hir.Op.Str { self.literal(p, f, b, nodes[0]) } else { NONE }
            self.end(Op.Stop, 0, why, NONE, NONE, id)
            return NONE
        }
        if node.a == names.CANCELS { return self.constant(p, ConstKind.Bool, check_types.BOOL, if p.cancels { 1 } else { 0 }, 0) }
        if node.a == names.VARIANT_OF {
            let of = self.place_of(p, f, b, b.list(node.b + 1)[checked 0])
            if self.has_ended { return NONE }
            let tag = self.temp(p, check_types.I32)
            self.push(Op.Tag, 0, tag, of, NONE, id)
            return mir_types.COPY | tag
        }
        let base = self.waiting.len()
        self.arguments(p, f, b, NONE, node.b + 1, NONE, taken_by(node.a))
        if self.has_ended {
            self.waiting.truncate(base)
            return NONE
        }
        let behind = self.new_block()
        let to = self.target(p, node.ty, false)
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(behind)
        let given = p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(b.number(node.b)))
        for i in 0..2usize {
            let of = if i < given.len() { self.type_number(p, given[i]) } else { NONE }
            self.made.extra.push(of)
        }
        let _ = self.take_waiting(base)
        self.end(Op.CallBuiltin, 0, to, node.a, at, id)
        self.begin(behind)
        self.result_of(p, to, false)
    }

    // Checks what the program marks with `checked`, and all that a function of std requires. The rest has to be proven, and so may these be,
    // which leaves the check out.
    fn check_required(inout self, p: Program, b: Body, of: Body, list: u32, item: u32, base: usize, id: u32) {
        if of.facts.is_empty() { return }
        let is_std = p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked of.row]) == decls.STD
        for i in 0..of.facts.len() {
            let fact = of.facts[i]
            var is_meant = false
            for k in fact.first..fact.first + fact.count {
                let term = of.terms[checked k.to_usize()]
                if term.kind != hir.IS_LEN && of.path(term).is_empty() && check_flag(b, b.list(list)[checked term.param.to_usize()]) != 0 { is_meant = true }
            }
            if !is_std && !is_meant && !p.check_proofs { continue }
            let holds = self.condition(p, of, fact, base, id)
            if self.has_ended { return }
            let at = self.made.extra.len().wrapping_to_u32()
            let function = self.function_number(item)
            self.made.extra.push(function)
            self.made.extra.push(i.wrapping_to_u32())
            self.made.extra.push(if is_meant { 1 } else { 0 })
            let next = self.new_block()
            self.end(Op.Check, 0, mir_types.COPY | holds, next, at, id)
            self.begin(next)
        }
    }

    // The place of a `bool` that says if the fact is true for the arguments that wait from `base` on.
    fn condition(inout self, p: Program, of: Body, fact: Fact, base: usize, id: u32) -> u32 {
        // `a - b <= max`, if it is that.
        var (plus, minus) = (NONE, NONE)
        var is_simple = true
        for i in fact.first..fact.first + fact.count {
            let factor = of.terms[checked i.to_usize()].factor
            if factor == 1 && plus == NONE { plus = i } else if factor == -1 && minus == NONE { minus = i } else { is_simple = false }
        }
        let largest = 0xFFFF_FFFF_FFFF_FFFFi128
        if plus != NONE && minus != NONE { is_simple = is_simple && fact.max >= -1 && fact.max <= 0 } else if plus != NONE { is_simple = is_simple && fact.max >= 0 && fact.max <= largest } else { is_simple = is_simple && minus != NONE && fact.max >= -largest && fact.max <= 0 }
        if !is_simple { return self.sum_condition(p, of, fact, base, id) }
        var (op, left, right) = (Op.LessEq, NONE, NONE)
        if plus != NONE { left = self.required_number(p, of, of.terms[checked plus.to_usize()], base, id) }
        if minus != NONE { right = self.required_number(p, of, of.terms[checked minus.to_usize()], base, id) }
        if self.has_ended { return NONE }
        if plus != NONE && minus != NONE {
            if fact.max < 0 { op = Op.Less }
        } else if plus != NONE && of.terms[checked plus.to_usize()].kind == hir.IS_ZERO {
            op = Op.NotEqual
            right = self.number(p, 0, self.type_of_value(left))
        } else if plus != NONE {
            right = self.number(p, fact.max.wrapping_to_u64(), check_types.USIZE)
        } else {
            op = Op.GreaterEq
            left = right
            right = self.number(p, (-fact.max).wrapping_to_u64(), check_types.USIZE)
        }
        let holds = self.temp(p, check_types.BOOL)
        self.push(op, 0, holds, left, right, id)
        holds
    }

    fn sum_condition(inout self, p: Program, of: Body, fact: Fact, base: usize, id: u32) -> u32 {
        let start = self.waiting.len()
        for i in fact.first..fact.first + fact.count {
            let value = self.required_number(p, of, of.terms[checked i.to_usize()], base, id)
            self.waiting.push(value)
        }
        if self.has_ended { return NONE }
        let values = self.take_waiting(start)
        let at = self.made.extra.len().wrapping_to_u32()
        self.push_large(fact.max)
        for i in fact.first..fact.first + fact.count { self.push_large(of.terms[checked i.to_usize()].factor) }
        let holds = self.temp(p, check_types.BOOL)
        self.push(Op.AtMost, 0, holds, values, at, id)
        holds
    }

    fn push_large(inout self, value: i128) {
        let bits = value.wrapping_to_u128()
        for i in 0..4u128 { self.made.extra.push((bits >> (i * 32)).wrapping_to_u32()) }
    }

    // The number that a term stands for.
    fn required_number(inout self, p: Program, of: Body, term: Term, base: usize, id: u32) -> u32 {
        let value = self.waiting[checked base + term.param.to_usize()]
        var place = mir_types.number_of(value)
        if mir_types.kind_of(value) == mir_types.CONST {
            if term.kind != hir.IS_LEN && of.path(term).is_empty() { return value }
            // Something in a constant, as the length of a literal text.
            place = self.temp(p, self.type_of_value(value))
            self.push(Op.Use, 0, place, value, NONE, id)
        }
        for field in of.path(term) {
            let ty = p.known.fields(self.type_of(place))[checked field.to_usize()]
            place = self.part_of(p, place, Step.Field, field, ty)
        }
        if term.kind != hir.IS_LEN { return mir_types.COPY | place }
        let len = self.temp(p, check_types.USIZE)
        self.push(Op.Len, 0, len, place, NONE, id)
        mir_types.COPY | len
    }

    pub fn type_of_value(self, value: u32) -> u32 {
        let number = mir_types.number_of(value)
        if mir_types.kind_of(value) == mir_types.CONST { self.made.types[checked self.made.consts[checked number.to_usize()].ty.to_usize()] } else { self.type_of(number) }
    }
}
