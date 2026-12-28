// `@derive(Copy)`: whether all parts of a type with it are `Copy`, and which types need it to make another one `Copy`.
//
//     copies.check(&heads, sources)               // after the signatures, before `heads.check`
//     copies.lacking(&heads, sources, module, ty) // for the fix of an error about a type that is not `Copy`

use base.names
use check.abilities
use check.abilities.Answer
use check.bounds
use check.decls
use check.decls.STD
use check.head_errors.ErrorKind
use check.heads
use check.heads.Fail
use check.heads.Heads
use check.heads.Place
use check.heads.Sources
use check.heads.State
use check.types
use check.types.Kind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

pub fn check(inout h: Heads, s: Sources) {
    let first = if s.std.len() < h.decls.files.len() { h.decls.files[checked s.std.len()].first } else { h.decls.rows.len().wrapping_to_u32() }
    for id in first..h.decls.rows.len().wrapping_to_u32() {
        let row = h.decls.rows[checked id.to_usize()]
        if !heads.is_type(row.kind) || row.flags & decls.WRONG != 0 || !h.derives(s, id, names.COPY) { continue }
        match check_type(&h, s, id) {
            Ok(_) => {}
            Err(Fail.Reported) => h.decls.break_name(id),
            Err(Fail.Open) => h.leave_open(id),
        }
    }
}

fn check_type(inout h: Heads, s: Sources, id: u32) -> Result[(), Fail] {
    if !h.has_known_attributes(s, id) { return Err(Fail.Open) }
    let row = h.decls.rows[checked id.to_usize()]
    let at = h.spot(s, id)
    let place = Place(row: id, module: h.decls.module(row), part: at.part, is_shown: true, is_form: false)
    let drop = h.decls.std_item(names.DROP)
    if h.impls.of_trait(drop, id) != NONE {
        let _ = h.fail(s, place, ErrorKind.CopyDrops, NONE, row.name, NONE, types.ERROR)?
    }
    if h.impls.is_open(drop, id) { return Err(Fail.Open) }
    let any = with_any(&h, s, id)
    let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
    for i in 0..count {
        let node = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + i))
        if row.kind == NodeKind.Type {
            check_part(&h, s, place, at.which, any, node.a, node.b)?
            continue
        }
        let (inner, parts) = s.file(at.which).tree.inside(at.part, node)
        for p in 0..parts {
            let field = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, inner + p))
            check_part(&h, s, place, at.which, any, node.a, field.b)?
        }
    }
    Ok(())
}

// The type with `i64` and 1 for its parameters, which are `Copy`.
fn with_any(inout h: Heads, s: Sources, id: u32) -> u32 {
    let at = h.spot(s, id)
    let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
    let one = h.pool.int(types.USIZE, 1u128)
    h.pool.start()
    for g in 0..count {
        let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
        if generic.kind == NodeKind.Generic { h.pool.push(types.I64) }
        if generic.kind == NodeKind.ComptimeGeneric { h.pool.push(one) }
    }
    h.pool.end(Kind.Declared, id)
}

// `name` is that of the field or variant, and `node` its type.
fn check_part(inout h: Heads, s: Sources, at: Place, which: usize, any: u32, name: u32, node: u32) -> Result[(), Fail] {
    match h.with_args(s, s.file(which), at, node, any) {
        Ok(ty) => {
            let is_copy = match h.is_copy(s, ty) {
                Answer.Yes => true,
                Answer.Unknown => return Err(Fail.Open),
                _ => false,
            }
            if !is_copy || bounds.is_exclusive(&h, s, ty)? { let _ = h.fail(s, at, ErrorKind.NotCopy, node, name, NONE, ty)? }
            Ok(())
        }
        Err(Fail.Open) => Err(Fail.Open),
        Err(Fail.Reported) => {
            // A bound does not hold for `i64`, or the type is wrong, which is found where it is used.
            let quiet = Place(row: at.row, module: at.module, part: at.part, is_shown: false, is_form: false)
            let (of, qualifier) = match h.name_of(s.file(which), at.part, node) {
                Some(written) => written,
                None => return Ok(()),
            }
            let row = match h.find_type(s, quiet, node, of, qualifier) {
                Ok(row) => row,
                Err(Fail.Open) => return Err(Fail.Open),
                Err(Fail.Reported) => return Ok(()),
            }
            // One that is wrong by its bounds may be right with `i64`.
            if !h.is_alone(s, row) && !heads.is_known(h.ask(s, row)) && h.wrong_for(row) == Fail.Open { return Err(Fail.Open) }
            if h.decls.module(h.decls.rows[checked row.to_usize()]) == STD || h.derives(s, row, names.COPY) { return Ok(()) }
            let _ = h.fail(s, at, ErrorKind.PartNotCopy, node, name, of, types.ERROR)?
            Ok(())
        }
    }
}

// The types of the program, all of `module`, that need `@derive(Copy)` so that `ty` is `Copy`. None if that is not enough.
pub fn lacking(inout h: Heads, s: Sources, module: u32, ty: u32) -> Result[List[u32], Fail] {
    var rows = List[u32].new()
    if !owns_nothing(&h, s, ty)? || bounds.is_exclusive(&h, s, ty)? { return Ok(rows) }
    let copyable = h.decls.std_item(names.COPYABLE)
    var all = List[u32].new()
    push_parts(&h, s, ty, &all)?
    var next = 0usize
    while next < all.len() {
        let part = h.pool.item(all[checked next])
        next += 1
        if part.kind != Kind.Declared { continue }
        let row = h.decls.rows[checked part.a.to_usize()]
        if h.decls.module(row) == STD { continue }
        // The type arguments have to be `Copy` too, whether there is a value of them or not.
        for i in 0..h.pool.list(part).len() {
            let arg = h.pool.list(part)[checked i]
            if h.is_value_id(arg) { continue }
            if !owns_nothing(&h, s, arg)? { return Ok(List.new()) }
            push_parts(&h, s, arg, &all)?
        }
        if h.derives(s, part.a, names.COPY) { continue }
        // One that a person wrote would be there twice.
        if !h.derives(s, part.a, names.COPYABLE) {
            if h.impls.is_open(copyable, part.a) { return Err(Fail.Open) }
            if h.impls.of_trait(copyable, part.a) != NONE { return Ok(List.new()) }
        }
        if h.decls.module(row) != module { return Ok(List.new()) }
        if !has(rows, part.a) { rows.push(part.a) }
    }
    Ok(rows)
}

fn has(list: List[u32], number: u32) -> bool {
    for one in list { if one == number { return true } }
    false
}

fn owns_nothing(inout h: Heads, s: Sources, ty: u32) -> Result[bool, Fail] {
    match h.needs_drop(s, ty) {
        Answer.No => Ok(true),
        Answer.Unknown => Err(Fail.Open),
        _ => Ok(false),
    }
}

// `ty` and all types of values in it, each once.
fn push_parts(inout h: Heads, s: Sources, ty: u32, inout all: List[u32]) -> Result[(), Fail] {
    if has(all, ty) { return Ok(()) }
    var next = all.len()
    all.push(ty)
    while next < all.len() {
        let of = all[checked next]
        next += 1
        let item = h.pool.item(of)
        match item.kind {
            Kind.Array => { if !has(all, item.a) { all.push(item.a) } }
            Kind.Tuple => {
                for i in 0..h.pool.list(item).len() {
                    let part = h.pool.list(item)[checked i]
                    if !has(all, part) { all.push(part) }
                }
            }
            Kind.Declared => {
                for i in 0..h.fields_of(s, of)? {
                    let part = h.field(s, of, i)?
                    if !has(all, part) { all.push(part) }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
