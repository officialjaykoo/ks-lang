use std::collections::{HashMap, HashSet};

use ks_syntax::{
    ArgMark, AssignOp, BinOp, Block, Expr, ExprKind, ParamConv, ParIter, ParReduce, ParReduceOp,
    Span, Stmt, StmtKind,
};

use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::{err, FnChecker, FnSig, SemaError};

#[derive(Clone)]
struct DisjointWriteInfo;

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_task_group(
        &mut self,
        name: &str,
        body: &Block,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.mono.uses_par_pool = true;
        let tg_sid = self
            .mono
            .instantiate_struct(PRELUDE_MOD, "TaskGroup", Vec::new(), span)?;
        let tg_ty = Ty::Struct(tg_sid);

        self.scopes.push(HashMap::new());
        let tg_local = self.add_local_with_drop(name.to_string(), tg_ty.clone(), false, false, true);
        let init_expr = HirExpr {
            kind: HirExprKind::StructLit {
                struct_id: tg_sid,
                fields: vec![HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::TaskGroupNew),
                        args: Vec::new(),
                    },
                    ty: Ty::Usize,
                    span,
                }],
            },
            ty: tg_ty,
            span,
        };
        let let_stmt = HirStmt::Let {
            local_id: tg_local,
            value: init_expr,
        };

        let mut hb = self.check_block(body, expected)?;
        self.scopes.pop();
        let ret_ty = hb.ty.clone();
        hb.stmts.insert(0, let_stmt);
        Ok(HirExpr {
            kind: HirExprKind::Block(hb),
            ty: ret_ty,
            span,
        })
    }

    pub(super) fn check_par_for(
        &mut self,
        idx_var: Option<&str>,
        var: &str,
        iter: &ParIter,
        grain_ast: Option<&Expr>,
        reduce_ast: Option<&ParReduce>,
        body: &Block,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.mono.uses_par_pool = true;

        // 1. Resolve iteration domain (Range, Slice/Array/List, or mutable chunks).
        let mut slice_src_info: Option<(HirExpr, Ty)> = None;
        let mut chunk_plan: Option<super::par_chunks::ParChunkPlan> = None;
        let (start_i64, end_i64, idx_ty, elem_ty_opt) = match iter {
            ParIter::Range { start, end } => {
                if idx_var.is_some() {
                    return Err(err(
                        "par for error: range `par for` binds a single index variable, not `(idx, elem)`",
                        span,
                    ));
                }
                let idx_hint = if super::stmts::block_uses_var_as_index(body, var) {
                    Some(Ty::Usize)
                } else {
                    None
                };
                let hs = self.check_expr(start, idx_hint.as_ref())?;
                let he = self.check_expr(end, Some(&hs.ty))?;
                if !matches!(hs.ty, Ty::I64 | Ty::Usize) || hs.ty != he.ty {
                    return Err(err(
                        "par for error: range bounds must both be `i64` or both be `usize`",
                        span,
                    ));
                }
                let ty = hs.ty.clone();
                let s64 = if ty == Ty::I64 {
                    hs
                } else {
                    HirExpr {
                        kind: HirExprKind::Cast {
                            expr: Box::new(hs),
                            to: Ty::I64,
                            kind: CastKind::Normal,
                        },
                        ty: Ty::I64,
                        span: start.span,
                    }
                };
                let e64 = if ty == Ty::I64 {
                    he
                } else {
                    HirExpr {
                        kind: HirExprKind::Cast {
                            expr: Box::new(he),
                            to: Ty::I64,
                            kind: CastKind::Normal,
                        },
                        ty: Ty::I64,
                        span: end.span,
                    }
                };
                (s64, e64, ty, None)
            }
            ParIter::Slice(src_ast) => {
                if let ExprKind::MethodCall {
                    base,
                    method,
                    type_args,
                    args,
                } = &src_ast.kind
                    && (method == "chunks_mut" || method == "split_at_offsets_mut")
                    && type_args.is_empty()
                {
                    let plan = self.check_par_chunk_iter(base, method, args, src_ast.span)?;
                    let start_zero = HirExpr {
                        kind: HirExprKind::IntLit(0),
                        ty: Ty::I64,
                        span: src_ast.span,
                    };
                    let end_e = plan.end_i64.clone();
                    chunk_plan = Some(plan);
                    (start_zero, end_e, Ty::I64, None)
                } else {
                let hsrc = self.check_expr(src_ast, None)?;
                let (elem_ty, len_expr) = match &hsrc.ty {
                    Ty::Slice(et) => {
                        let e = (**et).clone();
                        let len_e = HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Builtin(Builtin::SliceLen(e.clone())),
                                args: vec![HirArg::Value(hsrc.clone())],
                            },
                            ty: Ty::Usize,
                            span: src_ast.span,
                        };
                        (e, len_e)
                    }
                    Ty::SliceMut(et) => {
                        let e = (**et).clone();
                        let len_e = HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Builtin(Builtin::SliceMutLen(e.clone())),
                                args: vec![HirArg::Value(hsrc.clone())],
                            },
                            ty: Ty::Usize,
                            span: src_ast.span,
                        };
                        (e, len_e)
                    }
                    Ty::Array { elem, len } => {
                        let e = (**elem).clone();
                        let len_e = HirExpr {
                            kind: HirExprKind::UsizeLit(*len as u64),
                            ty: Ty::Usize,
                            span: src_ast.span,
                        };
                        (e, len_e)
                    }
                    Ty::Struct(sid)
                        if self.mono.struct_origin[*sid].0 == PRELUDE_MOD
                            && self.mono.struct_origin[*sid].1 == "List" =>
                    {
                        let e = self.mono.struct_origin[*sid].2[0].clone();
                        let tk = super::modules::TargetKey::Named(PRELUDE_MOD, "List".into());
                        let (len_fid, _) = self
                            .mono
                            .instantiate_inherent_method(
                                PRELUDE_MOD,
                                &tk,
                                &hsrc.ty,
                                vec![e.clone()],
                                "len",
                                Vec::new(),
                                src_ast.span,
                            )?
                            .ok_or_else(|| err("par for error: missing List.len", src_ast.span))?;
                        let len_e = HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Fn(len_fid),
                                args: vec![HirArg::Value(hsrc.clone())],
                            },
                            ty: Ty::Usize,
                            span: src_ast.span,
                        };
                        (e, len_e)
                    }
                    other => {
                        return Err(err(
                            format!(
                                "par for error: cannot iterate `{}` in `par for` (expected range `a..b`, `Slice[T]`, `SliceMut[T]`, `Array[T, N]`, or `List[T]`)",
                                other.display(&self.mono.structs, &self.mono.enums)
                            ),
                            src_ast.span,
                        ));
                    }
                };
                if !self.mono.ty_is_sync(&elem_ty) {
                    return Err(err(
                        format!(
                            "par for error: element type `{}` is not `Sync` and cannot be shared across `par for` iterations",
                            elem_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        src_ast.span,
                    ));
                }
                let start_zero = HirExpr {
                    kind: HirExprKind::IntLit(0),
                    ty: Ty::I64,
                    span: src_ast.span,
                };
                let end_cast = HirExpr {
                    kind: HirExprKind::Cast {
                        expr: Box::new(len_expr),
                        to: Ty::I64,
                        kind: CastKind::Normal,
                    },
                    ty: Ty::I64,
                    span: src_ast.span,
                };
                slice_src_info = Some((hsrc, elem_ty.clone()));
                (start_zero, end_cast, Ty::I64, Some(elem_ty))
                }
            }
        };

        // 2. Check optional grain size expression.
        let grain_hir = if let Some(g_ast) = grain_ast {
            let hg = self.check_expr(g_ast, Some(&Ty::I64))?;
            if hg.ty == Ty::I64 {
                Some(Box::new(hg))
            } else if hg.ty == Ty::Usize {
                Some(Box::new(HirExpr {
                    kind: HirExprKind::Cast {
                        expr: Box::new(hg),
                        to: Ty::I64,
                        kind: CastKind::Normal,
                    },
                    ty: Ty::I64,
                    span: g_ast.span,
                }))
            } else {
                return Err(err(
                    "par for error: `grain` must be an `i64` or `usize`",
                    g_ast.span,
                ));
            }
        } else {
            None
        };

        // 3. Disjointness & data-race static analysis over `body`.
        let mut outer_locals: HashMap<String, (usize, Ty, bool)> = HashMap::new();
        for scope in &self.scopes {
            for (n, &lid) in scope {
                let loc = &self.locals[lid];
                outer_locals.insert(n.clone(), (lid, loc.ty.clone(), loc.mutable));
            }
        }
        let mut local_bound: HashSet<String> = HashSet::new();
        local_bound.insert(var.to_string());
        if let Some(iv) = idx_var {
            local_bound.insert(iv.to_string());
        }
        let mut inner_bounds: HashMap<String, Expr> = HashMap::new();
        let mut written_outer: HashMap<String, DisjointWriteInfo> = HashMap::new();
        let mut read_outer: HashSet<String> = HashSet::new();

        let loop_var_for_disjoint = if chunk_plan.is_some() || elem_ty_opt.is_some() {
            idx_var
        } else {
            Some(var)
        };
        self.analyze_par_block(
            body,
            loop_var_for_disjoint,
            0,
            &outer_locals,
            &mut local_bound,
            &mut inner_bounds,
            &mut written_outer,
            &mut read_outer,
        )?;

        if let Some(ref plan) = chunk_plan {
            if read_outer.contains(&plan.src_name) || written_outer.contains_key(&plan.src_name) {
                return Err(err(
                    format!(
                        "par for error: cannot access `{}` directly inside `par for` while iterating its mutable chunks (use `{var}` instead)",
                        plan.src_name
                    ),
                    span,
                ));
            }
        }

        // Second pass: ensure no `written_outer` container is read at a non-disjoint index!
        if !written_outer.is_empty() {
            let mut local_bound2: HashSet<String> = HashSet::new();
            local_bound2.insert(var.to_string());
            if let Some(iv) = idx_var {
                local_bound2.insert(iv.to_string());
            }
            let mut inner_bounds2: HashMap<String, Expr> = HashMap::new();
            self.verify_written_reads_block(
                body,
                loop_var_for_disjoint,
                &written_outer,
                &mut local_bound2,
                &mut inner_bounds2,
            )?;
        }

        // 4. Validate captured outer variables and build capture list.
        let mut cap_names: Vec<String> = Vec::new();
        for n in written_outer.keys() {
            cap_names.push(n.clone());
        }
        for n in &read_outer {
            if !written_outer.contains_key(n) {
                cap_names.push(n.clone());
            }
        }
        cap_names.sort();

        let mut env_fields_ty: Vec<(String, Ty)> = Vec::new();
        let mut env_init_exprs: Vec<HirExpr> = Vec::new();
        // (name, ty, is_disjoint_mut, is_ptr_in_env)
        let mut cap_meta: Vec<(String, Ty, bool, bool)> = Vec::new();

        for cname in &cap_names {
            let (lid, cty, _) = outer_locals[cname].clone();
            self.check_not_moved(lid, span)?;
            let is_w = written_outer.contains_key(cname);
            if is_w {
                let elem_ok = match &cty {
                    Ty::SliceMut(et) | Ty::Array { elem: et, .. } => self.mono.ty_is_sendable(et),
                    Ty::Struct(sid)
                        if self.mono.struct_origin[*sid].0 == PRELUDE_MOD
                            && self.mono.struct_origin[*sid].1 == "List" =>
                    {
                        self.mono.ty_is_sendable(&self.mono.struct_origin[*sid].2[0])
                    }
                    _ => false,
                };
                if !elem_ok {
                    return Err(err(
                        format!(
                            "par for error: cannot write disjointly to `{cname}` of type `{}`",
                            cty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                if cty.is_aggregate() {
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(cty.clone()),
                        mutable: true,
                    };
                    env_fields_ty.push((cname.clone(), ptr_ty.clone()));
                    env_init_exprs.push(HirExpr {
                        kind: HirExprKind::AddrOfLocal(lid),
                        ty: ptr_ty,
                        span,
                    });
                    cap_meta.push((cname.clone(), cty, true, true));
                } else {
                    // `SliceMut[T]` fat pointer passed by value into env
                    env_fields_ty.push((cname.clone(), cty.clone()));
                    env_init_exprs.push(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Local(lid),
                            ty: cty.clone(),
                            span,
                        }),
                        ty: cty.clone(),
                        span,
                    });
                    cap_meta.push((cname.clone(), cty, true, false));
                }
            } else {
                let shareable = match &cty {
                    Ty::Slice(et) | Ty::SliceMut(et) => self.mono.ty_is_sync(et),
                    other => self.mono.ty_is_sync(other),
                };
                if !shareable {
                    return Err(err(
                        format!(
                            "par for error: captured variable `{cname}` of type `{}` is not `Sync` and cannot be shared across `par for` iterations",
                            cty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
                if cty.is_aggregate() {
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(cty.clone()),
                        mutable: false,
                    };
                    env_fields_ty.push((cname.clone(), ptr_ty.clone()));
                    env_init_exprs.push(HirExpr {
                        kind: HirExprKind::AddrOfLocal(lid),
                        ty: ptr_ty,
                        span,
                    });
                    cap_meta.push((cname.clone(), cty, false, true));
                } else {
                    env_fields_ty.push((cname.clone(), cty.clone()));
                    env_init_exprs.push(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Local(lid),
                            ty: cty.clone(),
                            span,
                        }),
                        ty: cty.clone(),
                        span,
                    });
                    cap_meta.push((cname.clone(), cty, false, false));
                }
            }
        }

        // If iterating a slice/array/list, add `__par_src` to env.
        let slice_src_cap_idx = if let Some((hsrc, _)) = slice_src_info.take() {
            let idx = cap_meta.len();
            let st = hsrc.ty.clone();
            if st.is_aggregate() {
                if let HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(lid),
                    ..
                }) = &hsrc.kind
                {
                    let ptr_ty = Ty::CapturePtr {
                        ty: Box::new(st.clone()),
                        mutable: false,
                    };
                    env_fields_ty.push(("__par_src".into(), ptr_ty.clone()));
                    env_init_exprs.push(HirExpr {
                        kind: HirExprKind::AddrOfLocal(*lid),
                        ty: ptr_ty,
                        span,
                    });
                    cap_meta.push(("__par_src".into(), st, false, true));
                } else {
                    return Err(err(
                        "par for error: bind the array/list to a `let` variable before iterating it with `par for`",
                        span,
                    ));
                }
            } else {
                env_fields_ty.push(("__par_src".into(), st.clone()));
                env_init_exprs.push(hsrc);
                cap_meta.push(("__par_src".into(), st, false, false));
            }
            Some(idx)
        } else {
            None
        };

        // If iterating mutable chunks, add `__par_cbase` + (`__par_csize` or `__par_offs`) to env.
        let mut chunk_cap_indices: Option<(usize, usize, Ty, bool)> = None;
        if let Some(ref plan) = chunk_plan {
            let base_idx = cap_meta.len();
            let sm_ty = Ty::SliceMut(Box::new(plan.elem_ty.clone()));
            let (base_lid, extra_lid, extra_ty, extra_name, is_offsets) = match &plan.kind {
                super::par_chunks::ParChunkKind::Even {
                    base_slice_local,
                    chunk_size_local,
                } => (*base_slice_local, *chunk_size_local, Ty::Usize, "__par_csize", false),
                super::par_chunks::ParChunkKind::Offsets {
                    base_slice_local,
                    offsets_slice_local,
                } => (
                    *base_slice_local,
                    *offsets_slice_local,
                    Ty::Slice(Box::new(Ty::Usize)),
                    "__par_offs",
                    true,
                ),
            };
            env_fields_ty.push(("__par_cbase".into(), sm_ty.clone()));
            env_init_exprs.push(HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(base_lid),
                    ty: sm_ty.clone(),
                    span,
                }),
                ty: sm_ty.clone(),
                span,
            });
            cap_meta.push(("__par_cbase".into(), sm_ty, false, false));

            let extra_idx = cap_meta.len();
            env_fields_ty.push((extra_name.into(), extra_ty.clone()));
            env_init_exprs.push(HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(extra_lid),
                    ty: extra_ty.clone(),
                    span,
                }),
                ty: extra_ty.clone(),
                span,
            });
            cap_meta.push((extra_name.into(), extra_ty, false, false));
            chunk_cap_indices = Some((base_idx, extra_idx, plan.elem_ty.clone(), is_offsets));
        }

        if env_fields_ty.is_empty() {
            env_fields_ty.push(("_dummy".into(), Ty::U8));
            env_init_exprs.push(HirExpr {
                kind: HirExprKind::U8Lit(0),
                ty: Ty::U8,
                span,
            });
        }

        let par_id = self.mono.structs.len();
        let env_struct_id = self.mono.structs.len();
        let env_name = format!("__ParEnv_{par_id}");
        self.mono.structs.push(HirStruct {
            name: env_name.clone(),
            fields: env_fields_ty,
            is_repr_c: false,
            is_soa: false,
            soa_elem: None,
            align: None,
        });
        self.mono
            .struct_origin
            .push((PRELUDE_MOD, env_name, Vec::new()));

        // 5. Handle optional reduction (`reduce(op: init)`).
        let (reduce_init_hir, combine_fn_id, acc_ty_opt, custom_op_fn) =
            if let Some(red) = reduce_ast {
                let hinit = self.check_expr(&red.init, expected)?;
                let acc_ty = hinit.ty.clone();
                if !self.mono.ty_is_sendable(&acc_ty) {
                    return Err(err(
                        format!(
                            "par for error: reduction type `{}` is not `Sendable`",
                            acc_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        red.span,
                    ));
                }
                let custom_fn = if let ParReduceOp::Custom(op_ast) = &red.op {
                    let exp_sig = Ty::FnSig {
                        params: vec![acc_ty.clone(), acc_ty.clone()],
                        ret: Box::new(acc_ty.clone()),
                    };
                    let hc = self.check_expr(op_ast, Some(&exp_sig))?;
                    match hc.ty {
                        Ty::Closure(cid) => {
                            let cls = &self.mono.closures[cid];
                            if cls.params != vec![acc_ty.clone(), acc_ty.clone()]
                                || cls.ret_ty != acc_ty
                            {
                                return Err(err(
                                    format!(
                                        "par for error: custom reduction op must have signature `fn({0}, {0}) -> {0}`",
                                        acc_ty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    op_ast.span,
                                ));
                            }
                            if !self.mono.structs[cls.env_struct_id]
                                .fields
                                .iter()
                                .all(|(n, _)| n == "_dummy")
                            {
                                return Err(err(
                                    "par for error: custom reduction op cannot capture outer variables",
                                    op_ast.span,
                                ));
                            }
                            Some((cls.call_fn_id, Some(cls.env_struct_id)))
                        }
                        Ty::FnItem(fid) => {
                            let sig = &self.mono.fn_sigs[fid];
                            if sig.params.len() != 2
                                || sig.params[0].1 != acc_ty
                                || sig.params[1].1 != acc_ty
                                || sig.ret_ty != acc_ty
                            {
                                return Err(err(
                                    format!(
                                        "par for error: custom reduction op must have signature `fn({0}, {0}) -> {0}`",
                                        acc_ty.display(&self.mono.structs, &self.mono.enums)
                                    ),
                                    op_ast.span,
                                ));
                            }
                            Some((fid, None))
                        }
                        _ => {
                            return Err(err(
                                "par for error: custom reduction op must be a function or non-capturing closure",
                                op_ast.span,
                            ));
                        }
                    }
                } else {
                    if matches!(red.op, ParReduceOp::Add | ParReduceOp::Mul | ParReduceOp::Min | ParReduceOp::Max)
                        && !acc_ty.is_numeric()
                    {
                        return Err(err(
                            format!(
                                "par for error: built-in reduction requires a numeric type, found `{}`",
                                acc_ty.display(&self.mono.structs, &self.mono.enums)
                            ),
                            red.span,
                        ));
                    }
                    None
                };
                let comb_id =
                    self.build_par_combine_fn(par_id, &red.op, &acc_ty, custom_fn, red.span)?;
                (Some(Box::new(hinit)), Some(comb_id), Some(acc_ty), custom_fn)
            } else {
                (None, None, None, None)
            };

        // 6. Build `__par_kernel_N(lo: i64, hi: i64, caps..., [init, inout out_acc])`.
        let kernel_fn_id = self.mono.fn_sigs.len();
        let kernel_name = format!("__par_kernel_{par_id}");
        let mut sig_params: Vec<(ParamConv, Ty)> = Vec::new();
        sig_params.push((ParamConv::Let, Ty::I64));
        sig_params.push((ParamConv::Let, Ty::I64));
        for (_, cty, is_w, _) in &cap_meta {
            let conv = if *is_w && cty.is_aggregate() {
                ParamConv::Inout
            } else {
                ParamConv::Let
            };
            sig_params.push((conv, cty.clone()));
        }
        if let Some(ref aty) = acc_ty_opt {
            sig_params.push((ParamConv::Let, aty.clone()));
            sig_params.push((ParamConv::Inout, aty.clone()));
        }
        self.mono.fn_sigs.push(FnSig {
            params: sig_params.clone(),
            ret_ty: Ty::Unit,
        });
        self.mono.functions.push(None);

        let mut child = FnChecker {
            mono: self.mono,
            mod_id: self.mod_id,
            subst: self.subst,
            ret_ty: Ty::Unit,
            in_defer: false,
            in_unsafe: self.in_unsafe,
            in_relaxed: self.in_relaxed,
            in_runtime_branch: false,
            locals: Vec::new(),
            moved: Vec::new(),
            borrowed: Vec::new(),
            borrow_locked: Vec::new(),
            region_depth: self.region_depth,
            local_decl_region: Vec::new(),
            local_region_taint: Vec::new(),
            scopes: vec![HashMap::new()],
            capture_map: HashMap::new(),
            soa_elem_bindings: HashMap::new(),
            soa_mut_iter_bindings: HashMap::new(),
        };

        let mut hir_params = Vec::with_capacity(sig_params.len());
        let lo_local = child.add_local_with_drop("__lo".into(), Ty::I64, false, false, false);
        hir_params.push(HirParam {
            conv: ParamConv::Let,
            name: "__lo".into(),
            ty: Ty::I64,
            local_id: lo_local,
        });
        let hi_local = child.add_local_with_drop("__hi".into(), Ty::I64, false, false, false);
        hir_params.push(HirParam {
            conv: ParamConv::Let,
            name: "__hi".into(),
            ty: Ty::I64,
            local_id: hi_local,
        });
        let mut src_local_id = None;
        let mut chunk_param_ids: Option<(usize, usize)> = None;
        for (i, (cname, cty, is_w, _)) in cap_meta.iter().enumerate() {
            let conv = if *is_w && cty.is_aggregate() {
                ParamConv::Inout
            } else {
                ParamConv::Let
            };
            let is_param_ptr = matches!(conv, ParamConv::Inout) || cty.is_aggregate();
            let lid = child.add_local_with_drop(cname.clone(), cty.clone(), *is_w, is_param_ptr, false);
            hir_params.push(HirParam {
                conv,
                name: cname.clone(),
                ty: cty.clone(),
                local_id: lid,
            });
            if slice_src_cap_idx == Some(i) {
                src_local_id = Some(lid);
            }
            if let Some((bi, ei, _, _)) = &chunk_cap_indices {
                if *bi == i {
                    chunk_param_ids = Some((lid, 0));
                } else if *ei == i {
                    if let Some((b_lid, _)) = chunk_param_ids {
                        chunk_param_ids = Some((b_lid, lid));
                    }
                }
            }
        }
        let (init_local_opt, out_acc_local_opt) = if let Some(ref aty) = acc_ty_opt {
            let init_l = child.add_local_with_drop(
                "__init".into(),
                aty.clone(),
                false,
                aty.is_aggregate(),
                false,
            );
            hir_params.push(HirParam {
                conv: ParamConv::Let,
                name: "__init".into(),
                ty: aty.clone(),
                local_id: init_l,
            });
            let out_l = child.add_local_with_drop("__out_acc".into(), aty.clone(), true, true, false);
            hir_params.push(HirParam {
                conv: ParamConv::Inout,
                name: "__out_acc".into(),
                ty: aty.clone(),
                local_id: out_l,
            });
            (Some(init_l), Some(out_l))
        } else {
            (None, None)
        };

        // Build loop body inside `child`.
        let mut kernel_stmts: Vec<HirStmt> = Vec::new();
        let acc_local_opt = if let (Some(aty), Some(init_l)) = (&acc_ty_opt, init_local_opt) {
            let acc_l = child.add_local_with_drop("__acc".into(), aty.clone(), true, false, false);
            kernel_stmts.push(HirStmt::Let {
                local_id: acc_l,
                value: HirExpr {
                    kind: HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(init_l),
                        ty: aty.clone(),
                        span,
                    }),
                    ty: aty.clone(),
                    span,
                },
            });
            Some(acc_l)
        } else {
            None
        };

        child.scopes.push(HashMap::new());
        let raw_idx_local = child.add_local_with_drop("__par_i".into(), Ty::I64, false, false, false);
        let mut loop_prefix: Vec<HirStmt> = Vec::new();
        if let (Some((_, _, cet, is_offsets)), Some((base_p, extra_p))) =
            (&chunk_cap_indices, chunk_param_ids)
        {
            loop_prefix = super::par_chunks::build_chunk_loop_prefix(
                &mut child,
                idx_var,
                var,
                cet,
                raw_idx_local,
                base_p,
                extra_p,
                *is_offsets,
                span,
            );
        } else if let (Some(et), Some(src_lid)) = (&elem_ty_opt, src_local_id) {
            if let Some(iv) = idx_var {
                let iv_local = child.add_local_with_drop(iv.to_string(), Ty::Usize, false, false, false);
                loop_prefix.push(HirStmt::Let {
                    local_id: iv_local,
                    value: HirExpr {
                        kind: HirExprKind::Cast {
                            expr: Box::new(HirExpr {
                                kind: HirExprKind::Place(HirPlace {
                                    kind: HirPlaceKind::Local(raw_idx_local),
                                    ty: Ty::I64,
                                    span,
                                }),
                                ty: Ty::I64,
                                span,
                            }),
                            to: Ty::Usize,
                            kind: CastKind::Normal,
                        },
                        ty: Ty::Usize,
                        span,
                    },
                });
            }
            let elem_local = child.add_local_with_drop(var.to_string(), et.clone(), false, false, false);
            let idx_usize = HirExpr {
                kind: HirExprKind::Cast {
                    expr: Box::new(HirExpr {
                        kind: HirExprKind::Place(HirPlace {
                            kind: HirPlaceKind::Local(raw_idx_local),
                            ty: Ty::I64,
                            span,
                        }),
                        ty: Ty::I64,
                        span,
                    }),
                    to: Ty::Usize,
                    kind: CastKind::Normal,
                },
                ty: Ty::Usize,
                span,
            };
            let src_ty = child.locals[src_lid].ty.clone();
            let elem_expr = if matches!(src_ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Array { .. }) {
                HirExpr {
                    kind: HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Index {
                            base: Box::new(HirPlace {
                                kind: HirPlaceKind::Local(src_lid),
                                ty: src_ty,
                                span,
                            }),
                            index: Box::new(idx_usize),
                        },
                        ty: et.clone(),
                        span,
                    }),
                    ty: et.clone(),
                    span,
                }
            } else {
                // `List[T]` via `Index.index`
                let idx_trait = (PRELUDE_MOD, "Index".to_string());
                let (idx_fid, _) = child
                    .mono
                    .instantiate_trait_method(&idx_trait, &src_ty, "index", Vec::new(), span)?
                    .ok_or_else(|| err("par for error: missing Index impl for List", span))?;
                HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(idx_fid),
                        args: vec![
                            HirArg::Value(HirExpr {
                                kind: HirExprKind::Place(HirPlace {
                                    kind: HirPlaceKind::Local(src_lid),
                                    ty: src_ty,
                                    span,
                                }),
                                ty: child.locals[src_lid].ty.clone(),
                                span,
                            }),
                            HirArg::Value(idx_usize),
                        ],
                    },
                    ty: et.clone(),
                    span,
                }
            };
            loop_prefix.push(HirStmt::Let {
                local_id: elem_local,
                value: elem_expr,
            });
        } else if idx_ty == Ty::Usize {
            let var_local = child.add_local_with_drop(var.to_string(), Ty::Usize, false, false, false);
            loop_prefix.push(HirStmt::Let {
                local_id: var_local,
                value: HirExpr {
                    kind: HirExprKind::Cast {
                        expr: Box::new(HirExpr {
                            kind: HirExprKind::Place(HirPlace {
                                kind: HirPlaceKind::Local(raw_idx_local),
                                ty: Ty::I64,
                                span,
                            }),
                            ty: Ty::I64,
                            span,
                        }),
                        to: Ty::Usize,
                        kind: CastKind::Normal,
                    },
                    ty: Ty::Usize,
                    span,
                },
            });
        } else {
            // Alias `var` directly to `raw_idx_local` (`i64`)
            child.scopes.last_mut().unwrap().insert(var.to_string(), raw_idx_local);
        }

        let mut checked_body = child.check_block(body, acc_ty_opt.as_ref())?;
        child.scopes.pop();

        if let (Some(aty), Some(acc_l), Some(red)) = (&acc_ty_opt, acc_local_opt, reduce_ast) {
            if &checked_body.ty != aty {
                return Err(err(
                    format!(
                        "par for error: reduction body yields `{}`, expected `{}`",
                        checked_body.ty.display(&child.mono.structs, &child.mono.enums),
                        aty.display(&child.mono.structs, &child.mono.enums)
                    ),
                    body.span,
                ));
            }
            if let Some(tail_e) = checked_body.tail.take() {
                let val_l = child.add_local_with_drop("__rval".into(), aty.clone(), false, false, false);
                checked_body.stmts.push(HirStmt::Let {
                    local_id: val_l,
                    value: *tail_e,
                });
                let comb_stmt = build_reduce_update_stmt(
                    acc_l,
                    val_l,
                    aty,
                    &red.op,
                    custom_op_fn,
                    span,
                );
                checked_body.stmts.push(comb_stmt);
            }
            checked_body.ty = Ty::Unit;
        }

        if !loop_prefix.is_empty() {
            loop_prefix.extend(checked_body.stmts);
            checked_body.stmts = loop_prefix;
        }

        kernel_stmts.push(HirStmt::For {
            var_local: raw_idx_local,
            start: HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(lo_local),
                    ty: Ty::I64,
                    span,
                }),
                ty: Ty::I64,
                span,
            },
            end: HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(hi_local),
                    ty: Ty::I64,
                    span,
                }),
                ty: Ty::I64,
                span,
            },
            body: checked_body,
        });

        if let (Some(aty), Some(acc_l), Some(out_l)) = (&acc_ty_opt, acc_local_opt, out_acc_local_opt) {
            kernel_stmts.push(HirStmt::Assign {
                target: HirPlace {
                    kind: HirPlaceKind::Local(out_l),
                    ty: aty.clone(),
                    span,
                },
                op: AssignOp::Assign,
                value: HirExpr {
                    kind: HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(acc_l),
                        ty: aty.clone(),
                        span,
                    }),
                    ty: aty.clone(),
                    span,
                },
            });
        }

        let kernel_locals = child.locals;
        self.mono.functions[kernel_fn_id] = Some(HirFn {
            name: kernel_name,
            is_test: false,
            export_name: None,
            is_c_abi: false,
            has_shared_ref_param: false,
            relaxed: self.in_relaxed,
            params: hir_params,
            ret_ty: Ty::Unit,
            locals: kernel_locals,
            body: HirBlock {
                stmts: kernel_stmts,
                tail: None,
                ty: Ty::Unit,
            },
        });

        let expr_ty = acc_ty_opt.clone().unwrap_or(Ty::Unit);
        let par_expr = HirExpr {
            kind: HirExprKind::ParFor {
                start: Box::new(start_i64),
                end: Box::new(end_i64),
                grain: grain_hir,
                env_struct_id,
                env_fields: env_init_exprs,
                kernel_fn_id,
                reduce_init: reduce_init_hir,
                combine_fn_id,
                acc_ty: acc_ty_opt,
            },
            ty: expr_ty.clone(),
            span,
        };
        if let Some(plan) = chunk_plan {
            Ok(HirExpr {
                kind: HirExprKind::Block(HirBlock {
                    stmts: plan.pre_stmts,
                    tail: Some(Box::new(par_expr)),
                    ty: expr_ty.clone(),
                }),
                ty: expr_ty,
                span,
            })
        } else {
            Ok(par_expr)
        }
    }

    fn build_par_combine_fn(
        &mut self,
        par_id: usize,
        op: &ParReduceOp,
        acc_ty: &Ty,
        custom_fn: Option<(usize, Option<usize>)>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let comb_id = self.mono.fn_sigs.len();
        let name = format!("__par_combine_{par_id}");
        self.mono.fn_sigs.push(FnSig {
            params: vec![
                (ParamConv::Inout, acc_ty.clone()),
                (ParamConv::Let, acc_ty.clone()),
            ],
            ret_ty: Ty::Unit,
        });
        self.mono.functions.push(None);

        let locals = vec![
            HirLocal {
                name: "dst".into(),
                ty: acc_ty.clone(),
                mutable: true,
                is_param_ptr: true,
                needs_drop: false,
            },
            HirLocal {
                name: "src".into(),
                ty: acc_ty.clone(),
                mutable: false,
                is_param_ptr: acc_ty.is_aggregate(),
                needs_drop: false,
            },
        ];
        let params = vec![
            HirParam {
                conv: ParamConv::Inout,
                name: "dst".into(),
                ty: acc_ty.clone(),
                local_id: 0,
            },
            HirParam {
                conv: ParamConv::Let,
                name: "src".into(),
                ty: acc_ty.clone(),
                local_id: 1,
            },
        ];
        let stmt = build_reduce_update_stmt(0, 1, acc_ty, op, custom_fn, span);
        self.mono.functions[comb_id] = Some(HirFn {
            name,
            is_test: false,
            export_name: None,
            is_c_abi: false,
            has_shared_ref_param: false,
            relaxed: self.in_relaxed,
            params,
            ret_ty: Ty::Unit,
            locals,
            body: HirBlock {
                stmts: vec![stmt],
                tail: None,
                ty: Ty::Unit,
            },
        });
        Ok(comb_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_par_block(
        &self,
        block: &Block,
        loop_var: Option<&str>,
        inner_loop_depth: usize,
        outer_locals: &HashMap<String, (usize, Ty, bool)>,
        local_bound: &mut HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
        written_outer: &mut HashMap<String, DisjointWriteInfo>,
        read_outer: &mut HashSet<String>,
    ) -> Result<(), SemaError> {
        let mut inner_local = local_bound.clone();
        for s in &block.stmts {
            self.analyze_par_stmt(
                s,
                loop_var,
                inner_loop_depth,
                outer_locals,
                &mut inner_local,
                inner_bounds,
                written_outer,
                read_outer,
            )?;
        }
        if let Some(t) = &block.tail {
            self.analyze_par_expr(
                t,
                loop_var,
                inner_loop_depth,
                outer_locals,
                &inner_local,
                inner_bounds,
                written_outer,
                read_outer,
            )?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_par_stmt(
        &self,
        stmt: &Stmt,
        loop_var: Option<&str>,
        inner_loop_depth: usize,
        outer_locals: &HashMap<String, (usize, Ty, bool)>,
        local_bound: &mut HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
        written_outer: &mut HashMap<String, DisjointWriteInfo>,
        read_outer: &mut HashSet<String>,
    ) -> Result<(), SemaError> {
        match &stmt.kind {
            StmtKind::Binding { name, value, .. } => {
                self.analyze_par_expr(
                    value,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                local_bound.insert(name.clone());
            }
            StmtKind::TupleBinding { names, value, .. } => {
                self.analyze_par_expr(
                    value,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                for n in names {
                    local_bound.insert(n.clone());
                }
            }
            StmtKind::Assign { target, value, .. } => {
                self.analyze_par_expr(
                    value,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let root = expr_root_ident(target);
                if let Some(rname) = root {
                    if local_bound.contains(rname) {
                        // Iteration-local write: check any index expressions inside target.
                        self.analyze_par_expr(
                            target,
                            loop_var,
                            inner_loop_depth,
                            outer_locals,
                            local_bound,
                            inner_bounds,
                            written_outer,
                            read_outer,
                        )?;
                    } else if let Some((_, oty, omut)) = outer_locals.get(rname) {
                        // Outer variable write: MUST be proven disjoint indexed write!
                        if let ExprKind::Index { base, index } = &target.kind
                            && matches!(&base.kind, ExprKind::Ident(b) if b == rname)
                        {
                            if !*omut && !matches!(oty, Ty::SliceMut(_)) {
                                return Err(err(
                                    format!(
                                        "par for error: cannot write to immutable outer `{rname}`"
                                    ),
                                    stmt.span,
                                ));
                            }
                            let Some(lv) = loop_var else {
                                return Err(err(
                                    format!(
                                        "par for error: cannot write to outer `{rname}` inside element `par for`; use index range `par for i in 0..n`"
                                    ),
                                    stmt.span,
                                ));
                            };
                            if !is_disjoint_index(index, lv, inner_bounds) {
                                return Err(err(
                                    format!(
                                        "par for error: cannot prove index into `{rname}` is disjoint across iterations (use `{rname}[{lv}]` or `{rname}[{lv} * stride + j]`)"
                                    ),
                                    index.span,
                                ));
                            }
                            self.analyze_par_expr(
                                index,
                                loop_var,
                                inner_loop_depth,
                                outer_locals,
                                local_bound,
                                inner_bounds,
                                written_outer,
                                read_outer,
                            )?;
                            written_outer.insert(
                                rname.to_string(),
                                DisjointWriteInfo,
                            );
                        } else {
                            return Err(err(
                                format!(
                                    "par for error: cannot mutate outer variable `{rname}` inside `par for`; use `reduce(+: init)` for reductions or `Atomic*`/`Mutex[T]`"
                                ),
                                stmt.span,
                            ));
                        }
                    }
                }
            }
            StmtKind::For {
                var,
                start,
                end,
                body,
            } => {
                self.analyze_par_expr(
                    start,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    end,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let mut inner_l = local_bound.clone();
                inner_l.insert(var.clone());
                let prev = if is_zero_lit(start) {
                    inner_bounds.insert(var.clone(), end.clone())
                } else {
                    None
                };
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                if is_zero_lit(start) {
                    if let Some(p) = prev {
                        inner_bounds.insert(var.clone(), p);
                    } else {
                        inner_bounds.remove(var);
                    }
                }
            }
            StmtKind::ForIter {
                bindings,
                iter,
                body,
                ..
            } => {
                self.analyze_par_expr(
                    iter,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let mut inner_l = local_bound.clone();
                for b in bindings {
                    inner_l.insert(b.clone());
                }
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::While { cond, body } => {
                self.analyze_par_expr(
                    cond,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::Loop { body } => {
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::Defer(b) | StmtKind::ErrDefer(b) => {
                self.analyze_par_block(
                    b,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            StmtKind::Expr(e) => {
                self.analyze_par_expr(
                    e,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn analyze_par_expr(
        &self,
        expr: &Expr,
        loop_var: Option<&str>,
        inner_loop_depth: usize,
        outer_locals: &HashMap<String, (usize, Ty, bool)>,
        local_bound: &HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
        written_outer: &mut HashMap<String, DisjointWriteInfo>,
        read_outer: &mut HashSet<String>,
    ) -> Result<(), SemaError> {
        match &expr.kind {
            ExprKind::Return(_) => {
                return Err(err(
                    "par for error: `return` is not allowed inside `par for`",
                    expr.span,
                ));
            }
            ExprKind::Try(_) => {
                return Err(err(
                    "par for error: `?` is not allowed inside `par for`",
                    expr.span,
                ));
            }
            ExprKind::Break => {
                if inner_loop_depth == 0 {
                    return Err(err(
                        "par for error: `break` is not allowed to exit a `par for` loop",
                        expr.span,
                    ));
                }
            }
            ExprKind::Ident(n) => {
                if !local_bound.contains(n) && outer_locals.contains_key(n) {
                    read_outer.insert(n.clone());
                }
            }
            ExprKind::Call { args, .. } => {
                for a in args {
                    if a.mark == ArgMark::Inout
                        && let Some(rn) = expr_root_ident(&a.expr)
                        && !local_bound.contains(rn)
                        && outer_locals.contains_key(rn)
                    {
                        return Err(err(
                            format!(
                                "par for error: cannot pass outer variable `&{rn}` as `inout` inside `par for`"
                            ),
                            a.span,
                        ));
                    }
                    self.analyze_par_expr(
                        &a.expr,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::MethodCall {
                base, method, args, ..
            } => {
                if let Some(rn) = expr_root_ident(base)
                    && !local_bound.contains(rn)
                    && let Some((_, oty, _)) = outer_locals.get(rn)
                {
                    // Reject mutating (`inout self`) methods on outer containers (e.g. `push`, `set`, `insert`).
                    let is_sync_interior = matches!(
                        oty,
                        Ty::Struct(sid) if self.mono.struct_origin[*sid].0 == PRELUDE_MOD
                            && matches!(
                                self.mono.struct_origin[*sid].1.as_str(),
                                "AtomicI64" | "AtomicU64" | "AtomicUsize" | "AtomicBool" | "AtomicPtr" | "Mutex" | "RwLock"
                            )
                    );
                    if !is_sync_interior
                        && matches!(
                            method.as_str(),
                            "push"
                                | "pop"
                                | "set"
                                | "insert"
                                | "remove"
                                | "clear"
                                | "push_slice"
                                | "push_str"
                                | "push_char"
                                | "push_byte"
                                | "sort"
                                | "sort_by"
                                | "retain"
                                | "swap"
                                | "update"
                                | "reserve"
                        )
                    {
                        return Err(err(
                            format!(
                                "par for error: cannot call mutating method `.{method}()` on outer variable `{rn}` inside `par for`; wrap in `Mutex[T]` or write to disjoint indices"
                            ),
                            expr.span,
                        ));
                    }
                }
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                for a in args {
                    if a.mark == ArgMark::Inout
                        && let Some(rn) = expr_root_ident(&a.expr)
                        && !local_bound.contains(rn)
                        && outer_locals.contains_key(rn)
                    {
                        return Err(err(
                            format!(
                                "par for error: cannot pass outer variable `&{rn}` as `inout` inside `par for`"
                            ),
                            a.span,
                        ));
                    }
                    self.analyze_par_expr(
                        &a.expr,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Index { base, index } => {
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    index,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::Slice { base, start, end } => {
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                if let Some(s) = start {
                    self.analyze_par_expr(
                        s,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
                if let Some(e) = end {
                    self.analyze_par_expr(
                        e,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Field { base, .. }
            | ExprKind::TupleIndex { base, .. }
            | ExprKind::Unary { expr: base, .. }
            | ExprKind::Move(base) => {
                self.analyze_par_expr(
                    base,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.analyze_par_expr(
                    lhs,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    rhs,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::ArrayLit(es) | ExprKind::TupleLit(es) => {
                for e in es {
                    self.analyze_par_expr(
                        e,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::StructLit { fields, .. } => {
                for f in fields {
                    self.analyze_par_expr(
                        &f.value,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.analyze_par_expr(
                    cond,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_block(
                    then_block,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &mut local_bound.clone(),
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                if let Some(eb) = else_branch {
                    self.analyze_par_expr(
                        eb,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        local_bound,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.analyze_par_expr(
                    scrutinee,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                for arm in arms {
                    let mut inner_l = local_bound.clone();
                    collect_pat_idents(&arm.pattern, &mut inner_l);
                    self.analyze_par_expr(
                        &arm.body,
                        loop_var,
                        inner_loop_depth,
                        outer_locals,
                        &inner_l,
                        inner_bounds,
                        written_outer,
                        read_outer,
                    )?;
                }
            }
            ExprKind::Block(b)
            | ExprKind::Unsafe(b)
            | ExprKind::Relaxed(b)
            | ExprKind::Comptime(b) => {
                self.analyze_par_block(
                    b,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &mut local_bound.clone(),
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::Closure {
                captures,
                params,
                body,
                ..
            } => {
                for c in captures {
                    if !local_bound.contains(&c.name) && outer_locals.contains_key(&c.name) {
                        if c.mode == ks_syntax::CaptureMode::Inout {
                            return Err(err(
                                format!(
                                    "par for error: cannot mutably capture `&{}` inside `par for`",
                                    c.name
                                ),
                                c.span,
                            ));
                        }
                        read_outer.insert(c.name.clone());
                    }
                }
                let mut inner_l = local_bound.clone();
                for p in params {
                    inner_l.insert(p.name.clone());
                }
                self.analyze_par_expr(
                    body,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::FStr(parts) => {
                for p in parts {
                    if let ks_syntax::FStrPart::Placeholder { expr: pe, .. } = p {
                        self.analyze_par_expr(
                            pe,
                            loop_var,
                            inner_loop_depth,
                            outer_locals,
                            local_bound,
                            inner_bounds,
                            written_outer,
                            read_outer,
                        )?;
                    }
                }
            }
            ExprKind::TaskGroup { name, body } | ExprKind::Region { name, body } => {
                let mut inner_l = local_bound.clone();
                inner_l.insert(name.clone());
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::VectorFor {
                var,
                start,
                end,
                body,
                ..
            } => {
                self.analyze_par_expr(
                    start,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                self.analyze_par_expr(
                    end,
                    loop_var,
                    inner_loop_depth,
                    outer_locals,
                    local_bound,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
                let mut inner_l = local_bound.clone();
                inner_l.insert(var.clone());
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            ExprKind::ParFor { idx_var, var, body, .. } => {
                let mut inner_l = local_bound.clone();
                if let Some(iv) = idx_var {
                    inner_l.insert(iv.clone());
                }
                inner_l.insert(var.clone());
                self.analyze_par_block(
                    body,
                    loop_var,
                    inner_loop_depth + 1,
                    outer_locals,
                    &mut inner_l,
                    inner_bounds,
                    written_outer,
                    read_outer,
                )?;
            }
            _ => {}
        }
        Ok(())
    }

    fn verify_written_reads_block(
        &self,
        block: &Block,
        loop_var: Option<&str>,
        written_outer: &HashMap<String, DisjointWriteInfo>,
        local_bound: &mut HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
    ) -> Result<(), SemaError> {
        let mut inner_l = local_bound.clone();
        for s in &block.stmts {
            match &s.kind {
                StmtKind::Binding { name, value, .. } => {
                    self.verify_written_reads_expr(value, loop_var, written_outer, &inner_l, inner_bounds)?;
                    inner_l.insert(name.clone());
                }
                StmtKind::TupleBinding { names, value, .. } => {
                    self.verify_written_reads_expr(value, loop_var, written_outer, &inner_l, inner_bounds)?;
                    for n in names {
                        inner_l.insert(n.clone());
                    }
                }
                StmtKind::Assign { value, .. } => {
                    self.verify_written_reads_expr(value, loop_var, written_outer, &inner_l, inner_bounds)?;
                }
                StmtKind::For {
                    var,
                    start,
                    end,
                    body,
                } => {
                    let mut il = inner_l.clone();
                    il.insert(var.clone());
                    let prev = if is_zero_lit(start) {
                        inner_bounds.insert(var.clone(), end.clone())
                    } else {
                        None
                    };
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut il, inner_bounds)?;
                    if is_zero_lit(start) {
                        if let Some(p) = prev {
                            inner_bounds.insert(var.clone(), p);
                        } else {
                            inner_bounds.remove(var);
                        }
                    }
                }
                StmtKind::While { cond, body } => {
                    self.verify_written_reads_expr(cond, loop_var, written_outer, &inner_l, inner_bounds)?;
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut inner_l, inner_bounds)?;
                }
                StmtKind::Loop { body } | StmtKind::Defer(body) | StmtKind::ErrDefer(body) => {
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut inner_l, inner_bounds)?;
                }
                StmtKind::ForIter { bindings, iter, body, .. } => {
                    self.verify_written_reads_expr(iter, loop_var, written_outer, &inner_l, inner_bounds)?;
                    let mut il = inner_l.clone();
                    for b in bindings {
                        il.insert(b.clone());
                    }
                    self.verify_written_reads_block(body, loop_var, written_outer, &mut il, inner_bounds)?;
                }
                StmtKind::Expr(e) => {
                    self.verify_written_reads_expr(e, loop_var, written_outer, &inner_l, inner_bounds)?;
                }
            }
        }
        if let Some(t) = &block.tail {
            self.verify_written_reads_expr(t, loop_var, written_outer, &inner_l, inner_bounds)?;
        }
        Ok(())
    }

    fn verify_written_reads_expr(
        &self,
        expr: &Expr,
        loop_var: Option<&str>,
        written_outer: &HashMap<String, DisjointWriteInfo>,
        local_bound: &HashSet<String>,
        inner_bounds: &mut HashMap<String, Expr>,
    ) -> Result<(), SemaError> {
        match &expr.kind {
            ExprKind::Index { base, index } => {
                if let ExprKind::Ident(n) = &base.kind
                    && !local_bound.contains(n)
                    && written_outer.contains_key(n)
                {
                    let ok = loop_var
                        .is_some_and(|lv| is_disjoint_index(index, lv, inner_bounds));
                    if !ok {
                        return Err(err(
                            format!(
                                "par for error: reading `{n}` at a non-disjoint index while writing to `{n}` causes a data race"
                            ),
                            expr.span,
                        ));
                    }
                }
                self.verify_written_reads_expr(index, loop_var, written_outer, local_bound, inner_bounds)?;
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                self.verify_written_reads_expr(lhs, loop_var, written_outer, local_bound, inner_bounds)?;
                self.verify_written_reads_expr(rhs, loop_var, written_outer, local_bound, inner_bounds)?;
            }
            ExprKind::Unary { expr: e, .. }
            | ExprKind::Field { base: e, .. }
            | ExprKind::TupleIndex { base: e, .. }
            | ExprKind::Move(e) => {
                self.verify_written_reads_expr(e, loop_var, written_outer, local_bound, inner_bounds)?;
            }
            ExprKind::Call { args, .. } => {
                for a in args {
                    self.verify_written_reads_expr(&a.expr, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::MethodCall { base, args, .. } => {
                self.verify_written_reads_expr(base, loop_var, written_outer, local_bound, inner_bounds)?;
                for a in args {
                    self.verify_written_reads_expr(&a.expr, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.verify_written_reads_expr(cond, loop_var, written_outer, local_bound, inner_bounds)?;
                self.verify_written_reads_block(then_block, loop_var, written_outer, &mut local_bound.clone(), inner_bounds)?;
                if let Some(eb) = else_branch {
                    self.verify_written_reads_expr(eb, loop_var, written_outer, local_bound, inner_bounds)?;
                }
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Relaxed(b) => {
                self.verify_written_reads_block(b, loop_var, written_outer, &mut local_bound.clone(), inner_bounds)?;
            }
            _ => {}
        }
        Ok(())
    }
}

fn build_reduce_update_stmt(
    acc_local: usize,
    val_local: usize,
    acc_ty: &Ty,
    op: &ParReduceOp,
    custom_fn: Option<(usize, Option<usize>)>,
    span: Span,
) -> HirStmt {
    let acc_place = HirPlace {
        kind: HirPlaceKind::Local(acc_local),
        ty: acc_ty.clone(),
        span,
    };
    let acc_e = HirExpr {
        kind: HirExprKind::Place(acc_place.clone()),
        ty: acc_ty.clone(),
        span,
    };
    let val_e = HirExpr {
        kind: HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(val_local),
            ty: acc_ty.clone(),
            span,
        }),
        ty: acc_ty.clone(),
        span,
    };
    match op {
        ParReduceOp::Add => HirStmt::Assign {
            target: acc_place,
            op: AssignOp::Assign,
            value: HirExpr {
                kind: HirExprKind::Binary {
                    op: BinOp::Add,
                    lhs: Box::new(acc_e),
                    rhs: Box::new(val_e),
                },
                ty: acc_ty.clone(),
                span,
            },
        },
        ParReduceOp::Mul => HirStmt::Assign {
            target: acc_place,
            op: AssignOp::Assign,
            value: HirExpr {
                kind: HirExprKind::Binary {
                    op: BinOp::Mul,
                    lhs: Box::new(acc_e),
                    rhs: Box::new(val_e),
                },
                ty: acc_ty.clone(),
                span,
            },
        },
        ParReduceOp::Min => HirStmt::Expr(HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinOp::Lt,
                        lhs: Box::new(val_e.clone()),
                        rhs: Box::new(acc_e),
                    },
                    ty: Ty::Bool,
                    span,
                }),
                then_block: HirBlock {
                    stmts: vec![HirStmt::Assign {
                        target: acc_place,
                        op: AssignOp::Assign,
                        value: val_e,
                    }],
                    tail: None,
                    ty: Ty::Unit,
                },
                else_branch: None,
            },
            ty: Ty::Unit,
            span,
        }),
        ParReduceOp::Max => HirStmt::Expr(HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinOp::Gt,
                        lhs: Box::new(val_e.clone()),
                        rhs: Box::new(acc_e),
                    },
                    ty: Ty::Bool,
                    span,
                }),
                then_block: HirBlock {
                    stmts: vec![HirStmt::Assign {
                        target: acc_place,
                        op: AssignOp::Assign,
                        value: val_e,
                    }],
                    tail: None,
                    ty: Ty::Unit,
                },
                else_branch: None,
            },
            ty: Ty::Unit,
            span,
        }),
        ParReduceOp::Custom(_) => {
            let (fid, env_sid_opt) = custom_fn.unwrap();
            let mut args = Vec::new();
            if let Some(esid) = env_sid_opt {
                args.push(HirArg::Value(HirExpr {
                    kind: HirExprKind::StructLit {
                        struct_id: esid,
                        fields: vec![HirExpr {
                            kind: HirExprKind::U8Lit(0),
                            ty: Ty::U8,
                            span,
                        }],
                    },
                    ty: Ty::Struct(esid),
                    span,
                }));
            }
            args.push(HirArg::Value(acc_e));
            args.push(HirArg::Value(val_e));
            HirStmt::Assign {
                target: acc_place,
                op: AssignOp::Assign,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(fid),
                        args,
                    },
                    ty: acc_ty.clone(),
                    span,
                },
            }
        }
    }
}

fn expr_root_ident(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(s) => Some(s.as_str()),
        ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } => expr_root_ident(base),
        _ => None,
    }
}

fn strip_int_cast(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::MethodCall {
            base, method, args, ..
        } if args.is_empty() && matches!(method.as_str(), "to_usize" | "to_i64" | "to_isize") => {
            strip_int_cast(base)
        }
        _ => e,
    }
}

fn is_zero_lit(e: &Expr) -> bool {
    matches!(strip_int_cast(e).kind, ExprKind::IntLit(0, _))
}

fn expr_syntactically_eq(a: &Expr, b: &Expr) -> bool {
    let a = strip_int_cast(a);
    let b = strip_int_cast(b);
    match (&a.kind, &b.kind) {
        (ExprKind::Ident(x), ExprKind::Ident(y)) => x == y,
        (ExprKind::IntLit(x, _), ExprKind::IntLit(y, _)) => x == y,
        (
            ExprKind::Binary {
                op: op1,
                lhs: l1,
                rhs: r1,
            },
            ExprKind::Binary {
                op: op2,
                lhs: l2,
                rhs: r2,
            },
        ) => op1 == op2 && expr_syntactically_eq(l1, l2) && expr_syntactically_eq(r1, r2),
        _ => false,
    }
}

/// Checks whether `idx` is provably injective/disjoint across iterations of `loop_var`:
/// - `loop_var` (with optional `.to_usize()`/`.to_i64()`)
/// - `loop_var * stride + offset` (or `stride * loop_var + offset`) where `offset` is either
///   an inner loop variable bounded by `0..stride` or an integer constant `< stride`.
fn is_disjoint_index(idx: &Expr, loop_var: &str, inner_bounds: &HashMap<String, Expr>) -> bool {
    let idx = strip_int_cast(idx);
    if matches!(&idx.kind, ExprKind::Ident(n) if n == loop_var) {
        return true;
    }
    if let ExprKind::Binary {
        op: BinOp::Add,
        lhs,
        rhs,
    } = &idx.kind
    {
        if let Some(stride) = extract_mul_by_var(lhs, loop_var)
            && is_bounded_by_stride(rhs, stride, inner_bounds)
        {
            return true;
        }
        if let Some(stride) = extract_mul_by_var(rhs, loop_var)
            && is_bounded_by_stride(lhs, stride, inner_bounds)
        {
            return true;
        }
    }
    false
}

fn extract_mul_by_var<'a>(e: &'a Expr, var: &str) -> Option<&'a Expr> {
    let e = strip_int_cast(e);
    if let ExprKind::Binary {
        op: BinOp::Mul,
        lhs,
        rhs,
    } = &e.kind
    {
        if matches!(&strip_int_cast(lhs).kind, ExprKind::Ident(n) if n == var) {
            return Some(rhs);
        }
        if matches!(&strip_int_cast(rhs).kind, ExprKind::Ident(n) if n == var) {
            return Some(lhs);
        }
    }
    None
}

fn is_bounded_by_stride(
    offset: &Expr,
    stride: &Expr,
    inner_bounds: &HashMap<String, Expr>,
) -> bool {
    let off = strip_int_cast(offset);
    let st = strip_int_cast(stride);
    match &off.kind {
        ExprKind::Ident(n) => {
            if let Some(bound) = inner_bounds.get(n) {
                return expr_syntactically_eq(bound, st);
            }
            false
        }
        ExprKind::IntLit(c, _) => {
            if let ExprKind::IntLit(s, _) = &st.kind {
                return *c < *s;
            }
            false
        }
        _ => false,
    }
}

fn collect_pat_idents(pat: &ks_syntax::Pattern, out: &mut HashSet<String>) {
    match &pat.kind {
        ks_syntax::PatternKind::Ident(s) => {
            out.insert(s.clone());
        }
        ks_syntax::PatternKind::Variant { bindings, .. } => {
            for b in bindings {
                out.insert(b.clone());
            }
        }
        ks_syntax::PatternKind::Tuple(ps) => {
            for p in ps {
                collect_pat_idents(p, out);
            }
        }
        _ => {}
    }
}
