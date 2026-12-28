//! A type whose value contains a value of the same type has no size.

use ks_syntax::Span;

use crate::hir::*;

use super::mono::{MonoContext, MonoTask};
use super::modules::PRELUDE_MOD;
use super::recover::reported;
use super::{err, SemaError};

/// A generic type may use itself with other arguments, but not with larger ones each time.
const MOST_OPEN_OF_ONE_TYPE: usize = 32;

/// How often a function may need itself with types that are deeper than all before. With `(T, T)` they double each time.
const MOST_RISES: usize = 16;

/// How many instances of a function one of them may need, whatever their types and values are.
const MOST_MADE: usize = 1000;

/// What asked for an instance of a function.
#[derive(Clone, Copy, Default)]
pub(super) struct Asker {
    by: Option<usize>,
    /// Where its body is, which is the same for all its instances.
    body: usize,
    /// How deep its types go: the most since `rises` was 0, and how often that grew.
    depth: usize,
    rises: usize,
    /// The first instance of the body that led to this one, and how many it led to, if it is that.
    root: usize,
    made: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Node {
    Struct(usize),
    Enum(usize),
}

/// The types whose values lie inside of a value of type `ty`, not behind a pointer.
fn inside(ty: &Ty, out: &mut Vec<Node>) {
    match ty {
        Ty::Struct(id) => out.push(Node::Struct(*id)),
        Ty::Enum(id) => out.push(Node::Enum(*id)),
        Ty::Tuple(parts) => parts.iter().for_each(|t| inside(t, out)),
        Ty::Array { elem, .. } => inside(elem, out),
        _ => {}
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SizedTypes {
    structs: usize,
    enums: usize,
}

impl MonoContext<'_> {
    /// Checks the types declared since the last call. Call it when no type is open.
    pub(super) fn check_sizes(&mut self) -> Result<(), SemaError> {
        let SizedTypes { structs, enums } = self.sized;
        self.sized = SizedTypes { structs: self.structs.len(), enums: self.enums.len() };
        let mut seen = (vec![false; self.structs.len() - structs], vec![false; self.enums.len() - enums]);
        let new = (structs..self.structs.len()).map(Node::Struct).chain((enums..self.enums.len()).map(Node::Enum));
        let mut failed = false;
        for node in new {
            // An older type contains only older ones.
            let mut path = Vec::new();
            let mut was_seen = |n: Node| {
                let (list, at) = match n {
                    Node::Struct(id) => (&mut seen.0, id.checked_sub(structs)),
                    Node::Enum(id) => (&mut seen.1, id.checked_sub(enums)),
                };
                at.is_none_or(|at| std::mem::replace(&mut list[at], true))
            };
            if let Some(cycle) = self.find_cycle(node, &mut path, &mut was_seen) {
                failed = true;
                let e = self.no_size(&cycle);
                for n in cycle {
                    match n {
                        Node::Struct(id) => self.broken_structs.insert(id),
                        Node::Enum(id) => self.broken_enums.insert(id),
                    };
                }
                self.record(e.0, e.1);
            }
        }
        failed |= self.check_lent_fields(structs);
        if failed { Err(reported()) } else { Ok(()) }
    }

    /// A `type` from number `first` on cannot have a field that only lends. That is known when all types are there, as they may
    /// contain each other. Says it at the types that others with such a field contain.
    fn check_lent_fields(&mut self, first: usize) -> bool {
        let is_new = |c: &Self, id: &usize| c.struct_origin[*id].0 != PRELUDE_MOD && !c.broken_structs.contains(id);
        let lends = |c: &Self, id: &usize| c.structs[*id].fields.iter().any(|f| c.ty_is_second_class(&f.1));
        let lent: Vec<usize> = (first..self.structs.len()).filter(|id| is_new(self, id) && lends(self, id)).collect();
        // The first field of each that lends, but not because of another one of them.
        let at = |c: &Self, id: usize| {
            let other = |n: usize| n != id && (lent.contains(&n) || c.broken_structs.contains(&n));
            c.structs[id].fields.iter().position(|f| c.ty_is_second_class(&f.1) && !c.contains_struct(&f.1, &other, &mut Vec::new()))
        };
        let mut found: Vec<(usize, usize)> = lent.iter().filter_map(|&id| Some((id, at(self, id)?))).collect();
        // Each one because of the others.
        if found.is_empty()
            && let Some(&id) = lent.iter().find(|&&id| self.structs[id].fields.iter().all(|f| !self.contains_struct(&f.1, &|n| self.broken_structs.contains(&n), &mut Vec::new())))
        {
            found.push((id, self.structs[id].fields.iter().position(|f| self.ty_is_second_class(&f.1)).unwrap_or(0)));
        }
        for (id, field) in found {
            let (mod_id, name, _) = self.struct_origin[id].clone();
            // Once for all arguments that a generic type is used with.
            if !self.said_lent.insert((mod_id, name.clone(), field)) {
                continue;
            }
            let (field_name, ty) = self.structs[id].fields[field].clone();
            let e = self.stores_view(&ty, &name, &field_name, self.field_span(Node::Struct(id), field));
            self.record(mod_id, e);
        }
        for &id in &lent {
            self.broken_structs.insert(id);
            // So that nothing else is said about what contains it.
            self.structs[id].fields.clear();
        }
        !lent.is_empty()
    }

    /// Whether a value of type `ty` has one of the structs `is_it` in it, not behind a pointer, or as a type argument.
    fn contains_struct(&self, ty: &Ty, is_it: &impl Fn(usize) -> bool, seen: &mut Vec<Node>) -> bool {
        let node = match ty {
            Ty::Struct(id) => {
                if is_it(*id) || (!seen.contains(&Node::Struct(*id)) && self.struct_origin[*id].2.iter().any(|t| self.contains_struct(t, is_it, seen))) {
                    return true;
                }
                Node::Struct(*id)
            }
            Ty::Enum(id) => Node::Enum(*id),
            Ty::Tuple(parts) => return parts.iter().any(|t| self.contains_struct(t, is_it, seen)),
            Ty::Array { elem, .. } => return self.contains_struct(elem, is_it, seen),
            _ => return false,
        };
        if seen.contains(&node) {
            return false;
        }
        seen.push(node);
        self.field_types(node).iter().any(|t| self.contains_struct(t, is_it, seen))
    }

    /// The error for a field of type `ty`, which only lends.
    pub(super) fn stores_view(&self, ty: &Ty, name: &str, field: &str, span: Span) -> SemaError {
        let shown = ty.display(&self.structs, &self.enums);
        let mut e = err(format!("`{shown}` is second-class and cannot be stored in struct `{name}` field `{field}`"), span);
        if let Ty::Struct(sid) = ty
            && let Some(LangItem::MutexGuard | LangItem::RwLockReadGuard | LangItem::RwLockWriteGuard) = self.structs[*sid].lang
        {
            e.hint = Some("a guard borrows its lock, and a struct could outlive that lock; store the lock itself (or an `Arc` of it), and call `.lock()`, `.read()` or `.write()` where you need the value".into());
        }
        e
    }

    fn find_cycle(&self, node: Node, path: &mut Vec<Node>, was_seen: &mut impl FnMut(Node) -> bool) -> Option<Vec<Node>> {
        if let Some(at) = path.iter().position(|n| *n == node) {
            return Some(path[at..].to_vec());
        }
        if was_seen(node) {
            return None;
        }
        path.push(node);
        let mut parts = Vec::new();
        self.field_types(node).iter().for_each(|t| inside(t, &mut parts));
        let cycle = parts.into_iter().find_map(|n| self.find_cycle(n, path, was_seen));
        path.pop();
        cycle
    }

    fn field_types(&self, node: Node) -> Vec<&Ty> {
        match node {
            Node::Struct(id) => self.structs[id].fields.iter().map(|f| &f.1).collect(),
            Node::Enum(id) => self.enums[id].variants.iter().flat_map(|v| v.fields.iter().map(|f| &f.1)).collect(),
        }
    }

    /// The error for `cycle`, and the module of the type it is reported at.
    fn no_size(&self, cycle: &[Node]) -> (usize, SemaError) {
        let origin = |n: Node| match n {
            Node::Struct(id) => &self.struct_origin[id],
            Node::Enum(id) => &self.enum_origin[id],
        };
        let shown = |n: Node| match n {
            Node::Struct(id) => Ty::Struct(id),
            Node::Enum(id) => Ty::Enum(id),
        }
        .display(&self.structs, &self.enums);
        let declared_at = |n: Node| {
            let (mod_id, name, _) = origin(n);
            let key = (*mod_id, name.clone());
            match n {
                Node::Struct(_) => self.type_defs.get(&key).map(|d| d.1.span),
                Node::Enum(_) => self.enum_defs.get(&key).map(|d| d.1.span),
            }
            .map_or(0, |s| s.start)
        };
        // Types of std do not contain themselves, so one in the cycle is of the program.
        let written = (0..cycle.len()).filter(|&i| origin(cycle[i]).0 != PRELUDE_MOD);
        let first = written.min_by_key(|&i| (!origin(cycle[i]).2.is_empty(), origin(cycle[i]).0, declared_at(cycle[i]))).unwrap_or(0);
        let from = cycle[first];
        let next = cycle[(first + 1) % cycle.len()];
        let after = |i: usize| cycle[(first + i) % cycle.len()];
        let other = (1..=cycle.len()).map(after).find(|&n| origin(n).0 != PRELUDE_MOD).unwrap_or(from);
        let through = if other == from { String::new() } else { format!(" (through `{}`)", shown(other)) };
        let (mod_id, _, _) = origin(from);
        let leads = |ty: &Ty| {
            let mut parts = Vec::new();
            inside(ty, &mut parts);
            parts.contains(&next)
        };
        let at = self.field_types(from).iter().position(|t| leads(t)).unwrap_or(0);
        let span = self.field_span(from, at);
        let boxed = format!("Box[{}]", shown(other));
        let has_end = cycle.iter().any(|n| matches!(n, Node::Enum(_)));
        let boxed = if has_end { boxed } else { format!("Option[{boxed}]") };
        let hint = format!("write `{boxed}` in place of `{}`: a `Box` holds a pointer, so its size is known", shown(other));
        let mut e = err(format!("`{}` contains itself{through}, so it has no size", shown(from)), span);
        e.code = "E0061";
        e.hint = Some(hint);
        (*mod_id, e)
    }

    /// Where the field `at` of all fields of `node` is written.
    fn field_span(&self, node: Node, at: usize) -> Span {
        let spans: Option<Vec<Span>> = match node {
            Node::Struct(id) => {
                let (mod_id, name, _) = &self.struct_origin[id];
                self.type_defs.get(&(*mod_id, name.clone())).map(|d| d.1.fields.iter().map(|f| f.span).collect())
            }
            Node::Enum(id) => {
                let (mod_id, name, _) = &self.enum_origin[id];
                let def = self.enum_defs.get(&(*mod_id, name.clone()));
                def.map(|d| d.1.variants.iter().flat_map(|v| v.fields.iter().map(|f| f.span)).collect())
            }
        };
        spans.and_then(|s| s.get(at).copied()).unwrap_or(Span::new(0, 0))
    }

    /// Rejects `fn f[T]() { f[List[T]]() }`, which is a new function at each step.
    pub(super) fn check_instances_end(&mut self, task: &MonoTask<'_>) -> Result<(), SemaError> {
        let body = std::ptr::from_ref(task.body.block()) as usize;
        let sig = &self.fn_sigs[task.fn_id];
        let depth = task.subst.values().chain(sig.params.iter().map(|p| &p.1)).map(|t| self.depth(t)).max().unwrap_or(0);
        let mut before = self.current_id;
        while let Some(id) = before.filter(|id| self.askers[*id].body != body) {
            before = self.askers[id].by;
        }
        let mut asker = Asker { by: self.current_id, body, depth, rises: 0, root: task.fn_id, made: 0 };
        if let Some(of) = before.map(|id| self.askers[id]) {
            asker.depth = depth.max(of.depth);
            asker.rises = of.rises + usize::from(depth > of.depth);
            asker.root = of.root;
            self.askers[of.root].made += 1;
        }
        if task.fn_id >= self.askers.len() {
            self.askers.resize(task.fn_id + 1, Asker::default());
        }
        self.askers[task.fn_id] = asker;
        let grows = asker.rises > MOST_RISES;
        if (!grows && self.askers[asker.root].made <= MOST_MADE) || task.mod_id == PRELUDE_MOD {
            return Ok(());
        }
        let name = task.body.name();
        let how = if grows { "larger types" } else { "other values" };
        let mut e = err(format!("`{name}` needs itself with {how} each time, without an end"), task.body.span());
        e.code = "E0064";
        e.hint = Some(if grows {
            format!("call `{name}` with the same types inside of itself, or use a loop")
        } else {
            "end it with an `if` about the values: the branch that is not taken is not compiled; or use a loop".into()
        });
        Err(e)
    }

    /// 1 for `List[i64]`, 2 for `List[List[i64]]`. A closure is as deep as what it captures, plus 1.
    fn depth(&self, ty: &Ty) -> usize {
        let most = |parts: &[Ty]| parts.iter().map(|t| self.depth(t)).max().map_or(0, |d| d + 1);
        match ty {
            Ty::Slice(t) | Ty::SliceMut(t) | Ty::Ptr(t) => 1 + self.depth(t),
            Ty::Array { elem, .. } | Ty::Simd { elem, .. } | Ty::Mask { elem, .. } => 1 + self.depth(elem),
            Ty::CapturePtr { ty, .. } => self.depth(ty),
            Ty::Tuple(parts) => most(parts),
            Ty::Struct(id) => most(&self.struct_origin[*id].2),
            Ty::Enum(id) => most(&self.enum_origin[*id].2),
            Ty::CFn { params, ret } | Ty::FnSig { params, ret } | Ty::BoxedFn { params, ret, .. } => most(params).max(1 + self.depth(ret)),
            Ty::Closure(id) => {
                let env = self.closures[*id].env_struct_id;
                1 + self.field_types(Node::Struct(env)).iter().map(|t| self.depth(t)).max().unwrap_or(0)
            }
            _ => 0,
        }
    }

    /// Rejects `type A[T] { a: Option[Box[A[List[T]]]] }`, which is a new type at each step.
    pub(super) fn check_ends(&self, mod_id: usize, name: &str, span: Span) -> Result<(), SemaError> {
        if mod_id == PRELUDE_MOD || self.open_types <= MOST_OPEN_OF_ONE_TYPE {
            return Ok(());
        }
        let is_it = |o: &&(usize, String, Vec<Ty>)| o.0 == mod_id && o.1 == name;
        let recent = self.struct_origin.iter().rev().take(self.open_types).filter(is_it).count()
            + self.enum_origin.iter().rev().take(self.open_types).filter(is_it).count();
        if recent <= MOST_OPEN_OF_ONE_TYPE {
            return Ok(());
        }
        let mut e = err(format!("`{name}` contains itself with larger type arguments each time, without an end"), span);
        e.code = "E0061";
        e.hint = Some(format!("use `{name}` with the same type arguments inside of itself"));
        Err(e)
    }
}
