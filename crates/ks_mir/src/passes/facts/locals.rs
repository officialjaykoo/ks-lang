//! Which locals can be followed, and what a statement or a call changes.

use std::collections::{BTreeMap, HashSet};

use ks_sema::{Builtin, LenEffect, Ty, TyTables};

use crate::passes::bounds::has_len;
use crate::passes::{par, Cx};
use crate::ir::*;

/// Some of the locals of a body.
#[derive(Clone)]
pub(super) struct LocalSet(Vec<u64>);

impl LocalSet {
    pub(super) fn new(body: &MirBody) -> Self {
        Self(vec![0; body.locals.len().div_ceil(64)])
    }

    pub(super) fn contains(&self, id: LocalId) -> bool {
        self.0[id.0 as usize / 64] >> (id.0 % 64) & 1 != 0
    }

    pub(super) fn insert(&mut self, id: LocalId) {
        self.0[id.0 as usize / 64] |= 1 << (id.0 % 64);
    }

    /// Adds those of `other` that are not in `without`. True if any was missing.
    pub(super) fn add(&mut self, other: &LocalSet, without: &LocalSet) -> bool {
        let mut changed = false;
        for ((have, more), without) in self.0.iter_mut().zip(&other.0).zip(&without.0) {
            let new = *have | (more & !without);
            changed |= new != *have;
            *have = new;
        }
        changed
    }
}

/// Something that got a new value.
#[derive(Debug, Clone)]
pub enum Change {
    /// The local, and everything in it.
    Local(LocalId),
    /// A field, which may be a list or have one in it.
    Field(Container),
    /// A number somewhere in the local. No length changed.
    Scalars(LocalId),
}

impl Change {
    pub fn is_local(&self, id: LocalId) -> bool {
        matches!(self, Change::Local(l) if *l == id)
    }

    pub(super) fn affects(&self, term: &Term) -> bool {
        match term {
            Term::Product(a, b) => self.is_local(*a) || self.is_local(*b),
            Term::Local(id) | Term::Signed(id) | Term::IsZero(id) => self.is_local(*id),
            Term::Len(c) => self.resizes(c),
            Term::Field(c) => self.resizes(c) || matches!(self, Change::Scalars(l) if *l == c.local),
        }
    }

    /// True if the length of `c` may be another one now.
    pub fn resizes(&self, c: &Container) -> bool {
        match self {
            Change::Local(id) => c.local == *id,
            Change::Field(f) => f.local == c.local && f.fields.iter().zip(&c.fields).all(|(a, b)| a == b),
            Change::Scalars(_) => false,
        }
    }
}

/// What does not depend on the point in the body: which locals can be followed, and what a
/// statement changes.
pub struct Locals<'a> {
    pub(super) cx: Cx<'a>,
    /// `usize` or `u64`.
    is_usize: Vec<bool>,
    /// The smallest and the largest number in the local, if it is one that can be followed.
    pub(super) ranges: Vec<Option<(i128, i128)>>,
    pub(super) is_scalar: Vec<bool>,
    /// Something else may write the local through a pointer at any time, so nothing is known.
    shared: Vec<bool>,
    /// The locals that are another name of a place.
    pub(super) names: Vec<(LocalId, Place)>,
    /// The pointers that only a `par for` gets, and what they point to.
    captured: BTreeMap<LocalId, Place>,
    /// The value of the locals that always hold the same one.
    constants: Vec<Option<i128>>,
}

/// The pointers to variables that a `par for` captures, if nothing else reads them.
fn captured(body: &MirBody) -> BTreeMap<LocalId, Place> {
    let mut found = BTreeMap::new();
    for s in body.blocks.iter().flat_map(|b| &b.statements) {
        if let StatementKind::Assign(dst, Rvalue::Ref { place, .. }) = &s.kind
            && matches!(dst.ty, Ty::CapturePtr { mutable: true, .. })
            && dst.projection.is_empty()
        {
            found.insert(dst.local, (place.clone(), 0));
        }
    }
    if found.is_empty() {
        return BTreeMap::new();
    }
    // The assignment is one, and each capture is one more and takes one away.
    let mut count = |p: &Place, by: i32| p.each_local(&mut |id| found.get_mut(&id).into_iter().for_each(|(_, n)| *n += by));
    for b in &body.blocks {
        b.statements.iter().for_each(|s| s.kind.each_place(&mut |p| count(p, 1)));
        let Some(t) = &b.terminator else { continue };
        t.kind.each_place(&mut |p| count(p, 1));
        if let TerminatorKind::Call { callee: MirCallee::ParFor { env_fields, .. }, .. } = &t.kind {
            for op in env_fields {
                if let Operand::Copy(p) | Operand::Move(p) = op {
                    count(p, -1);
                }
            }
        }
    }
    found.into_iter().filter(|(_, (_, n))| *n == 1).map(|(id, (place, _))| (id, place)).collect()
}

/// The smallest and the largest number of a type that facts can be about.
pub(super) fn range(ty: &Ty) -> Option<(i128, i128)> {
    let bits = ty.int_bits().filter(|bits| ty.is_int() && *bits <= 64)?;
    Some(if ty.is_signed_int() { (-(1 << (bits - 1)), (1 << (bits - 1)) - 1) } else { (0, (1 << bits) - 1) })
}

/// The value of a number that can be followed.
pub(super) fn constant(c: &MirConst) -> Option<i128> {
    let (val, ty) = match c {
        MirConst::UInt { val, ty } => (i128::try_from(*val).ok()?, ty),
        MirConst::Int { val, ty } => (*val, ty),
        _ => return None,
    };
    let (low, high) = range(ty)?;
    (low..=high).contains(&val).then_some(val)
}

pub(super) fn is_scalar(ty: &Ty) -> bool {
    ty.is_int() || matches!(ty, Ty::Bool | Ty::Char | Ty::F64 | Ty::F32)
}

fn is_index(e: &PlaceElem) -> bool {
    matches!(e, PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..))
}

/// False if `a` and `b` are different fields of something.
fn may_overlap(a: &[PlaceElem], b: &[PlaceElem]) -> bool {
    for (a, b) in a.iter().zip(b) {
        match (a, b) {
            (PlaceElem::Field(a), PlaceElem::Field(b)) if a != b => return false,
            _ if a == b || (is_index(a) && is_index(b)) => {}
            _ => return true,
        }
    }
    true
}

/// The container that `local` with this projection is, if its length can be followed.
pub fn container(local: LocalId, projection: &[PlaceElem]) -> Option<Container> {
    // What a closure captured counts as a field of what it gets.
    let is_capture = |(i, e): &(usize, &PlaceElem)| *i > 0 && **e == PlaceElem::DerefCapture;
    let field = |(_, e): (usize, &PlaceElem)| match e {
        PlaceElem::Field(f) => Some(*f),
        _ => None,
    };
    let fields = projection.iter().enumerate().filter(|e| !is_capture(e)).map(field);
    Some(Container { local, fields: fields.collect::<Option<_>>()? })
}

impl<'a> Locals<'a> {
    pub fn new(body: &MirBody, cx: Cx<'a>) -> Self {
        let mut shared = vec![false; body.locals.len()];
        let mut names = Vec::new();
        let captured = captured(body);
        for s in body.blocks.iter().flat_map(|b| &b.statements) {
            match &s.kind {
                StatementKind::Assign(dst, Rvalue::Ref { place, .. })
                    if !place.projection.iter().any(is_index)
                        && !matches!(dst.ty, Ty::CapturePtr { mutable: false, .. })
                        && !captured.contains_key(&dst.local) =>
                {
                    shared[place.local.0 as usize] = true;
                }
                StatementKind::BindBorrow { local, place } => names.push((*local, place.clone())),
                _ => {}
            }
        }
        // A pointer to one name of a place writes the others.
        for _ in 0..names.len() {
            for (l, p) in &names {
                let any = shared[l.0 as usize] || shared[p.local.0 as usize];
                shared[l.0 as usize] = any;
                shared[p.local.0 as usize] = any;
            }
        }
        let constants = par::constants(body).into_iter().map(|c| constant(&c?));
        Self {
            cx,
            is_usize: body.locals.iter().map(|l| matches!(l.ty, Ty::Usize | Ty::U64)).collect(),
            ranges: body.locals.iter().map(|l| range(&l.ty)).collect(),
            is_scalar: body.locals.iter().map(|l| is_scalar(&l.ty)).collect(),
            shared,
            names,
            captured,
            constants: constants.collect(),
        }
    }

    pub(in crate::passes) fn tables(&self) -> TyTables<'a> {
        self.cx.tables
    }

    pub fn is_shared(&self, id: LocalId) -> bool {
        self.shared[id.0 as usize]
    }

    /// The value of the `usize` field `p`, if nothing can change it unseen.
    pub(super) fn field(&self, p: &Place) -> Option<Term> {
        let far = |(name, of): &(LocalId, Place)| *name == p.local && container(of.local, &of.projection).is_none();
        if p.ty != Ty::Usize || p.projection.is_empty() || self.is_shared(p.local) || self.names.iter().any(far) {
            return None;
        }
        container(p.local, &p.projection).map(Term::Field)
    }

    pub fn is_usize(&self, id: LocalId) -> bool {
        self.is_usize[id.0 as usize]
    }

    pub fn constant(&self, id: LocalId) -> Option<i128> {
        *self.constants.get(id.0 as usize)?
    }

    fn write(&self, p: &Place, depth: usize, out: &mut dyn FnMut(Change)) {
        let in_element = p.projection.iter().any(is_index);
        // An element is not part of the list, so no length of the list or around it changes.
        if !in_element {
            let fields = p.projection.iter().map_while(|e| match e {
                PlaceElem::Field(f) => Some(*f),
                _ => None,
            });
            out(if p.projection.is_empty() {
                Change::Local(p.local)
            } else {
                Change::Field(Container { local: p.local, fields: fields.collect() })
            });
        }
        for (name, of) in &self.names {
            if of.local == p.local && *name != p.local {
                if self.is_scalar[name.0 as usize] || !is_scalar(&p.ty) {
                    out(Change::Local(*name));
                } else if may_overlap(&of.projection, &p.projection) {
                    out(Change::Scalars(*name));
                }
            }
            if *name == p.local && !in_element && !of.projection.iter().any(is_index) {
                if depth > 4 {
                    out(Change::Local(of.local));
                } else {
                    let mut whole = of.clone();
                    whole.projection.extend(p.projection.iter().cloned());
                    whole.ty = p.ty.clone();
                    self.write(&whole, depth + 1, out);
                }
            }
        }
    }

    /// Something in `p` got a new value, but no length did.
    fn write_inside(&self, p: &Place, out: &mut dyn FnMut(Change)) {
        if has_len(&p.ty, self.cx.tables) || matches!(p.ty, Ty::Array { .. }) {
            let mut element = p.clone();
            element.projection.push(PlaceElem::Index(RETURN_PLACE));
            element.ty = Ty::Unit;
            self.write(&element, 0, out);
        } else if is_scalar(&p.ty) || p.projection.iter().any(is_index) {
            self.write(p, 0, out);
        } else {
            self.write_numbers(p.local, 0, out);
        }
    }

    /// Any number in the local got a new value.
    fn write_numbers(&self, local: LocalId, depth: usize, out: &mut dyn FnMut(Change)) {
        out(Change::Scalars(local));
        for (name, of) in &self.names {
            if of.local == local && *name != local {
                let is_number = self.is_scalar[name.0 as usize];
                out(if is_number { Change::Local(*name) } else { Change::Scalars(*name) });
            }
            if *name == local && depth <= self.names.len() {
                self.write_numbers(of.local, depth + 1, out);
            }
        }
    }

    pub fn statement_changes(&self, s: &StatementKind, out: &mut dyn FnMut(Change)) {
        match s {
            StatementKind::Assign(p, _) | StatementKind::SetDiscriminant { place: p, .. } => self.write(p, 0, out),
            StatementKind::SimdStore { dst, elem, .. } => {
                let mut to = dst.clone();
                to.projection.push(PlaceElem::Index(RETURN_PLACE));
                to.ty = elem.clone();
                self.write(&to, 0, out);
            }
            StatementKind::BindBorrow { local, .. } => out(Change::Local(*local)),
            StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => {}
        }
    }

    /// The length, or the field with one, that this call returns.
    pub(super) fn len_of(&self, callee: &MirCallee, args: &[MirArg]) -> Option<Term> {
        self.measured(callee, args).filter(|(_, is_empty)| !is_empty).map(|(len, _)| len)
    }

    /// The length that this call looks at, and if it only says whether that is zero.
    pub(super) fn measured(&self, callee: &MirCallee, args: &[MirArg]) -> Option<(Term, bool)> {
        let (fields, is_len, is_empty) = match callee {
            MirCallee::Fn(f) => self.cx.len_fns.get(f).map(|len| (len.fields.as_slice(), len.is_len, len.is_empty))?,
            MirCallee::Builtin(Builtin::SliceLen(_) | Builtin::SliceMutLen(_)) => (&[][..], true, false),
            _ => return None,
        };
        let [MirArg::Inout(p) | MirArg::Operand(Operand::Copy(p) | Operand::Move(p))] = args else { return None };
        let mut p = p.clone();
        p.projection.extend(fields.iter().map(|f| PlaceElem::Field(*f)));
        if is_len {
            return container(p.local, &p.projection).map(|c| (Term::Len(c), is_empty));
        }
        p.ty = Ty::Usize;
        self.field(&p).map(|t| (t, is_empty))
    }

    pub(super) fn effect(&self, callee: &MirCallee) -> Option<LenEffect> {
        match callee {
            MirCallee::Fn(f) => self.cx.len_effects.get(f).copied(),
            _ => None,
        }
    }

    pub fn terminator_changes(&self, t: &TerminatorKind, out: &mut dyn FnMut(Change)) {
        self.call_changes(t, self.cx.kept, out);
    }

    /// What a call changes if the functions in `kept` keep the lengths, see `lengths::kept`.
    pub fn call_changes(&self, t: &TerminatorKind, kept: Option<&HashSet<(usize, usize)>>, out: &mut dyn FnMut(Change)) {
        let TerminatorKind::Call { callee, args, destination, .. } = t else {
            // A list is empty after this.
            if let TerminatorKind::Drop { place, .. } = t {
                self.write(place, 0, out);
            }
            return;
        };
        // A view changes neither the list nor its length.
        if self.measured(callee, args).is_none() && self.effect(callee) != Some(LenEffect::View) {
            for (i, a) in args.iter().enumerate() {
                let MirArg::Inout(p) = a else { continue };
                if i == 0 && self.effect(callee) == Some(LenEffect::Keep) {
                    self.write_inside(p, out);
                } else if let MirCallee::Fn(f) = callee
                    && kept.is_some_and(|kept| kept.contains(&(*f, i)))
                {
                    self.write_inside(p, out);
                } else {
                    self.write(p, 0, out);
                }
            }
        }
        match callee {
            MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. } => {
                self.write(p, 0, out);
            }
            // A kernel may write what it captures.
            MirCallee::ParFor { env_fields, .. } => {
                for f in env_fields {
                    let (Operand::Copy(p) | Operand::Move(p)) = f else { continue };
                    let p = self.captured.get(&p.local).unwrap_or(p);
                    // The loop cannot change the length of what it captures.
                    if has_len(&p.ty, self.cx.tables) {
                        self.write_inside(p, out);
                    } else if !is_scalar(&p.ty) {
                        self.write(p, 0, out);
                    }
                }
            }
            _ => {}
        }
        if let Some(d) = destination {
            self.write(d, 0, out);
        }
    }
}

/// The local that `op` is, if it is a whole one.
pub fn whole_local(op: &Operand) -> Option<LocalId> {
    match op {
        Operand::Copy(p) | Operand::Move(p) if p.projection.is_empty() => Some(p.local),
        _ => None,
    }
}

/// True if a value of this type surely takes memory.
pub(super) fn has_size(ty: &Ty, tables: TyTables<'_>) -> bool {
    match ty {
        Ty::Struct(id) => tables.structs[*id].fields.iter().any(|(_, ty)| has_size(ty, tables)),
        Ty::Ptr(_) | Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str => true,
        ty => is_scalar(ty),
    }
}

/// The place that `pointer` points to, if it is always the same one.
pub(super) fn reference(body: &MirBody, pointer: LocalId) -> Option<&Place> {
    let mut found = None;
    for s in body.blocks.iter().flat_map(|b| &b.statements) {
        if let StatementKind::Assign(dst, rv) = &s.kind
            && dst.local == pointer
        {
            match rv {
                Rvalue::Ref { place, .. } if found.is_none() => found = Some(place),
                _ => return None,
            }
        }
    }
    found
}
