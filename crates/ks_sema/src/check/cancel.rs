//! What cancels tasks, and what keeps them from it: see `std/core/cancel.ks`.

use std::collections::{HashMap, HashSet};

use ks_syntax::{Block, Span};

use crate::hir::*;

use super::closures::collect_free_vars_block;
use super::modules::PRELUDE_MOD;
use super::{err, FnChecker, SemaError};

impl FnChecker<'_, '_> {
    pub(super) fn returns_result(&self) -> bool {
        matches!(self.ret_ty, Ty::Enum(id) if self.mono.enums[id].lang == Some(LangItem::Result))
    }

    /// True if `body` uses something from around it that is an `Io` or holds one: without that it cannot wait
    /// for anything that can be canceled.
    pub(super) fn uses_io(&self, body: &Block) -> bool {
        let mut names = Vec::new();
        collect_free_vars_block(body, &mut HashSet::new(), &mut names);
        names.iter().any(|name| {
            // Not `lookup_local`: nothing is read here.
            let ty = match self.find_local(name) {
                Some(id) => Some(&self.locals[id].ty),
                None => self.capture_map.get(name).map(|c| &c.ty),
            };
            ty.is_some_and(|ty| self.holds_io(ty, &mut HashSet::new()))
        })
    }

    fn holds_io(&self, ty: &Ty, seen: &mut HashSet<Ty>) -> bool {
        if self.mono.implements_trait(&(PRELUDE_MOD, "Io".into()), ty) {
            return true;
        }
        if !seen.insert(ty.clone()) {
            return false;
        }
        match ty {
            Ty::Struct(id) => (self.mono.struct_origin[*id].2.iter())
                .chain(self.mono.structs[*id].fields.iter().map(|(_, t)| t))
                .any(|t| self.holds_io(t, seen)),
            Ty::Enum(id) => (self.mono.enums[*id].variants.iter().flat_map(|v| &v.fields))
                .any(|(_, t)| self.holds_io(t, seen)),
            Ty::Closure(id) => self.holds_io(&Ty::Struct(self.mono.closures[*id].env_struct_id), seen),
            Ty::Tuple(tys) => tys.iter().any(|t| self.holds_io(t, seen)),
            Ty::Array { elem, .. } => self.holds_io(elem, seen),
            Ty::CapturePtr { ty, .. } => self.holds_io(ty, seen),
            _ => false,
        }
    }

    /// `body` with a shield that is open until its end, on every way out.
    pub(super) fn check_shielded(&mut self, body: &Block, expected: Option<&Ty>, span: Span) -> Result<HirBlock, SemaError> {
        let open = self.mono.instantiate_fn(PRELUDE_MOD, "__shield_open", Vec::new(), span)?;
        let ty = self.mono.fn_sigs[open].ret_ty.clone();
        self.scopes.push(HashMap::new());
        let local_id = self.add_local_with_drop("__shield".into(), ty.clone(), false, false, true);
        let checked = self.check_block(body, expected);
        self.scopes.pop();
        let mut block = checked?;
        let kind = HirExprKind::Call { callee: HirCallee::Fn(open), args: Vec::new() };
        block.stmts.insert(0, HirStmt::Let { local_id, value: HirExpr { kind, ty, span } });
        Ok(block)
    }

    /// The block `{ g.cancel_all() }` for the group in `local`.
    pub(super) fn cancel_group(&mut self, local: usize, ty: Ty, span: Span) -> Result<HirBlock, SemaError> {
        let target = self.mono.lang_target(LangItem::TaskGroup);
        let cancel = self
            .mono
            .instantiate_inherent_method(PRELUDE_MOD, &target, &ty, Vec::new(), "cancel_all", Vec::new(), span)?
            .ok_or_else(|| err("missing `TaskGroup.cancel_all`", span))?
            .0;
        let place = HirPlace { kind: HirPlaceKind::Local(local), ty: ty.clone(), span };
        let group = HirArg::Value(HirExpr { kind: HirExprKind::Place(place), ty, span });
        let call = HirExpr { kind: HirExprKind::Call { callee: HirCallee::Fn(cancel), args: vec![group] }, ty: Ty::Unit, span };
        Ok(HirBlock { stmts: vec![HirStmt::Expr(call)], tail: None, ty: Ty::Unit, partial_drops: Vec::new() })
    }
}
