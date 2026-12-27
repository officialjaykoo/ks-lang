// Statements.

use check
use check.Checker
use check.Declared
use check.reports
use check.reports.BodyError
use check.reports.Wrong
use files.File
use heads.Answer
use heads.Fail
use heads.Heads
use heads.Sources
use hir
use hir.Op
use names
use tree
use tree.NodeKind
use tree.NONE
use types
use types.Kind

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
        let r = if tree.is_statement(node.kind) { self.stmt(&h, s, f, node) } else { self.unused(&h, s, f, id) }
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
        let id = self.add_local(name, types.UNIT, hir.IS_VAR)
        self.states[checked id.to_usize()] = check.BROKEN
    }

    fn stmt(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) -> Result[u32, Fail] {
        if is_let(node.kind) {
            let _ = self.check_variable(node, node.a)?
            let is_typed = node.kind == NodeKind.TypedLet || node.kind == NodeKind.TypedVar
            let value = if is_typed { f.tree.number(self.part, node.b + 1) } else { node.b }
            let made = self.bound(&h, s, f, if is_typed { f.tree.number(self.part, node.b) } else { NONE }, value)?
            let is_var = node.kind == NodeKind.Var || node.kind == NodeKind.TypedVar
            return self.bind(&h, s, f, node, value, made, is_var)
        }
        if is_tuple_let(node.kind) { return self.tuple_let(&h, s, f, node) }
        Err(Fail.Open)
    }

    // An expression whose value nobody gets.
    fn unused(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let made = self.expr(&h, s, f, id, NONE)?
        let _ = self.check_used(&h, s, f, id, made)?
        self.waiting.push(made)
        Ok(made)
    }

    fn check_variable(inout self, node: tree.Node, name: u32) -> Result[(), Fail] {
        if name >= names.SOME && name <= names.ERR { return Err(self.wrong_name(Wrong.StdVariant, node, name)) }
        Ok(())
    }

    // The value of a variable, with the type that is written there or `NONE`.
    fn bound(inout self, inout h: Heads, s: Sources, f: File, written: u32, value: u32) -> Result[u32, Fail] {
        let want = if written == NONE { NONE } else { h.resolve(s, f, self.place(), written)? }
        let made = self.owned(&h, s, f, value, want, reports.TYPE)?
        if want != NONE && self.ty(made) != want { return Err(self.mismatch(f, value, want, self.ty(made), reports.TYPE)) }
        Ok(made)
    }

    fn needs_drop(self, inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
        match h.needs_drop(s, ty) {
            Answer.Yes => Ok(true),
            Answer.No => Ok(false),
            _ => Err(Fail.Open),
        }
    }

    fn bind(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, value: u32, made: u32, is_var: bool) -> Result[u32, Fail] {
        let ty = self.ty(made)
        let local = self.add_local(node.a, ty, if is_var { hir.IS_VAR } else { 0 })
        if node.a != names.UNDERSCORE {
            self.waiting.push(self.add(Op.Let, local, made, types.UNIT, node))
            return Ok(made)
        }
        // A guard that has a name already may be dropped early.
        if !self.names_place(f, value) && self.holds_guard(&h, s, ty)? { return Err(self.wrong_type(Wrong.GuardDropped, node, ty)) }
        self.discard(&h, s, node, local, made)
    }

    // `let _ = value`: the value goes away here, and not at the end of the block.
    fn discard(inout self, inout h: Heads, s: Sources, node: tree.Node, local: u32, made: u32) -> Result[u32, Fail] {
        let needs_drop = self.needs_drop(&h, s, self.ty(made))?
        let bind = self.add(Op.Let, local, made, types.UNIT, node)
        let base = self.waiting.len()
        self.waiting.push(bind)
        if needs_drop {
            let block = self.end_block(base, NONE, types.UNIT, node)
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
        self.waiting.push(self.add(Op.Let, whole, made, types.UNIT, node))
        for i in 0..count {
            let name = f.tree.number(self.part, from + i)
            let part = h.pool.list(item)[checked i.to_usize()]
            if name == names.UNDERSCORE && !self.needs_drop(&h, s, part)? { continue }
            let local = self.add_local(name, part, if node.kind == NodeKind.TupleVar { hir.IS_VAR } else { 0 })
            let base = self.add(Op.Local, whole, 0, ty, node)
            let field = self.add(Op.Field, base, i, part, node)
            if name == names.UNDERSCORE {
                let _ = self.discard(&h, s, node, local, field)?
            } else {
                self.waiting.push(self.add(Op.Let, local, field, types.UNIT, node))
            }
        }
        Ok(made)
    }
}
