// What the checks of moves and loans ask about a type: whether a value of it can hold a view, and whether it can write through one.
//
// The answers are kept by the id of the type. A type parameter stands for a type that holds no view, as in the check of its body, and
// one that takes a function stands for a closure. What a parameter may own is not known: who asks for that gets `asks`, so that the
// instances of the body are checked again.

use base.names
use check.body.callables
use check.decl.heads.Heads
use check.borrow.reach.Reaches
use check.borrow.check_regions
use check.decl.heads.Sources
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

comptime let KNOWN: u8 = 1
// It holds a view: loans follow its values.
comptime let HOLDS: u8 = 2
// It is second-class, which a `Str` is not.
comptime let LENDS: u8 = 4
// The only view of something, which it may write to.
comptime let WRITES: u8 = 8

pub type Views {
    // By type.
    known: List[u8],
    // Whether an answer about what a type owns may be another one in an instance.
    pub asks: bool,
    pub reaches: Reaches,
    // Whether the function opens a region, so that raw pointers and ids are followed too.
    pub has_regions: bool,
}

impl Views {
    pub fn new() -> Views {
        Views(known: List.new(), asks: false, reaches: Reaches.new(), has_regions: false)
    }

    fn answers(inout self, inout h: Heads, s: Sources, ty: u32) -> u8 {
        let i = ty.to_usize()
        if i < self.known.len() && self.known[i] != 0 { return self.known[i] }
        var found = KNOWN
        var seen = List[u32].new()
        if holds(&h, s, ty, true, &seen) {
            found |= HOLDS
            seen.clear()
            if holds(&h, s, ty, false, &seen) {
                found |= LENDS
                seen.clear()
                if writes(&h, s, ty, &seen) { found |= WRITES }
            }
        }
        while self.known.len() < h.pool.len() { self.known.push(0) }
        self.known[checked i] = found
        found
    }

    pub fn holds_view(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        self.answers(&h, s, ty) & HOLDS != 0
    }

    // Whether it is second-class.
    pub fn lends(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        self.answers(&h, s, ty) & LENDS != 0
    }

    // Whether loans follow a value of the type: also the pointers to elements in a `for` loop.
    pub fn is_tracked(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        self.answers(&h, s, ty) & HOLDS != 0 || h.pool.item(ty).kind == Kind.Ptr
    }

    // Whether the access list has a number for a value of the type.
    pub fn is_numbered(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        self.is_tracked(&h, s, ty) || (self.has_regions && check_regions.may_point(&h, s, &self, ty))
    }

    // The same for the result of a call.
    pub fn is_result(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        self.holds_view(&h, s, ty) || (self.has_regions && check_regions.may_point(&h, s, &self, ty))
    }

    pub fn is_exclusive(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        self.answers(&h, s, ty) & WRITES != 0
    }
}


pub fn is_aggregate(kind: Kind) -> bool {
    kind == Kind.Declared || kind == Kind.Tuple || kind == Kind.Array || kind == Kind.Closure || check_types.is_param(kind)
}

// A pointer with a length.
pub fn is_fat_view(kind: Kind, ty: u32) -> bool {
    kind == Kind.Slice || kind == Kind.SliceMut || ty == check_types.STR
}

// The name in the `@lang` of a type of std, or `NO_NAME`.
pub fn lang_of(h: Heads, s: Sources, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    if item.kind == Kind.Declared { h.lang(s, item.row()).0 } else { names.NO_NAME }
}

pub fn has(inout seen: List[u32], ty: u32) -> bool {
    if seen.contains(ty) { return true }
    seen.push(ty)
    false
}

// The types of all parts of a value: its fields, and for a `type` its arguments, which may only be in raw pointers.
pub fn parts_of(inout h: Heads, s: Sources, ty: u32, inout parts: List[u32]) {
    let item = h.pool.item(ty)
    if item.kind == Kind.Array { return parts.push(item.a) }
    if item.kind != Kind.Tuple && item.kind != Kind.Declared { return }
    if item.kind == Kind.Tuple || h.decls.rows[checked item.row()].kind == NodeKind.Type {
        for part in h.pool.list(item) { if !h.is_value_id(part) { parts.push(part) } }
    }
    if item.kind == Kind.Tuple { return }
    for i in 0..h.fields_of(s, ty).unwrap_or(0) {
        match h.field(s, ty, i) {
            Ok(field) => parts.push(field),
            Err(_) => {}
        }
    }
}

// Whether a view is in it, or with `strs` also a `Str`.
fn holds(inout h: Heads, s: Sources, ty: u32, strs: bool, inout seen: List[u32]) -> bool {
    let item = h.pool.item(ty)
    if ty == check_types.STR { return strs }
    match item.kind {
        Kind.Slice => return true,
        Kind.SliceMut => return true,
        Kind.FnType => return true,
        Kind.Closure => return true,
        Kind.LetPlace => return true,
        Kind.InoutPlace => return true,
        Kind.Lent => return true,
        Kind.Param => return h.callable_of(s, ty) != NONE,
        Kind.Array => {}
        Kind.Tuple => {}
        Kind.Declared => if has(&seen, ty) { return false } else if h.lang(s, item.row()).1 { return true },
        _ => return false,
    }
    var parts = List[u32].new()
    parts_of(&h, s, ty, &parts)
    for part in parts { if holds(&h, s, part, strs, &seen) { return true } }
    false
}

fn writes(inout h: Heads, s: Sources, ty: u32, inout seen: List[u32]) -> bool {
    let item = h.pool.item(ty)
    match item.kind {
        Kind.SliceMut => return true,
        // Only as the result of a call: what a closure captured by reference has loans of its own.
        Kind.InoutPlace => return true,
        Kind.Closure => return match h.closure(s, ty) {
            Some(info) => info.flags & callables.COPIES_WRITER != 0 || writes(&h, s, info.taken, &seen),
            None => false,
        },
        Kind.Array => {}
        Kind.Tuple => {}
        Kind.Declared => {
            if has(&seen, ty) { return false }
            let lang = h.lang(s, item.row()).0
            if lang == names.MUT_ELEM || lang == names.SLICE_MUT_ITER || lang == names.MAP_ITER_MUT || lang == names.REGION_BOX { return true }
        }
        _ => return false,
    }
    var parts = List[u32].new()
    parts_of(&h, s, ty, &parts)
    for part in parts { if writes(&h, s, part, &seen) { return true } }
    false
}
