// Which method `x.name()` calls, and what its types are for a type.
//
//     lookup.find(heads, sources, module, ty, name)      // for a call that is written in `module`
//     lookup.own(heads, module, head, name)             // the method or function of the type itself, or `NONE`
//     lookup.of_trait(heads, sources, of, ty, name)      // the same in one trait, which operators and `for` use
//     lookup.push_types(&heads, sources, method, ty, &types)
//
// The methods of the type itself come first, and those of the program before those of std, so that a new one in std changes
// no program. Then come the traits that the type has, with those of the program first again, and even before the methods of the type
// that are of std. Std knows only its own. A type parameter has the methods of its bounds.

use check.decls
use check.decls.STD
use check.heads
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.heads.State
use check.impls
use check.substs.Subst
use check.types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy)
pub type Method {
    // In an impl, or in the trait if it is derived or the default one.
    pub row: u32,
    // `NONE` for a method of the type itself.
    pub of: u32,
    // The impl, the type if it derives the trait, or `NONE` for tuples and type parameters.
    pub imp: u32,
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

pub fn find(h: Heads, s: Sources, module: u32, ty: u32, name: u32) -> Result[Found, Fail] {
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    let id = if head == NONE { NONE } else { own(h, module, head, name) }
    // Whether a trait of the program would come first.
    var gives_way = false
    if id != NONE {
        let row = h.decls.rows[checked id.to_usize()]
        gives_way = module != STD && (h.decls.module(row) == STD || (h.decls.module(row) != module && row.flags & decls.PUB == 0))
        if !gives_way { return Ok(Found.One(Method(row: id, of: NONE, imp: row.owner, own: NONE))) }
    }
    let is_param = item.kind == Kind.Param || item.kind == Kind.Member
    if head == NONE && !is_param { return Ok(Found.Nothing) }

    var (found, is_std, count) = (NONE, true, 0usize)
    var link = h.impls.first_of_traits(name)
    while link != NONE {
        let member = h.impls.row(link)
        link = h.impls.next(link)
        let row = h.decls.rows[checked member.to_usize()]
        if row.kind != NodeKind.Fn { continue }
        let of_std = h.decls.module(row) == STD
        if of_std && module != STD && h.decls.rows[checked row.owner.to_usize()].flags & decls.PUB == 0 { continue }
        if (!of_std && module == STD) || (of_std && (!is_std || gives_way)) { continue }
        if is_param {
            if !h.any_bound(s, ty, fn(bound: u32) -> bool => bound == row.owner) { continue }
        } else if h.impls.of_trait(row.owner, head) == NONE && !(item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(row.owner), head)) {
            if h.impls.is_open(row.owner, head) { return Err(Fail.Open) }
            continue
        }
        if is_std && !of_std { count = 0 }
        is_std = of_std
        count += 1
        // The first one, whatever the order in the list is.
        if count == 1 || row.owner < found { found = row.owner }
    }
    if count == 0 { return Ok(if gives_way { Found.One(Method(row: id, of: NONE, imp: h.decls.rows[checked id.to_usize()].owner, own: NONE)) } else { Found.Nothing }) }
    let method = if is_param { Some(Method(row: h.method_of(found, name), of: found, imp: NONE, own: NONE)) } else { of_trait(h, s, found, ty, name) }
    match method {
        Some(one) => Ok(if count == 1 { Found.One(one) } else { Found.Several(one) }),
        // It is missing in the impl, which is an error there.
        None => Err(Fail.Open),
    }
}

// The method of an `impl Type`: one of the module, else of the program, else of std; the first that `module` may call.
pub fn own(h: Heads, module: u32, head: u32, name: u32) -> u32 {
    var (found, best) = (NONE, 0u32)
    var link = h.impls.first(head, name)
    while link != NONE {
        let id = h.impls.row(link)
        link = h.impls.next(link)
        let row = h.decls.rows[checked id.to_usize()]
        let of = h.decls.module(row)
        if row.kind != NodeKind.Fn || (module == STD && of != STD) { continue }
        let is_visible = of == module || row.flags & decls.PUB != 0
        let rank = (if is_visible { 0u32 } else { 4u32 }) + (if of == STD { 2u32 } else { 0u32 }) + (if of == module { 0u32 } else { 1u32 })
        if found == NONE || rank < best || (rank == best && id < found) {
            found = id
            best = rank
        }
    }
    found
}

// The method of a trait for a type that has it: that of the impl, or the default one.
pub fn of_trait(h: Heads, s: Sources, of: u32, ty: u32, name: u32) -> Option[Method] {
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    if head == NONE { return None }
    let wanted = h.method_of(of, name)
    let imp = h.impls.of_trait(of, head)
    if imp == NONE {
        let is_there = item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(of), head)
        return if is_there { Some(Method(row: wanted, of: of, imp: NONE, own: NONE)) } else { None }
    }
    if heads.is_type(h.decls.rows[checked imp.to_usize()].kind) { return Some(Method(row: wanted, of: of, imp: imp, own: NONE)) }
    let own = h.method_of(imp, name)
    if own != NONE { return Some(Method(row: own, of: of, imp: imp, own: NONE)) }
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
        module: h.decls.module(h.decls.rows[checked method.row.to_usize()]), row: method.imp, of: ty, of_trait: method.of, this: ty,
        imp: NONE, method: if method.own == NONE { NONE } else { method.row }, other: NONE, own: method.own,
    )
}
