use crate::ast::*;
use crate::lexer::{Span, TokenKind};

use super::{MigrateEdit, ParseError, Parser};

fn expr_ends_with_block(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Block(_)
            | ExprKind::Unsafe(_)
            | ExprKind::Relaxed(_)
            | ExprKind::Comptime(_)
            | ExprKind::ParFor { .. }
            | ExprKind::VectorFor { .. }
            | ExprKind::TaskGroup { .. }
            | ExprKind::Region { .. }
    )
}

impl Parser {
    pub(super) fn parse_block(&mut self) -> Result<Block, ParseError> {
        let start = self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut stmts = Vec::new();
        let mut tail = None;

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            if self.eat(&TokenKind::Semi) {
                self.skip_newlines();
                continue;
            }
            let stmt = self.parse_stmt()?;
            match &stmt.kind {
                StmtKind::Binding { .. }
                | StmtKind::TupleBinding { .. }
                | StmtKind::Assign { .. } => {
                    self.expect_semi("after statement", stmt.span.end)?;
                    self.skip_newlines();
                    stmts.push(stmt);
                }
                StmtKind::For { .. }
                | StmtKind::ForIter { .. }
                | StmtKind::While { .. }
                | StmtKind::Loop { .. }
                | StmtKind::Defer(_)
                | StmtKind::ErrDefer(_) => {
                    self.eat(&TokenKind::Semi);
                    self.skip_newlines();
                    stmts.push(stmt);
                }
                StmtKind::Expr(_) => {
                    if self.eat(&TokenKind::Semi) {
                        self.skip_newlines();
                        stmts.push(stmt);
                    } else {
                        let is_block_expr =
                            matches!(&stmt.kind, StmtKind::Expr(e) if expr_ends_with_block(e));
                        let _had_nl = self.eat(&TokenKind::Nl);
                        self.skip_newlines();
                        if matches!(self.peek().kind, TokenKind::RBrace) {
                            if let StmtKind::Expr(e) = stmt.kind {
                                tail = Some(Box::new(e));
                            }
                            break;
                        } else if is_block_expr {
                            stmts.push(stmt);
                        } else if self.legacy_1a {
                            self.migrate_edits.push(MigrateEdit {
                                start: stmt.span.end,
                                end: stmt.span.end,
                                replacement: ";",
                            });
                            stmts.push(stmt);
                        } else {
                            return Err(ParseError {
                                code: "E0002",
                                message: format!(
                                    "expected `;` after expression, found `{:?}`",
                                    self.peek().kind
                                ),
                                hint: Some(
                                    "statements in KS-Lang end with `;` (omit `;` only on a block's final tail expression or block-bodied statements)".into(),
                                ),
                                span: self.peek().span,
                            });
                        }
                    }
                }
            }
        }

        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(Block {
            stmts,
            tail,
            span: start.merge(end),
        })
    }

    pub(super) fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let start = self.peek().span;
        match self.peek().kind {
            TokenKind::Let | TokenKind::Var => {
                let mutable = if matches!(self.peek().kind, TokenKind::Var) {
                    let vspan = self.bump().span;
                    if self.legacy_1a {
                        self.migrate_edits.push(MigrateEdit {
                            start: vspan.start,
                            end: vspan.end,
                            replacement: "let mut",
                        });
                        true
                    } else {
                        return Err(ParseError {
                            code: "E0002",
                            message: "`var` was removed; use `let mut` for mutable bindings".into(),
                            hint: Some("replace `var x = ...` with `let mut x = ...;`".into()),
                            span: vspan,
                        });
                    }
                } else {
                    self.bump();
                    self.eat(&TokenKind::Mut)
                };
                if self.eat(&TokenKind::LParen) {
                    let mut names = Vec::new();
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        let (n, _) = self.expect_ident()?;
                        names.push(n);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "`)`")?;
                    let ty = if self.eat(&TokenKind::Colon) {
                        Some(self.parse_type_expr()?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::Eq, "`=`")?;
                    let value = self.parse_expr()?;
                    let span = start.merge(value.span);
                    Ok(Stmt {
                        kind: StmtKind::TupleBinding {
                            mutable,
                            names,
                            ty,
                            value,
                        },
                        span,
                    })
                } else {
                    let (name, _) = self.expect_ident()?;
                    let ty = if self.eat(&TokenKind::Colon) {
                        Some(self.parse_type_expr()?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::Eq, "`=`")?;
                    let value = self.parse_expr()?;
                    let span = start.merge(value.span);
                    Ok(Stmt {
                        kind: StmtKind::Binding {
                            mutable,
                            name,
                            ty,
                            value,
                        },
                        span,
                    })
                }
            }
            TokenKind::For => {
                self.bump();
                let (bindings, is_tuple) = if self.eat(&TokenKind::LParen) {
                    let mut names = Vec::new();
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        let (n, _) = self.expect_ident()?;
                        names.push(n);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, "`)`")?;
                    (names, true)
                } else {
                    let (var, _) = self.expect_ident()?;
                    (vec![var], false)
                };
                self.expect(TokenKind::In, "`in`")?;
                let first_expr = self.parse_expr()?;
                if !is_tuple && self.eat(&TokenKind::DotDot) {
                    let end_expr = self.parse_expr()?;
                    let body = self.parse_block()?;
                    let span = start.merge(body.span);
                    Ok(Stmt {
                        kind: StmtKind::For {
                            var: bindings.into_iter().next().unwrap(),
                            start: first_expr,
                            end: end_expr,
                            body,
                        },
                        span,
                    })
                } else {
                    let body = self.parse_block()?;
                    let span = start.merge(body.span);
                    Ok(Stmt {
                        kind: StmtKind::ForIter {
                            bindings,
                            is_tuple,
                            iter: first_expr,
                            body,
                        },
                        span,
                    })
                }
            }
            TokenKind::While => {
                self.bump();
                let cond = self.parse_expr()?;
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: StmtKind::While { cond, body },
                    span,
                })
            }
            TokenKind::Loop => {
                self.bump();
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: StmtKind::Loop { body },
                    span,
                })
            }
            TokenKind::Defer | TokenKind::ErrDefer => {
                let is_err = matches!(self.bump().kind, TokenKind::ErrDefer);
                let body = if matches!(self.peek().kind, TokenKind::LBrace) {
                    self.parse_block()?
                } else {
                    let inner = self.parse_stmt()?;
                    let needs_semi = matches!(
                        inner.kind,
                        StmtKind::Binding { .. }
                            | StmtKind::TupleBinding { .. }
                            | StmtKind::Assign { .. }
                    ) || matches!(&inner.kind, StmtKind::Expr(e) if !expr_ends_with_block(e));
                    if needs_semi {
                        self.expect_semi("after `defer` statement", inner.span.end)?;
                    }
                    let sp = inner.span;
                    Block {
                        stmts: vec![inner],
                        tail: None,
                        span: sp,
                    }
                };
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: if is_err {
                        StmtKind::ErrDefer(body)
                    } else {
                        StmtKind::Defer(body)
                    },
                    span,
                })
            }
            _ => {
                let expr = self.parse_expr()?;
                let assign_op = match self.peek().kind {
                    TokenKind::Eq => Some(AssignOp::Assign),
                    TokenKind::PlusEq => Some(AssignOp::AddAssign),
                    TokenKind::MinusEq => Some(AssignOp::SubAssign),
                    TokenKind::StarEq => Some(AssignOp::MulAssign),
                    TokenKind::SlashEq => Some(AssignOp::DivAssign),
                    TokenKind::PercentEq => Some(AssignOp::RemAssign),
                    TokenKind::AmpEq => Some(AssignOp::BitAndAssign),
                    TokenKind::PipeEq => Some(AssignOp::BitOrAssign),
                    TokenKind::CaretEq => Some(AssignOp::BitXorAssign),
                    TokenKind::ShlEq => Some(AssignOp::ShlAssign),
                    TokenKind::ShrEq => Some(AssignOp::ShrAssign),
                    _ => None,
                };
                if let Some(op) = assign_op {
                    self.bump();
                    let value = self.parse_expr()?;
                    let span = expr.span.merge(value.span);
                    Ok(Stmt {
                        kind: StmtKind::Assign {
                            target: expr,
                            op,
                            value,
                        },
                        span,
                    })
                } else {
                    let span = expr.span;
                    Ok(Stmt {
                        kind: StmtKind::Expr(expr),
                        span,
                    })
                }
            }
        }
    }

    pub(super) fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.peek().span;
        match self.peek().kind {
            TokenKind::If => self.parse_if(),
            TokenKind::Match => self.parse_match(),
            TokenKind::Fn => self.parse_closure(),
            TokenKind::Move => {
                self.bump();
                let inner = self.parse_expr()?;
                let span = start.merge(inner.span);
                Ok(Expr {
                    kind: ExprKind::Move(Box::new(inner)),
                    span,
                })
            }
            TokenKind::LBrace => {
                let b = self.parse_block()?;
                let span = b.span;
                Ok(Expr {
                    kind: ExprKind::Block(b),
                    span,
                })
            }
            TokenKind::Comptime => {
                self.bump();
                let b = self.parse_block()?;
                let span = start.merge(b.span);
                Ok(Expr {
                    kind: ExprKind::Comptime(b),
                    span,
                })
            }
            TokenKind::Par => self.parse_par_for(),
            TokenKind::Ident(ref s)
                if s == "vector"
                    && self
                        .tokens
                        .get(self.pos + 1)
                        .is_some_and(|t| t.kind == TokenKind::For) =>
            {
                self.parse_vector_for()
            }
            TokenKind::TaskGroup => {
                self.bump();
                let (name, _) = self.expect_ident()?;
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Ok(Expr {
                    kind: ExprKind::TaskGroup { name, body },
                    span,
                })
            }
            TokenKind::Region => {
                self.bump();
                let (name, _) = self.expect_ident()?;
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Ok(Expr {
                    kind: ExprKind::Region { name, body },
                    span,
                })
            }
            TokenKind::Return => {
                self.bump();
                if matches!(
                    self.peek().kind,
                    TokenKind::Nl
                        | TokenKind::Semi
                        | TokenKind::RBrace
                        | TokenKind::Comma
                        | TokenKind::Eof
                ) {
                    Ok(Expr {
                        kind: ExprKind::Return(None),
                        span: start,
                    })
                } else {
                    let val = self.parse_expr()?;
                    let span = start.merge(val.span);
                    Ok(Expr {
                        kind: ExprKind::Return(Some(Box::new(val))),
                        span,
                    })
                }
            }
            TokenKind::Break => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::Break,
                    span: start,
                })
            }
            TokenKind::Continue => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::Continue,
                    span: start,
                })
            }
            _ => self.parse_binary(1),
        }
    }

    fn parse_vector_for(&mut self) -> Result<Expr, ParseError> {
        let start_tok = self.bump(); // `vector`
        self.expect(TokenKind::For, "`for`")?;
        let mut width: Option<usize> = None;
        if self.eat(&TokenKind::LParen) {
            let (opt_name, opt_span) = self.expect_ident()?;
            if opt_name != "width" {
                return Err(ParseError {
                    code: "E0001",
                    message: format!(
                        "unknown `vector for` option `{opt_name}`; expected `width`"
                    ),
                    hint: Some("use `vector for(width: 4) i in 0..n { ... }`".into()),
                    span: opt_span,
                });
            }
            self.expect(TokenKind::Colon, "`:`")?;
            match self.peek().kind.clone() {
                TokenKind::IntLit(v, _) => {
                    self.bump();
                    width = Some(v as usize);
                }
                _ => {
                    return Err(ParseError {
                        code: "E0001",
                        message: "expected integer lane width in `vector for(width: N)`".into(),
                        hint: Some("valid widths are 2, 4, 8, or 16".into()),
                        span: self.peek().span,
                    });
                }
            }
            self.expect(TokenKind::RParen, "`)`")?;
        }
        let (var, _) = self.expect_ident()?;
        self.expect(TokenKind::In, "`in`")?;
        let range_start = self.parse_expr()?;
        self.expect(TokenKind::DotDot, "`..`")?;
        let range_end = self.parse_expr()?;
        let body = self.parse_block()?;
        let span = start_tok.span.merge(body.span);
        Ok(Expr {
            kind: ExprKind::VectorFor {
                var,
                start: Box::new(range_start),
                end: Box::new(range_end),
                width,
                body,
            },
            span,
        })
    }

    fn parse_par_for(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::Par, "`par`")?;
        self.expect(TokenKind::For, "`for`")?;
        let mut grain = None;
        let mut first_tuple: Option<(String, String)> = None;
        if self.eat(&TokenKind::LParen) {
            let (k, kspan) = self.expect_ident()?;
            if self.eat(&TokenKind::Colon) {
                if k != "grain" {
                    return Err(ParseError {
                        code: "E0002",
                        message: format!("expected `grain` option in `par for(...)`, found `{k}`"),
                        hint: Some("write `par for(grain: 64) i in 0..n { ... }`".into()),
                        span: kspan,
                    });
                }
                grain = Some(Box::new(self.parse_expr()?));
                self.expect(TokenKind::RParen, "`)`")?;
            } else {
                self.expect(TokenKind::Comma, "`,`")?;
                let (v, _) = self.expect_ident()?;
                self.expect(TokenKind::RParen, "`)`")?;
                first_tuple = Some((k, v));
            }
        }
        let (idx_var, var) = if let Some((iv, v)) = first_tuple {
            (Some(iv), v)
        } else if self.eat(&TokenKind::LParen) {
            let (iv, _) = self.expect_ident()?;
            self.expect(TokenKind::Comma, "`,`")?;
            let (v, _) = self.expect_ident()?;
            self.expect(TokenKind::RParen, "`)`")?;
            (Some(iv), v)
        } else {
            let (v, _) = self.expect_ident()?;
            (None, v)
        };
        self.expect(TokenKind::In, "`in`")?;
        let first_expr = self.parse_expr()?;
        let iter = if self.eat(&TokenKind::DotDot) {
            let end_expr = self.parse_expr()?;
            ParIter::Range {
                start: Box::new(first_expr),
                end: Box::new(end_expr),
            }
        } else {
            ParIter::Slice(Box::new(first_expr))
        };
        let reduce = if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "reduce") {
            let r_start = self.bump().span;
            self.expect(TokenKind::LParen, "`(`")?;
            let op = match &self.peek().kind {
                TokenKind::Plus => {
                    self.bump();
                    ParReduceOp::Add
                }
                TokenKind::Star => {
                    self.bump();
                    ParReduceOp::Mul
                }
                TokenKind::Ident(s) if s == "min" => {
                    self.bump();
                    ParReduceOp::Min
                }
                TokenKind::Ident(s) if s == "max" => {
                    self.bump();
                    ParReduceOp::Max
                }
                _ => {
                    let custom = self.parse_expr()?;
                    ParReduceOp::Custom(Box::new(custom))
                }
            };
            self.expect(TokenKind::Colon, "`:`")?;
            let init = self.parse_expr()?;
            let r_end = self.expect(TokenKind::RParen, "`)`")?;
            Some(ParReduce {
                op,
                init: Box::new(init),
                span: r_start.merge(r_end),
            })
        } else {
            None
        };
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Ok(Expr {
            kind: ExprKind::ParFor {
                idx_var,
                var,
                iter,
                grain,
                reduce,
                body,
            },
            span,
        })
    }

    fn parse_if(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::If, "`if`")?;
        let cond = self.parse_expr()?;
        let then_block = self.parse_block()?;
        let mut end = then_block.span;
        let else_branch = if self.eat(&TokenKind::Else) {
            let e = if matches!(self.peek().kind, TokenKind::If) {
                self.parse_if()?
            } else {
                let b = self.parse_block()?;
                let s = b.span;
                Expr {
                    kind: ExprKind::Block(b),
                    span: s,
                }
            };
            end = e.span;
            Some(Box::new(e))
        } else {
            None
        };
        Ok(Expr {
            kind: ExprKind::If {
                cond: Box::new(cond),
                then_block,
                else_branch,
            },
            span: start.merge(end),
        })
    }

    fn parse_match(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::Match, "`match`")?;
        let scrutinee = self.parse_expr()?;
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut arms = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let pattern = self.parse_pattern()?;
            self.expect(TokenKind::FatArrow, "`=>`")?;
            let body = self.parse_expr()?;
            let span = pattern.span.merge(body.span);
            arms.push(MatchArm {
                pattern,
                body,
                span,
            });
            if !self.eat(&TokenKind::Comma) {
                self.skip_newlines();
            } else {
                self.skip_newlines();
            }
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(Expr {
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: start.merge(end),
        })
    }

    fn binop_prec(kind: &TokenKind) -> Option<(u8, BinOp)> {
        Some(match kind {
            TokenKind::OrOr => (1, BinOp::Or),
            TokenKind::AndAnd => (2, BinOp::And),
            TokenKind::EqEq => (3, BinOp::Eq),
            TokenKind::BangEq => (3, BinOp::Ne),
            TokenKind::Lt => (3, BinOp::Lt),
            TokenKind::LtEq => (3, BinOp::Le),
            TokenKind::Gt => (3, BinOp::Gt),
            TokenKind::GtEq => (3, BinOp::Ge),
            TokenKind::Pipe => (4, BinOp::BitOr),
            TokenKind::Caret => (5, BinOp::BitXor),
            TokenKind::Amp => (6, BinOp::BitAnd),
            TokenKind::Shl => (7, BinOp::Shl),
            TokenKind::Shr => (7, BinOp::Shr),
            TokenKind::Plus => (8, BinOp::Add),
            TokenKind::Minus => (8, BinOp::Sub),
            TokenKind::Star => (9, BinOp::Mul),
            TokenKind::Slash => (9, BinOp::Div),
            TokenKind::Percent => (9, BinOp::Rem),
            _ => return None,
        })
    }

    fn parse_binary(&mut self, min_prec: u8) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_unary()?;
        while let Some((prec, op)) = Self::binop_prec(&self.peek().kind) {
            if prec < min_prec {
                break;
            }
            self.bump();
            let rhs = self.parse_binary(prec + 1)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        let start = self.peek().span;
        match self.peek().kind {
            TokenKind::Minus => {
                self.bump();
                let expr = self.parse_unary()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Neg,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            TokenKind::Bang => {
                self.bump();
                let expr = self.parse_unary()?;
                let span = start.merge(expr.span);
                Ok(Expr {
                    kind: ExprKind::Unary {
                        op: UnaryOp::Not,
                        expr: Box::new(expr),
                    },
                    span,
                })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_call_args(&mut self, allow_named: bool) -> Result<(Vec<CallArg>, Span), ParseError> {
        let mut args = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let a_start = self.peek().span;
            let arg_name = if allow_named
                && matches!(self.peek().kind, TokenKind::Ident(_))
                && matches!(self.peek_at(1).kind, TokenKind::Colon)
            {
                let (n, _) = self.expect_ident()?;
                self.expect(TokenKind::Colon, "`:`")?;
                Some(n)
            } else {
                None
            };
            let mark = if self.eat(&TokenKind::Amp) {
                ArgMark::Inout
            } else if self.eat(&TokenKind::Move) {
                ArgMark::Move
            } else {
                ArgMark::None
            };
            let a_expr = self.parse_expr()?;
            let a_span = a_start.merge(a_expr.span);
            args.push(CallArg {
                name: arg_name,
                mark,
                expr: a_expr,
                span: a_span,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let end = self.expect(TokenKind::RParen, "`)`")?;
        Ok((args, end))
    }

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.eat(&TokenKind::Dot) {
                if let TokenKind::IntLit(idx, None) = self.peek().kind {
                    let idx_span = self.bump().span;
                    let span = expr.span.merge(idx_span);
                    expr = Expr {
                        kind: ExprKind::TupleIndex {
                            base: Box::new(expr),
                            index: idx as usize,
                        },
                        span,
                    };
                    continue;
                }
                let (field, f_span) = self.expect_ident()?;
                let mut m_type_args = Vec::new();
                if matches!(self.peek().kind, TokenKind::LBracket) {
                    let saved = self.pos;
                    self.bump();
                    if let Ok((targs, _)) = self.parse_type_arg_list()
                        && matches!(self.peek().kind, TokenKind::LParen)
                    {
                        m_type_args = targs;
                    } else {
                        self.pos = saved;
                    }
                }
                if self.eat(&TokenKind::LParen) {
                    let (args, end) = self.parse_call_args(true)?;
                    let span = expr.span.merge(end);
                    expr = Expr {
                        kind: ExprKind::MethodCall {
                            base: Box::new(expr),
                            method: field,
                            type_args: m_type_args,
                            args,
                        },
                        span,
                    };
                } else {
                    let span = expr.span.merge(f_span);
                    expr = Expr {
                        kind: ExprKind::Field {
                            base: Box::new(expr),
                            field,
                        },
                        span,
                    };
                }
            } else if self.eat(&TokenKind::LBracket) {
                if self.eat(&TokenKind::DotDot) {
                    let end_expr = if matches!(self.peek().kind, TokenKind::RBracket) {
                        None
                    } else {
                        Some(Box::new(self.parse_expr()?))
                    };
                    let end = self.expect(TokenKind::RBracket, "`]`")?;
                    let span = expr.span.merge(end);
                    expr = Expr {
                        kind: ExprKind::Slice {
                            base: Box::new(expr),
                            start: None,
                            end: end_expr,
                        },
                        span,
                    };
                } else {
                    let first = self.parse_expr()?;
                    if self.eat(&TokenKind::DotDot) {
                        let end_expr = if matches!(self.peek().kind, TokenKind::RBracket) {
                            None
                        } else {
                            Some(Box::new(self.parse_expr()?))
                        };
                        let end = self.expect(TokenKind::RBracket, "`]`")?;
                        let span = expr.span.merge(end);
                        expr = Expr {
                            kind: ExprKind::Slice {
                                base: Box::new(expr),
                                start: Some(Box::new(first)),
                                end: end_expr,
                            },
                            span,
                        };
                    } else {
                        let end = self.expect(TokenKind::RBracket, "`]`")?;
                        let span = expr.span.merge(end);
                        expr = Expr {
                            kind: ExprKind::Index {
                                base: Box::new(expr),
                                index: Box::new(first),
                            },
                            span,
                        };
                    }
                }
            } else if self.eat(&TokenKind::Question) {
                let q_span = self.tokens[self.pos - 1].span;
                let span = expr.span.merge(q_span);
                expr = Expr {
                    kind: ExprKind::Try(Box::new(expr)),
                    span,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::IntLit(v, suffix) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::IntLit(v, suffix),
                    span: tok.span,
                })
            }
            TokenKind::FloatLit(v) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::FloatLit(v),
                    span: tok.span,
                })
            }
            TokenKind::True => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::BoolLit(true),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::BoolLit(false),
                    span: tok.span,
                })
            }
            TokenKind::StrLit(s) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::StrLit(s),
                    span: tok.span,
                })
            }
            TokenKind::FStrLit(raw) => {
                self.bump();
                let parts = super::fstr::parse_fstr_parts(&raw, tok.span)?;
                Ok(Expr {
                    kind: ExprKind::FStr(parts),
                    span: tok.span,
                })
            }
            TokenKind::CharLit(c) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::CharLit(c),
                    span: tok.span,
                })
            }
            TokenKind::Unsafe => {
                self.bump();
                let b = self.parse_block()?;
                let span = tok.span.merge(b.span);
                Ok(Expr {
                    kind: ExprKind::Unsafe(b),
                    span,
                })
            }
            TokenKind::At => {
                self.bump();
                let (attr_name, attr_span) = self.expect_ident()?;
                if attr_name != "relaxed" {
                    return Err(ParseError {
                        code: "E0001",
                        message: format!(
                            "unsupported block attribute `@{attr_name}`; only `@relaxed {{ ... }}` is supported"
                        ),
                        hint: None,
                        span: tok.span.merge(attr_span),
                    });
                }
                let b = self.parse_block()?;
                let span = tok.span.merge(b.span);
                Ok(Expr {
                    kind: ExprKind::Relaxed(b),
                    span,
                })
            }
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    return Ok(Expr {
                        kind: ExprKind::UnitLit,
                        span: tok.span.merge(self.tokens[self.pos - 1].span),
                    });
                }
                let first = self.parse_expr()?;
                if self.eat(&TokenKind::Comma) {
                    let mut elems = vec![first];
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        elems.push(self.parse_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    let end = self.expect(TokenKind::RParen, "`)`")?;
                    return Ok(Expr {
                        kind: ExprKind::TupleLit(elems),
                        span: tok.span.merge(end),
                    });
                }
                let end = self.expect(TokenKind::RParen, "`)`")?;
                let mut first = first;
                first.span = tok.span.merge(end);
                Ok(first)
            }
            TokenKind::LBracket => {
                self.bump();
                let mut elems = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
                    elems.push(self.parse_expr()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let end = self.expect(TokenKind::RBracket, "`]`")?;
                Ok(Expr {
                    kind: ExprKind::ArrayLit(elems),
                    span: tok.span.merge(end),
                })
            }
            TokenKind::Ident(name) => {
                self.bump();
                let mut type_args = Vec::new();
                let mut end = tok.span;
                // Check for explicit generic type arguments:
                // - PascalCase type name followed by `[...]` (e.g. `Pair[i64, f64](...)`, `Option[i64].None`)
                // - lowercase fn name followed by `[...](...)` (e.g. `id[i64](42)`)
                if matches!(self.peek().kind, TokenKind::LBracket) {
                    let is_pascal = name.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                    let saved_pos = self.pos;
                    self.bump(); // consume `[`
                    if let Ok((parsed_args, rbracket_span)) = self.parse_type_arg_list() {
                        let followed_by_call = matches!(self.peek().kind, TokenKind::LParen);
                        if is_pascal || followed_by_call {
                            type_args = parsed_args;
                            end = rbracket_span;
                        } else {
                            self.pos = saved_pos;
                        }
                    } else {
                        self.pos = saved_pos;
                    }
                }
                if self.eat(&TokenKind::LParen) {
                    let is_struct_lit = matches!(self.peek().kind, TokenKind::Ident(_))
                        && matches!(self.peek_at(1).kind, TokenKind::Colon);
                    if is_struct_lit {
                        let mut fields = Vec::new();
                        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                            let (f_name, f_start) = self.expect_ident()?;
                            self.expect(TokenKind::Colon, "`:`")?;
                            let value = self.parse_expr()?;
                            let f_span = f_start.merge(value.span);
                            fields.push(FieldInit {
                                name: f_name,
                                value,
                                span: f_span,
                            });
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        let end = self.expect(TokenKind::RParen, "`)`")?;
                        Ok(Expr {
                            kind: ExprKind::StructLit {
                                name,
                                type_args,
                                fields,
                            },
                            span: tok.span.merge(end),
                        })
                    } else {
                        let (args, end) = self.parse_call_args(false)?;
                        Ok(Expr {
                            kind: ExprKind::Call {
                                callee: name,
                                type_args,
                                args,
                            },
                            span: tok.span.merge(end),
                        })
                    }
                } else if !type_args.is_empty() {
                    Ok(Expr {
                        kind: ExprKind::TypeApp { name, type_args },
                        span: tok.span.merge(end),
                    })
                } else {
                    Ok(Expr {
                        kind: ExprKind::Ident(name),
                        span: tok.span,
                    })
                }
            }
            _ => Err(ParseError {
                code: "E0002",
                message: format!("expected expression, found `{:?}`", tok.kind),
                hint: None,
                span: tok.span,
            }),
        }
    }
}
