//! Facts about memory that optimizations need: which parameters no other pointer reaches, which
//! are never written, and which `List` buffers stay apart for the whole function.

use std::collections::HashMap;

use ks_sema::{parallel, LangItem, Ty, TyTables};
use ks_syntax::ParamConv;

use crate::ir::*;
use crate::lower::GRAIN;
use crate::passes::soa::type_after;

/// `(noalias, readonly)` for each parameter.
///
/// Exact `noalias` rule (DECISIONS.md): only on parameters of internal KS-Lang functions (not
/// `@export`, not a C callback) that are passed by pointer and whose type cannot alias. Never on
/// `*T`, `Slice[T]`, `SliceMut[T]`, `Str` or an aggregate that holds one of them.
///
/// `written` is the row of `f` in `written_params`: a closure passed by `let` may change the values
/// that it captured by `move`, and they lie in the parameter itself. One call may get such a closure
/// twice, so none of the `let` parameters is exclusive then.
pub fn param_facts(f: &MirFn, written: &[bool], tables: TyTables<'_>) -> Vec<(bool, bool)> {
    let internal = !f.is_c_abi && f.export_name.is_none();
    let by_let = |p: &MirParam| matches!(p.conv, ParamConv::Let) && p.ty.is_aggregate();
    let changes_let = f.params.iter().zip(written).any(|(p, w)| *w && by_let(p));
    f.params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            // Parameter 1 of `with_ref` is a shared reference behind `Rc`/`Arc`.
            if !internal || (f.has_shared_ref_param && i == 1) {
                return (false, false);
            }
            let inout = matches!(p.conv, ParamConv::Inout);
            let by_ptr = inout || p.ty.is_aggregate();
            let noalias = by_ptr && !(changes_let && by_let(p)) && !ty_can_alias(&p.ty, tables);
            let readonly = by_ptr
                && matches!(p.conv, ParamConv::Let)
                && !written[i]
                && !ty_has_interior_mutability(&p.ty, tables);
            (noalias, readonly)
        })
        .collect()
}

/// For each function and parameter: a call may write the memory of the parameter itself. Memory
/// behind a pointer in it does not count. A parameter that is passed on depends on the callee, so
/// this starts from "nothing is written" and repeats until nothing changes.
pub fn written_params(fns: &[MirFn], tables: TyTables<'_>) -> Vec<Vec<bool>> {
    let mut written: Vec<Vec<bool>> = fns.iter().map(|f| vec![false; f.body.params.len()]).collect();
    let mut changed = true;
    while changed {
        changed = false;
        for (i, f) in fns.iter().enumerate() {
            for p in writes(&f.body, fns, &written, tables) {
                changed |= !std::mem::replace(&mut written[i][p], true);
            }
        }
    }
    written
}

/// The parameters whose memory `body` may write, as far as `written` knows the callees.
fn writes(body: &MirBody, fns: &[MirFn], written: &[Vec<bool>], tables: TyTables<'_>) -> Vec<usize> {
    let statements = || body.blocks.iter().flat_map(|b| &b.statements);
    // The parameter whose memory a local names.
    let mut param_of = vec![None; body.locals.len()];
    for (i, p) in body.params.iter().enumerate() {
        param_of[p.0 as usize] = Some(i);
    }
    let param = |param_of: &[Option<usize>], p: &Place| {
        let leaves = |(i, e): (usize, &PlaceElem)| match e {
            PlaceElem::Deref | PlaceElem::DerefCapture => true,
            PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..) => {
                !matches!(type_after(p, i, &body.locals, tables), Some(Ty::Array { .. }))
            }
            _ => false,
        };
        param_of[p.local.0 as usize].filter(|_| !p.projection.iter().enumerate().any(leaves))
    };
    let mut changed = true;
    while changed {
        changed = false;
        for s in statements() {
            if let StatementKind::BindBorrow { local, place } = &s.kind
                && let Some(i) = param(&param_of, place)
                && param_of[local.0 as usize].is_none()
            {
                param_of[local.0 as usize] = Some(i);
                changed = true;
            }
        }
    }

    let mut found = Vec::new();
    let mut write = |p: &Place| found.extend(param(&param_of, p));
    for s in statements() {
        match &s.kind {
            StatementKind::Assign(dst, rv) => {
                write(dst);
                match rv {
                    Rvalue::Ref { place, mutable: true } => write(place),
                    Rvalue::Slice { base: MirSliceBase::Place(p), .. } if matches!(dst.ty, Ty::SliceMut(_)) => {
                        if matches!(p.ty, Ty::Array { .. }) {
                            write(p);
                        }
                    }
                    _ => {}
                }
            }
            StatementKind::SetDiscriminant { place, .. } => write(place),
            StatementKind::SimdStore { dst, .. } if matches!(dst.ty, Ty::Array { .. }) => write(dst),
            _ => {}
        }
    }
    for t in body.blocks.iter().filter_map(|b| b.terminator.as_ref()) {
        match &t.kind {
            TerminatorKind::Call { callee, args, destination, .. } => {
                destination.iter().for_each(&mut write);
                for (i, a) in args.iter().enumerate() {
                    let by_callee = |f: usize| written[f].get(i).copied().unwrap_or(true);
                    match (a, callee) {
                        (MirArg::Inout(p), MirCallee::Fn(f)) if by_callee(*f) => write(p),
                        (MirArg::Inout(_), MirCallee::Fn(_)) => {}
                        (MirArg::Inout(p), _) => write(p),
                        // An aggregate that is not moved is passed as a pointer to the caller's.
                        (MirArg::Operand(Operand::Copy(p) | Operand::Move(p)), MirCallee::Fn(f))
                            if p.ty.is_aggregate()
                                && by_callee(*f)
                                && fns[*f].params.get(i).is_none_or(|q| q.conv != ParamConv::Sink) =>
                        {
                            write(p);
                        }
                        (MirArg::Operand(_), _) => {}
                    }
                }
                if let MirCallee::MutElemAccess { closure_id, env, .. }
                | MirCallee::RcAccess { closure_id, env, .. }
                | MirCallee::AddrAccess { closure_id, env, .. }
                | MirCallee::ThreadSpawn { closure_id, env, .. }
                | MirCallee::ScopeSpawn { closure_id, env, .. }
                | MirCallee::TaskGroupSpawn { closure_id, env, .. } = callee
                    && let Operand::Copy(p) | Operand::Move(p) = env
                    && written[tables.closures[*closure_id].call_fn_id][0]
                {
                    write(p);
                }
            }
            TerminatorKind::Drop { place, .. } => write(place),
            _ => {}
        }
    }
    found
}

/// Visits `ty` and the types it is made of until `hit` answers. `Some(b)` stops at that type.
fn any_part(
    ty: &Ty,
    tables: TyTables<'_>,
    seen: &mut Vec<Ty>,
    hit: &mut dyn FnMut(&Ty) -> Option<bool>,
) -> bool {
    if let Some(answer) = hit(ty) {
        return answer;
    }
    match ty {
        Ty::Struct(_) | Ty::Enum(_) => {
            if seen.contains(ty) {
                return false;
            }
            seen.push(ty.clone());
            match ty {
                Ty::Struct(sid) => tables.structs[*sid]
                    .fields
                    .iter()
                    .any(|(_, t)| any_part(t, tables, seen, hit)),
                Ty::Enum(eid) => tables.enums[*eid]
                    .variants
                    .iter()
                    .flat_map(|v| &v.fields)
                    .any(|(_, t)| any_part(t, tables, seen, hit)),
                _ => false,
            }
        }
        Ty::Tuple(elems) => elems.iter().any(|t| any_part(t, tables, seen, hit)),
        Ty::Array { elem, .. } => any_part(elem, tables, seen, hit),
        Ty::Closure(cid) => {
            let env = Ty::Struct(tables.closures[*cid].env_struct_id);
            any_part(&env, tables, seen, hit)
        }
        _ => false,
    }
}

/// True if `ty` has synchronized interior mutability (`Atomic*`, `Mutex`, `RwLock`, lock guards or
/// `ThreadScope`), so a `let` pointer to it is neither `readonly` nor `noalias`.
pub fn ty_has_interior_mutability(ty: &Ty, tables: TyTables<'_>) -> bool {
    any_part(ty, tables, &mut Vec::new(), &mut |t| match t {
        Ty::Struct(sid) if tables.structs[*sid].flags.interior => Some(true),
        _ => None,
    })
}

/// True if values of `ty` can alias memory through raw pointers, views or C function pointers.
fn ty_can_alias(ty: &Ty, tables: TyTables<'_>) -> bool {
    ty_has_interior_mutability(ty, tables)
        || any_part(ty, tables, &mut Vec::new(), &mut |t| match t {
            Ty::Ptr(_)
            | Ty::Slice(_)
            | Ty::SliceMut(_)
            | Ty::Str
            | Ty::CFn { .. }
            | Ty::CapturePtr { .. }
            | Ty::BoxedFn { .. } => Some(true),
            Ty::Struct(sid) if tables.structs[*sid].flags.region_ref => Some(true),
            // The only owner of its buffer (`*T`) never aliases another live container.
            Ty::Struct(sid) if tables.structs[*sid].flags.owns_memory => Some(false),
            _ => None,
        })
}

/// True if a value of type `ty` can hold or reach a value of type `part`.
fn ty_reaches(ty: &Ty, part: &Ty, tables: TyTables<'_>) -> bool {
    fn go(ty: &Ty, part: &Ty, tables: TyTables<'_>, seen: &mut Vec<Ty>) -> bool {
        let mut inner = Vec::new();
        let found = any_part(ty, tables, seen, &mut |t| {
            if t == part || matches!(t, Ty::BoxedFn { .. }) {
                return Some(true);
            }
            if let Ty::Ptr(e) | Ty::Slice(e) | Ty::SliceMut(e) | Ty::CapturePtr { ty: e, .. } = t {
                inner.push((**e).clone());
            }
            None
        });
        found || inner.iter().any(|t| go(t, part, tables, seen))
    }
    go(ty, part, tables, &mut Vec::new())
}

/// True if an element of the list type `list` can hold or reach a value of type `part`.
pub fn list_elems_reach(list: &Ty, part: &Ty, tables: TyTables<'_>) -> bool {
    let Ty::Struct(sid) = list else {
        return false;
    };
    tables.structs[*sid].fields.iter().any(|(_, t)| ty_reaches(t, part, tables))
}

/// The lists in parameters that the checker has proven exclusive.
pub fn list_candidates(f: &MirFn, tables: TyTables<'_>) -> Vec<ExclusiveList> {
    if f.is_c_abi || f.export_name.is_some() || f.has_shared_ref_param {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (p, &local) in f.params.iter().zip(&f.body.params) {
        let Ty::Struct(sid) = &p.ty else {
            continue;
        };
        if ty_can_alias(&p.ty, tables) {
            continue;
        }
        let def = &tables.structs[*sid];
        let mut add = |part, ty: &Ty| {
            out.push(ExclusiveList { root: ListRoot { local, part }, ty: ty.clone() });
        };
        if let Some(elem) = def.soa_elem {
            for fi in 0..tables.structs[elem].fields.len() {
                add(ListPart::SoaField(fi), &p.ty);
            }
        } else if def.lang == Some(LangItem::List) {
            add(ListPart::Whole, &p.ty);
        } else {
            for (fi, (_, t)) in def.fields.iter().enumerate() {
                if matches!(t, Ty::Struct(s) if tables.structs[*s].lang == Some(LangItem::List))
                    && !ty_can_alias(t, tables)
                {
                    add(ListPart::Field(fi), t);
                }
            }
        }
    }
    out
}

/// For each parameter: it has lists that `Trades` says something about.
pub fn params_with_lists(f: &MirFn, tables: TyTables<'_>) -> Vec<bool> {
    let lists = list_candidates(f, tables);
    f.body.params.iter().map(|p| lists.iter().any(|l| l.root.local == *p)).collect()
}

/// What the body does with the buffer of one list.
#[derive(Clone, Copy, Default)]
struct Moves {
    /// The list is replaced.
    replaced: bool,
    /// The buffer may go somewhere else.
    leaves: bool,
    /// A buffer from somewhere else may come in.
    enters: bool,
}

struct Scan<'a> {
    tables: TyTables<'a>,
    lists: &'a [ExclusiveList],
    moves: Vec<Moves>,
    asks: Vec<Ask>,
    /// The answers of `ty_reaches`: a function often passes the same large struct again and again.
    reached: HashMap<(usize, Ty), bool>,
    /// For a struct and a list in it: whether another field can reach that list too.
    siblings: HashMap<(usize, usize), bool>,
}

/// The buffer of `list` may be exchanged if function `callee` trades buffers in its parameter `param`.
struct Ask {
    list: usize,
    callee: usize,
    param: usize,
}

/// For each function and parameter: the function may move a list buffer between the fields of the
/// parameter, or between them and anything else.
pub type Trades = Vec<Vec<bool>>;

impl Scan<'_> {
    /// Whether a value of type `ty` can hold or reach `list`.
    fn reaches(&mut self, ty: &Ty, list: usize) -> bool {
        // Those of one type have the same answers.
        let first = self.lists.iter().position(|l| l.ty == self.lists[list].ty).expect("it is one of them");
        if let Some(&known) = self.reached.get(&(first, ty.clone())) {
            return known;
        }
        let found = ty_reaches(ty, &self.lists[list].ty, self.tables);
        self.reached.insert((first, ty.clone()), found);
        found
    }

    fn has_sibling(&mut self, sid: usize, list: usize) -> bool {
        if let Some(&known) = self.siblings.get(&(sid, list)) {
            return known;
        }
        let fields = &self.tables.structs[sid].fields;
        let found = fields.iter().filter(|(_, t)| self.reaches(t, list)).count() > 1;
        self.siblings.insert((sid, list), found);
        found
    }

    /// The lists whose header is `place` or lies in it.
    fn covered(&self, place: &Place) -> Vec<usize> {
        let covers = |l: &ExclusiveList| {
            place.local == l.root.local
                && match (place.projection.as_slice(), l.root.part) {
                    ([], _) => true,
                    ([PlaceElem::Field(a)], ListPart::Field(b)) => *a == b,
                    _ => false,
                }
        };
        (0..self.lists.len()).filter(|&i| covers(&self.lists[i])).collect()
    }

    fn mark(&mut self, place: &Place, m: Moves) {
        for i in self.covered(place) {
            let old = &mut self.moves[i];
            old.replaced |= m.replaced;
            old.leaves |= m.leaves;
            old.enters |= m.enters;
        }
    }

    fn written(&mut self, place: &Place) {
        self.mark(place, Moves { replaced: true, ..Default::default() });
    }

    /// Something else can now change the list through a pointer.
    fn exposed(&mut self, place: &Place) {
        self.mark(place, Moves { leaves: true, enters: true, ..Default::default() });
    }

    fn operand(&mut self, op: &Operand) {
        match op {
            Operand::Copy(p) | Operand::Move(p) => {
                self.mark(p, Moves { leaves: true, ..Default::default() });
            }
            Operand::Const(_) => {}
        }
    }

    fn slice_base(&mut self, base: &MirSliceBase) {
        match base {
            // A view of the elements does not reach the list itself.
            MirSliceBase::Place(_) => {}
            MirSliceBase::Operand(op) => self.operand(op),
        }
    }

    fn rvalue(&mut self, rv: &Rvalue, dst: &Place) {
        match rv {
            Rvalue::Use(op)
            | Rvalue::UnaryOp { operand: op, .. }
            | Rvalue::Cast { operand: op, .. }
            | Rvalue::TryCast { operand: op, .. }
            | Rvalue::Repeat { operand: op, .. }
            | Rvalue::BoxClosure { env: op, .. } => self.operand(op),
            Rvalue::BinaryOp { lhs, rhs, .. } | Rvalue::CheckedU64Op { lhs, rhs, .. } => {
                self.operand(lhs);
                self.operand(rhs);
            }
            Rvalue::Ref { place, .. } => {
                if !matches!(dst.ty, Ty::CapturePtr { mutable: false, .. }) {
                    self.exposed(place);
                }
            }
            Rvalue::Aggregate { operands, .. } | Rvalue::SimdOp { args: operands, .. } => {
                for op in operands {
                    self.operand(op);
                }
            }
            Rvalue::Slice { base, start, end, .. } => {
                self.slice_base(base);
                for op in [start, end].into_iter().flatten() {
                    self.operand(op);
                }
            }
            Rvalue::SimdLoad { src, idx, .. } => {
                self.slice_base(src);
                self.operand(idx);
            }
            Rvalue::Select { cond, on_true, on_false } => {
                for op in [cond, on_true, on_false] {
                    self.operand(op);
                }
            }
            Rvalue::AtMost { terms, .. } => terms.iter().for_each(|(op, _)| self.operand(op)),
            Rvalue::Discriminant(_) | Rvalue::ContainerLen(_) => {}
        }
    }

    fn statement(&mut self, kind: &StatementKind) {
        match kind {
            StatementKind::Assign(dst, rv) => {
                self.rvalue(rv, dst);
                self.written(dst);
            }
            StatementKind::BindBorrow { place, .. } => self.exposed(place),
            StatementKind::SimdStore { vec, idx, .. } => {
                self.operand(vec);
                self.operand(idx);
            }
            StatementKind::SetDiscriminant { place, .. } => self.written(place),
            StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => {}
        }
    }

    fn callee(&mut self, callee: &MirCallee) {
        match callee {
            MirCallee::Fn(_) | MirCallee::ExternFn(_) | MirCallee::Builtin(_) => {}
            MirCallee::BoxedFn(op) => self.operand(op),
            MirCallee::MutElemAccess { guard, env, .. } => {
                self.operand(guard);
                self.operand(env);
            }
            MirCallee::RcAccess { rc, env, .. } => {
                match rc {
                    MirRcTarget::Operand(op) => self.operand(op),
                    MirRcTarget::Place(p) => self.exposed(p),
                }
                self.operand(env);
            }
            MirCallee::AddrAccess { addr, env, .. } => {
                self.operand(addr);
                self.operand(env);
            }
            MirCallee::ThreadSpawn { env, .. } => self.operand(env),
            MirCallee::ScopeSpawn { scope, env, .. } => {
                self.exposed(scope);
                self.operand(env);
            }
            MirCallee::TaskGroupSpawn { group, env, .. } => {
                self.operand(group);
                self.operand(env);
            }
            MirCallee::ParFor { start, end, grain, env_fields, reduce, .. } => {
                let init = reduce.as_ref().map(|r| &r.init);
                for op in [start, end, grain].into_iter().chain(env_fields).chain(init) {
                    self.operand(op);
                }
            }
        }
    }

    fn trade(&mut self, list: usize) {
        self.moves[list].leaves = true;
        self.moves[list].enters = true;
    }

    fn call(&mut self, callee: &MirCallee, args: &[MirArg], destination: Option<&Place>) {
        self.callee(callee);
        for (i, a) in args.iter().enumerate() {
            let place = match a {
                MirArg::Inout(p) => p,
                MirArg::Operand(op @ Operand::Move(_)) => {
                    self.operand(op);
                    continue;
                }
                // A `let` argument is only read.
                MirArg::Operand(Operand::Copy(_) | Operand::Const(_)) => continue,
            };
            for l in self.covered(place) {
                // The callee can exchange the buffer with anything of the same type it reaches.
                let others = args.iter().enumerate().any(|(j, b)| {
                    j != i
                        && match b {
                            MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) => self.reaches(&p.ty, l),
                            MirArg::Operand(Operand::Const(_)) => false,
                        }
                });
                if others || destination.is_some_and(|d| self.reaches(&d.ty, l)) {
                    self.trade(l);
                    continue;
                }
                // Or with another field, if it gets the whole struct.
                let (Ty::Struct(sid), ListPart::Field(_)) = (&place.ty, self.lists[l].root.part) else { continue };
                if place.projection.is_empty() && self.has_sibling(*sid, l) {
                    match callee {
                        MirCallee::Fn(f) => self.asks.push(Ask { list: l, callee: *f, param: i }),
                        _ => self.trade(l),
                    }
                }
            }
        }
        if let Some(d) = destination {
            self.written(d);
        }
    }
}

/// What `body` does with `lists` itself, and what depends on its callees.
fn scan(lists: &[ExclusiveList], body: &MirBody, tables: TyTables<'_>) -> (Vec<Moves>, Vec<Ask>) {
    let mut scan = Scan { tables, lists, moves: vec![Moves::default(); lists.len()], asks: Vec::new(), reached: HashMap::new(), siblings: HashMap::new() };
    if lists.is_empty() {
        return (scan.moves, scan.asks);
    }
    for bb in &body.blocks {
        for s in &bb.statements {
            scan.statement(&s.kind);
        }
        match bb.terminator.as_ref().map(|t| &t.kind) {
            Some(TerminatorKind::Call { callee, args, destination, .. }) => {
                scan.call(callee, args, destination.as_ref());
            }
            Some(TerminatorKind::SwitchInt { discr, .. }) => scan.operand(discr),
            Some(
                TerminatorKind::Goto { .. }
                | TerminatorKind::Drop { .. }
                | TerminatorKind::Return
                | TerminatorKind::Unreachable
                | TerminatorKind::Abort(_),
            )
            | None => {}
        }
    }
    (scan.moves, scan.asks)
}

/// Of `lists`, those whose buffers no other list of the result can reach at any point of the body.
/// Fewer than two say nothing, so the result is then empty.
fn separate(lists: &[ExclusiveList], moves: &[Moves]) -> Vec<ExclusiveList> {
    // A buffer that left `i` matters only if another list can take it.
    let goes_to_another = |i: usize| {
        moves[i].leaves
            && (0..lists.len()).any(|j| {
                lists[j].root.list() != lists[i].root.list()
                    && lists[j].ty == lists[i].ty
                    && moves[j].enters
            })
    };
    let kept: Vec<ExclusiveList> = (0..lists.len())
        .filter(|&i| !moves[i].replaced && !goes_to_another(i))
        .map(|i| lists[i].clone())
        .collect();
    if kept.len() < 2 {
        return Vec::new();
    }
    kept
}

/// The number of the parameter with this list.
fn param_of(body: &MirBody, list: &ExclusiveList) -> usize {
    body.params.iter().position(|&p| p == list.root.local).expect("a list root is a parameter")
}

/// The `exclusive_lists` of every function, and which functions trade buffers. A function that passes
/// a whole struct on depends on what the callee does with it. So each body is read once, and what a
/// function turns out to do goes to its callers, until nothing changes.
pub fn exclusive_lists(fns: &[MirFn], tables: TyTables<'_>) -> (Vec<Vec<ExclusiveList>>, Trades) {
    let mut all = parallel::map(fns.len(), GRAIN, |f| {
        let lists = list_candidates(&fns[f], tables);
        let (moves, asks) = scan(&lists, &fns[f].body, tables);
        (lists, moves, asks)
    });
    let mut trades: Trades = fns.iter().map(|f| vec![false; f.params.len()]).collect();
    let mut askers: HashMap<(usize, usize), Vec<(usize, usize)>> = HashMap::new();
    let mut new = Vec::new();
    for (f, (lists, moves, asks)) in all.iter().enumerate() {
        for a in asks {
            askers.entry((a.callee, a.param)).or_default().push((f, a.list));
        }
        if lists.is_empty() {
            // Nothing is known about its parameters.
            new.extend((0..fns[f].params.len()).map(|p| (f, p)));
        }
        new.extend(lists.iter().zip(moves).filter(|(_, m)| m.leaves || m.enters).map(|(l, _)| (f, param_of(&fns[f].body, l))));
    }
    while let Some((f, p)) = new.pop() {
        if std::mem::replace(&mut trades[f][p], true) {
            continue;
        }
        for &(caller, list) in askers.get(&(f, p)).into_iter().flatten() {
            let (lists, moves, _) = &mut all[caller];
            (moves[list].leaves, moves[list].enters) = (true, true);
            new.push((caller, param_of(&fns[caller].body, &lists[list])));
        }
    }
    (all.iter().map(|(lists, moves, _)| separate(lists, moves)).collect(), trades)
}

/// What is wrong with the `exclusive_lists` of function `f`, if `trades` is right about all others.
/// If this finds nothing in any function, then `trades` is right about each of them: no function does
/// more than it says, whatever way it was found.
pub fn check_lists(fns: &[MirFn], f: usize, trades: &Trades, tables: TyTables<'_>) -> Vec<String> {
    let body = &fns[f].body;
    let lists = list_candidates(&fns[f], tables);
    if lists.is_empty() {
        let is_said = body.exclusive_lists.is_empty() && trades[f].iter().all(|t| *t);
        return if is_said { Vec::new() } else { vec!["nothing is known about the lists in its parameters".into()] };
    }
    let (mut moves, asks) = scan(&lists, body, tables);
    for a in asks.iter().filter(|a| trades[a.callee][a.param]) {
        (moves[a.list].leaves, moves[a.list].enters) = (true, true);
    }
    let moved = lists.iter().zip(&moves).filter(|(l, m)| (m.leaves || m.enters) && !trades[f][param_of(body, l)]);
    let mut wrong: Vec<String> = moved.map(|(l, _)| format!("list `{:?}` may trade its buffer", l.root)).collect();
    // Some of the lists that stay apart also stay apart from each other.
    let apart = separate(&lists, &moves);
    wrong.extend(body.exclusive_lists.iter().filter(|l| !apart.contains(l)).map(|l| format!("list `{:?}` is not separate", l.root)));
    wrong
}
