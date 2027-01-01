// The check of loans: nothing uses a view after what it borrows from changed, moved or went away, and no call changes a value through
// one argument that another one views.
//
// It runs over the access list of a body that has no other error. A value with views holds loans: the paths that it borrows. An access
// that is in the way of a loan ends it, which is no error yet: that is only the use of a value with a loan that ended. So a view is
// alive until its last use, without a search for that use, as in Polonius and unlike the first check of Rust, which asks for each access
// what is used later.
//
// The state is one list of facts, "this holder has this loan, which ended for this reason or not", sorted by numbers. A branch copies
// it, a join merges two sorted lists, and a loop is read again until its start gains nothing. A loan is a number for a path and a kind.
// Most bodies have less than ten facts at a time, so a list is faster than a set for each variable.
//
// The signature of a function stands for its body; `reach.ks` says which views a type lets through. The type of a closure names its
// body, so a call of one runs the entries of the body on the state of the caller. Its parameters are then other names for what the
// caller gives. The body is also read once where the closure is made, as it may never run.
//
// Views are shared or exclusive. A view that is made of the view in `v` borrows from `*v`: if `v` is exclusive, using it again ends that
// loan. Reading a value ends the exclusive loans on it, and a change ends all of them. What a closure has by reference is a loan too,
// which only this closure may change.

use base.ids.NO_ROW
use base.names
use check.body.check_bodies
use check.borrow.access
use check.borrow.access.Accesses
use check.borrow.access.Act
use check.borrow.access.Step
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.ty.abilities.Answer
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.body.hir.Question
use check.borrow.locks
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.body.check_places
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.views
use check.ty.views.Views
use parse.tree.NONE

// The kinds of loans. Of a capture there is `CHANGES` too if the closure may change it, and the number of the closure in `by`.
pub comptime let SHARED: u32 = 0
pub comptime let EXCLUSIVE: u32 = 1
pub comptime let CAPTURE: u32 = 2
pub comptime let CHANGES: u32 = 4
// Of a capture whose value `[move x]` would copy, and of one where the closure has a copy without being told to keep it: a change ends
// that loan, and nothing else does.
comptime let TO_COPY: u32 = 8
pub comptime let COPIED: u32 = 16

// Longer paths are cut here, as a type that contains itself has paths without an end. The shorter one has more in it, never less.
comptime let MAX_STEPS: u32 = 8

@derive(Copy)
pub type Loan {
    pub path: u32,
    pub kind: u32,
    pub by: u32,
}

@derive(Copy)
type Ended {
    // The start of what it borrows from.
    source: u32,
    how: u32,
    // The node of the access that did it, or `NONE`.
    at: u32,
}

// A loan that something holds. `ended` is `NONE` or a number in `ends`.
@derive(Copy)
pub type Held {
    pub loan: u32,
    pub ended: u32,
}

// The holder is a local, or a value if it has the bit `VALUE`.
@derive(Copy)
type Fact {
    holder: u32,
    loan: u32,
    ended: u32,
}

comptime let VALUE: u32 = 0x8000_0000

// A place that an access gets to. If it is `weak`, that is through a view: only the views of what lies in it end.
@derive(Copy)
pub type Target {
    pub place: u32,
    pub weak: bool,
    pub ended: u32,
}

// Which loans lead to other places.
@derive(Copy, Eq)
enum Follow { None, Shared, All }

// What a local is another name for.
@derive(Copy, Eq)
pub enum Alias {
    No,
    // Whatever its own loans are of.
    Held,
    // The parameter of a closure: exactly these places, or some element of one of them.
    Exact, Element,
    // The parameter of a closure that runs on what is in a place. In there it is a variable of its own.
    Inside,
}

// Such a closure, while it runs.
type Running {
    param: u32,
    changes: bool,
    // The places that nothing else in it may get to.
    places: List[u32],
    // What the place held before.
    held: List[Held],
}

type Given {
    local: u32,
    to: List[Held],
}

// What a parameter of a closure gets.
pub type ForParam {
    pub alias: Alias,
    pub to: List[Held],
    pub held: List[Held],
}

// A body that is being read.
type Frame {
    // The number of the closure, or `NONE`.
    closure: u32,
    // Its own values have numbers below this one.
    limit: u32,
    exits: Option[List[Fact]],
    result: List[Held],
}

type Exits {
    breaks: Option[List[Fact]],
    next: Option[List[Fact]],
}

// What is known about a closure once its body was read.
type Known {
    // Its number in the list, the first one if its place is there several times, as in a `defer`.
    number: u32,
    made_in: u32,
    // It stores a view from elsewhere in what it has.
    keeps_views: bool,
    // Its result can be a view of a value of its own.
    lends: bool,
    // Whoever calls it can get a view from it, as its result or through an `inout` parameter.
    gives: bool,
    // The parameter whose view it stores, and where.
    kept: Option[(u32, u32)],
}

// A use of what the body of a `par for` has from outside.
@derive(Copy, Eq)
pub type Logged {
    pub place: u32,
    pub is_write: bool,
    pub at: u32,
}

pub type Loans {
    loans: List[Loan],
    ids: Map[u64, u32],
    ends: List[Ended],
    now: List[Fact],
    // Nothing gets here.
    pub gone: bool,
    frames: List[Frame],
    loops: List[Exits],
    // By local.
    names: List[Alias],
    given: List[Given],
    running: List[Running],
    pub closures: List[Known],
    // The closure of each local, or `NONE`.
    owners: List[u32],
    // The closure that is read on its own.
    pub alone: u32,
    pub error: Option[BodyError],
    // The node of the access that is read.
    pub at: u32,
    // The values that hold a lock, each with its kind, and the first frame whose locks count.
    pub locks: List[(u32, u32)],
    pub lock_frame: usize,
    // The body is that of the `drop` of a type of the program.
    pub in_drop: bool,
    // The uses of the first `logs` locals are noted in `log`.
    pub logs: u32,
    pub log: List[Logged],
    // The call that is read is a `par for`.
    pub is_par: bool,
}

// ---- lists ----

// Adds a loan. `true` if there is something new.
pub fn put(inout to: List[Held], loan: u32, ended: u32) -> bool {
    var i = 0usize
    while i < to.len() && to[i].loan < loan { i += 1 }
    if i < to.len() && to[i].loan == loan {
        if to[i].ended != NONE || ended == NONE { return false }
        to[i].ended = ended
        return true
    }
    if i <= to.len() { to.insert(i, Held(loan: loan, ended: ended)) }
    true
}

pub fn put_all(inout to: List[Held], from: Slice[Held]) -> bool {
    var grew = false
    for held in from { grew |= put(&to, held.loan, held.ended) }
    grew
}

// The same for one that has not ended, whatever was known about it.
pub fn renew(inout to: List[Held], loan: u32) {
    let _ = put(&to, loan, NONE)
    for i in 0..to.len() { if to[i].loan == loan { to[i].ended = NONE } }
}

fn is_before(a: Fact, holder: u32, loan: u32) -> bool {
    a.holder < holder || (a.holder == holder && a.loan < loan)
}

// Where the first fact is that is not before this one.
fn find(facts: Slice[Fact], holder: u32, loan: u32) -> usize {
    var (from, to) = (0usize, facts.len())
    while from < to {
        let half = from + (to - from) / 2
        if is_before(facts[checked half], holder, loan) { from = half + 1 } else { to = half }
    }
    from
}

fn add(inout facts: List[Fact], new: Fact) -> bool {
    let i = find(facts[..], new.holder, new.loan)
    if i < facts.len() && facts[i].holder == new.holder && facts[i].loan == new.loan {
        if facts[i].ended != NONE || new.ended == NONE { return false }
        facts[i].ended = new.ended
        return true
    }
    if i <= facts.len() { facts.insert(i, new.clone()) }
    true
}

// Adds the facts of another way that leads to the same place.
fn join(inout into: List[Fact], other: Slice[Fact]) -> bool {
    var grew = false
    var at = 0usize
    for new in other {
        while at < into.len() && is_before(into[at], new.holder, new.loan) { at += 1 }
        if at < into.len() && into[at].holder == new.holder && into[at].loan == new.loan {
            if into[at].ended == NONE && new.ended != NONE {
                into[at].ended = new.ended
                grew = true
            }
            continue
        }
        if at <= into.len() { into.insert(at, new.clone()) }
        grew = true
    }
    grew
}

fn join_way(inout a: Option[List[Fact]], b: List[Fact]) {
    var known: Option[List[Fact]] = None
    swap(&known, &a)
    var all = (move known).unwrap_or(List.new())
    let _ = join(&all, b[..])
    a = Some(move all)
}

// ---- paths ----

fn has_view(a: Accesses, path: u32, from: u32) -> bool {
    var at = a.path(path)
    while at.depth > from {
        if at.step == Step.Deref { return true }
        at = a.path(at.up)
    }
    false
}

pub fn is_element(step: Step) -> bool {
    step == Step.Any || step == Step.Own || step == Step.Current || step == Step.NotCurrent
}

// Whether two steps from the same place can lead to the same storage.
pub fn may_be_same(a: access.Path, b: access.Path) -> bool {
    if is_element(a.step) && is_element(b.step) {
        let is_other = (a.step == Step.Current && b.step == Step.NotCurrent) || (a.step == Step.NotCurrent && b.step == Step.Current)
        return !is_other || a.number != b.number
    }
    a.step == b.step && a.number == b.number
}

// Whether an access of `place` is in the way of a loan.
pub fn is_in_way(a: Accesses, place: u32, weak: bool, of: Loan) -> bool {
    let (lent, used) = (a.path(of.path), a.path(place))
    if lent.root != used.root { return false }
    let start = a.path(lent.root).step
    if start == Step.Caller || start == Step.Behind { return false }
    var (x, y) = (of.path, place)
    while a.path(x).depth > used.depth { x = a.path(x).up }
    while a.path(y).depth > lent.depth { y = a.path(y).up }
    // How many steps they share.
    var same = a.path(x).depth
    while x != y {
        if !may_be_same(a.path(x), a.path(y)) { same = a.path(x).depth - 1 }
        x = a.path(x).up
        y = a.path(y).up
    }
    // What a view points at does not change with the variable that holds the view.
    if used.depth == same { return !has_view(a, of.path, same) }
    if weak { return false }
    if lent.depth == same { return of.kind >= CAPTURE || !has_view(a, place, same) }
    // `*v` stands for all that the views in `v` point at.
    (lent.depth == same + 1 && lent.step == Step.Deref && has_view(a, place, same)) || (used.depth == same + 1 && used.step == Step.Deref && has_view(a, of.path, same))
}

// The steps of `path` behind the first `from` ones, from `base` on.
fn append(inout a: Accesses, base: u32, path: u32, from: u32, weak: bool) -> u32 {
    let of = a.path(path)
    if of.depth <= from { return base }
    let up = append(&a, base, of.up, from, weak)
    if a.path(up).depth >= MAX_STEPS { return up }
    // Element `i` of a view need not be element `i` of what it points into.
    if weak && is_element(of.step) { a.join(up, Step.Any, 0) } else { a.join(up, of.step, of.number) }
}

fn cut(a: Accesses, path: u32) -> u32 {
    var at = path
    while a.path(at).depth > MAX_STEPS { at = a.path(at).up }
    at
}

fn rank(step: Step) -> u32 {
    match step {
        Step.Local => 0,
        Step.Temp => 1,
        Step.Caller => 2,
        Step.Behind => 3,
        Step.Field => 4,
        Step.Any => 5,
        Step.Own => 6,
        Step.Current => 7,
        Step.NotCurrent => 8,
        Step.Len => 9,
        Step.Deref => 10,
    }
}

// The order in which errors name what they are about: by the start, and then step by step.
pub fn is_path_before(a: Accesses, x: u32, y: u32) -> bool {
    var (p, q) = (x, y)
    while a.path(p).depth > a.path(y).depth { p = a.path(p).up }
    while a.path(q).depth > a.path(x).depth { q = a.path(q).up }
    if p == q { return a.path(x).depth < a.path(y).depth }
    while a.path(p).depth > 0 && a.path(p).up != a.path(q).up {
        p = a.path(p).up
        q = a.path(q).up
    }
    let (m, n) = (a.path(p), a.path(q))
    if m.step == n.step { m.number < n.number } else { rank(m.step) < rank(n.step) }
}

impl Loans {
    pub fn new() -> Loans {
        Loans(
            loans: List.new(), ids: Map.new(), ends: List.new(), now: List.new(), gone: false, frames: List.new(), loops: List.new(), names: List.new(),
            given: List.new(), running: List.new(), closures: List.new(), owners: List.new(), alone: NONE, error: None,
            at: NONE, locks: List.new(), lock_frame: 0, in_drop: false, logs: 0, log: List.new(), is_par: false,
        )
    }

    pub fn check(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views) -> bool {
        self.loans.clear()
        self.ids.clear()
        self.ends.clear()
        self.now.clear()
        self.gone = false
        self.frames.clear()
        self.loops.clear()
        self.names.clear()
        self.given.clear()
        self.running.clear()
        self.closures.clear()
        self.owners.clear()
        self.alone = NONE
        self.error = None
        self.locks.clear()
        self.lock_frame = 0
        self.log.clear()
        let count = body.locals.len() + a.hidden.len()
        for _ in 0..count { self.names.push(Alias.No) }
        if !a.closures.is_empty() {
            for _ in 0..count { self.owners.push(NONE) }
            // Those of a closure in another one come later.
            for (i, of) in a.closures.iter().enumerate() {
                // One in a `defer` is there for each way out, and only the first one is read.
                if a.closures[checked ..i].iter().any(fn(c) => c.node == of.node) { continue }
                let last = body.number(body.node(of.node).b + 1)
                for local in of.param - of.count..last { if local.to_usize() < count { self.owners[checked local.to_usize()] = i.wrapping_to_u32() } }
                for hidden in of.hidden_from..of.hidden_to {
                    let at = body.locals.len() + hidden.to_usize()
                    if at < count { self.owners[checked at] = i.wrapping_to_u32() }
                }
            }
            for i in 0..body.params { self.mark(&h, s, body, &a, &v, i, Step.Caller) }
        }
        self.frames.push(Frame(closure: NONE, limit: a.count, exits: None, result: List.new()))
        let _ = self.run(&h, s, body, &a, &v, 0, a.entries.len())
        self.error.is_none()
    }

    // Gives the views in a parameter a loan, so that one without a loan is known to be of a constant.
    fn mark(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, local: u32, step: Step) {
        if !v.holds_view(&h, s, body.locals[checked local.to_usize()].ty) { return }
        let path = a.start(step, local)
        let loan = self.loan(path, SHARED, 0)
        self.set(local, [Held(loan: loan, ended: NONE)][..])
    }

    // ---- facts ----

    pub fn loan(inout self, path: u32, kind: u32, by: u32) -> u32 {
        let key = path.to_u64() << 32u64 | (kind | by << 5u32).to_u64()
        match self.ids.get(key) {
            Some(id) => return id,
            None => {}
        }
        let id = self.loans.len().wrapping_to_u32()
        self.loans.push(Loan(path: path, kind: kind, by: by))
        let _ = self.ids.insert(key, id)
        id
    }

    pub fn of(self, loan: u32) -> Loan {
        self.loans[checked loan.to_usize()]
    }

    // What a holder has.
    fn held(self, holder: u32) -> List[Held] {
        var out = List[Held].new()
        var at = find(self.now[..], holder, 0)
        while at < self.now.len() && self.now[at].holder == holder {
            out.push(Held(loan: self.now[at].loan, ended: self.now[at].ended))
            at += 1
        }
        out
    }

    pub fn val(self, id: u32) -> List[Held] {
        if id == NONE { List.new() } else { self.held(id | VALUE) }
    }

    fn set(inout self, holder: u32, held: Slice[Held]) {
        let from = find(self.now[..], holder, 0)
        var to = from
        while to < self.now.len() && self.now[to].holder == holder { to += 1 }
        if from == to && held.is_empty() { return }
        var rest = List[Fact].new()
        rest.extend_from_slice(self.now[checked to..])
        self.now.truncate(from)
        for h in held { self.now.push(Fact(holder: holder, loan: h.loan, ended: h.ended)) }
        self.now.extend_from_slice(rest[..])
    }

    pub fn forget(inout self, holder: u32) {
        self.now.retain(fn(fact) => fact.holder != holder)
    }

    pub fn set_val(inout self, id: u32, held: Slice[Held]) {
        if id != NONE { self.set(id | VALUE, held) }
    }

    // Adds loans to what a local holds.
    pub fn give(inout self, local: u32, held: Slice[Held]) {
        for h in held { let _ = add(&self.now, Fact(holder: local, loan: h.loan, ended: h.ended)) }
    }

    // ---- names ----

    pub fn alias(self, a: Accesses, root: u32) -> Alias {
        let of = a.path(root)
        if of.step == Step.Local && of.number.to_usize() < self.names.len() { self.names[checked of.number.to_usize()] } else { Alias.No }
    }

    // What the parameter `local` of a closure stands for.
    pub fn given_to(self, local: u32) -> List[Held] {
        for g in self.given { if g.local == local { return g.to.clone() } }
        List.new()
    }

    // All that the value in `root` may borrow from, also through views that others stored in it.
    pub fn loans_of(self, a: Accesses, root: u32) -> List[Held] {
        let of = a.path(root)
        if of.step != Step.Local { return List.new() }
        var out = self.held(of.number)
        let alias = self.alias(a, root)
        if alias == Alias.Exact || alias == Alias.Element {
            for held in self.given_to(of.number).into_iter() {
                let from = a.path(self.of(held.loan).path).root
                if from != root { let _ = put_all(&out, self.loans_of(a, from)[..]) }
            }
        }
        out
    }

    // The type of a local, also of one that keeps the result of a call.
    fn type_of(self, body: Body, a: Accesses, local: u32) -> u32 {
        let i = local.to_usize()
        if i < body.locals.len() { body.locals[i].ty } else { body.node(a.hidden[checked i - body.locals.len()]).ty }
    }

    // Whether it keeps the place that a call with the type `inout T` returned.
    pub fn is_inout_place(self, h: Heads, body: Body, a: Accesses, root: u32) -> bool {
        let of = a.path(root)
        of.step == Step.Local && h.pool.item(self.type_of(body, a, of.number)).kind == Kind.InoutPlace
    }

    // ---- places ----

    fn through(self, inout a: Accesses, to: Slice[Held], is_part: bool, path: u32, from: u32, weak: bool, follow: Follow, inout out: List[Target]) {
        for held in to {
            let loan = self.of(held.loan)
            if loan.kind >= CAPTURE { continue }
            if weak && !is_part && follow != Follow.All && (follow == Follow.None || loan.kind != SHARED) { continue }
            let base = if is_part && a.path(loan.path).depth < MAX_STEPS { a.join(loan.path, Step.Any, 0) } else { loan.path }
            let place = append(&a, base, path, from, weak)
            out.push(Target(place: place, weak: weak, ended: held.ended))
        }
    }

    // The storage that a path leads to: its own place, and what the views behind its last step point into.
    fn reach(self, inout a: Accesses, path: u32, follow: Follow) -> List[Target] {
        var out = List[Target].new()
        let of = a.path(path)
        let alias = self.alias(a, of.root)
        var at = path
        while a.path(at).depth > 0 && a.path(at).step != Step.Deref { at = a.path(at).up }
        let behind = a.path(at).depth
        if behind > 0 {
            if alias == Alias.Exact {
                let to = self.given_to(a.path(of.root).number)
                self.through(&a, to[..], false, path, 0, false, follow, &out)
            } else {
                out.push(Target(place: cut(a, path), weak: false, ended: NONE))
            }
            let to = self.loans_of(a, of.root)
            self.through(&a, to[..], false, path, behind, true, follow, &out)
            return out
        }
        match alias {
            Alias.No => out.push(Target(place: cut(a, path), weak: false, ended: NONE)),
            Alias.Inside => out.push(Target(place: cut(a, path), weak: false, ended: NONE)),
            Alias.Held => {
                let to = self.loans_of(a, of.root)
                self.through(&a, to[..], false, path, 0, true, follow, &out)
            }
            _ => {
                let to = self.given_to(a.path(of.root).number)
                let is_part = alias == Alias.Element
                self.through(&a, to[..], is_part, path, 0, is_part, follow, &out)
            }
        }
        out
    }

    // The same for an access. What is behind an exclusive view needs no other name, as nothing else may use it. That also goes for an
    // `inout` place that a call returned: its shared loans are what the owner borrows from, and it never writes there.
    pub fn targets(self, h: Heads, body: Body, inout a: Accesses, path: u32) -> List[Target] {
        var out = self.reach(&a, path, Follow.Shared)
        if self.is_inout_place(h, body, a, a.path(path).root) { out.retain(fn(t) => !t.weak) }
        out
    }

    fn view_of(inout self, inout a: Accesses, path: u32, kind: u32) -> List[Held] {
        var out = List[Held].new()
        for t in self.reach(&a, path, Follow.All).into_iter() {
            let loan = self.loan(t.place, kind, 0)
            // Two ways to one place: the last one counts.
            if t.ended == NONE { renew(&out, loan) } else { let _ = put(&out, loan, t.ended) }
        }
        out
    }

    // The places `*path`: what the views stored in `path` point at.
    pub fn behind(self, inout a: Accesses, path: u32) -> List[u32] {
        var out = List[u32].new()
        let at = a.join(path, Step.Deref, 0)
        for t in self.reach(&a, at, Follow.None).into_iter() { if !t.weak { out.push(t.place) } }
        out
    }

    // The value at `place` is replaced or dies, so `*place` names nothing any more. The views that were made of it also hold its loans.
    pub fn forget_behind(inout self, a: Accesses, place: u32) {
        var kept = 0usize
        for i in 0..self.now.len() {
            let fact = self.now[checked i]
            let path = self.of(fact.loan).path
            if fact.ended == NONE && is_behind(a, path, place) { continue }
            self.now[checked kept] = fact
            kept += 1
        }
        self.now.truncate(kept)
    }

    // Makes `val` the only copy of the exclusive view in `path` that may be used.
    pub fn lend(inout self, inout a: Accesses, path: u32, val: u32) {
        let places = self.behind(&a, path)
        if self.logs > 0 { for place in places { self.note(a, place, true) } }
        for place in places { self.end(a, place, false, mistakes.USED) }
        var held = self.val(val)
        for place in places {
            let shared = self.loan(place, SHARED, 0)
            held.retain(fn(h) => h.loan != shared)
            let loan = self.loan(place, EXCLUSIVE, 0)
            renew(&held, loan)
        }
        self.set_val(val, held[..])
    }

    // Notes a use of a place, if it is in one of the locals that the body of a `par for` has from outside.
    fn note(inout self, a: Accesses, place: u32, is_write: bool) {
        let root = a.path(a.path(place).root)
        if root.step != Step.Local || root.number >= self.logs { return }
        let new = Logged(place: place, is_write: is_write, at: self.at)
        if !self.log.contains(new) { self.log.push(new.clone()) }
    }

    pub fn note_all(inout self, h: Heads, body: Body, inout a: Accesses, path: u32, is_write: bool) {
        if self.logs == 0 { return }
        for t in self.targets(h, body, &a, path).into_iter() { self.note(a, t.place, is_write) }
    }

    // ---- ends of loans ----

    // The closures whose body is being read or that it stands in.
    fn is_around(self, closure: u32) -> bool {
        var at = self.frames[checked self.frames.len() - 1].closure
        while at != NONE {
            if at == closure { return true }
            at = self.made_in(at)
        }
        false
    }

    fn made_in(self, closure: u32) -> u32 {
        for known in self.closures { if known.number == closure { return known.made_in } }
        NONE
    }

    // Ends each loan that an access of `place` is in the way of.
    pub fn end(inout self, a: Accesses, place: u32, weak: bool, how: u32) {
        var (end, outside) = (NONE, NONE)
        for i in 0..self.now.len() {
            if self.now[checked i].ended != NONE { continue }
            let loan = self.of(self.now[checked i].loan)
            if !is_in_way(a, place, weak, loan) { continue }
            if loan.kind >= CAPTURE {
                if how == mistakes.USED || (loan.kind & COPIED != 0 && how != mistakes.CHANGED) { continue }
                if how == mistakes.CHANGED {
                    if self.is_around(loan.by) { continue }
                    if loan.kind & (TO_COPY | COPIED) != 0 {
                        self.now[checked i].ended = self.new_end(a, place, mistakes.CHANGED_COPY)
                        continue
                    }
                    if outside == NONE { outside = self.new_end(a, place, mistakes.CHANGED_OUTSIDE) }
                    self.now[checked i].ended = outside
                    continue
                }
            }
            if end == NONE { end = self.new_end(a, place, how) }
            self.now[checked i].ended = end
        }
    }

    pub fn new_end(inout self, a: Accesses, place: u32, how: u32) -> u32 {
        self.ends.push(Ended(source: a.path(place).root, how: how, at: self.at))
        (self.ends.len() - 1).wrapping_to_u32()
    }

    // A read ends the exclusive loans.
    fn end_exclusive(inout self, h: Heads, body: Body, inout a: Accesses, path: u32) {
        if !self.now.iter().any(fn(fact) => fact.ended == NONE && self.of(fact.loan).kind == EXCLUSIVE) { return }
        for t in self.targets(h, body, &a, path).into_iter() {
            if t.weak { continue }
            var end = NONE
            for i in 0..self.now.len() {
                let loan = self.of(self.now[checked i].loan)
                if self.now[checked i].ended != NONE || loan.kind != EXCLUSIVE || !is_in_way(a, t.place, false, loan) { continue }
                if end == NONE { end = self.new_end(a, t.place, mistakes.USED) }
                self.now[checked i].ended = end
            }
        }
    }

    // The value in a local or in no place dies or moves away, with the closures in it and what these own.
    fn end_value(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, root: u32, ty: u32, how: u32) {
        self.end(a, root, false, how)
        self.forget_behind(a, root)
        if self.closures.is_empty() { return }
        var owned = List[u32].new()
        self.closures_in(&h, s, body, a, ty, &owned)
        for closure in owned {
            let of = a.closures[checked closure.to_usize()]
            for i in of.first..of.first + of.count {
                let capture = a.captures[checked i.to_usize()]
                if !capture.is_own { continue }
                let at = a.local(capture.local)
                self.end(a, at, false, how)
                self.forget_behind(a, at)
            }
        }
    }

    pub fn change(inout self, h: Heads, body: Body, inout a: Accesses, path: u32, at: u32) -> bool {
        for t in self.targets(h, body, &a, path).into_iter() {
            if !self.may_change(body, a, t, at) { return false }
            self.end(a, t.place, t.weak, mistakes.CHANGED)
        }
        true
    }

    // Whether no other closure that runs has captured what changes.
    fn may_change(inout self, body: Body, a: Accesses, t: Target, at: u32) -> bool {
        if self.frames.len() == 1 { return true }
        let root = a.path(t.place).root
        for i in 0..self.frames.len() {
            let closure = self.frames[i].closure
            if closure == NONE || self.is_around(closure) { continue }
            let of = a.closures[checked closure.to_usize()]
            for k in of.first..of.first + of.count {
                let capture = a.captures[checked k.to_usize()]
                if capture.is_own {
                    if a.path(root).step == Step.Local && self.copied_from(body, capture) == a.path(root).number && is_in_way(a, t.place, t.weak, Loan(path: root, kind: CAPTURE, by: closure)) {
                        return self.fail_at(Wrong.ChangesCaptured, NONE, root, 0, at)
                    }
                    continue
                }
                if a.path(capture.path).root != root { continue }
                for (path, _) in capture_paths(body, a, of, capture).into_iter() {
                    if is_in_way(a, t.place, t.weak, Loan(path: path, kind: CAPTURE, by: closure)) {
                        return self.fail_at(Wrong.ChangesCaptured, NONE, root, 0, at)
                    }
                }
            }
        }
        true
    }

    // Adds loans to all that `path` may store into.
    pub fn store_into(inout self, inout a: Accesses, path: u32, held: Slice[Held]) {
        if held.is_empty() { return }
        self.give_root(a, a.path(path).root, held)
        for t in self.reach(&a, path, Follow.Shared).into_iter() { self.give_root(a, a.path(t.place).root, held) }
    }

    fn give_root(inout self, a: Accesses, root: u32, held: Slice[Held]) {
        if a.path(root).step == Step.Local { self.give(a.path(root).number, held) }
    }

    // `stored` was written through the exclusive views in `views`: what they borrow from holds it from now on.
    pub fn store_behind(inout self, a: Accesses, views: Slice[Held], stored: Slice[Held]) {
        if stored.is_empty() { return }
        let shared = self.with_kind(stored, SHARED)
        for held in views {
            let loan = self.of(held.loan)
            if loan.kind != EXCLUSIVE { continue }
            let root = a.path(loan.path).root
            var new = List[Held].new()
            // Without copies of what is there already.
            for h in shared { if a.path(self.of(h.loan).path).root != root { new.push(h.clone()) } }
            self.give_root(a, root, new[..])
        }
    }

    // The loans, those of views all with one kind.
    pub fn with_kind(inout self, held: Slice[Held], kind: u32) -> List[Held] {
        var out = List[Held].new()
        for h in held {
            let loan = self.of(h.loan)
            let id = if loan.kind < CAPTURE { self.loan(loan.path, kind, 0) } else { h.loan }
            let _ = put(&out, id, h.ended)
        }
        out
    }

    // ---- errors ----

    fn who(self, h: Heads, body: Body, a: Accesses, root: u32) -> (u32, u32) {
        let of = a.path(root)
        if of.step == Step.Temp { return (mistakes.A_VALUE, names.NO_NAME) }
        if of.step != Step.Local { return (mistakes.A_PARAM, names.NO_NAME) }
        let i = of.number.to_usize()
        var ty = NONE
        var node = NONE
        if i < body.locals.len() {
            if body.locals[i].name != names.NO_NAME { return (mistakes.A_NAME, body.locals[i].name) }
            ty = body.locals[i].ty
            // One that keeps a place to use it again.
            if check_types.is_place(h.pool.item(ty).kind) {
                for n in body.nodes { if n.op == Op.Let && n.a == of.number { node = n.b } }
            }
        } else {
            node = a.hidden[checked i - body.locals.len()]
            ty = body.node(node).ty
            if !check_types.is_place(h.pool.item(ty).kind) {
                let is_receiver = body.nodes.iter().any(fn(n) => n.op == Op.CallPlace && n.a == node && n.b == hir.IS_RECEIVER)
                return (if is_receiver { mistakes.A_RECEIVER } else { mistakes.A_HIDDEN }, names.NO_NAME)
            }
        }
        if node == NONE { return (mistakes.A_HIDDEN, names.NO_NAME) }
        let call = body.node(node)
        if call.op == Op.Call && h.decls.rows[checked h.pool.item(call.a).row()].name != names.VALUE { return (mistakes.A_PLACE, h.decls.rows[checked h.pool.item(call.a).row()].name) }
        let is_element = body.nodes.iter().any(fn(n) => n.op == Op.Deref && n.a == node && n.b == check_places.IS_ELEMENT)
        (if is_element { mistakes.AN_ELEMENT } else { mistakes.A_PLACE }, names.NO_NAME)
    }

    // An error at a node. `user` and `source` are roots of paths, or `NONE`; who they are is found when it is reported.
    pub fn fail_at(inout self, kind: Wrong, user: u32, source: u32, number: u32, at: u32) -> bool {
        self.fail_from(kind, user, source, number, at, at)
    }

    pub fn fail_from(inout self, kind: Wrong, user: u32, source: u32, number: u32, from: u32, to: u32) -> bool {
        // Their tokens are looked up when it is reported.
        var e = BodyError.new(kind, if from == access.WHOLE { NONE } else { from }, to)
        e.name = user
        e.other = source
        e.number = number
        self.error = Some(e)
        false
    }

    // Of loans that ended, the one that an error names.
    fn first_end(self, a: Accesses, held: Slice[Held]) -> u32 {
        var found = NONE
        for (i, h) in held.iter().enumerate() {
            if h.ended == NONE { continue }
            if found == NONE {
                found = i.wrapping_to_u32()
                continue
            }
            let (x, y) = (self.of(h.loan), self.of(held[checked found.to_usize()].loan))
            if is_path_before(a, x.path, y.path) || (x.path == y.path && x.kind < y.kind) { found = i.wrapping_to_u32() }
        }
        if found == NONE { NONE } else { held[checked found.to_usize()].ended }
    }

    // Whether all loans are good, or else an error for the use of `user`, the start of a path or `NONE`.
    pub fn is_good(inout self, a: Accesses, user: u32, held: Slice[Held], at: u32) -> bool {
        let end = self.first_end(a, held)
        if end == NONE { return true }
        let of = self.ends[checked end.to_usize()]
        self.fail_at(Wrong.StaleView, user, of.source, of.how, at)
    }

    // The value in `root` is dropped, and its `drop` looks through the views in it.
    pub fn is_drop_good(inout self, h: Heads, s: Sources, body: Body, a: Accesses, root: u32, at: u32) -> bool {
        if a.path(root).step == Step.Local && runs_tasks(h, s, self.type_of(body, a, a.path(root).number)) { return self.is_task_good(a, root, at) }
        let end = self.first_end(a, self.loans_of(a, root)[..])
        if end == NONE { return true }
        let of = self.ends[checked end.to_usize()]
        self.fail_at(Wrong.DropsStale, root, of.source, of.how, at)
    }

    // The first local or value that holds a lock in a body that runs now, but for the local `unlocked`: the start of its path or `NONE`,
    // and the kind of lock or `NONE`.
    pub fn held_lock(self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, unlocked: u32) -> (u32, u32) {
        var last = NONE
        for fact in self.now {
            if fact.holder == last || fact.holder == unlocked { continue }
            last = fact.holder
            if fact.holder & VALUE != 0 {
                let val = fact.holder & !VALUE
                for lock in self.locks { if lock.0 == val && self.runs_now(a, val, true) { return (NONE, lock.1) } }
                continue
            }
            let kind = locks.lock_in(&h, s, self.type_of(body, a, fact.holder))
            if kind != NONE && self.runs_now(a, fact.holder, false) { return (a.local(fact.holder), kind) }
        }
        (NONE, NONE)
    }

    // Whether a local or value belongs to one of the bodies around the call, up to the one that is read on its own.
    fn runs_now(self, a: Accesses, id: u32, is_val: bool) -> bool {
        var owner = if is_val || self.owners.is_empty() { NONE } else { self.owners[checked id.to_usize()] }
        if is_val {
            // The innermost closure that made the value comes last.
            for (i, of) in a.closures.iter().enumerate() { if id >= of.vals_from && id < of.vals_to { owner = i.wrapping_to_u32() } }
        }
        self.frames[checked self.lock_frame..].iter().any(fn(frame) => frame.closure == owner)
    }

    // Nothing that the running tasks of the scope in `root` can see may have changed since they started.
    fn is_task_good(inout self, a: Accesses, root: u32, at: u32) -> bool {
        let end = self.first_end(a, self.loans_of(a, root)[..])
        if end == NONE { return true }
        let of = self.ends[checked end.to_usize()]
        self.fail_at(Wrong.TaskSees, NONE, of.source, of.how, if of.at != NONE { of.at } else { at })
    }

    // Unlike a closure that is called later, a running task must not see that what it captured changes. What it has a copy of may
    // change: it is not called again.
    pub fn seen_by_task(inout self, held: Slice[Held]) -> List[Held] {
        var out = List[Held].new()
        for h in held {
            let loan = self.of(h.loan)
            if loan.kind & COPIED != 0 { continue }
            let id = if loan.kind >= CAPTURE { self.loan(loan.path, SHARED, 0) } else { h.loan }
            let _ = put(&out, id, h.ended)
        }
        out
    }

    // A view that leaves the function may only borrow from what stays. `out` is where it is left, or `NONE`.
    fn may_leave(inout self, a: Accesses, out: u32, held: Slice[Held], at: u32) -> bool {
        let end = self.first_end(a, held)
        if end == NONE { return true }
        let of = self.ends[checked end.to_usize()]
        self.fail_at(if of.how == mistakes.DROPPED { Wrong.LeavesView } else { Wrong.StaleView }, out, of.source, of.how, at)
    }

    // ---- reading ----

    // Reads the entries from `from` up to `to`. `false` ends it with an error.
    pub fn run(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, from: usize, to: usize) -> bool {
        var at = from
        while at < to && !self.gone {
            let e = a.entries[checked at]
            at += 1
            if e.at != NONE { self.at = e.at }
            let is_right = match e.act {
                Act.Read => self.use_of(&h, s, body, &a, &v, e),
                Act.Modify => self.use_of(&h, s, body, &a, &v, e),
                Act.Consume => self.use_of(&h, s, body, &a, &v, e),
                Act.Borrow => {
                    let held = self.view_of(&a, e.a, SHARED)
                    self.set_val(e.b, held[..])
                    true
                }
                Act.BorrowMut => {
                    let held = self.view_of(&a, e.a, EXCLUSIVE)
                    self.set_val(e.b, held[..])
                    true
                }
                Act.Lend => {
                    self.lend(&a, e.a, e.b)
                    true
                }
                Act.Derive => {
                    var held = List[Held].new()
                    for i in 0..a.list(e.a).len() { let _ = put_all(&held, self.val(a.list(e.a)[checked i])[..]) }
                    self.set_val(e.b, held[..])
                    true
                }
                Act.Bind => {
                    self.set(e.a, self.val(e.b)[..])
                    true
                }
                Act.BindRef => {
                    self.names[checked e.a.to_usize()] = Alias.Held
                    self.set(e.a, self.val(e.b)[..])
                    true
                }
                Act.Store => {
                    self.store(h, body, &a, e)
                    true
                }
                Act.ToBox => self.escape(&h, s, body, a, &v, e, false),
                Act.ToThread => self.escape(&h, s, body, a, &v, e, true),
                Act.Closure => {
                    at = a.closures[checked e.a.to_usize()].end.to_usize() + 1
                    self.closure(&h, s, body, &a, &v, e)
                }
                Act.Call => {
                    let of = a.calls[checked e.a.to_usize()]
                    self.call(&h, s, body, &a, &v, of, e.b, e.at)
                },
                Act.ParFor => {
                    let of = a.calls[checked e.a.to_usize()]
                    self.is_par = true
                    let is_right = self.call(&h, s, body, &a, &v, of, NONE, e.at)
                    self.is_par = false
                    is_right
                }
                Act.Held => {
                    let end = self.first_end(a, self.val(e.a)[..])
                    if end == NONE { true } else {
                        let of = self.ends[checked end.to_usize()]
                        self.fail_at(Wrong.StaleLoop, NONE, of.source, of.how, e.at)
                    }
                }
                Act.Drop => !v.drop_looks(&h, s, e.c) || self.is_good(a, NONE, self.val(e.a)[..], e.at),
                Act.Registered => {
                    at = e.a.to_usize()
                    true
                }
                Act.Branch => {
                    let first = at
                    at = e.a.to_usize()
                    self.branch(&h, s, body, &a, &v, first)
                }
                Act.Loop => {
                    let first = at
                    at = e.a.to_usize()
                    self.loop_of(&h, s, body, &a, &v, first, at - 1)
                }
                Act.Break => {
                    let i = self.loops.len() - 1
                    join_way(&self.loops[checked i].breaks, self.now)
                    self.gone = true
                    true
                }
                Act.Continue => {
                    let i = self.loops.len() - 1
                    join_way(&self.loops[checked i].next, self.now)
                    self.gone = true
                    true
                }
                Act.End => self.end_local(&h, s, body, &a, &v, e),
                Act.EndTemps => {
                    self.end_temps(a, e.a, e.b)
                    true
                }
                Act.Exit => self.exit(&h, s, body, &a, &v, e),
                Act.Inside => self.inside(&h, s, body, &a, &v, e),
                Act.Spawn => {
                    let held = self.seen_by_task(self.val(e.b)[..])
                    self.store_into(&a, e.a, held[..])
                    true
                }
                _ => true,
            }
            if !is_right { return false }
        }
        true
    }

    fn use_of(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, e: access.Entry) -> bool {
        let of = a.path(e.a)
        let root = of.root
        let is_read = e.act != Act.Modify && v.is_tracked(&h, s, e.c)
        if !self.is_outside(h, body, &a, e.a, e.act != Act.Read, e.at) { return false }
        self.note_all(h, body, &a, e.a, e.act != Act.Read)
        var out = List[Held].new()
        if is_read || a.is_through_view(e.a) || self.alias(a, root) == Alias.Held || self.alias(a, root) == Alias.Inside {
            let held = self.loans_of(a, root)
            if runs_tasks(h, s, e.c) && !self.is_task_good(a, root, e.at) { return false }
            if !self.is_good(a, if a.path(root).step == Step.Local { root } else { NONE }, held[..], e.at) { return false }
            if is_read {
                out = move held
                if e.act == Act.Read && v.is_exclusive(&h, s, e.c) {
                    for place in self.behind(&a, e.a).into_iter() {
                        let loan = self.loan(place, SHARED, 0)
                        renew(&out, loan)
                    }
                }
            }
        }
        if e.act == Act.Read {
            self.end_exclusive(h, body, &a, e.a)
        } else if e.act == Act.Modify {
            // The old value is dropped.
            if v.drop_looks(&h, s, e.c) && !self.is_drop_good(h, s, body, a, root, e.at) { return false }
            if !self.change(h, body, &a, e.a, e.at) { return false }
        } else if of.depth == 0 {
            self.end_value(&h, s, body, &a, root, e.c, mistakes.MOVED)
            if a.path(root).step == Step.Local { self.forget(a.path(root).number) }
        } else {
            for t in self.targets(h, body, &a, e.a).into_iter() {
                self.end(a, t.place, t.weak, mistakes.MOVED)
                if !t.weak { self.forget_behind(a, t.place) }
            }
        }
        self.set_val(e.b, out[..])
        true
    }

    fn store(inout self, h: Heads, body: Body, inout a: Accesses, e: access.Entry) {
        for t in self.targets(h, body, &a, e.a).into_iter() { if !t.weak { self.forget_behind(a, t.place) } }
        let held = self.val(e.b)
        let of = a.path(e.a)
        let alias = self.alias(a, of.root)
        if alias == Alias.Held || a.is_through_view(e.a) {
            let views = self.loans_of(a, of.root)
            self.store_behind(a, views[..], held[..])
        }
        if of.depth == 0 && alias == Alias.No && of.step == Step.Local { self.set(of.number, held[..]) } else { self.store_into(&a, e.a, held[..]) }
    }

    fn branch(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, first: usize) -> bool {
        let before = self.now.clone()
        var after: Option[List[Fact]] = None
        var at = first
        while a.entries[checked at].act == Act.Arm {
            let next = a.entries[checked at].a.to_usize()
            // An arm that does nothing changes nothing.
            self.now = before.clone()
            self.gone = false
            if !self.run(&h, s, body, &a, &v, at + 1, next) { return false }
            at = next
            if !self.gone { join_way(&after, self.now) }
        }
        self.gone = after.is_none()
        self.now = after.unwrap_or(List.new())
        true
    }

    fn loop_of(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, first: usize, last: usize) -> bool {
        loop {
            var start = self.now.clone()
            self.loops.push(Exits(breaks: None, next: None))
            let is_right = self.run(&h, s, body, &a, &v, first, last)
            let exits = self.loops.pop().unwrap()
            if !is_right { return false }
            var grew = !self.gone && join(&start, self.now[..])
            match exits.next {
                Some(next) => { grew |= join(&start, next[..]) }
                None => {}
            }
            if !grew {
                self.gone = exits.breaks.is_none()
                self.now = (move exits.breaks).unwrap_or(List.new())
                return true
            }
            self.gone = false
            self.now = move start
        }
    }

    // The scope of a local ends.
    fn end_local(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, e: access.Entry) -> bool {
        // Nothing borrows from one that has no path.
        if self.now.is_empty() { return true }
        let ty = self.type_of(body, a, e.a)
        let root = a.local(e.a)
        let has_drop = e.a.to_usize() < body.locals.len() && body.locals[checked e.a.to_usize()].flags & hir.IS_LENT == 0
        if has_drop && v.drop_looks(&h, s, ty) && h.needs_drop(s, ty) == Answer.Yes && !self.is_drop_good(h, s, body, a, root, e.at) { return false }
        self.end_value(&h, s, body, &a, root, ty, mistakes.DROPPED)
        self.forget(e.a)
        true
    }

    fn end_temps(inout self, a: Accesses, from: u32, keep: u32) {
        let limit = self.frames[checked self.frames.len() - 1].limit
        var (kept, end) = (0usize, NONE)
        for i in 0..self.now.len() {
            var fact = self.now[checked i]
            if fact.holder & VALUE != 0 {
                let val = fact.holder & !VALUE
                if val >= from && val < limit && val != keep { continue }
            }
            let path = a.path(self.of(fact.loan).path)
            let root = a.path(path.root)
            if fact.ended == NONE && root.step == Step.Temp && root.number >= from && root.number < limit {
                if has_view(a, self.of(fact.loan).path, 0) { continue }
                if end == NONE { end = self.new_end(a, path.root, mistakes.DROPPED) }
                fact.ended = end
            }
            self.now[checked kept] = fact
            kept += 1
        }
        self.now.truncate(kept)
    }

    fn exit(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, e: access.Entry) -> bool {
        var result = List[Held].new()
        if e.a != NONE && v.holds_view(&h, s, e.c) {
            result = self.val(e.a)
            if !self.may_leave(a, NONE, result[..], e.at) { return false }
        }
        let i = self.frames.len() - 1
        let of = self.frames[checked i].closure
        let first = if of == NONE { 0u32 } else { a.closures[checked of.to_usize()].param }
        for local in first..first + (if of == NONE { body.params } else { a.closures[checked of.to_usize()].params }) {
            if runs_tasks(h, s, body.locals[checked local.to_usize()].ty) {
                let root = a.local(local)
                if !self.is_task_good(a, root, e.at) { return false }
            }
        }
        if self.frames[checked i].closure == NONE {
            for local in 0..body.params {
                let of = body.locals[checked local.to_usize()]
                if of.flags & hir.IS_INOUT == 0 && v.behind(&h, s, of.ty).is_empty() { continue }
                if local.to_usize() >= a.starts.len() || a.starts[checked local.to_usize()] == NONE { continue }
                let root = a.starts[checked local.to_usize()]
                if !self.may_leave(a, root, self.loans_of(a, root)[..], e.at) { return false }
            }
        } else {
            let closure = self.frames[checked i].closure
            self.leave_inside(&a, closure, &result)
            for held in result { if !self.is_inside(a, closure, self.of(held.loan).path) { let _ = put(&self.frames[checked i].result, held.loan, held.ended) } }
            join_way(&self.frames[checked i].exits, self.now)
        }
        self.gone = true
        true
    }

    // ---- closures ----

    // Whether a path starts at something that dies with one call of the closure.
    fn is_inside(self, a: Accesses, closure: u32, path: u32) -> bool {
        let root = a.path(a.path(path).root)
        let of = a.closures[checked closure.to_usize()]
        match root.step {
            Step.Local => self.is_own_local(a, closure, root.number),
            Step.Temp => root.number >= of.vals_from && root.number < of.vals_to,
            _ => false,
        }
    }

    // Whether a local is one of a closure that is made in `closure`, which has all of its entries.
    fn is_further_in(self, a: Accesses, closure: u32, local: u32) -> bool {
        let owner = self.owners[checked local.to_usize()]
        if owner == NONE || owner == closure { return false }
        let (of, inner) = (a.closures[checked closure.to_usize()], a.closures[checked owner.to_usize()])
        inner.start >= of.start && inner.end <= of.end
    }

    fn is_own_local(self, a: Accesses, closure: u32, local: u32) -> bool {
        let of = a.closures[checked closure.to_usize()]
        self.owners[checked local.to_usize()] == closure && !(local >= of.param - of.count && local < of.param)
    }

    // The closures in values of a type whose bodies are in the list.
    pub fn closures_in(self, inout h: Heads, s: Sources, body: Body, a: Accesses, ty: u32, inout out: List[u32]) {
        if self.closures.is_empty() { return }
        var seen = List[u32].new()
        self.closures_of(&h, s, body, a, ty, &seen, &out)
    }

    fn closures_of(self, inout h: Heads, s: Sources, body: Body, a: Accesses, ty: u32, inout seen: List[u32], inout out: List[u32]) {
        let item = h.pool.item(ty)
        if item.kind == Kind.Closure {
            for known in self.closures {
                if body.node(a.closures[checked known.number.to_usize()].node).ty == ty && !out.contains(known.number) { out.push(known.number) }
            }
            return
        }
        if item.kind != Kind.Array && item.kind != Kind.Tuple && item.kind != Kind.Declared { return }
        if seen.contains(ty) { return }
        seen.push(ty)
        var parts = List[u32].new()
        views.parts_of(&h, s, ty, &parts)
        for part in parts { self.closures_of(&h, s, body, a, part, &seen, &out) }
    }

    // Whether whoever calls the closure can get a view from it.
    pub fn gives_view(self, number: u32) -> bool { self.closures.iter().any(fn(of) => of.number == number && of.gives) }

    fn known(self, number: u32) -> usize {
        for (i, of) in self.closures.iter().enumerate() { if of.number == number { return i } }
        self.closures.len()
    }

    // The variable that the closure has a copy of without a capture list, or `NONE`. What is the own value of a closure around it
    // cannot change.
    fn copied_from(self, body: Body, capture: access.Capture) -> u32 {
        if body.locals[checked capture.local.to_usize()].flags & hir.IS_COPIED == 0 { return NONE }
        let from = body.node(capture.at).a
        if body.locals[checked from.to_usize()].flags & hir.IS_CAPTURED != 0 { NONE } else { from }
    }

    // A closure is made.
    fn closure(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, e: access.Entry) -> bool {
        let made = a.closures[checked e.a.to_usize()]
        var number = e.a
        for (i, of) in a.closures[checked ..e.a.to_usize()].iter().enumerate() { if of.node == made.node && number == e.a { number = i.wrapping_to_u32() } }
        let of = a.closures[checked number.to_usize()]
        var held = List[Held].new()
        for i in made.first..made.first + made.count {
            let capture = a.captures[checked i.to_usize()]
            if capture.is_own {
                if capture.path != NONE && writes_capture(h, body, a, of, capture.local) { self.lend(&a, capture.path, capture.val) }
                let own = self.val(capture.val)
                let _ = put_all(&held, own[..])
                self.set(capture.local, own[..])
                let from = self.copied_from(body, capture)
                if from != NONE {
                    let at = a.local(from)
                    let loan = self.loan(a.path(at).root, CAPTURE | COPIED, number)
                    renew(&held, loan)
                }
                continue
            }
            let root = a.path(capture.path).root
            if a.path(root).step == Step.Local && !self.is_good(a, root, self.loans_of(a, root)[..], e.at) { return false }
            let is_copy = h.is_copy(s, body.locals[checked capture.local.to_usize()].ty) == Answer.Yes
            for (path, writes) in capture_paths(body, a, made, capture).into_iter() {
                let loan = self.loan(path, CAPTURE | (if capture.changes && writes { CHANGES } else if is_copy { TO_COPY } else { 0 }), number)
                renew(&held, loan)
            }
        }
        self.set_val(e.b, held[..])
        if self.known(number) < self.closures.len() { return true }
        let around = self.frames[checked self.frames.len() - 1].closure
        self.closures.push(Known(number: number, made_in: around, keeps_views: false, lends: false, gives: false, kept: None))
        // Its body on its own, as it may never run.
        let saved = self.now.clone()
        for i in 0..of.params { self.mark(&h, s, body, &a, &v, of.param + i, Step.Behind) }
        let alone = self.alone
        self.alone = number
        let lock_frame = self.lock_frame
        self.lock_frame = self.frames.len()
        var result = List[Held].new()
        let is_right = self.run_body(&h, s, body, &a, &v, number, &result)
        self.alone = alone
        self.lock_frame = lock_frame
        if !is_right { return false }
        let at = self.known(number)
        var gives = !result.is_empty()
        for i in of.param..of.param + of.params {
            let param = body.locals[checked i.to_usize()]
            gives |= param.flags & hir.IS_INOUT != 0 && v.holds_view(&h, s, param.ty)
        }
        self.closures[checked at].gives = gives
        for r in result {
            let path = self.of(r.loan).path
            let root = a.path(a.path(path).root)
            if root.step == Step.Local && root.number >= of.param - of.count && root.number < of.param && !has_view(a, path, 0) { self.closures[checked at].lends = true }
        }
        for i in of.first..of.first + of.count {
            let capture = a.captures[checked i.to_usize()]
            if capture.is_own && !self.held(capture.local).is_empty() { self.closures[checked at].keeps_views = true }
        }
        self.gone = false
        self.now = move saved
        true
    }

    // Reads the body of a closure on the state that is now, and adds the views in its result.
    fn run_body(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, closure: u32, inout result: List[Held]) -> bool {
        let of = a.closures[checked closure.to_usize()]
        self.frames.push(Frame(closure: closure, limit: of.vals_to, exits: None, result: List.new()))
        // A `break` in it is of its own loops.
        var loops = List[Exits].new()
        swap(&loops, &self.loops)
        let is_right = self.run(&h, s, body, &a, &v, of.start.to_usize(), of.end.to_usize())
        swap(&loops, &self.loops)
        let frame = self.frames.pop().unwrap()
        if !is_right { return false }
        self.gone = frame.exits.is_none()
        self.now = (move frame.exits).unwrap_or(List.new())
        if self.alone == closure { self.find_kept(a, closure) }
        // Nothing outside can name what was in it.
        var kept = 0usize
        for i in 0..self.now.len() {
            let fact = self.now[checked i]
            if fact.ended == NONE && self.is_inside(a, closure, self.of(fact.loan).path) { continue }
            if fact.holder & VALUE != 0 {
                let val = fact.holder & !VALUE
                if val >= of.vals_from && val < of.vals_to { continue }
            } else if self.is_own_local(a, closure, fact.holder) { continue }
            self.now[checked kept] = fact
            kept += 1
        }
        self.now.truncate(kept)
        let _ = put_all(&result, frame.result[..])
        true
    }

    // The parameter of the closure that a loan comes from, or `NONE`.
    pub fn param_of(self, a: Accesses, loan: u32, closure: u32) -> u32 {
        let root = a.path(a.path(self.of(loan).path).root)
        let of = a.closures[checked closure.to_usize()]
        if (root.step == Step.Local || root.step == Step.Behind) && root.number >= of.param && root.number < of.param + of.params { root.number } else { NONE }
    }

    // Notes a view of a parameter that something outside holds when the body ends.
    fn find_kept(inout self, a: Accesses, closure: u32) {
        let at = self.known(closure)
        for fact in self.now {
            if fact.holder & VALUE != 0 || self.is_own_local(a, closure, fact.holder) || self.is_further_in(a, closure, fact.holder) { continue }
            let param = self.param_of(a, fact.loan, closure)
            if param == NONE { continue }
            let of = a.closures[checked closure.to_usize()]
            if fact.holder >= of.param - of.count && fact.holder < of.param { self.closures[checked at].keeps_views = true }
            self.closures[checked at].kept = Some((param, fact.holder))
            return
        }
    }

    // Whether a closure that is passed on keeps no view of a parameter.
    pub fn may_pass(inout self, inout a: Accesses, closure: u32, at: u32) -> bool {
        match self.closures[checked self.known(closure)].kept {
            Some(kept) => {
                let (param, into) = (a.local(kept.0), a.local(kept.1))
                self.fail_at(Wrong.KeepsParam, param, into, 0, at)
            }
            None => true,
        }
    }

    // A closure goes where its type does not show what it borrows: its `Str`s have to be constants.
    fn escape(inout self, inout h: Heads, s: Sources, body: Body, a: Accesses, inout v: Views, e: access.Entry, to_thread: bool) -> bool {
        let node = body.node(e.b)
        var number = NONE
        for (i, of) in a.closures.iter().enumerate() { if of.node == e.b && number == NONE { number = i.wrapping_to_u32() } }
        if number == NONE || node.op != Op.Closure { return true }
        let known = self.known(number)
        if known >= self.closures.len() { return true }
        if self.closures[known].lends { return self.fail_at(if to_thread { Wrong.ThreadLends } else { Wrong.BoxLends }, NONE, NONE, 0, e.at) }
        let of = a.closures[checked number.to_usize()]
        var has_str = false
        for i in of.param - of.count..of.param { has_str |= v.holds_view(&h, s, body.locals[checked i.to_usize()].ty) }
        if !has_str { return true }
        let held = self.val(e.a)
        if !self.is_good(a, NONE, held[..], e.at) { return false }
        var first = NONE
        for h in held { if first == NONE || is_path_before(a, self.of(h.loan).path, self.of(first).path) { first = h.loan } }
        if first == NONE && !self.closures[checked known].keeps_views { return true }
        let source = if first == NONE { NONE } else { a.path(self.of(first).path).root }
        self.fail_at(if to_thread { Wrong.ThreadBorrowsStr } else { Wrong.BoxBorrowsStr }, NONE, source, 0, e.at)
    }

    // Runs a closure once. The views in its result are added to `result`.
    pub fn run_closure(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, closure: u32, params: List[ForParam], inout result: List[Held]) -> bool {
        if self.frames.iter().any(fn(frame) => frame.closure == closure) { return true }
        let of = a.closures[checked closure.to_usize()]
        for (i, given) in params.iter().enumerate() {
            let local = of.param + i.wrapping_to_u32()
            if i >= of.params.to_usize() { break }
            let param = body.locals[checked local.to_usize()]
            let is_inout = param.flags & hir.IS_INOUT != 0
            // An exclusive view that is passed by value is a new one, lent for the call.
            let is_name = is_inout || (views.is_aggregate(h.pool.item(param.ty).kind) && !v.is_exclusive(&h, s, param.ty))
            self.given.retain(fn(g) => g.local != local)
            let is_inside = given.alias == Alias.Inside
            self.names[checked local.to_usize()] = if is_name || is_inside { given.alias } else { Alias.No }
            if (is_name || is_inside) && given.alias != Alias.No { self.given.push(Given(local: local, to: given.to.clone())) }
            // One for `inout` is the argument itself, so it holds what that holds.
            let is_arg = is_inout && given.alias == Alias.Exact
            self.forget(local)
            if !is_arg && (is_inside || v.holds_view(&h, s, param.ty)) { self.set(local, given.held[..]) }
        }
        let is_right = self.run_body(&h, s, body, &a, &v, closure, &result)
        for i in 0..of.params { self.names[checked (of.param + i).to_usize()] = Alias.No }
        self.given.retain(fn(g) => g.local < of.param || g.local >= of.param + of.params)
        is_right
    }

    // Runs a closure on what is in a place, or not at all if there is nothing.
    fn inside(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, e: access.Entry) -> bool {
        let of = a.insides[checked e.a.to_usize()]
        let held = self.val(of.val)
        if !self.is_good(a, NONE, held[..], e.at) || !self.is_good(a, NONE, self.val(of.closure)[..], e.at) { return false }
        var number = NONE
        for (i, c) in a.closures.iter().enumerate() { if c.node == of.node && number == NONE { number = i.wrapping_to_u32() } }
        if number == NONE { return true }
        let param = a.closures[checked number.to_usize()].param
        let changes = body.locals[checked param.to_usize()].flags & hir.IS_INOUT != 0
        if !self.is_outside(h, body, &a, of.place, changes, e.at) { return false }
        self.note_all(h, body, &a, of.place, changes)
        let content = a.join(of.place, if v.is_exclusive(&h, s, of.ty) { Step.Deref } else { Step.Any }, 0)
        let targets = self.targets(h, body, &a, content)
        if changes && !self.change(h, body, &a, content, e.at) { return false }
        let to = self.view_of(&a, content, SHARED)
        var places = List[u32].new()
        for t in targets { if !t.weak { places.push(t.place) } }
        for t in self.targets(h, body, &a, of.place).into_iter() { if !t.weak { places.push(t.place) } }
        if !self.may_pass(&a, number, e.at) { return false }
        self.running.push(Running(param: param, changes: changes, places: move places, held: held.clone()))
        var params = List[ForParam].new()
        params.push(ForParam(alias: Alias.Inside, to: move to, held: move held))
        let skipped = self.now.clone()
        var result = List[Held].new()
        let is_right = self.run_closure(&h, s, body, &a, &v, number, params, &result)
        let _ = self.running.pop()
        if !is_right { return false }
        if self.gone { self.now = move skipped } else { let _ = join(&self.now, skipped[..]) }
        self.gone = false
        if v.holds_view(&h, s, e.c) { self.set_val(e.b, result[..]) }
        true
    }

    // Whether `path` does not lead to where a closure is running, but through its parameter.
    pub fn is_outside(inout self, h: Heads, body: Body, inout a: Accesses, path: u32, changes: bool, at: u32) -> bool {
        if self.running.is_empty() { return true }
        let root = a.path(a.path(path).root)
        var from = 0usize
        for (i, r) in self.running.iter().enumerate() { if root.step == Step.Local && r.param == root.number { from = i + 1 } }
        if from >= self.running.len() { return true }
        let targets = self.targets(h, body, &a, path)
        for i in from..self.running.len() {
            if !changes && !self.running[checked i].changes { continue }
            for place in self.running[checked i].places.clone().into_iter() {
                if targets.iter().any(fn(t) => !t.weak && is_in_way(a, t.place, false, Loan(path: place, kind: SHARED, by: 0))) {
                    return self.fail_at(Wrong.InPlace, NONE, a.path(place).root, 0, at)
                }
            }
        }
        true
    }

    // The closure returns: loans of its parameter, if that is a name for what is in a place, become loans of that.
    fn leave_inside(inout self, inout a: Accesses, closure: u32, inout result: List[Held]) {
        if self.running.is_empty() { return }
        let last = self.running.len() - 1
        let param = self.running[last].param
        if self.owners[checked param.to_usize()] != closure || self.names[checked param.to_usize()] != Alias.Inside { return }
        let to = self.given_to(param)
        let root = a.local(param)
        if self.running[last].changes {
            // The place holds what was stored through the parameter.
            var stored = self.loans_of(a, root)
            let before = self.running[last].held.clone()
            stored.retain(fn(held) => a.path(self.of(held.loan).path).root != root && !before.iter().any(fn(b) => b.loan == held.loan))
            for t in to { self.give_root(a, a.path(self.of(t.loan).path).root, stored[..]) }
        }
        var now = List[Fact].new()
        swap(&now, &self.now)
        for fact in now {
            if a.path(self.of(fact.loan).path).root != root { let _ = add(&self.now, fact) } else {
                for loan in self.moved_to(&a, fact.loan, to).into_iter() { let _ = add(&self.now, Fact(holder: fact.holder, loan: loan, ended: fact.ended)) }
            }
        }
        var out = List[Held].new()
        for held in result {
            if a.path(self.of(held.loan).path).root != root { let _ = put(&out, held.loan, held.ended) } else {
                for loan in self.moved_to(&a, held.loan, to).into_iter() { let _ = put(&out, loan, held.ended) }
            }
        }
        result = move out
    }

    fn moved_to(inout self, inout a: Accesses, loan: u32, to: List[Held]) -> List[u32] {
        var out = List[u32].with_capacity(to.len())
        let of = self.of(loan)
        for t in to {
            let place = append(&a, self.of(t.loan).path, of.path, 0, false)
            out.push(self.loan(place, of.kind, of.by))
        }
        out
    }

    // Runs one that the callee may call any number of times. The state in front of each run is the one behind the call too: the callee may
    // not call it, or not again. That also holds for a closure that never returns.
    pub fn run_often(inout self, inout h: Heads, s: Sources, body: Body, inout a: Accesses, inout v: Views, closure: u32, params: List[ForParam], inout result: List[Held]) -> bool {
        loop {
            var start = self.now.clone()
            if !self.run_closure(&h, s, body, &a, &v, closure, params, &result) { return false }
            let grew = !self.gone && join(&start, self.now[..])
            self.now = move start
            self.gone = false
            if !grew { return true }
        }
    }
}

// A thread scope or a task group.
pub fn runs_tasks(h: Heads, s: Sources, ty: u32) -> bool {
    let lang = views.lang_of(h, s, ty)
    lang == names.THREAD_SCOPE || lang == names.TASK_GROUP
}

// Whether `path` goes through a view that is stored in `place` or a part of it.
fn is_behind(a: Accesses, path: u32, place: u32) -> bool {
    let of = a.path(place)
    if a.path(path).root != of.root || !has_view(a, path, of.depth) { return false }
    var (x, y) = (path, place)
    while a.path(x).depth > of.depth { x = a.path(x).up }
    while x != y {
        if !may_be_same(a.path(x), a.path(y)) { return false }
        x = a.path(x).up
        y = a.path(y).up
    }
    true
}

// The deepest prefix of `path` that starts at `base` and only takes `Step.Field` steps, or `NONE` if `path` is not under `base`.
fn field_prefix(a: Accesses, base: u32, path: u32) -> u32 {
    if path == NONE { return NONE }
    if path == base { return base }
    let of = a.path(path)
    if of.root != a.path(base).root || of.depth <= a.path(base).depth { return NONE }
    let up = field_prefix(a, base, of.up)
    if up == NONE { return NONE }
    if up == of.up && of.step == Step.Field { path } else { up }
}

// The field paths under a borrowed `capture` that `of` (including nested closures) accesses, each paired with whether it writes there.
// If the closure accesses the whole value (or calls a method on it), or accesses nothing, returns `capture.path` itself.
fn capture_paths(body: Body, a: Accesses, of: access.Closure, capture: access.Capture) -> List[(u32, bool)] {
    let base = capture.path
    var paths = List[(u32, bool)].new()
    var whole = false
    var whole_writes = false
    let record = fn [&paths, &whole, &whole_writes](path: u32, writes: bool) => {
        let p = field_prefix(a, base, path)
        if p == NONE { return }
        if p == base {
            whole = true
            whole_writes |= writes
            return
        }
        for i in 0..paths.len() {
            if paths[i].0 == p {
                paths[i].1 |= writes
                return
            }
        }
        paths.push((p, writes))
    }
    for i in of.start..of.end {
        let e = a.entries[checked i.to_usize()]
        match e.act {
            Act.Read => record(e.a, false),
            Act.Borrow => record(e.a, false),
            Act.Modify => record(e.a, true),
            Act.Consume => record(e.a, true),
            Act.Target => record(e.a, true),
            Act.Store => record(e.a, true),
            Act.BorrowMut => record(e.a, true),
            Act.Lend => record(e.a, true),
            Act.Call => {
                let call = a.calls[checked e.a.to_usize()]
                for arg in a.args[checked call.first.to_usize()..(call.first + call.count).to_usize()] {
                    if arg.place != NONE { record(arg.place, arg.conv == access.Conv.Inout) }
                    if arg.lend != NONE { record(arg.lend, true) }
                }
            }
            Act.ParFor => {
                let call = a.calls[checked e.a.to_usize()]
                for arg in a.args[checked call.first.to_usize()..(call.first + call.count).to_usize()] {
                    if arg.place != NONE { record(arg.place, arg.conv == access.Conv.Inout) }
                    if arg.lend != NONE { record(arg.lend, true) }
                }
            }
            Act.Inside => {
                let on = a.insides[checked e.a.to_usize()]
                let param = body.number(body.node(on.node).b) + body.list(body.node(on.node).b + 2).len().wrapping_to_u32()
                record(on.place, body.locals[checked param.to_usize()].flags & hir.IS_INOUT != 0)
            }
            _ => {}
        }
    }
    if whole {
        var out = List[(u32, bool)].new()
        out.push((base, whole_writes || capture.changes))
        return out
    }
    if paths.is_empty() {
        paths.push((base, capture.changes))
    }
    paths
}

// Whether a closure may write through the view in the capture `local`.
fn writes_capture(h: Heads, body: Body, a: Accesses, of: access.Closure, local: u32) -> bool {
    if local.to_usize() >= a.starts.len() { return false }
    let root = a.starts[checked local.to_usize()]
    if root == NONE { return false }
    let is_of = fn(path: u32) -> bool => path != NONE && a.path(path).root == root
    for i in of.start..of.end {
        let e = a.entries[checked i.to_usize()]
        match e.act {
            Act.Modify => { if is_of(e.a) { return true } }
            Act.Consume => { if is_of(e.a) { return true } }
            Act.Lend => { if is_of(e.a) { return true } }
            Act.Call => {
                let call = a.calls[checked e.a.to_usize()]
                for arg in a.args[checked call.first.to_usize()..(call.first + call.count).to_usize()] { if is_of(if arg.lend != NONE { arg.lend } else { arg.place }) { return true } }
            }
            Act.Inside => {
                let on = a.insides[checked e.a.to_usize()]
                let param = body.number(body.node(on.node).b) + body.list(body.node(on.node).b + 2).len().wrapping_to_u32()
                if is_of(on.place) && body.locals[checked param.to_usize()].flags & hir.IS_INOUT != 0 { return true }
            }
            Act.Closure => {
                let inner = a.closures[checked e.a.to_usize()]
                for k in inner.first..inner.first + inner.count {
                    let capture = a.captures[checked k.to_usize()]
                    if !is_of(capture.path) { continue }
                    if if capture.is_own { writes_capture(h, body, a, inner, capture.local) } else { capture.changes } { return true }
                }
            }
            _ => {}
        }
    }
    false
}

impl Checker {
    // Whether the function is the `drop` of a type of the program.
    fn is_in_drop(self, inout h: Heads, s: Sources) -> bool {
        let row = h.decls.rows[checked self.body.row]
        if self.module == STD || row.name != names.DROP_METHOD || row.owner == NO_ROW { return false }
        h.trait_of(s, row.owner) == h.decls.std_item(names.DROP)
    }

    // Runs the check on a body whose moves are right.
    pub fn check_loans(inout self, inout h: Heads, s: Sources) -> bool {
        let notes = h.notes
        h.notes = false
        self.flow.views.has_regions = !self.opened.is_empty()
        if !self.flow.is_ready || self.flow.views.has_regions { self.flow.build(&h, s, self.body, false) }
        let has_regions = self.flow.views.has_regions
        self.flow.views.has_regions = false
        if has_regions && !self.check_regions(&h, s) {
            h.notes = notes
            return false
        }
        self.loans.in_drop = self.is_in_drop(&h, s)
        if !self.loans.check(&h, s, self.body, &self.flow.made, &self.flow.views) {
            // A view of a variable may be used after the variable moved, if that is a copy.
            if self.keep(&h, s, 0, NONE) {
                h.notes = notes
                return self.check_moves(&h, s) && self.check_loans(&h, s)
            }
            match self.loans.error {
                Some(found) => {
                    var e = found
                    if e.first == NONE {
                        let decl = s.file(self.which).tree.declaration(self.part)
                        let whole = self.whole.unwrap_or((decl.first, decl.last))
                        e.first = whole.0
                        e.last = whole.1
                    } else {
                        let (x, y) = (self.body.node(found.first), self.body.node(found.last))
                        e.first = if s.file(self.which).is_before(self.part, y.first, x.first) { y.first } else { x.first }
                        e.last = if s.file(self.which).is_before(self.part, x.last, y.last) { y.last } else { x.last }
                    }
                    let (user, source) = (found.name, found.other)
                    e.name = names.NO_NAME
                    e.other = names.NO_NAME
                    if user != NONE {
                        let (kind, name) = self.loans.who(h, self.body, self.flow.made, user)
                        e.name = name
                        e.number |= kind << mistakes.USER
                    }
                    if source != NONE {
                        let (kind, name) = self.loans.who(h, self.body, self.flow.made, source)
                        e.other = name
                        e.number |= kind << mistakes.SOURCE
                    }
                    self.record(e, e.first, e.last)
                }
                None => {}
            }
        }
        h.notes = notes
        // In an instance other values may point into a region.
        if self.flow.views.asks || (has_regions && self.varies) { h.ask_later(Question.Owns, check_types.UNIT) }
        self.loans.error.is_none()
    }
}
