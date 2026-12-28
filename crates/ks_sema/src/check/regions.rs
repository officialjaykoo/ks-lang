//! The region check: nothing that may point into a `region` leaves its block (E0035).
//!
//! Runs over the access list of each function that opens a region (`crate::access`), after its body
//! is checked. Every variable and every value gets the set of regions it may point into; each use
//! of a value adds an edge along which such sets flow, and the sets grow until nothing changes.
//! The order of statements plays no part, so neither do loops, early exits or when a closure runs.
//!
//! What can point into a region is decided by type: views, raw pointers, ids and functions. Raw
//! pointers and ids carry no loans, so this check is the only one that follows them. A function that
//! is called is known by its signature: whatever one argument holds may end up in every other
//! argument that can be changed and can hold it, and in the result. A closure is known by its body.
//!
//! A mutable view, and a type that can change behind a shared reference, also passes on what is
//! written through it to the value it came from, so those edges go both ways.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use ks_syntax::{ParamConv, Span};

use crate::access::{AccessArg, AccessOp, Base, CaptureSource, Path, Step, Val};
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::moves::CaptureRoot;
use super::{err, FnChecker, SemaError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Node {
    Var(CaptureRoot),
    /// Value `.1` of body `.0`.
    Val(usize, Val),
    /// The result of the closure with this body.
    Ret(usize),
}

/// What a type can hold that may point into a region.
#[derive(Default)]
struct Holds {
    /// A function whose type hides what it captured, or a type that takes in anything.
    any: bool,
    view: bool,
    view_mut: bool,
    ptr: bool,
    ids: Vec<Ty>,
    closures: Vec<usize>,
}

impl Holds {
    fn something(&self) -> bool {
        self.any || self.view || self.view_mut || self.ptr || !self.ids.is_empty() || !self.closures.is_empty()
    }

    /// True if a part of a `self` value, or a view made from it, can end up in `to`.
    fn supplies(&self, to: &Holds) -> bool {
        if self.any || to.any {
            return self.something() && to.something();
        }
        let points = self.view || self.view_mut || self.ptr;
        (to.view || to.ptr) && points
            || to.view_mut && (self.view_mut || self.ptr)
            || to.ids.iter().any(|t| self.ids.contains(t))
            || to.closures.iter().any(|c| self.closures.contains(c))
    }
}

struct Region {
    local: usize,
    body: usize,
    depth: usize,
}

/// One end of a call: a value that goes in or comes out, and what it can hold.
struct End {
    node: Node,
    holds: Rc<Holds>,
}

struct RegionCheck<'c, 'a, 'm> {
    ck: &'c FnChecker<'a, 'm>,
    ids: HashMap<Node, usize>,
    edges: Vec<(usize, usize, Span)>,
    regions: Vec<Region>,
    /// Values that leave the block of a region.
    leaving: Vec<(usize, usize, Span)>,
    /// The locals of each body seen so far, and the region depth each is declared at.
    bodies: HashMap<usize, (&'c [HirLocal], &'c [usize])>,
    /// The body that each closure is written in.
    parents: HashMap<usize, usize>,
    /// Closures seen so far, by the id of their call function.
    closures: HashMap<usize, usize>,
    holds: RefCell<HashMap<Ty, Rc<Holds>>>,
    body: usize,
    at: Span,
}

impl FnChecker<'_, '_> {
    /// `ops`: the access list of this function.
    pub(super) fn check_regions(&self, ops: &[AccessOp]) -> Result<(), SemaError> {
        if !self.opens_region {
            return Ok(());
        }
        let mut check = RegionCheck {
            ck: self,
            ids: HashMap::new(),
            edges: Vec::new(),
            regions: Vec::new(),
            leaving: Vec::new(),
            bodies: HashMap::new(),
            parents: HashMap::new(),
            closures: HashMap::new(),
            holds: RefCell::new(HashMap::new()),
            body: self.body_id,
            at: Span::new(0, 0),
        };
        check.enter(self.body_id, &self.locals, &self.local_decl_region);
        check.ops(ops);
        check.solve()
    }
}

impl<'c> RegionCheck<'c, '_, '_> {
    fn enter(&mut self, body: usize, locals: &'c [HirLocal], depths: &'c [usize]) {
        self.bodies.insert(body, (locals, depths));
        for (local, l) in locals.iter().enumerate() {
            // Any other `Region` is a parameter, which points at the region of a caller.
            if l.needs_drop && self.ck.std_item(&l.ty) == Some(LangItem::Region) {
                self.regions.push(Region { local, body, depth: depths[local] });
            }
        }
    }

    // ---- types ----

    fn holds(&self, ty: &Ty) -> Rc<Holds> {
        if let Some(h) = self.holds.borrow().get(ty) {
            return h.clone();
        }
        let mut h = Holds::default();
        self.collect(ty, &mut h, &mut HashSet::new());
        let h = Rc::new(h);
        self.holds.borrow_mut().insert(ty.clone(), h.clone());
        h
    }

    fn collect(&self, ty: &Ty, out: &mut Holds, seen: &mut HashSet<Ty>) {
        let mono = &self.ck.mono;
        match ty {
            Ty::Str => out.view = true,
            Ty::Slice(t) => {
                out.view = true;
                self.collect(t, out, seen);
            }
            Ty::SliceMut(t) => {
                out.view_mut = true;
                self.collect(t, out, seen);
            }
            Ty::CapturePtr { ty, mutable } => {
                out.view = true;
                out.view_mut |= *mutable;
                self.collect(ty, out, seen);
            }
            Ty::Ptr(t) => {
                out.ptr = true;
                self.collect(t, out, seen);
            }
            Ty::BoxedFn { .. } | Ty::FnSig { .. } => out.any = true,
            Ty::Closure(id) => out.closures.push(*id),
            Ty::Struct(id) if seen.insert(ty.clone()) => {
                let def = &mono.structs[*id];
                let (module, _, targs) = &mono.struct_origin[*id];
                match def.lang {
                    Some(LangItem::Region | LangItem::ThreadScope | LangItem::TaskGroup) => out.any = true,
                    Some(LangItem::RegionId) => out.ids.push(ty.clone()),
                    _ => {}
                }
                if *module != PRELUDE_MOD {
                    def.fields.iter().for_each(|(_, t)| self.collect(t, out, seen));
                    return;
                }
                // The pointers of a std type that is not a view name memory it allocated itself.
                targs.iter().for_each(|t| self.collect(t, out, seen));
                out.ptr |= def.flags.region_ref && def.lang != Some(LangItem::RegionId);
                if def.flags.second_class {
                    out.view = true;
                    out.view_mut |= self.ck.is_exclusive(ty);
                }
            }
            Ty::Enum(id) if seen.insert(ty.clone()) => {
                for (_, t) in mono.enums[*id].variants.iter().flat_map(|v| &v.fields) {
                    self.collect(t, out, seen);
                }
            }
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.collect(t, out, seen)),
            Ty::Array { elem, .. } => self.collect(elem, out, seen),
            _ => {}
        }
    }

    fn carries(&self, ty: &Ty) -> bool {
        self.holds(ty).something()
    }

    /// True if a write through one copy of a `ty` is seen by the value it was copied from.
    fn writes_back(&self, ty: &Ty) -> bool {
        self.ck.is_exclusive(ty) || self.is_shared_cell(ty, &mut HashSet::new())
    }

    /// True if a `ty` holds data that can change behind a shared reference.
    fn is_shared_cell(&self, ty: &Ty, seen: &mut HashSet<Ty>) -> bool {
        let mono = &self.ck.mono;
        match ty {
            // A call may change what it captured.
            Ty::BoxedFn { marks, .. } => !marks.sync,
            Ty::Struct(id) => {
                mono.structs[*id].flags.interior
                    || seen.insert(ty.clone())
                        && (mono.struct_origin[*id].2.iter())
                            .chain(mono.structs[*id].fields.iter().map(|(_, t)| t))
                            .any(|t| self.is_shared_cell(t, seen))
            }
            Ty::Enum(id) => {
                seen.insert(ty.clone())
                    && (mono.enums[*id].variants.iter().flat_map(|v| &v.fields))
                        .any(|(_, t)| self.is_shared_cell(t, seen))
            }
            Ty::Tuple(ts) => ts.iter().any(|t| self.is_shared_cell(t, seen)),
            Ty::Array { elem: t, .. } | Ty::Slice(t) | Ty::CapturePtr { ty: t, .. } => self.is_shared_cell(t, seen),
            _ => false,
        }
    }

    /// What a callee can store through a `ty` that it gets by value.
    fn behind(&self, ty: &Ty) -> Rc<Holds> {
        if self.is_shared_cell(ty, &mut HashSet::new()) {
            return self.holds(ty);
        }
        let mut out = Holds::default();
        if self.ck.is_exclusive(ty) {
            self.collect_behind(ty, &mut out);
        }
        Rc::new(out)
    }

    fn collect_behind(&self, ty: &Ty, out: &mut Holds) {
        let mono = &self.ck.mono;
        let mut add = |t: &Ty| self.collect(t, out, &mut HashSet::new());
        match ty {
            Ty::SliceMut(t) | Ty::CapturePtr { ty: t, .. } => add(t),
            Ty::Struct(id) => mono.struct_origin[*id].2.iter().for_each(add),
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.collect_behind(t, out)),
            Ty::Enum(id) => {
                for (_, t) in mono.enums[*id].variants.iter().flat_map(|v| &v.fields) {
                    self.collect_behind(t, out);
                }
            }
            _ => {}
        }
    }

    fn closures_in(&self, ty: &Ty, seen: &mut HashSet<Ty>, out: &mut Vec<usize>) {
        let mono = &self.ck.mono;
        match ty {
            Ty::Closure(id) => {
                if self.parents.contains_key(&(id + 1)) && !out.contains(id) {
                    out.push(*id);
                }
            }
            Ty::CapturePtr { ty, .. } => self.closures_in(ty, seen, out),
            Ty::Struct(id) if seen.insert(ty.clone()) => {
                mono.structs[*id].fields.iter().for_each(|(_, t)| self.closures_in(t, seen, out));
            }
            Ty::Enum(id) if seen.insert(ty.clone()) => {
                for (_, t) in mono.enums[*id].variants.iter().flat_map(|v| &v.fields) {
                    self.closures_in(t, seen, out);
                }
            }
            Ty::Tuple(ts) => ts.iter().for_each(|t| self.closures_in(t, seen, out)),
            Ty::Array { elem, .. } => self.closures_in(elem, seen, out),
            _ => {}
        }
    }

    // ---- nodes ----

    fn id(&mut self, node: Node) -> usize {
        let next = self.ids.len();
        *self.ids.entry(node).or_insert(next)
    }

    fn val(&self, v: Val) -> Node {
        Node::Val(self.body, v)
    }

    fn local(&self, id: usize) -> Node {
        Node::Var(CaptureRoot::Local { body: self.body, id })
    }

    /// The variable `path` starts at, looking through closure environments.
    fn root(&self, path: &Path) -> Node {
        let id = match path.base {
            Base::Temp(v) => return self.val(v),
            Base::Local(id) => id,
        };
        if self.parents.contains_key(&self.body)
            && id == 0
            && let Some(Step::Field(f)) = path.steps.first()
            && let Some((_, root)) = self.ck.mono.closure_captures[self.body - 1].get(*f)
        {
            return Node::Var(*root);
        }
        self.local(id)
    }

    /// False for variables that cannot point into a region.
    fn can_hold(&self, node: Node) -> bool {
        match node {
            Node::Var(CaptureRoot::Local { body, id }) => self
                .bodies
                .get(&body)
                .is_none_or(|(locals, _)| locals[id].is_param_ptr || self.carries(&locals[id].ty)),
            _ => true,
        }
    }

    fn flow(&mut self, from: Node, to: Node) {
        if from != to && self.can_hold(from) && self.can_hold(to) {
            let (from, to) = (self.id(from), self.id(to));
            self.edges.push((from, to, self.at));
        }
    }

    fn both(&mut self, a: Node, b: Node) {
        self.flow(a, b);
        self.flow(b, a);
    }

    /// `to` receives `from`, a value of type `ty`.
    fn copy(&mut self, from: Node, to: Node, ty: &Ty) {
        if self.carries(ty) {
            self.flow(from, to);
            if self.writes_back(ty) {
                self.flow(to, from);
            }
        }
    }

    // ---- access lists ----

    fn ops(&mut self, ops: &[AccessOp]) {
        ops.iter().for_each(|op| self.op(op));
    }

    fn op(&mut self, op: &AccessOp) {
        match op {
            AccessOp::Access { path, ty, out, span, .. } => {
                self.at = *span;
                if let Some(out) = out {
                    self.copy(self.root(path), self.val(*out), ty);
                }
            }
            AccessOp::Borrow { path, out, .. } => self.both(self.root(path), self.val(*out)),
            AccessOp::Derive { out, from, ty } => {
                for v in from {
                    match ty {
                        Some(ty) => self.copy(self.val(*v), self.val(*out), ty),
                        None => self.both(self.val(*v), self.val(*out)),
                    }
                }
            }
            AccessOp::Bind { local, val, by_ref } => {
                let (val, var) = (self.val(*val), self.local(*local));
                self.flow(val, var);
                if *by_ref || self.writes_back(&self.bodies[&self.body].0[*local].ty) {
                    self.flow(var, val);
                }
            }
            AccessOp::Store { path, val, .. } => self.flow(self.val(*val), self.root(path)),
            AccessOp::Spawn { scope, task } => self.flow(self.val(*task), self.root(scope)),
            AccessOp::Closure { id, captures, out, span } => {
                self.at = *span;
                self.closure(*id, captures, *out);
            }
            AccessOp::Call { callee, args, ret, out, span } => {
                self.at = *span;
                match callee.and_then(|f| self.closures.get(&f).copied()) {
                    Some(id) => self.call_closure(id, &args[1..], ret, *out),
                    None => self.call(args, Some((ret, *out))),
                }
            }
            AccessOp::ParFor { captures, span } => {
                self.at = *span;
                self.call(captures, None);
            }
            AccessOp::InPlace { container, base, base_ty, closure, closure_id, ret, out, span } => {
                self.at = *span;
                let conv = self.closure_fn(*closure_id).params[1].conv;
                let arg = |ty: &Ty, conv, place, val| {
                    AccessArg { conv, ty: ty.clone(), place, lend: None, val, ptr: None, span: *span }
                };
                let place = (conv == ParamConv::Inout).then(|| container.clone());
                let args = [
                    arg(base_ty, conv, place, *base),
                    arg(&Ty::Closure(*closure_id), ParamConv::Let, None, *closure),
                ];
                self.call(&args, Some((ret, *out)));
            }
            AccessOp::Branch(arms) => arms.iter().for_each(|a| self.ops(a)),
            AccessOp::Loop(body) | AccessOp::Deferred { ops: body, .. } => self.ops(body),
            AccessOp::End { local, keep, span, .. } => {
                let region = self.regions.iter().position(|r| r.local == *local && r.body == self.body);
                if let (Some(region), Some(keep)) = (region, keep) {
                    let keep = self.id(self.val(*keep));
                    self.leaving.push((keep, region, *span));
                }
            }
            AccessOp::Exit { val: Some(val), ty, .. } if self.parents.contains_key(&self.body) => {
                self.copy(self.val(*val), Node::Ret(self.body), ty);
            }
            AccessOp::Exit { .. }
            | AccessOp::Lend { .. }
            | AccessOp::Escape { .. }
            | AccessOp::Held { .. }
            | AccessOp::Succeeds
            | AccessOp::Drop { .. }
            | AccessOp::Break
            | AccessOp::Continue
            | AccessOp::EndTemps { .. } => {}
        }
    }

    fn closure_fn(&self, id: usize) -> &'c HirFn {
        let call_fn = self.ck.mono.closures[id].call_fn_id;
        self.ck.mono.functions[call_fn].as_ref().expect("closure body is checked at its literal")
    }

    fn closure(&mut self, id: usize, captures: &[CaptureSource], out: Val) {
        let ck = self.ck;
        let body = id + 1;
        let env = &ck.mono.structs[ck.mono.closures[id].env_struct_id];
        for (field, c) in captures.iter().enumerate() {
            match c {
                CaptureSource::Ref { path, .. } => self.flow(self.root(path), self.val(out)),
                CaptureSource::Value { val, .. } => {
                    let own = Node::Var(CaptureRoot::EnvField { body, field });
                    self.copy(self.val(*val), own, &env.fields[field].1);
                    self.flow(own, self.val(out));
                }
            }
        }
        if self.closures.insert(ck.mono.closures[id].call_fn_id, id).is_some() {
            return;
        }
        let f = self.closure_fn(id);
        let outer = std::mem::replace(&mut self.body, body);
        self.parents.insert(body, outer);
        self.enter(body, &f.locals, &ck.mono.closure_regions[id]);
        self.ops(&ck.accesses(&f.locals, &f.params, &f.body, f.span));
        self.body = outer;
    }

    fn param(id: usize, p: &HirParam) -> Node {
        Node::Var(CaptureRoot::Local { body: id + 1, id: p.local_id })
    }

    fn call_closure(&mut self, id: usize, args: &[AccessArg], ret: &Ty, out: Val) {
        for (p, a) in self.closure_fn(id).params[1..].iter().zip(args) {
            let param = Self::param(id, p);
            self.copy(self.val(a.val), param, &p.ty);
            if let Some(ptr) = a.ptr {
                self.flow(self.val(ptr), param);
            }
            if let Some(place) = &a.place {
                self.flow(param, self.root(place));
            }
        }
        self.copy(Node::Ret(id + 1), self.val(out), ret);
    }

    /// A call of a function whose body is not looked at.
    fn call(&mut self, args: &[AccessArg], result: Option<(&Ty, Val)>) {
        let (mut sources, mut sinks, mut called) = (Vec::new(), Vec::new(), Vec::new());
        for a in args {
            let holds = self.holds(&a.ty);
            sources.push(End { node: self.val(a.val), holds: holds.clone() });
            if let Some(ptr) = a.ptr {
                let view = Holds { view: true, view_mut: a.place.is_some(), ..Holds::default() };
                sources.push(End { node: self.val(ptr), holds: Rc::new(view) });
            }
            sinks.push(match &a.place {
                Some(place) => End { node: self.root(place), holds },
                None => End { node: self.val(a.val), holds: self.behind(&a.ty) },
            });
            self.closures_in(&a.ty, &mut HashSet::new(), &mut called);
        }
        // The callee may call a closure with anything it has, and pass on what it returns.
        for id in called {
            let f = self.closure_fn(id);
            for p in &f.params[1..] {
                let (node, holds) = (Self::param(id, p), self.holds(&p.ty));
                if p.conv == ParamConv::Inout {
                    sources.push(End { node, holds: holds.clone() });
                }
                sinks.push(End { node, holds });
            }
            sources.push(End { node: Node::Ret(id + 1), holds: self.holds(&f.ret_ty) });
        }
        if let Some((ty, out)) = result {
            let (node, holds) = (self.val(out), self.holds(ty));
            if self.writes_back(ty) {
                sources.push(End { node, holds: holds.clone() });
            }
            sinks.push(End { node, holds });
        }
        for from in &sources {
            for to in sinks.iter().filter(|to| from.holds.supplies(&to.holds)) {
                self.flow(from.node, to.node);
            }
        }
    }

    // ---- result ----

    fn solve(self) -> Result<(), SemaError> {
        // For each node, the regions it may point into and the use that brought each there.
        let mut reach: Vec<HashMap<usize, Span>> = vec![HashMap::new(); self.ids.len()];
        let mut next: HashMap<usize, Vec<(usize, Span)>> = HashMap::new();
        for (from, to, span) in &self.edges {
            next.entry(*from).or_default().push((*to, *span));
        }
        for (i, r) in self.regions.iter().enumerate() {
            let var = Node::Var(CaptureRoot::Local { body: r.body, id: r.local });
            let Some(&start) = self.ids.get(&var) else {
                continue;
            };
            reach[start].insert(i, Span::new(0, 0));
            let mut todo = vec![start];
            while let Some(from) = todo.pop() {
                for (to, span) in next.get(&from).into_iter().flatten() {
                    if let Entry::Vacant(e) = reach[*to].entry(i) {
                        e.insert(*span);
                        todo.push(*to);
                    }
                }
            }
        }
        for (node, region, span) in &self.leaving {
            if reach[*node].contains_key(region) {
                let name = self.region_name(*region);
                return Err(err(
                    format!("region escape: a value that may point into region `{name}` cannot leave the region block"),
                    *span,
                ));
            }
        }
        // Ordered, so that the same error is reported every time: the first in the source.
        let mut found: BTreeSet<(usize, usize, &str, usize)> = BTreeSet::new();
        for (node, id) in &self.ids {
            let Node::Var(CaptureRoot::Local { body, id: local }) = node else {
                continue;
            };
            let (locals, depths) = self.bodies[body];
            for (region, span) in &reach[*id] {
                let r = &self.regions[*region];
                // A closure that gets a value from a region around its call returns before that
                // region ends, so only regions opened inside the closure count.
                if r.depth > depths[*local] && self.is_inside(r.body, *body) {
                    found.insert((span.start, span.end, &locals[*local].name, *region));
                }
            }
        }
        let Some((start, end, var, region)) = found.pop_first() else {
            return Ok(());
        };
        let name = self.region_name(region);
        let var = if var.starts_with("__") { "a temporary value".to_string() } else { format!("`{var}`") };
        Err(err(
            format!("region escape: {var} is declared outside region `{name}`, so it cannot keep a value that may point into `{name}`"),
            Span::new(start, end),
        ))
    }

    fn region_name(&self, region: usize) -> &str {
        let r = &self.regions[region];
        &self.bodies[&r.body].0[r.local].name
    }

    fn is_inside(&self, mut body: usize, outer: usize) -> bool {
        while body != outer {
            let Some(parent) = self.parents.get(&body) else {
                return false;
            };
            body = *parent;
        }
        true
    }
}
