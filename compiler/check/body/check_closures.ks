// Closures, functions that are values, and the calls of both.
//
// The body of a closure is checked where it is written and its nodes are in the body around it: see `Op.Closure`. Each name that it
// uses from outside is a local of its own, which hides the outer one. So a place in it is what it is elsewhere, and an instance gets
// its types in one go. MIR makes a function of it.

use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.ty.bounds
use check.body.callables
use check.body.callables.ClosureInfo
use check.body.check_calls.Callee
use check.body.check_calls.Given
use check.body.check_bodies.Checker
use check.body.check_columns.InPlace
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir
use check.body.hir.Op
use check.body.check_loops
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.borrow.moves
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// What is around the body of a closure while that is checked.
type Outside {
    result: u32,
    flags: u32,
    scope: usize,
    waiting: usize,
    skips_branch: bool,
    is_frozen: bool,
    makes_io: bool,
    runs_once: bool,
    first_inner: u32,
    loops: List[bool],
    in_place: Option[InPlace],
}

// Whether Rust copies such a value into a closure that only looks at it, if it is `Copy`. It has a pointer to all others.
fn is_small(kind: Kind) -> bool {
    kind != Kind.Declared && kind != Kind.Tuple && kind != Kind.Array && kind != Kind.Closure && kind != Kind.BoxedFn && !check_types.is_param(kind)
}

// Whether a captured local that is only looked at is copied, now that its type is known.
pub fn is_copied(inout h: Heads, s: Sources, ty: u32) -> bool {
    is_small(h.pool.item(ty).kind) && h.is_copy(s, ty) == Answer.Yes
}

impl Checker {
    // The names of locals that an expression or statement uses and does not declare itself, in the order of the program.
    pub fn free_names(self, f: File, id: u32, inout bound: List[u32], inout free: List[u32]) {
        if id == NONE { return }
        let node = self.node(f, id)
        let count = bound.len()
        match node.kind {
            NodeKind.Name => self.free_name(node.a, bound, &free),
            NodeKind.Array => self.free_list(f, node.a, node.b, &bound, &free),
            NodeKind.Tuple => self.free_list(f, node.a, node.b, &bound, &free),
            NodeKind.FStr => self.free_list(f, node.a, node.b, &bound, &free),
            NodeKind.FStrValue => self.free_names(f, node.a, &bound, &free),
            NodeKind.FStrFormat => self.free_names(f, node.a, &bound, &free),
            NodeKind.StructLit => self.free_list(f, node.b + 2 + f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1), &bound, &free),
            NodeKind.FieldInit => self.free_names(f, node.b, &bound, &free),
            NodeKind.Field => self.free_names(f, node.a, &bound, &free),
            NodeKind.Slice => {
                self.free_names(f, node.a, &bound, &free)
                self.free_list(f, node.b, 2, &bound, &free)
            }
            NodeKind.Call => {
                self.free_name(node.a, bound, &free)
                self.free_arguments(f, node.b, &bound, &free)
            }
            NodeKind.MethodCall => {
                self.free_names(f, node.a, &bound, &free)
                self.free_arguments(f, node.b + 1, &bound, &free)
            }
            NodeKind.CallValue => {
                self.free_names(f, node.a, &bound, &free)
                self.free_list(f, node.b + 1, f.tree.number(self.part, node.b), &bound, &free)
            }
            NodeKind.If => {
                self.free_names(f, node.a, &bound, &free)
                self.free_list(f, node.b, 2, &bound, &free)
            }
            NodeKind.Match => {
                self.free_names(f, node.a, &bound, &free)
                self.free_list(f, node.b + 1, f.tree.number(self.part, node.b), &bound, &free)
            }
            NodeKind.Arm => {
                self.names_in(f, node.a, &bound)
                self.free_names(f, node.b, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.Closure => {
                let (captures, params) = (f.tree.number(self.part, node.b + 1), f.tree.number(self.part, node.b + 2))
                for i in 0..captures { self.free_name(self.node(f, f.tree.number(self.part, node.b + 3 + i)).a, bound, &free) }
                for i in 0..params { bound.push(self.node(f, f.tree.number(self.part, node.b + 3 + captures + i)).a) }
                self.free_names(f, node.a, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.Block => {
                self.free_list(f, node.a, node.b, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.ValueBlock => {
                self.free_list(f, node.a, node.b, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.ParFor => {
                self.free_list(f, node.b + 2, 4, &bound, &free)
                for i in 0..2u32 { bound.push(f.tree.number(self.part, node.b + i)) }
                self.free_names(f, node.a, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.Reduce => {
                self.free_names(f, node.a, &bound, &free)
                if node.b >= 4 { self.free_names(f, node.b - 4, &bound, &free) }
            }
            NodeKind.VectorFor => self.free_range(f, node, &bound, &free),
            NodeKind.ForRange => self.free_range(f, node, &bound, &free),
            NodeKind.ForEach => {
                self.free_names(f, f.tree.number(self.part, node.b), &bound, &free)
                for i in 0..f.tree.number(self.part, node.b + 2) { bound.push(f.tree.number(self.part, node.b + 3 + i)) }
                self.free_names(f, node.a, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.TaskGroup => {
                bound.push(node.a)
                self.free_names(f, node.b, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.Region => {
                bound.push(node.a)
                self.free_names(f, node.b, &bound, &free)
                bound.truncate(count)
            }
            NodeKind.Let => {
                self.free_names(f, node.b, &bound, &free)
                bound.push(node.a)
            }
            NodeKind.Var => {
                self.free_names(f, node.b, &bound, &free)
                bound.push(node.a)
            }
            NodeKind.TypedLet => {
                self.free_names(f, f.tree.number(self.part, node.b + 1), &bound, &free)
                bound.push(node.a)
            }
            NodeKind.TypedVar => {
                self.free_names(f, f.tree.number(self.part, node.b + 1), &bound, &free)
                bound.push(node.a)
            }
            NodeKind.TupleLet => self.free_tuple(f, node, &bound, &free),
            NodeKind.TupleVar => self.free_tuple(f, node, &bound, &free),
            NodeKind.TupleField => self.free_names(f, node.a, &bound, &free),
            NodeKind.NamedArg => self.free_names(f, node.a, &bound, &free),
            NodeKind.InoutArg => self.free_names(f, node.a, &bound, &free),
            NodeKind.MoveArg => self.free_names(f, node.a, &bound, &free),
            NodeKind.Move => self.free_names(f, node.a, &bound, &free),
            NodeKind.Try => self.free_names(f, node.a, &bound, &free),
            NodeKind.Checked => self.free_names(f, node.a, &bound, &free),
            NodeKind.Neg => self.free_names(f, node.a, &bound, &free),
            NodeKind.Not => self.free_names(f, node.a, &bound, &free),
            NodeKind.Return => self.free_names(f, node.a, &bound, &free),
            NodeKind.Unsafe => self.free_names(f, node.a, &bound, &free),
            NodeKind.Relaxed => self.free_names(f, node.a, &bound, &free),
            NodeKind.Comptime => self.free_names(f, node.a, &bound, &free),
            NodeKind.CancelShield => self.free_names(f, node.a, &bound, &free),
            NodeKind.Loop => self.free_names(f, node.a, &bound, &free),
            NodeKind.Defer => self.free_names(f, node.a, &bound, &free),
            NodeKind.ErrDefer => self.free_names(f, node.a, &bound, &free),
            _ => {
                if check_exprs.operator(node.kind) == 18 && node.kind != NodeKind.Index && node.kind != NodeKind.While && !is_assignment(node.kind) { return }
                self.free_names(f, node.a, &bound, &free)
                self.free_names(f, node.b, &bound, &free)
            }
        }
    }

    fn free_name(self, name: u32, bound: List[u32], inout free: List[u32]) {
        if self.find_local(name).is_none() || bound.contains(name) || free.contains(name) { return }
        free.push(name)
    }

    fn free_list(self, f: File, from: u32, count: u32, inout bound: List[u32], inout free: List[u32]) {
        for i in 0..count { self.free_names(f, f.tree.number(self.part, from + i), &bound, &free) }
    }

    fn free_range(self, f: File, node: tree.Node, inout bound: List[u32], inout free: List[u32]) {
        let count = bound.len()
        self.free_list(f, node.b + 1, 2, &bound, &free)
        bound.push(f.tree.number(self.part, node.b))
        self.free_names(f, node.a, &bound, &free)
        bound.truncate(count)
    }

    fn free_tuple(self, f: File, node: tree.Node, inout bound: List[u32], inout free: List[u32]) {
        self.free_names(f, node.a, &bound, &free)
        for i in 0..f.tree.number(self.part, node.b + 1) { bound.push(f.tree.number(self.part, node.b + 2 + i)) }
    }

    // Those in `[n, m, type arguments, arguments]`. In `fs[i](x)` the index looks like a type argument.
    fn free_arguments(self, f: File, at: u32, inout bound: List[u32], inout free: List[u32]) {
        let (types, count) = (f.tree.number(self.part, at), f.tree.number(self.part, at + 1))
        for i in 0..types { self.free_index(f, f.tree.number(self.part, at + 2 + i), &bound, &free) }
        self.free_list(f, at + 2 + types, count, &bound, &free)
    }

    fn free_index(self, f: File, id: u32, inout bound: List[u32], inout free: List[u32]) {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.NameType => self.free_name(if node.b == names.NO_NAME { node.a } else { node.b }, bound, &free),
            NodeKind.AppType => {
                if f.tree.number(self.part, node.b + 1) != 1 { return }
                let qualifier = f.tree.number(self.part, node.b)
                self.free_name(if qualifier == names.NO_NAME { node.a } else { qualifier }, bound, &free)
                self.free_index(f, f.tree.number(self.part, node.b + 2), &bound, &free)
            }
            NodeKind.UnitType => {}
            NodeKind.TupleType => {}
            NodeKind.PtrType => {}
            NodeKind.FnType => {}
            NodeKind.CFnType => {}
            NodeKind.ConstInt => {}
            _ => self.free_names(f, id, &bound, &free),
        }
    }

    // The names that a pattern gives to parts.
    fn names_in(self, f: File, id: u32, inout bound: List[u32]) {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.NamePattern => bound.push(node.a),
            NodeKind.TuplePattern => { for i in 0..node.b { self.names_in(f, f.tree.number(self.part, node.a + i), &bound) } }
            NodeKind.VariantPattern => {
                for i in 0..f.tree.number(self.part, node.b + 3) { self.names_in(f, f.tree.number(self.part, node.b + 5 + 2 * i), &bound) }
            }
            _ => {}
        }
    }

    // A closure where the type `want` is needed: a `FnType` or `BoxedFn` gives the types that it does not write.
    pub fn closure(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let item = if want == NONE { h.pool.item(check_types.ERROR) } else { h.pool.item(want) }
        if item.kind == Kind.CFnType { return Err(self.wrong(Wrong.ClosureForC, self.node(f, id))) }
        let has_sig = item.kind == Kind.FnType || item.kind == Kind.BoxedFn
        self.closure_for(&h, s, f, id, if has_sig { want } else { NONE }, has_sig, item.kind == Kind.BoxedFn && item.a & tree.SYNC_MARK != 0)
    }

    // The same for the parameters of `sig`, or `NONE`. Its result only counts if it `has_result`. Of one that `is_frozen`, several
    // threads may call it at once.
    pub fn closure_for(inout self, inout h: Heads, s: Sources, f: File, id: u32, sig: u32, has_result: bool, is_frozen: bool) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let runs_once = self.starts_once
        self.starts_once = false
        let (written, captures, params) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1), f.tree.number(self.part, node.b + 2))
        let base = self.waiting.len()
        let hints = if sig == NONE { 0usize } else { h.pool.list(h.pool.item(sig)).len() - 1 }
        // The result, and behind it the types of the parameters.
        self.waiting.push(NONE)
        for i in 0..params {
            let param = self.node(f, f.tree.number(self.part, node.b + 3 + captures + i))
            let hint = if i.to_usize() < hints { h.pool.list(h.pool.item(sig))[checked i.to_usize() + 1] } else { NONE }
            var ty = hint
            if param.b != NONE {
                ty = h.argument(s, f, self.place(), param.b)?
                if hint != NONE && written_type(&h, hint) == ty { ty = hint }
            }
            if ty == NONE { return Err(self.wrong_name(Wrong.NeedsParamType, param, param.a)) }
            self.waiting.push(ty)
        }
        if written != NONE { self.waiting[checked base] = h.argument(s, f, self.place(), written)? } else if has_result { self.waiting[checked base] = h.pool.list(h.pool.item(sig))[checked 0] }
        for i in 0..params {
            let param = self.node(f, f.tree.number(self.part, node.b + 3 + captures + i))
            self.check_variable(param, param.a)?
            for k in 0..i {
                let other = self.node(f, f.tree.number(self.part, node.b + 3 + captures + k)).a
                if other == param.a && other != names.UNDERSCORE { return Err(self.wrong_name(Wrong.TwiceParam, param, param.a)) }
            }
        }
        for i in 0..captures {
            let capture = self.node(f, f.tree.number(self.part, node.b + 3 + i))
            for k in 0..i { if self.node(f, f.tree.number(self.part, node.b + 3 + k)).a == capture.a { return Err(self.wrong_name(Wrong.TwiceCaptured, capture, capture.a)) } }
        }
        // What it captures: the place or value, and the flags of the local that has it inside.
        let captured = self.waiting.len()
        var names_of = List[u32].new()
        for i in 0..captures {
            let capture = self.node(f, f.tree.number(self.part, node.b + 3 + i))
            let (made, flags) = self.explicit_capture(&h, s, capture, is_frozen)?
            names_of.push(capture.a)
            self.waiting.push(made)
            self.waiting.push(flags)
        }
        var free = List[u32].new()
        var bound = List[u32].with_capacity(params.to_usize())
        for i in 0..params { bound.push(self.node(f, f.tree.number(self.part, node.b + 3 + captures + i)).a) }
        self.free_names(f, node.a, &bound, &free)
        for name in free {
            if names_of.contains(name) { continue }
            let (made, flags) = self.implicit_capture(&h, s, node, name)?
            names_of.push(name)
            self.waiting.push(made)
            self.waiting.push(flags)
        }
        var outside = Outside(
            result: self.body.result, flags: self.flags, scope: self.scope(), waiting: self.waiting.len(), skips_branch: self.skips_branch, is_frozen: self.is_frozen,
            makes_io: self.makes_io, runs_once: self.runs_once, first_inner: self.first_inner, loops: List.new(), in_place: None,
        )
        swap(&outside.loops, &self.loops)
        swap(&outside.in_place, &self.in_place)
        self.flags = (self.flags & !(check_bodies.IN_DEFER | check_bodies.IN_PAR)) | check_bodies.IN_CLOSURE
        self.skips_branch = false
        self.is_frozen = is_frozen
        self.makes_io = false
        self.runs_once = runs_once
        self.hide_locals()
        let first = self.body.locals.len().wrapping_to_u32()
        for (i, name) in names_of.iter().enumerate() {
            let ty = self.ty(self.waiting[checked captured + 2 * i])
            let local = self.add_local(name, ty, self.waiting[checked captured + 2 * i + 1])
            let is_own = self.waiting[checked captured + 2 * i + 1] & hir.IS_MOVE != 0
            if h.is_copy(s, ty) != Answer.Yes {
                if runs_once && is_own { self.body.locals[checked local.to_usize()].flags = hir.IS_GIVEN | hir.IS_MOVE | hir.IS_VAR } else { self.states[checked local.to_usize()] |= check_bodies.BORROWED }
            }
            let of = self.body.node(self.waiting[checked captured + 2 * i])
            self.outer.push((local, if of.op == Op.Move { self.body.node(of.a).a } else { of.a }))
        }
        var has_inout = false
        for i in 0..params {
            let param = self.node(f, f.tree.number(self.part, node.b + 3 + captures + i))
            let ty = self.waiting[checked base + 1 + i.to_usize()]
            let is_inout = param.kind == NodeKind.InoutClosureParam
            has_inout |= is_inout
            let local = self.add_local(param.a, ty, if is_inout { hir.IS_INOUT | hir.IS_VAR } else { 0 })
            if h.code.record_syms { self.note_local_decl(&h, f, local, param.a, param.first, param.last) }
            if h.is_copy(s, ty) != Answer.Yes { self.states[checked local.to_usize()] |= check_bodies.BORROWED }
        }
        self.first_inner = self.body.locals.len().wrapping_to_u32()
        let result = self.waiting[checked base]
        self.body.result = if result == NONE { check_types.UNIT } else { result }
        let first_node = self.body.nodes.len().wrapping_to_u32()
        let r: Result[u32, Fail] = match self.owned_value(&h, s, f, node.a, result) {
            Ok(made) => {
                if result == check_types.UNIT && self.ty(made) != check_types.UNIT && !self.ends[checked made.to_usize()] {
                    match self.check_used(&h, s, f, node.a, made) {
                        Ok(true) => {
                            let stmts = self.waiting.len()
                            self.waiting.push(made)
                            Ok(self.end_block(stmts, NONE, check_types.UNIT, self.node(f, node.a)))
                        }
                        Ok(false) => Ok(made),
                        Err(fail) => Err(fail),
                    }
                } else {
                    Ok(made)
                }
            }
            Err(fail) => Err(fail),
        }
        self.leave(outside.scope)
        self.waiting.truncate(outside.waiting)
        self.body.result = outside.result
        self.flags = outside.flags
        self.skips_branch = outside.skips_branch
        self.is_frozen = outside.is_frozen
        self.runs_once = outside.runs_once
        self.first_inner = outside.first_inner
        swap(&outside.loops, &self.loops)
        swap(&outside.in_place, &self.in_place)
        let makes_io = self.makes_io
        self.makes_io |= outside.makes_io
        let made = r?
        if result != NONE && self.ty(made) != result {
            let at = self.node(f, node.a)
            var e = BodyError.new(Wrong.ClosureReturns, at.first, at.last)
            e.ty = result
            e.ty2 = self.ty(made)
            return Err(self.fail(e))
        }
        // Its type, and what is known about that.
        let own = h.own_item(s, self.body.row)
        let known = self.waiting.len()
        for i in 0..h.pool.list(h.pool.item(own)).len() { self.waiting.push(h.here(s, h.pool.list(h.pool.item(own))[checked i])?) }
        let place = h.closures.id(self.body.row, id)
        h.pool.start()
        for arg in self.waiting[checked known..] { h.pool.push(arg) }
        let ty = h.pool.end(Kind.Closure, place)
        self.waiting.truncate(known)
        h.pool.start()
        h.pool.push(self.ty(made))
        for i in 0..params.to_usize() { h.pool.push(self.waiting[checked base + 1 + i]) }
        let sig = h.pool.end(Kind.FnType, 0)
        h.pool.start()
        for i in 0..names_of.len() { if self.waiting[checked captured + 2 * i + 1] & hir.IS_MOVE != 0 { h.pool.push(self.ty(self.waiting[checked captured + 2 * i])) } }
        let taken = h.pool.end(Kind.Tuple, 0)
        h.pool.start()
        for i in 0..names_of.len() { if self.waiting[checked captured + 2 * i + 1] & hir.IS_MOVE == 0 { h.pool.push(self.ty(self.waiting[checked captured + 2 * i])) } }
        let borrowed = h.pool.end(Kind.Tuple, 0)
        var copies_writer = false
        for i in 0..names_of.len() { copies_writer |= self.waiting[checked captured + 2 * i + 1] & hir.IS_COPIED != 0 && h.pool.item(self.ty(self.waiting[checked captured + 2 * i])).kind == Kind.SliceMut }
        let flags = (if copies_writer { callables.COPIES_WRITER } else { 0 }) | (if is_frozen { callables.IS_FROZEN } else { 0 }) | (if has_inout { callables.HAS_INOUT } else { 0 }) | (if makes_io { callables.MAKES_IO } else { 0 })
        let _ = h.closures.infos.insert(ty, ClosureInfo(sig: sig, taken: taken, borrowed: borrowed, flags: flags))
        let start = self.push_extra(first)
        self.body.extra.push(self.body.locals.len().wrapping_to_u32())
        self.body.extra.push(names_of.len().wrapping_to_u32())
        for i in 0..names_of.len() { self.body.extra.push(self.waiting[checked captured + 2 * i]) }
        self.body.extra.push(params)
        self.body.extra.push(first_node)
        self.waiting.truncate(base)
        Ok(self.add(Op.Closure, made, start, ty, node))
    }

    fn owned_value(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let made = self.expr(&h, s, f, id, want)?
        self.consume(&h, s, made)
    }

    // `&x` or `move x` in front of the parameters.
    pub fn explicit_capture(inout self, inout h: Heads, s: Sources, capture: tree.Node, is_frozen: bool) -> Result[(u32, u32), Fail] {
        let local = match self.use_local(capture.a) {
            Some(local) => local,
            None => return Err(self.wrong_name(Wrong.CapturesUndefined, capture, capture.a)),
        }
        let state = self.states[checked local.to_usize()]
        if state & check_bodies.BROKEN != 0 { return Err(Fail.Reported) }
        if state & check_bodies.VIRTUAL != 0 { return Err(self.wrong_name(Wrong.CapturesElement, capture, capture.a)) }
        let of = self.body.locals[checked local.to_usize()]
        let is_captured = of.flags & hir.IS_CAPTURED != 0
        let place = self.add(Op.Local, local, 0, of.ty, capture)
        if capture.kind == NodeKind.InoutCapture {
            if is_captured && of.flags & hir.IS_VAR == 0 && self.is_frozen && of.flags & (hir.IS_MOVE | hir.IS_COPIED) != 0 { return Err(self.wrong_name(Wrong.CapturesFrozen, capture, capture.a)) }
            if of.flags & hir.IS_VAR == 0 { return Err(self.wrong_name(Wrong.CapturesImmutable, capture, capture.a)) }
            return Ok((place, hir.IS_CAPTURED | hir.IS_INOUT | hir.IS_VAR))
        }
        let copy = h.is_copy(s, of.ty)
        if copy == Answer.Unknown { return Err(Fail.Open) }
        let flags = hir.IS_CAPTURED | hir.IS_MOVE | (if is_frozen { 0 } else { hir.IS_VAR })
        if is_captured {
            if of.flags & (hir.IS_MOVE | hir.IS_COPIED) == 0 { return Err(self.wrong_name(Wrong.MovesBorrowed, capture, capture.a)) }
            if copy != Answer.Yes { return Err(self.not_copied(&h, s, Wrong.MovesCaptured, capture, capture.a, of.ty)?) }
            return Ok((place, flags))
        }
        if copy == Answer.Yes && !bounds.holds_exclusive(&h, s, of.ty)? { return Ok((place, flags)) }
        if !self.take(local) { return Err(self.cannot_move(&h, s, place, moves.AS_MOVE, capture)?) }
        self.check_stays(h, s, local, capture)?
        Ok((self.add(Op.Move, place, 0, of.ty, capture), flags))
    }

    // A name that the closure `node` uses without saying how.
    fn implicit_capture(inout self, inout h: Heads, s: Sources, node: tree.Node, name: u32) -> Result[(u32, u32), Fail] {
        let local = match self.use_local(name) {
            Some(local) => local,
            None => return Err(Fail.Open),
        }
        let state = self.states[checked local.to_usize()]
        if state & check_bodies.BROKEN != 0 { return Err(Fail.Reported) }
        if state & check_bodies.VIRTUAL != 0 { return Err(self.wrong_name(Wrong.CapturesElement, node, name)) }
        let of = self.body.locals[checked local.to_usize()]
        var is_copied = is_copied(&h, s, of.ty)
        // The closure around it borrows it too.
        if of.flags & hir.IS_CAPTURED != 0 && of.flags & (hir.IS_MOVE | hir.IS_COPIED) == 0 { is_copied = false }
        // The closure around it has a value of its own.
        if of.flags & hir.IS_CAPTURED != 0 && of.flags & (hir.IS_MOVE | hir.IS_COPIED) != 0 {
            match h.is_copy(s, of.ty) {
                Answer.Yes => { is_copied = true }
                Answer.Unknown => return Err(Fail.Open),
                _ => return Err(self.not_copied(&h, s, Wrong.CapturesCaptured, node, name, of.ty)?),
            }
        }
        Ok((self.add(Op.Local, local, 0, of.ty, node), hir.IS_CAPTURED | (if is_copied { hir.IS_COPIED } else { 0 })))
    }

    fn not_copied(inout self, inout h: Heads, s: Sources, kind: Wrong, at: tree.Node, name: u32, ty: u32) -> Result[Fail, Fail] {
        var e = BodyError.new(kind, at.first, at.last)
        e.name = name
        e.ty = ty
        e.number = h.copy_fix(s, self.module, ty)?
        Ok(self.fail(e))
    }

    // Whether a place is a part of what a closure captured. Fails if the closure cannot change that.
    pub fn check_captured(inout self, h: Heads, place: u32, at: tree.Node) -> Result[bool, Fail] {
        let root = self.start_of(place)
        if root.op != Op.Local { return Ok(false) }
        let local = self.body.locals[checked root.a.to_usize()]
        if local.flags & hir.IS_CAPTURED == 0 { return Ok(false) }
        if local.flags & hir.IS_VAR != 0 || self.is_in_slice_mut(h, place) { return Ok(true) }
        let is_own = local.flags & (hir.IS_MOVE | hir.IS_COPIED) != 0
        Err(self.wrong_name(if is_own && self.is_frozen { Wrong.CapturesFrozen } else { Wrong.ReadOnlyCapture }, at, local.name))
    }

    // `f(..)`, where `f` is a place that has the name `name` in errors, or `NO_NAME`. `None` if it is no function.
    pub fn call_place(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, name: u32, place: u32, from: u32, count: u32) -> Result[Option[u32], Fail] {
        let ty = self.ty(place)
        if !h.is_callable(s, ty) { return Ok(None) }
        let item = h.pool.item(ty)
        let sig = h.sig_of(s, ty)
        if sig == NONE { return Err(Fail.Open) }
        let base = self.waiting.len()
        let params = h.pool.list(h.pool.item(sig)).len().wrapping_to_u32() - 1
        if item.kind == Kind.BoxedFn || item.kind == Kind.CFnType {
            if item.kind == Kind.CFnType && self.flags & check_bodies.IN_UNSAFE == 0 { return Err(self.wrong_name(Wrong.UnsafeC, node, name)) }
            if count != params { return Err(self.wrong_count(Wrong.BoxedArgCount, node, name, params, count)) }
            for i in 0..count {
                let g = self.given(f, f.tree.number(self.part, from + i))
                let wanted = h.pool.list(h.pool.item(sig))[checked i.to_usize() + 1]
                let made = self.expr(&h, s, f, g.value, wanted)?
                if self.ty(made) != wanted { return Err(self.wrong_argument(h, f, g, wanted, made)) }
                self.waiting.push(made)
            }
        } else if item.kind == Kind.FnItem {
            let at = h.spot(s, item.row())
            self.args(&h, s, f, node, Callee(name: name, row: item.row(), at: Some(at), count: params, only: NONE, types: NONE, skip: 0, closure: NONE), from, count, NONE)?
        } else {
            for i in 0..params.to_usize() + 1 { self.waiting.push(h.pool.list(h.pool.item(sig))[checked i]) }
            let closure = if item.kind == Kind.Closure { ty } else { NONE }
            self.args(&h, s, f, node, Callee(name: name, row: NO_ROW, at: None, count: params, only: NONE, types: base.wrapping_to_u32(), skip: 0, closure: closure), from, count, NONE)?
        }
        let args = if item.kind == Kind.BoxedFn || item.kind == Kind.CFnType || item.kind == Kind.FnItem { base } else { base + params.to_usize() + 1 }
        let start = self.end_list(args)
        self.waiting.truncate(base)
        Ok(Some(self.add(Op.CallValue, place, start, h.pool.list(h.pool.item(sig))[checked 0], node)))
    }

    // `fs[i](x)`, `make()(x)`. A new value is kept for the call.
    pub fn call_value(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let callee = self.node(f, node.a)
        let (from, count) = (node.b + 1, f.tree.number(self.part, node.b))
        if callee.kind != NodeKind.Call && callee.kind != NodeKind.MethodCall && callee.kind != NodeKind.CallValue {
            let place = self.place_of(&h, s, f, node.a)?
            return self.call_of(&h, s, f, node, place, from, count)
        }
        let made = self.expr(&h, s, f, node.a, NONE)?
        if self.op(made) == Op.Deref { return self.call_of(&h, s, f, node, made, from, count) }
        let value = self.consume(&h, s, made)?
        let base = self.waiting.len()
        let local = self.add_local(names.NO_NAME, self.ty(value), hir.IS_VAR)
        self.waiting.push(self.add(Op.Let, local, value, check_types.UNIT, callee))
        let place = self.add(Op.Local, local, 0, self.ty(value), node)
        let call = self.call_of(&h, s, f, node, place, from, count)?
        Ok(self.end_block(base, call, self.ty(call), node))
    }

    pub fn call_of(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, place: u32, from: u32, count: u32) -> Result[u32, Fail] {
        match self.call_place(&h, s, f, node, names.NO_NAME, place, from, count)? {
            Some(made) => Ok(made),
            None => Err(self.wrong_type(Wrong.NoFunction, node, self.ty(place))),
        }
    }

    // `place[i]` for the call `place[i](..)`, whose index looks like the type argument `id`. `None` if it is one.
    pub fn called_element(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, place: u32, id: u32) -> Result[Option[u32], Fail] {
        let of = self.element(h, place)
        if of == NONE { return Ok(None) }
        let index = self.index_of(&h, s, f, id)?
        if index == NONE { return Ok(None) }
        if self.ty(index) != check_types.USIZE {
            let at = self.node(f, id)
            return Err(self.wrong_type(Wrong.IndexType, at, self.ty(index)))
        }
        Ok(Some(self.add(Op.Index, place, index, of, node)))
    }

    // A type argument as an expression, or `NONE`.
    fn index_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.NameType => {
                if node.b != names.NO_NAME { return Err(Fail.Open) }
                self.name(&h, s, f, id, node, check_types.USIZE)
            }
            NodeKind.ConstInt => Ok(self.add(Op.Value, h.pool.int(check_types.USIZE, tree.join_u64(node.a, node.b).to_u128()), 0, check_types.USIZE, node)),
            NodeKind.AppType => Err(Fail.Open),
            NodeKind.UnitType => Ok(NONE),
            NodeKind.TupleType => Ok(NONE),
            NodeKind.PtrType => Ok(NONE),
            NodeKind.FnType => Ok(NONE),
            NodeKind.CFnType => Ok(NONE),
            _ => self.expr(&h, s, f, id, check_types.USIZE),
        }
    }

    // The function `row` as a value, or `NONE` if it has type parameters.
    pub fn fn_value(inout self, inout h: Heads, s: Sources, node: tree.Node, row: RowId, want: u32) -> Result[u32, Fail] {
        let at = h.spot(s, row)
        if at.decl.kind != NodeKind.Fn { return Ok(NONE) }
        let (written, hidden) = h.own_params(s, row)
        if written + hidden > 0 { return Ok(NONE) }
        if h.has_values(s, row) || h.fn_params(s, row) > 0 { return Err(Fail.Open) }
        let name = h.decls.rows[checked row].name
        if (name == names.MAIN && h.decls.module(h.decls.rows[checked row]) == ROOT) || h.has_attribute(s, row, names.TEST) { return Err(self.wrong_name(Wrong.ProgramStart, node, name)) }
        if s.file(at.which).tree.number(at.part, at.decl.b + 2) != NONE { return Err(self.wrong_name(Wrong.RequiresValue, node, name)) }
        let state = h.ask(s, row)
        if state == State.Wrong { return Err(Fail.Reported) }
        if state != State.Right { return Err(Fail.Open) }
        h.pool.start()
        let made = h.pool.end_row(Kind.FnItem, row)
        if want != NONE && h.pool.item(want).kind == Kind.CFnType {
            var fits = h.pool.list(h.pool.item(want)).len() == h.of(row).len()
            let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
            for p in 0..count { if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)).kind != NodeKind.Param { fits = false } }
            if fits { for (i, ty) in h.pool.list(h.pool.item(want)).iter().enumerate() { if ty != h.of(row)[checked i] { fits = false } } }
            if fits { return Ok(self.add(Op.Function, made, 0, want, node)) }
            var e = BodyError.new(Wrong.CallbackType, node.first, node.last)
            e.name = name
            e.ty = want
            return Err(self.fail(e))
        }
        if s.file(at.which).tree.number(at.part, at.decl.b) & tree.UNSAFE != 0 { return Err(self.wrong_name(Wrong.UnsafeValue, node, name)) }
        let result = h.of(row)[checked 0]
        if result == check_types.NEVER { return Err(self.wrong_name(Wrong.NeverValue, node, name)) }
        if check_types.is_place(h.pool.item(result).kind) {
            var e = BodyError.new(Wrong.PlaceValue, node.first, node.last)
            e.name = name
            e.ty = result
            return Err(self.fail(e))
        }
        Ok(self.add(Op.Function, made, 0, made, node))
    }

    // `value` for a parameter with the `FnType` `sig`, in which `NONE` stands for what is not known yet.
    pub fn callable_arg(inout self, inout h: Heads, s: Sources, f: File, value: u32, sig: Slice[u32]) -> Result[u32, Fail] {
        let has_params = !sig[checked 1..].contains(NONE)
        if !has_params { return self.expr(&h, s, f, value, NONE) }
        h.pool.start()
        for ty in sig { h.pool.push(if ty == NONE { check_types.ERROR } else { ty }) }
        let wanted = h.pool.end(Kind.FnType, 0)
        if sig[checked 0] != NONE { return self.expr(&h, s, f, value, wanted) }
        if self.node(f, value).kind == NodeKind.Closure { self.closure_for(&h, s, f, value, wanted, false, false) } else { self.expr(&h, s, f, value, NONE) }
    }

    // Whether what is passed for a function of type `wanted` is one with these types.
    pub fn check_callable(inout self, inout h: Heads, s: Sources, made: u32, wanted: u32, at: tree.Node) -> Result[(), Fail] {
        let ty = self.ty(made)
        var e = BodyError.new(Wrong.NoCallable, at.first, at.last)
        e.ty = wanted
        e.ty2 = ty
        if !h.is_callable(s, ty) { return Err(self.fail(e)) }
        let sig = h.sig_of(s, ty)
        if sig == NONE { return Err(Fail.Open) }
        if h.has_inout(s, ty) {
            e.kind = Wrong.InoutCallable
            e.number = if h.pool.item(ty).kind == Kind.FnItem { 1 } else { 0 }
            return Err(self.fail(e))
        }
        if h.pool.list(h.pool.item(sig)) == h.pool.list(h.pool.item(wanted)) { return Ok(()) }
        e.kind = Wrong.OtherCallable
        e.ty2 = sig
        Err(self.fail(e))
    }

    // `Box.new(value)` for a closure, where `node` is all of it and `want` the type that is needed.
    pub fn box_closure(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, value: u32, want: u32) -> Result[u32, Fail] {
        let made = self.expr(&h, s, f, value, want)?
        let at = self.node(f, value)
        let ty = self.ty(made)
        if h.pool.item(ty).kind != Kind.Closure { return Err(self.wrong_type(Wrong.BoxesOther, at, ty)) }
        let info = match h.closure(s, ty) {
            Some(info) => info,
            None => return Err(Fail.Open),
        }
        if !h.pool.list(h.pool.item(info.borrowed)).is_empty() || h.is_second_class(s, info.taken)? { return Err(self.wrong(Wrong.BoxBorrows, at)) }
        if info.flags & callables.HAS_INOUT != 0 { return Err(self.wrong(Wrong.BoxInout, at)) }
        var seen = List[u32].new()
        if self.module != STD && (info.flags & callables.MAKES_IO != 0 || check_loops.holds_io(&h, s, info.taken, &seen)?) { return Err(self.wrong(Wrong.BoxKeepsIo, at)) }
        let marks = if want != NONE && h.pool.item(want).kind == Kind.BoxedFn { h.pool.item(want).a } else { 0 }
        self.check_marks(&h, s, made, info, marks, at)?
        let boxed = h.with_args_of(Kind.BoxedFn, marks, info.sig)
        Ok(self.add(Op.BoxClosure, made, 0, boxed, node))
    }

    // Whether a closure keeps what its box promises to other threads.
    fn check_marks(inout self, inout h: Heads, s: Sources, made: u32, info: ClosureInfo, marks: u32, at: tree.Node) -> Result[(), Fail] {
        let count = h.pool.list(h.pool.item(info.taken)).len()
        if count == 0 { return Ok(()) }
        if marks & tree.SYNC_MARK != 0 && info.flags & callables.IS_FROZEN == 0 { return Err(self.wrong(Wrong.MayChange, at)) }
        for (number, mark) in [tree.SENDABLE_MARK, tree.SYNC_MARK][..].iter().enumerate() {
            if marks & mark == 0 { continue }
            let of = h.decls.std_item(if number == 0 { names.SENDABLE } else { names.SYNC })
            for i in 0..count {
                var e = BodyError.new(Wrong.NotSureMarker, at.first, at.last)
                e.number = number.wrapping_to_u32()
                if self.op(made) != Op.Closure { return Err(self.fail(e)) }
                let ty = h.pool.list(h.pool.item(info.taken))[checked i]
                if ty == check_types.STR || bounds.implements(&h, s, of, ty)? { continue }
                e.kind = Wrong.CapturedNoMarker
                e.name = self.body.locals[checked (self.body.number(self.body.node(made).b)).to_usize() + i].name
                e.ty = ty
                return Err(self.fail(e))
            }
        }
        Ok(())
    }

    // An argument that has another type than the function needs.
    pub fn wrong_argument(inout self, h: Heads, f: File, g: Given, want: u32, made: u32) -> Fail {
        let at = self.node(f, g.node)
        let fail = self.mismatch(h, f, g.value, want, made, mistakes.ARGUMENT)
        match self.pending {
            Some(e) => {
                var with_mark = e
                with_mark.first = at.first
                with_mark.last = at.last
                self.pending = Some(with_mark)
            }
            None => {}
        }
        fail
    }
}

pub fn is_assignment(kind: NodeKind) -> bool {
    match kind {
        NodeKind.Assign => true,
        NodeKind.AddAssign => true,
        NodeKind.SubAssign => true,
        NodeKind.MulAssign => true,
        NodeKind.DivAssign => true,
        NodeKind.RemAssign => true,
        NodeKind.BitAndAssign => true,
        NodeKind.BitOrAssign => true,
        NodeKind.BitXorAssign => true,
        NodeKind.ShlAssign => true,
        NodeKind.ShrAssign => true,
        _ => false,
    }
}

// A type as a program writes it: an element that stays in its container has the type of the element.
pub fn written_type(inout h: Heads, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    if check_types.is_place(item.kind) || item.kind == Kind.Lent { return item.a }
    if item.kind != Kind.Tuple { return ty }
    var parts = List[u32].with_capacity(h.pool.list(item).len())
    for i in 0..h.pool.list(item).len() {
        let part = h.pool.list(item)[checked i]
        parts.push(written_type(&h, part))
    }
    h.pool.start()
    for part in parts { h.pool.push(part) }
    h.pool.end(Kind.Tuple, 0)
}
