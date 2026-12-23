//! Splits accesses to whole elements of `@soa` lists.
//!
//! An element of such a list has no address: each field is in an array of its own. Lowering writes
//! `list[i]` all the same, and this pass makes every array access of it explicit.

use ks_sema::{Ty, TyTables};
use ks_syntax::Span;

use crate::ir::*;

/// The element type if `place` is a whole element of an `@soa` list.
pub fn whole_element(place: &Place, locals: &[LocalDecl], tables: TyTables<'_>) -> Option<usize> {
    let (PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_)) = place.projection.last()? else {
        return None;
    };
    let mut ty = &locals[place.local.0 as usize].ty;
    let mut variant = None;
    for elem in &place.projection[..place.projection.len() - 1] {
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
                PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_),
                Ty::Array { elem, .. } | Ty::Slice(elem) | Ty::SliceMut(elem),
            ) => elem,
            // The elements of a list; a list of `@soa` elements has no lists inside.
            (PlaceElem::Index(_) | PlaceElem::IndexUnchecked(_), Ty::Struct(id)) => {
                match &tables.structs[*id].fields.first()?.1 {
                    Ty::Ptr(elem) if tables.structs[*id].soa_elem.is_none() => elem,
                    _ => return None,
                }
            }
            _ => return None,
        };
    }
    let Ty::Struct(list) = ty else {
        return None;
    };
    tables.structs[*list].soa_elem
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

    /// Field `f` of the element `place`. The bounds check of the first field covers the others.
    fn field(&self, place: &Place, elem: usize, f: usize) -> Place {
        let mut field = place.clone();
        if f > 0
            && let Some(last) = field.projection.last_mut()
            && let PlaceElem::Index(i) = *last
        {
            *last = PlaceElem::IndexUnchecked(i);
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
    if tables.structs.iter().all(|s| s.soa_elem.is_none()) {
        return;
    }
    let mut split = Split { locals: &mut body.locals, tables, out: Vec::new() };
    for bb in &mut body.blocks {
        for s in std::mem::take(&mut bb.statements) {
            split.statement(s);
        }
        if let Some(t) = &mut bb.terminator {
            let span = t.span;
            t.kind.for_each_operand(&mut |op| split.operand(op, span));
        }
        bb.statements = std::mem::take(&mut split.out);
    }
}
