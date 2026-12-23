use std::collections::HashMap;

use ks_syntax::{Block, Expr, ParamConv, Span};

use crate::comptime::{ComptimeEval, ComptimeVal};
use crate::hir::*;

use super::mono::MonoContext;
use super::{err, FnChecker, ModuleError, SemaError};

/// Drains all pending monomorphization tasks in `mono.worklist` into `mono.functions`.
/// Used both by `check_modules` and on demand before running `ComptimeEval`.
pub(super) fn drain_worklist(mono: &mut MonoContext<'_>) -> Result<(), ModuleError> {
    let to_mod_err = |mod_id: usize, e: SemaError| ModuleError {
        mod_idx: if mod_id == super::modules::PRELUDE_MOD {
            None
        } else {
            Some(mod_id - 1)
        },
        code: e.code,
        message: e.message,
        hint: e.hint,
        span: e.span,
        fixes: e.fixes,
    };

    while let Some(task) = mono.worklist.pop_front() {
        let ret_ty = mono.fn_sigs[task.fn_id].ret_ty.clone();
        let param_sigs = mono.fn_sigs[task.fn_id].params.clone();
        let task_mod = task.mod_id;
        let may_make_io = super::io_params::starts_program(mono, task_mod, &task.body);
        let in_drop = mono.is_drop_body(&task.body);
        let mut checker = FnChecker {
            mono,
            mod_id: task_mod,
            subst: &task.subst,
            ret_ty: ret_ty.clone(),
            in_defer: false,
            in_unsafe: task.body.is_unsafe(),
            in_relaxed: task.body.is_relaxed(),
            in_runtime_branch: false,
            locals: Vec::new(),
            moved: Vec::new(),
            partial_moved: Vec::new(),
            loop_entry_partial: Vec::new(),
            starts_once: false,
            freezes_captures: false,
            may_move_captures: false,
            moved_captures: false,
            may_make_io,
            loop_breaks: Vec::new(),
            borrowed: Vec::new(),
            region_depth: 0,
            local_decl_region: Vec::new(),
            local_decl_scope: Vec::new(),
            opens_region: false,
            in_drop,
            makes_io: false,
            address_locals: Default::default(),
            scopes: vec![HashMap::new()],
            capture_map: HashMap::new(),
            body_id: 0,
            soa_elem_bindings: HashMap::new(),
            soa_mut_iter_bindings: HashMap::new(),
        };
        // Only non-comptime parameters exist in the runtime HIR signature;
        // `ParamConv::Comptime` parameters are already bound in `task.subst`.
        let runtime_ast_params: Vec<_> = task
            .body
            .params()
            .iter()
            .filter(|p| p.conv != ParamConv::Comptime)
            .collect();
        let mut hir_params = Vec::with_capacity(runtime_ast_params.len());
        for (idx, p) in runtime_ast_params.iter().enumerate() {
            let (conv, ty) = param_sigs[idx].clone();
            let is_param_ptr = matches!(conv, ParamConv::Inout) || ty.is_aggregate();
            let mutable = matches!(conv, ParamConv::Inout | ParamConv::Sink);
            let needs_drop = conv == ParamConv::Sink && checker.mono.ty_needs_drop(&ty);
            let local_id = checker.add_local_with_drop(
                p.name.clone(),
                ty.clone(),
                mutable,
                is_param_ptr,
                needs_drop,
            );
            if matches!(conv, ParamConv::Inout | ParamConv::Let) && !checker.mono.ty_is_copy(&ty) {
                checker.borrowed[local_id] = true;
            }
            hir_params.push(HirParam {
                conv,
                name: p.name.clone(),
                ty,
                local_id,
            });
        }
        let never = ret_ty == Ty::Never;
        let ret_ty = if never { Ty::Unit } else { ret_ty };
        if let Some(cond) = task.body.block().requires() {
            let requires = checker.check_requires(cond, &hir_params).map_err(|e| to_mod_err(task_mod, e))?;
            checker.mono.requires.insert(task.fn_id, requires);
        }
        let body = checker
            .check_block(task.body.block(), Some(&ret_ty))
            .map_err(|e| to_mod_err(task_mod, e))?;
        if never && !super::stmts::hir_block_diverges(&body) {
            let mut e = err(
                format!("function `{}` returns `Never`, but its end can be reached", task.body.name()),
                task.body.block().span,
            );
            e.hint = Some("end it with a call that never returns, `assert(false)` or a `loop` without `break`".into());
            return Err(to_mod_err(task_mod, e));
        }
        if body.ty != ret_ty {
            return Err(to_mod_err(
                task_mod,
                err(
                    format!(
                        "function `{}` returns `{}`, expected `{}`",
                        task.body.name(),
                        body.ty.display(&checker.mono.structs, &checker.mono.enums),
                        ret_ty.display(&checker.mono.structs, &checker.mono.enums)
                    ),
                    task.body.block().span,
                ),
            ));
        }
        if task_mod != super::modules::PRELUDE_MOD {
            checker
                .check_loans(&hir_params, &body, task.body.span())
                .map_err(|e| to_mod_err(task_mod, e))?;
        }
        let is_c_abi = task.export_name.is_some();
        let is_relaxed = task.body.is_relaxed();
        let is_cold = task.body.is_cold();
        let fn_span = task.body.span();
        let mod_idx = if task_mod == super::modules::PRELUDE_MOD {
            None
        } else {
            Some(task_mod - 1)
        };
        let hir_fn = HirFn {
            name: task.mangled_name,
            mod_idx,
            span: fn_span,
            is_test: task.is_test,
            export_name: task.export_name,
            is_c_abi,
            has_shared_ref_param: false,
            relaxed: is_relaxed,
            is_cold,
            params: hir_params,
            ret_ty,
            locals: checker.locals,
            body,
        };
        checker.mono.functions[task.fn_id] = Some(hir_fn);
        if task.fn_id >= checker.mono.fn_is_prelude.len() {
            checker.mono.fn_is_prelude.resize(task.fn_id + 1, false);
        }
        checker.mono.fn_is_prelude[task.fn_id] = task_mod == super::modules::PRELUDE_MOD;
    }
    Ok(())
}

/// Evaluates an expression at compile time using only `subst` (comptime generics/params)
/// and module-level `comptime let` constants.
pub(super) fn eval_comptime_expr(
    mono: &mut MonoContext<'_>,
    mod_id: usize,
    subst: &HashMap<String, Ty>,
    expr: &Expr,
    expected: Option<&Ty>,
) -> Result<(Ty, ComptimeVal), SemaError> {
    let hir_expr = {
        let mut checker = FnChecker {
            mono,
            mod_id,
            subst,
            ret_ty: expected.cloned().unwrap_or(Ty::Unit),
            in_defer: false,
            in_unsafe: false,
        in_relaxed: false,
            in_runtime_branch: false,
            locals: Vec::new(),
            moved: Vec::new(),
            partial_moved: Vec::new(),
            loop_entry_partial: Vec::new(),
            starts_once: false,
            freezes_captures: false,
            may_move_captures: false,
            moved_captures: false,
            may_make_io: false,
            loop_breaks: Vec::new(),
            borrowed: Vec::new(),
            region_depth: 0,
            local_decl_region: Vec::new(),
            local_decl_scope: Vec::new(),
            opens_region: false,
            in_drop: false,
            makes_io: false,
            address_locals: Default::default(),
            scopes: vec![HashMap::new()],
            capture_map: HashMap::new(),
            body_id: 0,
            soa_elem_bindings: HashMap::new(),
            soa_mut_iter_bindings: HashMap::new(),
        };
        checker.check_expr(expr, expected)?
    };
    drain_worklist(mono).map_err(|me| SemaError {
        code: me.code,
        message: me.message,
        hint: me.hint,
        span: me.span,
        fixes: me.fixes,
    })?;
    let mut locals = Vec::new();
    let mut eval = ComptimeEval::new(&mono.functions, &mono.fn_is_prelude);
    let val = eval.eval_expr(&hir_expr, &mut locals)?;
    Ok((hir_expr.ty, val))
}

/// Evaluates a `comptime { ... }` block at compile time.
pub(super) fn eval_comptime_block(
    mono: &mut MonoContext<'_>,
    mod_id: usize,
    subst: &HashMap<String, Ty>,
    block: &Block,
    expected: Option<&Ty>,
) -> Result<(Ty, ComptimeVal), SemaError> {
    let hir_block = {
        let mut checker = FnChecker {
            mono,
            mod_id,
            subst,
            ret_ty: expected.cloned().unwrap_or(Ty::Unit),
            in_defer: false,
            in_unsafe: false,
        in_relaxed: false,
            in_runtime_branch: false,
            locals: Vec::new(),
            moved: Vec::new(),
            partial_moved: Vec::new(),
            loop_entry_partial: Vec::new(),
            starts_once: false,
            freezes_captures: false,
            may_move_captures: false,
            moved_captures: false,
            may_make_io: false,
            loop_breaks: Vec::new(),
            borrowed: Vec::new(),
            region_depth: 0,
            local_decl_region: Vec::new(),
            local_decl_scope: Vec::new(),
            opens_region: false,
            in_drop: false,
            makes_io: false,
            address_locals: Default::default(),
            scopes: vec![HashMap::new()],
            capture_map: HashMap::new(),
            body_id: 0,
            soa_elem_bindings: HashMap::new(),
            soa_mut_iter_bindings: HashMap::new(),
        };
        checker.check_block(block, expected)?
    };
    drain_worklist(mono).map_err(|me| SemaError {
        code: me.code,
        message: me.message,
        hint: me.hint,
        span: me.span,
        fixes: me.fixes,
    })?;
    let mut locals = Vec::new();
    let mut eval = ComptimeEval::new(&mono.functions, &mono.fn_is_prelude);
    let val = eval.eval_block(&hir_block, &mut locals)?;
    Ok((hir_block.ty, val))
}

/// Helper to upgrade `undefined variable` errors during comptime evaluation when the
/// variable exists in the enclosing runtime function scope.
pub(super) fn refine_runtime_var_error(
    checker: &FnChecker<'_, '_>,
    e: SemaError,
    fallback_span: Span,
) -> SemaError {
    if let Some(rest) = e.message.strip_prefix("undefined variable `")
        && let Some(name) = rest.strip_suffix('`')
        && checker.lookup_local(name).is_some()
    {
        return err(
            format!("comptime error: runtime variable `{name}` cannot be used at comptime"),
            e.span,
        );
    }
    let _ = fallback_span;
    e
}
