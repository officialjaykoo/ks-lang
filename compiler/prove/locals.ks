// What does not depend on the point in a function: which locals can be followed, which numbers never change, and what an instruction changes.

use base.names
use check.body.check_exprs
use check.decl.heads.Sources
use check.ty.check_types
use check.ty.check_types.Kind
use mir.mir_types
use mir.mir_types.Const
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use mir.share_units
use mir.summaries
use mir.summaries.Summaries
use parse.files
use parse.tree.NONE
use prove.entry.required_body
use prove.prove_places
use prove.promises
use prove.promises.Effect
use prove.promises.Measure
use prove.promises.Promise
use prove.promises.Promises
use prove.state.Change
use prove.state.How
use prove.terms.Terms

// An index may depend on it.
pub comptime let IS_USED: u32 = 1
// A `bool` that decides a branch or an `assert`.
pub comptime let IS_FLAG: u32 = 2
// Something may write it through a pointer at any time, so nothing is known.
pub comptime let IS_SHARED: u32 = 4
// It gets a value in more than one place.
pub comptime let VARIES: u32 = 8
comptime let IS_ASSIGNED: u32 = 512
// The program has no name for it.
pub comptime let IS_UNNAMED: u32 = 16
// Facts can be about it, or about a length in it.
pub comptime let IS_TRACKED: u32 = 32
// A number, `bool` or character.
pub comptime let IS_PLAIN: u32 = 64
// It always has the value in `constants`.
pub comptime let IS_CONSTANT: u32 = 128
// It is a name for a place behind a pointer or in a list, so its fields cannot be followed.
pub comptime let IS_FAR: u32 = 256
// The condition of a `Check`.
pub comptime let IS_CHECK: u32 = 1024
// Another local holds the same expression: see `repeats.ks`.
pub comptime let IS_REPEATED: u32 = 2048

// Of a path. Fields are a way that facts can be about.
@derive(Copy)
pub type Way {
    // The way, if there are only fields, or `NONE`. What a closure took counts as a field of what it gets.
    pub whole: u32,
    // The way up to the first step that is no field, and whether there is one.
    pub start: u32,
    has_stopped: bool,
    pub has_index: bool,
}

// A parameter that is the same number or `bool` wherever its unit is started.
@derive(Copy)
pub type Given {
    pub local: u32,
    pub is_flag: bool,
    pub value: i128,
}

@derive(Copy)
type PathStep {
    step: Step,
    number: u32,
}

pub type Locals {
    marks: List[u32],
    // The type in the pool.
    pub types: List[u32],
    pub constants: List[i128],
    // By number of a path.
    pub ways: List[Way],
    // By number of a constant: whether it is a number, or the length of a text, and that.
    pub numbers: List[i128],
    pub kinds: List[u8],
    // By number of a function.
    pub promises: List[Promise],
    // The number of its body if it `requires` something, or `NONE`.
    pub requires: List[u32],
    // Set before `start`.
    pub given: List[Given],
    // The locals that are another name of a place, and that.
    pub lent: List[(u32, u32)],
    // The pointers that only a `par for` gets, and the place that they point to.
    captured: List[(u32, u32)],
    // What the last instruction changed.
    pub changes: List[Change],
    steps: List[PathStep],
    // For `find_constants`: how often each local is written, and the operand that it gets.
    pub writes: List[u32],
    pub values: List[u32],
    pub places: List[u32],
}

pub comptime let NO_NUMBER: u8 = 0
pub comptime let IS_NUMBER: u8 = 1
pub comptime let IS_TEXT: u8 = 2
// A whole number that facts cannot be about, and not 0.
pub comptime let IS_LARGE: u8 = 3

pub fn is_plain(ty: u32) -> bool {
    check_exprs.is_number(ty) || ty == check_types.BOOL || ty == check_types.CHAR
}

// Whether facts can be about numbers of the type.
pub fn has_range(ty: u32) -> bool {
    check_exprs.is_int(ty) && check_exprs.int_width(ty) <= 64
}

// The smallest and the largest number of a type that has a range.
pub fn range(ty: u32) -> (i128, i128) {
    let bits = check_exprs.int_width(ty).to_i128()
    if check_types.is_signed(ty) { (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1) } else { (0, (1i128 << bits) - 1) }
}

// Whether it is a list or a view. Not an array.
pub fn has_len(p: Program, ty: u32) -> bool {
    p.has(ty, known.HAS_ELEMENTS) && p.kind(ty) != Kind.Array
}

pub fn array_len(p: Program, ty: u32) -> i128 {
    let pool = p.checked_program.heads.pool.item(ty).b
    p.checked_program.heads.pool.int_bits(p.checked_program.heads.pool.item(pool)).wrapping_to_i128()
}

impl Locals {
    pub fn new() -> Locals {
        Locals(marks: List.new(), types: List.new(), constants: List.new(), ways: List.new(), numbers: List.new(), kinds: List.new(), promises: List.new(), requires: List.new(), given: List.new(), lent: List.new(), captured: List.new(), changes: List.new(), steps: List.new(), writes: List.new(), values: List.new(), places: List.new())
    }

    pub fn has(self, local: u32, mark: u32) -> bool {
        self.marks[checked local.to_usize()] & mark != 0
    }

    // Whether it is new.
    pub fn mark(inout self, local: u32, mark: u32) -> bool {
        let before = self.marks[checked local.to_usize()]
        self.marks[checked local.to_usize()] = before | mark
        before & mark != mark
    }

    // Another function.
    pub fn start(inout self, p: Program, s: Sources, m: Lists, u: Unit, all: Promises, inout t: Terms) {
        self.marks.clear()
        self.types.clear()
        self.constants.clear()
        self.ways.clear()
        self.lent.clear()
        self.captured.clear()
        self.promises.clear()
        self.requires.clear()
        for i in 0..u.locals.count {
            let of = m.local(u, i)
            let ty = m.ty(u, of.ty)
            let is_named = u.body != NONE && of.from != NONE && p.nodes_of(u.body, u.inner).locals[checked of.from.to_usize()].name != names.NO_NAME
            self.types.push(ty)
            self.marks.push((if is_plain(ty) { IS_PLAIN } else { 0u32 }) | (if is_named { 0u32 } else { IS_UNNAMED }))
            self.constants.push(0)
        }
        for i in 0..u.paths.count {
            let of = m.path(u, i)
            if of.step == Step.Start {
                self.ways.push(Way(whole: 0, start: 0, has_stopped: false, has_index: false))
                continue
            }
            var way = self.ways[checked of.before.to_usize()]
            if of.step == Step.Field || (of.step == Step.Variant && of.number == 0) {
                if way.whole != NONE { way.whole = t.step(way.whole, of.number) }
                if of.step == Step.Field && !way.has_stopped { way.start = t.step(way.start, of.number) } else if of.step == Step.Variant { way.has_stopped = true }
            } else {
                if of.step != Step.Deref || of.before == 0 { way.whole = NONE }
                way.has_stopped = true
            }
            if mir_types.is_index(of.step) { way.has_index = true }
            self.ways.push(move way)
        }
        for i in 0..u.functions.count {
            let id = m.function(u, i)
            // Not one that is inside of another one.
            let is_item = id & mir_types.INNER == 0 && p.kind(id) == Kind.FnItem
            self.promises.push(if is_item { all.get(p, id) } else { promises.NO_PROMISE })
            self.requires.push(if is_item { required_body(p, id) } else { NONE })
        }
        self.read_constants(p, s, m, u)
        self.find_captured(p, m, u)
        self.find_shared(p, m, u)
        self.find_constants(p, m, u)
    }

    fn read_constants(inout self, p: Program, s: Sources, m: Lists, u: Unit) {
        self.numbers.clear()
        self.kinds.clear()
        for i in 0..u.consts.count {
            let of = m.constant(u, i)
            let (kind, number) = value_of(p, s, u, of, m.ty(u, of.ty))
            self.kinds.push(kind)
            self.numbers.push(number)
        }
    }

    // The pointers to variables that only one `par for` gets.
    fn find_captured(inout self, p: Program, m: Lists, u: Unit) {
        var has_loop = false
        for i in 0..u.ins.count { if m.instruction(u, i).op == Op.ParFor { has_loop = true } }
        if !has_loop { return }
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            if ins.op != Op.Address { continue }
            let to = m.place(u, ins.a)
            if to.path == 0 && p.kind(m.ty(u, to.ty)) == Kind.InoutPlace { self.captured.push((to.local, ins.b)) }
        }
        // Everything that names it, but for the address and the loop.
        self.writes.clear()
        for _ in 0..self.captured.len() { self.writes.push(0) }
        for i in 0..u.ins.count {
            if self.captured.is_empty() { break }
            let ins = m.instruction(u, i)
            prove_places.of(m, u, ins, &self.places)
            for number in self.places {
                let place = m.place(u, number)
                for k in 0..self.captured.len() { if self.captured[k].0 == place.local { self.writes[checked k] += 1 } }
            }
            if ins.op != Op.ParFor { continue }
            for operand in m.list(u, ins.c + 6) {
                if mir_types.kind_of(operand) == mir_types.CONST { continue }
                let place = m.place(u, mir_types.number_of(operand))
                for k in 0..self.captured.len() { if self.captured[k].0 == place.local { self.writes[checked k] -= 1 } }
            }
        }
        var kept = 0usize
        for k in 0..self.captured.len() {
            if self.writes[checked k] != 1 { continue }
            self.captured[checked kept] = self.captured[checked k]
            kept += 1
        }
        self.captured.truncate(kept)
    }

    fn captured_place(self, local: u32) -> u32 {
        for of in self.captured { if of.0 == local { return of.1 } }
        NONE
    }

    fn find_shared(inout self, p: Program, m: Lists, u: Unit) {
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            let result = prove_places.result(ins)
            if result != NONE && !mir_types.is_call(ins.op) {
                let local = m.place(u, result).local
                if !self.mark(local, IS_ASSIGNED) { let _ = self.mark(local, VARIES) }
            }
            if ins.op == Op.Lend {
                let place = m.place(u, ins.b)
                self.lent.push((ins.a, ins.b))
                if self.ways[checked place.path.to_usize()].whole == NONE { let _ = self.mark(ins.a, IS_FAR) }
            }
            if ins.op != Op.Address { continue }
            let (to, place) = (m.place(u, ins.a), m.place(u, ins.b))
            if self.ways[checked place.path.to_usize()].has_index || p.kind(m.ty(u, to.ty)) == Kind.LetPlace { continue }
            if to.path == 0 && self.captured_place(to.local) != NONE { continue }
            let _ = self.mark(place.local, IS_SHARED)
        }
        // A pointer to one name of a place writes the others.
        var goes_on = true
        while goes_on {
            goes_on = false
            for i in 0..self.lent.len() {
                let (local, of) = (self.lent[i].0, m.place(u, self.lent[i].1).local)
                if self.has(local, IS_SHARED) == self.has(of, IS_SHARED) { continue }
                let _ = self.mark(local, IS_SHARED)
                let _ = self.mark(of, IS_SHARED)
                goes_on = true
            }
        }
    }

    fn write(inout self, local: u32) {
        self.writes[checked local.to_usize()] += 1
    }

    fn write_operand(inout self, m: Lists, u: Unit, operand: u32) {
        if operand != NONE && mir_types.kind_of(operand) == mir_types.INOUT { self.write(m.place(u, mir_types.number_of(operand)).local) }
    }

    // How often each local is written, and what an assignment gives it.
    pub fn find_values(inout self, p: Program, m: Lists, u: Unit) {
        self.writes.clear()
        self.values.clear()
        for i in 0..u.locals.count {
            self.writes.push(if i > 0 && i <= u.params { 1 } else { 0 })
            self.values.push(NONE)
        }
        // What a parameter comes with counts, unless the function starts with setting it.
        let first = m.block(u, 0)
        for i in first.first..first.end {
            let ins = m.instruction(u, i)
            if ins.op != Op.Use || mir_types.kind_of(ins.b) != mir_types.CONST || m.place(u, ins.a).path != 0 { break }
            let local = m.place(u, ins.a).local
            if local > 0 && local <= u.params { self.writes[checked local.to_usize()] = 0 }
        }
        for i in 0..u.ins.count {
            let ins = m.instruction(u, i)
            let to = prove_places.result(ins)
            if to != NONE {
                let place = m.place(u, to)
                self.write(place.local)
                if ins.op == Op.Use && place.path == 0 { self.values[checked place.local.to_usize()] = ins.b }
            }
            match ins.op {
                // Only a pointer that a `par for` reads through cannot write.
                Op.Address => { if p.kind(m.ty(u, m.place(u, ins.a).ty)) != Kind.LetPlace { self.write(m.place(u, ins.b).local) } }
                Op.Slice => { if mir_types.kind_of(ins.b) != mir_types.CONST { self.write(m.place(u, mir_types.number_of(ins.b)).local) } }
                Op.Lend => {
                    self.write(ins.a)
                    self.write(m.place(u, ins.b).local)
                }
                Op.Store => self.write(m.place(u, ins.a).local),
                Op.Inside => self.write_operand(m, u, ins.b),
                Op.Spawn => self.write_operand(m, u, ins.b),
                Op.Call => { for operand in m.list(u, prove_places.arguments(ins)) { self.write_operand(m, u, operand) } }
                Op.CallBuiltin => { for operand in m.list(u, prove_places.arguments(ins)) { self.write_operand(m, u, operand) } }
                Op.CallBoxed => { for operand in m.list(u, prove_places.arguments(ins)) { self.write_operand(m, u, operand) } }
                _ => {}
            }
        }
    }

    // Those that get a value only once, and that is a constant or another one of these.
    fn find_constants(inout self, p: Program, m: Lists, u: Unit) {
        self.find_values(p, m, u)
        for i in 0..u.locals.count {
            var at = i
            // No chain of copies is longer than this.
            for _ in 0..u.locals.count {
                let value = self.values[checked at.to_usize()]
                if self.writes[checked at.to_usize()] != 1 { break }
                for k in 0..self.given.len() {
                    let of = self.given[k]
                    if of.local != at || of.is_flag { continue }
                    self.constants[checked i.to_usize()] = of.value
                    let _ = self.mark(i, IS_CONSTANT)
                }
                if value == NONE { break }
                if mir_types.kind_of(value) != mir_types.CONST {
                    at = prove_places.whole(m, u, value)
                    if at == NONE { break }
                    continue
                }
                let number = mir_types.number_of(value).to_usize()
                if self.kinds[checked number] != IS_NUMBER { break }
                self.constants[checked i.to_usize()] = self.numbers[checked number]
                let _ = self.mark(i, IS_CONSTANT)
                break
            }
        }
    }

    // What an instruction changes, in `changes`.
    pub fn find_changes(inout self, p: Program, m: Lists, u: Unit, s: Summaries, ins: Ins, inout t: Terms) {
        self.changes.clear()
        match ins.op {
            Op.Store => {
                let place = m.place(u, ins.a)
                // An element, whose type is that of a lane.
                return self.write_element(m, u, &t, place.local, place.path, true)
            }
            Op.Lend => return self.changes.push(Change(how: How.Whole, local: ins.a, way: 0)),
            // A list is empty after this.
            Op.Drop => return self.write_place(m, u, &t, ins.a),
            Op.DropIf => return self.write_place(m, u, &t, ins.a),
            Op.Call => self.call(p, m, u, s, ins, &t),
            Op.CallBuiltin => self.call(p, m, u, s, ins, &t),
            Op.CallBoxed => self.call(p, m, u, s, ins, &t),
            Op.Inside => { if mir_types.kind_of(ins.b) == mir_types.INOUT { self.write_place(m, u, &t, mir_types.number_of(ins.b)) } }
            Op.Spawn => { if ins.b != NONE && mir_types.kind_of(ins.b) == mir_types.INOUT { self.write_place(m, u, &t, mir_types.number_of(ins.b)) } }
            // A kernel may write what it gets.
            Op.ParFor => {
                for operand in m.list(u, ins.c + 6) {
                    if mir_types.kind_of(operand) == mir_types.CONST { continue }
                    let of = self.captured_place(m.place(u, mir_types.number_of(operand)).local)
                    let place = if of == NONE { mir_types.number_of(operand) } else { of }
                    let ty = m.ty(u, m.place(u, place).ty)
                    // The loop cannot change the length of what it gets, including lists in struct fields.
                    if has_len(p, ty) || p.kind(ty) == Kind.Declared || p.kind(ty) == Kind.Tuple { self.write_inside(p, m, u, &t, place) } else if !is_plain(ty) { self.write_place(m, u, &t, place) }
                }
            }
            _ => {}
        }
        let to = prove_places.result(ins)
        if to != NONE { self.write_place(m, u, &t, to) }
    }

    fn call(inout self, p: Program, m: Lists, u: Unit, s: Summaries, ins: Ins, inout t: Terms) {
        let promise = if ins.op == Op.Call { self.promises[checked ins.b.to_usize()] } else { promises.NO_PROMISE }
        // A view changes neither the list nor its length.
        if promise.measure != Measure.No || promise.effect == Effect.View { return }
        if ins.op == Op.CallBuiltin && (ins.b == names.SLICE_LEN || ins.b == names.SLICE_MUT_LEN) { return }
        let unit = if ins.op == Op.Call { s.unit_of(m.function(u, ins.b)) } else { NONE }
        for (i, operand) in m.list(u, prove_places.arguments(ins)).iter().enumerate() {
            if mir_types.kind_of(operand) != mir_types.INOUT { continue }
            let place = mir_types.number_of(operand)
            let is_kept = (i == 0 && (promise.effect == Effect.Keep || promise.effect == Effect.Split || promise.bound != promises.Bound.None)) || (unit != NONE && !s.does(unit, i.wrapping_to_u32(), summaries.CHANGES_LENGTH))
            if is_kept { self.write_inside(p, m, u, &t, place) } else { self.write_place(m, u, &t, place) }
        }
    }

    fn write_place(inout self, m: Lists, u: Unit, inout t: Terms, number: u32) {
        let place = m.place(u, number)
        let way = self.ways[checked place.path.to_usize()]
        if self.lent.is_empty() {
            // An element is not part of the list, so no length of the list or around it changes.
            if !way.has_index { self.changes.push(changed(place.local, place.path == 0, way.start)) }
            return
        }
        self.steps.clear()
        self.push_steps(m, u, place.path)
        self.write_steps(m, u, &t, place.local, 0, is_plain(m.ty(u, place.ty)), 0)
    }

    // An element of the list at this place.
    fn write_element(inout self, m: Lists, u: Unit, inout t: Terms, local: u32, path: u32, is_number: bool) {
        if self.lent.is_empty() { return }
        self.steps.clear()
        self.push_steps(m, u, path)
        self.steps.push(PathStep(step: Step.Index, number: 0))
        self.write_steps(m, u, &t, local, 0, is_number, 0)
    }

    fn push_steps(inout self, m: Lists, u: Unit, path: u32) {
        let of = m.path(u, path)
        if of.step == Step.Start { return }
        self.push_steps(m, u, of.before)
        self.steps.push(PathStep(step: of.step, number: of.number))
    }

    // The steps from `first` on go to what is written.
    fn write_steps(inout self, m: Lists, u: Unit, inout t: Terms, local: u32, first: usize, is_number: bool, depth: u32) {
        let end = self.steps.len()
        var has_index = false
        // The fields that they start with.
        var (way, is_field) = (0u32, true)
        for i in first..end {
            let of = self.steps[i]
            if mir_types.is_index(of.step) { has_index = true }
            if of.step != Step.Field { is_field = false }
            if is_field { way = t.step(way, of.number) }
        }
        if !has_index { self.changes.push(changed(local, first == end, way)) }
        for i in 0..self.lent.len() {
            let (name, number) = self.lent[checked i]
            let of = m.place(u, number)
            if of.local == local && name != local {
                if self.has(name, IS_PLAIN) || !is_number {
                    self.changes.push(changed(name, true, 0))
                } else {
                    self.push_steps(m, u, of.path)
                    if self.may_overlap(first, end) { self.changes.push(Change(how: How.Numbers, local: name, way: 0)) }
                    self.steps.truncate(end)
                }
            }
            if name != local || has_index || self.ways[checked of.path.to_usize()].has_index { continue }
            if depth > 4 {
                self.changes.push(changed(of.local, true, 0))
                continue
            }
            // The steps to the place, and then these.
            self.push_steps(m, u, of.path)
            for k in first..end {
                let step = self.steps[checked k]
                self.steps.push(move step)
            }
            self.write_steps(m, u, &t, of.local, end, is_number, depth + 1)
            self.steps.truncate(end)
        }
    }

    // False if the steps from `first` to `end` and those behind `end` lead to different parts of something.
    fn may_overlap(self, first: usize, end: usize) -> bool {
        let (a, b) = (self.steps[checked first..end], self.steps[checked end..])
        for (x, y) in a.iter().zip(b.iter()) {
            if mir_types.is_index(x.step) && mir_types.is_index(y.step) { continue }
            if x.step == y.step && x.number == y.number { continue }
            return x.step != Step.Field || y.step != Step.Field
        }
        true
    }

    // Something in the place got a new value, but no length did.
    fn write_inside(inout self, p: Program, m: Lists, u: Unit, inout t: Terms, number: u32) {
        let place = m.place(u, number)
        let ty = m.ty(u, place.ty)
        if p.has(ty, known.HAS_ELEMENTS) { return self.write_element(m, u, &t, place.local, place.path, false) }
        if is_plain(ty) || self.ways[checked place.path.to_usize()].has_index { return self.write_place(m, u, &t, number) }
        self.write_numbers(m, u, place.local, 0)
    }

    // Any number in the local got a new value.
    fn write_numbers(inout self, m: Lists, u: Unit, local: u32, depth: usize) {
        self.changes.push(Change(how: How.Numbers, local: local, way: 0))
        for i in 0..self.lent.len() {
            let (name, number) = self.lent[checked i]
            let of = m.place(u, number).local
            if of == local && name != local { self.changes.push(Change(how: if self.has(name, IS_PLAIN) { How.Whole } else { How.Numbers }, local: name, way: 0)) }
            if name == local && depth <= self.lent.len() { self.write_numbers(m, u, of, depth + 1) }
        }
    }
}

// Whether the path, which starts at a value of the type, goes through a raw pointer.
// The type behind a path that starts at a value of type `ty`.
pub fn type_behind(p: Program, m: Lists, u: Unit, path: u32, ty: u32) -> u32 {
    let of = m.path(u, path)
    if of.step == Step.Start { return ty }
    let before = type_behind(p, m, u, of.before, ty)
    if of.step == Step.Variant { return before }
    let from = m.path(u, of.before)
    share_units.part(p, before, of.step, if from.step == Step.Variant { from.number } else { NONE }, of.number).unwrap()
}

// Whether a constant is a number, or a text with a length, and that.
fn value_of(p: Program, s: Sources, u: Unit, of: Const, ty: u32) -> (u8, i128) {
    if of.kind == ConstKind.Text {
        let at = p.checked_program.heads.spot(s, p.checked_program.bodies.bodies[checked u.body.to_usize()].row)
        let token = p.nodes_of(u.body, u.inner).node(of.low.wrapping_to_u32()).last
        return (IS_TEXT, files.text_at(s.file(at.which), at.part, token).as_bytes().len().to_i128())
    }
    if of.kind == ConstKind.Value { return pool_value(p, of.low.wrapping_to_u32()) }
    if of.kind != ConstKind.Int { return (NO_NUMBER, 0) }
    in_range(ty, (of.high.to_u128() << 64 | of.low.to_u128()).wrapping_to_i128())
}

fn in_range(ty: u32, value: i128) -> (u8, i128) {
    if !has_range(ty) { return (if value != 0 { IS_LARGE } else { NO_NUMBER }, 0) }
    let (low, high) = range(ty)
    if low <= value && value <= high { (IS_NUMBER, value) } else { (NO_NUMBER, 0) }
}

// The same for a value that was found out while the program was checked.
pub fn pool_value(p: Program, id: u32) -> (u8, i128) {
    let item = p.checked_program.heads.pool.item(id)
    if item.kind == Kind.StrValue { return (IS_TEXT, item.a.to_i128()) }
    if item.kind != Kind.SmallInt && item.kind != Kind.BigInt { return (NO_NUMBER, 0) }
    in_range(item.a, p.checked_program.heads.pool.int_bits(item).wrapping_to_i128())
}

fn changed(local: u32, is_whole: bool, way: u32) -> Change {
    if is_whole { Change(how: How.Whole, local: local, way: 0) } else { Change(how: How.Field, local: local, way: way) }
}
