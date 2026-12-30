use std::collections::{HashMap, HashSet};

use ks_syntax::{
    FnMarks,
    Block, CallArg, CaptureMode, ClosureCapture, ClosureParam, Expr, ExprKind, ParamConv, Pattern,
    PatternKind, Span, Stmt, StmtKind, TypeArg, TypeExpr,
};

use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::moves::{place_root_local, CaptureRoot};
use super::{err, FnChecker, FnSig, SemaError};

#[derive(Debug, Clone)]
pub(super) struct CaptureBinding {
    pub(super) field_idx: usize,
    pub(super) ty: Ty,
    pub(super) is_ptr: bool,
    pub(super) mutable: bool,
    pub(super) holds_address: bool,
    /// The outer value for a by-reference capture, or this closure's own field for a copy/move.
    pub(super) root: CaptureRoot,
}

pub(super) enum CapSource {
    Local(usize),
    Parent(CaptureBinding),
}

pub(super) enum CaptureKind {
    Inout,
    /// Taken into the closure: moved, or copied if `copies`.
    Move { copies: bool },
    LetRef,
    LetCopy,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_closure(
        &mut self,
        captures: &[ClosureCapture],
        params: &[ClosureParam],
        ret_ty_ast: Option<&TypeExpr>,
        body: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        // Several threads may call it at the same time.
        self.freezes_captures = matches!(expected, Some(Ty::BoxedFn { marks, .. }) if marks.sync);
        let (exp_params, exp_ret): (Option<&[Ty]>, Option<&Ty>) = match expected {
            Some(Ty::FnSig { params, ret }) | Some(Ty::BoxedFn { params, ret, .. }) => {
                (Some(params.as_slice()), Some(ret.as_ref()))
            }
            _ => (None, None),
        };
        self.check_closure_with_param_hints(
            captures,
            params,
            ret_ty_ast,
            body,
            exp_params.unwrap_or(&[]),
            exp_ret,
            span,
        )
    }

    /// What `&x` or `move x` in a capture list takes, and from where.
    pub(super) fn check_capture(&mut self, cap: &ClosureCapture) -> Result<(CapSource, Ty, CaptureKind), SemaError> {
        if let Some(outer_id) = self.lookup_local(&cap.name) {
            if self.broken.contains(&outer_id) {
                return Err(super::recover::reported());
            }
            self.check_has_place(outer_id, cap.span)?;
            self.check_not_moved(outer_id, cap.span)?;
            let var_ty = self.locals[outer_id].ty.clone();
            let kind = match cap.mode {
                CaptureMode::Inout => {
                    if !self.locals[outer_id].mutable {
                        return Err(err(
                            format!(
                                "cannot capture immutable `{}` by `&` (declare it with `var`)",
                                cap.name
                            ),
                            cap.span,
                        ));
                    }
                    CaptureKind::Inout
                }
                CaptureMode::Move => {
                    self.check_can_move(outer_id, cap.span)?;
                    // `move` is also how a closure gets its own copy of a `Copy` value.
                    CaptureKind::Move { copies: self.mono.ty_is_copy(&var_ty) && !self.is_exclusive(&var_ty) }
                }
            };
            Ok((CapSource::Local(outer_id), var_ty, kind))
        } else if let Some(parent_cb) = self.capture_map.get(&cap.name).cloned() {
            let var_ty = parent_cb.ty.clone();
            let kind = match cap.mode {
                CaptureMode::Inout => {
                    if !parent_cb.mutable && !parent_cb.is_ptr && self.mono.closures[self.body_id - 1].is_frozen {
                        return Err(self.frozen_capture_error(&cap.name, cap.span));
                    }
                    if !parent_cb.mutable {
                        return Err(err(
                            format!(
                                "cannot capture immutable `{}` by `&` (declare it with `var`)",
                                cap.name
                            ),
                            cap.span,
                        ));
                    }
                    CaptureKind::Inout
                }
                CaptureMode::Move => {
                    if parent_cb.is_ptr {
                        return Err(err(
                            format!("cannot move out of borrowed capture `{}`", cap.name),
                            cap.span,
                        ));
                    }
                    if !self.mono.ty_is_copy(&var_ty) {
                        let e = err(
                            format!(
                                "cannot move non-Copy captured value `{}` out of enclosing closure; call `.clone()`",
                                cap.name
                            ),
                            cap.span,
                        );
                        return Err(self.or_derive_copy(e, &var_ty));
                    }
                    CaptureKind::Move { copies: true }
                }
            };
            Ok((CapSource::Parent(parent_cb), var_ty, kind))
        } else {
            Err(err(
                format!("undefined variable `{}` in closure capture list", cap.name),
                cap.span,
            ))
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_closure_with_param_hints(
        &mut self,
        captures: &[ClosureCapture],
        params: &[ClosureParam],
        ret_ty_ast: Option<&TypeExpr>,
        body: &Expr,
        exp_params: &[Ty],
        exp_ret: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let starts_once = std::mem::take(&mut self.starts_once);
        let is_frozen = std::mem::take(&mut self.freezes_captures);
        // 1. Resolve closure parameter types (explicit annotation or inferred from expected fn type).
        let mut param_tys = Vec::with_capacity(params.len());
        for (i, p) in params.iter().enumerate() {
            let pty = if let Some(t) = &p.ty {
                let written = self.mono.resolve_type(self.mod_id, t, self.subst)?;
                match exp_params.get(i) {
                    Some(ep) if self.mono.written_ty(ep) == written => ep.clone(),
                    _ => written,
                }
            } else if let Some(ep) = exp_params.get(i) {
                ep.clone()
            } else {
                return Err(err(
                    format!(
                        "closure parameter `{}` requires a type annotation in KS-Lang",
                        p.name
                    ),
                    p.span,
                ));
            };
            param_tys.push(pty);
        }

        let explicit_ret = match ret_ty_ast {
            Some(t) => Some(self.mono.resolve_type(self.mod_id, t, self.subst)?),
            None => exp_ret.cloned(),
        };

        super::items::check_names("parameter", params.iter().map(|p| (p.name.as_str(), p.span)))?;

        // 2. Collect free variables referenced in the closure body.
        let mut bound: HashSet<String> = params.iter().map(|p| p.name.clone()).collect();
        let mut free_vars: Vec<String> = Vec::new();
        collect_free_vars_expr(body, &mut bound, &mut free_vars);

        // 3. Classify explicit captures (`&x`, `move x`) and implicit `let` captures.
        let mut explicit_map: HashMap<String, (CaptureMode, Span)> = HashMap::new();
        for cap in captures {
            if explicit_map.contains_key(&cap.name) {
                return Err(err(
                    format!("duplicate capture `{}` in closure", cap.name),
                    cap.span,
                ));
            }
            explicit_map.insert(cap.name.clone(), (cap.mode, cap.span));
        }

        let mut cap_specs: Vec<(String, CapSource, Ty, CaptureKind, Span)> = Vec::new();
        let mut seen_caps: HashSet<String> = HashSet::new();

        // Explicit captures first (preserves declaration order).
        for cap in captures {
            let (src, ty, kind) = self.check_capture(cap)?;
            seen_caps.insert(cap.name.clone());
            cap_specs.push((cap.name.clone(), src, ty, kind, cap.span));
        }

        // Implicit read-only (`let`) captures for any remaining outer locals or parent captures used in the body.
        for name in free_vars {
            if seen_caps.contains(&name) {
                continue;
            }
            if let Some(outer_id) = self.lookup_local(&name) {
                if self.broken.contains(&outer_id) {
                    return Err(super::recover::reported());
                }
                self.check_has_place(outer_id, span)?;
                self.check_not_moved(outer_id, span)?;
                let var_ty = self.locals[outer_id].ty.clone();
                let kind = if self.mono.ty_is_copy(&var_ty) && !var_ty.is_aggregate() {
                    CaptureKind::LetCopy
                } else {
                    CaptureKind::LetRef
                };
                seen_caps.insert(name.clone());
                cap_specs.push((name, CapSource::Local(outer_id), var_ty, kind, span));
            } else if let Some(parent_cb) = self.capture_map.get(&name).cloned() {
                let var_ty = parent_cb.ty.clone();
                let kind = if parent_cb.is_ptr {
                    CaptureKind::LetRef
                } else if self.mono.ty_is_copy(&var_ty) {
                    CaptureKind::LetCopy
                } else {
                    let e = err(
                        format!(
                            "cannot capture non-Copy value `{name}` from enclosing closure; call `.clone()` or pass it as a parameter"
                        ),
                        span,
                    );
                    return Err(self.or_derive_copy(e, &var_ty));
                };
                seen_caps.insert(name.clone());
                cap_specs.push((name, CapSource::Parent(parent_cb), var_ty, kind, span));
            }
        }

        // 4. Build the anonymous environment struct and field initializer expressions.
        let closure_id = self.mono.closures.len();
        let mut env_fields: Vec<(String, Ty)> = Vec::new();
        let mut init_exprs: Vec<HirExpr> = Vec::new();
        let mut capture_map: HashMap<String, CaptureBinding> = HashMap::new();
        let mut is_non_escaping = false;
        let mut holds_str = false;
        let mut copied = Vec::new();

        for (field_idx, (name, src, var_ty, kind, cspan)) in cap_specs.into_iter().enumerate() {
            if self.mono.ty_holds_view(&var_ty) {
                holds_str = true;
                is_non_escaping |= !self.mono.ty_owns_only_strs(&var_ty) || self.mod_id == PRELUDE_MOD;
            }
            let src_root = match &src {
                CapSource::Local(outer_id) => self.local_root(*outer_id),
                CapSource::Parent(pcb) => pcb.root,
            };
            let root = match kind {
                CaptureKind::Inout | CaptureKind::LetRef => src_root,
                CaptureKind::LetCopy | CaptureKind::Move { .. } => CaptureRoot::EnvField {
                    body: closure_id + 1,
                    field: field_idx,
                },
            };
            let moved = matches!(kind, CaptureKind::Move { .. });
            match (src, kind) {
                (CapSource::Local(outer_id), CaptureKind::Inout) => {
                    is_non_escaping = true;
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(var_ty.clone()),
                        mutable: true,
                    };
                    env_fields.push((name.clone(), ptr_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: HirExprKind::AddrOfLocal(outer_id),
                        ty: ptr_ty,
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: true,
                            mutable: true,
                            holds_address: self.address_locals.contains(&outer_id),
                            root,
                        },
                    );
                }
                (CapSource::Parent(pcb), CaptureKind::Inout) => {
                    is_non_escaping = true;
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(var_ty.clone()),
                        mutable: true,
                    };
                    let env_local_ty = self.locals[0].ty.clone();
                    env_fields.push((name.clone(), ptr_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Field {
                                base: Box::new(HirPlace {
                                    kind: HirPlaceKind::Local(0),
                                    ty: env_local_ty,
                                    span: cspan,
                                }),
                                field_idx: pcb.field_idx,
                            },
                            ty: ptr_ty.clone(),
                            span: cspan,
                        }),
                        ty: ptr_ty,
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: true,
                            mutable: true,
                            holds_address: pcb.holds_address,
                            root,
                        },
                    );
                }
                (CapSource::Local(outer_id), CaptureKind::LetRef) => {
                    is_non_escaping = true;
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(var_ty.clone()),
                        mutable: false,
                    };
                    env_fields.push((name.clone(), ptr_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: HirExprKind::AddrOfLocal(outer_id),
                        ty: ptr_ty,
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: true,
                            mutable: false,
                            holds_address: self.address_locals.contains(&outer_id),
                            root,
                        },
                    );
                }
                (CapSource::Parent(pcb), CaptureKind::LetRef) => {
                    is_non_escaping = true;
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(var_ty.clone()),
                        mutable: false,
                    };
                    let env_local_ty = self.locals[0].ty.clone();
                    env_fields.push((name.clone(), ptr_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Field {
                                base: Box::new(HirPlace {
                                    kind: HirPlaceKind::Local(0),
                                    ty: env_local_ty,
                                    span: cspan,
                                }),
                                field_idx: pcb.field_idx,
                            },
                            ty: ptr_ty.clone(),
                            span: cspan,
                        }),
                        ty: ptr_ty,
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: true,
                            mutable: false,
                            holds_address: pcb.holds_address,
                            root,
                        },
                    );
                }
                (CapSource::Local(outer_id), CaptureKind::LetCopy) => {
                    // Per SPEC §11.3 & §11.5, implicit outer captures are borrows (non-escaping).
                    is_non_escaping = true;
                    copied.push(outer_id);
                    env_fields.push((name.clone(), var_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Local(outer_id),
                            ty: var_ty.clone(),
                            span: cspan,
                        }),
                        ty: var_ty.clone(),
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: false,
                            mutable: false,
                            holds_address: self.address_locals.contains(&outer_id),
                            root,
                        },
                    );
                }
                (CapSource::Parent(pcb), CaptureKind::LetCopy | CaptureKind::Move { .. }) => {
                    is_non_escaping |= !moved;
                    let env_local_ty = self.locals[0].ty.clone();
                    env_fields.push((name.clone(), var_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Field {
                                base: Box::new(HirPlace {
                                    kind: HirPlaceKind::Local(0),
                                    ty: env_local_ty,
                                    span: cspan,
                                }),
                                field_idx: pcb.field_idx,
                            },
                            ty: var_ty.clone(),
                            span: cspan,
                        }),
                        ty: var_ty.clone(),
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: false,
                            mutable: moved && !is_frozen,
                            holds_address: pcb.holds_address,
                            root,
                        },
                    );
                }
                (CapSource::Local(outer_id), CaptureKind::Move { copies }) => {
                    let source = if copies {
                        let kind = HirPlaceKind::Local(outer_id);
                        HirExprKind::Place(HirPlace { kind, ty: var_ty.clone(), span: cspan })
                    } else {
                        self.mark_moved(outer_id);
                        HirExprKind::MoveLocal(outer_id)
                    };
                    env_fields.push((name.clone(), var_ty.clone()));
                    init_exprs.push(HirExpr {
                        kind: source,
                        ty: var_ty.clone(),
                        span: cspan,
                    });
                    capture_map.insert(
                        name,
                        CaptureBinding {
                            field_idx,
                            ty: var_ty,
                            is_ptr: false,
                            mutable: !is_frozen,
                            holds_address: self.address_locals.contains(&outer_id),
                            root,
                        },
                    );
                }
            }
        }

        // Empty structs get a dummy u8 field so LLVM struct layout is always non-empty.
        if env_fields.is_empty() {
            env_fields.push(("_dummy".into(), Ty::U8));
            init_exprs.push(HirExpr {
                kind: HirExprKind::U8Lit(0),
                ty: Ty::U8,
                span,
            });
        }

        let env_struct_id = self.mono.structs.len();
        let label = self.mono.label();
        let env_name = format!("__ClosureEnv_{label}");
        self.mono.structs.push(HirStruct {
            name: env_name.clone(),
            shown: env_name.clone(),
            fields: env_fields,
            is_repr_c: false,
            is_soa: false,
            soa_elem: None,
            align: None,
            lang: None,
            flags: TypeFlags::default(),
        });
        self.mono
            .struct_origin
            .push((PRELUDE_MOD, env_name, Vec::new()));

        let call_fn_id = self.mono.fn_sigs.len();
        let fn_name = format!("__closure_{label}");
        let mut sig_params = Vec::with_capacity(param_tys.len() + 1);
        sig_params.push((ParamConv::Inout, Ty::Struct(env_struct_id)));
        for (p, pt) in params.iter().zip(param_tys.iter()) {
            let conv = if p.is_inout { ParamConv::Inout } else { ParamConv::Let };
            sig_params.push((conv, pt.clone()));
        }
        let provisional_ret = explicit_ret.clone().unwrap_or(Ty::Unit);
        self.mono.fn_sigs.push(FnSig {
            params: sig_params,
            ret_ty: provisional_ret.clone(),
        });
        self.mono.functions.push(None);
        self.mono.closures_hold_str |= holds_str;
        self.mono.closures.push(HirClosure {
            makes_io: false,
            copied,
            env_struct_id,
            call_fn_id,
            params: param_tys.clone(),
            ret_ty: provisional_ret,
            is_non_escaping,
            is_frozen,
            holds_str,
        });
        self.mono.closure_captures.push(captures_by_field(&capture_map));
        self.mono.closure_regions.push(Vec::new());
        self.mono.closure_labels.push(label);

        // 5. Type-check the closure body in a child FnChecker.
        let mut child = FnChecker {
            mono: self.mono,
            mod_id: self.mod_id,
            subst: self.subst,
            ret_ty: explicit_ret.clone().unwrap_or(Ty::Unit),
            in_defer: false,
            in_unsafe: self.in_unsafe,
            in_relaxed: self.in_relaxed,
            in_runtime_branch: false,
            locals: Vec::new(),
            moved: Vec::new(),
            partial_moved: Vec::new(),
            loops: Vec::new(),
            moved_by_loop: HashSet::new(),
            moved_in_defer: Vec::new(),
            moved_unmarked: Default::default(),
            starts_once: false,
            freezes_captures: false,
            may_make_io: self.may_make_io,
            borrowed: Vec::new(),
            region_depth: self.region_depth,
            local_decl_region: Vec::new(),
            local_decl_scope: Vec::new(),
            opens_region: false,
            in_drop: self.in_drop,
            makes_io: false,
            address_locals: Default::default(),
            scopes: vec![HashMap::new()],
            capture_map,
            body_id: closure_id + 1,
            soa_elem_bindings: HashMap::new(),
            soa_mut_iter_bindings: HashMap::new(),
            in_place: None,
            uses_broken: Default::default(),
            broken: Default::default(),
            forgiven: Default::default(),
            read: Vec::new(),
            assigned: Default::default(),
            skips_branch: false,
            gone: false,
            varies: self.varies,
        };
        let mut hir_params = Vec::with_capacity(params.len() + 1);
        let env_local = child.add_local_with_drop(
            "__env".into(),
            Ty::Struct(env_struct_id),
            true,
            true,
            false,
        );
        hir_params.push(HirParam {
            conv: ParamConv::Inout,
            name: "__env".into(),
            ty: Ty::Struct(env_struct_id),
            local_id: env_local,
        });
        for (p, pty) in params.iter().zip(param_tys.iter()) {
            let conv = if p.is_inout { ParamConv::Inout } else { ParamConv::Let };
            let is_param_ptr = p.is_inout || pty.is_aggregate();
            let lid =
                child.add_local_with_drop(p.name.clone(), pty.clone(), p.is_inout, is_param_ptr, false);
            if !child.mono.ty_is_copy(pty) {
                child.borrowed[lid] = true;
            }
            hir_params.push(HirParam {
                conv,
                name: p.name.clone(),
                ty: pty.clone(),
                local_id: lid,
            });
        }

        // One that is started once owns what it takes: these are variables of its own, which it may give away.
        let mut own: Vec<(String, CaptureBinding)> = child
            .capture_map
            .iter()
            .filter(|(_, c)| starts_once && !c.is_ptr && !child.mono.ty_is_copy(&c.ty))
            .map(|(name, c)| (name.clone(), c.clone()))
            .collect();
        own.sort_by_key(|(_, c)| c.field_idx);
        let mut stmts = Vec::with_capacity(own.len());
        for (name, c) in own {
            child.capture_map.remove(&name);
            let needs_drop = child.mono.ty_needs_drop(&c.ty);
            let local_id = child.add_local_with_drop(name, c.ty.clone(), c.mutable, false, needs_drop);
            child.read[local_id].set(true);
            if c.holds_address {
                child.address_locals.insert(local_id);
            }
            let env = HirPlace { kind: HirPlaceKind::Local(env_local), ty: Ty::Struct(env_struct_id), span };
            let field = HirPlace { kind: HirPlaceKind::Field { base: Box::new(env), field_idx: c.field_idx }, ty: c.ty.clone(), span };
            let value = HirExpr { kind: HirExprKind::MoveField(field), ty: c.ty, span };
            stmts.push(HirStmt::Let { local_id, value });
        }

        let checked_body = child.check_expr(body, explicit_ret.as_ref())?;
        let checked_body = child.consume_if_non_copy(checked_body)?;
        let actual_ret = checked_body.ty.clone();
        if let Some(exp) = &explicit_ret
            && &actual_ret != exp
        {
            return Err(err(
                format!(
                    "closure returns `{}`, expected `{}`",
                    actual_ret.display(&child.mono.structs, &child.mono.enums),
                    exp.display(&child.mono.structs, &child.mono.enums)
                ),
                body.span,
            ));
        }

        let body_block = HirBlock {
            stmts,
            tail: Some(Box::new(checked_body)),
            ty: actual_ret.clone(),
            partial_drops: child.snapshot_partial_drops(),
        };
        let makes_io = child.makes_io;
        // Captured places that the body may have stored an address in.
        let stores_address: Vec<usize> =
            child.capture_map.values().filter(|c| c.is_ptr && c.mutable && c.holds_address).map(|c| c.field_idx).collect();
        let child_locals = child.locals;
        let child_regions = child.local_decl_region;
        self.opens_region |= child.opens_region;
        self.makes_io |= makes_io;
        self.mono.closures[closure_id].makes_io = makes_io;
        for field in stores_address {
            self.mark_captured(&init_exprs[field]);
        }
        self.mono.closure_regions[closure_id] = child_regions;
        self.mono.fn_sigs[call_fn_id].ret_ty = actual_ret.clone();
        self.mono.closures[closure_id].ret_ty = actual_ret;
        self.mono.fn_sigs[call_fn_id].params[0].0 = hir_params[0].conv;
        self.mono.functions[call_fn_id] = Some(HirFn {
            name: fn_name,
            is_test: false,
            export_name: None,
            is_c_abi: false,
            has_shared_ref_param: false,
            relaxed: self.in_relaxed,
            is_cold: false,
            mod_idx: if self.mod_id == super::modules::PRELUDE_MOD {
                None
            } else {
                Some(self.mod_id - 1)
            },
            span,
            params: hir_params,
            ret_ty: self.mono.closures[closure_id].ret_ty.clone(),
            locals: child_locals,
            body: body_block,
        });

        Ok(HirExpr {
            kind: HirExprKind::ClosureLit {
                closure_id,
                fields: init_exprs,
            },
            ty: Ty::Closure(closure_id),
            span,
        })
    }

    /// Calls a local variable or captured variable of callable type (`Closure`, `FnItem`, `BoxedFn`).
    pub(super) fn try_check_callable_var(
        &mut self,
        callee: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        let place_opt = if let Some(lid) = self.lookup_local(callee) {
            self.check_not_moved(lid, span)?;
            Some(HirPlace {
                kind: HirPlaceKind::Local(lid),
                ty: self.locals[lid].ty.clone(),
                span,
            })
        } else {
            self.lookup_capture_place(callee, span)
        };
        let Some(mut place) = place_opt else {
            return Ok(None);
        };
        // The element that a container lends is the function itself, not the pointer to it.
        if let Ty::CapturePtr { ty, .. } = place.ty.clone() {
            place = HirPlace { kind: HirPlaceKind::DerefCapture(Box::new(place)), ty: *ty, span };
        }
        self.try_call_place(callee, place, args, span)
    }

    /// `place[i]`, if the call `place[i](..)` calls an element: a list, array or slice takes no type
    /// arguments.
    pub(super) fn called_element(&mut self, place: Expr, type_args: &[TypeArg]) -> Result<Option<Expr>, SemaError> {
        let [arg] = type_args else {
            return Ok(None);
        };
        if let ExprKind::Ident(name) = &place.kind
            && self.lookup_local(name).is_none()
            && !self.capture_map.contains_key(name)
        {
            return Ok(None);
        }
        let ty = self.peek_expr_type(&place)?;
        let has_elements = matches!(ty, Ty::Array { .. } | Ty::Slice(_) | Ty::SliceMut(_)) || self.mono.list_elem_ty(&ty).is_some();
        let index = arg.as_index().filter(|_| has_elements);
        if index.is_some() {
            self.mono.read_type_args(type_args);
        }
        let span = place.span;
        Ok(index.map(|i| Expr { kind: ExprKind::Index { base: Box::new(place), index: Box::new(i) }, span }))
    }

    /// Calls the value of `callee`: `fs[i](x)`. A new value, as in `make()(x)`, gets a variable of
    /// its own for the call: `{ var f = make(); f(x) }`.
    pub(super) fn check_call_value(&mut self, callee: &Expr, args: &[CallArg], span: Span) -> Result<HirExpr, SemaError> {
        let is_place = !matches!(callee.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::CallValue { .. })
            || self.is_call_place(callee)?;
        if !is_place {
            let expr = |kind| Expr { kind, span };
            let name = "__callee".to_string();
            let call = ExprKind::CallValue { callee: Box::new(expr(ExprKind::Ident(name.clone()))), args: args.to_vec() };
            let binding = StmtKind::Binding { mutable: true, name, ty: None, value: callee.clone() };
            let block = Block {
                stmts: vec![Stmt { kind: binding, span: callee.span }],
                tail: Some(Box::new(expr(call))),
                span,
            };
            return self.check_expr(&expr(ExprKind::Block(block)), None);
        }
        let place = self.check_place(callee)?;
        let ty = place.ty.clone();
        let Some(call) = self.try_call_place("fn value", place, args, span)? else {
            let ty = ty.display(&self.mono.structs, &self.mono.enums);
            return Err(err(format!("cannot call a value of type `{ty}`"), span));
        };
        Ok(call)
    }

    /// Calls a place (local, capture, or struct field like `self.f`) if its type is callable.
    pub(super) fn try_call_place(
        &mut self,
        name: &str,
        place: HirPlace,
        args: &[CallArg],
        span: Span,
    ) -> Result<Option<HirExpr>, SemaError> {
        match place.ty.clone() {
            Ty::Closure(cid) => {
                let call_fid = self.mono.closures[cid].call_fn_id;
                let sig = self.mono.fn_sigs[call_fid].clone();
                let rest_params = sig.params[1..].to_vec();
                let ret_ty = sig.ret_ty;
                let dummy = self.check_call_with_sig(
                    name,
                    HirCallee::Fn(call_fid),
                    &rest_params,
                    ret_ty.clone(),
                    args,
                    span,
                )?;
                let mut all_args = vec![HirArg::Inout(place)];
                if let HirExprKind::Call {
                    args: mut rest_hir, ..
                } = dummy.kind
                {
                    all_args.append(&mut rest_hir);
                }
                Ok(Some(HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(call_fid),
                        args: all_args,
                    },
                    ty: ret_ty,
                    span,
                }))
            }
            Ty::FnItem(fid) => {
                let sig = self.mono.fn_sigs[fid].clone();
                let call = self.check_call_with_sig(
                    name,
                    HirCallee::Fn(fid),
                    &sig.params,
                    sig.ret_ty,
                    args,
                    span,
                )?;
                if !runs_something(&place) {
                    return Ok(Some(call));
                }
                // The function is known from the type, but the index must still be checked.
                let (ty, place_span) = (place.ty.clone(), place.span);
                let local_id = self.add_local("__fn".into(), ty.clone(), false, false);
                let read = HirExpr { kind: HirExprKind::Place(place), ty, span: place_span };
                let ty = call.ty.clone();
                let block = HirBlock {
                    stmts: vec![HirStmt::Let { local_id, value: read }],
                    tail: Some(Box::new(call)),
                    ty: ty.clone(),
                    partial_drops: Vec::new(),
                };
                Ok(Some(HirExpr { kind: HirExprKind::Block(block), ty, span }))
            }
            Ty::BoxedFn { params, ret, .. } => {
                if args.len() != params.len() {
                    return Err(err(
                        format!(
                            "`{name}` expects {} argument(s), got {}",
                            params.len(),
                            args.len()
                        ),
                        span,
                    ));
                }
                let mut hir_args = Vec::with_capacity(args.len());
                for (arg, pty) in args.iter().zip(params.iter()) {
                    let v = self.check_expr(&arg.expr, Some(pty))?;
                    if &v.ty != pty {
                        return Err(self.mismatch("argument type mismatch", pty, &v.ty, &arg.expr, arg.span));
                    }
                    hir_args.push(v);
                }
                let callee_expr = HirExpr {
                    span: place.span,
                    ty: place.ty.clone(),
                    kind: HirExprKind::Place(place),
                };
                Ok(Some(HirExpr {
                    kind: HirExprKind::CallBoxedFn {
                        callee: Box::new(callee_expr),
                        args: hir_args,
                    },
                    ty: *ret,
                    span,
                }))
            }
            _ => Ok(None),
        }
    }

    pub(super) fn lookup_capture_place(&self, name: &str, span: Span) -> Option<HirPlace> {
        let cap = self.capture_map.get(name)?;
        let env_ty = self.locals[0].ty.clone();
        let field_ty = if cap.is_ptr {
            Ty::CapturePtr {
                ty: Box::new(cap.ty.clone()),
                mutable: cap.mutable,
            }
        } else {
            cap.ty.clone()
        };
        let field_place = HirPlace {
            kind: HirPlaceKind::Field {
                base: Box::new(HirPlace {
                    kind: HirPlaceKind::Local(0),
                    ty: env_ty,
                    span,
                }),
                field_idx: cap.field_idx,
            },
            ty: field_ty,
            span,
        };
        if cap.is_ptr {
            Some(HirPlace {
                kind: HirPlaceKind::DerefCapture(Box::new(field_place)),
                ty: cap.ty.clone(),
                span,
            })
        } else {
            Some(field_place)
        }
    }

    pub(super) fn place_is_mutable(&self, place: &HirPlace) -> bool {
        match &place.kind {
            HirPlaceKind::DerefCapture(inner) => match &inner.ty {
                Ty::CapturePtr { mutable, .. } => *mutable,
                _ => false,
            },
            HirPlaceKind::Field { base, field_idx } if matches!(base.kind, HirPlaceKind::Local(0)) => {
                if !self.capture_map.is_empty() {
                    return self
                        .capture_map
                        .values()
                        .find(|c| c.field_idx == *field_idx)
                        .is_some_and(|c| c.mutable);
                }
                self.locals[0].mutable
            }
            HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } => {
                self.place_is_mutable(base)
            }
            HirPlaceKind::Index { base, .. } => {
                matches!(base.ty, Ty::SliceMut(_)) || self.place_is_mutable(base)
            }
            HirPlaceKind::Local(_) | HirPlaceKind::Call { .. } => {
                let root = place_root_local(place);
                self.locals[root].mutable
            }
        }
    }

    /// Checks `Box.new(closure)` when targeting `Box[fn(..)]`.
    pub(super) fn check_box_closure(
        &mut self,
        arg_expr: &Expr,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let checked = self.check_expr(arg_expr, expected)?;
        let Ty::Closure(cid) = checked.ty else {
            return Err(err(
                format!(
                    "`Box[fn(..)]` expects a closure, found `{}`",
                    checked.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                arg_expr.span,
            ));
        };
        let c = &self.mono.closures[cid];
        if c.is_non_escaping {
            return Err(err(
                "escaping `Box[fn(..)]` closure cannot borrow outer variables; capture owned values with `move`, not views",
                arg_expr.span,
            ));
        }
        if self.mono.fn_sigs[c.call_fn_id].params[1..]
            .iter()
            .any(|(conv, _)| *conv == ParamConv::Inout)
        {
            return Err(err(
                "escaping `Box[fn(..)]` closure cannot have `inout` parameters",
                arg_expr.span,
            ));
        }
        if self.mod_id != PRELUDE_MOD && self.mono.uses_io(&checked.ty, true, &mut Default::default()) {
            let mut e = err(
                "a closure in a `Box[fn(..)]` keeps an `Io`: a call of the box may wait, and its type does not say so".to_string(),
                arg_expr.span,
            );
            e.code = "E0045";
            e.hint = Some("give the closure an `Io` parameter, as in `Box[fn(BlockingIo) -> ()]`, and pass it in each call".into());
            return Err(e);
        }
        let marks = match expected {
            Some(Ty::BoxedFn { marks, .. }) => *marks,
            _ => FnMarks::default(),
        };
        let boxed_ty = Ty::BoxedFn {
            params: c.params.clone(),
            ret: Box::new(c.ret_ty.clone()),
            marks,
        };
        self.check_fn_marks(marks, cid, &checked, arg_expr.span)?;
        Ok(HirExpr {
            kind: HirExprKind::BoxClosure {
                closure_id: cid,
                closure_expr: Box::new(checked),
            },
            ty: boxed_ty,
            span,
        })
    }

    /// For a change to the captured value `name` in a closure that has to be `Sync`.
    pub(super) fn frozen_capture_error(&self, name: &str, span: Span) -> SemaError {
        let mut e = err(
            format!("data-race error: a closure in a `Box[fn(..) + Sync]` cannot change its captured `{name}`: several threads may call it at once"),
            span,
        );
        e.hint = Some("use an `Atomic*` or a `Mutex[T]` for it, or leave out `+ Sync`".into());
        e
    }

    /// Fails if the closure `cid`, made by `closure`, does not keep what its box promises.
    fn check_fn_marks(&self, marks: FnMarks, cid: usize, closure: &HirExpr, span: Span) -> Result<(), SemaError> {
        let c = &self.mono.closures[cid];
        let fields = &self.mono.structs[c.env_struct_id].fields;
        let captures_nothing = self.mono.closure_captures[cid].is_empty();
        if marks.sync && !c.is_frozen && !captures_nothing {
            let mut e = err("data-race error: this closure may change its captured values, so it is not `Sync`", span);
            e.hint = Some("write the closure directly in `Box.new(...)`, where the type `Box[fn(..) + Sync]` is known".into());
            return Err(e);
        }
        for (item, name) in [(LangItem::Sendable, "Sendable"), (LangItem::Sync, "Sync")] {
            if !(if item == LangItem::Sync { marks.sync } else { marks.sendable }) {
                continue;
            }
            for (i, (field, ty)) in fields.iter().enumerate() {
                match &closure.kind {
                    HirExprKind::ClosureLit { fields, .. } => self.check_no_address(field, &fields[i], item, span)?,
                    // Only a closure literal shows where its captured numbers come from.
                    _ if !captures_nothing => {
                        let mut e = err(format!("data-race error: cannot tell if this closure is `{name}`"), span);
                        e.hint = Some("write the closure directly in `Box.new(...)`".into());
                        return Err(e);
                    }
                    _ => {}
                }
                // The loan check lets only literals into a box.
                if *ty != Ty::Str && !self.mono.implements_trait(&self.mono.lang_key(item), ty) {
                    return Err(err(
                        format!(
                            "data-race error: captured variable `{field}` of type `{}` is not `{name}`, so the boxed closure is not either",
                            ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
            }
        }
        Ok(())
    }
}

fn captures_by_field(map: &HashMap<String, CaptureBinding>) -> Vec<(String, CaptureRoot)> {
    let mut bindings: Vec<_> = map.iter().collect();
    bindings.sort_by_key(|(_, cb)| cb.field_idx);
    bindings.into_iter().map(|(name, cb)| (name.clone(), cb.root)).collect()
}

/// The names `block` uses but does not bind itself, given the names in `bound`.
pub(super) fn free_vars(block: &Block, bound: &[&str]) -> Vec<String> {
    let mut bound = bound.iter().map(|n| n.to_string()).collect();
    let mut out = Vec::new();
    collect_free_vars_block(block, &mut bound, &mut out);
    out
}

pub(super) fn collect_free_vars_block(block: &Block, bound: &mut HashSet<String>, out: &mut Vec<String>) {
    let mut local_bound = bound.clone();
    for s in &block.stmts {
        collect_free_vars_stmt(s, &mut local_bound, out);
    }
    if let Some(t) = &block.tail {
        collect_free_vars_expr(t, &mut local_bound, out);
    }
}

fn collect_free_vars_stmt(stmt: &Stmt, bound: &mut HashSet<String>, out: &mut Vec<String>) {
    match &stmt.kind {
        StmtKind::Binding { name, value, .. } => {
            collect_free_vars_expr(value, bound, out);
            bound.insert(name.clone());
        }
        StmtKind::TupleBinding { names, value, .. } => {
            collect_free_vars_expr(value, bound, out);
            for n in names {
                bound.insert(n.clone());
            }
        }
        StmtKind::Assign { target, value, .. } => {
            collect_free_vars_expr(target, bound, out);
            collect_free_vars_expr(value, bound, out);
        }
        StmtKind::For {
            var,
            start,
            end,
            body,
        } => {
            collect_free_vars_expr(start, bound, out);
            collect_free_vars_expr(end, bound, out);
            let mut inner = bound.clone();
            inner.insert(var.clone());
            collect_free_vars_block(body, &mut inner, out);
        }
        StmtKind::ForIter {
            bindings,
            iter,
            body,
            ..
        } => {
            collect_free_vars_expr(iter, bound, out);
            let mut inner = bound.clone();
            for b in bindings {
                inner.insert(b.clone());
            }
            collect_free_vars_block(body, &mut inner, out);
        }
        StmtKind::While { cond, body } => {
            collect_free_vars_expr(cond, bound, out);
            collect_free_vars_block(body, bound, out);
        }
        StmtKind::Loop { body } | StmtKind::Defer(body) | StmtKind::ErrDefer(body) => {
            collect_free_vars_block(body, bound, out);
        }
        StmtKind::Expr(e) | StmtKind::Requires(e) => collect_free_vars_expr(e, bound, out),
    }
}

pub(super) fn collect_pattern_names(pat: &Pattern, bound: &mut HashSet<String>) {
    match &pat.kind {
        PatternKind::Ident(n) => {
            bound.insert(n.clone());
        }
        PatternKind::Variant { fields, .. } => {
            for f in fields {
                collect_pattern_names(&f.pattern, bound);
            }
        }
        PatternKind::Tuple(ps) => {
            for p in ps {
                collect_pattern_names(p, bound);
            }
        }
        _ => {}
    }
}

/// `fs[i](x)` uses `i`.
fn collect_free_vars_type_args(args: &[TypeArg], bound: &mut HashSet<String>, out: &mut Vec<String>) {
    for index in args.iter().filter_map(TypeArg::as_index) {
        collect_free_vars_expr(&index, bound, out);
    }
}

pub(super) fn collect_free_vars_expr(expr: &Expr, bound: &mut HashSet<String>, out: &mut Vec<String>) {
    match &expr.kind {
        ExprKind::Ident(n) => {
            if !bound.contains(n) && !out.contains(n) {
                out.push(n.clone());
            }
        }
        ExprKind::Move(e) | ExprKind::Try(e) | ExprKind::Unary { expr: e, .. } | ExprKind::Checked(e) => {
            collect_free_vars_expr(e, bound, out);
        }
        ExprKind::Return(Some(e)) => collect_free_vars_expr(e, bound, out),
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => {
            collect_free_vars_expr(base, bound, out);
        }
        ExprKind::Index { base, index } => {
            collect_free_vars_expr(base, bound, out);
            collect_free_vars_expr(index, bound, out);
        }
        ExprKind::Slice { base, start, end } => {
            collect_free_vars_expr(base, bound, out);
            if let Some(s) = start {
                collect_free_vars_expr(s, bound, out);
            }
            if let Some(e) = end {
                collect_free_vars_expr(e, bound, out);
            }
        }
        ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
            for e in es {
                collect_free_vars_expr(e, bound, out);
            }
        }
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                collect_free_vars_expr(&f.value, bound, out);
            }
        }
        ExprKind::Call { callee, args, type_args } => {
            if !bound.contains(callee) && !out.contains(callee) {
                out.push(callee.clone());
            }
            collect_free_vars_type_args(type_args, bound, out);
            for a in args {
                collect_free_vars_expr(&a.expr, bound, out);
            }
        }
        ExprKind::MethodCall { base, args, type_args, .. } => {
            collect_free_vars_expr(base, bound, out);
            collect_free_vars_type_args(type_args, bound, out);
            for a in args {
                collect_free_vars_expr(&a.expr, bound, out);
            }
        }
        ExprKind::CallValue { callee, args } => {
            collect_free_vars_expr(callee, bound, out);
            for a in args {
                collect_free_vars_expr(&a.expr, bound, out);
            }
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            collect_free_vars_expr(lhs, bound, out);
            collect_free_vars_expr(rhs, bound, out);
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_free_vars_expr(cond, bound, out);
            collect_free_vars_block(then_block, bound, out);
            if let Some(eb) = else_branch {
                collect_free_vars_expr(eb, bound, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_free_vars_expr(scrutinee, bound, out);
            for arm in arms {
                let mut inner = bound.clone();
                collect_pattern_names(&arm.pattern, &mut inner);
                collect_free_vars_expr(&arm.body, &mut inner, out);
            }
        }
        ExprKind::Block(b)
        | ExprKind::Comptime(b)
        | ExprKind::Unsafe(b)
        | ExprKind::Relaxed(b)
        | ExprKind::CancelShield(b) => collect_free_vars_block(b, bound, out),
        ExprKind::TaskGroup { name, body } | ExprKind::Region { name, body } => {
            let mut inner = bound.clone();
            inner.insert(name.clone());
            collect_free_vars_block(body, &mut inner, out);
        }
        ExprKind::VectorFor {
            var,
            start,
            end,
            body,
            ..
        } => {
            collect_free_vars_expr(start, bound, out);
            collect_free_vars_expr(end, bound, out);
            let mut inner = bound.clone();
            inner.insert(var.clone());
            collect_free_vars_block(body, &mut inner, out);
        }
        ExprKind::ParFor {
            idx_var,
            var,
            iter,
            grain,
            reduce,
            body,
        } => {
            match iter {
                ks_syntax::ParIter::Range { start, end } => {
                    collect_free_vars_expr(start, bound, out);
                    collect_free_vars_expr(end, bound, out);
                }
                ks_syntax::ParIter::Slice(s) => collect_free_vars_expr(s, bound, out),
            }
            if let Some(g) = grain {
                collect_free_vars_expr(g, bound, out);
            }
            if let Some(r) = reduce {
                collect_free_vars_expr(&r.init, bound, out);
                if let ks_syntax::ParReduceOp::Custom(f) = &r.op {
                    collect_free_vars_expr(f, bound, out);
                }
            }
            let mut inner = bound.clone();
            if let Some(iv) = idx_var {
                inner.insert(iv.clone());
            }
            inner.insert(var.clone());
            collect_free_vars_block(body, &mut inner, out);
        }
        ExprKind::Closure {
            captures,
            params,
            body,
            ..
        } => {
            for c in captures {
                if !bound.contains(&c.name) && !out.contains(&c.name) {
                    out.push(c.name.clone());
                }
            }
            let mut inner = bound.clone();
            for p in params {
                inner.insert(p.name.clone());
            }
            collect_free_vars_expr(body, &mut inner, out);
        }
        ExprKind::FStr(parts) => {
            for p in parts {
                if let ks_syntax::FStrPart::Placeholder { expr, .. } = p {
                    collect_free_vars_expr(expr, bound, out);
                }
            }
        }
        _ => {}
    }
}

/// Whether reading the place checks an index or calls something.
fn runs_something(place: &HirPlace) -> bool {
    match &place.kind {
        HirPlaceKind::Index { .. } | HirPlaceKind::Call { .. } => true,
        HirPlaceKind::Local(_) => false,
        HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } | HirPlaceKind::DerefCapture(base) => runs_something(base),
    }
}
