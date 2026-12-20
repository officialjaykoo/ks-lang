use ks_syntax::{ArgMark, CallArg, Expr, FStrPart, FmtAlign, Span};

use crate::hir::*;

use super::modules::{TargetKey, PRELUDE_MOD};
use super::moves::place_root_local;
use super::{err, FnChecker, SemaError};

impl<'a, 'm> FnChecker<'a, 'm> {
    /// Lowers `f"...".to_string()` into a single `String.with_capacity(est)` buffer
    /// followed by direct writes for each literal and placeholder.
    pub(super) fn check_fstr_to_string(
        &mut self,
        parts: &[FStrPart],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let str_sid = self
            .mono
            .instantiate_struct(PRELUDE_MOD, "String", Vec::new(), span)?;
        let string_ty = Ty::Struct(str_sid);
        let tk = TargetKey::Named(PRELUDE_MOD, "String".into());
        let Some((with_cap_fid, false)) = self.mono.instantiate_inherent_method(
            PRELUDE_MOD,
            &tk,
            &string_ty,
            Vec::new(),
            "with_capacity",
            Vec::new(),
            span,
        )?
        else {
            return Err(err("internal error: `String.with_capacity` not found", span));
        };

        let est: u64 = parts
            .iter()
            .map(|p| match p {
                FStrPart::Literal(s) => s.len() as u64,
                FStrPart::Placeholder { .. } => 16,
            })
            .sum::<u64>()
            .max(16);

        let buf_local = self.add_local("__fstr_buf".into(), string_ty.clone(), true, false);
        let init = HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(with_cap_fid),
                args: vec![HirArg::Value(HirExpr {
                    kind: HirExprKind::UsizeLit(est),
                    ty: Ty::Usize,
                    span,
                })],
            },
            ty: string_ty.clone(),
            span,
        };
        let mut stmts = vec![HirStmt::Let {
            local_id: buf_local,
            value: init,
        }];
        let buf_place = HirPlace {
            kind: HirPlaceKind::Local(buf_local),
            ty: string_ty.clone(),
            span,
        };
        self.emit_write_format(buf_place, parts, &mut stmts, span)?;
        self.mark_moved(buf_local);
        let tail = HirExpr {
            kind: HirExprKind::MoveLocal(buf_local),
            ty: string_ty.clone(),
            span,
        };
        Ok(HirExpr {
            kind: HirExprKind::Block(HirBlock {
                stmts,
                tail: Some(Box::new(tail)),
                ty: string_ty.clone(),
                partial_drops: Vec::new(),
            }),
            ty: string_ty,
            span,
        })
    }

    /// Lowers `buf.write_format(f"...")` directly into `buf` with zero extra allocations.
    pub(super) fn check_write_format_call(
        &mut self,
        base: &Expr,
        parts: &[FStrPart],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let buf_place = self.check_place(base)?;
        if !self.place_is_mutable(&buf_place) {
            let root = place_root_local(&buf_place);
            return Err(err(
                format!(
                    "cannot call mutating method `write_format` on immutable `{}` (declare with `var`)",
                    self.locals[root].name
                ),
                base.span,
            ));
        }
        let mut stmts = Vec::new();
        self.emit_write_format(buf_place, parts, &mut stmts, span)?;
        Ok(HirExpr {
            kind: HirExprKind::Block(HirBlock {
                stmts,
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            }),
            ty: Ty::Unit,
            span,
        })
    }

    /// Handles `tup.show(&buf)` / `tup.debug(&buf)` directly on a tuple value.
    pub(super) fn check_tuple_fmt_method(
        &mut self,
        base: &Expr,
        debug: bool,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let method = if debug { "debug" } else { "show" };
        if args.len() != 1 {
            return Err(err(
                format!("method `{method}` expects 1 argument, got {}", args.len()),
                span,
            ));
        }
        if args[0].mark != ArgMark::Inout {
            let insert_span = Span {
                start: args[0].expr.span.start,
                end: args[0].expr.span.start,
            };
            return Err(super::err_with_fix(
                format!("argument 1 of `{method}`: parameter is `inout` (prefix with `&`)"),
                args[0].span,
                ks_syntax::Fix::single(
                    "prefix argument with `&`",
                    ks_syntax::Applicability::MachineApplicable,
                    insert_span,
                    "&",
                ),
            ));
        }
        let buf_place = self.check_place(&args[0].expr)?;
        if !self.place_is_mutable(&buf_place) {
            let root = place_root_local(&buf_place);
            return Err(err(
                format!(
                    "cannot pass immutable `{}` as `inout`",
                    self.locals[root].name
                ),
                args[0].span,
            ));
        }
        let str_sid = self
            .mono
            .instantiate_struct(PRELUDE_MOD, "String", Vec::new(), span)?;
        if buf_place.ty != Ty::Struct(str_sid) {
            return Err(err(
                format!(
                    "method `{method}` expects `inout String`, found `{}`",
                    buf_place.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        let val = self.check_expr(base, None)?;
        let mut stmts = Vec::new();
        self.emit_format_value(val, &buf_place, debug, span, &mut stmts)?;
        Ok(HirExpr {
            kind: HirExprKind::Block(HirBlock {
                stmts,
                tail: None,
                ty: Ty::Unit,
                partial_drops: Vec::new(),
            }),
            ty: Ty::Unit,
            span,
        })
    }

    fn emit_push_str(
        &mut self,
        buf_place: &HirPlace,
        lit: &str,
        span: Span,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        if lit.is_empty() {
            return Ok(());
        }
        let tk = TargetKey::Named(PRELUDE_MOD, "String".into());
        let Some((push_str_fid, true)) = self.mono.instantiate_inherent_method(
            PRELUDE_MOD,
            &tk,
            &buf_place.ty,
            Vec::new(),
            "push_str",
            Vec::new(),
            span,
        )?
        else {
            return Err(err("internal error: `String.push_str` not found", span));
        };
        out.push(HirStmt::Expr(HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(push_str_fid),
                args: vec![
                    HirArg::Inout(buf_place.clone()),
                    HirArg::Value(HirExpr {
                        kind: HirExprKind::StrLit(lit.to_string()),
                        ty: Ty::Str,
                        span,
                    }),
                ],
            },
            ty: Ty::Unit,
            span,
        }));
        Ok(())
    }

    fn emit_byte_len(
        &mut self,
        buf_place: &HirPlace,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let tk = TargetKey::Named(PRELUDE_MOD, "String".into());
        let Some((byte_len_fid, true)) = self.mono.instantiate_inherent_method(
            PRELUDE_MOD,
            &tk,
            &buf_place.ty,
            Vec::new(),
            "byte_len",
            Vec::new(),
            span,
        )?
        else {
            return Err(err("internal error: `String.byte_len` not found", span));
        };
        Ok(HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(byte_len_fid),
                args: vec![HirArg::Value(HirExpr {
                    kind: HirExprKind::Place(buf_place.clone()),
                    ty: buf_place.ty.clone(),
                    span,
                })],
            },
            ty: Ty::Usize,
            span,
        })
    }

    pub(super) fn emit_write_format(
        &mut self,
        buf_place: HirPlace,
        parts: &[FStrPart],
        out: &mut Vec<HirStmt>,
        span: Span,
    ) -> Result<(), SemaError> {
        for part in parts {
            match part {
                FStrPart::Literal(s) => {
                    self.emit_push_str(&buf_place, s, span, out)?;
                }
                FStrPart::Placeholder {
                    expr,
                    spec,
                    span: pspan,
                } => {
                    let val = self.check_expr(expr, None)?;
                    let val_ty = val.ty.clone();
                    let is_numeric = val_ty.is_numeric();

                    let start_local = if spec.width.is_some() {
                        let bl = self.emit_byte_len(&buf_place, *pspan)?;
                        let lid = self.add_local("__fmt_start".into(), Ty::Usize, false, false);
                        out.push(HirStmt::Let {
                            local_id: lid,
                            value: bl,
                        });
                        Some(lid)
                    } else {
                        None
                    };

                    if spec.lower_hex || spec.upper_hex || spec.binary {
                        if !val_ty.is_int() {
                            let kind = if spec.binary {
                                "b"
                            } else if spec.upper_hex {
                                "X"
                            } else {
                                "x"
                            };
                            return Err(err(
                                format!(
                                    "format specifier `:{kind}` requires an integer type, found `{}`",
                                    val_ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                *pspan,
                            ));
                        }
                        let base_val: u128 = if spec.binary { 2 } else { 16 };
                        if matches!(val_ty, Ty::I128 | Ty::U128) {
                            let v_u128 = if val_ty == Ty::U128 {
                                val
                            } else {
                                HirExpr {
                                    kind: HirExprKind::Cast {
                                        expr: Box::new(val),
                                        to: Ty::U128,
                                        kind: CastKind::Wrapping,
                                    },
                                    ty: Ty::U128,
                                    span: *pspan,
                                }
                            };
                            let fid = self.mono.instantiate_fn(
                                PRELUDE_MOD,
                                "__fmt_u128_base",
                                Vec::new(),
                                *pspan,
                            )?;
                            out.push(HirStmt::Expr(HirExpr {
                                kind: HirExprKind::Call {
                                    callee: HirCallee::Fn(fid),
                                    args: vec![
                                        HirArg::Value(v_u128),
                                        HirArg::Value(HirExpr {
                                            kind: HirExprKind::IntVal(base_val),
                                            ty: Ty::U128,
                                            span: *pspan,
                                        }),
                                        HirArg::Value(HirExpr {
                                            kind: HirExprKind::BoolLit(spec.upper_hex),
                                            ty: Ty::Bool,
                                            span: *pspan,
                                        }),
                                        HirArg::Inout(buf_place.clone()),
                                    ],
                                },
                                ty: Ty::Unit,
                                span: *pspan,
                            }));
                        } else {
                            let v_u64 = if val_ty == Ty::U64 {
                                val
                            } else {
                                HirExpr {
                                    kind: HirExprKind::Cast {
                                        expr: Box::new(val),
                                        to: Ty::U64,
                                        kind: CastKind::Wrapping,
                                    },
                                    ty: Ty::U64,
                                    span: *pspan,
                                }
                            };
                            let fid = self.mono.instantiate_fn(
                                PRELUDE_MOD,
                                "__fmt_u64_base",
                                Vec::new(),
                                *pspan,
                            )?;
                            out.push(HirStmt::Expr(HirExpr {
                                kind: HirExprKind::Call {
                                    callee: HirCallee::Fn(fid),
                                    args: vec![
                                        HirArg::Value(v_u64),
                                        HirArg::Value(HirExpr {
                                            kind: HirExprKind::IntVal(base_val),
                                            ty: Ty::U64,
                                            span: *pspan,
                                        }),
                                        HirArg::Value(HirExpr {
                                            kind: HirExprKind::BoolLit(spec.upper_hex),
                                            ty: Ty::Bool,
                                            span: *pspan,
                                        }),
                                        HirArg::Inout(buf_place.clone()),
                                    ],
                                },
                                ty: Ty::Unit,
                                span: *pspan,
                            }));
                        }
                    } else if let Some(prec) = spec.precision {
                        if !val_ty.is_float() {
                            return Err(err(
                                format!(
                                    "format precision `.{prec}` requires a floating-point type (`f32` or `f64`), found `{}`",
                                    val_ty.display(&self.mono.structs, &self.mono.enums)
                                ),
                                *pspan,
                            ));
                        }
                        let v_f64 = if val_ty == Ty::F64 {
                            val
                        } else {
                            HirExpr {
                                kind: HirExprKind::Cast {
                                    expr: Box::new(val),
                                    to: Ty::F64,
                                    kind: CastKind::Normal,
                                },
                                ty: Ty::F64,
                                span: *pspan,
                            }
                        };
                        let fid = self.mono.instantiate_fn(
                            PRELUDE_MOD,
                            "__fmt_f64",
                            Vec::new(),
                            *pspan,
                        )?;
                        out.push(HirStmt::Expr(HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Fn(fid),
                                args: vec![
                                    HirArg::Value(v_f64),
                                    HirArg::Value(HirExpr {
                                        kind: HirExprKind::IntVal(prec as u128),
                                        ty: Ty::I32,
                                        span: *pspan,
                                    }),
                                    HirArg::Inout(buf_place.clone()),
                                ],
                            },
                            ty: Ty::Unit,
                            span: *pspan,
                        }));
                    } else {
                        self.emit_format_value(val, &buf_place, spec.debug, *pspan, out)?;
                    }

                    if let (Some(width), Some(start_lid)) = (spec.width, start_local) {
                        let align_u8: u8 = match spec.align {
                            FmtAlign::Left => 0,
                            FmtAlign::Right => 1,
                            FmtAlign::Center => 2,
                            FmtAlign::Default => {
                                if is_numeric {
                                    1
                                } else {
                                    0
                                }
                            }
                        };
                        let pad_fid = self.mono.instantiate_fn(
                            PRELUDE_MOD,
                            "__fmt_pad_in_place",
                            Vec::new(),
                            *pspan,
                        )?;
                        out.push(HirStmt::Expr(HirExpr {
                            kind: HirExprKind::Call {
                                callee: HirCallee::Fn(pad_fid),
                                args: vec![
                                    HirArg::Inout(buf_place.clone()),
                                    HirArg::Value(HirExpr {
                                        kind: HirExprKind::Place(HirPlace {
                                            kind: HirPlaceKind::Local(start_lid),
                                            ty: Ty::Usize,
                                            span: *pspan,
                                        }),
                                        ty: Ty::Usize,
                                        span: *pspan,
                                    }),
                                    HirArg::Value(HirExpr {
                                        kind: HirExprKind::UsizeLit(width as u64),
                                        ty: Ty::Usize,
                                        span: *pspan,
                                    }),
                                    HirArg::Value(HirExpr {
                                        kind: HirExprKind::U8Lit(align_u8),
                                        ty: Ty::U8,
                                        span: *pspan,
                                    }),
                                    HirArg::Value(HirExpr {
                                        kind: HirExprKind::CharLit(spec.fill as u32),
                                        ty: Ty::Char,
                                        span: *pspan,
                                    }),
                                ],
                            },
                            ty: Ty::Unit,
                            span: *pspan,
                        }));
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn emit_format_value(
        &mut self,
        val: HirExpr,
        buf_place: &HirPlace,
        debug: bool,
        span: Span,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        let val_ty = val.ty.clone();
        if let Ty::Tuple(elems) = val_ty {
            let tmp_place = match val.kind {
                HirExprKind::Place(p) => p,
                _ => {
                    let lid = self.add_local("__fmt_tup".into(), Ty::Tuple(elems.clone()), false, false);
                    out.push(HirStmt::Let {
                        local_id: lid,
                        value: val,
                    });
                    HirPlace {
                        kind: HirPlaceKind::Local(lid),
                        ty: Ty::Tuple(elems.clone()),
                        span,
                    }
                }
            };
            self.emit_push_str(buf_place, "(", span, out)?;
            for (i, ety) in elems.iter().enumerate() {
                if i > 0 {
                    self.emit_push_str(buf_place, ", ", span, out)?;
                }
                let elem_expr = HirExpr {
                    kind: HirExprKind::Place(HirPlace {
                        kind: HirPlaceKind::TupleIndex {
                            base: Box::new(tmp_place.clone()),
                            index: i,
                        },
                        ty: ety.clone(),
                        span,
                    }),
                    ty: ety.clone(),
                    span,
                };
                self.emit_format_value(elem_expr, buf_place, debug, span, out)?;
            }
            if elems.len() == 1 {
                self.emit_push_str(buf_place, ",", span, out)?;
            }
            self.emit_push_str(buf_place, ")", span, out)?;
            return Ok(());
        }

        let (trait_name, method_name) = if debug {
            ("Debug", "debug")
        } else {
            ("Show", "show")
        };
        let trait_key = (PRELUDE_MOD, trait_name.to_string());
        let Some((fid, true)) = self.mono.instantiate_trait_method(
            &trait_key,
            &val_ty,
            method_name,
            Vec::new(),
            span,
        )?
        else {
            return Err(err(
                format!(
                    "format placeholder of type `{}` does not implement `{trait_name}` (implement `{trait_name}` or add `@derive({trait_name})`)",
                    val_ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        };
        out.push(HirStmt::Expr(HirExpr {
            kind: HirExprKind::Call {
                callee: HirCallee::Fn(fid),
                args: vec![HirArg::Value(val), HirArg::Inout(buf_place.clone())],
            },
            ty: Ty::Unit,
            span,
        }));
        Ok(())
    }
}
