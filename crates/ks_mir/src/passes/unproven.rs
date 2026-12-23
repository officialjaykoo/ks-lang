//! The accesses that need a runtime check because nothing proves them (`ksc check --unproven`).
//!
//! Looks at bodies without copies of loops (`versioning`): those copies drop a check only if a
//! guard passes, which is not a proof. What is missing is written with the names of the program.

use ks_sema::{HirModule, LangItem, LenEffect, Ty};
use ks_syntax::Span;

use super::bounds::{for_each_call_check, for_each_index, for_each_range, goal, why_unchecked, Prover};
use super::cfg::Cfg;
use super::facts::{whole_local, Facts, State};
use super::soa::type_after;
use super::Cx;
use crate::ir::*;
use crate::pretty::binop_str;

/// An expression that is longer than this many steps is cut off.
const MAX_DEPTH: usize = 6;

/// The note where the prover stopped, so that a fact may be there that it did not find.
const LIMIT: &str = "the prover gave up: this function takes too much work";

/// An access that is checked when the program runs.
#[derive(Debug, Clone)]
pub struct UnprovenAccess {
    pub fn_id: usize,
    pub span: Span,
    /// `index`, `slice`, `simd` or `call`.
    pub kind: &'static str,
    /// What no facts prove.
    pub missing: String,
    /// Why the prover cannot even look for it, or that it stopped. Without this, a fact is missing.
    pub note: Option<&'static str>,
    /// The program says `checked` there.
    pub is_meant: bool,
}

/// Where a local gets its only value.
#[derive(Clone, Copy)]
enum Def<'a> {
    None,
    Value(&'a Rvalue),
    Call(&'a MirCallee, &'a [MirArg]),
    Many,
}

/// Writes values as the program does.
struct Names<'a> {
    hir: &'a HirModule,
    body: &'a MirBody,
    defs: Vec<Def<'a>>,
}

impl<'a> Names<'a> {
    fn new(hir: &'a HirModule, body: &'a MirBody) -> Self {
        let mut defs = vec![Def::None; body.locals.len()];
        let mut define = |p: &Place, new: Def<'a>| {
            let d = &mut defs[p.local.0 as usize];
            *d = if matches!(d, Def::None) && p.projection.is_empty() { new } else { Def::Many };
        };
        for b in &body.blocks {
            for s in &b.statements {
                if let StatementKind::Assign(p, rv) = &s.kind {
                    define(p, Def::Value(rv));
                }
            }
            if let Some(TerminatorKind::Call { callee, args, destination: Some(d), .. }) = b.terminator.as_ref().map(|t| &t.kind) {
                define(d, Def::Call(callee, args));
            }
        }
        Self { hir, body, defs }
    }

    fn local(&self, id: LocalId, depth: usize) -> String {
        if let Some(name) = &self.body.locals[id.0 as usize].name {
            return name.clone();
        }
        if depth > MAX_DEPTH {
            return "..".into();
        }
        let value = |op: &Operand| self.operand(op, depth + 1);
        match self.defs[id.0 as usize] {
            Def::Value(Rvalue::Use(op) | Rvalue::Cast { operand: op, .. }) => value(op),
            Def::Value(Rvalue::BinaryOp { op, lhs, rhs, .. }) => {
                let side = |op: &Operand| {
                    let text = value(op);
                    if text.contains(' ') { format!("({text})") } else { text }
                };
                format!("{} {} {}", side(lhs), binop_str(*op), side(rhs))
            }
            Def::Value(Rvalue::ContainerLen(p)) => format!("{}.len()", self.place(p, depth + 1)),
            Def::Value(Rvalue::Ref { place, .. }) => self.place(place, depth + 1),
            Def::Call(MirCallee::Fn(f), args) => {
                let on = args.first().map(|a| match a {
                    MirArg::Operand(op) => value(op),
                    MirArg::Inout(p) => self.place(p, depth + 1),
                });
                match on {
                    Some(on) if self.hir.len_fns.get(f).is_some_and(|len| !len.is_empty) => format!("{on}.len()"),
                    // A view of a list has the length of the list.
                    Some(on) if self.hir.len_effects.get(f) == Some(&LenEffect::View) => on,
                    _ => format!("{}(..)", self.hir.functions[*f].name),
                }
            }
            _ => "..".into(),
        }
    }

    fn place(&self, p: &Place, depth: usize) -> String {
        let tables = self.hir.tables();
        let mut out = self.local(p.local, depth);
        if out.contains(' ') && !p.projection.is_empty() {
            out = format!("({out})");
        }
        // The list of the last index, if its elements are apart.
        let mut list = None;
        for (i, e) in p.projection.iter().enumerate() {
            let ty = || type_after(p, i, &self.body.locals, tables);
            match e {
                PlaceElem::Field(f) => match ty() {
                    // Std keeps these to itself.
                    Some(Ty::Struct(id)) if tables.structs[*id].lang == Some(LangItem::Bytes) => {}
                    Some(Ty::Struct(id)) if tables.structs[*id].lang == Some(LangItem::Deque) => {
                        out += &format!(".{}()", tables.structs[*id].fields[*f].0);
                    }
                    Some(Ty::Struct(id)) => out += &format!(".{}", tables.structs[*id].fields[*f].0),
                    _ => out += &format!(".{f}"),
                },
                PlaceElem::TupleIndex(f) => out += &format!(".{f}"),
                PlaceElem::Index(l) | PlaceElem::IndexUnchecked(l, _) => {
                    list = ty();
                    out += &format!("[{}]", self.local(*l, depth + 1));
                }
                PlaceElem::SoaField(f) => {
                    if let Some(Ty::Struct(id)) = list
                        && let Some(elem) = tables.structs[*id].soa_elem
                    {
                        out += &format!(".{}", tables.structs[elem].fields[*f].0);
                    }
                }
                PlaceElem::Deref | PlaceElem::DerefCapture | PlaceElem::Downcast(_) => {}
            }
        }
        out
    }

    fn operand(&self, op: &Operand, depth: usize) -> String {
        match op {
            Operand::Copy(p) | Operand::Move(p) => self.place(p, depth),
            Operand::Const(MirConst::Int { val, .. }) => val.to_string(),
            Operand::Const(MirConst::UInt { val, .. }) => val.to_string(),
            Operand::Const(_) => "..".into(),
        }
    }

    /// The sum of `terms` is at most `max`, without a minus.
    fn at_most(&self, terms: &[(Operand, i64)], max: i128) -> String {
        let side = |sign: i64, number: i128| {
            let one = |(op, factor): &(Operand, i64)| match factor * sign {
                1 => self.operand(op, 0),
                n => format!("{n} * {}", self.operand(op, 0)),
            };
            let mut all: Vec<String> = terms.iter().filter(|(_, factor)| factor * sign > 0).map(one).collect();
            if number > 0 || all.is_empty() {
                all.push(number.to_string());
            }
            all.join(" + ")
        };
        if max < 0 { format!("{} < {}", side(1, -max - 1), side(-1, 0)) } else { format!("{} <= {}", side(1, 0), side(-1, max)) }
    }

    fn len(&self, p: &Place, ty: Option<&Ty>) -> String {
        match ty {
            Some(Ty::Array { len, .. }) => len.to_string(),
            _ => format!("{}.len()", self.place(p, 0)),
        }
    }

    fn base_len(&self, base: &MirSliceBase) -> String {
        match base {
            MirSliceBase::Place(p) | MirSliceBase::Operand(Operand::Copy(p) | Operand::Move(p)) => self.len(p, Some(&p.ty)),
            MirSliceBase::Operand(op @ Operand::Const(_)) => format!("{}.len()", self.operand(op, 0)),
        }
    }
}

/// Why a goal about these cannot be followed.
fn why_not(facts: &Facts<'_>, container: Option<&Place>, numbers: &[&Operand]) -> &'static str {
    let is_index = |e: &PlaceElem| matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..));
    if numbers.iter().filter_map(|op| whole_local(op)).any(|l| facts.locals.is_shared(l)) {
        return "the number may change through a pointer";
    }
    match container {
        Some(p) if facts.locals.is_shared(p.local) => "the length may change through a pointer",
        Some(p) if p.projection.iter().any(is_index) => "the lengths of elements are not followed",
        _ => "this length is not followed",
    }
}

fn base_place(base: &MirSliceBase) -> Option<&Place> {
    match base {
        MirSliceBase::Place(p) | MirSliceBase::Operand(Operand::Copy(p) | Operand::Move(p)) => Some(p),
        MirSliceBase::Operand(Operand::Const(_)) => None,
    }
}

/// The accesses in `body` that no facts prove.
pub(crate) fn unproven_accesses(hir: &HirModule, cx: Cx<'_>, body: &MirBody, out: &mut Vec<UnprovenAccess>) {
    let is_str = |s: &StatementKind| {
        matches!(s, StatementKind::Assign(_, Rvalue::Slice { base: MirSliceBase::Operand(op), .. }) if *op.ty() == Ty::Str)
    };
    let mut found = false;
    let mut look = |p: &Place| found |= p.projection.iter().any(|e| matches!(e, PlaceElem::Index(_)));
    for b in &body.blocks {
        b.statements.iter().for_each(|s| s.kind.each_place(&mut look));
        b.terminator.iter().for_each(|t| t.kind.each_place(&mut look));
    }
    let has_range = body.blocks.iter().flat_map(|b| &b.statements).any(|s| why_unchecked(&s.kind).is_some());
    if !found && !has_range && body.call_checks.is_empty() {
        return;
    }
    let cfg = Cfg::new(body);
    let facts = Facts::new(body, &cfg, cx, true);
    let limit = |state: &State| facts.hit_limit(state).then_some(LIMIT);
    let names = Names::new(hir, body);
    for_each_call_check(body, &facts, &mut |_, check, s, goal, state| {
        if goal.as_ref().is_some_and(|goal| facts.prove(goal, state).is_some()) {
            return;
        }
        let StatementKind::Assign(_, rv) = &s.kind else { return };
        let (missing, numbers): (_, Vec<&Operand>) = match rv {
            Rvalue::BinaryOp { op, lhs, rhs, .. } => {
                (format!("{} {} {}", names.operand(lhs, 0), binop_str(*op), names.operand(rhs, 0)), vec![lhs, rhs])
            }
            Rvalue::AtMost { terms, max } => (names.at_most(terms, *max), terms.iter().map(|(op, _)| op).collect()),
            _ => return,
        };
        let measured = numbers.iter().find_map(|op| match names.defs[whole_local(op)?.0 as usize] {
            Def::Value(Rvalue::ContainerLen(p)) => Some(p),
            _ => None,
        });
        // A length that is not followed is a number that nothing is known about.
        let is_followed = goal.is_some() && measured.is_none_or(|p| facts.place_len(p).is_some());
        let note = (!is_followed).then(|| why_not(&facts, measured, &numbers)).or_else(|| limit(state));
        out.push(UnprovenAccess { fn_id: body.fn_id, span: s.span, kind: "call", missing, note, is_meant: check.is_meant });
    });
    let mut add = |span: Span, kind: &'static str, missing: String, note: Option<&'static str>, index: Option<LocalId>| {
        let is_meant = match index {
            Some(index) => body.checked_indices.contains(&index),
            None => body.checked_ranges.contains(&span),
        };
        out.push(UnprovenAccess { fn_id: body.fn_id, span, kind, missing, note, is_meant });
    };

    for_each_index(body, &facts, &|_| true, &mut |(b, at), place, i, state| {
        let PlaceElem::Index(index) = place.projection[i] else { return };
        let goal = goal(place, i, &facts, cx).map(|g| g.1);
        if goal.as_ref().is_some_and(|goal| Prover { facts: &facts, state, extra: Vec::new() }.prove(goal).is_some()) {
            return;
        }
        let mut list = place.clone();
        list.projection.truncate(i);
        let len = names.len(&list, type_after(place, i, &body.locals, cx.tables));
        let index_op = Operand::Copy(Place::from_local(index, Ty::Usize));
        let note = goal.is_none().then(|| why_not(&facts, Some(&list), &[&index_op])).or_else(|| limit(state));
        let block = &body.blocks[b];
        let span = match block.statements.get(at) {
            Some(s) => s.span,
            None => block.terminator.as_ref().expect("an index in it").span,
        };
        add(span, "index", format!("{} < {len}", names.local(index, 0)), note, Some(index));
    });

    for_each_range(body, &facts, &mut |(b, at), goals, state| {
        let s = &body.blocks[b].statements[at];
        if why_unchecked(&s.kind) != Some(None) {
            return;
        }
        let number = |op: &Operand| names.operand(op, 0);
        let (kind, parts, base, numbers): (_, Vec<String>, _, Vec<&Operand>) = match &s.kind {
            StatementKind::Assign(_, Rvalue::Slice { base, start, end, .. }) => {
                let len = names.base_len(base);
                let from = start.as_ref().map_or("0".into(), number);
                let to = end.as_ref().map_or(len.clone(), number);
                let parts = vec![format!("{from} <= {to}"), format!("{to} <= {len}")];
                ("slice", parts, base_place(base), start.iter().chain(end).collect())
            }
            StatementKind::Assign(_, Rvalue::SimdLoad { src, idx, len, .. }) => {
                let parts = vec![format!("{} + {len} <= {}", number(idx), names.base_len(src))];
                ("simd", parts, base_place(src), vec![idx])
            }
            StatementKind::SimdStore { dst, idx, len, .. } => {
                let parts = vec![format!("{} + {len} <= {}", number(idx), names.len(dst, Some(&dst.ty)))];
                ("simd", parts, Some(dst), vec![idx])
            }
            _ => return,
        };
        let prover = Prover { facts: &facts, state, extra: Vec::new() };
        let mut note = None;
        let mut missing = Vec::new();
        for (goal, part) in goals.iter().zip(parts) {
            match goal {
                Some(goal) if prover.prove(goal).is_some() => {}
                Some(_) => missing.push(part),
                None => {
                    missing.push(part);
                    note = Some(why_not(&facts, base, &numbers));
                }
            }
        }
        if !missing.is_empty() {
            add(s.span, kind, missing.join(" and "), note.or_else(|| limit(state)), None);
        }
    });

    for s in body.blocks.iter().enumerate().filter(|(b, _)| facts.at_entry(*b).is_some()).flat_map(|(_, b)| &b.statements) {
        if let StatementKind::Assign(_, Rvalue::Slice { base, start, end, .. }) = &s.kind
            && is_str(&s.kind)
        {
            let len = names.base_len(base);
            let from = start.as_ref().map_or("0".into(), |op| names.operand(op, 0));
            let to = end.as_ref().map_or(len.clone(), |op| names.operand(op, 0));
            add(s.span, "slice", format!("{from} <= {to} and {to} <= {len}"), Some("the length of a `str` is not followed"), None);
        }
    }
}
