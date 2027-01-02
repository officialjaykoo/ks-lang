// Calls in the check of loans: what an argument may change must not be in reach of another one, and the result holds what the signature
// lets through.

use check.borrow.access
use check.borrow.access.Accesses
use check.borrow.access.Arg
use check.borrow.access.Conv
use check.borrow.access.Step
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Body
use check.borrow.loans
use check.borrow.loans.Alias
use check.borrow.loans.ForParam
use check.borrow.loans.Held
use check.borrow.loans.Loan
use check.borrow.loans.Loans
use check.borrow.loans.Target
use check.diag.mistakes
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.views
use check.ty.views.Views
use base.names
use parse.tree.NONE

// Whether something in the type points at an element that an iterator lent.
pub fn holds_lent(h: Heads, ty: u32) -> bool {
    let item = h.pool.item(ty)
    if check_types.is_place(item.kind) { return true }
    if item.kind != Kind.Tuple && item.kind != Kind.Declared { return false }
    for part in h.pool.list(item) { if !h.is_value_id(part) && holds_lent(h, part) { return true } }
    false
}

impl Loans {
    // Runs a call. The result `out` gets the views that it may hold.
    pub fn call(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, of: access.Call, out: u32, at: u32) -> bool {
        let (first, count) = (of.first.to_usize(), of.count.to_usize())
        var args = List[Arg].new()
        args.extend_from_slice(a.args[checked first..first + count])
        // The closure that it runs, if that was made here.
        var direct = List[u32].new()
        if of.is_direct && h.pool.item(args[checked 0].ty).kind == Kind.Closure { self.closures_in(&h, s, body, a, args[checked 0].ty, &direct) }
        for arg in args {
            if !self.is_good(a, NONE, self.val(arg.val)[..], arg.at) || !self.is_good(a, NONE, self.val(arg.ptr)[..], arg.at) { return false }
        }
        if !self.are_apart(h, body, &a, args[..]) { return false }
        if !self.may_wait(&h, s, body, &a, of, args[..], at) { return false }
        for (i, arg) in args.iter().enumerate() {
            // What a closure has does not change as a whole: its body says what does.
            if i == 0 && !direct.is_empty() { continue }
            if arg.place != NONE && !(self.is_outside(h, body, &a, arg.place, true, arg.at) && self.change_arg(h, body, &a, arg)) { return false }
            if arg.lend != NONE { self.lend(&a, arg.lend, arg.val) }
        }
        if of.clears && args[checked 0].place != NONE {
            let place = args[checked 0].place
            if v.drop_looks(&h, s, args[checked 0].ty) && !self.is_drop_good(h, s, body, a, a.path(place).root, at) { return false }
            self.clear(a, place)
            self.set_val(out, List[Held].new()[..])
            return true
        }
        if !direct.is_empty() {
            var params = List[ForParam].new()
            for arg in args[checked 1..] { params.push(self.for_direct(h, body, &a, arg)) }
            var result = List[Held].new()
            if !self.run_closure(&h, s, body, &a, &v, direct[checked 0], params, &result) { return false }
            self.set_val(out, result[..])
            return true
        }
        var result = List[Held].new()
        var ran = List[u32].new()
        for arg in args {
            let known = ran.len()
            self.closures_in(&h, s, body, a, arg.ty, &ran)
            for i in known..ran.len() { if !self.may_pass(&a, ran[i], arg.at) { return false } }
        }
        let gives = ran.iter().any(fn(closure) => self.gives_view(closure))
        var params = List[ForParam].new()
        for closure in ran {
            params.clear()
            var reachable = List[Held].new()
            for arg in args {
                let _ = loans.put_all(&reachable, self.val(arg.val)[..])
                if arg.ptr != NONE && arg.conv == Conv.Let && h.pool.item(arg.ty).kind != Kind.Closure { let _ = loans.put_all(&reachable, self.val(arg.ptr)[..]) }
            }
            reachable.retain(fn(held) => self.of(held.loan).kind < loans.CAPTURE)
            let c = a.closures[checked closure.to_usize()]
            for i in 0..c.params {
                let ty = body.locals[checked (c.param + i).to_usize()].ty
                // A scope only holds what its tasks captured, not what the closure itself does.
                var held = if loans.runs_tasks(h, s, ty) { List[Held].new() } else { self.lent_by(&h, s, &a, &v, args[..], NONE, ty, false, v.is_exclusive(&h, s, ty)) }
                // A view is no closure. It is one of what a closure captured only if the callee got it from there.
                if !gives && !v.reach(&h, s, ty).is_any { held.retain(fn(held) => self.of(held.loan).kind < loans.CAPTURE) }
                params.push(ForParam(alias: if reachable.is_empty() { Alias.No } else { Alias.Element }, to: reachable.clone(), held: move held))
            }
            if !self.run_often(&h, s, body, &a, &v, closure, params, &result) { return false }
        }
        self.store_args(&h, s, &a, &v, args[..])
        // A raw pointer or an id has a number only for the check of regions.
        if out == NONE || !v.holds_view(&h, s, of.ret) { return true }
        let is_exclusive = v.is_exclusive(&h, s, of.ret)
        // A place that can change is in no argument that is only read, and std lends elements of the first argument, never of a key.
        let is_changing_place = is_exclusive && check_types.is_place(h.pool.item(of.ret).kind)
        let is_of_first = of.is_std && of.callee != NONE && holds_lent(h, of.ret)
        for (i, arg) in args.iter().enumerate() {
            if is_changing_place && arg.place == NONE && !v.is_exclusive(&h, s, arg.ty) { continue }
            if is_of_first && i > 0 && !holds_lent(h, arg.ty) { continue }
            self.lent(&h, s, &a, &v, arg, of.ret, false, is_exclusive, &result)
        }
        self.end_taken(&h, s, body, a, args[..], of.ret, &result)
        if !self.is_good(a, NONE, result[..], at) { return false }
        self.set_val(out, result[..])
        self.note_lock(&h, s, args[..], of.ret, out)
        true
    }

    fn change_arg(inout self, h: Heads, body: Body, inout a: Accesses, arg: Arg) -> bool {
        self.at = arg.at
        self.note_all(h, body, &a, arg.place, true)
        self.change(h, body, &a, arg.place, arg.at)
    }

    // What a closure that is called here gets as a parameter.
    fn for_direct(self, h: Heads, body: Body, inout a: Accesses, arg: Arg) -> ForParam {
        var to = self.val(arg.ptr)
        if arg.place != NONE {
            if self.is_inout_place(h, body, a, a.path(arg.place).root) {
                // Not what its owner borrows from.
                let targets = self.targets(h, body, &a, arg.place)
                to.retain(fn(held) => targets.iter().any(fn(t) => t.place == self.of(held.loan).path))
            }
            // The access of the call itself has just ended it.
            for i in 0..to.len() { to[i].ended = NONE }
        }
        ForParam(alias: if arg.ptr == NONE { Alias.No } else { Alias.Exact }, to: move to, held: self.val(arg.val))
    }

    // The callee may store views of its arguments in the others.
    fn store_args(inout self, inout h: Heads, s: Sources, inout a: Accesses, inout v: Views, args: Slice[Arg]) {
        for (i, arg) in args.iter().enumerate() {
            let kind = h.pool.item(arg.ty).kind
            if loans.runs_tasks(h, s, arg.ty) {
                // The callee may start tasks that use its other arguments.
                let lent = self.lent_by(&h, s, &a, &v, args, i.wrapping_to_u32(), arg.ty, false, false)
                let seen = self.seen_by_task(lent[..])
                for scope in self.val(arg.ptr).into_iter() {
                    let root = a.path(a.path(self.of(scope.loan).path).root)
                    if root.step == Step.Local { self.give(root.number, seen[..]) }
                }
                continue
            }
            if arg.place == NONE || !v.holds_view(&h, s, arg.ty) || kind == Kind.Closure || kind == Kind.FnType || kind == Kind.Param { continue }
            // What is in a region is only in reach through the box or the number that the call returned.
            if views.lang_of(h, s, arg.ty) == names.REGION { continue }
            let any = v.reach(&h, s, arg.ty).is_any
            var stored = self.lent_by(&h, s, &a, &v, args, i.wrapping_to_u32(), arg.ty, false, v.is_exclusive(&h, s, arg.ty))
            stored.retain(fn(held) => any || self.of(held.loan).kind < loans.CAPTURE)
            self.store_into(&a, arg.place, stored[..])
        }
        for (i, arg) in args.iter().enumerate() {
            let behind = v.behind(&h, s, arg.ty)
            if behind.is_empty() { continue }
            var stored = self.lent_by(&h, s, &a, &v, args, i.wrapping_to_u32(), arg.ty, true, false)
            stored.retain(fn(held) => behind.is_any || self.of(held.loan).kind < loans.CAPTURE)
            var into = self.val(arg.val)
            if arg.place != NONE { let _ = loans.put_all(&into, self.loans_of(a, a.path(arg.place).root)[..]) }
            // What a closure captured may point at something without a name here.
            let path = if arg.lend != NONE { arg.lend } else { arg.place }
            if self.alone != NONE && path != NONE {
                var kept = stored.clone()
                let alone = self.alone
                kept.retain(fn(held) => self.param_of(a, held.loan, alone) != NONE)
                self.store_into(&a, path, kept[..])
            }
            self.store_behind(a, into[..], stored[..])
        }
    }

    // What the arguments, all but `skip`, can lend to a value of type `to`, or to what is behind the views in one.
    fn lent_by(inout self, inout h: Heads, s: Sources, inout a: Accesses, inout v: Views, args: Slice[Arg], skip: u32, to: u32, is_behind: bool, is_exclusive: bool) -> List[Held] {
        var out = List[Held].new()
        for (i, arg) in args.iter().enumerate() { if i.wrapping_to_u32() != skip { self.lent(&h, s, &a, &v, arg, to, is_behind, is_exclusive, &out) } }
        out
    }

    fn lent(inout self, inout h: Heads, s: Sources, inout a: Accesses, inout v: Views, arg: Arg, to: u32, is_behind: bool, is_exclusive: bool, inout out: List[Held]) {
        if v.flows(&h, s, arg.ty, to, is_behind) {
            // Views may have been stored in a place during the call.
            var held = if arg.place == NONE { self.val(arg.val) } else { self.loans_of(a, a.path(arg.place).root) }
            if arg.place != NONE && v.is_exclusive(&h, s, arg.ty) {
                for place in self.behind(&a, arg.place).into_iter() {
                    let loan = self.loan(place, loans.EXCLUSIVE, 0)
                    loans.renew(&held, loan)
                }
            }
            // A shared view that is made of an exclusive one cannot write.
            if !is_exclusive { held = self.with_kind(held[..], loans.SHARED) }
            let _ = loans.put_all(&out, held[..])
        }
        if arg.ptr == NONE || !(if is_behind { v.owns_behind(&h, s, arg.ty, to) } else { v.owns(&h, s, arg.ty, to) }) { return }
        var view = self.val(arg.ptr)
        // The access of the call itself has just ended the old one.
        if arg.place != NONE { for i in 0..view.len() { view[i].ended = NONE } }
        if is_exclusive { view = self.with_kind(view[..], loans.EXCLUSIVE) }
        let _ = loans.put_all(&out, view[..])
    }

    // A closure that the callee takes and does not give back is dropped, with what it captured.
    fn end_taken(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, args: Slice[Arg], ret: u32, inout result: List[Held]) {
        if self.closures.is_empty() { return }
        var (taken, kept) = (List[u32].new(), List[u32].new())
        for arg in args { if arg.conv == Conv.Move { self.closures_in(&h, s, body, a, arg.ty, &taken) } }
        self.closures_in(&h, s, body, a, ret, &kept)
        for i in 0..result.len() {
            let path = self.of(result[i].loan).path
            let root = a.path(a.path(path).root)
            if result[i].ended != NONE || root.step != Step.Local || a.is_through_view(path) { continue }
            for closure in taken {
                let of = a.closures[checked closure.to_usize()]
                if kept.contains(closure) || root.number < of.param - of.count || root.number >= of.param { continue }
                result[checked i].ended = self.new_end(a, path, mistakes.DROPPED)
            }
        }
    }

    // The container in `path` has nothing in it any more.
    fn clear(inout self, a: Accesses, path: u32) {
        var root = a.path(path).root
        var is_whole = a.path(path).depth == 0
        if self.alias(a, root) == Alias.Exact {
            let to = self.given_to(a.path(root).number)
            if to.len() != 1 { return }
            let place = self.of(to[checked 0].loan).path
            is_whole = is_whole && a.path(place).depth == 0
            root = a.path(place).root
        }
        if is_whole && a.path(root).step == Step.Local { self.forget(a.path(root).number) }
    }

    // The loans of a value, and those of the variables that closures in it captured by reference.
    fn reachable(self, a: Accesses, val: u32) -> List[Held] {
        var out = self.val(val)
        if self.closures.is_empty() { return out }
        var seen = List[u32].new()
        var i = 0usize
        var todo = List[u32].new()
        for held in out { if self.of(held.loan).kind >= loans.CAPTURE { todo.push(a.path(self.of(held.loan).path).root) } }
        while i < todo.len() {
            let root = todo[i]
            i += 1
            if seen.contains(root) { continue }
            seen.push(root)
            for held in self.loans_of(a, root).into_iter() {
                if held.ended != NONE { continue }
                if self.of(held.loan).kind >= loans.CAPTURE { todo.push(a.path(self.of(held.loan).path).root) }
                let _ = loans.put(&out, held.loan, NONE)
            }
        }
        out
    }

    fn hits(self, a: Accesses, places: Slice[Target], held: Slice[Held]) -> u32 {
        for t in places { for h in held { if loans.is_in_way(a, t.place, t.weak, self.of(h.loan)) { return t.place } } }
        NONE
    }

    // Whether no argument is in reach of what an `inout` argument, an exclusive view or a closure can change.
    fn are_apart(inout self, h: Heads, body: Body, inout a: Accesses, args: Slice[Arg]) -> bool {
        if args.len() < 2 && self.closures.is_empty() { return true }
        for (i, arg) in args.iter().enumerate() {
            var targets = if arg.place == NONE { List[Target].new() } else { self.targets(h, body, &a, arg.place) }
            if arg.lend != NONE { for place in self.behind(&a, arg.lend).into_iter() { targets.push(Target(place: place, weak: false, ended: NONE)) } }
            // What closures in it can change, with the closure, and what else is exclusive.
            var (changed, exclusive) = (List[Loan].new(), List[Target].new())
            for held in self.reachable(a, arg.val).into_iter() {
                let loan = self.of(held.loan)
                if loan.kind & loans.CHANGES != 0 { changed.push(loan.clone()) }
                if loan.kind == loans.EXCLUSIVE { exclusive.push(Target(place: loan.path, weak: false, ended: NONE)) }
            }
            // `&g.value_mut()`: a closure that captured `g` still gets to what the hidden local points at.
            if arg.place != NONE && self.is_inout_place(h, body, a, a.path(arg.place).root) {
                for held in self.loans_of(a, a.path(arg.place).root).into_iter() {
                    let loan = self.of(held.loan)
                    if loan.kind == loans.EXCLUSIVE { exclusive.push(Target(place: loan.path, weak: false, ended: NONE)) }
                }
            }
            if targets.is_empty() && changed.is_empty() && exclusive.is_empty() { continue }
            for (k, other) in args.iter().enumerate() {
                let held = self.reachable(a, other.val)
                let own = if i == k { List[Held].new() } else { self.val(other.ptr) }
                if i != k {
                    var hit = self.hits(a, targets[..], held[..])
                    // The first target counts, whether a value or a pointer is in its way.
                    for t in targets {
                        if self.hits(a, [t][..], held[..]) != NONE || self.hits(a, [t][..], own[..]) != NONE {
                            hit = t.place
                            break
                        }
                    }
                    if hit != NONE {
                        let is_closure = held.iter().any(fn(h) => self.of(h.loan).kind >= loans.CAPTURE && targets.iter().any(fn(t) => t.place == hit && loans.is_in_way(a, t.place, t.weak, self.of(h.loan))))
                        return self.fail_from(if self.is_par { Wrong.ParShares } else if is_closure { Wrong.SharesWithClosure } else { Wrong.SharesArgument }, NONE, a.path(hit).root, 0, arg.at, other.at)
                    }
                }
                // The callee can run both closures, in any order.
                var found = NONE
                for h in held {
                    let loan = self.of(h.loan)
                    if loan.kind < loans.CAPTURE { continue }
                    if changed.iter().any(fn(c) => c.by != loan.by && loans.is_in_way(a, c.path, false, loan)) && (found == NONE || loans.is_path_before(a, loan.path, found)) { found = loan.path }
                }
                if found != NONE { return self.fail_from(Wrong.TwoClosures, NONE, a.path(found).root, 0, arg.at, other.at) }
                for h in held {
                    let loan = self.of(h.loan)
                    let is_hit = if loan.kind < loans.CAPTURE { changed.iter().any(fn(c) => loans.is_in_way(a, c.path, false, loan)) } else { false }
                    if is_hit && (found == NONE || loans.is_path_before(a, loan.path, found)) { found = loan.path }
                }
                if found == NONE { for h in own { if found == NONE && changed.iter().any(fn(c) => loans.is_in_way(a, c.path, false, self.of(h.loan))) { found = self.of(h.loan).path } } }
                if found == NONE {
                    for h in held {
                        let loan = self.of(h.loan)
                        if loan.kind >= loans.CAPTURE && loan.kind & loans.COPIED == 0 && self.hits(a, exclusive[..], [h][..]) != NONE && (found == NONE || loans.is_path_before(a, loan.path, found)) { found = loan.path }
                    }
                }
                if found != NONE { return self.fail_from(if self.is_par { Wrong.ParShares } else { Wrong.SharesWithClosure }, NONE, a.path(found).root, 0, arg.at, other.at) }
            }
        }
        true
    }
}
