// One MIR for many instances of a function. Those that differ only in their types share all lists of a unit but the types and the functions.
//
// The first instance is lowered. Another one shares its code if both have the same typed code, node by node, and each type of the first
// one always stands for the same type of the other, for which lowering would do the same: see `is_alike`. So no form with type
// parameters is needed, and no list of what its MIR depends on. It shares all units of a body or none.
//
// Two types of the first one can stand for one type of the other. If a unit has both, it does not share, so nobody can see in the MIR whether a
// unit shares its code.

use base.names
use check.ty.abilities.is_view
use check.body.hir
use check.body.hir.Body
use check.body.check_exprs
use check.ty.check_types
use check.ty.check_types.Kind
use mir.lower_columns
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Step
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use mir.lower_program.Work
use parse.tree.NodeKind
use parse.tree.NONE

// More of them are rarely worth the search.
comptime let MOST_TRIED: u32 = 4

// A body that was lowered, whose units lie behind each other.
@derive(Copy)
type Lowered {
    body: u32,
    unit: u32,
    // The one of the same function before this, or `NONE`.
    before: u32,
}

pub type Sharing {
    all: List[Lowered],
    // The last one of each function, by its row.
    last: Map[u32, u32],
    // By the id of a type or function of the first instance that of the other, or `NONE`; and the ids that have one.
    other: List[u32],
    paired: List[u32],
}

fn has_twice(all: Slice[u32]) -> bool {
    for i in 0..all.len() { if all[checked i + 1..].contains(all[i]) { return true } }
    false
}

impl Sharing {
    pub fn new() -> Sharing {
        Sharing(all: List.new(), last: Map.new(), other: List.new(), paired: List.new())
    }

    pub fn start_program(inout self, p: Program) {
        self.all.clear()
        self.last.clear()
        self.paired.clear()
        self.other.clear()
        for _ in 0..p.known.marks.len() { self.other.push(NONE) }
    }

    // Others may share the units of this body, which are all there.
    pub fn add(inout self, p: Program, body: u32, unit: usize) {
        // The kernels of a `par for` have numbers of their own, and few functions have one.
        if !p.nodes(body, NONE).kernels.is_empty() { return }
        let row = p.nodes(body, NONE).row
        let before = self.last.get(row.n).unwrap_or(NONE)
        let _ = self.last.insert(row.n, self.all.len().wrapping_to_u32())
        self.all.push(Lowered(body: body, unit: unit.wrapping_to_u32(), before: before))
    }

    // Adds the units of a body, one for each of its `works`, if it can share those of another one.
    pub fn share(inout self, p: Program, works: Slice[Work], inout to: Lists, inout units: List[Unit]) -> bool {
        let body = works[checked 0].body
        var at = self.last.get(p.nodes(body, NONE).row.n).unwrap_or(NONE)
        for _ in 0..MOST_TRIED {
            if at == NONE { return false }
            let of = self.all[checked at.to_usize()]
            let is_same = self.pair_bodies(p, p.nodes(of.body, NONE), p.nodes(body, NONE)) && self.add_units(p, of, works, &to, &units)
            for id in self.paired { self.other[checked id.to_usize()] = NONE }
            self.paired.clear()
            if is_same { return true }
            at = of.before
        }
        false
    }

    fn add_units(inout self, p: Program, of: Lowered, works: Slice[Work], inout to: Lists, inout units: List[Unit]) -> bool {
        for i in 0..works.len() { if !self.pair_places(p, to, units[checked of.unit.to_usize() + i]) { return false } }
        let (types, functions, count) = (to.types.len(), to.functions.len(), units.len())
        for (i, work) in works.iter().enumerate() {
            var u = units[checked of.unit.to_usize() + i]
            let (first_type, first_function) = (to.types.len(), to.functions.len())
            var is_whole = true
            for k in 0..u.types.count {
                let ty = self.other[checked to.ty(u, k).to_usize()]
                if ty == NONE { is_whole = false }
                to.types.push(ty)
            }
            for k in 0..u.functions.count {
                let function = self.other[checked to.function(u, k).to_usize()]
                if function == NONE { is_whole = false }
                to.functions.push(function)
            }
            // Then its tables are as if it was made by itself.
            is_whole = is_whole && !has_twice(to.types[checked first_type..]) && !has_twice(to.functions[checked first_function..])
            if !is_whole {
                to.types.truncate(types)
                to.functions.truncate(functions)
                units.truncate(count)
                return false
            }
            u.item = work.item
            u.body = work.body
            u.inner = work.inner
            u.types = mir_types.range_of(first_type, to.types.len())
            u.functions = mir_types.range_of(first_function, to.functions.len())
            units.push(move u)
        }
        true
    }

    fn pair(inout self, p: Program, a: u32, b: u32) -> bool {
        let known = self.other[checked a.to_usize()]
        if known != NONE { return known == b }
        if a != b && !is_alike(p, a, b) { return false }
        self.other[checked a.to_usize()] = b
        self.paired.push(a)
        true
    }

    // The arguments of a function that only the compiler knows.
    fn pair_lists(inout self, p: Program, a: u32, b: u32) -> bool {
        let (left, right) = (p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(a)), p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(b)))
        if left.len() != right.len() { return false }
        for (x, y) in left.iter().zip(right.iter()) { if !self.pair(p, x, y) { return false } }
        true
    }

    fn pair_bodies(inout self, p: Program, a: Body, b: Body) -> bool {
        if a.nodes.len() != b.nodes.len() || a.extra.len() != b.extra.len() || a.locals.len() != b.locals.len() || a.params != b.params || !b.kernels.is_empty() { return false }
        // Lowering uses them for what the program does not say.
        for ty in [check_types.UNIT, check_types.BOOL, check_types.I32, check_types.USIZE][..] { if !self.pair(p, ty, ty) { return false } }
        if !self.pair(p, a.result, b.result) { return false }
        for (x, y) in a.locals.iter().zip(b.locals.iter()) {
            if x.name != y.name || x.flags != y.flags || !self.pair(p, x.ty, y.ty) { return false }
        }
        // How many numbers of `extra` are types or functions, and not the same in both.
        var differ = 0usize
        for i in 0..a.nodes.len() {
            let (x, y) = (a.nodes[i], b.nodes[checked i])
            if x.op != y.op || x.b != y.b || x.first != y.first || x.last != y.last || !self.pair(p, x.ty, y.ty) { return false }
            if x.op == hir.Op.Call || x.op == hir.Op.Function {
                if !self.pair(p, x.a, y.a) { return false }
                continue
            }
            // What it does depends on the types of its variables, and it is rarely in more than one instance.
            if x.op == hir.Op.VectorFor || x.a != y.a { return false }
            if x.op == hir.Op.CallBuiltin {
                let (left, right) = (a.number(x.b), b.number(y.b))
                if left == right && p.checked_program.heads.pool.list(p.checked_program.heads.pool.item(left)).is_empty() { continue }
                if !self.pair_lists(p, left, right) { return false }
                if left != right { differ += 1 }
            } else if x.op == hir.Op.Inside {
                let (left, right) = (a.number(x.b + 2), b.number(y.b + 2))
                if left == NONE && right == NONE { continue }
                if left == NONE || right == NONE || !self.pair(p, left, right) { return false }
                if left != right { differ += 1 }
            } else if x.op == hir.Op.Variant {
                if p.known.fields(x.ty).is_empty() != p.known.fields(y.ty).is_empty() { return false }
            } else if x.op == hir.Op.Try {
                if p.known.fields(a.node(x.a).ty).len() != p.known.fields(b.node(y.a).ty).len() { return false }
            } else if x.op == hir.Op.SortColumns {
                // The functions that it calls stand in `extra`.
                let (left, right) = (lower_columns.functions_of(a, x), lower_columns.functions_of(b, y))
                if left.len() != right.len() { return false }
                for (of, by) in left.iter().zip(right.iter()) {
                    if !self.pair(p, of, by) { return false }
                    if of != by { differ += 1 }
                }
            }
        }
        for (x, y) in a.extra.iter().zip(b.extra.iter()) {
            if x == y { continue }
            if differ == 0 { return false }
            differ -= 1
        }
        differ == 0
    }

    // The types of the parts of values, which no node may have.
    fn pair_places(inout self, p: Program, l: Lists, u: Unit) -> bool {
        for number in 0..u.places.count {
            let place = l.place(u, number)
            let whole = l.ty(u, l.local(u, place.local).ty)
            let other = self.other[checked whole.to_usize()]
            if other == NONE { return false }
            match parts(p, l, u, place.path, whole, other) {
                Some(found) => { if found.0 != l.ty(u, place.ty) || !self.pair(p, found.0, found.1) { return false } }
                None => return false,
            }
        }
        true
    }
}

// The types behind a path that starts at values of the types `a` and `b`.
fn parts(p: Program, l: Lists, u: Unit, path: u32, a: u32, b: u32) -> Option[(u32, u32)] {
    let of = l.path(u, path)
    if of.step == Step.Start { return Some((a, b)) }
    let before = parts(p, l, u, of.before, a, b)?
    if of.step == Step.Variant { return Some(before) }
    let from = l.path(u, of.before)
    let variant = if from.step == Step.Variant { from.number } else { NONE }
    Some((part(p, before.0, of.step, variant, of.number)?, part(p, before.1, of.step, variant, of.number)?))
}

pub fn part(p: Program, ty: u32, step: Step, variant: u32, number: u32) -> Option[u32] {
    if step == Step.Field {
        var at = number
        if variant != NONE {
            if variant.to_usize() >= p.known.variants_of(ty).len() { return None }
            let of = p.known.variants_of(ty)[checked variant.to_usize()]
            if number >= of.1 { return None }
            at += of.0
        }
        return if at.to_usize() < p.known.fields(ty).len() { Some(p.known.fields(ty)[checked at.to_usize()]) } else { None }
    }
    let item = p.checked_program.heads.pool.item(ty)
    if check_types.has_type(item.kind) || item.kind == Kind.Array { return Some(item.a) }
    // A list.
    if p.has(ty, known.HAS_ELEMENTS) { Some(p.checked_program.heads.pool.list(item)[checked 0]) } else { None }
}

// Whether lowering does the same for two types, but for what a node says, which is the same.
fn is_alike(p: Program, a: u32, b: u32) -> bool {
    if (p.known.marks[checked a.to_usize()] ^ p.known.marks[checked b.to_usize()]) & !known.MAY_ALIAS != 0 || kind_of(a) != kind_of(b) { return false }
    let (x, y) = (p.checked_program.heads.pool.item(a), p.checked_program.heads.pool.item(b))
    if is_seen(x.kind) || is_seen(y.kind) {
        if x.kind != y.kind { return false }
        if x.kind == Kind.Array { return x.b == y.b }
        if x.kind == Kind.Closure { return p.known.fields(a).len() == p.known.fields(b).len() }
        if x.kind == Kind.FnItem { return is_called_alike(p, a, b) }
        return true
    }
    // If a part of a value has moved, the others are dropped, and no node has their types.
    if x.kind == y.kind && (x.kind == Kind.Tuple || (x.kind == Kind.Declared && x.a == y.a)) && !drops_alike(p, p.known.fields(a), p.known.fields(b)) { return false }
    // An element with columns is read and written field by field.
    if p.has(a, known.HAS_COLUMNS) && !lower_columns.are_alike(p, a, b) { return false }
    // `Simd.load` takes a view as a value, and all others as a place.
    if is_view(x.kind) != is_view(y.kind) { return false }
    // A function that gives one can have an `errdefer`.
    let result = p.checked_program.heads.decls.std_item(names.RESULT)
    (x.kind == Kind.Declared && x.row() == result) == (y.kind == Kind.Declared && y.row() == result)
}

fn drops_alike(p: Program, a: Slice[u32], b: Slice[u32]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(fn(of) => p.has(of.0, known.DROPS) == p.has(of.1, known.DROPS))
}

// The kinds that lowering looks at.
fn is_seen(kind: Kind) -> bool {
    match kind {
        Kind.Array => true,
        Kind.Closure => true,
        Kind.BoxedFn => true,
        Kind.FnItem => true,
        Kind.Ptr => true,
        Kind.LetPlace => true,
        Kind.InoutPlace => true,
        _ => false,
    }
}

// Of a type that is there in all programs: each that lowering knows by its id has its own.
fn kind_of(ty: u32) -> u32 {
    if ty == check_types.UNIT || ty == check_types.NEVER || ty == check_types.BOOL { return ty }
    if ty == check_types.CHAR || check_exprs.is_int(ty) { return check_types.USIZE }
    if check_exprs.is_float(ty) { check_types.F64 } else { NONE }
}

// Whether a call of two functions is the same but for the function.
fn is_called_alike(p: Program, a: u32, b: u32) -> bool {
    let (x, y) = (p.body_of(a), p.body_of(b))
    if x != NONE && y != NONE { return takes_alike(p.nodes(x, NONE), p.nodes(y, NONE)) }
    // One without a body is that of another language, or never called.
    let row = p.checked_program.heads.pool.item(a).row()
    x == y && row == p.checked_program.heads.pool.item(b).row() && p.checked_program.heads.decls.rows[checked row].kind == NodeKind.ExternFn
}

fn takes_alike(a: Body, b: Body) -> bool {
    if a.params != b.params { return false }
    for i in 0..a.params.to_usize() { if (a.locals[checked i].flags ^ b.locals[checked i].flags) & hir.IS_MOVE != 0 { return false } }
    // Those of one function have the same conditions.
    a.row == b.row || (a.facts.is_empty() && b.facts.is_empty())
}
