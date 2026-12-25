//! A type whose value contains a value of the same type has no size.

use ks_syntax::Span;

use crate::hir::*;

use super::mono::MonoContext;
use super::modules::PRELUDE_MOD;
use super::recover::reported;
use super::{err, SemaError};

/// A generic type may use itself with other arguments, but not with larger ones each time.
const MOST_OPEN_OF_ONE_TYPE: usize = 32;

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
        if failed { Err(reported()) } else { Ok(()) }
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
