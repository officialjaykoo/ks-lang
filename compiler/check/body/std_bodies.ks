// All functions of std as if a program used them, for `compiler/std_bodies_test.ks`: a body of std is only checked where something
// needs it, so a wrong one that no test calls would say nothing.
//
//     h.wants_std = true   // before the check of the bodies
//
// Each function gets the first arguments that are found with which its bounds hold and its body is right: types of std or of the
// program, numbers for values, and a `Box[fn]` for a function. Then its body is made like any other instance. What has no arguments that fit is in `Heads.left_std`.

use base.ids
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.instances
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// How many ways to choose the arguments of one function are tried.
comptime let MOST_TRIED: usize = 20000
// And with how many the body is checked.
comptime let MOST_BODIES: usize = 1000

// Asks for every function of std that has a body.
pub fn want_all(inout c: Checker, inout h: Heads, s: Sources) {
    let types_of = candidates(&h, s)
    var known = Map[u32, bool].new()
    for id in ids.rows(RowId(n: 0), h.decls.first_of_program(s.std.len())) {
        let row = h.decls.rows[checked id]
        if row.kind != NodeKind.Fn || h.decls.module(row) != STD { continue }
        let at = h.spot(s, id)
        if s.file(at.which).tree.number(at.part, at.decl.b + 3) == NONE { continue }
        let state = h.ask(s, id)
        if !heads.is_known(state) {
            h.left_std.push(id)
            continue
        }
        let item = h.own_item(s, id)
        if !h.has_param(item) {
            h.code.wanted.push(item)
            continue
        }
        let count = h.errors.len()
        let found = arguments(&c, &h, s, id, item, types_of, &known)
        h.errors.truncate(count)
        if found == NONE { h.left_std.push(id) } else { h.code.wanted.push(found) }
    }
}

// The types that are tried for a parameter: numbers and text, then all types of std and of the program, with `i64` as their arguments.
fn candidates(inout h: Heads, s: Sources) -> List[u32] {
    var made = List[u32].new()
    made.push(check_types.I64)
    // For an adapter or `fold`, whose functions have no bound.
    let option = declared(&h, h.decls.std_item(names.OPTION), [check_types.I64][..])
    for (result, count) in [(check_types.I64, 1), (check_types.BOOL, 1), (option, 1), (check_types.I64, 2)][..] {
        h.pool.start()
        h.pool.push(result)
        for _ in 0..count { h.pool.push(check_types.I64) }
        made.push(h.pool.end(Kind.BoxedFn, tree.SENDABLE_MARK | tree.SYNC_MARK))
    }
    for ty in [check_types.U8, check_types.F64, check_types.STR, check_types.USIZE][..] { made.push(ty) }
    made.push(declared(&h, h.decls.std_item(names.STRING), List[u32].new()[..]))
    let list = declared(&h, h.decls.std_item(names.LIST), [check_types.I64][..])
    made.push(list)
    h.pool.start()
    h.pool.push(check_types.I64)
    h.pool.push(check_types.I64)
    let pair = h.pool.end(Kind.Tuple, 0)
    var args = List[u32].new()
    for ty in [check_types.I64, list, pair, check_types.I32, check_types.U64, check_types.USIZE, check_types.F64, check_types.F32, check_types.CHAR][..] { args.push(ty) }
    for id in ids.rows(RowId(n: 0), h.decls.end()) {
        let row = h.decls.rows[checked id]
        if !heads.is_type(row.kind) || !heads.is_known(h.ask(s, id)) { continue }
        let own = h.own_type(s, id)
        if h.pool.list(h.pool.item(own)).is_empty() { made.push(own) }
        let count = h.pool.list(h.pool.item(own)).len()
        for arg in args {
            h.pool.start()
            for i in 0..count {
                let param = h.pool.param(id, i.wrapping_to_u32())
                h.pool.push(if h.is_type_arg(s, param) { arg } else { h.pool.int(check_types.USIZE, 4u128) })
            }
            let ty = h.pool.end_row(Kind.Declared, id)
            let at = quiet(h, s, id)
            if count > 0 && h.check_args(s, at, NONE, id, ty).is_err() { continue }
            if !made.contains(ty) { made.push(ty) }
        }
    }
    made
}

fn declared(inout h: Heads, row: RowId, args: Slice[u32]) -> u32 {
    h.pool.start()
    for arg in args { h.pool.push(arg) }
    h.pool.end_row(Kind.Declared, row)
}

fn listed(h: Heads, id: u32) -> List[u32] {
    var made = List[u32].new()
    made.extend_from_slice(h.pool.list(h.pool.item(id)))
    made
}

fn quiet(h: Heads, s: Sources, row: RowId) -> Place {
    Place(row: row, module: STD, part: h.spot(s, row).part, is_shown: false, is_form: false)
}

// The function with arguments that its bounds and those around it allow, or `NONE`. Std does not write down all that it needs, so
// the first ones with which the body is right are taken, and else the first ones, for the error.
fn arguments(inout c: Checker, inout h: Heads, s: Sources, id: RowId, own: u32, types_of: List[u32], inout known: Map[u32, bool]) -> u32 {
    let owner = h.decls.rows[checked id].owner
    let params = listed(h, own)
    let functions = h.fn_params(s, id).to_usize()
    let first_fn = params.len() - functions
    // Which candidates each parameter can have, by its own bounds.
    var choices = List[List[u32]].new()
    for param in params[checked ..first_fn] {
        var fits = List[u32].new()
        if h.has_param(param) && !h.is_type_arg(s, param) {
            let ty = h.type_of_values(s, h.pool.item(param)).unwrap_or(check_types.USIZE)
            if ty == check_types.BOOL { fits.push(check_types.TRUE) } else { for value in [16u128, 32, 4, 1, 0, 8][..] { fits.push(h.pool.int(ty, value)) } }
        } else {
            for ty in types_of { if fits_alone(&h, s, param, ty) { fits.push(ty) } }
        }
        if fits.is_empty() { return NONE }
        choices.push(move fits)
    }
    var first = NONE
    // First with a few for each parameter, so that all of them change.
    for most in [6usize, MOST_TRIED][..] {
        var at = List[usize].filled(first_fn, 0)
        var bodies = 0usize
        for _ in 0..MOST_TRIED {
            h.pool.start()
            for (i, k) in at.iter().enumerate() { h.pool.push(choices[checked i][checked k]) }
            for param in params[checked first_fn..] { h.pool.push(param) }
            let item = h.pool.end_row(Kind.FnItem, id)
            let found = with_functions(&h, s, id, owner, item, params.len(), first_fn)
            if found != NONE {
                if is_right(&c, &h, s, found, &known) { return found }
                if first == NONE { first = found }
                bodies += 1
                if bodies == MOST_BODIES { break }
            }
            // The next choice, the first parameter first: what the others are often comes from it.
            var i = 0usize
            while i < first_fn {
                at[checked i] += 1
                if at[checked i] < choices[checked i].len().min(most) { break }
                at[checked i] = 0
                i += 1
            }
            if i == first_fn { break }
        }
    }
    first
}

// Whether the body is right, and all that it calls.
fn is_right(inout c: Checker, inout h: Heads, s: Sources, item: u32, inout known: Map[u32, bool]) -> bool {
    match known.get(item) {
        Some(found) => return found,
        None => {}
    }
    // One that calls itself is as right as the rest.
    let _ = known.insert(item, true)
    let of = match instances.of_item(&h, s, item) {
        Some(of) => of,
        // The compiler makes it.
        None => return true,
    }
    let (errors, of_heads) = (c.errors.len(), h.errors.len())
    let made = c.again(&h, s, of.0, of.1, true, false)
    var found = c.errors.len() == errors && h.errors.len() == of_heads
    c.errors.truncate(errors)
    h.errors.truncate(of_heads)
    match made {
        Some(body) => { for callee in body.called().into_iter() { if found && !h.has_param(callee) { found = is_right(&c, &h, s, callee, &known) } } }
        None => { found = false }
    }
    let _ = known.insert(item, found)
    found
}

// Whether the type has all traits that the parameter has to have.
fn fits_alone(inout h: Heads, s: Sources, param: u32, ty: u32) -> bool {
    let item = h.pool.item(param)
    if item.b == check_types.SELF && h.decls.rows[checked item.row()].kind == NodeKind.Trait { return bounds.implements(&h, s, item.row(), ty).unwrap_or(false) }
    let at = h.spot(s, item.row())
    let id = h.generic(s.file(at.which), at, item.b)
    // One of `io: Io`.
    if id == NONE { return bounds.implements(&h, s, h.decls.std_item(names.IO), ty).unwrap_or(false) }
    let generic = s.file(at.which).tree.node(at.part, id)
    for b in 0..s.file(at.which).tree.number(at.part, generic.b) {
        let (bound, _) = h.look_up(STD, s.file(at.which).tree.number(at.part, generic.b + 1 + b), true)
        if bound == NO_ROW || !bounds.implements(&h, s, bound, ty).unwrap_or(false) { return false }
    }
    true
}

// The function with a `Box[fn]` for each parameter that is a function, if the bounds hold.
fn with_functions(inout h: Heads, s: Sources, id: RowId, owner: RowId, item: u32, count: usize, first: usize) -> u32 {
    var made = item
    for i in first..count {
        let sig = h.callable_of(s, h.pool.list(h.pool.item(made))[checked i])
        if sig == NONE { return NONE }
        let by = h.by_item(s, made)
        let put = match h.put(s, sig, by) {
            Ok(put) => put,
            Err(_) => return NONE,
        }
        if h.has_param(put) { return NONE }
        let boxed = h.with_args_of(Kind.BoxedFn, tree.SENDABLE_MARK | tree.SYNC_MARK, put)
        let before = listed(h, made)
        h.pool.start()
        for (k, arg) in before.iter().enumerate() { h.pool.push(if k == i { boxed } else { arg }) }
        made = h.pool.end_row(Kind.FnItem, id)
    }
    let by = h.by_item(s, made)
    if (owner == NO_ROW || by.own != NONE) && h.check_args_of(s, quiet(h, s, id), NONE, id, if owner == NO_ROW { made } else { by.own }, by).is_err() { return NONE }
    if owner != NO_ROW && h.decls.rows[checked owner].kind != NodeKind.Trait && h.check_args_of(s, quiet(h, s, owner), NONE, owner, made, by).is_err() { return NONE }
    // With another method for the type, that would be checked and not this one.
    match instances.of_item(&h, s, made) {
        Some(of) => if of.0 == id { made } else { NONE },
        None => NONE,
    }
}
