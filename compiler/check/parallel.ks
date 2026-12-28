// `par for` and `task_group g { .. }`.
//
// Several threads run the body of a `par for`, so it is a function of its own, a kernel: see `Body.kernels`. What it uses from outside are
// its parameters. It is checked where it stands, with all that a function is checked for, and then for races. All iterations may run at
// the same time: a write must reach an element that only its own iteration has, and all else that can reach the same storage must be of
// that element too. See `iter_index.ks` for the indexes that say so. What the body never writes is only shared.

use base.names
use check
use check.abilities.Answer
use check.access
use check.access.Accesses
use check.access.Step
use check.bounds
use check.calls.Given
use check.calls.Mark
use check.Checker
use check.columns
use check.columns.InPlace
use check.decls.STD
use check.exprs
use check.heads
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.hir
use check.hir.Body
use check.hir.Op
use check.iter_index
use check.iter_index.IterIndex
use check.loans.Logged
use check.loops
use check.loops.Virtual
use check.lookup
use check.lookup.Found
use check.matches.OpenMatch
use check.mistakes
use check.mistakes.BodyError
use check.mistakes.Wrong
use check.regions.Opened
use check.types
use check.types.Kind
use check.views
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// Strides up to this one need no check: `i * stride` could only wrap after more iterations than can run.
comptime let MAX_UNCHECKED: u128 = 65536

// What the loop goes over.
@derive(Copy)
type Domain {
    kind: u32,
    start: u32,
    end: u32,
    // A place of the local with the list, and the length of a part or the slice between whose numbers the parts are.
    list: u32,
    size: u32,
    // The variable that is written there.
    name: u32,
    // The type of an element.
    of: u32,
}

@derive(Copy)
type Reduced {
    init: u32,
    operator: u32,
    function: u32,
    ty: u32,
}

// The body around a kernel, and what belongs to that.
type Around {
    body: Body,
    ends: List[bool],
    states: List[u32],
    virtuals: List[Virtual],
    matches: List[OpenMatch],
    outer: List[(u32, u32)],
    opened: List[Opened],
    loops: List[bool],
    scope: usize,
    flags: u32,
    skips_branch: bool,
    is_frozen: bool,
    makes_io: bool,
    runs_once: bool,
    first_inner: u32,
    whole: Option[(u32, u32)],
    in_place: Option[InPlace],
}

fn has_deref(steps: Slice[access.Path]) -> bool {
    steps.iter().any(fn(s) => s.step == Step.Deref)
}

fn steps_of(a: Accesses, place: u32) -> List[access.Path] {
    var steps = List[access.Path].new()
    var at = a.path(place)
    while at.depth > 0 {
        steps.push(at.copy())
        at = a.path(at.up)
    }
    steps.reverse()
    steps
}

fn is_element(step: Step) -> bool {
    step == Step.Any || step == Step.Own || step == Step.Current || step == Step.NotCurrent
}

fn may_be_same(x: access.Path, y: access.Path) -> bool {
    if is_element(x.step) && is_element(y.step) {
        let is_other = (x.step == Step.Current && y.step == Step.NotCurrent) || (x.step == Step.NotCurrent && y.step == Step.Current)
        return !is_other || x.number != y.number
    }
    x.step == y.step && x.number == y.number
}

fn is_only_deref(steps: Slice[access.Path]) -> bool {
    steps.len() == 1 && has_deref(steps)
}

// Whether two iterations can reach the same storage, one in each of the ways.
fn may_race(a: Accesses, x: u32, y: u32) -> bool {
    let (p, q) = (steps_of(a, x), steps_of(a, y))
    let common = if p.len() < q.len() { p.len() } else { q.len() }
    for i in 0..common {
        let (m, n) = (p[checked i], q[checked i])
        if m.step == Step.Own && n.step == Step.Own && m.number == n.number { return false }
        if may_be_same(m, n) { continue }
        // A view at the end stands for all that the views in the value point at.
        return (is_only_deref(p[checked i..]) && has_deref(q[checked i..])) || (is_only_deref(q[checked i..]) && has_deref(p[checked i..]))
    }
    // To read the variable that holds a view does not touch what that points at.
    !has_deref(p[checked common..]) && !has_deref(q[checked common..])
}

fn own_stride(a: Accesses, place: u32) -> u32 {
    for step in steps_of(a, place).into_iter() { if step.step == Step.Own { return step.number } }
    NONE
}

impl Checker {
    pub fn par_for(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let base = self.waiting.len()
        let (index_name, name) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        let d = self.domain(&h, s, f, node, index_name, name)?
        let written = f.tree.number(self.part, node.b + 4)
        var grain = NONE
        if written != NONE {
            grain = self.owned(&h, s, f, written, types.I64, mistakes.TYPE)?
            if self.ty(grain) != types.I64 && self.ty(grain) != types.USIZE { return Err(self.wrong(Wrong.ParGrain, self.node(f, written))) }
        }
        // What it uses from outside, by name.
        var (free, bound) = (List[u32].new(), List[u32].new())
        bound.push(index_name)
        bound.push(name)
        self.free_names(f, node.a, &bound, &free)
        free.sort_by_key(fn(id) => h.tables.names.name(id).to_string())
        var captures = List[u32].new()
        for id in free { captures.push(self.captured(h, node, id, d, name)?) }
        if d.kind == hir.ELEMENTS && self.op(d.list) != Op.Local { return Err(self.wrong(Wrong.ParBind, node)) }
        var list = NONE
        if d.kind == hir.ELEMENTS { for (i, id) in free.iter().enumerate() { if id == d.name { list = i.wrapping_to_u32() } } }
        // Where it is written as what the loop goes over.
        if list != NONE { captures[checked list.to_usize()] = d.list }
        if d.list != NONE && list == NONE {
            list = captures.len().wrapping_to_u32()
            captures.push(d.list)
        }
        if d.size != NONE { captures.push(d.size) }
        let reduced = self.reduced(&h, s, f, f.tree.number(self.part, node.b + 5), want)?
        var kernel = Body.new(self.body.row)
        let strides = self.kernel(&h, s, f, node, d, free[..], captures[..], list, reduced.ty, &kernel)?
        for (i, id) in captures.iter().enumerate() {
            if i < free.len() { self.check_shared(&h, s, node, id, kernel.locals[checked i])? }
        }
        let at = self.push_extra(d.kind)
        for number in [d.start, d.end, grain, reduced.init, reduced.operator, reduced.function, list, captures.len().wrapping_to_u32()][..] { self.body.extra.push(number) }
        for id in captures { self.body.extra.push(id) }
        self.body.extra.push(strides.len().wrapping_to_u32())
        for id in strides { self.body.extra.push(id) }
        self.body.kernels.push(move kernel)
        let ty = if reduced.ty == NONE { types.UNIT } else { reduced.ty }
        let made = self.add(Op.ParFor, self.body.kernels.len().wrapping_to_u32() - 1, at, ty, node)
        if self.waiting.len() == base { Ok(made) } else { Ok(self.end_block(base, made, ty, node)) }
    }

    // A local without a name for a value that waits in front of the loop. Returns its place.
    fn kept_first(inout self, value: u32, at: tree.Node) -> u32 {
        let ty = self.ty(value)
        let local = self.add_local(names.NO_NAME, ty, 0)
        self.waiting.push(self.add(Op.Let, local, value, types.UNIT, at))
        self.add(Op.Local, local, 0, ty, at)
    }

    // ---- what it goes over ----

    fn domain(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, index_name: u32, name: u32) -> Result[Domain, Fail] {
        let (first, last) = (f.tree.number(self.part, node.b + 2), f.tree.number(self.part, node.b + 3))
        var d = Domain(kind: hir.RANGE, start: NONE, end: NONE, list: NONE, size: NONE, name: names.NO_NAME, of: NONE)
        if last != NONE {
            if index_name != names.NO_NAME { return Err(self.wrong(Wrong.ParPair, node)) }
            // The nodes of the body are behind those of the head.
            var from = last
            for i in 4..6u32 { if f.tree.number(self.part, node.b + i) != NONE { from = f.tree.number(self.part, node.b + i) } }
            let (start, end) = self.range_bounds(&h, s, f, name, first, last, from + 1, node.a)?
            if (self.ty(start) != types.I64 && self.ty(start) != types.USIZE) || self.ty(start) != self.ty(end) { return Err(self.wrong(Wrong.ParBounds, node)) }
            d.start = start
            d.end = end
            return Ok(d)
        }
        let at = self.node(f, first)
        if at.kind == NodeKind.MethodCall && f.tree.number(self.part, at.b + 1) == 0 {
            let method = f.tree.number(self.part, at.b)
            if (method == names.CHUNKS_MUT || method == names.SPLIT_AT_OFFSETS_MUT) && !self.has_own_method(&h, s, f, at.a, method)? { return self.parts_of(&h, s, f, at, method) }
        }
        d.kind = hir.ELEMENTS
        var list = self.expr(&h, s, f, first, NONE)?
        let item = h.pool.item(self.ty(list))
        let is_view = item.kind == Kind.Slice || item.kind == Kind.SliceMut
        if at.kind == NodeKind.Name && self.op(list) == Op.Local { d.name = at.a } else if is_view {
            // Its length and its elements are of one value.
            list = self.consume(&h, s, list)?
            list = self.kept_first(list, at)
        }
        d.of = if is_view || item.kind == Kind.Array { item.a } else if item.kind == Kind.Declared && item.a == self.std.list { h.pool.list(item)[checked 0] } else { NONE }
        if d.of == NONE { return Err(self.wrong_type(Wrong.ParOver, at, self.ty(list))) }
        if !bounds.implements(&h, s, h.decls.std_item(names.SYNC), d.of)? { return Err(self.wrong_type(Wrong.ParElement, at, d.of)) }
        d.list = list
        Ok(d)
    }

    fn has_own_method(inout self, inout h: Heads, s: Sources, f: File, id: u32, name: u32) -> Result[bool, Fail] {
        let ty = self.type_of(&h, s, f, id)?
        if ty == types.ERROR { return Ok(false) }
        match lookup.find(h, s, self.module, ty, name)? {
            Found.One(method) => Ok(h.decls.module(h.decls.rows[checked method.row.to_usize()]) != STD),
            _ => Ok(false),
        }
    }

    // `xs.chunks_mut(n)` and `xs.split_at_offsets_mut(offsets)`
    fn parts_of(inout self, inout h: Heads, s: Sources, f: File, at: tree.Node, method: u32) -> Result[Domain, Fail] {
        let count = f.tree.number(self.part, at.b + 2)
        if count != 1 { return Err(self.wrong_count(Wrong.ParPartsCount, at, method, 1, count)) }
        let given = self.given(f, f.tree.number(self.part, at.b + 3))
        let arg = self.node(f, given.node)
        if given.name != names.NO_NAME { return Err(Fail.Open) }
        if given.mark != Mark.Nothing { return Err(self.wrong_name(Wrong.ParPartsMark, arg, method)) }
        let base = self.node(f, at.a)
        if base.kind != NodeKind.Name { return Err(self.wrong_name(Wrong.ParPartsOf, base, method)) }
        let local = match self.use_local(base.a) {
            Some(local) => local,
            None => return Err(self.wrong_name(Wrong.Undefined, base, base.a)),
        }
        let list = self.local_of_loop(h, local, base)?
        if self.body.locals[checked local.to_usize()].flags & hir.IS_VAR == 0 { return Err(self.wrong_name(Wrong.ParPartsFixed, base, base.a)) }
        let item = h.pool.item(self.ty(list))
        let of = if item.kind == Kind.SliceMut || item.kind == Kind.Array { item.a } else if item.kind == Kind.Declared && item.a == self.std.list { h.pool.list(item)[checked 0] } else { NONE }
        if of == NONE {
            var e = BodyError.new(Wrong.ParPartsType, base.first, base.last)
            e.name = method
            e.ty = self.ty(list)
            return Err(self.fail(e))
        }
        if !bounds.implements(&h, s, h.decls.std_item(names.SENDABLE), of)? { return Err(self.wrong_type(Wrong.ParPartsSend, base, of)) }
        let whole = if item.kind == Kind.SliceMut { list } else { self.all_of(list, h.pool.of_type(Kind.SliceMut, of), base) }
        let kept = self.kept_first(whole, base)
        let is_even = method == names.CHUNKS_MUT
        var size = self.expr(&h, s, f, given.value, if is_even { types.USIZE } else { NONE })?
        let ty = self.ty(size)
        if is_even {
            if ty != types.USIZE { return Err(self.wrong_type(Wrong.ParChunkSize, arg, ty)) }
        } else {
            let offsets = h.pool.item(ty)
            let is_of = offsets.a == types.USIZE && (offsets.kind == Kind.Slice || offsets.kind == Kind.SliceMut || offsets.kind == Kind.Array)
            let is_list = offsets.kind == Kind.Declared && offsets.a == self.std.list && h.pool.list(offsets)[checked 0] == types.USIZE
            if !is_of && !is_list { return Err(self.wrong_type(Wrong.ParOffsets, arg, ty)) }
            if offsets.kind == Kind.Array && self.op(size) != Op.Local { return Err(self.wrong(Wrong.ParOffsetsBind, arg)) }
            // As a slice, so that the check of loans sees what the loop reads.
            if offsets.kind != Kind.Slice { size = self.all_of(size, h.pool.of_type(Kind.Slice, types.USIZE), arg) }
        }
        size = self.consume(&h, s, size)?
        let kept_size = self.kept_first(size, arg)
        Ok(Domain(kind: if is_even { hir.CHUNKS } else { hir.OFFSETS }, start: NONE, end: NONE, list: kept, size: kept_size, name: base.a, of: of))
    }

    // `list[..]`
    fn all_of(inout self, list: u32, ty: u32, at: tree.Node) -> u32 {
        let start = self.push_extra(NONE)
        self.body.extra.push(NONE)
        self.add(Op.Slice, list, start, ty, at)
    }

    // The place of a local that the loop uses, or an error if there is none.
    fn local_of_loop(inout self, h: Heads, local: u32, at: tree.Node) -> Result[u32, Fail] {
        let state = self.states[checked local.to_usize()]
        if state & check.BROKEN != 0 { return Err(Fail.Reported) }
        let of = self.body.locals[checked local.to_usize()]
        if state & check.VIRTUAL != 0 { return Err(self.wrong_name(Wrong.CapturesElement, at, of.name)) }
        Ok(self.add(Op.Local, local, 0, of.ty, at))
    }

    fn captured(inout self, h: Heads, node: tree.Node, name: u32, d: Domain, variable: u32) -> Result[u32, Fail] {
        let local = match self.use_local(name) {
            Some(local) => local,
            None => return Err(Fail.Open),
        }
        let place = self.local_of_loop(h, local, node)?
        if (d.kind == hir.CHUNKS || d.kind == hir.OFFSETS) && d.name == name { return Err(self.wrong_names(Wrong.ParPartsUsed, node, name, variable)) }
        Ok(place)
    }

    // ---- what it reduces ----

    fn reduced(inout self, inout h: Heads, s: Sources, f: File, id: u32, want: u32) -> Result[Reduced, Fail] {
        if id == NONE { return Ok(Reduced(init: NONE, operator: 0, function: NONE, ty: NONE)) }
        let node = self.node(f, id)
        let made = self.expr(&h, s, f, node.a, want)?
        let ty = self.ty(made)
        if !bounds.implements(&h, s, h.decls.std_item(names.SENDABLE), ty)? { return Err(self.wrong_type(Wrong.ParReduceSend, node, ty)) }
        // The parts of the result are copied from one thread to another.
        match h.is_copy(s, ty) {
            Answer.Yes => {}
            Answer.Unknown => return Err(Fail.Open),
            _ => {
                var e = BodyError.new(Wrong.ParReduceCopy, node.first, node.last)
                e.ty = ty
                e.number = h.copy_fix(s, self.module, ty)?
                return Err(self.fail(e))
            }
        }
        let init = self.consume(&h, s, made)?
        if node.b < 4 {
            if !exprs.is_number(ty) { return Err(self.wrong_type(Wrong.ParNumeric, node, ty)) }
            return Ok(Reduced(init: init, operator: node.b, function: NONE, ty: ty))
        }
        h.pool.start()
        for _ in 0..3 { h.pool.push(ty) }
        let sig = h.pool.end(Kind.FnType, 0)
        let function = self.expr(&h, s, f, node.b - 4, sig)?
        let (at, item) = (self.node(f, node.b - 4), h.pool.item(self.ty(function)))
        if item.kind == Kind.Closure {
            let of = h.sig_of(s, self.ty(function))
            if of == NONE { return Err(Fail.Open) }
            if of != sig { return Err(self.wrong_type(Wrong.ParOperator, at, ty)) }
            if !self.body.list(self.body.node(function).b + 2).is_empty() { return Err(self.wrong(Wrong.ParOperatorTakes, at)) }
        } else if item.kind == Kind.FnItem {
            if h.sig_of(s, self.ty(function)) != sig { return Err(self.wrong_type(Wrong.ParOperator, at, ty)) }
        } else { return Err(self.wrong(Wrong.ParOperatorKind, at)) }
        Ok(Reduced(init: init, operator: 4, function: function, ty: ty))
    }

    // ---- the body ----

    fn switch(inout self, inout a: Around) {
        swap(&self.body, &a.body)
        swap(&self.ends, &a.ends)
        swap(&self.states, &a.states)
        swap(&self.virtuals, &a.virtuals)
        swap(&self.matches, &a.matches)
        swap(&self.outer, &a.outer)
        swap(&self.opened, &a.opened)
        swap(&self.loops, &a.loops)
        swap(&self.in_place, &a.in_place)
    }

    // Checks the body, puts it in `out`, and returns the strides whose products may wrap.
    fn kernel(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, d: Domain, free: Slice[u32], captures: Slice[u32], list: u32, result: u32, inout out: Body) -> Result[List[u32], Fail] {
        var params = List[hir.Local].new()
        for (i, id) in captures.iter().enumerate() {
            let ty = self.ty(id)
            let is_var = i < free.len() && self.body.locals[checked self.body.node(id).a.to_usize()].flags & hir.IS_VAR != 0
            let flags = if !is_var { 0u32 } else if views.is_aggregate(h.pool.item(ty).kind) { hir.IS_VAR | hir.IS_INOUT } else { hir.IS_VAR }
            params.push(hir.Local(name: if i < free.len() { free[i] } else { names.NO_NAME }, ty: ty, flags: flags))
        }
        let counted = if d.kind == hir.RANGE { self.ty(d.start) } else { types.USIZE }
        var around = Around(
            body: Body.new(self.body.row), ends: List.new(), states: List.new(), virtuals: List.new(), matches: List.new(), outer: List.new(), opened: List.new(),
            loops: List.new(), scope: self.scope(), flags: self.flags, skips_branch: self.skips_branch, is_frozen: self.is_frozen, makes_io: self.makes_io,
            runs_once: self.runs_once, first_inner: self.first_inner, whole: self.whole, in_place: None,
        )
        self.switch(&around)
        self.flags = (self.flags & (check.IN_UNSAFE | check.IN_RELAXED | check.IN_PEEK | check.IN_EARLY)) | check.IN_PAR
        self.skips_branch = false
        self.is_frozen = false
        self.runs_once = false
        self.starts_once = false
        self.body.result = types.UNIT
        self.whole = Some((node.first, node.last))
        self.hide_locals()
        for param in params { let _ = self.add_local(param.name, param.ty, param.flags) }
        let r = self.iteration(&h, s, f, node, d, list, counted, free.len().wrapping_to_u32(), result)
        self.leave(around.scope)
        self.switch(&around)
        self.flags = around.flags
        self.skips_branch = around.skips_branch
        self.is_frozen = around.is_frozen
        self.makes_io = around.makes_io
        self.runs_once = around.runs_once
        self.first_inner = around.first_inner
        self.whole = around.whole
        swap(&around.body, &out)
        r
    }

    fn iteration(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, d: Domain, list: u32, counted: u32, named: u32, result: u32) -> Result[List[u32], Fail] {
        let (index_name, name) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        let index = if d.kind == hir.RANGE { name } else { index_name }
        let counter = self.add_local(index, counted, 0)
        let base = self.waiting.len()
        if d.kind == hir.CHUNKS || d.kind == hir.OFFSETS { let _ = self.add_local(name, h.pool.of_type(Kind.SliceMut, d.of), hir.IS_VAR) }
        self.body.params = self.body.locals.len().wrapping_to_u32()
        self.first_inner = self.body.params
        if d.kind == hir.ELEMENTS {
            // As in a plain `for`, one that owns something is only lent.
            let ty = self.body.locals[checked list.to_usize()].ty
            let is_lent = self.needs_drop(&h, s, d.of)?
            let is_virtual = is_lent && self.has_columns(h, s, ty)
            let place = self.add(Op.Local, list, 0, ty, node)
            let local = self.add_local(name, d.of, if is_lent && !is_virtual { hir.IS_LENT } else { 0 })
            self.lend(&h, s, local)?
            if is_virtual {
                self.states[checked local.to_usize()] |= check.VIRTUAL
                self.virtuals.push(Virtual(local: local, list: place, index: counter, kind: columns.READS))
            } else {
                let element = self.add(Op.Index, place, self.add(Op.Local, counter, 0, types.USIZE, node), d.of, node)
                self.waiting.push(self.add(if is_lent { Op.Lend } else { Op.Let }, local, element, types.UNIT, node))
            }
        }
        let made = self.block(&h, s, f, node.a, result)?
        if result == NONE { self.check_tail_used(&h, s, f, node.a, made)? } else if self.ty(made) != result {
            let at = self.node(f, node.a)
            var e = BodyError.new(Wrong.ParYields, at.first, at.last)
            e.ty = self.ty(made)
            e.ty2 = result
            return Err(self.fail(e))
        }
        self.body.result = if result == NONE { types.UNIT } else { result }
        self.put_first(base, made)
        self.body.nodes[checked made.to_usize()].ty = self.body.result
        let whole = self.body.node(made)
        let _ = self.add(Op.Block, whole.a, 0, whole.ty, node)
        // Its own check, as other threads run it.
        var values = Map[u32, u128].new()
        for i in 0..self.body.nodes.len() {
            let id = i.wrapping_to_u32()
            if self.body.nodes[i].op != Op.Int && self.body.nodes[i].op != Op.Value { continue }
            match self.int_value(h, f, id) {
                Some(value) => { if value >= 0 { let _ = values.insert(id, value.wrapping_to_u128()) } }
                None => {}
            }
        }
        self.flow.iter = IterIndex.new(self.body, counter, named, move values)
        self.loans.logs = named
        let errors = self.errors.len()
        let is_right = self.check_moves(&h, s) && self.check_loans(&h, s)
        self.loans.logs = 0
        var iter = IterIndex.none()
        swap(&iter, &self.flow.iter)
        if !is_right {
            // The statement around it ends with the last one.
            if self.errors.len() > errors { self.pending = self.errors.pop() }
            if self.flags & check.IN_PEEK != 0 { self.errors.truncate(errors) }
            return Err(Fail.Reported)
        }
        self.races(index, named)?
        var strides = List[u32].new()
        for (i, stride) in iter.strides.iter().enumerate() {
            let is_small = match iter.literal(self.body, stride) {
                Some(value) => value <= MAX_UNCHECKED,
                None => false,
            }
            let is_used = self.loans.log.iter().any(fn(e) => e.is_write && steps_of(self.flow.made, e.place).iter().any(fn(step) => step.step == Step.Own && step.number == i.wrapping_to_u32()))
            if !is_small && is_used { strides.push(stride) }
        }
        Ok(strides)
    }

    // Fails if two iterations can use the same storage and one of them writes it. What none writes is not `IS_VAR` any more.
    fn races(inout self, index: u32, named: u32) -> Result[(), Fail] {
        let log = self.loans.log.copy()
        for w in log {
            if !w.is_write || !may_race(self.flow.made, w.place, w.place) { continue }
            let kind = if !steps_of(self.flow.made, w.place).iter().any(fn(step) => is_element(step.step)) { Wrong.ParEvery } else if index != names.NO_NAME { Wrong.ParOwn } else { Wrong.ParNoIndex }
            return Err(self.race(kind, w, w, index))
        }
        for w in log {
            if !w.is_write { continue }
            let root = self.flow.made.path(w.place).root
            for e in log {
                if self.flow.made.path(e.place).root != root || !may_race(self.flow.made, w.place, e.place) { continue }
                let is_strided = own_stride(self.flow.made, w.place) != NONE && own_stride(self.flow.made, e.place) != NONE
                return Err(self.race(if is_strided { Wrong.ParStrides } else { Wrong.ParReaches }, w, e, index))
            }
        }
        for local in 0..named {
            let is_written = log.iter().any(fn(w) => w.is_write && self.flow.made.path(self.flow.made.path(w.place).root).number == local)
            if !is_written { self.body.locals[checked local.to_usize()].flags &= !(hir.IS_VAR | hir.IS_INOUT) }
        }
        Ok(())
    }

    fn race(inout self, kind: Wrong, write: Logged, at: Logged, index: u32) -> Fail {
        let node = self.body.node(if at.at < self.body.root() { at.at } else { self.body.root() })
        var e = BodyError.new(kind, node.first, node.last)
        e.name = self.body.locals[checked self.flow.made.path(self.flow.made.path(write.place).root).number.to_usize()].name
        e.other = index
        e.number = if at.is_write { 1 } else { 0 }
        self.fail(e)
    }

    // Whether all threads may have what the variable in `place` is.
    fn check_shared(inout self, inout h: Heads, s: Sources, node: tree.Node, place: u32, of: hir.Local) -> Result[(), Fail] {
        if self.holds_address(&h, s, place, names.SYNC)? { return Err(self.wrong_name(Wrong.ParAddress, node, of.name)) }
        let is_written = of.flags & hir.IS_VAR != 0
        let item = h.pool.item(of.ty)
        let is_list = item.kind == Kind.Declared && item.a == self.std.list
        let part = if item.kind == Kind.Slice || item.kind == Kind.SliceMut || (is_written && item.kind == Kind.Array) { item.a } else if is_written && is_list { h.pool.list(item)[checked 0] } else { of.ty }
        if bounds.implements(&h, s, h.decls.std_item(names.SYNC), part)? { return Ok(()) }
        var e = BodyError.new(Wrong.ParShared, node.first, node.last)
        e.name = of.name
        e.ty = of.ty
        e.number = if is_written { 1 } else { 0 }
        Err(self.fail(e))
    }

    // ---- task groups ----

    // `task_group g { .. }`: a block whose first statement makes the group. The end of the block waits for its tasks.
    pub fn group_block(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let row = h.decls.std_item(names.TASK_GROUP)
        let cancel = if row == NONE { NONE } else { loops.std_method(h, row, names.CANCEL_ALL) }
        if cancel == NONE || h.ask(s, cancel) != heads.State.Right { return Err(Fail.Open) }
        let ty = h.with_types(s, self.place(), node.b, row, List[u32].new()[..])?
        let scope = self.scope()
        let group = self.add_local(node.a, ty, 0)
        let from = self.body.nodes.len()
        let r = self.block(&h, s, f, node.b, want)
        self.leave(scope)
        let made = r?
        let result = self.ty(made)
        // An error that leaves the group cancels its tasks, as nobody gets their results.
        let may_exit = self.returns(h, self.std.result) && self.may_exit(s, from)
        let base = self.waiting.len()
        let number = self.builtin(&h, names.TASK_GROUP_NEW, base, types.USIZE, node)
        h.pool.start()
        h.pool.push(types.U8)
        let of = h.pool.end(Kind.Tuple, 0)
        self.waiting.push(number)
        let start = self.push_extra(of)
        let _ = self.end_list(base)
        self.waiting.push(self.add(Op.CallBuiltin, names.FROM_ADDR, start, h.pool.of_type(Kind.Ptr, types.U8), node))
        let fields = self.end_list(base)
        self.waiting.push(self.add(Op.Let, group, self.add(Op.Make, fields, 0, ty, node), types.UNIT, node))
        if may_exit {
            let inner = self.waiting.len()
            self.waiting.push(self.add(Op.Local, group, 0, ty, node))
            let args = self.end_list(inner)
            let callee = self.method_with(&h, cancel, NONE)
            self.waiting.push(self.add(Op.Call, callee, args, types.UNIT, node))
            let block = self.end_block(inner, NONE, types.UNIT, node)
            self.waiting.push(self.add(Op.ErrDefer, block, 0, types.UNIT, node))
        }
        self.put_first(base, made)
        let inner = self.body.node(made)
        self.body.nodes[checked made.to_usize()].ty = result
        Ok(self.add(Op.Block, inner.a, 0, result, node))
    }

    // Whether one of the nodes from `from` on may leave the block: `return`, `?`, `break` or `continue`, also of a loop in it, but not in a
    // closure or `defer`. A loop on lanes or threads counts too.
    fn may_exit(self, s: Sources, from: usize) -> bool {
        for i in from..self.body.nodes.len() {
            let node = self.body.nodes[i]
            if node.op != Op.Return && node.op != Op.Try && node.op != Op.Break && node.op != Op.Continue && node.op != Op.ParFor { continue }
            var is_inside = false
            for k in from..self.body.nodes.len() {
                let around = self.body.nodes[k]
                if around.op != Op.Closure && around.op != Op.Defer && around.op != Op.ErrDefer { continue }
                if !s.file(self.which).is_before(self.part, node.first, around.first) && !s.file(self.which).is_before(self.part, around.last, node.last) { is_inside = true }
            }
            if !is_inside { return true }
        }
        false
    }

    // `cancel_shield { .. }`: what waits in the block is not canceled.
    pub fn shield_block(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let made = self.block(&h, s, f, node.a, want)?
        self.shield(&h, s, made, node)?
        let inner = self.body.node(made)
        Ok(self.add(Op.Block, inner.a, 0, inner.ty, node))
    }

    // Opens a shield as the first statement of a block, whose end closes it.
    pub fn shield(inout self, inout h: Heads, s: Sources, block: u32, node: tree.Node) -> Result[(), Fail] {
        let open = h.decls.std_own(names.SHIELD_OPEN)
        if open == NONE || h.ask(s, open) != heads.State.Right { return Err(Fail.Open) }
        let ty = h.of(open)[checked 0]
        let local = self.add_local(names.NO_NAME, ty, 0)
        let base = self.waiting.len()
        let callee = self.method_with(&h, open, NONE)
        let call = self.add(Op.Call, callee, self.push_extra(0), ty, node)
        self.waiting.push(self.add(Op.Let, local, call, types.UNIT, node))
        let is_ty = self.ty(block)
        self.put_first(base, block)
        self.body.nodes[checked block.to_usize()].ty = is_ty
        Ok(())
    }

    // `env.args()`
    pub fn env_args(inout self, inout h: Heads, s: Sources, node: tree.Node, count: u32) -> Result[u32, Fail] {
        if count > 0 { return Err(self.wrong(Wrong.EnvArgs, node)) }
        let row = h.decls.std_own(names.COLLECT_ARGS)
        if row == NONE || h.ask(s, row) != heads.State.Right { return Err(Fail.Open) }
        let callee = self.method_with(&h, row, NONE)
        Ok(self.add(Op.Call, callee, self.push_extra(0), h.of(row)[checked 0], node))
    }
}
