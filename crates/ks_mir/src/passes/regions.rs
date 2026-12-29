//! Keeps the memory of a `region` that a loop opens again and again.
//!
//! Lowering makes the region where its block starts and frees all of its chunks where the block
//! ends. In a loop, this pass makes the region once, on the way into the loop, empties it at the end of
//! each round (`Region.__reset`), and frees it on every way out of the loop that does not free it
//! already. The round ends exactly where the region was freed before, so what cannot outlive the
//! block (E0035) cannot see the memory of another round either.
//!
//! A loop here is a strongly connected part of the control flow, so it is the outermost one, and
//! `break`, `return` and `?` are the edges that leave it.
//!
//! The region stays as it is if the loop, while the region is closed, calls something that may
//! come back to this function: each level of the recursion would hold memory.

use std::collections::{HashMap, HashSet};

use ks_sema::{HirModule, LangItem, Ty};

use crate::ir::*;

/// The local of a `region`, and the one that says whether it is open.
pub type RegionLocals = (LocalId, LocalId);

/// Whether a region is open: a set of these.
const CLOSED: u8 = 1;
const OPEN: u8 = 2;

/// Set by `KSC_NO_REGION_REUSE=1` in the environment of the compiler, so that a test with a malloc
/// that never gives an address twice still finds pointers into a region that ended.
fn is_off() -> bool {
    std::env::var_os("KSC_NO_REGION_REUSE").is_some_and(|v| !v.is_empty())
}

/// `regions`: those of each body.
pub fn keep_memory<'a>(bodies: &mut [MirBody], regions: impl IntoIterator<Item = &'a [RegionLocals]>, hir: &HirModule) {
    let Some((new, reset)) = hir.region_fns else { return };
    if is_off() {
        return;
    }
    let mut calls = None;
    for (f, regions) in regions.into_iter().enumerate() {
        for &(region, flag) in regions {
            // One loop at a time: the edges between two of them change.
            let mut skip = HashSet::new();
            while let Some((plan, sites)) = Plan::find(&bodies[f], region, flag, &skip, hir) {
                let is_kept = plan.as_ref().is_some_and(|p| {
                    let calls = calls.get_or_insert_with(|| Calls::new(bodies, hir));
                    !calls.reach(&p.calls_closed, bodies[f].fn_id)
                });
                match plan {
                    Some(p) if is_kept => p.apply(&mut bodies[f], new, reset),
                    _ => skip.extend(sites),
                }
            }
        }
    }
}

/// For each function: it calls one that can come back to it.
pub fn comes_back(bodies: &[MirBody], hir: &HirModule) -> Vec<bool> {
    let calls = Calls::new(bodies, hir);
    let is_direct = |c: &&Callee| matches!(c, Callee::Fn(_));
    // Closures and threads are no direct calls, but what they run is a `Fn` too.
    (0..bodies.len()).map(|f| calls.next[f].iter().filter(is_direct).any(|c| calls.reach(&[*c], f))).collect()
}

/// What to change for one region in one loop.
struct Plan {
    region: LocalId,
    /// The statements that set the region, by block.
    sites: Vec<(usize, usize)>,
    drops: Vec<usize>,
    /// The edges into the loop.
    entries: Vec<(usize, usize)>,
    /// The edges out of it where the region is closed.
    exits: Vec<(usize, usize)>,
    /// The blocks that end with a call while the region may be closed.
    calls_closed: Vec<Callee>,
}

/// What a call runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Callee {
    Fn(usize),
    /// A closure in a `Box`.
    Boxed,
    /// Code that is not KS-Lang, which may call back.
    Extern,
    /// Some `Drop` of the program.
    Drop,
}

impl Plan {
    /// The next loop that opens `region`, but for those with a site in `skip`: its sites, and the
    /// plan if the region can be kept.
    fn find(
        body: &MirBody,
        region: LocalId,
        flag: LocalId,
        skip: &HashSet<(usize, usize)>,
        hir: &HirModule,
    ) -> Option<(Option<Plan>, Vec<(usize, usize)>)> {
        let sets = |s: &Statement| matches!(&s.kind, StatementKind::Assign(p, _) if p.local == region && p.projection.is_empty());
        let mut all: Vec<(usize, usize)> = Vec::new();
        for (b, block) in body.blocks.iter().enumerate() {
            all.extend(block.statements.iter().enumerate().filter(|(_, s)| sets(s)).map(|(i, _)| (b, i)));
        }
        all.retain(|site| !skip.contains(site));
        if all.is_empty() {
            return None;
        }
        let loops = components(body);
        let id = all.iter().find_map(|(b, _)| loops[*b])?;
        let is_in = |b: usize| loops[b] == Some(id);
        let sites: Vec<_> = all.into_iter().filter(|(b, _)| is_in(*b)).collect();
        let states = States::new(body, flag);

        let mut plan = Plan {
            region,
            sites: sites.clone(),
            drops: Vec::new(),
            entries: Vec::new(),
            exits: Vec::new(),
            calls_closed: Vec::new(),
        };
        let mut is_ok = !is_in(START_BLOCK.0 as usize);
        for (b, block) in body.blocks.iter().enumerate() {
            let Some(t) = &block.terminator else { continue };
            if states.start[b] == 0 {
                continue;
            }
            for (to, state) in states.edges(body, b) {
                match (is_in(b), is_in(to)) {
                    _ if state == 0 => {}
                    (false, true) => {
                        is_ok &= state == CLOSED;
                        plan.entries.push((b, to));
                    }
                    // An open region is freed on the way that is left.
                    (true, false) if state == CLOSED => plan.exits.push((b, to)),
                    (true, false) => is_ok &= state == OPEN,
                    _ => {}
                }
            }
            if !is_in(b) {
                continue;
            }
            match &t.kind {
                TerminatorKind::Drop { place, .. } if place.local == region => {
                    is_ok &= place.projection.is_empty();
                    plan.drops.push(b);
                }
                kind if states.end(body, b) != OPEN => callees(kind, hir, &mut plan.calls_closed),
                _ => {}
            }
        }
        Some((is_ok.then_some(plan), sites))
    }

    fn apply(self, body: &mut MirBody, new: usize, reset: usize) {
        let (first, at) = self.sites[0];
        let span = body.blocks[first].statements[at].span;
        let ty = body.locals[self.region.0 as usize].ty.clone();
        let region = Place::from_local(self.region, ty);
        let call = |f: usize, args, destination, target| TerminatorKind::Call {
            callee: MirCallee::Fn(f),
            args,
            destination,
            target: Some(target),
            relaxed: false,
        };
        // The new region that the block makes is not used, and has nothing to free.
        for (b, i) in &self.sites {
            body.blocks[*b].statements[*i].kind = StatementKind::Nop;
        }
        for b in self.drops {
            let t = body.blocks[b].terminator.as_mut().expect("a drop");
            if let TerminatorKind::Drop { target, .. } = t.kind {
                t.kind = call(reset, vec![MirArg::Inout(region.clone())], None, target);
            }
        }
        let make = |to: usize| call(new, Vec::new(), Some(region.clone()), BasicBlockId(to as u32));
        for (from, to) in self.entries {
            let t = body.blocks[from].terminator.as_mut().expect("an edge");
            match t.kind {
                // Without a new block, the block before a loop stays the one that proofs name.
                TerminatorKind::Goto { .. } => t.kind = make(to),
                _ => split_edge(body, from, to, make(to), span),
            }
        }
        for (from, to) in self.exits {
            let drop = TerminatorKind::Drop { place: region.clone(), target: BasicBlockId(to as u32) };
            split_edge(body, from, to, drop, span);
        }
        body.known = None;
    }
}

/// Puts a block with `kind` on the edge.
fn split_edge(body: &mut MirBody, from: usize, to: usize, kind: TerminatorKind, span: ks_syntax::Span) {
    let id = BasicBlockId(body.blocks.len() as u32);
    let mut block = BasicBlockData::new(false);
    block.terminator = Some(Terminator { kind, span });
    body.blocks.push(block);
    let t = body.blocks[from].terminator.as_mut().expect("an edge");
    t.kind.for_each_target(&mut |t| {
        if t.0 as usize == to {
            *t = id;
        }
    });
}

/// Whether a region is open at the start of each block; 0 for a block that cannot run.
struct States {
    flag: LocalId,
    start: Vec<u8>,
}

impl States {
    fn new(body: &MirBody, flag: LocalId) -> Self {
        let mut states = States { flag, start: vec![0; body.blocks.len()] };
        states.start[0] = CLOSED;
        let mut todo = vec![0];
        while let Some(b) = todo.pop() {
            for (to, state) in states.edges(body, b) {
                if state & !states.start[to] != 0 {
                    states.start[to] |= state;
                    todo.push(to);
                }
            }
        }
        states
    }

    /// At the end of block `b`.
    fn end(&self, body: &MirBody, b: usize) -> u8 {
        let mut state = self.start[b];
        for s in &body.blocks[b].statements {
            if let StatementKind::Assign(p, value) = &s.kind
                && p.local == self.flag
            {
                state = match value {
                    Rvalue::Use(Operand::Const(MirConst::Bool(true))) => OPEN,
                    Rvalue::Use(Operand::Const(MirConst::Bool(false))) => CLOSED,
                    _ => OPEN | CLOSED,
                };
            }
        }
        state
    }

    /// The blocks after `b`, and what is known on the way to each.
    fn edges(&self, body: &MirBody, b: usize) -> Vec<(usize, u8)> {
        let end = self.end(body, b);
        let Some(t) = &body.blocks[b].terminator else { return Vec::new() };
        let mut out: HashMap<usize, u8> = HashMap::new();
        match &t.kind {
            TerminatorKind::SwitchInt { discr: Operand::Copy(p) | Operand::Move(p), targets, otherwise, .. }
                if p.local == self.flag =>
            {
                let mut rest = end;
                for (value, to) in targets {
                    let state = if *value == 0 { CLOSED } else { OPEN };
                    *out.entry(to.0 as usize).or_default() |= end & state;
                    rest &= !state;
                }
                *out.entry(otherwise.0 as usize).or_default() |= rest;
            }
            kind => out.extend(kind.successors().into_iter().map(|to| (to.0 as usize, end))),
        }
        let mut out: Vec<_> = out.into_iter().collect();
        out.sort_unstable();
        out
    }
}

/// For each block the loop it is in: the strongly connected part of the control flow, if that has
/// a cycle. Tarjan's algorithm, without recursion.
fn components(body: &MirBody) -> Vec<Option<usize>> {
    let n = body.blocks.len();
    let next: Vec<Vec<usize>> = (body.blocks.iter())
        .map(|b| b.terminator.iter().flat_map(|t| t.kind.successors()).map(|t| t.0 as usize).collect())
        .collect();
    let mut out = vec![None; n];
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut on_stack = vec![false; n];
    let (mut stack, mut count) = (Vec::new(), 0);
    let mut work = vec![(0, 0)];
    while let Some(&mut (b, ref mut i)) = work.last_mut() {
        if *i == 0 {
            index[b] = count;
            low[b] = count;
            count += 1;
            stack.push(b);
            on_stack[b] = true;
        }
        if let Some(&s) = next[b].get(*i) {
            *i += 1;
            if index[s] == usize::MAX {
                work.push((s, 0));
            } else if on_stack[s] {
                low[b] = low[b].min(index[s]);
            }
            continue;
        }
        work.pop();
        if let Some(&(parent, _)) = work.last() {
            low[parent] = low[parent].min(low[b]);
        }
        if low[b] == index[b] {
            let from = stack.iter().rposition(|&s| s == b).expect("on the stack");
            let part = stack.split_off(from);
            let has_cycle = part.len() > 1 || next[b].contains(&b);
            for s in part {
                on_stack[s] = false;
                out[s] = has_cycle.then_some(b);
            }
        }
    }
    out
}

/// What a block that ends with `kind` may call. Builtins run no code of the program but `Drop`s.
fn callees(kind: &TerminatorKind, hir: &HirModule, out: &mut Vec<Callee>) {
    match kind {
        TerminatorKind::Drop { .. } => out.push(Callee::Drop),
        TerminatorKind::Call { callee, .. } => match callee {
            MirCallee::Fn(f) => out.push(Callee::Fn(*f)),
            MirCallee::Builtin(_) => out.push(Callee::Drop),
            MirCallee::ExternFn(_) => out.push(Callee::Extern),
            MirCallee::BoxedFn(_) => out.push(Callee::Boxed),
            MirCallee::MutElemAccess { closure_id, .. }
            | MirCallee::RcAccess { closure_id, .. }
            | MirCallee::AddrAccess { closure_id, .. }
            | MirCallee::ThreadSpawn { closure_id, .. }
            | MirCallee::ScopeSpawn { closure_id, .. }
            | MirCallee::TaskGroupSpawn { closure_id, .. } => out.push(Callee::Fn(hir.closures[*closure_id].call_fn_id)),
            MirCallee::ParFor { kernel_fn_id, reduce, .. } => {
                out.push(Callee::Fn(*kernel_fn_id));
                out.extend(reduce.as_ref().map(|r| Callee::Fn(r.combine_fn_id)));
            }
        },
        _ => {}
    }
}

/// Which functions each one may call.
struct Calls {
    next: Vec<Vec<Callee>>,
    boxed: Vec<usize>,
    exported: Vec<usize>,
    drops: Vec<usize>,
}

impl Calls {
    fn new(bodies: &[MirBody], hir: &HirModule) -> Self {
        let mut boxed = Vec::new();
        let mut exported: Vec<usize> = (hir.functions.iter().enumerate())
            .filter(|(_, f)| f.is_c_abi || f.export_name.is_some())
            .map(|(id, _)| id)
            .collect();
        let mut next = Vec::new();
        for body in bodies {
            let mut out = Vec::new();
            for block in &body.blocks {
                for s in &block.statements {
                    if let StatementKind::Assign(_, Rvalue::BoxClosure { closure_id, .. }) = &s.kind {
                        boxed.push(hir.closures[*closure_id].call_fn_id);
                    }
                    s.kind.each_operand(&mut |op| {
                        if let Operand::Const(MirConst::CFnPtr(f)) = op {
                            exported.push(*f);
                        }
                    });
                }
                block.terminator.iter().for_each(|t| callees(&t.kind, hir, &mut out));
            }
            out.sort_unstable();
            out.dedup();
            next.push(out);
        }
        let drops = hir.struct_drops.iter().chain(&hir.enum_drops).flatten().copied();
        let drops = drops.filter(|&f| hir.functions[f].mod_idx.is_some()).collect();
        Self { next, boxed, exported, drops }
    }

    /// True if one of `from` may call the function `to`.
    fn reach(&self, from: &[Callee], to: usize) -> bool {
        let mut seen = HashSet::new();
        let mut todo = from.to_vec();
        while let Some(f) = todo.pop() {
            if !seen.insert(f) {
                continue;
            }
            let more = match f {
                Callee::Fn(f) if f == to => return true,
                Callee::Fn(f) => {
                    todo.extend(&self.next[f]);
                    continue;
                }
                Callee::Boxed => &self.boxed,
                Callee::Extern => &self.exported,
                Callee::Drop => &self.drops,
            };
            todo.extend(more.iter().map(|&f| Callee::Fn(f)));
        }
        false
    }
}

/// The regions that `body` opens: a named local that is dropped. A `Region` parameter is one of a
/// caller, and the value that `Region.__new` returns has no name.
pub fn locals(body: &MirBody, flags: &HashMap<LocalId, LocalId>, hir: &HirModule) -> Vec<RegionLocals> {
    let is_region = |l: &LocalDecl| {
        matches!(l.ty, Ty::Struct(sid) if hir.structs[sid].lang == Some(LangItem::Region)) && l.name.is_some()
    };
    let locals = body.locals.iter().enumerate().map(|(i, l)| (LocalId(i as u32), l));
    locals.filter(|(_, l)| is_region(l)).filter_map(|(id, _)| Some((id, *flags.get(&id)?))).collect()
}
