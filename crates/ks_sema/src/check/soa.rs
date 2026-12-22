use ks_syntax::{AssignOp, BinOp, ParamConv, Span};

use crate::hir::*;

use super::modules::PRELUDE_MOD;
use super::mono::MonoContext;
use super::{err, FnSig, SemaError};

fn local_place(id: usize, ty: Ty, span: Span) -> HirPlace {
    HirPlace {
        kind: HirPlaceKind::Local(id),
        ty,
        span,
    }
}

fn local_expr(id: usize, ty: Ty, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::Place(local_place(id, ty.clone(), span)),
        ty,
        span,
    }
}

fn field_place(base: HirPlace, field_idx: usize, ty: Ty, span: Span) -> HirPlace {
    HirPlace {
        kind: HirPlaceKind::Field {
            base: Box::new(base),
            field_idx,
        },
        ty,
        span,
    }
}

fn field_expr(base: HirPlace, field_idx: usize, ty: Ty, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::Place(field_place(base, field_idx, ty.clone(), span)),
        ty,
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

fn builtin_call(builtin: Builtin, args: Vec<HirArg>, ty: Ty, span: Span) -> HirExpr {
    HirExpr {
        kind: HirExprKind::Call {
            callee: HirCallee::Builtin(builtin),
            args,
        },
        ty,
        span,
    }
}

fn unit_block(stmts: Vec<HirStmt>) -> HirBlock {
    HirBlock {
        stmts,
        tail: None,
        ty: Ty::Unit,
        partial_drops: Vec::new(),
    }
}

impl<'a> MonoContext<'a> {
    /// Synthesizes inherent `List[T]` methods when `T` is an `@soa` struct.
    /// Returns `Ok(Some((fn_id, has_self)))` if handled, or `Err` if the method is unsupported on `@soa`.
    pub(super) fn instantiate_soa_list_method(
        &mut self,
        list_sid: usize,
        elem_sid: usize,
        method_name: &str,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let elem_name = Ty::Struct(elem_sid).display(&self.structs, &self.enums);
        if matches!(
            method_name,
            "as_ptr" | "as_slice" | "as_slice_mut" | "chunks_mut" | "split_at_offsets_mut"
        ) {
            return Err(err(
                format!(
                    "`@soa` `List[{elem_name}]` stores each field in a separate array and cannot produce a contiguous view via `.{method_name}()`"
                ),
                span,
            ));
        }

        if method_name == "index" {
            let mut e = err(
                format!("`@soa` `List[{elem_name}]` stores each field in a separate array, so `.index()` cannot lend a whole element"),
                span,
            );
            e.hint = Some("read the fields in place: `ps[i].field`".into());
            return Err(e);
        }

        if matches!(method_name, "iter" | "get" | "first" | "last") {
            let elem_ty = Ty::Struct(elem_sid);
            if self.ty_is_copy(&elem_ty) {
                let fid = self.instantiate_fn(PRELUDE_MOD, &format!("__soa_{method_name}"), vec![elem_ty], span)?;
                return Ok(Some((fid, true)));
            }
            let mut e = err(
                format!("`@soa` `List[{elem_name}]` stores each field in a separate array, so `.{method_name}()` cannot lend a whole element, and `{elem_name}` is not `Copy`"),
                span,
            );
            e.hint = Some(if method_name == "iter" {
                "loop over the list itself, which reads only the fields it uses: `for p in ps { ... p.field ... }`".into()
            } else {
                "compare the index with `.len()` and read the fields in place: `ps[i].field`".into()
            });
            return Err(e);
        }
        if matches!(
            method_name,
            "iter_mut" | "into_iter" | "retain" | "insert" | "remove" | "swap_remove" | "shrink" | "filled"
        ) {
            let mut e = err(format!("`@soa` `List[{elem_name}]` does not support `.{method_name}()` here"), span);
            e.hint = Some(if method_name == "iter_mut" {
                "loop over it directly: `for m in ps.iter_mut() { m.with_mut(fn(inout p) { ... }) }`".into()
            } else {
                "use `push`, `pop`, `set`, `swap`, `truncate` or an index loop over `ps[i].field`".into()
            });
            return Err(e);
        }

        let has_self = !matches!(method_name, "new" | "with_capacity");
        let inst_key_name = format!("__soa_List__{method_name}");
        let key = (PRELUDE_MOD, inst_key_name.clone(), vec![Ty::Struct(elem_sid)]);
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, has_self)));
        }

        let elem_fields = self.structs[elem_sid].fields.clone();
        let k = elem_fields.len();
        let len_fi = k;
        let cap_fi = k + 1;
        let list_ty = Ty::Struct(list_sid);
        let elem_ty = Ty::Struct(elem_sid);

        let mangled_name = self.mangle_name(&inst_key_name, &[elem_ty.clone()]);
        let hir_fn = match method_name {
            "new" => {
                let mut f_exprs = Vec::with_capacity(k + 2);
                for (_, fty) in &elem_fields {
                    f_exprs.push(builtin_call(
                        Builtin::PtrNull(fty.clone()),
                        vec![],
                        Ty::Ptr(Box::new(fty.clone())),
                        span,
                    ));
                }
                f_exprs.push(usize_lit(0, span));
                f_exprs.push(usize_lit(0, span));
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![],
                    ret_ty: list_ty.clone(),
                    locals: vec![],
                    body: HirBlock {
                        stmts: vec![],
                        tail: Some(Box::new(HirExpr {
                            kind: HirExprKind::StructLit {
                                struct_id: list_sid,
                                fields: f_exprs,
                                order: Vec::new(),
                            },
                            ty: list_ty.clone(),
                            span,
                        })),
                        ty: list_ty.clone(),
                        partial_drops: Vec::new(),
                    },
                }
            }
            "with_capacity" => {
                let mut locals = vec![HirLocal {
                    name: "cap".into(),
                    ty: Ty::Usize,
                    mutable: false,
                    is_param_ptr: false,
                    needs_drop: false,
                }];
                let mut null_fields = Vec::with_capacity(k + 2);
                for (_, fty) in &elem_fields {
                    null_fields.push(builtin_call(
                        Builtin::PtrNull(fty.clone()),
                        vec![],
                        Ty::Ptr(Box::new(fty.clone())),
                        span,
                    ));
                }
                null_fields.push(usize_lit(0, span));
                null_fields.push(usize_lit(0, span));

                let mut stmts = vec![HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Eq,
                            local_expr(0, Ty::Usize, span),
                            usize_lit(0, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(vec![HirStmt::Expr(HirExpr {
                            kind: HirExprKind::Return {
                                value: Some(Box::new(HirExpr {
                                    kind: HirExprKind::StructLit {
                                        struct_id: list_sid,
                                        fields: null_fields,
                                        order: Vec::new(),
                                    },
                                    ty: list_ty.clone(),
                                    span,
                                })),
                                partial_drops: Vec::new(),
                            },
                            ty: Ty::Unit,
                            span,
                        })]),
                        else_branch: None,
                    },
                    ty: Ty::Unit,
                    span,
                })];

                let mut alloc_fields = Vec::with_capacity(k + 2);
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let lid = locals.len();
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    locals.push(HirLocal {
                        name: format!("p{fi}"),
                        ty: pty.clone(),
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    });
                    stmts.push(HirStmt::Let {
                        local_id: lid,
                        value: builtin_call(
                            Builtin::PtrAlloc(fty.clone()),
                            vec![HirArg::Value(local_expr(0, Ty::Usize, span))],
                            pty.clone(),
                            span,
                        ),
                    });
                    alloc_fields.push(local_expr(lid, pty, span));
                }
                alloc_fields.push(usize_lit(0, span));
                alloc_fields.push(local_expr(0, Ty::Usize, span));

                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![HirParam {
                        conv: ParamConv::Let,
                        name: "cap".into(),
                        ty: Ty::Usize,
                        local_id: 0,
                    }],
                    ret_ty: list_ty.clone(),
                    locals,
                    body: HirBlock {
                        stmts,
                        tail: Some(Box::new(HirExpr {
                            kind: HirExprKind::StructLit {
                                struct_id: list_sid,
                                fields: alloc_fields,
                                order: Vec::new(),
                            },
                            ty: list_ty.clone(),
                            span,
                        })),
                        ty: list_ty.clone(),
                        partial_drops: Vec::new(),
                    },
                }
            }
            "len" => HirFn {
                name: mangled_name,
                is_test: false,
                export_name: None,
                is_c_abi: false,
                has_shared_ref_param: false,
                relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                params: vec![HirParam {
                    conv: ParamConv::Let,
                    name: "self".into(),
                    ty: list_ty.clone(),
                    local_id: 0,
                }],
                ret_ty: Ty::Usize,
                locals: vec![HirLocal {
                    name: "self".into(),
                    ty: list_ty.clone(),
                    mutable: false,
                    is_param_ptr: true,
                    needs_drop: false,
                }],
                body: HirBlock {
                    stmts: vec![],
                    tail: Some(Box::new(field_expr(
                        local_place(0, list_ty.clone(), span),
                        len_fi,
                        Ty::Usize,
                        span,
                    ))),
                    ty: Ty::Usize,
                    partial_drops: Vec::new(),
                },
            },
            "capacity" => HirFn {
                name: mangled_name,
                is_test: false,
                export_name: None,
                is_c_abi: false,
                has_shared_ref_param: false,
                relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                params: vec![HirParam {
                    conv: ParamConv::Let,
                    name: "self".into(),
                    ty: list_ty.clone(),
                    local_id: 0,
                }],
                ret_ty: Ty::Usize,
                locals: vec![HirLocal {
                    name: "self".into(),
                    ty: list_ty.clone(),
                    mutable: false,
                    is_param_ptr: true,
                    needs_drop: false,
                }],
                body: HirBlock {
                    stmts: vec![],
                    tail: Some(Box::new(field_expr(
                        local_place(0, list_ty.clone(), span),
                        cap_fi,
                        Ty::Usize,
                        span,
                    ))),
                    ty: Ty::Usize,
                    partial_drops: Vec::new(),
                },
            },
            "is_empty" => HirFn {
                name: mangled_name,
                is_test: false,
                export_name: None,
                is_c_abi: false,
                has_shared_ref_param: false,
                relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                params: vec![HirParam {
                    conv: ParamConv::Let,
                    name: "self".into(),
                    ty: list_ty.clone(),
                    local_id: 0,
                }],
                ret_ty: Ty::Bool,
                locals: vec![HirLocal {
                    name: "self".into(),
                    ty: list_ty.clone(),
                    mutable: false,
                    is_param_ptr: true,
                    needs_drop: false,
                }],
                body: HirBlock {
                    stmts: vec![],
                    tail: Some(Box::new(bin_expr(
                        BinOp::Eq,
                        field_expr(local_place(0, list_ty.clone(), span), len_fi, Ty::Usize, span),
                        usize_lit(0, span),
                        Ty::Bool,
                        span,
                    ))),
                    ty: Ty::Bool,
                    partial_drops: Vec::new(),
                },
            },
            "reserve" => {
                // locals: 0=self, 1=additional, 2=needed, 3=new_cap
                let locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "additional".into(),
                        ty: Ty::Usize,
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "needed".into(),
                        ty: Ty::Usize,
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "new_cap".into(),
                        ty: Ty::Usize,
                        mutable: true,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let mut stmts = vec![
                    HirStmt::Let {
                        local_id: 2,
                        value: bin_expr(
                            BinOp::Add,
                            field_expr(sp.clone(), len_fi, Ty::Usize, span),
                            local_expr(1, Ty::Usize, span),
                            Ty::Usize,
                            span,
                        ),
                    },
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Le,
                                local_expr(2, Ty::Usize, span),
                                field_expr(sp.clone(), cap_fi, Ty::Usize, span),
                                Ty::Bool,
                                span,
                            )),
                            then_block: unit_block(vec![HirStmt::Expr(HirExpr {
                                kind: HirExprKind::Return {
                                    value: None,
                                    partial_drops: Vec::new(),
                                },
                                ty: Ty::Unit,
                                span,
                            })]),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                    HirStmt::Let {
                        local_id: 3,
                        value: bin_expr(
                            BinOp::Mul,
                            field_expr(sp.clone(), cap_fi, Ty::Usize, span),
                            usize_lit(2, span),
                            Ty::Usize,
                            span,
                        ),
                    },
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Lt,
                                local_expr(3, Ty::Usize, span),
                                usize_lit(4, span),
                                Ty::Bool,
                                span,
                            )),
                            then_block: unit_block(vec![HirStmt::Assign {
                                target: local_place(3, Ty::Usize, span),
                                op: AssignOp::Assign,
                                value: usize_lit(4, span),
                                drop_old: AssignDrop::Full,
                            }]),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Lt,
                                local_expr(3, Ty::Usize, span),
                                local_expr(2, Ty::Usize, span),
                                Ty::Bool,
                                span,
                            )),
                            then_block: unit_block(vec![HirStmt::Assign {
                                target: local_place(3, Ty::Usize, span),
                                op: AssignOp::Assign,
                                value: local_expr(2, Ty::Usize, span),
                                drop_old: AssignDrop::Full,
                            }]),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                ];
                let mut alloc_stmts = Vec::with_capacity(k);
                let mut realloc_stmts = Vec::with_capacity(k);
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    alloc_stmts.push(HirStmt::Assign {
                        target: field_place(sp.clone(), fi, pty.clone(), span),
                        op: AssignOp::Assign,
                        value: builtin_call(
                            Builtin::PtrAlloc(fty.clone()),
                            vec![HirArg::Value(local_expr(3, Ty::Usize, span))],
                            pty.clone(),
                            span,
                        ),
                        drop_old: AssignDrop::Full,
                    });
                    realloc_stmts.push(HirStmt::Assign {
                        target: field_place(sp.clone(), fi, pty.clone(), span),
                        op: AssignOp::Assign,
                        value: builtin_call(
                            Builtin::PtrRealloc(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                                HirArg::Value(field_expr(sp.clone(), cap_fi, Ty::Usize, span)),
                                HirArg::Value(local_expr(3, Ty::Usize, span)),
                            ],
                            pty,
                            span,
                        ),
                        drop_old: AssignDrop::Full,
                    });
                }
                stmts.push(HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Eq,
                            field_expr(sp.clone(), cap_fi, Ty::Usize, span),
                            usize_lit(0, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(alloc_stmts),
                        else_branch: Some(Box::new(HirExpr {
                            kind: HirExprKind::Block(unit_block(realloc_stmts)),
                            ty: Ty::Unit,
                            span,
                        })),
                    },
                    ty: Ty::Unit,
                    span,
                }));
                stmts.push(HirStmt::Assign {
                    target: field_place(sp, cap_fi, Ty::Usize, span),
                    op: AssignOp::Assign,
                    value: local_expr(3, Ty::Usize, span),
                    drop_old: AssignDrop::Full,
                });
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![
                        HirParam {
                            conv: ParamConv::Inout,
                            name: "self".into(),
                            ty: list_ty.clone(),
                            local_id: 0,
                        },
                        HirParam {
                            conv: ParamConv::Let,
                            name: "additional".into(),
                            ty: Ty::Usize,
                            local_id: 1,
                        },
                    ],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(stmts),
                }
            }
            "push" => {
                let reserve_id = self
                    .instantiate_soa_list_method(list_sid, elem_sid, "reserve", span)?
                    .unwrap()
                    .0;
                // locals: 0=self, 1=val
                let locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "val".into(),
                        ty: elem_ty.clone(),
                        mutable: false,
                        is_param_ptr: true,
                        needs_drop: false, // ownership transferred into field arrays
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let vp = local_place(1, elem_ty.clone(), span);
                let mut stmts = vec![HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Eq,
                            field_expr(sp.clone(), len_fi, Ty::Usize, span),
                            field_expr(sp.clone(), cap_fi, Ty::Usize, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(vec![HirStmt::Expr(HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Fn(reserve_id),
                                args: vec![
                                    HirArg::Inout(sp.clone()),
                                    HirArg::Value(usize_lit(1, span)),
                                ],
                            },
                            ty: Ty::Unit,
                            span,
                        })]),
                        else_branch: None,
                    },
                    ty: Ty::Unit,
                    span,
                })];
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    stmts.push(HirStmt::Expr(builtin_call(
                        Builtin::PtrWriteAt(fty.clone()),
                        vec![
                            HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                            HirArg::Value(field_expr(sp.clone(), len_fi, Ty::Usize, span)),
                            HirArg::Value(field_expr(vp.clone(), fi, fty.clone(), span)),
                        ],
                        Ty::Unit,
                        span,
                    )));
                }
                stmts.push(HirStmt::Assign {
                    target: field_place(sp, len_fi, Ty::Usize, span),
                    op: AssignOp::AddAssign,
                    value: usize_lit(1, span),
                    drop_old: AssignDrop::Full,
                });
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![
                        HirParam {
                            conv: ParamConv::Inout,
                            name: "self".into(),
                            ty: list_ty.clone(),
                            local_id: 0,
                        },
                        HirParam {
                            conv: ParamConv::Sink,
                            name: "val".into(),
                            ty: elem_ty.clone(),
                            local_id: 1,
                        },
                    ],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(stmts),
                }
            }
            "pop" => {
                let opt_eid = self.lang_enum(
                    LangItem::Option,
                    vec![elem_ty.clone()],
                    span,
                )?;
                let opt_ty = Ty::Enum(opt_eid);
                let locals = vec![HirLocal {
                    name: "self".into(),
                    ty: list_ty.clone(),
                    mutable: true,
                    is_param_ptr: true,
                    needs_drop: false,
                }];
                let sp = local_place(0, list_ty.clone(), span);
                let mut f_reads = Vec::with_capacity(k);
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    f_reads.push(builtin_call(
                        Builtin::PtrReadAt(fty.clone()),
                        vec![
                            HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                            HirArg::Value(field_expr(sp.clone(), len_fi, Ty::Usize, span)),
                        ],
                        fty.clone(),
                        span,
                    ));
                }
                let stmts = vec![
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Eq,
                                field_expr(sp.clone(), len_fi, Ty::Usize, span),
                                usize_lit(0, span),
                                Ty::Bool,
                                span,
                            )),
                            then_block: unit_block(vec![HirStmt::Expr(HirExpr {
                                kind: HirExprKind::Return {
                                    value: Some(Box::new(HirExpr {
                                        kind: HirExprKind::EnumLit {
                                            enum_id: opt_eid,
                                            variant_idx: 1, // None
                                            fields: vec![],
                                            order: Vec::new(),
                                        },
                                        ty: opt_ty.clone(),
                                        span,
                                    })),
                                    partial_drops: Vec::new(),
                                },
                                ty: Ty::Unit,
                                span,
                            })]),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                    HirStmt::Assign {
                        target: field_place(sp, len_fi, Ty::Usize, span),
                        op: AssignOp::SubAssign,
                        value: usize_lit(1, span),
                        drop_old: AssignDrop::Full,
                    },
                ];
                let some_val = HirExpr {
                    kind: HirExprKind::EnumLit {
                        enum_id: opt_eid,
                        variant_idx: 0, // Some
                        fields: vec![HirExpr {
                            kind: HirExprKind::StructLit {
                                struct_id: elem_sid,
                                fields: f_reads,
                                order: Vec::new(),
                            },
                            ty: elem_ty.clone(),
                            span,
                        }],
                        order: Vec::new(),
                    },
                    ty: opt_ty.clone(),
                    span,
                };
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![HirParam {
                        conv: ParamConv::Inout,
                        name: "self".into(),
                        ty: list_ty.clone(),
                        local_id: 0,
                    }],
                    ret_ty: opt_ty.clone(),
                    locals,
                    body: HirBlock {
                        stmts,
                        tail: Some(Box::new(some_val)),
                        ty: opt_ty,
                        partial_drops: Vec::new(),
                    },
                }
            }
            "set" => {
                // locals: 0=self, 1=idx, 2=val
                let locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "idx".into(),
                        ty: Ty::Usize,
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "val".into(),
                        ty: elem_ty.clone(),
                        mutable: false,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let vp = local_place(2, elem_ty.clone(), span);
                let mut stmts = vec![HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Ge,
                            local_expr(1, Ty::Usize, span),
                            field_expr(sp.clone(), len_fi, Ty::Usize, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(vec![HirStmt::Expr(builtin_call(
                            Builtin::Abort,
                            vec![],
                            Ty::Unit,
                            span,
                        ))]),
                        else_branch: None,
                    },
                    ty: Ty::Unit,
                    span,
                })];
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    if self.ty_needs_drop(fty) {
                        stmts.push(HirStmt::Expr(builtin_call(
                            Builtin::PtrDropInPlace(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                                HirArg::Value(local_expr(1, Ty::Usize, span)),
                            ],
                            Ty::Unit,
                            span,
                        )));
                    }
                    stmts.push(HirStmt::Expr(builtin_call(
                        Builtin::PtrWriteAt(fty.clone()),
                        vec![
                            HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                            HirArg::Value(local_expr(1, Ty::Usize, span)),
                            HirArg::Value(field_expr(vp.clone(), fi, fty.clone(), span)),
                        ],
                        Ty::Unit,
                        span,
                    )));
                }
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![
                        HirParam {
                            conv: ParamConv::Inout,
                            name: "self".into(),
                            ty: list_ty.clone(),
                            local_id: 0,
                        },
                        HirParam {
                            conv: ParamConv::Let,
                            name: "idx".into(),
                            ty: Ty::Usize,
                            local_id: 1,
                        },
                        HirParam {
                            conv: ParamConv::Sink,
                            name: "val".into(),
                            ty: elem_ty.clone(),
                            local_id: 2,
                        },
                    ],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(stmts),
                }
            }
            "swap" => {
                // locals: 0=self, 1=i, 2=j, then 2 temps per field
                let mut locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "i".into(),
                        ty: Ty::Usize,
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "j".into(),
                        ty: Ty::Usize,
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let mut stmts = vec![
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Or,
                                bin_expr(
                                    BinOp::Ge,
                                    local_expr(1, Ty::Usize, span),
                                    field_expr(sp.clone(), len_fi, Ty::Usize, span),
                                    Ty::Bool,
                                    span,
                                ),
                                bin_expr(
                                    BinOp::Ge,
                                    local_expr(2, Ty::Usize, span),
                                    field_expr(sp.clone(), len_fi, Ty::Usize, span),
                                    Ty::Bool,
                                    span,
                                ),
                                Ty::Bool,
                                span,
                            )),
                            then_block: unit_block(vec![HirStmt::Expr(builtin_call(
                                Builtin::Abort,
                                vec![],
                                Ty::Unit,
                                span,
                            ))]),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::If {
                            cond: Box::new(bin_expr(
                                BinOp::Eq,
                                local_expr(1, Ty::Usize, span),
                                local_expr(2, Ty::Usize, span),
                                Ty::Bool,
                                span,
                            )),
                            then_block: unit_block(vec![HirStmt::Expr(HirExpr {
                                kind: HirExprKind::Return {
                                    value: None,
                                    partial_drops: Vec::new(),
                                },
                                ty: Ty::Unit,
                                span,
                            })]),
                            else_branch: None,
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                ];
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    let a_id = locals.len();
                    locals.push(HirLocal {
                        name: format!("a{fi}"),
                        ty: fty.clone(),
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    });
                    let b_id = locals.len();
                    locals.push(HirLocal {
                        name: format!("b{fi}"),
                        ty: fty.clone(),
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    });
                    stmts.push(HirStmt::Let {
                        local_id: a_id,
                        value: builtin_call(
                            Builtin::PtrReadAt(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                                HirArg::Value(local_expr(1, Ty::Usize, span)),
                            ],
                            fty.clone(),
                            span,
                        ),
                    });
                    stmts.push(HirStmt::Let {
                        local_id: b_id,
                        value: builtin_call(
                            Builtin::PtrReadAt(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                                HirArg::Value(local_expr(2, Ty::Usize, span)),
                            ],
                            fty.clone(),
                            span,
                        ),
                    });
                    stmts.push(HirStmt::Expr(builtin_call(
                        Builtin::PtrWriteAt(fty.clone()),
                        vec![
                            HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                            HirArg::Value(local_expr(1, Ty::Usize, span)),
                            HirArg::Value(local_expr(b_id, fty.clone(), span)),
                        ],
                        Ty::Unit,
                        span,
                    )));
                    stmts.push(HirStmt::Expr(builtin_call(
                        Builtin::PtrWriteAt(fty.clone()),
                        vec![
                            HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                            HirArg::Value(local_expr(2, Ty::Usize, span)),
                            HirArg::Value(local_expr(a_id, fty.clone(), span)),
                        ],
                        Ty::Unit,
                        span,
                    )));
                }
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![
                        HirParam {
                            conv: ParamConv::Inout,
                            name: "self".into(),
                            ty: list_ty.clone(),
                            local_id: 0,
                        },
                        HirParam {
                            conv: ParamConv::Let,
                            name: "i".into(),
                            ty: Ty::Usize,
                            local_id: 1,
                        },
                        HirParam {
                            conv: ParamConv::Let,
                            name: "j".into(),
                            ty: Ty::Usize,
                            local_id: 2,
                        },
                    ],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(stmts),
                }
            }
            "truncate" => {
                // locals: 0=self, 1=new_len, 2=idx
                let locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "new_len".into(),
                        ty: Ty::Usize,
                        mutable: false,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "idx".into(),
                        ty: Ty::Usize,
                        mutable: true,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let mut stmts = vec![HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Ge,
                            local_expr(1, Ty::Usize, span),
                            field_expr(sp.clone(), len_fi, Ty::Usize, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(vec![HirStmt::Expr(HirExpr {
                            kind: HirExprKind::Return {
                                value: None,
                                partial_drops: Vec::new(),
                            },
                            ty: Ty::Unit,
                            span,
                        })]),
                        else_branch: None,
                    },
                    ty: Ty::Unit,
                    span,
                })];
                let mut drop_stmts = Vec::new();
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    if self.ty_needs_drop(fty) {
                        let pty = Ty::Ptr(Box::new(fty.clone()));
                        drop_stmts.push(HirStmt::Expr(builtin_call(
                            Builtin::PtrDropInPlace(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                                HirArg::Value(local_expr(2, Ty::Usize, span)),
                            ],
                            Ty::Unit,
                            span,
                        )));
                    }
                }
                if !drop_stmts.is_empty() {
                    stmts.push(HirStmt::For {
                        var_local: 2,
                        start: local_expr(1, Ty::Usize, span),
                        end: field_expr(sp.clone(), len_fi, Ty::Usize, span),
                        body: unit_block(drop_stmts),
                    });
                }
                stmts.push(HirStmt::Assign {
                    target: field_place(sp, len_fi, Ty::Usize, span),
                    op: AssignOp::Assign,
                    value: local_expr(1, Ty::Usize, span),
                    drop_old: AssignDrop::Full,
                });
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![
                        HirParam {
                            conv: ParamConv::Inout,
                            name: "self".into(),
                            ty: list_ty.clone(),
                            local_id: 0,
                        },
                        HirParam {
                            conv: ParamConv::Let,
                            name: "new_len".into(),
                            ty: Ty::Usize,
                            local_id: 1,
                        },
                    ],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(stmts),
                }
            }
            "clear" => {
                let trunc_id = self
                    .instantiate_soa_list_method(list_sid, elem_sid, "truncate", span)?
                    .unwrap()
                    .0;
                let locals = vec![HirLocal {
                    name: "self".into(),
                    ty: list_ty.clone(),
                    mutable: true,
                    is_param_ptr: true,
                    needs_drop: false,
                }];
                let sp = local_place(0, list_ty.clone(), span);
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![HirParam {
                        conv: ParamConv::Inout,
                        name: "self".into(),
                        ty: list_ty.clone(),
                        local_id: 0,
                    }],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(vec![HirStmt::Expr(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(trunc_id),
                            args: vec![HirArg::Inout(sp), HirArg::Value(usize_lit(0, span))],
                        },
                        ty: Ty::Unit,
                        span,
                    })]),
                }
            }
            _ => return Ok(None),
        };

        let sig_params = hir_fn
            .params
            .iter()
            .map(|p| (p.conv, p.ty.clone()))
            .collect();
        let ret_ty = hir_fn.ret_ty.clone();
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig {
            params: sig_params,
            ret_ty,
        });
        self.functions.push(Some(hir_fn));
        self.fn_insts.insert(key, fn_id);
        if method_name == "len" {
            self.len_fns.insert(fn_id);
        }
        Ok(Some((fn_id, has_self)))
    }

    /// Synthesizes `Drop.drop` and `Copyable.copy` for `@soa` `List[T]`.
    pub(super) fn instantiate_soa_list_trait_method(
        &mut self,
        list_sid: usize,
        elem_sid: usize,
        item: LangItem,
        method_name: &str,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let inst_key_name = format!("__soa_List__{}__{method_name}", item.text());
        let key = (PRELUDE_MOD, inst_key_name.clone(), vec![Ty::Struct(elem_sid)]);
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, true)));
        }

        let elem_fields = self.structs[elem_sid].fields.clone();
        let k = elem_fields.len();
        let len_fi = k;
        let cap_fi = k + 1;
        let list_ty = Ty::Struct(list_sid);
        let elem_ty = Ty::Struct(elem_sid);
        let mangled_name = self.mangle_name(&inst_key_name, &[elem_ty.clone()]);

        let hir_fn = match (item, method_name) {
            (LangItem::Drop, "drop") => {
                // locals: 0=self, 1=idx
                let locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "idx".into(),
                        ty: Ty::Usize,
                        mutable: true,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let mut drop_elem_stmts = Vec::new();
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    if self.ty_needs_drop(fty) {
                        let pty = Ty::Ptr(Box::new(fty.clone()));
                        drop_elem_stmts.push(HirStmt::Expr(builtin_call(
                            Builtin::PtrDropInPlace(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                                HirArg::Value(local_expr(1, Ty::Usize, span)),
                            ],
                            Ty::Unit,
                            span,
                        )));
                    }
                }
                let mut free_stmts = Vec::with_capacity(k + 1);
                if !drop_elem_stmts.is_empty() {
                    free_stmts.push(HirStmt::For {
                        var_local: 1,
                        start: usize_lit(0, span),
                        end: field_expr(sp.clone(), len_fi, Ty::Usize, span),
                        body: unit_block(drop_elem_stmts),
                    });
                }
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    free_stmts.push(HirStmt::Expr(builtin_call(
                        Builtin::PtrDealloc(fty.clone()),
                        vec![
                            HirArg::Value(field_expr(sp.clone(), fi, pty, span)),
                            HirArg::Value(field_expr(sp.clone(), cap_fi, Ty::Usize, span)),
                        ],
                        Ty::Unit,
                        span,
                    )));
                }
                let body_stmts = vec![HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Gt,
                            field_expr(sp, cap_fi, Ty::Usize, span),
                            usize_lit(0, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(free_stmts),
                        else_branch: None,
                    },
                    ty: Ty::Unit,
                    span,
                })];
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![HirParam {
                        conv: ParamConv::Inout,
                        name: "self".into(),
                        ty: list_ty.clone(),
                        local_id: 0,
                    }],
                    ret_ty: Ty::Unit,
                    locals,
                    body: unit_block(body_stmts),
                }
            }
            (LangItem::Copyable, "copy") => {
                // Only valid if all fields are Copy or Copyable
                let with_cap_id = self
                    .instantiate_soa_list_method(list_sid, elem_sid, "with_capacity", span)?
                    .unwrap()
                    .0;
                // locals: 0=self, 1=dst, 2=idx, plus non-Copy read temps
                let mut locals = vec![
                    HirLocal {
                        name: "self".into(),
                        ty: list_ty.clone(),
                        mutable: false,
                        is_param_ptr: true,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "dst".into(),
                        ty: list_ty.clone(),
                        mutable: true,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                    HirLocal {
                        name: "idx".into(),
                        ty: Ty::Usize,
                        mutable: true,
                        is_param_ptr: false,
                        needs_drop: false,
                    },
                ];
                let sp = local_place(0, list_ty.clone(), span);
                let dp = local_place(1, list_ty.clone(), span);
                let mut stmts = vec![HirStmt::Let {
                    local_id: 1,
                    value: HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(with_cap_id),
                            args: vec![HirArg::Value(field_expr(
                                sp.clone(),
                                len_fi,
                                Ty::Usize,
                                span,
                            ))],
                        },
                        ty: list_ty.clone(),
                        span,
                    },
                }];
                let mut copy_stmts = Vec::new();
                for (fi, (_, fty)) in elem_fields.iter().enumerate() {
                    let pty = Ty::Ptr(Box::new(fty.clone()));
                    if self.ty_is_copy(fty) {
                        copy_stmts.push(HirStmt::Expr(builtin_call(
                            Builtin::PtrCopyNonoverlapping(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                                HirArg::Value(field_expr(dp.clone(), fi, pty, span)),
                                HirArg::Value(field_expr(sp.clone(), len_fi, Ty::Usize, span)),
                            ],
                            Ty::Unit,
                            span,
                        )));
                    } else {
                        let copy_trait = self.lang_key(LangItem::Copyable);
                        let Some((cfid, true)) = self.instantiate_trait_method(
                            &copy_trait,
                            fty,
                            "copy",
                            Vec::new(),
                            span,
                        )?
                        else {
                            return Err(err(
                                format!(
                                    "cannot copy `@soa` `List[{}]`: field type `{}` does not implement `Copyable`",
                                    self.structs[elem_sid].name,
                                    fty.display(&self.structs, &self.enums)
                                ),
                                span,
                            ));
                        };
                        let tmp_id = locals.len();
                        locals.push(HirLocal {
                            name: format!("c_tmp_{fi}"),
                            ty: fty.clone(),
                            mutable: false,
                            is_param_ptr: false,
                            needs_drop: false, // borrowed read from self; must not drop
                        });
                        let read_v = builtin_call(
                            Builtin::PtrReadAt(fty.clone()),
                            vec![
                                HirArg::Value(field_expr(sp.clone(), fi, pty.clone(), span)),
                                HirArg::Value(local_expr(2, Ty::Usize, span)),
                            ],
                            fty.clone(),
                            span,
                        );
                        let copied_v = HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Fn(cfid),
                                args: vec![HirArg::Value(local_expr(tmp_id, fty.clone(), span))],
                            },
                            ty: fty.clone(),
                            span,
                        };
                        copy_stmts.push(HirStmt::For {
                            var_local: 2,
                            start: usize_lit(0, span),
                            end: field_expr(sp.clone(), len_fi, Ty::Usize, span),
                            body: unit_block(vec![
                                HirStmt::Let {
                                    local_id: tmp_id,
                                    value: read_v,
                                },
                                HirStmt::Expr(builtin_call(
                                    Builtin::PtrWriteAt(fty.clone()),
                                    vec![
                                        HirArg::Value(field_expr(dp.clone(), fi, pty, span)),
                                        HirArg::Value(local_expr(2, Ty::Usize, span)),
                                        HirArg::Value(copied_v),
                                    ],
                                    Ty::Unit,
                                    span,
                                )),
                            ]),
                        });
                    }
                }
                stmts.push(HirStmt::Expr(HirExpr {
                    kind: HirExprKind::If {
                        cond: Box::new(bin_expr(
                            BinOp::Gt,
                            field_expr(sp.clone(), len_fi, Ty::Usize, span),
                            usize_lit(0, span),
                            Ty::Bool,
                            span,
                        )),
                        then_block: unit_block(copy_stmts),
                        else_branch: None,
                    },
                    ty: Ty::Unit,
                    span,
                }));
                stmts.push(HirStmt::Assign {
                    target: field_place(dp.clone(), len_fi, Ty::Usize, span),
                    op: AssignOp::Assign,
                    value: field_expr(sp, len_fi, Ty::Usize, span),
                    drop_old: AssignDrop::Full,
                });
                HirFn {
                    name: mangled_name,
                    is_test: false,
                    export_name: None,
                    is_c_abi: false,
                    has_shared_ref_param: false,
                    relaxed: false,
                    is_cold: false,
                    mod_idx: None,
                    span: ks_syntax::Span::new(0, 0),
                    params: vec![HirParam {
                        conv: ParamConv::Let,
                        name: "self".into(),
                        ty: list_ty.clone(),
                        local_id: 0,
                    }],
                    ret_ty: list_ty.clone(),
                    locals,
                    body: HirBlock {
                        stmts,
                        tail: Some(Box::new(local_expr(1, list_ty.clone(), span))),
                        ty: list_ty,
                        partial_drops: Vec::new(),
                    },
                }
            }
            _ => return Ok(None),
        };

        let sig_params = hir_fn
            .params
            .iter()
            .map(|p| (p.conv, p.ty.clone()))
            .collect();
        let ret_ty = hir_fn.ret_ty.clone();
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig {
            params: sig_params,
            ret_ty,
        });
        self.functions.push(Some(hir_fn));
        self.fn_insts.insert(key, fn_id);
        Ok(Some((fn_id, true)))
    }
}
