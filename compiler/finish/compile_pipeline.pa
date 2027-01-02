// All that is between the check of a program and code generation: its MIR, what the functions do, the proofs, the errors that need these, and
// the units as code generation gets them. For a changed program, only what the change can reach is done again.
//
//     hidden.add(&checked.heads, &checked.bodies, sources)
//     var p = Program.of(move checked, sources)
//     let reports = middle.run(&p, sources, names)              // all errors, also those of the check
//     let last = middle.take_back(move p)                      // the check of the next change goes on from there
//
// *Groups.* A function and what is in it are lowered and proven together, and so is a drop of a type. A body says which group it was made
// to. It loses that where sema checks it again, and takes it along where sema takes it over. So nothing here compares texts.
//
// *What is done again.* A group is lowered again if its body was checked again, or if it names a type that is another one inside, or a function that
// had or has a `requires` and was checked again. If the same MIR comes out and it names nothing of that, the rest stays. The walk over a unit
// that stays is still right, only the numbers of units in it are new. What follows from these walks for all units is found from the
// start: that is less than to find out how far a change goes. A group is proven and finished again if its MIR is new, if a unit that it
// asks for says something else than before, or if it had an error, since that has places in the source.
//
// *Threads.* Each one takes the largest group that is left, writes into lists of its own, and what it wrote stays there. All that others
// wrote is only read, after all of them are done. One thread goes through the groups in the order of the program and puts together
// where everything is. So neither the number of threads nor their speed can be seen, but in where a unit lies.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.names.Names
use check.body.check_bodies.BodyState
use check.decl.decls.IN_STD
use check.decl.decls.STD
use check.decl.heads.Sources
use check.body.hir.Body
use check.check_program.Checked
use finish.finish.Finisher
use finish.reuse_regions
use finish.wait_errors
use mir.alias.Aliases
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Range
use mir.mir_types.Unit
use mir.known.Known
use mir.lower.Lowering
use mir.lower_program
use mir.lower_program.Made
use mir.lower_program.Open
use mir.lower_program.Program
use mir.lower_program.Work
use mir.same_unit
use mir.share_units.Sharing
use mir.summaries.Found
use mir.summaries.Summaries
use mir.summaries.Walk
use mir.verify
use parse.tree.NONE
use prove.prove_errors
use prove.promises.Promises
use prove.prover.Goal
use prove.prover.Prover
use prove.unproven
use prove.unproven.Missing
use prove.unproven.What
use prove.unproven.Words
use std.sync.AtomicUsize
use std.sync.Ordering

// With fewer instructions, or nodes of a body, one thread does it.
comptime let FEWEST: usize = 20_000
// How many units a thread walks over at once.
comptime let STEP: usize = 64

// The units of a function and of what is in it, or the one that drops a type.
@derive(Copy)
type Group {
    // Its units, and those of its works that have none.
    first: u32,
    count: u32,
    open: u32,
    // The lists in which they are, and what they drop: see `find_dropped`.
    store: u32,
    dropped: Range,
    // The first number of what is in it, in `Program.inners`.
    inners: u32,
}

// A unit as code generation gets it.
@derive(Copy)
pub type Done {
    pub last: Unit,
    // The lists in `finished` that have it, if it `is_new`. Else it is the unit itself.
    pub store: u32,
    pub is_new: bool,
    // How many loops have a copy, how many regions stay in a loop, and at how many calls the base case stands.
    pub copied: u32,
    pub kept: u32,
    pub peeled: u32,
    // Its part of `goals`, in the same store.
    goals: Range,
    // It has an error.
    is_wrong: bool,
}

// What is there of the program before.
type Last {
    groups: List[Group],
    units: List[Unit],
    at: List[u32],
    summaries: Summaries,
    found: Found,
    done: List[Done],
    known: Known,
    // The functions with a `requires`.
    asking: Set[u32],
    cancels: bool,
    is_whole: bool,
}

pub type Middle {
    pub made: Made,
    pub summaries: Summaries,
    pub facts: Aliases,
    pub done: List[Done],
    // The lists of the finished units, by thread.
    pub finished: List[Lists],
    goals: List[List[Goal]],
    dropped: List[List[u32]],
    // What nothing proves, in the order of the units.
    pub missing: List[Missing],
    // A unit that is none, or a proof that the check does not follow: a mistake of the compiler.
    pub wrongs: List[(u32, String)],
    // Only to list what is not proven, also where the program says `checked`. Then it is no error, but for what a function requires.
    pub keeps_meant: bool,
    // The same for std.
    pub keeps_std: bool,
    // Without it no instance shares its code with another one. Only for tests.
    pub shares: bool,
    // Without it the base cases of recursions are left to LLVM.
    pub peels: bool,
    // How many units were made and proven, and how many instances share their code with another one.
    pub lowered: usize,
    pub proven: usize,
    pub shared: usize,
    groups: List[Group],
    // By unit: its number in the program before if its MIR is the same, and the other way round, also for the three behind the units. Or `NONE`.
    from: List[u32],
    now: List[u32],
    walk: Walk,
    promises: Promises,
    asking: Set[u32],
    // All functions have a unit.
    is_whole: bool,
    last: Last,
    // There is a program before, whose types have the same ids, and what it had is still here.
    goes_on: bool,
    // Of the program in `last`: what is known of its types is there too.
    has_known: bool,
    // How long the lists were after the last time that all was made.
    size: usize,
    workers: List[Worker],
}

type Worker {
    lists: Lists,
    dropped: List[u32],
    lowering: Lowering,
    sharing: Sharing,
    units: List[Unit],
    open: List[Open],
    // The number of a group, and what it is, with its units in `units`.
    groups: List[(u32, Group)],
    shared: usize,
    walk: Walk,
    walked: List[u32],
    peels: bool,
    keeps_std: bool,
    prover: Prover,
    finisher: Finisher,
    words: Words,
    finished: Lists,
    goals: List[Goal],
    done: List[(u32, Done)],
    missing: List[Missing],
    wrongs: List[(u32, String)],
}

// Groups that a thread takes together, the largest first.
type Tasks {
    // Size and first group.
    all: List[(usize, u32)],
    // By group the next one of its task, or `NONE`.
    next: List[u32],
    size: usize,
}

impl Tasks {
    fn new(groups: usize) -> Tasks {
        Tasks(all: List.new(), next: List[u32].filled(groups, NONE), size: 0)
    }

    fn sort(inout self) {
        for of in self.all { self.size += of.0 }
        self.all.sort_by_key(fn(of) => (!of.0, of.1))
    }

    fn threads(self) -> usize {
        threads_for(self.size, self.all.len())
    }
}

fn threads_for(size: usize, tasks: usize) -> usize {
    let all = par_num_threads()
    if size < FEWEST || tasks < 2 { 1 } else { all }
}

impl Last {
    fn new() -> Last {
        Last(groups: List.new(), units: List.new(), at: List.new(), summaries: Summaries.start(0), found: Found.new(), done: List.new(), known: Known.new(), asking: Set.new(), cancels: false, is_whole: false)
    }

    // The group of a unit.
    fn group_of(self, unit: u32) -> Group {
        var (low, high) = (0usize, self.groups.len())
        while high - low > 1 {
            let middle = low + (high - low) / 2
            if self.groups[checked middle].first <= unit { low = middle } else { high = middle }
        }
        self.groups[checked low]
    }
}

impl Worker {
    fn new(p: Program) -> Worker {
        var prover = Prover.new()
        prover.keeps_states = true
        Worker(
            lists: Lists.new(), dropped: List.new(), lowering: Lowering.new(), sharing: Sharing.new(), units: List.new(), open: List.new(), groups: List.new(), shared: 0, walk: Walk.new(p), walked: List.new(),
            peels: true, keeps_std: false, prover: prover, finisher: Finisher.new(), words: Words.new(), finished: Lists.new(), goals: List.new(), done: List.new(), missing: List.new(), wrongs: List.new(),
        )
    }

    // A function and what is in it.
    fn lower(inout self, p: Program, s: Sources, number: u32, works: Slice[Work], shares: bool) {
        let (unit, open, first) = (self.units.len(), self.open.len(), self.dropped.len())
        if shares && self.sharing.share(p, works, &self.lists, &self.units) { self.shared += works.len() } else {
            for work in works {
                match self.lowering.lower(p, s, work, &self.lists) {
                    Some(made) => self.units.push(move made),
                    None => self.open.push(Open(work: work, node: self.lowering.open.unwrap())),
                }
            }
            if self.open.len() == open { self.sharing.add(p, works[checked 0].body, unit) }
        }
        for i in unit..self.units.len() { lower_program.find_dropped(p, self.lists, self.units[checked i], &self.dropped) }
        self.groups.push((number, Group(first: unit.wrapping_to_u32(), count: (self.units.len() - unit).wrapping_to_u32(), open: (self.open.len() - open).wrapping_to_u32(), store: 0, dropped: mir_types.range_of(first, self.dropped.len()), inners: 0)))
    }

    fn lower_drop(inout self, p: Program, ty: u32) -> Unit {
        let first = self.dropped.len()
        let made = self.lowering.lower_drop(p, ty, &self.lists)
        lower_program.find_dropped(p, self.lists, made, &self.dropped)
        self.groups.push((NONE, Group(first: 0, count: 1, open: 0, store: 0, dropped: mir_types.range_of(first, self.dropped.len()), inners: 0)))
        made
    }

    // The units of a group, in their order.
    fn prove(inout self, p: Program, s: Sources, all: Names, made: Made, group: Group, sums: Summaries, promises: Promises) {
        let at = group.first.to_usize()
        self.prover.start_units(p, made.lists(at), made.units, group.first.to_usize(), group.count.to_usize(), sums)
        for unit in group.first..group.first + group.count {
            let u = made.units[checked unit.to_usize()]
            match verify.check(p, made.lists(at), u) {
                Some(wrong) => {
                    // Whoever goes on with it could stop anywhere.
                    self.wrongs.push((unit, wrong.to_string()))
                    self.done.push((unit, Done(last: u, store: 0, is_new: false, copied: 0, kept: 0, peeled: 0, goals: mir_types.range_of(0, 0), is_wrong: true)))
                    continue
                }
                None => {}
            }
            self.prover.prove_unit(p, s, made.lists(at), made.units, unit, sums, promises)
            let first = self.goals.len()
            for of in self.prover.goals { self.goals.push(move of) }
            let goals = mir_types.range_of(first, self.goals.len())
            let missing = self.missing.len()
            // Std keeps its checks.
            if u.body != NONE && (prove_errors.module_of(p, u.body) != STD || self.keeps_std) { self.words.find(&self.prover, p, s, all, made.lists(at), u, unit, &self.missing) }
            self.prover.check_unit(p, made.lists(at), u, sums)
            var is_right = self.note_wrongs(unit, "")
            let finished = self.finisher.finish(p, s, made.lists(at), &self.finished, made.units, unit, sums, promises, &self.prover)
            if is_right { is_right = self.note_wrongs(unit, " in a copy of a loop") }
            let last = if is_right && self.peels { self.finisher.peel(p, s, made.lists(at), &self.finished, finished, made.units, unit, sums) } else { finished }
            match if self.finisher.is_new { verify.check(p, self.finished, last) } else { None } {
                Some(wrong) => {
                    self.wrongs.push((unit, f"finished: {wrong}".to_string()))
                    is_right = false
                }
                None => {}
            }
            let is_wrong = !is_right || self.missing[checked missing..].iter().any(fn(of) => !of.is_meant)
            self.done.push((unit, Done(last: last, store: 0, is_new: self.finisher.is_new, copied: self.finisher.copied.wrapping_to_u32(), kept: self.finisher.kept.wrapping_to_u32(), peeled: if self.peels { self.finisher.peeled.wrapping_to_u32() } else { 0 }, goals: goals, is_wrong: is_wrong)))
        }
    }

    fn note_wrongs(inout self, unit: u32, place: Str) -> bool {
        match self.prover.wrongs.iter().next() {
            Some((what, block)) => {
                self.wrongs.push((unit, f"the check of proofs{place}: {what} in block {block}".to_string()))
                false
            }
            None => true,
        }
    }
}

fn lower_tasks(inout w: Worker, p: Program, s: Sources, tasks: Tasks, spans: List[(u32, u32)], shares: bool, next: AtomicUsize) {
    var at = next.fetch_add(1, Ordering.Relaxed)
    if at >= tasks.all.len() { return }
    w.lowering.start_program(p)
    w.sharing.start_program(p)
    while at < tasks.all.len() {
        var group = tasks.all[at].1
        while group != NONE {
            let (first, count) = spans[checked group.to_usize()]
            w.lower(p, s, group, p.works[checked first.to_usize()..(first + count).to_usize()], shares)
            group = tasks.next[checked group.to_usize()]
        }
        at = next.fetch_add(1, Ordering.Relaxed)
    }
}

fn walk_units(inout w: Worker, p: Program, made: Made, sums: Summaries, units: List[u32], next: AtomicUsize) {
    var first = next.fetch_add(STEP, Ordering.Relaxed)
    if first >= units.len() { return }
    w.walk.start_program(p)
    while first < units.len() {
        for i in first..first + STEP {
            if i >= units.len() { break }
            let unit = units[i]
            w.walk.add(p, made.lists(unit.to_usize()), made.units[checked unit.to_usize()], sums, unit)
            w.walked.push(unit)
        }
        first = next.fetch_add(STEP, Ordering.Relaxed)
    }
}

fn prove_tasks(inout w: Worker, p: Program, s: Sources, all: Names, made: Made, groups: List[Group], sums: Summaries, promises: Promises, calls: (u32, u32), tasks: Tasks, next: AtomicUsize) {
    w.finisher.start_program(calls)
    var at = next.fetch_add(1, Ordering.Relaxed)
    while at < tasks.all.len() {
        w.prove(p, s, all, made, groups[checked tasks.all[at].1.to_usize()], sums, promises)
        at = next.fetch_add(1, Ordering.Relaxed)
    }
}

fn lower_all(inout workers: List[Worker], threads: usize, p: Program, s: Sources, tasks: Tasks, spans: List[(u32, u32)], shares: bool) {
    let next = AtomicUsize.new(0)
    if threads == 1 { return lower_tasks(&workers[checked 0], p, s, tasks, spans, shares, next) }
    par for (grain: 1) chunk in workers.chunks_mut(1) { lower_tasks(&chunk[checked 0], p, s, tasks, spans, shares, next) }
}

fn walk_all(inout workers: List[Worker], threads: usize, p: Program, made: Made, sums: Summaries, units: List[u32]) {
    let next = AtomicUsize.new(0)
    if threads == 1 { return walk_units(&workers[checked 0], p, made, sums, units, next) }
    par for (grain: 1) chunk in workers.chunks_mut(1) { walk_units(&chunk[checked 0], p, made, sums, units, next) }
}

fn prove_all(inout workers: List[Worker], threads: usize, p: Program, s: Sources, all: Names, made: Made, groups: List[Group], sums: Summaries, promises: Promises, calls: (u32, u32), tasks: Tasks) {
    let next = AtomicUsize.new(0)
    if threads == 1 { return prove_tasks(&workers[checked 0], p, s, all, made, groups, sums, promises, calls, tasks, next) }
    par for (grain: 1) chunk in workers.chunks_mut(1) { prove_tasks(&chunk[checked 0], p, s, all, made, groups, sums, promises, calls, tasks, next) }
}

// How much there is to lower.
fn size_of(b: Body) -> usize {
    var all = b.nodes.len()
    for of in b.kernels { all += size_of(of) }
    all
}

// The unit with the number that its body has now, and with new numbers of what is in that.
fn moved(u: Unit, body: u32, from: u32, to: u32, inout lists: Lists) -> Unit {
    var made = u
    made.body = body
    if from == to { return made }
    let by = to.wrapping_sub(from)
    if made.inner != NONE { made.inner = made.inner.wrapping_add(by) }
    if u.body != NONE && u.item & mir_types.INNER != 0 { made.item = u.item.wrapping_add(by) }
    for i in u.functions.first..u.functions.first + u.functions.count {
        let item = lists.functions[checked i.to_usize()]
        if item & mir_types.INNER != 0 { lists.functions[checked i.to_usize()] = item.wrapping_add(by) }
    }
    made
}

// Whether the unit has a type or function with a mark.
fn names_changed(m: Lists, u: Unit, marks: List[u8]) -> bool {
    if marks.is_empty() { return false }
    let is_marked = fn(id: u32) -> bool { id & mir_types.INNER == 0 && marks[checked id.to_usize()] != 0 }
    if is_marked(u.item) { return true }
    for i in 0..u.types.count { if is_marked(m.ty(u, i)) { return true } }
    for i in 0..u.functions.count { if is_marked(m.function(u, i)) { return true } }
    false
}

impl Middle {
    pub fn new() -> Middle {
        Middle(
            made: Made.new(), summaries: Summaries.start(0), facts: Aliases.new(), done: List.new(), finished: List.new(), goals: List.new(), dropped: List.new(), missing: List.new(), wrongs: List.new(), keeps_meant: false, keeps_std: false, shares: true, peels: true,
            lowered: 0, proven: 0, shared: 0, groups: List.new(), from: List.new(), now: List.new(), walk: Walk.empty(), promises: Promises.empty(), asking: Set.new(), is_whole: false, last: Last.new(), goes_on: false, has_known: false,
            size: 0, workers: List.new(),
        )
    }

    // Does all, and gives the errors. With an error, nothing here is for code generation.
    pub fn run(inout self, inout p: Program, s: Sources, all: Names) -> List[(usize, Report)] {
        if !p.checked_program.reports.is_empty() && !prove_errors.has_whole_types(p) { return p.checked_program.reports.clone() }
        self.lower(&p, s)
        self.sum_up(p)
        self.prove(p, s, all)
        self.reports(p, s, all)
    }

    // Goes on from this program, which `run` had or not. It has to get each one from which the check of another one goes on.
    pub fn take_back(inout self, move p: Program) -> Checked {
        var of = p
        if self.has_known {
            swap(&self.last.known, &of.known)
            self.last.cancels = of.cancels
            self.has_known = false
            self.goes_on = true
        } else if !of.checked_program.keeps_types { self.goes_on = false }
        of.checked_program
    }

    pub fn reports(self, p: Program, s: Sources, all: Names) -> List[(usize, Report)] {
        if !p.checked_program.reports.is_empty() { return prove_errors.in_rest(p, s, all, self.made, self.summaries, self.missing, p.checked_program.reports.clone()) }
        // Without MIR it would be missing in the program.
        for of in self.made.open {
            let row = p.checked_program.bodies.bodies[checked of.work.body.to_usize()].row
            let module = prove_errors.module_of(p, of.work.body)
            let name = all.name(p.checked_program.heads.decls.rows[checked row].name)
            let text = f"this compiler cannot translate `{name}` yet".to_string()
            let span = if module == STD { Span(start: 0, end: 0) } else { p.checked_program.heads.span(s, row, NONE, all) }
            return List.filled(1, (if module == STD { 0usize } else { module.place() }, Report.hinted(Code.E0006, text.as_str(), "this is a mistake of the compiler, not of the program", span)))
        }
        for of in self.wrongs {
            let body = self.made.units[checked of.0.to_usize()].body
            let module = if body == NONE { STD } else { prove_errors.module_of(p, body) }
            let (name, span) = if body == NONE { ("a drop".to_string(), Span(start: 0, end: 0)) } else {
                let row = p.checked_program.bodies.bodies[checked body.to_usize()].row
                (f"`{all.name(p.checked_program.heads.decls.rows[checked row].name)}`".to_string(), if module == STD { Span(start: 0, end: 0) } else { p.checked_program.heads.span(s, row, NONE, all) })
            }
            let text = f"the MIR of {name} is wrong: {of.1}".to_string()
            return List.filled(1, (if module == STD { 0usize } else { module.place() }, Report.hinted(Code.E0006, text.as_str(), "this is a mistake of the compiler, not of the program", span)))
        }
        let found = if self.keeps_meant { unproven.reports_of(self.missing, fn(of) => of.what == What.Requires && of.module < IN_STD) } else { unproven.reports(self.missing) }
        // Only then: a function without its checks is not looked at further.
        if found.is_empty() { wait_errors.find(p, s, all, self.made, self.summaries) } else { found }
    }

    // What the prover says about each goal of a unit.
    pub fn goals_of(self, unit: usize) -> Slice[Goal] {
        let of = self.done[checked unit]
        self.goals[checked of.store.to_usize()][checked of.goals.first.to_usize()..(of.goals.first + of.goals.count).to_usize()]
    }

    // The units that a unit names. Numbers behind the last unit stand for something else.
    pub fn calls_of(self, unit: u32, inout to: List[u32]) {
        self.walk.f.asked(unit.to_usize(), &to)
    }

    // The lists of a finished unit.
    pub fn lists_of(self, unit: usize) -> let Lists {
        if self.done[checked unit].is_new { return self.finished[checked self.done[checked unit].store.to_usize()] }
        self.made.lists(unit)
    }

    fn length(self) -> usize {
        var all = 0usize
        for of in self.made.stores { all += of.ins.len() }
        for of in self.finished { all += of.ins.len() }
        all
    }

    // Puts what is there into `last`, or forgets all if nothing of it can be used.
    fn start(inout self, p: Program) {
        // More than half is no longer used.
        if !p.checked_program.keeps_types || p.cancels != self.last.cancels || self.length() > 2 * self.size + FEWEST { self.goes_on = false }
        self.walk.forget_trades()
        swap(&self.groups, &self.last.groups)
        swap(&self.made.units, &self.last.units)
        swap(&self.made.at, &self.last.at)
        swap(&self.summaries, &self.last.summaries)
        swap(&self.walk.f, &self.last.found)
        swap(&self.done, &self.last.done)
        swap(&self.asking, &self.last.asking)
        self.last.is_whole = self.is_whole
        self.groups.clear()
        self.made.units.clear()
        self.made.at.clear()
        self.made.open.clear()
        self.done.clear()
        self.asking.clear()
        self.from.clear()
        self.now.clear()
        self.missing.clear()
        self.wrongs.clear()
        self.lowered = 0
        self.proven = 0
        self.shared = 0
        if self.goes_on {
            for _ in 0..self.last.units.len() { self.now.push(NONE) }
            return
        }
        for i in 0..self.made.stores.len() {
            self.made.stores[i].clear()
            self.finished[checked i].clear()
            self.goals[checked i].clear()
            self.dropped[checked i].clear()
        }
    }

    // By the id of a type or function: 1 if it is another one than in the program before. Empty if there is none.
    fn find_changed(self, p: Program) -> List[u8] {
        var marks = List[u8].new()
        if !self.goes_on { return marks }
        let count = p.known.marks.len()
        var has_any = false
        for i in 0..count {
            let is_new = i < self.last.known.marks.len() && !p.known.says_same(self.last.known, i.wrapping_to_u32())
            marks.push(if is_new { 1 } else { 0 })
            has_any = has_any || is_new
        }
        // And all types with such a one in them.
        var goes_on = has_any
        while goes_on {
            goes_on = false
            for i in 0..count {
                if marks[checked i] == 0 && p.known.fields(i.wrapping_to_u32()).iter().any(fn(part) => marks[checked part.to_usize()] != 0) {
                    marks[checked i] = 1
                    goes_on = true
                }
            }
        }
        for work in p.works {
            if work.inner != NONE { continue }
            if p.checked_program.bodies.bodies[checked work.body.to_usize()].made == NONE && (self.asking.contains(work.item) || self.last.asking.contains(work.item)) {
                marks[checked work.item.to_usize()] = 1
                has_any = true
            }
        }
        if has_any { marks } else { List.new() }
    }

    // The first part: the MIR of all functions.
    pub fn lower(inout self, inout p: Program, s: Sources) {
        self.start(p)
        // The works of each group, and the first number of what is in it.
        var spans = List[(u32, u32)].new()
        var inners = List[u32].new()
        var (next, inner) = (0usize, 0usize)
        while next < p.works.len() {
            let first = next
            let body = p.works[next].body
            while next < p.works.len() && p.works[next].body == body { next += 1 }
            spans.push((first.wrapping_to_u32(), (next - first).wrapping_to_u32()))
            inners.push(inner.wrapping_to_u32())
            while inner < p.inners.len() && p.inners[inner].body == body { inner += 1 }
            if !p.checked_program.bodies.bodies[checked body.to_usize()].facts.is_empty() { let _ = self.asking.insert(p.works[checked first].item) }
        }
        let marks = self.find_changed(p)
        var tasks = Tasks.new(spans.len())
        // By row, the task of its functions: those of one can share their code.
        var of_rows = Map[u32, u32].new()
        var ends = List[u32].new()
        var stays = List[bool].with_capacity(spans.len())
        for (i, span) in spans.iter().enumerate() {
            let body = p.works[checked span.0.to_usize()].body.to_usize()
            let made = p.checked_program.bodies.bodies[checked body].made
            let is_same = self.goes_on && made != NONE && self.last.groups[checked made.to_usize()].open == 0 && (marks.is_empty() || !p.checked_program.bodies.bodies[checked body].has_mark(marks, 1))
            stays.push(is_same)
            if is_same { continue }
            let size = size_of(p.checked_program.bodies.bodies[checked body])
            let row = p.checked_program.bodies.bodies[checked body].row
            match of_rows.get(row.n) {
                Some(task) => {
                    tasks.all[checked task.to_usize()].0 += size
                    tasks.next[checked ends[checked task.to_usize()].to_usize()] = i.wrapping_to_u32()
                    ends[checked task.to_usize()] = i.wrapping_to_u32()
                }
                None => {
                    let _ = of_rows.insert(row.n, tasks.all.len().wrapping_to_u32())
                    tasks.all.push((size, i.wrapping_to_u32()))
                    ends.push(i.wrapping_to_u32())
                }
            }
        }
        tasks.sort()
        var workers = self.take_workers(p, tasks.threads())
        lower_all(&workers, tasks.threads(), p, s, tasks, spans, self.shares)
        // Where each group is.
        var places = List[(u32, u32)].filled(spans.len(), (NONE, NONE))
        for (t, w) in workers.iter().enumerate() {
            for (k, of) in w.groups.iter().enumerate() { places[checked of.0.to_usize()] = (t.wrapping_to_u32(), k.wrapping_to_u32()) }
            self.shared += w.shared
        }
        for i in 0..spans.len() {
            let body = p.works[checked spans[i].0.to_usize()].body
            if stays[checked i] {
                let made = p.checked_program.bodies.bodies[checked body.to_usize()].made
                let group = self.last.groups[checked made.to_usize()]
                self.keep(&workers, group, body, inners[checked i])
                continue
            }
            let (t, k) = places[checked i]
            self.add(&workers, t, k, body, inners[checked i], marks)
        }
        self.start_heads(workers)
        self.lower_drops(p, &workers, marks)
        self.summaries.end_heads()
        self.give_workers(move workers)
        for i in 0..p.checked_program.bodies.bodies.len() { p.checked_program.bodies.bodies[i].made = NONE }
        for (i, span) in spans.iter().enumerate() { p.checked_program.bodies.bodies[checked p.works[checked span.0.to_usize()].body.to_usize()].made = i.wrapping_to_u32() }
        self.has_known = true
        self.is_whole = self.made.open.is_empty() && p.checked_program.bodies.states.iter().all(fn(of) => of != BodyState.Wrong && of != BodyState.Open) &&
            p.checked_program.bodies.instances.list.iter().all(fn(of) => of.number != NONE || p.checked_program.heads.has_param(of.item))
    }

    // As many as there are lists, and at least `count`, each with its own lists.
    fn take_workers(inout self, p: Program, count: usize) -> List[Worker] {
        var workers = List[Worker].new()
        swap(&workers, &self.workers)
        while workers.len() < count { self.add_worker(p, &workers) }
        for i in 0..workers.len() {
            swap(&workers[i].lists, &self.made.stores[checked i])
            swap(&workers[i].dropped, &self.dropped[checked i])
            workers[i].units.clear()
            workers[i].open.clear()
            workers[i].groups.clear()
            workers[i].shared = 0
        }
        workers
    }

    fn add_worker(inout self, p: Program, inout workers: List[Worker]) {
        workers.push(Worker.new(p))
        self.made.stores.push(Lists.new())
        self.finished.push(Lists.new())
        self.goals.push(List.new())
        self.dropped.push(List.new())
    }

    fn give_workers(inout self, move workers: List[Worker]) {
        var all = workers
        for i in 0..all.len() {
            swap(&all[i].lists, &self.made.stores[checked i])
            swap(&all[i].dropped, &self.dropped[checked i])
        }
        swap(&all, &self.workers)
    }

    // A group of the program before, as it is. Only the numbers of its body and of what is in it can be others.
    fn keep(inout self, inout workers: List[Worker], group: Group, body: u32, inners: u32) {
        let first = self.made.units.len().wrapping_to_u32()
        for old in group.first..group.first + group.count {
            let u = moved(self.last.units[checked old.to_usize()], body, group.inners, inners, &workers[checked group.store.to_usize()].lists)
            self.now[checked old.to_usize()] = self.made.units.len().wrapping_to_u32()
            self.from.push(old)
            self.made.units.push(move u)
            self.made.at.push(group.store)
        }
        var of = group
        of.first = first
        of.inners = inners
        self.groups.push(move of)
    }

    fn keep_old(inout self, inout workers: List[Worker], unit: u32) {
        let group = self.last.group_of(unit)
        self.keep(&workers, group, NONE, 0)
    }

    // A group that a worker made. If it is the same as before, it is the one from before.
    fn add(inout self, inout workers: List[Worker], t: u32, k: u32, body: u32, inners: u32, marks: List[u8]) {
        var group = workers[checked t.to_usize()].groups[checked k.to_usize()].1
        self.lowered += group.count.to_usize()
        let old = if self.goes_on && group.count > 0 && group.open == 0 { self.last.summaries.unit_of(workers[checked t.to_usize()].units[checked group.first.to_usize()].item) } else { NONE }
        if old != NONE {
            let before = self.last.group_of(old)
            if before.first == old && before.count == group.count && before.open == 0 {
                var is_same = true
                for i in 0..group.count {
                    let u = moved(self.last.units[checked (old + i).to_usize()], body, before.inners, inners, &workers[checked before.store.to_usize()].lists)
                    let v = workers[checked t.to_usize()].units[checked (group.first + i).to_usize()]
                    // Its numbers are the new ones, also if it stays.
                    self.last.units[checked (old + i).to_usize()] = u
                    if is_same && (names_changed(workers[checked t.to_usize()].lists, v, marks) || same_unit.difference(workers[checked before.store.to_usize()].lists, u, workers[checked t.to_usize()].lists, v).is_some()) { is_same = false }
                }
                if is_same {
                    var of = before
                    of.inners = inners
                    return self.keep(&workers, of, body, inners)
                }
            }
        }
        for i in group.first..group.first + group.count {
            self.from.push(NONE)
            self.made.units.push(move workers[checked t.to_usize()].units[checked i.to_usize()])
            self.made.at.push(t)
        }
        for work in self.open_of(workers, t, k).into_iter() { self.made.open.push(move work) }
        group.first = self.made.units.len().wrapping_to_u32() - group.count
        group.store = t
        group.inners = inners
        self.groups.push(move group)
    }

    // The works without a unit of the group: behind those of the groups before it.
    fn open_of(self, workers: List[Worker], t: u32, k: u32) -> List[Open] {
        var found = List[Open].new()
        if workers[checked t.to_usize()].open.is_empty() { return found }
        var first = 0usize
        for i in 0..k { first += workers[checked t.to_usize()].groups[checked i.to_usize()].1.open.to_usize() }
        for i in first..first + workers[checked t.to_usize()].groups[checked k.to_usize()].1.open.to_usize() { found.push(move workers[checked t.to_usize()].open[checked i]) }
        found
    }

    fn start_heads(inout self, workers: List[Worker]) {
        self.summaries.clear()
        for (i, u) in self.made.units.iter().enumerate() { self.summaries.add_head(workers[checked self.made.at[checked i].to_usize()].lists, u) }
    }

    // The functions that drop a value of a type, for each type that something here drops, also these functions, std and what ends a task.
    fn lower_drops(inout self, p: Program, inout workers: List[Worker], marks: List[u8]) {
        workers[checked 0].lowering.start_program(p)
        var is_there = List[bool].filled(p.known.marks.len(), false)
        var next = 0usize
        while next < self.groups.len() {
            let group = self.groups[checked next]
            next += 1
            var i = group.dropped.first
            while i < group.dropped.first + group.dropped.count {
                var ty = workers[checked group.store.to_usize()].dropped[checked i.to_usize()]
                i += 1
                if ty == NONE {
                    // The result of a task that nobody waits for.
                    let unit = self.summaries.unit_of(workers[checked group.store.to_usize()].dropped[checked i.to_usize()])
                    i += 1
                    if unit == NONE { continue }
                    ty = self.summaries.result(unit)
                    if !lower_program.has_drop(p, ty) { continue }
                }
                if is_there[checked ty.to_usize()] { continue }
                is_there[checked ty.to_usize()] = true
                self.add_drop(p, &workers, ty, marks)
            }
        }
    }

    fn add_drop(inout self, p: Program, inout workers: List[Worker], ty: u32, marks: List[u8]) {
        let old = if self.goes_on && (marks.is_empty() || marks[checked ty.to_usize()] == 0) { self.last.summaries.drop_of(ty) } else { NONE }
        if old != NONE { self.keep_old(&workers, old) } else {
            let made = workers[checked 0].lower_drop(p, ty)
            var group = workers[checked 0].groups[checked workers[checked 0].groups.len() - 1].1
            group.first = self.made.units.len().wrapping_to_u32()
            self.lowered += 1
            self.from.push(NONE)
            self.made.units.push(move made)
            self.made.at.push(0)
            self.groups.push(move group)
        }
        let at = self.made.units.len() - 1
        self.summaries.add_head(workers[checked self.made.at[checked at].to_usize()].lists, self.made.units[checked at])
    }

    // The second part: what each unit does with what it gets.
    pub fn sum_up(inout self, p: Program) {
        let count = self.made.units.len()
        if self.goes_on {
            for i in 0..3usize { self.now.push((count + i).wrapping_to_u32()) }
        } else if self.walk.is_empty() { self.walk = Walk.new(p) }
        // With a function that has no unit, or had none, others may ask for what was not there.
        var is_known = self.goes_on && self.is_whole && self.last.is_whole
        for i in 0..count {
            let old = self.before(i.wrapping_to_u32())
            if self.from[checked i] != NONE || old == NONE { continue }
            // Others ask for this one instead.
            self.now[checked old.to_usize()] = i.wrapping_to_u32()
            if !self.summaries.has_same_head(i.wrapping_to_u32(), self.last.summaries, old) { is_known = false }
        }
        var units = List[u32].new()
        for i in 0..count { if !is_known || self.from[checked i] == NONE { units.push(i.wrapping_to_u32()) } }
        var workers = List[Worker].new()
        swap(&workers, &self.workers)
        for i in 0..workers.len() {
            workers[i].walk.f.clear()
            workers[i].walked.clear()
        }
        let threads = if units.len() < 8 * STEP { 1usize } else { par_num_threads() }
        while workers.len() < threads { self.add_worker(p, &workers) }
        walk_all(&workers, threads, p, self.made, self.summaries, units)
        var places = List[(u32, u32)].filled(count, (NONE, NONE))
        for (t, w) in workers.iter().enumerate() { for (k, unit) in w.walked.iter().enumerate() { places[checked unit.to_usize()] = (t.wrapping_to_u32(), k.wrapping_to_u32()) } }
        self.walk.start_program(p)
        let same = List[u32].new()
        for i in 0..count {
            let (t, k) = places[checked i]
            if t == NONE { self.walk.f.take(self.last.found, self.from[checked i].to_usize(), self.now[..]) } else { self.walk.f.take(workers[checked t.to_usize()].walk.f, k.to_usize(), same[..]) }
        }
        swap(&workers, &self.workers)
        self.summaries.settle(p, &self.walk)
        self.facts.find(p, self.summaries, self.walk.f)
    }

    // The number that a unit had in the program before, also if it had other MIR, or `NONE`.
    fn before(self, unit: u32) -> u32 {
        if !self.goes_on { return NONE }
        let from = self.from[checked unit.to_usize()]
        if from != NONE { return from }
        let u = self.made.units[checked unit.to_usize()]
        if u.body == NONE { return self.last.summaries.drop_of(u.item) }
        // Only its own function asks for one of these.
        if u.item & mir_types.INNER != 0 { NONE } else { self.last.summaries.unit_of(u.item) }
    }

    // The last part: proofs, what is missing, and the finished units.
    pub fn prove(inout self, p: Program, s: Sources, all: Names) {
        if !self.goes_on { self.promises = Promises.of(p, s, all) }
        let count = self.made.units.len()
        for u in self.made.units { self.done.push(Done(last: u, store: 0, is_new: false, copied: 0, kept: 0, peeled: 0, goals: mir_types.range_of(0, 0), is_wrong: false)) }
        // By unit, and by the three behind them: it says something else to others.
        var says_new = List[bool].filled(count + 3, false)
        var numbers = List[u32].filled(count + 3, NONE)
        if self.goes_on {
            for i in 0..count + 3 {
                let old = if i < count { self.before(i.wrapping_to_u32()) } else { (self.last.units.len() + i - count).wrapping_to_u32() }
                numbers[checked i] = old
                says_new[checked i] = old == NONE || !self.summaries.says_same(i.wrapping_to_u32(), self.last.summaries, old)
            }
        }
        var tasks = Tasks.new(self.groups.len())
        var asked = List[u32].new()
        var asked_before = List[u32].new()
        for g in 0..self.groups.len() {
            let group = self.groups[checked g]
            var (size, stays) = (0usize, self.goes_on)
            for unit in group.first..group.first + group.count {
                size += self.made.units[checked unit.to_usize()].ins.count.to_usize()
                stays = stays && self.stays(unit, says_new, numbers, &asked, &asked_before)
            }
            if !stays {
                if group.count > 0 { tasks.all.push((size, g.wrapping_to_u32())) }
                self.proven += group.count.to_usize()
            } else if group.count > 0 { self.keep_done(group) }
        }
        tasks.sort()
        var workers = List[Worker].new()
        swap(&workers, &self.workers)
        while workers.len() < tasks.threads() { self.add_worker(p, &workers) }
        for i in 0..workers.len() {
            swap(&workers[i].finished, &self.finished[checked i])
            swap(&workers[i].goals, &self.goals[checked i])
            workers[i].done.clear()
            workers[i].prover.keeps_meant = self.keeps_meant
            workers[i].keeps_std = self.keeps_std
            workers[i].peels = self.peels
        }
        prove_all(&workers, tasks.threads(), p, s, all, self.made, self.groups, self.summaries, self.promises, reuse_regions.region_calls(p), tasks)
        for i in 0..workers.len() {
            swap(&workers[i].finished, &self.finished[checked i])
            swap(&workers[i].goals, &self.goals[checked i])
            for (unit, of) in workers[i].done.iter() {
                self.done[checked unit.to_usize()] = of
                self.done[checked unit.to_usize()].store = i.wrapping_to_u32()
            }
            // From the last one, so that they come out in order.
            workers[i].missing.reverse()
            while !workers[i].missing.is_empty() { self.missing.push(move workers[i].missing.pop().unwrap()) }
            workers[i].wrongs.reverse()
            while !workers[i].wrongs.is_empty() { self.wrongs.push(move workers[i].wrongs.pop().unwrap()) }
        }
        swap(&workers, &self.workers)
        self.missing.sort_by_key(fn(of) => of.unit)
        self.wrongs.sort_by_key(fn(of) => of.0)
        if !self.goes_on { self.size = self.length() }
    }

    // Whether what was proven about the unit still holds.
    fn stays(self, unit: u32, says_new: List[bool], numbers: List[u32], inout asked: List[u32], inout before: List[u32]) -> bool {
        let old = self.from[checked unit.to_usize()]
        if old == NONE || self.last.done[checked old.to_usize()].is_wrong { return false }
        self.walk.f.asked(unit.to_usize(), &asked)
        self.last.found.asked(old.to_usize(), &before)
        if asked.len() != before.len() { return false }
        for (of, was) in asked.iter().zip(before.iter()) {
            if self.now[checked was.to_usize()] != of || says_new[checked of.to_usize()] { return false }
            let comes_back = self.summaries.comes_back(unit, of)
            if comes_back != self.last.summaries.comes_back(old, numbers[checked of.to_usize()]) { return false }
            // What the base case of a recursion costs.
            if of.to_usize() < self.made.units.len() && self.made.units[checked of.to_usize()].ins.count != self.last.units[checked was.to_usize()].ins.count && self.summaries.comes_back(unit, unit) { return false }
        }
        true
    }

    // Takes over what was proven about a group.
    fn keep_done(inout self, group: Group) {
        let first = self.from[checked group.first.to_usize()]
        let inners = self.last.group_of(first).inners
        for i in 0..group.count {
            let at = (group.first + i).to_usize()
            var of = self.last.done[checked (first + i).to_usize()]
            let u = self.made.units[checked at]
            of.last = if of.is_new { moved(of.last, u.body, inners, group.inners, &self.finished[checked of.store.to_usize()]) } else { u }
            self.done[checked at] = of
        }
    }
}
