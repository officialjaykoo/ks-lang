use std::collections::HashMap;

use ks_syntax::{CallArg, ClosureCapture, Expr, ExprKind, Span};

use crate::hir::*;

use crate::check::closures::CaptureKind;
use crate::check::moves::CaptureRoot;
use crate::check::{err, FnChecker, SemaError};

/// A closure on an element of an `@soa` list, whose body is checked as a part of the body around it: nothing holds the element as a
/// whole, so there is nothing to call the closure with. What it may do with the variables outside is the same as for any other.
pub(in crate::check) struct InPlace {
    /// How many loops are around it.
    pub loops: usize,
    /// The first local in it.
    first: usize,
    /// What it may change: the list, and the captures by `&`.
    changes: Vec<CaptureRoot>,
}

impl<'a, 'm> FnChecker<'a, 'm> {
    /// Checks the capture list of such a closure. What it takes by `move` becomes a variable of the new scope, by the statements
    /// that are returned.
    fn start_in_place(&mut self, captures: &[ClosureCapture], list: &HirPlace) -> Result<Vec<HirStmt>, SemaError> {
        self.scopes.push(HashMap::new());
        let mut of = InPlace { loops: self.loops.len(), first: self.locals.len(), changes: vec![self.capture_root(list)] };
        let mut taken = Vec::new();
        for (i, cap) in captures.iter().enumerate() {
            if captures[..i].iter().any(|c| c.name == cap.name) {
                return Err(err(format!("duplicate capture `{}` in closure", cap.name), cap.span));
            }
            let (_, ty, kind) = self.check_capture(cap)?;
            match kind {
                CaptureKind::Inout => of.changes.push(match self.lookup_local(&cap.name) {
                    Some(id) => self.local_root(id),
                    None => self.capture_map[&cap.name].root,
                }),
                _ => {
                    let name = Expr { kind: ExprKind::Ident(cap.name.clone()), span: cap.span };
                    let copies = matches!(kind, CaptureKind::Move { copies: true });
                    let value = if copies { name } else { Expr { kind: ExprKind::Move(Box::new(name)), span: cap.span } };
                    let value = self.check_expr(&value, Some(&ty))?;
                    let value = self.consume_if_non_copy(value)?;
                    taken.push((cap.name.clone(), value));
                }
            }
        }
        let mut stmts = Vec::new();
        for (name, value) in taken {
            let local_id = self.add_local(name, value.ty.clone(), true, false);
            stmts.push(HirStmt::Let { local_id, value });
        }
        self.in_place = Some(of);
        Ok(stmts)
    }

    pub(in crate::check) fn check_no_exit(&self, word: &str, span: Span) -> Result<(), SemaError> {
        if self.in_place.is_none() {
            return Ok(());
        }
        let mut e = err(format!("`{word}` cannot leave a closure on an element of an `@soa` list"), span);
        e.code = "E0037";
        e.hint = Some("the closure is a part of the loop: let its last expression say what it returns, with `if` and `match`".into());
        Err(e)
    }

    /// Fails for a change of a variable outside that such a closure has not captured by `&`.
    pub(in crate::check) fn check_in_place_change(&self, place: &HirPlace, span: Span) -> Result<(), SemaError> {
        let Some(of) = &self.in_place else { return Ok(()) };
        let root = self.capture_root(place);
        if of.changes.contains(&root) || matches!(root, CaptureRoot::Local { body, id } if body == self.body_id && id >= of.first) {
            return Ok(());
        }
        let name = match root {
            CaptureRoot::Local { body, id } if body == self.body_id => &self.locals[id].name,
            _ => self.capture_map.iter().find(|(_, cb)| cb.root == root).map_or("_", |(name, _)| name),
        };
        let mut e = err(format!("cannot mutate `{name}` in a closure that captured it read-only"), span);
        e.hint = Some(format!("capture it by `&`: `fn[&{name}](...)`"));
        Err(e)
    }

    /// Fails for a change of the list `place`, written as `base`, if it is only lent or a closure has not captured it by `&`.
    pub(in crate::check) fn check_soa_list_change(&self, place: &HirPlace, base: &Expr) -> Result<(), SemaError> {
        self.check_place_writable(place, base, base.span)?;
        self.check_captured_mutable(place, base.span)
    }

    /// Fails if `expr` is a part of an element that is only lent.
    pub(in crate::check) fn check_not_read_only_element(&self, expr: &Expr, span: Span) -> Result<(), SemaError> {
        match self.element_of(expr) {
            Some(false) => Err(err(format!("cannot mutate through read-only iterator binding `{}`", root_name(expr).unwrap_or_default()), span)),
            _ => Ok(()),
        }
    }

    /// Whether `expr` is a part of an element that a closure or loop has as a variable, and whether that may change.
    pub(in crate::check) fn element_of(&self, expr: &Expr) -> Option<bool> {
        let id = self.lookup_local(root_name(expr)?)?;
        self.soa_elem_bindings.get(&id).map(|(_, _, is_mut)| *is_mut)
    }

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
        let ExprKind::Closure { params, .. } = &args[0].expr.kind else {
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
        let (stmts, made) = self.check_in_place(&args[0].expr, &list_place, idx_local, elem_ty, expected, false)?;
        Ok(with_taken(stmts, made, span))
    }

    /// Checks a closure with one parameter, which is the element `list[index]`. Gives the variables for what it takes by `move`, and
    /// its body. If it `repeats`, that runs for each element, and what it takes by `move` is there only once.
    fn check_in_place(&mut self, closure: &Expr, list: &HirPlace, index: usize, elem: Ty, expected: Option<&Ty>, repeats: bool) -> Result<(Vec<HirStmt>, HirExpr), SemaError> {
        let ExprKind::Closure { captures, params, ret_ty, body, .. } = &closure.kind else { unreachable!("was looked at") };
        let (param, span) = (&params[0], closure.span);
        if let Some(written) = &param.ty {
            let ty = self.mono.resolve_type(self.mod_id, written, self.subst)?;
            if ty != elem {
                let (wanted, found) = (self.show(&elem), self.show(&ty));
                return Err(err(format!("closure parameter `{}` is an element of type `{wanted}`, found `{found}`", param.name), param.span));
            }
        }
        let result = match ret_ty {
            Some(written) => Some(self.mono.resolve_type(self.mod_id, written, self.subst)?),
            None => None,
        };
        let around = self.in_place.take();
        self.scopes.push(HashMap::new());
        let made = self.start_in_place(captures, list).and_then(|stmts| {
            let mut check = |c: &mut Self| {
                let local = c.add_local_with_drop(param.name.clone(), elem.clone(), param.is_inout, false, false);
                c.borrowed[local] = true;
                c.soa_elem_bindings.insert(local, (list.clone(), index, param.is_inout));
                let made = c.check_expr(body, result.as_ref().or(expected));
                c.soa_elem_bindings.remove(&local);
                c.consume_if_non_copy(made?)
            };
            let made = if repeats { self.check_each(&mut check, span)? } else { check(self)? };
            match &result {
                Some(ty) if made.ty != *ty => Err(self.mismatch("return type mismatch", ty, &made.ty, body, body.span)),
                _ => Ok((stmts, made)),
            }
        });
        self.scopes.pop();
        self.in_place = around;
        made
    }

    /// Runs a check of what happens once for each element: again with what the first one may have moved, as for a loop.
    fn check_each(&mut self, check: &mut impl FnMut(&mut Self) -> Result<HirExpr, SemaError>, span: Span) -> Result<HirExpr, SemaError> {
        let start = self.locals_state();
        let (moved, partial_moved, moved_by_loop) = (self.moved.clone(), self.partial_moved.clone(), self.moved_by_loop.clone());
        let made = check(self)?;
        let news: Vec<usize> = (0..moved.len()).filter(|&i| !moved[i] && self.moved[i]).collect();
        if news.is_empty() {
            self.check_loop_partial_moves(&partial_moved, span)?;
            return Ok(made);
        }
        self.go_back(start);
        for &i in &news {
            self.moved[i] = true;
            self.partial_moved[i].clear();
        }
        self.moved_by_loop.extend(news);
        let made = check(self);
        self.moved_by_loop = moved_by_loop;
        made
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
        list_sid: usize,
        elem_sid: usize,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        use ks_syntax::{AssignOp, BinOp};
        use crate::check::modules::PRELUDE_MOD;
        use crate::check::moves::place_root_local;

        if args.len() != 1 {
            return Err(err(
                format!("method `sort_by_key` expects 1 arguments, got {}", args.len()),
                span,
            ));
        }

        let list_place = self.check_place(base)?;
        self.check_soa_list_change(&list_place, base)?;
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

        let elem_fields = self.mono.structs[elem_sid].fields.clone();
        let num_fields = elem_fields.len();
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
        let (len_fn, _) = (self.mono.instantiate_soa_list_method(list_sid, elem_sid, "len", span)?).expect("lists have `len`");
        let len_expr = HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(len_fn),
                args: vec![HirArg::Value(HirExpr {
                    ty: list_place.ty.clone(),
                    kind: HirExprKind::Place(list_place.clone()),
                    span,
                })],
            },
            ty: Ty::Usize,
            span,
        };

        // Index local `var i = 0usize` used by the key-extraction loop.
        let i_local = self.add_local_with_drop("__soa_sk_i".into(), Ty::Usize, true, false, false);

        // Check the key expression once per element.
        // If `args[0]` is a closure literal, inline-check its body with `soa_elem_bindings`
        // so only the column(s) accessed by the key closure are loaded.
        let ExprKind::Closure { captures, params, .. } = &args[0].expr.kind else {
            return Err(err("`@soa` `List.sort_by_key` expects a closure `fn(x) => x.field`", args[0].span));
        };
        if params.len() != 1 || params[0].is_inout {
            return Err(err("`sort_by_key` expects a 1-parameter `let` closure, e.g. `fn(x) => x.key`", args[0].span));
        }
        // The body is checked in place, so the loan check never sees its capture list.
        let list_root = self.capture_root(&list_place);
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
        // `HirStmt::Hold` below keeps the key body from changing the list.
        let (taken, key_expr) = self.check_in_place(&args[0].expr, &list_place, i_local, elem_ty, None, true)?;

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
                    HirStmt::Hold { place: list_place.clone(), part: HoldPart::Elements },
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

        let sorted = HirExpr {
            kind: HirExprKind::Block(HirBlock {
                stmts: vec![
                    HirStmt::Let {
                        local_id: len_local,
                        value: len_expr,
                    },
                    outer_if,
                    HirStmt::Hold { place: list_place, part: HoldPart::Changes },
                ],
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            }),
            ty: Ty::Unit,
            span,
        };
        Ok(with_taken(taken, sorted, span))
    }
}

fn with_taken(stmts: Vec<HirStmt>, made: HirExpr, span: Span) -> HirExpr {
    if stmts.is_empty() {
        return made;
    }
    let ty = made.ty.clone();
    let block = HirBlock { stmts, tail: Some(Box::new(made)), ty: ty.clone(), partial_drops: Vec::new() };
    HirExpr { kind: HirExprKind::Block(block), ty, span }
}

/// The variable that a place starts at.
fn root_name(expr: &Expr) -> Option<&str> {
    match &expr.kind {
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } | ExprKind::Index { base, .. } => root_name(base),
        ExprKind::Ident(name) => Some(name),
        _ => None,
    }
}
