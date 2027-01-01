// `region r { .. }`, the methods of a `Region`, and the check that nothing that may point into a region leaves its block (E0035).
//
// The check reads the access list as one graph: variables, values and results of closures are points, and a use of a value is an edge
// along which an address may go. What the region reaches may point into it. The order of the statements plays no part, so a loop, an
// early exit or a closure that runs later needs no rule. The type of a value decides what it can hold: a view, a raw pointer, a
// `RegionId` or a function. Raw pointers and ids have no loans, so only this check follows them. A function is known by its signature:
// what one argument holds may end up in each other one that the function can change and that can hold it, and in the result.
//
// Few functions open a region. Only for these are values followed that hold no view, and only these have a graph.

use base.ids.NO_ROW
use base.names
use check.ty.abilities.Answer
use check.borrow.access
use check.borrow.access.Accesses
use check.borrow.access.Act
use check.borrow.access.Conv
use check.borrow.access.Step
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.body.check_loops
use check.decl.lookup.Method
use check.body.methods.Counts
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.views
use check.ty.views.Views
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// What a type can hold.
comptime let VIEW: u32 = 1
comptime let VIEW_MUT: u32 = 2
comptime let PTR: u32 = 4
// A function whose type hides what it captured, or a region itself, which takes in anything.
comptime let ANY: u32 = 8
// More of it is in `of`.
comptime let NAMED: u32 = 16

type Holds {
    bits: u32,
    // The types of the ids and closures.
    of: List[u32],
}

impl Holds {
    fn new(bits: u32) -> Holds { Holds(bits: bits, of: List.new()) }

    // Whether a part of a value, or a view made of it, can end up in one of the other type.
    fn supplies(self, to: Holds) -> bool {
        if (self.bits | to.bits) & ANY != 0 { return self.bits != 0 && to.bits != 0 }
        if self.bits & (VIEW | VIEW_MUT | PTR) != 0 && to.bits & (VIEW | PTR) != 0 { return true }
        if self.bits & (VIEW_MUT | PTR) != 0 && to.bits & VIEW_MUT != 0 { return true }
        for ty in to.of { if self.of.contains(ty) { return true } }
        false
    }
}

fn collect(inout h: Heads, s: Sources, inout v: Views, ty: u32, inout out: Holds, inout seen: List[u32]) {
    let item = h.pool.item(ty)
    if ty == check_types.STR {
        out.bits |= VIEW
        return
    }
    match item.kind {
        Kind.Slice => { out.bits |= VIEW }
        Kind.LetPlace => { out.bits |= VIEW }
        Kind.SliceMut => { out.bits |= VIEW_MUT }
        Kind.InoutPlace => { out.bits |= VIEW | VIEW_MUT }
        Kind.Lent => { out.bits |= VIEW }
        Kind.Ptr => { out.bits |= PTR }
        Kind.BoxedFn => { out.bits |= ANY }
        Kind.FnType => { out.bits |= ANY }
        Kind.Param => { if h.callable_of(s, ty) != NONE { out.bits |= ANY } }
        Kind.Closure => {
            out.bits |= NAMED
            out.of.push(ty)
        }
        Kind.Array => {}
        Kind.Tuple => {}
        Kind.Declared => {
            if views.has(&seen, ty) { return }
            let lang = views.lang_of(h, s, ty)
            if lang == names.REGION || lang == names.THREAD_SCOPE || lang == names.TASK_GROUP { out.bits |= ANY }
            if lang == names.REGION_ID {
                out.bits |= NAMED
                out.of.push(ty)
            }
            if h.is_std(ty) && h.decls.rows[checked item.row()].kind == NodeKind.Type {
                // The pointers in a type of std name memory of its own, if it is no view.
                for i in 0..h.pool.list(item).len() {
                    let part = h.pool.list(item)[checked i]
                    if !h.is_value_id(part) { collect(&h, s, &v, part, &out, &seen) }
                }
                if lang != names.REGION_ID && h.has_flag(s, item.row(), names.REGION_REF) { out.bits |= PTR }
                if h.lang(s, item.row()).1 { out.bits |= VIEW | (if v.is_exclusive(&h, s, ty) { VIEW_MUT } else { 0 }) }
                return
            }
        }
        _ => return,
    }
    if item.kind == Kind.Slice || item.kind == Kind.SliceMut || check_types.is_place(item.kind) || item.kind == Kind.Ptr { return collect(&h, s, &v, item.a, &out, &seen) }
    var parts = List[u32].new()
    views.parts_of(&h, s, ty, &parts)
    for part in parts { collect(&h, s, &v, part, &out, &seen) }
}

fn holds(inout h: Heads, s: Sources, inout v: Views, ty: u32) -> Holds {
    var out = Holds.new(0)
    var seen = List[u32].new()
    collect(&h, s, &v, ty, &out, &seen)
    out
}

// Whether a value of the type may point into a region.
pub fn may_point(inout h: Heads, s: Sources, inout v: Views, ty: u32) -> bool {
    let found = holds(&h, s, &v, ty)
    found.bits != 0
}

// Whether something in it can change behind a view that only reads it.
fn is_cell(inout h: Heads, s: Sources, ty: u32, inout seen: List[u32]) -> bool {
    let item = h.pool.item(ty)
    match item.kind {
        // A call may change what it captured.
        Kind.BoxedFn => return item.a & tree.SYNC_MARK == 0,
        Kind.Slice => return is_cell(&h, s, item.a, &seen),
        Kind.LetPlace => return is_cell(&h, s, item.a, &seen),
        Kind.InoutPlace => return is_cell(&h, s, item.a, &seen),
        Kind.Array => {}
        Kind.Tuple => {}
        Kind.Declared => {
            if views.lang_of(h, s, ty) == names.UNSAFE_CELL { return true }
            if views.has(&seen, ty) { return false }
        }
        _ => return false,
    }
    var parts = List[u32].new()
    views.parts_of(&h, s, ty, &parts)
    for part in parts { if is_cell(&h, s, part, &seen) { return true } }
    false
}

// Whether what is written through a copy of a value is seen by the one that it was copied from.
fn writes_back(inout h: Heads, s: Sources, inout v: Views, ty: u32) -> bool {
    var seen = List[u32].new()
    v.is_exclusive(&h, s, ty) || is_cell(&h, s, ty, &seen)
}

// What a function can store through a value that it gets.
fn behind(inout h: Heads, s: Sources, inout v: Views, ty: u32) -> Holds {
    var seen = List[u32].new()
    if is_cell(&h, s, ty, &seen) { return holds(&h, s, &v, ty) }
    var out = Holds.new(0)
    if v.is_exclusive(&h, s, ty) {
        seen.clear()
        collect_behind(&h, s, &v, ty, &out, &seen)
    }
    out
}

fn collect_behind(inout h: Heads, s: Sources, inout v: Views, ty: u32, inout out: Holds, inout around: List[u32]) {
    let item = h.pool.item(ty)
    var parts = List[u32].new()
    var seen = List[u32].new()
    if item.kind == Kind.SliceMut || item.kind == Kind.InoutPlace { return collect(&h, s, &v, item.a, &out, &seen) }
    if item.kind == Kind.Tuple || item.kind == Kind.Array {
        views.parts_of(&h, s, ty, &parts)
        for part in parts { collect_behind(&h, s, &v, part, &out, &around) }
        return
    }
    if item.kind != Kind.Declared || views.has(&around, ty) { return }
    if h.is_std(ty) && h.decls.rows[checked item.row()].kind == NodeKind.Type {
        for i in 0..h.pool.list(item).len() {
                    let part = h.pool.list(item)[checked i]
            seen.clear()
            if !h.is_value_id(part) { collect(&h, s, &v, part, &out, &seen) }
        }
        return
    }
    views.parts_of(&h, s, ty, &parts)
    for part in parts { collect_behind(&h, s, &v, part, &out, &around) }
}

@derive(Copy)
type Edge {
    from: u32,
    to: u32,
    // The node of the use.
    at: u32,
}

// One end of a call: a point, and what the value there can hold.
type End {
    point: u32,
    holds: Holds,
}

// A region that the function opens: its local, and one behind the last local of its block.
@derive(Copy)
pub type Opened {
    pub local: u32,
    pub end: u32,
}

// The points are the values, the locals and the results of the closures, one after the other.
type Graph {
    edges: List[Edge],
    vals: u32,
    locals: u32,
    // The node of the use that is read.
    at: u32,
    // By local: what `can_hold` found, 0 if nobody asked.
    known: List[u8],
}

impl Graph {
    fn local(self, id: u32) -> u32 {
        self.vals + id
    }

    // Where a path starts, or `NONE`.
    fn root(self, a: Accesses, path: u32) -> u32 {
        let of = a.path(a.path(path).root)
        if of.step == Step.Temp { of.number } else if of.step == Step.Local { self.vals + of.number } else { NONE }
    }

    fn result(self, closure: u32) -> u32 {
        self.vals + self.locals + closure
    }

    fn can_hold(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, point: u32) -> bool {
        if point < self.vals || point >= self.vals + self.locals { return true }
        let local = (point - self.vals).to_usize()
        if self.known[checked local] == 0 {
            let ty = if local < body.locals.len() { body.locals[local].ty } else { body.node(a.hidden[checked local - body.locals.len()]).ty }
            self.known[checked local] = if may_point(&h, s, &v, ty) { 2 } else { 1 }
        }
        self.known[checked local] == 2
    }

    fn flow(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, from: u32, to: u32) {
        if from == NONE || to == NONE || from == to || !self.can_hold(&h, s, body, a, &v, from) || !self.can_hold(&h, s, body, a, &v, to) { return }
        self.edges.push(Edge(from: from, to: to, at: self.at))
    }

    fn both(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, x: u32, y: u32) {
        self.flow(&h, s, body, a, &v, x, y)
        self.flow(&h, s, body, a, &v, y, x)
    }

    // `to` gets the value of `from`, which has the type `ty`.
    fn give(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, from: u32, to: u32, ty: u32) {
        if !may_point(&h, s, &v, ty) { return }
        self.flow(&h, s, body, a, &v, from, to)
        if writes_back(&h, s, &v, ty) { self.flow(&h, s, body, a, &v, to, from) }
    }

    fn read(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views) {
        // The closures whose bodies are around the entry.
        var inside = List[u32].new()
        for i in 0..a.entries.len() {
            let e = a.entries[i]
            match e.act {
                Act.Read => self.access(&h, s, body, a, &v, e),
                Act.Modify => self.access(&h, s, body, a, &v, e),
                Act.Consume => self.access(&h, s, body, a, &v, e),
                Act.Borrow => self.both(&h, s, body, a, &v, self.root(a, e.a), e.b),
                Act.BorrowMut => self.both(&h, s, body, a, &v, self.root(a, e.a), e.b),
                Act.Derive => {
                    for k in 0..a.list(e.a).len() {
                        let from = a.list(e.a)[checked k]
                        if e.c == NONE { self.both(&h, s, body, a, &v, from, e.b) } else { self.give(&h, s, body, a, &v, from, e.b, e.c) }
                    }
                }
                Act.Bind => {
                    self.flow(&h, s, body, a, &v, e.b, self.local(e.a))
                    let i = e.a.to_usize()
                    let ty = if i < body.locals.len() { body.locals[i].ty } else { body.node(a.hidden[checked i - body.locals.len()]).ty }
                    if writes_back(&h, s, &v, ty) { self.flow(&h, s, body, a, &v, self.local(e.a), e.b) }
                }
                Act.BindRef => self.both(&h, s, body, a, &v, e.b, self.local(e.a)),
                Act.Store => self.flow(&h, s, body, a, &v, e.b, self.root(a, e.a)),
                Act.Spawn => self.flow(&h, s, body, a, &v, e.b, self.root(a, e.a)),
                Act.Closure => {
                    self.at = e.at
                    inside.push(e.a)
                    self.closure(&h, s, body, a, &v, e.a, e.b)
                }
                Act.EndClosure => { let _ = inside.pop() }
                Act.Call => {
                    self.at = e.at
                    self.call(&h, s, body, a, &v, e.a, e.b)
                }
                Act.ParFor => {
                    self.at = e.at
                    self.call(&h, s, body, a, &v, e.a, NONE)
                }
                Act.Inside => {
                    self.at = e.at
                    self.inside(&h, s, body, a, &v, e.a, e.b, e.c)
                }
                Act.Exit => { if inside.len() > 0 { self.give(&h, s, body, a, &v, e.a, self.result(inside[checked inside.len() - 1]), e.c) } }
                _ => {}
            }
        }
    }

    fn access(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, e: access.Entry) {
        self.at = e.at
        if e.b != NONE { self.give(&h, s, body, a, &v, self.root(a, e.a), e.b, e.c) }
    }

    fn closure(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, number: u32, out: u32) {
        let of = a.closures[checked number.to_usize()]
        for i in of.first..of.first + of.count {
            let capture = a.captures[checked i.to_usize()]
            if capture.is_own {
                self.give(&h, s, body, a, &v, capture.val, self.local(capture.local), body.locals[checked capture.local.to_usize()].ty)
                self.flow(&h, s, body, a, &v, self.local(capture.local), out)
            } else {
                self.flow(&h, s, body, a, &v, self.root(a, capture.path), out)
            }
        }
    }

    fn call(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, number: u32, out: u32) {
        let of = a.calls[checked number.to_usize()]
        var args = List[access.Arg].new()
        args.extend_from_slice(a.args[checked of.first.to_usize()..(of.first + of.count).to_usize()])
        if of.is_direct && h.pool.item(args[checked 0].ty).kind == Kind.Closure {
            for (i, closure) in a.closures.iter().enumerate() {
                if body.node(closure.node).ty != args[checked 0].ty { continue }
                // Its body says what it does.
                for (k, arg) in args[checked 1..].iter().enumerate() {
                    let param = closure.param + k.wrapping_to_u32()
                    self.give(&h, s, body, a, &v, arg.val, self.local(param), body.locals[checked param.to_usize()].ty)
                    self.flow(&h, s, body, a, &v, arg.ptr, self.local(param))
                    if arg.place != NONE { self.flow(&h, s, body, a, &v, self.local(param), self.root(a, arg.place)) }
                }
                return self.give(&h, s, body, a, &v, self.result(i.wrapping_to_u32()), out, of.ret)
            }
        }
        self.pass(&h, s, body, a, &v, args, of.ret, out)
    }

    // The closure gets what is in the place, as one of any function that has both.
    fn inside(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, number: u32, out: u32, ret: u32) {
        let of = a.insides[checked number.to_usize()]
        let first = body.number(body.node(of.node).b)
        let param = first + body.number(body.node(of.node).b + 2)
        let changes = body.locals[checked param.to_usize()].flags & hir.IS_INOUT != 0
        var args = List[access.Arg].new()
        args.push(access.Arg(conv: if changes { Conv.Inout } else { Conv.Let }, ty: of.ty, place: if changes { of.place } else { NONE }, lend: NONE, val: of.val, ptr: NONE, at: of.node))
        args.push(access.Arg(conv: Conv.Let, ty: body.node(of.node).ty, place: NONE, lend: NONE, val: of.closure, ptr: NONE, at: of.node))
        self.pass(&h, s, body, a, &v, args, ret, out)
    }

    // A call of a function whose body is not looked at.
    fn pass(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, args: List[access.Arg], ret: u32, out: u32) {
        var (sources, sinks, called) = (List[End].new(), List[End].new(), List[u32].new())
        for arg in args {
            sources.push(End(point: arg.val, holds: holds(&h, s, &v, arg.ty)))
            if arg.ptr != NONE { sources.push(End(point: arg.ptr, holds: Holds.new(VIEW | (if arg.place != NONE { VIEW_MUT } else { 0 })))) }
            sinks.push(if arg.place != NONE { End(point: self.root(a, arg.place), holds: holds(&h, s, &v, arg.ty)) } else { End(point: arg.val, holds: behind(&h, s, &v, arg.ty)) })
            closures_in(&h, s, body, a, arg.ty, &called)
        }
        // It may call a closure with anything that it has, and pass on what that returns.
        for number in called {
            let closure = a.closures[checked number.to_usize()]
            for local in closure.param..closure.param + closure.params {
                let of = body.locals[checked local.to_usize()]
                if of.flags & hir.IS_INOUT != 0 { sources.push(End(point: self.local(local), holds: holds(&h, s, &v, of.ty))) }
                sinks.push(End(point: self.local(local), holds: holds(&h, s, &v, of.ty)))
            }
            sources.push(End(point: self.result(number), holds: holds(&h, s, &v, body.node(body.node(closure.node).a).ty)))
        }
        if out != NONE {
            if writes_back(&h, s, &v, ret) { sources.push(End(point: out, holds: holds(&h, s, &v, ret))) }
            sinks.push(End(point: out, holds: holds(&h, s, &v, ret)))
        }
        for from in sources { for to in sinks { if from.holds.supplies(to.holds) { self.flow(&h, s, body, a, &v, from.point, to.point) } } }
    }

    // What the point `start` reaches, by point.
    fn reach(self, start: u32, count: usize) -> List[bool] {
        // The edges by where they start: those of the point `p` stand from `firsts[p]` on.
        var firsts = List[u32].filled(count + 1, 0)
        for e in self.edges { firsts[checked e.from.to_usize() + 1] += 1 }
        for i in 0..count { firsts[checked i + 1] += firsts[checked i] }
        var next = firsts.clone()
        var ends = List[u32].filled(self.edges.len(), 0)
        for e in self.edges {
            let at = next[checked e.from.to_usize()]
            ends[checked at.to_usize()] = e.to
            next[checked e.from.to_usize()] = at + 1
        }
        var seen = List[bool].filled(count, false)
        seen[checked start.to_usize()] = true
        var todo = List[u32].new()
        todo.push(start)
        while todo.len() > 0 {
            let from = todo.pop().unwrap().to_usize()
            for i in firsts[checked from]..firsts[checked from + 1] {
                let to = ends[checked i.to_usize()]
                if seen[checked to.to_usize()] { continue }
                seen[checked to.to_usize()] = true
                todo.push(to)
            }
        }
        seen
    }
}

fn closures_in(inout h: Heads, s: Sources, body: Body, a: Accesses, ty: u32, inout out: List[u32]) {
    if a.closures.is_empty() { return }
    var (todo, seen) = (List[u32].new(), List[u32].new())
    todo.push(ty)
    while todo.len() > 0 {
        let ty = todo.pop().unwrap()
        if views.has(&seen, ty) { continue }
        if h.pool.item(ty).kind != Kind.Closure {
            views.parts_of(&h, s, ty, &todo)
            continue
        }
        for (i, closure) in a.closures.iter().enumerate() { if body.node(closure.node).ty == ty && !out.contains(i.wrapping_to_u32()) { out.push(i.wrapping_to_u32()) } }
    }
}

impl Checker {
    // `region r { .. }`: a block whose first statement makes the region.
    pub fn region_block(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let row = h.decls.std_item(names.REGION)
        let (new, reset) = if row == NO_ROW { (NO_ROW, NO_ROW) } else { (check_loops.std_method(h, row.n, names.REGION_NEW), check_loops.std_method(h, row.n, names.REGION_RESET)) }
        if new == NO_ROW || reset == NO_ROW || h.ask(s, new) != heads.State.Right { return Err(Fail.Open) }
        let ty = h.of(new)[checked 0]
        let scope = self.scope()
        let local = self.add_local(node.a, ty, hir.IS_VAR)
        let opened = self.opened.len()
        self.opened.push(Opened(local: local, end: local + 1))
        let r = self.block(&h, s, f, node.b, want)
        self.leave(scope)
        self.opened[checked opened].end = self.body.locals.len().wrapping_to_u32()
        let made = r?
        let base = self.waiting.len()
        let callee = self.method_with(&h, new, NONE)
        self.note_use(&h, s, callee)
        // MIR empties a region in a loop instead of making a new one.
        let other = self.method_with(&h, reset, NONE)
        self.note_use(&h, s, other)
        let call = self.add(Op.Call, callee, self.push_extra(0), ty, node)
        self.waiting.push(self.add(Op.Let, local, call, check_types.UNIT, node))
        let result = self.ty(made)
        self.put_first(base, made)
        self.body.nodes[checked made.to_usize()].ty = result
        let inner = self.body.node(made)
        Ok(self.add(Op.Block, inner.a, 0, result, node))
    }

    // `r.alloc(x)` and the like, whose type argument follows from the value alone, and `r.get(id)` and `r.set(id, x)`.
    pub fn region_call(inout self, inout h: Heads, s: Sources, f: File, c: Written, method: Method, ty: u32, made: u32, before: Counts) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let count = if c.name == names.ALLOC_SLICE || c.name == names.SET_METHOD { 2u32 } else { 1u32 }
        if c.count != count { return Err(self.wrong_count(Wrong.RegionCount, node, c.name, count, c.count)) }
        let is_new = c.name != names.GET && c.name != names.SET_METHOD
        let from = self.given(f, f.tree.number(self.part, c.from + (if c.name == names.ALLOC_SLICE { 1 } else { 0 })))
        let of = if c.types > 0 {
            if c.types != 1 { return Err(self.wrong_count(Wrong.RegionTypes, node, c.name, 1, c.types)) }
            let of = h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from))?
            if h.is_value_id(of) { return Err(self.wrong_name(Wrong.RegionTypeArg, node, c.name)) }
            of
        } else {
            self.type_of(&h, s, f, from.value)?
        }
        let at = self.node(f, from.node)
        if is_new {
            match h.needs_drop(s, of) {
                Answer.No => {}
                Answer.Unknown => { if of != check_types.ERROR { return Err(Fail.Open) } }
                _ => {
                    var e = BodyError.new(Wrong.RegionDrops, at.first, at.last)
                    e.ty = of
                    return Err(self.fail(e))
                }
            }
        } else if c.types == 0 && of != check_types.ERROR && views.lang_of(h, s, of) != names.REGION_ID {
            return Err(self.wrong_name(Wrong.RegionNoId, at, c.name))
        }
        self.call_with_own(&h, s, f, c, method, ty, made, before, NONE)
    }

    // The memory of a region is there until its block ends, so nothing can take it away.
    pub fn check_stays(inout self, h: Heads, s: Sources, local: u32, at: tree.Node) -> Result[(), Fail] {
        let of = self.body.locals[checked local.to_usize()]
        if self.module == STD || h.pool.item(of.ty).kind != Kind.Declared || views.lang_of(h, s, of.ty) != names.REGION { return Ok(()) }
        Err(self.wrong_name(Wrong.RegionMoves, at, of.name))
    }

    // Whether nothing that may point into a region is there behind its block. The list of accesses is made already.
    pub fn check_regions(inout self, inout h: Heads, s: Sources) -> bool {
        var g = Graph(edges: List.new(), vals: self.flow.made.count, locals: 0, at: NONE, known: List.new())
        g.locals = (self.body.locals.len() + self.flow.made.hidden.len()).wrapping_to_u32()
        g.known = List[u8].filled(g.locals.to_usize(), 0)
        g.read(&h, s, self.body, self.flow.made, &self.flow.views)
        let count = (g.vals + g.locals).to_usize() + self.flow.made.closures.len()
        var reached = List[List[bool]].with_capacity(self.opened.len())
        for of in self.opened { reached.push(g.reach(g.local(of.local), count)) }
        // The value that a block with a region ends with.
        for i in 0..self.flow.made.entries.len() {
            let e = self.flow.made.entries[i]
            if e.act != Act.End || e.b == NONE { continue }
            for (k, of) in self.opened.iter().enumerate() {
                if of.local != e.a || !reached[checked k][checked e.b.to_usize()] { continue }
                return self.escapes(Wrong.RegionLeaves, of.local, names.NO_NAME, e.at)
            }
        }
        // Of all variables that may keep something, the one in the first use that brings it there.
        var (at, variable, of_region) = (NONE, NONE, NONE)
        for (k, of) in self.opened.iter().enumerate() {
            for e in g.edges {
                if e.to < g.vals || e.at == NONE || !reached[checked k][checked e.from.to_usize()] { continue }
                let local = e.to - g.vals
                if local >= self.body.locals.len().wrapping_to_u32() || !self.is_around(local, of) { continue }
                if at == NONE || self.is_first(s, e.at, at) || (e.at == at && local < variable) {
                    at = e.at
                    variable = local
                    of_region = of.local
                }
            }
        }
        if at == NONE { return true }
        self.escapes(Wrong.RegionKeeps, of_region, self.body.locals[checked variable.to_usize()].name, at)
    }

    fn is_first(self, s: Sources, x: u32, y: u32) -> bool {
        let (a, b) = (self.body.node(x), self.body.node(y))
        let (first, second) = if a.first != b.first { (a.first, b.first) } else { (a.last, b.last) }
        first != second && s.file(self.which).is_before(self.part, first, second)
    }

    // How many regions are open where a local is made, with the one that it names.
    fn depth(self, local: u32) -> usize {
        self.opened.iter().filter(fn(of) => of.local <= local && local < of.end).count()
    }

    // Whether a local is there when the block of the region ends: it is outside of it, and not in a closure that ran before.
    fn is_around(self, local: u32, of: Opened) -> bool {
        if self.depth(of.local) <= self.depth(local) { return false }
        for closure in self.flow.made.closures {
            let (first, end) = (closure.param - closure.count, self.body.number(self.body.node(closure.node).b + 1))
            if local >= first && local < end && (of.local < first || of.local >= end) { return false }
        }
        true
    }

    fn escapes(inout self, kind: Wrong, of_region: u32, name: u32, at: u32) -> bool {
        let node = self.body.node(at)
        var e = BodyError.new(kind, node.first, node.last)
        e.name = name
        e.other = self.body.locals[checked of_region.to_usize()].name
        self.record(e, e.first, e.last)
        false
    }
}
