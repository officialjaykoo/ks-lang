//! Which functions leave the lengths in what they get with `inout`.
//!
//! A caller only knows the types of what it passes. `kept` looks into the bodies, so that a list
//! that a function fills or sorts is still as long afterwards.

use std::collections::{HashMap, HashSet};

use ks_sema::{LangItem, Ty};
use ks_syntax::ParamConv;

use super::bounds::has_len;
use super::facts::{Change, Locals};
use super::soa::type_after;
use super::Cx;
use crate::ir::*;

/// True if `change` leaves every length in the parameter `p`.
fn keeps(change: &Change, p: LocalId, body: &MirBody, cx: Cx<'_>) -> bool {
    let c = match change {
        Change::Field(c) if c.local == p => c,
        change => return !change.is_local(p),
    };
    let mut place = Place::from_local(p, Ty::Unit);
    place.projection = c.fields.iter().map(|f| PlaceElem::Field(*f)).collect();
    // The fields of a list are its length and where the elements are.
    let is_list = |ty: &Ty| {
        has_len(ty, cx.tables) || matches!(ty, Ty::Struct(id) if cx.tables.structs[*id].lang == Some(LangItem::Deque))
    };
    let mut types = (0..=c.fields.len()).map(|n| type_after(&place, n, &body.locals, cx.tables));
    types.all(|ty| ty.is_some_and(|ty| !is_list(ty)))
        && type_after(&place, c.fields.len(), &body.locals, cx.tables)
            .is_some_and(|ty| ty.is_int() || matches!(ty, Ty::Bool | Ty::Char | Ty::F64 | Ty::F32))
}

/// The function and the number of each `inout` parameter that is as long after a call as before,
/// with everything in it. Starts with all of them and takes away those that something changes.
pub fn kept<'b>(bodies: impl Iterator<Item = &'b MirBody>, cx: Cx<'_>) -> HashSet<(usize, usize)> {
    let mut found = HashSet::new();
    let mut open = Vec::new();
    // Who has to look again when a function turns out to change something.
    let mut callers: HashMap<usize, Vec<usize>> = HashMap::new();
    for body in bodies {
        let is_inout = |(_, p): &(usize, &LocalId)| {
            let decl = &body.locals[p.0 as usize];
            decl.conv == Some(ParamConv::Inout) && !decl.ty.is_int()
        };
        let params: Vec<(usize, LocalId)> = body.params.iter().enumerate().filter(is_inout).map(|(i, p)| (i, *p)).collect();
        if params.is_empty() {
            continue;
        }
        found.extend(params.iter().map(|(i, _)| (body.fn_id, *i)));
        for b in &body.blocks {
            if let Some(TerminatorKind::Call { callee: MirCallee::Fn(f), args, .. }) = b.terminator.as_ref().map(|t| &t.kind)
                && args.iter().any(|a| matches!(a, MirArg::Inout(_)))
            {
                callers.entry(*f).or_default().push(open.len());
            }
        }
        open.push((body, Locals::new(body, cx), params));
    }
    let mut todo: Vec<usize> = (0..open.len()).collect();
    while let Some(at) = todo.pop() {
        let (body, locals, params) = &open[at];
        let body: &MirBody = body;
        let mut lost: Vec<usize> = params.iter().filter(|(_, p)| locals.is_shared(*p)).map(|(i, _)| *i).collect();
        let mut look = |change: Change| {
            lost.extend(params.iter().filter(|(_, p)| !keeps(&change, *p, body, cx)).map(|(i, _)| *i));
        };
        for b in &body.blocks {
            b.statements.iter().for_each(|s| locals.statement_changes(&s.kind, &mut look));
            b.terminator.iter().for_each(|t| locals.call_changes(&t.kind, Some(&found), &mut look));
        }
        if lost.is_empty() {
            continue;
        }
        let id = body.fn_id;
        open[at].2.retain(|(i, _)| !lost.contains(i));
        lost.iter().for_each(|i| {
            found.remove(&(id, *i));
        });
        todo.extend(callers.get(&id).into_iter().flatten().filter(|c| !open[**c].2.is_empty()));
    }
    found
}
