// Statements.

use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.body.check_bodies.Checker
use check.body.check_bodies.Declared
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

comptime let ASSIGNS: Array[Op, 11] = [
    Op.Assign, Op.AddAssign, Op.SubAssign, Op.MulAssign, Op.DivAssign, Op.RemAssign, Op.BitAndAssign, Op.BitOrAssign, Op.BitXorAssign,
    Op.ShlAssign, Op.ShrAssign,
]

// The number of an assignment there, or 11 for another node.
fn assignment(kind: NodeKind) -> usize {
    match kind {
        NodeKind.Assign => 0,
        NodeKind.AddAssign => 1,
        NodeKind.SubAssign => 2,
        NodeKind.MulAssign => 3,
        NodeKind.DivAssign => 4,
        NodeKind.RemAssign => 5,
        NodeKind.BitAndAssign => 6,
        NodeKind.BitOrAssign => 7,
        NodeKind.BitXorAssign => 8,
        NodeKind.ShlAssign => 9,
        NodeKind.ShrAssign => 10,
        _ => 11,
    }
}

fn is_let(kind: NodeKind) -> bool {
    kind == NodeKind.Let || kind == NodeKind.Var || kind == NodeKind.TypedLet || kind == NodeKind.TypedVar
}

fn is_tuple_let(kind: NodeKind) -> bool {
    kind == NodeKind.TupleLet || kind == NodeKind.TupleVar
}

impl Checker {
    // Checks a statement, whose nodes then wait. `false` if it failed: the names that it declares are broken then.
    pub fn stmt_or_recover(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> bool {
        let node = self.node(f, id)
        let declared = self.declared.len()
        if is_let(node.kind) {
            self.declare(node.a, id)
        } else if is_tuple_let(node.kind) {
            for i in 0..f.tree.number(self.part, node.b + 1) { self.declare(f.tree.number(self.part, node.b + 2 + i), id) }
        }
        let point = self.point(h)
        let r = if tree.is_statement(node.kind) { self.stmt(&h, s, f, id, node) } else { self.unused(&h, s, f, id) }
        if self.settle(&h, point, r, node) {
            for i in declared..self.declared.len() {
                // The number of its name, up to here.
                let name = self.declared[checked i].local
                self.declared[checked i].local = self.find_local(name).unwrap_or(NONE)
            }
            return true
        }
        self.declared.truncate(declared)
        if is_let(node.kind) {
            self.declare_broken(node.a)
        } else if is_tuple_let(node.kind) {
            for i in 0..f.tree.number(self.part, node.b + 1) { self.declare_broken(f.tree.number(self.part, node.b + 2 + i)) }
        }
        false
    }

    fn declare(inout self, name: u32, stmt: u32) {
        if self.private[checked name.to_usize()] { return }
        self.declared.push(Declared(local: name, node: stmt, hides: self.find_local(name).is_some()))
    }

    fn declare_broken(inout self, name: u32) {
        let id = self.add_local(name, check_types.UNIT, hir.IS_VAR)
        self.states[checked id.to_usize()] = check_bodies.BROKEN
    }

    fn stmt(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node) -> Result[u32, Fail] {
        if is_let(node.kind) {
            let _ = self.check_variable(node, node.a)?
            let is_typed = node.kind == NodeKind.TypedLet || node.kind == NodeKind.TypedVar
            let value = if is_typed { f.tree.number(self.part, node.b + 1) } else { node.b }
            let made = self.bound(&h, s, f, if is_typed { f.tree.number(self.part, node.b) } else { NONE }, value)?
            let is_var = node.kind == NodeKind.Var || node.kind == NodeKind.TypedVar
            return self.bind(&h, s, f, node, value, made, is_var)
        }
        if is_tuple_let(node.kind) { return self.tuple_let(&h, s, f, node) }
        let at = assignment(node.kind)
        if at < ASSIGNS[..].len() { return self.assign_or_mark(&h, s, f, id, node, at) }
        match node.kind {
            NodeKind.ForRange => self.for_range(&h, s, f, node),
            NodeKind.ForEach => self.for_each(&h, s, f, node),
            NodeKind.While => self.while_loop(&h, s, f, node),
            NodeKind.Loop => self.endless(&h, s, f, node),
            NodeKind.Defer => self.deferred(&h, s, f, node),
            NodeKind.ErrDefer => self.deferred(&h, s, f, node),
            _ => Err(Fail.Open),
        }
    }

    // An assignment does not read the variable that it changes. If nobody has read that one yet, it stays so.
    fn assign_or_mark(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, at: usize) -> Result[u32, Fail] {
        let only = self.only_written(&h, s, f, node.a)?
        let r = self.assign(&h, s, f, id, node, at, only)
        if only != NONE && r.is_ok() && self.states[checked only.to_usize()] & check_bodies.NAMED == 0 {
            self.states[checked only.to_usize()] ^= check_bodies.READ
            self.states[checked only.to_usize()] |= check_bodies.ASSIGNED
        }
        r
    }

    // The variable that an assignment to this place changes, if nobody has read it, and if nothing else can see the change: it owns
    // nothing. Else `NONE`.
    fn only_written(self, inout h: Heads, s: Sources, f: File, target: u32) -> Result[u32, Fail] {
        var root = self.node(f, target)
        while root.kind == NodeKind.Field || root.kind == NodeKind.TupleField { root = self.node(f, root.a) }
        if root.kind != NodeKind.Name { return Ok(NONE) }
        let local = match self.find_local(root.a) {
            Some(local) => local,
            None => return Ok(NONE),
        }
        if self.states[checked local.to_usize()] & (check_bodies.READ | check_bodies.BROKEN | check_bodies.VIRTUAL) != 0 { return Ok(NONE) }
        let ty = self.body.locals[checked local.to_usize()].ty
        if check_exprs.is_number(ty) || ty == check_types.BOOL { return Ok(local) }
        let item = h.pool.item(ty)
        if item.kind != Kind.Tuple && !check_types.is_param(item.kind) && (item.kind != Kind.Declared || h.decls.rows[checked item.row()].kind != NodeKind.Type) { return Ok(NONE) }
        Ok(if self.needs_drop(&h, s, ty)? { NONE } else { local })
    }

    // `at` is the number of the operator in `ASSIGNS`. The value of a variable that is `only` written must not name it.
    fn assign(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, at: usize, only: u32) -> Result[u32, Fail] {
        let target = self.node(f, node.a)
        self.check_element(f, node.a, target)?
        let saved_flags = self.flags
        if at == 0 { self.flags |= check_bodies.IN_WRITE_LHS }
        let place_res = self.place_of(&h, s, f, node.a)
        self.flags = saved_flags
        let place = place_res?
        self.check_target(h, f, place, node.a, target)?
        let ty = self.ty(place)
        let is_shift = at > 8
        if only != NONE { self.states[checked only.to_usize()] &= !check_bodies.NAMED }
        let made = self.expr(&h, s, f, node.b, if is_shift && check_exprs.is_int(ty) { NONE } else { ty })?
        let written = self.node(f, node.b)
        if at == 0 {
            if self.is_place(made) && self.is_same_place(h, f, place, made) { return Err(self.wrong(Wrong.AssignsItself, node)) }
        } else if is_shift {
            self.check_shift(&h, f, ty, written, made)?
        }
        let value = self.consume(&h, s, made)?
        if written.kind == NodeKind.Checked && (at == 4 || at == 5) && !check_exprs.is_int(ty) { return Err(self.wrong(Wrong.UselessChecked, written)) }
        let other = self.ty(value)
        let kind = h.pool.item(ty).kind
        let has_trait = at > 0 && (kind == Kind.Declared || check_types.is_param(kind) || ty == check_types.STR)
        if at > 0 && !has_trait {
            let fits = if at < 6 { check_exprs.is_number(ty) } else { check_exprs.is_int(ty) || (at < 9 && ty == check_types.BOOL) }
            if !fits { return Err(self.wrong(if at < 6 { Wrong.CompoundNumber } else if at < 9 { Wrong.CompoundBits } else { Wrong.CompoundShift }, node)) }
        }
        if is_shift && !has_trait {
            if !check_exprs.is_int(other) { return Err(self.wrong_type(Wrong.ShiftAmount, written, other)) }
        } else if ty != other {
            var e = BodyError.new(Wrong.AssignType, written.first, written.last)
            e.ty = ty
            e.ty2 = other
            return Err(self.fail(e))
        }
        if has_trait {
            let made = self.compound(&h, s, id, at.wrapping_to_u32(), place, value, node)?
            if made != NONE {
                self.waiting.push(made)
                return Ok(value)
            }
            let of = h.decls.std_item(if at < 9 { names.ADD + at.wrapping_to_u32() - 1 } else { names.SHL + at.wrapping_to_u32() - 9 })
            var e = BodyError.new(Wrong.NoCompound, node.first, node.last)
            e.ty = ty
            e.name = h.decls.rows[checked of].name
            return Err(self.fail(e))
        }
        self.waiting.push(self.add(ASSIGNS[checked at], place, value, check_types.UNIT, node))
        Ok(value)
    }

    // An expression whose value nobody gets.
    fn unused(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        // In there, a last value that may be ignored is a statement too.
        let made = self.expr(&h, s, f, id, if check_exprs.is_control_flow(node.kind) { check_types.UNIT } else { NONE })?
        if self.check_used(&h, s, f, id, made)? { return self.ignore(&h, s, node, made) }
        self.waiting.push(made)
        Ok(made)
    }

    // The value goes away here.
    pub fn ignore(inout self, inout h: Heads, s: Sources, node: tree.Node, made: u32) -> Result[u32, Fail] {
        let value = self.consume(&h, s, made)?
        let local = self.add_local(names.UNDERSCORE, self.ty(value), 0)
        self.discard(&h, s, node, local, value)
    }

    pub fn check_variable(inout self, node: tree.Node, name: u32) -> Result[(), Fail] {
        if name >= names.SOME && name <= names.ERR { return Err(self.wrong_name(Wrong.StdVariant, node, name)) }
        Ok(())
    }

    // The value of a variable, with the type that is written there or `NONE`.
    fn bound(inout self, inout h: Heads, s: Sources, f: File, written: u32, value: u32) -> Result[u32, Fail] {
        let want = if written == NONE { NONE } else { h.resolve(s, f, self.place(), written)? }
        let made = self.owned(&h, s, f, value, want, mistakes.TYPE)?
        if want != NONE && self.ty(made) != want { return Err(self.mismatch(h, f, value, want, made, mistakes.TYPE)) }
        Ok(made)
    }

    pub fn needs_drop(self, inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
        match h.needs_drop(s, ty) {
            Answer.No => Ok(false),
            Answer.Unknown => Err(Fail.Open),
            // A type parameter without the bound `Copy` may own something.
            _ => Ok(true),
        }
    }

    fn bind(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, value: u32, made: u32, is_var: bool) -> Result[u32, Fail] {
        let ty = self.ty(made)
        let local = self.add_local(node.a, ty, if is_var { hir.IS_VAR } else { 0 })
        if h.code.record_syms { self.note_local_decl(&h, f, local, node.a, node.first, node.last) }
        if node.a != names.UNDERSCORE {
            self.waiting.push(self.add(Op.Let, local, made, check_types.UNIT, node))
            return Ok(made)
        }
        // A guard that has a name already may be dropped early.
        if !self.names_place(f, value) && self.holds_guard(&h, s, ty)? { return Err(self.wrong_type(Wrong.GuardDropped, node, ty)) }
        self.discard(&h, s, node, local, made)
    }

    // `let _ = value`: the value goes away here, and not at the end of the block.
    fn discard(inout self, inout h: Heads, s: Sources, node: tree.Node, local: u32, made: u32) -> Result[u32, Fail] {
        let needs_drop = self.needs_drop(&h, s, self.ty(made))?
        let bind = self.add(Op.Let, local, made, check_types.UNIT, node)
        let base = self.waiting.len()
        self.waiting.push(bind)
        if needs_drop {
            let block = self.end_block(base, NONE, check_types.UNIT, node)
            self.waiting.push(block)
        }
        Ok(made)
    }

    fn names_place(self, f: File, id: u32) -> bool {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.Name => true,
            NodeKind.Move => self.names_place(f, node.a),
            NodeKind.Field => self.names_place(f, node.a),
            NodeKind.TupleField => self.names_place(f, node.a),
            _ => false,
        }
    }

    fn tuple_let(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        let (from, count) = (node.b + 2, f.tree.number(self.part, node.b + 1))
        for i in 0..count {
            let name = f.tree.number(self.part, from + i)
            let _ = self.check_variable(node, name)?
            if name == names.UNDERSCORE { continue }
            for k in 0..i { if f.tree.number(self.part, from + k) == name { return Err(self.wrong_name(Wrong.Twice, node, name)) } }
        }
        let made = self.bound(&h, s, f, f.tree.number(self.part, node.b), node.a)?
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        if item.kind != Kind.Tuple { return Err(self.wrong_type(Wrong.NoTuple, self.node(f, node.a), ty)) }
        let parts = h.pool.list(item).len().wrapping_to_u32()
        if parts != count {
            var e = BodyError.new(Wrong.TupleCount, node.first, node.last)
            e.number = count
            e.other = parts
            return Err(self.fail(e))
        }
        // All parts move out of it below.
        let whole = self.add_local(names.NO_NAME, ty, 0)
        self.waiting.push(self.add(Op.Let, whole, made, check_types.UNIT, node))
        for i in 0..count {
            let name = f.tree.number(self.part, from + i)
            let part = h.pool.list(item)[checked i.to_usize()]
            if name == names.UNDERSCORE && !self.needs_drop(&h, s, part)? { continue }
            let local = self.add_local(name, part, if node.kind == NodeKind.TupleVar { hir.IS_VAR } else { 0 })
            if h.code.record_syms { self.note_local_decl(&h, f, local, name, node.first, node.last) }
            let base = self.add(Op.Local, whole, 0, ty, node)
            let field = self.add(Op.Field, base, i, part, node)
            if name == names.UNDERSCORE {
                let _ = self.discard(&h, s, node, local, field)?
            } else {
                self.waiting.push(self.add(Op.Let, local, field, check_types.UNIT, node))
            }
        }
        Ok(made)
    }
}
