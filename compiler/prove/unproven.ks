// What nothing proves, as errors with the names of the program: E0046, or E0048 for a division.
//
//     prover.keeps_states = true
//     prover.prove_unit(…)
//     words.find(&prover, p, s, all, m, u, i, &found) // before the prover looks at another unit
//     …
//     let reports = unproven.reports(found)
//
// An access with `checked` is checked when the program runs, and std keeps its checks. All others have to be proven. The state in which a goal
// failed says what is known there. A program without errors pays nothing for this.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids.NO_ROW
use base.ids.RowId
use base.names.Names
use check.decl.decls
use check.decl.decls.IN_STD
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Sources
use check.body.hir.Body
use check.ty.check_types
use check.ty.check_types.Kind
use base.names
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower_program.InnerKind
use mir.lower_program.Program
use mir.share_units
use parse.files.File
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use prove.arithmetic
use prove.entry.condition_of
use prove.locals
use prove.nests.block_of
use prove.prove_places
use prove.promises.Effect
use prove.promises.Measure
use prove.promises.Promise
use prove.prover.Goal
use prove.prover.GoalKind
use prove.prover.Prover
use prove.state.Change
use prove.state.How
use prove.state.MAX_FACTS
use prove.terms
use prove.terms.Fact
use prove.used

// An expression that is longer than this many steps is cut off.
comptime let MAX_DEPTH: u32 = 6
// How many facts a message shows, and how many numbers one of them may be about.
comptime let MAX_SHOWN: usize = 4
comptime let MAX_SHOWN_TERMS: usize = 3
// A value that the program gives no name.
comptime let NO_NAME: Str = "(..)"
comptime let LIMIT: Str = "the prover gave up: this function takes too much work"
// What changes at any time has no facts.
comptime let NUMBER_CHANGES: Str = "the number may change through a pointer"
// In `Words.defs`: something writes the local more than once.
comptime let MANY: u32 = 0xFFFF_FFFE

// In the order in which they are looked for.
@derive(Copy, Eq, Show)
pub enum What { Call, Requires, Index, Slice, Simd, Divide }

pub type Missing {
    pub what: What,
    // Where it is: the function of the program, and the unit.
    pub row: RowId,
    pub unit: u32,
    // Without std. A file of that has `IN_STD` in front.
    pub module: usize,
    pub span: Span,
    // What no facts prove.
    pub missing: String,
    // Why the prover cannot even look for it, or that it stopped. If it is empty, a fact is missing.
    pub note: String,
    // What is known there about the numbers in `missing`.
    pub known: List[String],
    // A way to write it that can be proven, where the usual one cannot. Or empty.
    pub rewrite: String,
    // The program says `checked` there.
    pub is_meant: bool,
}

// Writes values as the program does.
pub type Words {
    // The instruction that gives each local its only value, `NONE` if there is none, or `MANY`.
    defs: List[u32],
    // Of a closure, the local around it that is its first capture.
    captures: u32,
    // What std says about each function that the unit names.
    promises: List[Promise],
}

fn side(text: String, adds: bool) -> String {
    let is_sum = adds && !text.contains(" - ") && !text.contains(" / ") && !text.contains(" % ")
    if text.contains(" ") && !is_sum { f"({text})".to_string() } else { text.clone() }
}

fn symbol(op: Op) -> Str {
    match op {
        Op.Add => "+",
        Op.Sub => "-",
        Op.Mul => "*",
        Op.Div => "/",
        Op.Rem => "%",
        Op.BitAnd => "&",
        Op.BitOr => "|",
        Op.BitXor => "^",
        Op.Shl => "<<",
        Op.Shr => ">>",
        Op.EqualTo => "==",
        Op.NotEqual => "!=",
        Op.Less => "<",
        Op.LessEq => "<=",
        Op.Greater => ">",
        _ => ">=",
    }
}

// The name in the program, or nothing. Those with `__` are the compiler's own.
fn name_of(p: Program, all: Names, m: Lists, u: Unit, id: u32) -> Str {
    let from = m.local(u, id).from
    if from == NONE { return "" }
    let name = p.nodes_of(u.body, u.inner).locals[checked from.to_usize()].name
    if name == names.NO_NAME || all.name(name).starts_with("__") { "" } else { all.name(name) }
}

// The operand for a whole local. None of the instructions has one of the kind.
fn whole(local: u32) -> u32 {
    mir_types.INOUT | local
}

fn local_in(m: Lists, u: Unit, operand: u32) -> u32 {
    if mir_types.kind_of(operand) == mir_types.INOUT { mir_types.number_of(operand) } else { prove_places.whole(m, u, operand) }
}

fn type_in(m: Lists, u: Unit, operand: u32) -> u32 {
    let at = mir_types.number_of(operand)
    if mir_types.kind_of(operand) == mir_types.INOUT { return m.ty(u, m.local(u, at).ty) }
    m.ty(u, if mir_types.kind_of(operand) == mir_types.CONST { m.constant(u, at).ty } else { m.place(u, at).ty })
}

fn number_in(p: Program, m: Lists, u: Unit, operand: u32) -> Option[i128] {
    if mir_types.kind_of(operand) != mir_types.CONST { return None }
    let of = m.constant(u, mir_types.number_of(operand))
    let bits = if of.kind == ConstKind.Int { of.high.to_u128() << 64 | of.low.to_u128() } else {
        if of.kind != ConstKind.Value { return None }
        let item = p.checked_program.heads.pool.item(of.low.wrapping_to_u32())
        if item.kind != Kind.SmallInt && item.kind != Kind.BigInt { return None }
        p.checked_program.heads.pool.int_bits(item)
    }
    Some(bits.wrapping_to_i128())
}

fn is_std(p: Program, ty: u32, name: u32) -> bool {
    let item = p.checked_program.heads.pool.item(ty)
    item.kind == Kind.Declared && item.row() == p.checked_program.heads.decls.std_item(name)
}

// How the length of a value of the type is written.
fn len_name(p: Program, ty: u32) -> Str {
    if ty == check_types.STR || is_std(p, ty, names.STRING) { "byte_len()" } else { "len()" }
}

// The name of a field of a `type`.
fn field_name(p: Program, s: Sources, all: Names, row: RowId, number: u32) -> Str {
    let at = p.checked_program.heads.spot(s, row)
    let first = s.file(at.which).tree.inside(at.part, at.decl).0
    all.name(s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, first + number)).a)
}

// The steps of a path from the start on.
fn steps_of(m: Lists, u: Unit, path: u32) -> List[(Step, u32)] {
    var steps = List[(Step, u32)].new()
    var at = path
    while m.path(u, at).step != Step.Start {
        steps.push((m.path(u, at).step, m.path(u, at).number))
        at = m.path(u, at).before
    }
    steps.reverse()
    steps
}

fn fields_of(prover: Prover, way: u32) -> List[(Step, u32)] {
    var steps = List[(Step, u32)].new()
    var at = way
    while at != 0 {
        steps.push((Step.Field, prover.t.last(at)))
        at = prover.t.without_last(at)
    }
    steps.reverse()
    steps
}

// The value that a pointer points at has the fields.
fn behind(p: Program, ty: u32) -> u32 {
    if check_types.is_place(p.kind(ty)) { p.checked_program.heads.pool.item(ty).a } else { ty }
}

// The type behind the steps.
fn type_after(p: Program, m: Lists, u: Unit, local: u32, steps: Slice[(Step, u32)]) -> u32 {
    var (ty, variant) = (m.ty(u, m.local(u, local).ty), NONE)
    for (step, number) in steps.iter() {
        if step == Step.Field { ty = behind(p, ty) }
        if step != Step.Variant { ty = share_units.part(p, ty, step, variant, number).unwrap_or(check_types.ERROR) }
        variant = if step == Step.Variant { number } else { NONE }
        if ty == check_types.ERROR { return ty }
    }
    ty
}

// The sum of the terms is at most `max`, without a minus.
fn sum_at_most(all: List[(String, i64)], max: i128) -> String {
    if max < 0 { f"{sum(all, 1, -max - 1)} < {sum(all, -1, 0)}".to_string() } else { f"{sum(all, 1, 0)} <= {sum(all, -1, max)}".to_string() }
}

fn sum(all: List[(String, i64)], sign: i64, number: i128) -> String {
    var text = String.new()
    for i in 0..all.len() {
        let factor = all[i].1 * sign
        if factor <= 0 { continue }
        if !text.is_empty() { text.push_str(" + ") }
        if factor != 1 { text.write_format(f"{factor} * ") }
        text.push_str(all[i].0.as_str())
    }
    if number > 0 || text.is_empty() {
        if !text.is_empty() { text.push_str(" + ") }
        text.write_format(f"{number}")
    }
    text
}

// `a <= b` where both sides are the same sum, whatever the order in it.
fn is_trivial(text: Str) -> bool {
    match text.split_once(" <= ") {
        Some(sides) => {
            var large = parts_of(sides.1)
            for part in parts_of(sides.0).into_iter() {
                var at = 0usize
                while at < large.len() && large[at] != part { at += 1 }
                if at == large.len() { return false }
                let _ = large.swap_remove(checked at)
            }
            true
        }
        None => false,
    }
}

// The parts of a sum, each with its factors in order.
fn parts_of(side: Str) -> List[String] {
    let plain = side.replaced("(", "").replaced(")", "")
    var parts = List[String].new()
    for part in plain.as_str().split(" + ") {
        var factors = List[String].new()
        for factor in part.split(" * ") { factors.push(factor.to_string()) }
        factors.sort()
        var text = String.new()
        for factor in factors {
            text.push_str(factor.as_str())
            text.push_str(" * ")
        }
        parts.push(move text)
    }
    parts
}

// The conditions of what a function requires, as they are written, each with how many facts it is.
fn conditions(file: File, part: Part, id: u32, all: Names, inout found: List[(String, u32)]) {
    let node = file.tree.node(part, id)
    if node.kind == NodeKind.And {
        conditions(file, part, node.a, all, &found)
        return conditions(file, part, node.b, all, &found)
    }
    found.push((file.text(part, node.first, node.last, all).to_string(), if node.kind == NodeKind.EqualTo { 2u32 } else { 1u32 }))
}

// The condition that a fact with this number is of.
pub fn condition(file: File, part: Part, id: u32, all: Names, fact: u32) -> String {
    var written = List[(String, u32)].new()
    conditions(file, part, id, all, &written)
    var left = fact
    for of in written {
        if left < of.1 { return of.0.clone() }
        left -= of.1
    }
    String.new()
}

impl Words {
    pub fn new() -> Words {
        Words(defs: List.new(), captures: NONE, promises: List.new())
    }

    fn start(inout self, prover: Prover, p: Program, m: Lists, u: Unit) {
        self.promises.clear()
        self.promises.extend_from_slice(prover.l.promises[..])
        self.defs.clear()
        for _ in 0..u.locals.count { self.defs.push(NONE) }
        for i in 0..u.ins.count {
            let to = prove_places.result(m.instruction(u, i))
            if to == NONE { continue }
            let place = m.place(u, to)
            let at = place.local.to_usize()
            self.defs[checked at] = if self.defs[checked at] == NONE && place.path == 0 { i } else { MANY }
        }
        self.captures = NONE
        if u.inner != NONE && p.inner(u.inner).kind == InnerKind.Closure {
            self.captures = p.nodes_of(u.body, u.inner).number(p.nodes_of(u.body, u.inner).node(p.inner(u.inner).node).b)
        }
    }

    // The instruction that a local gets its only value from.
    fn def(self, m: Lists, u: Unit, local: u32) -> Option[Ins] {
        let at = self.defs[checked local.to_usize()]
        if at < MANY { Some(m.instruction(u, at)) } else { None }
    }

    fn local(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, id: u32, depth: u32) -> String {
        let name = name_of(p, all, m, u, id)
        if !name.is_empty() { return name.to_string() }
        let at = self.defs[checked id.to_usize()]
        if depth > MAX_DEPTH || at >= MANY { return NO_NAME.to_string() }
        let ins = m.instruction(u, at)
        if ins.op == Op.Use || prove_places.is_cast(ins.op) { return self.operand(p, s, all, m, u, ins.b, depth + 1) }
        if prove_places.is_binary(ins.op) {
            let (a, b) = (side(self.operand(p, s, all, m, u, ins.b, depth + 1), ins.op == Op.Add), side(self.operand(p, s, all, m, u, ins.c, depth + 1), ins.op == Op.Add))
            return f"{a} {symbol(ins.op)} {b}".to_string()
        }
        match ins.op {
            Op.Len => f"{self.place(p, s, all, m, u, ins.b, depth + 1)}.len()".to_string(),
            Op.Address => self.place(p, s, all, m, u, ins.b, depth + 1),
            Op.Slice => {
                let base = self.operand(p, s, all, m, u, ins.b, depth + 1)
                let (first, last) = (m.number(u, ins.c), m.number(u, ins.c + 1))
                // A view of a list has the length of the list.
                if first == NONE && last == NONE && mir_types.kind_of(ins.b) != mir_types.CONST && p.kind(m.ty(u, m.place(u, mir_types.number_of(ins.b)).ty)) == Kind.Declared { return base }
                let from = if first == NONE { String.new() } else { self.operand(p, s, all, m, u, first, depth + 1) }
                let to = if last == NONE { String.new() } else { self.operand(p, s, all, m, u, last, depth + 1) }
                f"{base}[{from}..{to}]".to_string()
            }
            Op.Call => self.call(p, s, all, m, u, ins, depth),
            _ => NO_NAME.to_string(),
        }
    }

    fn call(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, ins: Ins, depth: u32) -> String {
        let callee = m.function(u, ins.b)
        if callee & mir_types.INNER != 0 || p.kind(callee) != Kind.FnItem { return NO_NAME.to_string() }
        let item = p.checked_program.heads.pool.item(callee)
        let row = p.checked_program.heads.decls.rows[checked item.row()]
        let given = m.list(u, ins.c + 1)
        if row.owner != NO_ROW && !given.is_empty() {
            let promise = self.promises[checked ins.b.to_usize()]
            let on = self.operand(p, s, all, m, u, given[checked 0], depth + 1)
            if promise.measure != Measure.No && !promise.is_empty { return f"{on}.{len_name(p, type_in(m, u, given[checked 0]))}".to_string() }
            // The bytes of a text have other methods.
            if promise.effect == Effect.View { return if all.name(row.name) == "as_bytes" { f"{on}.as_bytes()".to_string() } else { on } }
        }
        let name = all.name(row.name)
        if row.owner != NO_ROW || !p.checked_program.heads.pool.list(item).is_empty() || name.contains("__") { NO_NAME.to_string() } else { f"{name}(..)".to_string() }
    }

    fn operand(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, operand: u32, depth: u32) -> String {
        if mir_types.kind_of(operand) == mir_types.INOUT && depth == 0 { return self.local(p, s, all, m, u, mir_types.number_of(operand), depth) }
        if mir_types.kind_of(operand) != mir_types.CONST { return self.place(p, s, all, m, u, mir_types.number_of(operand), depth) }
        match number_in(p, m, u, operand) {
            Some(value) => if check_types.is_signed(type_in(m, u, operand)) { f"{value}".to_string() } else { f"{value.wrapping_to_u128()}".to_string() },
            None => NO_NAME.to_string(),
        }
    }

    fn place(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, number: u32, depth: u32) -> String {
        let of = m.place(u, number)
        self.walk(p, s, all, m, u, of.local, steps_of(m, u, of.path)[..], depth)
    }

    fn walk(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, local: u32, steps: Slice[(Step, u32)], depth: u32) -> String {
        let takes = self.captures != NONE && local == 1 && !steps.is_empty()
        var text = if takes { String.new() } else { self.local(p, s, all, m, u, local, depth) }
        if text.contains(" ") && !steps.is_empty() { text = f"({text})".to_string() }
        for i in 0..steps.len() {
            let (step, number) = steps[i]
            if step == Step.Field {
                let ty = behind(p, type_after(p, m, u, local, steps[..i]))
                if i == 0 && takes { text.push_str(all.name(p.nodes_of(u.body, u.inner).locals[checked (self.captures + number).to_usize()].name)) } else if p.kind(ty) != Kind.Declared || (i > 0 && steps[checked i - 1].0 == Step.Variant) {
                    text.write_format(f".{number}")
                } else if is_std(p, ty, names.BYTES) || is_std(p, ty, names.STRING) || is_std(p, ty, names.TABLE) {
                    // Std keeps these to itself.
                    continue
                } else {
                    text.write_format(f".{field_name(p, s, all, p.checked_program.heads.pool.item(ty).row(), number)}")
                    if is_std(p, ty, names.DEQUE) { text.push_str("()") }
                }
            } else if mir_types.is_index(step) { text.write_format(f"[{self.local(p, s, all, m, u, number, depth + 1)}]") }
        }
        text
    }

    // The length of what is behind the fields, which for a `String` is the list in it.
    fn length(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, local: u32, steps: Slice[(Step, u32)]) -> String {
        let is_text = !steps.is_empty() && is_std(p, behind(p, type_after(p, m, u, local, steps[..steps.len() - 1])), names.STRING)
        let name = if is_text { "byte_len()" } else { len_name(p, behind(p, type_after(p, m, u, local, steps))) }
        f"{self.walk(p, s, all, m, u, local, steps, 0)}.{name}".to_string()
    }

    // The length of a value, which an array has in its type.
    fn length_of(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, local: u32, path: u32) -> String {
        let steps = steps_of(m, u, path)
        let ty = type_after(p, m, u, local, steps[..])
        if p.kind(ty) == Kind.Array { f"{locals.array_len(p, ty)}".to_string() } else { f"{self.walk(p, s, all, m, u, local, steps[..], 0)}.{len_name(p, ty)}".to_string() }
    }

    fn base_length(self, prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, operand: u32) -> String {
        let at = mir_types.number_of(operand)
        if mir_types.kind_of(operand) != mir_types.CONST { return self.length_of(p, s, all, m, u, m.place(u, at).local, m.place(u, at).path) }
        if prover.l.kinds[checked at.to_usize()] == locals.IS_TEXT { f"{prover.l.numbers[checked at.to_usize()]}".to_string() } else { f"{NO_NAME}.len()".to_string() }
    }

    // `None` if it is about something that has no name in the program.
    fn fact(self, prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, of: Fact) -> Option[String] {
        let parts = prover.t.parts_of(of.sum)
        if parts.len() == 1 && parts[checked 0].factor == 1 && prover.t.kind(parts[checked 0].term) == terms.IS_ZERO {
            let name = self.local(p, s, all, m, u, prover.t.local(parts[checked 0].term), 0)
            return if of.max == 0 && !name.contains(NO_NAME) { Some(f"{name} != 0".to_string()) } else { None }
        }
        var found = List[(String, i64)].new()
        for part in parts {
            let (kind, local) = (prover.t.kind(part.term), prover.t.local(part.term))
            if kind == terms.IS_ZERO { return None }
            let text = if kind == terms.PRODUCT {
                f"{self.local(p, s, all, m, u, local, 0)} * {self.local(p, s, all, m, u, prover.t.second(part.term), 0)}".to_string()
            } else if kind == terms.LEN {
                self.length(p, s, all, m, u, local, fields_of(prover, prover.t.way(part.term))[..])
            } else if kind == terms.FIELD {
                self.walk(p, s, all, m, u, local, fields_of(prover, prover.t.way(part.term))[..], 0)
            } else {
                self.local(p, s, all, m, u, local, 0)
            }
            if text.is_empty() || text.contains(NO_NAME) { return None }
            found.push((text, part.factor))
        }
        Some(sum_at_most(found, of.max))
    }

    // What the state says that could help to prove the goals: how large their numbers may be, and how small the ones that they are compared
    // with.
    fn known(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, goals: List[Option[Fact]]) -> List[String] {
        var wanted = List[terms.Part].new()
        for goal in goals {
            match goal {
                Some(of) => wanted.extend_from_slice(prover.t.parts_of(of.sum)),
                None => {}
            }
        }
        // What a value without a name says about two others, such as the result of a call that a variable gets, is told about these.
        var unnamed = List[u32].new()
        for of in prover.now.facts {
            for part in prover.t.parts_of(of.sum) {
                let local = prover.t.local(part.term)
                if wanted.iter().any(fn(b) => prover.t.local(b.term) == local) || unnamed.contains(local) { continue }
                if self.local(p, s, all, m, u, local, 0).contains(NO_NAME) { unnamed.push(local) }
            }
        }
        for local in unnamed { prover.now.forget(&prover.t, &prover.why, Change(how: How.Whole, local: local, way: 0)) }
        // Those that connect two of the numbers, then the short ones.
        var facts = List[(usize, usize, Fact)].new()
        for of in prover.now.facts {
            let parts = prover.t.parts_of(of.sum)
            if !parts.iter().any(fn(a) => wanted.iter().any(fn(b) => a.term == b.term && (a.factor > 0) == (b.factor > 0))) { continue }
            var others = 0usize
            for part in parts { if !wanted.iter().any(fn(b) => b.term == part.term) { others += 1 } }
            facts.push((others, 1000 - parts.len(), Fact(sum: of.sum, max: of.max)))
        }
        facts.sort_by_key(fn(of) => (of.0, of.1))
        var found = List[String].new()
        for (_, _, of) in facts.into_iter() {
            if found.len() == MAX_SHOWN { break }
            let parts = prover.t.parts_of(of.sum)
            // A bound as large as this only says that adding a little to the number does not wrap.
            if parts.len() > MAX_SHOWN_TERMS || (parts.len() == 1 && parts[checked 0].factor > 0 && of.max > 9223372036854775807) { continue }
            match self.fact(prover, p, s, all, m, u, of) {
                Some(text) => { if !is_trivial(text.as_str()) && !found.contains(text) { found.push(move text) } }
                None => {}
            }
        }
        found
    }

    // The sum, difference or product that an operand stands for.
    fn arithmetic(self, m: Lists, u: Unit, operand: u32) -> Option[Ins] {
        var local = local_in(m, u, operand)
        for _ in 0..MAX_DEPTH {
            if local == NONE { return None }
            let ins = self.def(m, u, local)?
            if prove_places.is_binary(ins.op) { return Some(ins) }
            if ins.op != Op.Use { return None }
            local = local_in(m, u, ins.b)
        }
        None
    }

    // The local that an operand is a copy of, or `NONE`.
    fn source(self, m: Lists, u: Unit, operand: u32) -> u32 {
        var local = local_in(m, u, operand)
        while local != NONE && m.local(u, local).from == NONE {
            match self.def(m, u, local) {
                Some(ins) => {
                    if ins.op != Op.Use { return local }
                    local = local_in(m, u, ins.b)
                }
                None => return local,
            }
        }
        local
    }

    // What to write instead, if one of the numbers is computed in a way that may wrap, which is why the usual condition does not prove it.
    fn rewrite(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, numbers: List[u32]) -> String {
        var look = numbers.clone()
        for _ in 0..MAX_DEPTH {
            var parts = List[u32].new()
            for operand in look {
                match self.arithmetic(m, u, operand) {
                    Some(ins) => {
                        if ins.op == Op.Add {
                            parts.push(ins.b)
                            parts.push(ins.c)
                            continue
                        }
                        let (a, b) = (self.operand(p, s, all, m, u, ins.b, 0), self.operand(p, s, all, m, u, ins.c, 0))
                        if a.contains(NO_NAME) || b.contains(NO_NAME) { continue }
                        if ins.op == Op.Mul { return f"`{a} * {b}` may wrap: `{a} < rows` with `rows <= len / {b}` proves the row `{a} * {b}..{a} * {b} + {b}`, and `rows * {b} <= len` does not".to_string() }
                        if ins.op == Op.Sub { return f"`{a} - {b}` wraps if `{a} < {b}`: it also needs `{a} >= {b}`".to_string() }
                    }
                    None => {}
                }
            }
            look = move parts
        }
        let wrapped = self.wrapped_sum(p, s, all, m, u, numbers)
        if wrapped.is_empty() { self.wrapped_double(&prover, p, s, all, m, u, numbers) } else { wrapped }
    }

    // `i + 2 < len` was compared, which says nothing about `i` if `i + 2` may wrap.
    fn wrapped_sum(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, numbers: List[u32]) -> String {
        for i in 0..u.locals.count {
            match self.def(m, u, i) {
                Some(ins) => {
                    if ins.op != Op.Less && ins.op != Op.LessEq { continue }
                    match self.arithmetic(m, u, ins.b) {
                        Some(of) => {
                            let from = self.source(m, u, of.b)
                            if of.op != Op.Add || from == NONE || !self.has_source(m, u, numbers, from) { continue }
                            let (b, len) = (self.operand(p, s, all, m, u, of.c, 0), self.operand(p, s, all, m, u, ins.c, 0))
                            if b.contains(NO_NAME) || len.contains(NO_NAME) { continue }
                            let a = self.operand(p, s, all, m, u, of.b, 0)
                            return f"`{a} + {b}` may wrap: write `{len} >= {b} && {a} {symbol(ins.op)} {len} - {b}`".to_string()
                        }
                        None => {}
                    }
                }
                None => {}
            }
        }
        String.new()
    }

    fn has_source(self, m: Lists, u: Unit, numbers: List[u32], local: u32) -> bool {
        for operand in numbers { if self.source(m, u, operand) == local { return true } }
        false
    }

    // `2 * h <= len` was compared, which says nothing about `h` if `2 * h` may wrap.
    fn wrapped_double(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, numbers: List[u32]) -> String {
        var wanted = numbers.clone()
        for operand in numbers {
            match self.arithmetic(m, u, operand) {
                Some(ins) => {
                    if ins.op == Op.Add {
                        wanted.push(ins.b)
                        wanted.push(ins.c)
                    }
                }
                None => {}
            }
        }
        for i in 0..u.locals.count {
            match self.def(m, u, i) {
                Some(ins) => {
                    let is_less = ins.op == Op.Less || ins.op == Op.LessEq
                    if !is_less && ins.op != Op.Greater && ins.op != Op.GreaterEq { continue }
                    let (small, large) = if is_less { (ins.b, ins.c) } else { (ins.c, ins.b) }
                    match self.arithmetic(m, u, small) {
                        Some(of) => {
                            if of.op != Op.Mul { continue }
                            let (left, right) = (number_in(p, m, u, of.b), number_in(p, m, u, of.c))
                            let (h, by) = if right.is_some() { (of.b, right.unwrap_or(0)) } else { (of.c, left.unwrap_or(0)) }
                            let from = self.source(m, u, h)
                            if by < 2 || from == NONE || !self.has_source(m, u, wanted, from) || type_in(m, u, h) != check_types.USIZE { continue }
                            if is_at_most(&prover, p, m, u, h, 18446744073709551615i128 / checked by) { continue }
                            let (product, name, len) = (self.operand(p, s, all, m, u, small, 0), self.operand(p, s, all, m, u, h, 0), self.operand(p, s, all, m, u, large, 0))
                            if product.contains(NO_NAME) || name.contains(NO_NAME) || len.contains(NO_NAME) { continue }
                            let whole_len = if len.contains(" ") { f"({len})".to_string() } else { len.clone() }
                            return f"`{product}` may wrap, so comparing it proves nothing about `{name}`: write `{name} <= {whole_len} / {by}`".to_string()
                        }
                        None => {}
                    }
                }
                None => {}
            }
        }
        String.new()
    }

    // How a sum can be 0, though something above 0 is added in it.
    fn zero_sum(self, p: Program, s: Sources, all: Names, m: Lists, u: Unit, by: u32) -> String {
        match self.arithmetic(m, u, by) {
            Some(ins) => {
                if ins.op != Op.Add { return String.new() }
                let (left, right) = (self.operand(p, s, all, m, u, ins.b, 0), self.operand(p, s, all, m, u, ins.c, 0))
                let (a, b) = (left.try_parse_i64().unwrap_or(0), right.try_parse_i64().unwrap_or(0))
                if a <= 0 && b <= 0 { return String.new() }
                let (name, n) = if b > 0 { (left, b) } else { (right, a) }
                if name.contains(NO_NAME) { return String.new() }
                if check_types.is_signed(type_in(m, u, by)) { return f"`{name} + {n}` is 0 if `{name}` is -{n}: `{name} >= 0` and an upper bound of `{name}` prove that it is not".to_string() }
                f"`{name} + {n}` can wrap around to 0, if `{name}` is that large: an upper bound of `{name}`, like `assert({name} < 1000)`, proves that it does not".to_string()
            }
            None => String.new(),
        }
    }

    // Adds what the prover did not find in the unit that it looked at last, and is not checked when the program runs.
    pub fn find(inout self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, unit: u32, inout found: List[Missing]) {
        if !prover.goals.iter().any(fn(of) => of.state != NONE) { return }
        self.start(prover, p, m, u)
        let row = p.checked_program.bodies.bodies[checked u.body.to_usize()].row
        let module = p.checked_program.heads.decls.module(p.checked_program.heads.decls.rows[checked row])
        let at = p.checked_program.heads.spot(s, row)
        let first = found.len()
        for i in 0..prover.goals.len() {
            let goal = prover.goals[checked i]
            if goal.state == NONE { continue }
            prover.store.load(goal.state, &prover.now)
            let ins = m.instruction(u, goal.ins)
            // The condition of a check is in front of it.
            let from = if goal.kind == GoalKind.Check { m.instruction(u, condition_at(m, u, goal.ins)).node } else { ins.node }
            let node = p.nodes_of(u.body, u.inner).node(from)
            let span = s.file(at.which).span(at.part, node.first, node.last, all)
            var made = Missing(what: What.Index, row: row, unit: unit, module: if module == STD { IN_STD + at.which.index() } else { module.place() }, span: span, missing: String.new(), note: String.new(), known: List.new(), rewrite: String.new(), is_meant: goal.is_checked)
            match goal.kind {
                GoalKind.Index => self.index(&prover, p, s, all, m, u, goal, &made),
                GoalKind.Range => self.range(&prover, p, s, all, m, u, ins, &made),
                GoalKind.Lanes => self.range(&prover, p, s, all, m, u, ins, &made),
                GoalKind.Divisor => self.divisor(&prover, p, s, all, m, u, ins, &made),
                GoalKind.Check => self.check(&prover, p, s, all, m, u, goal.ins, &made),
                GoalKind.Call => {
                    let callee = prover.l.requires [checked ins.b.to_usize()].to_usize()
                    if !self.requires (&prover, p, s, all, m, u, p.checked_program.bodies.bodies[checked callee], i, &made) { continue }
                }
            }
            found.push(move made)
        }
        // Stable, so those of a kind stay in their order.
        var here = List[Missing].new()
        while found.len() > first { here.push(found.pop().unwrap()) }
        here.reverse()
        here.sort_by_key(fn(of) => rank(of.what))
        for of in here.into_iter() { found.push(move of) }
    }

    fn index(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, goal: Goal, inout made: Missing) {
        let (local, path) = prove_places.with_index(m, u, goal.ins, goal.number)
        let index = whole(m.path(u, path).number)
        let list = m.path(u, path).before
        made.missing = f"{self.local(p, s, all, m, u, mir_types.number_of(index), 0)} < {self.length_of(p, s, all, m, u, local, list)}".to_string()
        var fact: Option[Fact] = None
        if !prover.l.has(mir_types.number_of(index), locals.IS_SHARED) {
            let ty = type_after(p, m, u, local, steps_of(m, u, list)[..])
            let way = prover.l.ways[checked list.to_usize()].whole
            let number = terms.just(prover.t.term(terms.VALUE, mir_types.number_of(index), 0))
            let len = if p.kind(ty) == Kind.Array { NONE } else { prover.len_term(local, way) }
            if p.kind(ty) == Kind.Array { fact = Some(prover.t.at_most(number, terms.plain(locals.array_len(p, ty)), -1)) } else if len != NONE { fact = Some(prover.t.at_most(number, terms.just(len), -1)) }
        }
        let numbers = one(index)
        made.note = if fact.is_none() { why_not(prover, m, u, local, list, numbers).to_string() } else { limit(prover) }
        made.known = self.known(&prover, p, s, all, m, u, one(fact))
        made.rewrite = self.rewrite(&prover, p, s, all, m, u, numbers)
    }

    fn range(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, ins: Ins, inout made: Missing) {
        let goals = prover.range_goals(p, m, u, ins)
        var parts = List[(String, Option[Fact])].new()
        var numbers = List[u32].new()
        // What has the elements: an operand, or for a `Store` a place.
        var base = ins.b
        if ins.op == Op.Slice {
            made.what = What.Slice
            let (first, last) = (m.number(u, ins.c), m.number(u, ins.c + 1))
            let len = self.base_length(prover, p, s, all, m, u, base)
            let from = if first == NONE { "0".to_string() } else { self.operand(p, s, all, m, u, first, 0) }
            let to = if last == NONE { len.clone() } else { self.operand(p, s, all, m, u, last, 0) }
            parts.push((f"{from} <= {to}".to_string(), goals.0))
            parts.push((f"{to} <= {len}".to_string(), goals.1))
            for operand in [first, last][..] { if operand != NONE { numbers.push(operand) } }
        } else {
            made.what = What.Simd
            if ins.op == Op.Store { base = mir_types.COPY | ins.a }
            let lanes = locals.array_len(p, if ins.op == Op.Load { type_in(m, u, mir_types.COPY | ins.a) } else { type_in(m, u, ins.b) })
            parts.push((f"{self.operand(p, s, all, m, u, ins.c, 0)} + {lanes} <= {self.base_length(prover, p, s, all, m, u, base)}".to_string(), goals.0))
            numbers.push(ins.c)
        }
        var asked = List[Option[Fact]].new()
        for (text, goal) in parts.into_iter() {
            asked.push(goal.clone())
            match goal {
                Some(fact) => { if prover.prove_all(p, fact) { continue } }
                None => {
                    let is_place = mir_types.kind_of(base) != mir_types.CONST
                    let (local, path) = if is_place { (m.place(u, mir_types.number_of(base)).local, m.place(u, mir_types.number_of(base)).path) } else { (NONE, 0u32) }
                    made.note = why_not(prover, m, u, local, path, numbers).to_string()
                }
            }
            if !made.missing.is_empty() { made.missing.push_str(" and ") }
            made.missing.push_str(text.as_str())
        }
        if made.note.is_empty() { made.note = limit(prover) }
        made.known = self.known(&prover, p, s, all, m, u, asked)
        // Only the end of a range is compared with a length.
        if made.missing.contains("len()") { made.rewrite = self.rewrite(&prover, p, s, all, m, u, numbers) }
    }

    fn divisor(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, ins: Ins, inout made: Missing) {
        made.what = What.Divide
        let by = used.divisor(prover.l, m, u, ins)
        let (above, other) = prover.divisor_goals(m, u, by)
        var goals = List[Option[Fact]].new()
        for goal in [above, other][..] { if goal.is_some() { goals.push(move goal) } }
        let local = local_in(m, u, by)
        var is_zero = false
        match prover.number(m, u, by) {
            Some(of) => { is_zero = of.term == NONE && of.value == 0 }
            None => {}
        }
        made.note = if is_zero { "the divisor is always 0".to_string() } else if !goals.is_empty() { limit(prover) } else if check_exprs.int_width(type_in(m, u, by)) == 128 {
            "numbers with 128 bits are not followed".to_string()
        } else if local != NONE && prover.l.has(local, locals.IS_SHARED) {
            NUMBER_CHANGES.to_string()
        } else {
            "elements, and fields and captured numbers of other types than `usize`, are not followed: put the number in a variable first".to_string()
        }
        let text = self.operand(p, s, all, m, u, by, 0)
        made.missing = if text.contains(" ") { f"({text}) != 0".to_string() } else { f"{text} != 0".to_string() }
        made.known = self.known(&prover, p, s, all, m, u, goals)
        made.rewrite = self.zero_sum(p, s, all, m, u, by)
    }

    // A condition that the program does not check with `checked`, but a function that it calls asks for.
    fn check(self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, at: u32, inout made: Missing) {
        made.what = What.Call
        made.is_meant = m.number(u, m.instruction(u, at).c + 2) != 0
        let ins = m.instruction(u, condition_at(m, u, at))
        var numbers = List[u32].new()
        if ins.op == Op.AtMost {
            var terms_of = List[(String, i64)].new()
            for (i, operand) in m.list(u, ins.b).iter().enumerate() {
                numbers.push(operand)
                terms_of.push((self.operand(p, s, all, m, u, operand, 0), arithmetic.large(m, u, ins.c + 4 + 4 * i.wrapping_to_u32()).wrapping_to_i64()))
            }
            made.missing = sum_at_most(terms_of, arithmetic.large(m, u, ins.c))
        } else {
            numbers.push(ins.b)
            numbers.push(ins.c)
            made.missing = f"{self.operand(p, s, all, m, u, ins.b, 0)} {symbol(ins.op)} {self.operand(p, s, all, m, u, ins.c, 0)}".to_string()
        }
        let goal = prover.compared_fact(m, u, ins)
        // A length that is not followed is a number that nothing is known about.
        var (measured, is_followed) = (NONE, goal.is_some())
        for operand in numbers {
            let local = local_in(m, u, operand)
            if local == NONE || measured != NONE { continue }
            match self.def(m, u, local) {
                Some(of) => { if of.op == Op.Len { measured = of.b } }
                None => {}
            }
        }
        if measured != NONE && prover.place_len(p, m, u, measured).is_none() { is_followed = false }
        let (local, path) = if measured == NONE { (NONE, 0u32) } else { (m.place(u, measured).local, m.place(u, measured).path) }
        made.note = if is_followed { limit(prover) } else { why_not(prover, m, u, local, path, numbers).to_string() }
        made.known = self.known(&prover, p, s, all, m, u, one(goal))
        made.rewrite = self.rewrite(&prover, p, s, all, m, u, numbers)
    }

    // What a call without a check needs. All facts of one condition are one error: false if it was said with another one.
    fn requires (self, inout prover: Prover, p: Program, s: Sources, all: Names, m: Lists, u: Unit, of: Body, at: usize, inout made: Missing) -> bool {
        made.what = What.Requires
        let goal = prover.goals[checked at]
        let ins = m.instruction(u, goal.ins)
        let spot = p.checked_program.heads.spot(s, of.row)
        var written = List[(String, u32)].new()
        conditions(s.file(spot.which), spot.part, s.file(spot.which).tree.number(spot.part, spot.decl.b + 2), all, &written)
        var (first, which) = (0u32, 0usize)
        while which + 1 < written.len() && goal.number >= first + written[checked which].1 {
            first += written[checked which].1
            which += 1
        }
        let end = first + written[checked which].1
        // The facts of this one that nothing proves.
        var (goals, is_first) = (List[Option[Fact]].new(), true)
        for (i, other) in prover.goals.iter().enumerate() {
            if other.kind != GoalKind.Call || other.ins != goal.ins || other.state == NONE || other.number < first || other.number >= end { continue }
            if i < at { is_first = false }
            goals.push(None)
        }
        if !is_first { return false }
        var found = 0usize
        for (i, fact) in of.facts.iter().enumerate() {
            let number = i.wrapping_to_u32()
            if !prover.goals.iter().any(fn(other) => other.kind == GoalKind.Call && other.ins == goal.ins && other.state != NONE && other.number == number) || number < first || number >= end { continue }
            goals[checked found] = prover.about(m, u, of, fact, prove_places.arguments(ins))
            found += 1
        }
        var is_named = true
        for fact in goals {
            match fact {
                Some(known) => match if known.sum == terms.NOTHING { Option[String].None } else { self.fact(prover, p, s, all, m, u, known) } {
                    Some(text) => {
                        if !made.missing.is_empty() { made.missing.push_str(" and ") }
                        made.missing.push_str(text.as_str())
                    }
                    None => { is_named = false }
                },
                None => { is_named = false }
            }
        }
        if !is_named { made.missing = written[checked which].0.clone() }
        made.note = if goals.iter().any(fn(fact) => fact.is_none()) { "the callee requires it of something that is not followed".to_string() } else { limit(prover) }
        made.known = self.known(&prover, p, s, all, m, u, goals)
        true
    }
}

fn one[T: Copy](value: T) -> List[T] {
    var all = List[T].new()
    all.push(move value)
    all
}

fn rank(what: What) -> u32 {
    match what {
        What.Call => 0,
        What.Requires => 1,
        What.Index => 2,
        What.Slice => 3,
        What.Simd => 3,
        What.Divide => 4,
    }
}

// Whether a number is known to be at most something.
fn is_at_most(inout prover: Prover, p: Program, m: Lists, u: Unit, operand: u32, most: i128) -> bool {
    match prover.number(m, u, operand) {
        Some(of) => {
            let fact = prover.t.at_most(of, terms.plain(0), most)
            prover.prove_all(p, fact)
        }
        None => false,
    }
}

fn limit(prover: Prover) -> String {
    if prover.work == 0 || prover.now.facts.len() >= MAX_FACTS { LIMIT.to_string() } else { String.new() }
}

// Why a goal about the numbers and the length of a place cannot be followed. `local` is `NONE` if there is no place.
fn why_not(prover: Prover, m: Lists, u: Unit, local: u32, path: u32, numbers: List[u32]) -> Str {
    for operand in numbers {
        let of = local_in(m, u, operand)
        if of != NONE && prover.l.has(of, locals.IS_SHARED) { return NUMBER_CHANGES }
    }
    if local != NONE {
        if prover.l.has(local, locals.IS_SHARED) { return "the length may change through a pointer" }
        for (step, _) in steps_of(m, u, path).into_iter() { if mir_types.is_index(step) { return "the lengths of elements are not followed" } }
    }
    "this length is not followed"
}

// Of a `Check`: the instruction that makes its condition.
fn condition_at(m: Lists, u: Unit, at: u32) -> u32 {
    condition_of(m, u, block_of(m, u, at))
}

// The errors, in the order of the program. Instances of a generic function have the same ones.
pub fn reports(found: List[Missing]) -> List[(usize, Report)] {
    reports_of(found, fn(_) => true)
}

// Only of those for which `counts`.
pub fn reports_of(found: List[Missing], counts: fn(Missing) -> bool) -> List[(usize, Report)] {
    var all = List[usize].new()
    for (i, of) in found.iter().enumerate() { if !of.is_meant && counts(of) { all.push(i) } }
    all.sort_by_key(fn(i) => (found[checked i].module, found[checked i].span.start, found[checked i].span.end))
    var made = List[(usize, Report)].new()
    for k in 0..all.len() {
        let i = all[k]
        if k > 0 {
            let before = all[checked k - 1]
            if found[checked i].module == found[checked before].module && found[checked i].span == found[checked before].span && found[checked i].missing == found[checked before].missing { continue }
        }
        made.push((found[checked i].module, report(found[checked i])))
    }
    made
}

pub fn report(of: Missing) -> Report {
    let (why, checks) = match of.what {
        What.Call => (", which this call needs", "If it comes from data, `checked` in front of the argument checks it when the program runs"),
        What.Requires => (", which this call requires", "If it comes from data, `checked` in front of the argument checks it when the program runs"),
        What.Index => ("", "If the index comes from data, `[checked i]` checks it when the program runs"),
        What.Slice => ("", "If the range comes from data, `[checked a..b]` checks it when the program runs"),
        What.Simd => ("", "If the index comes from data, `checked` in front of it checks it when the program runs"),
        What.Divide => (", which this division needs", "If the divisor comes from data, `/ checked n` or `% checked n` checks it when the program runs"),
    }
    // A loop ends at the length that a list had in front of it, which is written like the one it has now.
    var known = List[Str].new()
    for fact in of.known { if !of.missing.as_str().split(" and ").any(fn(part) => part == fact.as_str()) { known.push(fact.as_str()) } }
    var hint = String.new()
    // Without a note, how the divisor can be 0 says all: what is known is only that it is this sum.
    if of.what != What.Divide || of.rewrite.is_empty() || !of.note.is_empty() {
        if !of.note.is_empty() { hint.write_format(f"{of.note}. ") } else if known.is_empty() { hint.push_str("nothing is known here about these numbers. ") }
        if !known.is_empty() {
            let known_here = known.joined("`, `")
            hint.write_format(f"known here: `{known_here}`. ")
        }
    }
    if !of.rewrite.is_empty() { hint.write_format(f"{of.rewrite}. ") }
    hint.write_format(f"Make sure of it with a loop bound, `if` or `assert`, or let this function require it. {checks}")
    let message = f"cannot prove `{of.missing}`{why}".to_string()
    Report.new(if of.what == What.Divide { Code.E0048 } else { Code.E0046 }, message.as_str(), Some(hint), of.span)
}
