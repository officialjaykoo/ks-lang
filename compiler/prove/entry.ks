// What holds where a function starts: what it `requires`, and for the kernel of a `par for` or a closure what holds where it is started or made.
//
// The units of a program are proven in their order, in which one that is inside of another comes behind it. What one says about the parameters of
// another waits in `Passed`, in a form that needs no terms.

use check.body.check_exprs
use check.body.hir
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.lower_program.Program
use mir.share_units
use mir.summaries.Summaries
use parse.tree.NONE
use prove.locals
use prove.locals.Given
use prove.locals.IS_FLAG
use prove.locals.IS_REPEATED
use prove.locals.IS_SHARED
use prove.locals.IS_UNNAMED
use prove.prove_places
use prove.proofs.Why
use prove.prover.Prover
use prove.state
use prove.state.Change
use prove.state.How
use prove.terms
use prove.terms.Fact
use prove.terms.Number

// A term about a parameter: the numbers of the fields are in `steps`, and of a product it is the second local.
@derive(Copy)
type PassedPart {
    kind: u64,
    local: u32,
    second: u32,
    first: u32,
    count: u32,
    factor: i64,
}

@derive(Copy)
type PassedFact {
    first: u32,
    count: u32,
    max: i128,
}

// Each place where a unit is started or made.
@derive(Copy)
type Start {
    // The one before it with the same unit plus 1, or 0.
    before: u32,
    // It may run.
    runs: bool,
    facts: mir_types.Range,
    constants: mir_types.Range,
}

pub type Passed {
    // The first of the units that are proven together.
    first: u32,
    // By unit from that on: the last one in `starts` plus 1, and whether it has something to prove or starts one that does.
    last: List[u32],
    pub is_wanted: List[bool],
    starts: List[Start],
    facts: List[PassedFact],
    parts: List[PassedPart],
    steps: List[u32],
    constants: List[Given],
}

impl Passed {
    pub fn new() -> Passed {
        Passed(first: 0, last: List.new(), is_wanted: List.new(), starts: List.new(), facts: List.new(), parts: List.new(), steps: List.new(), constants: List.new())
    }
}

// The number of the body of a function that `requires` something, or `NONE`.
pub fn required_body(p: Program, item: u32) -> u32 {
    if item & mir_types.INNER != 0 { return NONE }
    let body = p.body_of(item)
    if body == NONE || p.checked_program.bodies.bodies[checked body.to_usize()].facts.is_empty() { NONE } else { body }
}

// The unit of the kernel that the instruction starts or of the closure that it makes, or `NONE`.
pub fn started(p: Program, m: Lists, u: Unit, s: Summaries, ins: Ins) -> u32 {
    if ins.op == Op.ParFor { return s.unit_of(m.function(u, ins.b)) }
    if ins.op != Op.Make { return NONE }
    let ty = m.ty(u, m.place(u, ins.a).ty)
    if p.kind(ty) == Kind.Closure { s.unit_of(ty) } else { NONE }
}

// Whether the unit may have something to prove. This does not need `Locals`.
fn may_have_goals(p: Program, m: Lists, u: Unit) -> bool {
    for i in 0..u.paths.count {
        let step = m.path(u, i).step
        if step == Step.Index || step == Step.CheckedIndex { return true }
    }
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        match ins.op {
            Op.Slice => { if ins.flags & mir_types.IS_SURE == 0 { return true } }
            Op.Load => { if ins.flags & mir_types.IS_SURE == 0 { return true } }
            Op.Store => { if ins.flags & mir_types.IS_SURE == 0 { return true } }
            Op.Div => { if may_be_zero(m, u, ins.c) { return true } }
            Op.Rem => { if may_be_zero(m, u, ins.c) { return true } }
            Op.Check => return true,
            Op.Call => { if required_body(p, m.function(u, ins.b)) != NONE { return true } }
            _ => {}
        }
    }
    false
}

fn may_be_zero(m: Lists, u: Unit, operand: u32) -> bool {
    if mir_types.kind_of(operand) != mir_types.CONST { return true }
    let of = m.constant(u, mir_types.number_of(operand))
    of.kind == ConstKind.Value || (of.kind == ConstKind.Int && of.low == 0 && of.high == 0)
}

// Whether the unit multiplies two numbers that vary.
fn multiplies(m: Lists, u: Unit) -> bool {
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        if (ins.op != Op.Mul && ins.op != Op.Div) || mir_types.kind_of(ins.c) == mir_types.CONST { continue }
        let ty = m.ty(u, m.place(u, mir_types.number_of(ins.c)).ty)
        if ty == check_types.USIZE || ty == check_types.U64 { return true }
    }
    false
}

// The place that a pointer points to, if it is always the same one, or `NONE`.
fn reference(m: Lists, u: Unit, pointer: u32) -> u32 {
    var found = NONE
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        let to = prove_places.result(ins)
        if to == NONE || m.place(u, to).local != pointer { continue }
        if ins.op != Op.Address || found != NONE { return NONE }
        found = ins.b
    }
    found
}

impl Prover {
    // Before `count` units from `first` on are proven, in their order: all of a program, or a function with all that is in it.
    pub fn start_units(inout self, p: Program, m: Lists, units: List[Unit], first: usize, count: usize, s: Summaries) {
        self.passed.first = first.wrapping_to_u32()
        self.passed.starts.clear()
        self.passed.facts.clear()
        self.passed.parts.clear()
        self.passed.steps.clear()
        self.passed.constants.clear()
        self.passed.last.clear()
        self.passed.is_wanted.clear()
        for _ in 0..count {
            self.passed.last.push(0)
            self.passed.is_wanted.push(false)
        }
        var i = count
        while i > 0 {
            i -= 1
            let u = units[checked first + i]
            // Nobody passes anything to the others.
            if u.inner == NONE { continue }
            self.passed.is_wanted[checked i] = may_have_goals(p, m, u) || self.starts_wanted(p, m, u, s)
        }
    }

    pub fn starts_wanted(self, p: Program, m: Lists, u: Unit, s: Summaries) -> bool {
        for i in 0..u.ins.count { if self.wanted_start(p, m, u, s, m.instruction(u, i)) != NONE { return true } }
        false
    }

    // The unit that the instruction starts, if it needs to know what holds there, or `NONE`.
    pub fn wanted_start(self, p: Program, m: Lists, u: Unit, s: Summaries, ins: Ins) -> u32 {
        let unit = started(p, m, u, s, ins)
        if unit != NONE && unit >= self.passed.first && (unit - self.passed.first).to_usize() < self.passed.is_wanted.len() && self.passed.is_wanted[checked (unit - self.passed.first).to_usize()] { unit } else { NONE }
    }

    // The parameters that are the same number wherever the unit is started, for `Locals.start`.
    pub fn find_given_constants(inout self, unit: u32) {
        self.l.given.clear()
        var at = self.passed.last[checked (unit - self.passed.first).to_usize()]
        var is_first = true
        while at != 0 {
            let of = self.passed.starts[checked at.to_usize() - 1]
            at = of.before
            let (first, end) = (of.constants.first.to_usize(), of.constants.first.to_usize() + of.constants.count.to_usize())
            if is_first { for i in first..end { self.l.given.push(move self.passed.constants[checked i]) } }
            let here = self.passed.constants[checked first..end]
            if !is_first { self.l.given.retain(fn(a) => here.iter().any(fn(b) => a.local == b.local && a.is_flag == b.is_flag && a.value == b.value)) }
            is_first = false
        }
    }

    // What holds about the parameters wherever the unit is started, in `given`.
    pub fn find_given(inout self, p: Program, m: Lists, u: Unit, s: Summaries, unit: u32) {
        self.given.clear()
        self.ways.clear()
        var at = self.passed.last[checked (unit - self.passed.first).to_usize()]
        while at != 0 {
            let of = self.passed.starts[checked at.to_usize() - 1]
            at = of.before
            if !of.runs { continue }
            self.now.clear()
            for i in of.facts.first..of.facts.first + of.facts.count {
                let packed = self.passed.facts[checked i.to_usize()]
                let fact = self.unpacked(packed)
                let reason = self.why.simple(Why.Outside, 0)
                self.learn(fact, reason)
            }
            self.ways.push(self.store.save(self.now))
        }
        if self.ways.len() == 1 { self.store.load(self.ways[checked 0], &self.now) }
        if self.ways.len() > 1 { self.now.join(self.t, self.store, self.ways) }
        if self.ways.is_empty() || self.now.facts.is_empty() { return }
        for of in self.now.facts { self.given.push(Fact(sum: of.sum, max: of.max)) }
        if u.params > 0 && p.kind(m.ty(u, m.local(u, 1).ty)) == Kind.Closure { self.drop_changed(p, m, u, s) }
    }

    fn unpacked(inout self, of: PassedFact) -> Fact {
        var made = List[terms.Part].with_capacity(of.count.to_usize())
        for i in of.first..of.first + of.count {
            let part = self.passed.parts[checked i.to_usize()]
            var way = part.second
            if part.kind != terms.PRODUCT {
                way = 0
                for k in part.first..part.first + part.count { way = self.t.step(way, self.passed.steps[checked k.to_usize()]) }
            }
            made.push(terms.Part(term: self.t.term(part.kind, part.local, way), factor: part.factor))
        }
        self.t.start()
        for part in made { self.t.add(part.term, part.factor) }
        Fact(sum: self.t.end(), max: of.max)
    }

    // A closure runs again and again: only what it never changes is as it was where the closure was made.
    fn drop_changed(inout self, p: Program, m: Lists, u: Unit, s: Summaries) {
        if self.l.has(1, IS_SHARED) { return self.given.clear() }
        for i in 0..u.ins.count {
            self.l.find_changes(p, m, u, s, m.instruction(u, i), &self.t)
            for k in 0..self.l.changes.len() {
                let change = self.l.changes[k]
                if change.local != 1 { continue }
                if change.how != How.Field || change.way == 0 { return self.given.clear() }
                var field = change.way
                while self.t.without_last(field) != 0 { field = self.t.without_last(field) }
                drop_field(self.t, &self.given, field)
            }
        }
    }

    pub fn gives_products(self) -> bool {
        self.given.iter().any(fn(of) => self.t.parts_of(of.sum).iter().any(fn(part) => self.t.kind(part.term) == terms.PRODUCT))
    }

    // What holds before the first instruction, saved as `first`.
    pub fn find_start(inout self, p: Program, m: Lists, u: Unit, only_simple: bool) {
        self.now.clear()
        // A loop may come back to the first block.
        if m.block(u, 0).pred_count == 0 {
            let body = if u.inner == NONE && u.body != NONE { required_body(p, u.item) } else { NONE }
            if body != NONE {
                self.learn_required(m, u, p.checked_program.bodies.bodies[checked body.to_usize()], only_simple)
            }
            for i in 0..self.given.len() {
                let of = self.given[checked i]
                if (only_simple && !self.t.is_simple(of.sum)) || !self.can_follow(of.sum) { continue }
                let reason = self.why.simple(Why.Outside, 0)
                self.learn(of, reason)
            }
            for of in self.l.given { if of.is_flag && self.l.has(of.local, IS_FLAG) && !self.l.has(of.local, IS_SHARED) { self.now.know(state.flag_of(of.local, of.value != 0)) } }
        }
        self.first = self.store.save(self.now)
    }

    fn learn_required(inout self, m: Lists, u: Unit, of: hir.Body, only_simple: bool) {
        for fact in of.facts {
            match self.about(m, u, of, fact, NONE) {
                Some(found) => {
                    if found.sum == terms.NOTHING || (only_simple && !self.t.is_simple(found.sum)) { continue }
                    let reason = self.why.simple(Why.Requires, 0)
                    self.learn(found, reason)
                }
                None => {}
            }
        }
    }

    fn can_follow(inout self, sum: u32) -> bool {
        for i in 0..self.t.parts_of(sum).len() {
            let term = self.t.parts_of(sum)[checked i].term
            let (kind, local) = (self.t.kind(term), self.t.local(term))
            if kind == terms.LEN || kind == terms.FIELD {
                if self.l.has(local, IS_SHARED) { return false }
                continue
            }
            if self.local_term(local) == NONE || (kind == terms.PRODUCT && self.local_term(self.t.second(term)) == NONE) { return false }
        }
        true
    }

    // What a function `requires`, for the arguments at `list` in `extra`, or for its own parameters if that is `NONE`. `None` if it is about
    // something that cannot be followed.
    pub fn about(inout self, m: Lists, u: Unit, of: hir.Body, fact: hir.Fact, list: u32) -> Option[Fact] {
        if fact.count == 1 && of.terms[checked fact.first.to_usize()].kind == hir.IS_ZERO {
            let number = self.argument(m, u, list, of.terms[checked fact.first.to_usize()].param)?
            return self.not_zero(number)
        }
        var sum = Fact(sum: terms.NOTHING, max: fact.max)
        for i in fact.first..fact.first + fact.count {
            let term = of.terms[checked i.to_usize()]
            let fields = of.path(term)
            var number = terms.plain(0)
            let text = if term.kind == hir.IS_LEN && fields.is_empty() && list != NONE { self.text_len(m.list(u, list)[checked term.param.to_usize()]) } else { None }
            if text.is_some() { number = text? } else if term.kind != hir.IS_LEN && fields.is_empty() { number = self.argument(m, u, list, term.param)? } else {
                var (local, way) = (term.param + 1, 0u32)
                if list != NONE {
                    let operand = m.list(u, list)[checked term.param.to_usize()]
                    if mir_types.kind_of(operand) == mir_types.CONST { return None }
                    let place = m.place(u, mir_types.number_of(operand))
                    local = place.local
                    way = self.l.ways[checked place.path.to_usize()].whole
                    if way == NONE { return None }
                }
                for field in fields { way = self.t.step(way, field) }
                let found = if term.kind == hir.IS_LEN { self.len_term(local, way) } else { self.field_term(local, way) }
                if found == NONE { return None }
                number = terms.just(found)
            }
            let factor = term.factor.wrapping_to_i64()
            if factor.to_i128() != term.factor { return None }
            let one = self.t.at_most(number, terms.plain(0), 0)
            sum = self.t.plus(sum, factor, one)
        }
        Some(sum)
    }

    // The length of a literal text.
    pub fn text_len(self, operand: u32) -> Option[Number] {
        let at = mir_types.number_of(operand)
        if mir_types.kind_of(operand) == mir_types.CONST && self.l.kinds[checked at.to_usize()] == locals.IS_TEXT { Some(terms.plain(self.l.numbers[checked at.to_usize()])) } else { None }
    }

    fn argument(inout self, m: Lists, u: Unit, list: u32, param: u32) -> Option[Number] {
        if list != NONE { return self.number(m, u, m.list(u, list)[checked param.to_usize()]) }
        let term = self.local_term(param + 1)
        if term == NONE { None } else { Some(terms.just(term)) }
    }

    pub fn not_zero(inout self, of: Number) -> Option[Fact] {
        if of.term == NONE { return Some(Fact(sum: terms.NOTHING, max: if of.value == 0 { -1 } else { 0 })) }
        if of.value == 0 { Some(self.t.not_zero(of.term)) } else { None }
    }

    // Keeps what holds in this unit about the parameters of those that it starts.
    pub fn look_around(inout self, p: Program, m: Lists, units: List[Unit], u: Unit, s: Summaries) {
        for b in 0..u.blocks.count {
            let block = m.block(u, b)
            var end = block.first
            for i in block.first..block.end { if self.wanted_start(p, m, u, s, m.instruction(u, i)) != NONE { end = i + 1 } }
            if end == block.first { continue }
            let entry = self.at_entry[checked b.to_usize()]
            if entry != NONE { self.store.load(entry, &self.now) }
            for i in block.first..end {
                let ins = m.instruction(u, i)
                let unit = self.wanted_start(p, m, u, s, ins)
                if unit != NONE { self.pass(p, m, u, unit, units[checked unit.to_usize()], b, ins, entry != NONE) }
                if entry != NONE && i + 1 < end { self.step(p, m, u, s, b, ins) }
            }
        }
    }

    // Goes back to `now` afterwards.
    fn pass(inout self, p: Program, m: Lists, u: Unit, unit: u32, of: Unit, block: u32, ins: Ins, runs: bool) {
        let first_constant = self.passed.constants.len()
        if ins.op == Op.ParFor { self.pass_constants(m, u, of, ins) }
        let first_fact = self.passed.facts.len()
        if runs {
            let before = self.store.save(self.now)
            self.find_around(p, m, u, of, block, ins)
            for i in 0..self.now.facts.len() {
                let of = self.now.facts[checked i]
                self.pack(u.locals.count, of)
            }
            self.store.load(before, &self.now)
        }
        self.passed.starts.push(Start(before: self.passed.last[checked (unit - self.passed.first).to_usize()], runs: runs, facts: mir_types.range_of(first_fact, self.passed.facts.len()), constants: mir_types.range_of(first_constant, self.passed.constants.len())))
        self.passed.last[checked (unit - self.passed.first).to_usize()] = self.passed.starts.len().wrapping_to_u32()
    }

    fn pack(inout self, first_local: u32, of: state.Known) {
        let first = self.passed.parts.len()
        for i in 0..self.t.parts_of(of.sum).len() {
            let part = self.t.parts_of(of.sum)[checked i]
            let kind = self.t.kind(part.term)
            let at = self.passed.steps.len()
            if kind != terms.PRODUCT {
                var way = self.t.way(part.term)
                while way != 0 {
                    self.passed.steps.insert(checked at, self.t.last(way))
                    way = self.t.without_last(way)
                }
            }
            let second = if kind == terms.PRODUCT { self.t.second(part.term) - first_local } else { 0 }
            self.passed.parts.push(PassedPart(kind: kind, local: self.t.local(part.term) - first_local, second: second, first: at.wrapping_to_u32(), count: (self.passed.steps.len() - at).wrapping_to_u32(), factor: part.factor))
        }
        self.passed.facts.push(PassedFact(first: first.wrapping_to_u32(), count: (self.passed.parts.len() - first).wrapping_to_u32(), max: of.max))
    }

    // The captures of a kernel that are a number or a `bool` which is always the same.
    fn pass_constants(inout self, m: Lists, u: Unit, of: Unit, ins: Ins) {
        for (i, operand) in m.list(u, ins.c + 6).iter().enumerate() {
            let local = i.wrapping_to_u32() + 3
            let param = m.local(of, local)
            if param.flags & (mir_types.IS_INOUT | mir_types.IS_MOVE) != 0 { continue }
            match self.constant_of(m, u, operand, m.ty(of, param.ty)) {
                Some(found) => { self.passed.constants.push(Given(local: local, is_flag: found.0, value: found.1)) }
                None => {}
            }
        }
    }

    // Whether it is a `bool`, and its value.
    fn constant_of(self, m: Lists, u: Unit, operand: u32, ty: u32) -> Option[(bool, i128)] {
        var at = operand
        for _ in 0..u.locals.count + 1 {
            if mir_types.kind_of(at) == mir_types.CONST {
                let of = m.constant(u, mir_types.number_of(at))
                if m.ty(u, of.ty) != ty { return None }
                if of.kind == ConstKind.Bool { return Some((true, of.low.to_i128())) }
                if of.kind == ConstKind.Value && ty == check_types.BOOL { return Some((true, if of.low.wrapping_to_u32() == check_types.TRUE { 1 } else { 0 })) }
                let number = mir_types.number_of(at).to_usize()
                return if self.l.kinds[checked number] == locals.IS_NUMBER { Some((false, self.l.numbers[checked number])) } else { None }
            }
            let local = prove_places.whole(m, u, at)
            if local == NONE || self.l.writes[checked local.to_usize()] != 1 { return None }
            for given in self.l.given { if given.local == local { return if m.ty(u, m.local(u, local).ty) == ty { Some((given.is_flag, given.value)) } else { None } } }
            at = self.l.values[checked local.to_usize()]
            if at == NONE { return None }
        }
        None
    }

    // What holds here about the parameters of a kernel or closure that is started or made. Its locals come behind those of this unit.
    fn find_around(inout self, p: Program, m: Lists, u: Unit, of: Unit, block: u32, ins: Ins) {
        self.now.when.clear()
        self.now.known.clear()
        self.now.open.clear()
        self.now.same.clear()
        self.now.count(self.t)
        // Without these there is more room for what the other one may need.
        let read = self.locals_in(m, u, ins)
        for i in 0..u.locals.count { if self.l.has(i, IS_UNNAMED) && self.l.has(i, IS_REPEATED) && !read.contains(i) { self.now.forget(&self.t, &self.why, Change(how: How.Whole, local: i, way: 0)) } }
        let first = u.locals.count
        if self.t.has_products() { for i in 0..of.locals.count { self.t.push_root(first + i, check_types.is_signed(m.ty(of, m.local(of, i).ty))) } }
        if ins.op == Op.ParFor { self.enter_kernel(p, m, u, of, block, ins) } else { self.enter_closure(p, m, u, block, ins) }
        // A product may come back with the root of a local that is gone.
        for _ in 0..3 {
            var outer = List[u32].new()
            for known in self.now.facts {
                for part in self.t.parts_of(known.sum) {
                    add_outer(self.t.local(part.term), first, &outer)
                    if self.t.kind(part.term) == terms.PRODUCT { add_outer(self.t.second(part.term), first, &outer) }
                }
            }
            for local in outer { self.now.forget(&self.t, &self.why, Change(how: How.Whole, local: local, way: 0)) }
        }
        keep_inner(self.t, &self.now.facts, first)
        if !multiplies(m, of) { drop_products(self.t, &self.now.facts) }
        if self.t.has_products() { self.t.truncate_roots(first) }
    }

    // The locals that an instruction names.
    fn locals_in(inout self, m: Lists, u: Unit, ins: Ins) -> List[u32] {
        var found = List[u32].with_capacity(self.l.places.len())
        prove_places.of(m, u, ins, &self.l.places)
        for number in self.l.places {
            let place = m.place(u, number)
            found.push(place.local)
            var at = place.path
            while at != 0 {
                let of = m.path(u, at)
                if mir_types.is_index(of.step) { found.push(of.number) }
                at = of.before
            }
        }
        found
    }

    // The place that a captured operand is or points to, whose lengths can be followed, or `NONE`.
    fn captured_from(self, p: Program, m: Lists, u: Unit, operand: u32) -> u32 {
        if mir_types.kind_of(operand) == mir_types.CONST { return NONE }
        var number = mir_types.number_of(operand)
        if is_pointer(p, m.ty(u, m.place(u, number).ty)) { number = reference(m, u, m.place(u, number).local) }
        if number == NONE { return NONE }
        let place = m.place(u, number)
        if self.l.ways[checked place.path.to_usize()].whole == NONE || self.l.has(place.local, IS_SHARED) { NONE } else { number }
    }

    fn enter_closure(inout self, p: Program, m: Lists, u: Unit, block: u32, ins: Ins) {
        for (i, operand) in m.list(u, ins.b).iter().enumerate() {
            let to = self.t.step(0, i.wrapping_to_u32())
            var ty = if mir_types.kind_of(operand) == mir_types.CONST { m.ty(u, m.constant(u, mir_types.number_of(operand)).ty) } else { m.ty(u, m.place(u, mir_types.number_of(operand)).ty) }
            let is_pointer = is_pointer(p, ty)
            // The closure can change it.
            if p.kind(ty) == Kind.InoutPlace { continue }
            if is_pointer { ty = share_units.part(p, ty, Step.Deref, NONE, 0).unwrap() }
            let from = self.captured_from(p, m, u, operand)
            if ty == check_types.USIZE {
                var number: Option[Number] = None
                if !is_pointer { number = self.number(m, u, operand) } else if from != NONE {
                    let term = self.place_term(m, u, from)
                    if term != NONE { number = Some(terms.just(term)) }
                }
                match number {
                    Some(of) => {
                        let term = self.t.term(terms.FIELD, u.locals.count + 1, to)
                        let reason = self.why.simple(Why.Assign, block)
                        self.learn_equal(terms.just(term), of, reason)
                    }
                    None => {}
                }
                continue
            }
            if from == NONE { continue }
            let place = m.place(u, from)
            self.copy_lengths(p, u.locals.count + 1, to, place.local, self.l.ways[checked place.path.to_usize()].whole, ty, block)
        }
    }

    // The value of a parameter of the kernel, or `NONE`.
    fn inner_number(inout self, m: Lists, u: Unit, of: Unit, local: u32) -> u32 {
        let ty = m.ty(of, m.local(of, local).ty)
        if !locals.has_range(ty) { return NONE }
        self.t.term(if check_types.is_signed(ty) { terms.SIGNED } else { terms.VALUE }, u.locals.count + local, 0)
    }

    fn enter_kernel(inout self, p: Program, m: Lists, u: Unit, of: Unit, block: u32, ins: Ins) {
        let reason = self.why.simple(Why.Outside, block)
        let (low, high) = (self.inner_number(m, u, of, 1), self.inner_number(m, u, of, 2))
        // It gets a part of the loop, and never an empty one.
        match self.number(m, u, m.number(u, ins.c + 2)) {
            Some(start) => {
                let is_natural = self.t.at_most(terms.plain(0), start, 0)
                let starts_at_zero = self.holds(p, is_natural)
                if low != NONE {
                    let above = self.t.at_most(start, terms.just(low), 0)
                    self.learn(above, reason)
                    if high != NONE {
                        let between = self.t.at_most(terms.just(low), terms.just(high), 0)
                        self.learn(between, reason)
                        // It is a factor only if this is known about it alone.
                        if starts_at_zero {
                            let natural = self.t.bound(high, -1, 0)
                            self.learn(natural, reason)
                        }
                    }
                }
            }
            None => {}
        }
        match self.number(m, u, m.number(u, ins.c + 3)) {
            Some(end) => {
                if high != NONE {
                    let below = self.t.at_most(terms.just(high), end, 0)
                    self.learn(below, reason)
                }
            }
            None => {}
        }
        for (i, operand) in m.list(u, ins.c + 6).iter().enumerate() {
            let local = i.wrapping_to_u32() + 3
            let param = m.local(of, local)
            let ty = m.ty(of, param.ty)
            let is_mut = param.flags & (mir_types.IS_INOUT | mir_types.IS_MOVE) != 0
            // The loop cannot change a length outside of it (including lists in struct fields), but anything else that it writes.
            if is_mut && !locals.has_len(p, ty) && p.kind(ty) != Kind.Declared && p.kind(ty) != Kind.Tuple { continue }
            let x = self.inner_number(m, u, of, local)
            if x != NONE {
                if is_mut { continue }
                match self.number(m, u, operand) {
                    Some(y) => {
                        let reason = self.why.simple(Why.Assign, block)
                        self.learn_equal(terms.just(x), y, reason)
                    }
                    None => {}
                }
                continue
            }
            let from = self.captured_from(p, m, u, operand)
            if from == NONE { continue }
            let place = m.place(u, from)
            self.copy_parts(p, u.locals.count + local, 0, place.local, self.l.ways[checked place.path.to_usize()].whole, ty, block, is_mut)
        }
    }

    // What is checked in front of a call, for the instruction that says so.
    pub fn compared_fact(inout self, m: Lists, u: Unit, ins: Ins) -> Option[Fact] {
        if ins.op == Op.AtMost { return self.sum_at_most(m, u, ins) }
        if !prove_places.is_comparison(ins.op) { return None }
        let (a, b) = (self.number(m, u, ins.b)?, self.number(m, u, ins.c)?)
        match ins.op {
            Op.Less => Some(self.t.at_most(a, b, -1)),
            Op.LessEq => Some(self.t.at_most(a, b, 0)),
            Op.GreaterEq => Some(self.t.at_most(b, a, 0)),
            Op.NotEqual => if b.term == NONE && b.value == 0 { self.not_zero(a) } else { None },
            _ => None,
        }
    }
}

// Without the facts about this field of a closure.
fn drop_field(t: terms.Terms, inout facts: List[Fact], field: u32) {
    facts.retain(fn(of) => !t.parts_of(of.sum).iter().any(fn(part) => t.local(part.term) == 1 && t.starts_with(t.way(part.term), field)))
}

// Only the facts about locals from `first` on.
fn keep_inner(t: terms.Terms, inout facts: List[state.Known], first: u32) {
    facts.retain(fn(of) => t.parts_of(of.sum).iter().all(fn(part) => t.local(part.term) >= first && (t.kind(part.term) != terms.PRODUCT || t.second(part.term) >= first)))
}

// A kernel that does not multiply needs a product only between a bound above and one below.
fn drop_products(t: terms.Terms, inout facts: List[state.Known]) {
    while true {
        var above = List[u32].new()
        for of in facts { for part in t.parts_of(of.sum) { if part.factor > 0 && t.kind(part.term) == terms.PRODUCT { above.push(part.term) } } }
        let count = facts.len()
        facts.retain(fn(of) => !t.parts_of(of.sum).iter().any(fn(part) => part.factor < 0 && t.kind(part.term) == terms.PRODUCT && !above.iter().any(fn(x) => x == part.term)))
        if facts.len() == count { return }
    }
}

fn is_pointer(p: Program, ty: u32) -> bool {
    p.kind(ty) == Kind.LetPlace || p.kind(ty) == Kind.InoutPlace
}

fn add_outer(local: u32, first: u32, inout all: List[u32]) {
    if local >= first { return }
    var at = 0usize
    while at < all.len() && all[at] < local { at += 1 }
    if at == all.len() || all[checked at] != local { all.insert(checked at, local) }
}

// Where the condition of the `Check` at the end of the block is set, or `NONE`.
pub fn condition_of(m: Lists, u: Unit, block: u32) -> u32 {
    let of = m.block(u, block)
    let last = m.instruction(u, of.end - 1)
    if last.op != Op.Check { return NONE }
    let flag = prove_places.whole(m, u, last.a)
    var i = of.end - 1
    while i > of.first {
        i -= 1
        let to = prove_places.result(m.instruction(u, i))
        if to != NONE && m.place(u, to).local == flag { return i }
    }
    NONE
}

// Whether the fact of what the function `requires` is checked right before the call at the end of the block. No other call is in between.
pub fn is_checked_before(m: Lists, u: Unit, function: u32, block: u32, number: u32) -> bool {
    var at = block
    for _ in 0..u.blocks.count {
        let of = m.block(u, at)
        if of.pred_count != 1 { return false }
        let before = m.pred(u, of, 0)
        let last = m.instruction(u, m.block(u, before).end - 1)
        if last.op == Op.Check {
            if last.b != at || m.number(u, last.c) != function { return false }
            if m.number(u, last.c + 1) == number { return true }
        } else if last.op != Op.Goto || before == block { return false }
        at = before
    }
    false
}
