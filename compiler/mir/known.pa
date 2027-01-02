// What lowering asks about types, answered for all types of a program before the threads start: they only read it, and make no types.

use base.ids.NO_ROW
use base.names
use check.ty.abilities.Answer
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.ty.check_types
use check.body.vector_loops.LANE_TYPES
use check.ty.check_types.Kind
use check.ty.views
use parse.tree.NodeKind
use parse.tree.NONE

// Something happens when a value goes away.
pub comptime let DROPS: u8 = 1
// A type parameter is in it: only a form has values of it.
pub comptime let HAS_PARAM: u8 = 2
// A list with an array for each field of its elements.
pub comptime let HAS_COLUMNS: u8 = 4
// It is passed by a pointer.
pub comptime let IS_AGGREGATE: u8 = 8
// Its elements have an index.
pub comptime let HAS_ELEMENTS: u8 = 16
// No answer: a wrong type, which no right body has.
pub comptime let IS_UNKNOWN: u8 = 32

// The type has a `drop` of its own.
pub comptime let OWN_DROP: u8 = 64

// A value of it can lead to memory that others have too: by a pointer, a view or a cell. One that owns its memory cannot, whatever its elements are.
// Lowering does not ask for it.
pub comptime let MAY_ALIAS: u8 = 128

// For each id of the pool.
pub type Known {
    pub marks: List[u8],
    // Where the types of its fields start in `parts`: of a `type`, a tuple, or all variants of an `enum`. One more at the end.
    pub first: List[u32],
    pub parts: List[u32],
    // The first field and the number of fields of each variant of an `enum`, in the same way.
    pub first_variant: List[u32],
    pub variants: List[(u32, u32)],
    // The `FnItem` of the `drop` of its own, or `NONE`.
    pub own_drops: List[u32],
    // Of each type that a lane can have, and number of lanes that a `vector for` has: the `Simd`.
    pub lanes: List[(u32, u32, u32)],
}

impl Known {
    pub fn new() -> Known {
        Known(marks: List.new(), first: List.new(), parts: List.new(), first_variant: List.new(), variants: List.new(), own_drops: List.new(), lanes: List.new())
    }

    // Whether a type is as it was in the program before, where it had the same id.
    pub fn says_same(self, before: Known, ty: u32) -> bool {
        self.marks[checked ty.to_usize()] == before.marks[checked ty.to_usize()] && self.own_drops[checked ty.to_usize()] == before.own_drops[checked ty.to_usize()] && self.fields(ty) == before.fields(ty) &&
            self.variants_of(ty) == before.variants_of(ty)
    }

    // The type of a value in each lane of a `vector for`. That of a `bool` is no `Mask`, which would say what was compared.
    pub fn lanes_of(self, ty: u32, count: u32) -> u32 {
        for of in self.lanes { if of.0 == ty && of.1 == count { return of.2 } }
        check_types.ERROR
    }

    pub fn has(self, ty: u32, mark: u8) -> bool {
        self.marks[checked ty.to_usize()] & mark != 0
    }

    // Whether it is a list or a view, or a `Deque`.
    pub fn has_length(self, h: Heads, ty: u32) -> bool {
        let item = h.pool.item(ty)
        if self.has(ty, HAS_ELEMENTS) { item.kind != Kind.Array } else { item.kind == Kind.Declared && item.row() == h.decls.std_item(names.DEQUE) }
    }

    pub fn fields(self, ty: u32) -> Slice[u32] {
        self.parts[checked self.first[checked ty.to_usize()].to_usize()..self.first[checked ty.to_usize() + 1].to_usize()]
    }

    // None for a `type`.
    pub fn variants_of(self, ty: u32) -> Slice[(u32, u32)] {
        self.variants[checked self.first_variant[checked ty.to_usize()].to_usize()..self.first_variant[checked ty.to_usize() + 1].to_usize()]
    }
}

// Of closures: their types, and where the fields of each start in the second list. These types and those inside of `Program.inners` were made
// before.
pub type Taken {
    pub first: Map[u32, (u32, u32)],
    pub parts: List[u32],
}

pub fn answer_all(inout h: Heads, s: Sources, closures: Taken, widths: Slice[u32]) -> Known {
    var lanes = List[(u32, u32, u32)].new()
    for width in widths {
        let count = h.pool.int(check_types.USIZE, width.to_u128())
        for i in 0..LANE_TYPES.len() { lanes.push((LANE_TYPES[i], width, h.pool.sized(Kind.Simd, LANE_TYPES[i], count))) }
    }
    var known = Known(marks: answer_marks(&h, s), first: List.new(), parts: List.new(), first_variant: List.new(), variants: List.new(), own_drops: List.new(), lanes: move lanes)
    let drop = h.method_of(h.decls.std_item(names.DROP), names.DROP_METHOD)
    // The fields of a type that has a drop answer were made for that.
    for ty in 0..known.marks.len().wrapping_to_u32() {
        known.first.push(known.parts.len().wrapping_to_u32())
        known.first_variant.push(known.variants.len().wrapping_to_u32())
        known.own_drops.push(NONE)
        let item = h.pool.item(ty)
        if known.has(ty, HAS_PARAM | IS_UNKNOWN) || h.is_value_id(ty) { continue }
        if item.kind == Kind.Tuple { for part in h.pool.list(item) { known.parts.push(part) } }
        if item.kind == Kind.Closure {
            match closures.first.get(ty) {
                Some(of) => { for i in of.0..of.0 + of.1 { known.parts.push(closures.parts[checked i.to_usize()]) } }
                None => {}
            }
        }
        if item.kind != Kind.Declared { continue }
        if h.decls.rows[checked item.row()].kind == NodeKind.Enum {
            for i in 0..h.member_count(s, item.row()) {
                let variant = h.member_at(s, item.row(), i)
                known.variants.push((variant.first, variant.count))
            }
        }
        if known.has(ty, OWN_DROP) {
            h.pool.start()
            h.pool.push(ty)
            known.own_drops[checked ty.to_usize()] = h.pool.end_row(Kind.FnItem, drop)
        }
        if known.has(ty, HAS_COLUMNS) {
            match columns_of(&h, s, ty) {
                Some(columns) => known.parts.extend_from_slice(columns[..]),
                None => { known.marks[checked ty.to_usize()] |= IS_UNKNOWN }
            }
            continue
        }
        for i in 0..h.of(item.row()).len() {
            let field = h.of(item.row())[checked i]
            match h.replaced(s, field, ty) {
                Some(made) => known.parts.push(made),
                None => { known.marks[checked ty.to_usize()] |= IS_UNKNOWN }
            }
        }
    }
    known.first.push(known.parts.len().wrapping_to_u32())
    known.first_variant.push(known.variants.len().wrapping_to_u32())
    // For each type 1 if it does not, and 2 if it does.
    var aliases = List[u8].filled(known.marks.len(), 0)
    for ty in 0..known.marks.len().wrapping_to_u32() {
        if !known.has(ty, HAS_PARAM | IS_UNKNOWN) && !h.is_value_id(ty) && may_alias(h, s, known, ty, &aliases) { known.marks[checked ty.to_usize()] |= MAY_ALIAS }
    }
    known
}

fn may_alias(h: Heads, s: Sources, known: Known, ty: u32, inout answers: List[u8]) -> bool {
    let at = ty.to_usize()
    if answers[checked at] != 0 { return answers[checked at] == 2 }
    // For a type that has itself in it, which only one that owns its memory can.
    answers[checked at] = 1
    let item = h.pool.item(ty)
    let has_lanes = item.kind == Kind.Simd || item.kind == Kind.Mask
    var found = ty == check_types.STR || (check_types.has_type(item.kind) && !has_lanes) || item.kind == Kind.CFnType || item.kind == Kind.BoxedFn
    if item.kind == Kind.Array { found = may_alias(h, s, known, item.a, &answers) }
    if item.kind == Kind.Declared {
        if h.has_flag(s, item.row(), names.OWNS_MEMORY) { return false }
        found = item.row() == h.decls.std_item(names.UNSAFE_CELL) || h.has_flag(s, item.row(), names.REGION_REF)
    }
    if item.kind == Kind.Declared || item.kind == Kind.Tuple || item.kind == Kind.Closure { for part in known.fields(ty) { found = may_alias(h, s, known, part, &answers) || found } }
    if found { answers[checked at] = 2 }
    found
}

// The types of the fields of a list with columns: a pointer for each field of its elements, its length and its capacity.
fn columns_of(inout h: Heads, s: Sources, list: u32) -> Option[List[u32]] {
    let of = h.pool.list(h.pool.item(list))[checked 0]
    var all = List[u32].new()
    for i in 0..h.of(h.pool.item(of).row()).len() {
        match h.field(s, of, i) {
            Ok(field) => all.push(h.pool.of_type(Kind.Ptr, field)),
            Err(_) => return None,
        }
    }
    for _ in 0..2 { all.push(check_types.USIZE) }
    Some(all)
}

fn answer_marks(inout h: Heads, s: Sources) -> List[u8] {
    var all = List[u8].with_capacity(h.pool.len())
    let list = h.decls.std_item(names.LIST)
    // An answer can make types.
    while all.len() < h.pool.len() {
        let ty = all.len().wrapping_to_u32()
        let item = h.pool.item(ty)
        if h.has_param(ty) || h.is_value_id(ty) || item.kind == Kind.Param || item.kind == Kind.Member {
            all.push(if h.has_param(ty) { HAS_PARAM } else { 0 })
            continue
        }
        var marks = 0u8
        if views.is_aggregate(item.kind) { marks |= IS_AGGREGATE }
        if item.kind == Kind.Array || item.kind == Kind.Slice || item.kind == Kind.SliceMut { marks |= HAS_ELEMENTS }
        if item.kind == Kind.Declared && item.row() == list {
            marks |= HAS_ELEMENTS
            let of = h.pool.item(h.pool.list(item)[checked 0])
            if of.kind == Kind.Declared && h.has_attribute(s, of.row(), names.SOA) {
                marks |= HAS_COLUMNS
                // They get their marks later here.
                let _ = columns_of(&h, s, ty)
            }
        }
        // After a change, nobody asked for the heads of what is only in bodies from before.
        if item.kind == Kind.Declared { let _ = h.ask_row(s, item.row()) }
        if item.kind == Kind.Declared && h.impls.of_trait(h.decls.std_item(names.DROP), item.a) != NO_ROW {
            marks |= OWN_DROP
            // That is the answer, so nobody has asked for its fields. Their types get their marks later here too.
            for i in 0..h.of(item.row()).len() {
                let field = h.of(item.row())[checked i]
                let _ = h.replaced(s, field, ty)
            }
        }
        match if item.kind == Kind.FnItem { Answer.No } else { h.needs_drop(s, ty) } {
            Answer.Yes => { marks |= DROPS }
            Answer.No => {}
            _ => { marks |= IS_UNKNOWN }
        }
        all.push(marks)
    }
    all
}
