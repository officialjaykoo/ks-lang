use crate::ast::*;
use crate::lexer::TokenKind;

use super::{ParseError, Parser};

impl Parser {
    pub(super) fn parse_item(&mut self) -> Result<Item, ParseError> {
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

    pub(super) fn parse_generics(&mut self) -> Result<Vec<GenericParam>, ParseError> {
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

    pub(super) fn parse_fn(
        &mut self,
        self_type: Option<(&str, &[TypeArg])>,
    ) -> Result<FnDef, ParseError> {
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
                let (target, target_args) = self_type.ok_or_else(|| ParseError {
                    message: "`self` parameter is only valid inside an `impl` block".into(),
                    span: p_name_span,
                })?;
                let ty = TypeExpr {
                    kind: TypeExprKind::Named {
                        name: target.to_string(),
                        args: target_args.to_vec(),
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

    pub(super) fn parse_enum_def(&mut self) -> Result<EnumDef, ParseError> {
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

    pub(super) fn parse_impl_def(&mut self) -> Result<ImplDef, ParseError> {
        let start = self.expect(TokenKind::Impl, "`impl`")?;
        let generics = self.parse_generics()?;
        let (target, _) = self.expect_ident()?;
        let target_args = if self.eat(&TokenKind::LBracket) {
            let (args, _) = self.parse_type_arg_list()?;
            args
        } else {
            Vec::new()
        };
        self.expect(TokenKind::LBrace, "`{`")?;
        self.skip_newlines();
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let _is_pub = self.eat(&TokenKind::Pub);
            methods.push(self.parse_fn(Some((&target, &target_args)))?);
            self.skip_newlines();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(ImplDef {
            generics,
            target,
            target_args,
            methods,
            span: start.merge(end),
        })
    }

    pub(super) fn parse_type_def(&mut self) -> Result<TypeDef, ParseError> {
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
}
