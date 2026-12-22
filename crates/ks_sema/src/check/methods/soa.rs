use std::collections::HashMap;

use ks_syntax::{CallArg, ExprKind, Span};

use crate::hir::*;

use crate::check::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// Virtual SoA `m.with_mut(fn(inout p) { ... })` and `m.with_ref(fn(p) { ... })`
    /// inside `for m in ps.iter_mut()` on an `@soa` `List[T]`: inline-check the closure
    /// body with `p` bound directly to the SoA element projection `(ps, idx)` so only
    /// touched field arrays are loaded/stored.
    pub(in crate::check) fn check_soa_mut_iter_access(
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

    /// Column-aware stable `ps.sort_by_key(fn(p) => ...)` on an `@soa` `List[T]`:
    /// 1. Extracts `keys[0..len]` by evaluating the key closure once per element with
    ///    `p` bound in `soa_elem_bindings` (so only the column(s) read by the key are loaded).
    /// 2. Sorts `(key, orig_idx)` via `__soa_sort_key_perm[K]` (11-bit LSD radix sort for
    ///    primitive keys, driftsort otherwise) to obtain the permutation.
    /// 3. Applies the permutation to each column once via `__soa_gather_col[F_j]`
    ///    (or `__soa_reverse_col[F_j]` for strictly reversed inputs).
    pub(in crate::check) fn check_soa_sort_by_key(
        &mut self,
        base: &ks_syntax::Expr,
        _list_sid: usize,
        elem_sid: usize,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        use ks_syntax::{AssignOp, BinOp};
        use crate::check::modules::PRELUDE_MOD;
        use crate::check::moves::place_root_local;

        if args.len() != 1 {
            return Err(err(
                format!("method `sort_by_key` expects 1 argument, got {}", args.len()),
                span,
            ));
        }

        let list_place = self.check_place(base)?;
        let root = place_root_local(&list_place);
        if !self.place_is_mutable(&list_place) {
            return Err(err(
                format!(
                    "cannot call mutating method `sort_by_key` on immutable `{}` (declare with `var`)",
                    self.locals[root].name
                ),
                base.span,
            ));
        }
        let list_root = self.capture_root(&list_place);
        self.check_not_borrow_locked(list_root, base.span)?;

        let elem_fields = self.mono.structs[elem_sid].fields.clone();
        let num_fields = elem_fields.len();
        let len_fi = num_fields;
        let elem_ty = Ty::Struct(elem_sid);

        let local_expr = |id: usize, ty: Ty| HirExpr {
            kind: HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Local(id),
                ty: ty.clone(),
                span,
            }),
            ty,
            span,
        };
        let usize_lit = |v: u64| HirExpr {
            kind: HirExprKind::UsizeLit(v),
            ty: Ty::Usize,
            span,
        };
        let i32_lit = |v: i32| HirExpr {
            kind: HirExprKind::IntVal(v as u128),
            ty: Ty::I32,
            span,
        };

        // Evaluate `let len = list_place.len`
        let len_local = self.add_local_with_drop("__soa_sk_len".into(), Ty::Usize, false, false, false);
        let len_field_expr = HirExpr {
            kind: HirExprKind::Place(HirPlace {
                kind: HirPlaceKind::Field {
                    base: Box::new(list_place.clone()),
                    field_idx: len_fi,
                },
                ty: Ty::Usize,
                span,
            }),
            ty: Ty::Usize,
            span,
        };

        // Index local `var i = 0usize` used by the key-extraction loop.
        let i_local = self.add_local_with_drop("__soa_sk_i".into(), Ty::Usize, true, false, false);

        // Check the key expression once per element.
        // If `args[0]` is a closure literal, inline-check its body with `soa_elem_bindings`
        // so only the column(s) accessed by the key closure are loaded.
        let key_expr = if let ExprKind::Closure {
            captures,
            params,
            body,
            ..
        } = &args[0].expr.kind
        {
            if params.len() != 1 || params[0].is_inout {
                return Err(err(
                    "`sort_by_key` expects a 1-parameter `let` closure, e.g. `fn(x) => x.key`",
                    args[0].span,
                ));
            }
            // The body is checked inline, so the loan check never sees its capture list.
            for cap in captures {
                let cap_root = match self.lookup_local(&cap.name) {
                    Some(id) => Some(self.local_root(id)),
                    None => self.capture_map.get(&cap.name).map(|cb| cb.root),
                };
                if cap.mode == ks_syntax::CaptureMode::Inout && cap_root == Some(list_root) {
                    return Err(err(
                        format!(
                            "exclusivity violation: `{}` is mutated by this call and also captured by `&` in a closure this call can run",
                            cap.name
                        ),
                        base.span.merge(args[0].span),
                    ));
                }
            }
            self.scopes.push(HashMap::new());
            let param_local = self.add_local_with_drop(
                params[0].name.clone(),
                elem_ty.clone(),
                false,
                false,
                false,
            );
            self.borrowed[param_local] = true;
            self.soa_elem_bindings
                .insert(param_local, (list_place.clone(), i_local, false));
            // The key body may not change the list. `HirStmt::Hold` covers changes made through
            // another closure.
            self.lock_root(list_root);
            let res = self.check_expr(body, None);
            self.unlock_root(list_root);
            self.soa_elem_bindings.remove(&param_local);
            self.scopes.pop();
            self.consume_if_non_copy(res?)?
        } else {
            return Err(err(
                "`@soa` `List.sort_by_key` expects a closure `fn(x) => x.field`",
                args[0].span,
            ));
        };

        let key_ty = key_expr.ty.clone();
        // Instantiate `__soa_sort_key_perm[K]` (this also enforces `K: Ord`).
        let perm_fn_id = self.mono.instantiate_fn(
            PRELUDE_MOD,
            "__soa_sort_key_perm",
            vec![key_ty.clone()],
            span,
        )?;

        let keys_local = self.add_local_with_drop("__soa_sk_keys".into(), Ty::Usize, false, false, false);
        let perm_local = self.add_local_with_drop("__soa_sk_perm".into(), Ty::Usize, false, false, false);
        let status_local = self.add_local_with_drop("__soa_sk_status".into(), Ty::I32, false, false, false);

        // Build per-column reverse & gather statements for status == 1 and status == 2.
        let mut rev_stmts = Vec::with_capacity(num_fields);
        let mut gather_stmts = Vec::with_capacity(num_fields);
        for (fi, (_, fty)) in elem_fields.iter().enumerate() {
            let rev_fid = self.mono.instantiate_fn(
                PRELUDE_MOD,
                "__soa_reverse_col",
                vec![fty.clone()],
                span,
            )?;
            let gather_fid = self.mono.instantiate_fn(
                PRELUDE_MOD,
                "__soa_gather_col",
                vec![fty.clone()],
                span,
            )?;
            let col_ptr_ty = Ty::Ptr(Box::new(fty.clone()));
            let col_ptr_expr = HirExpr {
                kind: HirExprKind::Place(HirPlace {
                    kind: HirPlaceKind::Field {
                        base: Box::new(list_place.clone()),
                        field_idx: fi,
                    },
                    ty: col_ptr_ty.clone(),
                    span,
                }),
                ty: col_ptr_ty,
                span,
            };
            let col_addr = HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Builtin(Builtin::PtrAddr(fty.clone())),
                    args: vec![HirArg::Value(col_ptr_expr)],
                },
                ty: Ty::Usize,
                span,
            };
            rev_stmts.push(HirStmt::Expr(HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Fn(rev_fid),
                    args: vec![
                        HirArg::Value(col_addr.clone()),
                        HirArg::Value(local_expr(len_local, Ty::Usize)),
                    ],
                },
                ty: Ty::Unit,
                span,
            }));
            gather_stmts.push(HirStmt::Expr(HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Fn(gather_fid),
                    args: vec![
                        HirArg::Value(col_addr),
                        HirArg::Value(local_expr(perm_local, Ty::Usize)),
                        HirArg::Value(local_expr(len_local, Ty::Usize)),
                    ],
                },
                ty: Ty::Unit,
                span,
            }));
        }

        // Key-extraction loop body:
        // `__mem_write[K](keys, i, key_expr); i += 1usize`
        let extract_loop = HirStmt::While {
            cond: HirExpr {
                kind: HirExprKind::Binary {
                    op: BinOp::Lt,
                    lhs: Box::new(local_expr(i_local, Ty::Usize)),
                    rhs: Box::new(local_expr(len_local, Ty::Usize)),
                },
                ty: Ty::Bool,
                span,
            },
            body: HirBlock {
                stmts: vec![
                    HirStmt::Hold(list_place.clone()),
                    HirStmt::Expr(HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Builtin(Builtin::MemWrite(key_ty.clone())),
                            args: vec![
                                HirArg::Value(local_expr(keys_local, Ty::Usize)),
                                HirArg::Value(local_expr(i_local, Ty::Usize)),
                                HirArg::Value(key_expr),
                            ],
                        },
                        ty: Ty::Unit,
                        span,
                    }),
                    HirStmt::Assign {
                        target: HirPlace {
                            kind: HirPlaceKind::Local(i_local),
                            ty: Ty::Usize,
                            span,
                        },
                        op: AssignOp::AddAssign,
                        value: usize_lit(1),
                        drop_old: AssignDrop::Full,
                    },
                ],
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            },
        };

        let gather_if = HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinOp::Eq,
                        lhs: Box::new(local_expr(status_local, Ty::I32)),
                        rhs: Box::new(i32_lit(2)),
                    },
                    ty: Ty::Bool,
                    span,
                }),
                then_block: HirBlock {
                    stmts: gather_stmts,
                    tail: None,
                    ty: Ty::Unit,
                    partial_drops: Vec::new(),
                },
                else_branch: None,
            },
            ty: Ty::Unit,
            span,
        };

        let apply_if = HirStmt::Expr(HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinOp::Eq,
                        lhs: Box::new(local_expr(status_local, Ty::I32)),
                        rhs: Box::new(i32_lit(1)),
                    },
                    ty: Ty::Bool,
                    span,
                }),
                then_block: HirBlock {
                    stmts: rev_stmts,
                    tail: None,
                    ty: Ty::Unit,
                    partial_drops: Vec::new(),
                },
                else_branch: Some(Box::new(gather_if)),
            },
            ty: Ty::Unit,
            span,
        });

        let inner_stmts = vec![
            HirStmt::Let {
                local_id: keys_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::MemAlloc(key_ty.clone())),
                        args: vec![HirArg::Value(local_expr(len_local, Ty::Usize))],
                    },
                    ty: Ty::Usize,
                    span,
                },
            },
            HirStmt::Let {
                local_id: i_local,
                value: usize_lit(0),
            },
            extract_loop,
            HirStmt::Let {
                local_id: perm_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Builtin(Builtin::MemAlloc(Ty::Usize)),
                        args: vec![HirArg::Value(local_expr(len_local, Ty::Usize))],
                    },
                    ty: Ty::Usize,
                    span,
                },
            },
            HirStmt::Let {
                local_id: status_local,
                value: HirExpr {
                    kind: HirExprKind::Call {
                        callee: HirCallee::Fn(perm_fn_id),
                        args: vec![
                            HirArg::Value(local_expr(keys_local, Ty::Usize)),
                            HirArg::Value(local_expr(perm_local, Ty::Usize)),
                            HirArg::Value(local_expr(len_local, Ty::Usize)),
                        ],
                    },
                    ty: Ty::I32,
                    span,
                },
            },
            HirStmt::Expr(HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Builtin(Builtin::MemDealloc(key_ty)),
                    args: vec![
                        HirArg::Value(local_expr(keys_local, Ty::Usize)),
                        HirArg::Value(local_expr(len_local, Ty::Usize)),
                    ],
                },
                ty: Ty::Unit,
                span,
            }),
            apply_if,
            HirStmt::Expr(HirExpr {
                kind: HirExprKind::Call {
                    callee: HirCallee::Builtin(Builtin::MemDealloc(Ty::Usize)),
                    args: vec![
                        HirArg::Value(local_expr(perm_local, Ty::Usize)),
                        HirArg::Value(local_expr(len_local, Ty::Usize)),
                    ],
                },
                ty: Ty::Unit,
                span,
            }),
        ];

        let outer_if = HirStmt::Expr(HirExpr {
            kind: HirExprKind::If {
                cond: Box::new(HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinOp::Ge,
                        lhs: Box::new(local_expr(len_local, Ty::Usize)),
                        rhs: Box::new(usize_lit(2)),
                    },
                    ty: Ty::Bool,
                    span,
                }),
                then_block: HirBlock {
                    stmts: inner_stmts,
                    tail: None,
                    ty: Ty::Unit,
                    partial_drops: Vec::new(),
                },
                else_branch: None,
            },
            ty: Ty::Unit,
            span,
        });

        Ok(HirExpr {
            kind: HirExprKind::Block(HirBlock {
                stmts: vec![
                    HirStmt::Let {
                        local_id: len_local,
                        value: len_field_expr,
                    },
                    outer_if,
                ],
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            }),
            ty: Ty::Unit,
            span,
        })
    }
}
