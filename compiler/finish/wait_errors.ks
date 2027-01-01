// The errors of functions that wait without blocking their thread.
//
//     let reports = waits.find(p, s, all, made, summaries)
//
// Such a function becomes a frame of fixed size and a function that runs it until it has to wait. The frame of a callee lies in that of its
// caller, so none can call itself (E0058), and each call that leads to a wait has to be a direct one (E0059). While one waits, its thread runs
// others, so nothing in it may block the thread (E0060). Whether a unit waits is in its summary. Whether it blocks is only asked for here, and
// only if something in the program waits at all.
//
// Lowering has decided which drops run. Only for the iterator of a `for` it cannot know that nothing is left behind the `None` of `next`.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls.STD
use check.decl.heads.Sources
use check.body.raw.Effect
use check.ty.check_types.Kind
use finish.frames.Frames
use mir.drops
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Made
use mir.lower_program.Program
use mir.summaries
use mir.summaries.Summaries
use parse.tree.NodeKind
use parse.tree.NONE
use check.decl.decls.IN_STD

// How a call or the like leads to what another unit does.
@derive(Copy, Eq)
enum Way {
    Direct,
    // A task or thread of its own.
    Started,
    // One of the closures in a box that this type of box can have.
    Boxed,
    // Something in between needs the result at once.
    View, Shared, Address, Loop, Join,
}

@derive(Copy)
type Edge {
    ins: u32,
    to: u32,
    way: Way,
}

// Where a value of a type ends.
@derive(Copy)
type End {
    ins: u32,
    ty: u32,
    // The task whose result that is, or `NONE`.
    task: u32,
}

type Finder {
    // The closures that some box gets: the type of the box, and the unit that runs it.
    in_boxes: List[(u32, u32)],
    edges: List[Edge],
    ends: List[End],
    // By unit, where its own end in these two.
    edge_ends: List[usize],
    end_ends: List[usize],
    // By unit: it may block its thread for long. That of one that waits only says so of itself.
    blocks: List[bool],
    // The units that drop a closure which may lie in a box.
    boxed: List[u32],
}

comptime let DIRECT: Str = "only functions and tasks that are called or started directly can wait: do the waiting outside, and pass the result in"
comptime let WITH_IO: Str = "wait with the `Io`: `recv_on(io)` and `send_on(io, v)` of a channel, `wait_on(io, &guard)` of a `Condvar`, `join_on(io)` of a thread; or do this in a thread of its own"
comptime let IN_TASK: Str = "a thread that nobody joined is joined there: call `join_on(io)` in the task"
comptime let BEFORE_END: Str = "a thread that nobody joined is joined there: call `join_on(io)` before, on every way that leads there, also before a `return`, `?` or `break`"
comptime let NO_RECURSION: Str = "what a task needs while it waits lies in a frame of fixed size, so a function that gets an `Io` cannot call itself: use a loop with a list of what is left to do"
comptime let END_LOCK: Str = "end the lock before the end of the group: put it in a block of its own"

// In the order of the program, and one at each place.
pub fn find(p: Program, s: Sources, all: Names, made: Made, sums: Summaries) -> List[(usize, Report)] {
    var found = List[(usize, Report)].new()
    let count = made.units.len().wrapping_to_u32()
    var waits_somewhere = false
    for unit in 0..count { waits_somewhere = waits_somewhere || sums.does(unit, NONE, summaries.WAITS) }
    if !waits_somewhere { return found }
    var f = Finder(in_boxes: List.new(), edges: List.new(), ends: List.new(), edge_ends: List.new(), end_ends: List.new(), blocks: List[bool].filled(made.units.len(), false), boxed: List.new())
    for unit in 0..count { f.boxes_of(p, made.lists(unit.to_usize()), made.units[checked unit.to_usize()], sums) }
    for unit in 0..count { f.unit(p, made.lists(unit.to_usize()), made.units, sums, unit) }
    f.follow_blocks(p, made, sums)
    f.wrong_ways(p, s, all, made, sums, &found)
    f.wrong_calls(p, s, all, made, sums, &found)
    f.wrong_ends(p, s, all, made, sums, &found)
    f.wrong_recursion(p, s, all, made, sums, &found)
    if found.is_empty() { locks_at_ends(p, s, all, made, sums, &found) }
    in_order(move found)
}

// An error inside of std says little next to those in the program.
fn in_order(move found: List[(usize, Report)]) -> List[(usize, Report)] {
    var all = found
    if all.iter().any(fn(of) => of.0 < IN_STD) { all.retain(fn(of) => of.0 < IN_STD) }
    all.sort_by_key(fn(of) => (of.0, of.1.span.start, of.1.span.end))
    var kept = List[(usize, Report)].with_capacity(all.len())
    var last = (NONE.to_usize(), 0u32, 0u32)
    for (module, report) in all.into_iter() {
        let key = (module, report.span.start, report.span.end)
        if key != last { kept.push((module, report)) }
        last = key
    }
    kept
}

fn module_of(p: Program, row: RowId) -> usize {
    let module = p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked row])
    if module == STD { IN_STD + p.checked_program.heads.decls.rows[checked row].file.index() } else { module.place() }
}

fn row_of(p: Program, u: Unit) -> RowId {
    p.checked_program.bodies.bodies[checked u.body.to_usize()].row
}

// Where the instruction is in the program, with its module.
fn place_of(p: Program, s: Sources, all: Names, m: Lists, u: Unit, ins: u32) -> (usize, Span) {
    let row = row_of(p, u)
    let node = p.nodes_of(u.body, u.inner).node(m.instruction(u, ins).node)
    let at = p.checked_program.heads.spot(s, row)
    (module_of(p, row), s.file(at.which).span(at.part, node.first, node.last, all))
}

// The name of a function, or of a method with its type. Methods of traits and closures have none.
fn name_of(p: Program, all: Names, item: u32) -> String {
    if item & mir_types.INNER != 0 || p.kind(item) != Kind.FnItem { return String.new() }
    let row = p.checked_program.heads.decls.rows[checked p.checked_program.heads.pool.item(item).row()]
    let name = all.name(row.name)
    if row.owner == NO_ROW { return if name.starts_with("__") { String.new() } else { name.to_string() } }
    let owner = p.checked_program.heads.decls.rows[checked row.owner]
    if owner.kind == NodeKind.Trait || name.starts_with("__") { return String.new() }
    f"{all.name(owner.name)}.{name}".to_string()
}

fn quoted(name: String, other: Str) -> String {
    if name.is_empty() { other.to_string() } else { f"`{name}`".to_string() }
}

fn push(at: (usize, Span), code: Code, message: Str, hint: Str, inout to: List[(usize, Report)]) {
    to.push((at.0, Report.new(code, message, Some(hint.to_string()), at.1)))
}

fn not_direct(at: (usize, Span), what: Str, inout to: List[(usize, Report)]) {
    let message = f"{what} may wait for an `Io`, and it cannot be interrupted".to_string()
    push(at, Code.E0059, message.as_str(), DIRECT, &to)
}

impl Finder {
    fn edge(inout self, ins: u32, to: u32, way: Way) {
        if to != NONE { self.edges.push(Edge(ins: ins, to: to, way: way)) }
    }

    fn ends(inout self, p: Program, ins: u32, ty: u32, task: u32) {
        if p.has(ty, known.DROPS) { self.ends.push(End(ins: ins, ty: ty, task: task)) }
    }

    fn boxes_of(inout self, p: Program, m: Lists, u: Unit, sums: Summaries) {
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            if ins.op != Op.Box || ins.a == NONE { continue }
            let of = (m.ty(u, m.place(u, ins.a).ty), sums.unit_of(closure_in(m, u, ins)))
            if of.1 != NONE && !self.in_boxes.contains(of) { self.in_boxes.push(of) }
        }
    }

    fn unit(inout self, p: Program, m: Lists, units: List[Unit], sums: Summaries, unit: u32) {
        let u = units[checked unit.to_usize()]
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            match ins.op {
                Op.Drop => self.ends(p, i, m.ty(u, m.place(u, ins.a).ty), NONE),
                Op.DropIf => self.ends(p, i, m.ty(u, m.place(u, ins.a).ty), NONE),
                Op.Call => self.edge(i, sums.unit_of(m.function(u, ins.b)), Way.Direct),
                Op.CallBuiltin => {
                    if ins.b == names.THREAD_BLOCKS { self.blocks.set(checked unit.to_usize(), true) }
                    if summaries.effect_of(p, ins.b) == Effect.Drops { self.ends(p, i, m.ty(u, m.number(u, ins.c + 1)), NONE) }
                }
                Op.CallBoxed => {
                    // Which closure is in it is known only when the program runs. One that is `Sync` can be in a box that does not say so.
                    let ty = m.ty(u, if mir_types.kind_of(ins.b) == mir_types.CONST { m.constant(u, mir_types.number_of(ins.b)).ty } else { m.place(u, mir_types.number_of(ins.b)).ty })
                    for k in 0..self.in_boxes.len() {
                        let of = self.in_boxes[checked k]
                        if takes_same(p, of.0, ty) { self.edge(i, of.1, Way.Boxed) }
                    }
                }
                Op.Inside => {
                    let item = p.checked_program.heads.pool.item(m.ty(u, m.place(u, mir_types.number_of(ins.b)).ty))
                    let way = if item.kind != Kind.Declared { Way.Address } else if item.row() == p.checked_program.heads.decls.std_item(names.MUT_ELEM) { Way.View } else { Way.Shared }
                    self.edge(i, sums.unit_of(m.function(u, m.number(u, ins.c + 3))), way)
                }
                Op.Spawn => {
                    let to = sums.unit_of(m.function(u, m.number(u, ins.c + 1)))
                    self.edge(i, to, Way.Started)
                    // The end of a task drops its result if nobody wants it. What its closure took, its body drops.
                    if to != NONE && ins.b != NONE && mir_types.kind_of(ins.b) != mir_types.INOUT { {
                        let of = units[checked to.to_usize()]
                        self.ends(p, i, m.ty(of, m.local(of, mir_types.RESULT).ty), to)
                    } }
                }
                Op.ParFor => {
                    self.edge(i, sums.unit_of(m.function(u, ins.b)), Way.Loop)
                    let join = m.number(u, ins.c + 1)
                    if join != NONE { self.edge(i, sums.unit_of(m.function(u, join)), Way.Join) }
                }
                Op.Box => {
                    let drop = sums.drop_of(closure_in(m, u, ins))
                    if drop != NONE { self.boxed.push(drop) }
                }
                _ => {}
            }
        }
        self.edge_ends.push(self.edges.len())
        self.end_ends.push(self.ends.len())
    }

    fn edges_of(self, unit: u32) -> Slice[Edge] {
        let at = unit.to_usize()
        self.edges[checked (if at == 0 { 0 } else { self.edge_ends[checked at - 1] })..self.edge_ends[checked at]]
    }

    fn ends_of(self, unit: u32) -> Slice[End] {
        let at = unit.to_usize()
        self.ends[checked (if at == 0 { 0 } else { self.end_ends[checked at - 1] })..self.end_ends[checked at]]
    }

    // Whether the end of the value may block the thread, if there is one there.
    fn end_blocks(self, p: Program, made: Made, sums: Summaries, unit: u32, of: End) -> bool {
        let blocks = if drops.has_function(p.kind(of.ty)) {
            let drop = sums.drop_of(of.ty)
            drop != NONE && self.blocks[checked drop.to_usize()]
        } else { self.boxed.iter().any(fn(drop) => self.blocks[checked drop.to_usize()]) }
        if !blocks { return false }
        // Another task runs the closure of one that does not wait, and drops its result, like any other function.
        if of.task != NONE { return sums.does(of.task, NONE, summaries.WAITS) }
        may_be_left(p, made.lists(unit.to_usize()), made.units[checked unit.to_usize()], of.ins)
    }

    // What a unit that waits calls is its own matter.
    fn follow_blocks(inout self, p: Program, made: Made, sums: Summaries) {
        var goes_on = true
        while goes_on {
            goes_on = false
            for unit in 0..made.units.len().wrapping_to_u32() {
                if self.blocks[checked unit.to_usize()] || sums.does(unit, NONE, summaries.WAITS) { continue }
                var blocks = false
                for of in self.edges_of(unit) { if of.way != Way.Started && self.blocks[checked of.to.to_usize()] { blocks = true } }
                for of in self.ends_of(unit) { if !blocks && of.task == NONE && self.end_blocks(p, made, sums, unit, of) { blocks = true } }
                if !blocks { continue }
                self.blocks.set(checked unit.to_usize(), true)
                goes_on = true
            }
        }
    }

    fn wrong_ways(self, p: Program, s: Sources, all: Names, made: Made, sums: Summaries, inout found: List[(usize, Report)]) {
        for (i, u) in made.units.iter().enumerate() {
            let unit = i.wrapping_to_u32()
            for of in self.edges_of(unit) {
                if !sums.does(of.to, NONE, summaries.WAITS) { continue }
                let what = match of.way {
                    Way.Direct => "",
                    Way.Started => "",
                    Way.Boxed => "",
                    Way.View => "the closure of `with_mut` or `with_ref`",
                    Way.Shared => "a closure that gets the value of an `Rc` or `Arc`",
                    Way.Address => "a closure that gets the value at an address",
                    Way.Loop => "the body of a `par for`",
                    Way.Join => "the `reduce` of a `par for`",
                }
                if !what.is_empty() { not_direct(place_of(p, s, all, made.lists(i), u, of.ins), what, &found) }
            }
            for k in 0..u.ins.count {
                let ins = made.lists(i).instruction(u, k)
                if ins.op == Op.Box && waits(sums, sums.unit_of(closure_in(made.lists(i), u, ins))) { not_direct(place_of(p, s, all, made.lists(i), u, k), "a `Box[fn]`", &found) }
            }
            for k in 0..u.consts.count {
                let of = made.lists(i).constant(u, k)
                if of.kind != ConstKind.Function || p.kind(made.lists(i).ty(u, of.ty)) != Kind.CFnType || !waits(sums, sums.unit_of(made.lists(i).function(u, of.low.wrapping_to_u32()))) { continue }
                for n in 0..u.ins.count { if uses(made.lists(i), u, made.lists(i).instruction(u, n), mir_types.CONST | k) { not_direct(place_of(p, s, all, made.lists(i), u, n), "a C function pointer", &found) } }
            }
            if u.body == NONE || u.inner != NONE || !sums.does(unit, NONE, summaries.WAITS) { continue }
            let row = row_of(p, u)
            let at = (module_of(p, row), p.checked_program.heads.span(s, row, NONE, all))
            if p.exports.iter().any(fn(item) => item == u.item) { not_direct(at, "a function that C calls", &found) }
            if p.checked_program.heads.has_attribute(s, row, names.MULTIVERSION) { not_direct(at, "a `@multiversion` function", &found) }
            if p.known.own_drops.iter().any(fn(item) => item == u.item) { not_direct(at, "a `drop`", &found) }
        }
    }

    // Where an instruction is, and a text for the front of the message. For one in std that is the call in the program which leads there.
    fn shown_at(self, p: Program, s: Sources, all: Names, made: Made, unit: u32, ins: u32) -> ((usize, Span), String) {
        let own = place_of(p, s, all, made.lists(unit.to_usize()), made.units[checked unit.to_usize()], ins)
        if own.0 < IN_STD { return (own, String.new()) }
        var is_met = List[bool].filled(made.units.len(), false)
        var todo = List[u32].new()
        todo.push(unit)
        var next = 0usize
        while next < todo.len() {
            let to = todo[checked next]
            next += 1
            for from in 0..made.units.len().wrapping_to_u32() {
                if is_met[checked from.to_usize()] || made.units[checked from.to_usize()].body == NONE { continue }
                for of in self.edges_of(from) {
                    if of.to != to { continue }
                    let there = place_of(p, s, all, made.lists(from.to_usize()), made.units[checked from.to_usize()], of.ins)
                    if there.0 < IN_STD {
                        let name = quoted(name_of(p, all, made.units[checked to.to_usize()].item), "a function of std")
                        return (there, f"in {name}, ".to_string())
                    }
                    is_met.set(checked from.to_usize(), true)
                    todo.push(from)
                    break
                }
            }
        }
        (own, String.new())
    }

    fn wrong_calls(self, p: Program, s: Sources, all: Names, made: Made, sums: Summaries, inout found: List[(usize, Report)]) {
        for (i, u) in made.units.iter().enumerate() {
            if !sums.does(i.wrapping_to_u32(), NONE, summaries.WAITS) || u.body == NONE { continue }
            for of in self.edges_of(i.wrapping_to_u32()) {
                if of.way == Way.Started || !self.blocks[checked of.to.to_usize()] || sums.does(of.to, NONE, summaries.WAITS) { continue }
                let name = if of.way == Way.Boxed { "a closure that this `Box[fn]` can have".to_string() } else { quoted(name_of(p, all, made.units[checked of.to.to_usize()].item), "this call") }
                let (at, inside) = self.shown_at(p, s, all, made, i.wrapping_to_u32(), of.ins)
                let message = f"{inside}{name} blocks the thread, in a function that may wait for an `Io` without one".to_string()
                push(at, Code.E0060, message.as_str(), WITH_IO, &found)
            }
        }
    }

    fn wrong_ends(self, p: Program, s: Sources, all: Names, made: Made, sums: Summaries, inout found: List[(usize, Report)]) {
        for (i, u) in made.units.iter().enumerate() {
            let unit = i.wrapping_to_u32()
            if u.body == NONE { continue }
            let is_waiting = sums.does(unit, NONE, summaries.WAITS)
            for of in self.ends_of(unit) {
                if (of.task == NONE && !is_waiting) || !self.end_blocks(p, made, sums, unit, of) { continue }
                let what = if of.task != NONE { "the end of this task".to_string() } else { ended(p, all, made.lists(i), u, of.ins) }
                let (at, inside) = self.shown_at(p, s, all, made, unit, of.ins)
                let message = f"{inside}{what} may wait for a thread, and it blocks this one, in a function that may wait for an `Io` without one".to_string()
                push(at, Code.E0060, message.as_str(), if of.task != NONE { IN_TASK } else { BEFORE_END }, &found)
            }
        }
    }

    // Goes along the direct calls from each function that waits, in the order of the program. A callee that is still open calls it again.
    fn wrong_recursion(self, p: Program, s: Sources, all: Names, made: Made, sums: Summaries, inout found: List[(usize, Report)]) {
        var starts = List[(usize, u32, u32)].new()
        for (i, u) in made.units.iter().enumerate() {
            if !sums.does(i.wrapping_to_u32(), NONE, summaries.WAITS) || u.body == NONE { continue }
            let row = row_of(p, u)
            let first = p.checked_program.heads.span(s, row, NONE, all).start
            starts.push((module_of(p, row), first, i.wrapping_to_u32()))
        }
        starts.sort()
        var is_met = List[bool].filled(made.units.len(), false)
        var is_open = List[bool].filled(made.units.len(), false)
        // The calls of all that are open, and for each of these the unit, which call comes next, and where its own end.
        var calls = List[(u32, u32)].new()
        var open = List[(u32, usize, usize)].new()
        for (_, _, start) in starts.iter() {
            if is_met[checked start.to_usize()] { continue }
            var next = start
            loop {
                if next != NONE {
                    is_met.set(checked next.to_usize(), true)
                    is_open.set(checked next.to_usize(), true)
                    let first = calls.len()
                    self.push_calls(p, s, all, made, sums, next, &calls)
                    open.push((next, first, calls.len()))
                    next = NONE
                }
                if open.is_empty() { break }
                let last = open.len() - 1
                let (unit, at, end) = open[checked last]
                if at == end {
                    is_open.set(checked unit.to_usize(), false)
                    open.truncate(last)
                    calls.truncate(if last == 0 { 0 } else { open[checked last - 1].2 })
                    continue
                }
                open.set(checked last, (unit, at + 1, end))
                let (ins, to) = calls[checked at]
                if is_open[checked to.to_usize()] {
                    let name = quoted(name_of(p, all, made.units[checked to.to_usize()].item), "this function")
                    let message = f"{name} calls itself and may wait for an `Io`".to_string()
                    push(place_of(p, s, all, made.lists(unit.to_usize()), made.units[checked unit.to_usize()], ins), Code.E0058, message.as_str(), NO_RECURSION, &found)
                } else if !is_met[checked to.to_usize()] { next = to }
            }
        }
    }

    // The direct calls of units that wait, in the order in which they are written.
    fn push_calls(self, p: Program, s: Sources, all: Names, made: Made, sums: Summaries, unit: u32, inout to: List[(u32, u32)]) {
        var own = List[(u32, u32, u32)].new()
        for of in self.edges_of(unit) {
            if of.way == Way.Direct && sums.does(of.to, NONE, summaries.WAITS) { own.push((place_of(p, s, all, made.lists(unit.to_usize()), made.units[checked unit.to_usize()], of.ins).1.start, of.ins, of.to)) }
        }
        own.sort_by_key(fn(of) => of.0)
        for of in own.iter() { to.push((of.1, of.2)) }
    }
}

// Whether two boxes with a closure have the same parameters and result.
fn takes_same(p: Program, a: u32, b: u32) -> bool {
    a == b || (p.kind(a) == Kind.BoxedFn && p.kind(b) == Kind.BoxedFn && p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(a)) == p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(b)))
}

fn waits(sums: Summaries, unit: u32) -> bool {
    unit != NONE && sums.does(unit, NONE, summaries.WAITS)
}

// The type of the closure that a `Box` puts on the heap.
fn closure_in(m: Lists, u: Unit, ins: Ins) -> u32 {
    let at = mir_types.number_of(ins.b)
    m.ty(u, if mir_types.kind_of(ins.b) == mir_types.CONST { m.constant(u, at).ty } else { m.place(u, at).ty })
}

// Whether the constant is one of the values of the instruction.
fn uses(m: Lists, u: Unit, ins: Ins, value: u32) -> bool {
    let list = match ins.op {
        Op.Call => ins.c + 1,
        Op.CallBuiltin => ins.c + 3,
        Op.CallBoxed => ins.c + 1,
        Op.Make => ins.b,
        Op.Array => ins.b,
        Op.Tuple => ins.b,
        Op.Variant => ins.b,
        _ => return (ins.op == Op.Use || ins.op == Op.Filled) && ins.b == value,
    }
    m.list(u, list).contains(value)
}

// How a message names the value that ends.
fn ended(p: Program, all: Names, m: Lists, u: Unit, at: u32) -> String {
    let ins = m.instruction(u, at)
    if ins.op != Op.Drop && ins.op != Op.DropIf { return "the end of this value".to_string() }
    let from = m.local(u, m.place(u, ins.a).local).from
    let name = if from == NONE { names.NO_NAME } else { p.nodes_of(u.body, u.inner).locals[checked from.to_usize()].name }
    if name == names.NO_NAME || all.name(name).starts_with("__") { return "the end of this value".to_string() }
    f"the end of `{all.name(name)}`".to_string()
}

// False if the instruction drops the iterator of a `for` that has given away all that it had, whichever way leads there. Those of `into_iter`
// give `None` only if nothing is left, and only the loop itself uses them.
fn may_be_left(p: Program, m: Lists, u: Unit, at: u32) -> bool {
    let ins = m.instruction(u, at)
    if (ins.op != Op.Drop && ins.op != Op.DropIf) || m.place(u, ins.a).path != 0 || u.body == NONE { return true }
    let iterator = m.place(u, ins.a).local
    let from = m.local(u, iterator).from
    if from == NONE || p.nodes_of(u.body, u.inner).locals[checked from.to_usize()].name != names.NO_NAME || !gives_all(p, m.ty(u, m.place(u, ins.a).ty)) { return true }
    // Every way from the start of the function that does not go through a `None`.
    var is_met = List[bool].filled(u.blocks.count.to_usize(), false)
    var todo = List[u32].new()
    todo.push(0)
    while !todo.is_empty() {
        let number = todo.pop().unwrap()
        if is_met[checked number.to_usize()] { continue }
        is_met.set(checked number.to_usize(), true)
        let block = m.block(u, number)
        if block.first <= at && at < block.end { return true }
        let end = m.instruction(u, block.end - 1)
        let none = if end.op == Op.Choose && is_next(m, u, end.a, iterator) { none_of(p, m.ty(u, m.place(u, end.a).ty)) } else { NONE }
        let count = mir_types.target_count(m.extra_of(u), end)
        // The last way is for all variants that the others do not name.
        var way = count - 1
        if none != NONE { for k in 0..count - 1 { if m.number(u, end.c + 1 + 2 * count + 2 * k) == none { way = k } } }
        for k in 0..count {
            if none != NONE && k == way { continue }
            todo.push(mir_types.target(m.extra_of(u), end, k))
        }
    }
    false
}

fn gives_all(p: Program, ty: u32) -> bool {
    let item = p.checked_program.heads.pool.item(ty)
    if item.kind != Kind.Declared { return false }
    let row = p.checked_program.heads.decls.rows[checked item.row()]
    p.checked_program.heads.decls.module(row) == STD && (item.row() == p.checked_program.heads.decls.std_item(names.LIST_INTO_ITER) || item.row() == p.checked_program.heads.decls.std_item(names.MAP_INTO_ITER))
}

// Whether the place gets what a call gives that may change the iterator.
fn is_next(m: Lists, u: Unit, place: u32, iterator: u32) -> bool {
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        if ins.op != Op.Call || ins.a != place { continue }
        let given = m.list(u, ins.c + 1)
        if given.len() != 1 || mir_types.kind_of(given[checked 0]) != mir_types.INOUT { return false }
        let of = m.place(u, mir_types.number_of(given[checked 0]))
        return of.local == iterator && of.path == 0
    }
    false
}

// The variant without fields.
fn none_of(p: Program, ty: u32) -> u32 {
    for (i, variant) in p.known.variants_of(ty).iter().enumerate() { if variant.1 == 0 { return i.wrapping_to_u32() } }
    NONE
}

// Whether a value of the type may be a guard of a lock, or have one as a part.
fn holds_guard(p: Program, ty: u32, inout seen: List[u32]) -> bool {
    let item = p.checked_program.heads.pool.item(ty)
    if item.kind != Kind.Declared && item.kind != Kind.Tuple && item.kind != Kind.Closure { return false }
    if seen.contains(ty) { return false }
    seen.push(ty)
    if item.kind == Kind.Declared {
        for name in [names.MUTEX_GUARD, names.READ_GUARD, names.WRITE_GUARD][..] { if item.row() == p.checked_program.heads.decls.std_item(name) { return true } }
    }
    for part in p.known.fields(ty) { if holds_guard(p, part, &seen) { return true } }
    false
}

// Sema looks at the calls that get an `Io`, but the end of a group is no call.
fn locks_at_ends(p: Program, s: Sources, all: Names, made: Made, sums: Summaries, inout found: List[(usize, Report)]) {
    var frames = Frames.new()
    var seen = List[u32].new()
    for (i, u) in made.units.iter().enumerate() {
        if !sums.does(i.wrapping_to_u32(), NONE, summaries.WAITS) || u.body == NONE { continue }
        frames.find(p, made.lists(i), u, sums)
        for of in frames.points {
            if !of.ends_group { continue }
            var lock = NONE
            for local in frames.live[checked of.first.to_usize()..(of.first + of.count).to_usize()] {
                seen.clear()
                if lock == NONE && holds_guard(p, made.lists(i).ty(u, made.lists(i).local(u, local).ty), &seen) { lock = local }
            }
            if lock == NONE { continue }
            let from = made.lists(i).local(u, lock).from
            let name = if from == NONE { names.NO_NAME } else { p.nodes_of(u.body, u.inner).locals[checked from.to_usize()].name }
            let by = if name == names.NO_NAME { String.new() } else { f" by `{all.name(name)}`".to_string() }
            let message = f"a `Mutex` or `RwLock` may still be locked{by} at the end of a `task_group` whose tasks may wait".to_string()
            push(place_of(p, s, all, made.lists(i), u, of.ins), Code.E0043, message.as_str(), END_LOCK, &found)
            break
        }
    }
}
