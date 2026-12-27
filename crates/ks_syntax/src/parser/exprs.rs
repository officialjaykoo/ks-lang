use crate::ast::*;
use crate::lexer::{Span, TokenKind};

use super::{ParseError, Parser};

impl Parser<'_> {
    /// The block of a construct: a function, `if`, `for`, `unsafe` and so on.
    pub(super) fn parse_block(&mut self) -> Result<Block, ParseError> {
        let start = self.open_brace()?;
        self.parse_block_rest(start)
    }

    /// A block after its `{`.
    fn parse_block_rest(&mut self, start: Span) -> Result<Block, ParseError> {
        self.skip_newlines();
        let mut stmts = Vec::new();
        let mut tail = None;

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            self.check_block_end()?;
            let at = self.pos;
            let stmt = match self.parse_stmt() {
                Ok(stmt) => stmt,
                Err(e) => {
                    self.recover_stmt(at, e)?;
                    self.skip_newlines();
                    continue;
                }
            };
            if let Err(e) = self.expect_line_end("a statement", "") {
                self.recover_stmt(at, e)?;
            }
            self.skip_newlines();

            if matches!(self.peek().kind, TokenKind::RBrace) {
                match stmt.kind {
                    StmtKind::Expr(e) => tail = Some(Box::new(e)),
                    _ => stmts.push(stmt),
                }
                break;
            }
            stmts.push(stmt);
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
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "const")
            && matches!(self.peek_at(1).kind, TokenKind::Ident(_))
        {
            return Err(ParseError {
                code: "E0039",
                message: "KS-Lang has no `const` in a function".into(),
                hint: Some("write `let`, or put `comptime let NAME: T = ...` outside the function".into()),
                span: start,
                fixes: Vec::new(),
            });
        }
        match self.peek().kind {
            TokenKind::Let | TokenKind::Var => {
                let mutable = matches!(self.bump().kind, TokenKind::Var);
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
                    let (name, name_span) = self.expect_ident()?;
                    if !mutable
                        && name == "mut"
                        && !matches!(self.peek().kind, TokenKind::Colon | TokenKind::Eq)
                    {
                        let kw_span = start.merge(name_span);
                        return Err(ParseError {
                            code: "E0039",
                            message: "Rust `let mut` is written `var` in KS-Lang".into(),
                            hint: Some("replace `let mut` with `var`".into()),
                            span: kw_span,
                            fixes: vec![crate::diag::Fix::single(
                                "replace `let mut` with `var`",
                                crate::diag::Applicability::MachineApplicable,
                                kw_span,
                                "var",
                            )],
                        });
                    }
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
                self.no_let_condition(
                    start,
                    "while",
                    "use `loop` with `match`: `loop { match value { Some(x) => { ... }, _ => break } }`",
                )?;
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
                    let checked = if matches!(op, AssignOp::DivAssign | AssignOp::RemAssign) { self.eat_checked() } else { None };
                    let value = Self::marked(checked, self.parse_expr()?);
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
                self.bump();
                let b = self.parse_block_rest(start)?;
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
            TokenKind::CancelShield => {
                self.bump();
                let b = self.parse_block()?;
                let span = start.merge(b.span);
                Ok(Expr { kind: ExprKind::CancelShield(b), span })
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
                    TokenKind::Nl | TokenKind::RBrace | TokenKind::Comma | TokenKind::Eof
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
            if let TokenKind::IntLit(n, _) = self.peek().kind {
                let span = self.peek().span;
                let at = Span { start: span.start, end: span.start };
                return Err(ParseError {
                    code: "E0002",
                    message: "the width of `vector for` is given by name".into(),
                    hint: Some(format!("write `vector for(width: {n})`; valid widths are 2, 4, 8, or 16")),
                    span,
                    fixes: vec![crate::diag::Fix::single("add `width: `", crate::diag::Applicability::MachineApplicable, at, "width: ")],
                });
            }
            let (opt_name, opt_span) = self.expect_ident()?;
            if opt_name != "width" {
                return Err(ParseError {
                    code: "E0002",
                    message: format!(
                        "unknown `vector for` option `{opt_name}`; expected `width`"
                    ),
                    hint: Some("use `vector for(width: 4) i in 0..n { ... }`".into()),
                    span: opt_span,
                    fixes: Vec::new(),
                });
            }
            self.expect(TokenKind::Colon, "`:`")?;
            match self.peek().kind.clone() {
                TokenKind::IntLit(v, _) => {
                    self.bump();
                    width = Some(usize::try_from(v).unwrap_or(0));
                }
                _ => {
                    return Err(ParseError {
                        code: "E0002",
                        message: "expected integer lane width in `vector for(width: N)`".into(),
                        hint: Some("valid widths are 2, 4, 8, or 16".into()),
                        span: self.peek().span,
                        fixes: Vec::new(),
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
                        fixes: Vec::new(),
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

    /// `if let` and `while let` of Rust; the peeked token is after `if` or `while`.
    fn no_let_condition(&self, start: Span, word: &str, hint: &str) -> Result<(), ParseError> {
        if self.peek().kind != TokenKind::Let {
            return Ok(());
        }
        Err(ParseError {
            code: "E0039",
            message: format!("KS-Lang has no `{word} let`"),
            hint: Some(hint.into()),
            span: start.merge(self.peek().span),
            fixes: Vec::new(),
        })
    }

    fn parse_if(&mut self) -> Result<Expr, ParseError> {
        let start = self.expect(TokenKind::If, "`if`")?;
        self.no_let_condition(start, "if", "use `match`: `match value { Some(x) => { ... }, _ => { ... } }`")?;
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
            self.if_end = end.end;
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
        self.open_brace()?;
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
                self.expect_line_end("a match arm", " or a `,`")?;
            }
            self.skip_newlines();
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

    /// `checked` in front of an index, an argument or a divisor, which keeps the check at run time. Anywhere
    /// else, and where nothing that it could mark comes next, it is a name.
    fn eat_checked(&mut self) -> Option<Span> {
        if !matches!(&self.peek().kind, TokenKind::Ident(s) if s == "checked") {
            return None;
        }
        let next = &self.peek_at(1).kind;
        let ends = matches!(
            next,
            TokenKind::RBracket | TokenKind::RParen | TokenKind::RBrace | TokenKind::LBrace | TokenKind::Comma | TokenKind::Nl | TokenKind::Eof
        );
        let is_name = ends
            || matches!(next, TokenKind::Dot | TokenKind::DotDot | TokenKind::LBracket)
            || Self::binop_prec(next).is_some();
        // `checked ..end` marks the end of a range from the start.
        let open_range = *next == TokenKind::DotDot && self.peek_at(2).kind != TokenKind::RBracket;
        (!is_name || open_range).then(|| self.bump().span)
    }

    /// `index`, with the `checked` that came in front of it, if any.
    fn marked(checked: Option<Span>, index: Expr) -> Expr {
        match checked {
            Some(span) => Expr { span: span.merge(index.span), kind: ExprKind::Checked(Box::new(index)) },
            None => index,
        }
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
            let checked = if matches!(op, BinOp::Div | BinOp::Rem) { self.eat_checked() } else { None };
            let rhs = Self::marked(checked, self.parse_binary(prec + 1)?);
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
            let value_at = self.peek().span.start;
            let mark = if self.eat(&TokenKind::Amp) {
                if let TokenKind::Ident(s) = &self.peek().kind
                    && s == "mut"
                    && matches!(
                        self.peek_at(1).kind,
                        TokenKind::Ident(_) | TokenKind::LParen | TokenKind::Star
                    )
                {
                    let amp_span = self.tokens[self.pos - 1].span;
                    let mut_span = self.peek().span;
                    let next_span = self.peek_at(1).span;
                    let remove_span = Span::new(mut_span.start, next_span.start);
                    return Err(ParseError {
                        code: "E0039",
                        message: "Rust `&mut` call-site marker is written `&` in KS-Lang".into(),
                        hint: Some("replace `&mut x` with `&x` for `inout` arguments".into()),
                        span: amp_span.merge(mut_span),
                        fixes: vec![crate::diag::Fix::single(
                            "replace `&mut ` with `&`",
                            crate::diag::Applicability::MachineApplicable,
                            remove_span,
                            "",
                        )],
                    });
                }
                ArgMark::Inout
            } else if self.eat(&TokenKind::Move) {
                ArgMark::Move
            } else {
                ArgMark::None
            };
            // `f(checked(x))` calls a function with that name.
            let next = self.peek_at(1);
            let is_call = matches!(next.kind, TokenKind::LParen) && self.peek().span.end == next.span.start;
            let checked = if mark == ArgMark::None && !is_call { self.eat_checked() } else { None };
            let a_expr = Self::marked(checked, self.parse_expr()?);
            let a_span = a_start.merge(a_expr.span);
            args.push(CallArg {
                name: arg_name,
                value_at,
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
                let (field, f_span) = self.expect_name()?;
                let mut m_type_args = Vec::new();
                if matches!(self.peek().kind, TokenKind::LBracket) {
                    let saved = self.here();
                    self.bump();
                    match (self.parse_type_arg_list(), &expr.kind) {
                        (Ok((targs, _)), _) if matches!(self.peek().kind, TokenKind::LParen) => m_type_args = targs,
                        // `math.Vec2[i64].new()`
                        (Ok((type_args, end)), ExprKind::Ident(module))
                            if matches!(self.peek().kind, TokenKind::Dot)
                                && field.starts_with(|c: char| c.is_ascii_uppercase())
                                && !self.is_table_index(&field, &type_args) =>
                        {
                            let kind = ExprKind::TypeApp { qualifier: Some(module.clone()), name: field, type_args };
                            expr = Expr { kind, span: expr.span.merge(end) };
                            continue;
                        }
                        _ => self.go_back(saved),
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
                let checked = self.eat_checked();
                let base = Box::new(expr);
                let start = base.span;
                let first = match self.peek().kind {
                    TokenKind::DotDot => None,
                    _ => Some(Box::new(Self::marked(checked, self.parse_expr()?))),
                };
                let kind = if self.eat(&TokenKind::DotDot) {
                    let end = match self.peek().kind {
                        TokenKind::RBracket => None,
                        // One mark is enough for both.
                        _ if first.is_some() => Some(Box::new(self.parse_expr()?)),
                        _ => Some(Box::new(Self::marked(checked, self.parse_expr()?))),
                    };
                    ExprKind::Slice { base, start: first, end }
                } else {
                    let index = first.expect("no `..`, so an expression came first");
                    ExprKind::Index { base, index }
                };
                let end = self.expect(TokenKind::RBracket, "`]`")?;
                expr = Expr { kind, span: start.merge(end) };
            } else if matches!(
                expr.kind,
                ExprKind::Index { .. } | ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::CallValue { .. }
            ) && self.eat(&TokenKind::LParen)
            {
                let (args, end) = self.parse_call_args(false)?;
                let span = expr.span.merge(end);
                expr = Expr { kind: ExprKind::CallValue { callee: Box::new(expr), args }, span };
            } else if self.eat(&TokenKind::Question) {
                let q_span = self.tokens[self.pos - 1].span;
                let span = expr.span.merge(q_span);
                expr = Expr {
                    kind: ExprKind::Try(Box::new(expr)),
                    span,
                };
            } else {
                self.check_rust_double_colon()?;
                if matches!(self.peek().kind, TokenKind::Bang)
                    && matches!(self.peek_at(1).kind, TokenKind::LParen | TokenKind::LBracket)
                    && let ExprKind::Ident(ref name) = expr.kind
                {
                    let bang_span = self.peek().span;
                    let full = expr.span.merge(bang_span);
                    let (hint, fixes) = match name.as_str() {
                        "println" | "print" => (
                            "use `io.println(...)` / `io.print(...)` (or `f\"...\"` for formatting)".to_string(),
                            Vec::new(),
                        ),
                        "format" => (
                            "use an f-string `f\"...\"` instead of `format!(...)`".to_string(),
                            Vec::new(),
                        ),
                        "vec" => (
                            "use `List[T].new()` with `.push(...)` or `List[T].filled(n, val)`".to_string(),
                            Vec::new(),
                        ),
                        "assert" if matches!(self.peek_at(1).kind, TokenKind::LParen) => (
                            "use `assert(...)` without `!`".to_string(),
                            vec![crate::diag::Fix::single(
                                "remove `!` from `assert!`",
                                crate::diag::Applicability::MachineApplicable,
                                bang_span,
                                "",
                            )],
                        ),
                        _ => (
                            "KS-Lang uses functions, `comptime`, and `f\"...\"` strings instead of `!` macros".to_string(),
                            Vec::new(),
                        ),
                    };
                    return Err(ParseError {
                        code: "E0039",
                        message: format!("Rust macro `{name}!` is not used in KS-Lang"),
                        hint: Some(hint),
                        span: full,
                        fixes,
                    });
                }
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
            TokenKind::FloatLit(v, suffix) => {
                self.bump();
                Ok(Expr {
                    kind: ExprKind::FloatLit(v, suffix),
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
                let parts = super::fstr::parse_fstr_parts(&raw, tok.span, self.places)?;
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
                if attr_name == "relaxed" {
                    let full_span = tok.span.merge(attr_span);
                    return Err(ParseError {
                        code: "E0002",
                        message: "`@relaxed` was renamed to `@fast_math`".into(),
                        hint: Some("replace `@relaxed { ... }` with `@fast_math { ... }`".into()),
                        span: full_span,
                        fixes: vec![crate::diag::Fix::single(
                            "replace `@relaxed` with `@fast_math`",
                            crate::diag::Applicability::MachineApplicable,
                            full_span,
                            "@fast_math",
                        )],
                    });
                }
                if attr_name != "fast_math" {
                    return Err(ParseError {
                        code: "E0002",
                        message: format!(
                            "unsupported block attribute `@{attr_name}`; only `@fast_math {{ ... }}` is supported"
                        ),
                        hint: None,
                        span: tok.span.merge(attr_span),
                        fixes: Vec::new(),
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
                self.expect(TokenKind::RParen, "`)`")?;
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
            // `self` and `Self` are values and types that are there; nothing can have the other words as its name.
            TokenKind::Ident(ref name) if !matches!(name.as_str(), "self" | "Self") && tok.kind.reserved_word().is_some() => {
                Err(self.no_name())
            }
            TokenKind::Ident(name) => {
                self.bump();
                let is_pascal = name.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                let mut type_args = Vec::new();
                let mut end = tok.span;
                // Check for explicit generic type arguments:
                // - PascalCase type name followed by `[...]` (e.g. `Pair[i64, f64](...)`, `Option[i64].None`)
                // - lowercase fn name followed by `[...](...)` (e.g. `id[i64](42)`)
                if matches!(self.peek().kind, TokenKind::LBracket) {
                    let saved = self.here();
                    self.bump(); // consume `[`
                    match self.parse_type_arg_list() {
                        Ok((parsed_args, rbracket_span)) => {
                            let followed_by_call = matches!(self.peek().kind, TokenKind::LParen);
                            if (is_pascal && !self.is_table_index(&name, &parsed_args)) || followed_by_call {
                                type_args = parsed_args;
                                end = rbracket_span;
                            } else {
                                self.go_back(saved);
                            }
                        }
                        Err(e) if is_pascal && e.code == "E0039" => return Err(e),
                        Err(_) => {
                            self.go_back(saved);
                        }
                    }
                } else if is_pascal
                    && let Some(e) = self.rust_angle_generics_error(self.pos, true)
                {
                    return Err(e);
                }
                if is_pascal && matches!(self.peek().kind, TokenKind::LBrace) {
                    let mut look = 1usize;
                    while matches!(self.peek_at(look).kind, TokenKind::Nl) {
                        look += 1;
                    }
                    if matches!(self.peek_at(look).kind, TokenKind::Ident(_))
                        && matches!(self.peek_at(look + 1).kind, TokenKind::Colon)
                    {
                        let lbrace_span = self.bump().span;
                        self.skip_newlines();
                        let mut ok_pairs = true;
                        let mut field_count = 0usize;
                        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                            if self.expect_ident().is_err()
                                || self.expect(TokenKind::Colon, "`:`").is_err()
                                || self.parse_expr().is_err()
                            {
                                ok_pairs = false;
                                break;
                            }
                            field_count += 1;
                            if !self.eat(&TokenKind::Comma) {
                                self.skip_newlines();
                                break;
                            }
                            self.skip_newlines();
                        }
                        let rbrace_span = if ok_pairs && matches!(self.peek().kind, TokenKind::RBrace) {
                            Some(self.bump().span)
                        } else {
                            None
                        };
                        let (full_span, fixes) = if let Some(rb) = rbrace_span
                            && field_count > 0
                        {
                            (
                                tok.span.merge(rb),
                                vec![crate::diag::Fix {
                                    label: format!("use parentheses for struct literal `{name}(...)`"),
                                    applicability: crate::diag::Applicability::MachineApplicable,
                                    edits: vec![
                                        crate::diag::TextEdit {
                                            span: lbrace_span,
                                            replacement: "(".into(),
                                            label: "replace `{` with `(`".into(),
                                        },
                                        crate::diag::TextEdit {
                                            span: rb,
                                            replacement: ")".into(),
                                            label: "replace `}` with `)`".into(),
                                        },
                                    ],
                                }],
                            )
                        } else {
                            (tok.span.merge(lbrace_span), Vec::new())
                        };
                        return Err(ParseError {
                            code: "E0039",
                            message: format!("Rust braced struct literal `{name} {{ ... }}` uses parentheses in KS-Lang"),
                            hint: Some(format!("write `{name}(field: value)` instead of `{name} {{ field: value }}`")),
                            span: full_span,
                            fixes,
                        });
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
                            let value_at = self.peek().span.start;
                            let value = self.parse_expr()?;
                            let f_span = f_start.merge(value.span);
                            fields.push(FieldInit {
                                name: f_name,
                                value_at,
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
                        kind: ExprKind::TypeApp { qualifier: None, name, type_args },
                        span: tok.span.merge(end),
                    })
                } else {
                    Ok(Expr {
                        kind: ExprKind::Ident(name),
                        span: tok.span,
                    })
                }
            }
            TokenKind::Pipe | TokenKind::OrOr => Err(ParseError {
                code: "E0039",
                message: "Rust pipe closure syntax `|...|` is not used in KS-Lang".into(),
                hint: Some("use `fn(x: T) -> R => expr` (or `fn(x: T) -> R { ... }`) for closures".into()),
                span: tok.span,
                fixes: Vec::new(),
            }),
            TokenKind::Else => {
                let between = self.src.get(self.if_end..tok.span.start).filter(|t| t.trim().is_empty());
                let fix = between.map(|_| {
                    let gap = Span { start: self.if_end, end: tok.span.start };
                    crate::diag::Fix::single("put `else` behind the `}`", crate::diag::Applicability::MachineApplicable, gap, " ")
                });
                Err(ParseError {
                    code: "E0002",
                    message: "`else` without an `if` before it".into(),
                    hint: Some("`else` must follow the closing brace of its `if` on the same line: `} else {`".into()),
                    span: tok.span,
                    fixes: fix.into_iter().collect(),
                })
            }
            _ => Err(ParseError {
                code: "E0002",
                message: format!("expected expression, found `{:?}`", tok.kind),
                hint: matches!(
                    tok.kind,
                    TokenKind::Plus | TokenKind::Slash | TokenKind::Percent | TokenKind::AndAnd | TokenKind::EqEq
                )
                .then(|| "to go on with an expression on the next line, end the line before it with the operator".into()),
                span: tok.span,
                fixes: Vec::new(),
            }),
        }
    }
}
