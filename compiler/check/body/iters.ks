// The methods that every iterator has: `map`, `filter`, .. `collect`. Those that give another iterator make a `type` of std, and the
// others call a function of std. No trait declares them, because the type of what they get says more than a bound can.

use base.names
use check.ty.bounds
use check.body.check_bodies.Checker
use check.body.check_closures
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Op
use check.decl.lookup
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The types that `sum` can add.
comptime let SUMS: Array[u32, 6] = [check_types.I32, check_types.I64, check_types.U64, check_types.USIZE, check_types.F32, check_types.F64]

impl Checker {
    // What `next` of an iterator returns, and what is in that.
    pub fn next_of(self, inout h: Heads, s: Sources, ty: u32) -> Result[(u32, u32), Fail] {
        let of = h.decls.std_item(names.ITER_TRAIT)
        var all = List[u32].new()
        match self.of_trait(&h, s, of, ty, names.NEXT)? {
            Some(method) => lookup.push_types(&h, s, method, ty, &all)?,
            None => return Err(Fail.Open),
        }
        let option = h.pool.item(all[checked 0])
        if option.kind != Kind.Declared || option.row() != self.std.option { return Err(Fail.Open) }
        Ok((all[checked 0], h.pool.list(option)[checked 0]))
    }

    // `value.name(..)` for an iterator.
    pub fn iter_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, value: u32, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let ty = self.ty(value)
        let item = self.next_of(&h, s, ty)?.1
        let base = self.waiting.len()
        self.waiting.push(self.consume(&h, s, value)?)
        let count = if c.name == names.FOLD { 2u32 } else if takes_nothing(c.name) { 0u32 } else { 1u32 }
        if c.count != count { return Err(self.wrong_count(Wrong.IterCount, node, c.name, count, c.count)) }
        let is_least = c.name == names.MIN || c.name == names.MAX
        if (c.name < names.FOLD && !is_least) || (c.name >= names.FILTER_MAP && c.name <= names.STEP_BY) { return self.adapter(&h, s, f, c, ty, item, base) }
        if c.name == names.COLLECT { return self.collect(&h, s, f, c, ty, item, want, base) }
        if c.name == names.COUNT { return self.iter_fn(&h, s, c.id, names.ITER_COUNT, [ty][..], base, node) }
        if c.name == names.SUM {
            for (i, of) in SUMS[..].iter().enumerate() { if of == item { return self.iter_fn(&h, s, c.id, names.ITER_SUM + i.wrapping_to_u32(), [ty][..], base, node) } }
            if h.has_param(item) && h.pool.item(item).kind != Kind.Param { return Err(Fail.Open) }
            return Err(self.wrong_type(Wrong.NoSum, node, item))
        }
        if is_least { return self.iter_fn(&h, s, c.id, if c.name == names.MIN { names.ITER_MIN } else { names.ITER_MAX }, [ty][..], base, node) }
        if c.name != names.FOLD {
            let made = self.iter_callable(&h, s, f, f.tree.number(self.part, c.from), [check_types.BOOL, item][..])?
            self.waiting.push(made)
            return self.iter_fn(&h, s, c.id, if c.name == names.POSITION { names.ITER_POSITION } else { names.ITER_ANY + c.name - names.ANY }, [ty, self.ty(made)][..], base, node)
        }
        let init = self.expr(&h, s, f, self.given(f, f.tree.number(self.part, c.from)).value, want)?
        self.waiting.push(self.consume(&h, s, init)?)
        let of = self.ty(init)
        let made = self.iter_callable(&h, s, f, f.tree.number(self.part, c.from + 1), [of, of, item][..])?
        self.waiting.push(made)
        self.iter_fn(&h, s, c.id, names.ITER_FOLD, [ty, of, self.ty(made)][..], base, node)
    }

    // Those that give another iterator. The first field waits.
    fn adapter(inout self, inout h: Heads, s: Sources, f: File, c: Written, ty: u32, item: u32, base: usize) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let row = h.decls.std_item(if c.name >= names.FILTER_MAP { c.name - names.FILTER_MAP + names.FILTER_MAP_ADAPTER } else { c.name - names.FIRST_OF_ITER + names.MAP_ADAPTER })
        var args = List[u32].new()
        args.push(ty)
        if c.name == names.ENUMERATE {
            self.waiting.push(self.zero(&h, node))
        } else {
            let arg = f.tree.number(self.part, c.from)
            let at = self.node(f, arg)
            if c.name == names.TAKE || c.name == names.SKIP || c.name == names.STEP_BY {
                let made = self.expr(&h, s, f, self.given(f, arg).value, check_types.USIZE)?
                if self.ty(made) != check_types.USIZE {
                    var e = BodyError.new(Wrong.IterNumber, at.first, at.last)
                    e.name = c.name
                    e.ty = self.ty(made)
                    return Err(self.fail(e))
                }
                self.waiting.push(made)
                if c.name == names.STEP_BY { self.waiting.push(self.zero(&h, node)) }
            } else if c.name == names.ZIP || c.name == names.CHAIN {
                let made = self.expr(&h, s, f, self.given(f, arg).value, NONE)?
                let other = self.ty(made)
                self.waiting.push(self.consume(&h, s, made)?)
                if !bounds.implements(&h, s, h.decls.std_item(names.ITER_TRAIT), other)? {
                    var e = BodyError.new(Wrong.NoOtherIter, at.first, at.last)
                    e.name = c.name
                    e.ty = other
                    return Err(self.fail(e))
                }
                args.push(other)
                if c.name == names.CHAIN {
                    let found = self.next_of(&h, s, other)?.1
                    if found != item {
                        var e = BodyError.new(Wrong.ChainItem, at.first, at.last)
                        e.ty = item
                        e.ty2 = found
                        return Err(self.fail(e))
                    }
                    self.waiting.push(self.add(Op.Bool, 0, 0, check_types.BOOL, node))
                }
            } else {
                let made = self.iter_callable(&h, s, f, arg, [if c.name == names.FILTER || c.name == names.TAKE_WHILE { check_types.BOOL } else { NONE }, item][..])?
                self.waiting.push(made)
                args.push(self.ty(made))
                if c.name == names.MAP_METHOD {
                    let sig = h.sig_of(s, self.ty(made))
                    if sig == NONE { return Err(Fail.Open) }
                    args.push(h.pool.list(h.pool.item(sig))[checked 0])
                }
                if c.name == names.FILTER_MAP {
                    let sig = h.sig_of(s, self.ty(made))
                    if sig == NONE { return Err(Fail.Open) }
                    let result = h.pool.list(h.pool.item(sig))[checked 0]
                    let of = h.pool.item(result)
                    if of.kind != Kind.Declared || of.row() != self.std.option { return Err(self.wrong_type(Wrong.NoOption, at, result)) }
                    args.push(h.pool.list(of)[checked 0])
                }
                if c.name == names.TAKE_WHILE { self.waiting.push(self.add(Op.Bool, 0, 0, check_types.BOOL, node)) }
            }
        }
        let made = h.with_types(s, self.place(), c.id, row, args[..])?
        let fields = self.end_list(base)
        Ok(self.add(Op.Make, fields, 0, made, node))
    }

    // The call of a function of std with these type arguments and what waits from `base` on.
    fn iter_fn(inout self, inout h: Heads, s: Sources, id: u32, name: u32, args: Slice[u32], base: usize, node: tree.Node) -> Result[u32, Fail] {
        let row = h.decls.std_own(name)
        h.pool.start()
        for arg in args { h.pool.push(arg) }
        let callee = h.pool.end_row(Kind.FnItem, row)
        h.check_args(s, self.place(), id, row, callee)?
        let _ = h.ask(s, row)
        let of = h.of(row)[checked 0]
        let result = match h.replaced(s, of, callee) {
            Some(ty) => ty,
            None => return Err(Fail.Open),
        }
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, result, node))
    }

    // The function that a method gets as the argument `id`: `sig` is its result, or `NONE` if any will do, and its parameters.
    fn iter_callable(inout self, inout h: Heads, s: Sources, f: File, id: u32, sig: Slice[u32]) -> Result[u32, Fail] {
        let (at, value) = (self.node(f, id), self.given(f, id).value)
        let node = self.node(f, value)
        // A parameter borrows anyway, so an element that stays where it is is passed as what it is.
        var types_of = List[u32].new()
        var lends = false
        for (i, ty) in sig.iter().enumerate() {
            if ty == NONE { types_of.push(check_types.UNIT) } else if i > 0 && check_types.is_place(h.pool.item(ty).kind) { types_of.push(h.pool.item(ty).a) } else { types_of.push(ty) }
            if i > 0 && lent_part(h, types_of[checked i]) != NONE { lends = true }
        }
        let has_result = sig[checked 0] != NONE
        if node.kind != NodeKind.Closure {
            let made = self.expr(&h, s, f, value, NONE)?
            let taken = self.consume(&h, s, made)?
            if !has_result {
                let of = h.sig_of(s, self.ty(made))
                if of != NONE { types_of[checked 0] = h.pool.list(h.pool.item(of))[checked 0] }
            }
            let wanted = fn_type(&h, types_of)
            match self.check_callable(&h, s, made, wanted, at) {
                Ok(_) => return Ok(taken),
                Err(fail) => {
                    match self.pending {
                        Some(e) => {
                            var with_hint = e
                            if lends { with_hint.other = 1 }
                            self.pending = Some(with_hint)
                        }
                        None => {}
                    }
                    return Err(fail)
                }
            }
        }
        let (from, params) = (node.b + 3 + f.tree.number(self.part, node.b + 1), f.tree.number(self.part, node.b + 2))
        for i in 0..params { if self.node(f, f.tree.number(self.part, from + i)).kind == NodeKind.InoutClosureParam { return Err(self.wrong(Wrong.IterInout, at)) } }
        let count = types_of.len().wrapping_to_u32() - 1
        if params != count { return Err(self.wrong_count(Wrong.IterParams, at, names.NO_NAME, params, count)) }
        for i in 0..params {
            let param = self.node(f, f.tree.number(self.part, from + i))
            if param.b == NONE { continue }
            let found = h.argument(s, f, self.place(), param.b)?
            let wanted = check_closures.written_type(&h, types_of[checked i.to_usize() + 1])
            if found != wanted {
                var e = BodyError.new(Wrong.IterParamType, param.first, param.last)
                e.name = param.a
                e.ty = wanted
                e.ty2 = found
                return Err(self.fail(e))
            }
        }
        let wanted = fn_type(&h, types_of)
        let made = self.closure_for(&h, s, f, value, wanted, has_result, false)?
        if has_result { self.check_callable(&h, s, made, wanted, at)? }
        Ok(made)
    }

    // `.collect()` into the type that is written or needed.
    fn collect(inout self, inout h: Heads, s: Sources, f: File, c: Written, ty: u32, item: u32, want: u32, base: usize) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.types > 1 { return Err(self.wrong(Wrong.CollectArgs, node)) }
        let target = if c.types == 1 { h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from))? } else { want }
        if target == NONE { return Err(self.wrong(Wrong.CollectUnknown, node)) }
        let part = lent_part(h, item)
        if part != NONE { return Err(self.wrong_type(Wrong.CollectLent, node, part)) }
        let to = h.pool.item(target)
        if to.kind != Kind.Declared || h.decls.rows[checked to.row()].kind != NodeKind.Type { return Err(self.wrong(Wrong.CollectNoList, node)) }
        let (is_list, is_set, is_map) = (to.row() == self.std.list, to.row() == h.decls.std_item(names.SET), to.row() == h.decls.std_item(names.MAP))
        if !is_list && !is_set && !is_map && to.row() != self.std.string { return Err(self.wrong_name(Wrong.CollectOther, node, h.decls.rows[checked to.row()].name)) }
        var args = List[u32].new()
        args.push(ty)
        for i in 0..h.pool.list(to).len() { args.push(h.pool.list(to)[checked i]) }
        // Else the error is one in the function of std.
        var fits = true
        if is_list || is_set { fits = args[checked 1] == item }
        if is_map {
            let of = h.pool.item(item)
            fits = of.kind == Kind.Tuple && h.pool.list(of) == args[checked 1..]
        }
        if to.row() == self.std.string { fits = item == check_types.CHAR }
        if !fits { return Err(Fail.Open) }
        self.iter_fn(&h, s, c.id, names.ITER_COLLECT + (if is_list { 0u32 } else if is_set { 1u32 } else if is_map { 2u32 } else { 3u32 }), args[..], base, node)
    }
}

fn takes_nothing(name: u32) -> bool {
    name == names.ENUMERATE || name == names.SUM || name == names.MIN || name == names.MAX || name == names.COUNT || name == names.COLLECT
}

fn fn_type(inout h: Heads, types_of: List[u32]) -> u32 {
    h.pool.start()
    for ty in types_of { h.pool.push(ty) }
    h.pool.end(Kind.FnType, 0)
}

// The type of a part that stays in its container, or `NONE`.
fn lent_part(h: Heads, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    if check_types.is_place(h.pool.item(ty).kind) { return item.a }
    if item.kind != Kind.Tuple { return NONE }
    for part in h.pool.list(item) {
        let found = lent_part(h, part)
        if found != NONE { return found }
    }
    NONE
}
