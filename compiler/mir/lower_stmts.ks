// Lowering of a whole function, of statements and of loops.

use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types
use check.ty.check_types.Kind
use mir.cleanups.OnError
use mir.cleanups.What
use mir.lower_exprs.binary_of
use mir.mir_types
use mir.mir_types.Op
use mir.mir_types.Step
use mir.known
use mir.lower.Around
use mir.lower.Lowering
use mir.lower_program.Program
use parse.files.File
use parse.tree.NONE

// The blocks of a loop that counts.
@derive(Copy)
pub type Count {
    place: u32,
    test: u32,
    step: u32,
    behind: u32,
}

impl Lowering {
    pub fn function(inout self, p: Program, f: File, b: Body) {
        let root = b.root()
        self.block_to_result(p, f, b, root, self.at_result())
        self.clean(p, f, b, 0, self.at_result(), root)
        if self.has_ended { return }
        if b.result == check_types.UNIT || b.result == check_types.NEVER { self.set_result(self.unit(p), root) }
        self.end(Op.Return, 0, NONE, NONE, NONE, root)
    }

    // All of a closure is the value of one expression.
    pub fn value_function(inout self, p: Program, f: File, b: Body, value: u32) {
        self.to_result(p, f, b, value)
        self.clean(p, f, b, 0, self.at_result(), value)
        self.end(Op.Return, 0, NONE, NONE, NONE, value)
    }

    pub fn set_result(inout self, value: u32, node: u32) {
        let to = self.whole(mir_types.RESULT)
        self.push(Op.Use, 0, to, value, NONE, node)
    }

    // Writes the value of an expression to the result. A large one is made there: an `if` or a call would else have a place of its own,
    // and LLVM keeps the copy out of it.
    pub fn to_result(inout self, p: Program, f: File, b: Body, id: u32) {
        let node = b.node(id)
        let to = self.whole(mir_types.RESULT)
        let result = self.type_of(to)
        if p.has(result, known.IS_AGGREGATE) && node.ty == result {
            match node.op {
                hir.Op.Block => return self.block_to_result(p, f, b, id, OnError.Never),
                hir.Op.If => if b.number(node.b + 1) != NONE {
                    let _ = self.branches(p, f, b, id, true)
                    return
                },
                hir.Op.Match => {
                    let _ = self.choose(p, f, b, id, true)
                    return
                }
                hir.Op.Call => { self.is_result = true }
                hir.Op.CallValue => {
                    let k = p.kind(b.node(node.a).ty)
                    self.is_result = k != Kind.BoxedFn && k != Kind.CFnType
                }
                _ => {}
            }
        }
        let is_call = self.is_result
        let value = self.expr(p, f, b, id)
        self.is_result = false
        if !is_call && !self.has_ended { self.set_result(self.owned(p, value), id) }
    }

    fn block_to_result(inout self, p: Program, f: File, b: Body, id: u32, on_error: OnError) {
        let at = b.node(id).a
        let base = self.cleanups.len()
        self.stmts(p, f, b, at)
        if !self.has_ended && b.number(at) != NONE { self.to_result(p, f, b, b.number(at)) }
        self.clean(p, f, b, base, on_error, id)
        self.cleanups.truncate(base)
    }

    fn stmts(inout self, p: Program, f: File, b: Body, at: u32) {
        for stmt in b.list(at + 1) { if !self.has_ended { self.stmt(p, f, b, stmt) } }
    }

    // The value of a block, which is `()` if it says none.
    pub fn block_value(inout self, p: Program, f: File, b: Body, id: u32) -> u32 {
        let at = b.node(id).a
        let base = self.cleanups.len()
        self.stmts(p, f, b, at)
        let value = if self.has_ended { NONE } else if b.number(at) == NONE { self.unit(p) } else { self.expr(p, f, b, b.number(at)) }
        self.leave_with(p, f, b, base, value, if b.number(at) == NONE { id } else { b.number(at) })
    }

    pub fn stmt(inout self, p: Program, f: File, b: Body, id: u32) {
        let node = b.node(id)
        match node.op {
            hir.Op.Let => {
                let base = self.cleanups.len()
                self.set_local(p, f, b, node)
                self.leave(p, f, b, base, node.b)
                if b.locals[checked node.a.to_usize()].flags & hir.IS_LENT == 0 { self.ends_later(p, self.local_place(p, node.a), What.Variable) }
            }
            hir.Op.Lend => {
                let place = self.place_of(p, f, b, node.b)
                self.push(Op.Lend, 0, self.number_of(node.a), place, NONE, node.b)
            }
            hir.Op.HoldLen => {}
            hir.Op.HoldElements => {}
            hir.Op.HoldOthers => {}
            hir.Op.For => self.for_loop(p, f, b, node),
            hir.Op.While => self.while_loop(p, f, b, node),
            hir.Op.Loop => self.endless_loop(p, f, b, id),
            hir.Op.Defer => self.run_later(What.Defer, node.a),
            hir.Op.ErrDefer => self.run_later(What.ErrDefer, node.a),
            _ => {
                let base = self.cleanups.len()
                if hir.is_assign(node.op) { self.assign(p, f, b, node) } else {
                    let value = self.expr(p, f, b, id)
                    // Something that moves to nowhere.
                    if !self.has_ended && mir_types.kind_of(value) == mir_types.MOVE && p.has(self.type_of(mir_types.number_of(value)), known.DROPS) {
                        self.push(Op.Drop, 0, mir_types.number_of(value), NONE, NONE, id)
                    }
                }
                self.leave(p, f, b, base, id)
            }
        }
    }

    fn set_local(inout self, p: Program, f: File, b: Body, node: Node) {
        let value = self.expr(p, f, b, node.b)
        if self.has_ended { return }
        if b.locals[checked node.a.to_usize()].flags & hir.IS_LENT == 0 {
            let to = self.local_place(p, node.a)
            return self.push(Op.Use, 0, to, self.owned(p, value), NONE, node.b)
        }
        // The value says where the place is. It is a plain pointer for an element that owns something, in a loop over a slice.
        let kind = p.kind(b.node(node.b).ty)
        if !check_types.is_place(kind) && kind != Kind.Ptr { return self.fail(node.b) }
        let pointer = self.stored(p, value, node.b)
        let place = self.part_of(p, pointer, Step.Deref, 0, b.locals[checked node.a.to_usize()].ty)
        self.push(Op.Lend, 0, self.number_of(node.a), place, NONE, node.b)
    }

    fn assign(inout self, p: Program, f: File, b: Body, node: Node) {
        var value = self.expr(p, f, b, node.b)
        if self.has_ended { return }
        value = self.taken(p, value, node.b, self.may_exit(node.a))
        value = self.hold(p, b, value, bare(b, node.b), self.may_write(node.a), false)
        let to = self.place_of(p, f, b, node.a)
        if self.has_ended { return }
        if node.op == hir.Op.Assign {
            if p.has(b.node(node.a).ty, known.DROPS) { self.push(Op.Drop, 0, to, NONE, NONE, node.a) }
            return self.push(Op.Use, 0, to, value, NONE, node.a)
        }
        self.push(binary_of(hir.binary_in(node.op)), check_flag(b, node.b), to, mir_types.COPY | to, value, node.a)
    }

    fn while_loop(inout self, p: Program, f: File, b: Body, node: Node) {
        let (test, inside, behind) = (self.new_block(), self.new_block(), self.new_block())
        self.jump(test, node.a)
        self.begin(test)
        let base = self.cleanups.len()
        var value = self.expr(p, f, b, node.a)
        value = self.hold(p, b, value, node.a, self.cleanups.len() > base, false)
        self.leave(p, f, b, base, node.a)
        self.end(Op.Switch, 0, value, inside, behind, node.a)
        self.begin(inside)
        self.around.push(Around(behind: behind, next: test, base: self.cleanups.len()))
        let _ = self.block_value(p, f, b, node.b)
        let _ = self.around.pop()
        self.end(Op.Goto, mir_types.GOES_BACK, test, NONE, NONE, node.a)
        self.begin(behind)
    }

    fn endless_loop(inout self, p: Program, f: File, b: Body, id: u32) {
        let node = b.node(id)
        let (inside, behind) = (self.new_block(), self.new_block())
        self.jump(inside, id)
        self.begin(inside)
        self.around.push(Around(behind: behind, next: inside, base: self.cleanups.len()))
        let _ = self.block_value(p, f, b, node.a)
        let _ = self.around.pop()
        self.end(Op.Goto, mir_types.GOES_BACK, inside, NONE, NONE, id)
        self.begin(behind)
        if node.b == 0 { self.end(Op.Unreachable, 0, NONE, NONE, NONE, id) }
    }

    fn for_loop(inout self, p: Program, f: File, b: Body, node: Node) {
        let (local, first, last) = (b.number(node.b), b.number(node.b + 1), b.number(node.b + 2))
        let ty = b.locals[checked local.to_usize()].ty
        var start = self.expr(p, f, b, first)
        if self.has_ended { return }
        start = self.hold(p, b, start, first, self.may_write(last), false)
        let end = self.expr(p, f, b, last)
        if self.has_ended { return }
        let from = self.temp(p, ty)
        let to = self.temp(p, ty)
        self.push(Op.Use, 0, from, start, NONE, first)
        self.push(Op.Use, 0, to, end, NONE, last)
        // It counts in a variable of the program, which the program cannot change.
        let count = self.local_place(p, local)
        let of = self.start_count(p, count, mir_types.COPY | from, mir_types.COPY | to, first)
        let _ = self.block_value(p, f, b, node.a)
        self.end_count(p, of, ty, 1, first)
    }

    // A loop that counts in a place from `start` to `end`, up to `end_count`.
    pub fn start_count(inout self, p: Program, count: u32, start: u32, end: u32, node: u32) -> Count {
        self.push(Op.Use, 0, count, start, NONE, node)
        let (test, inside, step, behind) = (self.new_block(), self.new_block(), self.new_block(), self.new_block())
        self.jump(test, node)
        self.begin(test)
        let goes_on = self.temp(p, check_types.BOOL)
        self.push(Op.Less, 0, goes_on, mir_types.COPY | count, end, node)
        self.end(Op.Switch, 0, mir_types.COPY | goes_on, inside, behind, node)
        self.begin(inside)
        self.around.push(Around(behind: behind, next: step, base: self.cleanups.len()))
        Count(place: count, test: test, step: step, behind: behind)
    }

    pub fn end_count(inout self, p: Program, of: Count, ty: u32, by: u32, node: u32) {
        let _ = self.around.pop()
        self.jump(of.step, node)
        self.begin(of.step)
        let step = self.number(p, by.to_u64(), ty)
        self.push(Op.Add, 0, of.place, mir_types.COPY | of.place, step, node)
        self.jump(of.test, node)
        self.begin(of.behind)
    }
}

// Without `checked` in front.
pub fn bare(b: Body, id: u32) -> u32 {
    let node = b.node(id)
    if node.op == hir.Op.Checked { node.a } else { id }
}

pub fn check_flag(b: Body, id: u32) -> u8 {
    if id != NONE && b.node(id).op == hir.Op.Checked { mir_types.CHECKED } else { 0 }
}
