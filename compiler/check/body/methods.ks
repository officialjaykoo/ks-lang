// Methods, functions of types, and the operators that call a method of a trait.
//
// `x.f(..)` needs the type of `x` to know what it calls. Rust checks `x` for that first and again for the call. Here the first check
// is the one that stays: a place and a value are the same nodes. Only where a method changes `x`, and `x` is no place as it is, it
// is made again.
//
// The types of the called method, for the type that it is called on, stay in `waiting` until the call is made.

use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.ty.bounds
use check.body.check_calls
use check.body.check_calls.Callee
use check.body.check_bodies.Checker
use check.body.check_columns
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.body.hir.Question
use check.decl.impls
use check.body.container_closures
use check.body.spawn
use check.decl.lookup
use check.decl.lookup.Found
use check.decl.lookup.Method
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.borrow.moves
use check.body.check_places
use check.diag.similar
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.lexer.TokenKind
use parse.tree
use parse.tree.NodeKind
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use parse.tree.NONE

// A call `x.name[types](args)` as it is written: the node of all of it, and where the nodes of the types and arguments are.
@derive(Copy)
pub type Written {
    pub id: u32,
    pub base: u32,
    pub name: u32,
    pub types_from: u32,
    pub types: u32,
    pub from: u32,
    pub count: u32,
}

// What stands in front of the `.`, which was made after `before`. If it is not ready, `receiver` makes it so.
@derive(Copy)
pub type On {
    made: u32,
    before: Counts,
    is_ready: bool,
}

// The numbers of nodes, numbers and locals at some time, for `undo`.
@derive(Copy)
pub type Counts {
    nodes: u32,
    extra: u32,
    locals: u32,
}

pub fn is_iter_method(name: u32) -> bool {
    (name >= names.FIRST_OF_ITER && name <= names.LAST_OF_ITER) || (name >= names.POSITION && name <= names.STEP_BY) || name == names.MIN || name == names.MAX
}

// Whether it is `self` that the method may change, takes, or only looks at.
fn is_inout(kind: NodeKind) -> bool {
    kind == NodeKind.InoutParam || kind == NodeKind.InoutSelfParam
}

impl Checker {
    pub fn counts(self) -> Counts {
        Counts(nodes: self.body.nodes.len().wrapping_to_u32(), extra: self.body.extra.len().wrapping_to_u32(), locals: self.body.locals.len().wrapping_to_u32())
    }

    pub fn back_to(inout self, at: Counts) {
        self.undo(at.nodes, at.extra, at.locals)
    }

    // An expression whose first error ends the check.
    pub fn first_check(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let flags = self.flags
        self.flags |= check_bodies.IN_PEEK
        let made = self.expr(&h, s, f, id, want)
        self.flags = flags
        made
    }

    // The type of an expression, or `ERROR` if it has an error, which nobody hears of. Nothing else is left of the check.
    pub fn type_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        Ok(self.look_at(&h, s, f, id, None)?.0)
    }

    // The same, but `NONE` with an error or if control never gets behind it. `arm` is a pattern and the type of what it is for, if the
    // expression belongs to an arm.
    pub fn value_type(inout self, inout h: Heads, s: Sources, f: File, id: u32, arm: Option[(u32, u32)]) -> Result[u32, Fail] {
        let (ty, ends) = self.look_at(&h, s, f, id, arm)?
        Ok(if ends || ty == check_types.ERROR { NONE } else { ty })
    }

    fn look_at(inout self, inout h: Heads, s: Sources, f: File, id: u32, arm: Option[(u32, u32)]) -> Result[(u32, bool), Fail] {
        let (at, flags, is_open, count) = (self.counts(), self.flags, self.is_open, h.error_count())
        let pending = self.pending
        self.flags |= check_bodies.IN_PEEK
        self.is_open = false
        let used_broken = self.uses_broken
        let point = self.point(h)
        let scope = self.scope()
        let found = match arm {
            Some(of) => self.pattern(&h, s, f, of.0, of.1, 0),
            None => Ok(NONE),
        }
        let r = match found {
            Ok(_) => self.expr(&h, s, f, id, NONE),
            Err(e) => Err(e),
        }
        self.leave(scope)
        let (ty, ends) = match r {
            Ok(made) => (self.ty(made), self.ends[checked made.to_usize()]),
            Err(_) => (check_types.ERROR, false),
        }
        // What is said about this type later is about the variable that failed too.
        let uses_broken = self.uses_broken || used_broken
        let _ = self.settle(&h, point, r, self.node(f, id))
        self.uses_broken = uses_broken
        // Also by a statement in it, whose error is not here.
        let was_open = r.is_err() && self.is_open
        self.flags = flags
        self.is_open = is_open
        self.pending = pending
        h.end_errors(count, self.body.row, 0, 0, false)
        self.back_to(at)
        if was_open { Err(Fail.Open) } else { Ok((ty, ends)) }
    }

    pub fn method_call(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let types = f.tree.number(self.part, node.b + 1)
        let c = Written(
            id: id, base: node.a, name: f.tree.number(self.part, node.b), types_from: node.b + 3, types: types, from: node.b + 3 + types,
            count: f.tree.number(self.part, node.b + 2),
        )
        let base = self.node(f, node.a)
        // Where the number of the first argument with a name is.
        var (first, with_name) = (NONE, 0u32)
        for i in 0..c.count {
            if self.given(f, f.tree.number(self.part, c.from + i)).name == names.NO_NAME { continue }
            with_name += 1
            if first == NONE { first = c.from + i }
        }
        if base.kind == NodeKind.Name && self.names_module(h, base.a) {
            if h.code.record_syms {
                match h.decls.used(self.module, base.a) {
                    decls.Target.Module(tm) => if tm != STD {
                        self.note_sym_tok(&h, f, base.first, SymTarget(kind: SymKind.Module, row: NO_ROW, index: tm.place().wrapping_to_u32(), name: base.a), false)
                    },
                    _ => {}
                }
            }
            return self.module_call(&h, s, f, c, base.a, first, with_name == c.count, want)
        }
        var row = NO_ROW
        let named = self.named_type(h, f, base)
        match named {
            Some(n) => { row = h.find_type_or_none(s, self.place(), node.a, n.name, n.qualifier)? }
            None => {}
        }
        match named { Some(n) => self.check_hides(h, f, base, n, row)?, None => {} }
        let variant = if row != NO_ROW && h.decls.rows[checked row].kind == NodeKind.Enum { h.member_of(s, row, c.name) } else { None }
        if first != NONE && variant.is_none() {
            let callee = if row != NO_ROW { lookup.own(h, self.module, row.n, c.name) } else { self.named_method(&h, s, f, c)? }
            return Err(self.named_args(f, id, c.name, callee, first))
        }
        match named {
            Some(n) => {
                if variant.is_some() && c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) }
                if variant.is_some() {
                    if h.code.record_syms {
                        self.note_sym_span(&h, f, base.first, base.last, n.name, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: n.name))
                    }
                    return self.made(&h, s, f, id, check_calls.Made(row: row, variant: variant), n, c.from, c.count, want)
                }
                if row != NO_ROW {
                    if h.code.record_syms {
                        self.note_sym_span(&h, f, base.first, base.last, n.name, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: n.name))
                    }
                    if self.may_box_closure(h, s, f, c, row, n, want) {
                        let ty = if n.count == 1 { h.with_nodes(s, f, self.place(), node.a, row, n.from, 1)? } else { want }
                        return self.box_closure(&h, s, f, node, self.given(f, f.tree.number(self.part, c.from)).value, ty)
                    }
                    match self.type_call(&h, s, f, c, row, n, want)? {
                        Some(made) => return Ok(made),
                        None => { if c.name != names.DROP_METHOD { return Err(self.no_function(node, c.name, row.n, row.n)) } }
                    }
                } else if n.qualifier == names.NO_NAME && n.count == 0 {
                    match self.built_in_call(&h, s, f, c, n.name, want)? {
                        Some(made) => return Ok(made),
                        None => {}
                    }
                } else if n.qualifier == names.NO_NAME && n.name >= names.SLICE && n.name <= names.STR_TYPE {
                    if n.name == names.STR_TYPE - 1 { return self.ptr_function(&h, s, f, c, n) }
                    if n.name == names.SLICE + 3 { return self.lane_function(&h, s, f, c, n) }
                }
            }
            None => {}
        }
        // It has a method that only the compiler knows.
        if base.kind == NodeKind.FStr { return self.fstr_method(&h, s, f, c) }
        if c.name == names.DROP_METHOD {
            // An error in the value comes first. `P.drop()` has none.
            if self.is_of_local(f, node.a) || self.root(f, node.a).kind != NodeKind.Name { let _ = self.first_check(&h, s, f, node.a, NONE)? }
            return Err(self.wrong(Wrong.CallsDrop, node))
        }
        if c.name == names.CLONE_METHOD { return self.copy_call(&h, s, f, c, want) }
        if (c.name == names.WITH_MUT || c.name == names.WITH_REF) && base.kind == NodeKind.Name {
            match self.virtual_of(f, node.a) {
                Some(of) => if of.kind == check_columns.LENDS { return self.on_element(&h, s, f, c, of, want) },
                None => {}
            }
        }
        if c.name >= names.FIRST_CAST && c.name <= names.LAST_CAST { return self.cast(&h, s, f, c, node, want) }
        let root = self.root_id(f, node.a)
        let rec_kind = self.node(f, node.a).kind
        if root != node.a && (rec_kind == NodeKind.Field || rec_kind == NodeKind.TupleField) && !self.is_standing(root) && self.node(f, root).kind != NodeKind.Name && self.node(f, root).kind != NodeKind.TypeName && !self.is_of_copy(f, node.a) {
            return self.on_part_of_temp(&h, s, f, c, node, root, want)
        }
        let before = self.counts()
        let made = self.first_check(&h, s, f, node.a, NONE)?
        self.on_value(&h, s, f, c, made, before, want)
    }

    // `make(3).inner.cb(4)`: if `make(3)` is a temporary that needs drop, keep it in a local until the call ends.
    fn on_part_of_temp(inout self, inout h: Heads, s: Sources, f: File, c: Written, node: tree.Node, root: u32, want: u32) -> Result[u32, Fail] {
        let saved = self.counts()
        let made_root = self.first_check(&h, s, f, root, NONE)?
        if !self.is_place(made_root) {
            match h.needs_drop(s, self.ty(made_root)) {
                Answer.No => {}
                Answer.Unknown => return Err(Fail.Open),
                _ => {
                    let (scope, base, standing) = (self.scope(), self.waiting.len(), self.standing)
                    let local = self.add_local(names.NO_NAME, self.ty(made_root), 0)
                    self.waiting.push(self.add(Op.Let, local, made_root, check_types.UNIT, self.node(f, root)))
                    self.standing = (root, local)
                    let before = self.counts()
                    let r = match self.first_check(&h, s, f, node.a, NONE) {
                        Ok(made) => self.on_value(&h, s, f, c, made, before, want),
                        Err(fail) => Err(fail),
                    }
                    self.standing = standing
                    self.leave(scope)
                    match r {
                        Ok(tail) => {
                            let rty = self.ty(tail)
                            if rty != check_types.STR && !h.is_second_class(s, rty)? { return Ok(self.end_block(base, tail, rty, node)) }
                            self.waiting.truncate(base)
                        }
                        Err(fail) => {
                            self.waiting.truncate(base)
                            return Err(fail)
                        }
                    }
                }
            }
        }
        self.back_to(saved)
        let before = self.counts()
        let made = self.first_check(&h, s, f, node.a, NONE)?
        self.on_value(&h, s, f, c, made, before, want)
    }

    // `module.f(..)`, or `module.P(x: 1)`.
    fn module_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, module: u32, first: u32, is_all_named: bool, want: u32) -> Result[u32, Fail] {
        // What the compiler knows itself.
        if c.name == names.ARGS { return Err(Fail.Open) }
        let named = check_calls.Named(qualifier: module, name: c.name, from: c.types_from, count: c.types)
        if first != NONE {
            var quiet = self.place()
            quiet.is_shown = false
            let row = h.find_fn(s, quiet, c.id, c.name, module).unwrap_or(NO_ROW)
            if row != NO_ROW { return Err(self.named_args(f, c.id, c.name, row, first)) }
            if is_all_named {
                self.check_no_inout(f, c.from, c.count)?
                return self.struct_lit(&h, s, f, c.id, named, c.from, c.count, want)
            }
        }
        let row = h.find_fn(s, self.place(), c.id, c.name, module)?
        if row == NO_ROW { return Err(Fail.Open) }
        if h.code.record_syms {
            self.note_sym_after(&h, f, self.node(f, c.base).last, c.name, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: c.name))
        }
        if c.name == names.THREAD_SPAWN && h.decls.module(h.decls.rows[checked row]) == STD { return self.thread_spawn(&h, s, f, c.id, named, c.from, c.count) }
        self.call_fn(&h, s, f, c.id, row, named, c.from, c.count, want)
    }

    // What a method with this name on a value is, for the hint of an error, or `NO_ROW`.
    fn named_method(inout self, inout h: Heads, s: Sources, f: File, c: Written) -> Result[RowId, Fail] {
        let ty = self.type_of(&h, s, f, c.base)?
        if ty == check_types.ERROR { return Ok(NO_ROW) }
        Ok(match lookup.find(h, s, self.module, ty, c.name)? {
            Found.One(method) => method.row,
            _ => NO_ROW,
        })
    }

    // `Box.new(fn(x) => ..)`
    fn may_box_closure(self, h: Heads, s: Sources, f: File, c: Written, row: RowId, n: check_calls.Named, want: u32) -> bool {
        if c.name != names.NEW || c.count != 1 || h.lang(s, row).0 != names.BOX { return false }
        if want != NONE && h.pool.item(want).kind == Kind.BoxedFn { return true }
        if n.count == 1 && self.node(f, f.tree.number(self.part, n.from)).kind == NodeKind.FnType { return true }
        self.node(f, self.given(f, f.tree.number(self.part, c.from)).value).kind == NodeKind.Closure
    }

    // `head` is that of the type for `impls`, and `number` its row, or its id.
    fn no_function(inout self, at: tree.Node, name: u32, head: u32, number: u32) -> Fail {
        var e = BodyError.new(Wrong.NoFunctionOn, at.first, at.last)
        e.name = name
        e.other = head
        e.number = number
        self.fail(e)
    }

    // A function of a type like `i64`, or of `Array`. `None` for a name that is no such type.
    fn built_in_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, name: u32, want: u32) -> Result[Option[u32], Fail] {
        let node = self.node(f, c.id)
        if name == names.STR_TYPE && c.name == names.FROM_UTF8 { return Err(self.wrong(Wrong.OldFromUtf8, node)) }
        if name == names.SLICE + 2 && c.name == names.FILLED { return Ok(Some(self.filled(&h, s, f, c, want)?)) }
        if !names.is_primitive(name) && name != names.STR_TYPE { return Ok(None) }
        let ty = if name == names.STR_TYPE { check_types.STR } else { name - names.BOOL + check_types.BOOL }
        let head = impls.head_of_fixed(ty)
        let row = lookup.own(h, self.module, head, c.name)
        if row == NO_ROW { return Err(self.no_function(node, c.name, head, ty)) }
        let method = Method(row: row, of: NO_ROW, imp: h.decls.rows[checked row].owner, own: NONE)
        self.check_method(&h, s, f, c, method, ty)?
        if has_self(h, s, row) { return Err(self.no_function(node, c.name, head, ty)) }
        if has_own_params(h, s, row) { return Err(Fail.Open) }
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let made = self.finish_call(&h, s, f, c, method, ty, types, None, NONE)?
        if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) }
        Ok(Some(made))
    }

    // `Array.filled(x)`
    fn filled(inout self, inout h: Heads, s: Sources, f: File, c: Written, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.count != 1 { return Err(self.wrong(Wrong.FilledCount, node)) }
        self.check_no_inout(f, c.from, c.count)?
        if want == NONE || h.pool.item(want).kind != Kind.Array { return Err(self.wrong(Wrong.FilledType, node)) }
        let of = h.pool.item(want).a
        let g = self.given(f, f.tree.number(self.part, c.from))
        let made = self.expr(&h, s, f, g.value, of)?
        if self.ty(made) != of {
            let at = self.node(f, g.node)
            var e = BodyError.new(Wrong.FilledElement, at.first, at.last)
            e.ty = of
            e.ty2 = self.ty(made)
            return Err(self.fail(e))
        }
        if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) }
        Ok(self.add(Op.Filled, made, 0, want, node))
    }

    // `T.f(..)`, or `None` if the type has no such function.
    fn type_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, row: RowId, n: check_calls.Named, want: u32) -> Result[Option[u32], Fail] {
        let id = lookup.own(h, self.module, row.n, c.name)
        if id == NO_ROW || has_self(h, s, id) { return Ok(None) }
        if h.decls.module(h.decls.rows[checked row]) == STD && c.name == names.NEW { self.check_makes_io(h, s, f, c, row)? }
        var method = Method(row: id, of: NO_ROW, imp: h.decls.rows[checked id].owner, own: NONE)
        // Its declaration has an error.
        if h.fn_params(s, id) > 0 { return Err(Fail.Reported) }
        let (before, base) = (self.counts(), self.waiting.len())
        let count = check_calls.type_params(h, s, row)
        let is_inferred = n.count == 0 && count > 0
        let ty = if is_inferred {
            self.type_from_args(&h, s, f, c, method, row, count, want)?
        } else {
            h.with_nodes(s, f, self.place(), c.id, row, n.from, n.count)?
        }
        var peeked = if is_inferred { base.wrapping_to_u32() } else { NONE }
        if has_own_params(h, s, id) {
            if is_inferred {
                self.waiting.truncate(base)
                self.back_to(before)
            }
            peeked = self.find_own(&h, s, f, c, &method, ty, row, want)?
        }
        if self.module != STD && self.has_columns(h, s, ty) && h.decls.module(h.decls.rows[checked id]) == STD { self.check_columns(&h, s, self.node(f, c.id), c.name, ty)? }
        self.check_method(&h, s, f, c, method, ty)?
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let made = self.finish_call(&h, s, f, c, method, ty, types, None, peeked)?
        if c.types > 0 && method.own == NONE { return Err(self.wrong_name(Wrong.NoTypeArgs, self.node(f, c.id), c.name)) }
        self.waiting.truncate(base)
        Ok(Some(made))
    }

    // `BlockingIo.new()` is where a program gets its `Io`, so only `main`, tests and std may call it.
    fn check_makes_io(inout self, h: Heads, s: Sources, f: File, c: Written, of: RowId) -> Result[(), Fail] {
        let name = h.decls.rows[checked of].name
        if name != names.BLOCKING_IO && name != names.EVENTED_IO { return Ok(()) }
        let row = h.decls.rows[checked self.body.row]
        if self.module == STD || self.flags & check_bodies.IN_EARLY == 0 && row.owner == NO_ROW && ((row.name == names.MAIN && self.module == ROOT) || h.has_attribute(s, self.body.row, names.TEST)) {
            self.makes_io = true
            return Ok(())
        }
        Err(self.wrong_name(Wrong.MakesIo, self.node(f, c.id), name))
    }

    pub fn push_peeked(inout self, made: u32, before: Counts) {
        self.waiting.push(made)
        self.waiting.push(before.nodes)
        self.waiting.push(before.extra)
        self.waiting.push(before.locals)
    }

    // Finds the arguments for the type parameters of a method itself. Gives where what `PEEKED` says waits, or `NONE`. `owner` is the
    // type in front of the `.`, or `NONE` for a value.
    fn find_own(inout self, inout h: Heads, s: Sources, f: File, c: Written, inout method: Method, ty: u32, owner: RowId, want: u32) -> Result[u32, Fail] {
        let state = h.ask(s, method.row)
        if state == heads.State.Wrong { return Err(Fail.Reported) }
        if state != heads.State.Right && state != heads.State.NoViews && state != heads.State.Needs { return Err(Fail.Open) }
        let of = check_calls.TypeArgs(row: method.row, skip: if owner == NO_ROW { 1 } else { 0 }, name: c.name, wrong: Wrong.MethodTypeArgs, unknown: Wrong.UnknownMethodArg, owner: owner)
        let by = lookup.subst(h, method, ty)
        let (own, peeked) = self.type_args(&h, s, f, self.node(f, c.id), of, by, check_calls.Written(types_from: c.types_from, types: c.types, from: c.from, count: c.count), want)?
        // What the result is then is not known here.
        method.own = self.value_args(&h, s, f, self.node(f, c.id), c.name, method.row, of.skip, own, by, c.from, c.count)?
        let (written, hidden) = h.own_params(s, method.row)
        if self.lends(&h, s, own, written + hidden)? { self.check_lent(&h, s, method.row, method.own, lookup.subst(h, method, ty))? }
        Ok(peeked)
    }

    // The type whose arguments follow from the type that is needed and from the arguments of the call. What `PEEKED` says waits then.
    fn type_from_args(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, row: RowId, count: u32, want: u32) -> Result[u32, Fail] {
        let state = h.ask(s, method.row)
        if state == heads.State.Wrong { return Err(Fail.Reported) }
        if state != heads.State.Right && state != heads.State.NoViews && state != heads.State.Needs { return Err(Fail.Open) }
        // Only for `impl[T] P[T]`.
        let of_impl = h.ask(s, method.imp)
        if of_impl == heads.State.Wrong { return Err(Fail.Reported) }
        if !is_in_order(h, method.imp, count) { return Err(Fail.Open) }
        let at = h.spot(s, method.row)
        let (list, params) = s.file(at.which).tree.inside(at.part, at.decl)
        var found = List[u32].filled(count.to_usize(), NONE)
        // Rust goes by what is written, and `Self` says nothing about its arguments there.
        if want != NONE {
            let result = s.file(at.which).tree.number(at.part, at.decl.b + 1)
            if result != NONE && !says_self(s.file(at.which), at.part, result) { check_calls.unify(h, method.imp, h.of(method.row)[checked 0], want, &found) }
        }
        for i in 0..c.count {
            let g = self.given(f, f.tree.number(self.part, c.from + i))
            let before = self.counts()
            var made = NONE
            if i < params {
                let param = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + i))
                let pattern = h.of(method.row)[checked i.to_usize() + 1]
                let is_known = says_self(s.file(at.which), at.part, param.b)
                let hint = if is_known { NONE } else { check_calls.known(&h, s, method.imp, pattern, found) }
                let written = self.node(f, g.value)
                made = self.first_check(&h, s, f, if written.kind == NodeKind.Checked { written.a } else { g.value }, hint)?
                if !is_known { check_calls.unify(h, method.imp, pattern, self.ty(made), &found) }
            }
            self.push_peeked(made, before)
        }
        for i in 0..found.len() {
            if found[i] != NONE { continue }
            let node = self.node(f, c.id)
            var e = BodyError.new(Wrong.UnknownTypeArg, node.first, node.last)
            e.number = i.wrapping_to_u32()
            e.other = method.imp.n
            e.name = c.name
            e.node = row.n
            return Err(self.fail(e))
        }
        h.with_types(s, self.place(), c.id, row, found[..])
    }

    // What is wrong with a method before its arguments are looked at: it is private, or the type does not fulfil what the impl asks.
    fn check_method(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, ty: u32) -> Result[(), Fail] {
        self.check_private(h, c, f, method, ty)?
        self.check_bounds(&h, s, c.id, method, ty)?
        if method.own == NONE { return Ok(()) }
        h.check_args_of(s, self.place(), c.id, method.row, method.own, lookup.subst(h, method, ty))
    }

    fn check_private(inout self, h: Heads, c: Written, f: File, method: Method, ty: u32) -> Result[(), Fail] {
        let row = h.decls.rows[checked method.row]
        let owner = h.decls.module(row)
        // Only the compiler calls a method by another name: see `by_text`.
        if method.of == NO_ROW && owner != self.module && row.flags & decls.PUB == 0 && row.name == c.name {
            let node = self.node(f, c.id)
            var e = BodyError.new(Wrong.PrivateMethod, node.first, node.last)
            e.name = c.name
            e.ty = ty
            e.number = method.row.n
            return Err(self.fail(e))
        }
        Ok(())
    }

    pub fn check_bounds(inout self, inout h: Heads, s: Sources, id: u32, method: Method, ty: u32) -> Result[(), Fail] {
        // It is not what the trait says.
        let flags = h.decls.rows[checked method.row].flags
        if flags & decls.WRONG != 0 { return Err(Fail.Reported) }
        if flags & decls.OPEN != 0 { return Err(Fail.Open) }
        if method.imp == NO_ROW {
            // Tuples, whose impls nobody has written.
            return h.check_parts(s, self.place(), id, method.of, ty)
        }
        if heads.is_type(h.decls.rows[checked method.imp].kind) { return h.check_derive_args(s, self.place(), id, method.of, ty) }
        h.check_args(s, self.place(), id, method.imp, ty)
    }

    // In a generic body, `t.go()` on a `T: Q` is the `go` of `Q`, whatever else the type has that the body is used with. Gives that
    // trait for a call in an instance, or `NO_ROW`.
    fn trait_by_bounds(self, h: Heads, call: tree.Node, name: u32) -> RowId {
        if !self.is_again || self.module == STD { return NO_ROW }
        let number = h.code.numbers[checked self.body.row]
        if number == NONE { return NO_ROW }
        let of = trait_in(h, h.body(number).nodes, call, name)
        if of != NO_ROW { return of }
        for kernel in h.body(number).kernels {
            let of = trait_in(h, kernel.nodes, call, name)
            if of != NO_ROW { return of }
        }
        NO_ROW
    }

    // A call of a method on the value `made`, which was made after `before`.
    pub fn on_value(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32, before: Counts, want: u32) -> Result[u32, Fail] {
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let node = self.node(f, c.id)
        match item.kind {
            Kind.Simd => return self.lane_method(&h, s, f, c, made),
            Kind.Mask => return self.lane_method(&h, s, f, c, made),
            Kind.Ptr => return self.ptr_method(&h, s, f, c, made),
            _ => {}
        }
        let given = self.trait_by_bounds(h, node, c.name)
        // A function in a field comes first.
        if given == NO_ROW && item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Type {
            match h.member_of(s, item.row(), c.name) {
                Some(field) => {
                    let of = h.field(s, ty, field.number.to_usize())?
                    if h.is_callable(s, of) || c.types == 1 {
                        match self.call_field(&h, s, f, c, made)? {
                            Some(called) => return Ok(called),
                            None => {}
                        }
                    }
                }
                None => {}
            }
        }
        var found = match if given == NO_ROW { Option[Method].None } else { lookup.of_trait(h, s, given, ty, c.name) } {
            Some(method) => Found.One(method),
            None => lookup.find(h, s, self.module, ty, c.name)?,
        }
        match found {
            Found.Several(first) => { found = self.of_element(&h, s, c, made, ty, first, true)? }
            Found.One(only) => { if given == NO_ROW { found = self.of_element(&h, s, c, made, ty, only, false)? } }
            Found.Nothing => {
                let real = self.stands_for(&h, s, c, ty)?
                if real != NONE {
                    let value = self.add(if real == check_types.F64 || real == check_types.F32 { Op.Float } else { Op.Int }, 0, 0, real, node)
                    return self.on_value(&h, s, f, c, value, before, want)
                }
            }
        }
        var method = match found {
            Found.One(method) => method,
            Found.Several(method) => method,
            Found.Nothing => Method(row: NO_ROW, of: NO_ROW, imp: NO_ROW, own: NONE),
        }
        let is_own = method.row != NO_ROW && self.module != STD && h.decls.module(h.decls.rows[checked (if method.of == NO_ROW { method.row } else { method.of })]) != STD
        if !is_own {
            let lang = if item.kind == Kind.Declared && h.decls.module(h.decls.rows[checked item.row()]) == STD { h.lang(s, item.row()).0 } else { names.NO_NAME }
            if lang != names.NO_NAME && container_closures.is_one(lang, c.name) { return self.inside(&h, s, f, c, lang, made, before, want) }
            if lang != names.NO_NAME && spawn.is_one(lang, c.name) {
                let done = self.spawn(&h, s, f, node, c.name, made, c.from, c.count)?
                if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) }
                return Ok(done)
            }
            if lang == names.REGION && ((c.name >= names.ALLOC && c.name <= names.ALLOC_SLICE) || c.name == names.GET || c.name == names.SET_METHOD) {
                return self.region_call(&h, s, f, c, method, ty, made, before)
            }
            match self.format_call(&h, s, f, c, made, before)? {
                Some(done) => return Ok(done),
                None => {}
            }
            let by_text = self.by_text(&h, s, f, c, item)?
            if by_text != NO_ROW { method = Method(row: by_text, of: NO_ROW, imp: h.decls.rows[checked by_text].owner, own: NONE) }
        }
        for i in 0..c.types { let _ = h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from + i))? }
        if (!is_own && method.of != NO_ROW) || method.row == NO_ROW {
            // Those that every iterator has take functions.
            if is_iter_method(c.name) && bounds.implements(&h, s, h.decls.std_item(names.ITER_TRAIT), ty)? { return self.iter_call(&h, s, f, c, made, want) }
        }
        match found {
            Found.Several(_) => {
                var e = BodyError.new(Wrong.Ambiguous, node.first, node.last)
                e.name = c.name
                e.ty = ty
                return Err(self.fail(e))
            }
            _ => {}
        }
        if method.row == NO_ROW && self.lends_parts(c.name) && self.has_columns(h, s, ty) { self.check_columns(&h, s, node, c.name, ty)? }
        if method.row != NO_ROW {
            // Rust knows such parameters only without a trait.
            if h.value_params(s, method.row) > 0 && (method.of != NO_ROW || h.is_of_trait(s, method.row)) { return Err(Fail.Open) }
            if self.has_columns(h, s, ty) && !is_own && (method.of == NO_ROW || c.name == names.INDEX_METHOD) {
                match self.column_call(&h, s, f, c, made, before)? {
                    Some(done) => return Ok(done),
                    None => {}
                }
            }
            if has_self(h, s, method.row) { return self.call_on(&h, s, f, c, method, ty, made, before, want) }
            // It belongs to the type.
            self.check_method(&h, s, f, c, method, ty)?
            if method.of == NO_ROW && h.impls.first_of_traits(c.name) != NONE { return Err(Fail.Open) }
        }
        if item.kind == Kind.Array && (c.name == names.LEN || c.name == names.IS_EMPTY) && c.count == 0 && c.types == 0 { return self.array_len(&h, s, f, c, made, before) }
        var e = BodyError.new(Wrong.UnknownMethod, node.first, node.last)
        e.name = c.name
        e.ty = ty
        e.node = c.id
        let is_text = ty == check_types.STR || (item.kind == Kind.Declared && item.row() == self.std.string)
        if c.name == names.LEN && is_text {
            e.kind = Wrong.NoLenOfText
            return Err(self.fail(e))
        }
        let iter = h.decls.std_item(names.ITER_TRAIT)
        if is_iter_method(c.name) {
            // An impl whose bounds do not hold.
            let head = similar.head_of(h, ty)
            if head != NONE && (h.impls.of_trait(iter, head) != NO_ROW || h.impls.is_open(iter, head)) {
                let imp = h.impls.of_trait(iter, head)
                if imp != NO_ROW && !heads.is_type(h.decls.rows[checked imp].kind) { h.check_args(s, self.place(), c.id, imp, ty)? }
                return Err(Fail.Open)
            }
            if self.has_iter(h, item) { e.kind = Wrong.NotIterator }
        } else if (similar.head_of(h, ty) != NONE || check_types.is_param(item.kind)) && bounds.implements(&h, s, iter, ty)? {
            e.number = 1
        }
        Err(self.fail(e))
    }

    // `x.f(..)` or `x.fs[i](..)` for a field, or `None` if that is no function.
    fn call_field(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32) -> Result[Option[u32], Fail] {
        let node = self.node(f, c.id)
        // A new value lives to the end of the statement, as for a method.
        let base = if self.is_place(made) { made } else { self.new_place(made) }
        let place = self.field(&h, s, base, tree.Node(kind: NodeKind.Field, first: node.first, last: node.last, a: c.base, b: c.name))?
        if h.is_callable(s, self.ty(place)) { return self.call_place(&h, s, f, node, c.name, place, c.from, c.count) }
        match self.called_element(&h, s, f, node, place, f.tree.number(self.part, c.types_from))? {
            Some(element) => Ok(Some(self.call_of(&h, s, f, node, element, c.from, c.count)?)),
            None => Ok(None),
        }
    }

    // Whether `.iter()` of a type of std is what was meant.
    fn has_iter(self, h: Heads, item: check_types.Item) -> bool {
        if item.kind == Kind.Slice || item.kind == Kind.SliceMut { return true }
        if item.kind != Kind.Declared { return false }
        if item.row() == self.std.list || item.row() == self.std.deque || item.row() == self.std.table || item.row() == self.std.bytes || item.row() == self.std.string { return true }
        item.row() == h.decls.std_item(names.MAP) || item.row() == h.decls.std_item(names.SET)
    }

    // The method of std that looks for a `String` with the `Str` that is given, or `NO_ROW`. Without it the caller had to make a `String`.
    fn by_text(inout self, inout h: Heads, s: Sources, f: File, c: Written, item: check_types.Item) -> Result[RowId, Fail] {
        if c.count != 1 || c.name < names.GET || c.name > names.CONTAINS || item.kind != Kind.Declared { return Ok(NO_ROW) }
        if h.decls.module(h.decls.rows[checked item.row()]) != STD { return Ok(NO_ROW) }
        // Maps and sets, also the sorted ones, have such methods.
        let found = lookup.own(h, STD, item.a, c.name - names.GET + names.GET_STR)
        if found == NO_ROW { return Ok(NO_ROW) }
        let key = h.pool.item(h.pool.list(item)[checked 0])
        if key.kind != Kind.Declared || key.row() != self.std.string { return Ok(NO_ROW) }
        if self.type_of(&h, s, f, self.given(f, f.tree.number(self.part, c.from)).value)? != check_types.STR { return Ok(NO_ROW) }
        Ok(found)
    }

    // The call of a method that has a `self`.
    fn call_on(inout self, inout h: Heads, s: Sources, f: File, c: Written, called: Method, ty: u32, made: u32, before: Counts, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if has_own_params(h, s, called.row) { return self.call_with_own(&h, s, f, c, called, ty, made, before, want) }
        let method = called
        // Rust looks at the bounds of an impl without a trait last.
        self.check_private(h, c, f, method, ty)?
        if method.of == NO_ROW && c.types > 0 { return Err(self.wrong_count(Wrong.MethodTypeArgs, node, c.name, 0, c.types)) }
        self.check_method(&h, s, f, c, method, ty)?
        if c.types > 0 { return Err(self.wrong_count(Wrong.MethodTypeArgs, node, c.name, 0, c.types)) }
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        self.finish_call(&h, s, f, c, method, ty, types, Some(On(made: made, before: before, is_ready: false)), NONE)
    }

    // The same for a method that has type parameters of its own. What is in front of the `.` has to be there before the arguments.
    pub fn call_with_own(inout self, inout h: Heads, s: Sources, f: File, c: Written, called: Method, ty: u32, made: u32, before: Counts, want: u32) -> Result[u32, Fail] {
        var method = called
        let base = self.waiting.len()
        let receiver = self.receiver(&h, s, f, c, self.kind_of_self(h, s, method.row), made, before)
        // An error in it comes after those in the type arguments.
        let pending = self.pending
        let peeked = self.find_own(&h, s, f, c, &method, ty, NO_ROW, want)?
        self.check_method(&h, s, f, c, method, ty)?
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let params = (self.waiting.len() - types).wrapping_to_u32() - 2
        if c.count != params { return Err(self.wrong_count(Wrong.MethodCount, self.node(f, c.id), c.name, params, c.count)) }
        if receiver.is_err() { self.pending = pending }
        let call = self.finish_call(&h, s, f, c, method, ty, types, Some(On(made: receiver?, before: before, is_ready: true)), peeked)?
        self.waiting.truncate(base)
        Ok(call)
    }

    fn kind_of_self(self, h: Heads, s: Sources, row: RowId) -> NodeKind {
        let at = h.spot(s, row)
        s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, s.file(at.which).tree.inside(at.part, at.decl).0)).kind
    }

    // The call itself. The types of the method wait from `types` on. `on` is the value in front of the `.`.
    fn finish_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, ty: u32, types: usize, on: Option[On], peeked: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if h.code.record_syms && method.row != NO_ROW {
            self.note_sym_after(&h, f, self.node(f, c.base).last, c.name, SymTarget(kind: SymKind.Decl, row: method.row, index: 0, name: c.name))
        }
        if h.has_view_arg(s, ty)? { for i in types..self.waiting.len() { h.check_made(s, self.place(), c.id, self.waiting[checked i])? } }
        let at = h.spot(s, method.row)
        if method.of == NO_ROW && self.flags & check_bodies.IN_UNSAFE == 0 && s.file(at.which).tree.number(at.part, at.decl.b) & tree.UNSAFE != 0 {
            return Err(self.wrong_name(Wrong.UnsafeMethod, node, c.name))
        }
        let skip = if on.is_some() { 1u32 } else { 0u32 }
        let params = (self.waiting.len() - types).wrapping_to_u32() - 1 - skip
        if on.is_some() && c.count != params { return Err(self.wrong_count(Wrong.MethodCount, node, c.name, params, c.count)) }
        let base = self.waiting.len()
        match on {
            Some(it) => {
                let receiver = if it.is_ready { it.made } else { self.receiver(&h, s, f, c, self.kind_of_self(h, s, method.row), it.made, it.before)? }
                self.waiting.push(receiver)
            }
            None => {}
        }
        self.args(&h, s, f, node, Callee(name: c.name, row: method.row, at: Some(at), count: params, only: NONE, types: types.wrapping_to_u32(), skip: skip, closure: NONE), c.from, c.count, peeked)?
        let result = self.waiting[checked types]
        let start = self.end_list(base)
        self.waiting.truncate(types)
        let callee = method_item(&h, method, ty, c.name)
        self.note_use(&h, s, callee)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // What stands in front of the `.`, for a `self` of this kind.
    pub fn receiver(inout self, inout h: Heads, s: Sources, f: File, c: Written, kind: NodeKind, made: u32, before: Counts) -> Result[u32, Fail] {
        let at = self.node(f, c.base)
        if is_inout(kind) {
            var place = made
            if check_places.is_call(at.kind) && (self.is_of_copy(f, c.base) || self.op(made) != Op.Deref) {
                place = self.new_place(made)
            } else {
                if at.kind != NodeKind.Field && !(self.is_place(made) && self.is_storage(made)) {
                    self.back_to(before)
                    place = self.place_of(&h, s, f, c.base)?
                }
                if self.op(place) == Op.Index && self.has_columns(h, s, self.ty(self.body.node(place).a)) { return Err(self.wrong_name(Wrong.WholeReceiver, at, c.name)) }
                self.check_writable(h, f, place, c.base, at)?
                self.check_in_place(place, at)?
                let root = self.start_of(place)
                if root.op == Op.Local && self.body.locals[checked root.a.to_usize()].flags & hir.IS_VAR == 0 && !self.check_captured(h, place, at)? {
                    let local = self.body.locals[checked root.a.to_usize()]
                    var e = BodyError.new(Wrong.ImmutableReceiver, at.first, at.last)
                    e.name = local.name
                    e.other = c.name
                    e.number = if h.pool.item(local.ty).kind == Kind.SliceMut { 1 } else { 0 }
                    return Err(self.fail(e))
                }
            }
            return Ok(self.add(Op.Inout, place, 0, self.ty(place), at))
        }
        if kind != NodeKind.MoveSelfParam || !self.is_place(made) { return Ok(made) }
        let item = h.pool.item(self.ty(made))
        let is_std_enum = item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Enum && h.decls.module(h.decls.rows[checked item.row()]) == STD
        if is_std_enum && h.is_copy(s, self.ty(made)) == Answer.Yes { return Ok(made) }
        self.moved(&h, s, made, moves.AS_ARGUMENT, at)
    }

    // `x.clone()`. A type of the program that is `Copy` needs no call.
    fn copy_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.count > 0 { return Err(self.wrong(Wrong.CopyArgs, node)) }
        let before = self.counts()
        let made = self.first_check(&h, s, f, c.base, NONE)?
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let is_copy = match h.is_copy(s, ty) {
            Answer.Yes => true,
            Answer.Unknown => return Err(Fail.Open),
            _ => false,
        }
        if !needs_no_call(h, item, is_copy) {
            let clone = h.decls.std_item(names.CLONE)
            match self.of_trait(&h, s, clone, ty, c.name)? {
                Some(method) => {
                    // What it is given is known, so a type argument is one too many.
                    let called = self.call_on(&h, s, f, Written(id: c.id, base: c.base, name: c.name, types_from: 0, types: 0, from: 0, count: 0), method, ty, made, before, NONE)?
                    return if c.types > 0 { Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) } else { Ok(called) }
                }
                None => {}
            }
            if !is_copy {
                var e = BodyError.new(Wrong.NoCopyMethod, node.first, node.last)
                e.ty = ty
                e.number = h.copy_fix(s, self.module, ty)?
                return Err(self.fail(e))
            }
        }
        var value = made
        if want != NONE && ty != want {
            self.back_to(before)
            value = self.expr(&h, s, f, c.base, want)?
        }
        if c.types > 0 { Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) } else { Ok(value) }
    }

    // The method of a trait for a type, or `None` if the type does not have the trait.
    pub fn of_trait(self, inout h: Heads, s: Sources, of: RowId, ty: u32, name: u32) -> Result[Option[Method], Fail] {
        if check_types.is_param(h.pool.item(ty).kind) {
            h.ask_later(Question.IsBuiltIn, ty)
            let has = h.any_bound(s, ty, fn(bound: RowId) -> bool => bound == of)
            return Ok(if has { Some(Method(row: h.method_of(of, name), of: of, imp: NO_ROW, own: NONE)) } else { None })
        }
        let head = similar.head_of(h, ty)
        if head == NONE { return Ok(None) }
        if h.impls.is_open(of, head) { return Err(Fail.Open) }
        let found = lookup.of_trait(h, s, of, ty, name)
        // The impl lacks it, which is an error there.
        if found.is_none() && h.impls.of_trait(of, head) != NO_ROW { return Err(Fail.Open) }
        Ok(found)
    }

    // `a.len()` or `a.is_empty()` of an array: known, unless `a` has code to run.
    fn array_len(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32, before: Counts) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let item = h.pool.item(self.ty(made))
        var root = self.node(f, c.base)
        while root.kind == NodeKind.Field || root.kind == NodeKind.TupleField { root = self.node(f, root.a) }
        if root.kind != NodeKind.Name {
            let at = self.node(f, c.base)
            let view = h.pool.of_type(Kind.Slice, item.a)
            let start = self.push_extra(NONE)
            self.body.extra.push(NONE)
            let range = self.add(Op.Slice, made, start, view, at)
            return self.std_call(&h, impls.SLICE, c.name, item.a, range, if c.name == names.LEN { check_types.USIZE } else { check_types.BOOL }, node)
        }
        let length = h.pool.item(item.b)
        if length.kind != Kind.SmallInt && length.kind != Kind.BigInt { return Err(Fail.Open) }
        let is_zero = h.pool.int_bits(length) == 0
        // The check of moves looks at one that can move.
        let can_move = c.name == names.LEN && h.is_copy(s, self.ty(made)) != Answer.Yes && self.is_place(made)
        if !can_move { self.back_to(before) }
        Ok(if c.name == names.LEN { self.add(Op.Value, item.b, if can_move { made + 1 } else { 0 }, check_types.USIZE, node) } else { self.add(Op.Bool, if is_zero { 1 } else { 0 }, 0, check_types.BOOL, node) })
    }
}

// Whether `.clone()` of such a type is the value itself: it is `Copy`, and no type of std with a `clone` of its own.
pub fn needs_no_call(h: Heads, item: check_types.Item, is_copy: bool) -> bool {
    is_copy && (check_types.is_param(item.kind) || item.kind == Kind.Tuple || item.kind == Kind.Array || (item.kind == Kind.Declared && h.decls.module(h.decls.rows[checked item.row()]) != STD))
}

// The id of a `FnItem` for the method of a type.
pub fn method_item(inout h: Heads, method: Method, ty: u32, name: u32) -> u32 {
    if method.of != NO_ROW {
        h.pool.start()
        h.pool.push(ty)
        push_own(&h, method)
        return h.pool.end_row(Kind.FnItem, h.method_of(method.of, name))
    }
    let item = h.pool.item(ty)
    let count = if item.kind == Kind.Declared || item.kind == Kind.Tuple { h.pool.list(item).len() } else if item.kind == Kind.Slice || item.kind == Kind.SliceMut { 1 } else if item.kind == Kind.Array { 2 } else { 0 }
    h.pool.start()
    for i in 0..count { h.pool.push(bounds.arg_of(h, ty, i)) }
    push_own(&h, method)
    h.pool.end_row(Kind.FnItem, method.row)
}

fn push_own(inout h: Heads, method: Method) {
    if method.own == NONE { return }
    for i in 0..h.pool.list(h.pool.item(method.own)).len() { h.pool.push(h.pool.list(h.pool.item(method.own))[checked i]) }
}

// Whether the function has a `self`.
pub fn has_self(h: Heads, s: Sources, row: RowId) -> bool {
    let at = h.spot(s, row)
    let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
    count > 0 && decls.is_self(s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from)).kind)
}

// Whether a method has type parameters of its own, also as `io: Io`.
fn has_own_params(h: Heads, s: Sources, row: RowId) -> bool {
    let (written, hidden) = h.own_params(s, row)
    written + hidden + h.value_params(s, row) + h.fn_params(s, row) > 0
}

// Whether the type of an impl has the parameters of the impl as its arguments, in their order.
fn is_in_order(h: Heads, imp: RowId, count: u32) -> bool {
    if h.of(imp).is_empty() { return false }
    let list = h.pool.list(h.pool.item(h.of(imp)[checked 0]))
    for i in 0..list.len() {
        let item = h.pool.item(list[i])
        if item.kind != Kind.Param || item.row() != imp || item.b != i.wrapping_to_u32() { return false }
    }
    list.len() == count.to_usize()
}

// Whether a type is written with `Self`.
fn says_self(f: File, part: tree.Part, id: u32) -> bool {
    let node = f.tree.node(part, id)
    for t in node.first..node.last + 1 {
        let token = f.tokens.list[checked (part.token + t).to_usize()]
        if token.kind == TokenKind.Ident && token.value == names.SELF_TYPE { return true }
    }
    false
}

// The trait whose method `name` a generic body calls at `call`.
fn trait_in(h: Heads, nodes: List[hir.Node], call: tree.Node, name: u32) -> RowId {
    for node in nodes {
        if node.op != Op.Call || node.first != call.first || node.last != call.last { continue }
        let row = h.decls.rows[checked h.pool.item(node.a).row()]
        if row.name == name && row.owner != NO_ROW && h.decls.rows[checked row.owner].kind == NodeKind.Trait { return row.owner }
    }
    NO_ROW
}
