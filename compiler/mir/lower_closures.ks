// Lowering of closures and of what runs them. The body of a closure is in the nodes of the function around it, but it is a unit of its own:
// its first parameter is the closure, and what it took are the fields of that.

use base.names
use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types.Kind
use mir.cleanups.What
use mir.mir_types
use mir.mir_types.Op
use mir.mir_types.Step
use mir.known
use mir.lower.Lowering
use mir.lower.TAKEN
use mir.lower.TAKEN_ITSELF
use mir.lower_program.Inner
use mir.lower_program.Program
use parse.files.File
use parse.tree.NONE

impl Lowering {
    // The value of a closure: what it takes, or where that is.
    pub fn closure(inout self, p: Program, b: Body, node: Node, id: u32) -> u32 {
        self.note_relaxed(p, node.ty)
        let base = self.waiting.len()
        let first = b.number(node.b)
        for (i, from) in b.list(node.b + 2).iter().enumerate() {
            let ty = p.known.fields(node.ty)[checked i]
            let is_moved = b.node(from).op == hir.Op.Move
            let place = self.local_place(p, b.node(if is_moved { b.node(from).a } else { from }).a)
            var value = (if is_moved { mir_types.MOVE } else { mir_types.COPY }) | place
            if b.locals[checked first.to_usize() + i].flags & (hir.IS_MOVE | hir.IS_COPIED) == 0 {
                // One that a closure around it has as a pointer too.
                let pointer = self.pointer_to(place)
                value = if pointer != NONE && self.type_of(pointer) == ty { mir_types.COPY | pointer } else { self.made_by(p, Op.Address, 0, place, NONE, ty, from) }
            }
            self.waiting.push(value)
        }
        let list = self.take_waiting(base)
        self.made_by(p, Op.Make, 0, list, NONE, node.ty, id)
    }

    // The closure is in a function or block that is `@fast_math`, or is not.
    pub fn note_relaxed(inout self, p: Program, ty: u32) {
        match p.closures.get(ty) {
            Some(number) => { self.relaxed[checked number.to_usize()] = self.is_relaxed }
            None => {}
        }
    }

    // The function of a closure. Gives the number of its parameters.
    pub fn closure_function(inout self, p: Program, f: File, b: Body, of: Inner) -> u32 {
        let node = b.node(of.node)
        let (first, behind, count) = (b.number(node.b), b.number(node.b + 1), b.number(node.b + 2))
        let params = b.number(node.b + 3 + count)
        self.start_result(p, b.node(node.a).ty)
        let _ = self.local(p, of.ty, mir_types.IS_PARAM | mir_types.IS_INOUT | mir_types.IS_VAR, NONE)
        let start = first + count
        for i in start..start + params { self.param(p, b, i) }
        for i in 0..count {
            if b.locals[checked (first + i).to_usize()].flags & hir.IS_GIVEN != 0 {
                let own = self.local(p, b.locals[checked (first + i).to_usize()].ty, mir_types.IS_VAR, first + i)
                self.set_number(first + i, own)
            } else {
                let itself = if b.locals[checked (first + i).to_usize()].flags & (hir.IS_MOVE | hir.IS_COPIED) != 0 { TAKEN_ITSELF } else { 0u32 }
                self.set_number(first + i, TAKEN | itself | i)
            }
        }
        self.make_locals(p, b, start + params, behind, b.number(node.b + 4 + count), of.node)
        self.start_code()
        // It runs once, so it may give away what it took.
        for i in 0..count {
            if b.locals[checked (first + i).to_usize()].flags & hir.IS_GIVEN == 0 { continue }
            let (from, to) = (self.taken_field(p, i), self.local_place(p, first + i))
            self.push(Op.Use, 0, to, mir_types.MOVE | from, NONE, of.node)
            self.ends_later(p, to, What.Variable)
        }
        self.value_function(p, f, b, node.a)
        params + 1
    }

    // A call of a closure, a function or a box in a place.
    pub fn call_value(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let is_result = self.is_result
        self.is_result = false
        let ty = b.node(node.a).ty
        let kind = p.kind(ty)
        if kind == Kind.FnItem {
            // The type says which function it is, but an index in the place is still checked.
            if hir.runs_something(b, node.a) {
                let place = self.place_of(p, f, b, node.a)
                let _ = self.made_by(p, Op.Use, 0, mir_types.COPY | place, NONE, ty, node.a)
                if self.has_ended { return NONE }
            }
            return self.call_item(p, f, b, ty, node.b, node.ty, is_result, id)
        }
        let base = self.waiting.len()
        var (op, of) = (Op.Call, NONE)
        if kind == Kind.BoxedFn || kind == Kind.CFnType {
            op = Op.CallBoxed
            let value = self.expr(p, f, b, node.a)
            of = self.hold(p, b, value, node.a, b.list(node.b).iter().any(fn(arg) => self.may_write(arg)), false)
            self.arguments(p, f, b, NONE, node.b, NONE, NONE)
        } else {
            of = self.function_number(ty)
            self.arguments(p, f, b, node.a, node.b, NONE, NONE)
        }
        if self.has_ended {
            self.waiting.truncate(base)
            return NONE
        }
        let behind = self.new_block()
        let to = self.target(p, node.ty, is_result)
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(behind)
        let _ = self.take_waiting(base)
        self.end(op, 0, to, of, at, id)
        self.begin(behind)
        self.result_of(p, to, is_result)
    }

    // An instruction that runs a closure, or starts it. `how` is what stands in front of the closure in `extra`.
    fn run(inout self, p: Program, op: Op, value: u32, how: Option[(u32, u32)], closure: u32, of: u32, ty: u32, id: u32) -> u32 {
        if self.has_ended { return NONE }
        let behind = self.new_block()
        let to = self.target(p, ty, false)
        let function = self.function_number(of)
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(behind)
        match how {
            Some(numbers) => {
                self.made.extra.push(numbers.0)
                self.made.extra.push(numbers.1)
            }
            None => {}
        }
        self.made.extra.push(function)
        self.made.extra.push(closure)
        self.end(op, 0, to, value, at, id)
        self.begin(behind)
        self.result_of(p, to, false)
    }

    // `with_ref` and the like.
    pub fn inside(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let (closure, name, first) = (b.number(node.b), b.number(node.b + 1), b.number(node.b + 2))
        let writes = self.may_write(closure)
        let of = p.checked_program.heads.pool.item(b.node(node.a).ty)
        var on = NONE
        if name == names.GET_MUT || name == names.MAKE_MUT {
            let place = self.place_of(p, f, b, node.a)
            if self.has_ended { return NONE }
            on = mir_types.INOUT | self.hold_place(p, place, node.a, writes)
        } else if of.kind == Kind.Declared && of.row() == p.checked_program.heads.decls.std_item(names.REGION_BOX) {
            let place = self.place_of(p, f, b, node.a)
            if self.has_ended { return NONE }
            let address = self.part_of(p, place, Step.Field, 0, p.known.fields(self.type_of(place))[checked 0])
            on = self.hold(p, b, mir_types.COPY | address, node.a, writes, false)
        } else {
            let value = self.looked_at(p, b, self.expr(p, f, b, node.a), node.a)
            on = self.hold(p, b, value, node.a, writes, p.has(b.node(node.a).ty, known.IS_AGGREGATE))
        }
        let value = self.expr(p, f, b, closure)
        // A `Pool` gives no address for a handle whose value is gone.
        let how = if name == names.GET_MUT || of.kind == Kind.Ptr { mir_types.GETS } else if name == names.MAKE_MUT { mir_types.MAKES } else { mir_types.LOOKS }
        let before = if first == NONE { NONE } else { self.function_number(first) }
        self.run(p, Op.Inside, on, Some((how, before)), value, b.node(closure).ty, node.ty, id)
    }

    // `thread_spawn`, `spawn` of a scope and `start` of a group. The closure ends on the other thread.
    pub fn spawn(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let writes = self.may_write(node.b)
        var on = NONE
        if node.a != NONE {
            let of = p.checked_program.heads.pool.item(b.node(node.a).ty)
            if of.row() == p.checked_program.heads.decls.std_item(names.THREAD_SCOPE) {
                let place = self.place_of(p, f, b, node.a)
                if self.has_ended { return NONE }
                on = mir_types.INOUT | self.hold_place(p, place, node.a, writes)
            } else {
                let value = self.expr(p, f, b, node.a)
                on = self.hold(p, b, value, node.a, writes, true)
            }
        }
        let value = self.expr(p, f, b, node.b)
        let closure = self.owned(p, value)
        self.run(p, Op.Spawn, on, None, closure, b.node(node.b).ty, node.ty, id)
    }
}
