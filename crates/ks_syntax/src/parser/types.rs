use crate::ast::*;
use crate::lexer::TokenKind;

use super::{ParseError, Parser};

impl Parser<'_> {
    pub(super) fn parse_type_expr(&mut self) -> Result<TypeExpr, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Amp => {
                let next = self.peek_at(1).clone();
                let span = tok.span.merge(next.span);
                let (message, hint, fixes) = match &next.kind {
                    TokenKind::Ident(s) if s == "str" => (
                        "Rust `&str` is written `Str` in KS-Lang",
                        "replace `&str` with `Str`",
                        vec![crate::diag::Fix::single("replace `&str` with `Str`", crate::diag::Applicability::MachineApplicable, span, "Str")],
                    ),
                    TokenKind::Ident(s) if s == "mut" => (
                        "KS-Lang has no `&mut T` type",
                        "a function that changes its argument declares `inout name: T`; `&` stands only at the call, `f(&x)`",
                        Vec::new(),
                    ),
                    TokenKind::LBracket => {
                        ("KS-Lang has no `&[T]` type", "a view of elements is `Slice[T]`, and `xs[..]` makes one", Vec::new())
                    }
                    _ => ("KS-Lang has no `&T` type", "write `T`: a parameter is borrowed unless it says `move`", Vec::new()),
                };
                Err(ParseError { code: "E0039", message: message.into(), hint: Some(hint.into()), span, fixes })
            }
            TokenKind::Let | TokenKind::Inout => Err(ParseError {
                code: "E0002",
                message: "`let T` and `inout T` are not types: they are only allowed after `->` of a named function or method, which then returns a place".into(),
                hint: Some("write the type alone; closures, trait methods, fields and variables cannot hold a place".into()),
                span: tok.span,
                fixes: Vec::new(),
            }),
            TokenKind::LParen => {
                self.bump();
                if let TokenKind::RParen = self.peek().kind {
                    let end = self.bump().span;
                    return Ok(TypeExpr {
                        kind: TypeExprKind::Unit,
                        span: tok.span.merge(end),
                    });
                }
                let mut elems = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    elems.push(self.parse_type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let end = self.expect(TokenKind::RParen, "`)`")?;
                Ok(TypeExpr {
                    kind: TypeExprKind::Tuple(elems),
                    span: tok.span.merge(end),
                })
            }
            TokenKind::Star => {
                self.bump();
                let inner = self.parse_type_expr()?;
                let end = inner.span;
                Ok(TypeExpr {
                    kind: TypeExprKind::Ptr(Box::new(inner)),
                    span: tok.span.merge(end),
                })
            }
            TokenKind::Extern => {
                self.bump();
                match self.peek().kind.clone() {
                    TokenKind::StrLit(abi) if abi == "C" => {
                        self.bump();
                    }
                    other => {
                        return Err(ParseError {
                            code: "E0002",
                            message: format!("expected `\"C\"` after `extern` in function pointer type, found `{other:?}`"),
                            hint: Some("write `extern \"C\" fn(A, B) -> R`".into()),
                            span: self.peek().span,
                            fixes: Vec::new(),
                        });
                    }
                }
                self.expect(TokenKind::Fn, "`fn`")?;
                self.expect(TokenKind::LParen, "`(`")?;
                let mut params = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    params.push(self.parse_type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let mut end = self.expect(TokenKind::RParen, "`)`")?;
                let ret = if self.eat(&TokenKind::Arrow) {
                    let r = self.parse_type_expr()?;
                    end = r.span;
                    r
                } else {
                    TypeExpr {
                        kind: TypeExprKind::Unit,
                        span: end,
                    }
                };
                Ok(TypeExpr {
                    kind: TypeExprKind::CFn {
                        params,
                        ret: Box::new(ret),
                    },
                    span: tok.span.merge(end),
                })
            }
            TokenKind::Fn => {
                self.bump();
                self.expect(TokenKind::LParen, "`(`")?;
                let mut params = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    params.push(self.parse_type_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let mut end = self.expect(TokenKind::RParen, "`)`")?;
                let ret = if self.eat(&TokenKind::Arrow) {
                    let r = self.parse_type_expr()?;
                    end = r.span;
                    r
                } else {
                    TypeExpr {
                        kind: TypeExprKind::Unit,
                        span: end,
                    }
                };
                Ok(TypeExpr {
                    kind: TypeExprKind::Fn {
                        params,
                        ret: Box::new(ret),
                        marks: FnMarks::default(),
                    },
                    span: tok.span.merge(end),
                })
            }
            TokenKind::Ident(first) => {
                self.bump();
                self.check_rust_double_colon()?;
                let mut end = tok.span;
                let (qualifier, name) = if self.eat(&TokenKind::Dot) {
                    let (second, s_span) = self.expect_ident()?;
                    end = s_span;
                    (Some(first), second)
                } else {
                    (None, first)
                };
                if let Some(e) = self.rust_angle_generics_error(self.pos, false) {
                    return Err(e);
                }
                let mut args = Vec::new();
                if self.eat(&TokenKind::LBracket) {
                    let (parsed_args, rbracket_span) = self.parse_type_arg_list()?;
                    args = parsed_args;
                    end = rbracket_span;
                }
                Ok(TypeExpr {
                    kind: TypeExprKind::Named {
                        qualifier,
                        name,
                        args,
                    },
                    span: tok.span.merge(end),
                })
            }
            _ => Err(ParseError {
                code: "E0002",
                message: format!("expected type, found `{:?}`", tok.kind),
                hint: None,
                span: tok.span,
                fixes: Vec::new(),
            }),
        }
    }

    pub(super) fn parse_type_arg_list(
        &mut self,
    ) -> Result<(Vec<TypeArg>, crate::lexer::Span), ParseError> {
        let mut args = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
            let next_is_expr_op = matches!(
                self.peek_at(1).kind,
                TokenKind::Plus
                    | TokenKind::Minus
                    | TokenKind::Star
                    | TokenKind::Slash
                    | TokenKind::Percent
                    | TokenKind::EqEq
                    | TokenKind::BangEq
                    | TokenKind::Lt
                    | TokenKind::LtEq
                    | TokenKind::Gt
                    | TokenKind::GtEq
                    | TokenKind::AndAnd
                    | TokenKind::OrOr
                    | TokenKind::Amp
                    | TokenKind::Pipe
                    | TokenKind::Caret
                    | TokenKind::Shl
                    | TokenKind::Shr
                    | TokenKind::LParen
            );
            match self.peek().kind {
                TokenKind::IntLit(v, _) if !next_is_expr_op => {
                    let s = self.bump().span;
                    args.push(TypeArg::ConstInt(v as u64, s));
                }
                TokenKind::IntLit(_, _)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::CharLit(_)
                | TokenKind::StrLit(_)
                | TokenKind::Minus
                | TokenKind::Bang
                | TokenKind::Comptime => {
                    args.push(TypeArg::ConstExpr(self.parse_expr()?));
                }
                TokenKind::Ident(ref name) if next_is_expr_op => {
                    let is_pascal = name.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                    if is_pascal
                        && matches!(self.peek_at(1).kind, TokenKind::Lt)
                        && let Some(e) = self.rust_angle_generics_error(self.pos + 1, false)
                    {
                        return Err(e);
                    }
                    args.push(TypeArg::ConstExpr(self.parse_expr()?));
                }
                _ => {
                    let mut ty = self.parse_type_expr()?;
                    if let TypeExprKind::Fn { marks, .. } = &mut ty.kind {
                        while self.eat(&TokenKind::Plus) {
                            let (name, span) = self.expect_ident()?;
                            let mark = match name.as_str() {
                                "Sendable" => &mut marks.sendable,
                                "Sync" => &mut marks.sync,
                                _ => {
                                    return Err(ParseError {
                                        code: "E0002",
                                        message: format!("expected `Sendable` or `Sync`, found `{name}`"),
                                        hint: None,
                                        span,
                                        fixes: Vec::new(),
                                    });
                                }
                            };
                            *mark = true;
                            ty.span = ty.span.merge(span);
                        }
                    }
                    args.push(TypeArg::Type(ty));
                }
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(TokenKind::RBracket, "`]`")?;
        Ok((args, end))
    }

    pub(super) fn parse_closure(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::Fn, "`fn`")?;
        let mut captures = Vec::new();
        if self.eat(&TokenKind::LBracket) {
            while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
                let c_start = self.peek().span;
                let mode = if self.eat(&TokenKind::Amp) {
                    CaptureMode::Inout
                } else if self.eat(&TokenKind::Move) {
                    CaptureMode::Move
                } else {
                    return Err(ParseError {
                        code: "E0002",
                        message: "closure capture must start with `&` or `move`".into(),
                        hint: None,
                        span: c_start,
                        fixes: Vec::new(),
                    });
                };
                let (name, c_end) = self.expect_ident_or_self()?;
                captures.push(ClosureCapture {
                    mode,
                    name,
                    span: c_start.merge(c_end),
                });
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBracket, "`]`")?;
        }
        self.expect(TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let is_inout = self.eat(&TokenKind::Inout);
            let (pname, p_start) = self.expect_ident()?;
            let mut p_end = p_start;
            let pty = if self.eat(&TokenKind::Colon) {
                let t = self.parse_type_expr()?;
                p_end = t.span;
                Some(t)
            } else {
                None
            };
            params.push(ClosureParam {
                is_inout,
                name: pname,
                ty: pty,
                span: p_start.merge(p_end),
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RParen, "`)`")?;
        let ret_ty = if self.eat(&TokenKind::Arrow) {
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        let body = if self.eat(&TokenKind::FatArrow) {
            self.parse_expr()?
        } else {
            let b = self.parse_block()?;
            let sp = b.span;
            Expr {
                kind: ExprKind::Block(b),
                span: sp,
            }
        };
        let span = start.merge(body.span);
        Ok(Expr {
            kind: ExprKind::Closure {
                captures,
                params,
                ret_ty,
                body: Box::new(body),
            },
            span,
        })
    }

    /// After `NAME[args]`, whether this is an element of a constant table and not a type with
    /// arguments. Types other than the primitives start with a capital letter.
    pub(super) fn is_table_index(&self, name: &str, args: &[TypeArg]) -> bool {
        let [arg] = args else {
            return false;
        };
        match arg {
            TypeArg::Type(t) => match &t.kind {
                TypeExprKind::Named { name, .. } => {
                    name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_') && !is_primitive_type_name(name)
                }
                _ => false,
            },
            TypeArg::ConstInt(..) | TypeArg::ConstExpr(_) => {
                let is_constant = name.len() > 1 && !name.contains(|c: char| c.is_ascii_lowercase());
                is_constant || self.peek().kind != TokenKind::Dot
            }
        }
    }
}

fn is_primitive_type_name(name: &str) -> bool {
    matches!(
        name,
        "bool" | "char" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128"
            | "usize" | "f32" | "f64"
    )
}
