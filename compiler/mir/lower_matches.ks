// Lowering of `match` and `?`.
//
// All patterns are looked at together, in the order of the arms: the value that the first one asks for decides between as many arms
// behind it as ask for the same one. Those with the same answer go on together with what they ask next. So a value is looked at once on
// each way, and each arm is made once. The arms are made in the order of the program, for the order of the locals.

use check.body.hir
use check.body.hir.Body
use check.body.hir.Node
use check.ty.check_types
use mir.cleanups.OnError
use mir.cleanups.What
use mir.lower_exprs.is_rooted
use mir.mir_types
use mir.mir_types.Op
use mir.mir_types.Step
use mir.known
use mir.lower.Lowering
use mir.lower_program.Program
use parse.files.File
use parse.tree.NONE

// A pattern asks if this place has this value: two halves of an `i64`, a character, 0 or 1, or the number of a variant.
@derive(Copy)
pub type Test {
    pub place: u32,
    pub low: u32,
    pub high: u32,
}

// An arm: its block, and which of `tests` are still to be made.
@derive(Copy)
pub type Row {
    pub block: u32,
    pub first: u32,
    pub end: u32,
    pub is_cold: bool,
    // The next one that asks for the same value, or `NONE`.
    pub next: u32,
}

// The arms that ask for one value: the first and the last, and where they go on.
@derive(Copy)
pub type Group {
    pub first: u32,
    pub last: u32,
    pub block: u32,
    pub is_cold: bool,
}

impl Lowering {
    // A `match`. Its value goes to the result of the function if `to_result`.
    pub fn choose(inout self, p: Program, f: File, b: Body, id: u32, to_result: bool) -> u32 {
        let node = b.node(id)
        var place = self.place_of(p, f, b, node.a)
        if self.has_ended { return NONE }
        if self.is_element(p, place) {
            // Its fields lie apart, so patterns look at a copy of its bits.
            for i in 0..b.number(node.b) {
                if b.node(b.number(node.b + 1 + 2 * i)).op != hir.Op.PartsPattern { continue }
                place = mir_types.number_of(self.read_now(p, mir_types.COPY | place, id))
                break
            }
        }
        let behind = self.new_block()
        let to = if node.ty != check_types.UNIT && !to_result { self.temp(p, node.ty) } else { NONE }
        let (tests, rows) = (self.tests.len(), self.rows.len())
        let count = b.number(node.b)
        for i in 0..count {
            let first = self.tests.len().wrapping_to_u32()
            self.ask(p, b, b.number(node.b + 1 + 2 * i), place)
            let block = self.new_block()
            self.rows.push(Row(block: block, first: first, end: self.tests.len().wrapping_to_u32(), is_cold: self.is_cold(b.number(node.b + 2 + 2 * i)), next: NONE))
        }
        self.decide(p, rows, rows + count.to_usize(), NONE, id)
        // The value has no other owner, or the `match` takes it away from there.
        let is_moved = b.node(node.a).op == hir.Op.Move
        let owns = p.has(b.node(node.a).ty, known.DROPS) && !is_rooted(b, node.a)
        var comes = false
        for i in 0..count {
            let block = self.rows[checked rows + i.to_usize()].block
            self.begin(block)
            let base = self.cleanups.len().wrapping_to_u32()
            let (pattern, arm) = (b.number(node.b + 1 + 2 * i), b.number(node.b + 2 + 2 * i))
            let splits = owns && (is_moved || takes_part(p, b, pattern))
            self.bind(p, b, pattern, place, id, splits)
            if splits || (owns && leaves_nothing(p, b, pattern)) { self.push(Op.Gone, 0, place, NONE, NONE, id) }
            if self.way(p, f, b, arm, to, to_result, behind, arm, base) { comes = true }
        }
        self.tests.truncate(tests)
        self.rows.truncate(rows)
        self.begin(behind)
        if !comes {
            self.end(Op.Unreachable, 0, NONE, NONE, NONE, id)
            return NONE
        }
        if to == NONE { return self.unit(p) }
        self.ends_later(p, to, What.Moment)
        mir_types.COPY | to
    }

    // Adds what a pattern asks for, outer values before inner ones.
    fn ask(inout self, p: Program, b: Body, id: u32, place: u32) {
        let node = b.node(id)
        match node.op {
            hir.Op.AnyPattern => {}
            hir.Op.Bind => {}
            hir.Op.PartsPattern => self.ask_parts(p, b, node, place),
            hir.Op.VariantPattern => {
                self.tests.push(Test(place: place, low: node.b, high: 0))
                self.ask_parts(p, b, node, place)
            }
            _ => self.tests.push(Test(place: place, low: node.a, high: if node.op == hir.Op.IntPattern { node.b } else { 0 })),
        }
    }

    fn ask_parts(inout self, p: Program, b: Body, node: Node, place: u32) {
        for (i, part) in b.list(node.a).iter().enumerate() {
            let op = b.node(part).op
            if op == hir.Op.AnyPattern || op == hir.Op.Bind { continue }
            let at = self.pattern_part(p, b, node, place, i.wrapping_to_u32())
            self.ask(p, b, part, at)
        }
    }

    // The place that the `number`th pattern in `node` is for.
    fn pattern_part(inout self, p: Program, b: Body, node: Node, place: u32, number: u32) -> u32 {
        let of = if node.op == hir.Op.VariantPattern { self.part_of(p, place, Step.Variant, node.b, self.type_of(place)) } else { place }
        self.part_of(p, of, Step.Field, number, b.node(b.number(node.a + 1 + number)).ty)
    }

    // Goes to the first of these rows that fits, or to `other`, if that is not `NONE`.
    fn decide(inout self, p: Program, from: usize, end: usize, other: u32, id: u32) {
        if from == end {
            if other == NONE { self.end(Op.Unreachable, 0, NONE, NONE, NONE, id) } else { self.jump(other, id) }
            return
        }
        let first = self.rows[checked from]
        if first.first == first.end { return self.jump(first.block, id) }
        let place = self.tests[checked first.first.to_usize()].place
        // Those that ask for the same place, by the value.
        self.values.clear()
        let groups = self.groups.len()
        var next = from
        while next < end {
            let row = self.rows[checked next]
            if row.first == row.end || self.tests[checked row.first.to_usize()].place != place { break }
            let test = self.tests[checked row.first.to_usize()]
            let (number, is_new) = self.values.number(test.high.to_u64() << 32u64 | test.low.to_u64())
            let at = groups + number.to_usize()
            let this = next.wrapping_to_u32()
            if is_new { self.groups.push(Group(first: this, last: this, block: NONE, is_cold: row.is_cold)) } else {
                let last = self.groups[checked at].last
                self.rows[checked last.to_usize()].next = this
                self.groups[checked at].last = this
                self.groups[checked at].is_cold = self.groups[checked at].is_cold && row.is_cold
            }
            next += 1
        }
        let count = self.groups.len() - groups
        for i in 0..count {
            let group = self.groups[checked groups + i]
            let row = self.rows[checked group.first.to_usize()]
            // One arm that asks for nothing more starts right there.
            let block = if group.first == group.last && row.first + 1 == row.end { row.block } else { self.new_block() }
            self.groups[checked groups + i].block = block
        }
        let rest = if next < end || other == NONE { self.new_block() } else { other }
        var rest_cold = next < end
        for i in next..end { rest_cold = rest_cold && self.rows[checked i].is_cold }
        self.end_choice(place, groups, rest, rest_cold, id)
        for i in 0..count {
            let group = self.groups[checked groups + i]
            let row = self.rows[checked group.first.to_usize()]
            if group.block == row.block { continue }
            let start = self.rows.len()
            var at = group.first
            while at != NONE {
                var same = self.rows[checked at.to_usize()]
                at = same.next
                same.first += 1
                same.next = NONE
                self.rows.push(move same)
            }
            self.begin(group.block)
            self.decide(p, start, self.rows.len(), if next < end { rest } else { other }, id)
            self.rows.truncate(start)
        }
        self.groups.truncate(groups)
        if rest != other {
            self.begin(rest)
            self.decide(p, next, end, other, id)
        }
    }

    // Goes on by the value in `place`, to the blocks of the groups from `groups` on, or else to `rest`.
    fn end_choice(inout self, place: u32, groups: usize, rest: u32, rest_cold: bool, id: u32) {
        let count = self.groups.len() - groups
        var all_cold = rest_cold
        for i in 0..count { all_cold = all_cold && self.groups[checked groups + i].is_cold }
        if self.type_of(place) == check_types.BOOL {
            // What is not asked for is the rest.
            var (on_true, on_false) = (rest, rest)
            var (true_cold, false_cold) = (rest_cold, rest_cold)
            for i in 0..count {
                let group = self.groups[checked groups + i]
                let row = self.rows[checked group.first.to_usize()]
                if self.tests[checked row.first.to_usize()].low != 0 {
                    on_true = group.block
                    true_cold = group.is_cold
                } else {
                    on_false = group.block
                    false_cold = group.is_cold
                }
            }
            let flags = if true_cold && !false_cold { mir_types.COLD_TRUE } else if false_cold && !true_cold { mir_types.COLD_FALSE } else { 0u8 }
            return self.end(Op.Switch, flags, mir_types.COPY | place, on_true, on_false, id)
        }
        let at = self.made.extra.len().wrapping_to_u32()
        self.made.extra.push(count.wrapping_to_u32() + 1)
        for i in 0..count { self.made.extra.push(self.groups[checked groups + i].block) }
        self.made.extra.push(rest)
        for i in 0..count { self.made.extra.push(if self.groups[checked groups + i].is_cold && !all_cold { 1 } else { 0 }) }
        self.made.extra.push(if rest_cold && !all_cold { 1 } else { 0 })
        for i in 0..count {
            let row = self.rows[checked self.groups[checked groups + i].first.to_usize()]
            let test = self.tests[checked row.first.to_usize()]
            self.made.extra.push(test.low)
            self.made.extra.push(test.high)
        }
        self.end(Op.Choose, 0, place, NONE, at, id)
    }

    // Gives the variables of a pattern that fits their values. `of` is the `match`. If that `splits` the value, what no variable takes ends.
    fn bind(inout self, p: Program, b: Body, id: u32, place: u32, of: u32, splits: bool) {
        let node = b.node(id)
        if node.op == hir.Op.Bind {
            let to = self.local_place(p, node.a)
            self.push(Op.Use, 0, to, if splits { self.owned(p, mir_types.COPY | place) } else { mir_types.COPY | place }, NONE, of)
            if splits { self.ends_later(p, to, What.Variable) }
            return
        }
        if splits && p.has(node.ty, known.OWN_DROP) { return self.push(Op.Drop, 0, place, NONE, NONE, of) }
        if node.op != hir.Op.VariantPattern && node.op != hir.Op.PartsPattern { return }
        for (i, part) in b.list(node.a).iter().enumerate() {
            if !has_variable(b, part) && !splits { continue }
            let at = self.pattern_part(p, b, node, place, i.wrapping_to_u32())
            self.bind(p, b, part, at, of, splits)
        }
    }

    // `value?`: 0 is the number of `Some` and `Ok`, and 1 that of `None` and `Err`.
    pub fn try_value(inout self, p: Program, f: File, b: Body, node: Node, id: u32) -> u32 {
        let place = self.place_of(p, f, b, node.a)
        if self.has_ended { return NONE }
        let ty = self.type_of(place)
        let (goes_on, leaves) = (self.new_block(), self.new_block())
        let at = self.made.extra.len().wrapping_to_u32()
        for number in [2u32, goes_on, leaves, 0, 1, 0, 0][..] { self.made.extra.push(number) }
        self.end(Op.Choose, 0, place, NONE, at, id)
        let owns = p.has(ty, known.DROPS) && !is_rooted(b, node.a)
        let on_error = if self.gives_result { OnError.Always } else { OnError.Never }
        self.begin(leaves)
        if owns { self.push(Op.Gone, 0, place, NONE, NONE, id) }
        // Nothing changes a value without a name while the others end, so the error can wait there: one of them may be made in the result.
        let is_temp = self.place(place).path == 0 && self.place(place).local >= self.first_temp
        if is_temp { self.clean(p, f, b, 0, on_error, id) }
        let base = self.waiting.len()
        let fields = p.known.fields(ty)
        if fields.len() == 2 {
            let failure = self.part_of(p, self.part_of(p, place, Step.Variant, 1, ty), Step.Field, 0, fields[checked 1])
            self.waiting.push(self.owned(p, mir_types.COPY | failure))
        }
        let list = self.take_waiting(base)
        let result = self.whole(mir_types.RESULT)
        self.push(Op.Variant, 0, result, list, 1, id)
        if !is_temp { self.clean(p, f, b, 0, on_error, id) }
        self.end(Op.Return, 0, NONE, NONE, NONE, id)
        self.begin(goes_on)
        if owns { self.push(Op.Gone, 0, place, NONE, NONE, id) }
        if node.ty == check_types.UNIT { return self.unit(p) }
        let value = self.part_of(p, self.part_of(p, place, Step.Variant, 0, ty), Step.Field, 0, node.ty)
        let to = self.temp(p, node.ty)
        self.push(Op.Use, 0, to, self.owned(p, mir_types.COPY | value), NONE, id)
        self.ends_later(p, to, What.Moment)
        mir_types.COPY | to
    }
}

// Whether a variable of the pattern takes something that has to be dropped.
fn takes_part(p: Program, b: Body, id: u32) -> bool {
    let node = b.node(id)
    if node.op == hir.Op.VariantPattern || node.op == hir.Op.PartsPattern { return b.list(node.a).iter().any(fn(part) => takes_part(p, b, part)) }
    node.op == hir.Op.Bind && p.has(node.ty, known.DROPS)
}

// Whether a value that fits has nothing to drop.
fn leaves_nothing(p: Program, b: Body, id: u32) -> bool {
    let node = b.node(id)
    if !p.has(node.ty, known.DROPS) { return true }
    if p.has(node.ty, known.OWN_DROP) || (node.op != hir.Op.VariantPattern && node.op != hir.Op.PartsPattern) { return false }
    b.list(node.a).iter().all(fn(part) => leaves_nothing(p, b, part))
}

pub fn has_variable(b: Body, id: u32) -> bool {
    let node = b.node(id)
    if node.op == hir.Op.VariantPattern || node.op == hir.Op.PartsPattern { return b.list(node.a).iter().any(fn(part) => has_variable(b, part)) }
    node.op == hir.Op.Bind
}
