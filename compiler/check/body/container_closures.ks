// The methods of std that run a closure on what a value holds, where it is: `with_ref`, `with_mut`, `get_mut` and `make_mut`.
//
// Their closure has to be written in the call. Its parameter is a name for something in the `Rc`, `Pool` or view, so `loans.ks` reads
// its body where it runs, and knows that nothing else in it may get there.

use base.ids.NO_ROW
use base.names
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Op
use check.body.check_loops
use check.body.methods.Counts
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// Whether `name` is such a method of the type of std with the `@lang` name `lang`.
pub fn is_one(lang: u32, name: u32) -> bool {
    if lang == names.RC || lang == names.ARC { return name == names.WITH_REF || name == names.GET_MUT || name == names.MAKE_MUT }
    (name == names.WITH_REF || name == names.WITH_MUT) && (lang == names.MUT_ELEM || lang == names.POOL || lang == names.REGION_BOX)
}

impl Checker {
    // `made` is what stands in front of the `.`, of a type with the name `lang`, and was made after `before`.
    pub fn inside(inout self, inout h: Heads, s: Sources, f: File, c: Written, lang: u32, made: u32, before: Counts, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let changes = c.name != names.WITH_REF
        let is_pool = lang == names.POOL
        let count = if is_pool { 2u32 } else { 1u32 }
        var e = BodyError.new(Wrong.InsideCount, node.first, node.last)
        e.name = c.name
        e.other = lang
        e.number = c.count
        if c.count != count { return Err(self.fail(e)) }
        let g = self.given(f, f.tree.number(self.part, c.from + count - 1))
        let (closure, at) = (self.node(f, g.value), self.node(f, g.node))
        e.kind = Wrong.NoClosureInside
        e.first = at.first
        e.last = at.last
        if closure.kind != NodeKind.Closure || f.tree.number(self.part, closure.b + 2) != 1 { return Err(self.fail(e)) }
        let param = self.node(f, f.tree.number(self.part, closure.b + 3 + f.tree.number(self.part, closure.b + 1)))
        if (param.kind == NodeKind.InoutClosureParam) != changes { return Err(self.fail(e)) }

        let base = self.node(f, c.base)
        let ty = self.ty(made)
        var on = made
        if changes && lang == names.MUT_ELEM {
            // It is a view, which writes through any variable that holds it.
            if self.is_place(made) { self.check_writable(h, f, made, c.base, base)? }
        } else if changes {
            let receiver = self.receiver(&h, s, f, c, NodeKind.InoutSelfParam, made, before)?
            on = self.body.node(receiver).a
        } else if lang == names.REGION_BOX && !(self.is_place(made) && self.is_storage(made)) {
            self.back_to(before)
            on = self.place_of(&h, s, f, c.base)?
        }
        let inner = h.pool.list(h.pool.item(ty))[checked 0]
        if is_pool {
            let handle = h.with_types(s, self.place(), c.id, h.decls.std_item(names.HANDLE), [inner][..])?
            let first = self.given(f, f.tree.number(self.part, c.from))
            let value = self.expr(&h, s, f, first.value, handle)?
            if self.ty(value) != handle { return Err(self.wrong_argument(h, f, first, handle, value)) }
            let slot = self.hidden_method(&h, ty, inner, names.SLOT_ADDR)?
            let waits = self.waiting.len()
            self.waiting.push(on)
            self.waiting.push(value)
            let start = self.end_list(waits)
            on = self.add(Op.Call, slot, start, h.pool.of_type(Kind.Ptr, inner), node)
        }
        // What it returns is inside of an `Option`.
        let is_option = is_pool || c.name == names.GET_MUT
        let result = if is_option { NONE } else { want }
        h.pool.start()
        h.pool.push(if result == NONE { inner } else { result })
        h.pool.push(inner)
        let sig = h.pool.end(Kind.FnType, 0)
        let made_closure = self.closure_for(&h, s, f, g.value, sig, result != NONE, false)?
        let ret = self.ty(self.body.node(made_closure).a)
        let out = if is_option { h.with_types(s, self.place(), c.id, self.std.option, [ret][..])? } else { ret }
        var method = NONE
        if c.name == names.GET_MUT { method = self.hidden_method(&h, ty, inner, names.IS_UNIQUE)? }
        if c.name == names.MAKE_MUT {
            if !bounds.implements(&h, s, h.decls.std_item(names.CLONE), inner)? {
                var no = BodyError.new(Wrong.NoCopyInside, node.first, node.last)
                no.other = lang
                no.ty = inner
                return Err(self.fail(no))
            }
            method = self.hidden_method(&h, ty, inner, names.MAKE_UNIQUE)?
        }
        let start = self.push_extra(made_closure)
        self.body.extra.push(c.name)
        self.body.extra.push(method)
        Ok(self.add(Op.Inside, on, start, out, node))
    }

    // A method of the type `ty` of std that only the compiler calls.
    fn hidden_method(self, inout h: Heads, ty: u32, inner: u32, name: u32) -> Result[u32, Fail] {
        let row = check_loops.std_method(h, h.pool.item(ty).a, name)
        if row == NO_ROW { return Err(Fail.Open) }
        h.pool.start()
        h.pool.push(inner)
        Ok(h.pool.end_row(Kind.FnItem, row))
    }
}
