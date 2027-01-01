// What a caller may know about a function without its body: what it does to its parameters, whether it waits, whether it does more than read, and
// whether it can come back to its caller.
//
//     walk.start_program(p)
//     walk.add(p, lists, unit, all, number)            // for each unit
//     all.settle(p, &walk)
//     all.does(number, 0, CHANGES_LENGTH)
//
// Each mark says that a function *may* do something. A first walk over each unit finds what it does itself, and writes a link for each thing
// that depends on a function it calls. Then the marks go along the links, callees first, until nothing changes. No body is read twice.
// `wrong` checks one unit against the marks of all others. If it finds nothing in any unit, no function does more than its marks say, however
// they were found.
//
// A summary belongs to an instance and not to its code: two that share it call different functions.

use base.names
use check.body.check_exprs
use check.body.raw
use check.body.raw.Effect
use check.ty.check_types
use check.ty.check_types.Kind
use mir.drops
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use mir.share_units
use parse.tree.NONE

// Of a parameter: a list in it may be shorter or longer behind a call, or another one. This is not about lists in elements of others.
pub comptime let CHANGES_LENGTH: u8 = 1
// The memory of the parameter itself may be written, not what a pointer in it leads to.
pub comptime let WRITES: u8 = 2
// The elements of a list in it may be those of another list then, in the same parameter or anywhere else. Set if nothing is known about its lists.
pub comptime let TRADES: u8 = 4

// Of a function: it may wait without blocking its thread.
pub comptime let WAITS: u8 = 1
// It may start a task that waits, or something that it calls or makes does.
pub comptime let STARTS: u8 = 2
// It may do more than read memory, write its own variables and parameters, and stop the program.
pub comptime let ACTS: u8 = 4

@derive(Copy)
pub type Summary {
    pub marks: u8,
    // A function can only call those of its own group, directly or not, and of lower ones. So one that it calls can come back to it if both
    // are in the same group.
    pub group: u32,
    // Its first parameter in `Summaries.params`, and how many there are.
    first: u32,
    count: u32,
    // The type of its result.
    pub result: u32,
}

pub type Summaries {
    // By unit, and behind them for the three below.
    pub all: List[Summary],
    params: List[u8],
    // Of each parameter its type and the flags of its local. So nobody needs the code of a unit that it calls.
    heads: List[(u32, u32)],
    // The units of functions, and those that drop a type.
    functions: Map[u32, u32],
    drops: Map[u32, u32],
}

// What stands behind the units in the graph of calls: all closures in boxes, all that C may call, and all that threads and tasks run.
pub comptime let BOXED: u32 = 0
pub comptime let OUTSIDE: u32 = 1
pub comptime let STARTED: u32 = 2

// What a function does with the elements of a list in one of its parameters, for `mir.alias`.
// The list is another one then.
pub comptime let REPLACED: u8 = 1
// They may go somewhere else.
pub comptime let LEAVES: u8 = 2
// Others may come in.
pub comptime let ENTERS: u8 = 4

// A list that a function gets in a parameter: that itself, or one of its fields.
@derive(Copy)
pub type Own {
    pub param: u32,
    // `NONE` for the parameter itself.
    pub field: u32,
    pub ty: u32,
    pub moves: u8,
}

// If the parameter `param` of `unit` has one of the marks `from`, then `mine` has the marks `to`. If both are the same marks, it has those of them
// that `param` has. `NONE` stands for the function itself.
@derive(Copy)
type Link {
    unit: u32,
    param: u32,
    from: u8,
    mine: u32,
    to: u8,
}

impl Link {
    // The marks that `mine` gets.
    fn given(self, s: Summaries) -> u8 {
        let found = s.marks_of(self.unit, self.param) & self.from
        if self.from == self.to || found == 0 { found } else { self.to }
    }
}

// What a place is a part of. A name for another place can stand for more than one.
@derive(Copy)
type Root {
    // The number of the parameter, or `NONE`.
    param: u32,
    // It is behind a pointer or in a list, so not in the memory of the variable.
    is_far: bool,
    // It is in an element, or a view is on the way to it.
    is_element: bool,
    // It is a number, and no list is on the way to it.
    is_plain: bool,
}

// What the walk found in each unit. The lists of all units lie behind each other. The numbers of units in it are the only thing that another
// change of the program can make wrong, so `take` can use it again.
pub type Found {
    links: List[Link],
    // Units, and those behind them.
    calls: List[u32],
    // Which function is one of those behind the units.
    others: List[(u32, u32)],
    // The lists in the parameters.
    pub own: List[Own],
    // The unit, its parameter, and the callee that gets all of it, with the number there: if that one trades, so do the lists in `met_lists` of
    // the type with itself.
    asks: List[(u32, u32, u32, u32)],
    // The closures that look at what others may look at too.
    pub shared: List[u32],
    marks: List[u8],
    params: List[u8],
    // Where those of each unit end.
    ends: List[Ends],
}

@derive(Copy)
type Ends {
    links: usize,
    calls: usize,
    others: usize,
    own: usize,
    asks: usize,
    shared: usize,
    params: usize,
}

comptime let AT_START: Ends = Ends(links: 0, calls: 0, others: 0, own: 0, asks: 0, shared: 0, params: 0)

impl Found {
    pub fn new() -> Found {
        Found(links: List.new(), calls: List.new(), others: List.new(), own: List.new(), asks: List.new(), shared: List.new(), marks: List.new(), params: List.new(), ends: List.new())
    }

    pub fn clear(inout self) {
        self.links.clear()
        self.calls.clear()
        self.others.clear()
        self.own.clear()
        self.asks.clear()
        self.shared.clear()
        self.marks.clear()
        self.params.clear()
        self.ends.clear()
    }

    // Of how many units there is something.
    pub fn len(self) -> usize {
        self.ends.len()
    }

    fn here(self) -> Ends {
        Ends(links: self.links.len(), calls: self.calls.len(), others: self.others.len(), own: self.own.len(), asks: self.asks.len(), shared: self.shared.len(), params: self.params.len())
    }

    fn start_of(self, at: usize) -> Ends {
        if at == 0 { AT_START } else { self.ends[checked at - 1] }
    }

    pub fn own_of(self, at: usize) -> Slice[Own] {
        self.own[checked self.start_of(at).own..self.ends[checked at].own]
    }

    // Puts what `from` has at `at` behind all others. `now` has the numbers that the units there have now, with those behind them, if they are others.
    pub fn take(inout self, from: Found, at: usize, now: Slice[u32]) {
        let (first, end) = (from.start_of(at), from.ends[checked at])
        let number = fn(unit: u32) -> u32 { if now.is_empty() || unit == NONE { unit } else { now[checked unit.to_usize()] } }
        for of in from.links[checked first.links..end.links] { self.links.push(Link(unit: number(of.unit), param: of.param, from: of.from, mine: of.mine, to: of.to)) }
        for of in from.calls[checked first.calls..end.calls] { self.calls.push(number(of)) }
        for of in from.others[checked first.others..end.others] { self.others.push((of.0, number(of.1))) }
        self.own.extend_from_slice(from.own[checked first.own..end.own])
        for of in from.asks[checked first.asks..end.asks] { self.asks.push((number(of.0), of.1, number(of.2), of.3)) }
        for of in from.shared[checked first.shared..end.shared] { self.shared.push(number(of)) }
        self.marks.push(from.marks[checked at])
        self.params.extend_from_slice(from.params[checked first.params..end.params])
        self.ends.push(self.here())
    }

    // The units that this one asks for something.
    pub fn asked(self, at: usize, inout to: List[u32]) {
        to.clear()
        let (first, end) = (self.start_of(at), self.ends[checked at])
        for of in self.links[checked first.links..end.links] { to.push(of.unit) }
        to.extend_from_slice(self.calls[checked first.calls..end.calls])
    }

    // For each of `count` units, whether C may call it.
    pub fn outside(self, count: usize) -> List[bool] {
        var all = List[bool].filled(count, false)
        for of in self.others { if of.0 == OUTSIDE { all[checked of.1.to_usize()] = true } }
        all
    }
}

// The walk over one unit after the other.
pub type Walk {
    pub f: Found,
    marks: u8,
    params: List[u8],
    // What `roots` finds, and the names on the way there.
    roots: List[Root],
    used: List[bool],
    // The names for places in this unit: the local and the place.
    lent: List[(u32, u32)],
    // Whether a local is only the pointer that a `par for` gets, and to which place.
    captured: List[(u32, u32)],
    // For each parameter: it has lists of which something is known, and which fields these are, if not it itself.
    lists: List[(bool, List[u32])],
    // Whether a value of the first type can lead to one of the second.
    reached: Map[u64, bool],
    // To which of the lists in the fields of the second type a value of the first one can lead. With `NONE` for the first, those to which two
    // of its own fields lead.
    // The answer is a part of `met_lists`: the places of these fields among those that are lists.
    met: Map[u64, (u32, u32)],
    met_lists: List[u32],
    // Where the lists of each parameter of this unit start in `f.own`.
    own_first: List[u32],
    // What `settle` changed there: the place, and what it was before.
    traded: List[(usize, u8)],
    // For each type the number of the last search that came to it, and the number of searches.
    seen: List[u32],
    searches: u32,
    effects: Map[u32, Effect],
}

impl Summaries {
    // First `add_head` for each unit and `end_heads`, then a walk over each unit, which only reads this, and then `settle`.
    pub fn start(count: usize) -> Summaries {
        Summaries(all: List.with_capacity(count + 3), params: List.new(), heads: List.new(), functions: Map.new(), drops: Map.new())
    }

    pub fn add_head(inout self, l: Lists, u: Unit) {
        let number = self.all.len().wrapping_to_u32()
        let _ = if u.body == NONE { self.drops.insert(u.item, number) } else { self.functions.insert(u.item, number) }
        self.all.push(Summary(marks: 0, group: NONE, first: self.params.len().wrapping_to_u32(), count: u.params, result: l.ty(u, l.local(u, mir_types.RESULT).ty)))
        for i in 0..u.params {
            let of = l.local(u, i + 1)
            self.params.push(0)
            self.heads.push((l.ty(u, of.ty), of.flags))
        }
    }

    pub fn end_heads(inout self) {
        for _ in 0..3 { self.all.push(Summary(marks: 0, group: NONE, first: 0, count: 0, result: NONE)) }
    }

    pub fn unit_count(self) -> usize {
        self.all.len() - 3
    }

    // The type of its result.
    pub fn result(self, unit: u32) -> u32 {
        self.all[checked unit.to_usize()].result
    }

    pub fn param_count(self, unit: u32) -> u32 {
        self.all[checked unit.to_usize()].count
    }

    // The type of a parameter, and the flags of its local.
    pub fn head(self, unit: u32, param: u32) -> (u32, u32) {
        let of = self.all[checked unit.to_usize()]
        assert(param < of.count)
        self.heads[checked (of.first + param).to_usize()]
    }

    pub fn clear(inout self) {
        self.all.clear()
        self.params.clear()
        self.heads.clear()
        self.functions.clear()
        self.drops.clear()
    }

    // Whether a unit gets and gives the same as one of the program before.
    pub fn has_same_head(self, unit: u32, before: Summaries, old: u32) -> bool {
        let (a, b) = (self.all[checked unit.to_usize()], before.all[checked old.to_usize()])
        if a.count != b.count || a.result != b.result { return false }
        for i in 0..a.count { if self.heads[checked (a.first + i).to_usize()] != before.heads[checked (b.first + i).to_usize()] { return false } }
        true
    }

    // Whether a unit says the same to its callers as one of the program before.
    pub fn says_same(self, unit: u32, before: Summaries, old: u32) -> bool {
        let (a, b) = (self.all[checked unit.to_usize()], before.all[checked old.to_usize()])
        if a.marks != b.marks || !self.has_same_head(unit, before, old) { return false }
        for i in 0..a.count { if self.params[checked (a.first + i).to_usize()] != before.params[checked (b.first + i).to_usize()] { return false } }
        true
    }

    // Finds what each unit does with all that it calls. `w.f` has what the walk found in them, in their order.
    pub fn settle(inout self, p: Program, inout w: Walk) {
        let count = self.unit_count()
        assert(w.f.len() == count)
        var at = 0usize
        for i in 0..count {
            self.all[checked i].marks = w.f.marks[checked i]
            for _ in 0..self.all[checked i].count {
                self.params[checked at] = w.f.params[checked at]
                at += 1
            }
        }
        // Where the calls of each unit end, and those of what is behind them.
        var calls = w.f.calls.clone()
        var ends = List[usize].with_capacity(count + 3)
        for of in w.f.ends { ends.push(of.calls) }
        for number in 0..3u32 {
            for of in w.f.others { if of.0 == number { calls.push(of.1) } }
            ends.push(calls.len())
        }
        let order = self.find_groups(calls, ends)
        // One round is enough, but for functions that call each other, and for closures that are not called where they are made.
        var goes_on = true
        while goes_on {
            goes_on = false
            for unit in order {
                let i = unit.to_usize()
                if i >= count { continue }
                for link in w.f.links[checked w.f.start_of(i).links..w.f.ends[checked i].links] {
                    let marks = link.given(self)
                    if marks != 0 && self.add(unit, link.mine, marks) { goes_on = true }
                }
            }
        }
        w.traded.clear()
        for (unit, param, callee, number) in w.f.asks.clone().into_iter() { if self.does(callee, number, TRADES) { w.trade_twice(p, self, unit, param) } }
    }

    // The number of the unit of a function, or `NONE` if it is one of another language.
    pub fn unit_of(self, item: u32) -> u32 {
        self.functions.get(item).unwrap_or(NONE)
    }

    // The number of the unit that drops a type, or `NONE`.
    pub fn drop_of(self, ty: u32) -> u32 {
        self.drops.get(ty).unwrap_or(NONE)
    }

    // Whether the unit may do one of `marks` with a parameter, or itself if that is `NONE`.
    pub fn does(self, unit: u32, param: u32, marks: u8) -> bool {
        self.marks_of(unit, param) & marks != 0
    }

    fn marks_of(self, unit: u32, param: u32) -> u8 {
        let of = self.all[checked unit.to_usize()]
        if param == NONE { return of.marks }
        assert(param < of.count)
        self.params[checked (of.first + param).to_usize()]
    }

    // Whether a call of `callee` in `unit` can come back to `unit`.
    pub fn comes_back(self, unit: u32, callee: u32) -> bool {
        self.all[checked unit.to_usize()].group == self.all[checked callee.to_usize()].group
    }

    // Whether one of the marks is new.
    fn add(inout self, unit: u32, param: u32, marks: u8) -> bool {
        let of = self.all[checked unit.to_usize()]
        if param == NONE {
            self.all[checked unit.to_usize()].marks = of.marks | marks
            return of.marks | marks != of.marks
        }
        let at = (of.first + param).to_usize()
        let before = self.params[checked at]
        self.params[checked at] = before | marks
        before | marks != before
    }

    // The parts of the graph in which each one reaches all others, numbered in the order in which they are done, which is callees first
    // (Tarjan). Gives the units in that order.
    fn find_groups(inout self, calls: List[u32], ends: List[usize]) -> List[u32] {
        let count = self.all.len()
        var order = List[u32].with_capacity(count)
        // When each one was first met, plus 1, and the earliest one that it reaches of those that have no group yet.
        var met = List[u32].filled(count, 0)
        var low = List[u32].filled(count, 0)
        var stack = List[u32].new()
        // The unit, and which of its calls comes next.
        var open = List[(u32, usize)].new()
        var (time, group) = (0u32, 0u32)
        for start in 0..count {
            if met[checked start] != 0 { continue }
            open.push((start.wrapping_to_u32(), if start == 0 { 0 } else { ends[checked start - 1] }))
            while !open.is_empty() {
                let last = open.len() - 1
                let (unit, next) = open[checked last]
                let at = unit.to_usize()
                if met[checked at] == 0 {
                    time += 1
                    met[checked at] = time
                    low[checked at] = time
                    stack.push(unit)
                }
                if next < ends[checked at] {
                    open[checked last].1 = next + 1
                    let to = calls[checked next].to_usize()
                    if met[checked to] == 0 {
                        open.push((to.wrapping_to_u32(), if to == 0 { 0 } else { ends[checked to - 1] }))
                    } else if self.all[checked to].group == NONE && met[checked to] < low[checked at] { low[checked at] = met[checked to] }
                    continue
                }
                open.truncate(last)
                if last > 0 {
                    let before = open[checked last - 1].0.to_usize()
                    if low[checked at] < low[checked before] { low[checked before] = low[checked at] }
                }
                if low[checked at] != met[checked at] { continue }
                loop {
                    let of = stack.pop().unwrap()
                    self.all[checked of.to_usize()].group = group
                    order.push(of)
                    if of == unit { break }
                }
                group += 1
            }
        }
        order
    }

    // What the summary of a unit does not say though the unit does it, if those of all others are right.
    pub fn wrong(self, p: Program, l: Lists, u: Unit, number: u32, inout w: Walk) -> Option[Str] {
        w.f.clear()
        w.unit(p, l, u, self, number)
        let of = self.all[checked number.to_usize()]
        if w.marks & !of.marks != 0 { return Some("a summary leaves out what the function does") }
        for (i, marks) in w.params.iter().enumerate() {
            if marks & !self.params[checked of.first.to_usize() + i] != 0 { return Some("a summary leaves out what happens to a parameter") }
        }
        for link in w.f.links {
            if link.given(self) & !self.marks_of(number, link.mine) != 0 { return Some("a summary leaves out what a callee does") }
        }
        for callee in w.f.calls { if self.all[checked callee.to_usize()].group > of.group { return Some("a function calls one of a higher group") } }
        for (from, to) in w.f.others.iter() {
            if self.all[checked to.to_usize()].group > self.all[checked self.unit_count() + from.to_usize()].group { return Some("a function that others may call is in a higher group") }
        }
        None
    }
}

fn is_number(ty: u32) -> bool {
    check_exprs.is_int(ty) || check_exprs.is_float(ty) || ty == check_types.BOOL || ty == check_types.CHAR
}

impl Walk {
    // Before there is a program.
    pub fn empty() -> Walk {
        Walk(f: Found.new(), marks: 0, params: List.new(), roots: List.new(), used: List.new(), lent: List.new(), captured: List.new(), lists: List.new(), reached: Map.new(), met: Map.new(), met_lists: List.new(), own_first: List.new(), traded: List.new(), seen: List.new(), searches: 0, effects: Map.new())
    }

    pub fn is_empty(self) -> bool {
        self.effects.is_empty()
    }

    pub fn new(p: Program) -> Walk {
        var effects = Map[u32, Effect].new()
        for (name, at) in p.checked_program.heads.tables.raws.iter() { let _ = effects.insert(name, raw.effect(at)) }
        // Those that do not have a name with `__`, or stand for more than one of them.
        for name in [names.PTR_READ_AT, names.PTR_OFFSET_USIZE, names.SQRT, names.COLD_PATH, names.ASSERT, names.PTR_OF, names.NULL, names.FROM_ADDR, names.IS_NULL, names.ADDR, names.CAST, names.READ, names.OFFSET][..] {
            let _ = effects.insert(name, Effect.Reads)
        }
        var made = Walk.empty()
        made.effects = effects
        made.start_program(p)
        made
    }

    // For another program, or a changed one. The memory stays.
    pub fn start_program(inout self, p: Program) {
        self.f.clear()
        self.reached.clear()
        self.met.clear()
        self.met_lists.clear()
        self.traded.clear()
        while self.seen.len() < p.checked_program.heads.pool.len() { self.seen.push(0) }
    }

    pub fn add(inout self, p: Program, l: Lists, u: Unit, s: Summaries, number: u32) {
        self.unit(p, l, u, s, number)
        self.f.marks.push(self.marks)
        self.f.params.extend_from_slice(self.params[..])
        let here = self.f.here()
        self.f.ends.push(move here)
    }

    // What the walk found is again as it was before `settle`, for the next change of the program.
    pub fn forget_trades(inout self) {
        while !self.traded.is_empty() {
            let (at, moves) = self.traded.pop().unwrap()
            self.f.own[checked at].moves = moves
        }
    }

    // Puts the links and calls of a unit behind those of others, and its own marks in `marks` and `params`.
    fn unit(inout self, p: Program, l: Lists, u: Unit, s: Summaries, number: u32) {
        self.marks = 0
        self.params.clear()
        self.lent.clear()
        self.captured.clear()
        self.lists.clear()
        self.own_first.clear()
        for i in 0..u.params {
            let ty = l.ty(u, l.local(u, i + 1).ty)
            let of = lists_in(p, ty)
            self.own_first.push(self.f.own.len().wrapping_to_u32())
            if of.0 && of.1.is_empty() { self.f.own.push(Own(param: i, field: NONE, ty: ty, moves: 0)) }
            for field in of.1 { self.f.own.push(Own(param: i, field: field, ty: p.known.fields(ty)[checked field.to_usize()], moves: 0)) }
            self.params.push(if of.0 { 0 } else { TRADES })
            self.lists.push(move of)
        }
        self.look_ahead(l, u)
        for i in 0..u.consts.count {
            let of = l.constant(u, i)
            if of.kind == ConstKind.Function && p.kind(l.ty(u, of.ty)) == Kind.CFnType { self.stands_for(OUTSIDE, s.unit_of(l.function(u, of.low.wrapping_to_u32()))) }
        }
        if p.exports.iter().any(fn(item) => item == u.item) && u.body != NONE { self.stands_for(OUTSIDE, number) }
        for i in 0..u.ins.count { self.instruction(p, l, u, s, number, l.instruction(u, i)) }
    }

    // Names for places, and pointers that only a `par for` gets.
    fn look_ahead(inout self, l: Lists, u: Unit) {
        for i in 0..u.ins.count {
            let ins = l.instruction(u, i)
            if ins.op == Op.Lend { self.lent.push((ins.a, ins.b)) }
            if ins.op != Op.ParFor { continue }
            for value in l.list(u, ins.c + 6) {
                let at = l.place(u, mir_types.number_of(value))
                // Lowering makes a new local for each pointer, right in front of the loop. A variable of the program is never one.
                if mir_types.kind_of(value) != mir_types.CONST && at.path == 0 && at.local > u.params && l.local(u, at.local).from == NONE { self.captured.push((at.local, NONE)) }
            }
        }
        for i in 0..u.ins.count {
            if self.captured.is_empty() { break }
            let ins = l.instruction(u, i)
            if ins.op != Op.Address { continue }
            for k in 0..self.captured.len() { if self.captured[k].0 == l.place(u, ins.a).local { self.captured[k].1 = ins.b } }
        }
    }

    fn stands_for(inout self, other: u32, unit: u32) {
        if unit != NONE { self.f.others.push((other, unit)) }
    }

    fn link(inout self, unit: u32, param: u32, from: u8, mine: u32, to: u8) {
        self.f.links.push(Link(unit: unit, param: param, from: from, mine: mine, to: to))
    }

    fn mark(inout self, param: u32, marks: u8) {
        if param == NONE { self.marks |= marks } else { self.params[checked param.to_usize()] |= marks }
    }

    // All that a place is a part of, through each name for another one at most once.
    fn find_roots(inout self, p: Program, l: Lists, u: Unit, place: u32) {
        self.roots.clear()
        let at = l.place(u, place)
        // A whole variable that is no parameter: nothing that a caller sees.
        if at.path == 0 && at.local > u.params && l.local(u, at.local).flags & mir_types.IS_LENT == 0 { return }
        self.used.clear()
        for _ in self.lent { self.used.push(false) }
        self.add_roots(p, l, u, place, Root(param: NONE, is_far: false, is_element: false, is_plain: is_number(l.ty(u, l.place(u, place).ty))))
    }

    fn add_roots(inout self, p: Program, l: Lists, u: Unit, place: u32, behind: Root) {
        let at = l.place(u, place)
        var of = behind
        let _ = follow(p, l, u, at.path, l.ty(u, l.local(u, at.local).ty), &of)
        if at.local > 0 && at.local <= u.params { of.param = at.local - 1 }
        if l.local(u, at.local).flags & mir_types.IS_LENT == 0 { return self.roots.push(move of) }
        for i in 0..self.lent.len() {
            if self.lent[checked i].0 != at.local || self.used[checked i] { continue }
            self.used[checked i] = true
            let from = self.lent[checked i].1
            self.add_roots(p, l, u, from, of)
            self.used[checked i] = false
        }
    }

    // The place gets a new value.
    fn written(inout self, p: Program, l: Lists, u: Unit, place: u32) {
        self.find_roots(p, l, u, place)
        for i in 0..self.roots.len() {
            let of = self.roots[checked i]
            if of.is_far { self.marks |= ACTS }
            if of.param == NONE { continue }
            if !of.is_far { self.mark(of.param, WRITES) }
            if !of.is_element && !of.is_plain { self.mark(of.param, CHANGES_LENGTH) }
        }
    }

    // The same if the function `unit` writes its parameter `param`, which is this place. A length changes only if `has_lengths`.
    fn written_by(inout self, p: Program, l: Lists, u: Unit, place: u32, unit: u32, param: u32, has_lengths: bool) {
        let is_plain = is_number(l.ty(u, l.place(u, place).ty))
        self.find_roots(p, l, u, place)
        for i in 0..self.roots.len() {
            let of = self.roots[checked i]
            if of.is_far { self.link(unit, param, WRITES, NONE, ACTS) }
            if of.param == NONE { continue }
            if !of.is_far { self.link(unit, param, WRITES, of.param, WRITES) }
            if !has_lengths || of.is_element || of.is_plain { continue }
            // A number that is the length of a list.
            if is_plain { self.mark(of.param, CHANGES_LENGTH) } else { self.link(unit, param, CHANGES_LENGTH, of.param, CHANGES_LENGTH) }
        }
    }

    // A pointer to the place goes somewhere.
    fn pointed_at(inout self, p: Program, l: Lists, u: Unit, place: u32) {
        self.find_roots(p, l, u, place)
        for i in 0..self.roots.len() {
            let of = self.roots[checked i]
            if of.param == NONE { continue }
            if !of.is_far { self.mark(of.param, WRITES) }
            if !of.is_element { self.mark(of.param, CHANGES_LENGTH) }
        }
    }

    // The parameter with a list whose value or part is in the place, and which of its fields that are lists, or `NONE` for all.
    fn covered(self, l: Lists, u: Unit, place: u32) -> (u32, u32) {
        let at = l.place(u, place)
        if at.local == 0 || at.local > u.params { return (NONE, NONE) }
        let number = at.local.to_usize() - 1
        if !self.lists[checked number].0 { return (NONE, NONE) }
        if at.path == 0 { return (at.local - 1, NONE) }
        let step = l.path(u, at.path)
        if step.before != 0 || step.step != Step.Field { return (NONE, NONE) }
        for (i, field) in self.lists[checked number].1.iter().enumerate() { if field == step.number { return (at.local - 1, i.wrapping_to_u32()) } }
        (NONE, NONE)
    }

    // The elements of the lists in it can go somewhere else, or others come, as `moves` says.
    fn moved(inout self, l: Lists, u: Unit, place: u32, moves: u8) {
        let of = self.covered(l, u, place)
        if of.0 == NONE { return }
        if moves & (LEAVES | ENTERS) != 0 { self.mark(of.0, TRADES) }
        self.note(of.0, of.1, moves)
    }

    fn note(inout self, param: u32, which: u32, moves: u8) {
        let first = self.own_first[checked param.to_usize()].to_usize()
        if which != NONE { return self.note_at(first + which.to_usize(), moves) }
        let fields = self.lists[checked param.to_usize()].1.len()
        for i in 0..if fields == 0 { 1usize } else { fields } { self.note_at(first + i, moves) }
    }

    fn note_at(inout self, at: usize, moves: u8) {
        self.f.own[checked at].moves = self.f.own[checked at].moves | moves
    }

    // A callee that gets all of the parameter exchanges lists in it.
    fn trade_twice(inout self, p: Program, s: Summaries, unit: u32, param: u32) {
        let met = self.meets(p, NONE, s.head(unit, param).0)
        var first = self.f.start_of(unit.to_usize()).own
        while self.f.own[checked first].param != param { first += 1 }
        for i in met.0..met.0 + met.1 {
            let at = first + self.met_lists[checked i.to_usize()].to_usize()
            self.traded.push((at, self.f.own[checked at].moves))
            self.note_at(at, LEAVES | ENTERS)
        }
    }

    fn read(inout self, l: Lists, u: Unit, value: u32) {
        if value != NONE && mir_types.kind_of(value) != mir_types.CONST { self.moved(l, u, mir_types.number_of(value), if mir_types.kind_of(value) == mir_types.INOUT { LEAVES | ENTERS } else { LEAVES }) }
    }

    fn read_all(inout self, l: Lists, u: Unit, at: u32) {
        for value in l.list(u, at) { self.read(l, u, value) }
    }

    // A call of `unit`, or of one that nothing is known about if that is `NONE`, with the arguments `[n, values]` at `at`.
    fn arguments(inout self, p: Program, l: Lists, u: Unit, s: Summaries, number: u32, unit: u32, at: u32, to: u32) {
        let values = l.list(u, at)
        for (i, value) in values.iter().enumerate() {
            if mir_types.kind_of(value) == mir_types.CONST { continue }
            let place = mir_types.number_of(value)
            let param = i.wrapping_to_u32()
            if mir_types.kind_of(value) == mir_types.INOUT {
                if unit == NONE { self.written(p, l, u, place) } else { self.written_by(p, l, u, place, unit, param, true) }
                self.lent_lists(p, l, u, number, unit, values, i, to)
                continue
            }
            if mir_types.kind_of(value) == mir_types.MOVE { self.moved(l, u, place, LEAVES) }
            // One that is not taken is passed as a pointer to it.
            if unit == NONE || !p.has(l.ty(u, l.place(u, place).ty), known.IS_AGGREGATE) { continue }
            if s.head(unit, param).1 & mir_types.IS_MOVE == 0 { self.written_by(p, l, u, place, unit, param, false) }
        }
    }

    // A callee gets the lists in argument `i` to change: it can exchange the elements of one with another list that it reaches.
    fn lent_lists(inout self, p: Program, l: Lists, u: Unit, number: u32, unit: u32, values: Slice[u32], i: usize, to: u32) {
        let (param, which) = self.covered(l, u, mir_types.number_of(values[checked i]))
        if param == NONE { return }
        let ty = l.ty(u, l.local(u, param + 1).ty)
        let has_all = which == NONE && !self.lists[checked param.to_usize()].1.is_empty()
        for k in 0..values.len() + 1 {
            let place = if k == values.len() { to } else if k == i || mir_types.kind_of(values[k]) == mir_types.CONST { NONE } else { mir_types.number_of(values[k]) }
            if place == NONE { continue }
            let other = l.ty(u, l.place(u, place).ty)
            if has_all {
                let met = self.meets(p, other, ty)
                self.trade(param, met)
                continue
            }
            // The type itself is a list, or it is only about one of its fields.
            let list = self.f.own[checked (self.own_first[checked param.to_usize()] + (if which == NONE { 0 } else { which })).to_usize()].ty
            if self.reaches(p, other, list) {
                self.mark(param, TRADES)
                return self.note(param, which, LEAVES | ENTERS)
            }
        }
        // Or with another field, as it gets all of them.
        if !has_all { return }
        let met = self.meets(p, NONE, ty)
        if met.1 == 0 { return }
        if unit == NONE { return self.trade(param, met) }
        self.link(unit, i.wrapping_to_u32(), TRADES, param, TRADES)
        self.f.asks.push((number, param, unit, i.wrapping_to_u32()))
    }

    // Some of the lists in the fields of the parameter are exchanged: a part of `met_lists`.
    fn trade(inout self, param: u32, met: (u32, u32)) {
        if met.1 != 0 { self.mark(param, TRADES) }
        for i in met.0..met.0 + met.1 {
            let which = self.met_lists[checked i.to_usize()]
            self.note(param, which, LEAVES | ENTERS)
        }
    }

    // See `met`.
    fn meets(inout self, p: Program, ty: u32, of: u32) -> (u32, u32) {
        let key = ty.to_u64() << 32 | of.to_u64()
        match self.met.get(key) {
            Some(known) => return known,
            None => {}
        }
        let first = self.met_lists.len().wrapping_to_u32()
        for (i, field) in lists_in(p, of).1.into_iter().enumerate() {
            let list = p.known.fields(of)[checked field.to_usize()]
            var count = 0usize
            if ty != NONE {
                if self.reaches(p, ty, list) { count = 2 }
            } else {
                for part in p.known.fields(of) { if self.reaches(p, part, list) { count += 1 } }
            }
            if count > 1 { self.met_lists.push(i.wrapping_to_u32()) }
        }
        let count = self.met_lists.len().wrapping_to_u32() - first
        let _ = self.met.insert(key, (first, count))
        (first, count)
    }

    // Whether a value of the type can be, have or point to one of the type `to`.
    fn reaches(inout self, p: Program, ty: u32, to: u32) -> bool {
        let key = ty.to_u64() << 32 | to.to_u64()
        match self.reached.get(key) {
            Some(known) => return known,
            None => {}
        }
        self.searches += 1
        let found = leads_to(p, ty, to, &self.seen, self.searches)
        let _ = self.reached.insert(key, found)
        found
    }

    // The function may call the unit.
    fn calls(inout self, unit: u32) {
        if unit != NONE { self.f.calls.push(unit) }
    }

    // A value of the type ends.
    fn dropped(inout self, p: Program, s: Summaries, ty: u32) {
        if !p.has(ty, known.DROPS) { return }
        if !drops.has_function(p.kind(ty)) {
            // A closure in a box.
            self.marks |= ACTS
            return self.f.calls.push(s.unit_count().wrapping_to_u32() + BOXED)
        }
        let unit = s.drop_of(ty)
        if unit == NONE { self.marks |= ACTS } else {
            self.f.calls.push(unit)
            // A `drop` that waits is an error, so nothing asks for that here.
            self.link(unit, NONE, ACTS, NONE, ACTS)
        }
    }

    // A closure that something else runs gets a pointer to what it took, and may use the group of a function around it.
    fn runs(inout self, p: Program, l: Lists, u: Unit, closure: u32, unit: u32) {
        self.marks |= ACTS
        self.read(l, u, closure)
        if unit == NONE { return }
        self.link(unit, NONE, STARTS, NONE, STARTS)
        if mir_types.kind_of(closure) != mir_types.CONST { self.written_by(p, l, u, mir_types.number_of(closure), unit, 0, false) }
    }

    fn instruction(inout self, p: Program, l: Lists, u: Unit, s: Summaries, number: u32, ins: Ins) {
        let base = s.unit_count().wrapping_to_u32()
        match ins.op {
            Op.Lend => return self.moved(l, u, ins.b, LEAVES | ENTERS),
            Op.Goto => return,
            Op.Return => return,
            Op.Unreachable => return,
            Op.Stop => return,
            Op.Check => return,
            Op.Switch => return,
            Op.Choose => return,
            Op.Gone => return,
            Op.Store => {
                self.read(l, u, ins.b)
                if p.kind(l.ty(u, l.place(u, ins.a).ty)) != Kind.Array { self.marks |= ACTS } else { self.lanes_written(p, l, u, ins.a) }
                return
            }
            Op.Drop => return self.ends(p, l, u, s, number, ins.a),
            Op.DropIf => return self.ends(p, l, u, s, number, ins.a),
            Op.Call => {
                let unit = s.unit_of(l.function(u, ins.b))
                self.arguments(p, l, u, s, number, unit, ins.c + 1, ins.a)
                if unit == NONE {
                    self.marks |= ACTS
                    self.f.calls.push(base + OUTSIDE)
                } else {
                    self.f.calls.push(unit)
                    self.link(unit, NONE, WAITS | STARTS | ACTS, NONE, WAITS | STARTS | ACTS)
                }
            }
            Op.CallBuiltin => {
                self.arguments(p, l, u, s, number, NONE, ins.c + 3, ins.a)
                match self.effects.get(ins.b).unwrap_or(Effect.Acts) {
                    Effect.Reads => {}
                    Effect.Acts => { self.marks |= ACTS }
                    Effect.Drops => {
                        self.marks |= ACTS
                        self.dropped(p, s, l.ty(u, l.number(u, ins.c + 1)))
                    }
                    Effect.Runs => {
                        self.marks |= ACTS
                        self.f.calls.push(base + STARTED)
                    }
                    Effect.Waits => { self.marks |= ACTS | WAITS }
                }
            }
            Op.CallBoxed => {
                self.read(l, u, ins.b)
                self.arguments(p, l, u, s, number, NONE, ins.c + 1, ins.a)
                self.marks |= ACTS
                self.f.calls.push(base + BOXED)
            }
            Op.Inside => {
                let unit = s.unit_of(l.function(u, l.number(u, ins.c + 3)))
                if mir_types.kind_of(ins.b) == mir_types.INOUT { self.written(p, l, u, mir_types.number_of(ins.b)) }
                self.read(l, u, ins.b)
                self.runs(p, l, u, l.number(u, ins.c + 4), unit)
                self.calls(unit)
                if unit != NONE && l.number(u, ins.c + 1) == mir_types.LOOKS && looks_at_shared(p, l, u, s.head(unit, 1).1, ins.b) { self.f.shared.push(unit) }
                if l.number(u, ins.c + 2) != NONE { self.calls(s.unit_of(l.function(u, l.number(u, ins.c + 2)))) }
            }
            Op.Spawn => {
                let item = l.function(u, l.number(u, ins.c + 1))
                let unit = s.unit_of(item)
                if ins.b != NONE {
                    if mir_types.kind_of(ins.b) == mir_types.INOUT { self.written(p, l, u, mir_types.number_of(ins.b)) }
                    self.read(l, u, ins.b)
                    if unit != NONE && mir_types.kind_of(ins.b) != mir_types.CONST && is_group(p, l.ty(u, l.place(u, mir_types.number_of(ins.b)).ty)) { self.link(unit, NONE, WAITS, NONE, STARTS) }
                }
                self.runs(p, l, u, l.number(u, ins.c + 2), unit)
                self.calls(unit)
                self.stands_for(STARTED, unit)
                // The one that ends last drops a result that nobody wants.
                if unit != NONE {
                    let result = s.all[checked unit.to_usize()].result
                    self.dropped(p, s, result)
                    self.stands_for(STARTED, s.drop_of(result))
                }
            }
            Op.ParFor => {
                self.marks |= ACTS
                for of in [l.function(u, ins.b), if l.number(u, ins.c + 1) == NONE { NONE } else { l.function(u, l.number(u, ins.c + 1)) }][..] {
                    let unit = if of == NONE { NONE } else { s.unit_of(of) }
                    if unit == NONE { continue }
                    self.f.calls.push(unit)
                    self.stands_for(STARTED, unit)
                    self.link(unit, NONE, STARTS, NONE, STARTS)
                }
                for i in 2..6u32 { self.read(l, u, l.number(u, ins.c + i)) }
                for value in l.list(u, ins.c + 6) { self.capture(p, l, u, value) }
            }
            Op.Box => {
                self.read(l, u, ins.b)
                self.marks |= ACTS
                let closure = if mir_types.kind_of(ins.b) == mir_types.CONST { l.constant(u, mir_types.number_of(ins.b)).ty } else { l.place(u, mir_types.number_of(ins.b)).ty }
                let unit = s.unit_of(l.ty(u, closure))
                self.stands_for(BOXED, unit)
                self.stands_for(BOXED, s.drop_of(l.ty(u, closure)))
                if unit != NONE { self.link(unit, NONE, STARTS, NONE, STARTS) }
            }
            Op.Address => {
                if p.kind(l.ty(u, l.place(u, ins.a).ty)) != Kind.LetPlace {
                    let local = l.place(u, ins.a).local
                    // What a `par for` does with it stands there.
                    if self.captured.iter().any(fn(of) => of.0 == local) { self.lanes_written(p, l, u, ins.b) } else { self.pointed_at(p, l, u, ins.b) }
                    self.moved(l, u, ins.b, LEAVES | ENTERS)
                }
            }
            Op.Slice => {
                self.read(l, u, l.number(u, ins.c))
                self.read(l, u, l.number(u, ins.c + 1))
                let from = mir_types.number_of(ins.b)
                if mir_types.kind_of(ins.b) != mir_types.CONST && p.kind(l.ty(u, l.place(u, ins.a).ty)) == Kind.SliceMut && p.kind(l.ty(u, l.place(u, from).ty)) == Kind.Array { self.lanes_written(p, l, u, from) }
            }
            Op.Make => self.read_all(l, u, ins.b),
            Op.Array => self.read_all(l, u, ins.b),
            Op.Tuple => self.read_all(l, u, ins.b),
            Op.Variant => self.read_all(l, u, ins.b),
            Op.AtMost => self.read_all(l, u, ins.b),
            Op.Simd => self.read_all(l, u, ins.c),
            // They only look at a list.
            Op.Load => {}
            Op.Len => {}
            Op.Tag => {}
            Op.ExternGlobal => {}
            // Numbers and `bool`s, and a value of any type.
            _ => self.read(l, u, ins.b),
        }
        if ins.a != NONE {
            self.written(p, l, u, ins.a)
            self.moved(l, u, ins.a, REPLACED)
        }
    }

    // Something in the place is written, but no length.
    fn lanes_written(inout self, p: Program, l: Lists, u: Unit, place: u32) {
        self.find_roots(p, l, u, place)
        for i in 0..self.roots.len() {
            let of = self.roots[checked i]
            if of.is_far { self.marks |= ACTS } else if of.param != NONE { self.mark(of.param, WRITES) }
        }
    }

    fn capture(inout self, p: Program, l: Lists, u: Unit, value: u32) {
        self.read(l, u, value)
        if mir_types.kind_of(value) == mir_types.CONST { return }
        var place = mir_types.number_of(value)
        for of in self.captured.clone().into_iter() { if l.place(u, place).path == 0 && of.0 == l.place(u, place).local && of.1 != NONE { place = of.1 } }
        let ty = l.ty(u, l.place(u, place).ty)
        // One that the loop only reads.
        if p.kind(l.ty(u, l.place(u, mir_types.number_of(value)).ty)) == Kind.LetPlace { return }
        // The loop cannot change the length of a list that it gets.
        if !p.known.has_length(p.checked_program.heads, ty) && !is_number(ty) { self.written(p, l, u, place) }
    }

    // The value in the place ends.
    fn ends(inout self, p: Program, l: Lists, u: Unit, s: Summaries, number: u32, place: u32) {
        self.written(p, l, u, place)
        let ty = l.ty(u, l.place(u, place).ty)
        self.dropped(p, s, ty)
        // The end of a group waits, if there may be something to wait for.
        if is_group(p, ty) { self.link(number, NONE, STARTS, NONE, WAITS) }
    }
}

// Whether a closure gets the value of an `Rc` or `Arc` to look at. A view of an element is the only way to it.
fn looks_at_shared(p: Program, l: Lists, u: Unit, flags: u32, value: u32) -> bool {
    let item = p.checked_program.heads.pool.item(l.ty(u, l.place(u, mir_types.number_of(value)).ty))
    flags & mir_types.IS_INOUT == 0 && !(item.kind == Kind.Declared && item.row() == p.checked_program.heads.decls.std_item(names.MUT_ELEM))
}

// What a function of the compiler does, by its name.
pub fn effect_of(p: Program, name: u32) -> Effect {
    match p.checked_program.heads.tables.raws.get(name) {
        Some(at) => raw.effect(at),
        None => Effect.Reads,
    }
}

pub fn is_group(p: Program, ty: u32) -> bool {
    let item = p.checked_program.heads.pool.item(ty)
    item.kind == Kind.Declared && item.row() == p.checked_program.heads.decls.std_item(names.TASK_GROUP)
}

// Goes along a path from a value of the type `ty`, and notes in `of` what is on the way. Gives the type behind it.
fn follow(p: Program, l: Lists, u: Unit, path: u32, ty: u32, inout of: Root) -> u32 {
    let last = l.path(u, path)
    if last.step == Step.Start {
        if p.known.has_length(p.checked_program.heads, ty) { of.is_plain = false }
        return ty
    }
    let before = follow(p, l, u, last.before, ty, &of)
    if last.step == Step.Variant {
        of.is_plain = false
        return before
    }
    let from = l.path(u, last.before)
    let made = share_units.part(p, before, last.step, if from.step == Step.Variant { from.number } else { NONE }, last.number).unwrap()
    if last.step == Step.Deref {
        of.is_far = true
        of.is_plain = false
    } else if last.step != Step.Field {
        of.is_element = true
        if p.kind(before) != Kind.Array { of.is_far = true }
    }
    if p.known.has_length(p.checked_program.heads, made) { of.is_plain = false }
    made
}

// Whether something is known about the lists in a value of the type, and which of its fields are lists. None if it is one itself.
fn lists_in(p: Program, ty: u32) -> (bool, List[u32]) {
    var fields = List[u32].new()
    if p.kind(ty) != Kind.Declared || p.has(ty, known.MAY_ALIAS) || !p.known.variants_of(ty).is_empty() { return (false, move fields) }
    if p.has(ty, known.HAS_ELEMENTS) { return (true, move fields) }
    for (i, field) in p.known.fields(ty).iter().enumerate() {
        if p.kind(field) == Kind.Declared && p.has(field, known.HAS_ELEMENTS) && !p.has(field, known.MAY_ALIAS) { fields.push(i.wrapping_to_u32()) }
    }
    (!fields.is_empty(), move fields)
}

// `seen` has a number for each type that there is, none of them `search`.
pub fn leads_to(p: Program, ty: u32, to: u32, inout seen: List[u32], search: u32) -> bool {
    let item = p.checked_program.heads.pool.item(ty)
    if ty == to || item.kind == Kind.BoxedFn { return true }
    if seen[checked ty.to_usize()] == search { return false }
    seen[checked ty.to_usize()] = search
    if check_types.has_type(item.kind) || item.kind == Kind.Array { return leads_to(p, item.a, to, &seen, search) }
    for part in p.known.fields(ty) { if leads_to(p, part, to, &seen, search) { return true } }
    false
}
