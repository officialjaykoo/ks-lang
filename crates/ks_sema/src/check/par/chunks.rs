use ks_syntax::{ArgMark, BinOp, CallArg, Expr, ExprKind, Span};

use crate::hir::*;

use crate::check::modules::{TargetKey, PRELUDE_MOD};
use crate::check::{err, FnChecker, SemaError};

/// Resolved mutable-chunk iteration mode for `par for`:
/// - `Even`: `src.chunks_mut(chunk_size)`
/// - `Offsets`: `src.split_at_offsets_mut(offsets)`
pub(in crate::check) enum ParChunkKind {
    Even {
        base_slice_local: usize,
        chunk_size_local: usize,
    },
    Offsets {
        base_slice_local: usize,
        offsets_slice_local: usize,
    },
}

pub(in crate::check) struct ParChunkPlan {
    pub(in crate::check) src_name: String,
    pub(in crate::check) elem_ty: Ty,
    pub(in crate::check) kind: ParChunkKind,
    pub(in crate::check) pre_stmts: Vec<HirStmt>,
    pub(in crate::check) end_i64: HirExpr,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    /// Checks `base.chunks_mut(chunk_size)` or `base.split_at_offsets_mut(offsets)`
    /// used as the iterable of a `par for` loop.
    pub(in crate::check) fn check_par_chunk_iter(
        &mut self,
        base: &Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<ParChunkPlan, SemaError> {
        if args.len() != 1 {
            return Err(err(
                format!("par for error: `.{method}()` expects 1 argument, got {}", args.len()),
                span,
            ));
        }
        if args[0].mark != ArgMark::None {
            return Err(err(
                format!("par for error: `.{method}()` argument cannot use `&` or `move`"),
                args[0].span,
            ));
        }

        // Base must be a mutable local variable (`var` or `inout`) so we can statically
        // guarantee exclusivity and forbid direct aliasing accesses inside the `par for` body.
        let ExprKind::Ident(src_name) = &base.kind else {
            return Err(err(
                format!(
                    "par for error: `.{method}()` receiver must be a mutable local variable (`var` or `inout`)"
                ),
                base.span,
            ));
        };
        let src_lid = self.lookup_local(src_name).ok_or_else(|| {
            err(format!("undefined variable `{src_name}`"), base.span)
        })?;
        self.check_not_moved(src_lid, base.span)?;
        let src_loc = self.locals[src_lid].clone();
        if !src_loc.mutable {
            return Err(err(
                format!(
                    "par for error: cannot mutably chunk immutable variable `{src_name}` (declare it with `var` or `inout`)"
                ),
                base.span,
            ));
        }

        let (elem_ty, base_slice_expr) = match &src_loc.ty {
            Ty::SliceMut(et) => {
                let e = (**et).clone();
                let sl = HirExpr {
                    kind: HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(src_lid),
                        ty: src_loc.ty.clone(),
                        span: base.span,
                    }),
                    ty: src_loc.ty.clone(),
                    span: base.span,
                };
                (e, sl)
            }
            Ty::Array { elem, len } => {
                let e = (**elem).clone();
                let arr_ptr = HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrOf(src_loc.ty.clone())),
                        args: vec![HirArg::Inout(HirPlace {
                            kind: HirPlaceKind::Local(src_lid),
                            ty: src_loc.ty.clone(),
                            span: base.span,
                        })],
                    },
                    ty: Ty::Ptr(Box::new(src_loc.ty.clone())),
                    span: base.span,
                };
                let addr = HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::PtrAddr(src_loc.ty.clone())),
                        args: vec![HirArg::Value(arr_ptr)],
                    },
                    ty: Ty::Usize,
                    span: base.span,
                };
                let sl = HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::SliceMutFromParts(e.clone())),
                        args: vec![
                            HirArg::Value(addr),
                            HirArg::Value(HirExpr {
                                kind: HirExprKind::UsizeLit(*len as u64),
                                ty: Ty::Usize,
                                span: base.span,
                            }),
                        ],
                    },
                    ty: Ty::SliceMut(Box::new(e.clone())),
                    span: base.span,
                };
                (e, sl)
            }
            Ty::Struct(sid)
                if self.mono.struct_origin[*sid].0 == PRELUDE_MOD
                    && self.mono.struct_origin[*sid].1 == "List" =>
            {
                let e = self.mono.struct_origin[*sid].2[0].clone();
                let tk = TargetKey::Named(PRELUDE_MOD, "List".into());
                let (sm_fid, _) = self
                    .mono
                    .instantiate_inherent_method(
                        PRELUDE_MOD,
                        &tk,
                        &src_loc.ty,
                        vec![e.clone()],
                        "as_slice_mut",
                        Vec::new(),
                        base.span,
                    )?
                    .ok_or_else(|| err("par for error: missing List.as_slice_mut", base.span))?;
                let sl = HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(sm_fid),
                        args: vec![HirArg::Inout(HirPlace {
                            kind: HirPlaceKind::Local(src_lid),
                            ty: src_loc.ty.clone(),
                            span: base.span,
                        })],
                    },
                    ty: Ty::SliceMut(Box::new(e.clone())),
                    span: base.span,
                };
                (e, sl)
            }
            other => {
                return Err(err(
                    format!(
                        "par for error: `.{method}()` requires `List[T]`, `SliceMut[T]`, or `Array[T, N]`, found `{}`",
                        other.display(&self.mono.structs, &self.mono.enums)
                    ),
                    base.span,
                ));
            }
        };

        if !self.mono.ty_is_sendable(&elem_ty) {
            return Err(err(
                format!(
                    "par for error: element type `{}` is not `Sendable` and cannot be mutably chunked across threads",
                    elem_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                base.span,
            ));
        }

        let mut pre_stmts: Vec<HirStmt> = Vec::new();
        let slice_mut_ty = Ty::SliceMut(Box::new(elem_ty.clone()));
        let base_slice_local =
            self.add_local_with_drop("__par_cbase".into(), slice_mut_ty.clone(), false, false, false);
        pre_stmts.push(HirStmt::Let {
            local_id: base_slice_local,
            value: base_slice_expr,
        });

        let total_len_expr = HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Builtin(Builtin::SliceMutLen(elem_ty.clone())),
                args: vec![HirArg::Value(local_expr(base_slice_local, &slice_mut_ty, span))],
            },
            ty: Ty::Usize,
            span,
        };
        let total_len_local =
            self.add_local_with_drop("__par_clen".into(), Ty::Usize, false, false, false);
        pre_stmts.push(HirStmt::Let {
            local_id: total_len_local,
            value: total_len_expr,
        });

        if method == "chunks_mut" {
            let hcsize = self.check_expr(&args[0].expr, Some(&Ty::Usize))?;
            if hcsize.ty != Ty::Usize {
                return Err(err(
                    format!(
                        "par for error: `.chunks_mut()` expects a `usize` chunk size, found `{}`",
                        hcsize.ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    args[0].span,
                ));
            }
            let csize_local =
                self.add_local_with_drop("__par_csize".into(), Ty::Usize, false, false, false);
            pre_stmts.push(HirStmt::Let {
                local_id: csize_local,
                value: hcsize,
            });
            // Guard: chunk_size == 0 aborts (matches Rust `chunks_mut(0)` panic).
            pre_stmts.push(HirStmt::Expr(HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(bin_expr(
                        BinOp::Eq,
                        local_expr(csize_local, &Ty::Usize, span),
                        usize_lit(0, span),
                        Ty::Bool,
                        span,
                    )),
                    then_block: abort_block(span),
                    else_branch: None,
                },
                ty: Ty::Unit,
                span,
            }));

            // nchunks = if total == 0 { 0 } else { (total + csize - 1) / csize }
            let nchunks_expr = HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(bin_expr(
                        BinOp::Eq,
                        local_expr(total_len_local, &Ty::Usize, span),
                        usize_lit(0, span),
                        Ty::Bool,
                        span,
                    )),
                    then_block: HirBlock {
                        stmts: Vec::new(),
                        tail: Some(Box::new(usize_lit(0, span))),
                        ty: Ty::Usize,
                        partial_drops: Vec::new(),
                    },
                    else_branch: Some(Box::new(HirExpr {
                        kind: HirExprKind::Block(HirBlock {
                            stmts: Vec::new(),
                            tail: Some(Box::new(bin_expr(
                                BinOp::Div,
                                bin_expr(
                                    BinOp::Sub,
                                    bin_expr(
                                        BinOp::Add,
                                        local_expr(total_len_local, &Ty::Usize, span),
                                        local_expr(csize_local, &Ty::Usize, span),
                                        Ty::Usize,
                                        span,
                                    ),
                                    usize_lit(1, span),
                                    Ty::Usize,
                                    span,
                                ),
                                local_expr(csize_local, &Ty::Usize, span),
                                Ty::Usize,
                                span,
                            ))),
                            ty: Ty::Usize,
                            partial_drops: Vec::new(),
                        }),
                        ty: Ty::Usize,
                        span,
                    })),
                },
                ty: Ty::Usize,
                span,
            };
            let nchunks_local =
                self.add_local_with_drop("__par_nchunks".into(), Ty::Usize, false, false, false);
            pre_stmts.push(HirStmt::Let {
                local_id: nchunks_local,
                value: nchunks_expr,
            });

            let end_i64 = HirExpr {
                kind: HirExprKind::Cast {
                    expr: Box::new(local_expr(nchunks_local, &Ty::Usize, span)),
                    to: Ty::I64,
                    kind: CastKind::Normal,
                },
                ty: Ty::I64,
                span,
            };

            Ok(ParChunkPlan {
                src_name: src_name.clone(),
                elem_ty,
                kind: ParChunkKind::Even {
                    base_slice_local,
                    chunk_size_local: csize_local,
                },
                pre_stmts,
                end_i64,
            })
        } else {
            // `split_at_offsets_mut(offsets)`
            let hoff = self.check_expr(&args[0].expr, None)?;
            let off_slice_ty = Ty::Slice(Box::new(Ty::Usize));
            let off_slice_expr = match &hoff.ty {
                Ty::Slice(et) if **et == Ty::Usize => hoff,
                Ty::SliceMut(et) if **et == Ty::Usize => {
                    let o_tmp = self.add_local_with_drop(
                        "__par_off_tmp".into(),
                        hoff.ty.clone(),
                        false,
                        false,
                        false,
                    );
                    pre_stmts.push(HirStmt::Let {
                        local_id: o_tmp,
                        value: hoff,
                    });
                    let op = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::SliceMutPtr(Ty::Usize)),
                            args: vec![HirArg::Value(local_expr(
                                o_tmp,
                                &Ty::SliceMut(Box::new(Ty::Usize)),
                                args[0].span,
                            ))],
                        },
                        ty: Ty::Usize,
                        span: args[0].span,
                    };
                    let ol = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::SliceMutLen(Ty::Usize)),
                            args: vec![HirArg::Value(local_expr(
                                o_tmp,
                                &Ty::SliceMut(Box::new(Ty::Usize)),
                                args[0].span,
                            ))],
                        },
                        ty: Ty::Usize,
                        span: args[0].span,
                    };
                    HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::SliceFromParts(Ty::Usize)),
                            args: vec![HirArg::Value(op), HirArg::Value(ol)],
                        },
                        ty: off_slice_ty.clone(),
                        span: args[0].span,
                    }
                }
                Ty::Array { elem, len } if **elem == Ty::Usize => {
                    let HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::Local(olid),
                        ..
                    }) = &hoff.kind
                    else {
                        return Err(err(
                            "par for error: bind the offsets array to a local variable before calling `.split_at_offsets_mut()`",
                            args[0].span,
                        ));
                    };
                    let olid = *olid;
                    let arr_ty = hoff.ty.clone();
                    let arr_ptr = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrOf(arr_ty.clone())),
                            args: vec![HirArg::Inout(HirPlace {
                                kind: HirPlaceKind::Local(olid),
                                ty: arr_ty.clone(),
                                span: args[0].span,
                            })],
                        },
                        ty: Ty::Ptr(Box::new(arr_ty.clone())),
                        span: args[0].span,
                    };
                    let addr = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::PtrAddr(arr_ty)),
                            args: vec![HirArg::Value(arr_ptr)],
                        },
                        ty: Ty::Usize,
                        span: args[0].span,
                    };
                    HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::SliceFromParts(Ty::Usize)),
                            args: vec![
                                HirArg::Value(addr),
                                HirArg::Value(usize_lit(*len as u64, args[0].span)),
                            ],
                        },
                        ty: off_slice_ty.clone(),
                        span: args[0].span,
                    }
                }
                Ty::Struct(sid)
                    if self.mono.struct_origin[*sid].0 == PRELUDE_MOD
                        && self.mono.struct_origin[*sid].1 == "List"
                        && self.mono.struct_origin[*sid].2[0] == Ty::Usize =>
                {
                    let tk = TargetKey::Named(PRELUDE_MOD, "List".into());
                    let (as_fid, _) = self
                        .mono
                        .instantiate_inherent_method(
                            PRELUDE_MOD,
                            &tk,
                            &hoff.ty,
                            vec![Ty::Usize],
                            "as_slice",
                            Vec::new(),
                            args[0].span,
                        )?
                        .ok_or_else(|| err("par for error: missing List.as_slice", args[0].span))?;
                    HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(as_fid),
                            args: vec![HirArg::Value(hoff)],
                        },
                        ty: off_slice_ty.clone(),
                        span: args[0].span,
                    }
                }
                other => {
                    return Err(err(
                        format!(
                            "par for error: `.split_at_offsets_mut()` expects `Slice[usize]`, `Array[usize, K]`, or `List[usize]`, found `{}`",
                            other.display(&self.mono.structs, &self.mono.enums)
                        ),
                        args[0].span,
                    ));
                }
            };

            let off_slice_local = self.add_local_with_drop(
                "__par_offs".into(),
                off_slice_ty.clone(),
                false,
                false,
                false,
            );
            pre_stmts.push(HirStmt::Let {
                local_id: off_slice_local,
                value: off_slice_expr,
            });

            let olen_local =
                self.add_local_with_drop("__par_olen".into(), Ty::Usize, false, false, false);
            pre_stmts.push(HirStmt::Let {
                local_id: olen_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::SliceLen(Ty::Usize)),
                        args: vec![HirArg::Value(local_expr(
                            off_slice_local,
                            &off_slice_ty,
                            span,
                        ))],
                    },
                    ty: Ty::Usize,
                    span,
                },
            });

            // nchunks = if olen <= 1 { 0 } else { olen - 1 }
            let nchunks_local =
                self.add_local_with_drop("__par_nchunks".into(), Ty::Usize, false, false, false);
            pre_stmts.push(HirStmt::Let {
                local_id: nchunks_local,
                value: HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Le,
                            local_expr(olen_local, &Ty::Usize, span),
                            usize_lit(1, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: HirBlock {
                            stmts: Vec::new(),
                            tail: Some(Box::new(usize_lit(0, span))),
                            ty: Ty::Usize,
                            partial_drops: Vec::new(),
                        },
                        else_branch: Some(Box::new(HirExpr {
                            kind: HirExprKind::Block(HirBlock {
                                stmts: Vec::new(),
                                tail: Some(Box::new(bin_expr(
                                    BinOp::Sub,
                                    local_expr(olen_local, &Ty::Usize, span),
                                    usize_lit(1, span),
                                    Ty::Usize,
                                    span,
                                ))),
                                ty: Ty::Usize,
                                partial_drops: Vec::new(),
                            }),
                            ty: Ty::Usize,
                            span,
                        })),
                    },
                    ty: Ty::Usize,
                    span,
                },
            });

            // Validate once up front: offsets[0] <= offsets[1] <= ... <= offsets[nchunks] <= total_len
            let off_ptr_local =
                self.add_local_with_drop("__par_optr".into(), Ty::Usize, false, false, false);
            pre_stmts.push(HirStmt::Let {
                local_id: off_ptr_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::SlicePtr(Ty::Usize)),
                        args: vec![HirArg::Value(local_expr(
                            off_slice_local,
                            &off_slice_ty,
                            span,
                        ))],
                    },
                    ty: Ty::Usize,
                    span,
                },
            });
            let vk_local =
                self.add_local_with_drop("__par_vk".into(), Ty::Usize, false, false, false);
            let check_loop = HirStmt::For {
                var_local: vk_local,
                start: usize_lit(0, span),
                end: local_expr(nchunks_local, &Ty::Usize, span),
                body: HirBlock {
                    stmts: vec![HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Gt,
                                mem_read_usize(off_ptr_local, local_expr(vk_local, &Ty::Usize, span), span),
                                mem_read_usize(
                                    off_ptr_local,
                                    bin_expr(
                                        BinOp::Add,
                                        local_expr(vk_local, &Ty::Usize, span),
                                        usize_lit(1, span),
                                        Ty::Usize,
                                        span,
                                    ),
                                    span,
                                ),
                                Ty::Bool,
                                span,
                            )),
                            then_block: abort_block(span),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    })],
                    tail: None,
                    ty: Ty::Unit,
                    partial_drops: Vec::new(),
                },
            };
            let check_end = HirStmt::Expr(HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(bin_expr(
                        BinOp::Gt,
                        mem_read_usize(off_ptr_local, local_expr(nchunks_local, &Ty::Usize, span), span),
                        local_expr(total_len_local, &Ty::Usize, span),
                        Ty::Bool,
                        span,
                    )),
                    then_block: abort_block(span),
                    else_branch: None,
                },
                ty: Ty::Unit,
                span,
            });
            pre_stmts.push(HirStmt::Expr(HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(bin_expr(
                        BinOp::Gt,
                        local_expr(olen_local, &Ty::Usize, span),
                        usize_lit(0, span),
                        Ty::Bool,
                        span,
                    )),
                    then_block: HirBlock {
                        stmts: vec![check_loop, check_end],
                        tail: None,
                        ty: Ty::Unit,
                        partial_drops: Vec::new(),
                    },
                    else_branch: None,
                },
                ty: Ty::Unit,
                span,
            }));

            let end_i64 = HirExpr {
                kind: HirExprKind::Cast {
                    expr: Box::new(local_expr(nchunks_local, &Ty::Usize, span)),
                    to: Ty::I64,
                    kind: CastKind::Normal,
                },
                ty: Ty::I64,
                span,
            };

            Ok(ParChunkPlan {
                src_name: src_name.clone(),
                elem_ty,
                kind: ParChunkKind::Offsets {
                    base_slice_local,
                    offsets_slice_local: off_slice_local,
                },
                pre_stmts,
                end_i64,
            })
        }
    }
}

pub(in crate::check) fn build_chunk_loop_prefix(
    child: &mut FnChecker<'_, '_>,
    idx_var: Option<&str>,
    var: &str,
    elem_ty: &Ty,
    raw_idx_local: usize,
    base_slice_param: usize,
    extra_param: usize,
    is_offsets: bool,
    span: Span,
) -> Vec<HirStmt> {
    let mut stmts = Vec::new();
    let ci_local = child.add_local_with_drop(
        idx_var.unwrap_or("__par_ci").to_string(),
        Ty::Usize,
        false,
        false,
        false,
    );
    stmts.push(HirStmt::Let {
        local_id: ci_local,
        value: HirExpr {
            kind: HirExprKind::Cast {
                expr: Box::new(local_expr(raw_idx_local, &Ty::I64, span)),
                to: Ty::Usize,
                kind: CastKind::Normal,
            },
            ty: Ty::Usize,
            span,
        },
    });

    let slice_mut_ty = Ty::SliceMut(Box::new(elem_ty.clone()));
    let base_ptr_expr = HirExpr {
        kind: HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::SliceMutPtr(elem_ty.clone())),
            args: vec![HirArg::Value(local_expr(base_slice_param, &slice_mut_ty, span))],
        },
        ty: Ty::Usize,
        span,
    };
    let elem_sz_expr = HirExpr {
        kind: HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::MemSizeOf(elem_ty.clone())),
            args: Vec::new(),
        },
        ty: Ty::Usize,
        span,
    };

    let (start_local, len_local) = if is_offsets {
        let off_slice_ty = Ty::Slice(Box::new(Ty::Usize));
        let optr_local = child.add_local_with_drop("__par_op".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: optr_local,
            value: HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Builtin(Builtin::SlicePtr(Ty::Usize)),
                    args: vec![HirArg::Value(local_expr(extra_param, &off_slice_ty, span))],
                },
                ty: Ty::Usize,
                span,
            },
        });
        let s_l = child.add_local_with_drop("__par_cs".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: s_l,
            value: mem_read_usize(optr_local, local_expr(ci_local, &Ty::Usize, span), span),
        });
        let e_l = child.add_local_with_drop("__par_ce".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: e_l,
            value: mem_read_usize(
                optr_local,
                bin_expr(
                    BinOp::Add,
                    local_expr(ci_local, &Ty::Usize, span),
                    usize_lit(1, span),
                    Ty::Usize,
                    span,
                ),
                span,
            ),
        });
        let len_l = child.add_local_with_drop("__par_cl".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: len_l,
            value: bin_expr(
                BinOp::Sub,
                local_expr(e_l, &Ty::Usize, span),
                local_expr(s_l, &Ty::Usize, span),
                Ty::Usize,
                span,
            ),
        });
        (s_l, len_l)
    } else {
        let s_l = child.add_local_with_drop("__par_cs".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: s_l,
            value: bin_expr(
                BinOp::Mul,
                local_expr(ci_local, &Ty::Usize, span),
                local_expr(extra_param, &Ty::Usize, span),
                Ty::Usize,
                span,
            ),
        });
        let rem_l = child.add_local_with_drop("__par_crem".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: rem_l,
            value: bin_expr(
                BinOp::Sub,
                HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::SliceMutLen(elem_ty.clone())),
                        args: vec![HirArg::Value(local_expr(base_slice_param, &slice_mut_ty, span))],
                    },
                    ty: Ty::Usize,
                    span,
                },
                local_expr(s_l, &Ty::Usize, span),
                Ty::Usize,
                span,
            ),
        });
        let len_l = child.add_local_with_drop("__par_cl".into(), Ty::Usize, false, false, false);
        stmts.push(HirStmt::Let {
            local_id: len_l,
            value: HirExpr {
                kind: HirExprKind::If {
                    cond: Box::new(bin_expr(
                        BinOp::Lt,
                        local_expr(rem_l, &Ty::Usize, span),
                        local_expr(extra_param, &Ty::Usize, span),
                        Ty::Bool,
                        span,
                    )),
                    then_block: HirBlock {
                        stmts: Vec::new(),
                        tail: Some(Box::new(local_expr(rem_l, &Ty::Usize, span))),
                        ty: Ty::Usize,
                        partial_drops: Vec::new(),
                    },
                    else_branch: Some(Box::new(HirExpr {
                        kind: HirExprKind::Block(HirBlock {
                            stmts: Vec::new(),
                            tail: Some(Box::new(local_expr(extra_param, &Ty::Usize, span))),
                            ty: Ty::Usize,
                            partial_drops: Vec::new(),
                        }),
                        ty: Ty::Usize,
                        span,
                    })),
                },
                ty: Ty::Usize,
                span,
            },
        });
        (s_l, len_l)
    };

    let chunk_ptr = bin_expr(
        BinOp::Add,
        base_ptr_expr,
        bin_expr(
            BinOp::Mul,
            local_expr(start_local, &Ty::Usize, span),
            elem_sz_expr,
            Ty::Usize,
            span,
        ),
        Ty::Usize,
        span,
    );
    let chunk_expr = HirExpr {
        kind: HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::SliceMutFromParts(elem_ty.clone())),
            args: vec![
                HirArg::Value(chunk_ptr),
                HirArg::Value(local_expr(len_local, &Ty::Usize, span)),
            ],
        },
        ty: slice_mut_ty.clone(),
        span,
    };
    let chunk_local =
        child.add_local_with_drop(var.to_string(), slice_mut_ty, true, false, false);
    stmts.push(HirStmt::Let {
        local_id: chunk_local,
        value: chunk_expr,
    });
    stmts
}

fn local_expr(lid: usize, ty: &Ty, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(lid),
            ty: ty.clone(),
            span,
        }),
        ty: ty.clone(),
        span,
    }
}

fn usize_lit(v: u64, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::UsizeLit(v),
        ty: Ty::Usize,
        span,
    }
}

fn bin_expr(op: BinOp, lhs: HirExpr, rhs: HirExpr, ty: Ty, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
        ty,
        span,
    }
}

fn mem_read_usize(ptr_local: usize, idx: HirExpr, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::MemRead(Ty::Usize)),
            args: vec![
                HirArg::Value(local_expr(ptr_local, &Ty::Usize, span)),
                HirArg::Value(idx),
            ],
        },
        ty: Ty::Usize,
        span,
    }
}

fn abort_block(span: Span) -> HirBlock {
    HirBlock {
        stmts: vec![HirStmt::Expr(HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Builtin(Builtin::Abort),
                args: Vec::new(),
            },
            ty: Ty::Unit,
            span,
        })],
        tail: None,
        ty: Ty::Unit,
        partial_drops: Vec::new(),
    }
}
