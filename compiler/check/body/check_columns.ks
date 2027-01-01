// Lists of an `@soa` type, which have an array for each field. No element is in a place as a whole, so a method of `List` that lends one
// does not exist for them, and what a closure does with an element is checked as a part of the body around it.
//
// Those are the closures of `sort_by_key`, and of `with_mut` and `with_ref` in `for m in xs.iter_mut()`. What such a one may do with the
// variables outside is the same as for any other.

use base.errors.Code
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.body.check_calls.Callee
use check.body.check_bodies.Checker
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.body.check_loops
use check.body.check_loops.Virtual
use check.body.methods.Counts
use check.body.methods.Written
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// What a `Virtual` is: an element that only lends, one that may change, or what `iter_mut` gives.
pub comptime let READS: u32 = 0
pub comptime let CHANGES: u32 = 1
pub comptime let LENDS: u32 = 2

// The `number` of a `Wrong.Columns`: the place in `TEXTS`.
comptime let INDEX: u32 = 0
comptime let LENDS_ONE: u32 = 1
comptime let LENDS_ALL: u32 = 2
comptime let UNKNOWN: u32 = 3
comptime let ALL_CHANGE: u32 = 4
comptime let SORTS: u32 = 5
comptime let WHOLE: u32 = 6
comptime let IMMUTABLE: u32 = 7
comptime let CLOSURE_COUNT: u32 = 8
// Each of these is that of `with_mut`, and then that of `with_ref`.
comptime let NO_CLOSURE: u32 = 9
comptime let CLOSURE_PARAMS: u32 = 11
comptime let PARAM_TYPE: u32 = 13
pub comptime let RETURNS: u32 = 14
pub comptime let TRIES: u32 = 15
comptime let NO_KEY: u32 = 16
comptime let KEY_PARAMS: u32 = 17
comptime let KEY_TAKES: u32 = 18

// `%n` is the name, `%t` the type and `%u` the other one, and `%k` how many there are.
pub comptime let TEXTS: Array[(Code, Str, Str), 19] = [
    (Code.E0037, "`@soa` `%t` stores each field in a separate array, so `.index()` cannot lend a whole element", "read the fields in place: `ps[i].field`"),
    (Code.E0037, "`@soa` `%t` stores each field in a separate array, so `.%n()` cannot lend a whole element, and `%u` is not `Copy`",
        "compare the index with `.len()` and read the fields in place: `ps[i].field`"),
    (Code.E0037, "`@soa` `%t` stores each field in a separate array, so `.%n()` cannot lend a whole element, and `%u` is not `Copy`",
        "loop over the list itself, which reads only the fields it uses: `for p in ps { ... p.field ... }`"),
    (Code.E0037, "`@soa` `%t` does not support `.%n()` here", "use `push`, `pop`, `set`, `swap`, `truncate` or an index loop over `ps[i].field`"),
    (Code.E0037, "`@soa` `%t` does not support `.%n()` here", "loop over it directly: `for m in ps.iter_mut() { m.with_mut(fn(inout p) { ... }) }`"),
    (Code.E0037, "`@soa` `%t` does not support `.%n()` directly (comparing whole structs would gather all columns on every comparison); use `.sort_by_key(fn(x) => x.field)` to sort by column key and permute each column once", ""),
    (Code.E0037, "`%n` stands for an element of an `@soa` list, which is in no place as a whole: only its `with_mut` and `with_ref` can be used",
        "write `%n.with_mut(fn(inout x) { ... x.field ... })` here"),
    (Code.E0006, "cannot call `iter_mut` on immutable `%n` (declare it with `var`)", ""),
    (Code.E0026, "`%n` expects 1 closure argument, got %k", ""),
    (Code.E0026, "`with_mut` expects a closure `fn(inout x) { ... }`", ""),
    (Code.E0026, "`with_ref` expects a closure `fn(x) { ... }`", ""),
    (Code.E0026, "`with_mut` expects a 1-parameter `inout` closure, e.g. `fn(inout x) { ... }`", ""),
    (Code.E0026, "`with_ref` expects a 1-parameter `let` closure, e.g. `fn(x) { ... }`", ""),
    (Code.E0026, "closure parameter `%n` is an element of type `%t`, found `%u`", ""),
    (Code.E0037, "`return` cannot leave a closure on an element of an `@soa` list", "the closure is a part of the loop: let its last expression say what it returns, with `if` and `match`"),
    (Code.E0037, "`?` cannot leave a closure on an element of an `@soa` list", "the closure is a part of the loop: let its last expression say what it returns, with `if` and `match`"),
    (Code.E0037, "`@soa` `List.sort_by_key` expects a closure `fn(x) => x.field`", ""),
    (Code.E0026, "`sort_by_key` expects a 1-parameter `let` closure, e.g. `fn(x) => x.key`", ""),
    (Code.E0040, "exclusivity violation: `%n` is mutated by this call and also captured by `&` in a closure this call can run", ""),
]

// A closure on an element, while its body is checked.
pub type InPlace {
    // How many loops are around it.
    pub loops: usize,
    // The first local in it.
    first: u32,
    // The locals outside that it may change: the one with the list, and those it captures by `&`.
    changes: List[u32],
}

// Whether lists with columns have the method, which the compiler then makes from the fields.
fn is_made(name: u32) -> bool {
    name == names.LEN || name == names.NEW || (name >= names.IS_EMPTY && name <= names.WITH_CAPACITY)
}

impl Checker {
    pub fn column_error(inout self, number: u32, at: tree.Node, name: u32) -> Fail {
        var e = BodyError.new(Wrong.Columns, at.first, at.last)
        e.number = number
        e.name = name
        self.fail(e)
    }

    fn element_type(self, h: Heads, ty: u32) -> u32 {
        h.pool.list(h.pool.item(ty))[checked 0]
    }

    // Fails if a method that std has for lists does not exist for `ty`, one with columns.
    pub fn check_columns(inout self, inout h: Heads, s: Sources, at: tree.Node, name: u32, ty: u32) -> Result[(), Fail] {
        if is_made(name) { return Ok(()) }
        var e = BodyError.new(Wrong.Columns, at.first, at.last)
        e.name = name
        e.ty = ty
        e.number = UNKNOWN
        if name == names.AS_PTR || name == names.AS_SLICE || name == names.AS_SLICE_MUT || name == names.CHUNKS_MUT || name == names.SPLIT_AT_OFFSETS_MUT {
            e.kind = Wrong.NoColumnView
        } else if name == names.INDEX_METHOD {
            e.number = INDEX
        } else if name == names.ITER || name == names.GET || name == names.FIRST || name == names.LAST {
            e.ty2 = self.element_type(h, ty)
            e.number = if name == names.ITER { LENDS_ALL } else { LENDS_ONE }
            match h.is_copy(s, e.ty2) {
                Answer.Yes => return Ok(()),
                Answer.Unknown => return Err(Fail.Open),
                _ => {}
            }
            e.node = h.copy_fix(s, self.module, e.ty2)?
        } else if name == names.ITER_MUT {
            e.number = ALL_CHANGE
        } else if name >= names.SORT && name <= names.SORT_UNSTABLE_BY {
            e.number = SORTS
        }
        Err(self.fail(e))
    }

    // Whether it is a method that gives parts of a list as slices.
    pub fn lends_parts(self, name: u32) -> bool {
        name == names.CHUNKS_MUT || name == names.SPLIT_AT_OFFSETS_MUT
    }

    // A method that std has for lists, on one with columns, unless it is one that the compiler makes.
    pub fn column_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, made: u32, before: Counts) -> Result[Option[u32], Fail] {
        let node = self.node(f, c.id)
        let ty = self.ty(made)
        if c.name == names.SORT_BY_KEY {
            let done = self.sort_columns(&h, s, f, c, ty, before)?
            if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) }
            return Ok(Some(done))
        }
        self.check_columns(&h, s, node, c.name, ty)?
        let first = if c.name == names.ITER { names.SOA_ITER } else if c.name == names.GET { names.SOA_GET } else if c.name == names.FIRST { names.SOA_FIRST } else if c.name == names.LAST { names.SOA_LAST } else { NONE }
        if first == NONE { return Ok(None) }
        if c.types > 0 { return Err(self.wrong_count(Wrong.MethodTypeArgs, node, c.name, 0, c.types)) }
        // Std has a function for it that copies the elements.
        let row = h.decls.std_own(first)
        let _ = h.ask(s, row)
        let callee = self.method_with(&h, row, self.element_type(h, ty))
        let types = self.waiting.len()
        for i in 0..h.of(row).len() {
            match h.replaced(s, h.of(row)[checked i], callee) {
                Some(of) => self.waiting.push(of),
                None => return Err(Fail.Open),
            }
        }
        let params = (self.waiting.len() - types).wrapping_to_u32() - 2
        if c.count != params { return Err(self.wrong_count(Wrong.MethodCount, node, c.name, params, c.count)) }
        let base = self.waiting.len()
        self.waiting.push(made)
        self.args(&h, s, f, node, Callee(name: c.name, row: row, at: Some(h.spot(s, row)), count: params, only: NONE, types: types.wrapping_to_u32(), skip: 1, closure: NONE), c.from, c.count, NONE)?
        let result = self.waiting[checked types]
        let start = self.end_list(base)
        self.waiting.truncate(types)
        Ok(Some(self.add(Op.Call, callee, start, result, node)))
    }

    // Fails if the list in `place`, which is written as the expression `written`, cannot change.
    pub fn check_columns_change(inout self, h: Heads, f: File, place: u32, written: u32, method: u32) -> Result[(), Fail] {
        let at = self.node(f, written)
        self.check_writable(h, f, place, written, at)?
        let root = self.start_of(place)
        if root.op != Op.Local { return Ok(()) }
        let local = self.body.locals[checked root.a.to_usize()]
        self.check_in_place(place, at)?
        if local.flags & hir.IS_VAR != 0 || self.check_captured(h, place, at)? { return Ok(()) }
        if method == names.ITER_MUT { return Err(self.column_error(IMMUTABLE, at, local.name)) }
        var e = BodyError.new(Wrong.ImmutableReceiver, at.first, at.last)
        e.name = local.name
        e.other = method
        Err(self.fail(e))
    }

    // `xs.sort_by_key(fn(x) => x.key)` reads only the arrays that the key needs, and then puts each array in the new order once.
    fn sort_columns(inout self, inout h: Heads, s: Sources, f: File, c: Written, ty: u32, before: Counts) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if c.count != 1 { return Err(self.wrong_count(Wrong.MethodCount, node, c.name, 1, c.count)) }
        self.back_to(before)
        let place = self.place_of(&h, s, f, c.base)?
        self.check_columns_change(h, f, place, c.base, c.name)?
        let g = self.given(f, f.tree.number(self.part, c.from))
        let (closure, at) = (self.node(f, g.value), self.node(f, g.node))
        if closure.kind != NodeKind.Closure { return Err(self.column_error(NO_KEY, at, c.name)) }
        let captures = f.tree.number(self.part, closure.b + 1)
        if f.tree.number(self.part, closure.b + 2) != 1 || self.node(f, f.tree.number(self.part, closure.b + 3 + captures)).kind == NodeKind.InoutClosureParam {
            return Err(self.column_error(KEY_PARAMS, at, c.name))
        }
        let root = self.start_of(place)
        for i in 0..captures {
            let capture = self.node(f, f.tree.number(self.part, closure.b + 3 + i))
            if capture.kind != NodeKind.InoutCapture || root.op != Op.Local || self.find_local(capture.a).unwrap_or(NONE) != root.a { continue }
            let base = self.node(f, c.base)
            return Err(self.column_error(KEY_TAKES, tree.Node(kind: at.kind, first: base.first, last: at.last, a: 0, b: 0), capture.a))
        }
        let index = self.add_local(names.NO_NAME, check_types.USIZE, 0)
        let base = self.waiting.len()
        let key = self.in_place(&h, s, f, g.value, place, index, READS, NONE)?
        let sort = h.decls.std_own(names.SOA_SORT_KEY_PERM)
        let callee = self.method_with(&h, sort, self.ty(key))
        h.check_args(s, self.place(), c.id, sort, callee)?
        let hold = self.waiting.len()
        self.waiting.push(self.add(Op.HoldElements, place, 0, check_types.UNIT, node))
        let body = self.end_block(hold, key, self.ty(key), node)
        let start = self.push_extra(index)
        self.body.extra.push(body)
        self.body.extra.push(callee)
        let fields = h.of(h.pool.item(self.element_type(h, ty)).row()).len()
        self.body.extra.push(fields.wrapping_to_u32())
        for i in 0..fields {
            let of = h.field(s, self.element_type(h, ty), i)?
            self.body.extra.push(self.method_with(&h, h.decls.std_own(names.SOA_REVERSE_COL), of))
            self.body.extra.push(self.method_with(&h, h.decls.std_own(names.SOA_GATHER_COL), of))
        }
        Ok(self.with_taken(base, self.add(Op.SortColumns, place, start, check_types.UNIT, node), node))
    }

    // `made`, behind the variables that wait from `base` on.
    fn with_taken(inout self, base: usize, made: u32, at: tree.Node) -> u32 {
        if self.waiting.len() == base { made } else { self.end_block(base, made, self.ty(made), at) }
    }

    // The one that a name stands for, if it is one of `virtuals`.
    pub fn virtual_of(self, f: File, id: u32) -> Option[Virtual] {
        let local = self.local_of(f, id)?
        if self.states[checked local.to_usize()] & check_bodies.VIRTUAL == 0 { return None }
        for of in self.virtuals.iter().rev() { if of.local == local { return Some(of) } }
        None
    }

    // Fails for a change of what is written as `id`, if that is a part of an element that is only lent.
    pub fn check_element(inout self, f: File, id: u32, at: tree.Node) -> Result[(), Fail] {
        match self.virtual_of(f, id) {
            Some(of) => if of.kind == READS { Err(self.wrong_name(Wrong.ReadOnlyBinding, at, self.body.locals[checked of.local.to_usize()].name)) } else { Ok(()) },
            None => Ok(()),
        }
    }

    // `m`, which stands for an element, is only there for its two methods.
    pub fn whole_element(inout self, at: tree.Node, name: u32) -> Fail {
        self.column_error(WHOLE, at, name)
    }

    // `m.with_mut(fn(inout x) { .. })` or `m.with_ref(fn(x) => ..)` in a loop over `xs.iter_mut()`.
    pub fn on_element(inout self, inout h: Heads, s: Sources, f: File, c: Written, of: Virtual, want: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let is_ref = if c.name == names.WITH_REF { 1u32 } else { 0u32 }
        if c.count != 1 {
            var e = BodyError.new(Wrong.Columns, node.first, node.last)
            e.number = CLOSURE_COUNT
            e.name = c.name
            e.other = c.count
            return Err(self.fail(e))
        }
        let g = self.given(f, f.tree.number(self.part, c.from))
        let (closure, at) = (self.node(f, g.value), self.node(f, g.node))
        if closure.kind != NodeKind.Closure { return Err(self.column_error(NO_CLOSURE + is_ref, at, c.name)) }
        let param = f.tree.number(self.part, closure.b + 3 + f.tree.number(self.part, closure.b + 1))
        if f.tree.number(self.part, closure.b + 2) != 1 || (self.node(f, param).kind == NodeKind.InoutClosureParam) != (is_ref == 0) {
            return Err(self.column_error(CLOSURE_PARAMS + is_ref, at, c.name))
        }
        let base = self.waiting.len()
        let made = self.in_place(&h, s, f, g.value, of.list, of.index, if is_ref == 0 { CHANGES } else { READS }, want)?
        if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) }
        Ok(self.with_taken(base, made, node))
    }

    // Checks the closure `id`, whose one parameter is the element at `index` of `list`. The variables for what it takes by `move` wait
    // then, and its body is what this gives.
    fn in_place(inout self, inout h: Heads, s: Sources, f: File, id: u32, list: u32, index: u32, kind: u32, want: u32) -> Result[u32, Fail] {
        let closure = self.node(f, id)
        let (written, captures) = (f.tree.number(self.part, closure.b), f.tree.number(self.part, closure.b + 1))
        let param = self.node(f, f.tree.number(self.part, closure.b + 3 + captures))
        let of = self.element_type(h, self.ty(list))
        if param.b != NONE {
            let ty = h.argument(s, f, self.place(), param.b)?
            if ty != of {
                var e = BodyError.new(Wrong.Columns, param.first, param.last)
                e.number = PARAM_TYPE
                e.name = param.a
                e.ty = of
                e.ty2 = ty
                return Err(self.fail(e))
            }
        }
        let result = if written != NONE { h.argument(s, f, self.place(), written)? } else { NONE }
        self.check_variable(param, param.a)?
        let scope = self.scope()
        var around: Option[InPlace] = None
        swap(&around, &self.in_place)
        let r = self.in_place_body(&h, s, f, closure, captures, param, Virtual(local: 0, list: list, index: index, kind: kind), if result != NONE { result } else { want })
        self.leave(scope)
        swap(&around, &self.in_place)
        let made = r?
        if result != NONE && self.ty(made) != result { return Err(self.mismatch(h, f, closure.a, result, made, mistakes.RETURN)) }
        Ok(made)
    }

    fn in_place_body(inout self, inout h: Heads, s: Sources, f: File, closure: tree.Node, captures: u32, param: tree.Node, element: Virtual, want: u32) -> Result[u32, Fail] {
        var of = InPlace(loops: self.loops.len(), first: self.body.locals.len().wrapping_to_u32(), changes: List.new())
        let root = self.start_of(element.list)
        if root.op == Op.Local { of.changes.push(root.a) }
        let first = self.waiting.len()
        for i in 0..captures {
            let capture = self.node(f, f.tree.number(self.part, closure.b + 3 + i))
            for k in 0..i { if self.node(f, f.tree.number(self.part, closure.b + 3 + k)).a == capture.a { return Err(self.wrong_name(Wrong.TwiceCaptured, capture, capture.a)) } }
            let (made, flags) = self.explicit_capture(&h, s, capture, false)?
            if flags & hir.IS_INOUT != 0 { of.changes.push(self.body.node(made).a) } else { self.waiting.push(made) }
        }
        // They get their names behind all of them.
        var number = first
        for i in 0..captures {
            let capture = self.node(f, f.tree.number(self.part, closure.b + 3 + i))
            if capture.kind == NodeKind.InoutCapture { continue }
            let value = self.waiting[checked number]
            let local = self.add_local(capture.a, self.ty(value), hir.IS_VAR)
            self.waiting[checked number] = self.add(Op.Let, local, value, check_types.UNIT, capture)
            number += 1
        }
        self.in_place = Some(of)
        let local = self.add_local(param.a, self.element_type(h, self.ty(element.list)), if element.kind == CHANGES { hir.IS_VAR } else { 0 })
        self.states[checked local.to_usize()] |= check_bodies.BORROWED | check_bodies.VIRTUAL
        self.virtuals.push(Virtual(local: local, list: element.list, index: element.index, kind: element.kind))
        let r = self.expr(&h, s, f, closure.a, want)
        let _ = self.virtuals.pop()
        self.consume(&h, s, r?)
    }

    // Fails for a change of a variable outside that a closure on an element has not captured by `&`.
    pub fn check_in_place(inout self, place: u32, at: tree.Node) -> Result[(), Fail] {
        let root = self.start_of(place)
        if root.op != Op.Local { return Ok(()) }
        let is_right = match self.in_place {
            Some(of) => root.a >= of.first || of.changes.contains(root.a),
            None => true,
        }
        if is_right { Ok(()) } else { Err(self.wrong_name(Wrong.ReadOnlyCapture, at, self.body.locals[checked root.a.to_usize()].name)) }
    }
}
