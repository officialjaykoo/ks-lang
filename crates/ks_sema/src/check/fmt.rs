use ks_syntax::{ArgMark, CallArg, Expr, FStrPart, FmtAlign, FmtSpec, Span};

use crate::hir::*;

use super::modules::{TargetKey, PRELUDE_MOD};
use super::moves::place_root_local;
use super::{err, FnChecker, SemaError};

/// Where `io.println(f"...")` writes its parts.
struct PrintLine {
    io: HirPlace,
    io_ty: Ty,
    line: HirPlace,
}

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
            .lang_struct(LangItem::String, Vec::new(), span)?;
        let string_ty = Ty::Struct(str_sid);
        let tk = self.mono.lang_target(LangItem::String);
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
                FStrPart::Placeholder { .. } => 24,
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
        let mut buf_place = self.check_place(base)?;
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
        self.evaluate_first(&mut buf_place, has_placeholder(parts), &mut stmts);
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

    /// True if `io.method(f"...")` prints: a printing method of a type with `Io`.
    pub(super) fn is_print_call(&self, recv_ty: &Ty, method: &str) -> bool {
        let Some(target) = TargetKey::from_ty(recv_ty, self.mono) else {
            return false;
        };
        matches!(method, "print" | "println" | "eprint" | "eprintln")
            && self.mono.impls.has_trait(&(PRELUDE_MOD, "Io".to_string()), &target)
    }

    /// The text of a plain string may not look like an f-string whose `f` was forgotten: with
    /// `{expr}` whose names are all in scope.
    pub(super) fn check_no_placeholder(&mut self, text: &str, span: Span) -> Result<(), SemaError> {
        if !text.contains('{') || text.contains('\\') {
            return Ok(());
        }
        let bytes = text.as_bytes();
        let mut found: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'{' {
                i += 1;
                continue;
            }
            match bytes.get(i + 1) {
                Some(b'{') => {
                    i += 2;
                    continue;
                }
                Some(b) if !b.is_ascii_whitespace() => {}
                _ => {
                    i += 1;
                    continue;
                }
            }
            let mut depth = 0;
            let end = bytes[i..].iter().position(|b| {
                match b {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            if let Some(len) = end
                && let Some(expr) = ks_syntax::placeholder_expr(&text[i..=i + len])
                && self.names_in_scope(&expr, span)?
            {
                found.push((i, i + len));
                i += len;
            }
            i += 1;
        }
        let Some(&(from, to)) = found.first() else {
            return Ok(());
        };
        // Where the braces are is known only if the literal has no escapes.
        let plain = span.end - span.start == text.len() + 2;
        let others: Vec<usize> = (0..bytes.len())
            .filter(|&i| matches!(bytes[i], b'{' | b'}') && !found.iter().any(|&(a, b)| (a..=b).contains(&i)))
            .collect();
        // `{{` may be meant as one brace or as two.
        let fixes = if others.is_empty() || plain && !text.contains("{{") {
            let insert = |at: usize, text: &str| ks_syntax::TextEdit {
                span: Span::new(at, at),
                replacement: text.into(),
                label: "write `f` and double the other braces".into(),
            };
            let mut edits = vec![insert(span.start, "f")];
            edits.extend(others.iter().map(|&i| insert(span.start + 1 + i, &text[i..=i])));
            vec![ks_syntax::Fix {
                label: "make it an f-string".into(),
                applicability: ks_syntax::Applicability::MachineApplicable,
                edits,
            }]
        } else {
            Vec::new()
        };
        Err(SemaError {
            code: "E0057",
            message: format!("`{}` stands in a plain string, so it is not replaced by a value", &text[from..=to]),
            hint: Some(
                "write `f\"...\"` to put the value there; to have the braces in the text on purpose, double them in an f-string: `f\"{{x}}\"`"
                    .into(),
            ),
            span,
            fixes,
        })
    }

    /// True if `e` uses names, and each is a variable, a constant or a function that `e` calls.
    fn names_in_scope(&mut self, e: &Expr, span: Span) -> Result<bool, SemaError> {
        let mut names = Vec::new();
        super::closures::collect_free_vars_expr(e, &mut Default::default(), &mut names);
        let is_name = matches!(e.kind, ks_syntax::ExprKind::Ident(_));
        for n in &names {
            let known = self.lookup_local(n).is_some()
                || self.capture_map.contains_key(n)
                || matches!(self.subst.get(n), Some(Ty::Comptime(_)))
                || self.mono.lookup_comptime_const(self.mod_id, None, n, span)?.is_some()
                || !is_name && self.mono.resolve_fn_target(self.mod_id, None, n, span)?.is_some();
            if !known {
                return Ok(false);
            }
        }
        Ok(!names.is_empty())
    }

    /// Lowers `io.println(f"...")` to writes into a line on the stack, so nothing is allocated.
    pub(super) fn check_print_format(
        &mut self,
        io: &Expr,
        io_ty: &Ty,
        method: &str,
        parts: &[FStrPart],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let mut stmts = Vec::new();
        let io_val = self.check_expr(io, None)?;
        let io_place = match io_val.kind {
            HirExprKind::Place(mut p) => {
                self.evaluate_first(&mut p, has_placeholder(parts), &mut stmts);
                p
            }
            _ => self.fmt_local("__fmt_io", io_val, &mut stmts),
        };
        let value = |kind, ty| HirExpr { kind, ty, span };
        let new_fid = self.mono.instantiate_fn(PRELUDE_MOD, "__line_new", Vec::new(), span)?;
        let line_ty = self.mono.fn_sigs[new_fid].ret_ty.clone();
        let is_err = HirArg::Value(value(HirExprKind::BoolLit(method.starts_with('e')), Ty::Bool));
        let new_line = HirExprKind::Call { callee: HirCallee::Fn(new_fid), args: vec![is_err] };
        let line_place = self.fmt_local("__fmt_line", value(new_line, line_ty), &mut stmts);
        let line = PrintLine { io: io_place, io_ty: io_ty.clone(), line: line_place };
        for part in parts {
            match part {
                FStrPart::Literal(s) => self.emit_line_str(&line, s, span, &mut stmts)?,
                FStrPart::Placeholder { expr, spec, span } => {
                    let val = self.check_expr(expr, None)?;
                    self.emit_line_value(&line, val, spec, *span, &mut stmts)?;
                }
            }
        }
        let newline = value(HirExprKind::BoolLit(method.ends_with("ln")), Ty::Bool);
        self.emit_line_call(&line, "__line_end", None, vec![newline], span, &mut stmts)?;
        Ok(HirExpr {
            kind: HirExprKind::Block(HirBlock { stmts, tail: None, ty: Ty::Unit, partial_drops: Vec::new() }),
            ty: Ty::Unit,
            span,
        })
    }

    /// Keeps `value` in a new local.
    fn fmt_local(&mut self, name: &str, value: HirExpr, out: &mut Vec<HirStmt>) -> HirPlace {
        let (ty, span) = (value.ty.clone(), value.span);
        let local_id = self.add_local(name.into(), ty.clone(), true, false);
        out.push(HirStmt::Let { local_id, value });
        HirPlace { kind: HirPlaceKind::Local(local_id), ty, span }
    }

    fn emit_line_str(&mut self, line: &PrintLine, s: &str, span: Span, out: &mut Vec<HirStmt>) -> Result<(), SemaError> {
        if s.is_empty() {
            return Ok(());
        }
        let text = HirExpr { kind: HirExprKind::StrLit(s.to_string()), ty: Ty::Str, span };
        self.emit_line_call(line, "__line_str", None, vec![text], span, out)
    }

    /// Calls the std function `name(io, &line, args...)`.
    fn emit_line_call(
        &mut self,
        line: &PrintLine,
        name: &str,
        value_ty: Option<Ty>,
        args: Vec<HirExpr>,
        span: Span,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        let type_args = std::iter::once(line.io_ty.clone()).chain(value_ty).collect();
        let fid = self.mono.instantiate_fn(PRELUDE_MOD, name, type_args, span)?;
        let place = HirPlace { span, ..line.io.clone() };
        let io = HirExpr { kind: HirExprKind::Place(place), ty: line.io_ty.clone(), span };
        let mut all = vec![HirArg::Value(io), HirArg::Inout(line.line.clone())];
        all.extend(args.into_iter().map(HirArg::Value));
        out.push(HirStmt::Expr(HirExpr {
            kind: HirExprKind::Call { callee: HirCallee::Fn(fid), args: all },
            ty: Ty::Unit,
            span,
        }));
        Ok(())
    }

    fn emit_line_value(
        &mut self,
        line: &PrintLine,
        val: HirExpr,
        spec: &FmtSpec,
        span: Span,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), SemaError> {
        let val = lent_value(val);
        let ty = val.ty.clone();
        let shown = |c: &Self| ty.display(&c.mono.structs, &c.mono.enums);
        let value = |kind, ty| HirExpr { kind, ty, span };
        let align = match spec.align {
            FmtAlign::Left => 0,
            FmtAlign::Right => 1,
            FmtAlign::Center => 2,
            FmtAlign::Default => ty.is_numeric() as u8,
        };
        let pad = [
            value(HirExprKind::UsizeLit(spec.width.unwrap_or(0) as u64), Ty::Usize),
            value(HirExprKind::U8Lit(align), Ty::U8),
            value(HirExprKind::CharLit(spec.fill as u32), Ty::Char),
        ];
        let cast = |e: HirExpr, to: Ty, kind| match e.ty == to {
            true => e,
            false => value(HirExprKind::Cast { expr: Box::new(e), to: to.clone(), kind }, to),
        };
        if spec.lower_hex || spec.upper_hex || spec.binary {
            if !ty.is_int() {
                let kind = if spec.binary { "b" } else if spec.upper_hex { "X" } else { "x" };
                let found = shown(self);
                return Err(err(format!("format specifier `:{kind}` requires an integer type, found `{found}`"), span));
            }
            let bits = type_bits(val);
            let base = value(HirExprKind::IntVal(if spec.binary { 2 } else { 16 }), Ty::U128);
            let upper = value(HirExprKind::BoolLit(spec.upper_hex), Ty::Bool);
            let args = [cast(bits, Ty::U128, CastKind::Wrapping), base, upper].into_iter().chain(pad).collect();
            return self.emit_line_call(line, "__line_base", None, args, span, out);
        }
        if let Some(prec) = spec.precision {
            if !ty.is_float() {
                let found = shown(self);
                let what = "requires a floating-point type (`f32` or `f64`)";
                return Err(err(format!("format precision `.{prec}` {what}, found `{found}`"), span));
            }
            let prec = value(HirExprKind::IntVal(prec as u128), Ty::I32);
            let args = [cast(val, Ty::F64, CastKind::Normal), prec].into_iter().chain(pad).collect();
            return self.emit_line_call(line, "__line_float", None, args, span, out);
        }
        if let (Ty::Tuple(elems), None) = (&ty, spec.width) {
            let place = match val.kind {
                HirExprKind::Place(mut p) => {
                    self.evaluate_first(&mut p, false, out);
                    p
                }
                _ => self.fmt_local("__fmt_tup", val, out),
            };
            self.emit_line_str(line, "(", span, out)?;
            for (index, elem) in elems.iter().enumerate() {
                if index > 0 {
                    self.emit_line_str(line, ", ", span, out)?;
                }
                let kind = HirPlaceKind::TupleIndex { base: Box::new(place.clone()), index };
                let part = HirPlace { kind, ty: elem.clone(), span };
                self.emit_line_value(line, value(HirExprKind::Place(part), elem.clone()), spec, span, out)?;
            }
            return self.emit_line_str(line, if elems.len() == 1 { ",)" } else { ")" }, span, out);
        }
        let is_string = matches!(ty, Ty::Struct(id) if self.mono.structs[id].lang == Some(LangItem::String));
        let (name, value_ty) = match (&ty, spec.debug) {
            (Ty::Str, false) => ("__line_padded", None),
            (Ty::Str, true) => ("__line_quoted", None),
            (_, false) if is_string => ("__line_string", None),
            (_, true) if is_string => ("__line_quoted_string", None),
            (Ty::Bool | Ty::Char, debug) => (if debug { "__line_debug" } else { "__line_show" }, Some(ty.clone())),
            (t, debug) if t.is_numeric() => (if debug { "__line_debug" } else { "__line_show" }, Some(ty.clone())),
            // Each use of the generic function is checked with its own type.
            (_, debug) if self.mono.is_stand_in(&ty) => {
                let item = if debug { LangItem::Debug } else { LangItem::Show };
                let key = self.mono.lang_key(item);
                if self.mono.implements_trait(&key, &ty) {
                    return Ok(());
                }
                return Err(err(format!("format placeholder of type `{}` does not implement trait `{}`", shown(self), item.text()), span));
            }
            _ => {
                let mut e = err(
                    format!("format placeholder of type `{}` cannot be printed without allocating its text", shown(self)),
                    span,
                );
                e.hint = Some(
                    "make the allocation visible: `io.println(f\"...\".to_string().as_str())`, or print its fields".into(),
                );
                return Err(e);
            }
        };
        self.emit_line_call(line, name, value_ty, std::iter::once(val).chain(pad).collect(), span, out)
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
        let mut buf_place = self.check_place(&args[0].expr)?;
        if !self.place_is_mutable(&buf_place) {
            let root = place_root_local(&buf_place);
            return Err(err(
                format!(
                    "cannot pass immutable `{}` as `inout` (`&`)",
                    self.locals[root].name
                ),
                args[0].span,
            ));
        }
        let str_sid = self
            .mono
            .lang_struct(LangItem::String, Vec::new(), span)?;
        if buf_place.ty != Ty::Struct(str_sid) {
            return Err(err(
                format!(
                    "method `{method}` expects `inout String`, found `{}`",
                    buf_place.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        let mut val = self.check_expr(base, None)?;
        let mut stmts = Vec::new();
        // What is in front of the `.` comes first.
        match &mut val.kind {
            HirExprKind::Place(p) => self.evaluate_first(p, true, &mut stmts),
            _ => {
                let (ty, span) = (val.ty.clone(), val.span);
                let place = self.fmt_local("__fmt_tup", val, &mut stmts);
                val = HirExpr { kind: HirExprKind::Place(place), ty, span };
            }
        }
        self.evaluate_first(&mut buf_place, false, &mut stmts);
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
        let tk = self.mono.lang_target(LangItem::String);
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
        let tk = self.mono.lang_target(LangItem::String);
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
                    kind: HirExprKind::Place(HirPlace { span, ..buf_place.clone() }),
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
                        let val = type_bits(val);
                        let val_ty = val.ty.clone();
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
        let val = lent_value(val);
        let val_ty = val.ty.clone();
        if let Ty::Tuple(elems) = val_ty {
            let tmp_place = match val.kind {
                HirExprKind::Place(mut p) => {
                    self.evaluate_first(&mut p, false, out);
                    p
                }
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

        let (item, method_name) = if debug {
            (LangItem::Debug, "debug")
        } else {
            (LangItem::Show, "show")
        };
        let trait_name = item.text();
        let trait_key = self.mono.lang_key(item);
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

fn has_placeholder(parts: &[FStrPart]) -> bool {
    parts.iter().any(|p| matches!(p, FStrPart::Placeholder { .. }))
}

/// The element itself for a part of a tuple that points at a lent element.
fn lent_value(val: HirExpr) -> HirExpr {
    match (val.kind, val.ty) {
        (HirExprKind::Place(ptr), Ty::CapturePtr { ty, .. }) => {
            let place = HirPlace { kind: HirPlaceKind::DerefCapture(Box::new(ptr)), ty: (*ty).clone(), span: val.span };
            HirExpr { kind: HirExprKind::Place(place), ty: *ty, span: val.span }
        }
        (kind, ty) => HirExpr { kind, ty, span: val.span },
    }
}

/// `val` as the unsigned type of the same width, so that a negative number written in hexadecimal or
/// binary shows the bits of its own type.
fn type_bits(val: HirExpr) -> HirExpr {
    let to = match val.ty {
        Ty::I8 => Ty::U8,
        Ty::I16 => Ty::U16,
        Ty::I32 => Ty::U32,
        Ty::I64 => Ty::U64,
        Ty::I128 => Ty::U128,
        _ => return val,
    };
    let span = val.span;
    let kind = HirExprKind::Cast { expr: Box::new(val), to: to.clone(), kind: CastKind::Wrapping };
    HirExpr { kind, ty: to, span }
}
