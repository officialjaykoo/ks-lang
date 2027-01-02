// The check of bodies on several threads.
//
// A round is a list of bodies that do not need each other. In it all shared data is only read, and there are no locks: each thread has a copy of
// the heads, with a pool of its own, and takes the next few bodies of the list. Behind the round one thread goes through the bodies in the order of
// a check without threads. It takes over each body whose check left nothing else behind, with its types under the ids of the shared pool,
// and checks all others itself: see `Heads.trace`. So every error comes from that one thread, and neither the number of threads nor
// their speed can be seen in what the check says.
//
// All bodies of the program are one round. The bodies of std that are instances come in one round for each step from what calls to what is
// called. An instance of a generic body of the program is only that body with other types, so it is made between the rounds.
//
// The number of threads is that of the scheduler: see `KS_THREADS`. With one there are no rounds.

use base.ids
use base.ids.NO_ROW
use base.ids.RowId
use check.body.check_bodies
use check.body.check_bodies.BodyState
use check.body.callables.ClosureInfo
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Body
use check.body.hir.Op
use check.body.instances
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE
use std.sync.AtomicUsize
use std.sync.Ordering

// With fewer functions the copies of the heads cost more than the threads save. Without this round there are no others.
comptime let FEWEST: usize = 256
// The same for a round of instances, for which the copies are there.
comptime let FEWEST_MORE: usize = 24
// How many a thread takes at once.
comptime let STEP: usize = 4

@derive(Copy)
type Made {
    task: u32,
    number: u32,
    sym_start: u32,
    sym_end: u32,
}

@derive(Copy)
type RowMade {
    worker: u32,
    number: u32,
    sym_start: u32,
    sym_end: u32,
}

pub type Crew {
    workers: List[Option[Worker]],
    // By row and by `FnItem`: the worker, body number, and symbol-index range it made.
    rows: Map[u32, RowMade],
    items: Map[u32, RowMade],
}

type Worker {
    heads: Heads,
    // The ids below this one are the same in both pools. For each of the others the one in the shared pool, and the other way round, or `NONE`.
    common: u32,
    out: List[u32],
    into: List[u32],
    // Of the last round: the place in the list, the number of the body, and its symbol-index slice.
    made: List[Made],
}

impl Crew {
    pub fn new() -> Crew {
        Crew(workers: List.new(), rows: Map.new(), items: Map.new())
    }

    fn made_by(self, worker: usize) -> List[Made] {
        match self.workers[checked worker] {
            Some(w) => w.made.clone(),
            None => List.new(),
        }
    }
}

impl Heads {
    // Checks the functions of the program that are checked for themselves.
    pub fn check_ahead(inout self, s: Sources) {
        if par_num_threads() < 2 { return }
        var rows = List[u32].new()
        for id in ids.rows(self.decls.first_of_program(s.std.len()), self.decls.end()) {
            if self.decls.rows[checked id].kind == NodeKind.Fn && self.code.states[checked id] == BodyState.Unchecked && !self.has_kept(id) { rows.push(id.n) }
        }
        if rows.len() < FEWEST { return }
        self.round(s, rows, true)
        for i in 0..self.crew.workers.len() {
            for made in self.crew.made_by(i).into_iter() {
                let _ = self.crew.rows.insert(rows[checked made.task.to_usize()], RowMade(worker: i.wrapping_to_u32(), number: made.number, sym_start: made.sym_start, sym_end: made.sym_end))
            }
        }
    }

    // Makes the bodies of the instances from `first` on that are of std.
    pub fn make_ahead(inout self, s: Sources, first: usize) {
        if self.crew.workers.is_empty() { return }
        var items = List[u32].new()
        for it in self.code.instances.list[checked first..] {
            if it.number != NONE || self.has_param(it.item) || self.decls.module(self.decls.rows[checked it.row]) != STD { continue }
            if self.kept_instance(it.item) == NONE { items.push(it.item) }
        }
        if items.len() < FEWEST_MORE { return }
        self.round(s, items, false)
        for i in 0..self.crew.workers.len() {
            for made in self.crew.made_by(i).into_iter() {
                let _ = self.crew.items.insert(items[checked made.task.to_usize()], RowMade(worker: i.wrapping_to_u32(), number: made.number, sym_start: made.sym_start, sym_end: made.sym_end))
            }
        }
    }

    fn round(inout self, s: Sources, tasks: List[u32], is_rows: bool) {
        var workers = List[Option[Worker]].new()
        swap(&workers, &self.crew.workers)
        while workers.len() < par_num_threads() { workers.push(None) }
        let next = AtomicUsize.new(0)
        start(&workers, self, s, tasks, is_rows, next)
        swap(&workers, &self.crew.workers)
    }

    // The body of a function or instance that a worker made.
    pub fn take_row(inout self, id: RowId) -> Option[Body] {
        let m = self.crew.rows.get(id.n)?
        self.take_made(m)
    }

    pub fn take_item(inout self, item: u32) -> Option[Body] {
        let m = self.crew.items.get(item)?
        self.take_made(m)
    }

    fn take_made(inout self, m: RowMade) -> Option[Body] {
        var w = Option[Worker].None
        swap(&w, &self.crew.workers[checked m.worker.to_usize()])
        var of = w?
        var body = Body.new(NO_ROW)
        swap(&body, &of.heads.code.bodies[checked m.number.to_usize()])
        bring_body(of.heads, &self, &of.out, of.common, &body)
        if self.code.record_syms && m.sym_end > m.sym_start {
            self.code.syms.entries.extend_from_slice(of.heads.code.syms.entries[checked m.sym_start.to_usize()..m.sym_end.to_usize()])
        }
        var laters = List[(u32, u32)].new()
        swap(&laters, &of.heads.early.new_laters)
        for (id, value) in laters.into_iter() {
            let its = bring(of.heads, &self, &of.out, of.common, id)
            self.note_later(its, bring(of.heads, &self, &of.out, of.common, value))
        }
        self.crew.workers[checked m.worker.to_usize()] = Some(of)
        Some(body)
    }
}

fn start(inout workers: List[Option[Worker]], shared: Heads, s: Sources, tasks: List[u32], is_rows: bool, next: AtomicUsize) {
    par for (grain: 1) chunk in workers.chunks_mut(1) { work(&chunk[checked 0], shared, s, tasks, is_rows, next) }
}

fn work(inout place: Option[Worker], shared: Heads, s: Sources, tasks: List[u32], is_rows: bool, next: AtomicUsize) {
    var first = next.fetch_add(STEP, Ordering.Relaxed)
    var taken = Option[Worker].None
    swap(&taken, &place)
    if first >= tasks.len() && taken.is_none() { return }
    var w = match taken {
        Some(w) => w,
        None => Worker(heads: shared.for_thread(), common: shared.pool.len().wrapping_to_u32(), out: List.new(), into: List.new(), made: List.new()),
    }
    w.made.clear()
    var c = w.heads.checker()
    while first < tasks.len() {
        for i in first..first + STEP {
            if i >= tasks.len() { break }
            var number = NONE
            let sym_start = if w.heads.code.record_syms { w.heads.code.syms.entries.len().wrapping_to_u32() } else { 0u32 }
            if is_rows {
                let id = RowId(n: tasks[i])
                if w.heads.code.states[checked id] == BodyState.Unchecked { check_bodies.check_one(&c, &w.heads, s, id) }
                number = w.heads.code.numbers[checked id]
            } else {
                let item = bring(shared, &w.heads, &w.into, w.common, tasks[i])
                number = instances.body_of(&c, &w.heads, s, item)
            }
            let sym_end = if w.heads.code.record_syms { w.heads.code.syms.entries.len().wrapping_to_u32() } else { 0u32 }
            if number != NONE && w.heads.code.bodies[checked number.to_usize()].is_settled {
                w.made.push(Made(task: i.wrapping_to_u32(), number: number, sym_start: sym_start, sym_end: sym_end))
            }
        }
        first = next.fetch_add(STEP, Ordering.Relaxed)
    }
    w.heads.early.spare.push(move c)
    place = Some(w)
}

// The id in the pool of `to` of a type or value of `from`. `ids` has those that were asked for.
fn bring(from: Heads, inout to: Heads, inout ids: List[u32], common: u32, id: u32) -> u32 {
    if id < common || id == NONE { return id }
    let at = (id - common).to_usize()
    while ids.len() + common.to_usize() < from.pool.len() { ids.push(NONE) }
    if ids[checked at] != NONE { return ids[checked at] }
    let item = from.pool.item(id)
    let made = if check_types.has_type(item.kind) {
        let of = bring(from, &to, &ids, common, item.a)
        let is_sized = item.kind == Kind.Array || item.kind == Kind.Simd || item.kind == Kind.Mask
        to.pool.pair(item.kind, of, if is_sized { bring(from, &to, &ids, common, item.b) } else { item.b })
    } else if item.kind == Kind.StrValue {
        to.pool.str_value(from.pool.str_text(item))
    } else if !check_types.has_list(item.kind) {
        to.pool.pair(item.kind, item.a, item.b)
    } else {
        var parts = List[u32].new()
        parts.extend_from_slice(from.pool.list(item))
        // Numbers, and that of the variant in front.
        let is_number = item.kind == Kind.BigInt || item.kind == Kind.Float
        for i in 0..parts.len() { if !is_number && (i > 0 || item.kind != Kind.EnumValue) { parts[i] = bring(from, &to, &ids, common, parts[i]) } }
        var a = item.a
        if item.kind == Kind.TypeValue || item.kind == Kind.EnumValue { a = bring(from, &to, &ids, common, a) }
        if item.kind == Kind.Closure {
            let (row, node) = from.closures.places[checked a.to_usize()]
            a = to.closures.id(row, node)
        }
        to.pool.start()
        for part in parts { to.pool.push(part) }
        to.pool.end(item.kind, a)
    }
    ids[checked at] = made
    if item.kind == Kind.Closure && !to.closures.infos.contains_key(made) {
        match from.closures.infos.get(id) {
            Some(info) => {
                let (sig, taken, borrowed) = (bring(from, &to, &ids, common, info.sig), bring(from, &to, &ids, common, info.taken), bring(from, &to, &ids, common, info.borrowed))
                let _ = to.closures.infos.insert(made, ClosureInfo(sig: sig, taken: taken, borrowed: borrowed, flags: info.flags))
            }
            None => {}
        }
    }
    made
}

fn bring_body(from: Heads, inout to: Heads, inout ids: List[u32], common: u32, inout body: Body) {
    body.result = bring(from, &to, &ids, common, body.result)
    for i in 0..body.locals.len() { body.locals[i].ty = bring(from, &to, &ids, common, body.locals[i].ty) }
    for i in 0..body.nodes.len() {
        let node = body.nodes[i]
        if node.ty >= common { body.nodes[i].ty = bring(from, &to, &ids, common, node.ty) }
        if node.op == Op.Call || node.op == Op.Function || node.op == Op.Value { body.nodes[i].a = bring(from, &to, &ids, common, node.a) }
        if node.op == Op.CallBuiltin || node.op == Op.Inside {
            let at = (if node.op == Op.Inside { node.b + 2 } else { node.b }).to_usize()
            body.extra[checked at] = bring(from, &to, &ids, common, body.extra[checked at])
        }
        if node.op == Op.SortColumns {
            for k in 0..body.sorters(node) {
                let at = body.sorter(node, k).to_usize()
                body.extra[checked at] = bring(from, &to, &ids, common, body.extra[checked at])
            }
        }
    }
    for i in 0..body.asked.len() { body.asked[i].ty = bring(from, &to, &ids, common, body.asked[i].ty) }
    for i in 0..body.wanted.len() { body.wanted[i] = bring(from, &to, &ids, common, body.wanted[i]) }
    for i in 0..body.kernels.len() { bring_body(from, &to, &ids, common, &body.kernels[i]) }
}
