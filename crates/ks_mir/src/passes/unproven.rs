//! The accesses that need a runtime check because nothing proves them. In a program each of them is an
//! error, unless `checked` stands there (`ksc check --unproven` lists them instead).
//!
//! Looks at bodies without copies of loops (`versioning`): those copies drop a check only if a
//! guard passes, which is not a proof. What is missing is written with the names of the program.

use std::collections::BTreeSet;
use std::sync::Arc;

use ks_sema::{HirModule, LangItem, LenEffect, Ty};
use ks_syntax::{BinOp, Span};

use super::bounds::{divisor, for_each_division, for_each_call, for_each_call_check, has_required, for_each_index, for_each_range, goal, why_unchecked, Prover};
use super::cfg::Cfg;
use super::facts::{at_most, whole_local, Facts, State};
use super::soa::type_after;
use super::Cx;
use crate::ir::*;
use crate::pretty::binop_str;

/// An expression that is longer than this many steps is cut off.
const MAX_DEPTH: usize = 6;

/// The note where the prover stopped, so that a fact may be there that it did not find.
const LIMIT: &str = "the prover gave up: this function takes too much work";

/// How many facts a message shows.
const MAX_SHOWN: usize = 4;

/// A fact about more numbers than this says little to a reader.
const MAX_SHOWN_TERMS: usize = 3;

/// A value that the program gives no name.
const NO_NAME: &str = "(..)";

/// An access that is checked when the program runs, or a call whose callee relies on something.
#[derive(Debug, Clone)]
pub struct UnprovenAccess {
    pub fn_id: usize,
    pub span: Span,
    /// `index`, `slice`, `simd`, `divide`, `call` for a call that checks, or `requires` for one that does not.
    pub kind: &'static str,
    /// What no facts prove.
    pub missing: String,
    /// Why the prover cannot even look for it, or that it stopped. Without this, a fact is missing.
    pub note: Option<&'static str>,
    /// What is known there about the numbers in `missing`.
    pub known: Vec<String>,
    /// A way to write it that can be proven, where the usual one cannot.
    pub rewrite: Option<String>,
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

/// `a <= b` where both sides are the same sum, whatever the order in it.
fn is_trivial(text: &str) -> bool {
    let Some((small, large)) = text.split_once(" <= ") else { return false };
    let parts = |side: &str| {
        let mut parts: Vec<Vec<String>> = Vec::new();
        for sum in side.replace(['(', ')'], "").split(" + ") {
            let mut factors: Vec<String> = sum.split(" * ").map(String::from).collect();
            factors.sort();
            parts.push(factors);
        }
        parts
    };
    let mut large = parts(large);
    parts(small).iter().all(|p| large.iter().position(|q| p == q).map(|at| large.swap_remove(at)).is_some())
}

/// It only says that adding a little to a number does not wrap.
fn is_far(fact: &Fact) -> bool {
    matches!(fact.terms.as_slice(), [(_, factor)] if *factor > 0) && fact.max > i128::from(i64::MAX)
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
        // Names with `__` are the compiler's own.
        if let Some(name) = &self.body.locals[id.0 as usize].name
            && !name.starts_with("__")
            && name != "_"
        {
            return name.clone();
        }
        if depth > MAX_DEPTH {
            return NO_NAME.into();
        }
        let value = |op: &Operand| self.operand(op, depth + 1);
        match self.defs[id.0 as usize] {
            Def::Value(Rvalue::Use(op) | Rvalue::Cast { operand: op, .. }) => value(op),
            Def::Value(Rvalue::BinaryOp { op, lhs, rhs, .. }) => {
                let adds = *op == BinOp::Add;
                let side = |op: &Operand| {
                    let text = value(op);
                    let is_sum = adds && !text.contains(" - ") && !text.contains(" / ") && !text.contains(" % ");
                    if text.contains(' ') && !is_sum { format!("({text})") } else { text }
                };
                format!("{} {} {}", side(lhs), binop_str(*op), side(rhs))
            }
            Def::Value(Rvalue::ContainerLen(p)) => format!("{}.len()", self.place(p, depth + 1)),
            Def::Value(Rvalue::Ref { place, .. }) => self.place(place, depth + 1),
            Def::Value(Rvalue::Slice { base, start, end, .. }) => {
                let base = match base {
                    MirSliceBase::Place(p) => self.place(p, depth + 1),
                    MirSliceBase::Operand(op) => value(op),
                };
                let bound = |op: &Option<Operand>| op.as_ref().map_or(String::new(), value);
                format!("{base}[{}..{}]", bound(start), bound(end))
            }
            Def::Call(MirCallee::Fn(f), args) => {
                let on = args.first().map(|a| match a {
                    MirArg::Operand(op) => value(op),
                    MirArg::Inout(p) => self.place(p, depth + 1),
                });
                match on {
                    Some(on) if self.hir.len_fns.get(f).is_some_and(|len| !len.is_empty) => {
                        let ty = match &args[0] {
                            MirArg::Operand(op) => op.ty(),
                            MirArg::Inout(p) => &p.ty,
                        };
                        format!("{on}.{}", self.len_name(Some(ty)))
                    }
                    // A view of a list has the length of the list. The bytes of a text have other methods.
                    Some(on) if self.hir.len_effects.get(f) == Some(&LenEffect::View) => {
                        if self.hir.functions[*f].name.ends_with("as_bytes") { format!("{on}.as_bytes()") } else { on }
                    }
                    // The name in the program: that of a function in another module has more in front.
                    _ => match self.hir.origins.functions.iter().find(|(_, id)| *id == f) {
                        Some(((_, name, args), _)) if args.is_empty() && !name.contains("__") => format!("{name}(..)"),
                        _ => NO_NAME.into(),
                    },
                }
            }
            _ => NO_NAME.into(),
        }
    }

    fn place(&self, p: &Place, depth: usize) -> String {
        let tables = self.hir.tables();
        let is_capture = self.body.locals[p.local.0 as usize].name.as_deref() == Some("__env") && !p.projection.is_empty();
        let mut out = if is_capture { String::new() } else { self.local(p.local, depth) };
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
                    Some(Ty::Struct(id)) if matches!(tables.structs[*id].lang, Some(LangItem::Bytes | LangItem::String)) => {}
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
        if is_capture { out.trim_start_matches('.').into() } else { out }
    }

    fn operand(&self, op: &Operand, depth: usize) -> String {
        match op {
            Operand::Copy(p) | Operand::Move(p) => self.place(p, depth),
            Operand::Const(MirConst::Int { val, .. }) => val.to_string(),
            Operand::Const(MirConst::UInt { val, .. }) => val.to_string(),
            Operand::Const(_) => NO_NAME.into(),
        }
    }

    /// The sum of `terms` is at most `max`, without a minus.
    fn at_most(&self, terms: &[(Operand, i64)], max: i128) -> String {
        let terms: Vec<_> = terms.iter().map(|(op, factor)| (self.operand(op, 0), *factor)).collect();
        Self::sum_at_most(&terms, max)
    }

    fn sum_at_most(terms: &[(String, i64)], max: i128) -> String {
        let side = |sign: i64, number: i128| {
            let one = |(text, factor): &(String, i64)| match factor * sign {
                1 => text.clone(),
                n => format!("{n} * {text}"),
            };
            let mut all: Vec<String> = terms.iter().filter(|(_, factor)| factor * sign > 0).map(one).collect();
            if number > 0 || all.is_empty() {
                all.push(number.to_string());
            }
            all.join(" + ")
        };
        if max < 0 { format!("{} < {}", side(1, -max - 1), side(-1, 0)) } else { format!("{} <= {}", side(1, 0), side(-1, max)) }
    }

    fn container(&self, c: &Container) -> String {
        self.place(&self.container_place(c), 0)
    }

    fn container_place(&self, c: &Container) -> Place {
        Place { local: c.local, projection: c.fields.iter().map(|f| f.elem()).collect(), ty: Ty::Unit }
    }

    /// The method of `ty` that returns its length.
    fn len_name(&self, ty: Option<&Ty>) -> &'static str {
        match ty {
            Some(Ty::Str) => "byte_len()",
            Some(Ty::Struct(id)) if self.hir.structs[*id].lang == Some(LangItem::String) => "byte_len()",
            _ => "len()",
        }
    }

    /// The length of `c`, which for a `String` is the list in it.
    fn container_len(&self, c: &Container) -> String {
        let p = self.container_place(c);
        let ty = |n: usize| type_after(&p, n, &self.body.locals, self.hir.tables());
        let n = p.projection.len();
        let name = match n.checked_sub(1).map(|n| self.len_name(ty(n))) {
            Some("byte_len()") => "byte_len()",
            _ => self.len_name(ty(n)),
        };
        format!("{}.{name}", self.place(&p, 0))
    }

    /// `None` if it is about something that has no name in the program.
    fn fact(&self, fact: &Fact) -> Option<String> {
        if let [(Term::IsZero(id), 1)] = fact.terms.as_slice() {
            let name = self.local(*id, 0);
            return (fact.max == 0 && !name.contains(NO_NAME)).then(|| format!("{name} != 0"));
        }
        if fact.terms.iter().any(|(t, _)| matches!(t, Term::IsZero(_))) {
            return None;
        }
        let term = |t: &Term| match t {
            Term::Local(id) | Term::Signed(id) | Term::IsZero(id) => self.local(*id, 0),
            Term::Product(a, b) => format!("{} * {}", self.local(*a, 0), self.local(*b, 0)),
            Term::Len(c) => self.container_len(c),
            Term::Field(c) => self.container(c),
        };
        let terms: Vec<_> = fact.terms.iter().map(|(t, factor)| (term(t), *factor)).collect();
        let is_named = terms.iter().all(|(t, _)| !t.contains(NO_NAME) && !t.is_empty());
        is_named.then(|| Self::sum_at_most(&terms, fact.max))
    }

    /// What `state` says that could help to prove `goals`: how large its numbers may be, and how
    /// small the ones that they are compared with.
    fn known(&self, prover: &Facts<'_>, goals: &[Option<Fact>], state: &State) -> Vec<String> {
        let wanted: Vec<&(Term, i64)> = goals.iter().flatten().flat_map(|g| &g.terms).collect();
        let helps = |f: &Fact| f.terms.iter().any(|(t, a)| wanted.iter().any(|(u, b)| t == u && a.signum() == b.signum()));
        // What a value without a name says about two others, such as the result of a call that a variable gets, is told about these.
        let mut state = state.clone();
        let unnamed: BTreeSet<LocalId> = (state.facts().flat_map(|(f, _)| f.terms.iter().flat_map(|(t, _)| t.roots()).collect::<Vec<_>>()))
            .filter(|id| !wanted.iter().any(|(t, _)| t.roots().contains(id)) && self.local(*id, 0).contains(NO_NAME))
            .collect();
        unnamed.into_iter().for_each(|id| prover.forget_local(id, &mut state));
        let mut facts: Vec<Fact> = state.facts().map(|(f, _)| f).filter(helps).collect();
        // Those that connect two of the numbers, then the short ones.
        let others = |f: &Fact| f.terms.iter().filter(|(t, _)| !wanted.iter().any(|(u, _)| t == u)).count();
        facts.sort_by_key(|f| (others(f), std::cmp::Reverse(f.terms.len())));
        let mut out: Vec<String> = Vec::new();
        for text in facts.iter().filter(|f| f.terms.len() <= MAX_SHOWN_TERMS && !is_far(f)).filter_map(|f| self.fact(f)) {
            if out.len() == MAX_SHOWN {
                break;
            }
            if !out.contains(&text) && !is_trivial(&text) {
                out.push(text);
            }
        }
        out
    }

    /// The sum or difference that `op` stands for.
    fn arithmetic(&self, op: &Operand) -> Option<(BinOp, &'a Operand, &'a Operand)> {
        let mut local = whole_local(op)?;
        for _ in 0..MAX_DEPTH {
            match self.defs[local.0 as usize] {
                Def::Value(Rvalue::Use(op)) => local = whole_local(op)?,
                Def::Value(Rvalue::BinaryOp { op, lhs, rhs, .. }) => return Some((*op, lhs, rhs)),
                _ => return None,
            }
        }
        None
    }

    /// What to write instead, if one of `numbers` is computed in a way that may wrap, which is why
    /// the usual condition does not prove it.
    ///
    /// `fits` says if a number is known to be at most something.
    fn rewrite(&self, numbers: &[&Operand], fits: &dyn Fn(&Operand, i128) -> bool) -> Option<String> {
        let text = |op: &Operand| self.operand(op, 0);
        let is_plain = |op: &Operand| !text(op).contains(NO_NAME);
        let mut look: Vec<&Operand> = numbers.to_vec();
        for _ in 0..MAX_DEPTH {
            let mut parts = Vec::new();
            for op in look {
                match self.arithmetic(op) {
                    Some((BinOp::Mul, a, b)) if is_plain(a) && is_plain(b) => {
                        let (a, b) = (text(a), text(b));
                        return Some(format!(
                            "`{a} * {b}` may wrap: `{a} < rows` with `rows <= len / {b}` proves the row `{a} * {b}..{a} * {b} + {b}`, \
                             and `rows * {b} <= len` does not"
                        ));
                    }
                    Some((BinOp::Sub, a, b)) if is_plain(a) && is_plain(b) => {
                        let (a, b) = (text(a), text(b));
                        return Some(format!("`{a} - {b}` wraps if `{a} < {b}`: it also needs `{a} >= {b}`"));
                    }
                    Some((BinOp::Add, a, b)) => parts.extend([a, b]),
                    _ => {}
                }
            }
            look = parts;
        }
        self.wrapped_sum(numbers).or_else(|| self.wrapped_double(numbers, fits))
    }

    /// `2 * h <= len` was compared, which says nothing about `h` if `2 * h` may wrap.
    fn wrapped_double(&self, numbers: &[&Operand], fits: &dyn Fn(&Operand, i128) -> bool) -> Option<String> {
        let mut wanted: Vec<LocalId> = Vec::new();
        for op in numbers {
            wanted.extend(self.source(op));
            if let Some((BinOp::Add, a, b)) = self.arithmetic(op) {
                wanted.extend([a, b].into_iter().filter_map(|op| self.source(op)));
            }
        }
        let number = |op: &Operand| match op {
            Operand::Const(MirConst::Int { val, .. }) => Some(*val),
            Operand::Const(MirConst::UInt { val, .. }) => i128::try_from(*val).ok(),
            _ => None,
        };
        self.defs.iter().find_map(|d| {
            let Def::Value(Rvalue::BinaryOp { op: op @ (BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), lhs, rhs, .. }) = d else { return None };
            let (small, large) = if matches!(op, BinOp::Lt | BinOp::Le) { (lhs, rhs) } else { (rhs, lhs) };
            let (BinOp::Mul, a, b) = self.arithmetic(small)? else { return None };
            let (h, by) = number(b).map(|n| (a, n)).or_else(|| number(a).map(|n| (b, n)))?;
            let is_wanted = self.source(h).is_some_and(|h| wanted.contains(&h));
            if by < 2 || !is_wanted || *h.ty() != Ty::Usize || fits(h, i128::from(u64::MAX) / by) {
                return None;
            }
            let (product, h, len) = (self.operand(small, 0), self.operand(h, 0), self.operand(large, 0));
            if [&product, &h, &len].iter().any(|text| text.contains(NO_NAME)) {
                return None;
            }
            let len = if len.contains(' ') { format!("({len})") } else { len };
            Some(format!("`{product}` may wrap, so comparing it proves nothing about `{h}`: write `{h} <= {len} / {by}`"))
        })
    }

    /// `i + 2 < len` was compared, which says nothing about `i` if `i + 2` may wrap.
    fn wrapped_sum(&self, numbers: &[&Operand]) -> Option<String> {
        let text = |op: &Operand| self.operand(op, 0);
        let is_plain = |op: &Operand| !text(op).contains(NO_NAME);
        let wanted: Vec<LocalId> = numbers.iter().filter_map(|op| self.source(op)).collect();
        self.defs.iter().find_map(|d| {
            let Def::Value(Rvalue::BinaryOp { op: op @ (BinOp::Lt | BinOp::Le), lhs, rhs, .. }) = d else { return None };
            let (BinOp::Add, a, b) = self.arithmetic(lhs)? else { return None };
            if !self.source(a).is_some_and(|a| wanted.contains(&a)) || !is_plain(b) || !is_plain(rhs) {
                return None;
            }
            let (a, b, len, op) = (text(a), text(b), text(rhs), binop_str(*op));
            Some(format!("`{a} + {b}` may wrap: write `{len} >= {b} && {a} {op} {len} - {b}`"))
        })
    }

    /// How the sum `by` can be 0, though something above 0 is added in it.
    fn zero_sum(&self, by: &Operand) -> Option<String> {
        let (BinOp::Add, a, b) = self.arithmetic(by)? else { return None };
        let number = |op: &Operand| self.operand(op, 0).parse::<i128>().ok().filter(|n| *n > 0);
        let (a, n) = number(b).map(|n| (a, n)).or_else(|| number(a).map(|n| (b, n)))?;
        let a = self.operand(a, 0);
        if a.contains(NO_NAME) {
            return None;
        }
        Some(if by.ty().is_signed_int() {
            format!("`{a} + {n}` is 0 if `{a}` is -{n}: `{a} >= 0` and an upper bound of `{a}` prove that it is not")
        } else {
            format!("`{a} + {n}` can wrap around to 0, if `{a}` is that large: an upper bound of `{a}`, like `assert({a} < 1000)`, proves that it does not")
        })
    }

    /// The local that `op` is a copy of.
    fn source(&self, op: &Operand) -> Option<LocalId> {
        let mut local = whole_local(op)?;
        while self.body.locals[local.0 as usize].name.is_none()
            && let Def::Value(Rvalue::Use(op)) = self.defs[local.0 as usize]
        {
            local = whole_local(op)?;
        }
        Some(local)
    }

    fn len(&self, p: &Place, ty: Option<&Ty>) -> String {
        match ty {
            Some(Ty::Array { len, .. }) => len.to_string(),
            ty => format!("{}.{}", self.place(p, 0), self.len_name(ty)),
        }
    }

    fn base_len(&self, base: &MirSliceBase) -> String {
        match base {
            MirSliceBase::Place(p) | MirSliceBase::Operand(Operand::Copy(p) | Operand::Move(p)) => self.len(p, Some(&p.ty)),
            MirSliceBase::Operand(Operand::Const(MirConst::Str(s))) => s.len().to_string(),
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

/// Adds the accesses and calls in `body` that no facts prove to `out`. The passes after this one
/// do not have to find the facts again.
pub(crate) fn unproven_accesses(hir: &HirModule, cx: Cx<'_>, body: &mut MirBody, out: &mut Vec<UnprovenAccess>) {
    let known = find(hir, cx, body, out);
    body.known = known.or(body.known.take());
}

fn find(
    hir: &HirModule,
    cx: Cx<'_>,
    body: &MirBody,
    out: &mut Vec<UnprovenAccess>,
) -> Option<Arc<Vec<Option<Arc<State>>>>> {
    let mut found = false;
    let mut look = |p: &Place| found |= p.projection.iter().any(|e| matches!(e, PlaceElem::Index(_)));
    for b in &body.blocks {
        b.statements.iter().for_each(|s| s.kind.each_place(&mut look));
        b.terminator.iter().for_each(|t| t.kind.each_place(&mut look));
    }
    let has_range = body.blocks.iter().flat_map(|b| &b.statements).any(|s| why_unchecked(&s.kind).is_some());
    let has_divisor = body.blocks.iter().flat_map(|b| &b.statements).any(|s| divisor(&s.kind).is_some());
    if !found && !has_range && !has_divisor && body.call_checks.is_empty() && !has_required(body, cx) {
        return None;
    }
    let cfg = Cfg::new(body);
    let facts = Facts::new(body, &cfg, cx, true);
    let limit = |state: &State| facts.hit_limit(state).then_some(LIMIT);
    let names = Names::new(hir, body);
    let is_at_most = |op: &Operand, most: i128, state: &State| {
        facts.number(op).is_some_and(|n| facts.prove_all(&at_most(&n, &(None, 0), most), state))
    };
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
        let known = names.known(&facts, &[goal], state);
        let rewrite = names.rewrite(&numbers, &|op, most| is_at_most(op, most, state));
        out.push(UnprovenAccess { fn_id: body.fn_id, span: s.span, kind: "call", missing, note, known, rewrite, is_meant: check.is_meant });
    });
    for_each_call(body, &facts, cx, &mut |_, span, requires, goals, state| {
        let is_proven = |goal: &Option<Fact>| goal.as_ref().is_some_and(|goal| facts.prove_all(goal, state));
        let missing: Vec<Option<Fact>> = goals.into_iter().filter(|goal| !is_proven(goal)).collect();
        if missing.is_empty() {
            return;
        }
        let here: Option<Vec<String>> = missing.iter().map(|goal| names.fact(goal.as_ref().filter(|g| !g.terms.is_empty())?)).collect();
        let text = here.map_or_else(|| requires.text.clone(), |all| all.join(" and "));
        let note = if missing.iter().any(Option::is_none) { Some("the callee requires it of something that is not followed") } else { limit(state) };
        let known = names.known(&facts, &missing, state);
        out.push(UnprovenAccess { fn_id: body.fn_id, span, kind: "requires", missing: text, note, known, rewrite: None, is_meant: false });
    });
    let mut add = |span: Span, kind: &'static str, missing: String, note: Option<&'static str>, known: Vec<String>, rewrite: Option<String>, index: Option<LocalId>| {
        let is_meant = match index {
            Some(index) => body.checked_indices.contains(&index),
            None => body.checked_ranges.contains(&span),
        };
        out.push(UnprovenAccess { fn_id: body.fn_id, span, kind, missing, note, known, rewrite, is_meant });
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
        add(span, "index", format!("{} < {len}", names.local(index, 0)), note, names.known(&facts, &[goal], state), names.rewrite(&[&index_op], &|op, most| is_at_most(op, most, state)), Some(index));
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
            // Only the end of a range is compared with a length.
            let rewrite = if missing.iter().any(|m| m.contains("len()")) { names.rewrite(&numbers, &|op, most| is_at_most(op, most, state)) } else { None };
            add(s.span, kind, missing.join(" and "), note.or_else(|| limit(state)), names.known(&facts, &goals, state), rewrite, None);
        }
    });

    for_each_division(body, &facts, &mut |(b, at), goals, state| {
        if goals.iter().any(|goal| facts.prove_all(goal, state)) {
            return;
        }
        let s = &body.blocks[b].statements[at];
        let by = divisor(&s.kind).expect("a division");
        let note = if facts.number(by) == Some((None, 0)) {
            Some("the divisor is always 0")
        } else if !goals.is_empty() {
            limit(state)
        } else if by.ty().int_bits() == Some(128) {
            Some("numbers with 128 bits are not followed")
        } else if whole_local(by).is_some_and(|l| facts.locals.is_shared(l)) {
            Some("the number may change through a pointer")
        } else {
            Some("elements, and fields and captured numbers of other types than `usize`, are not followed: put the number in a variable first")
        };
        let goals: Vec<Option<Fact>> = goals.into_iter().map(Some).collect();
        let text = names.operand(by, 0);
        let text = if text.contains(' ') { format!("({text})") } else { text };
        add(s.span, "divide", format!("{text} != 0"), note, names.known(&facts, &goals, state), names.zero_sum(by), None);
    });

    Some(facts.known())
}
