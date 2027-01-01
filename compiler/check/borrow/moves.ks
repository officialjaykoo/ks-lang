// The check of moves: nothing uses a value that has moved away, and what is left of a value is known where it is dropped.
//
// It reads the access list of a body that has no other error, once from the front to the end, and holds only what has moved: most
// bodies move little, and one that moves nothing is not read. Where ways meet, a value has moved if it has on one of them; a part of
// a value has to have moved on all of them or on none. Behind a `for` or `while` it can be either, as a `break` may follow the move.
// A loop is read again if it moves something from outside. A place that a moved value cannot come from has no entry in the list, so
// moves out of borrowed values are errors of the check of the body: `cannot_move` below.
//
// A value that is `Copy` moves too, so that a call gets the variable itself and not a copy. If something needs the variable later, that
// is no error: its moves become copies, and the list is made again.
//
// The first error ends the reading. The list is then made once more with its statements marked, and read with what the check of a
// body does too: a statement with an error is left out, and so is each one that needs the names it declares.

use base.names
use check.body.check_bodies
use check.borrow.access
use check.borrow.access.Accesses
use check.borrow.access.Act
use check.borrow.access.Conv
use check.borrow.access.Step
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.body.check_places
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NONE

// Not on all ways that lead here.
pub comptime let MAYBE: u32 = 1
// Only on ways that return an `Ok`, so an `errdefer` does not see it.
comptime let SAFE: u32 = 2
// The program has no `move` there.
comptime let UNMARKED: u32 = 4
comptime let BY_LOOP: u32 = 8

// Something that has moved.
@derive(Copy)
pub type Moved {
    pub path: u32,
    pub flags: u32,
    // The entry that moved it.
    pub at: u32,
}

// What is left of a variable where it is dropped or gets a new value: all of it has moved, or these parts.
@derive(Copy)
pub type Left {
    pub entry: u32,
    pub first: u32,
    pub count: u32,
}

@derive(Copy)
type Found {
    kind: Wrong,
    node: u32,
    path: u32,
    // What of it has moved.
    part: u32,
    flags: u32,
    number: u32,
}

// A loop around.
type Frame {
    // That of a `for`.
    block: u32,
    // At the start of an iteration.
    entry: List[Moved],
    // It has a condition or a range, so not every way out is a `break`.
    can_end: bool,
    // Where a `loop` was left first, for the parts of values.
    left: Option[List[Moved]],
    breaks: Option[List[Moved]],
    next: Option[List[Moved]],
}

pub type Moves {
    now: List[Moved],
    // Nothing gets here.
    gone: bool,
    frames: List[Frame],
    // 1 in the block of a `defer` that runs, 2 for an `errdefer`.
    deferred: u32,
    recovers: bool,
    // Locals whose statement failed, and those that say nothing any more as there was an error about them.
    broken: List[u32],
    forgiven: List[u32],
    found: List[Found],
    // An error that counts only if there is no other.
    late: Option[Found],
    // Where something is left out of a drop.
    pub left: List[Left],
    pub parts: List[Moved],
}

impl Moves {
    pub fn new() -> Moves {
        Moves(
            now: List.new(), gone: false, frames: List.new(), deferred: 0, recovers: false, broken: List.new(), forgiven: List.new(), found: List.new(),
            late: None, left: List.new(), parts: List.new(),
        )
    }

    // `recovers` goes on after an error, and needs a list with marks.
    pub fn read(inout self, a: Accesses, body: Body, recovers: bool) {
        self.now.clear()
        self.gone = false
        self.frames.clear()
        self.deferred = 0
        self.recovers = recovers
        self.broken.clear()
        self.forgiven.clear()
        self.found.clear()
        self.late = None
        self.left.clear()
        self.parts.clear()
        let _ = self.run(a, body, 0, a.entries.len())
    }

    // Reads the entries from `from` up to `to`. `false` if there is an error in them.
    fn run(inout self, a: Accesses, body: Body, from: usize, to: usize) -> bool {
        var at = from
        var is_right = true
        while at < to && !self.gone {
            let e = a.entries[checked at]
            at += 1
            match e.act {
                Act.Read => { if !self.is_next(a, body, e) && !self.is_there(a, e.a, e.at) { return false } }
                Act.Target => {
                    let is_there = if e.b == access.IS_FIELD {
                        self.is_target(a, e.a, e.at)
                    } else if e.b == access.IS_ARG {
                        self.is_there(a, e.a, e.at)
                    } else {
                        self.is_there(a, e.a, e.at)
                    }
                    if !is_there { return false }
                }
                Act.Modify => {
                    let next = a.entries[checked at]
                    let is_there = if next.act == Act.Store && next.a == e.a { self.is_target(a, e.a, e.at) } else { self.is_there(a, e.a, e.at) }
                    if !is_there { return false }
                }
                Act.Store => {
                    self.note_left(a, e.a, at - 1)
                    self.give_back(a, e.a)
                }
                Act.Consume => {
                    if !self.is_there(a, e.a, e.at) { return false }
                    self.give_back(a, e.a)
                    let is_marked = body.node(e.at).b != hir.IS_UNMARKED
                    self.now.push(Moved(path: e.a, flags: if is_marked { 0 } else { UNMARKED }, at: at.wrapping_to_u32() - 1))
                }
                Act.Bind => { if e.a.to_usize() < a.starts.len() && a.starts[checked e.a.to_usize()] != NONE { self.give_back(a, a.starts[checked e.a.to_usize()]) } }
                Act.End => {
                    let path = if e.a.to_usize() < a.starts.len() { a.starts[checked e.a.to_usize()] } else { NONE }
                    if path != NONE && !self.now.is_empty() {
                        self.note_left(a, path, at - 1)
                        self.give_back(a, path)
                    }
                }
                Act.Closure => {
                    let of = a.closures[checked e.a.to_usize()]
                    for i in of.first..of.first + of.count {
                        let c = a.captures[checked i.to_usize()]
                        if !c.is_own && !self.is_there(a, c.path, c.at) { return false }
                    }
                    let before = self.now.clone()
                    let is_body_right = self.run(a, body, of.start.to_usize(), of.end.to_usize())
                    self.now = before
                    self.gone = false
                    if !is_body_right { return false }
                    at = of.end.to_usize() + 1
                }
                Act.Deferred => {
                    let outer = self.deferred
                    self.deferred = e.b + 1
                    let is_block_right = self.run(a, body, at, e.a.to_usize())
                    self.deferred = outer
                    if !is_block_right { return false }
                    at = e.a.to_usize()
                }
                Act.Registered => {
                    let before = self.now.clone()
                    let is_block_right = self.run(a, body, at, e.a.to_usize())
                    let local = other_parts(a, before[..], self.now[..])
                    self.now = before
                    self.gone = false
                    if !is_block_right { return false }
                    if local != NONE { return self.wrong_parts(a, if body.node(e.at).op == Op.Defer { mistakes.IN_DEFER } else { mistakes.IN_ERRDEFER }, local, e.at) }
                    at = e.a.to_usize()
                }
                Act.Call => {
                    // What it may change was there first, but another argument may have moved it.
                    let call = a.calls[checked e.a.to_usize()]
                    for i in call.first..call.first + call.count {
                        let arg = a.args[checked i.to_usize()]
                        if arg.conv == Conv.Inout && arg.place != NONE && !self.is_there(a, arg.place, arg.at) { return false }
                    }
                }
                Act.Succeeds => { for i in 0..self.now.len() { self.now[i].flags |= SAFE } }
                Act.Branch => {
                    if !self.branch(a, body, e, at) { return false }
                    at = e.a.to_usize()
                }
                Act.Loop => {
                    if !self.loop_of(a, body, e, at) { return false }
                    at = e.a.to_usize()
                }
                Act.Break => return self.leave(a, e),
                Act.Continue => return self.go_on(a, e.at),
                Act.Exit => { self.gone = true }
                Act.Never => { self.gone = true }
                Act.Block => {
                    if !self.run(a, body, at, e.a.to_usize()) { return false }
                    at = e.a.to_usize()
                }
                Act.Stmt => {
                    let before = self.now.clone()
                    if !self.run(a, body, at, e.a.to_usize()) {
                        is_right = false
                        self.now = before
                        self.gone = false
                        self.forget(a, body, e.at)
                    }
                    at = e.a.to_usize()
                }
                _ => {}
            }
        }
        is_right
    }

    // After an error in the statement `id`.
    fn forget(inout self, a: Accesses, body: Body, id: u32) {
        if id != NONE {
            let node = body.node(id)
            if node.op == Op.Let || node.op == Op.Lend { self.broken.push(node.a) }
            // Its new value is gone, so an older move says nothing about it.
            if hir.is_assign(node.op) {
                var at = body.node(node.a)
                while at.op == Op.Field || at.op == Op.Index { at = body.node(at.a) }
                if at.op == Op.Local { self.forgiven.push(at.a) }
            }
        }
        for local in self.forgiven {
            let path = if local.to_usize() < a.starts.len() { a.starts[checked local.to_usize()] } else { NONE }
            if path != NONE { remove(a, &self.now, path) }
        }
    }

    fn branch(inout self, a: Accesses, body: Body, e: access.Entry, first: usize) -> bool {
        let before = self.now.clone()
        var joined: Option[List[Moved]] = None
        var (at, is_right) = (first, true)
        let op = if e.at == NONE { Op.Unit } else { body.node(e.at).op }
        while a.entries[checked at].act == Act.Arm {
            let arm = a.entries[checked at]
            self.now = before.clone()
            self.gone = false
            let is_arm_right = self.run(a, body, at + 1, arm.a.to_usize())
            at = arm.a.to_usize()
            if !is_arm_right {
                is_right = false
                // The other arms have errors of their own.
                if self.recovers && (op == Op.If || op == Op.Match) { continue }
                return false
            }
            if self.gone { continue }
            match joined {
                None => {}
                Some(other) => {
                    let local = other_parts(a, other[..], self.now[..])
                    if local != NONE {
                        if op == Op.If { return self.wrong_parts(a, mistakes.IN_IF, local, e.at) }
                        if op == Op.Match { return self.wrong_parts(a, mistakes.IN_MATCH, local, arm.at) }
                        if op == Op.And || op == Op.Or { return self.wrong_parts(a, if op == Op.And { mistakes.IN_AND } else { mistakes.IN_OR }, local, body.node(e.at).b) }
                    }
                }
            }
            joined = met(joined, self.now)
        }
        self.gone = joined.is_none()
        self.now = joined.unwrap_or(move before)
        is_right
    }

    fn loop_of(inout self, a: Accesses, body: Body, e: access.Entry, first: usize) -> bool {
        var entry = self.now.clone()
        loop {
            let (left, parts) = (self.left.len(), self.parts.len())
            self.now = entry.clone()
            self.gone = false
            self.frames.push(Frame(block: if e.b == access.OF_FOR { e.at } else { NONE }, entry: entry.clone(), can_end: e.b != 0, left: None, breaks: None, next: None))
            var is_right = self.run(a, body, first, e.a.to_usize() - 1)
            if is_right && !self.gone { is_right = self.go_on(a, loop_block(body, e.at)) }
            let frame = self.frames.pop().unwrap()
            if !is_right { return false }
            if let_grow(a, &entry, frame.next) {
                self.left.truncate(left)
                self.parts.truncate(parts)
                continue
            }
            self.gone = frame.breaks.is_none()
            self.now = (move frame.breaks).unwrap_or(move entry)
            return true
        }
    }

    // A `break`, or the end of a loop that a condition ends.
    fn leave(inout self, a: Accesses, e: access.Entry) -> bool {
        self.gone = true
        let at = self.frames.len() - 1
        let is_condition = e.b != 0
        let local = if is_condition {
            other_parts(a, self.frames[checked at].entry[..], self.now[..])
        } else {
            match self.frames[checked at].left {
                Some(other) => other_parts(a, other[..], self.now[..]),
                None => NONE,
            }
        }
        // It ends without the move too, so what is behind it does not know. The value gets a flag for the part: see `mir/drops.ks`.
        if !self.frames[checked at].can_end && self.frames[checked at].left.is_none() { self.frames[checked at].left = Some(self.now.clone()) }
        self.frames[checked at].breaks = met(self.frames[checked at].breaks, self.now)
        if local == NONE { return true }
        self.wrong_parts(a, if is_condition { mistakes.IN_LOOP } else { mistakes.LEAVING }, local, e.at)
    }

    fn go_on(inout self, a: Accesses, node: u32) -> bool {
        self.gone = true
        let at = self.frames.len() - 1
        let local = other_parts(a, self.frames[checked at].entry[..], self.now[..])
        self.frames[checked at].next = met(self.frames[checked at].next, self.now)
        if local == NONE { return true }
        self.wrong_parts(a, mistakes.IN_LOOP, local, node)
    }

    // Whether a `for` takes its next element from a list that an earlier iteration moved. The error is at the `move`: it runs again.
    fn is_next(self, a: Accesses, body: Body, e: access.Entry) -> bool {
        if self.now.is_empty() || self.frames.is_empty() { return false }
        let around = self.frames[checked self.frames.len() - 1].block
        // What is written in front of the block, but for the condition of a `while`.
        if around == NONE || body.node(e.at).first >= body.node(around).first { return false }
        self.now.iter().any(fn(m) => m.flags & BY_LOOP != 0 && is_in(a, e.a, m.path))
    }

    // Whether a place has a value, and all of it. If not, that is an error at `node`.
    fn is_there(inout self, a: Accesses, path: u32, node: u32) -> bool {
        if self.now.is_empty() && self.broken.is_empty() { return true }
        let root = a.path(path).root
        if self.is_broken(a, root) { return false }
        var found: Option[Moved] = None
        // Of several parts the first one in the type counts.
        for m in self.now {
            if a.path(m.path).root != root || !(is_in(a, path, m.path) || (is_in(a, m.path, path) && is_plain(a, path))) { continue }
            let is_first = match found {
                Some(other) => is_before(a, m.path, other.path),
                None => true,
            }
            if is_first { found = Some(m) }
        }
        match found {
            Some(m) => {
                if self.deferred != 0 { return self.used_later(a, m) }
                let kind = if m.path == root { Wrong.UsesMoved } else if is_in(a, path, m.path) { Wrong.UsesMovedField } else { Wrong.UsesMovedPart }
                self.wrong(a, Found(kind: kind, node: node, path: path, part: m.path, flags: m.flags, number: 0))
            }
            None => true,
        }
    }

    // Whether a place can get a new value: what it is a part of has to be there.
    fn is_target(inout self, a: Accesses, path: u32, node: u32) -> bool {
        let of = a.path(path)
        if self.is_broken(a, of.root) { return false }
        if self.deferred != 0 && of.depth > 0 || !is_plain(a, path) { return self.is_there(a, path, node) }
        // A new value for a variable that lost a part: the old one is dropped as a whole or not at all.
        if self.deferred != 0 { for m in self.now.clone().into_iter() { if m.path != path && is_in(a, m.path, path) { return self.used_later(a, m) } } }
        var of_moved = NONE
        for m in self.now { if m.path != path && is_in(a, path, m.path) { of_moved = m.path } }
        of_moved == NONE || self.wrong(a, Found(kind: Wrong.AssignsMoved, node: node, path: path, part: of_moved, flags: 0, number: 0))
    }

    fn is_broken(self, a: Accesses, root: u32) -> bool {
        if self.broken.is_empty() || a.path(root).step != Step.Local { return false }
        let local = a.path(root).number
        self.broken.contains(local)
    }

    // The block of a `defer` uses something that moved behind it. Before it, that would be an error where it stands.
    fn used_later(inout self, a: Accesses, m: Moved) -> bool {
        if self.deferred == 2 && m.flags & SAFE != 0 { return true }
        if self.late.is_none() {
            self.late = Some(Found(kind: Wrong.MovedBeforeDefer, node: a.entries[checked m.at.to_usize()].at, path: m.path, part: m.path, flags: m.flags, number: self.deferred - 1))
        }
        true
    }

    fn wrong(inout self, a: Accesses, e: Found) -> bool {
        // The block of a `defer` had its errors where it stands.
        if self.deferred != 0 { return true }
        self.forgiven.push(a.path(a.path(e.path).root).number)
        self.found.push(move e)
        false
    }

    // `local` lost other parts on another way.
    fn wrong_parts(inout self, a: Accesses, number: u32, local: u32, node: u32) -> bool {
        let path = a.starts[checked local.to_usize()]
        self.wrong(a, Found(kind: Wrong.MovesPart, node: node, path: path, part: path, flags: 0, number: number))
    }

    fn give_back(inout self, a: Accesses, path: u32) {
        if !self.now.is_empty() { remove(a, &self.now, path) }
    }

    // Notes what has moved of a place that is dropped at `entry`, or that is a part of something that has.
    fn note_left(inout self, a: Accesses, path: u32, entry: usize) {
        let first = self.parts.len()
        for m in self.now { if is_in(a, m.path, path) || is_in(a, path, m.path) { self.parts.extend_from_slice([m][..]) } }
        if self.parts.len() > first { self.left.push(Left(entry: entry.wrapping_to_u32(), first: first.wrapping_to_u32(), count: (self.parts.len() - first).wrapping_to_u32())) }
    }
}

// The block that ends an iteration, for errors: that of the program, also in a `for` over an iterator.
fn loop_block(body: Body, id: u32) -> u32 {
    if body.node(id).op != Op.Block { return id }
    let list = body.list(body.node(id).a + 1)
    if list.len() != 1 { return id }
    let only = body.node(list[checked 0])
    if only.op != Op.Match || only.first != body.node(id).first { return id }
    body.number(only.b + 2)
}

// Whether `path` is `of` or a part of it.
pub fn is_in(a: Accesses, path: u32, of: u32) -> bool {
    var at = path
    let depth = a.path(of).depth
    while a.path(at).depth > depth { at = a.path(at).up }
    at == of
}

// Whether only fields lead there.
fn is_plain(a: Accesses, path: u32) -> bool {
    var at = a.path(path)
    while at.depth > 0 {
        if at.step != Step.Field { return false }
        at = a.path(at.up)
    }
    true
}

// By the numbers of the fields, and a value before its parts.
pub fn is_before(a: Accesses, x: u32, y: u32) -> bool {
    if is_in(a, y, x) { return true }
    if is_in(a, x, y) { return false }
    var (p, q) = (x, y)
    while a.path(p).depth > a.path(q).depth { p = a.path(p).up }
    while a.path(q).depth > a.path(p).depth { q = a.path(q).up }
    while a.path(p).up != a.path(q).up {
        p = a.path(p).up
        q = a.path(q).up
    }
    a.path(p).number < a.path(q).number
}

// Removes `path` and all parts of it.
fn remove(a: Accesses, inout list: List[Moved], path: u32) {
    list.retain(fn(of) => !is_in(a, of.path, path))
}

fn find(list: Slice[Moved], path: u32) -> Option[Moved] {
    for m in list { if m.path == path { return Some(m) } }
    None
}

// The first variable that lacks other parts in one of them than in the other, or `NONE`.
fn other_parts(a: Accesses, x: Slice[Moved], y: Slice[Moved]) -> u32 {
    var found = NONE
    for m in x { if a.path(m.path).depth > 0 && find(y, m.path).is_none() { found = found.min(a.path(a.path(m.path).root).number) } }
    for m in y { if a.path(m.path).depth > 0 && find(x, m.path).is_none() { found = found.min(a.path(a.path(m.path).root).number) } }
    found
}


// Two ways meet.
fn join(inout into: List[Moved], other: Slice[Moved]) {
    for i in 0..into.len() {
        match find(other, into[i].path) {
            Some(m) => { into[i].flags = (into[i].flags | m.flags) & !SAFE | (into[i].flags & m.flags & SAFE) }
            None => { into[i].flags |= MAYBE }
        }
    }
    for m in other {
        if find(into[..], m.path).is_some() { continue }
        into.push(Moved(path: m.path, flags: m.flags | MAYBE, at: m.at))
    }
}

fn met(known: Option[List[Moved]], other: List[Moved]) -> Option[List[Moved]] {
    match known {
        Some(list) => {
            var all = list.clone()
            join(&all, other[..])
            Some(all)
        }
        None => Some(other.clone()),
    }
}

// Adds to the start of an iteration what the one before may have moved. `false` if that is nothing new.
fn let_grow(a: Accesses, inout entry: List[Moved], next: Option[List[Moved]]) -> bool {
    match next {
        None => false,
        Some(moved) => {
            var grows = false
            for i in 0..entry.len() {
                if entry[i].flags & MAYBE == 0 && find(moved[..], entry[i].path).is_none() {
                    entry[i].flags |= MAYBE
                    grows = true
                }
            }
            for m in moved {
                if find(entry[..], m.path).is_some() { continue }
                remove(a, &entry, m.path)
                entry.push(Moved(path: m.path, flags: m.flags | MAYBE | BY_LOOP, at: m.at))
                grows = true
            }
            grows
        }
    }
}

// How a place is used: as a value, or because the program says that it moves, there or as an argument.
pub comptime let AS_VALUE: u32 = 0
pub comptime let AS_MOVE: u32 = 1
pub comptime let AS_ARGUMENT: u32 = 2

impl Checker {
    // Checks the moves of the body, which has no other error. `false` if there is one.
    pub fn check_moves(inout self, inout h: Heads, s: Sources) -> bool {
        self.flow.is_ready = false
        if !self.body.nodes.iter().any(fn(node) => node.op == Op.Move) { return true }
        let notes = h.notes
        h.notes = false
        loop {
            self.flow.build(&h, s, self.body, false)
            self.moves.read(self.flow.made, self.body, false)
            if !self.moves.found.is_empty() {
                self.flow.build(&h, s, self.body, true)
                self.moves.read(self.flow.made, self.body, true)
            }
            var paths = self.moves.found.iter().map(fn(e) => e.path).collect[List[u32]]()
            match self.moves.late {
                Some(e) => paths.push(e.path),
                None => {}
            }
            var keeps = false
            for path in paths {
                let local = self.flow.made.path(self.flow.made.path(path).root).number
                keeps |= self.keep(&h, s, local, local + 1)
            }
            if !keeps { break }
        }
        var found = List[Found].new()
        swap(&found, &self.moves.found)
        if found.is_empty() {
            match self.moves.late {
                Some(e) => found.push(move e),
                None => {}
            }
        }
        for (i, e) in found.iter().enumerate() {
            let local = self.flow.made.path(self.flow.made.path(e.path).root).number
            if self.left_out.contains(local) { continue }
            // One place in a `defer` or a loop can be reached twice.
            if found[checked ..i].iter().any(fn(known) => known.node == e.node && known.kind == e.kind && known.path == e.path) { continue }
            // The place itself, without a `move` in front, or what an index in it is taken of.
            var at = self.body.node(e.node)
            if e.kind != Wrong.MovesPart && e.kind != Wrong.MovedBeforeDefer {
                if at.op == Op.Move || at.op == Op.Inout { at = self.body.node(at.a) }
                var inner = at
                while inner.op == Op.Index || inner.op == Op.Field {
                    let base = self.body.node(inner.a)
                    if inner.op == Op.Index { at = base }
                    inner = base
                }
            }
            var made = BodyError.new(e.kind, at.first, at.last)
            made.name = self.body.locals[checked self.flow.made.path(self.flow.made.path(e.path).root).number.to_usize()].name
            made.other = if e.kind == Wrong.UsesMoved { e.flags & BY_LOOP } else { e.number }
            made.node = NONE
            made.number = self.missing.len().wrapping_to_u32()
            let _ = self.push_path(&h, s, e.path)
            let ty = self.push_path(&h, s, e.part)
            if e.flags & UNMARKED != 0 { made.node = h.copy_fix(s, self.module, ty).unwrap_or(NONE) }
            self.record(made, at.first, at.last)
        }
        h.notes = notes
        found.is_empty()
    }

    // Makes each move of the variables from `first` up to `end` a copy, if the type is `Copy`. `false` if there is none.
    pub fn keep(inout self, inout h: Heads, s: Sources, first: u32, end: u32) -> bool {
        var keeps = false
        for i in 0..self.body.nodes.len() {
            let node = self.body.nodes[i]
            if node.op != Op.Move { continue }
            let of = self.body.node(node.a)
            if of.op != Op.Local || of.a < first || of.a >= end || !bounds.copies(&h, s, node.ty).unwrap_or(false) { continue }
            self.body.nodes[i] = of
            keeps = true
        }
        keeps
    }

    // Adds the names of the fields on the way to a path to `missing`, behind their number, and gives its type. A part of a tuple is
    // its number with `IS_NUMBER`.
    fn push_path(inout self, inout h: Heads, s: Sources, path: u32) -> u32 {
        var steps = List[u32].new()
        var at = self.flow.made.path(path)
        while at.depth > 0 {
            if at.step != Step.Field { steps.clear() } else { steps.push(at.number) }
            at = self.flow.made.path(at.up)
        }
        self.missing.push(steps.len().wrapping_to_u32())
        var ty = self.body.locals[checked at.number.to_usize()].ty
        for step in steps.iter().rev() { ty = self.push_field(&h, s, ty, step) }
        ty
    }

    fn push_field(inout self, inout h: Heads, s: Sources, ty: u32, number: u32) -> u32 {
        let item = h.pool.item(ty)
        if item.kind == Kind.Tuple {
            self.missing.push(number | mistakes.IS_NUMBER)
            return h.pool.list(item)[checked number.to_usize()]
        }
        self.missing.push(h.member_at(s, item.row(), number).name)
        h.field(s, ty, number.to_usize()).unwrap_or(check_types.ERROR)
    }

    // The error for a use that needs to own a place that belongs to something else. `at` is where, and `how` is one of
    // those above.
    pub fn cannot_move(inout self, inout h: Heads, s: Sources, id: u32, how: u32, at: tree.Node) -> Result[Fail, Fail] {
        let ty = self.ty(id)
        var steps = List[u32].new()
        var (root, is_path, holds) = (id, true, NONE)
        loop {
            let node = self.body.node(root)
            if node.op == Op.Field {
                steps.push(node.b)
                if self.has_own_drop(h, self.ty(node.a)) { holds = self.ty(node.a) }
            } else if node.op == Op.Index {
                is_path = false
            } else if node.op == Op.Deref && self.is_place(node.a) {
                is_path = false
            } else {
                break
            }
            root = node.a
        }
        let of = self.body.node(root)
        var e = BodyError.new(Wrong.MovesLent, at.first, at.last)
        e.ty = ty
        e.node = h.copy_fix(s, self.module, ty)?
        if of.op != Op.Local {
            e.kind = Wrong.MovesPlace
            if of.op == Op.CallPlace { return Ok(self.fail(e)) }
            e.other = if of.b == check_places.IS_ELEMENT { 1 } else { 2 }
            if e.other == 2 {
                e.ty2 = self.ty(of.a)
                let call = self.body.node(of.a)
                if call.op == Op.Try { e.name = names.NO_NAME } else if call.op == Op.Call { e.name = h.decls.rows[checked h.pool.item(call.a).row()].name } else { return Err(Fail.Open) }
            }
            return Ok(self.fail(e))
        }
        let local = self.body.locals[checked of.a.to_usize()]
        e.name = local.name
        let is_captured = local.flags & hir.IS_CAPTURED != 0
        let is_lent_capture = is_captured && local.flags & (hir.IS_MOVE | hir.IS_COPIED) == 0
        if is_path && !is_lent_capture {
            // Only of a value that is its own something could move out.
            let is_own = is_captured || self.states[checked of.a.to_usize()] & check_bodies.BORROWED == 0
            if is_own && holds != NONE {
                e.kind = Wrong.MovesFromDrop
                e.ty = holds
                e.other = 0
                return Ok(self.fail(e))
            }
            if is_captured {
                e.kind = Wrong.MovesCapture
                return Ok(self.fail(e))
            }
            if how != AS_VALUE || self.op(id) == Op.Local { return Ok(self.fail(e)) }
        } else if how == AS_MOVE || (how == AS_ARGUMENT && is_captured) {
            e.kind = Wrong.MovesIndexed
            return Ok(self.fail(e))
        }
        let last = self.body.node(id)
        e.first = last.first
        e.last = last.last
        e.kind = Wrong.MovesPartOfLent
        e.ty2 = if bounds.implements(&h, s, h.decls.std_item(names.CLONE), ty)? { ty } else { check_types.ERROR }
        e.other = if last.op == Op.Index {
            let list = h.pool.item(self.ty(last.a))
            if list.kind == Kind.Declared && list.row() == self.std.list { mistakes.OF_LIST } else { mistakes.OF_INDEX }
        } else if is_path && !is_lent_capture {
            mistakes.OF_PATH
        } else if last.op == Op.Deref && self.op(last.a) == Op.Local {
            mistakes.OF_PATH
        } else {
            mistakes.OF_PLACE
        }
        e.number = self.missing.len().wrapping_to_u32()
        self.missing.push(steps.len().wrapping_to_u32())
        var part = local.ty
        if e.other == mistakes.OF_PATH { for step in steps.iter().rev() { part = self.push_field(&h, s, part, step) } }
        Ok(self.fail(e))
    }
}
