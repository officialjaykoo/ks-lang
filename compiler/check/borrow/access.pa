// The access list of a body: every use of a place, in the order in which the program runs. The checks of moves, loans and regions read
// it, so there is one place that knows when a temporary value dies, what a `defer` does at each exit, and where a view comes from.
//
// It is flat. What belongs together stands between two entries, and the first one has the number behind the last:
//
//     Branch end | Arm next, .. | Arm next, .. | EndBranch       runs exactly one of the arms
//     Loop end   | .. | EndLoop                                  until a `Break`
//     Deferred end, on_err | .. | EndDeferred                    the block of a `defer`, where it runs
//     Closure    | .. | EndClosure                               the body of the closure, which runs when something calls it
//
//     Registered end | .. | EndRegistered                        the same block where the `defer` stands, only for the check of moves
//     Stmt end   | ..                                            a statement or the tail of a block, and
//     Block end  | ..                                            a block, only if the check of moves asks for them
//
// Each way through it ends with `Exit`. A path is a number too: each one is there once, and knows the one that it is a part of, so two
// places are compared without a list of steps. A closure is a part of the body around it, and what it has by reference is the
// variable itself here. A value gets a number only if it can hold a view: no check asks for another one, and most values are none.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.body.hir.Op
use check.body.instances
use check.body.iter_index.IterIndex
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.views
use check.ty.views.Views
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq, Show)
pub enum Act {
    // An instant use of a path, with the value that is read or moved out, and the type.
    Read, Modify, Consume, // path, value or NONE, type
    // The value is a view of the path. One that is exclusive writes to it.
    Borrow, BorrowMut, // path, value
    // The value, a copy of the exclusive view in the path, may be written through: until its last use, nothing else may use that view.
    Lend, // path, value
    // A value that is made of others.
    Derive, // [n, values], value, type or NONE for one of any
    // A local gets its first value. With `BindRef` it is another name for what the value views.
    Bind, BindRef, // local, value or NONE
    // Behind the `Modify` of the path.
    Store, // path, value or NONE
    // A closure goes where its type does not show what it borrows.
    // The other threads run the body of a `par for`, on what it captured: its number in `calls`.
    ParFor,
    ToBox, ToThread, // value or NONE, node of the closure
    Closure, // number in `closures`, value
    EndClosure,
    Call, // number in `calls`, value or NONE
    Inside, // number in `insides`, value
    // A scope has a task from now on, which sees what the closure captured.
    Spawn, // path of the scope, value of the closure
    // A view that a loop goes over must still be good.
    Held, // value
    // A value that waited for others is dropped.
    Drop, // value, 0, type
    Deferred, // end, 1 for an `errdefer`
    EndDeferred,
    Registered, // end
    EndRegistered,
    // Nothing behind this runs.
    Never,
    Target, // path of what gets a new value once that is there, if it has to have one before
    Stmt, Block, // end
    // The function returns an `Ok` from here, so no `errdefer` runs.
    Succeeds,
    Branch, Arm, // end or next
    EndBranch,
    Loop, // end
    EndLoop,
    Break, Continue,
    // The scope of a local ends.
    End, // local, value that leaves the scope or NONE
    // The values from this number on die, but for the one that leaves the scope.
    EndTemps, // number, value or NONE
    Exit, // value or NONE, 0, type
}

@soa
@derive(Copy)
pub type Entry {
    pub act: Act,
    pub a: u32,
    pub b: u32,
    pub c: u32,
    // The node whose place an error has, `WHOLE` for the function, or `NONE`.
    pub at: u32,
}

pub comptime let WHOLE: u32 = 0xffff_fffe
// The `b` of a `Loop` that can end before an iteration: a `for` or `while`.
pub comptime let LEAVES_AT_START: u32 = 1
// The same in a `for`.
pub comptime let OF_FOR: u32 = 2
// The `b` of a `Target`: a field gets a new value, or a call may change the place.
pub comptime let IS_FIELD: u32 = 1
pub comptime let IS_ARG: u32 = 2

@derive(Copy, Eq, Show)
pub enum Step {
    // The start of a path.
    Local, // local
    Temp, // value
    // What a parameter of the function points at when it is called, and of a closure that is read on its own.
    Caller, Behind, // local
    // A field of a `type` or part of a tuple.
    Field,
    // Some element.
    Any,
    // The current element of the loop with this `HoldOthers`, or any but that.
    Current, NotCurrent,
    // An element that only this iteration of the `par for` has, if all accesses use the stride with this number.
    Own,
    // The length, which no write to an element changes.
    Len,
    // Through the view that is stored there, to what it points at.
    Deref,
}

@derive(Copy)
pub type Path {
    pub step: Step,
    pub number: u32,
    // The path that it is a part of. The start is one of itself.
    pub up: u32,
    pub root: u32,
    // How many steps it has.
    pub depth: u32,
    // Its last part and the one before it in the same path, or `NONE`.
    last: u32,
    before: u32,
}

// How a function takes an argument.
@derive(Copy, Eq, Show)
pub enum Conv { Let, Inout, Move }

@derive(Copy)
pub type Arg {
    pub conv: Conv,
    pub ty: u32,
    // The place, for `inout`.
    pub place: u32,
    // That of an exclusive view that the function may write through.
    pub lend: u32,
    // Its value, with the views in it.
    pub val: u32,
    // A view of the argument itself, if the function gets a pointer.
    pub ptr: u32,
    pub at: u32,
}

@derive(Copy)
pub type Call {
    // Its `FnItem`, or `NONE` for what only the compiler knows, C functions and boxed closures.
    pub callee: u32,
    pub is_std: bool,
    // The first argument is a place with a closure, and the call runs that.
    pub is_direct: bool,
    // It is a `clear` of std: what it empties holds no view any more.
    pub clears: bool,
    pub first: u32,
    pub count: u32,
    pub ret: u32,
}

// A closure that runs on what is in a place: the place, the value there or the address of a slot in it, and the closure.
@derive(Copy)
pub type Inside {
    pub place: u32,
    pub val: u32,
    pub ty: u32,
    pub closure: u32,
    // The node of the closure.
    pub node: u32,
}

// What a closure has from outside: the path that it points at, or its own value and the place of the exclusive view that this is of.
@derive(Copy)
pub type Capture {
    pub local: u32,
    pub is_own: bool,
    pub changes: bool,
    pub path: u32,
    pub val: u32,
    pub at: u32,
}

@derive(Copy)
pub type Closure {
    pub node: u32,
    // Its captures in `captures`, its parameters in `locals`.
    pub first: u32,
    pub count: u32,
    pub param: u32,
    pub params: u32,
    // The entries of its body.
    pub start: u32,
    pub end: u32,
    // Its values, and its part of `hidden`.
    pub vals_from: u32,
    pub vals_to: u32,
    pub hidden_from: u32,
    pub hidden_to: u32,
}

pub type Accesses {
    pub entries: List[Entry],
    pub paths: List[Path],
    pub numbers: List[u32],
    pub calls: List[Call],
    pub insides: List[Inside],
    pub args: List[Arg],
    pub closures: List[Closure],
    pub captures: List[Capture],
    // By local: its path. One that a closure has by reference has that of the variable.
    pub starts: List[u32],
    // The nodes of the calls whose results the locals behind those of the body keep.
    pub hidden: List[u32],
    // How many values there are.
    pub count: u32,
}

impl Accesses {
    pub fn new() -> Accesses {
        Accesses(
            entries: List.new(), paths: List.new(), numbers: List.new(), calls: List.new(), insides: List.new(), args: List.new(), closures: List.new(), captures: List.new(),
            starts: List.new(), hidden: List.new(), count: 0,
        )
    }

    pub fn clear(inout self) {
        self.entries.clear()
        self.paths.clear()
        self.numbers.clear()
        self.calls.clear()
        self.insides.clear()
        self.args.clear()
        self.closures.clear()
        self.captures.clear()
        self.starts.clear()
        self.hidden.clear()
        self.count = 0
    }

    pub fn path(self, id: u32) -> Path {
        self.paths[checked id.to_usize()]
    }

    pub fn list(self, at: u32) -> Slice[u32] {
        let count = self.numbers[checked at.to_usize()].to_usize()
        self.numbers[checked at.to_usize() + 1..at.to_usize() + 1 + count]
    }

    // A path that starts there.
    pub fn start(inout self, step: Step, number: u32) -> u32 {
        let id = self.paths.len().wrapping_to_u32()
        self.paths.push(Path(step: step, number: number, up: id, root: id, depth: 0, last: NONE, before: NONE))
        id
    }

    pub fn local(inout self, id: u32) -> u32 {
        while self.starts.len() <= id.to_usize() { self.starts.push(NONE) }
        if self.starts[checked id.to_usize()] == NONE {
            let made = self.start(Step.Local, id)
            self.starts[checked id.to_usize()] = made
        }
        self.starts[checked id.to_usize()]
    }

    // The part of a path that a step leads to.
    pub fn join(inout self, up: u32, step: Step, number: u32) -> u32 {
        let of = self.path(up)
        var at = of.last
        while at != NONE {
            let part = self.path(at)
            if part.step == step && part.number == number { return at }
            at = part.before
        }
        let id = self.paths.len().wrapping_to_u32()
        self.paths.push(Path(step: step, number: number, up: up, root: of.root, depth: of.depth + 1, last: NONE, before: of.last))
        self.paths[checked up.to_usize()].last = id
        id
    }

    // Whether a path goes through a view.
    pub fn is_through_view(self, id: u32) -> bool {
        var at = self.path(id)
        while at.depth > 0 {
            if at.step == Step.Deref { return true }
            at = self.path(at.up)
        }
        false
    }
}

@derive(Copy)
enum Cleanup {
    // With the node that its value comes from, or `NONE`.
    Local(u32, u32),
    Temps(u32),
    // A view that must still be good when its scope ends, and its node.
    Held(u32, u32),
    // A value that no call or literal owns yet, its type and node.
    Pending(u32, u32, u32),
    Defer(u32),
    ErrDefer(u32),
}

// Whether an exit runs the `errdefer` blocks that it leaves.
@derive(Copy, Eq)
enum ErrDefers { Never, Maybe, Always }

// The value of a method that changes it, until the statement ends.
@derive(Copy)
type Receiver {
    local: u32,
    val: u32,
    // How many values there were before it.
    before: u32,
    ty: u32,
    at: u32,
}

pub type Builder {
    pub made: Accesses,
    pub views: Views,
    cleanups: List[Cleanup],
    // The number of `cleanups` outside of each loop around.
    loops: List[usize],
    receivers: List[Receiver],
    // Of each loop over a list with columns so far: the local with the index, and its `HoldOthers`.
    current: List[(u32, u32)],
    // The `Ok(..)` that are the result of the function.
    successes: List[u32],
    // Whether statements and blocks have entries.
    marks: bool,
    // Whether `made` is what the loan check of the body needs too.
    pub is_ready: bool,
    // Of the body of a `par for`: which indexes are those of one iteration.
    pub iter: IterIndex,
}

impl Builder {
    pub fn new() -> Builder {
        Builder(made: Accesses.new(), views: Views.new(), cleanups: List.new(), loops: List.new(), receivers: List.new(), current: List.new(), successes: List.new(), marks: false, is_ready: false, iter: IterIndex.none())
    }

    // Lists the accesses of `body` in `made`.
    pub fn build(inout self, inout h: Heads, s: Sources, body: Body, marks: bool) {
        self.marks = marks
        self.is_ready = !marks && !self.views.has_regions
        self.made.clear()
        self.views.asks = false
        self.cleanups.clear()
        self.loops.clear()
        self.receivers.clear()
        self.current.clear()
        self.successes.clear()
        for i in 0..body.params { if body.locals[checked i.to_usize()].flags & hir.IS_MOVE != 0 { self.cleanups.push(Cleanup.Local(i, NONE)) } }
        let root = body.root()
        let tail = body.number(body.node(root).a)
        self.note_successes(h, body, tail)
        self.whole(&h, s, body, root, body.node(root).ty, true, WHOLE)
    }

    // The body of a function or closure, with all that runs when it returns.
    fn whole(inout self, inout h: Heads, s: Sources, body: Body, root: u32, ty: u32, is_block: bool, at: u32) {
        let val = if is_block { self.block(&h, s, body, root, ErrDefers.Maybe) } else { self.only_tail(&h, s, body, root, ErrDefers.Maybe) }
        self.cleanup(&h, s, body, 0, val, ErrDefers.Maybe, at)
        let tail = if is_block { body.number(body.node(root).a) } else { root }
        self.push(Act.Exit, val, 0, ty, if tail == NONE { at } else { tail })
    }

    fn push(inout self, act: Act, a: u32, b: u32, c: u32, at: u32) {
        self.made.entries.push(Entry(act: act, a: a, b: b, c: c, at: at))
    }

    // Opens what `close` ends.
    fn open(inout self, act: Act, b: u32) -> usize {
        self.push(act, 0, b, 0, NONE)
        self.made.entries.len() - 1
    }

    // `open` with the node that errors about it are at.
    fn open_at(inout self, act: Act, b: u32, at: u32) -> usize {
        self.push(act, 0, b, 0, at)
        self.made.entries.len() - 1
    }

    fn open_mark(inout self, act: Act, at: u32) -> usize {
        if self.marks { self.open_at(act, 0, at) } else { 0 }
    }

    fn end_mark(inout self, at: usize) {
        if self.marks { self.end_arm(at) }
    }

    fn close(inout self, at: usize, act: Act) {
        self.push(act, 0, 0, 0, NONE)
        self.made.entries[checked at].a = self.made.entries.len().wrapping_to_u32()
    }

    fn end_arm(inout self, at: usize) {
        self.made.entries[checked at].a = self.made.entries.len().wrapping_to_u32()
    }

    fn new_val(inout self) -> u32 {
        self.made.count += 1
        self.made.count - 1
    }

    // A value of type `ty` that is made of `from`, or of any type if that is `NONE`.
    fn derive(inout self, inout h: Heads, s: Sources, from: Slice[u32], ty: u32) -> u32 {
        if from.iter().all(fn(val) => val == NONE) || (ty != NONE && !self.views.is_numbered(&h, s, ty)) { return NONE }
        let out = self.new_val()
        self.derive_into(from, out, ty)
        out
    }

    fn derive_into(inout self, from: Slice[u32], out: u32, ty: u32) {
        let at = self.made.numbers.len()
        self.made.numbers.push(0)
        for val in from { if val != NONE { self.made.numbers.push(val) } }
        self.made.numbers[checked at] = (self.made.numbers.len() - at - 1).wrapping_to_u32()
        self.push(Act.Derive, at.wrapping_to_u32(), out, ty, NONE)
    }

    fn borrow(inout self, path: u32) -> u32 {
        let out = self.new_val()
        self.push(Act.Borrow, path, out, 0, NONE)
        out
    }

    // Reads or consumes a place.
    fn access(inout self, inout h: Heads, s: Sources, act: Act, path: u32, ty: u32, at: u32) -> u32 {
        let out = if self.views.is_numbered(&h, s, ty) { self.new_val() } else { NONE }
        self.push(act, path, out, ty, at)
        out
    }

    fn modify(inout self, path: u32, ty: u32, at: u32) {
        self.push(Act.Modify, path, NONE, ty, at)
    }

    // Without the marks around it.
    fn plain(self, body: Body, id: u32) -> u32 {
        var at = id
        while body.node(at).op == Op.Checked || body.node(at).op == Op.Inout { at = body.node(at).a }
        at
    }

    // The local that keeps the result of a call in a place.
    fn kept(inout self, body: Body, id: u32) -> u32 {
        let first = body.locals.len()
        let node = body.node(id)
        // A block that keeps it in a local, to use the place again.
        let holder = kept_in(body, node)
        if holder != NONE { return body.node(holder).a }
        for (i, known) in self.made.hidden.iter().enumerate() { if known == id { return (first + i).wrapping_to_u32() } }
        self.made.hidden.push(id)
        (first + self.made.hidden.len() - 1).wrapping_to_u32()
    }

    fn path(inout self, h: Heads, body: Body, id: u32) -> u32 {
        let node = body.node(self.plain(body, id))
        match node.op {
            Op.Local => self.made.local(node.a),
            Op.ExternGlobal => self.made.start(Step.Temp, id),
            Op.CallPlace => {
                let local = self.kept(body, node.a)
                self.made.local(local)
            }
            Op.Deref => {
                let of = body.node(node.a)
                if of.op == Op.Local {
                    let at = self.made.local(of.a)
                    return self.made.join(at, Step.Deref, 0)
                }
                // A field of a new value is in no place: `indices` keeps it like the result of a call.
                if is_place(body, node.a) {
                    if !check_types.is_place(h.pool.item(of.ty).kind) { return self.contents(h, body, node.a) }
                    // What an iterator lent, in a field of `let pair = map.iter().next().unwrap()`.
                    let at = self.path(h, body, node.a)
                    return self.made.join(at, Step.Deref, 0)
                }
                let local = self.kept(body, node.a)
                let at = self.made.local(local)
                self.made.join(at, Step.Deref, 0)
            }
            Op.Field => {
                let base = self.contents(h, body, node.a)
                self.made.join(base, Step.Field, node.b)
            }
            _ => {
                let base = self.contents(h, body, node.a)
                let index = body.node(self.plain(body, node.b))
                if index.op == Op.Local {
                    for (local, hold) in self.current.iter() { if local == index.a { return self.made.join(base, Step.Current, hold) } }
                }
                if self.iter.is_on() {
                    let stride = self.iter.classify(body, node.b)
                    if stride != NONE { return self.made.join(base, Step.Own, stride) }
                }
                self.made.join(base, Step.Any, 0)
            }
        }
    }

    // The storage that a place gives access to: what it points at if it is a view, or else itself.
    fn contents(inout self, h: Heads, body: Body, id: u32) -> u32 {
        let at = self.path(h, body, id)
        let ty = body.node(self.plain(body, id)).ty
        if views.is_fat_view(h.pool.item(ty).kind, ty) { self.made.join(at, Step.Deref, 0) } else { at }
    }

    // Runs the indexes and the call in a place.
    fn indices(inout self, inout h: Heads, s: Sources, body: Body, id: u32) {
        let node = body.node(id)
        match node.op {
            Op.Local => {}
            Op.ExternGlobal => {}
            Op.Index => {
                self.indices(&h, s, body, node.a)
                let _ = self.expr(&h, s, body, node.b)
            }
            Op.CallPlace => {
                let before = self.made.count
                let val = self.keep(&h, s, body, node.a)
                if node.b != hir.IS_RECEIVER { return }
                let local = self.kept(body, node.a)
                self.receivers.push(Receiver(local: local, val: val, before: before, ty: body.node(node.a).ty, at: node.a))
            }
            Op.Deref => { if is_place(body, node.a) { self.indices(&h, s, body, node.a) } else { let _ = self.keep(&h, s, body, node.a) } }
            _ => self.indices(&h, s, body, node.a),
        }
    }

    // Runs a call whose result a hidden local keeps.
    fn keep(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let local = self.kept(body, id)
        let holder = kept_in(body, body.node(id))
        let call = if holder == NONE { id } else { body.node(holder).b }
        let val = self.expr(&h, s, body, call)
        self.push(Act.End, local, NONE, 0, call)
        self.push(Act.Bind, local, val, 0, NONE)
        val
    }

    // All that runs when control leaves the scopes from `depth` on.
    fn cleanup(inout self, inout h: Heads, s: Sources, body: Body, depth: usize, keep: u32, errs: ErrDefers, at: u32) {
        var i = self.cleanups.len()
        while i > depth {
            i -= 1
            match self.cleanups[checked i] {
                Cleanup.Local(local, from) => self.push(Act.End, local, keep, 0, if at == NONE { from } else { at }),
                Cleanup.Temps(from) => self.end_temps(from, keep),
                Cleanup.Pending(val, ty, node) => self.push(Act.Drop, val, 0, ty, node),
                Cleanup.Held(val, node) => self.push(Act.Held, val, 0, 0, node),
                Cleanup.Defer(block) => self.deferred(&h, s, body, i, block, 0),
                Cleanup.ErrDefer(block) => {
                    if errs == ErrDefers.Always { self.deferred(&h, s, body, i, block, 1) }
                    if errs == ErrDefers.Maybe {
                        let start = self.open(Act.Branch, 0)
                        let first = self.open(Act.Arm, 0)
                        self.deferred(&h, s, body, i, block, 1)
                        self.end_arm(first)
                        let second = self.open(Act.Arm, 0)
                        self.end_arm(second)
                        self.close(start, Act.EndBranch)
                    }
                }
            }
        }
    }

    // The block of the `defer` that is number `i` in `cleanups`: those before it still wait.
    fn deferred(inout self, inout h: Heads, s: Sources, body: Body, i: usize, block: u32, on_err: u32) {
        var waiting = List[Cleanup].new()
        waiting.extend_from_slice(self.cleanups[checked i..])
        self.cleanups.truncate(i)
        let start = self.open(Act.Deferred, on_err)
        let _ = self.block(&h, s, body, block, ErrDefers.Never)
        self.close(start, Act.EndDeferred)
        self.cleanups.extend_from_slice(waiting[..])
    }

    // The values from `from` on die, all but `keep`.
    fn end_temps(inout self, from: u32, keep: u32) {
        var i = self.receivers.len()
        while i > 0 {
            i -= 1
            let r = self.receivers[checked i]
            if r.before < from { continue }
            if r.val != NONE { self.push(Act.Drop, r.val, 0, r.ty, r.at) }
            self.push(Act.End, r.local, NONE, 0, r.at)
        }
        if self.made.count > from { self.push(Act.EndTemps, from, keep, 0, NONE) }
    }

    fn forget_receivers(inout self, from: u32) {
        while self.receivers.len() > 0 && self.receivers[self.receivers.len() - 1].before >= from { let _ = self.receivers.pop() }
    }

    // A statement starts, whose values die when it ends.
    fn begin(inout self) -> u32 {
        self.cleanups.push(Cleanup.Temps(self.made.count))
        self.made.count
    }

    fn end(inout self, from: u32) {
        let _ = self.cleanups.pop()
        self.end_temps(from, NONE)
        self.forget_receivers(from)
    }

    fn note_successes(inout self, h: Heads, body: Body, id: u32) {
        if id == NONE { return }
        let node = body.node(id)
        match node.op {
            Op.Variant => { if node.b == 0 && h.pool.item(node.ty).row() == h.decls.std_item(names.RESULT) { self.successes.push(id) } }
            Op.Block => self.note_successes(h, body, body.number(node.a)),
            Op.Relaxed => self.note_successes(h, body, node.a),
            Op.If => {
                self.note_successes(h, body, body.number(node.b))
                self.note_successes(h, body, body.number(node.b + 1))
            }
            Op.Match => { for i in 0..body.number(node.b) { self.note_successes(h, body, body.number(node.b + 2 + 2 * i)) } }
            _ => {}
        }
    }

    fn block(inout self, inout h: Heads, s: Sources, body: Body, id: u32, errs: ErrDefers) -> u32 {
        let at = body.node(id).a
        let depth = self.cleanups.len()
        let block = self.open_mark(Act.Block, id)
        for stmt in body.list(at + 1) {
            let mark = self.open_mark(Act.Stmt, stmt)
            self.stmt(&h, s, body, stmt)
            self.end_mark(mark)
        }
        let val = self.tail(&h, s, body, depth, body.number(at), errs)
        self.end_mark(block)
        val
    }

    fn only_tail(inout self, inout h: Heads, s: Sources, body: Body, id: u32, errs: ErrDefers) -> u32 {
        self.tail(&h, s, body, self.cleanups.len(), id, errs)
    }

    fn tail(inout self, inout h: Heads, s: Sources, body: Body, depth: usize, tail: u32, errs: ErrDefers) -> u32 {
        let from = self.made.count
        self.cleanups.push(Cleanup.Temps(from))
        let mark = self.open_mark(Act.Stmt, tail)
        let val = if tail == NONE { NONE } else { self.expr(&h, s, body, tail) }
        self.end_mark(mark)
        self.cleanup(&h, s, body, depth, val, errs, tail)
        self.cleanups.truncate(depth)
        self.forget_receivers(from)
        val
    }

    fn stmt(inout self, inout h: Heads, s: Sources, body: Body, id: u32) {
        let node = body.node(id)
        match node.op {
            Op.Let => {
                let from = self.begin()
                let val = self.expr(&h, s, body, node.b)
                let is_ref = h.pool.item(body.node(self.plain(body, node.b)).ty).kind == Kind.Ptr && h.pool.item(body.locals[checked node.a.to_usize()].ty).kind != Kind.Ptr
                self.push(if is_ref { Act.BindRef } else { Act.Bind }, node.a, val, 0, NONE)
                self.end(from)
                self.cleanups.push(Cleanup.Local(node.a, node.b))
            }
            Op.Lend => {
                let from = self.begin()
                self.indices(&h, s, body, node.b)
                let val = self.reference(&h, s, body, node.b, node.b)
                self.push(Act.BindRef, node.a, val, 0, NONE)
                self.end(from)
                self.cleanups.push(Cleanup.Local(node.a, node.b))
            }
            Op.HoldLen => self.hold(h, body, node.a, Step.Len, 0),
            Op.HoldElements => self.hold(h, body, node.a, Step.Any, 0),
            Op.HoldOthers => {
                self.current.push((node.b, id))
                self.hold(h, body, node.a, Step.NotCurrent, id)
            }
            Op.For => {
                let at = node.b
                self.range(&h, s, body, node.a, body.number(at), body.number(at + 1), body.number(at + 2))
            }
            Op.While => {
                let start = self.open_at(Act.Loop, LEAVES_AT_START, node.b)
                let from = self.begin()
                let _ = self.expr(&h, s, body, node.a)
                self.end(from)
                self.may_break(node.a)
                self.loop_body(&h, s, body, node.b)
                self.close(start, Act.EndLoop)
            }
            Op.Loop => {
                let start = self.open_at(Act.Loop, if node.b == hir.IS_FOR { OF_FOR } else { 0 }, node.a)
                self.loop_body(&h, s, body, node.a)
                self.close(start, Act.EndLoop)
            }
            Op.Defer => {
                self.registered(&h, s, body, id, node.a)
                self.cleanups.push(Cleanup.Defer(node.a))
            }
            Op.ErrDefer => {
                self.registered(&h, s, body, id, node.a)
                self.cleanups.push(Cleanup.ErrDefer(node.a))
            }
            _ => {
                let from = self.begin()
                if hir.is_assign(node.op) { self.assign(&h, s, body, node) } else { let _ = self.expr(&h, s, body, id) }
                self.end(from)
            }
        }
    }

    fn assign(inout self, inout h: Heads, s: Sources, body: Body, node: hir.Node) {
        let depth = self.cleanups.len()
        let is_part = node.op != Op.Assign || body.node(node.a).op == Op.Index
        if (is_part || body.node(node.a).op == Op.Field) && is_of_local(body, node.a) { self.push(Act.Target, self.path(h, body, node.a), if is_part { 0 } else { IS_FIELD }, 0, node.a) }
        let val = self.expr(&h, s, body, node.b)
        self.pend(&h, s, body, val, node.b)
        self.indices(&h, s, body, node.a)
        self.cleanups.truncate(depth)
        let path = self.path(h, body, node.a)
        let ty = body.node(node.a).ty
        if node.op != Op.Assign { let _ = self.access(&h, s, Act.Read, path, ty, node.a) }
        self.modify(path, ty, node.a)
        if node.op == Op.Assign { self.push(Act.Store, path, val, 0, NONE) }
    }

    // Until the scope ends, nothing may change a part of the list in a place.
    fn hold(inout self, h: Heads, body: Body, id: u32, step: Step, number: u32) {
        let of = self.contents(h, body, id)
        let path = self.made.join(of, step, number)
        let held = self.borrow(path)
        self.cleanups.push(Cleanup.Held(held, id))
    }

    fn registered(inout self, inout h: Heads, s: Sources, body: Body, id: u32, block: u32) {
        let start = self.open_at(Act.Registered, 0, id)
        let _ = self.block(&h, s, body, block, ErrDefers.Never)
        self.close(start, Act.EndRegistered)
    }

    // `at` is the condition of a `while`, or `NONE`.
    fn may_break(inout self, at: u32) {
        let start = self.open(Act.Branch, 0)
        let first = self.open(Act.Arm, 0)
        self.push(Act.Break, 0, if at == NONE { 0 } else { 1 }, 0, at)
        self.end_arm(first)
        let second = self.open(Act.Arm, 0)
        self.end_arm(second)
        self.close(start, Act.EndBranch)
    }

    fn loop_body(inout self, inout h: Heads, s: Sources, body: Body, block: u32) {
        self.loops.push(self.cleanups.len())
        let _ = self.block(&h, s, body, block, ErrDefers.Never)
        let _ = self.loops.pop()
    }

    fn range(inout self, inout h: Heads, s: Sources, body: Body, block: u32, local: u32, first: u32, last: u32) {
        let from = self.begin()
        let _ = self.expr(&h, s, body, first)
        let _ = self.expr(&h, s, body, last)
        self.end(from)
        let start = self.open_at(Act.Loop, OF_FOR, block)
        self.may_break(NONE)
        self.push(Act.Bind, local, NONE, 0, NONE)
        self.loop_body(&h, s, body, block)
        self.close(start, Act.EndLoop)
    }

    // Runs the block for the key of each element, and then changes them all.
    fn sort_columns(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let _ = self.operand(&h, s, body, node.a)
        let block = body.number(node.b + 1)
        let start = self.open_at(Act.Loop, LEAVES_AT_START, block)
        self.may_break(NONE)
        self.push(Act.Bind, body.number(node.b), NONE, 0, NONE)
        self.loop_body(&h, s, body, block)
        self.close(start, Act.EndLoop)
        let to = self.contents(h, body, node.a)
        let elements = self.made.join(to, Step.Any, 0)
        self.modify(elements, body.node(node.a).ty, id)
        self.new_val()
    }

    // A pointer to a place, which also reaches the views that are stored there.
    fn reference(inout self, inout h: Heads, s: Sources, body: Body, id: u32, at: u32) -> u32 {
        let path = self.path(h, body, id)
        let held = self.access(&h, s, Act.Read, path, body.node(id).ty, at)
        let pointer = self.borrow(path)
        self.derive(&h, s, [held, pointer][..], NONE)
    }

    // The value of an operand that is only read, so an exclusive view in a place is not lent.
    fn operand(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let at = self.plain(body, id)
        if !is_place(body, at) { return self.expr(&h, s, body, at) }
        self.indices(&h, s, body, at)
        let path = self.path(h, body, at)
        let ty = body.node(at).ty
        let val = self.access(&h, s, Act.Read, path, ty, at)
        if self.views.is_exclusive(&h, s, ty) {
            let behind = self.made.join(path, Step.Deref, 0)
            self.push(Act.Read, behind, NONE, check_types.UNIT, at)
        }
        val
    }

    // The place that a value is a copy of, if it is an exclusive view. Else `NONE`.
    fn exclusive_place(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let at = self.plain(body, id)
        if is_place(body, at) && self.views.is_exclusive(&h, s, body.node(at).ty) { self.path(h, body, at) } else { NONE }
    }

    // `val`, the value of node `id`, waits for the ones behind it.
    fn pend(inout self, inout h: Heads, s: Sources, body: Body, val: u32, id: u32) {
        let ty = body.node(self.plain(body, id)).ty
        if val != NONE && !self.is_copy(&h, s, ty) { self.cleanups.push(Cleanup.Pending(val, ty, self.plain(body, id))) }
    }

    fn is_copy(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        h.is_copy(s, ty) == Answer.Yes
    }

    fn value_arg(inout self, inout h: Heads, s: Sources, body: Body, id: u32, conv: Conv, only_reads: bool) -> Arg {
        let at = self.plain(body, id)
        let ty = body.node(at).ty
        let val = self.operand(&h, s, body, at)
        let lend = if only_reads { NONE } else { self.exclusive_place(&h, s, body, at) }
        var pointer = NONE
        if conv == Conv.Let && views.is_aggregate(h.pool.item(ty).kind) {
            let path = if is_place(body, at) { self.path(h, body, at) } else { self.temp(val) }
            pointer = self.borrow(path)
        }
        Arg(conv: conv, ty: ty, place: NONE, lend: lend, val: val, ptr: pointer, at: at)
    }

    // The place of a value that is in no place.
    fn temp(inout self, val: u32) -> u32 {
        let number = if val == NONE { self.new_val() } else { val }
        self.made.start(Step.Temp, number)
    }

    fn inout_arg(inout self, inout h: Heads, s: Sources, body: Body, id: u32, is_std: bool) -> Arg {
        self.indices(&h, s, body, id)
        let path = self.path(h, body, id)
        let ty = body.node(id).ty
        // The address of an element is taken here, before the arguments behind it run.
        var at = self.made.path(path)
        var has_index = false
        while at.depth > 0 {
            has_index |= at.step == Step.Any || at.step == Step.Current || at.step == Step.Own
            at = self.made.path(at.up)
        }
        let pointer = if has_index { self.borrow(path) } else { NONE }
        // An iterator of std gives each element once, so `next` leaves the earlier ones alone.
        let writes = self.views.is_exclusive(&h, s, ty) && (!is_std || is_direct(h, s, ty))
        Arg(conv: Conv.Inout, ty: ty, place: path, lend: if writes { path } else { NONE }, val: NONE, ptr: pointer, at: id)
    }

    // A call with the arguments that wait from `first` on.
    fn finish_call(inout self, inout h: Heads, s: Sources, call: Call, at: u32) -> u32 {
        for i in call.first..call.first + call.count {
            let arg = self.made.args[checked i.to_usize()]
            if arg.place == NONE { continue }
            if !call.clears { self.made.args[checked i.to_usize()].val = self.access(&h, s, Act.Read, arg.place, arg.ty, arg.at) }
            if arg.ptr == NONE { self.made.args[checked i.to_usize()].ptr = self.borrow(arg.place) }
        }
        let out = if self.views.is_result(&h, s, call.ret) { self.new_val() } else { NONE }
        self.push(Act.Call, self.made.calls.len().wrapping_to_u32(), out, 0, at)
        self.made.calls.push(move call)
        out
    }

    fn call(inout self, inout h: Heads, s: Sources, body: Body, id: u32, callee: u32, on: u32, args: Slice[u32]) -> u32 {
        let node = body.node(id)
        let of = self.callee(&h, s, callee)
        if self.iter.is_on() && on == NONE && args.len() == 1 && self.is_length(h, of) && is_place(body, args[0]) {
            // Other iterations may write the elements.
            self.indices(&h, s, body, args[0])
            let path = self.path(h, body, args[0])
            let len = self.made.join(path, Step.Len, 0)
            return self.access(&h, s, Act.Read, len, node.ty, id)
        }
        // Functions of std that take an exclusive view by value and return data only read it.
        let only_reads = of.is_std && node.ty != check_types.UNIT && !self.views.is_exclusive(&h, s, node.ty)
        let depth = self.cleanups.len()
        var made = List[Arg].new()
        if on != NONE {
            made.push(self.inout_arg(&h, s, body, on, false))
            if !args.is_empty() { self.push(Act.Target, made[0].place, IS_ARG, 0, on) }
        }
        for (i, arg) in args.iter().enumerate() {
            if body.node(arg).op == Op.Inout {
                let given = self.inout_arg(&h, s, body, body.node(arg).a, of.is_std)
                if i + 1 < args.len() { self.push(Act.Target, given.place, IS_ARG, 0, given.at) }
                made.push(move given)
                continue
            }
            let conv = self.conv_of(h, s, of.row, i)
            let given = self.value_arg(&h, s, body, arg, conv, only_reads)
            if conv == Conv.Move { self.pend(&h, s, body, given.val, arg) }
            made.push(move given)
        }
        self.cleanups.truncate(depth)
        let first = self.made.args.len().wrapping_to_u32()
        self.made.args.extend_from_slice(made[..])
        let clears = of.is_std && of.row != NO_ROW && h.decls.rows[checked of.row].name == names.CLEAR && h.decls.rows[checked of.row].owner != NO_ROW
        self.finish_call(&h, s, Call(callee: callee, is_std: of.is_std, is_direct: on != NONE, clears: clears, first: first, count: made.len().wrapping_to_u32(), ret: node.ty), id)
    }

    fn is_length(self, h: Heads, of: Callee) -> bool {
        if !of.is_std || of.row == NO_ROW { return false }
        let row = h.decls.rows[checked of.row]
        row.owner != NO_ROW && (row.name == names.LEN || row.name == names.IS_EMPTY || row.name == names.CAPACITY)
    }

    // The function that a call runs.
    fn callee(inout self, inout h: Heads, s: Sources, item: u32) -> Callee {
        if item == NONE { return Callee(row: NO_ROW, is_std: true) }
        var row = h.pool.item(item).row()
        let owner = h.decls.rows[checked row].owner
        if owner != NO_ROW && h.decls.rows[checked owner].kind == NodeKind.Trait {
            match instances.of_item(&h, s, item) {
                Some(found) => { row = found.0 }
                None => {}
            }
        }
        Callee(row: row, is_std: h.decls.module(h.decls.rows[checked row]) == STD)
    }

    // How a function takes its argument number `i`.
    fn conv_of(self, h: Heads, s: Sources, row: RowId, i: usize) -> Conv {
        if row == NO_ROW || h.decls.rows[checked row].kind != NodeKind.Fn { return Conv.Let }
        let at = h.spot(s, row)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        var left = i
        for p in 0..count {
            let kind = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)).kind
            if kind == NodeKind.ComptimeParam { continue }
            if left == 0 { return if kind == NodeKind.MoveParam || kind == NodeKind.MoveSelfParam { Conv.Move } else { Conv.Let } }
            left -= 1
        }
        Conv.Let
    }

    // A value of type `ty` that owns the parts. If a later one leaves the expression, the earlier ones are dropped on the way out.
    fn owned(inout self, inout h: Heads, s: Sources, body: Body, parts: Slice[u32], ty: u32) -> u32 {
        // Their numbers say in which order they run.
        var order = List[u32].new()
        for id in parts { order.push(id) }
        order.sort()
        let depth = self.cleanups.len()
        var vals = List[u32].with_capacity(order.len())
        for id in order {
            let val = self.expr(&h, s, body, id)
            self.pend(&h, s, body, val, id)
            vals.push(val)
        }
        self.cleanups.truncate(depth)
        self.derive(&h, s, vals[..], ty)
    }

    fn expr(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        if is_place(body, id) {
            self.indices(&h, s, body, id)
            let path = self.path(h, body, id)
            let val = self.access(&h, s, Act.Read, path, node.ty, id)
            if self.views.is_exclusive(&h, s, node.ty) { self.push(Act.Lend, path, val, 0, id) }
            return val
        }
        match node.op {
            Op.Checked => self.expr(&h, s, body, node.a),
            Op.Value => {
                // The length of an array that may have moved away.
                if node.b != 0 {
                    let of = self.path(h, body, node.b - 1)
                    self.push(Act.Read, of, NONE, check_types.UNIT, node.b - 1)
                }
                NONE
            }
            Op.Move => {
                if body.node(node.a).op != Op.Local { self.indices(&h, s, body, node.a) }
                let path = self.path(h, body, node.a)
                self.access(&h, s, Act.Consume, path, node.ty, id)
            }
            Op.Address => {
                self.indices(&h, s, body, node.a)
                let val = self.reference(&h, s, body, node.a, id)
                if h.pool.item(node.ty).kind != Kind.InoutPlace { return val }
                let path = self.path(h, body, node.a)
                self.modify(path, check_types.UNIT, id)
                let out = self.new_val()
                self.push(Act.BorrowMut, path, out, 0, NONE)
                out
            }
            Op.Make => self.owned(&h, s, body, body.list(node.a), node.ty),
            Op.Variant => {
                let val = self.owned(&h, s, body, body.list(node.a), node.ty)
                if self.successes.contains(id) { self.push(Act.Succeeds, 0, 0, 0, NONE) }
                val
            }
            Op.Array => self.owned(&h, s, body, body.list(node.a), node.ty),
            Op.Tuple => self.owned(&h, s, body, body.list(node.a), node.ty),
            Op.Field => self.of_one(&h, s, body, node),
            Op.Filled => self.of_one(&h, s, body, node),
            Op.Cast => self.of_one(&h, s, body, node),
            Op.WrappingCast => self.of_one(&h, s, body, node),
            Op.TruncatedCast => self.of_one(&h, s, body, node),
            Op.TryCast => self.of_one(&h, s, body, node),
            Op.Neg => self.of_one(&h, s, body, node),
            Op.Not => self.of_one(&h, s, body, node),
            Op.Lanes => self.lanes(&h, s, body, id),
            Op.Try => self.question(&h, s, body, id),
            Op.Slice => self.slice(&h, s, body, id),
            Op.Call => self.call(&h, s, body, id, if h.decls.rows[checked h.pool.item(node.a).row()].kind == NodeKind.ExternFn { NONE } else { node.a }, NONE, body.list(node.b)),
            Op.CallBuiltin => self.built_in(&h, s, body, id),
            Op.CallValue => self.call_value(&h, s, body, id),
            Op.Closure => self.closure(&h, s, body, id),
            Op.Inside => self.inside(&h, s, body, id),
            Op.Spawn => self.spawn(&h, s, body, id),
            Op.ParFor => self.par_for(&h, s, body, id),
            Op.SortColumns => self.sort_columns(&h, s, body, id),
            Op.VectorFor => {
                let at = node.b
                self.range(&h, s, body, node.a, body.number(at), body.number(at + 1), body.number(at + 2))
                self.new_val()
            }
            Op.BoxClosure => {
                let val = self.expr(&h, s, body, node.a)
                self.push(Act.ToBox, val, node.a, 0, node.a)
                self.derive(&h, s, [val][..], node.ty)
            }
            Op.If => {
                let _ = self.expr(&h, s, body, node.a)
                let out = self.new_val()
                let start = self.open_at(Act.Branch, 0, id)
                let (first, second) = (body.number(node.b), body.number(node.b + 1))
                let arm = self.open(Act.Arm, 0)
                let val = self.block(&h, s, body, first, ErrDefers.Never)
                if val != NONE { self.derive_into([val][..], out, NONE) }
                self.end_arm(arm)
                let other = self.open(Act.Arm, 0)
                let val2 = if second == NONE { NONE } else { self.expr(&h, s, body, second) }
                if val2 != NONE { self.derive_into([val2][..], out, NONE) }
                self.end_arm(other)
                self.close(start, Act.EndBranch)
                if val == NONE && val2 == NONE { NONE } else { out }
            }
            Op.Match => self.matched(&h, s, body, id),
            Op.Block => self.block(&h, s, body, id, ErrDefers.Never),
            Op.Relaxed => self.block(&h, s, body, node.a, ErrDefers.Never),
            Op.Return => {
                self.note_successes(h, body, node.a)
                let val = if node.a == NONE { NONE } else { self.expr(&h, s, body, node.a) }
                self.cleanup(&h, s, body, 0, val, ErrDefers.Maybe, id)
                self.push(Act.Exit, val, 0, if node.a == NONE { check_types.UNIT } else { body.node(self.plain(body, node.a)).ty }, id)
                NONE
            }
            Op.Break => self.leave(&h, s, body, id, Act.Break),
            Op.Continue => self.leave(&h, s, body, id, Act.Continue),
            _ => self.binary(&h, s, body, id),
        }
    }

    fn of_one(inout self, inout h: Heads, s: Sources, body: Body, node: hir.Node) -> u32 {
        let val = self.expr(&h, s, body, node.a)
        self.derive(&h, s, [val][..], node.ty)
    }

    fn leave(inout self, inout h: Heads, s: Sources, body: Body, id: u32, act: Act) -> u32 {
        if self.loops.is_empty() {
            // `continue` in the body of a `par for` ends the iteration.
            self.cleanup(&h, s, body, 0, NONE, ErrDefers.Never, id)
            self.push(Act.Exit, NONE, 0, check_types.UNIT, id)
            return NONE
        }
        let depth = self.loops[self.loops.len() - 1]
        self.cleanup(&h, s, body, depth, NONE, ErrDefers.Never, id)
        self.push(act, 0, 0, 0, id)
        NONE
    }

    // An operator with two sides. Only literals have no other kind, and nothing to do.
    fn binary(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        if !hir.is_binary(node.op) { return NONE }
        let _ = self.expr(&h, s, body, node.a)
        if node.op != Op.And && node.op != Op.Or {
            let _ = self.expr(&h, s, body, node.b)
            return NONE
        }
        let start = self.open_at(Act.Branch, 0, id)
        let first = self.open(Act.Arm, 0)
        let _ = self.expr(&h, s, body, node.b)
        self.end_arm(first)
        let second = self.open(Act.Arm, 0)
        self.end_arm(second)
        self.close(start, Act.EndBranch)
        NONE
    }

    // `x?`
    fn question(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let val = self.expr(&h, s, body, node.a)
        let item = h.pool.item(body.node(self.plain(body, node.a)).ty)
        let ty = if item.row() == h.decls.std_item(names.RESULT) { h.pool.list(item)[checked 1] } else { check_types.UNIT }
        let start = self.open(Act.Branch, 0)
        let first = self.open(Act.Arm, 0)
        let err = self.derive(&h, s, [val][..], ty)
        self.cleanup(&h, s, body, 0, err, ErrDefers.Always, id)
        self.push(Act.Exit, err, 0, ty, id)
        self.end_arm(first)
        let second = self.open(Act.Arm, 0)
        self.end_arm(second)
        self.close(start, Act.EndBranch)
        self.derive(&h, s, [val][..], node.ty)
    }

    fn slice(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let base = self.plain(body, node.a)
        let ty = body.node(base).ty
        let held = self.operand(&h, s, body, base)
        let writes = h.pool.item(node.ty).kind == Kind.SliceMut
        let lent = if writes { self.exclusive_place(&h, s, body, base) } else { NONE }
        var storage = NONE
        if lent == NONE {
            if is_place(body, base) { storage = self.contents(h, body, base) } else if !views.is_fat_view(h.pool.item(ty).kind, ty) { storage = self.temp(held) }
        }
        let view = if storage == NONE { NONE } else { self.borrow(storage) }
        for i in 0..2u32 { if body.number(node.b + i) != NONE { let _ = self.expr(&h, s, body, body.number(node.b + i)) } }
        // The bounds may still read the source, so only here the view is the only one.
        if lent != NONE {
            self.push(Act.Lend, lent, held, 0, id)
        } else if writes && storage != NONE {
            // It can write the elements, but not replace the source or change its size.
            let elements = self.made.join(storage, Step.Any, 0)
            self.modify(elements, check_types.UNIT, id)
            let out = self.new_val()
            self.push(Act.BorrowMut, storage, out, 0, NONE)
            return self.derive(&h, s, [out][..], node.ty)
        }
        self.derive(&h, s, [held, view][..], node.ty)
    }

    fn lanes(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let args = body.list(node.b)
        if node.a == names.LOAD || node.a == names.LOAD_UNCHECKED {
            let _ = self.operand(&h, s, body, args[checked 0])
            let _ = self.expr(&h, s, body, args[checked 1])
            return self.new_val()
        }
        if node.a != names.STORE && node.a != names.STORE_UNCHECKED { return self.owned(&h, s, body, args, node.ty) }
        let place = body.node(args[checked 1]).a
        let _ = self.expr(&h, s, body, args[checked 0])
        self.indices(&h, s, body, place)
        let _ = self.expr(&h, s, body, args[checked 2])
        let to = self.contents(h, body, place)
        let elements = self.made.join(to, Step.Any, 0)
        self.modify(elements, h.pool.item(body.node(args[checked 0]).ty).a, id)
        self.new_val()
    }

    fn built_in(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let args = body.list(node.b + 1)
        // The pointers to the elements of `for x in slice` view what the slice views.
        if node.a == names.SLICE_RAW_PTR || node.a == names.SLICE_MUT_RAW_PTR || node.a == names.PTR_OFFSET_USIZE || node.a == names.PTR_READ_AT {
            let val = self.operand(&h, s, body, args[checked 0])
            for arg in args[checked 1..] { let _ = self.expr(&h, s, body, arg) }
            return self.derive(&h, s, [val][..], node.ty)
        }
        let val = self.call(&h, s, body, id, NONE, NONE, args)
        if node.a == names.ABORT { self.push(Act.Never, 0, 0, 0, NONE) }
        val
    }

    fn call_value(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let callee = h.pool.item(body.node(node.a).ty)
        if callee.kind == Kind.BoxedFn || callee.kind == Kind.CFnType {
            var made = List[Arg].new()
            made.push(self.value_arg(&h, s, body, node.a, Conv.Let, false))
            for arg in body.list(node.b) { made.push(self.value_arg(&h, s, body, arg, Conv.Let, false)) }
            let first = self.made.args.len().wrapping_to_u32()
            self.made.args.extend_from_slice(made[..])
            return self.finish_call(&h, s, Call(callee: NONE, is_std: true, is_direct: false, clears: false, first: first, count: made.len().wrapping_to_u32(), ret: node.ty), id)
        }
        if callee.kind != Kind.FnItem { return self.call(&h, s, body, id, NONE, node.a, body.list(node.b)) }
        if !hir.runs_something(body, node.a) { return self.call(&h, s, body, id, body.node(node.a).ty, NONE, body.list(node.b)) }
        // The function is known, but the place may check an index.
        let from = self.begin()
        let _ = self.expr(&h, s, body, node.a)
        let kept = self.kept(body, node.a)
        self.push(Act.Bind, kept, NONE, 0, NONE)
        self.end(from)
        let val = self.call(&h, s, body, id, body.node(node.a).ty, NONE, body.list(node.b))
        self.push(Act.End, kept, NONE, 0, id)
        val
    }

    fn spawn(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        if node.a == NONE {
            let val = self.expr(&h, s, body, node.b)
            self.push(Act.ToThread, val, node.b, 0, node.b)
            return self.derive(&h, s, [val][..], node.ty)
        }
        let _ = self.expr(&h, s, body, node.a)
        let closure = self.value_arg(&h, s, body, node.b, Conv.Move, false)
        let first = self.made.args.len().wrapping_to_u32()
        self.made.args.push(closure.clone())
        let out = self.finish_call(&h, s, Call(callee: NONE, is_std: false, is_direct: false, clears: false, first: first, count: 1, ret: node.ty), id)
        if is_place(body, node.a) {
            let path = self.path(h, body, node.a)
            self.push(Act.Spawn, path, closure.val, 0, id)
        }
        out
    }

    fn par_for(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let kernel = node.a.to_usize()
        // The function first, whose body nothing else reads.
        for i in [6u32, 1, 2, 3, 4][..] { if body.number(node.b + i) != NONE { let _ = self.expr(&h, s, body, body.number(node.b + i)) } }
        var made = List[Arg].new()
        for (i, from) in body.list(node.b + 8).iter().enumerate() {
            let of = body.kernels[checked kernel].locals[checked i]
            let is_written = of.flags & hir.IS_VAR != 0
            if !views.is_aggregate(h.pool.item(of.ty).kind) {
                made.push(self.value_arg(&h, s, body, from, Conv.Let, !is_written))
                continue
            }
            let path = self.path(h, body, from)
            let val = self.access(&h, s, Act.Read, path, of.ty, from)
            let is_exclusive = self.views.is_exclusive(&h, s, of.ty)
            if is_exclusive && !is_written {
                let behind = self.made.join(path, Step.Deref, 0)
                self.push(Act.Read, behind, NONE, check_types.UNIT, from)
            }
            let conv = if is_written { Conv.Inout } else { Conv.Let }
            made.push(Arg(conv: conv, ty: of.ty, place: if is_written { path } else { NONE }, lend: if is_written && is_exclusive { path } else { NONE }, val: val, ptr: self.borrow(path), at: id))
        }
        let first = self.made.args.len().wrapping_to_u32()
        self.made.args.extend_from_slice(made[..])
        self.push(Act.ParFor, self.made.calls.len().wrapping_to_u32(), NONE, 0, id)
        self.made.calls.push(Call(callee: NONE, is_std: false, is_direct: false, clears: false, first: first, count: made.len().wrapping_to_u32(), ret: check_types.UNIT))
        // What it returns is `Sendable`, so there is no view in it.
        NONE
    }

    fn inside(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let on = self.plain(body, node.a)
        // The address of a slot in a `Pool` is of the `Pool`.
        let is_slot = body.node(on).op == Op.Call && h.pool.item(body.node(on).ty).kind == Kind.Ptr
        let of = if is_slot { self.plain(body, body.list(body.node(on).b)[checked 0]) } else { on }
        // The address in a `RegionBox` has no loans, so the box is read.
        let val = if is_place(body, on) && views.lang_of(h, s, body.node(on).ty) == names.REGION_BOX {
            let path = self.path(h, body, on)
            self.access(&h, s, Act.Read, path, body.node(on).ty, on)
        } else { self.operand(&h, s, body, on) }
        let closure = self.expr(&h, s, body, body.number(node.b))
        let place = if is_place(body, of) { self.path(h, body, of) } else { self.temp(val) }
        let out = if self.views.is_result(&h, s, node.ty) { self.new_val() } else { NONE }
        let number = self.made.insides.len().wrapping_to_u32()
        self.made.insides.push(Inside(place: place, val: val, ty: body.node(if is_place(body, of) { of } else { on }).ty, closure: closure, node: body.number(node.b)))
        self.push(Act.Inside, number, out, node.ty, id)
        out
    }

    fn closure(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let first = body.number(node.b)
        let captured = body.list(node.b + 2)
        let count = captured.len().wrapping_to_u32()
        var made = List[Capture].new()
        for (i, from) in captured.iter().enumerate() {
            let local = first + i.wrapping_to_u32()
            let flags = body.locals[checked local.to_usize()].flags
            if flags & (hir.IS_MOVE | hir.IS_COPIED) != 0 {
                let path = self.exclusive_place(&h, s, body, from)
                let val = self.operand(&h, s, body, from)
                made.push(Capture(local: local, is_own: true, changes: false, path: path, val: val, at: from))
                continue
            }
            let path = self.path(h, body, from)
            // It is a name for the variable.
            let _ = self.made.local(local)
            self.made.starts[checked local.to_usize()] = path
            made.push(Capture(local: local, is_own: false, changes: flags & hir.IS_INOUT != 0, path: path, val: NONE, at: from))
        }
        let out = self.new_val()
        let number = self.made.closures.len().wrapping_to_u32()
        let start = self.made.captures.len().wrapping_to_u32()
        self.made.captures.extend_from_slice(made[..])
        self.push(Act.Closure, number, out, 0, id)
        let from = self.made.entries.len().wrapping_to_u32()
        self.made.closures.push(Closure(node: id, first: start, count: count, param: first + count, params: body.number(node.b + 3 + count), start: from, end: 0, vals_from: self.made.count, vals_to: 0, hidden_from: self.made.hidden.len().wrapping_to_u32(), hidden_to: 0))
        // Nothing of what is around it runs in it.
        var around = (List[Cleanup].new(), List[usize].new(), List[Receiver].new(), List[u32].new())
        swap(&around.0, &self.cleanups)
        swap(&around.1, &self.loops)
        swap(&around.2, &self.receivers)
        swap(&around.3, &self.successes)
        self.note_successes(h, body, node.a)
        for local in first..first + count { if body.locals[checked local.to_usize()].flags & hir.IS_GIVEN != 0 { self.cleanups.push(Cleanup.Local(local, NONE)) } }
        self.whole(&h, s, body, node.a, body.node(self.plain(body, node.a)).ty, false, node.a)
        swap(&around.0, &self.cleanups)
        swap(&around.1, &self.loops)
        swap(&around.2, &self.receivers)
        swap(&around.3, &self.successes)
        self.made.closures[checked number.to_usize()].end = self.made.entries.len().wrapping_to_u32()
        self.made.closures[checked number.to_usize()].vals_to = self.made.count
        self.made.closures[checked number.to_usize()].hidden_to = self.made.hidden.len().wrapping_to_u32()
        self.push(Act.EndClosure, number, 0, 0, id)
        out
    }

    fn matched(inout self, inout h: Heads, s: Sources, body: Body, id: u32) -> u32 {
        let node = body.node(id)
        let on = self.plain(body, node.a)
        let value = self.operand(&h, s, body, on)
        let exclusive = self.exclusive_place(&h, s, body, on)
        let pointer = if is_place(body, on) { self.reference(&h, s, body, on, on) } else { NONE }
        let out = self.new_val()
        var is_known = false
        let start = self.open_at(Act.Branch, 0, id)
        for i in 0..body.number(node.b) {
            let made = body.number(node.b + 2 + 2 * i)
            let arm = self.open_at(Act.Arm, 0, made)
            let depth = self.cleanups.len()
            self.bind_pattern(&h, s, body, body.number(node.b + 1 + 2 * i), value, pointer, exclusive)
            let val = self.expr(&h, s, body, made)
            self.cleanup(&h, s, body, depth, val, ErrDefers.Never, made)
            self.cleanups.truncate(depth)
            if val != NONE {
                is_known = true
                self.derive_into([val][..], out, NONE)
            }
            self.end_arm(arm)
        }
        self.close(start, Act.EndBranch)
        if is_known { out } else { NONE }
    }

    fn bind_pattern(inout self, inout h: Heads, s: Sources, body: Body, id: u32, value: u32, pointer: u32, exclusive: u32) {
        let node = body.node(id)
        if node.op == Op.VariantPattern || node.op == Op.PartsPattern {
            for part in body.list(node.a) { self.bind_pattern(&h, s, body, part, value, pointer, exclusive) }
        }
        if node.op != Op.Bind { return }
        let ty = body.locals[checked node.a.to_usize()].ty
        // A place is matched where it is: a part that is not `Copy` is another name for it.
        if pointer != NONE && !self.is_copy(&h, s, ty) {
            self.push(Act.BindRef, node.a, pointer, 0, NONE)
        } else {
            let val = self.derive(&h, s, [value][..], ty)
            if exclusive != NONE && self.views.is_exclusive(&h, s, ty) { self.push(Act.Lend, exclusive, val, 0, id) }
            self.push(Act.Bind, node.a, val, 0, NONE)
        }
        self.cleanups.push(Cleanup.Local(node.a, NONE))
    }
}

@derive(Copy)
type Callee {
    row: RowId,
    is_std: bool,
}

// Whether an exclusive view writes to what it points at, and does not go over it.
pub fn is_direct(h: Heads, s: Sources, ty: u32) -> bool {
    if h.pool.item(ty).kind == Kind.SliceMut { return true }
    let lang = views.lang_of(h, s, ty)
    lang == names.MUT_ELEM || lang == names.REGION_BOX
}

fn is_of_local(body: Body, id: u32) -> bool {
    var at = body.node(id)
    while at.op == Op.Field || at.op == Op.Index { at = body.node(at.a) }
    at.op == Op.Local
}

pub fn is_place(body: Body, id: u32) -> bool {
    let node = body.node(id)
    match node.op {
        Op.Local => true,
        Op.ExternGlobal => true,
        Op.Index => true,
        Op.Deref => true,
        Op.CallPlace => true,
        Op.Field => is_place(body, node.a),
        _ => false,
    }
}

// The `Let` in a block that the compiler made to keep the result of a call, or `NONE`: one that is written, as `unsafe { p.read() }`, is
// like any other value.
fn kept_in(body: Body, node: Node) -> u32 {
    if node.op != Op.Block { return NONE }
    let stmts = body.list(node.a + 1)
    if stmts.is_empty() { return NONE }
    let first = body.node(stmts[0])
    if first.op == Op.Let && body.locals[checked first.a.to_usize()].name == names.NO_NAME { stmts[0] } else { NONE }
}
