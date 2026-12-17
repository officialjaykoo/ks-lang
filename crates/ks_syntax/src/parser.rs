use crate::ast::*;
use crate::lexer::{lex, Span, Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

pub fn parse(src: &str) -> Result<Module, ParseError> {
    let tokens = lex(src).map_err(|e| ParseError {
        message: e.message,
        span: e.span,
    })?;
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_module()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokenKind::Nl) {
            self.bump();
        }
    }

    fn eat(&mut self, expected: &TokenKind) -> bool {
        if &self.peek().kind == expected {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: TokenKind, label: &str) -> Result<Span, ParseError> {
        let tok = self.peek().clone();
        if tok.kind == expected {
            self.bump();
            Ok(tok.span)
        } else {
            Err(ParseError {
                message: format!("expected {label}, found `{:?}`", tok.kind),
                span: tok.span,
            })
        }
    }

    fn expect_ident(&mut self) -> Result<(String, Span), ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name) => {
                self.bump();
                Ok((name, tok.span))
            }
            _ => Err(ParseError {
                message: format!("expected identifier, found `{:?}`", tok.kind),
                span: tok.span,
            }),
        }
    }

    fn parse_module(&mut self) -> Result<Module, ParseError> {
        let mut items = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek().kind, TokenKind::Eof) {
            items.push(self.parse_item()?);
            self.skip_newlines();
        }
        Ok(Module { items })
    }

    fn parse_item(&mut self) -> Result<Item, ParseError> {
        let start = self.peek().span;
        let mut attrs = Vec::new();
        while self.eat(&TokenKind::At) {
            let a_start = self.tokens[self.pos - 1].span;
            let (name, a_end) = self.expect_ident()?;
            attrs.push(Attr {
                name,
                span: a_start.merge(a_end),
            });
            self.skip_newlines();
        }
        let is_pub = self.eat(&TokenKind::Pub);
        let (kind, end) = match &self.peek().kind {
            TokenKind::Fn => {
                let f = self.parse_fn(None)?;
                let end = f.span;
                (ItemKind::Fn(f), end)
            }
            TokenKind::Type => {
                let t = self.parse_type_def()?;
                let end = t.span;
                (ItemKind::Type(t), end)
            }
            TokenKind::Enum => {
                let e = self.parse_enum_def()?;
                let end = e.span;
                (ItemKind::Enum(e), end)
            }
            TokenKind::Impl => {
                let i = self.parse_impl_def()?;
                let end = i.span;
                (ItemKind::Impl(i), end)
            }
            TokenKind::Use => {
                self.bump();
                let mut path = Vec::new();
                let (first, mut end) = self.expect_ident()?;
                path.push(first);
                while self.eat(&TokenKind::Dot) {
                    let (seg, s) = self.expect_ident()?;
                    path.push(seg);
                    end = s;
                }
                (ItemKind::Use(path), end)
            }
            other => {
                return Err(ParseError {
                    message: format!(
                        "expected item (`fn`, `type`, `enum`, `impl`, `use`), found `{other:?}`"
                    ),
                    span: self.peek().span,
                });
            }
        };
        Ok(Item {
            attrs,
            is_pub,
            kind,
            span: start.merge(end),
        })
    }

    fn parse_generics(&mut self) -> Result<Vec<GenericParam>, ParseError> {
        let mut params = Vec::new();
        if !self.eat(&TokenKind::LBracket) {
            return Ok(params);
        }
        while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
            let start = self.peek().span;
            let is_comptime = self.eat(&TokenKind::Comptime);
            let (name, mut end) = self.expect_ident()?;
            let mut bounds = Vec::new();
            if self.eat(&TokenKind::Colon) {
                let (b, s) = self.expect_ident()?;
                bounds.push(b);
                end = s;
                while self.eat(&TokenKind::Plus) {
                    let (b, s) = self.expect_ident()?;
                    bounds.push(b);
                    end = s;
                }
            }
            params.push(GenericParam {
                is_comptime,
                name,
                bounds,
                span: start.merge(end),
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RBracket, "`]`")?;
        Ok(params)
    }

    fn parse_fn(&mut self, self_type: Option<&str>) -> Result<FnDef, ParseError> {
        let start = self.expect(TokenKind::Fn, "`fn`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.expect(TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let p_start = self.peek().span;
            let conv = if self.eat(&TokenKind::Inout) {
                ParamConv::Inout
            } else if self.eat(&TokenKind::Sink) {
                ParamConv::Sink
            } else {
                ParamConv::Let
            };
            let (p_name, p_name_span) = self.expect_ident()?;
            let (is_self, ty, p_span) = if p_name == "self" {
                let target = self_type.ok_or_else(|| ParseError {
                    message: "`self` parameter is only valid inside an `impl` block".into(),
                    span: p_name_span,
                })?;
                let ty = TypeExpr {
                    kind: TypeExprKind::Named {
                        name: target.to_string(),
                        args: Vec::new(),
                    },
                    span: p_name_span,
                };
                (true, ty, p_start.merge(p_name_span))
            } else {
                self.expect(TokenKind::Colon, "`:`")?;
                let ty = self.parse_type_expr()?;
                let p_span = p_start.merge(ty.span);
                (false, ty, p_span)
            };
            params.push(Param {
                conv,
                name: p_name,
                is_self,
                ty,
                span: p_span,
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
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Ok(FnDef {
            name,
            generics,
            params,
            ret_ty,
            body,
            span,
        })
    }

    fn parse_enum_def(&mut self) -> Result<EnumDef, ParseError> {
        let start = self.expect(TokenKind::Enum, "`enum`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut variants = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (v_name, v_start) = self.expect_ident()?;
            let mut v_end = v_start;
            let mut fields = Vec::new();
            if self.eat(&TokenKind::LParen) {
                let mut idx = 0usize;
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    // Support both named `Circle(r: f64)` and positional `Some(i64)` fields.
                    let is_named = matches!(self.peek().kind, TokenKind::Ident(_))
                        && matches!(self.peek_at(1).kind, TokenKind::Colon);
                    if is_named {
                        let (f_name, f_start) = self.expect_ident()?;
                        self.expect(TokenKind::Colon, "`:`")?;
                        let ty = self.parse_type_expr()?;
                        let f_span = f_start.merge(ty.span);
                        fields.push(FieldDef {
                            name: f_name,
                            ty,
                            span: f_span,
                        });
                    } else {
                        let ty = self.parse_type_expr()?;
                        let f_span = ty.span;
                        fields.push(FieldDef {
                            name: format!("_{idx}"),
                            ty,
                            span: f_span,
                        });
                    }
                    idx += 1;
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                v_end = self.expect(TokenKind::RParen, "`)`")?;
            }
            variants.push(VariantDef {
                name: v_name,
                fields,
                span: v_start.merge(v_end),
            });
            if !self.eat(&TokenKind::Comma) {
                self.skip_newlines();
            } else {
                self.skip_newlines();
            }
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(EnumDef {
            name,
            generics,
            variants,
            span: start.merge(end),
        })
    }

    fn parse_impl_def(&mut self) -> Result<ImplDef, ParseError> {
        let start = self.expect(TokenKind::Impl, "`impl`")?;
        let (target, _) = self.expect_ident()?;
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let _is_pub = self.eat(&TokenKind::Pub);
            methods.push(self.parse_fn(Some(&target))?);
            self.skip_newlines();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(ImplDef {
            target,
            methods,
            span: start.merge(end),
        })
    }

    fn parse_type_def(&mut self) -> Result<TypeDef, ParseError> {
        let start = self.expect(TokenKind::Type, "`type`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut fields = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (f_name, f_start) = self.expect_ident()?;
            self.expect(TokenKind::Colon, "`:`")?;
            let ty = self.parse_type_expr()?;
            let f_span = f_start.merge(ty.span);
            fields.push(FieldDef {
                name: f_name,
                ty,
                span: f_span,
            });
            if !self.eat(&TokenKind::Comma) {
                self.skip_newlines();
            } else {
                self.skip_newlines();
            }
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(TypeDef {
            name,
            generics,
            fields,
            span: start.merge(end),
        })
    }

    fn parse_type_expr(&mut self) -> Result<TypeExpr, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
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
            TokenKind::Ident(name) => {
                self.bump();
                let mut end = tok.span;
                let mut args = Vec::new();
                if self.eat(&TokenKind::LBracket) {
                    while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
                        match self.peek().kind {
                            TokenKind::IntLit(v, _) => {
                                let s = self.bump().span;
                                args.push(TypeArg::ConstInt(v as u64, s));
                            }
                            _ => {
                                args.push(TypeArg::Type(self.parse_type_expr()?));
                            }
                        }
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    end = self.expect(TokenKind::RBracket, "`]`")?;
                }
                Ok(TypeExpr {
                    kind: TypeExprKind::Named { name, args },
                    span: tok.span.merge(end),
                })
            }
            _ => Err(ParseError {
                message: format!("expected type, found `{:?}`", tok.kind),
                span: tok.span,
            }),
        }
    }

    fn parse_block(&mut self) -> Result<Block, ParseError> {
        let start = self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut stmts = Vec::new();
        let mut tail = None;

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let stmt = self.parse_stmt()?;
            let had_nl = self.eat(&TokenKind::Nl);
            self.skip_newlines();

            if matches!(self.peek().kind, TokenKind::RBrace) {
                // If the last statement is an expression, treat it as the block's tail value.
                match stmt.kind {
                    StmtKind::Expr(e) => tail = Some(Box::new(e)),
                    _ => stmts.push(stmt),
                }
                break;
            }
            let _ = had_nl;
            stmts.push(stmt);
        }

        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(Block {
            stmts,
            tail,
            span: start.merge(end),
        })
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let start = self.peek().span;
        match self.peek().kind {
            TokenKind::Let | TokenKind::Var => {
                let mutable = matches!(self.bump().kind, TokenKind::Var);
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
            TokenKind::For => {
                self.bump();
                let (var, _) = self.expect_ident()?;
                self.expect(TokenKind::In, "`in`")?;
                let start_expr = self.parse_expr()?;
                self.expect(TokenKind::DotDot, "`..`")?;
                let end_expr = self.parse_expr()?;
                let body = self.parse_block()?;
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: StmtKind::For {
                        var,
                        start: start_expr,
                        end: end_expr,
                        body,
                    },
                    span,
                })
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
            _ => {
                let expr = self.parse_expr()?;
                let assign_op = match self.peek().kind {
                    TokenKind::Eq => Some(AssignOp::Assign),
                    TokenKind::PlusEq => Some(AssignOp::AddAssign),
                    TokenKind::MinusEq => Some(AssignOp::SubAssign),
                    TokenKind::StarEq => Some(AssignOp::MulAssign),
                    TokenKind::SlashEq => Some(AssignOp::DivAssign),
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

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let start = self.peek().span;
        match self.peek().kind {
            TokenKind::If => self.parse_if(),
            TokenKind::Match => self.parse_match(),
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
            TokenKind::Return => {
                self.bump();
                if matches!(
                    self.peek().kind,
                    TokenKind::Nl | TokenKind::RBrace | TokenKind::Eof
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

    fn parse_pattern(&mut self) -> Result<Pattern, ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::True => {
                self.bump();
                Ok(Pattern {
                    kind: PatternKind::BoolLit(true),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.bump();
                Ok(Pattern {
                    kind: PatternKind::BoolLit(false),
                    span: tok.span,
                })
            }
            TokenKind::IntLit(v, _) => {
                self.bump();
                Ok(Pattern {
                    kind: PatternKind::IntLit(v as i64),
                    span: tok.span,
                })
            }
            TokenKind::Minus => {
                self.bump();
                let next = self.bump();
                if let TokenKind::IntLit(v, _) = next.kind {
                    Ok(Pattern {
                        kind: PatternKind::IntLit(-(v as i64)),
                        span: tok.span.merge(next.span),
                    })
                } else {
                    Err(ParseError {
                        message: "expected integer literal after `-` in pattern".into(),
                        span: next.span,
                    })
                }
            }
            TokenKind::Ident(name) => {
                self.bump();
                if name == "_" {
                    return Ok(Pattern {
                        kind: PatternKind::Wildcard,
                        span: tok.span,
                    });
                }
                let mut end = tok.span;
                // Support `Shape.Circle(r)` or `Circle(r)` or `UnitVariant`
                let (enum_name, variant) = if self.eat(&TokenKind::Dot) {
                    let (v, vs) = self.expect_ident()?;
                    end = vs;
                    (Some(name), v)
                } else {
                    let starts_upper = name.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                    if starts_upper || matches!(self.peek().kind, TokenKind::LParen) {
                        (None, name)
                    } else {
                        return Ok(Pattern {
                            kind: PatternKind::Ident(name),
                            span: tok.span,
                        });
                    }
                };
                let mut bindings = Vec::new();
                if self.eat(&TokenKind::LParen) {
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        let (b, _) = self.expect_ident()?;
                        bindings.push(b);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    end = self.expect(TokenKind::RParen, "`)`")?;
                }
                Ok(Pattern {
                    kind: PatternKind::Variant {
                        enum_name,
                        variant,
                        bindings,
                    },
                    span: tok.span.merge(end),
                })
            }
            _ => Err(ParseError {
                message: format!("expected pattern, found `{:?}`", tok.kind),
                span: tok.span,
            }),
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
            TokenKind::Plus => (4, BinOp::Add),
            TokenKind::Minus => (4, BinOp::Sub),
            TokenKind::Star => (5, BinOp::Mul),
            TokenKind::Slash => (5, BinOp::Div),
            TokenKind::Percent => (5, BinOp::Rem),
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

    fn parse_postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            if self.eat(&TokenKind::Dot) {
                let (field, f_span) = self.expect_ident()?;
                if self.eat(&TokenKind::LParen) {
                    let mut args = Vec::new();
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        let a_start = self.peek().span;
                        let arg_name = if matches!(self.peek().kind, TokenKind::Ident(_))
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
                    let span = expr.span.merge(end);
                    expr = Expr {
                        kind: ExprKind::MethodCall {
                            base: Box::new(expr),
                            method: field,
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
                let index = self.parse_expr()?;
                let end = self.expect(TokenKind::RBracket, "`]`")?;
                let span = expr.span.merge(end);
                expr = Expr {
                    kind: ExprKind::Index {
                        base: Box::new(expr),
                        index: Box::new(index),
                    },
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
            TokenKind::LParen => {
                self.bump();
                if self.eat(&TokenKind::RParen) {
                    return Ok(Expr {
                        kind: ExprKind::UnitLit,
                        span: tok.span.merge(self.tokens[self.pos - 1].span),
                    });
                }
                let inner = self.parse_expr()?;
                self.expect(TokenKind::RParen, "`)`")?;
                Ok(inner)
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
                if self.eat(&TokenKind::LParen) {
                    // Distinguish StructLit `Point(x: 1.0, y: 2.0)` from Call `f(x, &y)`.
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
                            kind: ExprKind::StructLit { name, fields },
                            span: tok.span.merge(end),
                        })
                    } else {
                        let mut args = Vec::new();
                        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                            let a_start = self.peek().span;
                            let mark = if self.eat(&TokenKind::Amp) {
                                ArgMark::Inout
                            } else if self.eat(&TokenKind::Move) {
                                ArgMark::Move
                            } else {
                                ArgMark::None
                            };
                            let expr = self.parse_expr()?;
                            let a_span = a_start.merge(expr.span);
                            args.push(CallArg {
                                name: None,
                                mark,
                                expr,
                                span: a_span,
                            });
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        let end = self.expect(TokenKind::RParen, "`)`")?;
                        Ok(Expr {
                            kind: ExprKind::Call { callee: name, args },
                            span: tok.span.merge(end),
                        })
                    }
                } else {
                    Ok(Expr {
                        kind: ExprKind::Ident(name),
                        span: tok.span,
                    })
                }
            }
            _ => Err(ParseError {
                message: format!("expected expression, found `{:?}`", tok.kind),
                span: tok.span,
            }),
        }
    }
}
