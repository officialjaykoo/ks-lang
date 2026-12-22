use ks_syntax::{CallArg, Expr, ExprKind, Span};

use crate::hir::*;

use crate::check::modules::{TargetKey, PRELUDE_MOD};
use crate::check::moves::try_expr_root_local;
use crate::access::container_place;
use crate::check::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// `TaskGroup.start(fn() { ... })`
    pub(in crate::check) fn check_task_group_start(
        &mut self,
        base: &Expr,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.mono.uses_par_pool = true;
        if args.len() != 1 {
            return Err(err(
                format!(
                    "`TaskGroup.start` expects 1 closure argument, got {}",
                    args.len()
                ),
                span,
            ));
        }
        if let ExprKind::Closure { captures, .. } = &args[0].expr.kind {
            for cap in captures {
                if cap.mode == ks_syntax::CaptureMode::Inout {
                    return Err(err(
                        format!(
                            "data-race error: `task_group` task cannot mutably capture `&{}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type",
                            cap.name
                        ),
                        cap.span,
                    ));
                }
            }
        } else {
            return Err(err(
                "data-race error: `TaskGroup.start` expects a zero-parameter closure `fn() { ... }`",
                args[0].span,
            ));
        }
        let group_expr = self.check_expr(base, None)?;
        let c_expr = self.check_expr(&args[0].expr, None)?;
        let Ty::Closure(cid) = c_expr.ty else {
            return Err(err(
                "data-race error: `TaskGroup` expects a closure",
                args[0].span,
            ));
        };
        let cls = self.mono.closures[cid].clone();
        if !cls.params.is_empty() {
            return Err(err(
                format!(
                    "data-race error: `task_group` task closure must take 0 parameters, got {}",
                    cls.params.len()
                ),
                args[0].span,
            ));
        }
        if cls.ret_ty != Ty::Unit {
            return Err(err(
                format!(
                    "data-race error: `task_group` task closure must return `()`, found `{}`",
                    cls.ret_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        let group_decl_region = match &group_expr.kind {
            HirExprKind::Place(p) => self.place_decl_region(p),
            _ => self.region_depth,
        };
        let group_decl_scope = match &group_expr.kind {
            HirExprKind::Place(p) => {
                let root = crate::check::moves::place_root_local(p);
                self.local_decl_scope.get(root).copied().unwrap_or(0)
            }
            _ => self.scopes.len(),
        };
        let env_fields = self.mono.structs[cls.env_struct_id].fields.clone();
        let env_inits = match &c_expr.kind {
            HirExprKind::ClosureLit { fields, .. } => fields.as_slice(),
            _ => &[],
        };
        for (idx, (fname, fty)) in env_fields.iter().enumerate() {
            if let Some(init_e) = env_inits.get(idx) {
                if let HirExprKind::AddrOfLocal(lid) = &init_e.kind {
                    let cap_scope = self.local_decl_scope.get(*lid).copied().unwrap_or(0);
                    if cap_scope > group_decl_scope {
                        return Err(err(
                            format!(
                                "data-race error: `task_group` task cannot borrow `{fname}` declared inside the `task_group` or an inner block (it would be dropped before the task finishes; declare `{fname}` outside `task_group` or capture with `move {fname}`)"
                            ),
                            args[0].span,
                        ));
                    }
                }
                let cap_taint = match &init_e.kind {
                    HirExprKind::AddrOfLocal(lid) => {
                        self.local_region_taint.get(*lid).copied().unwrap_or(0)
                    }
                    _ => self.expr_region_taint(init_e),
                };
                if cap_taint > group_decl_region {
                    return Err(err(
                        format!(
                            "region escape: `task_group` declared outside a region cannot capture `{fname}` tied to that inner region"
                        ),
                        args[0].span,
                    ));
                }
            }
            match fty {
                Ty::CapturePtr { mutable: true, .. } => {
                    return Err(err(
                        format!(
                            "data-race error: `task_group` task cannot mutably capture `&{fname}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type"
                        ),
                        args[0].span,
                    ));
                }
                Ty::CapturePtr { mutable: false, ty } => {
                    let is_sync = match ty.as_ref() {
                        Ty::Slice(et) => self.mono.ty_is_sync(et),
                        other => self.mono.ty_is_sync(other),
                    };
                    if !is_sync {
                        return Err(err(
                            format!(
                                "data-race error: captured variable `{fname}` of type `{}` is not `Sync` and cannot be shared across tasks",
                                ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                }
                other => {
                    let ok = match other {
                        Ty::Slice(et) => self.mono.ty_is_sync(et),
                        _ => self.mono.ty_is_sendable(other),
                    };
                    if !ok {
                        return Err(err(
                            format!(
                                "data-race error: captured variable `{fname}` of type `{}` is not `Sendable` and cannot be moved to another task",
                                other.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                }
            }
        }
        Ok(HirExpr {
            kind: HirExprKind::TaskGroupSpawn {
                group_expr: Box::new(group_expr),
                closure_id: cid,
                closure_expr: Box::new(c_expr),
            },
            ty: Ty::Unit,
            span,
        })
    }

    /// Direct in-place mutable access on `MutexGuard[T]` / `RwLockWriteGuard[T]` / `MutElem[T]`:
    /// `g.with_mut(fn(inout x) { ... })` and `m.with_ref(fn(x) { ... })` on `MutElem` —
    /// zero moves, zero copies, zero drops.
    pub(in crate::check) fn check_guard_with_access(
        &mut self,
        base: &Expr,
        sid: usize,
        method: &str,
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
        let lock_root = try_expr_root_local(base, self);
        if method == "with_mut" && self.mono.struct_origin[sid].1 != "MutElem" {
            if let Some(root_lid) = lock_root {
                if !self.locals[root_lid].mutable {
                    return Err(err(
                        format!(
                            "cannot mutate through immutable `{}`; declare the guard with `var`",
                            self.locals[root_lid].name
                        ),
                        base.span,
                    ));
                }
                self.check_not_borrow_locked(self.local_root(root_lid), base.span)?;
            }
        }
        let guard_expr = self.check_expr(base, None)?;
        let inner_ty = self.mono.struct_origin[sid].2[0].clone();
        let ExprKind::Closure {
            captures,
            params,
            ret_ty,
            body,
        } = &args[0].expr.kind
        else {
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
        if let Some(lr) = lock_root {
            self.lock_root(self.local_root(lr));
        }
        let c_res = self.check_closure_with_param_hints(
            captures,
            params,
            ret_ty.as_ref(),
            body,
            &[inner_ty],
            expected,
            args[0].span,
        );
        if let Some(lr) = lock_root {
            self.unlock_root(self.local_root(lr));
        }
        let c_expr = c_res?;
        let Ty::Closure(cid) = c_expr.ty else {
            unreachable!()
        };
        self.check_container_access(
            container_place(&guard_expr),
            &c_expr.ty,
            method == "with_mut",
            span,
        )?;
        let ret_t = self.mono.closures[cid].ret_ty.clone();
        Ok(HirExpr {
            kind: HirExprKind::GuardWithMut {
                guard_expr: Box::new(guard_expr),
                closure_id: cid,
                closure_expr: Box::new(c_expr),
            },
            ty: ret_t,
            span,
        })
    }

    /// `ThreadScope.spawn(fn() { ... })`
    pub(in crate::check) fn check_thread_scope_spawn(
        &mut self,
        base: &Expr,
        recv_ty: &Ty,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != 1 {
            return Err(err(
                format!(
                    "`ThreadScope.spawn` expects 1 closure argument, got {}",
                    args.len()
                ),
                span,
            ));
        }
        if let ExprKind::Closure { captures, .. } = &args[0].expr.kind {
            for cap in captures {
                if cap.mode == ks_syntax::CaptureMode::Inout {
                    return Err(err(
                        format!(
                            "data-race error: scoped thread cannot mutably capture `&{}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type",
                            cap.name
                        ),
                        cap.span,
                    ));
                }
            }
        } else {
            return Err(err(
                "data-race error: `ThreadScope.spawn` expects a zero-parameter closure `fn() { ... }`",
                args[0].span,
            ));
        }
        let scope_expr = self.check_expr(base, None)?;
        let tk = TargetKey::Named(PRELUDE_MOD, "ThreadScope".into());
        let (push_fn_id, _) = self
            .mono
            .instantiate_inherent_method(
                PRELUDE_MOD,
                &tk,
                recv_ty,
                Vec::new(),
                "__push_handle",
                Vec::new(),
                span,
            )?
            .ok_or_else(|| err("internal error: missing ThreadScope.__push_handle", span))?;
        let c_expr = self.check_expr(&args[0].expr, None)?;
        let Ty::Closure(cid) = c_expr.ty else {
            return Err(err(
                "data-race error: `ThreadScope.spawn` expects a closure",
                args[0].span,
            ));
        };
        let cls = self.mono.closures[cid].clone();
        if !cls.params.is_empty() {
            return Err(err(
                format!(
                    "data-race error: `ThreadScope.spawn` closure must take 0 parameters, got {}",
                    cls.params.len()
                ),
                args[0].span,
            ));
        }
        if cls.ret_ty != Ty::Unit {
            return Err(err(
                format!(
                    "data-race error: `ThreadScope.spawn` closure must return `()`, found `{}`",
                    cls.ret_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        let scope_decl_region = match &scope_expr.kind {
            HirExprKind::Place(p) => self.place_decl_region(p),
            _ => self.region_depth,
        };
        let scope_decl_scope = match &scope_expr.kind {
            HirExprKind::Place(p) => {
                let root = crate::check::moves::place_root_local(p);
                self.local_decl_scope.get(root).copied().unwrap_or(0)
            }
            _ => self.scopes.len(),
        };
        let env_fields = self.mono.structs[cls.env_struct_id].fields.clone();
        let env_inits = match &c_expr.kind {
            HirExprKind::ClosureLit { fields, .. } => fields.as_slice(),
            _ => &[],
        };
        for (idx, (fname, fty)) in env_fields.iter().enumerate() {
            if let Some(init_e) = env_inits.get(idx) {
                if let HirExprKind::AddrOfLocal(lid) = &init_e.kind {
                    let cap_scope = self.local_decl_scope.get(*lid).copied().unwrap_or(0);
                    if cap_scope > scope_decl_scope {
                        return Err(err(
                            format!(
                                "data-race error: scoped thread cannot borrow `{fname}` declared inside `thread_scope` or an inner block (it would be dropped before the thread joins; declare `{fname}` outside `thread_scope` or capture with `move {fname}`)"
                            ),
                            args[0].span,
                        ));
                    }
                }
                let cap_taint = match &init_e.kind {
                    HirExprKind::AddrOfLocal(lid) => {
                        self.local_region_taint.get(*lid).copied().unwrap_or(0)
                    }
                    _ => self.expr_region_taint(init_e),
                };
                if cap_taint > scope_decl_region {
                    return Err(err(
                        format!(
                            "region escape: `thread_scope` declared outside a region cannot capture `{fname}` tied to that inner region"
                        ),
                        args[0].span,
                    ));
                }
            }
            match fty {
                Ty::CapturePtr { mutable: true, .. } => {
                    return Err(err(
                        format!(
                            "data-race error: scoped thread cannot mutably capture `&{fname}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type"
                        ),
                        args[0].span,
                    ));
                }
                Ty::CapturePtr { mutable: false, ty } => {
                    let is_sync = match ty.as_ref() {
                        Ty::Slice(et) => self.mono.ty_is_sync(et),
                        other => self.mono.ty_is_sync(other),
                    };
                    if !is_sync {
                        return Err(err(
                            format!(
                                "data-race error: captured variable `{fname}` of type `{}` is not `Sync` and cannot be shared across threads",
                                ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                }
                other => {
                    let ok = match other {
                        Ty::Slice(et) => self.mono.ty_is_sync(et),
                        _ => self.mono.ty_is_sendable(other),
                    };
                    if !ok {
                        return Err(err(
                            format!(
                                "data-race error: captured variable `{fname}` of type `{}` is not `Sendable` and cannot be moved to another thread",
                                other.display(&self.mono.structs, &self.mono.enums)
                            ),
                            args[0].span,
                        ));
                    }
                }
            }
        }
        Ok(HirExpr {
            kind: HirExprKind::ScopeSpawn {
                scope_expr: Box::new(scope_expr),
                push_fn_id,
                closure_id: cid,
                closure_expr: Box::new(c_expr),
            },
            ty: Ty::Unit,
            span,
        })
    }
}
