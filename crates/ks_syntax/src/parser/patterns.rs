use crate::ast::*;
use crate::lexer::TokenKind;

use super::{ParseError, Parser};

impl Parser {
    pub(super) fn parse_pattern(&mut self) -> Result<Pattern, ParseError> {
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
            TokenKind::LParen => {
                self.bump();
                let mut pats = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    pats.push(self.parse_pattern()?);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                let end = self.expect(TokenKind::RParen, "`)`")?;
                Ok(Pattern {
                    kind: PatternKind::Tuple(pats),
                    span: tok.span.merge(end),
                })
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
                // Support `Shape.Circle(r)` or `Some(x)` / `None`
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
}
