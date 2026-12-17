use crate::ast::*;
use crate::lexer::TokenKind;

use super::{ParseError, Parser};

impl Parser {
    pub(super) fn parse_type_expr(&mut self) -> Result<TypeExpr, ParseError> {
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
            TokenKind::Ident(first) => {
                self.bump();
                let mut end = tok.span;
                let (qualifier, name) = if self.eat(&TokenKind::Dot) {
                    let (second, s_span) = self.expect_ident()?;
                    end = s_span;
                    (Some(first), second)
                } else {
                    (None, first)
                };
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
            }),
        }
    }

    pub(super) fn parse_type_arg_list(
        &mut self,
    ) -> Result<(Vec<TypeArg>, crate::lexer::Span), ParseError> {
        let mut args = Vec::new();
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
        let end = self.expect(TokenKind::RBracket, "`]`")?;
        Ok((args, end))
    }
}
