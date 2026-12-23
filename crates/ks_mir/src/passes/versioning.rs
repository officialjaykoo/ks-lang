//! Copies of loop nests without bounds checks.
//!
//! An index like `i * n + j` cannot be proven, but it is largest in the last round of each loop.
//! Before an outermost `for` over `usize`, the program computes these largest indices. If they are
//! in bounds, it runs a copy of the nest where `bounds` drops the checks, and otherwise the nest
//! as it was, which stops at the exact element.

use std::collections::HashMap;
use std::ops::Range;

use ks_sema::Ty;
use ks_syntax::{BinOp, Span, UnaryOp};

use super::bounds::{for_each_index, goal, Prover};
use super::cfg::Cfg;
use super::facts::{whole_local, Change, Facts, Locals};
use super::soa::type_after;
use super::Cx;
use crate::ir::*;

/// A nest with more statements and jumps than this is not copied, which limits the code size.
const MAX_SIZE: usize = 384;

/// How deep the expression of an index may be.
const MAX_DEPTH: usize = 12;

/// The blocks that lowering made for a `for` over `usize`: header, body, step and exit, then the
/// blocks inside. What follows the loop continues in the exit.
#[derive(Debug, Clone)]
pub struct ForLoop {
    pub blocks: Range<u32>,
    pub outermost: bool,
}

const EXIT: usize = 3;

/// A block and a statement in it.
type At = (usize, usize);

/// The blocks of a nest, and what they write.
pub(super) struct View<'a> {
    body: &'a MirBody,
    cfg: &'a Cfg,
    locals: &'a Locals<'a>,
    pub(super) blocks: Vec<usize>,
    pub(super) loops: Vec<NestLoop>,
    /// Where a local is written; `None` if that is more than one place.
    writes: HashMap<LocalId, Option<At>>,
    changes: Vec<Change>,
}

impl<'a> View<'a> {
    pub(super) fn new(
        body: &'a MirBody,
        cfg: &'a Cfg,
        locals: &'a Locals<'a>,
        blocks: Vec<usize>,
        loops: Vec<NestLoop>,
    ) -> Self {
        let mut writes = HashMap::new();
        let mut changes = Vec::new();
        for &b in &blocks {
            let mut write = |s: usize, c: Change| {
                if let Change::Local(id) = c {
                    writes.entry(id).and_modify(|w| *w = None).or_insert(Some((b, s)));
                }
                changes.push(c);
            };
            for (s, stmt) in body.blocks[b].statements.iter().enumerate() {
                locals.statement_changes(&stmt.kind, &mut |c| write(s, c));
            }
            if let Some(t) = &body.blocks[b].terminator {
                locals.terminator_changes(&t.kind, &mut |c| write(usize::MAX, c));
            }
        }
        Self { body, cfg, locals, blocks, loops, writes, changes }
    }

    /// The value of `id` at `at`, from loop variables and what does not change in the nest.
    ///
    /// The one write to a local that is not fixed comes before every use. It is inside the loops
    /// whose variables it reads, so it runs again before a use in the next round.
    pub(super) fn local(&self, id: LocalId, at: At) -> Option<IndexExpr> {
        self.local_at(id, at, 0)
    }

    fn local_at(&self, id: LocalId, at: At, depth: usize) -> Option<IndexExpr> {
        if depth > MAX_DEPTH || !self.locals.is_usize(id) || self.locals.is_shared(id) {
            return None;
        }
        if let Some(c) = self.locals.constant(id) {
            return u64::try_from(c).ok().map(IndexExpr::Const);
        }
        if self.loops.iter().any(|l| l.var == id && self.cfg.dominates(l.body.0 as usize, at.0)) {
            return Some(IndexExpr::LoopVar(id));
        }
        let Some(write) = self.writes.get(&id) else {
            return Some(IndexExpr::Fixed(id));
        };
        let (b, s) = (*write)?;
        let is_before = if b == at.0 { s < at.1 } else { self.cfg.dominates(b, at.0) };
        let StatementKind::Assign(dst, rv) = &self.body.blocks[b].statements.get(s)?.kind else {
            return None;
        };
        if !is_before || !dst.projection.is_empty() {
            return None;
        }
        let value = |op: &Operand| self.operand(op, (b, s), depth + 1);
        match rv {
            Rvalue::Use(op) => value(op),
            Rvalue::BinaryOp { op: BinOp::Add, lhs, rhs, .. } => match (value(lhs)?, value(rhs)?) {
                (IndexExpr::Const(0), e) | (e, IndexExpr::Const(0)) => Some(e),
                (IndexExpr::Const(a), IndexExpr::Const(b)) => a.checked_add(b).map(IndexExpr::Const),
                (a, b) => Some(IndexExpr::Add(Box::new(a), Box::new(b))),
            },
            Rvalue::BinaryOp { op: BinOp::Mul, lhs, rhs, .. } => match (value(lhs)?, value(rhs)?) {
                (IndexExpr::Const(0), _) | (_, IndexExpr::Const(0)) => Some(IndexExpr::Const(0)),
                (IndexExpr::Const(1), e) | (e, IndexExpr::Const(1)) => Some(e),
                (IndexExpr::Const(a), IndexExpr::Const(b)) => a.checked_mul(b).map(IndexExpr::Const),
                (a, b) => Some(IndexExpr::Mul(Box::new(a), Box::new(b))),
            },
            _ => None,
        }
    }

    fn operand(&self, op: &Operand, at: At, depth: usize) -> Option<IndexExpr> {
        match op {
            Operand::Const(MirConst::UInt { val, ty: Ty::Usize }) => u64::try_from(*val).ok().map(IndexExpr::Const),
            Operand::Const(MirConst::Int { val, ty: Ty::Usize }) => u64::try_from(*val).ok().map(IndexExpr::Const),
            Operand::Const(_) => None,
            _ => self.local_at(whole_local(op)?, at, depth),
        }
    }

    /// True if `id` is only written once in `blocks`.
    fn steps_only(&self, id: LocalId, blocks: &Range<usize>) -> bool {
        let is_write = |b: usize| {
            let mut n = 0;
            let mut count = |c: Change| n += usize::from(c.is_local(id));
            self.body.blocks[b].statements.iter().for_each(|s| self.locals.statement_changes(&s.kind, &mut count));
            self.body.blocks[b].terminator.iter().for_each(|t| self.locals.terminator_changes(&t.kind, &mut count));
            n
        };
        self.blocks.iter().filter(|b| blocks.contains(b)).map(|b| is_write(*b)).sum::<usize>() == 1
    }
}

fn loop_vars(e: &IndexExpr, out: &mut Vec<LocalId>) {
    match e {
        IndexExpr::Const(_) | IndexExpr::Fixed(_) => {}
        IndexExpr::LoopVar(v) => out.push(*v),
        IndexExpr::Add(l, r) | IndexExpr::Mul(l, r) => {
            loop_vars(l, out);
            loop_vars(r, out);
        }
    }
}

/// The largest value of `index` has to be below the length of `list`.
struct Guard {
    list: Place,
    index: IndexExpr,
}

struct Plan {
    /// The loops of the nest that can be followed, outermost first, with their ends.
    loops: Vec<(NestLoop, IndexExpr)>,
    guards: Vec<Guard>,
}

fn blocks_of(l: &ForLoop) -> Range<usize> {
    l.blocks.start as usize..l.blocks.end as usize
}

/// The parts of a counted loop, from its header.
fn nest_loop(body: &MirBody, header: usize) -> Option<NestLoop> {
    let block = &body.blocks[header];
    let [Statement { kind: StatementKind::Assign(_, Rvalue::BinaryOp { op: BinOp::Lt, lhs, rhs, .. }), .. }] =
        block.statements.as_slice()
    else {
        return None;
    };
    let TerminatorKind::SwitchInt { targets, .. } = &block.terminator.as_ref()?.kind else {
        return None;
    };
    let id = BasicBlockId(header as u32);
    Some(NestLoop { header: id, body: targets.first()?.1, var: whole_local(lhs)?, end: whole_local(rhs)? })
}

fn plan(body: &MirBody, cfg: &Cfg, facts: &Facts<'_>, cx: Cx<'_>, all: &[ForLoop], nest: &ForLoop) -> Option<Plan> {
    let range = blocks_of(nest);
    let blocks: Vec<usize> = range.clone().filter(|b| *b != range.start + EXIT).collect();
    let size: usize = blocks.iter().map(|&b| body.blocks[b].statements.len() + 1).sum();
    if size > MAX_SIZE {
        return None;
    }
    let mut inside: Vec<Range<usize>> =
        all.iter().map(blocks_of).filter(|r| range.contains(&r.start)).collect();
    inside.sort_by_key(|r| r.start);

    let mut view = View::new(body, cfg, &facts.locals, blocks, Vec::new());
    let mut ends = Vec::new();
    // Blocks in loops that cannot be followed.
    let mut skip: Vec<usize> = (cfg.loops().into_iter())
        .filter(|(h, _)| range.contains(h) && !inside.iter().any(|r| r.start == *h))
        .flat_map(|(_, blocks)| blocks)
        .collect();
    for r in &inside {
        let is_outer = r.start == range.start;
        let end = nest_loop(body, r.start).filter(|_| !skip.contains(&r.start)).and_then(|l| {
            let end = view.local(l.end, (r.start, 0))?;
            let steady = !facts.locals.is_shared(l.var) && view.steps_only(l.var, r);
            steady.then_some((l, end))
        });
        match end {
            Some((l, end)) => {
                view.loops.push(l);
                ends.push(end);
            }
            None if is_outer => return None,
            None => skip.extend(r.clone().filter(|b| *b != r.start + EXIT)),
        }
    }

    let mut guards: Vec<Guard> = Vec::new();
    let wanted = |b: usize| view.blocks.contains(&b) && !skip.contains(&b);
    for_each_index(body, facts, &wanted, &mut |at, place, i, state| {
        if !matches!(place.projection[i], PlaceElem::Index(_)) {
            return;
        }
        let Some((index, fact, Some(list))) = goal(place, i, facts, cx) else {
            return;
        };
        if view.changes.iter().any(|c| c.resizes(&list)) {
            return;
        }
        let Some(index) = view.local(index, at) else { return };
        let same = |g: &Guard| g.index == index && g.list.local == list.local && g.list.projection == place.projection[..i];
        if guards.iter().any(same) || (Prover { facts, state, extra: Vec::new() }).prove(&fact).is_some() {
            return;
        }
        let mut list = place.clone();
        list.projection.truncate(i);
        list.ty = type_after(place, i, &body.locals, cx.tables).expect("a list has a type").clone();
        guards.push(Guard { list, index });
    });
    if guards.is_empty() {
        return None;
    }

    // Only the last rounds of loops that an index depends on have to be computed.
    let mut needed = vec![view.loops[0].var];
    guards.iter().for_each(|g| loop_vars(&g.index, &mut needed));
    for (l, end) in view.loops.iter().zip(&ends).rev() {
        if needed.contains(&l.var) {
            loop_vars(end, &mut needed);
        }
    }
    let loops = view.loops.iter().copied().zip(ends).filter(|(l, _)| needed.contains(&l.var)).collect();
    Some(Plan { loops, guards })
}

/// Adds the statements of a guard.
struct Emit<'a> {
    locals: &'a mut Vec<LocalDecl>,
    out: &'a mut Vec<Statement>,
    span: Span,
    /// The value of each loop variable in the last round.
    last: HashMap<LocalId, Operand>,
}

impl Emit<'_> {
    fn temp(&mut self, ty: Ty, rv: Rvalue) -> Place {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(LocalDecl {
            ty: ty.clone(),
            name: None,
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop: false,
            span: self.span,
        });
        let dst = Place::from_local(id, ty);
        self.out.push(Statement { kind: StatementKind::Assign(dst.clone(), rv), span: self.span });
        dst
    }

    fn binary(&mut self, op: BinOp, lhs: Operand, rhs: Operand) -> Operand {
        Operand::Copy(self.temp(Ty::Bool, Rvalue::BinaryOp { op, lhs, rhs, relaxed: false, nonzero: None }))
    }

    fn not(&mut self, operand: Operand) -> Operand {
        Operand::Copy(self.temp(Ty::Bool, Rvalue::UnaryOp { op: UnaryOp::Not, operand, relaxed: false }))
    }

    /// The result, and whether it wrapped around.
    fn checked(&mut self, op: CheckedU64Op, lhs: Operand, rhs: Operand) -> (Operand, Operand) {
        let both = self.temp(Ty::Tuple(vec![Ty::Usize, Ty::Bool]), Rvalue::CheckedU64Op { op, lhs, rhs });
        let part = |i: usize, ty: Ty| {
            let mut p = both.clone();
            p.projection.push(PlaceElem::TupleIndex(i));
            p.ty = ty;
            Operand::Copy(p)
        };
        (part(0, Ty::Usize), part(1, Ty::Bool))
    }

    fn either(&mut self, a: Option<Operand>, b: Option<Operand>) -> Option<Operand> {
        match (a, b) {
            (Some(a), Some(b)) => Some(self.binary(BinOp::BitOr, a, b)),
            (a, b) => a.or(b),
        }
    }

    /// The largest value of `e`, and whether computing it wrapped around.
    fn largest(&mut self, e: &IndexExpr) -> (Operand, Option<Operand>) {
        let (op, l, r) = match e {
            IndexExpr::Const(c) => return (usize_const(*c), None),
            IndexExpr::Fixed(id) => return (Operand::Copy(Place::from_local(*id, Ty::Usize)), None),
            IndexExpr::LoopVar(v) => return (self.last[v].clone(), None),
            IndexExpr::Add(l, r) => (CheckedU64Op::Add, l, r),
            IndexExpr::Mul(l, r) => (CheckedU64Op::Mul, l, r),
        };
        let (l, l_wraps) = self.largest(l);
        let (r, r_wraps) = self.largest(r);
        let (value, wraps) = self.checked(op, l, r);
        let inner = self.either(l_wraps, r_wraps);
        (value, self.either(inner, Some(wraps)))
    }

    /// True if every loop has a round and every index of the nest is in bounds. Also returns the
    /// largest indices.
    fn guard(&mut self, plan: &Plan) -> (Operand, Vec<(IndexExpr, LocalId)>) {
        let mut wraps = None;
        for (i, (l, end)) in plan.loops.iter().enumerate() {
            let (end, end_wraps) = if i == 0 {
                (Operand::Copy(Place::from_local(l.end, Ty::Usize)), None)
            } else {
                self.largest(end)
            };
            let (last, no_round) = self.checked(CheckedU64Op::Sub, end, usize_const(1));
            wraps = self.either(wraps, end_wraps);
            wraps = self.either(wraps, Some(no_round));
            self.last.insert(l.var, last);
        }
        let mut ok = self.not(wraps.expect("a nest has a loop"));
        let mut largest: Vec<(IndexExpr, LocalId)> = Vec::new();
        for g in &plan.guards {
            let (max, wraps) = self.largest(&g.index);
            // In a local of its own, for the proofs to name.
            let max = self.temp(Ty::Usize, Rvalue::Use(max));
            let len = self.temp(Ty::Usize, Rvalue::ContainerLen(g.list.clone()));
            largest.push((g.index.clone(), max.local));
            let mut fits = self.binary(BinOp::Lt, Operand::Copy(max), Operand::Copy(len));
            if let Some(wraps) = wraps {
                let exact = self.not(wraps);
                fits = self.binary(BinOp::BitAnd, fits, exact);
            }
            let both = Rvalue::BinaryOp { op: BinOp::BitAnd, lhs: ok, rhs: fits, relaxed: false, nonzero: None };
            let place = self.temp(Ty::Bool, both);
            self.locals[place.local.0 as usize].name = Some("lv.guard".into());
            ok = Operand::Copy(place);
        }
        (ok, largest)
    }
}

fn usize_const(c: u64) -> Operand {
    Operand::Const(MirConst::UInt { val: u128::from(c), ty: Ty::Usize })
}

/// The temporaries that only the blocks in `nest` use.
fn own_temps(body: &MirBody, nest: &Range<usize>) -> Vec<LocalId> {
    let mut inside = vec![false; body.locals.len()];
    let mut outside = vec![false; body.locals.len()];
    for (b, block) in body.blocks.iter().enumerate() {
        let is_in = nest.contains(&b) && b != nest.start + EXIT;
        let mut mark = |l: &mut LocalId| (if is_in { &mut inside } else { &mut outside })[l.0 as usize] = true;
        block.statements.iter().for_each(|s| s.kind.clone().for_each_local(&mut mark));
        block.terminator.iter().for_each(|t| t.kind.clone().for_each_place(&mut |p| p.for_each_local(&mut mark)));
    }
    let own = |i: &usize| inside[*i] && !outside[*i] && body.locals[*i].name.is_none();
    (0..body.locals.len()).filter(own).map(|i| LocalId(i as u32)).collect()
}

/// Replaces a nest by: the guard, the copy that needs it, and the nest as it was.
fn split(body: &mut MirBody, nest: &Range<usize>, plan: &Plan) {
    let n = nest.len();
    let (first, exit) = (nest.start, nest.start + EXIT);
    let (fast, slow, merge) = (first, first + 1, first + 2);
    let copy = |c: usize, b: usize| first + 3 + c * n + (b - first);
    let after = |b: usize| match b {
        _ if b == exit => merge,
        _ if b < first => b,
        _ => b + 3 + n,
    };
    let retarget = |t: &mut BasicBlockId, f: &dyn Fn(usize) -> usize| *t = BasicBlockId(f(t.0 as usize) as u32);

    let own = own_temps(body, nest);
    let is_start = |b: &BasicBlockData| {
        matches!(&b.terminator, Some(Terminator { kind: TerminatorKind::Goto { target }, .. }) if target.0 as usize == first)
    };
    let before = (0..first).find(|&b| is_start(&body.blocks[b])).expect("a block before the loop");
    let init = body.blocks[before].statements.pop().expect("the loop variable is set before the loop");
    let span = init.span;
    let mut emit = Emit {
        locals: &mut body.locals,
        out: &mut body.blocks[before].statements,
        span,
        last: HashMap::new(),
    };
    let (ok, largest) = emit.guard(plan);
    let renamed: HashMap<LocalId, LocalId> = (own.into_iter())
        .map(|l| {
            body.locals.push(body.locals[l.0 as usize].clone());
            (l, LocalId(body.locals.len() as u32 - 1))
        })
        .collect();
    for (old, new) in &renamed {
        if let Some(check) = body.call_checks.get(old).copied() {
            body.call_checks.insert(*new, check);
        }
    }

    let mut blocks = std::mem::take(&mut body.blocks);
    let rest = blocks.split_off(nest.end);
    let mut inner = blocks.split_off(first);
    let goto = |target: usize| Terminator {
        kind: TerminatorKind::Goto { target: BasicBlockId(target as u32) },
        span,
    };
    let mut last = std::mem::replace(&mut inner[EXIT], BasicBlockData::new(false));
    last.label = Some("for.ver.exit");
    // The blocks that stay.
    let outside = |list: &mut [BasicBlockData]| {
        for t in list.iter_mut().filter_map(|b| b.terminator.as_mut()) {
            t.kind.for_each_target(&mut |t| retarget(t, &after));
        }
    };
    let mut rest = rest;
    outside(&mut blocks);
    outside(&mut rest);
    outside(std::slice::from_mut(&mut last));
    inner[EXIT].terminator = Some(goto(exit));

    let copied = |c: usize| -> Vec<BasicBlockData> {
        let mut list = inner.clone();
        for (i, b) in list.iter_mut().enumerate() {
            if c == 1 {
                let mut rename = |l: &mut LocalId| *l = renamed.get(l).copied().unwrap_or(*l);
                b.statements.iter_mut().for_each(|s| s.kind.for_each_local(&mut rename));
                b.terminator.iter_mut().for_each(|t| t.kind.for_each_place(&mut |p| p.for_each_local(&mut rename)));
            }
            let Some(t) = &mut b.terminator else { continue };
            let target = |b: usize| if i != EXIT && nest.contains(&b) { copy(c, b) } else { after(b) };
            t.kind.for_each_target(&mut |t| retarget(t, &target));
        }
        list
    };
    let start = |c: usize, label: &'static str| BasicBlockData {
        label: Some(label),
        statements: vec![init.clone()],
        terminator: Some(goto(copy(c, first))),
        is_cleanup: false,
    };
    blocks[before].terminator = Some(Terminator {
        kind: TerminatorKind::SwitchInt {
            discr: ok,
            targets: vec![(1, BasicBlockId(fast as u32))],
            otherwise: BasicBlockId(slow as u32),
            cold_targets: Vec::new(),
        },
        span,
    });
    blocks.extend([start(0, "for.fast"), start(1, "for.slow"), last]);
    blocks.extend(copied(0));
    blocks.extend(copied(1));
    blocks.extend(rest);
    body.blocks = blocks;

    for nest in &mut body.nests {
        retarget(&mut nest.entry, &after);
        for l in &mut nest.loops {
            retarget(&mut l.header, &after);
            retarget(&mut l.body, &after);
        }
    }
    let mut loops: Vec<NestLoop> = plan.loops.iter().map(|(l, _)| *l).collect();
    for l in &mut loops {
        retarget(&mut l.header, &|b| copy(0, b));
        retarget(&mut l.body, &|b| copy(0, b));
    }
    body.nests.push(Nest { entry: BasicBlockId(fast as u32), loops, largest });
}

/// Splits the outermost loops of `loops` where an index needs it.
pub fn version_loops(body: &mut MirBody, loops: &[ForLoop], cx: Cx<'_>) {
    if loops.is_empty() {
        return;
    }
    let known;
    let mut plans: Vec<(Range<usize>, Plan)> = {
        let cfg = Cfg::new(body);
        let facts = Facts::new(body, &cfg, cx, true);
        known = facts.known();
        let outer = loops.iter().filter(|l| l.outermost && cfg.dominates(l.blocks.start as usize, l.blocks.start as usize));
        outer.filter_map(|l| Some((blocks_of(l), plan(body, &cfg, &facts, cx, loops, l)?))).collect()
    };
    // They are about the blocks that are there now.
    body.known = plans.is_empty().then_some(known);
    // The last one first, so that the blocks of the others keep their numbers.
    plans.sort_by_key(|(nest, _)| std::cmp::Reverse(nest.start));
    for (nest, plan) in &plans {
        split(body, nest, plan);
    }
}
