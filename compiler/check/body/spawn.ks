// What starts a closure on another thread: `thread_spawn`, `s.spawn` of a `ThreadScope` and `g.start` of a `TaskGroup`.
//
// It has to be written in the call and runs once, so it may give away what it captured. What it captured is checked here; that nobody
// changes or drops it too early is a matter of `loans.ks`.

use base.names
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.body.check_loops
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// Whether `name` is such a method of the type of std with the `@lang` name `lang`.
pub fn is_one(lang: u32, name: u32) -> bool {
    (lang == names.THREAD_SCOPE && name == names.SPAWN) || (lang == names.TASK_GROUP && name == names.START)
}

impl Checker {
    // `how` is the name of the function or method, `on` the place of the scope or `NONE`, and the arguments are `count` from `from` on.
    pub fn spawn(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, how: u32, on: u32, from: u32, count: u32) -> Result[u32, Fail] {
        var e = BodyError.new(Wrong.SpawnCount, node.first, node.last)
        e.other = how
        e.number = count
        if count != 1 { return Err(self.fail(e)) }
        let g = self.given(f, f.tree.number(self.part, from))
        let (closure, at) = (self.node(f, g.value), self.node(f, g.node))
        e.first = at.first
        e.last = at.last
        if closure.kind != NodeKind.Closure {
            e.kind = Wrong.SpawnNoClosure
            return Err(self.fail(e))
        }
        let is_thread = how == names.THREAD_SPAWN
        if !is_thread {
            for i in 0..f.tree.number(self.part, closure.b + 1) {
                let capture = self.node(f, f.tree.number(self.part, closure.b + 3 + i))
                if capture.kind != NodeKind.InoutCapture { continue }
                e = BodyError.new(Wrong.SpawnInout, capture.first, capture.last)
                e.other = how
                e.name = capture.a
                return Err(self.fail(e))
            }
        }
        self.starts_once = true
        let made = self.closure_for(&h, s, f, g.value, NONE, false, false)?
        let params = f.tree.number(self.part, closure.b + 2)
        if params > 0 {
            e.kind = Wrong.SpawnParams
            e.number = params
            return Err(self.fail(e))
        }
        let info = match h.closure(s, self.ty(made)) {
            Some(info) => info,
            None => return Err(Fail.Open),
        }
        let ret = self.ty(self.body.node(made).a)
        let sendable = h.decls.std_item(names.SENDABLE)
        e.ty = ret
        if is_thread {
            if !h.pool.list(h.pool.item(info.borrowed)).is_empty() || h.is_second_class(s, info.taken)? {
                e.kind = Wrong.SpawnBorrows
                return Err(self.fail(e))
            }
        } else if how == names.SPAWN {
            e.kind = Wrong.SpawnReturns
            if ret != check_types.UNIT { return Err(self.fail(e)) }
        } else if ret != check_types.UNIT {
            e.kind = Wrong.TaskLends
            if self.flow.views.holds_view(&h, s, ret) { return Err(self.fail(e)) }
            e.kind = Wrong.SpawnResult
            if !bounds.implements(&h, s, sendable, ret)? { return Err(self.fail(e)) }
        }
        self.check_taken(&h, s, made, e, on)?
        if is_thread && !bounds.implements(&h, s, sendable, ret)? {
            e.kind = Wrong.SpawnResult
            return Err(self.fail(e))
        }
        let out = if how == names.SPAWN || (ret == check_types.UNIT && !is_thread) { check_types.UNIT } else {
            h.with_types(s, self.place(), g.value, h.decls.std_item(if is_thread { names.JOIN_HANDLE } else { names.TASK }), [ret][..])?
        }
        Ok(self.add(Op.Spawn, on, made, out, node))
    }

    // Whether all that the closure `made` captured may be on another thread. `e` has its place.
    fn check_taken(inout self, inout h: Heads, s: Sources, made: u32, e: BodyError, on: u32) -> Result[(), Fail] {
        var wrong = e
        let is_thread = e.other == names.THREAD_SPAWN
        let first = self.body.number(self.body.node(made).b)
        let count = self.body.list(self.body.node(made).b + 2).len()
        // The address rule comes first for a thread, and for the others with each value.
        for only_address in [true, false][..] {
            if only_address && !is_thread { continue }
            for i in 0..count {
                let from = self.body.list(self.body.node(made).b + 2)[checked i]
                let local = self.body.locals[checked first.to_usize() + i]
                let is_shared = local.flags & (hir.IS_MOVE | hir.IS_COPIED) == 0
                wrong.name = local.name
                wrong.ty = local.ty
                wrong.number = if is_shared { 1 } else { 0 }
                if (only_address || !is_thread) && self.holds_address(&h, s, from, if is_shared { names.SYNC } else { names.SENDABLE })? {
                    wrong.kind = Wrong.SpawnAddress
                    return Err(self.fail(wrong))
                }
                if only_address { continue }
                if is_shared && self.dies_before(from, on) {
                    wrong.kind = Wrong.SpawnInner
                    return Err(self.fail(wrong))
                }
                let item = h.pool.item(local.ty)
                // A task may cancel the group that it is in, which lives until all of them have ended, and nothing else.
                if is_shared && !is_thread && item.kind == Kind.Declared && h.lang(s, item.row()).0 == names.TASK_GROUP && self.only_cancels(&h, made, first + i.wrapping_to_u32()) { continue }
                wrong.kind = Wrong.SpawnCaptures
                // The check of loans only lets constants through.
                if is_thread && local.ty == check_types.STR { continue }
                let is_slice = !is_thread && item.kind == Kind.Slice
                let has = bounds.implements(&h, s, h.decls.std_item(if is_shared || is_slice { names.SYNC } else { names.SENDABLE }), if is_slice { item.a } else { local.ty })?
                if !has { return Err(self.fail(wrong)) }
            }
        }
        Ok(())
    }

    // Whether nothing but `cancel_all` is called on the group in `local`, a variable of the closure `made`, also in the closures inside.
    fn only_cancels(self, inout h: Heads, made: u32, local: u32) -> bool {
        let row = h.decls.std_item(names.TASK_GROUP)
        let cancel = check_loops.std_method(h, row.n, names.CANCEL_ALL)
        var groups = List[u32].new()
        groups.push(local)
        // A closure stands behind its body, so the inner ones are met first from the end.
        for back in 0..made + 1 {
            let node = self.body.node(made - back)
            if node.op != Op.Closure { continue }
            let first = self.body.number(node.b)
            for (k, from) in self.body.list(node.b + 2).iter().enumerate() {
                let of = self.body.node(from)
                if of.op == Op.Local && groups.contains(of.a) { groups.push(first + k.wrapping_to_u32()) }
            }
        }
        var (used, allowed) = (0usize, 0usize)
        for i in 0..made + 1 {
            let node = self.body.node(i)
            if node.op == Op.Local && groups.contains(node.a) { used += 1 }
            if node.op == Op.Closure {
                for from in self.body.list(node.b + 2) {
                    let of = self.body.node(from)
                    if of.op == Op.Local && groups.contains(of.a) { allowed += 1 }
                }
            }
            if node.op != Op.Call || h.pool.item(node.a).row() != cancel { continue }
            for arg in self.body.list(node.b) {
                let of = self.body.node(arg)
                if of.op == Op.Local && groups.contains(of.a) { allowed += 1 }
            }
        }
        used == allowed
    }

    // Whether the variable in `from` is one of a block in which the scope `on` is known, so that it dies before the scope ends.
    fn dies_before(self, from: u32, on: u32) -> bool {
        let of = self.body.node(from)
        if of.op != Op.Local || of.a < self.first_inner || self.body.locals[checked of.a.to_usize()].flags & hir.IS_CAPTURED != 0 { return false }
        let root = self.start_of(on)
        root.op != Op.Local || self.body.locals[checked root.a.to_usize()].flags & hir.IS_CAPTURED != 0 || of.a > root.a
    }
}
