use crate::ast::*;
use crate::lexer::TokenKind;

use super::{ParseError, Parser};

impl Parser<'_> {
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
            TokenKind::CharLit(c) => {
                self.bump();
                Ok(Pattern {
                    kind: PatternKind::CharLit(c),
                    span: tok.span,
                })
            }
            TokenKind::IntLit(v, suffix) => {
                self.bump();
                let val = i64::try_from(v).map_err(|_| ParseError {
                    code: "E0002",
                    message: format!("integer literal `{v}` is out of range for `i64` pattern"),
                    hint: None,
                    span: tok.span,
                    fixes: Vec::new(),
                })?;
                Ok(Pattern {
                    kind: PatternKind::IntLit(val, suffix),
                    span: tok.span,
                })
            }
            TokenKind::Minus => {
                self.bump();
                let next = self.bump();
                if let TokenKind::IntLit(v, suffix) = next.kind {
                    let span = tok.span.merge(next.span);
                    let val = if v == (i64::MAX as u128) + 1 {
                        i64::MIN
                    } else if v <= i64::MAX as u128 {
                        -(v as i64)
                    } else {
                        return Err(ParseError {
                            code: "E0002",
                            message: format!(
                                "integer literal `-{v}` is out of range for `i64` pattern"
                            ),
                            hint: None,
                            span,
                            fixes: Vec::new(),
                        });
                    };
                    Ok(Pattern {
                        kind: PatternKind::IntLit(val, suffix),
                        span,
                    })
                } else {
                    Err(ParseError {
                        code: "E0002",
                        message: "expected integer literal after `-` in pattern".into(),
                        hint: None,
                        span: next.span,
                        fixes: Vec::new(),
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
            // `Self.Circle(r)`
            TokenKind::Ident(ref name)
                if tok.kind.reserved_word().is_some() && !(name == "Self" && self.peek_at(1).kind == TokenKind::Dot) =>
            {
                Err(self.no_name())
            }
            TokenKind::Ident(name) => {
                self.bump();
                if name == "_" {
                    return Ok(Pattern {
                        kind: PatternKind::Wildcard,
                        span: tok.span,
                    });
                }
                self.check_rust_double_colon()?;
                let mut end = tok.span;
                // Support `mod.Shape.Circle(r)`, `Shape.Circle(r)`, or `Some(x)` / `None`
                let (mod_name, enum_name, variant) = if self.eat(&TokenKind::Dot) {
                    let (second, s2) = self.expect_ident()?;
                    end = s2;
                    if self.eat(&TokenKind::Dot) {
                        let (third, s3) = self.expect_ident()?;
                        end = s3;
                        (Some(name), Some(second), third)
                    } else {
                        (None, Some(name), second)
                    }
                } else {
                    let starts_upper = name.chars().next().is_some_and(|c| c.is_ascii_uppercase());
                    if starts_upper || matches!(self.peek().kind, TokenKind::LParen) {
                        (None, None, name)
                    } else {
                        return Ok(Pattern {
                            kind: PatternKind::Ident(name),
                            span: tok.span,
                        });
                    }
                };
                let mut fields = Vec::new();
                let mut rest = None;
                if self.eat(&TokenKind::LParen) {
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        if self.peek().kind == TokenKind::DotDot {
                            rest = Some(self.bump().span);
                            break;
                        }
                        let field = if matches!(self.peek().kind, TokenKind::Ident(_))
                            && self.peek_at(1).kind == TokenKind::Colon
                        {
                            let (name, _) = self.expect_ident()?;
                            self.bump();
                            Some(name)
                        } else {
                            None
                        };
                        let pattern = self.parse_pattern()?;
                        fields.push(FieldPattern { field, pattern });
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    end = self.expect(TokenKind::RParen, "`)`")?;
                }
                Ok(Pattern {
                    kind: PatternKind::Variant {
                        mod_name,
                        enum_name,
                        variant,
                        fields,
                        rest,
                    },
                    span: tok.span.merge(end),
                })
            }
            _ => Err(ParseError {
                code: "E0002",
                message: format!("expected pattern, found `{:?}`", tok.kind),
                hint: None,
                span: tok.span,
                fixes: Vec::new(),
            }),
        }
    }
}
