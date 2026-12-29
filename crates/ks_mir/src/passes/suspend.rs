//! Which functions may wait without blocking their thread, and what they need afterwards.
//!
//! Such a function becomes a state machine: a frame of fixed size, and a function that runs it until
//! it has to wait or is done. The frame of a callee lies in the frame of its caller, so a function
//! that waits cannot call itself (E0058), and every call that leads to a wait must be a direct one
//! (E0059). `main`, tests and the bodies of threads are where a wait blocks: nothing calls them.
//!
//! The analysis does not change the MIR. While a function waits, other tasks run, on this thread
//! and on others, and it may go on on another thread. The rules for tasks already treat all of them
//! as concurrent, so nothing that is known about the locals of a body changes: a task only gets
//! captures that are `Sendable` or `Sync`, and the owner of what it borrows cannot touch it before
//! the group ends.

use std::collections::{HashMap, HashSet};

use ks_sema::{Builtin, HirModule, LangItem, ModuleError, Ty};
use ks_syntax::{ParamConv, Span};

use super::drops::{drop_fns, live_drops};
use crate::ir::*;

/// What a function that may wait needs for it.
#[derive(Debug, Clone, Default)]
pub struct Suspend {
    pub points: Vec<SuspendPoint>,
    /// For each local: something may keep its address, so it lies in the frame all the time.
    pub pinned: Vec<bool>,
}

/// A block that ends with a call that may wait.
#[derive(Debug, Clone)]
pub struct SuspendPoint {
    pub block: BasicBlockId,
    pub callee: SuspendCallee,
    /// The locals that are read after the wait before they are written, and are not pinned.
    pub live: Vec<LocalId>,
    /// The same with those that are pinned.
    after: Vec<LocalId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuspendCallee {
    /// `Builtin::TaskPark`: the wait itself.
    Park,
    /// A function that may wait.
    Fn(usize),
    /// The end of a task group, which waits for its tasks with this function.
    GroupEnd(usize),
}

/// The functions that may wait.
#[derive(Debug, Clone, Default)]
pub struct Suspends {
    pub fns: Vec<Option<Suspend>>,
    /// The same functions, each after the ones it calls.
    pub order: Vec<usize>,
}

impl Suspends {
    pub fn get(&self, f: usize) -> Option<&Suspend> {
        self.fns.get(f).and_then(Option::as_ref)
    }
}

/// How a block may lead to a wait of `target`.
enum Edge {
    Direct,
    /// A task or thread of its own.
    Root,
    /// Something in between needs the result at once.
    Through(&'static str),
}

struct Calls {
    /// The calls of each function: the block, the callee and the way.
    edges: Vec<Vec<(usize, usize, Edge)>>,
    parks: Vec<Vec<usize>>,
    /// The functions that block their thread themselves.
    blockers: Vec<bool>,
    /// The blocks that end a task group.
    group_ends: Vec<Vec<usize>>,
    /// The bodies of tasks that the function starts itself.
    tasks: Vec<Vec<usize>>,
    /// The closures that the function puts into boxes.
    boxed: Vec<Vec<usize>>,
    /// The ends of values in each function: the block, and the `drop` functions that this calls. If it is a
    /// call, that is in std, and drops values behind a pointer.
    drops: Vec<Vec<(usize, Vec<usize>)>>,
    /// The functions that something outside the program may call, and what that is.
    outside: Vec<(usize, usize, Span, &'static str)>,
}

fn is_group(ty: &Ty, mir: &MirModule) -> bool {
    matches!(ty, Ty::Struct(sid) if mir.structs[*sid].lang == Some(LangItem::TaskGroup))
}

impl Calls {
    fn new(mir: &MirModule) -> Self {
        let n = mir.functions.len();
        let mut out = Self {
            edges: (0..n).map(|_| Vec::new()).collect(),
            parks: vec![Vec::new(); n],
            blockers: vec![false; n],
            group_ends: vec![Vec::new(); n],
            tasks: vec![Vec::new(); n],
            boxed: vec![Vec::new(); n],
            drops: vec![Vec::new(); n],
            outside: Vec::new(),
        };
        let of = |closure: &usize| mir.closures[*closure].call_fn_id;
        let mut in_boxes = HashSet::new();
        for (f, func) in mir.functions.iter().enumerate() {
            for (b, block) in func.body.blocks.iter().enumerate() {
                for s in &block.statements {
                    if let StatementKind::Assign(_, Rvalue::BoxClosure { closure_id, .. }) = &s.kind {
                        in_boxes.insert(*closure_id);
                        out.boxed[f].push(of(closure_id));
                        out.outside.push((f, of(closure_id), s.span, "a `Box[fn]`"));
                    }
                    s.kind.each_operand(&mut |op| {
                        if let Operand::Const(MirConst::CFnPtr(g)) = op {
                            out.outside.push((f, *g, s.span, "a C function pointer"));
                        }
                    });
                }
                let Some(t) = &block.terminator else { continue };
                match &t.kind {
                    TerminatorKind::Drop { place, .. } if is_group(&place.ty, mir) => out.group_ends[f].push(b),
                    TerminatorKind::Call { callee, args, .. } => {
                        for a in args {
                            if let MirArg::Operand(Operand::Const(MirConst::CFnPtr(g))) = a {
                                out.outside.push((f, *g, t.span, "a C function pointer"));
                            }
                        }
                        let mut edge = |g: usize, e: Edge| out.edges[f].push((b, g, e));
                        match callee {
                            MirCallee::Fn(g) => edge(*g, Edge::Direct),
                            MirCallee::Builtin(Builtin::TaskPark) => out.parks[f].push(b),
                            MirCallee::Builtin(Builtin::ThreadBlocks) => out.blockers[f] = true,
                            MirCallee::Builtin(_) | MirCallee::ExternFn(_) | MirCallee::BoxedFn(_) => {}
                            MirCallee::MutElemAccess { closure_id, .. } => {
                                edge(of(closure_id), Edge::Through("the closure of `with_mut` or `with_ref`"));
                            }
                            MirCallee::RcAccess { closure_id, .. } => {
                                edge(of(closure_id), Edge::Through("a closure that gets the value of an `Rc` or `Arc`"));
                            }
                            MirCallee::AddrAccess { closure_id, .. } => {
                                edge(of(closure_id), Edge::Through("a closure that gets the value at an address"));
                            }
                            MirCallee::ThreadSpawn { closure_id, .. } | MirCallee::ScopeSpawn { closure_id, .. } => {
                                edge(of(closure_id), Edge::Root);
                            }
                            MirCallee::TaskGroupSpawn { closure_id, .. } => {
                                edge(of(closure_id), Edge::Root);
                                out.tasks[f].push(of(closure_id));
                            }
                            MirCallee::ParFor { kernel_fn_id, reduce, .. } => {
                                edge(*kernel_fn_id, Edge::Through("the body of a `par for`"));
                                if let Some(r) = reduce {
                                    edge(r.combine_fn_id, Edge::Through("the `reduce` of a `par for`"));
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut known: HashMap<&Ty, Vec<usize>> = HashMap::new();
        for (f, func) in mir.functions.iter().enumerate() {
            for (b, block) in func.body.blocks.iter().enumerate() {
                let mut tys: Vec<&Ty> = Vec::new();
                match block.terminator.as_ref().map(|t| &t.kind) {
                    Some(TerminatorKind::Drop { place, .. }) => tys.push(&place.ty),
                    Some(TerminatorKind::Call { callee, .. }) => match callee {
                        MirCallee::Builtin(Builtin::PtrDropInPlace(ty) | Builtin::MemDropInPlace(ty)) => tys.push(ty),
                        // The end of a task drops its result if nobody wants it. What its closure took, its body drops.
                        MirCallee::TaskGroupSpawn { closure_id, .. } => {
                            let task = &mir.closures[*closure_id];
                            tys.push(&mir.functions[task.call_fn_id].ret_ty);
                        }
                        _ => {}
                    },
                    _ => {}
                }
                let mut fns: Vec<usize> =
                    tys.iter().flat_map(|&ty| known.entry(ty).or_insert_with(|| drop_fns(mir, ty, &in_boxes)).clone()).collect();
                fns.sort_unstable();
                fns.dedup();
                if !fns.is_empty() {
                    out.drops[f].push((b, fns));
                }
            }
        }
        out
    }

    /// For each function: it may wait. A function does if a task that may wait may start in it, itself or
    /// in what it calls, and it ends a group: that waits for them.
    fn waiting(&self) -> Vec<bool> {
        let n = self.edges.len();
        let mut waits: Vec<bool> = self.parks.iter().map(|p| !p.is_empty()).collect();
        let mut starts = vec![false; n];
        let mut changed = true;
        while changed {
            changed = false;
            for f in 0..n {
                let direct = |known: &[bool]| self.edges[f].iter().any(|(_, g, e)| matches!(e, Edge::Direct) && known[*g]);
                // Also in a task, a `par for` or a boxed closure, which may use the group of a function around it.
                let below = self.edges[f].iter().any(|(_, g, _)| starts[*g]) || self.boxed[f].iter().any(|&g| starts[g]);
                if !starts[f] && (below || self.tasks[f].iter().any(|&g| waits[g])) {
                    starts[f] = true;
                    changed = true;
                }
                if !waits[f] && (direct(&waits) || starts[f] && !self.group_ends[f].is_empty()) {
                    waits[f] = true;
                    changed = true;
                }
            }
        }
        waits
    }

    /// For each function: it may block its thread for long, itself or in what it calls. What a function
    /// that `waits` calls is its own matter.
    ///
    /// Also returns the blocks of all functions where the end of a value does.
    fn blocking(&self, mir: &MirModule, waits: &[bool]) -> (Vec<bool>, Vec<Vec<usize>>) {
        let mut blocks = self.blockers.clone();
        let mut live: HashMap<usize, Vec<bool>> = HashMap::new();
        let mut drops_of = |f: usize, blocks: &[bool]| -> Vec<usize> {
            let mut out: Vec<usize> = self.drops[f].iter().filter(|(_, fns)| fns.iter().any(|&d| blocks[d])).map(|d| d.0).collect();
            if !out.is_empty() {
                let body = &mir.functions[f].body;
                let live = live.entry(f).or_insert_with(|| live_drops(mir, body, &pinned(body)));
                out.retain(|&b| match body.blocks[b].terminator.as_ref().map(|t| &t.kind) {
                    Some(TerminatorKind::Drop { .. }) => live[b],
                    // The task drops these itself.
                    Some(TerminatorKind::Call { callee: MirCallee::TaskGroupSpawn { closure_id, .. }, .. }) => {
                        waits[mir.closures[*closure_id].call_fn_id]
                    }
                    _ => true,
                });
            }
            out
        };
        let spawns = |f: usize, b: usize| {
            let t = mir.functions[f].body.blocks[b].terminator.as_ref();
            matches!(t.map(|t| &t.kind), Some(TerminatorKind::Call { callee: MirCallee::TaskGroupSpawn { .. }, .. }))
        };
        let mut changed = true;
        while changed {
            changed = false;
            for f in (0..blocks.len()).filter(|&f| !waits[f]) {
                let calls = |blocks: &[bool]| self.edges[f].iter().any(|(_, g, e)| !matches!(e, Edge::Root) && blocks[*g]);
                if !blocks[f] && (calls(&blocks) || drops_of(f, &blocks).iter().any(|&b| !spawns(f, b))) {
                    blocks[f] = true;
                    changed = true;
                }
            }
        }
        let ends = (0..blocks.len()).map(|f| drops_of(f, &blocks)).map(|bs| bs.into_iter().collect()).collect();
        (blocks, ends)
    }
}

fn error(mir: &MirModule, f: usize, code: &'static str, message: String, hint: &str, span: Span) -> ModuleError {
    ModuleError { mod_idx: mir.functions[f].mod_idx, code, message, hint: Some(hint.into()), span, fixes: Vec::new() }
}

/// The names of functions in the program, without modules and types. Methods of traits and closures have none.
struct FnNames<'a>(HashMap<usize, &'a str>);

impl<'a> FnNames<'a> {
    fn new(hir: &'a HirModule) -> Self {
        Self(hir.origins.functions.iter().map(|((_, name, _), &id)| (id, name.as_str())).collect())
    }

    fn get(&self, f: usize) -> Option<String> {
        let name = self.0.get(&f).filter(|n| !n.starts_with("__"))?;
        match name.split_once("__") {
            // A method: the type comes first.
            Some((ty, method)) if ty.starts_with(|c: char| c.is_ascii_uppercase()) => (!method.starts_with("__")).then(|| format!("{ty}.{method}")),
            _ => Some(name.to_string()),
        }
    }
}

/// For each function: it may wait.
pub fn waiting(mir: &MirModule) -> Vec<bool> {
    Calls::new(mir).waiting()
}

/// Finds the functions that may wait. `group_end` is the function that waits for the tasks of a
/// group, if the program has one.
pub fn suspends(mir: &MirModule, hir: &HirModule, group_end: Option<usize>) -> Result<Suspends, Vec<ModuleError>> {
    let calls = Calls::new(mir);
    if calls.parks.iter().all(Vec::is_empty) {
        return Ok(Suspends { fns: vec![None; mir.functions.len()], order: Vec::new() });
    }
    let waits = calls.waiting();
    let names = FnNames::new(hir);
    let span_of = |f: usize, b: usize| mir.functions[f].body.blocks[b].terminator.as_ref().expect("terminated").span;
    let mut errors = Vec::new();

    const DIRECT: &str = "only functions and tasks that are called or started directly can wait: do the waiting outside, and pass the result in";
    let mut wrong = |f: usize, span: Span, what: &str| {
        errors.push(error(mir, f, "E0059", format!("{what} may wait for an `Io`, and it cannot be interrupted"), DIRECT, span));
    };
    for (f, edges) in calls.edges.iter().enumerate() {
        for (b, g, e) in edges {
            if let Edge::Through(what) = e
                && waits[*g]
            {
                wrong(f, span_of(f, *b), what);
            }
        }
    }
    for &(f, g, span, what) in &calls.outside {
        if waits[g] {
            wrong(f, span, what);
        }
    }
    for (f, func) in mir.functions.iter().enumerate().filter(|(f, _)| waits[*f]) {
        if func.is_c_abi || func.export_name.is_some() {
            wrong(f, func.span, "a function that C calls");
        }
        if mir.multiversion_fns.iter().any(|m| m.fn_id == f) {
            wrong(f, func.span, "a `@multiversion` function");
        }
    }
    for &d in mir.struct_drops.iter().chain(&mir.enum_drops).flatten().filter(|&&d| waits[d]) {
        wrong(d, mir.functions[d].span, "a `drop`");
    }

    let (blocks, ends) = calls.blocking(mir, &waits);
    for (f, edges) in calls.edges.iter().enumerate().filter(|(f, _)| waits[*f]) {
        for (b, g, _) in edges.iter().filter(|(_, g, e)| !matches!(e, Edge::Root) && blocks[*g] && !waits[*g]) {
            let name = names.get(*g).map_or("this call".into(), |n| format!("`{n}`"));
            let hint = "wait with the `Io`: `recv_on(io)` and `send_on(io, v)` of a channel, `wait_on(io, &guard)` of a `Condvar`, `join_on(io)` of a thread; or do this in a thread of its own";
            let message = format!("{name} blocks the thread, in a function that may wait for an `Io` without one");
            errors.push(error(mir, f, "E0060", message, hint, span_of(f, *b)));
        }
    }
    for (f, blocks) in ends.iter().enumerate() {
        for &b in blocks {
            let body = &mir.functions[f].body;
            let kind = body.blocks[b].terminator.as_ref().map(|t| &t.kind);
            let (what, hint) = match kind {
                Some(TerminatorKind::Call { callee: MirCallee::TaskGroupSpawn { .. }, .. }) => {
                    ("the end of this task".into(), "a thread that nobody joined is joined there: call `join_on(io)` in the task")
                }
                _ if waits[f] => {
                    let name = match kind {
                        Some(TerminatorKind::Drop { place, .. }) => body.locals[place.local.0 as usize].name.as_deref(),
                        _ => None,
                    };
                    let what = name.filter(|n| !n.starts_with("__")).map_or("the end of this value".into(), |n| format!("the end of `{n}`"));
                    (what, "a thread that nobody joined is joined there: call `join_on(io)` before, on every way that leads there, also before a `return`, `?` or `break`")
                }
                _ => continue,
            };
            let message = format!("{what} may wait for a thread, and it blocks this one, in a function that may wait for an `Io` without one");
            errors.push(error(mir, f, "E0060", message, hint, span_of(f, b)));
        }
    }

    // Callees first. A callee that is still open calls this function again.
    let next = |f: usize| -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> =
            calls.edges[f].iter().filter(|(_, g, e)| matches!(e, Edge::Direct) && waits[*g]).map(|(b, g, _)| (*b, *g)).collect();
        // Also a group whose tasks never wait: this function may, before the end of the group, and it may
        // then go on in another worker. The groups of `std/core/jobs.ks` belong to one.
        if waits[f] {
            out.extend(calls.group_ends[f].iter().filter_map(|&b| Some((b, group_end?))));
        }
        out.sort_by_key(|&(b, _)| span_of(f, b).start);
        out
    };
    let mut order = Vec::new();
    let mut state = vec![0u8; mir.functions.len()];
    // In the order of the program, so that which call of a circle is wrong does not depend on numbers.
    let mut starts: Vec<usize> = (0..mir.functions.len()).filter(|&f| waits[f]).collect();
    starts.sort_by_key(|&f| (mir.functions[f].mod_idx.is_none(), mir.functions[f].mod_idx, mir.functions[f].span.start));
    for start in starts {
        if state[start] != 0 {
            continue;
        }
        state[start] = 1;
        let mut work = vec![(start, next(start), 0)];
        while let Some((f, out, i)) = work.last_mut() {
            let Some(&(b, g)) = out.get(*i) else {
                state[*f] = 2;
                order.push(*f);
                work.pop();
                continue;
            };
            *i += 1;
            match state[g] {
                0 => {
                    state[g] = 1;
                    let out = next(g);
                    work.push((g, out, 0));
                }
                1 => {
                    let f = *f;
                    let name = names.get(g).map_or("this function".into(), |n| format!("`{n}`"));
                    let hint = "what a task needs while it waits lies in a frame of fixed size, so a function that gets an `Io` cannot call itself: use a loop with a list of what is left to do";
                    errors.push(error(mir, f, "E0058", format!("{name} calls itself and may wait for an `Io`"), hint, span_of(f, b)));
                }
                _ => {}
            }
        }
    }
    if !errors.is_empty() {
        ks_sema::sort_errors(&mut errors);
        return Err(errors);
    }

    let mut fns: Vec<Option<Suspend>> = vec![None; mir.functions.len()];
    for &f in &order {
        let mut points: Vec<(usize, SuspendCallee)> = calls.parks[f].iter().map(|&b| (b, SuspendCallee::Park)).collect();
        for (b, g) in next(f) {
            let ends = calls.group_ends[f].contains(&b);
            points.push((b, if ends { SuspendCallee::GroupEnd(g) } else { SuspendCallee::Fn(g) }));
        }
        points.sort_by_key(|p| p.0);
        let body = &mir.functions[f].body;
        let suspend = frame_needs(body, &points);
        // Sema looks at the calls that get an `Io`, but the end of a group is no call.
        for p in suspend.points.iter().filter(|p| matches!(p.callee, SuspendCallee::GroupEnd(_))) {
            if let Some(&l) = p.after.iter().find(|&&l| holds_guard(&body.locals[l.0 as usize].ty, mir)) {
                let by = body.locals[l.0 as usize].name.as_deref().map_or(String::new(), |n| format!(" by `{n}`"));
                let message = format!("a `Mutex` or `RwLock` may still be locked{by} at the end of a `task_group` whose tasks may wait");
                let hint = "end the lock before the end of the group: put it in a block of its own";
                errors.push(error(mir, f, "E0043", message, hint, span_of(f, p.block.0 as usize)));
                break;
            }
        }
        fns[f] = Some(suspend);
    }
    if !errors.is_empty() {
        ks_sema::sort_errors(&mut errors);
        return Err(errors);
    }
    Ok(Suspends { fns, order })
}

/// True if the slot of the local holds a pointer to its value.
pub fn is_by_pointer(body: &MirBody, l: LocalId) -> bool {
    let decl = &body.locals[l.0 as usize];
    decl.is_param_ptr || body.params.contains(&l) && (matches!(decl.conv, Some(ParamConv::Inout)) || decl.ty.is_aggregate())
}

/// True if a value of this type may be a guard of a lock, or have one as a part.
fn holds_guard(ty: &Ty, mir: &MirModule) -> bool {
    match ty {
        Ty::Struct(id) => {
            use LangItem::*;
            match mir.structs[*id].lang {
                Some(MutexGuard | RwLockReadGuard | RwLockWriteGuard) => true,
                Some(_) => false,
                None => mir.structs[*id].fields.iter().any(|(_, t)| holds_guard(t, mir)),
            }
        }
        Ty::Enum(id) => mir.enums[*id].variants.iter().flat_map(|v| &v.fields).any(|(_, t)| holds_guard(t, mir)),
        Ty::Closure(id) => holds_guard(&Ty::Struct(mir.closures[*id].env_struct_id), mir),
        Ty::Tuple(ts) => ts.iter().any(|t| holds_guard(t, mir)),
        _ => false,
    }
}

fn frame_needs(body: &MirBody, points: &[(usize, SuspendCallee)]) -> Suspend {
    let pinned = pinned(body);
    let live_in = live_at_start(body);
    let points = points
        .iter()
        .map(|&(b, callee)| {
            let t = body.blocks[b].terminator.as_ref().expect("terminated");
            let mut live = HashSet::new();
            match &t.kind {
                TerminatorKind::Call { destination, target, .. } => {
                    live.extend(target.iter().flat_map(|t| &live_in[t.0 as usize]).copied());
                    if let Some(d) = destination {
                        write(body, d, &mut live);
                    }
                }
                TerminatorKind::Drop { place, target } => {
                    live.extend(&live_in[target.0 as usize]);
                    place.each_local(&mut |l| { live.insert(l); });
                }
                _ => unreachable!("only calls and the ends of groups wait"),
            }
            let mut after: Vec<LocalId> = live.into_iter().collect();
            after.sort_unstable();
            let live = after.iter().copied().filter(|l| !pinned[l.0 as usize]).collect();
            SuspendPoint { block: BasicBlockId(b as u32), callee, live, after }
        })
        .collect();
    Suspend { points, pinned }
}

/// The locals whose own memory something may point to after the statement or call.
fn pinned(body: &MirBody) -> Vec<bool> {
    let mut out = vec![false; body.locals.len()];
    // The caller reads the result out of the frame.
    out[RETURN_PLACE.0 as usize] = true;
    let mut pin = |p: &Place| {
        let leaves = p.projection.iter().any(|e| matches!(e, PlaceElem::Deref | PlaceElem::DerefCapture));
        if !leaves && !is_by_pointer(body, p.local) {
            out[p.local.0 as usize] = true;
        }
    };
    for block in &body.blocks {
        for s in &block.statements {
            match &s.kind {
                StatementKind::BindBorrow { place, .. }
                | StatementKind::Assign(_, Rvalue::Ref { place, .. } | Rvalue::Slice { base: MirSliceBase::Place(place), .. }) => pin(place),
                _ => {}
            }
        }
        if let Some(TerminatorKind::Call { callee, args, .. }) = block.terminator.as_ref().map(|t| &t.kind) {
            if let MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. } = callee {
                pin(p);
            }
            // A view that the call returns may point into the argument.
            let keeps_scalars = matches!(callee, MirCallee::Builtin(Builtin::PtrOf(_) | Builtin::SyncAddrOf(_)));
            for a in args {
                match a {
                    MirArg::Inout(p) => pin(p),
                    MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) if keeps_scalars || p.ty.is_aggregate() => pin(p),
                    MirArg::Operand(_) => {}
                }
            }
        }
    }
    out
}

/// What a write to `p` does to the locals that are live after it.
fn write(body: &MirBody, p: &Place, live: &mut HashSet<LocalId>) {
    if p.projection.is_empty() && !is_by_pointer(body, p.local) {
        live.remove(&p.local);
    } else {
        p.each_local(&mut |l| { live.insert(l); });
    }
}

/// For each block, the locals that may be read before they are written.
fn live_at_start(body: &MirBody) -> Vec<HashSet<LocalId>> {
    let mut live_in: Vec<HashSet<LocalId>> = vec![HashSet::new(); body.blocks.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for (b, block) in body.blocks.iter().enumerate().rev() {
            let Some(t) = &block.terminator else { continue };
            let mut live: HashSet<LocalId> = HashSet::new();
            for s in t.kind.successors() {
                live.extend(&live_in[s.0 as usize]);
            }
            match &t.kind {
                TerminatorKind::Call { callee, args, destination, .. } => {
                    if let Some(d) = destination {
                        write(body, d, &mut live);
                    }
                    let mut read = |p: &Place| p.each_local(&mut |l| { live.insert(l); });
                    if let MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. } = callee {
                        read(p);
                    }
                    callee.each_operand(&mut |op| {
                        if let Operand::Copy(p) | Operand::Move(p) = op {
                            read(p);
                        }
                    });
                    for a in args {
                        if let MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) = a {
                            read(p);
                        }
                    }
                }
                TerminatorKind::Return => {
                    live.insert(RETURN_PLACE);
                }
                other => other.each_place(&mut |p| p.each_local(&mut |l| { live.insert(l); })),
            }
            for s in block.statements.iter().rev() {
                statement(body, &s.kind, &mut live);
            }
            if live.len() != live_in[b].len() {
                live_in[b] = live;
                changed = true;
            }
        }
    }
    live_in
}

fn statement(body: &MirBody, s: &StatementKind, live: &mut HashSet<LocalId>) {
    match s {
        StatementKind::Assign(dst, _) => write(body, dst, live),
        StatementKind::BindBorrow { local, .. } => {
            live.remove(local);
        }
        _ => {}
    }
    // The place that is written is not read, but what it goes through is, and `write` knows that.
    let written = match s {
        StatementKind::Assign(dst, _) => Some(dst as *const Place),
        _ => None,
    };
    s.each_place(&mut |p| {
        if !written.is_some_and(|w| std::ptr::eq(w, p)) {
            p.each_local(&mut |l| { live.insert(l); });
        }
    });
}
