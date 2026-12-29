//! Splits accesses to whole elements of `@soa` lists.
//!
//! An element of such a list has no address: each field is in an array of its own. Lowering writes
//! `list[i]` all the same, and this pass makes every array access of it explicit.

use ks_sema::{HirStruct, Ty, TyTables};
use ks_syntax::Span;

use crate::ir::*;

/// The type of `place` after the first `n` steps of its projection. A whole element of an `@soa`
/// list has none.
pub fn type_after<'t>(place: &Place, n: usize, locals: &'t [LocalDecl], tables: TyTables<'t>) -> Option<&'t Ty> {
    let mut ty = &locals[place.local.0 as usize].ty;
    let mut variant = None;
    let mut soa = None;
    for elem in &place.projection[..n] {
        if let Some(id) = soa.take() {
            let PlaceElem::SoaField(f) = elem else { return None };
            let elem: &HirStruct = &tables.structs[id];
            ty = &elem.fields[*f].1;
            continue;
        }
        ty = match (elem, ty) {
            (PlaceElem::Downcast(v), Ty::Enum(_)) => {
                variant = Some(*v);
                ty
            }
            (PlaceElem::Field(f), Ty::Enum(id)) => &tables.enums[*id].variants[variant.take()?].fields[*f].1,
            (PlaceElem::Field(f), Ty::Struct(id)) => &tables.structs[*id].fields[*f].1,
            (PlaceElem::Field(f), Ty::Closure(id)) => {
                &tables.structs[tables.closures[*id].env_struct_id].fields[*f].1
            }
            (PlaceElem::TupleIndex(i), Ty::Tuple(elems)) => &elems[*i],
            (PlaceElem::DerefCapture, Ty::CapturePtr { ty, .. }) => ty,
            (
                PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..),
                Ty::Array { elem, .. } | Ty::Slice(elem) | Ty::SliceMut(elem),
            ) => elem,
            (PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..), Ty::Struct(id)) => {
                let list = &tables.structs[*id];
                soa = list.soa_elem;
                match &list.fields.first()?.1 {
                    _ if soa.is_some() => ty,
                    Ty::Ptr(elem) => elem,
                    _ => return None,
                }
            }
            _ => return None,
        };
    }
    soa.is_none().then_some(ty)
}

/// The element type if `place` is a whole element of an `@soa` list.
pub fn whole_element(place: &Place, locals: &[LocalDecl], tables: TyTables<'_>) -> Option<usize> {
    let (PlaceElem::Index(_) | PlaceElem::IndexUnchecked(..)) = place.projection.last()? else {
        return None;
    };
    match type_after(place, place.projection.len() - 1, locals, tables)? {
        Ty::Struct(list) => tables.structs[*list].soa_elem,
        _ => None,
    }
}

struct Split<'a> {
    locals: &'a mut Vec<LocalDecl>,
    tables: TyTables<'a>,
    /// The new statements of the current block.
    out: Vec<Statement>,
}

impl Split<'_> {
    fn temp(&mut self, ty: &Ty, span: Span) -> Place {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(LocalDecl {
            ty: ty.clone(),
            name: None,
            mutable: true,
            conv: None,
            is_param_ptr: false,
            // Only holds the value between two statements.
            needs_drop: false,
            span,
        });
        Place::from_local(id, ty.clone())
    }

    fn assign(&mut self, dst: Place, rv: Rvalue, span: Span) {
        self.out.push(Statement { kind: StatementKind::Assign(dst, rv), span });
    }

    /// The field of `elem` whose bounds check covers the others: the first one that is not `()`.
    fn checked_field(&self, elem: usize) -> usize {
        self.tables.structs[elem].fields.iter().position(|(_, ty)| *ty != Ty::Unit).unwrap_or(0)
    }

    /// True if field `f` holds nothing, and its access checks nothing either.
    fn is_nothing(&self, elem: usize, f: usize) -> bool {
        self.tables.structs[elem].fields[f].1 == Ty::Unit && f != self.checked_field(elem)
    }

    /// Field `f` of the element `place`.
    fn field(&self, place: &Place, elem: usize, f: usize) -> Place {
        let mut field = place.clone();
        if f != self.checked_field(elem)
            && let Some(last) = field.projection.last_mut()
            && let PlaceElem::Index(i) = *last
        {
            *last = PlaceElem::IndexUnchecked(i, Why::SameIndex);
        }
        field.projection.push(PlaceElem::SoaField(f));
        field.ty = self.tables.structs[elem].fields[f].1.clone();
        field
    }

    /// Reads the element that `op` is, if it is one, into a new local.
    fn operand(&mut self, op: &mut Operand, span: Span) {
        let (Operand::Copy(place) | Operand::Move(place)) = &*op else {
            return;
        };
        let Some(elem) = whole_element(place, self.locals, self.tables) else {
            return;
        };
        let moves = matches!(op, Operand::Move(_));
        let operands = (0..self.tables.structs[elem].fields.len())
            .map(|f| {
                if self.is_nothing(elem, f) {
                    return Operand::Const(MirConst::Unit);
                }
                let field = self.field(place, elem, f);
                if moves { Operand::Move(field) } else { Operand::Copy(field) }
            })
            .collect();
        let whole = self.temp(&place.ty.clone(), span);
        self.assign(whole.clone(), Rvalue::Aggregate { kind: AggregateKind::Struct(elem), operands }, span);
        *op = if moves { Operand::Move(whole) } else { Operand::Copy(whole) };
    }

    /// Writes the fields of `value` to the element `dst`.
    fn store(&mut self, dst: &Place, elem: usize, value: &Place, span: Span) {
        for f in 0..self.tables.structs[elem].fields.len() {
            if self.is_nothing(elem, f) {
                continue;
            }
            let to = self.field(dst, elem, f);
            let mut from = value.clone();
            from.projection.push(PlaceElem::Field(f));
            from.ty = to.ty.clone();
            self.assign(to, Rvalue::Use(Operand::Move(from)), span);
        }
    }

    fn statement(&mut self, mut s: Statement) {
        let span = s.span;
        s.kind.for_each_operand(&mut |op| self.operand(op, span));
        if let StatementKind::Assign(dst, _) = &mut s.kind
            && let Some(elem) = whole_element(dst, self.locals, self.tables)
        {
            let value = self.temp(&dst.ty.clone(), span);
            let dst = std::mem::replace(dst, value.clone());
            self.out.push(s);
            self.store(&dst, elem, &value, span);
        } else {
            self.out.push(s);
        }
    }
}

pub fn split_elements(body: &mut MirBody, tables: TyTables<'_>) {
    let mut split = Split { locals: &mut body.locals, tables, out: Vec::new() };
    for bb in &mut body.blocks {
        for s in std::mem::take(&mut bb.statements) {
            split.statement(s);
        }
        if let Some(t) = &mut bb.terminator {
            let span = t.span;
            t.kind.for_each_operand(&mut |op| split.operand(op, span));
            // An element ends as a whole, for a `drop` of its own.
            if let TerminatorKind::Drop { place, .. } = &mut t.kind {
                let mut whole = Operand::Move(place.clone());
                split.operand(&mut whole, span);
                if let Operand::Move(whole) = whole {
                    *place = whole;
                }
            }
        }
        bb.statements = std::mem::take(&mut split.out);
    }
}
