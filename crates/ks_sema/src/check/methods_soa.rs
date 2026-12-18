use std::collections::HashMap;

use ks_syntax::{CallArg, ExprKind, Span};

use crate::hir::*;

use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// Virtual SoA `m.with_mut(fn(inout p) { ... })` and `m.with_ref(fn(p) { ... })`
    /// inside `for m in ps.iter_mut()` on an `@soa` `List[T]`: inline-check the closure
    /// body with `p` bound directly to the SoA element projection `(ps, idx)` so only
    /// touched field arrays are loaded/stored.
    pub(super) fn check_soa_mut_iter_access(
        &mut self,
        method: &str,
        list_place: HirPlace,
        idx_local: usize,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != 1 {
            return Err(err(
                format!("`{method}` expects 1 closure argument, got {}", args.len()),
                span,
            ));
        }
        let ExprKind::Closure { params, body, .. } = &args[0].expr.kind else {
            return Err(err(
                if method == "with_mut" {
                    "`with_mut` expects a closure `fn(inout x) { ... }`"
                } else {
                    "`with_ref` expects a closure `fn(x) { ... }`"
                },
                args[0].span,
            ));
        };
        if method == "with_mut" && (params.len() != 1 || !params[0].is_inout) {
            return Err(err(
                "`with_mut` expects a 1-parameter `inout` closure, e.g. `fn(inout x) { ... }`",
                args[0].span,
            ));
        }
        if method == "with_ref" && (params.len() != 1 || params[0].is_inout) {
            return Err(err(
                "`with_ref` expects a 1-parameter `let` closure, e.g. `fn(x) { ... }`",
                args[0].span,
            ));
        }
        let Ty::Struct(list_sid) = list_place.ty else {
            unreachable!()
        };
        let elem_sid = self.mono.structs[list_sid].soa_elem.unwrap();
        let elem_ty = Ty::Struct(elem_sid);
        self.scopes.push(HashMap::new());
        let param_local = self.add_local_with_drop(
            params[0].name.clone(),
            elem_ty,
            method == "with_mut",
            false,
            false,
        );
        self.borrowed[param_local] = true;
        self.soa_elem_bindings.insert(
            param_local,
            (list_place, idx_local, method == "with_mut"),
        );
        let res = self.check_expr(body, expected);
        self.soa_elem_bindings.remove(&param_local);
        self.scopes.pop();
        res
    }
}
