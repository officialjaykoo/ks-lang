// Which types have which traits, and whether type arguments fulfil the bounds of a declaration.
//
//     bounds.implements(&heads, sources, of_trait, ty)     // `Err(Fail.Open)` if that is not known yet
//
// A type parameter has the traits of its own bounds and no others, whatever types it is used with, and so has `T.Item`.
// The answers for a pair of a trait and a type are kept in `heads.traits`: both are numbers, and equal types are one.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.impls
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.SENDABLE_MARK
use parse.tree.SYNC_MARK

pub fn implements(inout h: Heads, s: Sources, of: RowId, ty: u32) -> Result[bool, Fail] {
    let key = of.with(ty)
    match h.traits.get(key) {
        Some(known) => if known || h.code.stands.is_empty() { return Ok(known) },
        None => {}
    }
    var seen = List[u64].new()
    let found = has_trait(&h, s, of, ty, &seen)?
    if h.code.stands.is_empty() {
        let _ = h.traits.insert(key, found)
        return Ok(found)
    }
    // It stands in for a type that has the trait: see `elements.ks`. Nobody else may hear of that.
    var stands = found
    for i in 0..h.code.stands.len() {
        let (other, real) = h.code.stands[checked i]
        if !stands && other == ty { stands = has_trait(&h, s, of, real, &seen)? }
    }
    Ok(stands)
}

// `seen` are the pairs that are being asked for. A type that contains itself is taken to have the trait.
fn has_trait(inout h: Heads, s: Sources, of: RowId, ty: u32, inout seen: List[u64]) -> Result[bool, Fail] {
    let item = h.pool.item(ty)
    let lang = h.lang(s, of).0
    if item.kind == Kind.Param || item.kind == Kind.Member { return param_has(&h, s, of, lang, ty, &seen) }
    if lang == names.CLONE && is_copy(&h, s, ty)? { return Ok(true) }
    if lang == names.COPY { return Ok(is_copy(&h, s, ty)? && !is_exclusive(&h, s, ty)?) }
    if lang == names.SIMD_ELEM { return Ok(is_simd_elem(ty)) }
    if (lang == names.SHOW || lang == names.DEBUG) && item.kind == Kind.Tuple { return all_have(&h, s, of, ty, &seen) }
    if ty >= check_types.BOOL && ty <= check_types.F64 && built_in_has(lang, ty) { return Ok(true) }
    // A lent element is read where it is, so it has the traits that only read.
    if check_types.is_place(item.kind) && (lang == names.SHOW || lang == names.DEBUG || lang == names.EQ || lang == names.ORD) { return has_trait(&h, s, of, item.a, &seen) }
    if lang == names.SENDABLE || lang == names.SYNC { return has_marker(&h, s, of, lang, ty, &seen) }
    if is_seen(of, ty, &seen) { return Ok(true) }
    Ok(impl_applies(&h, s, of, ty, &seen)?.unwrap_or(false))
}

fn is_seen(of: RowId, ty: u32, inout seen: List[u64]) -> bool {
    let key = of.with(ty)
    if seen.contains(key) { return true }
    seen.push(key)
    false
}

fn all_have(inout h: Heads, s: Sources, of: RowId, ty: u32, inout seen: List[u64]) -> Result[bool, Fail] {
    for i in 0..h.pool.list(h.pool.item(ty)).len() {
        let part = h.pool.list(h.pool.item(ty))[checked i]
        if !has_trait(&h, s, of, part, &seen)? { return Ok(false) }
    }
    Ok(true)
}

pub fn is_simd_elem(ty: u32) -> bool {
    ty >= check_types.I8 && ty <= check_types.F64 && ty != check_types.I128 && ty != check_types.ISIZE && ty != check_types.U128 && ty != check_types.USIZE
}

// The operators of numbers, `bool` and `char`, which have no impl.
fn built_in_has(lang: u32, ty: u32) -> bool {
    let is_float = ty == check_types.F32 || ty == check_types.F64
    let is_int = ty >= check_types.I8 && !is_float
    if lang == names.EQ || lang == names.ORD { return true }
    if lang >= names.ADD && lang <= names.REM { return is_int || is_float }
    if lang >= names.BIT_AND && lang <= names.NOT { return is_int || ty == check_types.BOOL }
    if lang == names.SHL || lang == names.SHR { return is_int }
    lang == names.NEG && (is_float || (ty >= check_types.I8 && ty <= check_types.ISIZE))
}

fn is_copy(inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
    check_whole(h, ty)?
    match h.is_copy(s, ty) {
        Answer.Yes => Ok(true),
        Answer.Unknown => Err(Fail.Open),
        // A parameter without `Copy` may stand for a type that owns something.
        _ => Ok(false),
    }
}

// Fails if the fields of a type in it are being looked at now. Rust asks then too, and again at the end.
fn check_whole(h: Heads, ty: u32) -> Result[(), Fail] {
    if h.is_in_progress(ty) { Err(Fail.Open) } else { Ok(()) }
}

// A view that may write: a second one of the same place is no copy.
pub fn is_exclusive(inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
    let item = h.pool.item(ty)
    match item.kind {
        Kind.SliceMut => return Ok(true),
        Kind.Closure => return Ok(true),
        Kind.Array => return is_exclusive(&h, s, item.a),
        Kind.Tuple => {}
        Kind.Declared => {}
        _ => return Ok(false),
    }
    if item.kind == Kind.Tuple || h.decls.rows[checked item.row()].kind == NodeKind.Enum {
        for i in 0..h.pool.list(item).len() {
            let part = h.pool.list(item)[checked i]
            if is_exclusive(&h, s, part)? { return Ok(true) }
        }
        return Ok(false)
    }
    let lang = h.lang(s, item.row()).0
    if lang == names.MUT_ELEM || lang == names.SLICE_MUT_ITER || lang == names.MAP_ITER_MUT { return Ok(true) }
    for i in 0..h.fields_of(s, ty)? {
        let field = h.field(s, ty, i)?
        if h.pool.item(field).kind != Kind.Ptr && is_exclusive(&h, s, field)? { return Ok(true) }
    }
    Ok(false)
}

// Whether a use of a variable of the type can leave its value there.
pub fn copies(inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
    match h.is_copy(s, ty) {
        Answer.Yes => Ok(!holds_exclusive(&h, s, ty)?),
        Answer.Unknown => Err(Fail.Open),
        _ => Ok(false),
    }
}

// Whether a value of the type is the only one that may change something, so that it cannot be copied into a closure. A closure is one
// if it took such a value.
pub fn holds_exclusive(inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
    if h.pool.item(ty).kind == Kind.InoutPlace { return Ok(true) }
    if h.pool.item(ty).kind != Kind.Closure { return Ok(h.is_second_class(s, ty)? && is_exclusive(&h, s, ty)?) }
    let taken = match h.closure(s, ty) {
        Some(info) => info.taken,
        None => return Err(Fail.Open),
    }
    for i in 0..h.pool.list(h.pool.item(taken)).len() {
        let part = h.pool.list(h.pool.item(taken))[checked i]
        if holds_exclusive(&h, s, part)? { return Ok(true) }
    }
    Ok(false)
}

// `Sendable` or `Sync`: from the `unsafe impl`, or if everything in the type has it.
fn has_marker(inout h: Heads, s: Sources, of: RowId, lang: u32, ty: u32, inout seen: List[u64]) -> Result[bool, Fail] {
    let item = h.pool.item(ty)
    match item.kind {
        Kind.Fixed => return Ok(ty != check_types.STR),
        Kind.Simd => return Ok(true),
        Kind.Mask => return Ok(true),
        Kind.CFnType => return Ok(true),
        Kind.FnItem => return Ok(true),
        Kind.BoxedFn => return Ok(item.a & (if lang == names.SYNC { SYNC_MARK } else { SENDABLE_MARK }) != 0),
        Kind.Tuple => return all_have(&h, s, of, ty, &seen),
        Kind.Array => return has_trait(&h, s, of, item.a, &seen),
        Kind.Declared => {}
        _ => return Ok(false),
    }
    let (name, is_second) = h.lang(s, item.row())
    if is_second || (lang == names.SYNC && name == names.UNSAFE_CELL) { return Ok(false) }
    if is_seen(of, ty, &seen) { return Ok(true) }
    match impl_applies(&h, s, of, ty, &seen)? {
        Some(found) => return Ok(found),
        None => {}
    }
    // The region may be gone, or in use, on the other thread.
    if h.has_flag(s, item.row(), names.REGION_REF) { return Ok(false) }
    check_whole(h, ty)?
    for i in 0..h.fields_of(s, ty)? {
        let field = h.field(s, ty, i)?
        if !has_trait(&h, s, of, field, &seen)? { return Ok(false) }
    }
    Ok(true)
}

// Whether an `unsafe impl` gives the type the marker, whatever is in it.
pub fn vouches(inout h: Heads, s: Sources, of: RowId, ty: u32) -> Result[bool, Fail] {
    var seen = List[u64].new()
    Ok(impl_applies(&h, s, of, ty, &seen)?.unwrap_or(false))
}

// Whether the bounds of the impl for the type hold, or `None` without an impl.
fn impl_applies(inout h: Heads, s: Sources, of: RowId, ty: u32, inout seen: List[u64]) -> Result[Option[bool], Fail] {
    let item = h.pool.item(ty)
    let parts = if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 }
    let head = impls.head_of(item, parts)
    if head == NONE { return Ok(None) }
    let lang = h.lang(s, of).0
    if impls.is_of_unit(h.std_trait(of), ty) { return Ok(Some(true)) }
    if item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(of), head) {
        if lang == names.ORD {
            let eq = h.decls.std_item(names.EQ)
            if !all_have(&h, s, eq, ty, &seen)? { return Ok(Some(false)) }
        }
        return Ok(Some(all_have(&h, s, of, ty, &seen)?))
    }
    let imp = h.impls.of_trait(of, head)
    if imp == NO_ROW { return if h.impls.is_open(of, head) { Err(Fail.Open) } else { Ok(None) } }
    // The type itself, if it derives the trait. Then each type parameter has to have the trait too.
    let is_derived = heads.is_type(h.decls.rows[checked imp].kind)
    let at = h.spot(s, imp)
    let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
    var number = 0usize
    for g in 0..count {
        let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
        if generic.kind == NodeKind.AssocBound { continue }
        let arg = arg_of(h, ty, number)
        number += 1
        if generic.kind != NodeKind.Generic { continue }
        if arg == NONE { return Err(Fail.Open) }
        for b in 0..s.file(at.which).tree.number(at.part, generic.b) {
            let row = h.look_up(h.decls.module(h.decls.rows[checked imp]), s.file(at.which).tree.number(at.part, generic.b + 1 + b), true)
            if row.0 == NO_ROW || !row.1 || !has_trait(&h, s, row.0, arg, &seen)? { return Ok(Some(false)) }
        }
        if is_derived {
            let eq = h.decls.std_item(names.EQ)
            if (lang == names.ORD && !has_trait(&h, s, eq, arg, &seen)?) || !has_trait(&h, s, of, arg, &seen)? { return Ok(Some(false)) }
        }
    }
    Ok(Some(true))
}

// Type argument `number` of a type or function, for the type parameters of its declaration or of an impl for it.
pub fn arg_of(h: Heads, ty: u32, number: usize) -> u32 {
    let item = h.pool.item(ty)
    if item.kind == Kind.Declared || item.kind == Kind.Tuple || item.kind == Kind.FnItem {
        let list = h.pool.list(item)
        return if number < list.len() { list[number] } else { NONE }
    }
    if number == 0 { item.a } else { item.b }
}

fn param_has(inout h: Heads, s: Sources, of: RowId, lang: u32, ty: u32, inout seen: List[u64]) -> Result[bool, Fail] {
    if h.any_bound(s, ty, fn(row: RowId) -> bool => row == of) { return Ok(true) }
    if h.any_bound(s, ty, fn(row: RowId) -> bool => h.lang(s, row).0 == names.SIMD_ELEM) {
        // It is one of ten types. Which of them the other bounds allow is not looked at.
        for elem in check_types.I8..check_types.F64 + 1 { if is_simd_elem(elem) && !has_trait(&h, s, of, elem, &seen)? { return Err(Fail.Open) } }
        return Ok(true)
    }
    Ok(lang == names.CLONE && h.any_bound(s, ty, fn(row: RowId) -> bool => h.lang(s, row).0 == names.COPY))
}
