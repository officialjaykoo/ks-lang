mod chunks;
mod races;

use std::collections::HashMap;

use ks_syntax::{
    AssignOp, BinOp, Block, Expr, ExprKind, ParamConv, ParIter, ParReduce, ParReduceOp, Span,
};

use crate::effects::block_may_exit;
use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::closures::free_vars;
use super::{err, FnChecker, FnSig, SemaError, PAR_KERNEL_BODY};

struct ParDomain {
    start: HirExpr,
    end: HirExpr,
    idx_ty: Ty,
    elem_ty_opt: Option<Ty>,
    slice_src_info: Option<(HirExpr, Ty)>,
    chunk_plan: Option<self::chunks::ParChunkPlan>,
    grain_hir: Option<Box<HirExpr>>,
    /// The name of the list that is iterated, if it is a variable.
    src_name: Option<String>,
}

/// Locals that stand for what the enclosing closure captured, by name, and what binds them. The
/// kernel gets a pointer to a local, and none to a field of the closure's environment.
#[derive(Default)]
pub(in crate::check) struct ParLent {
    locals: Vec<(String, usize)>,
    stmts: Vec<HirStmt>,
}

struct ParEnvPlan {
    /// What the names of its functions end with.
    label: String,
    env_struct_id: usize,
    captures: Vec<ParCapture>,
    slice_src_cap_idx: Option<usize>,
    chunk_cap_indices: Option<(usize, usize, Ty, bool)>,
}

/// A value the kernel receives: a variable the body uses, or part of the iteration domain.
struct ParCapture {
    name: String,
    ty: Ty,
    /// Whether it is a variable that the body names.
    is_named: bool,
    /// The value, or for an aggregate the place it is passed by pointer from.
    init: HirExpr,
    /// Whether the body may write to it. Until the body is checked: whether the variable allows it.
    written: bool,
}

impl ParCapture {
    fn conv(&self) -> ParamConv {
        if self.written && self.ty.is_aggregate() { ParamConv::Inout } else { ParamConv::Let }
    }
}

struct ParReducePlan {
    reduce_init_hir: Option<Box<HirExpr>>,
    combine_fn_id: Option<usize>,
    acc_ty_opt: Option<Ty>,
    custom_op_fn: Option<(usize, Option<usize>)>,
    /// What a part of the loop hands on: the reduced value, and for a custom operator, which has no
    /// known neutral value, `(true, value)`, or `(false, _)` if every iteration was skipped.
    part_ty: Option<Ty>,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn check_task_group(
        &mut self,
        name: &str,
        body: &Block,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        self.mono.need_job_fns(span)?;
        let tg_sid = self
            .mono
            .lang_struct(LangItem::TaskGroup, Vec::new(), span)?;
        let tg_ty = Ty::Struct(tg_sid);

        self.scopes.push(HashMap::new());
        let tg_local = self.add_local_with_drop(name.to_string(), tg_ty.clone(), false, false, true);
        let init_expr = HirExpr {
            kind: HirExprKind::StructLit {
                struct_id: tg_sid,
                fields: vec![HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrFromAddr(Ty::U8)),
                        args: vec![HirArg::Value(HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Builtin(Builtin::TaskGroupNew),
                                args: Vec::new(),
                            },
                            ty: Ty::Usize,
                            span,
                        })],
                    },
                    ty: Ty::Ptr(Box::new(Ty::U8)),
                    span,
                }],
                order: Vec::new(),
            },
            ty: tg_ty.clone(),
            span,
        };
        let let_stmt = HirStmt::Let {
            local_id: tg_local,
            value: init_expr,
        };

        let mut hb = self.check_block(body, expected)?;
        self.scopes.pop();
        let ret_ty = hb.ty.clone();
        // An error that leaves the group cancels its tasks, as with an `errdefer`: nobody gets their results.
        if self.returns_result() && block_may_exit(&hb) {
            let run = self.cancel_group(tg_local, tg_ty, span)?;
            hb.stmts.insert(0, HirStmt::ErrDefer(run, span));
        }
        hb.stmts.insert(0, let_stmt);
        Ok(HirExpr {
            kind: HirExprKind::Block(hb),
            ty: ret_ty,
            span,
        })
    }

    #[allow(clippy::too_many_arguments)]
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
        self.mono.need_job_fns(span)?;

        // 1–2. Resolve iteration domain and optional grain size.
        let mut lent = ParLent::default();
        let mut domain = self.resolve_par_domain(idx_var, var, iter, grain_ast, body, &mut lent, span)?;

        // 3–4. Collect the values the body uses and reserve `__ParEnv_N`.
        let mut env = self.check_par_captures(idx_var, var, body, &mut domain, &mut lent, span)?;

        // 5. Handle optional reduction (`reduce(op: init)`) and `__par_combine_N`.
        let reduce = self.check_par_reduce(&env.label, reduce_ast, expected, &mut lent)?;

        // 6. Build `__par_kernel_N(lo, hi, caps..., [init, inout out_acc])`, check it for races, and
        // lower to HIR.
        let (kernel_fn_id, strides) = self.build_par_kernel(
            idx_var,
            var,
            body,
            &domain,
            &mut env,
            reduce_ast,
            &reduce,
            span,
        )?;

        let (env_fields, env_written) = self.finish_par_env(&env, span)?;
        let mut pre_stmts = lent.stmts;
        pre_stmts.extend(domain.chunk_plan.take().map_or(Vec::new(), |plan| plan.pre_stmts));
        self.check_par_strides(&mut domain, &strides, &mut pre_stmts, span);

        let part_ty = reduce.part_ty.clone().unwrap_or(Ty::Unit);
        let expr_ty = reduce.acc_ty_opt.clone().unwrap_or(Ty::Unit);
        let mut par_expr = HirExpr {
            kind: HirExprKind::ParFor {
                start: Box::new(domain.start),
                end: Box::new(domain.end),
                grain: domain.grain_hir,
                env_struct_id: env.env_struct_id,
                env_fields,
                env_written,
                kernel_fn_id,
                reduce_init: reduce.reduce_init_hir,
                combine_fn_id: reduce.combine_fn_id,
                acc_ty: reduce.part_ty,
            },
            ty: part_ty.clone(),
            span,
        };
        if reduce.custom_op_fn.is_some() {
            let id = self.add_local_with_drop("__par_part".into(), part_ty.clone(), false, false, false);
            pre_stmts.push(HirStmt::Let { local_id: id, value: par_expr });
            par_expr = part_value(self::chunks::local_expr(id, &part_ty, span), &expr_ty);
        }
        if !pre_stmts.is_empty() {
            Ok(HirExpr {
                kind: HirExprKind::Block(HirBlock {
                    stmts: pre_stmts,
                    tail: Some(Box::new(par_expr)),
                    ty: expr_ty.clone(),
                    partial_drops: Vec::new(),
                }),
                ty: expr_ty,
                span,
            })
        } else {
            Ok(par_expr)
        }
    }

    /// The variable `name` of this function, or what its closure captured, and whether it may change.
    fn par_variable(&mut self, name: &str, lent: &mut ParLent, span: Span) -> Result<Option<(HirPlace, bool)>, SemaError> {
        let local = |id, ty: &Ty| HirPlace { kind: HirPlaceKind::Local(id), ty: ty.clone(), span };
        if let Some(id) = self.lookup_local(name) {
            if self.broken.contains(&id) {
                return Err(super::recover::reported());
            }
            self.check_has_place(id, span)?;
            self.check_not_moved(id, span)?;
            let l = &self.locals[id];
            return Ok(Some((local(id, &l.ty), l.mutable)));
        }
        let Some(place) = self.lookup_capture_place(name, span) else { return Ok(None) };
        let (mutable, holds_address) = (self.capture_map[name].mutable, self.capture_map[name].holds_address);
        if !place.ty.is_aggregate() {
            return Ok(Some((place, mutable)));
        }
        let ty = place.ty.clone();
        if let Some((_, id)) = lent.locals.iter().find(|(n, _)| n == name) {
            return Ok(Some((local(*id, &ty), mutable)));
        }
        let id = self.add_local_with_drop(format!("__par_{name}"), ty.clone(), mutable, true, false);
        self.locals[id].name = name.into();
        self.borrowed[id] = !self.mono.ty_is_copy(&ty);
        if holds_address {
            self.address_locals.insert(id);
        }
        lent.locals.push((name.into(), id));
        lent.stmts.push(HirStmt::BindBorrow { local_id: id, place });
        Ok(Some((local(id, &ty), mutable)))
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_par_domain(
        &mut self,
        idx_var: Option<&str>,
        var: &str,
        iter: &ParIter,
        grain_ast: Option<&Expr>,
        body: &Block,
        lent: &mut ParLent,
        span: Span,
    ) -> Result<ParDomain, SemaError> {
        let mut src_name = None;
        let mut slice_src_info: Option<(HirExpr, Ty)> = None;
        let mut chunk_plan: Option<self::chunks::ParChunkPlan> = None;
        let (start, end, idx_ty, elem_ty_opt) = match iter {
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
                let (hs, he) = self.check_range_bounds(start, end, idx_hint)?;
                if !matches!(hs.ty, Ty::I64 | Ty::Usize) || hs.ty != he.ty {
                    return Err(err(
                        "par for error: range bounds must both be `i64` or both be `usize`",
                        span,
                    ));
                }
                let ty = hs.ty.clone();
                (hs, he, ty, None)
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
                    && !self.calls_own_method(base, method)
                {
                    self.check_names_of_args(base, method, args)?;
                    let plan = self.check_par_chunk_iter(base, method, args, lent, src_ast.span)?;
                    let start_zero = HirExpr {
                        kind: HirExprKind::IntLit(0),
                        ty: Ty::I64,
                        span: src_ast.span,
                    };
                    let end_e = plan.end_i64.clone();
                    chunk_plan = Some(plan);
                    (start_zero, end_e, Ty::I64, None)
                } else {
                    let mut hsrc = self.check_expr(src_ast, None)?;
                    if let ExprKind::Ident(name) = &src_ast.kind
                        && let Some((place, _)) = self.par_variable(name, lent, src_ast.span)?
                    {
                        hsrc.kind = HirExprKind::Place(place);
                        src_name = Some(name.clone());
                    } else if matches!(hsrc.ty, Ty::Slice(_) | Ty::SliceMut(_)) {
                        // Its length and its elements are of one value.
                        let id = self.add_local_with_drop("__par_list".into(), hsrc.ty.clone(), false, false, false);
                        let bound = self::chunks::local_expr(id, &hsrc.ty, src_ast.span);
                        let value = std::mem::replace(&mut hsrc, bound);
                        lent.stmts.push(HirStmt::Let { local_id: id, value });
                    }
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
                            if self.mono.structs[*sid].lang == Some(LangItem::List) =>
                        {
                            let e = self.mono.struct_origin[*sid].2[0].clone();
                            let tk = self.mono.lang_target(LangItem::List);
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
                                .ok_or_else(|| {
                                    err("par for error: missing List.len", src_ast.span)
                                })?;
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

        Ok(ParDomain {
            start,
            end,
            idx_ty,
            elem_ty_opt,
            slice_src_info,
            chunk_plan,
            grain_hir,
            src_name,
        })
    }

    fn check_par_captures(
        &mut self,
        idx_var: Option<&str>,
        var: &str,
        body: &Block,
        domain: &mut ParDomain,
        lent: &mut ParLent,
        span: Span,
    ) -> Result<ParEnvPlan, SemaError> {
        let mut bound = vec![var];
        bound.extend(idx_var);
        let mut names = free_vars(body, &bound);
        names.sort();

        let value = |lid: usize, ty: &Ty| HirExpr {
            kind: HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(lid),
                ty: ty.clone(),
                span,
            }),
            ty: ty.clone(),
            span,
        };
        let mut captures: Vec<ParCapture> = Vec::new();
        for name in names {
            let Some((place, written)) = self.par_variable(&name, lent, span)? else {
                continue;
            };
            if domain.chunk_plan.as_ref().is_some_and(|plan| plan.src_name == name) {
                return Err(err(
                    format!(
                        "par for error: cannot access `{name}` directly inside `par for` while iterating its mutable chunks (use `{var}` instead)"
                    ),
                    span,
                ));
            }
            let ty = place.ty.clone();
            captures.push(ParCapture {
                name,
                ty: ty.clone(),
                is_named: true,
                init: HirExpr { kind: HirExprKind::Place(place), ty, span },
                written,
            });
        }

        // The slice, array or list that is iterated: `__par_src`, unless the body uses it too.
        let slice_src_cap_idx = if let Some((src, _)) = domain.slice_src_info.take() {
            let is_local = matches!(&src.kind, HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(_), .. }));
            if src.ty.is_aggregate() && !is_local {
                return Err(err(
                    "par for error: bind the array/list to a `let` variable before iterating it with `par for`",
                    span,
                ));
            }
            let shared = captures.iter().position(|c| domain.src_name.as_ref() == Some(&c.name));
            Some(shared.unwrap_or_else(|| {
                captures.push(ParCapture {
                    name: "__par_src".into(),
                    ty: src.ty.clone(),
                    is_named: false,
                    init: src,
                    written: false,
                });
                captures.len() - 1
            }))
        } else {
            None
        };

        // Mutable chunks: `__par_cbase` and `__par_csize` or `__par_offs`.
        let mut chunk_cap_indices: Option<(usize, usize, Ty, bool)> = None;
        if let Some(ref plan) = domain.chunk_plan {
            let sm_ty = Ty::SliceMut(Box::new(plan.elem_ty.clone()));
            let (base_lid, extra_lid, extra_ty, extra_name, is_offsets) = match &plan.kind {
                self::chunks::ParChunkKind::Even {
                    base_slice_local,
                    chunk_size_local,
                } => (
                    *base_slice_local,
                    *chunk_size_local,
                    Ty::Usize,
                    "__par_csize",
                    false,
                ),
                self::chunks::ParChunkKind::Offsets {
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
            let base_idx = captures.len();
            for (name, lid, ty) in [("__par_cbase", base_lid, sm_ty), (extra_name, extra_lid, extra_ty)] {
                captures.push(ParCapture {
                    name: name.into(),
                    init: value(lid, &ty),
                    ty,
                    is_named: false,
                    written: false,
                });
            }
            chunk_cap_indices = Some((base_idx, base_idx + 1, plan.elem_ty.clone(), is_offsets));
        }

        // The fields are filled in once the body is checked (`finish_par_env`).
        let env_struct_id = self.mono.structs.len();
        let label = self.mono.label();
        let env_name = format!("__ParEnv_{label}");
        self.mono.structs.push(HirStruct {
            name: env_name.clone(),
            shown: env_name.clone(),
            fields: Vec::new(),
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

        Ok(ParEnvPlan {
            label,
            env_struct_id,
            captures,
            slice_src_cap_idx,
            chunk_cap_indices,
        })
    }

    /// Fills in the environment struct. Returns the value of each field and whether the body
    /// writes through it.
    fn finish_par_env(
        &mut self,
        env: &ParEnvPlan,
        span: Span,
    ) -> Result<(Vec<HirExpr>, Vec<bool>), SemaError> {
        let mut fields: Vec<(String, Ty)> = Vec::new();
        let mut inits: Vec<HirExpr> = Vec::new();
        let mut written: Vec<bool> = Vec::new();
        for (i, c) in env.captures.iter().enumerate() {
            if c.is_named {
                self.check_par_shareable(c, span)?;
            }
            let init = match &c.init.kind {
                HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(lid), .. })
                    if c.ty.is_aggregate() =>
                {
                    let ty = Ty::CapturePtr { ty: Box::new(c.ty.clone()), mutable: c.written };
                    HirExpr { kind: HirExprKind::AddrOfLocal(*lid), ty, span }
                }
                _ => c.init.clone(),
            };
            fields.push((c.name.clone(), init.ty.clone()));
            inits.push(init);
            let is_chunk_base = env.chunk_cap_indices.as_ref().is_some_and(|(base, ..)| *base == i);
            written.push(c.written || is_chunk_base);
        }
        if fields.is_empty() {
            fields.push(("_dummy".into(), Ty::U8));
            inits.push(HirExpr { kind: HirExprKind::U8Lit(0), ty: Ty::U8, span });
            written.push(false);
        }
        self.mono.structs[env.env_struct_id].fields = fields;
        Ok((inits, written))
    }

    fn check_par_shareable(&self, c: &ParCapture, span: Span) -> Result<(), SemaError> {
        self.check_no_address(&c.name, &c.init, LangItem::Sync, span).map_err(|mut e| {
            e.message = e.message.replace("data-race error", "par for error");
            e.code = "E0034";
            e
        })?;
        let elem = match &c.ty {
            Ty::Slice(et) | Ty::SliceMut(et) => Some((**et).clone()),
            Ty::Array { elem, .. } if c.written => Some((**elem).clone()),
            Ty::Struct(sid)
                if c.written
                    && self.mono.structs[*sid].lang == Some(LangItem::List) =>
            {
                Some(self.mono.struct_origin[*sid].2[0].clone())
            }
            _ => None,
        };
        if self.mono.ty_is_sync(elem.as_ref().unwrap_or(&c.ty)) {
            return Ok(());
        }
        let (name, ty) = (&c.name, c.ty.display(&self.mono.structs, &self.mono.enums));
        Err(err(
            if c.written {
                format!("par for error: cannot write disjointly to `{name}` of type `{ty}`")
            } else {
                format!("par for error: captured variable `{name}` of type `{ty}` is not `Sync` and cannot be shared across `par for` iterations")
            },
            span,
        ))
    }

    /// Makes the loop check once, before it starts, that no index `i * stride` wraps.
    fn check_par_strides(
        &mut self,
        domain: &mut ParDomain,
        strides: &[HirExpr],
        stmts: &mut Vec<HirStmt>,
        span: Span,
    ) {
        if strides.is_empty() {
            return;
        }
        let known = crate::iter_index::literal(&domain.start).is_some();
        let may_be_negative = domain.idx_ty == Ty::I64 && !known;
        for (name, bound) in
            [("__par_start", &mut domain.start), ("__par_end", &mut domain.end)]
        {
            let ty = bound.ty.clone();
            let id = self.add_local_with_drop(name.into(), ty.clone(), false, false, false);
            let value = std::mem::replace(bound, self::chunks::local_expr(id, &ty, span));
            stmts.push(HirStmt::Let { local_id: id, value });
        }
        for k in strides {
            stmts.push(races::stride_check(&domain.start, &domain.end, may_be_negative, k, span));
        }
    }

    fn check_par_reduce(
        &mut self,
        label: &str,
        reduce_ast: Option<&ParReduce>,
        expected: Option<&Ty>,
        lent: &mut ParLent,
    ) -> Result<ParReducePlan, SemaError> {
        let Some(red) = reduce_ast else {
            return Ok(ParReducePlan {
                reduce_init_hir: None,
                combine_fn_id: None,
                acc_ty_opt: None,
                custom_op_fn: None,
                part_ty: None,
            });
        };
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
        // The pool copies the values of its parts bitwise.
        if !self.mono.ty_is_copy(&acc_ty) {
            let e = err(
                format!(
                    "par for error: reduction type `{}` is not `Copy`, and `reduce` copies it",
                    acc_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                red.span,
            );
            return Err(self.or_derive_copy(e, &acc_ty));
        }
        let custom_fn = if let ParReduceOp::Custom(op_ast) = &red.op {
            let exp_sig = Ty::FnSig {
                params: vec![acc_ty.clone(), acc_ty.clone()],
                ret: Box::new(acc_ty.clone()),
            };
            let hc = self.check_expr(op_ast, Some(&exp_sig))?;
            match hc.ty.clone() {
                Ty::Closure(cid) => {
                    let cls = &self.mono.closures[cid];
                    if cls.params != vec![acc_ty.clone(), acc_ty.clone()] || cls.ret_ty != acc_ty {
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
                    let found = (cls.call_fn_id, Some(cls.env_struct_id));
                    // So that the checks of the function around it read its body too.
                    let id = self.add_local_with_drop("__par_op".into(), hc.ty.clone(), false, false, false);
                    lent.stmts.push(HirStmt::Let { local_id: id, value: hc });
                    Some(found)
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
            if matches!(
                red.op,
                ParReduceOp::Add | ParReduceOp::Mul | ParReduceOp::Min | ParReduceOp::Max
            ) && !acc_ty.is_numeric()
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
        let (part_ty, init) = match custom_fn {
            Some(_) => (Ty::Tuple(vec![Ty::Bool, acc_ty.clone()]), some_part(true, hinit)),
            None => (acc_ty.clone(), hinit),
        };
        let comb_id = self.build_par_combine_fn(label, &red.op, &acc_ty, &part_ty, custom_fn, red.span)?;
        Ok(ParReducePlan {
            reduce_init_hir: Some(Box::new(init)),
            combine_fn_id: Some(comb_id),
            acc_ty_opt: Some(acc_ty),
            custom_op_fn: custom_fn,
            part_ty: Some(part_ty),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn build_par_kernel(
        &mut self,
        idx_var: Option<&str>,
        var: &str,
        body: &Block,
        domain: &ParDomain,
        env: &mut ParEnvPlan,
        reduce_ast: Option<&ParReduce>,
        reduce: &ParReducePlan,
        span: Span,
    ) -> Result<(usize, Vec<HirExpr>), SemaError> {
        let kernel_fn_id = self.mono.fn_sigs.len();
        let kernel_name = format!("__par_kernel_{}", env.label);
        let mut sig_params: Vec<(ParamConv, Ty)> = Vec::new();
        // Those of a `usize` range may be above `i64::MAX`.
        let bound_ty = domain.start.ty.clone();
        sig_params.extend([(ParamConv::Let, bound_ty.clone()), (ParamConv::Let, bound_ty.clone())]);
        // Conventions of the captures are set once the body is checked.
        let first_cap = sig_params.len();
        sig_params.extend(env.captures.iter().map(|c| (c.conv(), c.ty.clone())));
        if let Some(ref aty) = reduce.part_ty {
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
            partial_moved: Vec::new(),
            loops: Vec::new(),
            moved_by_loop: Default::default(),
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
            capture_map: HashMap::new(),
            body_id: PAR_KERNEL_BODY,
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

        let mut hir_params = Vec::with_capacity(sig_params.len());
        let lo_local = child.add_local_with_drop("__lo".into(), bound_ty.clone(), false, false, false);
        hir_params.push(HirParam {
            conv: ParamConv::Let,
            name: "__lo".into(),
            ty: bound_ty.clone(),
            local_id: lo_local,
        });
        let hi_local = child.add_local_with_drop("__hi".into(), bound_ty.clone(), false, false, false);
        hir_params.push(HirParam {
            conv: ParamConv::Let,
            name: "__hi".into(),
            ty: bound_ty.clone(),
            local_id: hi_local,
        });
        let mut src_local_id = None;
        let mut chunk_param_ids: Option<(usize, usize)> = None;
        let mut cap_locals = Vec::with_capacity(env.captures.len());
        for (i, c) in env.captures.iter().enumerate() {
            let (name, ty) = (c.name.clone(), c.ty.clone());
            let by_ptr = ty.is_aggregate();
            let lid = child.add_local_with_drop(name.clone(), ty.clone(), c.written, by_ptr, false);
            cap_locals.push(lid);
            hir_params.push(HirParam { conv: c.conv(), name, ty, local_id: lid });
            if env.slice_src_cap_idx == Some(i) {
                src_local_id = Some(lid);
            }
            if let Some((bi, ei, _, _)) = &env.chunk_cap_indices {
                if *bi == i {
                    chunk_param_ids = Some((lid, 0));
                } else if *ei == i {
                    if let Some((b_lid, _)) = chunk_param_ids {
                        chunk_param_ids = Some((b_lid, lid));
                    }
                }
            }
        }
        let (init_local_opt, out_acc_local_opt) = if let Some(ref aty) = reduce.part_ty {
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
            let out_l =
                child.add_local_with_drop("__out_acc".into(), aty.clone(), true, true, false);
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
        let acc_local_opt = match (&reduce.part_ty, init_local_opt, reduce_ast) {
            (Some(pty), Some(init_l), Some(red)) => {
                let acc_l =
                    child.add_local_with_drop("__acc".into(), pty.clone(), true, false, false);
                let init = self::chunks::local_expr(init_l, pty, span);
                let value = match (&red.op, &reduce.acc_ty_opt) {
                    (ParReduceOp::Add, _) => neutral(false, pty, span),
                    (ParReduceOp::Mul, _) => neutral(true, pty, span),
                    (ParReduceOp::Custom(_), Some(aty)) => some_part(false, part_value(init, aty)),
                    // The first of equal values wins, so `init` may take part more than once.
                    _ => init,
                };
                kernel_stmts.push(HirStmt::Let { local_id: acc_l, value });
                Some(acc_l)
            }
            _ => None,
        };

        child.scopes.push(HashMap::new());
        let has_index = domain.chunk_plan.is_none() && domain.elem_ty_opt.is_none();
        let counter = if has_index { var } else { "__par_i" };
        let raw_idx_local =
            child.add_local_with_drop(counter.into(), bound_ty.clone(), false, false, false);
        let mut loop_prefix: Vec<HirStmt> = Vec::new();
        if let (Some((_, _, cet, is_offsets)), Some((base_p, extra_p))) =
            (&env.chunk_cap_indices, chunk_param_ids)
        {
            loop_prefix = self::chunks::build_chunk_loop_prefix(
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
        } else if let (Some(et), Some(src_lid)) = (&domain.elem_ty_opt, src_local_id) {
            if let Some(iv) = idx_var {
                let iv_local =
                    child.add_local_with_drop(iv.to_string(), Ty::Usize, false, false, false);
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
            // As in a plain `for`, a value that is not `Copy` is only lent to the body.
            // One that owns nothing is read once.
            let is_lent = !child.mono.owns_nothing(et);
            let src_ty = child.locals[src_lid].ty.clone();
            let is_soa = matches!(&src_ty, Ty::Struct(sid) if child.mono.structs[*sid].soa_elem.is_some());
            let elem_local =
                child.add_local_with_drop(var.to_string(), et.clone(), false, is_lent && !is_soa, false);
            child.borrowed[elem_local] = !child.mono.ty_is_copy(et);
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
            // If the body also uses the list, this must read as one element of it.
            let is_captured = env.captures.iter().all(|c| c.name != "__par_src");
            let in_place = matches!(src_ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Array { .. })
                || is_captured
                || is_soa
                || is_lent;
            let src = HirPlace { kind: HirPlaceKind::Local(src_lid), ty: src_ty.clone(), span };
            if is_lent && is_soa {
                // Each use of a field reads it from the array of that field.
                let idx_local =
                    child.add_local_with_drop("__par_elem".into(), Ty::Usize, false, false, false);
                loop_prefix.push(HirStmt::Let { local_id: idx_local, value: idx_usize });
                child.soa_elem_bindings.insert(elem_local, (src, idx_local, false));
            } else if in_place {
                let place = HirPlace {
                    kind: HirPlaceKind::Index { base: Box::new(src), index: Box::new(idx_usize) },
                    ty: et.clone(),
                    span,
                };
                loop_prefix.push(if is_lent {
                    HirStmt::BindBorrow { local_id: elem_local, place }
                } else {
                    let value = HirExpr { kind: HirExprKind::Place(place), ty: et.clone(), span };
                    HirStmt::Let { local_id: elem_local, value }
                });
            } else {
                // `List[T]` via `Index.index`
                let idx_trait = child.mono.lang_key(LangItem::Index);
                let (idx_fid, _) = child
                    .mono
                    .instantiate_trait_method(&idx_trait, &src_ty, "index", Vec::new(), span)?
                    .ok_or_else(|| err("par for error: missing Index impl for List", span))?;
                let value = HirExpr {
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
                };
                loop_prefix.push(HirStmt::Let { local_id: elem_local, value });
            }
        }

        let mut checked_body = child.check_block(body, reduce.acc_ty_opt.as_ref())?;
        if reduce.acc_ty_opt.is_none() {
            child.check_tail_used(body, &checked_body)?;
        }
        child.scopes.pop();

        if let (Some(aty), Some(acc_l), Some(red)) =
            (&reduce.acc_ty_opt, acc_local_opt, reduce_ast)
        {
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
                let val_l =
                    child.add_local_with_drop("__rval".into(), aty.clone(), false, false, false);
                checked_body.stmts.push(HirStmt::Let {
                    local_id: val_l,
                    value: *tail_e,
                });
                let update = build_reduce_update_stmt(
                    acc_l,
                    self::chunks::local_expr(val_l, aty, span),
                    aty,
                    &red.op,
                    reduce.custom_op_fn,
                    span,
                );
                checked_body.stmts.extend(update);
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
                    ty: bound_ty.clone(),
                    span,
                }),
                ty: bound_ty.clone(),
                span,
            },
            end: HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Local(hi_local),
                    ty: bound_ty.clone(),
                    span,
                }),
                ty: bound_ty.clone(),
                span,
            },
            body: checked_body,
        });

        if let (Some(aty), Some(acc_l), Some(out_l)) =
            (&reduce.part_ty, acc_local_opt, out_acc_local_opt)
        {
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
                drop_old: AssignDrop::Full,
            });
        }

        let kernel_body = HirBlock {
            stmts: kernel_stmts,
            tail: None,
            ty: Ty::Unit,
            partial_drops: Vec::new(),
        };
        let outer = (env.captures.iter().zip(&cap_locals))
            .filter(|(c, _)| c.is_named)
            .map(|(_, id)| *id)
            .collect();
        let log = child.check_par_loans(&hir_params, &kernel_body, span, raw_idx_local, outer)?;
        let index = if has_index { Some(var) } else { idx_var };
        let written = races::check_races(&env.captures, &cap_locals, &log, index)?;
        let strides = races::strides_to_check(&log)
            .iter()
            .map(|k| {
                races::in_caller(k, &|id| {
                    let at = cap_locals.iter().position(|c| *c == id).expect("stride of a capture");
                    match &env.captures[at].init.kind {
                        HirExprKind::Place(p) => p.clone(),
                        _ => unreachable!("a variable is a place"),
                    }
                })
            })
            .collect();
        let mut kernel_locals = child.locals;
        for (i, (c, written)) in env.captures.iter_mut().zip(written).enumerate() {
            c.written = written;
            kernel_locals[cap_locals[i]].mutable = written;
            let param = &mut hir_params[first_cap + i];
            param.conv = c.conv();
            self.mono.fn_sigs[kernel_fn_id].params[first_cap + i].0 = param.conv;
        }
        self.mono.functions[kernel_fn_id] = Some(HirFn {
            name: kernel_name,
            is_test: false,
            export_name: None,
            is_c_abi: false,
            has_shared_ref_param: false,
            relaxed: self.in_relaxed,
            is_cold: false,
            mod_idx: self.mod_id.checked_sub(1),
            span: ks_syntax::Span::new(0, 0),
            params: hir_params,
            ret_ty: Ty::Unit,
            locals: kernel_locals,
            body: kernel_body,
        });
        Ok((kernel_fn_id, strides))
    }

    fn build_par_combine_fn(
        &mut self,
        label: &str,
        op: &ParReduceOp,
        acc_ty: &Ty,
        part_ty: &Ty,
        custom_fn: Option<(usize, Option<usize>)>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let comb_id = self.mono.fn_sigs.len();
        let name = format!("__par_combine_{label}");
        self.mono.fn_sigs.push(FnSig {
            params: vec![
                (ParamConv::Inout, part_ty.clone()),
                (ParamConv::Let, part_ty.clone()),
            ],
            ret_ty: Ty::Unit,
        });
        self.mono.functions.push(None);

        let locals = vec![
            HirLocal {
                name: "dst".into(),
                ty: part_ty.clone(),
                mutable: true,
                is_param_ptr: true,
                needs_drop: false,
            },
            HirLocal {
                name: "src".into(),
                ty: part_ty.clone(),
                mutable: false,
                is_param_ptr: part_ty.is_aggregate(),
                needs_drop: false,
            },
        ];
        let params = vec![
            HirParam {
                conv: ParamConv::Inout,
                name: "dst".into(),
                ty: part_ty.clone(),
                local_id: 0,
            },
            HirParam {
                conv: ParamConv::Let,
                name: "src".into(),
                ty: part_ty.clone(),
                local_id: 1,
            },
        ];
        let src = self::chunks::local_expr(1, part_ty, span);
        let stmts = if custom_fn.is_some() {
            let update = build_reduce_update_stmt(0, part_value(src.clone(), acc_ty), acc_ty, op, custom_fn, span);
            vec![if_stmt(part_field(src, 0, Ty::Bool), update, None, span)]
        } else {
            build_reduce_update_stmt(0, src, acc_ty, op, custom_fn, span)
        };
        self.mono.functions[comb_id] = Some(HirFn {
            name,
            is_test: false,
            export_name: None,
            is_c_abi: false,
            has_shared_ref_param: false,
            relaxed: self.in_relaxed,
            is_cold: false,
            mod_idx: self.mod_id.checked_sub(1),
            span: ks_syntax::Span::new(0, 0),
            params,
            ret_ty: Ty::Unit,
            locals,
            body: HirBlock {
                stmts,
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            },
        });
        Ok(comb_id)
    }
}

/// `{ acc = op(acc, val) }`. For a custom operator, `acc` is a part (`ParReducePlan::part_ty`), and its
/// first value is `val` itself.
fn build_reduce_update_stmt(
    acc_local: usize,
    val: HirExpr,
    acc_ty: &Ty,
    op: &ParReduceOp,
    custom_fn: Option<(usize, Option<usize>)>,
    span: Span,
) -> Vec<HirStmt> {
    let place_of = |e: &HirExpr| match &e.kind {
        HirExprKind::Place(p) => p.clone(),
        _ => unreachable!("a place"),
    };
    let set = |to: &HirExpr, value: HirExpr| HirStmt::Assign {
        target: place_of(to),
        op: AssignOp::Assign,
        value,
        drop_old: AssignDrop::Full,
    };
    let acc = self::chunks::local_expr(acc_local, acc_ty, span);
    let compare = |op| self::chunks::bin_expr(op, val.clone(), acc.clone(), Ty::Bool, span);
    let arith = |op| self::chunks::bin_expr(op, acc.clone(), val.clone(), acc_ty.clone(), span);
    vec![match op {
        ParReduceOp::Add => set(&acc, arith(BinOp::Add)),
        ParReduceOp::Mul => set(&acc, arith(BinOp::Mul)),
        ParReduceOp::Min => if_stmt(compare(BinOp::Lt), vec![set(&acc, val.clone())], None, span),
        ParReduceOp::Max => if_stmt(compare(BinOp::Gt), vec![set(&acc, val.clone())], None, span),
        ParReduceOp::Custom(_) => {
            let part_ty = Ty::Tuple(vec![Ty::Bool, acc_ty.clone()]);
            let part = self::chunks::local_expr(acc_local, &part_ty, span);
            let (has_value, acc) = (part_field(part.clone(), 0, Ty::Bool), part_value(part, acc_ty));
            let (fid, env_sid_opt) = custom_fn.expect("the function of a custom operator");
            let mut args = Vec::new();
            if let Some(esid) = env_sid_opt {
                let nothing = HirExpr { kind: HirExprKind::U8Lit(0), ty: Ty::U8, span };
                let env = HirExprKind::StructLit { struct_id: esid, fields: vec![nothing], order: Vec::new() };
                args.push(HirArg::Value(HirExpr { kind: env, ty: Ty::Struct(esid), span }));
            }
            args.push(HirArg::Value(acc.clone()));
            args.push(HirArg::Value(val.clone()));
            let call = HirExprKind::Call { callee: HirCallee::Fn(fid), args };
            let joined = HirExpr { kind: call, ty: acc_ty.clone(), span };
            let yes = HirExpr { kind: HirExprKind::BoolLit(true), ty: Ty::Bool, span };
            let first = vec![set(&acc, val.clone()), set(&has_value, yes)];
            if_stmt(has_value, vec![set(&acc, joined)], Some(first), span)
        }
    }]
}

fn if_stmt(cond: HirExpr, then: Vec<HirStmt>, other: Option<Vec<HirStmt>>, span: Span) -> HirStmt {
    let block = |stmts| HirBlock { stmts, tail: None, ty: Ty::Unit, partial_drops: Vec::new() };
    let kind = HirExprKind::If {
        cond: Box::new(cond),
        then_block: block(then),
        else_branch: other.map(|stmts| {
            Box::new(HirExpr { kind: HirExprKind::Block(block(stmts)), ty: Ty::Unit, span })
        }),
    };
    HirStmt::Expr(HirExpr { kind, ty: Ty::Unit, span })
}

fn some_part(has_value: bool, value: HirExpr) -> HirExpr {
    let (ty, span) = (Ty::Tuple(vec![Ty::Bool, value.ty.clone()]), value.span);
    let has_value = HirExpr { kind: HirExprKind::BoolLit(has_value), ty: Ty::Bool, span };
    HirExpr { kind: HirExprKind::TupleLit(vec![has_value, value]), ty, span }
}

/// Field `index` of the tuple in the place `part`.
fn part_field(part: HirExpr, index: usize, ty: Ty) -> HirExpr {
    let HirExprKind::Place(base) = part.kind else { unreachable!("a part is in a local") };
    let kind = HirPlaceKind::TupleIndex { base: Box::new(base), index };
    let place = HirPlace { kind, ty: ty.clone(), span: part.span };
    HirExpr { kind: HirExprKind::Place(place), ty, span: part.span }
}

fn part_value(part: HirExpr, acc_ty: &Ty) -> HirExpr {
    part_field(part, 1, acc_ty.clone())
}

/// The number that changes nothing when it is added, or multiplied with if `one`.
fn neutral(one: bool, ty: &Ty, span: Span) -> HirExpr {
    let kind = match ty {
        // `0.0 + -0.0` is `0.0`.
        _ if ty.is_float() => HirExprKind::FloatLit(if one { 1.0 } else { -0.0 }),
        Ty::U8 => HirExprKind::U8Lit(one as u8),
        Ty::Usize => HirExprKind::UsizeLit(one as u64),
        Ty::I64 => HirExprKind::IntLit(one as i64),
        _ => HirExprKind::IntVal(one as u128),
    };
    HirExpr { kind, ty: ty.clone(), span }
}
