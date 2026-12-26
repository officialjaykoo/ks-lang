//! Large values that are made where they end up, instead of being copied there.
//!
//! `x = move y`, `x = (move y).field` and `x = Some(move y)` need no copy if `y` and that part of `x` are
//! the same memory. They can be if no write to one of them happens while the other one is still needed.
//! This finds such pairs and gives one of the two its place inside of the other. It is what rustc does in
//! `DestinationPropagation` and `RenameReturnPlace`, and also for parts of values. The MIR itself does not
//! change; codegen asks for the places.
//!
//! In the same way, an argument that the caller does not need after the call is passed where it is.

use std::collections::{HashMap, HashSet};

use ks_sema::{LangItem, Ty};
use ks_syntax::ParamConv;

use crate::ir::*;

/// Up to this size, a value without a destructor may be better off in registers.
const PLAIN_BYTES: u64 = 64;
/// Values up to this size are returned in registers.
const SMALL_BYTES: u64 = 16;

#[derive(Debug, Default)]
pub struct InPlace {
    /// The locals that lie in a part of another one, or are the same as it. That one is in no other.
    pub places: HashMap<LocalId, Place>,
    /// The arguments, by the block of the call and their number, that the callee may have as its own
    /// where they are.
    pub args: HashSet<(usize, usize)>,
}

impl InPlace {
    /// Whether `a` and `b` are the same memory.
    pub fn same(&self, a: &Place, b: &Place) -> bool {
        let (Some((l, pa)), Some((m, pb))) = (self.find(a), self.find(b)) else { return false };
        l == m && pa == pb
    }

    /// Whether `a` and `b` are parts of the same local.
    pub fn share(&self, a: &Place, b: &Place) -> bool {
        let root = |p: &Place| self.places.get(&p.local).map_or(p.local, |h| h.local);
        root(a) == root(b)
    }

    fn find(&self, p: &Place) -> Option<(LocalId, Vec<PlaceElem>)> {
        let own = path(p)?;
        Some(match self.places.get(&p.local) {
            Some(host) => (host.local, [&host.projection, own].concat()),
            None => (p.local, own.to_vec()),
        })
    }
}

/// What one statement or terminator does with the locals that matter here, by their number.
#[derive(Default)]
struct Step {
    reads: Vec<usize>,
    /// Written as a whole, or in part.
    whole: Option<usize>,
    part: Vec<usize>,
    /// Moved out or dropped as a whole.
    gone: Vec<usize>,
    /// It may write its result before it has read everything.
    is_call: bool,
}

type Bits = Vec<u64>;

fn set(bits: &mut [u64], i: usize) {
    bits[i / 64] |= 1 << (i % 64);
}

fn clear(bits: &mut [u64], i: usize) {
    bits[i / 64] &= !(1 << (i % 64));
}

fn has(bits: &[u64], i: usize) -> bool {
    bits[i / 64] >> (i % 64) & 1 == 1
}

/// Adds `from` to `to`, and tells whether that changed it.
fn join(to: &mut [u64], from: &[u64]) -> bool {
    let mut changed = false;
    for (t, f) in to.iter_mut().zip(from) {
        changed |= *f & !*t != 0;
        *t |= f;
    }
    changed
}

/// The projection of a place that is a fixed part of its local.
fn path(p: &Place) -> Option<&[PlaceElem]> {
    let fixed = |e: &PlaceElem| matches!(e, PlaceElem::Field(_) | PlaceElem::TupleIndex(_) | PlaceElem::Downcast(_));
    p.projection.iter().all(fixed).then_some(&p.projection)
}

/// Whether two parts of one value have no byte in common.
fn apart(a: &[PlaceElem], b: &[PlaceElem]) -> bool {
    match a.iter().zip(b).find(|(x, y)| x != y) {
        Some((PlaceElem::Field(_), PlaceElem::Field(_)) | (PlaceElem::TupleIndex(_), PlaceElem::TupleIndex(_))) => true,
        // Different variants, or one is a part of the other.
        _ => false,
    }
}

/// The type of the part `path` of a value of type `ty`.
fn part_ty(mir: &MirModule, ty: &Ty, path: &[PlaceElem]) -> Option<Ty> {
    let mut ty = ty.clone();
    let mut variant = None;
    for e in path {
        ty = match (e, &ty) {
            (PlaceElem::Downcast(v), Ty::Enum(_)) => {
                variant = Some(*v);
                continue;
            }
            (PlaceElem::Field(f), Ty::Enum(id)) => mir.enums[*id].variants[variant.take()?].fields.get(*f)?.1.clone(),
            (PlaceElem::Field(f), Ty::Struct(id)) => mir.structs[*id].fields.get(*f)?.1.clone(),
            (PlaceElem::Field(f), Ty::Closure(id)) => mir.structs[mir.closures[*id].env_struct_id].fields.get(*f)?.1.clone(),
            (PlaceElem::TupleIndex(i), Ty::Tuple(tys)) => tys.get(*i)?.clone(),
            _ => return None,
        };
    }
    variant.is_none().then_some(ty)
}

/// Whether a value of type `ty` can have the address of a local in it.
fn may_point(mir: &MirModule, ty: &Ty, seen: &mut HashSet<Ty>) -> bool {
    if !seen.insert(ty.clone()) {
        return false;
    }
    match ty {
        Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) | Ty::Ptr(_) | Ty::CapturePtr { .. } | Ty::BoxedFn { .. } => true,
        Ty::Struct(s) => {
            let owns = matches!(mir.structs[*s].lang, Some(LangItem::List | LangItem::Box | LangItem::String | LangItem::Bytes));
            mir.structs[*s].fields.iter().any(|(_, t)| match t {
                Ty::Ptr(of) if owns => may_point(mir, of, seen),
                t => may_point(mir, t, seen),
            })
        }
        Ty::Enum(e) => mir.enums[*e].variants.iter().flat_map(|v| &v.fields).any(|(_, t)| may_point(mir, t, seen)),
        Ty::Tuple(ts) => ts.iter().any(|t| may_point(mir, t, seen)),
        Ty::Array { elem, .. } => may_point(mir, elem, seen),
        Ty::Closure(c) => may_point(mir, &Ty::Struct(mir.closures[*c].env_struct_id), seen),
        _ => false,
    }
}

/// The blocks that each block can really lead to. Lowering ends every value with a drop behind a flag, and
/// most flags are known.
fn next_blocks(body: &MirBody) -> Vec<Vec<usize>> {
    let mut is_flag: Vec<bool> = body.locals.iter().map(|d| d.ty == Ty::Bool).collect();
    body.params.iter().for_each(|p| is_flag[p.0 as usize] = false);
    for b in &body.blocks {
        for s in &b.statements {
            match &s.kind {
                StatementKind::Assign(_, Rvalue::Use(Operand::Const(MirConst::Bool(_)))) => {}
                StatementKind::Assign(d, rv) => {
                    is_flag[d.local.0 as usize] = false;
                    if let Rvalue::Ref { place, .. } = rv {
                        is_flag[place.local.0 as usize] = false;
                    }
                }
                StatementKind::BindBorrow { place, .. } => is_flag[place.local.0 as usize] = false,
                _ => {}
            }
        }
        if let Some(TerminatorKind::Call { args, destination, .. }) = b.terminator.as_ref().map(|t| &t.kind) {
            let inout = args.iter().filter_map(|a| if let MirArg::Inout(p) = a { Some(p) } else { None });
            inout.chain(destination).for_each(|p| is_flag[p.local.0 as usize] = false);
        }
    }
    let mut number = HashMap::new();
    for l in (0..is_flag.len()).filter(|&l| is_flag[l]) {
        number.insert(LocalId(l as u32), number.len());
    }

    // For each flag, whether it may be false (the first half) and true.
    let n = number.len();
    let mut at: Vec<Option<Bits>> = vec![None; body.blocks.len()];
    at[0] = Some(vec![u64::MAX; (2 * n).div_ceil(64)]);
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); body.blocks.len()];
    let mut work = vec![0];
    while let Some(b) = work.pop() {
        let block = &body.blocks[b];
        let mut now = at[b].clone().expect("reached");
        for s in &block.statements {
            if let StatementKind::Assign(d, Rvalue::Use(Operand::Const(MirConst::Bool(v)))) = &s.kind
                && let Some(&i) = number.get(&d.local)
            {
                let (yes, no) = if *v { (i + n, i) } else { (i, i + n) };
                set(&mut now, yes);
                clear(&mut now, no);
            }
        }
        let Some(t) = &block.terminator else { continue };
        let mut go = |to: usize, state: &Bits| {
            if !next[b].contains(&to) {
                next[b].push(to);
            }
            match &mut at[to] {
                Some(old) => {
                    if join(old, state) {
                        work.push(to);
                    }
                }
                none => {
                    *none = Some(state.clone());
                    work.push(to);
                }
            }
        };
        let flag = match &t.kind {
            TerminatorKind::SwitchInt { discr: Operand::Copy(p) | Operand::Move(p), .. } => number.get(&p.local).copied(),
            _ => None,
        };
        if let (Some(i), TerminatorKind::SwitchInt { targets, otherwise, .. }) = (flag, &t.kind) {
            for v in [0, 1] {
                if has(&now, i + v * n) {
                    let to = targets.iter().find(|(x, _)| *x == v as u128).map_or(*otherwise, |(_, to)| *to);
                    let mut state = now.clone();
                    clear(&mut state, i + (1 - v) * n);
                    go(to.0 as usize, &state);
                }
            }
        } else {
            t.kind.successors().into_iter().for_each(|to| go(to.0 as usize, &now));
        }
    }
    next
}

/// Two places with the same value after a statement, of which one could be the other.
struct Pair {
    a: (usize, Vec<PlaceElem>),
    b: (usize, Vec<PlaceElem>),
}

struct Finder<'a> {
    mir: &'a MirModule,
    body: &'a MirBody,
    /// The locals that matter, and their numbers.
    locals: Vec<LocalId>,
    number: HashMap<LocalId, usize>,
    /// For each of them, those that must keep their value while it is written.
    clash: Vec<Bits>,
    /// The local that each one lies in, and where. At first, itself.
    host: Vec<(usize, Vec<PlaceElem>)>,
    members: Vec<Vec<usize>>,
}

impl Finder<'_> {
    fn number(&self, p: &Place) -> Option<usize> {
        self.number.get(&p.local).copied()
    }

    fn ty(&self, i: usize) -> &Ty {
        &self.body.locals[self.locals[i].0 as usize].ty
    }

    /// Puts one of the two into the other, with all that lies in it, if nothing is in the way.
    fn merge(&mut self, pair: &Pair) {
        let whole = |(l, path): &(usize, Vec<PlaceElem>)| {
            let (root, at) = &self.host[*l];
            (*root, [at.as_slice(), path].concat())
        };
        let ((mut a, mut at_a), (mut b, mut at_b)) = (whole(&pair.a), whole(&pair.b));
        if a == b {
            return;
        }
        // The payload of an enum is where it is in another value of the same type.
        while !at_a.is_empty() && at_a.last() == at_b.last() {
            at_a.pop();
            at_b.pop();
        }
        let is_ret = |i: usize| self.locals[i] == RETURN_PLACE;
        if !at_a.is_empty() || (at_b.is_empty() && is_ret(a)) {
            std::mem::swap(&mut a, &mut b);
            std::mem::swap(&mut at_a, &mut at_b);
        }
        if !at_a.is_empty() || is_ret(a) || part_ty(self.mir, self.ty(b), &at_b).as_ref() != Some(self.ty(a)) {
            return;
        }
        let fits = |x: usize| {
            let at_x = [at_b.as_slice(), &self.host[x].1].concat();
            self.members[b].iter().all(|&y| {
                (!has(&self.clash[x], y) && !has(&self.clash[y], x)) || apart(&at_x, &self.host[y].1)
            })
        };
        if !self.members[a].iter().all(|&x| fits(x)) {
            return;
        }
        for x in std::mem::take(&mut self.members[a]) {
            let at = [at_b.as_slice(), &self.host[x].1].concat();
            self.host[x] = (b, at);
            self.members[b].push(x);
        }
    }
}

/// `size` is the number of bytes of a type. Finds nothing with `KSC_NO_IN_PLACE=1` in the environment of
/// the compiler: a program whose output changes with it has two values in one place that must be apart.
pub fn find(mir: &MirModule, body: &MirBody, size: &dyn Fn(&Ty) -> u64) -> InPlace {
    if std::env::var_os("KSC_NO_IN_PLACE").is_some_and(|v| !v.is_empty()) {
        return InPlace::default();
    }
    let mut known: HashMap<&Ty, bool> = HashMap::new();
    let mut is_big = vec![false; body.locals.len()];
    for (l, d) in body.locals.iter().enumerate() {
        is_big[l] = !d.is_param_ptr
            && d.ty.is_aggregate()
            && *known.entry(&d.ty).or_insert_with(|| {
                let bytes = size(&d.ty);
                bytes > PLAIN_BYTES || (bytes > SMALL_BYTES && mir.ty_needs_drop(&d.ty))
            });
    }
    body.params.iter().for_each(|p| is_big[p.0 as usize] = false);

    // What is only ever made and moved as a whole, or is in memory for a call, loses nothing by being in
    // memory. The parts of others may be in registers.
    let mut in_calls = vec![false; body.locals.len()];
    let mut in_parts = vec![false; body.locals.len()];
    for b in &body.blocks {
        let mut see = |p: &Place| in_parts[p.local.0 as usize] |= !p.projection.is_empty() && !p.ty.is_aggregate();
        b.statements.iter().for_each(|s| s.kind.each_place(&mut see));
        if let Some(t) = &b.terminator {
            t.kind.each_place(&mut |p| in_calls[p.local.0 as usize] |= is_big[p.local.0 as usize]);
        }
    }
    in_calls[RETURN_PLACE.0 as usize] = true;
    let is_fit = |p: &Place| {
        let l = p.local.0 as usize;
        is_big[l] && (in_calls[l] || !in_parts[l])
    };

    let mut finder =
        Finder { mir, body, locals: Vec::new(), number: HashMap::new(), clash: Vec::new(), host: Vec::new(), members: Vec::new() };
    let mut pairs = Vec::new();
    let mut args = Vec::new();
    let mut number = |p: &Place| {
        *finder.number.entry(p.local).or_insert_with(|| {
            finder.locals.push(p.local);
            finder.locals.len() - 1
        })
    };
    let cold: HashSet<usize> = (body.blocks.iter())
        .filter_map(|b| match b.terminator.as_ref().map(|t| &t.kind) {
            Some(TerminatorKind::SwitchInt { cold_targets, .. }) => Some(cold_targets),
            _ => None,
        })
        .flatten()
        .map(|b| b.0 as usize)
        .collect();
    for (b, block) in body.blocks.iter().enumerate() {
        for s in &block.statements {
            let StatementKind::Assign(dst, rv) = &s.kind else { continue };
            let Some(at) = path(dst).filter(|_| is_fit(dst)) else { continue };
            let mut add = |rest: &[PlaceElem], op: &Operand| {
                if let Operand::Copy(src) | Operand::Move(src) = op
                    && let Some(from) = path(src)
                    && is_fit(src)
                {
                    let a = (number(dst), [at, rest].concat());
                    pairs.push((cold.contains(&b), Pair { a, b: (number(src), from.to_vec()) }));
                }
            };
            match rv {
                Rvalue::Use(op) => add(&[], op),
                Rvalue::Aggregate { kind, operands } => {
                    for (i, op) in operands.iter().enumerate() {
                        match kind {
                            AggregateKind::Struct(_) | AggregateKind::Closure(_) => add(&[PlaceElem::Field(i)], op),
                            AggregateKind::Tuple => add(&[PlaceElem::TupleIndex(i)], op),
                            AggregateKind::Enum { variant_idx, .. } => {
                                add(&[PlaceElem::Downcast(*variant_idx), PlaceElem::Field(i)], op)
                            }
                            AggregateKind::Array(_) => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(TerminatorKind::Call { callee: MirCallee::Fn(f), args: given, .. }) = block.terminator.as_ref().map(|t| &t.kind) {
            let callee = &mir.functions[*f];
            for (i, (param, arg)) in callee.params.iter().zip(given).enumerate() {
                if let MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) = arg
                    && !callee.is_c_abi
                    && param.ty.is_aggregate()
                    && !matches!(param.conv, ParamConv::Let)
                    && path(p).is_some()
                    && is_fit(p)
                {
                    args.push((b, i, number(p)));
                }
            }
        }
    }
    if pairs.is_empty() && args.is_empty() {
        return InPlace::default();
    }
    let n = finder.locals.len();
    finder.host = (0..n).map(|i| (i, Vec::new())).collect();
    finder.members = (0..n).map(|i| vec![i]).collect();

    let next = next_blocks(body);
    let (steps, pinned) = steps(&finder);
    let words = n.div_ceil(64);
    let blocks = body.blocks.len();
    let mut preds = vec![Vec::new(); blocks];
    for (b, to) in next.iter().enumerate() {
        to.iter().for_each(|&t| preds[t].push(b));
    }

    // What may have a value at the start of each block.
    let mut init: Vec<Option<Bits>> = vec![None; blocks];
    init[0] = Some(vec![0; words]);
    let mut work = vec![0];
    let run = |now: &mut Bits, step: &Step| {
        step.gone.iter().for_each(|&i| clear(now, i));
        step.whole.iter().chain(&step.part).for_each(|&i| set(now, i));
    };
    while let Some(b) = work.pop() {
        let mut now = init[b].clone().expect("reached");
        steps[b].iter().for_each(|s| run(&mut now, s));
        for &to in &next[b] {
            let changed = match &mut init[to] {
                Some(old) => join(old, &now),
                none => {
                    *none = Some(now.clone());
                    true
                }
            };
            if changed {
                work.push(to);
            }
        }
    }

    // What is read later, at the start of each block.
    let back = |now: &mut Bits, step: &Step| {
        step.whole.iter().for_each(|&i| clear(now, i));
        step.reads.iter().for_each(|&i| set(now, i));
    };
    let mut live: Vec<Bits> = vec![vec![0; words]; blocks];
    let mut work: Vec<usize> = (0..blocks).filter(|&b| init[b].is_some()).collect();
    let mut waits = vec![true; blocks];
    while let Some(b) = work.pop() {
        waits[b] = false;
        let mut now = vec![0; words];
        next[b].iter().for_each(|&to| _ = join(&mut now, &live[to]));
        steps[b].iter().rev().for_each(|s| back(&mut now, s));
        if join(&mut live[b], &now) {
            for &p in &preds[b] {
                if !std::mem::replace(&mut waits[p], true) {
                    work.push(p);
                }
            }
        }
    }

    finder.clash = vec![vec![0; words]; n];
    // What is needed after the call at the end of a block.
    let mut after_call: HashMap<usize, Bits> = args.iter().map(|&(b, ..)| (b, Vec::new())).collect();
    for b in 0..blocks {
        let Some(mut has_value) = init[b].clone() else { continue };
        if steps[b].is_empty() {
            continue;
        }
        let after: Vec<Bits> = (steps[b].iter())
            .map(|s| {
                run(&mut has_value, s);
                has_value.clone()
            })
            .collect();
        let mut later = vec![0; words];
        next[b].iter().for_each(|&to| _ = join(&mut later, &live[to]));
        for (i, step) in steps[b].iter().enumerate().rev() {
            let needed: Bits = (0..words).map(|w| (later[w] | pinned[w]) & after[i][w]).collect();
            for &d in step.whole.iter().chain(&step.part) {
                join(&mut finder.clash[d], &needed);
                if step.is_call {
                    step.reads.iter().for_each(|&r| set(&mut finder.clash[d], r));
                }
                clear(&mut finder.clash[d], d);
            }
            if step.is_call && i + 1 == steps[b].len()
                && let Some(slot) = after_call.get_mut(&b)
            {
                *slot = needed;
            }
            back(&mut later, step);
        }
    }

    pairs.iter().filter(|(cold, _)| !cold).for_each(|(_, p)| finder.merge(p));
    pairs.iter().filter(|(cold, _)| *cold).for_each(|(_, p)| finder.merge(p));

    let mut found = InPlace::default();
    for (i, (host, at)) in finder.host.iter().enumerate() {
        if *host != i {
            let place = Place { local: finder.locals[*host], projection: at.clone(), ty: finder.ty(i).clone() };
            found.places.insert(finder.locals[i], place);
        }
    }
    for (b, i, l) in args {
        let Some(TerminatorKind::Call { callee, args: given, destination, .. }) = body.blocks[b].terminator.as_ref().map(|t| &t.kind) else {
            continue;
        };
        let MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) = &given[i] else { continue };
        let needed = &after_call[&b];
        // An unreachable block has no answer.
        if needed.is_empty() {
            continue;
        }
        let (root, at) = &finder.host[l];
        let at = [at.as_slice(), &p.projection].concat();
        let is_needed = finder.members[*root].iter().any(|&m| has(needed, m) && !apart(&at, &finder.host[m].1));
        let mut others = 0;
        let mut see = |q: &Place| others += usize::from(found.share(p, q));
        callee.each_operand(&mut |op| {
            if let Operand::Copy(q) | Operand::Move(q) = op {
                see(q);
            }
        });
        for a in given {
            match a {
                MirArg::Operand(Operand::Copy(q) | Operand::Move(q)) | MirArg::Inout(q) => see(q),
                MirArg::Operand(Operand::Const(_)) => {}
            }
        }
        destination.iter().for_each(see);
        if !is_needed && others == 1 {
            found.args.insert((b, i));
        }
    }
    found
}

/// What each block does with the locals of `finder`, and which of them something may point to.
fn steps(finder: &Finder<'_>) -> (Vec<Vec<Step>>, Bits) {
    let (mir, body) = (finder.mir, finder.body);
    let mut pinned = vec![0; finder.locals.len().div_ceil(64)];
    let mut pin = |p: &Place| {
        let is_inside = !p.projection.iter().any(|e| matches!(e, PlaceElem::Deref | PlaceElem::DerefCapture));
        if let Some(i) = finder.number(p).filter(|_| is_inside) {
            set(&mut pinned, i);
        }
    };
    let mut points: HashMap<Ty, bool> = HashMap::new();
    let mut can_point = |ty: &Ty| *points.entry(ty.clone()).or_insert_with(|| may_point(mir, ty, &mut HashSet::new()));
    let add = |list: &mut Vec<usize>, p: &Place| list.extend(finder.number(p));
    let write = |step: &mut Step, p: &Place| {
        if p.projection.is_empty() {
            step.whole = finder.number(p);
        } else {
            // Through an index or a pointer, it also reads where that is.
            if path(p).is_none() {
                add(&mut step.reads, p);
            }
            add(&mut step.part, p);
        }
    };
    let read = |step: &mut Step, op: &Operand| {
        if let Operand::Copy(p) | Operand::Move(p) = op {
            add(&mut step.reads, p);
            if matches!(op, Operand::Move(_)) && p.projection.is_empty() {
                add(&mut step.gone, p);
            }
        }
    };
    let takes = |callee: &MirCallee, i: usize| {
        matches!(callee, MirCallee::Fn(f) if mir.functions[*f].params.get(i).is_some_and(|p| !matches!(p.conv, ParamConv::Let)))
    };
    let steps = (body.blocks.iter())
        .map(|b| {
            let mut out = Vec::new();
            for s in &b.statements {
                let mut step = Step::default();
                match &s.kind {
                    StatementKind::Assign(dst, rv) => {
                        rv.each_operand(&mut |op| read(&mut step, op));
                        match rv {
                            Rvalue::Ref { place, .. }
                            | Rvalue::Slice { base: MirSliceBase::Place(place), .. } => {
                                add(&mut step.reads, place);
                                pin(place);
                            }
                            Rvalue::Discriminant(place)
                            | Rvalue::ContainerLen(place)
                            | Rvalue::SimdLoad { src: MirSliceBase::Place(place), .. } => add(&mut step.reads, place),
                            _ => {}
                        }
                        write(&mut step, dst);
                    }
                    StatementKind::BindBorrow { place, .. } => {
                        add(&mut step.reads, place);
                        pin(place);
                    }
                    StatementKind::SimdStore { dst, .. } => {
                        s.kind.each_operand(&mut |op| read(&mut step, op));
                        add(&mut step.reads, dst);
                        add(&mut step.part, dst);
                    }
                    StatementKind::SetDiscriminant { place, .. } => add(&mut step.part, place),
                    StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => {}
                }
                if !(step.reads.is_empty() && step.whole.is_none() && step.part.is_empty()) {
                    out.push(step);
                }
            }
            let mut step = Step::default();
            match b.terminator.as_ref().map(|t| &t.kind) {
                Some(TerminatorKind::Call { callee, args, destination, .. }) => {
                    step.is_call = true;
                    callee.each_operand(&mut |op| read(&mut step, op));
                    let mut keeps = destination.as_ref().is_some_and(|d| can_point(&d.ty));
                    for (i, a) in args.iter().enumerate() {
                        match a {
                            // A `let` parameter only borrows the value, also where the operand is a move: the
                            // caller drops it, at the end of the statement.
                            MirArg::Operand(Operand::Move(p)) if !takes(callee, i) => add(&mut step.reads, p),
                            MirArg::Operand(op) => read(&mut step, op),
                            MirArg::Inout(p) => {
                                add(&mut step.reads, p);
                                add(&mut step.part, p);
                                keeps |= can_point(&p.ty);
                            }
                        }
                    }
                    if let MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. } = callee {
                        add(&mut step.reads, p);
                        add(&mut step.part, p);
                        pin(p);
                    }
                    if keeps {
                        for a in args {
                            match a {
                                MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) | MirArg::Inout(p) => pin(p),
                                MirArg::Operand(Operand::Const(_)) => {}
                            }
                        }
                    }
                    if let Some(d) = destination {
                        write(&mut step, d);
                    }
                }
                Some(TerminatorKind::Drop { place, .. }) => {
                    add(&mut step.reads, place);
                    if place.projection.is_empty() {
                        add(&mut step.gone, place);
                    }
                }
                Some(TerminatorKind::SwitchInt { discr, .. }) => read(&mut step, discr),
                Some(TerminatorKind::Return) => step.reads.extend(finder.number.get(&RETURN_PLACE)),
                _ => {}
            }
            if step.is_call || !step.reads.is_empty() {
                out.push(step);
            }
            out
        })
        .collect();
    (steps, pinned)
}
