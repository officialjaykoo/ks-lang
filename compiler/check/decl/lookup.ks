// Which method `x.name()` calls, and what its types are for a type.
//
//     lookup.find(heads, sources, module, ty, name)      // for a call that is written in `module`
//     lookup.own(heads, module, head, name)             // the method or function of the type itself, or `NONE`
//     lookup.of_trait(heads, sources, of, ty, name)      // the same in one trait, which operators and `for` use
//     lookup.push_types(&heads, sources, method, ty, &types)
//
// The methods of the package come first, then those of the packages that it needs, and then those of std: a new one there changes nothing.
// In each of the three, those of the type itself come before those of its traits. Methods of other packages are not seen, except those that a
// type has from its own package. Std knows only its own. A type parameter has the methods of its bounds.

use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.decl.impls
use check.ty.substs.Subst
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy)
pub type Method {
    // In an impl, or in the trait if it is derived or the default one.
    pub row: RowId,
    // `NO_ROW` for a method of the type itself.
    pub of: RowId,
    // The impl, the type if it derives the trait, or `NO_ROW` for tuples and type parameters.
    pub imp: RowId,
    // The arguments for its own type parameters, as a tuple, or `NONE`.
    pub own: u32,
}

@derive(Copy)
pub enum Found {
    Nothing,
    One(Method),
    // Several traits have it: this one and others.
    Several(Method),
}

pub fn find(h: Heads, s: Sources, module: ModuleId, ty: u32, name: u32) -> Result[Found, Fail] {
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    let id = if head == NONE { NO_ROW } else { own(h, module, head, name) }
    // Only traits that are nearer than this come first.
    var limit = decls.FAR
    if id != NO_ROW {
        let row = h.decls.rows[checked id]
        let of = h.decls.module(row)
        // A private one of another module only stands for its error.
        let is_private = module != STD && of != module && row.flags & decls.PUB == 0
        limit = if is_private { decls.OF_STD } else { h.decls.distance(module, of) }
        // Its type is there, so its package is too.
        if limit == decls.FAR { limit = decls.NEEDED }
        if limit == decls.OWN { return Ok(Found.One(Method(row: id, of: NO_ROW, imp: row.owner, own: NONE))) }
    }
    let is_param = item.kind == Kind.Param || item.kind == Kind.Member
    if head == NONE && !is_param { return Ok(Found.Nothing) }

    var (found, nearest, count) = (NO_ROW, limit, 0usize)
    var link = h.impls.first_of_traits(name)
    while link != NONE {
        let member = h.impls.row(link)
        link = h.impls.next(link)
        let row = h.decls.rows[checked member]
        if row.kind != NodeKind.Fn { continue }
        var distance = h.decls.distance(module, h.decls.module(row))
        if is_param && module != STD && distance == decls.FAR { distance = decls.NEEDED }
        if distance >= limit || distance > nearest { continue }
        if distance == decls.OF_STD && h.decls.rows[checked row.owner].flags & decls.PUB == 0 { continue }
        if is_param {
            if !h.any_bound(s, ty, fn(bound: RowId) -> bool => bound == row.owner) { continue }
        } else if h.impls.of_trait(row.owner, head) == NO_ROW && !(item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(row.owner), head)) && !impls.is_of_unit(h.std_trait(row.owner), ty) {
            if h.impls.is_open(row.owner, head) { return Err(Fail.Open) }
            continue
        }
        if distance < nearest { count = 0 }
        nearest = distance
        count += 1
        // The first one, whatever the order in the list is.
        if count == 1 || row.owner < found { found = row.owner }
    }
    if count == 0 { return Ok(if id != NO_ROW { Found.One(Method(row: id, of: NO_ROW, imp: h.decls.rows[checked id].owner, own: NONE)) } else { Found.Nothing }) }
    let method = if is_param { Some(Method(row: h.method_of(found, name), of: found, imp: NO_ROW, own: NONE)) } else { of_trait(h, s, found, ty, name) }
    match method {
        Some(one) => Ok(if count == 1 { Found.One(one) } else { Found.Several(one) }),
        // It is missing in the impl, which is an error there.
        None => Err(Fail.Open),
    }
}

// Whether a call in `module` can know a method of an `impl Type` in the module `of`. A package that adds one to a foreign type has it for itself.
pub fn is_seen(h: Heads, module: ModuleId, of: ModuleId, head: u32) -> bool {
    let distance = h.decls.distance(module, of)
    if distance == decls.OWN || distance == decls.OF_STD { return true }
    module != STD && impls.is_row(head) && h.decls.distance(of, h.decls.module(h.decls.rows[checked impls.row_of(head)])) == decls.OWN
}

// The method of an `impl Type`: one of the module, else of its package, else of that of the type; the first that `module` may call.
pub fn own(h: Heads, module: ModuleId, head: u32, name: u32) -> RowId {
    var (found, best) = (NO_ROW, 0u32)
    var link = h.impls.first(head, name)
    while link != NONE {
        let id = h.impls.row(link)
        link = h.impls.next(link)
        let row = h.decls.rows[checked id]
        let of = h.decls.module(row)
        if row.kind != NodeKind.Fn || !is_seen(h, module, of, head) { continue }
        let is_visible = of == module || row.flags & decls.PUB != 0
        let rank = (if is_visible { 0u32 } else { 4u32 }) + (if of == module { 0u32 } else if of == STD { 3u32 } else if h.decls.distance(module, of) == decls.OWN { 1u32 } else { 2u32 })
        if found == NO_ROW || rank < best || (rank == best && id < found) {
            found = id
            best = rank
        }
    }
    found
}

// The method of a trait for a type that has it: that of the impl, or the default one.
pub fn of_trait(h: Heads, s: Sources, of: RowId, ty: u32, name: u32) -> Option[Method] {
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    if head == NONE { return None }
    let wanted = h.method_of(of, name)
    let imp = h.impls.of_trait(of, head)
    if imp == NO_ROW {
        let is_there = (item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(of), head)) || impls.is_of_unit(h.std_trait(of), ty)
        return if is_there { Some(Method(row: wanted, of: of, imp: NO_ROW, own: NONE)) } else { None }
    }
    if heads.is_type(h.decls.rows[checked imp].kind) { return Some(Method(row: wanted, of: of, imp: imp, own: NONE)) }
    let own = h.method_of(imp, name)
    if own != NO_ROW { return Some(Method(row: own, of: of, imp: imp, own: NONE)) }
    let at = h.spot(s, wanted)
    if s.file(at.which).tree.number(at.part, at.decl.b + 3) == NONE { None } else { Some(Method(row: wanted, of: of, imp: imp, own: NONE)) }
}

// The types of a method for a `Self`: the result, then the parameters. Without `own` its own type parameters stay.
pub fn push_types(inout h: Heads, s: Sources, method: Method, ty: u32, inout all: List[u32]) -> Result[(), Fail] {
    let state = h.ask(s, method.row)
    if state == State.Wrong { return Err(Fail.Reported) }
    if state != State.Right && state != State.NoViews && state != State.Needs { return Err(Fail.Open) }
    let by = subst(h, method, ty)
    for i in 0..h.of(method.row).len() {
        let made = h.put(s, h.of(method.row)[checked i], by)?
        all.push(made)
    }
    Ok(())
}

// What stands for the parameters in the types of a method for a `Self`.
pub fn subst(h: Heads, method: Method, ty: u32) -> Subst {
    Subst(
        module: h.decls.module(h.decls.rows[checked method.row]), row: method.imp, of: ty, of_trait: method.of, this: ty,
        imp: NO_ROW, method: if method.own == NONE { NO_ROW } else { method.row }, other: NONE, own: method.own,
    )
}

// All callable methods (inherent + trait + derived + type-param bounds) on value type `ty` visible from `module`.
// Used by LSP completion; not called during normal compilation.
pub fn all_methods_for(h: Heads, s: Sources, module: ModuleId, ty: u32) -> List[RowId] {
    var out = List[RowId].new()
    var seen_names = Set[u32].new()
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    let is_param = item.kind == Kind.Param || item.kind == Kind.Member
    if head == NONE && !is_param { return out }

    let n_rows = h.decls.rows.len()
    // 1. Inherent methods from `impl Type` blocks (matched strictly by `head`, never by type name string).
    if head != NONE {
        for i in 0..n_rows {
            let rid = RowId(n: i.wrapping_to_u32())
            let row = h.decls.rows[checked rid]
            if row.kind != NodeKind.Fn || row.name == NONE || row.owner == NO_ROW { continue }
            if h.decls.rows[checked row.owner].kind != NodeKind.Impl { continue }
            if own(h, module, head, row.name) != rid { continue }
            let of = h.decls.module(row)
            if of != module && (row.flags & decls.PUB) == 0 { continue }
            if seen_names.insert(row.name) {
                out.push(rid)
            }
        }
    }

    // 2. Trait methods (explicit trait impls, `@derive` traits, tuple/unit std traits, and type-param bounds).
    for i in 0..n_rows {
        let tr = RowId(n: i.wrapping_to_u32())
        let trow = h.decls.rows[checked tr]
        if trow.kind != NodeKind.Trait { continue }
        let tmod = h.decls.module(trow)
        var dist = h.decls.distance(module, tmod)
        if is_param && module != STD && dist == decls.FAR { dist = decls.NEEDED }
        if dist == decls.FAR { continue }
        if dist == decls.OF_STD && (trow.flags & decls.PUB) == 0 { continue }
        let has_trait = if is_param {
            h.any_bound(s, ty, fn(bound: RowId) -> bool => bound == tr)
        } else {
            h.impls.of_trait(tr, head) != NO_ROW || (item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(tr), head)) || impls.is_of_unit(h.std_trait(tr), ty)
        }
        if !has_trait { continue }

        let at = h.spot(s, tr)
        let mcnt = at.part.members.to_usize()
        for mi in 0..mcnt {
            let m_idx = i + 1 + mi
            if m_idx >= n_rows { break }
            let mrid = RowId(n: m_idx.wrapping_to_u32())
            let mrow = h.decls.rows[checked mrid]
            if mrow.kind != NodeKind.Fn || mrow.name == NONE { continue }
            if !seen_names.insert(mrow.name) { continue }
            if is_param {
                out.push(mrid)
            } else {
                match of_trait(h, s, tr, ty, mrow.name) {
                    Some(m) => out.push(m.row),
                    None => out.push(mrid),
                }
            }
        }
    }
    out
}

// All callable associated functions on type row `trow` visible from `module` (inherent + implemented traits).
pub fn all_assoc_fns_for(h: Heads, s: Sources, module: ModuleId, trow: RowId) -> List[RowId] {
    var out = List[RowId].new()
    var seen_names = Set[u32].new()
    let head = trow.n
    let n_rows = h.decls.rows.len()

    for i in 0..n_rows {
        let rid = RowId(n: i.wrapping_to_u32())
        let row = h.decls.rows[checked rid]
        if row.kind != NodeKind.Fn || row.name == NONE || row.owner == NO_ROW { continue }
        if h.decls.rows[checked row.owner].kind != NodeKind.Impl { continue }
        if own(h, module, head, row.name) != rid { continue }
        let of = h.decls.module(row)
        if of != module && (row.flags & decls.PUB) == 0 { continue }
        if seen_names.insert(row.name) {
            out.push(rid)
        }
    }

    for i in 0..n_rows {
        let tr = RowId(n: i.wrapping_to_u32())
        let tr_row = h.decls.rows[checked tr]
        if tr_row.kind != NodeKind.Trait { continue }
        let tmod = h.decls.module(tr_row)
        let dist = h.decls.distance(module, tmod)
        if dist == decls.FAR { continue }
        if dist == decls.OF_STD && (tr_row.flags & decls.PUB) == 0 { continue }
        let imp = h.impls.of_trait(tr, head)
        if imp == NO_ROW { continue }

        let at = h.spot(s, tr)
        let mcnt = at.part.members.to_usize()
        for mi in 0..mcnt {
            let m_idx = i + 1 + mi
            if m_idx >= n_rows { break }
            let mrid = RowId(n: m_idx.wrapping_to_u32())
            let mrow = h.decls.rows[checked mrid]
            if mrow.kind != NodeKind.Fn || mrow.name == NONE { continue }
            if !seen_names.insert(mrow.name) { continue }
            let resolved = if heads.is_type(h.decls.rows[checked imp].kind) {
                mrid
            } else {
                let own_m = h.method_of(imp, mrow.name)
                if own_m != NO_ROW { own_m } else { mrid }
            }
            out.push(resolved)
        }
    }
    out
}
