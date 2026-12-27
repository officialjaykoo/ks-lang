// Methods, functions of types, and the operators that call a method of a trait.
//
// `x.f(..)` needs the type of `x` to know what it calls. Rust checks `x` for that first and again for the call. Here the first check
// is the one that stays: a place and a value are the same nodes. Only where a method changes `x`, and `x` is no place as it is, it
// is made again.
//
// The types of the called method, for the type that it is called on, stay in `waiting` until the call is made.

use base.names
use check
use check.abilities.Answer
use check.bounds
use check.calls
use check.calls.Callee
use check.calls.Mark
use check.calls.MarkedArg
use check.Checker
use check.decls
use check.decls.STD
use check.exprs
use check.heads
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.hir
use check.hir.Op
use check.impls
use check.lookup
use check.lookup.Found
use check.lookup.Method
use check.mistakes
use check.mistakes.BodyError
use check.mistakes.Wrong
use check.places
use check.types
use check.types.Kind
use parse.files.File
use parse.lexer.TokenKind
use parse.tree
use parse.tree.NodeKind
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

// The numbers of nodes, numbers and locals at some time, for `undo`.
@derive(Copy)
pub type Counts {
    nodes: u32,
    extra: u32,
    locals: u32,
}

fn is_iter_method(name: u32) -> bool {
    name >= names.FIRST_OF_ITER && name <= names.LAST_OF_ITER
}

fn is_print(name: u32) -> bool {
    name == names.PRINT || name == names.PRINTLN || name == names.EPRINT || name == names.EPRINTLN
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
        self.flags |= check.IN_PEEK
        let made = self.expr(&h, s, f, id, want)
        self.flags = flags
        made
    }

    // The type of an expression, or `ERROR` if it has an error, which nobody hears of. Nothing else is left of the check.
    fn type_of(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[u32, Fail] {
        let (at, flags, is_open, count) = (self.counts(), self.flags, self.is_open, h.error_count())
        let pending = self.pending
        self.flags |= check.IN_PEEK
        let used_broken = self.uses_broken
        let point = self.point(h)
        let r = self.expr(&h, s, f, id, NONE)
        let ty = match r {
            Ok(made) => self.ty(made),
            Err(_) => types.ERROR,
        }
        // What is said about this type later is about the variable that failed too.
        let uses_broken = self.uses_broken || used_broken
        let _ = self.settle(&h, point, r, self.node(f, id))
        self.uses_broken = uses_broken
        let was_open = match r {
            Err(Fail.Open) => true,
            _ => false,
        }
        self.flags = flags
        self.is_open = is_open
        self.pending = pending
        h.end_errors(count, self.body.row, 0, 0, false)
        self.back_to(at)
        if was_open { Err(Fail.Open) } else { Ok(ty) }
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
        if base.kind == NodeKind.Name && self.names_module(h, base.a) { return self.module_call(&h, s, f, c, base.a, first, with_name == c.count, want) }
        var row = NONE
        let named = self.named_type(h, f, base)
        match named {
            Some(n) => { row = h.find_type_or_none(s, self.place(), node.a, n.name, n.qualifier)? }
            None => {}
        }
        let variant = if row != NONE && h.decls.rows[checked row.to_usize()].kind == NodeKind.Enum { h.member_of(s, row, c.name) } else { None }
        if first != NONE && variant.is_none() {
            let callee = if row != NONE { lookup.own(h, self.module, row, c.name) } else { self.named_method(&h, s, f, c)? }
            return Err(self.named_args(f, id, c.name, callee, first))
        }
        match named {
            Some(n) => {
                if variant.is_some() { return self.made(&h, s, f, id, calls.Made(row: row, variant: variant), n, c.from, c.count, want) }
                if row != NONE {
                    if self.may_box_closure(h, s, f, c, row, n, want) { return Err(Fail.Open) }
                    match self.type_call(&h, s, f, c, row, n, want)? {
                        Some(made) => return Ok(made),
                        None => { if c.name != names.DROP_METHOD { return Err(self.no_function(node, c.name, row, row)) } }
                    }
                } else if n.qualifier == names.NO_NAME && n.count == 0 {
                    match self.built_in_call(&h, s, f, c, n.name, want)? {
                        Some(made) => return Ok(made),
                        None => {}
                    }
                } else if n.qualifier == names.NO_NAME && n.name >= names.SLICE && n.name <= names.STR_TYPE {
                    // `Simd`, `Mask` and `Ptr`.
                    return Err(Fail.Open)
                }
            }
            None => {}
        }
        // It has a method that only the compiler knows.
        if base.kind == NodeKind.FStr { return Err(Fail.Open) }
        if c.name == names.DROP_METHOD {
            // An error in the value comes first. `P.drop()` has none.
            if self.is_of_local(f, node.a) || self.root(f, node.a).kind != NodeKind.Name { let _ = self.first_check(&h, s, f, node.a, NONE)? }
            return Err(self.wrong(Wrong.CallsDrop, node))
        }
        if c.name == names.COPY_METHOD { return self.copy_call(&h, s, f, c, want) }
        if c.name >= names.FIRST_CAST && c.name <= names.LAST_CAST { return self.cast(&h, s, f, c, node) }
        let before = self.counts()
        let made = self.first_check(&h, s, f, node.a, NONE)?
        self.on_value(&h, s, f, c, made, before)
    }

    // `module.f(..)`, or `module.P(x: 1)`.
    fn module_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, module: u32, first: u32, is_all_named: bool, want: u32) -> Result[u32, Fail] {
        // What the compiler knows itself.
        if c.name == names.ARGS || c.name == names.THREAD_SPAWN { return Err(Fail.Open) }
        let named = calls.Named(qualifier: module, name: c.name, from: c.types_from, count: c.types)
        if first != NONE {
            var quiet = self.place()
            quiet.is_shown = false
            let row = h.find_fn(s, quiet, c.id, c.name, module).unwrap_or(NONE)
            if row != NONE { return Err(self.named_args(f, c.id, c.name, row, first)) }
            if is_all_named {
                self.check_no_inout(f, c.from, c.count)?
                return self.struct_lit(&h, s, f, c.id, named, c.from, c.count, want)
            }
        }
        let row = h.find_fn(s, self.place(), c.id, c.name, module)?
        if row == NONE { return Err(Fail.Open) }
        self.call_fn(&h, s, f, c.id, row, named, c.from, c.count)
    }

    // What a method with this name on a value is, for the hint of an error, or `NONE`.
    fn named_method(inout self, inout h: Heads, s: Sources, f: File, c: Written) -> Result[u32, Fail] {
        let ty = self.type_of(&h, s, f, c.base)?
        if ty == types.ERROR { return Ok(NONE) }
        Ok(match lookup.find(h, s, self.module, ty, c.name)? {
            Found.One(method) => method.row,
            _ => NONE,
        })
    }

    // `Box.new(fn(x) => ..)`
    fn may_box_closure(self, h: Heads, s: Sources, f: File, c: Written, row: u32, n: calls.Named, want: u32) -> bool {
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
        if name == names.ENV && c.name == names.ARGS { return Err(Fail.Open) }
        if !names.is_primitive(name) && name != names.STR_TYPE { return Ok(None) }
        let ty = if name == names.STR_TYPE { types.STR } else { name - names.BOOL + types.BOOL }
        let head = impls.head_of_fixed(ty)
        let row = lookup.own(h, self.module, head, c.name)
        if row == NONE { return Err(self.no_function(node, c.name, head, ty)) }
        let method = Method(row: row, of: NONE, imp: h.decls.rows[checked row.to_usize()].owner)
        self.check_method(&h, s, f, c, method, ty)?
        if has_self(h, s, row) { return Err(self.no_function(node, c.name, head, ty)) }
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
    fn type_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, row: u32, n: calls.Named, want: u32) -> Result[Option[u32], Fail] {
        let id = lookup.own(h, self.module, row, c.name)
        if id == NONE || has_self(h, s, id) { return Ok(None) }
        if h.decls.module(h.decls.rows[checked row.to_usize()]) == STD && c.name == names.NEW { self.check_makes_io(h, s, f, c, row)? }
        let method = Method(row: id, of: NONE, imp: h.decls.rows[checked id.to_usize()].owner)
        if has_open_params(h, s, id) { return Err(Fail.Open) }
        let peeked = self.waiting.len()
        let count = calls.type_params(h, s, row)
        let is_inferred = n.count == 0 && count > 0
        let ty = if is_inferred {
            self.type_from_args(&h, s, f, c, method, row, count, want)?
        } else {
            h.with_nodes(s, f, self.place(), c.base, row, n.from, n.count)?
        }
        self.check_method(&h, s, f, c, method, ty)?
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let made = self.finish_call(&h, s, f, c, method, ty, types, None, if is_inferred { peeked.wrapping_to_u32() } else { NONE })?
        if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, self.node(f, c.id), c.name)) }
        self.waiting.truncate(peeked)
        Ok(Some(made))
    }

    // `BlockingIo.new()` is where a program gets its `Io`, so only `main` and tests may call it.
    fn check_makes_io(inout self, h: Heads, s: Sources, f: File, c: Written, of: u32) -> Result[(), Fail] {
        let name = h.decls.rows[checked of.to_usize()].name
        if name != names.BLOCKING_IO && name != names.IOCP_IO { return Ok(()) }
        let row = h.decls.rows[checked self.body.row.to_usize()]
        if row.owner == NONE && ((row.name == names.MAIN && self.module == 1) || h.has_attribute(s, self.body.row, names.TEST)) { return Ok(()) }
        Err(self.wrong_name(Wrong.MakesIo, self.node(f, c.id), name))
    }

    // The type whose arguments follow from the type that is needed and from the arguments of the call. What `PEEKED` says waits then.
    fn type_from_args(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, row: u32, count: u32, want: u32) -> Result[u32, Fail] {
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
            if result != NONE && !says_self(s.file(at.which), at.part, result) { calls.unify(h, method.imp, h.of(method.row)[checked 0], want, &found) }
        }
        for i in 0..c.count {
            let g = self.given(f, f.tree.number(self.part, c.from + i))
            let before = self.counts()
            var made = NONE
            if i < params {
                let param = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + i))
                let pattern = h.of(method.row)[checked i.to_usize() + 1]
                let is_known = says_self(s.file(at.which), at.part, param.b)
                let hint = if is_known { NONE } else { calls.known(&h, s, method.imp, pattern, found) }
                let written = self.node(f, g.value)
                made = self.first_check(&h, s, f, if written.kind == NodeKind.Checked { written.a } else { g.value }, hint)?
                if !is_known { calls.unify(h, method.imp, pattern, self.ty(made), &found) }
            }
            self.waiting.push(made)
            self.waiting.push(before.nodes)
            self.waiting.push(before.extra)
            self.waiting.push(before.locals)
        }
        for i in 0..found.len() {
            if found[i] != NONE { continue }
            let node = self.node(f, c.id)
            var e = BodyError.new(Wrong.UnknownTypeArg, node.first, node.last)
            e.number = i.wrapping_to_u32()
            e.other = method.imp
            e.name = c.name
            e.node = row
            return Err(self.fail(e))
        }
        h.with_types(s, self.place(), c.id, row, found[..])
    }

    // What is wrong with a method before its arguments are looked at: it is private, or the type does not fulfil what the impl asks.
    fn check_method(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, ty: u32) -> Result[(), Fail] {
        let row = h.decls.rows[checked method.row.to_usize()]
        let owner = h.decls.module(row)
        // Only the compiler calls a method by another name: see `by_text`.
        if method.of == NONE && owner != self.module && row.flags & decls.PUB == 0 && row.name == c.name {
            let node = self.node(f, c.id)
            var e = BodyError.new(Wrong.PrivateMethod, node.first, node.last)
            e.name = c.name
            e.ty = ty
            e.number = method.row
            return Err(self.fail(e))
        }
        self.check_bounds(&h, s, c.id, method, ty)
    }

    fn check_bounds(inout self, inout h: Heads, s: Sources, id: u32, method: Method, ty: u32) -> Result[(), Fail] {
        // It is not what the trait says.
        let flags = h.decls.rows[checked method.row.to_usize()].flags
        if flags & decls.WRONG != 0 { return Err(Fail.Reported) }
        if flags & decls.OPEN != 0 { return Err(Fail.Open) }
        if method.imp == NONE {
            // Tuples, whose impls nobody has written.
            return if bounds.implements(&h, s, method.of, ty)? { Ok(()) } else { Err(Fail.Open) }
        }
        if heads.is_type(h.decls.rows[checked method.imp.to_usize()].kind) { return h.check_derive_args(s, self.place(), id, method.of, ty) }
        h.check_args(s, self.place(), id, method.imp, ty)
    }

    // A call of a method on the value `made`, which was made after `before`.
    pub fn on_value(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32, before: Counts) -> Result[u32, Fail] {
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let node = self.node(f, c.id)
        match item.kind {
            Kind.Simd => return Err(Fail.Open),
            Kind.Mask => return Err(Fail.Open),
            Kind.Ptr => return Err(Fail.Open),
            Kind.Param => return Err(Fail.Open),
            Kind.Member => return Err(Fail.Open),
            Kind.Closure => return Err(Fail.Open),
            Kind.FnItem => return Err(Fail.Open),
            Kind.BoxedFn => return Err(Fail.Open),
            Kind.CFnType => return Err(Fail.Open),
            _ => {}
        }
        // A function in a field comes first.
        if item.kind == Kind.Declared && h.decls.rows[checked item.a.to_usize()].kind == NodeKind.Type {
            match h.member_of(s, item.a, c.name) {
                Some(field) => {
                    let of = h.field(s, ty, field.number.to_usize())?
                    if calls.is_callable(h.pool.item(of).kind) || c.types == 1 { return Err(Fail.Open) }
                }
                None => {}
            }
        }
        let found = lookup.find(h, s, self.module, ty, c.name)?
        var method = match found {
            Found.One(method) => method,
            Found.Several(method) => method,
            Found.Nothing => Method(row: NONE, of: NONE, imp: NONE),
        }
        let is_own = method.row != NONE && self.module != STD && h.decls.module(h.decls.rows[checked (if method.of == NONE { method.row } else { method.of }).to_usize()]) != STD
        if !is_own {
            if self.is_special(&h, s, f, c, ty)? { return Err(Fail.Open) }
            let by_text = self.by_text(&h, s, f, c, item)?
            if by_text != NONE { method = Method(row: by_text, of: NONE, imp: h.decls.rows[checked by_text.to_usize()].owner) }
        }
        for i in 0..c.types { let _ = h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from + i))? }
        if (!is_own && method.of != NONE) || method.row == NONE {
            // Those that every iterator has take functions.
            if is_iter_method(c.name) && bounds.implements(&h, s, h.decls.std_item(names.ITER_TRAIT), ty)? { return Err(Fail.Open) }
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
        if method.row != NONE {
            if has_open_params(h, s, method.row) { return Err(Fail.Open) }
            if self.has_columns(h, s, ty) && !is_own && !(c.name == names.LEN || (c.name >= names.IS_EMPTY && c.name <= names.WITH_CAPACITY)) { return Err(Fail.Open) }
            if has_self(h, s, method.row) { return self.call_on(&h, s, f, c, method, ty, made, before) }
            // It belongs to the type.
            self.check_method(&h, s, f, c, method, ty)?
            if method.of == NONE && h.impls.first_of_traits(c.name) != NONE { return Err(Fail.Open) }
        }
        if item.kind == Kind.Array && (c.name == names.LEN || c.name == names.IS_EMPTY) && c.count == 0 && c.types == 0 { return self.array_len(&h, s, f, c, made, before) }
        var e = BodyError.new(Wrong.UnknownMethod, node.first, node.last)
        e.name = c.name
        e.ty = ty
        e.node = c.id
        let is_text = ty == types.STR || (item.kind == Kind.Declared && item.a == self.std.string)
        if c.name == names.LEN && is_text {
            e.kind = Wrong.NoLenOfText
            return Err(self.fail(e))
        }
        let iter = h.decls.std_item(names.ITER_TRAIT)
        if is_iter_method(c.name) {
            // An impl whose bounds do not hold.
            let head = head_of(h, ty)
            if head != NONE && (h.impls.of_trait(iter, head) != NONE || h.impls.is_open(iter, head)) { return Err(Fail.Open) }
            if self.has_iter(h, item) { e.kind = Wrong.NotIterator }
        } else if head_of(h, ty) != NONE && bounds.implements(&h, s, iter, ty)? {
            e.number = 1
        }
        Err(self.fail(e))
    }

    // Whether `.iter()` of a type of std is what was meant.
    fn has_iter(self, h: Heads, item: types.Item) -> bool {
        if item.kind == Kind.Slice || item.kind == Kind.SliceMut { return true }
        if item.kind != Kind.Declared { return false }
        if item.a == self.std.list || item.a == self.std.deque || item.a == self.std.bytes || item.a == self.std.string { return true }
        item.a == h.decls.std_item(names.MAP) || item.a == h.decls.std_item(names.SET)
    }

    // Whether the compiler has rules of its own for a method of std.
    fn is_special(self, inout h: Heads, s: Sources, f: File, c: Written, ty: u32) -> Result[bool, Fail] {
        let item = h.pool.item(ty)
        if item.kind == Kind.Tuple { return Ok((c.name == names.SHOW_METHOD || c.name == names.DEBUG_METHOD) && (h.pool.list(item).len() > 12 || h.is_second_class(s, ty)?)) }
        if item.kind != Kind.Declared { return Ok(false) }
        if h.decls.module(h.decls.rows[checked item.a.to_usize()]) == STD {
            if c.name >= names.WITH_REF && c.name <= names.ALLOC_SLICE { return Ok(true) }
            if (c.name == names.GET || c.name == names.SET_METHOD) && h.decls.rows[checked item.a.to_usize()].name == names.REGION { return Ok(true) }
            if c.name == names.WRITE_FORMAT && item.a == self.std.string { return Ok(true) }
        }
        // A text that has `{` may be an f-string without its `f`.
        if c.count != 1 || (c.name != names.WRITE_FORMAT && !is_print(c.name)) { return Ok(false) }
        let value = self.node(f, self.given(f, f.tree.number(self.part, c.from)).value)
        if value.kind != NodeKind.FStr && value.kind != NodeKind.Str { return Ok(false) }
        Ok(c.name == names.WRITE_FORMAT || bounds.implements(&h, s, h.decls.std_item(names.IO), ty)?)
    }

    // The method of std that looks for a `String` with the `Str` that is given, or `NONE`. Without it the caller had to make a `String`.
    fn by_text(inout self, inout h: Heads, s: Sources, f: File, c: Written, item: types.Item) -> Result[u32, Fail] {
        if c.count != 1 || c.name < names.GET || c.name > names.CONTAINS || item.kind != Kind.Declared { return Ok(NONE) }
        let (is_map, is_set) = (item.a == h.decls.std_item(names.MAP), item.a == h.decls.std_item(names.SET))
        if !is_map && !is_set { return Ok(NONE) }
        if c.name != names.REMOVE && is_set != (c.name == names.CONTAINS) { return Ok(NONE) }
        let key = h.pool.item(h.pool.list(item)[checked 0])
        if key.kind != Kind.Declared || key.a != self.std.string { return Ok(NONE) }
        if self.type_of(&h, s, f, self.given(f, f.tree.number(self.part, c.from)).value)? != types.STR { return Ok(NONE) }
        Ok(lookup.own(h, STD, item.a, c.name - names.GET + names.GET_STR))
    }

    // The call of a method that has a `self`.
    fn call_on(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, ty: u32, made: u32, before: Counts) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        self.check_method(&h, s, f, c, method, ty)?
        if c.types > 0 { return Err(self.wrong_count(Wrong.MethodTypeArgs, node, c.name, 0, c.types)) }
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        self.finish_call(&h, s, f, c, method, ty, types, Some((made, before)), NONE)
    }

    // The call itself. The types of the method wait from `types` on. `on` is the value in front of the `.`.
    fn finish_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, ty: u32, types: usize, on: Option[(u32, Counts)], peeked: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if h.has_view_arg(s, ty)? { for i in types..self.waiting.len() { h.check_made(s, self.place(), c.id, self.waiting[checked i])? } }
        let at = h.spot(s, method.row)
        if method.of == NONE && self.flags & check.IN_UNSAFE == 0 && s.file(at.which).tree.number(at.part, at.decl.b) & tree.UNSAFE != 0 {
            return Err(self.wrong_name(Wrong.UnsafeMethod, node, c.name))
        }
        let skip = if on.is_some() { 1u32 } else { 0u32 }
        let params = (self.waiting.len() - types).wrapping_to_u32() - 1 - skip
        if on.is_some() && c.count != params { return Err(self.wrong_count(Wrong.MethodCount, node, c.name, params, c.count)) }
        let base = self.waiting.len()
        match on {
            Some((made, before)) => {
                let (list, _) = s.file(at.which).tree.inside(at.part, at.decl)
                let kind = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list)).kind
                let receiver = self.receiver(&h, s, f, c, kind, made, before)?
                self.waiting.push(receiver)
            }
            None => {}
        }
        self.args(&h, s, f, node, Callee(name: c.name, row: method.row, at: Some(at), count: params, only: NONE, types: types.wrapping_to_u32(), skip: skip), c.from, c.count, peeked)?
        let result = self.waiting[checked types]
        let start = self.end_list(base)
        self.waiting.truncate(types)
        let callee = method_item(&h, method, ty, c.name)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // What stands in front of the `.`, for a `self` of this kind.
    fn receiver(inout self, inout h: Heads, s: Sources, f: File, c: Written, kind: NodeKind, made: u32, before: Counts) -> Result[u32, Fail] {
        let at = self.node(f, c.base)
        if is_inout(kind) {
            var place = made
            if places.is_call(at.kind) && (self.is_of_copy(f, c.base) || self.op(made) != Op.Deref) {
                place = self.new_place(made)
            } else {
                if at.kind != NodeKind.Field && !(self.is_place(made) && self.is_storage(made)) {
                    self.back_to(before)
                    place = self.place_of(&h, s, f, c.base)?
                }
                if self.op(place) == Op.Index && self.has_columns(h, s, self.ty(self.body.node(place).a)) { return Err(self.wrong_name(Wrong.WholeReceiver, at, c.name)) }
                self.check_writable(h, f, place, c.base, at)?
                let root = self.start_of(place)
                if root.op == Op.Local && self.body.locals[checked root.a.to_usize()].flags & hir.IS_VAR == 0 {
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
        let is_std_enum = item.kind == Kind.Declared && h.decls.rows[checked item.a.to_usize()].kind == NodeKind.Enum && h.decls.module(h.decls.rows[checked item.a.to_usize()]) == STD
        if is_std_enum && h.is_copy(s, self.ty(made)) == Answer.Yes { return Ok(made) }
        self.moved(&h, s, made, at)
    }

    // `x.copy()`. A type of the program that is `Copy` needs no call.
    fn copy_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.count > 0 { return Err(self.wrong(Wrong.CopyArgs, node)) }
        let before = self.counts()
        let made = self.first_check(&h, s, f, c.base, NONE)?
        let ty = self.ty(made)
        let item = h.pool.item(ty)
        let is_copy = match h.is_copy(s, ty) {
            Answer.Yes => true,
            Answer.No => false,
            _ => return Err(Fail.Open),
        }
        let is_plain = item.kind == Kind.Tuple || item.kind == Kind.Array || (item.kind == Kind.Declared && h.decls.module(h.decls.rows[checked item.a.to_usize()]) != STD)
        if !is_plain || !is_copy {
            let copyable = h.decls.std_item(names.COPYABLE)
            if self.has_columns(h, s, ty) { return Err(Fail.Open) }
            match self.of_trait(h, s, copyable, ty, c.name)? {
                Some(method) => {
                    // What it is given is known, so a type argument is one too many.
                    let called = self.call_on(&h, s, f, Written(id: c.id, base: c.base, name: c.name, types_from: 0, types: 0, from: 0, count: 0), method, ty, made, before)?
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
    fn of_trait(self, h: Heads, s: Sources, of: u32, ty: u32, name: u32) -> Result[Option[Method], Fail] {
        let head = head_of(h, ty)
        if head == NONE { return Ok(None) }
        if h.impls.is_open(of, head) { return Err(Fail.Open) }
        let found = lookup.of_trait(h, s, of, ty, name)
        // The impl lacks it, which is an error there.
        if found.is_none() && h.impls.of_trait(of, head) != NONE { return Err(Fail.Open) }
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
            return self.std_call(&h, impls.SLICE, c.name, item.a, range, if c.name == names.LEN { types.USIZE } else { types.BOOL }, node)
        }
        let length = h.pool.item(item.b)
        if length.kind != Kind.SmallInt && length.kind != Kind.BigInt { return Err(Fail.Open) }
        let is_zero = h.pool.int_bits(length) == 0
        self.back_to(before)
        Ok(if c.name == names.LEN { self.add(Op.Value, item.b, 0, types.USIZE, node) } else { self.add(Op.Bool, if is_zero { 1 } else { 0 }, 0, types.BOOL, node) })
    }

    // Calls the method that a trait of std has for an operator, or gives `NONE` if the type does not have the trait. `args` are the
    // operands: the first one has the type `ty`.
    fn trait_call(inout self, inout h: Heads, s: Sources, id: u32, of: u32, name: u32, ty: u32, args: Slice[u32], at: tree.Node) -> Result[u32, Fail] {
        let method = match self.of_trait(h, s, of, ty, name)? {
            Some(method) => method,
            None => return Ok(NONE),
        }
        if self.has_columns(h, s, ty) { return Err(Fail.Open) }
        self.check_bounds(&h, s, id, method, ty)?
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let result = self.waiting[checked types]
        self.waiting.truncate(types)
        for arg in args { self.waiting.push(arg) }
        let start = self.end_list(types)
        let callee = method_item(&h, method, ty, name)
        Ok(self.add(Op.Call, callee, start, result, at))
    }

    // `l + r` and the like for a type that is no number. `op` is the number of the operator in `reports.OPERATORS`.
    pub fn operator_call(inout self, inout h: Heads, s: Sources, id: u32, node: tree.Node, op: usize, l: u32, r: u32) -> Result[u32, Fail] {
        let number = op.wrapping_to_u32()
        let ty = self.ty(l)
        let of = if number < 8 { names.ADD + number } else if number < 10 { names.SHL + number - 8 } else if number < 12 { names.EQ } else { names.ORD }
        let name = if number < 10 { of - names.ADD + names.ADD_METHOD } else if number < 12 { names.EQ_METHOD } else { names.LT_METHOD }
        // `a > b` is `b < a`, and `a <= b` is `!(b < a)`. With a literal first, `Str.eq` is two compares.
        let swaps = number == 13 || number == 14 || (of == names.EQ && ty == types.STR && self.op(r) == Op.Str)
        let args = if swaps { [r, l] } else { [l, r] }
        let made = self.trait_call(&h, s, id, h.decls.std_item(of), name, ty, args[..], node)?
        if made == NONE {
            var e = BodyError.new(Wrong.NoOperator, node.first, node.last)
            e.ty = ty
            e.number = number
            e.name = of
            return Err(self.fail(e))
        }
        Ok(if number == 11 || number == 13 || number == 15 { self.add(Op.Not, made, 0, types.BOOL, node) } else { made })
    }

    // `-x` and `!x` for a type that is no number.
    pub fn unary_call(inout self, inout h: Heads, s: Sources, id: u32, node: tree.Node, made: u32) -> Result[u32, Fail] {
        let of = if node.kind == NodeKind.Neg { names.NEG } else { names.NOT }
        let ty = self.ty(made)
        let called = self.trait_call(&h, s, id, h.decls.std_item(of), of - names.ADD + names.ADD_METHOD, ty, [made][..], node)?
        if called != NONE { return Ok(called) }
        var e = BodyError.new(Wrong.NoUnary, node.first, node.last)
        e.ty = ty
        e.name = of
        Err(self.fail(e))
    }

    // `place += value` for a type that is no number: `place = place + value`, where the place is found once. `at` is the number of the
    // operator, from 1 on. Gives `NONE` if the type does not have the trait.
    pub fn compound(inout self, inout h: Heads, s: Sources, id: u32, at: u32, place: u32, value: u32, node: tree.Node) -> Result[u32, Fail] {
        let of = if at < 9 { names.ADD + at - 1 } else { names.SHL + at - 9 }
        let ty = self.ty(place)
        // It must have the trait before anything is made.
        if self.of_trait(h, s, h.decls.std_item(of), ty, of - names.ADD + names.ADD_METHOD)?.is_none() { return Ok(NONE) }
        let (first, again) = self.twice(place, self.may_write(value)?)?
        let sum = self.trait_call(&h, s, id, h.decls.std_item(of), of - names.ADD + names.ADD_METHOD, ty, [first, value][..], node)?
        if sum == NONE { return Err(Fail.Open) }
        Ok(self.add(Op.Assign, again, sum, types.UNIT, node))
    }

    // A place to use now, and the same one to use again. What could be another index then is kept in a local.
    fn twice(inout self, place: u32, changes: bool) -> Result[(u32, u32), Fail] {
        let node = self.body.node(place)
        let at = tree.Node(kind: NodeKind.Index, first: node.first, last: node.last, a: 0, b: 0)
        match node.op {
            Op.Local => Ok((place, place)),
            Op.Index => {
                let writes = self.may_write(node.b)?
                let (first, again) = self.twice(node.a, changes || writes)?
                if !changes && !writes { return Ok(if first == node.a && again == node.a { (place, place) } else { (self.add(Op.Index, first, node.b, node.ty, at), self.add(Op.Index, again, node.b, node.ty, at)) }) }
                let (block, other) = self.keep(node.b)
                Ok((self.add(Op.Index, first, block, node.ty, at), self.add(Op.Index, again, other, node.ty, at)))
            }
            Op.Field => {
                let (first, again) = self.twice(node.a, changes)?
                if first == node.a && again == node.a { return Ok((place, place)) }
                Ok((self.add(Op.Field, first, node.b, node.ty, at), self.add(Op.Field, again, node.b, node.ty, at)))
            }
            Op.Deref => {
                if self.op(node.a) == Op.Local { return Ok((place, place)) }
                // The call runs once: it is where it points to that is kept.
                let (block, other) = self.keep(node.a)
                Ok((self.add(Op.Deref, block, 0, node.ty, at), self.add(Op.Deref, other, 0, node.ty, at)))
            }
            _ => Err(Fail.Open),
        }
    }

    // A block that keeps a value in a local and gives it, and the local. If the value is `checked`, so are they.
    fn keep(inout self, value: u32) -> (u32, u32) {
        let node = self.body.node(value)
        let there = tree.Node(kind: NodeKind.Name, first: node.first, last: node.last, a: 0, b: 0)
        let local = self.add_local(names.NO_NAME, node.ty, 0)
        let base = self.waiting.len()
        self.waiting.push(self.add(Op.Let, local, value, types.UNIT, there))
        let kept = self.like(node.op, self.add(Op.Local, local, 0, node.ty, there), there)
        let block = self.like(node.op, self.end_block(base, kept, node.ty, there), there)
        (block, self.like(node.op, self.add(Op.Local, local, 0, node.ty, there), there))
    }

    fn like(inout self, op: Op, id: u32, at: tree.Node) -> u32 {
        if op == Op.Checked { self.add(Op.Checked, id, 0, self.ty(id), at) } else { id }
    }

    // Whether it may change something that another operand reads.
    fn may_write(self, id: u32) -> Result[bool, Fail] {
        let node = self.body.node(id)
        match node.op {
            Op.Call => Ok(true),
            Op.CallPlace => Ok(true),
            Op.CallBuiltin => if node.a == names.SQRT { self.any_writes(node.b + 1) } else { Ok(true) },
            Op.Try => Ok(true),
            Op.Match => Ok(true),
            Op.Return => Ok(true),
            Op.Field => self.may_write(node.a),
            Op.Deref => self.may_write(node.a),
            Op.Move => self.may_write(node.a),
            Op.Checked => self.may_write(node.a),
            Op.Neg => self.may_write(node.a),
            Op.Not => self.may_write(node.a),
            Op.Cast => self.may_write(node.a),
            Op.WrappingCast => self.may_write(node.a),
            Op.TruncatedCast => self.may_write(node.a),
            Op.TryCast => self.may_write(node.a),
            Op.Filled => self.may_write(node.a),
            Op.Index => Ok(self.may_write(node.a)? || self.may_write(node.b)?),
            Op.Make => self.any_writes(node.a),
            Op.Variant => self.any_writes(node.a),
            Op.Array => self.any_writes(node.a),
            Op.Tuple => self.any_writes(node.a),
            Op.Slice => {
                let (start, end) = (self.body.number(node.b), self.body.number(node.b + 1))
                Ok(self.may_write(node.a)? || (start != NONE && self.may_write(start)?) || (end != NONE && self.may_write(end)?))
            }
            Op.Local => Ok(false),
            Op.Int => Ok(false),
            Op.Float => Ok(false),
            Op.Str => Ok(false),
            Op.Bool => Ok(false),
            Op.Char => Ok(false),
            Op.Value => Ok(false),
            Op.Unit => Ok(false),
            Op.Function => Ok(false),
            Op.Address => self.may_write(node.a),
            // Statements.
            Op.Block => Err(Fail.Open),
            Op.If => Err(Fail.Open),
            Op.Relaxed => Err(Fail.Open),
            _ => Ok(self.may_write(node.a)? || self.may_write(node.b)?),
        }
    }

    fn any_writes(self, list: u32) -> Result[bool, Fail] {
        for id in self.body.list(list) { if self.may_write(id)? { return Ok(true) } }
        Ok(false)
    }

    // `base[index]` for the trait `Index`, or `NONE` if the type does not have it.
    pub fn index_call(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, base: u32) -> Result[u32, Fail] {
        let ty = self.ty(base)
        let method = match self.of_trait(h, s, self.std.index, ty, names.INDEX_METHOD)? {
            Some(method) => method,
            None => return Ok(NONE),
        }
        self.check_bounds(&h, s, id, method, ty)?
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let (result, of) = (self.waiting[checked types], self.waiting[checked types + 2])
        self.waiting.truncate(types)
        let index = self.expr(&h, s, f, node.b, of)?
        let written = self.node(f, node.b)
        if self.ty(index) != of {
            var e = BodyError.new(Wrong.IndexTraitType, written.first, written.last)
            e.ty = of
            e.ty2 = self.ty(index)
            return Err(self.fail(e))
        }
        if written.kind == NodeKind.Checked { self.marked.push(MarkedArg(row: self.body.row, callee: method.row, number: 1, first: written.first, last: written.last)) }
        self.waiting.push(base)
        self.waiting.push(index)
        let start = self.end_list(types)
        let callee = method_item(&h, method, ty, names.INDEX_METHOD)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // A call of a method of std with one argument, which is written somewhere else than in a call.
    fn std_call_with(inout self, inout h: Heads, s: Sources, f: File, name: u32, receiver: u32, ty: u32, arg: u32, node: tree.Node) -> Result[u32, Fail] {
        let row = lookup.own(h, STD, h.pool.item(ty).a, name)
        if row == NONE { return Err(Fail.Open) }
        let method = Method(row: row, of: NONE, imp: h.decls.rows[checked row.to_usize()].owner)
        let types = self.waiting.len()
        lookup.push_types(&h, s, method, ty, &self.waiting)?
        let (result, of) = (self.waiting[checked types], self.waiting[checked types + 2])
        self.waiting.truncate(types)
        self.waiting.push(receiver)
        let made = self.expr(&h, s, f, arg, of)?
        if self.ty(made) != of { return Err(self.mismatch(h, f, arg, of, made, mistakes.ARGUMENT)) }
        let written = self.node(f, arg)
        if written.kind == NodeKind.Checked { self.marked.push(MarkedArg(row: self.body.row, callee: row, number: 1, first: written.first, last: written.last)) }
        self.waiting.push(made)
        let start = self.end_list(types)
        let callee = method_item(&h, method, ty, name)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // `q[i]` of a `Deque`: the place that `q.value(i)` returns.
    pub fn deque_element(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, base: u32) -> Result[u32, Fail] {
        let called = self.std_call_with(&h, s, f, names.VALUE, base, self.ty(base), node.b, node)?
        let of = h.pool.item(self.ty(called)).a
        Ok(self.add(Op.Deref, called, places.IS_ELEMENT, of, node))
    }

    // `list[i]` for a new list whose elements are not `Copy`: nobody else can use the list, so the element moves out of it.
    pub fn take_element(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, list: u32) -> Result[u32, Fail] {
        let ty = self.ty(list)
        if self.has_columns(h, s, ty) { return Err(self.wrong(Wrong.TakesColumn, node)) }
        let local = self.add_local(names.NO_NAME, ty, hir.IS_VAR)
        let base = self.waiting.len()
        self.waiting.push(self.add(Op.Let, local, list, types.UNIT, self.node(f, node.a)))
        let place = self.add(Op.Local, local, 0, ty, node)
        let receiver = self.add(Op.Inout, place, 0, ty, node)
        let taken = self.std_call_with(&h, s, f, names.SWAP_REMOVE, receiver, ty, node.b, node)?
        Ok(self.end_block(base, taken, self.ty(taken), node))
    }

    // The result of a function that returns a place, `want`: where it is.
    pub fn returned_place(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        let result = h.pool.item(want)
        let made = self.expr(&h, s, f, id, result.a)?
        if self.ends[checked made.to_usize()] {
            self.body.nodes[checked made.to_usize()].ty = want
            return Ok(made)
        }
        if !self.is_place(made) || self.is_of_copy(f, id) { return Err(self.wrong_type(Wrong.NewValueReturned, node, want)) }
        if self.ty(made) != result.a {
            var e = BodyError.new(Wrong.PlaceType, node.first, node.last)
            e.ty = result.a
            e.ty2 = self.ty(made)
            return Err(self.fail(e))
        }
        if self.op(made) == Op.Index && self.has_columns(h, s, self.ty(self.body.node(made).a)) { return Err(self.wrong(Wrong.WholeReturned, node)) }
        let root = self.start_of(made)
        if root.op == Op.Local && root.a < self.body.params && !self.is_behind(h, made) {
            let local = self.body.locals[checked root.a.to_usize()]
            let kind = h.pool.item(local.ty).kind
            let is_pointer = local.flags & hir.IS_INOUT != 0 || kind == Kind.Declared || kind == Kind.Tuple || kind == Kind.Array || kind == Kind.Closure
            if !is_pointer {
                var e = BodyError.new(Wrong.ByValue, node.first, node.last)
                e.name = local.name
                e.ty = local.ty
                return Err(self.fail(e))
            }
        }
        if result.kind == Kind.InoutPlace {
            self.check_writable(h, f, made, id, node)?
            if root.op == Op.Local && self.body.locals[checked root.a.to_usize()].flags & hir.IS_VAR == 0 && !self.is_in_slice_mut(h, made) { return Err(self.wrong_name(Wrong.PassedOn, node, self.body.locals[checked root.a.to_usize()].name)) }
        }
        Ok(self.add(Op.Address, made, 0, want, node))
    }

    // Whether a place lies in storage that its variable only points at.
    fn is_behind(self, h: Heads, place: u32) -> bool {
        var node = self.body.node(place)
        while node.op == Op.Field || node.op == Op.Index {
            let inner = self.body.node(node.a)
            let kind = h.pool.item(inner.ty).kind
            if node.op == Op.Index && (kind == Kind.Slice || kind == Kind.SliceMut) { return true }
            node = inner
        }
        node.op != Op.Local
    }
}

fn head_of(h: Heads, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
}

// The id of a `FnItem` for the method of a type.
fn method_item(inout h: Heads, method: Method, ty: u32, name: u32) -> u32 {
    if method.of != NONE {
        h.pool.start()
        h.pool.push(ty)
        return h.pool.end(Kind.FnItem, h.method_of(method.of, name))
    }
    let item = h.pool.item(ty)
    let count = if item.kind == Kind.Declared || item.kind == Kind.Tuple { h.pool.list(item).len() } else if item.kind == Kind.Slice || item.kind == Kind.SliceMut { 1 } else if item.kind == Kind.Array { 2 } else { 0 }
    h.pool.start()
    for i in 0..count { h.pool.push(bounds.arg_of(h, ty, i)) }
    h.pool.end(Kind.FnItem, method.row)
}

fn has_self(h: Heads, s: Sources, row: u32) -> bool {
    let at = h.spot(s, row)
    let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
    count > 0 && decls.is_self(s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from)).kind)
}

// Whether a method has parameters of its own for types, values or functions, or for an `Io`.
fn has_open_params(h: Heads, s: Sources, row: u32) -> bool {
    let at = h.spot(s, row)
    if s.file(at.which).tree.generics(at.part, at.decl).1 > 0 { return true }
    let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
    for p in 0..count {
        let param = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p))
        if param.kind == NodeKind.ComptimeParam || param.kind == NodeKind.ComptimeSelfParam { return true }
        if decls.is_self(param.kind) { continue }
        if s.file(at.which).tree.node(at.part, param.b).kind == NodeKind.FnType || h.is_io(s.file(at.which), at.part, param, row) { return true }
    }
    false
}

// Whether the type of an impl has the parameters of the impl as its arguments, in their order.
fn is_in_order(h: Heads, imp: u32, count: u32) -> bool {
    if h.of(imp).is_empty() { return false }
    let list = h.pool.list(h.pool.item(h.of(imp)[checked 0]))
    for i in 0..list.len() {
        let item = h.pool.item(list[i])
        if item.kind != Kind.Param || item.a != imp || item.b != i.wrapping_to_u32() { return false }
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
