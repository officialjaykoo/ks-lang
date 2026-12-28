use std::collections::HashMap;

use ks_syntax::{Block, Expr, ParamConv, Span};

use crate::comptime::{ComptimeEval, ComptimeVal, NO_BODY};
use crate::hir::*;

use super::mono::{MonoContext, MonoTask};
use super::recover::reported;
use super::{err, FnChecker, SemaError};

/// Drains all pending monomorphization tasks in `mono.worklist` into `mono.functions`.
/// Used both by `check_modules` and on demand before running `ComptimeEval`. A function with an
/// error has no body there; the errors are in `mono.errors` and the result is `reported`.
pub(super) fn drain_worklist(mono: &mut MonoContext<'_>) -> Result<(), SemaError> {
    // Whatever asks for the functions, each is checked only here.
    let modes = (mono.first_error_only, mono.hide_borrowed_moves);
    (mono.first_error_only, mono.hide_borrowed_moves) = (false, false);
    let mut result = Ok(());
    while let Some(task) = mono.worklist.pop_front() {
        let (mod_id, span, from) = (task.mod_id, task.body.block().span, mono.errors.len());
        let outer = std::mem::replace(&mut mono.current_fn, task.mangled_name.clone());
        let outer_id = mono.current_id.replace(task.fn_id);
        let checked = check_function(mono, task);
        mono.current_id = outer_id;
        mono.current_fn = outer;
        if let Err(e) = checked {
            mono.record(mod_id, e);
            mono.failed_at.push((mod_id.checked_sub(1), span));
            result = Err(reported());
        }
        mono.keep_first_instance(from, mod_id, span);
    }
    (mono.first_error_only, mono.hide_borrowed_moves) = modes;
    result
}

fn check_function(mono: &mut MonoContext<'_>, task: MonoTask<'_>) -> Result<(), SemaError> {
    let ret_ty = mono.fn_sigs[task.fn_id].ret_ty.clone();
    let param_sigs = mono.fn_sigs[task.fn_id].params.clone();
    let task_mod = task.mod_id;
    let may_make_io = super::io_params::starts_program(mono, task_mod, &task.body);
    let in_drop = mono.is_drop_body(&task.body);
    let varies = matches!(task.body, super::mono::MonoBody::TraitDefault(_)) || task.subst.keys().any(|k| k != "Self");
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
        loops: Vec::new(),
        moved_by_loop: Default::default(),
        moved_in_defer: Vec::new(),
        moved_unmarked: Default::default(),
        starts_once: false,
        freezes_captures: false,
        may_move_captures: false,
        moved_captures: false,
        may_make_io,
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
        uses_broken: Default::default(),
        broken: Default::default(),
        forgiven: Default::default(),
        read: Vec::new(),
        assigned: Default::default(),
        skips_branch: false,
        varies,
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
        let requires = checker.check_requires(cond, &hir_params)?;
        checker.mono.requires.insert(task.fn_id, requires);
    }
    let body = checker
        .check_block(task.body.block(), Some(&ret_ty))?;
    if never && !super::stmts::hir_block_diverges(&body) {
        let mut e = err(
            format!("function `{}` returns `Never`, but its end can be reached", task.body.name()),
            task.body.block().span,
        );
        e.hint = Some("end it with a call that never returns, `assert(false)` or a `loop` without `break`".into());
        return Err(e);
    }
    if body.ty != ret_ty {
        let mut e = err(
            format!(
                "function `{}` returns `{}`, expected `{}`",
                task.body.name(),
                body.ty.display(&checker.mono.structs, &checker.mono.enums),
                ret_ty.display(&checker.mono.structs, &checker.mono.enums)
            ),
            task.body.block().span,
        );
        if let Some(tail) = &task.body.block().tail {
            checker.text_hint(&mut e, &ret_ty, &body.ty, tail);
        }
        return Err(e);
    }
    if task_mod != super::modules::PRELUDE_MOD {
        checker
            .check_loans(&hir_params, &body, task.body.span())?;
        if checker.mono.access_texts.is_some() {
            let text = checker.access_text(&hir_params, &body, task.body.span());
            checker.mono.access_texts.get_or_insert_default().insert(task.fn_id, text);
        }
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
    Ok(())
}

/// The error of a comptime evaluation. One that ran a function without a body follows from the
/// error in it.
fn eval_error(mono: &MonoContext<'_>, e: SemaError) -> SemaError {
    if e.message != NO_BODY || (mono.failed_bodies.is_empty() && !mono.is_endless) { e } else { reported() }
}

/// Whether evaluating the expression takes no function body: numbers and operators on them.
fn is_arithmetic(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::IntLit(_)
        | HirExprKind::U8Lit(_)
        | HirExprKind::UsizeLit(_)
        | HirExprKind::IntVal(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::CharLit(_) => true,
        HirExprKind::Unary { expr, .. } | HirExprKind::Cast { expr, .. } => is_arithmetic(expr),
        HirExprKind::Binary { lhs, rhs, .. } => is_arithmetic(lhs) && is_arithmetic(rhs),
        _ => false,
    }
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
    // The caller may have more to say about an error.
    let first_error_only = std::mem::replace(&mut mono.first_error_only, true);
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
            loops: Vec::new(),
            moved_by_loop: Default::default(),
            moved_in_defer: Vec::new(),
            moved_unmarked: Default::default(),
            starts_once: false,
            freezes_captures: false,
            may_move_captures: false,
            moved_captures: false,
            may_make_io: false,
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
            uses_broken: Default::default(),
            broken: Default::default(),
            forgiven: Default::default(),
            read: Vec::new(),
            assigned: Default::default(),
            skips_branch: false,
            varies: subst.keys().any(|k| k != "Self"),
        };
        checker.check_expr(expr, expected)
    };
    mono.first_error_only = first_error_only;
    let hir_expr = hir_expr?;
    // Checking the waiting functions here nests them in the one that is being checked, and those
    // that they ask for in them: a deep stack for a chain of generic functions with `4usize * N`.
    if !is_arithmetic(&hir_expr) {
        // An error there is recorded. It matters here only if that function runs.
        let _ = drain_worklist(mono);
    }
    let mut locals = Vec::new();
    let mut eval = ComptimeEval::new(&mono.functions, mod_id.checked_sub(1));
    let val = eval.eval_expr(&hir_expr, &mut locals).map_err(|e| eval_error(mono, e))?;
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
    let first_error_only = std::mem::replace(&mut mono.first_error_only, true);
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
            loops: Vec::new(),
            moved_by_loop: Default::default(),
            moved_in_defer: Vec::new(),
            moved_unmarked: Default::default(),
            starts_once: false,
            freezes_captures: false,
            may_move_captures: false,
            moved_captures: false,
            may_make_io: false,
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
            uses_broken: Default::default(),
            broken: Default::default(),
            forgiven: Default::default(),
            read: Vec::new(),
            assigned: Default::default(),
            skips_branch: false,
            varies: subst.keys().any(|k| k != "Self"),
        };
        checker.check_block(block, expected)
    };
    mono.first_error_only = first_error_only;
    let hir_block = hir_block?;
    let _ = drain_worklist(mono);
    let mut locals = Vec::new();
    let mut eval = ComptimeEval::new(&mono.functions, mod_id.checked_sub(1));
    let val = eval.eval_block(&hir_block, &mut locals).map_err(|e| eval_error(mono, e))?;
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
